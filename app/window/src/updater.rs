//! Option A1 HTTPS update checker and staged download/install state machine for
//! `Nem PoE2 Companion`.
//!
//! Security model:
//! - Pure-Rust TLS (`ureq` + `rustls` + `ring` + `webpki-roots`).
//! - Manual hop-by-hop redirect validation (`max_redirects(0)`, max 5 hops,
//!   HTTPS-only, strict `api.github.com` / `github.com` host allowlist, no
//!   userinfo/IPs/custom ports).
//! - 64 KiB cap on GitHub release metadata responses.
//! - Strict 3-component SemVer comparison ignoring drafts and prereleases.
//! - Browser open strictly restricted to verified
//!   `https://github.com/Nemreaper/Nem-PoE2-Companion/releases/` URLs.

use std::fmt;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use serde::Deserialize;

use crate::self_update::{
    DownloadProgress, InstallCapability, RealFileOps, ReleaseAsset, SelfUpdateConfig,
    SelfUpdateError, StagedUpdate, TargetPlatform, UreqTransport, check_install_capability,
    download_and_stage_with,
};
use crate::self_update_config::CURRENT_VERSION;

pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/Nemreaper/Nem-PoE2-Companion/releases/latest";
pub const RELEASES_PAGE_URL: &str =
    "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/latest";

const RELEASES_URL_PREFIX: &str = "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/";
const ALLOWED_HOSTS: &[&str] = &["api.github.com", "github.com"];
const MAX_REDIRECT_HOPS: usize = 5;
const MAX_METADATA_BYTES: u64 = 64 * 1024;
const PER_READ_TIMEOUT: Duration = Duration::from_secs(2);
const METADATA_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

// Updater status copy constants.
pub const STATUS_CHECKING: &str = "Checking for updates...";
pub const STATUS_VERIFYING: &str = "Verifying SHA-256 checksum...";
pub const STATUS_INSTALLING: &str = "Installing update and restarting...";
pub const ERR_OFFLINE_CHECK: &str =
    "Couldn't check for updates. Check your connection and try again.";

/// Stationary top-bar update button presentation state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationaryUpdateButton {
    pub label: String,
    pub tooltip: String,
    pub enabled: bool,
    pub is_error: bool,
}

/// Strict 3-component SemVer (`X.Y.Z`, ASCII digits only, no prerelease/build).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn parse_strict_component(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse::<u64>().ok()
}

/// Parse a strict `X.Y.Z` version string (no leading `v`, no prerelease/build).
pub fn parse_version(raw: &str) -> Option<SemVer> {
    let mut parts = raw.split('.');
    let major = parse_strict_component(parts.next()?)?;
    let minor = parse_strict_component(parts.next()?)?;
    let patch = parse_strict_component(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
    })
}

/// Parse a strict GitHub release tag `vX.Y.Z`.
pub fn parse_release_tag(tag: &str) -> Option<SemVer> {
    let rest = tag.strip_prefix('v')?;
    parse_version(rest)
}

/// Metadata for an available GitHub release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub summary: String,
    pub assets: Vec<ReleaseAsset>,
}

/// UI-facing Option A1 updater state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        progress: DownloadProgress,
    },
    Verifying {
        info: ReleaseInfo,
    },
    ReadyToInstall {
        info: ReleaseInfo,
        staged: StagedUpdate,
    },
    Installing {
        info: ReleaseInfo,
    },
    Error {
        message: String,
        retry_info: Option<ReleaseInfo>,
        can_retry: bool,
        is_rollback_failure: bool,
    },
}

enum UpdateCmd {
    Check { manual: bool },
}

enum UpdateEvent {
    Checking { manual: bool },
    UpToDate,
    Available(ReleaseInfo),
    CheckFailed { manual: bool },
}

enum DownloadEvent {
    Progress(DownloadProgress),
    Verifying,
    Done(Result<StagedUpdate, SelfUpdateError>),
}

/// Owns the background update-checker/download worker threads and stationary button state.
pub struct Updater {
    ctx: egui::Context,
    tx: Option<Sender<UpdateCmd>>,
    rx: Receiver<UpdateEvent>,
    handle: Option<JoinHandle<()>>,
    download_rx: Option<Receiver<DownloadEvent>>,
    download_cancel: Option<Arc<AtomicBool>>,
    download_handle: Option<JoinHandle<()>>,
    capability: Option<InstallCapability>,
    install_in_progress: bool,
    auto_install_on_ready: bool,
    pending_deferred_install: Option<(ReleaseInfo, StagedUpdate)>,
    deferred_install_painted: bool,
    pub status: UpdateStatus,
}

impl Updater {
    pub fn spawn(ctx: egui::Context, auto_check: bool) -> Self {
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        let worker_ctx = ctx.clone();

        let handle = std::thread::Builder::new()
            .name("nem-updater".into())
            .spawn(move || {
                worker_loop(worker_ctx, cmd_rx, ev_tx);
            })
            .ok();
        let spawned = handle.is_some();

        let mut updater = Self {
            ctx,
            tx: Some(tx),
            rx,
            handle,
            download_rx: None,
            download_cancel: None,
            download_handle: None,
            capability: None,
            install_in_progress: false,
            auto_install_on_ready: false,
            pending_deferred_install: None,
            deferred_install_painted: false,
            status: UpdateStatus::Idle,
        };
        if spawned && auto_check {
            updater.start_check(false);
        }
        updater
    }

    pub fn install_in_progress(&self) -> bool {
        self.install_in_progress
    }

    pub fn is_busy(&self) -> bool {
        self.install_in_progress
            || matches!(
                self.status,
                UpdateStatus::Checking { .. }
                    | UpdateStatus::Downloading { .. }
                    | UpdateStatus::Verifying { .. }
                    | UpdateStatus::Installing { .. }
            )
    }

    pub fn is_check_worker_alive(&self) -> bool {
        self.tx.is_some() && self.handle.is_some()
    }

    pub fn capability(&mut self) -> InstallCapability {
        if let Some(cap) = &self.capability {
            return cap.clone();
        }
        let cap = check_install_capability(&RealFileOps);
        self.capability = Some(cap.clone());
        cap
    }

    pub fn set_capability_for_test(&mut self, cap: InstallCapability) {
        self.capability = Some(cap);
    }

    /// Drops and joins the update-checker and any active download worker
    /// strictly before binary swap.
    pub fn shutdown_check_worker(&mut self) {
        self.tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if let Some(flag) = self.download_cancel.take() {
            flag.store(true, Ordering::Release);
        }
        self.download_rx = None;
        if let Some(handle) = self.download_handle.take() {
            let _ = handle.join();
        }
    }

    /// Restarts the background update-checker thread after a rolled-back
    /// swap/spawn failure.
    pub fn restart_check_worker(&mut self) {
        self.shutdown_check_worker();
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        let worker_ctx = self.ctx.clone();
        let handle = std::thread::Builder::new()
            .name("nem-updater".into())
            .spawn(move || {
                worker_loop(worker_ctx, cmd_rx, ev_tx);
            })
            .ok();
        self.tx = Some(tx);
        self.rx = rx;
        self.handle = handle;
    }

    pub fn start_check(&mut self, manual: bool) {
        if self.is_busy() {
            return;
        }
        let sent = self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(UpdateCmd::Check { manual }).is_ok());
        if sent {
            self.status = UpdateStatus::Checking { manual };
        } else {
            self.status = UpdateStatus::Error {
                message: ERR_OFFLINE_CHECK.to_string(),
                retry_info: None,
                can_retry: true,
                is_rollback_failure: false,
            };
        }
    }

    /// Starts an asynchronous verified download into the per-PID staging directory
    /// and arms automatic in-place install once verification finishes.
    pub fn start_download(&mut self, info: ReleaseInfo, config: SelfUpdateConfig) {
        if self.is_busy() {
            return;
        }
        match self.capability() {
            InstallCapability::Supported => {}
            InstallCapability::ReadOnly(reason) | InstallCapability::Unsupported(reason) => {
                self.auto_install_on_ready = false;
                self.status = UpdateStatus::Error {
                    message: reason,
                    retry_info: None,
                    can_retry: false,
                    is_rollback_failure: false,
                };
                return;
            }
        }
        let Ok(current_exe) = std::env::current_exe() else {
            self.auto_install_on_ready = false;
            self.status = UpdateStatus::Error {
                message: "Unable to locate current executable.".to_string(),
                retry_info: Some(info),
                can_retry: true,
                is_rollback_failure: false,
            };
            return;
        };

        if let Some(prev_handle) = self.download_handle.take() {
            let _ = prev_handle.join();
        }
        let (ev_tx, ev_rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let ctx = self.ctx.clone();
        let version = info.version.clone();
        let assets = info.assets.clone();
        let platform = TargetPlatform::current();
        let pid = std::process::id();

        let spawned = std::thread::Builder::new()
            .name("nem-update-download".into())
            .spawn(move || {
                let transport = UreqTransport::new(config.user_agent.clone());
                let files = RealFileOps;
                let tx_prog = ev_tx.clone();
                let ctx_prog = ctx.clone();
                let tx_ver = ev_tx.clone();
                let ctx_ver = ctx.clone();
                let res = download_and_stage_with(
                    &config,
                    platform,
                    &version,
                    &assets,
                    &current_exe,
                    pid,
                    &transport,
                    &files,
                    &cancel_worker,
                    move |progress| {
                        let _ = tx_prog.send(DownloadEvent::Progress(progress));
                        ctx_prog.request_repaint();
                    },
                    move || {
                        let _ = tx_ver.send(DownloadEvent::Verifying);
                        ctx_ver.request_repaint();
                    },
                );
                let _ = ev_tx.send(DownloadEvent::Done(res));
                ctx.request_repaint();
            });

        match spawned {
            Ok(handle) => {
                self.download_rx = Some(ev_rx);
                self.download_cancel = Some(cancel);
                self.download_handle = Some(handle);
                self.auto_install_on_ready = true;
                self.status = UpdateStatus::Downloading {
                    info,
                    progress: DownloadProgress {
                        downloaded_bytes: 0,
                        total_bytes: None,
                    },
                };
            }
            Err(err) => {
                self.auto_install_on_ready = false;
                self.status = UpdateStatus::Error {
                    message: format!("Could not start update download ({err}). Click to retry."),
                    retry_info: Some(info),
                    can_retry: true,
                    is_rollback_failure: false,
                };
            }
        }
    }

    /// Returns `true` once when a user-initiated 1-click download has finished
    /// verifying and is ready for immediate in-place installation.
    pub fn take_pending_auto_install(&mut self) -> bool {
        if self.auto_install_on_ready
            && !self.install_in_progress
            && matches!(self.status, UpdateStatus::ReadyToInstall { .. })
        {
            self.auto_install_on_ready = false;
            true
        } else {
            false
        }
    }

    /// Transitions `ReadyToInstall` -> `Installing` and queues the synchronous
    /// binary swap to run after at least one full UI frame has painted `"Installing..."`.
    pub fn arm_deferred_install(&mut self) -> bool {
        if self.install_in_progress || self.pending_deferred_install.is_some() {
            return false;
        }
        let Some((info, staged)) = self.begin_install() else {
            return false;
        };
        self.pending_deferred_install = Some((info, staged));
        self.deferred_install_painted = false;
        true
    }

    /// Returns `true` when an install has been armed and is waiting for its paint frame or execution.
    pub fn has_deferred_install(&self) -> bool {
        self.pending_deferred_install.is_some()
    }

    /// Marks that at least one frame has visibly painted `"Installing..."` while armed.
    pub fn mark_deferred_install_painted(&mut self) {
        if self.pending_deferred_install.is_some() {
            self.deferred_install_painted = true;
        }
    }

    /// Takes the armed install payload once `"Installing..."` has been painted for 1 frame.
    pub fn take_ready_deferred_install(&mut self) -> Option<(ReleaseInfo, StagedUpdate)> {
        if self.deferred_install_painted {
            self.deferred_install_painted = false;
            self.pending_deferred_install.take()
        } else {
            None
        }
    }

    /// Returns the persistent manual-restore message whenever an automatic rollback failed.
    pub fn rollback_failure_message(&self) -> Option<&str> {
        match &self.status {
            UpdateStatus::Error {
                message,
                is_rollback_failure: true,
                ..
            } => Some(message.as_str()),
            _ => None,
        }
    }

    /// Latches `install_in_progress = true` and transitions `ReadyToInstall` -> `Installing`.
    pub fn begin_install(&mut self) -> Option<(ReleaseInfo, StagedUpdate)> {
        if self.install_in_progress {
            return None;
        }
        let prev = std::mem::replace(&mut self.status, UpdateStatus::Idle);
        match prev {
            UpdateStatus::ReadyToInstall { info, staged } => {
                self.install_in_progress = true;
                self.auto_install_on_ready = false;
                self.status = UpdateStatus::Installing { info: info.clone() };
                Some((info, staged))
            }
            other => {
                self.status = other;
                None
            }
        }
    }

    /// Clears `install_in_progress` and transitions to `Error`, suppressing Retry
    /// whenever `!err.is_retryable()` (such as `SelfUpdateError::RollbackFailed`).
    pub fn finish_install_error(&mut self, info: ReleaseInfo, err: SelfUpdateError) {
        let can_retry = err.is_retryable();
        let is_rollback_failure = matches!(err, SelfUpdateError::RollbackFailed { .. });
        self.install_in_progress = false;
        self.auto_install_on_ready = false;
        self.pending_deferred_install = None;
        self.deferred_install_painted = false;
        self.status = UpdateStatus::Error {
            message: err.user_message(),
            retry_info: can_retry.then_some(info),
            can_retry,
            is_rollback_failure,
        };
    }

    /// Returns the single stationary top-bar Update/Install button descriptor
    /// whenever an update is available, active, or in an error/retry state.
    pub fn stationary_button(&self) -> Option<StationaryUpdateButton> {
        match &self.status {
            UpdateStatus::Available(info) => {
                let tooltip = if info.summary.is_empty() {
                    format!("Download and install v{} in place", info.version)
                } else {
                    format!(
                        "Download and install v{} in place — {}",
                        info.version, info.summary
                    )
                };
                Some(StationaryUpdateButton {
                    label: format!("Update v{}", info.version),
                    tooltip,
                    enabled: !self.install_in_progress,
                    is_error: false,
                })
            }
            UpdateStatus::Downloading { info, progress } => {
                let label = match progress.fraction() {
                    Some(frac) => format!("Updating {}%...", (frac * 100.0).round() as u32),
                    None => "Updating...".to_string(),
                };
                Some(StationaryUpdateButton {
                    label,
                    tooltip: format!(
                        "Downloading v{} ({})",
                        info.version,
                        progress.format_label()
                    ),
                    enabled: false,
                    is_error: false,
                })
            }
            UpdateStatus::Verifying { info } => Some(StationaryUpdateButton {
                label: "Verifying...".to_string(),
                tooltip: format!("Verifying SHA-256 checksum for v{}...", info.version),
                enabled: false,
                is_error: false,
            }),
            UpdateStatus::ReadyToInstall { info, .. } => Some(StationaryUpdateButton {
                label: format!("Install v{}", info.version),
                tooltip: format!("Install v{} in place and restart", info.version),
                enabled: !self.install_in_progress,
                is_error: false,
            }),
            UpdateStatus::Installing { info } => Some(StationaryUpdateButton {
                label: "Installing...".to_string(),
                tooltip: format!("Installing v{} and restarting...", info.version),
                enabled: false,
                is_error: false,
            }),
            UpdateStatus::Error {
                message, can_retry, ..
            } => Some(StationaryUpdateButton {
                label: if *can_retry {
                    "Retry Update".to_string()
                } else {
                    "Update Failed".to_string()
                },
                tooltip: if *can_retry {
                    message.clone()
                } else {
                    format!("{message} Click to check for updates again.")
                },
                enabled: !self.install_in_progress,
                is_error: true,
            }),
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate => None,
        }
    }

    /// Drains background update-check and download events.
    pub fn poll(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UpdateEvent::Checking { manual } => {
                    if !self.install_in_progress {
                        self.status = UpdateStatus::Checking { manual };
                    }
                }
                UpdateEvent::UpToDate => {
                    self.status = UpdateStatus::UpToDate;
                }
                UpdateEvent::Available(info) => {
                    self.status = UpdateStatus::Available(info);
                }
                UpdateEvent::CheckFailed { manual } => {
                    if manual {
                        self.status = UpdateStatus::Error {
                            message: ERR_OFFLINE_CHECK.to_string(),
                            retry_info: None,
                            can_retry: true,
                            is_rollback_failure: false,
                        };
                    } else {
                        self.status = UpdateStatus::Idle;
                    }
                }
            }
        }

        let mut download_finished = false;
        let mut download_disconnected = false;
        let mut events = Vec::new();
        if let Some(rx) = &self.download_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        download_disconnected = true;
                        break;
                    }
                }
            }
        }
        for ev in events {
            match ev {
                DownloadEvent::Progress(progress) => {
                    if let UpdateStatus::Downloading {
                        progress: current, ..
                    } = &mut self.status
                    {
                        *current = progress;
                    }
                }
                DownloadEvent::Verifying => {
                    if let UpdateStatus::Downloading { info, .. } = &self.status {
                        self.status = UpdateStatus::Verifying { info: info.clone() };
                    }
                }
                DownloadEvent::Done(result) => {
                    download_finished = true;
                    let info = match &self.status {
                        UpdateStatus::Downloading { info, .. }
                        | UpdateStatus::Verifying { info } => Some(info.clone()),
                        _ => None,
                    };
                    if let Some(info) = info {
                        match result {
                            Ok(staged) => {
                                self.status = UpdateStatus::ReadyToInstall { info, staged };
                            }
                            Err(SelfUpdateError::Cancelled) => {
                                self.auto_install_on_ready = false;
                                self.status = UpdateStatus::Available(info);
                            }
                            Err(err) => {
                                self.auto_install_on_ready = false;
                                let can_retry = err.is_retryable();
                                let is_rollback_failure =
                                    matches!(err, SelfUpdateError::RollbackFailed { .. });
                                self.status = UpdateStatus::Error {
                                    message: err.user_message(),
                                    retry_info: can_retry.then_some(info),
                                    can_retry,
                                    is_rollback_failure,
                                };
                            }
                        }
                    }
                }
            }
        }
        if download_disconnected && !download_finished {
            download_finished = true;
            self.auto_install_on_ready = false;
            let info = match &self.status {
                UpdateStatus::Downloading { info, .. } | UpdateStatus::Verifying { info } => {
                    Some(info.clone())
                }
                _ => None,
            };
            if let Some(info) = info {
                self.status = UpdateStatus::Error {
                    message: "Update download stopped unexpectedly. Click to retry.".to_string(),
                    retry_info: Some(info),
                    can_retry: true,
                    is_rollback_failure: false,
                };
            }
        }
        if download_finished {
            self.download_rx = None;
            self.download_cancel = None;
            if let Some(handle) = self.download_handle.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.shutdown_check_worker();
    }
}

fn send_event(ctx: &egui::Context, tx: &Sender<UpdateEvent>, ev: UpdateEvent) {
    let _ = tx.send(ev);
    ctx.request_repaint();
}

fn worker_loop(ctx: egui::Context, rx: Receiver<UpdateCmd>, tx: Sender<UpdateEvent>) {
    while let Ok(cmd) = rx.recv() {
        let agent = build_http_agent();
        match cmd {
            UpdateCmd::Check { manual } => {
                send_event(&ctx, &tx, UpdateEvent::Checking { manual });
                match fetch_latest_release(&agent, CURRENT_VERSION) {
                    Ok(CheckResult::UpToDate) => {
                        send_event(&ctx, &tx, UpdateEvent::UpToDate);
                    }
                    Ok(CheckResult::Available(info)) => {
                        send_event(&ctx, &tx, UpdateEvent::Available(info));
                    }
                    Err(_) => {
                        send_event(&ctx, &tx, UpdateEvent::CheckFailed { manual });
                    }
                }
            }
        }
    }
}

fn build_http_config() -> ureq::config::Config {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_resolve(Some(Duration::from_secs(5)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_send_request(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(METADATA_REQUEST_TIMEOUT))
        .timeout_per_read(Some(PER_READ_TIMEOUT))
        .timeout_recv_body(Some(METADATA_REQUEST_TIMEOUT))
        .build()
}

fn build_http_agent() -> ureq::Agent {
    build_http_config().into()
}

/// Strictly validate an HTTPS URL against the GitHub host allowlist.
pub fn validate_allowed_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw).map_err(|e| format!("invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(format!("disallowed scheme '{}'", parsed.scheme()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL userinfo is not allowed".to_string());
    }
    if parsed.port().is_some() {
        return Err("non-default port is not allowed".to_string());
    }
    match parsed.host() {
        Some(url::Host::Domain(host)) => {
            let lower = host.to_ascii_lowercase();
            if ALLOWED_HOSTS.contains(&lower.as_str()) {
                Ok(parsed)
            } else {
                Err(format!("host '{lower}' is not in allowlist"))
            }
        }
        Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)) => {
            Err("IP literal hosts are not allowed".to_string())
        }
        None => Err("URL missing host".to_string()),
    }
}

/// Resolve and validate a single redirect hop from `current` to `location`.
pub fn resolve_redirect_hop(
    current: &url::Url,
    location: &str,
    hop_index: usize,
) -> Result<url::Url, String> {
    if hop_index >= MAX_REDIRECT_HOPS {
        return Err("exceeded maximum redirect hops".to_string());
    }
    let trimmed = location.trim();
    if trimmed.is_empty() {
        return Err("empty redirect location".to_string());
    }
    let next = current
        .join(trimmed)
        .map_err(|e| format!("invalid redirect URL: {e}"))?;
    validate_allowed_url(next.as_str())
}

/// Strictly validate a GitHub release URL; must start with
/// `https://github.com/Nemreaper/Nem-PoE2-Companion/releases/`.
pub fn validate_release_page_url(raw: &str) -> Result<String, String> {
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL contains whitespace or control characters".to_string());
    }
    let u = validate_allowed_url(raw)?;
    if u.host_str() != Some("github.com") {
        return Err("release page host must be github.com".to_string());
    }
    if !u.as_str().starts_with(RELEASES_URL_PREFIX) {
        return Err("URL does not start with expected GitHub releases prefix".to_string());
    }
    Ok(u.to_string())
}

fn sanitize_release_page_url(raw: &str, fallback_tag: Option<&str>) -> String {
    if let Ok(valid) = validate_release_page_url(raw) {
        return valid;
    }
    if let Some(tag) = fallback_tag
        && parse_release_tag(tag).is_some()
    {
        let candidate = format!("{RELEASES_URL_PREFIX}tag/{tag}");
        if let Ok(valid) = validate_release_page_url(&candidate) {
            return valid;
        }
    }
    RELEASES_PAGE_URL.to_string()
}

const TRADE2_URL_MAX_LEN: usize = 4096;

/// Strictly validate an official Path of Exile 2 Trade2 search URL:
/// - No whitespace or control characters
/// - Length `<= 4096`
/// - `https` scheme, host `www.pathofexile.com`, no userinfo, no custom port
/// - Path starting with `/trade2/search/poe2/`
pub fn validate_trade2_url(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("Trade2 URL is empty".to_string());
    }
    if raw.len() > TRADE2_URL_MAX_LEN {
        return Err(format!(
            "Trade2 URL exceeds maximum length ({} > {TRADE2_URL_MAX_LEN})",
            raw.len()
        ));
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Trade2 URL contains whitespace or control characters".to_string());
    }
    let parsed = url::Url::parse(raw).map_err(|e| format!("invalid Trade2 URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(format!(
            "disallowed Trade2 URL scheme '{}'",
            parsed.scheme()
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Trade2 URL userinfo is not allowed".to_string());
    }
    if parsed.port().is_some() {
        return Err("Trade2 URL non-default port is not allowed".to_string());
    }
    match parsed.host() {
        Some(url::Host::Domain(host)) if host.eq_ignore_ascii_case("www.pathofexile.com") => {}
        Some(url::Host::Domain(host)) => {
            return Err(format!("Trade2 URL host '{host}' is not allowed"));
        }
        Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)) => {
            return Err("Trade2 URL IP literal host is not allowed".to_string());
        }
        None => return Err("Trade2 URL missing host".to_string()),
    }
    if !parsed.path().starts_with("/trade2/search/poe2/")
        || !parsed
            .as_str()
            .starts_with(nem_poe2_core::TRADE2_SEARCH_URL_PREFIX)
    {
        return Err("Trade2 URL must start with /trade2/search/poe2/".to_string());
    }
    Ok(parsed.to_string())
}

/// Shared OS browser opener for strictly pre-validated HTTPS URLs (no shell spawn).
fn open_validated_url_in_os_browser(s: &str) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr;

        const SW_SHOWNORMAL: i32 = 1;

        #[link(name = "shell32")]
        // SAFETY: `ShellExecuteW` is a standard Win32 API exported by `shell32.dll` using the
        // `system` ABI with parameter and return types matching the Windows SDK signature.
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut core::ffi::c_void,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show_cmd: i32,
            ) -> isize;
        }

        let op: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `op` and `target` are NUL-terminated UTF-16 strings that outlive the FFI call.
        unsafe {
            let _ = ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(s).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(s).spawn();
    }
}

/// Validate and open an official `pathofexile.com/trade2` search URL in the
/// system default browser on explicit user click without spawning a shell.
pub fn open_trade2_url(url: &str) -> Result<(), String> {
    let safe = validate_trade2_url(url)?;
    open_validated_url_in_os_browser(&safe);
    Ok(())
}

/// Open the official NeverSink PoE 2 GitHub repository in the default browser.
pub fn open_neversink_repo_url() {
    open_validated_url_in_os_browser(nem_poe2_core::NEVERSINK_REPO_URL);
}

/// Open the official FilterBlade PoE 2 customizer in the default browser.
pub fn open_filterblade_url() {
    open_validated_url_in_os_browser(nem_poe2_core::FILTERBLADE_POE2_URL);
}

/// Validate and open an allowlisted external HTTPS URL (Maxroll guide/planner
/// or GGG/FilterBlade loot filter link) in the default browser on explicit user
/// click without spawning a shell.
pub fn open_validated_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        return Err("External link must be a validated HTTPS URL.".to_string());
    }
    let safe = nem_poe2_core::validate_maxroll_source_url(trimmed)
        .or_else(|| nem_poe2_core::normalize_and_validate_loot_filter_url(trimmed))
        .ok_or_else(|| format!("Blocked unallowlisted or unsafe external URL: {trimmed}"))?;
    open_validated_url_in_os_browser(&safe);
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum FetchError {
    Network,
}

fn is_retryable_read_timeout(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    ) {
        return true;
    }
    err.get_ref()
        .and_then(|e| e.downcast_ref::<ureq::Error>())
        .is_some_and(|e| matches!(e, ureq::Error::Timeout(ureq::Timeout::PerRead)))
}

fn get_with_validated_redirects(
    agent: &ureq::Agent,
    initial_url: &str,
    accept_github_json: bool,
    deadline: Instant,
) -> Result<ureq::http::Response<ureq::Body>, FetchError> {
    let mut current = validate_allowed_url(initial_url).map_err(|_| FetchError::Network)?;
    let user_agent = format!("Nem-PoE2-Companion/{CURRENT_VERSION}");

    for hop in 0..=MAX_REDIRECT_HOPS {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(FetchError::Network);
        }
        let mut req = agent
            .get(current.as_str())
            .header("User-Agent", &user_agent)
            .config()
            .timeout_per_call(Some(remaining))
            .build();
        if accept_github_json && current.host_str() == Some("api.github.com") {
            req = req.header("Accept", "application/vnd.github+json");
        }
        let resp = req.call().map_err(|_| FetchError::Network)?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(FetchError::Network)?;
            current = resolve_redirect_hop(&current, loc, hop).map_err(|_| FetchError::Network)?;
            continue;
        }
        if status == 200 {
            return Ok(resp);
        }
        return Err(FetchError::Network);
    }
    Err(FetchError::Network)
}

fn read_bounded_bytes<R: Read>(
    mut reader: R,
    max_bytes: u64,
    deadline: Instant,
) -> Result<Vec<u8>, FetchError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8 * 1024];
    loop {
        if Instant::now() >= deadline {
            return Err(FetchError::Network);
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(err) if is_retryable_read_timeout(&err) => {
                if Instant::now() >= deadline {
                    return Err(FetchError::Network);
                }
                continue;
            }
            Err(_) => return Err(FetchError::Network),
        };
        if n == 0 {
            break;
        }
        let next_len = (out.len() as u64).saturating_add(n as u64);
        if next_len > max_bytes {
            return Err(FetchError::Network);
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available(ReleaseInfo),
}

fn extract_summary(body: Option<&str>) -> String {
    let Some(body) = body else {
        return String::new();
    };
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cleaned = trimmed.trim_start_matches(['#', '-', '*', '>', ' ']).trim();
        if cleaned.is_empty() {
            continue;
        }
        let mut s = cleaned.to_string();
        if s.chars().count() > 120 {
            s = s.chars().take(119).collect::<String>() + "...";
        }
        return s;
    }
    String::new()
}

/// Parse a GitHub `/releases/latest` payload against `current_version`.
pub fn parse_release_json(bytes: &[u8], current_version: &str) -> Result<CheckResult, String> {
    let current = parse_version(current_version)
        .ok_or_else(|| format!("invalid current version '{current_version}'"))?;
    let rel: GhRelease =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid release JSON: {e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(CheckResult::UpToDate);
    }
    let Some(latest) = parse_release_tag(&rel.tag_name) else {
        return Ok(CheckResult::UpToDate);
    };
    if latest <= current {
        return Ok(CheckResult::UpToDate);
    }
    let ver_str = latest.to_string();
    let release_url = sanitize_release_page_url(&rel.html_url, Some(&rel.tag_name));
    Ok(CheckResult::Available(ReleaseInfo {
        version: ver_str,
        tag: rel.tag_name,
        release_url,
        summary: extract_summary(rel.body.as_deref()),
        assets: rel.assets,
    }))
}

/// Win32 `SHChangeNotify` event: file/executable association or icon resource changed.
#[cfg(windows)]
pub const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
/// Win32 `SHChangeNotify` flag: `dwItem1`/`dwItem2` are item-ID lists (null for global refresh).
#[cfg(windows)]
pub const SHCNF_IDLIST: u32 = 0x0000;

/// Best-effort Windows Explorer icon-cache refresh so taskbar/desktop shortcuts pick up updated
/// PE icon resources after an in-place `.exe` swap. Non-fatal; no-op on non-Windows.
pub fn notify_windows_icon_cache_refresh() {
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        // SAFETY: `SHChangeNotify` is a standard Win32 API exported by `shell32.dll` using the
        // `system` ABI with parameter types matching the Windows SDK signature.
        unsafe extern "system" {
            fn SHChangeNotify(
                w_event_id: i32,
                u_flags: u32,
                dw_item1: *const std::ffi::c_void,
                dw_item2: *const std::ffi::c_void,
            );
        }
        // SAFETY: `SHChangeNotify` with `SHCNE_ASSOCCHANGED` and `SHCNF_IDLIST` accepts null
        // item pointers per Microsoft Docs and performs a thread-safe, non-fatal shell
        // notification without borrowing any Rust memory.
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }
}

/// Production `Launcher` wrapping `self_update::RealLauncher` with the Windows `SHChangeNotify`
/// icon-cache refresh hook (kept outside `self_update.rs` to preserve its
/// `#![forbid(unsafe_code)]` 4-way parity invariant).
pub struct DesktopLauncher;

impl crate::self_update::Launcher for DesktopLauncher {
    fn spawn_windows(
        &self,
        exe_path: &Path,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<(), SelfUpdateError> {
        crate::self_update::RealLauncher.spawn_windows(exe_path, args, cwd)
    }

    fn open_macos_bundle(
        &self,
        full_bundle_path: &Path,
        args: &[String],
    ) -> Result<(), SelfUpdateError> {
        crate::self_update::RealLauncher.open_macos_bundle(full_bundle_path, args)
    }

    fn notify_shell_icon_cache_refresh(&self) {
        notify_windows_icon_cache_refresh();
    }
}

fn fetch_latest_release(
    agent: &ureq::Agent,
    current_version: &str,
) -> Result<CheckResult, FetchError> {
    let deadline = Instant::now() + METADATA_REQUEST_TIMEOUT;
    let resp = get_with_validated_redirects(agent, RELEASES_API_URL, true, deadline)?;
    let bytes = read_bounded_bytes(resp.into_body().into_reader(), MAX_METADATA_BYTES, deadline)?;
    parse_release_json(&bytes, current_version).map_err(|_| FetchError::Network)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_shell_icon_cache_refresh_constants_and_desktop_launcher_do_not_panic() {
        use crate::self_update::Launcher;

        #[cfg(windows)]
        {
            assert_eq!(SHCNE_ASSOCCHANGED, 0x0800_0000);
            assert_eq!(SHCNF_IDLIST, 0x0000);
        }
        notify_windows_icon_cache_refresh();
        DesktopLauncher.notify_shell_icon_cache_refresh();
    }
}

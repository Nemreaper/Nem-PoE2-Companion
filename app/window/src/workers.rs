//! Background worker lifecycle coordination (`LogTailer` + `LanNode`) ensuring
//! deterministic shutdown and thread joining strictly before Option A1 binary
//! swap, plus clean restart on rolled-back update failure.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::Duration;

use eframe::egui;
use nem_poe2_core::{DEFAULT_TAIL_POLL_INTERVAL, LogEvent, LogTailer, TailerEvent};
use nem_poe2_lan::{LanCommand, LanConfig, LanEvent, LanHandle, LanNode};

/// Running read-only `Client.txt` tailer thread handle.
pub struct LogTailerWorker {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<TailerEvent>,
    handle: Option<JoinHandle<()>>,
}

impl LogTailerWorker {
    /// Seeds silently from the trailing `256 KiB` of `path` and spawns the live
    /// read-only tailer from the end of the last complete newline.
    pub fn spawn(path: PathBuf, poll_interval: Duration) -> (Self, Vec<LogEvent>, Option<String>) {
        let (worker, seed_events, _end_offset, err) =
            Self::spawn_with_watermark(path, poll_interval, None);
        (worker, seed_events, err)
    }

    /// Seeds silently from `watermark_offset` (or the trailing `256 KiB` when
    /// `None` / truncated) and spawns the live read-only tailer delivering
    /// consume-time byte offsets on each [`TailerEvent`].
    pub fn spawn_with_watermark(
        path: PathBuf,
        poll_interval: Duration,
        watermark_offset: Option<u64>,
    ) -> (Self, Vec<LogEvent>, Option<u64>, Option<String>) {
        let (seed_events, start_offset, seeded_offset, seed_err) =
            match LogTailer::seed_from_watermark(&path, watermark_offset) {
                Ok((events, offset)) => (events, offset, Some(offset), None),
                Err(err) => (Vec::new(), 0, None, Some(err.to_string())),
            };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let handle = LogTailer::spawn_with_offsets(
            path.clone(),
            start_offset,
            poll_interval,
            tx,
            Arc::clone(&stop),
        );
        (
            Self {
                path,
                stop,
                rx,
                handle: Some(handle),
            },
            seed_events,
            seeded_offset,
            seed_err,
        )
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn try_recv(&self) -> Option<LogEvent> {
        self.rx.try_recv().ok().map(|te| te.event)
    }

    pub fn try_recv_with_offset(&self) -> Option<TailerEvent> {
        self.rx.try_recv().ok()
    }

    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    /// Signals stop and joins the `nem-log-tailer` thread synchronously.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for LogTailerWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Owns all non-updater background workers (`LogTailer` + `LanNode`) so
/// `release_background_workers()` and `restart_background_workers()` execute
/// cleanly in deterministic order.
pub struct BackgroundWorkers {
    tailer: Option<LogTailerWorker>,
    lan: Option<LanHandle>,
    ctx: egui::Context,
    tail_poll_interval: Duration,
    lan_config_template: LanConfig,
    live_lan_display_name: String,
}

impl BackgroundWorkers {
    /// Spawns the read-only `LogTailer` (when `client_log_path` is set) and an
    /// idle `LanNode` actor (zero sockets bound until Host/Join is requested).
    pub fn spawn(
        ctx: egui::Context,
        client_log_path: Option<PathBuf>,
        lan_config: LanConfig,
        tail_poll_interval: Duration,
    ) -> (Self, Vec<LogEvent>, Vec<String>) {
        let (workers, seed_events, _end_offset, warnings) =
            Self::spawn_with_watermark(ctx, client_log_path, None, lan_config, tail_poll_interval);
        (workers, seed_events, warnings)
    }

    /// Spawns `LogTailer` resuming from a persisted `watermark_offset` (so
    /// previously processed `Client.txt` lines are never replayed on restart)
    /// and returns the new complete-line byte offset alongside seed events.
    pub fn spawn_with_watermark(
        ctx: egui::Context,
        client_log_path: Option<PathBuf>,
        watermark_offset: Option<u64>,
        lan_config: LanConfig,
        tail_poll_interval: Duration,
    ) -> (Self, Vec<LogEvent>, Option<u64>, Vec<String>) {
        let mut seed_events = Vec::new();
        let mut seed_end_offset = None;
        let mut warnings = Vec::new();

        let tailer = client_log_path.map(|path| {
            let (worker, events, end_offset, err) =
                LogTailerWorker::spawn_with_watermark(path, tail_poll_interval, watermark_offset);
            seed_events = events;
            seed_end_offset = end_offset;
            if let Some(msg) = err {
                warnings.push(format!("Client.txt seed warning: {msg}"));
            }
            worker
        });

        let wake_ctx = ctx.clone();
        let lan = match LanNode::spawn(
            lan_config.clone(),
            Box::new(move || {
                wake_ctx.request_repaint();
            }),
        ) {
            Ok(handle) => Some(handle),
            Err(err) => {
                warnings.push(format!("Could not start LAN actor: {err}"));
                None
            }
        };

        let live_lan_display_name = if lan.is_some() {
            lan_config.display_name.clone()
        } else {
            String::new()
        };

        (
            Self {
                tailer,
                lan,
                ctx,
                tail_poll_interval,
                lan_config_template: lan_config,
                live_lan_display_name,
            },
            seed_events,
            seed_end_offset,
            warnings,
        )
    }

    pub fn default_poll_interval() -> Duration {
        DEFAULT_TAIL_POLL_INTERVAL
    }

    pub fn is_tailer_running(&self) -> bool {
        self.tailer
            .as_ref()
            .is_some_and(LogTailerWorker::is_running)
    }

    pub fn is_lan_running(&self) -> bool {
        self.lan.is_some()
    }

    pub fn tailer_path(&self) -> Option<&PathBuf> {
        self.tailer.as_ref().map(LogTailerWorker::path)
    }

    pub fn poll_log_event(&self) -> Option<LogEvent> {
        self.tailer.as_ref()?.try_recv()
    }

    pub fn poll_tailer_event(&self) -> Option<TailerEvent> {
        self.tailer.as_ref()?.try_recv_with_offset()
    }

    pub fn poll_lan_event(&self) -> Option<LanEvent> {
        self.lan.as_ref()?.try_recv()
    }

    pub fn send_lan(&self, cmd: LanCommand) -> Result<(), String> {
        match &self.lan {
            Some(handle) => handle.send(cmd).map_err(|err| err.to_string()),
            None => Err("LAN actor is not running".to_string()),
        }
    }

    /// Updates `Client.txt` path and restarts only the read-only `LogTailer`.
    pub fn restart_tailer(&mut self, new_path: Option<PathBuf>) -> (Vec<LogEvent>, Option<String>) {
        let (events, _end_offset, err) = self.restart_tailer_with_offset(new_path);
        (events, err)
    }

    /// Updates `Client.txt` path, restarts only the read-only `LogTailer`, and
    /// returns the exact seeded complete-line byte offset.
    pub fn restart_tailer_with_offset(
        &mut self,
        new_path: Option<PathBuf>,
    ) -> (Vec<LogEvent>, Option<u64>, Option<String>) {
        if let Some(prev) = self.tailer.take() {
            prev.shutdown();
        }
        match new_path {
            Some(path) => {
                let (worker, seed_events, end_offset, err) =
                    LogTailerWorker::spawn_with_watermark(path, self.tail_poll_interval, None);
                self.tailer = Some(worker);
                (seed_events, end_offset, err)
            }
            None => (Vec::new(), None, None),
        }
    }

    /// Returns `true` when `lan_config_template.display_name` was updated while
    /// the `LanNode` actor was active and has not yet respawned (`v0.3.0 R2`).
    pub fn has_pending_lan_name_restart(&self) -> bool {
        self.lan.is_some() && self.live_lan_display_name != self.lan_config_template.display_name
    }

    /// Respawns the `LanNode` actor with the latest `lan_config_template` when a
    /// deferred display-name change is pending (`v0.3.0 R2`). Returns `Ok(true)`
    /// if the actor was restarted, `Ok(false)` if already up-to-date.
    pub fn flush_pending_lan_name_restart(&mut self) -> Result<bool, String> {
        if !self.has_pending_lan_name_restart() {
            return Ok(false);
        }
        let ctx = self.ctx.clone();
        let display_name = self.lan_config_template.display_name.clone();
        let poe2_dir = self.lan_config_template.poe2_user_dir.clone();
        if let Some(err) = self.restart_lan(&ctx, display_name, poe2_dir) {
            return Err(err);
        }
        Ok(true)
    }

    /// Updates `display_name` in the LAN config template immediately (`v0.3.0 F3`).
    ///
    /// When the LAN node is idle (`!is_active`), restarts the actor right away so
    /// subsequent LAN discovery advertises the new display name without an app
    /// restart, returning `Ok(true)`. When actively hosting or connected, updates
    /// only the template so the live session is not interrupted, returning `Ok(false)`.
    pub fn update_lan_display_name(
        &mut self,
        ctx: &egui::Context,
        display_name: String,
        is_active: bool,
    ) -> Result<bool, String> {
        self.ctx = ctx.clone();
        if self.lan_config_template.display_name == display_name
            && self.live_lan_display_name == display_name
        {
            return Ok(!is_active);
        }
        self.lan_config_template.display_name = display_name.clone();
        if is_active {
            return Ok(false);
        }
        let poe2_dir = self.lan_config_template.poe2_user_dir.clone();
        if let Some(err) = self.restart_lan(ctx, display_name, poe2_dir) {
            return Err(err);
        }
        Ok(true)
    }

    /// Updates `poe2_user_dir` and display name in the LAN config template and
    /// restarts an idle `LanNode`.
    pub fn restart_lan(
        &mut self,
        ctx: &egui::Context,
        display_name: String,
        poe2_user_dir: PathBuf,
    ) -> Option<String> {
        self.ctx = ctx.clone();
        if let Some(prev) = self.lan.take() {
            prev.shutdown();
        }
        self.lan_config_template.display_name = display_name;
        self.lan_config_template.poe2_user_dir = poe2_user_dir;
        let wake_ctx = ctx.clone();
        match LanNode::spawn(
            self.lan_config_template.clone(),
            Box::new(move || {
                wake_ctx.request_repaint();
            }),
        ) {
            Ok(handle) => {
                self.live_lan_display_name = self.lan_config_template.display_name.clone();
                self.lan = Some(handle);
                None
            }
            Err(err) => {
                self.live_lan_display_name.clear();
                Some(format!("Could not restart LAN actor: {err}"))
            }
        }
    }

    /// Stops and joins `LogTailer` and calls `LanHandle::shutdown()` strictly
    /// before Option A1 binary swap.
    pub fn release_all(&mut self) {
        if let Some(tailer) = self.tailer.take() {
            tailer.shutdown();
        }
        if let Some(lan) = self.lan.take() {
            lan.shutdown();
        }
        self.live_lan_display_name.clear();
    }

    /// Restarts `LogTailer` (when a path is configured) and an idle `LanNode`
    /// after a rolled-back update swap/spawn failure.
    pub fn restart_all(
        &mut self,
        ctx: &egui::Context,
        client_log_path: Option<PathBuf>,
    ) -> Vec<String> {
        self.restart_all_with_watermark(ctx, client_log_path, None)
    }

    /// Restarts `LogTailer` resuming from `watermark_offset` and an idle
    /// `LanNode` after a rolled-back update swap/spawn failure.
    pub fn restart_all_with_watermark(
        &mut self,
        ctx: &egui::Context,
        client_log_path: Option<PathBuf>,
        watermark_offset: Option<u64>,
    ) -> Vec<String> {
        self.ctx = ctx.clone();
        self.release_all();
        let mut warnings = Vec::new();
        if let Some(path) = client_log_path {
            let (worker, _seed, _off, err) = LogTailerWorker::spawn_with_watermark(
                path,
                self.tail_poll_interval,
                watermark_offset,
            );
            self.tailer = Some(worker);
            if let Some(msg) = err {
                warnings.push(format!("Client.txt restart warning: {msg}"));
            }
        }
        let wake_ctx = ctx.clone();
        match LanNode::spawn(
            self.lan_config_template.clone(),
            Box::new(move || {
                wake_ctx.request_repaint();
            }),
        ) {
            Ok(handle) => {
                self.live_lan_display_name = self.lan_config_template.display_name.clone();
                self.lan = Some(handle);
            }
            Err(err) => {
                self.live_lan_display_name.clear();
                warnings.push(format!("Could not restart LAN actor: {err}"));
            }
        }
        warnings
    }
}

impl Drop for BackgroundWorkers {
    fn drop(&mut self) {
        self.release_all();
    }
}

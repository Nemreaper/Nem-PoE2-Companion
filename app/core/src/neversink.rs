//! Strictly user-initiated NeverSink official PoE 2 loot filter preset
//! quick-deploy (`NeverSinkDev/NeverSink-Filter-for-PoE2`, MIT).
//!
//! Security & GGG ToS invariants:
//! - Zero background polling: network requests execute ONLY on explicit user
//!   click (`Deploy Filter`).
//! - Pure read-only HTTPS GET against `api.github.com` and
//!   `raw.githubusercontent.com` only (manual redirect hop allowlist, no
//!   userinfo, no custom ports, no IP literals).
//! - Hard `<= 2 MiB` streaming download cap enforced while reading response
//!   bytes (never buffers unbounded payloads).
//! - Strict UTF-8 + official NeverSink header (`NeverSink` + `VERSION:`)
//!   validation BEFORE caching or writing to disk.
//! - Rejects path traversal (`..`, separators) and any target inside
//!   `OnlineFilters\`.
//! - Atomic `.bak`-backed deployment via [`crate::storage::atomic_write_with_backup`].

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::storage::atomic_write_with_backup;

/// Official NeverSink PoE 2 GitHub repository URL (MIT License).
pub const NEVERSINK_REPO_URL: &str = "https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2";

/// Official FilterBlade PoE 2 customizer URL.
pub const FILTERBLADE_POE2_URL: &str = "https://www.filterblade.xyz/?game=Poe2";

/// GitHub Releases latest endpoint for NeverSink PoE 2.
pub const NEVERSINK_LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/NeverSinkDev/NeverSink-Filter-for-PoE2/releases/latest";

/// GitHub Tags fallback endpoint for NeverSink PoE 2.
pub const NEVERSINK_TAGS_API_URL: &str =
    "https://api.github.com/repos/NeverSinkDev/NeverSink-Filter-for-PoE2/tags?per_page=10";

/// Hard upper bound (`2 MiB`) enforced while streaming any downloaded `.filter` preset.
pub const NEVERSINK_MAX_FILTER_BYTES: usize = 2 * 1024 * 1024;

/// Hard upper bound (`128 KiB`) enforced while reading GitHub release/tag metadata JSON.
pub const NEVERSINK_MAX_METADATA_BYTES: usize = 128 * 1024;

/// Subdirectory inside `AppPaths::data_dir` storing verified NeverSink cache files & ETags.
pub const NEVERSINK_CACHE_DIRNAME: &str = "neversink-cache";

/// User-Agent sent on user-initiated NeverSink GitHub requests.
pub const NEVERSINK_USER_AGENT: &str = concat!("Nem-PoE2-Companion/", env!("CARGO_PKG_VERSION"));

const ALLOWED_HOSTS: &[&str] = &["api.github.com", "raw.githubusercontent.com"];
const MAX_REDIRECT_HOPS: usize = 5;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const PER_READ_TIMEOUT: Duration = Duration::from_secs(3);
const CACHE_META_FILENAME: &str = "meta.json";

/// Official NeverSink PoE 2 strictness tiers exposed in the Quick-Deploy bar.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
pub enum NeverSinkStrictness {
    Regular,
    #[default]
    SemiStrict,
    Strict,
    VeryStrict,
    UberStrict,
}

impl NeverSinkStrictness {
    /// Ordered 5-tier strictness selector list.
    pub const ALL: [NeverSinkStrictness; 5] = [
        NeverSinkStrictness::Regular,
        NeverSinkStrictness::SemiStrict,
        NeverSinkStrictness::Strict,
        NeverSinkStrictness::VeryStrict,
        NeverSinkStrictness::UberStrict,
    ];

    /// Human-readable UI label matching the approved v0.4.0 design.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Regular => "Regular",
            Self::SemiStrict => "Semi-Strict",
            Self::Strict => "Strict",
            Self::VeryStrict => "Very Strict",
            Self::UberStrict => "Uber Strict",
        }
    }

    /// Official NeverSink tier code (`1-REGULAR` .. `5-UBER-STRICT`).
    #[must_use]
    pub const fn type_code(self) -> &'static str {
        match self {
            Self::Regular => "1-REGULAR",
            Self::SemiStrict => "2-SEMI-STRICT",
            Self::Strict => "3-STRICT",
            Self::VeryStrict => "4-VERY-STRICT",
            Self::UberStrict => "5-UBER-STRICT",
        }
    }

    /// Exact official filename at the root of `NeverSinkDev/NeverSink-Filter-for-PoE2`.
    #[must_use]
    pub const fn filename(self) -> &'static str {
        match self {
            Self::Regular => "NeverSink's filter 2 - 1-REGULAR.filter",
            Self::SemiStrict => "NeverSink's filter 2 - 2-SEMI-STRICT.filter",
            Self::Strict => "NeverSink's filter 2 - 3-STRICT.filter",
            Self::VeryStrict => "NeverSink's filter 2 - 4-VERY-STRICT.filter",
            Self::UberStrict => "NeverSink's filter 2 - 5-UBER-STRICT.filter",
        }
    }

    /// RFC 3986 percent-encoded filename for raw GitHub URLs (`'` -> `%27`, space -> `%20`).
    #[must_use]
    pub fn encoded_filename(self) -> String {
        percent_encode_path_segment(self.filename())
    }

    /// Builds the pinned tagged `raw.githubusercontent.com` download URL for `tag`.
    pub fn raw_download_url(self, tag: &str) -> Result<String, NeverSinkError> {
        let clean_tag = validate_release_tag(tag)?;
        Ok(format!(
            "https://raw.githubusercontent.com/NeverSinkDev/NeverSink-Filter-for-PoE2/{clean_tag}/{}",
            self.encoded_filename()
        ))
    }
}

/// Persisted summary of the last NeverSink preset deployed by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployedFilterInfo {
    pub strictness: NeverSinkStrictness,
    pub tag: String,
    pub filter_version: String,
    pub filename: String,
    pub sha256_hex: String,
    pub deployed_at_ms: u64,
    #[serde(default)]
    pub from_offline_cache: bool,
}

/// Receipt returned after validating and atomically deploying a NeverSink `.filter`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeverSinkDeployReceipt {
    pub strictness: NeverSinkStrictness,
    pub tag: String,
    pub filter_version: String,
    pub filename: String,
    pub deployed_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub sha256_hex: String,
    pub bytes_len: usize,
    pub from_offline_cache: bool,
    pub reused_cache_via_etag: bool,
}

/// Validated metadata extracted from a NeverSink PoE 2 `.filter` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedFilterPayload {
    pub filter_version: String,
    pub sha256_hex: String,
}

/// Errors returned by NeverSink download, validation, or deployment.
#[derive(Debug, Error)]
pub enum NeverSinkError {
    #[error("disallowed NeverSink URL: {0}")]
    InvalidUrl(String),
    #[error("invalid NeverSink release tag '{0}'")]
    InvalidTag(String),
    #[error("unsafe filter filename '{0}'")]
    UnsafeFilename(String),
    #[error("refusing to deploy filter into PoE 2 OnlineFilters directory: {0}")]
    OnlineFiltersForbidden(PathBuf),
    #[error("downloaded payload exceeded {max_bytes} byte limit")]
    PayloadTooLarge { max_bytes: usize },
    #[error("invalid NeverSink filter payload: {0}")]
    InvalidFilterContent(String),
    #[error("network request failed: {0}")]
    Network(String),
    #[error("GitHub metadata error: {0}")]
    Metadata(String),
    #[error("filesystem I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Outcome of a single conditional HTTP GET request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpGetOutcome {
    Ok {
        bytes: Vec<u8>,
        etag: Option<String>,
    },
    NotModified,
}

/// Injectable HTTP GET transport enabling deterministic offline unit tests.
pub trait NeverSinkTransport {
    fn get_bytes(
        &self,
        url: &str,
        etag: Option<&str>,
        accept_github_json: bool,
        max_bytes: usize,
    ) -> Result<HttpGetOutcome, NeverSinkError>;
}

/// Production pure-Rust TLS HTTP transport (`ureq` + `rustls` + `ring` + `webpki-roots`).
#[derive(Debug, Clone)]
pub struct UreqNeverSinkTransport {
    user_agent: String,
}

impl Default for UreqNeverSinkTransport {
    fn default() -> Self {
        Self::new(NEVERSINK_USER_AGENT.to_string())
    }
}

impl UreqNeverSinkTransport {
    #[must_use]
    pub fn new(user_agent: String) -> Self {
        Self { user_agent }
    }

    fn build_agent(&self) -> ureq::Agent {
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
            .timeout_recv_response(Some(REQUEST_TIMEOUT))
            .timeout_per_read(Some(PER_READ_TIMEOUT))
            .timeout_recv_body(Some(REQUEST_TIMEOUT))
            .build()
            .into()
    }
}

impl NeverSinkTransport for UreqNeverSinkTransport {
    fn get_bytes(
        &self,
        initial_url: &str,
        etag: Option<&str>,
        accept_github_json: bool,
        max_bytes: usize,
    ) -> Result<HttpGetOutcome, NeverSinkError> {
        let agent = self.build_agent();
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let mut current = validate_neversink_url(initial_url)?;

        for hop in 0..=MAX_REDIRECT_HOPS {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NeverSinkError::Network("request timed out".to_string()));
            }
            let mut req = agent
                .get(current.as_str())
                .header("User-Agent", &self.user_agent)
                .config()
                .timeout_per_call(Some(remaining))
                .build();
            if accept_github_json && current.host_str() == Some("api.github.com") {
                req = req.header("Accept", "application/vnd.github+json");
            }
            if let Some(tag) = etag.map(str::trim).filter(|s| !s.is_empty()) {
                req = req.header("If-None-Match", tag);
            }
            let resp = req
                .call()
                .map_err(|e| NeverSinkError::Network(e.to_string()))?;
            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        NeverSinkError::Network("redirect missing Location header".to_string())
                    })?;
                if hop >= MAX_REDIRECT_HOPS {
                    return Err(NeverSinkError::Network(
                        "exceeded maximum redirect hops".to_string(),
                    ));
                }
                current = resolve_neversink_redirect(&current, loc)?;
                continue;
            }
            if status == 304 {
                return Ok(HttpGetOutcome::NotModified);
            }
            if status == 200 {
                let resp_etag = resp
                    .headers()
                    .get("etag")
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let bytes =
                    read_bounded_stream(resp.into_body().into_reader(), max_bytes, deadline)?;
                return Ok(HttpGetOutcome::Ok {
                    bytes,
                    etag: resp_etag,
                });
            }
            return Err(NeverSinkError::Network(format!("HTTP status {status}")));
        }
        Err(NeverSinkError::Network(
            "exceeded maximum redirect hops".to_string(),
        ))
    }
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

/// Reads from `reader` in 8 KiB chunks while strictly enforcing `max_bytes`
/// BEFORE buffering additional data.
pub fn read_bounded_stream<R: Read>(
    mut reader: R,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Vec<u8>, NeverSinkError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8 * 1024];
    loop {
        if Instant::now() >= deadline {
            return Err(NeverSinkError::Network("read timed out".to_string()));
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(err) if is_retryable_read_timeout(&err) => {
                if Instant::now() >= deadline {
                    return Err(NeverSinkError::Network("read timed out".to_string()));
                }
                continue;
            }
            Err(err) => return Err(NeverSinkError::Network(err.to_string())),
        };
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > max_bytes {
            return Err(NeverSinkError::PayloadTooLarge { max_bytes });
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// Strictly validates that `raw` is an HTTPS URL on `api.github.com` or
/// `raw.githubusercontent.com` with no userinfo, no custom port, and no IP literal.
pub fn validate_neversink_url(raw: &str) -> Result<url::Url, NeverSinkError> {
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(NeverSinkError::InvalidUrl(
            "URL contains whitespace or control characters".to_string(),
        ));
    }
    let parsed = url::Url::parse(raw).map_err(|e| NeverSinkError::InvalidUrl(e.to_string()))?;
    if parsed.scheme() != "https" {
        return Err(NeverSinkError::InvalidUrl(format!(
            "disallowed scheme '{}'",
            parsed.scheme()
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(NeverSinkError::InvalidUrl(
            "URL userinfo is not allowed".to_string(),
        ));
    }
    if parsed.port().is_some() {
        return Err(NeverSinkError::InvalidUrl(
            "non-default port is not allowed".to_string(),
        ));
    }
    match parsed.host() {
        Some(url::Host::Domain(host)) => {
            let lower = host.to_ascii_lowercase();
            if ALLOWED_HOSTS.contains(&lower.as_str()) {
                Ok(parsed)
            } else {
                Err(NeverSinkError::InvalidUrl(format!(
                    "host '{lower}' is not in NeverSink allowlist"
                )))
            }
        }
        Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)) => Err(NeverSinkError::InvalidUrl(
            "IP literal hosts are not allowed".to_string(),
        )),
        None => Err(NeverSinkError::InvalidUrl("URL missing host".to_string())),
    }
}

/// Resolves an HTTP redirect `Location` relative to `current` and strictly
/// validates the target against the HTTPS GitHub/raw NeverSink host allowlist.
pub fn resolve_neversink_redirect(
    current: &url::Url,
    location: &str,
) -> Result<url::Url, NeverSinkError> {
    let trimmed = location.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(NeverSinkError::InvalidUrl(
            "redirect Location is empty or contains whitespace/control characters".to_string(),
        ));
    }
    let next = current
        .join(trimmed)
        .map_err(|e| NeverSinkError::InvalidUrl(e.to_string()))?;
    validate_neversink_url(next.as_str())
}

/// Validates a GitHub release/tag name as a safe single path segment.
pub fn validate_release_tag(raw: &str) -> Result<&str, NeverSinkError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(NeverSinkError::InvalidTag(raw.to_string()));
    }
    Ok(trimmed)
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
    let cleaned = stem.trim_end_matches([' ', '.']).to_ascii_uppercase();
    matches!(
        cleaned.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validates a `.filter` filename against path traversal, separators, colons,
/// ASCII control characters, and Windows reserved device names (`v0.4.0 F10`).
pub fn validate_filter_filename(filename: &str) -> Result<(), NeverSinkError> {
    if filename.is_empty()
        || filename.contains("..")
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains(':')
        || filename.bytes().any(|b| b < 0x20 || b == 0x7F)
        || !filename.ends_with(".filter")
    {
        return Err(NeverSinkError::UnsafeFilename(filename.to_string()));
    }
    let stem = filename.split('.').next().unwrap_or("");
    if stem.trim().is_empty() || is_windows_reserved_device_name(stem) {
        return Err(NeverSinkError::UnsafeFilename(filename.to_string()));
    }
    Ok(())
}

fn path_contains_online_filters_component(path: &Path) -> bool {
    for comp in path.components() {
        if let Component::Normal(seg) = comp {
            let trimmed = seg.to_string_lossy();
            let normalized = trimmed.trim_end_matches(['.', ' ']);
            if normalized.eq_ignore_ascii_case("OnlineFilters") {
                return true;
            }
        }
    }
    false
}

/// Validates that `poe2_user_dir` (both raw and canonicalized where existing)
/// is NOT `OnlineFilters` (including trailing-dot/space Windows variants and
/// symlinks/directory junctions) or any descendant of it (`v0.4.0 F2`).
pub fn validate_deploy_directory(poe2_user_dir: &Path) -> Result<(), NeverSinkError> {
    if path_contains_online_filters_component(poe2_user_dir) {
        return Err(NeverSinkError::OnlineFiltersForbidden(
            poe2_user_dir.to_path_buf(),
        ));
    }
    // Walk up to the nearest existing ancestor and canonicalize it so junctions
    // or symlinks pointing into `OnlineFilters` are rejected even before dir creation.
    let mut probe = Some(poe2_user_dir);
    while let Some(dir) = probe {
        if dir.exists() {
            if let Ok(canon) = fs::canonicalize(dir)
                && path_contains_online_filters_component(&canon)
            {
                return Err(NeverSinkError::OnlineFiltersForbidden(canon));
            }
            break;
        }
        probe = dir.parent();
    }
    Ok(())
}

/// Strictly validates downloaded `.filter` bytes BEFORE caching or writing:
/// - Non-empty and `<= NEVERSINK_MAX_FILTER_BYTES` (2 MiB)
/// - Valid UTF-8 text
/// - Rejects HTML error pages
/// - Contains official NeverSink marker (`NeverSink`) AND `# VERSION:` header line
pub fn validate_neversink_filter_bytes(
    bytes: &[u8],
) -> Result<ValidatedFilterPayload, NeverSinkError> {
    if bytes.is_empty() {
        return Err(NeverSinkError::InvalidFilterContent(
            "downloaded filter is empty".to_string(),
        ));
    }
    if bytes.len() > NEVERSINK_MAX_FILTER_BYTES {
        return Err(NeverSinkError::PayloadTooLarge {
            max_bytes: NEVERSINK_MAX_FILTER_BYTES,
        });
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| NeverSinkError::InvalidFilterContent("filter is not valid UTF-8".into()))?;
    let trimmed_start = text.trim_start_matches('\u{feff}').trim_start();
    let lower_head: String = trimmed_start
        .chars()
        .take(256)
        .collect::<String>()
        .to_ascii_lowercase();
    if lower_head.starts_with("<!doctype")
        || lower_head.starts_with("<html")
        || lower_head.contains("<head>")
        || lower_head.contains("<body")
    {
        return Err(NeverSinkError::InvalidFilterContent(
            "received HTML page instead of a NeverSink .filter file".to_string(),
        ));
    }

    let mut saw_neversink = false;
    let mut version: Option<String> = None;
    for line in trimmed_start.lines().take(80) {
        if line.contains("NeverSink") {
            saw_neversink = true;
        }
        let cleaned = line.trim().trim_start_matches('#').trim();
        if let Some(rest) = cleaned.strip_prefix("VERSION:") {
            let v = rest.trim();
            if !v.is_empty() && v.len() <= 64 {
                version = Some(v.to_string());
            }
        }
    }

    if !saw_neversink {
        return Err(NeverSinkError::InvalidFilterContent(
            "missing official NeverSink header marker".to_string(),
        ));
    }
    let Some(filter_version) = version else {
        return Err(NeverSinkError::InvalidFilterContent(
            "missing VERSION: header line".to_string(),
        ));
    };

    Ok(ValidatedFilterPayload {
        filter_version,
        sha256_hex: sha256_hex(bytes),
    })
}

/// Computes lowercase 64-char SHA-256 hex digest.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn percent_encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len() + 16);
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct NeverSinkCacheMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    release_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latest_tag: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    presets: BTreeMap<String, CachedPresetEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedPresetEntry {
    tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    filter_version: String,
    sha256_hex: String,
    filename: String,
}

#[derive(Deserialize)]
struct GhLatestRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Deserialize)]
struct GhTagEntry {
    name: String,
}

/// Parses a GitHub `/releases/latest` JSON payload into a validated tag name.
pub fn parse_latest_release_tag(bytes: &[u8]) -> Result<String, NeverSinkError> {
    let rel: GhLatestRelease =
        serde_json::from_slice(bytes).map_err(|e| NeverSinkError::Metadata(e.to_string()))?;
    if rel.draft || rel.prerelease {
        return Err(NeverSinkError::Metadata(
            "latest release is marked draft or prerelease".to_string(),
        ));
    }
    Ok(validate_release_tag(&rel.tag_name)?.to_string())
}

/// Parses a GitHub `/tags` JSON array into the first validated tag name.
pub fn parse_tags_fallback_tag(bytes: &[u8]) -> Result<String, NeverSinkError> {
    let tags: Vec<GhTagEntry> =
        serde_json::from_slice(bytes).map_err(|e| NeverSinkError::Metadata(e.to_string()))?;
    for entry in tags {
        if let Ok(valid) = validate_release_tag(&entry.name) {
            return Ok(valid.to_string());
        }
    }
    Err(NeverSinkError::Metadata(
        "no valid NeverSink tags found in GitHub /tags response".to_string(),
    ))
}

fn cache_dir_for(data_dir: &Path) -> PathBuf {
    data_dir.join(NEVERSINK_CACHE_DIRNAME)
}

fn load_cache_meta(cache_dir: &Path) -> NeverSinkCacheMeta {
    let path = cache_dir.join(CACHE_META_FILENAME);
    let Ok(bytes) = fs::read(path) else {
        return NeverSinkCacheMeta::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_cache_meta(cache_dir: &Path, meta: &NeverSinkCacheMeta) -> Result<(), NeverSinkError> {
    fs::create_dir_all(cache_dir).map_err(|source| NeverSinkError::Io {
        path: cache_dir.to_path_buf(),
        source,
    })?;
    let bytes =
        serde_json::to_vec_pretty(meta).map_err(|e| NeverSinkError::Metadata(e.to_string()))?;
    let meta_path = cache_dir.join(CACHE_META_FILENAME);
    let tmp_path = cache_dir.join(format!("{CACHE_META_FILENAME}.tmp.{}", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut f = fs::File::create(&tmp_path)?;
        io::Write::write_all(&mut f, &bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(NeverSinkError::Io {
            path: tmp_path,
            source,
        });
    }
    fs::rename(&tmp_path, &meta_path).map_err(|source| NeverSinkError::Io {
        path: meta_path,
        source,
    })?;
    Ok(())
}

fn read_verified_cached_preset(
    cache_dir: &Path,
    strictness: NeverSinkStrictness,
    meta: &NeverSinkCacheMeta,
) -> Option<(Vec<u8>, ValidatedFilterPayload, CachedPresetEntry)> {
    let entry = meta.presets.get(strictness.type_code())?.clone();
    if validate_filter_filename(&entry.filename).is_err() {
        return None;
    }
    let cached_path = cache_dir.join(&entry.filename);
    let bytes = fs::read(cached_path).ok()?;
    let validated = validate_neversink_filter_bytes(&bytes).ok()?;
    // Integrity check (`v0.4.0 F5`): reject corrupt or tampered cache files.
    if !validated.sha256_hex.eq_ignore_ascii_case(&entry.sha256_hex) {
        return None;
    }
    Some((bytes, validated, entry))
}

fn resolve_latest_tag_online(
    transport: &dyn NeverSinkTransport,
    meta: &mut NeverSinkCacheMeta,
) -> Result<String, NeverSinkError> {
    match transport.get_bytes(
        NEVERSINK_LATEST_RELEASE_API_URL,
        meta.release_etag.as_deref(),
        true,
        NEVERSINK_MAX_METADATA_BYTES,
    ) {
        Ok(HttpGetOutcome::NotModified) => {
            if let Some(tag) = meta.latest_tag.clone()
                && validate_release_tag(&tag).is_ok()
            {
                return Ok(tag);
            }
        }
        Ok(HttpGetOutcome::Ok { bytes, etag }) => {
            if let Ok(tag) = parse_latest_release_tag(&bytes) {
                meta.latest_tag = Some(tag.clone());
                if etag.is_some() {
                    meta.release_etag = etag;
                }
                return Ok(tag);
            }
        }
        Err(_) => {}
    }

    // Fallback cleanly to /tags when /releases/latest fails, is 404, or returns draft/prerelease.
    match transport.get_bytes(
        NEVERSINK_TAGS_API_URL,
        None,
        true,
        NEVERSINK_MAX_METADATA_BYTES,
    )? {
        HttpGetOutcome::Ok { bytes, .. } => {
            let tag = parse_tags_fallback_tag(&bytes)?;
            meta.latest_tag = Some(tag.clone());
            Ok(tag)
        }
        HttpGetOutcome::NotModified => meta
            .latest_tag
            .clone()
            .ok_or_else(|| NeverSinkError::Metadata("tags returned 304 without cache".to_string())),
    }
}

/// User-initiated NeverSink official PoE 2 filter deploy with injectable HTTP transport.
///
/// 1. Validates target directory (rejects `OnlineFilters\`) and filename.
/// 2. Resolves latest release tag (with `/tags` fallback & conditional `If-None-Match` ETag).
/// 3. Downloads or ETag-revalidates the pinned raw `.filter` preset (hard `<= 2 MiB` cap).
/// 4. Validates UTF-8 + `NeverSink` + `VERSION:` headers strictly BEFORE caching or deploying.
/// 5. Falls back cleanly to a verified cached `.filter` if network is temporarily unavailable.
/// 6. Deploys atomically via [`atomic_write_with_backup`] into `poe2_user_dir`.
pub fn deploy_neversink_filter_with(
    strictness: NeverSinkStrictness,
    data_dir: &Path,
    poe2_user_dir: &Path,
    transport: &dyn NeverSinkTransport,
) -> Result<NeverSinkDeployReceipt, NeverSinkError> {
    let filename = strictness.filename();
    validate_filter_filename(filename)?;
    validate_deploy_directory(poe2_user_dir)?;

    let cache_dir = cache_dir_for(data_dir);
    let mut meta = load_cache_meta(&cache_dir);
    let existing_cache = read_verified_cached_preset(&cache_dir, strictness, &meta);

    let (bytes, validated, tag, from_offline_cache, reused_cache_via_etag) =
        match resolve_latest_tag_online(transport, &mut meta) {
            Ok(resolved_tag) => {
                let raw_url = strictness.raw_download_url(&resolved_tag)?;
                let cached_for_tag = existing_cache
                    .as_ref()
                    .filter(|(_, _, entry)| entry.tag == resolved_tag);
                let conditional_etag = cached_for_tag.and_then(|(_, _, e)| e.etag.as_deref());

                match transport.get_bytes(
                    &raw_url,
                    conditional_etag,
                    false,
                    NEVERSINK_MAX_FILTER_BYTES,
                ) {
                    Ok(HttpGetOutcome::NotModified) => {
                        if let Some((cached_bytes, cached_val, _)) = existing_cache {
                            let _ = save_cache_meta(&cache_dir, &meta);
                            (cached_bytes, cached_val, resolved_tag, false, true)
                        } else {
                            return Err(NeverSinkError::Metadata(
                                "received 304 Not Modified without a verified cached filter"
                                    .to_string(),
                            ));
                        }
                    }
                    Ok(HttpGetOutcome::Ok {
                        bytes: downloaded,
                        etag: filter_etag,
                    }) => {
                        // Validate strictly BEFORE caching or deploying!
                        let validated = validate_neversink_filter_bytes(&downloaded)?;
                        fs::create_dir_all(&cache_dir).map_err(|source| NeverSinkError::Io {
                            path: cache_dir.clone(),
                            source,
                        })?;
                        let cache_file = cache_dir.join(filename);
                        atomic_write_with_backup(&cache_file, &downloaded).map_err(|source| {
                            NeverSinkError::Io {
                                path: cache_file,
                                source,
                            }
                        })?;
                        meta.presets.insert(
                            strictness.type_code().to_string(),
                            CachedPresetEntry {
                                tag: resolved_tag.clone(),
                                etag: filter_etag,
                                filter_version: validated.filter_version.clone(),
                                sha256_hex: validated.sha256_hex.clone(),
                                filename: filename.to_string(),
                            },
                        );
                        save_cache_meta(&cache_dir, &meta)?;
                        (downloaded, validated, resolved_tag, false, false)
                    }
                    Err(net_err) => {
                        if let Some((cached_bytes, cached_val, entry)) = existing_cache {
                            (cached_bytes, cached_val, entry.tag, true, false)
                        } else {
                            return Err(net_err);
                        }
                    }
                }
            }
            Err(net_err) => {
                if let Some((cached_bytes, cached_val, entry)) = existing_cache {
                    (cached_bytes, cached_val, entry.tag, true, false)
                } else {
                    return Err(net_err);
                }
            }
        };

    // Deploy atomically into poe2_user_dir (never OnlineFilters\, even via junction/symlink/trailing dot).
    fs::create_dir_all(poe2_user_dir).map_err(|source| NeverSinkError::Io {
        path: poe2_user_dir.to_path_buf(),
        source,
    })?;
    let canonical_dir = fs::canonicalize(poe2_user_dir).map_err(|source| NeverSinkError::Io {
        path: poe2_user_dir.to_path_buf(),
        source,
    })?;
    validate_deploy_directory(&canonical_dir)?;
    let target_path = poe2_user_dir.join(filename);
    let backup_path =
        atomic_write_with_backup(&target_path, &bytes).map_err(|source| NeverSinkError::Io {
            path: target_path.clone(),
            source,
        })?;

    Ok(NeverSinkDeployReceipt {
        strictness,
        tag,
        filter_version: validated.filter_version,
        filename: filename.to_string(),
        deployed_path: target_path,
        backup_path,
        sha256_hex: validated.sha256_hex,
        bytes_len: bytes.len(),
        from_offline_cache,
        reused_cache_via_etag,
    })
}

/// Production user-initiated NeverSink official PoE 2 filter deploy.
pub fn deploy_neversink_filter(
    strictness: NeverSinkStrictness,
    data_dir: &Path,
    poe2_user_dir: &Path,
) -> Result<NeverSinkDeployReceipt, NeverSinkError> {
    let transport = UreqNeverSinkTransport::default();
    deploy_neversink_filter_with(strictness, data_dir, poe2_user_dir, &transport)
}

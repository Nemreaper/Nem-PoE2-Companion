//! Strictly user-initiated Maxroll PoE 2 Planner & Build Guide JSON importer (`Track U1`).
//!
//! Security & GGG ToS invariants:
//! - **Strictly user-initiated:** Zero background network calls; executes ONLY when the
//!   user explicitly pastes a `https://maxroll.gg/poe2/planner/{id}` or
//!   `https://maxroll.gg/poe2/build-guides/{slug}` URL into `+ Import`.
//! - **Zero auth, zero `POESESSID`, zero GGG HTTP access:** Strict HTTPS allowlist limited
//!   to `maxroll.gg`, `planners.maxroll.gg`, and `assets-ng.maxroll.gg` (manual redirect
//!   hop allowlist, no userinfo, no custom ports, no IP literals).
//! - **Bounded streaming & caching hygiene:**
//!   - `<= 2 MiB` streaming cap on planner JSON & build-guide SSR HTML.
//!   - Profile responses cached on disk under `<data_dir>/maxroll-cache/` respecting
//!     `s-maxage=300` (minimum 300-second TTL).
//!   - Static `data.min.json` cached permanently by content hash (`max-age=31536000`) via
//!     [`load_or_fetch_maxroll_static_data_with`] without forcing a `26.2 MB` download on
//!     regular build imports.
//! - **Honors all `v0.5.0` domain invariants:**
//!   - `passives.variants[].history[]` -> exact click-by-click `skill_id` order.
//!   - `attributes{}` (`0=Str`, `1=Dex`, `2=Int`) -> strictly `ADR-0006` non-counted
//!     tooltip hints (`recommended_attribute_hints`), NEVER auto-counted into stat totals.
//!   - `skills.steps[]` -> leveling stages + gem links resolved via `gems_1_0.json.gz`.
//!   - `equipment.variants[]` -> `#1`–`#6` slot priorities & opt-in reference gear items
//!     with separate `implicit_mods`.
//!   - Act 2–4 `questMods` -> mapped into the Verified 6-Row Campaign Quest Choices.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use url::Url;

use crate::bonuses::{infer_act_from_bracket, quest_choice_option};
use crate::gear_paste::{EquippedItem, EquippedSlot, ItemDefenseStats, ItemRarity};
use crate::gem_catalog::load_embedded_gem_catalog;
use crate::importers::{
    canonical_ascendancy_name, derive_pob2_item_class, realistic_campaign_ascendancy_budget,
    realistic_campaign_main_passive_budget,
};
use crate::model::{
    AttributeChoice, BuildPack, BuildSource, GearSlot, GearSlotPriority, LevelBracket,
    PassiveTreeStep, SkillLink, SpiritGemEntry,
};
use crate::storage::atomic_write_with_backup;
use crate::tree_graph::load_embedded_tree;

/// Subdirectory inside `AppPaths::data_dir` storing Maxroll profile & static-data caches.
pub const MAXROLL_CACHE_DIRNAME: &str = "maxroll-cache";

/// Minimum profile cache TTL (`s-maxage=300` per `Maxroll-Schema-Spec.md`).
pub const MAXROLL_PROFILE_TTL_SECS: u64 = 300;

/// Hard upper bound (`2 MiB`) enforced while streaming planner JSON or build-guide SSR HTML.
pub const MAXROLL_MAX_PROFILE_BYTES: usize = 2 * 1024 * 1024;

/// Hard upper bound (`32 MiB`) enforced when fetching optional hash-pinned `data.min.json`.
pub const MAXROLL_MAX_STATIC_DATA_BYTES: usize = 32 * 1024 * 1024;

/// User-Agent sent on user-initiated Maxroll HTTPS requests.
pub const MAXROLL_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Nem-PoE2-Companion/",
    env!("CARGO_PKG_VERSION")
);

const ALLOWED_MAXROLL_HOSTS: &[&str] =
    &["maxroll.gg", "planners.maxroll.gg", "assets-ng.maxroll.gg"];
const MAX_REDIRECT_HOPS: usize = 5;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const PER_READ_TIMEOUT: Duration = Duration::from_secs(4);

/// Parsed, validated user-supplied Maxroll PoE 2 URL target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaxrollUrlKind {
    /// `https://maxroll.gg/poe2/planner/{profile_id}` (or direct `planners.maxroll.gg/profiles/load/poe2/{profile_id}`).
    Planner {
        profile_id: String,
        canonical_url: String,
        api_url: String,
    },
    /// `https://maxroll.gg/poe2/build-guides/{slug}`.
    BuildGuide { slug: String, canonical_url: String },
}

impl MaxrollUrlKind {
    pub fn canonical_url(&self) -> &str {
        match self {
            MaxrollUrlKind::Planner { canonical_url, .. } => canonical_url,
            MaxrollUrlKind::BuildGuide { canonical_url, .. } => canonical_url,
        }
    }

    pub fn fetch_url(&self) -> &str {
        match self {
            MaxrollUrlKind::Planner { api_url, .. } => api_url,
            MaxrollUrlKind::BuildGuide { canonical_url, .. } => canonical_url,
        }
    }

    fn cache_key(&self) -> String {
        match self {
            MaxrollUrlKind::Planner { profile_id, .. } => format!("planner_{profile_id}"),
            MaxrollUrlKind::BuildGuide { slug, .. } => format!("guide_{slug}"),
        }
    }
}

/// Raw response returned by [`MaxrollTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxrollHttpResponse {
    pub body: Vec<u8>,
    pub cache_control: Option<String>,
}

/// Receipt returned after user-initiated Maxroll URL import.
#[derive(Debug, Clone, PartialEq)]
pub struct MaxrollImportReceipt {
    pub pack: BuildPack,
    pub source_url: String,
    pub from_cache: bool,
    pub cache_ttl_secs: u64,
}

/// Result returned by [`load_or_fetch_maxroll_static_data_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxrollStaticDataReceipt {
    pub asset_hash: String,
    pub cache_path: PathBuf,
    pub bytes: Vec<u8>,
    pub from_cache: bool,
}

/// Errors returned during Maxroll URL validation, fetching, caching, or parsing.
#[derive(Debug, Error)]
pub enum MaxrollError {
    #[error("invalid or unsupported Maxroll PoE 2 URL: {0}")]
    InvalidUrl(String),
    #[error("disallowed Maxroll host or redirect target: {0}")]
    DisallowedHost(String),
    #[error("invalid static asset hash '{0}'")]
    InvalidAssetHash(String),
    #[error("response exceeded {max} byte cap")]
    PayloadTooLarge { max: usize },
    #[error("too many redirects (exceeded {max} hops)")]
    TooManyRedirects { max: usize },
    #[error("Maxroll network error: {0}")]
    Network(String),
    #[error("Maxroll JSON parse error: {0}")]
    InvalidJson(String),
    #[error("Maxroll build guide missing inline plannerProfile: {0}")]
    MissingRemixProfile(String),
    #[error("Maxroll profile contains no usable PoE 2 progression data: {0}")]
    EmptyProfile(String),
    #[error("cache I/O error: {0}")]
    Io(String),
}

/// Abstraction over HTTPS GET so tests run 100% offline with mocked fixtures.
pub trait MaxrollTransport {
    fn get_bytes(&self, url: &str, max_bytes: usize) -> Result<MaxrollHttpResponse, MaxrollError>;
}

/// Builds the `ureq 3.6` HTTPS agent with an explicit `rustls::crypto::ring`
/// provider and WebPKI root certificates (matching `neversink.rs`).
pub fn build_maxroll_http_agent() -> ureq::Agent {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls_cfg = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .tls_config(tls_cfg)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .timeout_recv_body(Some(PER_READ_TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false)
            .build(),
    )
}

/// Production `ureq 3.6` transport using rustls (`ring` provider) + WebPKI roots,
/// strict host allowlist on every redirect hop, and bounded streaming reads.
pub struct UreqMaxrollTransport;

impl MaxrollTransport for UreqMaxrollTransport {
    fn get_bytes(&self, url: &str, max_bytes: usize) -> Result<MaxrollHttpResponse, MaxrollError> {
        let mut current = validate_maxroll_fetch_url(url)?;
        let agent = build_maxroll_http_agent();

        let deadline = Instant::now() + REQUEST_TIMEOUT;
        for hop in 0..=MAX_REDIRECT_HOPS {
            let resp = agent
                .get(current.as_str())
                .header("User-Agent", MAXROLL_USER_AGENT)
                .header("Accept", "application/json, text/html;q=0.9, */*;q=0.1")
                .call()
                .map_err(|e| MaxrollError::Network(e.to_string()))?;

            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if hop == MAX_REDIRECT_HOPS {
                    return Err(MaxrollError::TooManyRedirects {
                        max: MAX_REDIRECT_HOPS,
                    });
                }
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        MaxrollError::Network(format!("HTTP {status} redirect without Location"))
                    })?;
                let next_url = current
                    .join(loc)
                    .map_err(|e| MaxrollError::DisallowedHost(e.to_string()))?;
                current = validate_maxroll_fetch_url(next_url.as_str())?;
                continue;
            }

            if status != 200 {
                return Err(MaxrollError::Network(format!(
                    "HTTP {status} from {}",
                    current.as_str()
                )));
            }

            let cache_control = resp
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let mut reader = resp.into_body().into_reader();
            let body = read_bounded_bytes(&mut reader, max_bytes, deadline)?;
            return Ok(MaxrollHttpResponse {
                body,
                cache_control,
            });
        }

        Err(MaxrollError::TooManyRedirects {
            max: MAX_REDIRECT_HOPS,
        })
    }
}

fn read_bounded_bytes<R: Read>(
    reader: &mut R,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Vec<u8>, MaxrollError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        if Instant::now() > deadline {
            return Err(MaxrollError::Network("request timed out".to_string()));
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| MaxrollError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > max_bytes {
            return Err(MaxrollError::PayloadTooLarge { max: max_bytes });
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// Validates any outbound Maxroll HTTPS fetch URL against the strict host
/// allowlist (`maxroll.gg`, `planners.maxroll.gg`, `assets-ng.maxroll.gg`).
pub fn validate_maxroll_fetch_url(raw: &str) -> Result<Url, MaxrollError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err(MaxrollError::InvalidUrl(
            "empty or control characters".into(),
        ));
    }
    let url = Url::parse(trimmed).map_err(|e| MaxrollError::InvalidUrl(e.to_string()))?;
    if url.scheme() != "https" {
        return Err(MaxrollError::DisallowedHost(format!(
            "HTTPS required (got '{}')",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(MaxrollError::DisallowedHost("userinfo is forbidden".into()));
    }
    if url.port().is_some() {
        return Err(MaxrollError::DisallowedHost(
            "custom ports are forbidden".into(),
        ));
    }
    let Some(host) = url.host_str() else {
        return Err(MaxrollError::DisallowedHost("missing host".into()));
    };
    if !ALLOWED_MAXROLL_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return Err(MaxrollError::DisallowedHost(format!(
            "host '{host}' is not in Maxroll allowlist"
        )));
    }
    Ok(url)
}

/// Parses and validates a user-pasted Maxroll PoE 2 Planner or Build Guide URL.
///
/// Accepted forms:
/// - `https://maxroll.gg/poe2/planner/{profileId}`
/// - `https://planners.maxroll.gg/profiles/load/poe2/{profileId}`
/// - `https://maxroll.gg/poe2/build-guides/{slug}`
pub fn parse_maxroll_poe2_url(raw: &str) -> Result<MaxrollUrlKind, MaxrollError> {
    let url = validate_maxroll_fetch_url(raw)?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();

    if host == "maxroll.gg" && segments.len() >= 3 && segments[0].eq_ignore_ascii_case("poe2") {
        if segments[1].eq_ignore_ascii_case("planner") {
            let id = segments[2];
            if !is_safe_slug(id, 64) {
                return Err(MaxrollError::InvalidUrl(format!(
                    "invalid planner profile ID '{id}'"
                )));
            }
            return Ok(MaxrollUrlKind::Planner {
                profile_id: id.to_string(),
                canonical_url: format!("https://maxroll.gg/poe2/planner/{id}"),
                api_url: format!("https://planners.maxroll.gg/profiles/load/poe2/{id}"),
            });
        }
        if segments[1].eq_ignore_ascii_case("build-guides") {
            let slug = segments[2];
            if !is_safe_slug(slug, 128) {
                return Err(MaxrollError::InvalidUrl(format!(
                    "invalid build-guide slug '{slug}'"
                )));
            }
            return Ok(MaxrollUrlKind::BuildGuide {
                slug: slug.to_string(),
                canonical_url: format!("https://maxroll.gg/poe2/build-guides/{slug}"),
            });
        }
    }

    if host == "planners.maxroll.gg"
        && segments.len() >= 4
        && segments[0].eq_ignore_ascii_case("profiles")
        && segments[1].eq_ignore_ascii_case("load")
        && segments[2].eq_ignore_ascii_case("poe2")
    {
        let id = segments[3];
        if !is_safe_slug(id, 64) {
            return Err(MaxrollError::InvalidUrl(format!(
                "invalid planner profile ID '{id}'"
            )));
        }
        return Ok(MaxrollUrlKind::Planner {
            profile_id: id.to_string(),
            canonical_url: format!("https://maxroll.gg/poe2/planner/{id}"),
            api_url: format!("https://planners.maxroll.gg/profiles/load/poe2/{id}"),
        });
    }

    Err(MaxrollError::InvalidUrl(
        "expected https://maxroll.gg/poe2/planner/<id> or https://maxroll.gg/poe2/build-guides/<slug>".into(),
    ))
}

fn is_safe_slug(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Parses `s-maxage=<secs>` (or `max-age=<secs>` fallback) from an HTTP
/// `Cache-Control` header, enforcing at least [`MAXROLL_PROFILE_TTL_SECS`] (`300s`).
pub fn parse_cache_control_ttl_secs(header: Option<&str>) -> u64 {
    let Some(raw) = header else {
        return MAXROLL_PROFILE_TTL_SECS;
    };
    let mut s_maxage: Option<u64> = None;
    let mut max_age: Option<u64> = None;
    for part in raw.split(',') {
        let trimmed = part.trim().to_ascii_lowercase();
        if let Some(val) = trimmed.strip_prefix("s-maxage=")
            && let Ok(n) = val.trim().parse::<u64>()
        {
            s_maxage = Some(n);
        } else if let Some(val) = trimmed.strip_prefix("max-age=")
            && let Ok(n) = val.trim().parse::<u64>()
        {
            max_age = Some(n);
        }
    }
    s_maxage
        .or(max_age)
        .unwrap_or(MAXROLL_PROFILE_TTL_SECS)
        .max(MAXROLL_PROFILE_TTL_SECS)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct MaxrollProfileCacheMeta {
    entries: BTreeMap<String, MaxrollProfileCacheEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MaxrollProfileCacheEntry {
    fetched_at_secs: u64,
    ttl_secs: u64,
    filename: String,
    source_url: String,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1)
}

/// Strictly user-initiated Maxroll URL import using production HTTPS transport
/// and disk caching under `<data_dir>/maxroll-cache/`.
pub fn import_maxroll_url(
    raw_url: &str,
    data_dir: &Path,
) -> Result<MaxrollImportReceipt, MaxrollError> {
    import_maxroll_url_with(raw_url, data_dir, &UreqMaxrollTransport, now_unix_secs())
}

/// Testable Maxroll URL importer with injected [`MaxrollTransport`] and clock
/// (`now_secs`), honoring `s-maxage=300` profile caching on disk inside `data_dir`.
pub fn import_maxroll_url_with<T: MaxrollTransport>(
    raw_url: &str,
    data_dir: &Path,
    transport: &T,
    now_secs: u64,
) -> Result<MaxrollImportReceipt, MaxrollError> {
    let kind = parse_maxroll_poe2_url(raw_url)?;
    let cache_dir = data_dir.join(MAXROLL_CACHE_DIRNAME).join("profiles");
    let meta_path = cache_dir.join("meta.json");
    let cache_key = kind.cache_key();

    let mut meta: MaxrollProfileCacheMeta = fs::read(&meta_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    // Serve fresh cached response within TTL (`s-maxage=300` minimum) without hitting network!
    if let Some(entry) = meta.entries.get(&cache_key)
        && now_secs.saturating_sub(entry.fetched_at_secs) < entry.ttl_secs
    {
        let cached_file = cache_dir.join(&entry.filename);
        if let Ok(bytes) = fs::read(&cached_file)
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            let pack = match &kind {
                MaxrollUrlKind::Planner { canonical_url, .. } => {
                    parse_maxroll_planner_json(text, Some(canonical_url))?
                }
                MaxrollUrlKind::BuildGuide { canonical_url, .. } => {
                    parse_maxroll_guide_html(text, Some(canonical_url))?
                }
            };
            return Ok(MaxrollImportReceipt {
                pack,
                source_url: kind.canonical_url().to_string(),
                from_cache: true,
                cache_ttl_secs: entry.ttl_secs,
            });
        }
    }

    // Fetch live from validated Maxroll endpoint.
    let resp = transport.get_bytes(kind.fetch_url(), MAXROLL_MAX_PROFILE_BYTES)?;
    let ttl_secs = parse_cache_control_ttl_secs(resp.cache_control.as_deref());
    let body_text = std::str::from_utf8(&resp.body)
        .map_err(|e| MaxrollError::InvalidJson(format!("non-UTF-8 response: {e}")))?;

    let pack = match &kind {
        MaxrollUrlKind::Planner { canonical_url, .. } => {
            parse_maxroll_planner_json(body_text, Some(canonical_url))?
        }
        MaxrollUrlKind::BuildGuide { canonical_url, .. } => {
            parse_maxroll_guide_html(body_text, Some(canonical_url))?
        }
    };

    // Persist validated response atomically into cache.
    fs::create_dir_all(&cache_dir).map_err(|e| MaxrollError::Io(e.to_string()))?;
    let ext = match &kind {
        MaxrollUrlKind::Planner { .. } => "json",
        MaxrollUrlKind::BuildGuide { .. } => "html",
    };
    let filename = format!("{cache_key}.{ext}");
    let target_file = cache_dir.join(&filename);
    atomic_write_with_backup(&target_file, &resp.body)
        .map_err(|e| MaxrollError::Io(e.to_string()))?;

    meta.entries.insert(
        cache_key,
        MaxrollProfileCacheEntry {
            fetched_at_secs: now_secs,
            ttl_secs,
            filename,
            source_url: kind.canonical_url().to_string(),
        },
    );
    let meta_bytes =
        serde_json::to_vec_pretty(&meta).map_err(|e| MaxrollError::Io(e.to_string()))?;
    atomic_write_with_backup(&meta_path, &meta_bytes)
        .map_err(|e| MaxrollError::Io(e.to_string()))?;

    Ok(MaxrollImportReceipt {
        pack,
        source_url: kind.canonical_url().to_string(),
        from_cache: false,
        cache_ttl_secs: ttl_secs,
    })
}

/// Loads static Maxroll `data.min.json` permanently from `<data_dir>/maxroll-cache/static/`
/// keyed by immutable content hash (`max-age=31536000`), fetching ONLY on cache miss.
pub fn load_or_fetch_maxroll_static_data_with<T: MaxrollTransport>(
    transport: &T,
    data_dir: &Path,
    asset_hash: &str,
) -> Result<MaxrollStaticDataReceipt, MaxrollError> {
    let clean_hash = asset_hash.trim();
    if clean_hash.len() < 4 || !is_safe_slug(clean_hash, 64) {
        return Err(MaxrollError::InvalidAssetHash(asset_hash.to_string()));
    }
    let static_dir = data_dir.join(MAXROLL_CACHE_DIRNAME).join("static");
    let cache_path = static_dir.join(format!("data-{clean_hash}.min.json"));
    if cache_path.is_file() {
        let bytes = fs::read(&cache_path).map_err(|e| MaxrollError::Io(e.to_string()))?;
        let _: Value = serde_json::from_slice(&bytes)
            .map_err(|e| MaxrollError::InvalidJson(format!("cached data.min.json corrupt: {e}")))?;
        return Ok(MaxrollStaticDataReceipt {
            asset_hash: clean_hash.to_string(),
            cache_path,
            bytes,
            from_cache: true,
        });
    }

    let url = format!("https://assets-ng.maxroll.gg/poe2planner/game/data.min.json?{clean_hash}");
    let resp = transport.get_bytes(&url, MAXROLL_MAX_STATIC_DATA_BYTES)?;
    let _: Value = serde_json::from_slice(&resp.body)
        .map_err(|e| MaxrollError::InvalidJson(format!("invalid data.min.json payload: {e}")))?;

    fs::create_dir_all(&static_dir).map_err(|e| MaxrollError::Io(e.to_string()))?;
    atomic_write_with_backup(&cache_path, &resp.body)
        .map_err(|e| MaxrollError::Io(e.to_string()))?;

    Ok(MaxrollStaticDataReceipt {
        asset_hash: clean_hash.to_string(),
        cache_path,
        bytes: resp.body,
        from_cache: false,
    })
}

/// Extracts the inline `plannerProfile` JSON object (and optional `attributes.link`)
/// from a Maxroll PoE 2 build-guide SSR HTML document's `window.__remixContext`.
pub fn extract_maxroll_guide_remix_profile(
    raw_html: &str,
) -> Result<(Value, Option<String>), MaxrollError> {
    let marker = "window.__remixContext";
    let start_pos = raw_html.find(marker).ok_or_else(|| {
        MaxrollError::MissingRemixProfile("window.__remixContext not found".into())
    })?;
    let after_marker = &raw_html[start_pos + marker.len()..];
    let eq_pos = after_marker.find('=').ok_or_else(|| {
        MaxrollError::MissingRemixProfile("missing assignment after __remixContext".into())
    })?;
    let after_eq = after_marker[eq_pos + 1..].trim_start();
    let json_slice = extract_balanced_json_object(after_eq).ok_or_else(|| {
        MaxrollError::MissingRemixProfile("unterminated __remixContext JSON object".into())
    })?;

    let remix_ctx: Value = serde_json::from_str(json_slice)
        .map_err(|e| MaxrollError::InvalidJson(format!("__remixContext JSON error: {e}")))?;

    let loader_data = remix_ctx
        .pointer("/state/loaderData")
        .and_then(Value::as_object)
        .ok_or_else(|| MaxrollError::MissingRemixProfile("missing state.loaderData".into()))?;

    // Prefer canonical `branch-posts`, falling back to any loader entry containing `post.gutenbergBlock`.
    let mut candidate_posts: Vec<&Value> = Vec::new();
    if let Some(bp) = loader_data.get("branch-posts").and_then(|v| v.get("post")) {
        candidate_posts.push(bp);
    }
    for (k, v) in loader_data {
        if k != "branch-posts"
            && let Some(post) = v.get("post")
        {
            candidate_posts.push(post);
        }
    }

    for post in candidate_posts {
        let Some(blocks) = post.get("gutenbergBlock").and_then(Value::as_array) else {
            continue;
        };
        if let Some(found) = find_planner_block_recursive(blocks) {
            return Ok(found);
        }
    }

    Err(MaxrollError::MissingRemixProfile(
        "no maxroll/planner-page block with plannerProfile found".into(),
    ))
}

fn find_planner_block_recursive(blocks: &[Value]) -> Option<(Value, Option<String>)> {
    for block in blocks {
        let is_planner_block = block
            .get("blockName")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case("maxroll/planner-page"));
        if let Some(profile) = block.get("plannerProfile")
            && profile.is_object()
            && (is_planner_block || profile.get("data").is_some())
        {
            let link = block
                .pointer("/attributes/link")
                .and_then(Value::as_str)
                .map(str::to_string);
            return Some((profile.clone(), link));
        }
        if let Some(inner) = block.get("innerBlocks").and_then(Value::as_array)
            && let Some(found) = find_planner_block_recursive(inner)
        {
            return Some(found);
        }
    }
    None
}

fn extract_balanced_json_object(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_string {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&s[..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses a Maxroll PoE 2 Build Guide SSR HTML page (`window.__remixContext`)
/// into a v0.5.0 [`BuildPack`].
pub fn parse_maxroll_guide_html(
    raw_html: &str,
    source_url: Option<&str>,
) -> Result<BuildPack, MaxrollError> {
    let (profile_val, block_link) = extract_maxroll_guide_remix_profile(raw_html)?;
    let effective_url = source_url.or(block_link.as_deref());
    parse_maxroll_planner_value(&profile_val, effective_url)
}

/// Parses a Maxroll PoE 2 Planner JSON response (`planners.maxroll.gg/profiles/load/poe2/{id}`),
/// handling both double-encoded string `data` and inline object `data`.
pub fn parse_maxroll_planner_json(
    raw_json: &str,
    source_url: Option<&str>,
) -> Result<BuildPack, MaxrollError> {
    let root: Value = serde_json::from_str(raw_json.trim())
        .map_err(|e| MaxrollError::InvalidJson(e.to_string()))?;
    parse_maxroll_planner_value(&root, source_url)
}

/// Parses a decoded Maxroll planner profile [`Value`] into a v0.5.0 [`BuildPack`].
pub fn parse_maxroll_planner_value(
    envelope: &Value,
    source_url: Option<&str>,
) -> Result<BuildPack, MaxrollError> {
    let env_obj = envelope
        .as_object()
        .ok_or_else(|| MaxrollError::InvalidJson("planner root must be a JSON object".into()))?;

    let raw_id = env_obj
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("maxroll_build");
    let raw_name = env_obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Maxroll PoE2 Build");
    let raw_class = env_obj
        .get("class")
        .and_then(Value::as_str)
        .unwrap_or("Ranger");

    // Handle BOTH double-encoded string `data` (API endpoint) AND already-parsed object `data` (Remix SSR).
    let data_val: Value = match env_obj.get("data") {
        Some(Value::String(s)) => serde_json::from_str(s).map_err(|e| {
            MaxrollError::InvalidJson(format!("double-encoded data JSON invalid: {e}"))
        })?,
        Some(Value::Object(_)) => env_obj.get("data").cloned().unwrap(),
        _ => {
            return Err(MaxrollError::InvalidJson(
                "missing or invalid 'data' field in Maxroll planner".into(),
            ));
        }
    };

    let profiles = data_val
        .get("profiles")
        .and_then(Value::as_array)
        .ok_or_else(|| MaxrollError::EmptyProfile("missing data.profiles array".into()))?;
    if profiles.is_empty() {
        return Err(MaxrollError::EmptyProfile("data.profiles is empty".into()));
    }

    let items_dict = data_val
        .get("items")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let (_base_class, ascendancy, accepted_class_names) = map_maxroll_class(raw_class);
    let tree_graph = load_embedded_tree().ok();
    let gem_catalog = load_embedded_gem_catalog();

    let mut recommended_attribute_hints: BTreeMap<u32, AttributeChoice> = BTreeMap::new();
    let mut recommended_quest_choices: BTreeMap<String, String> = BTreeMap::new();

    struct RawStage {
        name: String,
        min_level: u8,
        skill_links: Vec<SkillLink>,
        spirit_gems: Vec<String>,
        spirit_gem_entries: Vec<SpiritGemEntry>,
        passive_node_ids: Vec<u32>,
        weapon_set_nodes: BTreeMap<u8, Vec<u32>>,
        gear_priorities: Vec<GearSlotPriority>,
        reference_gear: BTreeMap<EquippedSlot, EquippedItem>,
        notes: String,
    }

    let mut raw_stages: Vec<RawStage> = Vec::new();
    let mut profile_first_stage_idx: Vec<Option<usize>> = Vec::with_capacity(profiles.len());
    let mut last_passives = MaxrollPassiveSnapshot::default();

    for (p_idx, profile) in profiles.iter().enumerate() {
        let stage_start_idx = raw_stages.len();
        let profile_name = profile
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Stage");
        let profile_min_lv = extract_min_level(profile).unwrap_or_else(|| {
            infer_min_level_from_label(profile_name).unwrap_or(if p_idx == 0 { 1 } else { 66 })
        });

        // 1. Collect Act 2-4 questMods -> Verified 6-Row Campaign Quest Choices (`02-Domain-Model.md`).
        if let Some(qmods) = profile.get("questMods") {
            extract_maxroll_quest_mods(qmods, &mut recommended_quest_choices);
        }

        // 2. Collect passive variants (exact click-by-click `history[]` + `ADR-0006` `attributes{}`).
        let passive_variants = collect_passive_variants(
            profile,
            profile_min_lv,
            tree_graph,
            &mut recommended_attribute_hints,
        );
        if let Some(last_v) = passive_variants.last()
            && !last_v.1.ordered_ids.is_empty()
        {
            last_passives = last_v.1.clone();
        }

        // 3. Collect equipment variants -> slot priorities & reference gear items.
        let equip_variants = collect_equipment_variants(profile, profile_min_lv, &items_dict);

        // 4. Profile-level Lexical coaching notes (`widgetNotes.skills`).
        let profile_notes = profile
            .pointer("/widgetNotes/skills")
            .map(extract_lexical_plain_text)
            .unwrap_or_default();

        // 5. Skill steps (`skills.steps[]`) -> progression stages for this profile.
        let skill_steps = profile
            .pointer("/skills/steps")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        if skill_steps.is_empty() {
            let snap = select_variant_for_level(&passive_variants, profile_min_lv)
                .cloned()
                .unwrap_or_else(|| last_passives.clone());
            let (gear_priorities, reference_gear) =
                select_variant_for_level(&equip_variants, profile_min_lv)
                    .cloned()
                    .unwrap_or_default();
            raw_stages.push(RawStage {
                name: profile_name.to_string(),
                min_level: profile_min_lv.clamp(1, 100),
                skill_links: Vec::new(),
                spirit_gems: Vec::new(),
                spirit_gem_entries: Vec::new(),
                passive_node_ids: snap.ordered_ids,
                weapon_set_nodes: snap.weapon_set_nodes,
                gear_priorities,
                reference_gear,
                notes: profile_notes,
            });
        } else {
            let step_count = skill_steps.len();
            for (s_idx, step) in skill_steps.iter().enumerate() {
                let step_name = step
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(profile_name);
                let step_min_lv = extract_min_level(step)
                    .or_else(|| infer_min_level_from_label(step_name))
                    .unwrap_or(profile_min_lv)
                    .clamp(1, 100);

                let (skill_links, spirit_gems, spirit_gem_entries) =
                    extract_step_gems(step, gem_catalog);

                let snap = select_passives_for_step(
                    &passive_variants,
                    step_min_lv,
                    s_idx,
                    step_count,
                    &last_passives,
                );
                let (gear_priorities, reference_gear) =
                    select_variant_for_level(&equip_variants, step_min_lv)
                        .cloned()
                        .unwrap_or_default();

                let stage_label = if step_name.eq_ignore_ascii_case(profile_name) {
                    step_name.to_string()
                } else {
                    format!("{profile_name} · {step_name}")
                };

                raw_stages.push(RawStage {
                    name: stage_label,
                    min_level: step_min_lv,
                    skill_links,
                    spirit_gems,
                    spirit_gem_entries,
                    passive_node_ids: snap.ordered_ids,
                    weapon_set_nodes: snap.weapon_set_nodes,
                    gear_priorities,
                    reference_gear,
                    notes: if s_idx == 0 {
                        profile_notes.clone()
                    } else {
                        String::new()
                    },
                });
            }
        }
        profile_first_stage_idx
            .push((raw_stages.len() > stage_start_idx).then_some(stage_start_idx));
    }

    if raw_stages.is_empty() {
        return Err(MaxrollError::EmptyProfile(
            "no progression stages extracted".into(),
        ));
    }

    // Ensure monotonic min_levels and compute clean contiguous `(min_level, max_level)` intervals.
    for i in 1..raw_stages.len() {
        if raw_stages[i].min_level < raw_stages[i - 1].min_level {
            raw_stages[i].min_level = raw_stages[i - 1].min_level;
        }
    }

    let mut brackets = Vec::with_capacity(raw_stages.len());
    let mut stage_weapon_sets = Vec::with_capacity(raw_stages.len());
    let mut tree_steps = Vec::with_capacity(raw_stages.len());

    for (idx, stage) in raw_stages.into_iter().enumerate() {
        let min_lv = stage.min_level.clamp(1, 100);
        let max_lv = 100;

        let mut bk = LevelBracket {
            id: format!("mr_s{}", idx + 1),
            min_level: min_lv,
            max_level: max_lv,
            act_hint: stage.name.clone(),
            skill_links: stage.skill_links,
            spirit_gems: stage.spirit_gems,
            spirit_gem_entries: stage.spirit_gem_entries,
            passive_priority: Vec::new(),
            passive_node_ids: stage.passive_node_ids,
            gear_stats: Vec::new(),
            weapon_bases: Vec::new(),
            gear_priorities: stage.gear_priorities,
            pob2_reference_gear: stage.reference_gear,
            vendor_regex: String::new(),
            notes: stage.notes,
        };
        if bk.act_hint.trim().is_empty() {
            let act = infer_act_from_bracket(&bk);
            bk.act_hint = if bk.min_level >= 66 {
                "Maps".to_string()
            } else {
                format!("Act {act}")
            };
        }
        brackets.push(bk);
        stage_weapon_sets.push(stage.weapon_set_nodes);
    }

    // Tighten max_level bounds cleanly from next stage's min_level, then cap campaign
    // stages strictly to `realistic_campaign_*_budget` while preserving click order (N1).
    for i in 0..brackets.len() {
        let max_lv = if i + 1 < brackets.len() {
            let next_min = brackets[i + 1].min_level;
            if next_min > brackets[i].min_level {
                next_min - 1
            } else {
                brackets[i].min_level
            }
        } else {
            100
        };
        brackets[i].max_level = max_lv.max(brackets[i].min_level);
        if brackets[i].max_level < 66 {
            brackets[i].passive_node_ids = cap_campaign_passives_in_order(
                &brackets[i].passive_node_ids,
                brackets[i].max_level,
                tree_graph,
            );
        }
        let filtered_ws =
            filter_weapon_set_nodes(&stage_weapon_sets[i], &brackets[i].passive_node_ids);
        tree_steps.push(PassiveTreeStep {
            id: brackets[i].id.clone(),
            label: format!(
                "Lv {}-{} · {}",
                brackets[i].min_level, brackets[i].max_level, brackets[i].act_hint
            ),
            min_level: Some(brackets[i].min_level),
            max_level: Some(brackets[i].max_level),
            nodes: brackets[i].passive_node_ids.clone(),
            weapon_set_nodes: filtered_ws,
            note: None,
        });
    }

    let safe_id_suffix: String = raw_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(36)
        .collect();
    let pack_id = if safe_id_suffix.is_empty() {
        "maxroll_imported".to_string()
    } else {
        format!("maxroll_{safe_id_suffix}")
    };

    // Map `activeProfile` (profile index) to that profile's first emitted stage (N2).
    let active_profile_idx = data_val
        .get("activeProfile")
        .and_then(Value::as_u64)
        .and_then(|n| profile_first_stage_idx.get(n as usize).copied().flatten())
        .filter(|&stage_idx| stage_idx < brackets.len());

    let author = envelope
        .pointer("/user/username")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Maxroll")
        .to_string();

    Ok(BuildPack {
        id: pack_id,
        name: raw_name.to_string(),
        author,
        accepted_class_names,
        character_name: None,
        source: BuildSource::MaxrollUrl,
        brackets,
        raw_ggg_doc: None,
        source_url: source_url.map(str::to_string).or_else(|| {
            if !safe_id_suffix.is_empty() {
                Some(format!("https://maxroll.gg/poe2/planner/{safe_id_suffix}"))
            } else {
                None
            }
        }),
        ascendancy,
        tree_steps,
        user_renamed: false,
        user_modified: true,
        recommended_quest_choices,
        recommended_attribute_hints,
        default_active_stage_idx: active_profile_idx,
    })
}

/// Resolves a Maxroll PoE 2 class or ascendancy internal ID (e.g. `"Huntress2"`,
/// `"Mercenary1"`, `"Witch3b"`, `"Monk3"`, `"Ranger3"`, `"Duelist1"`) directly
/// against `tree_1_0.json.gz`'s `ascendancy_internal_ids` (single source of truth).
pub fn map_maxroll_class(raw: &str) -> (String, Option<String>, Vec<String>) {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    // 1. Primary source of truth: embedded `tree_1_0.json.gz` `ascendancy_internal_ids` (all 27).
    if let Ok(graph) = load_embedded_tree() {
        // Legacy EA alias `Ranger2` -> `Ranger3` (Pathfinder).
        let lookup_key = if lower == "ranger2" {
            "Ranger3"
        } else {
            trimmed
        };
        if let Some(entry) = graph.ascendancy_internal_ids.iter().find(|e| {
            e.internal_id.eq_ignore_ascii_case(lookup_key)
                || e.ascendancy_name.eq_ignore_ascii_case(lookup_key)
        }) {
            return (
                entry.base_class.clone(),
                Some(entry.ascendancy_name.clone()),
                vec![entry.base_class.clone(), entry.ascendancy_name.clone()],
            );
        }
    }

    // 2. Fallback via canonical ascendancy map from `importers.rs` (same 27 entries).
    if let Some(asc_name) = canonical_ascendancy_name(trimmed) {
        let base = base_class_for_ascendancy_or_id(&lower);
        return (
            base.to_string(),
            Some(asc_name.to_string()),
            vec![base.to_string(), asc_name.to_string()],
        );
    }

    // 3. Base classes (including `<Class>0` forms like `Ranger0`, `Huntress0`, `Duelist0`).
    let stripped = lower.strip_suffix('0').unwrap_or(lower.as_str());
    let base = match stripped {
        "ranger" => "Ranger",
        "huntress" => "Huntress",
        "warrior" => "Warrior",
        "duelist" => "Duelist",
        "mercenary" => "Mercenary",
        "druid" => "Druid",
        "witch" => "Witch",
        "sorceress" => "Sorceress",
        "shadow" => "Shadow",
        "monk" => "Monk",
        "templar" => "Templar",
        "marauder" => "Marauder",
        _ => "Ranger",
    };
    (base.to_string(), None, vec![base.to_string()])
}

fn base_class_for_ascendancy_or_id(lower: &str) -> &'static str {
    if lower.starts_with("huntress") {
        "Huntress"
    } else if lower.starts_with("warrior") {
        "Warrior"
    } else if lower.starts_with("duelist") {
        "Duelist"
    } else if lower.starts_with("mercenary") {
        "Mercenary"
    } else if lower.starts_with("druid") {
        "Druid"
    } else if lower.starts_with("witch") {
        "Witch"
    } else if lower.starts_with("sorceress") {
        "Sorceress"
    } else if lower.starts_with("shadow") {
        "Shadow"
    } else if lower.starts_with("monk") {
        "Monk"
    } else if lower.starts_with("templar") {
        "Templar"
    } else if lower.starts_with("marauder") {
        "Marauder"
    } else {
        "Ranger"
    }
}

fn extract_min_level(obj: &Value) -> Option<u8> {
    let raw = obj
        .pointer("/buildMetadata/minLevel")
        .or_else(|| obj.get("minLevel"))
        .and_then(Value::as_u64)?;
    if raw == 0 {
        return Some(1);
    }
    Some(raw.clamp(1, 100) as u8)
}

fn infer_min_level_from_label(label: &str) -> Option<u8> {
    let lower = label.to_ascii_lowercase();
    if lower.contains("endgame") || lower.contains("late") {
        return Some(85);
    }
    if lower.contains("mapping") || lower.contains("maps") {
        return Some(66);
    }
    if let Some(pos) = lower.find("level").or_else(|| lower.find("lv")) {
        let tail = &lower[pos..];
        let digits: String = tail
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = digits.parse::<u8>()
            && n >= 1
        {
            return Some(n.min(100));
        }
    }
    if let Some(pos) = lower.find("act") {
        let tail = &lower[pos + 3..];
        let digits: String = tail
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(act) = digits.parse::<u8>() {
            return Some(match act {
                1 => 1,
                2 => 16,
                3 => 33,
                4 => 46,
                5 => 54,
                6 => 61,
                _ => 66,
            });
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
struct MaxrollPassiveSnapshot {
    ordered_ids: Vec<u32>,
    weapon_set_nodes: BTreeMap<u8, Vec<u32>>,
}

fn parse_history_node_entry(val: &Value) -> Option<(u32, Option<u8>)> {
    if let Some(sid_u64) = val.as_u64() {
        return u32::try_from(sid_u64).ok().map(|sid| (sid, None));
    }
    let obj = val.as_object()?;
    let sid_u64 = obj.get("id").and_then(Value::as_u64)?;
    let sid = u32::try_from(sid_u64).ok()?;
    let ws = obj.get("set").and_then(Value::as_u64).and_then(|s| {
        if s == 1 || s == 2 {
            Some(s as u8)
        } else {
            None
        }
    });
    Some((sid, ws))
}

fn apply_history_add(
    ordered_ids: &mut Vec<u32>,
    weapon_set_nodes: &mut BTreeMap<u8, Vec<u32>>,
    sid: u32,
    ws: Option<u8>,
    tree_graph: Option<&crate::tree_graph::PassiveTreeGraph>,
) {
    if let Some(g) = tree_graph
        && g.index_by_skill_id(sid).is_none()
    {
        return;
    }
    if !ordered_ids.contains(&sid) {
        ordered_ids.push(sid);
    }
    match ws {
        Some(set_num) if set_num == 1 || set_num == 2 => {
            for (&other_set, ids) in weapon_set_nodes.iter_mut() {
                if other_set != set_num {
                    ids.retain(|&id| id != sid);
                }
            }
            weapon_set_nodes.retain(|_, ids| !ids.is_empty());
            let entry = weapon_set_nodes.entry(set_num).or_default();
            if !entry.contains(&sid) {
                entry.push(sid);
            }
        }
        _ => {
            for ids in weapon_set_nodes.values_mut() {
                ids.retain(|&id| id != sid);
            }
            weapon_set_nodes.retain(|_, ids| !ids.is_empty());
        }
    }
}

fn apply_history_remove(
    ordered_ids: &mut Vec<u32>,
    weapon_set_nodes: &mut BTreeMap<u8, Vec<u32>>,
    sid: u32,
    ws: Option<u8>,
) {
    match ws {
        Some(set_num) => {
            if let Some(ids) = weapon_set_nodes.get_mut(&set_num) {
                ids.retain(|&id| id != sid);
            }
            weapon_set_nodes.retain(|_, ids| !ids.is_empty());
            let still_in_other_set = weapon_set_nodes.values().any(|ids| ids.contains(&sid));
            if !still_in_other_set {
                ordered_ids.retain(|&id| id != sid);
            }
        }
        None => {
            ordered_ids.retain(|&id| id != sid);
            for ids in weapon_set_nodes.values_mut() {
                ids.retain(|&id| id != sid);
            }
            weapon_set_nodes.retain(|_, ids| !ids.is_empty());
        }
    }
}

fn replay_passive_history(
    history: &[Value],
    tree_graph: Option<&crate::tree_graph::PassiveTreeGraph>,
) -> MaxrollPassiveSnapshot {
    let mut ordered_ids: Vec<u32> = Vec::new();
    let mut weapon_set_nodes: BTreeMap<u8, Vec<u32>> = BTreeMap::new();

    for item in history {
        if let Some((sid, ws)) = parse_history_node_entry(item) {
            apply_history_add(&mut ordered_ids, &mut weapon_set_nodes, sid, ws, tree_graph);
            continue;
        }
        if let Some(obj) = item.as_object() {
            // Apply `remove` BEFORE `add` so atomic respec objects (`{"remove":[..],"add":[..]}`)
            // keep re-added nodes cleanly in final order.
            if let Some(removes) = obj.get("remove").and_then(Value::as_array) {
                for r in removes {
                    if let Some((sid, ws)) = parse_history_node_entry(r) {
                        apply_history_remove(&mut ordered_ids, &mut weapon_set_nodes, sid, ws);
                    }
                }
            }
            if let Some(adds) = obj.get("add").and_then(Value::as_array) {
                for a in adds {
                    if let Some((sid, ws)) = parse_history_node_entry(a) {
                        apply_history_add(
                            &mut ordered_ids,
                            &mut weapon_set_nodes,
                            sid,
                            ws,
                            tree_graph,
                        );
                    }
                }
            }
        }
    }

    MaxrollPassiveSnapshot {
        ordered_ids,
        weapon_set_nodes,
    }
}

fn filter_weapon_set_nodes(
    ws_map: &BTreeMap<u8, Vec<u32>>,
    kept_nodes: &[u32],
) -> BTreeMap<u8, Vec<u32>> {
    if ws_map.is_empty() {
        return BTreeMap::new();
    }
    let allowed: HashSet<u32> = kept_nodes.iter().copied().collect();
    let mut out = BTreeMap::new();
    for (&ws, ids) in ws_map {
        let kept: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| allowed.contains(id))
            .collect();
        if !kept.is_empty() {
            out.insert(ws, kept);
        }
    }
    out
}

fn cap_campaign_passives_in_order(
    passive_node_ids: &[u32],
    max_level: u8,
    tree_graph: Option<&crate::tree_graph::PassiveTreeGraph>,
) -> Vec<u32> {
    if max_level >= 66 {
        return passive_node_ids.to_vec();
    }
    let main_cap = realistic_campaign_main_passive_budget(max_level);
    let asc_cap = realistic_campaign_ascendancy_budget(max_level);
    if let Some(graph) = tree_graph {
        let mut main_taken = 0usize;
        let mut asc_taken = 0usize;
        let mut out = Vec::with_capacity(passive_node_ids.len());
        for &sid in passive_node_ids {
            let is_asc = graph
                .index_by_skill_id(sid)
                .and_then(|idx| graph.nodes[idx].ascendancy.as_ref())
                .is_some();
            if is_asc {
                if asc_taken < asc_cap {
                    out.push(sid);
                    asc_taken += 1;
                }
            } else if main_taken < main_cap {
                out.push(sid);
                main_taken += 1;
            }
        }
        out
    } else {
        passive_node_ids.iter().copied().take(main_cap).collect()
    }
}

fn collect_passive_variants(
    profile: &Value,
    default_min_lv: u8,
    tree_graph: Option<&crate::tree_graph::PassiveTreeGraph>,
    recommended_attribute_hints: &mut BTreeMap<u32, AttributeChoice>,
) -> Vec<(u8, MaxrollPassiveSnapshot)> {
    let Some(variants) = profile
        .pointer("/passives/variants")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for var in variants {
        let min_lv = extract_min_level(var).unwrap_or(default_min_lv);
        let snap = var
            .get("history")
            .and_then(Value::as_array)
            .map(|hist| replay_passive_history(hist, tree_graph))
            .unwrap_or_default();

        // Extract `attributes{}` (`0 = Str`, `1 = Dex`, `2 = Int`) STRICTLY as ADR-0006 hover hints!
        if let Some(attrs) = var.get("attributes").and_then(Value::as_object) {
            for (k, v) in attrs {
                if let (Ok(sid), Some(code)) = (k.trim().parse::<u32>(), v.as_u64()) {
                    let choice = match code {
                        0 => Some(AttributeChoice::Str),
                        1 => Some(AttributeChoice::Dex),
                        2 => Some(AttributeChoice::Int),
                        _ => None,
                    };
                    if let Some(c) = choice {
                        recommended_attribute_hints.insert(sid, c);
                    }
                }
            }
        }
        out.push((min_lv, snap));
    }
    out.sort_by_key(|(lv, _)| *lv);
    out
}

fn select_variant_for_level<T>(variants: &[(u8, T)], level: u8) -> Option<&T> {
    if variants.is_empty() {
        return None;
    }
    let mut best = &variants[0].1;
    for (v_lv, val) in variants {
        if *v_lv <= level {
            best = val;
        }
    }
    Some(best)
}

fn select_passives_for_step(
    variants: &[(u8, MaxrollPassiveSnapshot)],
    step_min_lv: u8,
    step_idx: usize,
    step_count: usize,
    fallback: &MaxrollPassiveSnapshot,
) -> MaxrollPassiveSnapshot {
    let Some(base) = select_variant_for_level(variants, step_min_lv) else {
        return fallback.clone();
    };
    if base.ordered_ids.is_empty() {
        return base.clone();
    }
    // If multiple skill steps share ONE passive variant history[], slice proportionally
    // along exact click-by-click `history[]` order so early steps don't dump the full end-of-act tree.
    if variants.len() == 1 && step_count > 1 && step_idx + 1 < step_count {
        let frac = (step_idx + 1) as f32 / step_count as f32;
        let take = ((base.ordered_ids.len() as f32) * frac).ceil() as usize;
        let sliced: Vec<u32> = base
            .ordered_ids
            .iter()
            .copied()
            .take(take.clamp(1, base.ordered_ids.len()))
            .collect();
        let filtered_ws = filter_weapon_set_nodes(&base.weapon_set_nodes, &sliced);
        return MaxrollPassiveSnapshot {
            ordered_ids: sliced,
            weapon_set_nodes: filtered_ws,
        };
    }
    base.clone()
}

fn extract_step_gems(
    step: &Value,
    catalog: &crate::gem_catalog::GemCatalog,
) -> (Vec<SkillLink>, Vec<String>, Vec<SpiritGemEntry>) {
    let mut skill_links = Vec::new();
    let mut spirit_gems = Vec::new();
    let mut spirit_gem_entries = Vec::new();

    let Some(groups) = step.get("skills").and_then(Value::as_array) else {
        return (skill_links, spirit_gems, spirit_gem_entries);
    };

    for group in groups {
        let Some(gems) = group.get("gems").and_then(Value::as_array) else {
            continue;
        };
        let mut resolved_names: Vec<String> = Vec::new();
        for g in gems {
            let raw_id = g
                .get("id")
                .or_else(|| g.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if raw_id.is_empty() {
                continue;
            }
            let display = catalog
                .lookup(raw_id)
                .map(|entry| entry.name.clone())
                .unwrap_or_else(|| humanize_maxroll_gem_id(raw_id));
            resolved_names.push(display);
        }
        if resolved_names.is_empty() {
            continue;
        }
        let primary = resolved_names.remove(0);
        let supports = resolved_names;

        if is_spirit_reservation_gem(&primary) {
            if !spirit_gems
                .iter()
                .any(|s: &String| s.eq_ignore_ascii_case(&primary))
            {
                spirit_gems.push(primary.clone());
            }
            spirit_gem_entries.push(SpiritGemEntry {
                name: primary,
                spirit_cost: None,
                support_gems: supports,
                note: None,
            });
        } else {
            let note = if skill_links.is_empty() {
                Some("Primary".to_string())
            } else {
                None
            };
            skill_links.push(SkillLink {
                primary_gem: primary,
                support_gems: supports,
                note,
                change_tag: None,
            });
        }
    }

    (skill_links, spirit_gems, spirit_gem_entries)
}

fn humanize_maxroll_gem_id(raw_id: &str) -> String {
    let tail = raw_id.rsplit('/').next().unwrap_or(raw_id);
    let stripped = tail
        .strip_prefix("SkillGem")
        .or_else(|| tail.strip_prefix("SupportGem"))
        .unwrap_or(tail);
    let mut out = String::with_capacity(stripped.len() + 6);
    for (i, ch) in stripped.chars().enumerate() {
        if i > 0 && ch.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(ch);
    }
    let clean = out.trim();
    if clean.is_empty() {
        raw_id.to_string()
    } else {
        clean.to_string()
    }
}

fn is_spirit_reservation_gem(gem_name: &str) -> bool {
    let lower = gem_name.to_ascii_lowercase();
    lower.starts_with("herald of ")
        || matches!(
            lower.as_str(),
            "wind dancer"
                | "ghost dance"
                | "grim feast"
                | "raging spirits"
                | "blink"
                | "blasphemy"
                | "overwhelming presence"
                | "scavenged plating"
                | "arctic armour"
                | "archmage"
                | "mana remnants"
                | "lingering illusion"
                | "combat frenzy"
                | "charge infusion"
                | "berserk"
                | "time of need"
                | "alchemist's boon"
                | "withering presence"
                | "magma barrier"
                | "elemental conflux"
                | "trinity"
        )
        || lower.starts_with("cast on ")
        || lower.starts_with("cast when ")
        || lower.starts_with("skeletal ")
}

type EquipVariantData = (Vec<GearSlotPriority>, BTreeMap<EquippedSlot, EquippedItem>);

fn collect_equipment_variants(
    profile: &Value,
    default_min_lv: u8,
    items_dict: &serde_json::Map<String, Value>,
) -> Vec<(u8, EquipVariantData)> {
    let Some(variants) = profile
        .pointer("/equipment/variants")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for var in variants {
        let min_lv = extract_min_level(var).unwrap_or(default_min_lv);
        let mut ref_gear: BTreeMap<EquippedSlot, EquippedItem> = BTreeMap::new();

        if let Some(slot_items) = var.get("items").and_then(Value::as_object) {
            for (slot_key, item_id_val) in slot_items {
                let Some(eq_slot) = map_maxroll_equipped_slot(slot_key) else {
                    continue;
                };
                let lookup_key = match item_id_val {
                    Value::Number(n) => n.to_string(),
                    Value::String(s) => s.clone(),
                    _ => continue,
                };
                if let Some(raw_item) = items_dict.get(&lookup_key)
                    && let Some(parsed) = parse_maxroll_item(eq_slot, raw_item)
                {
                    ref_gear.insert(eq_slot, parsed);
                }
            }
        }

        let mut priorities_by_slot: HashMap<GearSlot, GearSlotPriority> = HashMap::new();
        if let Some(prio_obj) = var.get("priority").and_then(Value::as_object) {
            for (slot_key, spec) in prio_obj {
                let Some(gear_slot) = map_maxroll_gear_slot(slot_key) else {
                    continue;
                };
                let mut ranked_stats: Vec<String> = Vec::new();
                let mut seen: BTreeSet<String> = BTreeSet::new();

                for bucket_key in ["required", "optional"] {
                    if let Some(arr) = spec.get(bucket_key).and_then(Value::as_array) {
                        let mut entries: Vec<(i64, usize, &str)> = arr
                            .iter()
                            .enumerate()
                            .filter_map(|(idx, e)| {
                                let id = e.get("id").and_then(Value::as_str)?;
                                let rank = e.get("rank").and_then(Value::as_i64).unwrap_or(0);
                                Some((rank, idx, id))
                            })
                            .collect();
                        entries.sort_by_key(|&(rank, idx, _)| (rank, idx));
                        for (_, _, stat_id) in entries {
                            let label = map_maxroll_stat_id(stat_id);
                            let key = label.to_ascii_lowercase();
                            if seen.insert(key) && ranked_stats.len() < 6 {
                                ranked_stats.push(label);
                            }
                        }
                    }
                }

                let matching_eq = gear_slot_to_primary_equipped(gear_slot);
                let ref_item = ref_gear.get(&matching_eq);
                let recommended_base = ref_item
                    .filter(|i| !i.base_type.is_empty())
                    .map(|i| i.base_type.clone());
                let leveling_unique = ref_item
                    .filter(|i| i.rarity == ItemRarity::Unique && !i.item_name.is_empty())
                    .map(|i| i.item_name.clone());
                let base_implicit_advice = var
                    .pointer(&format!("/slotMetadata/{slot_key}/notes"))
                    .map(extract_lexical_plain_text)
                    .filter(|s| !s.is_empty());

                if !ranked_stats.is_empty()
                    || recommended_base.is_some()
                    || leveling_unique.is_some()
                {
                    priorities_by_slot.insert(
                        gear_slot,
                        GearSlotPriority {
                            slot: gear_slot,
                            recommended_base,
                            base_implicit_advice,
                            ranked_stats,
                            leveling_unique,
                        },
                    );
                }
            }
        }

        // Preserve canonical 9-slot order.
        let mut gear_priorities = Vec::new();
        for slot in GearSlot::ALL {
            if let Some(gp) = priorities_by_slot.remove(&slot) {
                gear_priorities.push(gp);
            }
        }

        out.push((min_lv, (gear_priorities, ref_gear)));
    }
    out.sort_by_key(|(lv, _)| *lv);
    out
}

fn gear_slot_to_primary_equipped(slot: GearSlot) -> EquippedSlot {
    match slot {
        GearSlot::Weapon => EquippedSlot::Weapon,
        GearSlot::Offhand => EquippedSlot::Offhand,
        GearSlot::Helmet => EquippedSlot::Helmet,
        GearSlot::BodyArmour => EquippedSlot::BodyArmour,
        GearSlot::Gloves => EquippedSlot::Gloves,
        GearSlot::Boots => EquippedSlot::Boots,
        GearSlot::Amulet => EquippedSlot::Amulet,
        GearSlot::Rings => EquippedSlot::Ring1,
        GearSlot::Belt => EquippedSlot::Belt,
    }
}

fn map_maxroll_equipped_slot(slot_key: &str) -> Option<EquippedSlot> {
    match slot_key.trim().to_ascii_lowercase().as_str() {
        "weapon" | "weapon1" | "mainhand" => Some(EquippedSlot::Weapon),
        "offhand" | "offhand1" => Some(EquippedSlot::Offhand),
        "weapon2" | "mainhand2" => Some(EquippedSlot::Weapon2),
        "offhand2" => Some(EquippedSlot::Offhand2),
        "helm" | "helmet" => Some(EquippedSlot::Helmet),
        "bodyarmour" | "body" | "chest" => Some(EquippedSlot::BodyArmour),
        "gloves" => Some(EquippedSlot::Gloves),
        "boots" => Some(EquippedSlot::Boots),
        "amulet" => Some(EquippedSlot::Amulet),
        "ring" | "ring1" => Some(EquippedSlot::Ring1),
        "ring2" => Some(EquippedSlot::Ring2),
        "belt" => Some(EquippedSlot::Belt),
        "flask1" | "lifeflask" => Some(EquippedSlot::LifeFlask),
        "flask2" | "manaflask" => Some(EquippedSlot::ManaFlask),
        "charm1" => Some(EquippedSlot::Charm1),
        "charm2" => Some(EquippedSlot::Charm2),
        "charm3" => Some(EquippedSlot::Charm3),
        _ => None,
    }
}

fn map_maxroll_gear_slot(slot_key: &str) -> Option<GearSlot> {
    map_maxroll_equipped_slot(slot_key)?.to_gear_slot()
}

fn parse_maxroll_item(slot: EquippedSlot, raw: &Value) -> Option<EquippedItem> {
    let obj = raw.as_object()?;
    let base_raw = obj.get("base").and_then(Value::as_str).unwrap_or_default();
    let base_type = humanize_maxroll_base_path(base_raw);
    let rarity = match obj
        .get("rarity")
        .and_then(Value::as_str)
        .unwrap_or("rare")
        .to_ascii_lowercase()
        .as_str()
    {
        "unique" => ItemRarity::Unique,
        "magic" => ItemRarity::Magic,
        "normal" => ItemRarity::Normal,
        _ => ItemRarity::Rare,
    };
    let item_name = obj
        .get("unique")
        .or_else(|| obj.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if !base_type.is_empty() {
                base_type.clone()
            } else {
                slot.display_name().to_string()
            }
        });
    let item_level = obj
        .get("ilvl")
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 100) as u8);
    let item_class = derive_pob2_item_class(
        slot.display_name(),
        (!base_type.is_empty()).then_some(base_type.as_str()),
    );

    let mut implicit_mods = Vec::new();
    let mut mods = Vec::new();
    if let Some(stats_obj) = obj.get("stats").and_then(Value::as_object) {
        if let Some(imp) = stats_obj.get("implicit") {
            collect_maxroll_stat_lines(imp, &mut implicit_mods);
        }
        for key in ["explicit", "crafted", "fractured", "enchant", "rune"] {
            if let Some(bucket) = stats_obj.get(key) {
                collect_maxroll_stat_lines(bucket, &mut mods);
            }
        }
    }
    if mods.is_empty()
        && let Some(raw_mods) = obj.get("mods").and_then(Value::as_array)
    {
        for m in raw_mods {
            if let Some(s) = m.as_str() {
                mods.push(map_maxroll_stat_id(s));
            }
        }
    }

    Some(EquippedItem {
        slot,
        item_class,
        rarity,
        item_name,
        base_type,
        requires_level: None,
        item_level,
        physical_dps: None,
        total_dps: None,
        defenses: ItemDefenseStats::default(),
        implicit_mods,
        mods,
        is_unidentified: false,
        pasted_at_ms: 0,
    })
}

fn collect_maxroll_stat_lines(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Array(arr) => {
            for entry in arr {
                if let Some(s) = entry.as_str() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_string());
                    }
                } else if let Some(obj) = entry.as_object() {
                    if let Some(text) = obj.get("text").and_then(Value::as_str) {
                        out.push(text.trim().to_string());
                    } else if let Some(id) = obj.get("id").and_then(Value::as_str) {
                        let base = map_maxroll_stat_id(id);
                        if let Some(v) = obj.get("value").and_then(Value::as_i64) {
                            out.push(format_stat_with_value(&base, v));
                        } else {
                            out.push(base);
                        }
                    }
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                let base = map_maxroll_stat_id(k);
                if let Some(n) = v.as_i64() {
                    out.push(format_stat_with_value(&base, n));
                } else if let Some(arr) = v.as_array()
                    && let Some(n) = arr.first().and_then(Value::as_i64)
                {
                    out.push(format_stat_with_value(&base, n));
                } else {
                    out.push(base);
                }
            }
        }
        _ => {}
    }
}

fn format_stat_with_value(template: &str, value: i64) -> String {
    if template.contains('#') {
        template.replacen('#', &value.to_string(), 1)
    } else if value >= 0 {
        format!("+{value} {template}")
    } else {
        format!("{value} {template}")
    }
}

fn humanize_maxroll_base_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if !trimmed.contains('/') {
        return trimmed.to_string();
    }
    let tail = trimmed.rsplit('/').next().unwrap_or(trimmed);
    let mut out = String::with_capacity(tail.len() + 6);
    for (i, ch) in tail.chars().enumerate() {
        if i > 0 && ch.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(ch);
    }
    out.trim().to_string()
}

/// Maps canonical Maxroll PoE 2 stat IDs (`base_maximum_life`, `local_physical_damage_+%`,
/// `pseudo.pseudo_total_resistance`, etc.) into Trade2-compatible priority phrases.
pub fn map_maxroll_stat_id(stat_id: &str) -> String {
    let trimmed = stat_id.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "base_maximum_life" | "pseudo.pseudo_total_life" => "+# to maximum Life".to_string(),
        "base_maximum_mana" | "pseudo.pseudo_total_mana" => "+# to maximum Mana".to_string(),
        "base_spirit" | "local_spirit" => "+# to Spirit".to_string(),
        "base_movement_velocity_+%" | "pseudo.pseudo_increased_movement_speed" => {
            "#% increased Movement Speed".to_string()
        }
        "pseudo.pseudo_total_resistance"
        | "pseudo.pseudo_total_elemental_resistance"
        | "pseudo.pseudo_total_all_elemental_resistances"
        | "base_resist_all_elements_%" => "+#% to all Elemental Resistances".to_string(),
        "base_fire_damage_resistance_%" | "pseudo.pseudo_total_fire_resistance" => {
            "+#% to Fire Resistance".to_string()
        }
        "base_cold_damage_resistance_%" | "pseudo.pseudo_total_cold_resistance" => {
            "+#% to Cold Resistance".to_string()
        }
        "base_lightning_damage_resistance_%" | "pseudo.pseudo_total_lightning_resistance" => {
            "+#% to Lightning Resistance".to_string()
        }
        "base_chaos_damage_resistance_%" | "pseudo.pseudo_total_chaos_resistance" => {
            "+#% to Chaos Resistance".to_string()
        }
        "additional_strength" | "pseudo.pseudo_total_strength" => "+# to Strength".to_string(),
        "additional_dexterity" | "pseudo.pseudo_total_dexterity" => "+# to Dexterity".to_string(),
        "additional_intelligence" | "pseudo.pseudo_total_intelligence" => {
            "+# to Intelligence".to_string()
        }
        "additional_all_attributes" | "pseudo.pseudo_total_attributes" => {
            "+# to all Attributes".to_string()
        }
        "local_physical_damage_+%" => "#% increased Physical Damage (local)".to_string(),
        "local_minimum_added_physical_damage" | "local_added_physical_damage" => {
            "Adds # to # Physical Damage (local)".to_string()
        }
        "local_minimum_added_cold_damage" | "local_added_cold_damage" => {
            "Adds # to # Cold Damage (local)".to_string()
        }
        "local_minimum_added_lightning_damage" | "local_added_lightning_damage" => {
            "Adds # to # Lightning Damage (local)".to_string()
        }
        "attack_minimum_added_physical_damage" => {
            "Adds # to # Physical Damage to Attacks".to_string()
        }
        "attack_minimum_added_cold_damage" => "Adds # to # Cold Damage to Attacks".to_string(),
        "attack_minimum_added_fire_damage" => "Adds # to # Fire Damage to Attacks".to_string(),
        "attack_minimum_added_lightning_damage" => {
            "Adds # to # Lightning Damage to Attacks".to_string()
        }
        "local_attack_speed_+%" => "#% increased Attack Speed (local)".to_string(),
        "attack_speed_+%" => "#% increased Attack Speed".to_string(),
        "local_critical_strike_chance_+%" => "#% increased Critical Hit Chance (local)".to_string(),
        "critical_strike_chance_+%" => "#% increased Critical Hit Chance".to_string(),
        "base_critical_strike_multiplier_+" => "#% increased Critical Damage Bonus".to_string(),
        "projectile_skill_gem_level_+" => "+# to Level of all Projectile Skills".to_string(),
        "melee_skill_gem_level_+" => "+# to Level of all Melee Skills".to_string(),
        "minion_skill_gem_level_+" => "+# to Level of all Minion Skills".to_string(),
        "local_evasion_rating_+%" => "#% increased Evasion Rating (local)".to_string(),
        "base_evasion_rating" | "local_base_evasion_rating" => "+# to Evasion Rating".to_string(),
        "local_energy_shield_+%" => "#% increased Energy Shield (local)".to_string(),
        "maximum_energy_shield_+%" => "#% increased maximum Energy Shield".to_string(),
        "base_maximum_energy_shield" => "+# to maximum Energy Shield".to_string(),
        "base_physical_damage_reduction_rating" => "+# to Armour".to_string(),
        "minion_damage_+%" => "Minions deal #% increased Damage".to_string(),
        "minion_maximum_life_+%" => "Minions have #% increased maximum Life".to_string(),
        "item_found_rarity_+%" => "#% increased Rarity of Items found".to_string(),
        _ => {
            // Fallback: humanize snake_case stat IDs cleanly.
            let stripped = trimmed
                .strip_prefix("pseudo.")
                .or_else(|| trimmed.strip_prefix("explicit."))
                .unwrap_or(trimmed);
            stripped
                .split('_')
                .filter(|p| !p.is_empty() && *p != "+" && *p != "+%" && *p != "%")
                .map(|w| {
                    let mut chars = w.chars();
                    match chars.next() {
                        Some(first) => {
                            let mut s = first.to_uppercase().to_string();
                            s.push_str(chars.as_str());
                            s
                        }
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

/// Maps Maxroll Act 3–4 integer `questMods` flags (`0`/`1`/`2` zero-based indices into
/// each quest's option list in Maxroll's planner) into v0.5.0's Verified 6-Row Campaign
/// Quest Choices. Unknown, absent, non-integer, or out-of-range values are skipped cleanly.
pub fn extract_maxroll_quest_mods(quest_mods: &Value, out: &mut BTreeMap<String, String>) {
    let Some(map) = quest_mods.as_object() else {
        return;
    };

    // Exact 0-based option mapping verified from live Maxroll PoE 2 planner JS (`ef` / `s6`):
    // modern `key` takes precedence over legacy `oldKey`.
    const MAXROLL_QUEST_TABLE: &[(&str, &str, &str, &[&str])] = &[
        (
            "venom_crypts",
            "QuestFlagRewardPassiveSnakeLadyPotion_",
            "questAct 3Venom CryptsVenom Draught",
            &["stun_threshold", "ailment_threshold", "mana_regen"],
        ),
        (
            "tribal_medicine",
            "QuestFlagRewardPassiveAct4Totem",
            "questAct 4Whakapanu IslandGreat White One",
            &["global_defences", "ele_deflection_es"],
        ),
        (
            "tawhoa_test",
            "QuestFlagRewardPassiveTattoo1_",
            "questAct 4Halls Of The DeadTawhoa's Test",
            &["dex_5", "lightning_res_5"],
        ),
        (
            "tasalio_test",
            "QuestFlagRewardPassiveTattoo2",
            "questAct 4Halls Of The DeadTasalio's Test",
            &["int_5", "cold_res_5"],
        ),
        (
            "ngamahu_test",
            "QuestFlagRewardPassiveTattoo3",
            "questAct 4Halls Of The DeadNgamahu's Test",
            &["str_5", "fire_res_5"],
        ),
        (
            "goddess_of_justice",
            "QuestFlagRewardPassiveJusticeScaleActive",
            "questAct 4Abandoned PrisonGoddess of Justice",
            &["life_flask_30", "mana_flask_30"],
        ),
    ];

    for &(choice_id, modern_key, old_key, options) in MAXROLL_QUEST_TABLE {
        // Fall back to legacy `old_key` ONLY when `modern_key` is absent; an explicit
        // `"modern_key": null` keeps the quest unset per `Maxroll-Schema-Spec.md`.
        let raw_val = if map.contains_key(modern_key) {
            map.get(modern_key)
        } else {
            map.get(old_key)
        };
        let Some(idx_u64) = raw_val.and_then(Value::as_u64) else {
            continue;
        };
        let Ok(idx) = usize::try_from(idx_u64) else {
            continue;
        };
        if let Some(&opt_id) = options.get(idx)
            && quest_choice_option(choice_id, opt_id).is_some()
        {
            out.insert(choice_id.to_string(), opt_id.to_string());
        }
    }
}

/// Walks a Maxroll Lexical rich-text JSON document (`root.children[].text`) into plain text.
pub fn extract_lexical_plain_text(node: &Value) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut current_line = String::new();
    collect_lexical_text(node, &mut current_line, &mut lines);
    if !current_line.trim().is_empty() {
        lines.push(current_line.trim().to_string());
    }
    lines.join("\n")
}

fn collect_lexical_text(node: &Value, current: &mut String, lines: &mut Vec<String>) {
    match node {
        Value::String(s) => {
            if !s.trim().is_empty() {
                current.push_str(s);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_lexical_text(item, current, lines);
            }
        }
        Value::Object(map) => {
            if let Some(root) = map.get("root") {
                collect_lexical_text(root, current, lines);
                return;
            }
            let node_type = map.get("type").and_then(Value::as_str).unwrap_or_default();
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                current.push_str(text);
            }
            if let Some(children) = map.get("children") {
                collect_lexical_text(children, current, lines);
            }
            if matches!(
                node_type,
                "paragraph" | "heading" | "listitem" | "linebreak"
            ) && !current.trim().is_empty()
            {
                lines.push(current.trim().to_string());
                current.clear();
            }
        }
        _ => {}
    }
}

#[allow(dead_code)]
fn _keep_arc_import_for_parity(_: Option<Arc<()>>) {}

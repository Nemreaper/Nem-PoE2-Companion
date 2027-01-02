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
//!   - `<= 2 MiB` streaming cap on planner JSON, uniques DB, & build-guide SSR HTML.
//!   - Profile responses cached on disk under `<data_dir>/maxroll-cache/` respecting
//!     `s-maxage=300` (minimum 300-second TTL).
//!   - Static `data.min.json` cached permanently by content hash (`max-age=31536000`) via
//!     [`load_or_fetch_maxroll_static_data_with`] on demand when a build contains opaque
//!     internal item/socket IDs, with graceful offline fallback and import warnings.
//! - **Honors all `v0.5.0`–`v0.5.5` domain invariants:**
//!   - `passives.variants[].history[]` -> click-by-click `skill_id` order with post-respec
//!     prefix connectivity repair (`F6`) and Act-aligned ascendancy slicing (`F4`/`F5`).
//!   - `attributes{}` (`0=Str`, `1=Dex`, `2=Int`) -> strictly `ADR-0006` non-counted
//!     tooltip hints (`recommended_attribute_hints`) filtered to allocated attribute nodes (`F7`).
//!   - `passives.variants[].jewels` -> preserved per-step socketed jewels (`F8`).
//!   - `skills.steps[]` -> leveling stages + gem links resolved via `gems_1_0.json.gz`,
//!     unified spirit gem classification (`F1`), and preserved `weaponSet` (`F2`).
//!   - `equipment.variants[]` -> primary-first `#1`–`#6` slot priorities without `Weapon2`/`Ring2`
//!     collisions (`F10`/`F11`), opt-in reference gear with separate `implicit_mods` and
//!     `socketed_items` (`F13`), human base/unique names (`F9`), and Trade2-ready stats (`F14`).
//!   - Guide prose, tailored per-stage notes, and Eclipse Blade parity fields (`F3`/`F15`).
//!   - Act 3–4 `questMods` -> mapped into the Verified 6-Row Campaign Quest Choices.
//!   - Non-silent fallback telemetry via `MaxrollImportReceipt::warnings` (`F16`).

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

use crate::bonuses::{infer_act_from_bracket, parse_act_from_hint, quest_choice_option};
use crate::gear_paste::{EquippedItem, EquippedSlot, ItemDefenseStats, ItemRarity};
use crate::gem_catalog::load_embedded_gem_catalog;
use crate::importers::{
    canonical_ascendancy_name, derive_pob2_item_class, is_known_spirit_gem,
    realistic_campaign_ascendancy_budget, realistic_campaign_main_passive_budget,
};
use crate::model::{
    AttributeChoice, BuildPack, BuildSource, GearSlot, GearSlotPriority, LevelBracket,
    PassiveJewel, PassiveMilestone, PassiveTreeStep, SkillLink, SpiritGemEntry,
};
use crate::regex_builder::{
    POE2_REGEX_MAX_CHARS, base_hint_to_tokens, sanitize_literal_token, stat_phrase_to_token,
    validate_poe2_regex,
};
use crate::storage::atomic_write_with_backup;
use crate::trade_search::resolve_trade2_stat_id;
use crate::tree_graph::{NodeKind, PassiveTreeGraph, load_embedded_tree};

/// Subdirectory inside `AppPaths::data_dir` storing Maxroll profile & static-data caches.
pub const MAXROLL_CACHE_DIRNAME: &str = "maxroll-cache";

/// Minimum profile cache TTL (`s-maxage=300` per `Maxroll-Schema-Spec.md`).
pub const MAXROLL_PROFILE_TTL_SECS: u64 = 300;

/// Hard upper bound (`2 MiB`) enforced while streaming planner JSON or build-guide SSR HTML.
pub const MAXROLL_MAX_PROFILE_BYTES: usize = 2 * 1024 * 1024;

/// Hard upper bound (`32 MiB`) enforced when fetching optional hash-pinned `data.min.json`.
pub const MAXROLL_MAX_STATIC_DATA_BYTES: usize = 32 * 1024 * 1024;

/// Default hash-pinned Maxroll PoE 2 `1.0` `data.min.json` asset hash (cached permanently).
pub const MAXROLL_DEFAULT_STATIC_DATA_HASH: &str = "1caa52f3";

/// Default Maxroll PoE 2 `1.0` unique-items database profile ID (`planners.maxroll.gg/profiles/load/poe2/iac3702w`).
pub const MAXROLL_DEFAULT_UNIQUES_PROFILE_ID: &str = "iac3702w";

/// User-Agent sent on user-initiated Maxroll HTTPS requests.
pub const MAXROLL_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Nem-PoE2-Companion/",
    env!("CARGO_PKG_VERSION")
);

const ALLOWED_MAXROLL_HOSTS: &[&str] =
    &["maxroll.gg", "planners.maxroll.gg", "assets-ng.maxroll.gg"];
const ALLOWED_LOOT_FILTER_HOSTS: &[&str] = &[
    "www.pathofexile.com",
    "pathofexile.com",
    "www.filterblade.xyz",
    "filterblade.xyz",
    "maxroll.gg",
    "www.maxroll.gg",
];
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
    /// Deduplicated, human-readable fallback/truncation warnings emitted during import (`F16`).
    pub warnings: Vec<String>,
}

/// Result returned by offline Maxroll parse helpers that also report fallback warnings (`F16`).
#[derive(Debug, Clone, PartialEq)]
pub struct MaxrollParsedBuild {
    pub pack: BuildPack,
    pub warnings: Vec<String>,
}

/// Result returned by [`load_or_fetch_maxroll_static_data_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxrollStaticDataReceipt {
    pub asset_hash: String,
    pub cache_path: PathBuf,
    pub bytes: Vec<u8>,
    pub from_cache: bool,
}

/// In-memory lookup index built from Maxroll `data.min.json` and/or unique database payloads (`F9`).
#[derive(Debug, Clone, Default)]
pub struct MaxrollStaticCatalog {
    /// Full `Metadata/Items/...` path (lowercased) -> human base item / socket / jewel name.
    base_names: HashMap<String, String>,
    /// Leaf segment (e.g. `fourspear10`) -> human base item / socket / jewel name.
    base_leaf_names: HashMap<String, String>,
    /// Full `Metadata/Items/...` path (lowercased) -> canonical PoE 2 item class name.
    base_item_classes: HashMap<String, String>,
    /// Leaf segment (lowercased) -> canonical PoE 2 item class name.
    base_leaf_item_classes: HashMap<String, String>,
    /// Unique internal ID (lowercased, e.g. `fouruniquebelt24`) -> human unique name (`Mageblood`).
    unique_names: HashMap<String, String>,
}

#[derive(Deserialize)]
struct StaticJsonRootCheck {}

#[derive(Deserialize, Default)]
struct StaticDataMinPayload {
    #[serde(default)]
    items: HashMap<String, StaticDataItemEntry>,
    #[serde(default)]
    item_classes: HashMap<String, StaticDataItemClassEntry>,
    #[serde(default)]
    uniques: HashMap<String, StaticDataUniqueEntry>,
}

#[derive(Deserialize, Default)]
struct StaticDataItemEntry {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    item_class: Option<String>,
}

#[derive(Deserialize, Default)]
struct StaticDataItemClassEntry {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize, Default)]
struct StaticDataUniqueEntry {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "oldIds", default)]
    old_ids: Vec<String>,
}

impl MaxrollStaticCatalog {
    /// Loads `items`, `item_classes`, and optional `uniques` tables from Maxroll `data.min.json` bytes.
    pub fn load_data_min_bytes(&mut self, bytes: &[u8]) -> Result<(), MaxrollError> {
        let payload: StaticDataMinPayload = serde_json::from_slice(bytes).map_err(|e| {
            MaxrollError::InvalidJson(format!("invalid data.min.json payload: {e}"))
        })?;

        let class_names: HashMap<String, String> = payload
            .item_classes
            .into_iter()
            .filter_map(|(k, v)| {
                let n = v.name?.trim().to_string();
                if n.is_empty() {
                    None
                } else {
                    Some((k.to_ascii_lowercase(), n))
                }
            })
            .collect();

        for (path, entry) in payload.items {
            let path_low = path.trim().to_ascii_lowercase();
            let leaf_low = path
                .trim()
                .rsplit('/')
                .next()
                .unwrap_or(path.trim())
                .to_ascii_lowercase();
            if let Some(raw_name) = entry.name {
                let name = raw_name.trim().to_string();
                if !name.is_empty() {
                    self.base_names.insert(path_low.clone(), name.clone());
                    self.base_leaf_names.entry(leaf_low.clone()).or_insert(name);
                }
            }
            if let Some(raw_ic) = entry.item_class {
                let resolved_ic = class_names
                    .get(&raw_ic.trim().to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_else(|| canonicalize_static_item_class(&raw_ic));
                if !resolved_ic.is_empty() {
                    self.base_item_classes.insert(path_low, resolved_ic.clone());
                    self.base_leaf_item_classes
                        .entry(leaf_low)
                        .or_insert(resolved_ic);
                }
            }
        }

        for (uid, entry) in payload.uniques {
            if let Some(name) = entry.name.map(|s| s.trim().to_string())
                && !name.is_empty()
            {
                self.unique_names
                    .insert(uid.trim().to_ascii_lowercase(), name.clone());
                for old in entry.old_ids {
                    self.unique_names
                        .insert(old.trim().to_ascii_lowercase(), name.clone());
                }
            }
        }
        Ok(())
    }

    /// Loads unique item ID -> human name mappings from a Maxroll uniques profile (`iac3702w`)
    /// or direct JSON map (`{"FourUniqueBelt24": {"name": "Mageblood"}}`).
    pub fn load_uniques_bytes(&mut self, bytes: &[u8]) -> Result<(), MaxrollError> {
        let root: Value = serde_json::from_slice(bytes)
            .map_err(|e| MaxrollError::InvalidJson(format!("invalid uniques JSON: {e}")))?;
        let data_val = match root.get("data") {
            Some(Value::String(s)) => serde_json::from_str::<Value>(s).map_err(|e| {
                MaxrollError::InvalidJson(format!("invalid double-encoded uniques data: {e}"))
            })?,
            Some(Value::Object(_)) => root.get("data").cloned().unwrap(),
            _ => root,
        };
        let Some(map) = data_val.as_object() else {
            return Ok(());
        };
        for (uid, val) in map {
            if uid.starts_with("__") {
                continue;
            }
            if let Some(name) = val.as_str() {
                let clean = name.trim();
                if !clean.is_empty() {
                    self.unique_names
                        .insert(uid.trim().to_ascii_lowercase(), clean.to_string());
                }
                continue;
            }
            if let Some(obj) = val.as_object()
                && let Some(name) = obj.get("name").and_then(Value::as_str).map(str::trim)
                && !name.is_empty()
            {
                self.unique_names
                    .insert(uid.trim().to_ascii_lowercase(), name.to_string());
                if let Some(old_ids) = obj.get("oldIds").and_then(Value::as_array) {
                    for old in old_ids {
                        if let Some(old_s) = old.as_str().map(str::trim)
                            && !old_s.is_empty()
                        {
                            self.unique_names
                                .insert(old_s.to_ascii_lowercase(), name.to_string());
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn has_bases(&self) -> bool {
        !self.base_names.is_empty()
    }

    pub fn lookup_base_name(&self, raw_base: &str) -> Option<&str> {
        let trimmed = raw_base.trim();
        if trimmed.is_empty() {
            return None;
        }
        let low = trimmed.to_ascii_lowercase();
        if let Some(hit) = self.base_names.get(&low) {
            return Some(hit.as_str());
        }
        let leaf = trimmed
            .rsplit('/')
            .next()
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        self.base_leaf_names.get(&leaf).map(String::as_str)
    }

    pub fn lookup_item_class(&self, raw_base: &str) -> Option<&str> {
        let trimmed = raw_base.trim();
        if trimmed.is_empty() {
            return None;
        }
        let low = trimmed.to_ascii_lowercase();
        if let Some(hit) = self.base_item_classes.get(&low) {
            return Some(hit.as_str());
        }
        let leaf = trimmed
            .rsplit('/')
            .next()
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        self.base_leaf_item_classes.get(&leaf).map(String::as_str)
    }

    pub fn lookup_unique_name(&self, unique_id: &str) -> Option<&str> {
        let low = unique_id.trim().to_ascii_lowercase();
        if low.is_empty() {
            return None;
        }
        self.unique_names.get(&low).map(String::as_str)
    }
}

fn canonicalize_static_item_class(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "spear" | "spears" => "Spears".to_string(),
        "bow" | "bows" => "Bows".to_string(),
        "crossbow" | "crossbows" => "Crossbows".to_string(),
        "quarterstaff" | "quarterstaves" | "warstaff" => "Quarterstaves".to_string(),
        "staff" | "staves" => "Staves".to_string(),
        "wand" | "wands" => "Wands".to_string(),
        "sceptre" | "sceptres" => "Sceptres".to_string(),
        "dagger" | "daggers" => "Daggers".to_string(),
        "claw" | "claws" => "Claws".to_string(),
        "flail" | "flails" => "Flails".to_string(),
        "one hand sword" | "one hand swords" => "One Hand Swords".to_string(),
        "two hand sword" | "two hand swords" => "Two Hand Swords".to_string(),
        "one hand axe" | "one hand axes" => "One Hand Axes".to_string(),
        "two hand axe" | "two hand axes" => "Two Hand Axes".to_string(),
        "one hand mace" | "one hand maces" => "One Hand Maces".to_string(),
        "two hand mace" | "two hand maces" => "Two Hand Maces".to_string(),
        "quiver" | "quivers" => "Quivers".to_string(),
        "shield" | "shields" => "Shields".to_string(),
        "buckler" | "bucklers" => "Bucklers".to_string(),
        "focus" | "foci" | "focuses" => "Foci".to_string(),
        "helmet" | "helmets" => "Helmets".to_string(),
        "body armour" | "body armours" => "Body Armours".to_string(),
        "glove" | "gloves" => "Gloves".to_string(),
        "boot" | "boots" => "Boots".to_string(),
        "amulet" | "amulets" => "Amulets".to_string(),
        "ring" | "rings" => "Rings".to_string(),
        "belt" | "belts" => "Belts".to_string(),
        "lifeflask" | "life flask" | "life flasks" => "Life Flasks".to_string(),
        "manaflask" | "mana flask" | "mana flasks" => "Mana Flasks".to_string(),
        "charm" | "charms" | "utilityflask" => "Charms".to_string(),
        "jewel" | "jewels" => "Jewels".to_string(),
        other => other.to_string(),
    }
}

/// Structured, deduplicated warning collector surfaced in [`MaxrollImportReceipt::warnings`] (`F16`).
#[derive(Debug, Default)]
struct MaxrollImportWarnings {
    notices: Vec<String>,
    unresolved_bases: BTreeSet<String>,
    unresolved_uniques: BTreeSet<String>,
    unresolved_sockets: BTreeSet<String>,
    unresolved_gems: BTreeSet<String>,
    unmapped_priority_stats: BTreeSet<String>,
    truncated_stages: Vec<String>,
    dropped_attribute_hints: usize,
}

impl MaxrollImportWarnings {
    fn push_notice(&mut self, msg: String) {
        if !msg.trim().is_empty() && !self.notices.contains(&msg) {
            self.notices.push(msg);
        }
    }

    fn format_examples(set: &BTreeSet<String>, limit: usize) -> String {
        let mut items: Vec<&str> = set.iter().take(limit).map(String::as_str).collect();
        if set.len() > limit {
            items.push("...");
        }
        items.join(", ")
    }

    fn into_vec(self) -> Vec<String> {
        let mut out = self.notices;
        if !self.unresolved_bases.is_empty() {
            out.push(format!(
                "{} item base ID(s) fell back to internal names ({}).",
                self.unresolved_bases.len(),
                Self::format_examples(&self.unresolved_bases, 4)
            ));
        }
        if !self.unresolved_uniques.is_empty() {
            out.push(format!(
                "{} unique item ID(s) fell back to internal IDs ({}).",
                self.unresolved_uniques.len(),
                Self::format_examples(&self.unresolved_uniques, 4)
            ));
        }
        if !self.unresolved_sockets.is_empty() {
            out.push(format!(
                "{} socketed rune/soul core ID(s) used humanized fallback names ({}).",
                self.unresolved_sockets.len(),
                Self::format_examples(&self.unresolved_sockets, 4)
            ));
        }
        if !self.unresolved_gems.is_empty() {
            out.push(format!(
                "{} gem ID(s) were not in the embedded catalog ({}).",
                self.unresolved_gems.len(),
                Self::format_examples(&self.unresolved_gems, 4)
            ));
        }
        if !self.unmapped_priority_stats.is_empty() {
            out.push(format!(
                "{} priority stat ID(s) fell back to humanized labels ({}).",
                self.unmapped_priority_stats.len(),
                Self::format_examples(&self.unmapped_priority_stats, 4)
            ));
        }
        for trunc in self.truncated_stages {
            out.push(trunc);
        }
        if self.dropped_attribute_hints > 0 {
            out.push(format!(
                "Skipped {} stale or unallocated +5 Attribute hint(s).",
                self.dropped_attribute_hints
            ));
        }
        out
    }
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

/// Validates a Maxroll source URL (`https://`, allowlisted Maxroll host, no
/// control chars, whitespace, userinfo, or custom ports) before exposing or
/// opening it externally.
pub fn validate_maxroll_source_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let url = validate_maxroll_fetch_url(trimmed).ok()?;
    Some(url.to_string())
}

fn has_unsafe_path_encoding_or_traversal(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("..")
        || lower.contains('\\')
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || lower.contains("%25")
        || lower.contains("%00")
}

/// Normalizes and validates a Maxroll `lootfilterLinks` entry into a safe
/// `https://` URL on an allowlisted filter host (`pathofexile.com`,
/// `filterblade.xyz`, `maxroll.gg`).
///
/// Maps live Maxroll relative GGG shorthand slugs:
/// - `poe-item-filter/<id>` -> `https://www.pathofexile.com/item-filter/<id>`
/// - `poe-account/<rest>` -> `https://www.pathofexile.com/account/<rest>`
///
/// Rejects non-HTTPS schemes (`http:`, `javascript:`, `file:`, etc.), userinfo,
/// custom ports, control characters, embedded whitespace, raw or percent-encoded
/// path traversal (`..`, `%2e`, `%2f`, `%5c`, `%25`, `\`) in the URL path, and
/// disallowed hosts or `pathofexile.com` paths outside `/item-filter/` and
/// `/account/`.
pub fn normalize_and_validate_loot_filter_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }

    let candidate = if trimmed
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        // Repair legacy corrupted `https://maxroll.gg/poe2/poe-item-filter/...` or
        // `https://maxroll.gg/poe2/poe-account/...` links saved by earlier versions.
        let legacy_prefix_len = "https://maxroll.gg/poe2/".len();
        if let Some(prefix) = trimmed.get(..legacy_prefix_len)
            && prefix.eq_ignore_ascii_case("https://maxroll.gg/poe2/")
            && let Some(rest) = trimmed.get(legacy_prefix_len..)
        {
            let rest_low = rest.to_ascii_lowercase();
            if rest_low.starts_with("poe-item-filter/") || rest_low.starts_with("poe-account/") {
                return normalize_and_validate_loot_filter_url(rest);
            }
        }
        trimmed.to_string()
    } else {
        // Reject any other scheme (http:, javascript:, file:, data:, etc.).
        if trimmed.contains(':') {
            return None;
        }
        let slug = trimmed.trim_start_matches('/');
        if slug.is_empty() {
            return None;
        }
        let item_filter_prefix = "poe-item-filter/";
        let account_prefix = "poe-account/";
        if slug
            .get(..item_filter_prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(item_filter_prefix))
        {
            let rest = slug.get(item_filter_prefix.len()..)?;
            if rest.is_empty() {
                return None;
            }
            format!("https://www.pathofexile.com/item-filter/{rest}")
        } else if slug
            .get(..account_prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(account_prefix))
        {
            let rest = slug.get(account_prefix.len()..)?;
            if rest.is_empty() {
                return None;
            }
            format!("https://www.pathofexile.com/account/{rest}")
        } else {
            return None;
        }
    };

    // Screen the raw path segment (excluding query `?` and fragment `#`) before
    // `Url::parse` normalizes dot-segments like `/item-filter/../logout`.
    let raw_before_qf = candidate.split(['?', '#']).next().unwrap_or(&candidate);
    let raw_path = raw_before_qf
        .get(8..)
        .and_then(|after_scheme| after_scheme.find('/').and_then(|i| after_scheme.get(i..)))
        .unwrap_or("");
    if has_unsafe_path_encoding_or_traversal(raw_path) {
        return None;
    }

    let url = Url::parse(&candidate).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?;
    if !ALLOWED_LOOT_FILTER_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return None;
    }

    let path = url.path();
    if has_unsafe_path_encoding_or_traversal(path)
        || path.split('/').any(|seg| seg == "." || seg == "..")
    {
        return None;
    }

    if host.eq_ignore_ascii_case("pathofexile.com")
        || host.eq_ignore_ascii_case("www.pathofexile.com")
    {
        let path_low = path.to_ascii_lowercase();
        let rest = path_low
            .strip_prefix("/item-filter/")
            .or_else(|| path_low.strip_prefix("/account/"))?;
        if !rest.split('/').any(|seg| !seg.is_empty()) {
            return None;
        }
    }

    Some(url.to_string())
}

/// Extracts `(label, validated_https_url)` from a `BuildPack::loot_filter_links`
/// entry (formatted as `"<Name>: <url>"` or a bare URL).
pub fn extract_validated_loot_filter_link(entry: &str) -> Option<(String, String)> {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((label, rest)) = trimmed.split_once(": ") {
        let url = normalize_and_validate_loot_filter_url(rest)?;
        let clean_label = label.trim();
        let display_label = if clean_label.is_empty() {
            "Author Filter".to_string()
        } else {
            clean_label.to_string()
        };
        return Some((display_label, url));
    }
    let url = normalize_and_validate_loot_filter_url(trimmed)?;
    Some(("Author Filter".to_string(), url))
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
/// (`now_secs`), honoring `s-maxage=300` profile caching on disk inside `data_dir`
/// and wiring hash-pinned static item & unique lookups (`F9`) with warning telemetry (`F16`).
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
            let (envelope, effective_url) = decode_kind_envelope(&kind, text)?;
            let mut warnings = MaxrollImportWarnings::default();
            let static_catalog =
                resolve_static_catalog_for_envelope(&envelope, data_dir, transport, &mut warnings);
            let pack = parse_maxroll_planner_value_internal(
                &envelope,
                effective_url.as_deref(),
                static_catalog.as_ref(),
                &mut warnings,
            )?;
            return Ok(MaxrollImportReceipt {
                pack,
                source_url: kind.canonical_url().to_string(),
                from_cache: true,
                cache_ttl_secs: entry.ttl_secs,
                warnings: warnings.into_vec(),
            });
        }
    }

    // Fetch live from validated Maxroll endpoint.
    let resp = transport.get_bytes(kind.fetch_url(), MAXROLL_MAX_PROFILE_BYTES)?;
    let ttl_secs = parse_cache_control_ttl_secs(resp.cache_control.as_deref());
    let body_text = std::str::from_utf8(&resp.body)
        .map_err(|e| MaxrollError::InvalidJson(format!("non-UTF-8 response: {e}")))?;

    let (envelope, effective_url) = decode_kind_envelope(&kind, body_text)?;
    let mut warnings = MaxrollImportWarnings::default();
    let static_catalog =
        resolve_static_catalog_for_envelope(&envelope, data_dir, transport, &mut warnings);
    let pack = parse_maxroll_planner_value_internal(
        &envelope,
        effective_url.as_deref(),
        static_catalog.as_ref(),
        &mut warnings,
    )?;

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
        warnings: warnings.into_vec(),
    })
}

fn decode_kind_envelope(
    kind: &MaxrollUrlKind,
    text: &str,
) -> Result<(Value, Option<String>), MaxrollError> {
    match kind {
        MaxrollUrlKind::Planner { canonical_url, .. } => {
            let root: Value = serde_json::from_str(text.trim())
                .map_err(|e| MaxrollError::InvalidJson(e.to_string()))?;
            Ok((root, Some(canonical_url.clone())))
        }
        MaxrollUrlKind::BuildGuide { canonical_url, .. } => {
            let (profile_val, block_link) = extract_maxroll_guide_remix_profile(text)?;
            let url = Some(canonical_url.clone()).or(block_link);
            Ok((profile_val, url))
        }
    }
}

fn decode_envelope_data_value(envelope: &Value) -> Result<Value, MaxrollError> {
    let env_obj = envelope
        .as_object()
        .ok_or_else(|| MaxrollError::InvalidJson("planner root must be a JSON object".into()))?;
    match env_obj.get("data") {
        Some(Value::String(s)) => serde_json::from_str(s).map_err(|e| {
            MaxrollError::InvalidJson(format!("double-encoded data JSON invalid: {e}"))
        }),
        Some(Value::Object(_)) => Ok(env_obj.get("data").cloned().unwrap()),
        _ => Err(MaxrollError::InvalidJson(
            "missing or invalid 'data' field in Maxroll planner".into(),
        )),
    }
}

fn looks_like_opaque_internal_id(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let leaf = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if leaf.starts_with("Four")
        || leaf.starts_with("Rune")
        || leaf.starts_with("SoulCore")
        || leaf.starts_with("Talisman")
        || leaf.starts_with("Jewel")
        || leaf.starts_with("Augment")
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("/soulcores/") || lower.contains("/jewels/") {
        return true;
    }
    // Internal paths ending with digits (e.g. `FourSpear10`, `Ring6`, `Belt1`)
    trimmed.contains('/') && leaf.chars().any(|c| c.is_ascii_digit())
}

fn envelope_static_data_needs(envelope: &Value) -> (bool, Vec<String>) {
    let Ok(data_val) = decode_envelope_data_value(envelope) else {
        return (false, Vec::new());
    };
    let Some(items) = data_val.get("items").and_then(Value::as_object) else {
        return (false, Vec::new());
    };
    let mut needs_bases = false;
    let mut unresolved_unique_ids = Vec::new();
    for item in items.values() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        if let Some(base) = obj.get("base").and_then(Value::as_str)
            && looks_like_opaque_internal_id(base)
        {
            needs_bases = true;
        }
        if obj
            .get("sockets")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
        {
            needs_bases = true;
        }
        if let Some(uid) = obj.get("unique").and_then(Value::as_str).map(str::trim)
            && looks_like_opaque_internal_id(uid)
        {
            let has_human_name = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .is_some_and(|n| !n.is_empty() && !looks_like_opaque_internal_id(n));
            if !has_human_name {
                unresolved_unique_ids.push(uid.to_string());
            }
        }
    }
    (needs_bases, unresolved_unique_ids)
}

fn try_load_cached_static_data(data_dir: &Path) -> Option<MaxrollStaticCatalog> {
    let static_dir = data_dir.join(MAXROLL_CACHE_DIRNAME).join("static");
    let mut catalog = MaxrollStaticCatalog::default();
    let mut loaded_any = false;

    let preferred = static_dir.join(format!("data-{MAXROLL_DEFAULT_STATIC_DATA_HASH}.min.json"));
    let data_path = if preferred.is_file() {
        Some(preferred)
    } else {
        fs::read_dir(&static_dir).ok().and_then(|rd| {
            rd.filter_map(Result::ok).map(|e| e.path()).find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("data-") && n.ends_with(".min.json"))
            })
        })
    };

    if let Some(path) = data_path
        && let Ok(bytes) = fs::read(path)
        && catalog.load_data_min_bytes(&bytes).is_ok()
    {
        loaded_any = true;
    }

    let uniques_path =
        static_dir.join(format!("uniques-{MAXROLL_DEFAULT_UNIQUES_PROFILE_ID}.json"));
    if uniques_path.is_file()
        && let Ok(bytes) = fs::read(uniques_path)
        && catalog.load_uniques_bytes(&bytes).is_ok()
    {
        loaded_any = true;
    }

    loaded_any.then_some(catalog)
}

fn resolve_static_catalog_for_envelope<T: MaxrollTransport>(
    envelope: &Value,
    data_dir: &Path,
    transport: &T,
    warnings: &mut MaxrollImportWarnings,
) -> Option<MaxrollStaticCatalog> {
    let mut catalog = try_load_cached_static_data(data_dir).unwrap_or_default();
    let (needs_bases, needed_uniques) = envelope_static_data_needs(envelope);

    if needs_bases && !catalog.has_bases() {
        match load_or_fetch_maxroll_static_data_with(
            transport,
            data_dir,
            MAXROLL_DEFAULT_STATIC_DATA_HASH,
        ) {
            Ok(receipt) => {
                if let Err(err) = catalog.load_data_min_bytes(&receipt.bytes) {
                    warnings.push_notice(format!(
                        "Maxroll static item catalog parse failed ({err}); falling back to internal item names."
                    ));
                }
            }
            Err(err) => {
                warnings.push_notice(format!(
                    "Maxroll static item catalog unavailable ({err}); falling back to internal item names."
                ));
            }
        }
    }

    let missing_unique = needed_uniques
        .iter()
        .any(|uid| catalog.lookup_unique_name(uid).is_none());
    if missing_unique {
        match load_or_fetch_maxroll_uniques_with(
            transport,
            data_dir,
            MAXROLL_DEFAULT_UNIQUES_PROFILE_ID,
        ) {
            Ok(bytes) => {
                if let Err(err) = catalog.load_uniques_bytes(&bytes) {
                    warnings.push_notice(format!(
                        "Maxroll unique item database parse failed ({err}); some unique names fell back to internal IDs."
                    ));
                }
            }
            Err(err) => {
                warnings.push_notice(format!(
                    "Maxroll unique item database unavailable ({err}); some unique names fell back to internal IDs."
                ));
            }
        }
    }

    if catalog.has_bases() || !catalog.unique_names.is_empty() {
        Some(catalog)
    } else {
        None
    }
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
        let _: StaticJsonRootCheck = serde_json::from_slice(&bytes)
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
    let _: StaticJsonRootCheck = serde_json::from_slice(&resp.body)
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

/// Loads and caches Maxroll's PoE 2 unique-items database profile (`iac3702w`) under
/// `<data_dir>/maxroll-cache/static/uniques-<id>.json`, fetching ONLY on cache miss.
pub fn load_or_fetch_maxroll_uniques_with<T: MaxrollTransport>(
    transport: &T,
    data_dir: &Path,
    profile_id: &str,
) -> Result<Vec<u8>, MaxrollError> {
    let clean_id = profile_id.trim();
    if clean_id.len() < 4 || !is_safe_slug(clean_id, 64) {
        return Err(MaxrollError::InvalidAssetHash(profile_id.to_string()));
    }
    let static_dir = data_dir.join(MAXROLL_CACHE_DIRNAME).join("static");
    let cache_path = static_dir.join(format!("uniques-{clean_id}.json"));
    if cache_path.is_file() {
        let bytes = fs::read(&cache_path).map_err(|e| MaxrollError::Io(e.to_string()))?;
        let _: StaticJsonRootCheck = serde_json::from_slice(&bytes)
            .map_err(|e| MaxrollError::InvalidJson(format!("cached uniques JSON corrupt: {e}")))?;
        return Ok(bytes);
    }

    let url = format!("https://planners.maxroll.gg/profiles/load/poe2/{clean_id}");
    let resp = transport.get_bytes(&url, MAXROLL_MAX_PROFILE_BYTES)?;
    let _: StaticJsonRootCheck = serde_json::from_slice(&resp.body)
        .map_err(|e| MaxrollError::InvalidJson(format!("invalid uniques JSON payload: {e}")))?;

    fs::create_dir_all(&static_dir).map_err(|e| MaxrollError::Io(e.to_string()))?;
    atomic_write_with_backup(&cache_path, &resp.body)
        .map_err(|e| MaxrollError::Io(e.to_string()))?;
    Ok(resp.body)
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
    parse_maxroll_guide_html_with_warnings(raw_html, source_url, None).map(|r| r.pack)
}

/// Parses a Maxroll PoE 2 Build Guide SSR HTML page with optional static catalog
/// and returns both the [`BuildPack`] and deduplicated fallback warnings (`F16`).
pub fn parse_maxroll_guide_html_with_warnings(
    raw_html: &str,
    source_url: Option<&str>,
    static_catalog: Option<&MaxrollStaticCatalog>,
) -> Result<MaxrollParsedBuild, MaxrollError> {
    let (profile_val, block_link) = extract_maxroll_guide_remix_profile(raw_html)?;
    let effective_url = source_url.or(block_link.as_deref());
    parse_maxroll_planner_value_with_warnings(&profile_val, effective_url, static_catalog)
}

/// Parses a Maxroll PoE 2 Planner JSON response (`planners.maxroll.gg/profiles/load/poe2/{id}`),
/// handling both double-encoded string `data` and inline object `data`.
pub fn parse_maxroll_planner_json(
    raw_json: &str,
    source_url: Option<&str>,
) -> Result<BuildPack, MaxrollError> {
    parse_maxroll_planner_json_with_warnings(raw_json, source_url, None).map(|r| r.pack)
}

/// Parses a Maxroll PoE 2 Planner JSON response with optional static catalog and
/// returns both the [`BuildPack`] and deduplicated fallback warnings (`F16`).
pub fn parse_maxroll_planner_json_with_warnings(
    raw_json: &str,
    source_url: Option<&str>,
    static_catalog: Option<&MaxrollStaticCatalog>,
) -> Result<MaxrollParsedBuild, MaxrollError> {
    let root: Value = serde_json::from_str(raw_json.trim())
        .map_err(|e| MaxrollError::InvalidJson(e.to_string()))?;
    parse_maxroll_planner_value_with_warnings(&root, source_url, static_catalog)
}

/// Parses a decoded Maxroll planner profile [`Value`] into a v0.5.0 [`BuildPack`].
pub fn parse_maxroll_planner_value(
    envelope: &Value,
    source_url: Option<&str>,
) -> Result<BuildPack, MaxrollError> {
    parse_maxroll_planner_value_with_warnings(envelope, source_url, None).map(|r| r.pack)
}

/// Parses a decoded Maxroll planner profile [`Value`] with optional static catalog
/// and returns both the [`BuildPack`] and deduplicated fallback warnings (`F16`).
pub fn parse_maxroll_planner_value_with_warnings(
    envelope: &Value,
    source_url: Option<&str>,
    static_catalog: Option<&MaxrollStaticCatalog>,
) -> Result<MaxrollParsedBuild, MaxrollError> {
    let mut warnings = MaxrollImportWarnings::default();
    let pack =
        parse_maxroll_planner_value_internal(envelope, source_url, static_catalog, &mut warnings)?;
    Ok(MaxrollParsedBuild {
        pack,
        warnings: warnings.into_vec(),
    })
}

fn parse_maxroll_planner_value_internal(
    envelope: &Value,
    source_url: Option<&str>,
    static_catalog: Option<&MaxrollStaticCatalog>,
    warnings: &mut MaxrollImportWarnings,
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

    let data_val = decode_envelope_data_value(envelope)?;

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

    let (base_class, ascendancy, accepted_class_names) = map_maxroll_class(raw_class);
    let tree_graph = load_embedded_tree().ok();
    let gem_catalog = load_embedded_gem_catalog();

    // Extract top-level guide prose (`globalNotes`, `noteLists`, `lootfilterLinks`) (`F3`).
    let (guide_notes, loot_filter_links) = extract_top_level_guide_prose(&data_val);

    let mut recommended_attribute_hints: BTreeMap<u32, AttributeChoice> = BTreeMap::new();
    let mut recommended_quest_choices: BTreeMap<String, String> = BTreeMap::new();

    struct RawStage {
        name: String,
        step_only_name: String,
        min_level: u8,
        skill_links: Vec<SkillLink>,
        spirit_gems: Vec<String>,
        spirit_gem_entries: Vec<SpiritGemEntry>,
        passive_node_ids: Vec<u32>,
        weapon_set_nodes: BTreeMap<u8, Vec<u32>>,
        socketed_jewels: BTreeMap<u32, PassiveJewel>,
        gear_priorities: Vec<GearSlotPriority>,
        reference_gear: BTreeMap<EquippedSlot, EquippedItem>,
        notes: String,
        stage_sections: BTreeMap<String, String>,
        is_terminal_profile_step: bool,
    }

    // Pre-compute each profile's min_level so step slicing knows next profile's min_level cleanly.
    let profile_min_levels: Vec<u8> = profiles
        .iter()
        .enumerate()
        .map(|(p_idx, profile)| {
            let profile_name = profile
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Stage");
            extract_min_level(profile).unwrap_or_else(|| {
                infer_min_level_from_label(profile_name).unwrap_or(if p_idx == 0 { 1 } else { 66 })
            })
        })
        .collect();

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
        let profile_min_lv = profile_min_levels[p_idx];
        let next_profile_min_lv = profile_min_levels.get(p_idx + 1).copied();

        // 1. Collect Act 3-4 questMods -> Verified 6-Row Campaign Quest Choices (`02-Domain-Model.md`).
        if let Some(qmods) = profile.get("questMods") {
            extract_maxroll_quest_mods(qmods, &mut recommended_quest_choices);
        }

        // 2. Collect passive variants (exact click-by-click `history[]` + post-respec repair + jewels + hints).
        let passive_variants = collect_passive_variants(
            profile,
            profile_min_lv,
            &base_class,
            ascendancy.as_deref(),
            tree_graph,
            &items_dict,
            static_catalog,
            &mut recommended_attribute_hints,
            warnings,
        );
        if let Some(last_v) = passive_variants.last()
            && !last_v.1.ordered_ids.is_empty()
        {
            last_passives = last_v.1.clone();
        }

        // 3. Collect equipment variants -> primary-first slot priorities & reference gear items.
        let equip_variants = collect_equipment_variants(
            profile,
            profile_min_lv,
            &items_dict,
            static_catalog,
            tree_graph,
            warnings,
        );

        // 4. Profile-level Lexical coaching notes (`widgetNotes.*`) + `skillRotations` (`F3`).
        let profile_sections = extract_profile_sections(profile, gem_catalog);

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
            let notes = synthesize_stage_note(
                profile_name,
                profile_name,
                0,
                1,
                &profile_sections,
                &guide_notes,
                &[],
                &[],
                &[],
            );
            raw_stages.push(RawStage {
                name: profile_name.to_string(),
                step_only_name: profile_name.to_string(),
                min_level: profile_min_lv.clamp(1, 100),
                skill_links: Vec::new(),
                spirit_gems: Vec::new(),
                spirit_gem_entries: Vec::new(),
                passive_node_ids: snap.ordered_ids,
                weapon_set_nodes: snap.weapon_set_nodes,
                socketed_jewels: snap.socketed_jewels,
                gear_priorities,
                reference_gear,
                notes,
                stage_sections: profile_sections,
                is_terminal_profile_step: true,
            });
        } else {
            let step_count = skill_steps.len();
            let step_min_levels: Vec<u8> = skill_steps
                .iter()
                .map(|step| {
                    let step_name = step
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(profile_name);
                    extract_min_level(step)
                        .or_else(|| infer_min_level_from_label(step_name))
                        .unwrap_or(profile_min_lv)
                        .clamp(1, 100)
                })
                .collect();

            let mut prev_step_gems: HashSet<String> = HashSet::new();

            for (s_idx, step) in skill_steps.iter().enumerate() {
                let step_name = step
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(profile_name);
                let step_min_lv = step_min_levels[s_idx];
                let step_max_lv = if let Some(&next_lv) = step_min_levels.get(s_idx + 1) {
                    next_lv.saturating_sub(1).max(step_min_lv)
                } else if let Some(next_p_lv) = next_profile_min_lv {
                    next_p_lv.saturating_sub(1).max(step_min_lv)
                } else {
                    100
                };

                let (skill_links, spirit_gems, spirit_gem_entries) =
                    extract_step_gems(step, gem_catalog, warnings);

                // Track newly added gems for concise per-stage coaching notes (`F3`).
                let mut newly_added_gems: Vec<String> = Vec::new();
                for l in &skill_links {
                    let key = l.primary_gem.to_ascii_lowercase();
                    if prev_step_gems.insert(key) {
                        newly_added_gems.push(l.primary_gem.clone());
                    }
                }
                for sp in &spirit_gems {
                    let key = sp.to_ascii_lowercase();
                    if prev_step_gems.insert(key) {
                        newly_added_gems.push(sp.clone());
                    }
                }

                let snap = select_passives_for_step(
                    &passive_variants,
                    step_min_lv,
                    step_max_lv,
                    step_name,
                    s_idx,
                    step_count,
                    tree_graph,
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

                let mut stage_sections = profile_sections.clone();
                if let Some(gem_order_text) = extract_step_gem_order(step, gem_catalog) {
                    stage_sections.insert("gemOrder".to_string(), gem_order_text);
                }

                let notes = synthesize_stage_note(
                    profile_name,
                    step_name,
                    s_idx,
                    step_count,
                    &stage_sections,
                    &guide_notes,
                    &skill_links,
                    &spirit_gems,
                    &newly_added_gems,
                );

                raw_stages.push(RawStage {
                    name: stage_label,
                    step_only_name: step_name.to_string(),
                    min_level: step_min_lv,
                    skill_links,
                    spirit_gems,
                    spirit_gem_entries,
                    passive_node_ids: snap.ordered_ids,
                    weapon_set_nodes: snap.weapon_set_nodes,
                    socketed_jewels: snap.socketed_jewels,
                    gear_priorities,
                    reference_gear,
                    notes,
                    stage_sections,
                    is_terminal_profile_step: s_idx + 1 == step_count,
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
    let mut stage_jewels = Vec::with_capacity(raw_stages.len());
    let mut stage_terminal_flags = Vec::with_capacity(raw_stages.len());
    let mut tree_steps = Vec::with_capacity(raw_stages.len());

    for (idx, stage) in raw_stages.into_iter().enumerate() {
        let min_lv = stage.min_level.clamp(1, 100);
        let max_lv = 100;

        let weapon_bases = derive_weapon_bases(&stage.gear_priorities, &stage.reference_gear);
        let gear_stats = derive_stage_gear_stats(&stage.gear_priorities);
        let vendor_regex =
            build_stage_vendor_regex(&weapon_bases, &gear_stats, &stage.gear_priorities);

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
            gear_stats,
            weapon_bases,
            gear_priorities: stage.gear_priorities,
            pob2_reference_gear: stage.reference_gear,
            vendor_regex,
            notes: stage.notes,
            stage_sections: stage.stage_sections,
            pob2_spec_ordinal: None,
            pob2_skill_set_id: None,
        };
        if bk.act_hint.trim().is_empty() {
            let act = infer_act_from_bracket(&bk);
            bk.act_hint = if bk.min_level >= 66 {
                "Maps".to_string()
            } else {
                format!("Act {act}")
            };
        }
        let _ = &stage.step_only_name;
        brackets.push(bk);
        stage_weapon_sets.push(stage.weapon_set_nodes);
        stage_jewels.push(stage.socketed_jewels);
        stage_terminal_flags.push(stage.is_terminal_profile_step);
    }

    // Tighten max_level bounds cleanly from next stage's min_level, then cap campaign
    // stages strictly to `realistic_campaign_*_budget` while preserving click order (`N1`, `F5`).
    let mut prev_nodes_set: HashSet<u32> = HashSet::new();
    for i in 0..brackets.len() {
        let next_min_opt = brackets.get(i + 1).map(|b| b.min_level);
        let max_lv = if let Some(next_min) = next_min_opt {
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
            // F5: If this is the terminal step of a Campaign profile transitioning into
            // Maps/Endgame (next stage >= Lv 60) or end-of-campaign (max_level >= 54),
            // allow the full PoE 2 end-of-campaign budget (Lv 65: 88 main + 6 asc) so
            // Maps.minLevel=60 doesn't chop legitimate final Campaign nodes (e.g. Act 5+ 87 nodes).
            let effective_cap_lv = if stage_terminal_flags[i]
                && (brackets[i].max_level >= 54 || next_min_opt.is_some_and(|n| n >= 60))
            {
                brackets[i].max_level.max(65)
            } else {
                brackets[i].max_level
            };
            let before_len = brackets[i].passive_node_ids.len();
            brackets[i].passive_node_ids = cap_campaign_passives_in_order(
                &brackets[i].passive_node_ids,
                effective_cap_lv,
                tree_graph,
            );
            if brackets[i].passive_node_ids.len() < before_len {
                let dropped = before_len - brackets[i].passive_node_ids.len();
                warnings.truncated_stages.push(format!(
                    "Capped {} passive node(s) on '{}' (Lv {}-{}) to fit campaign point budget.",
                    dropped, brackets[i].act_hint, brackets[i].min_level, brackets[i].max_level
                ));
            }
        }

        // F15: Derive named Notable / Keystone / Ascendancy milestones for `passive_priority`.
        brackets[i].passive_priority = derive_passive_milestones(
            &brackets[i].id,
            &brackets[i].passive_node_ids,
            &prev_nodes_set,
            &base_class,
            ascendancy.as_deref(),
            tree_graph,
        );
        prev_nodes_set = brackets[i].passive_node_ids.iter().copied().collect();

        let filtered_ws =
            filter_weapon_set_nodes(&stage_weapon_sets[i], &brackets[i].passive_node_ids);
        let filtered_jewels =
            filter_socketed_jewels(&stage_jewels[i], &brackets[i].passive_node_ids);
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
            socketed_jewels: filtered_jewels,
            note: None,
        });
    }

    // F7: Filter `recommended_attribute_hints` strictly to allocated `is_attribute` nodes!
    let all_allocated_nodes: HashSet<u32> = brackets
        .iter()
        .flat_map(|b| b.passive_node_ids.iter().copied())
        .collect();
    let hints_before = recommended_attribute_hints.len();
    recommended_attribute_hints.retain(|&sid, _| {
        if !all_allocated_nodes.contains(&sid) {
            return false;
        }
        tree_graph
            .map(|g| g.node_by_skill_id(sid).is_some_and(|n| n.is_attribute))
            .unwrap_or(true)
    });
    warnings.dropped_attribute_hints +=
        hints_before.saturating_sub(recommended_attribute_hints.len());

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
        guide_notes,
        loot_filter_links,
        armor_defense_archetype: None,
        raw_pob2_xml_b64_gz: None,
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

// ============================================================================
// F3 & F15 — Guide Prose, Per-Stage Notes & Eclipse Blade Parity Builders
// ============================================================================

fn normalize_prose_text(raw: &str) -> String {
    let replaced = raw.replace('\u{00a0}', " ");
    let mut lines: Vec<String> = Vec::new();
    for line in replaced.lines() {
        let collapsed: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            lines.push(collapsed);
        }
    }
    lines.join("\n")
}

fn truncate_prose_concise(raw: &str, max_chars: usize) -> String {
    let cleaned = raw
        .replace('\n', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    let truncated: String = cleaned.chars().take(max_chars.saturating_sub(1)).collect();
    if let Some(pos) = truncated.rfind(['.', '!', ';', ' '])
        && pos > max_chars / 2
    {
        let cut = truncated[..pos].trim_end();
        return if cut.ends_with('.') || cut.ends_with('!') {
            cut.to_string()
        } else {
            format!("{cut}…")
        };
    }
    format!("{}…", truncated.trim_end())
}

fn extract_top_level_guide_prose(data_val: &Value) -> (BTreeMap<String, String>, Vec<String>) {
    let mut guide_notes = BTreeMap::new();
    if let Some(gn) = data_val.get("globalNotes").and_then(Value::as_object) {
        for key in ["intro", "summary"] {
            if let Some(val) = gn.get(key) {
                let text = normalize_prose_text(&extract_lexical_plain_text(val));
                if !text.is_empty() {
                    guide_notes.insert(key.to_string(), text);
                }
            }
        }
    }

    if let Some(nl) = data_val.get("noteLists").and_then(Value::as_object) {
        for key in ["faqs", "changelog"] {
            if let Some(arr) = nl.get(key).and_then(Value::as_array) {
                let mut entries = Vec::new();
                for item in arr {
                    let title = item
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or_default();
                    let body = item
                        .get("text")
                        .map(extract_lexical_plain_text)
                        .map(|s| normalize_prose_text(&s))
                        .unwrap_or_default();
                    if !title.is_empty() && !body.is_empty() {
                        entries.push(format!("{title}: {body}"));
                    } else if !body.is_empty() {
                        entries.push(body);
                    } else if !title.is_empty() {
                        entries.push(title.to_string());
                    }
                }
                if !entries.is_empty() {
                    guide_notes.insert(key.to_string(), entries.join("\n\n"));
                }
            }
        }
    }

    let mut loot_links = Vec::new();
    if let Some(links) = data_val.get("lootfilterLinks").and_then(Value::as_array) {
        for entry in links {
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Loot Filter");
            let link = entry
                .get("link")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(raw_link) = link
                && let Some(full_url) = normalize_and_validate_loot_filter_url(raw_link)
            {
                loot_links.push(format!("{name}: {full_url}"));
            }
        }
    }

    (guide_notes, loot_links)
}

fn extract_profile_sections(
    profile: &Value,
    gem_catalog: &crate::gem_catalog::GemCatalog,
) -> BTreeMap<String, String> {
    let mut sections = BTreeMap::new();
    if let Some(wn) = profile.get("widgetNotes").and_then(Value::as_object) {
        for key in [
            "skills",
            "equipment",
            "passives",
            "ascendancy",
            "skillPriority",
        ] {
            if let Some(val) = wn.get(key) {
                let text = normalize_prose_text(&extract_lexical_plain_text(val));
                if !text.is_empty() {
                    sections.insert(key.to_string(), text);
                }
            }
        }
    }

    let lexical_rotations = profile
        .get("widgetNotes")
        .and_then(|wn| wn.get("skills"))
        .map(extract_lexical_rotation_lines)
        .unwrap_or_default();

    let mut legacy_rotations = Vec::new();
    if let Some(rotations) = profile.get("skillRotations").and_then(Value::as_array) {
        for rot in rotations {
            let rot_name = rot
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Rotation");
            let mut steps = Vec::new();
            if let Some(groups) = rot.get("groups").and_then(Value::as_array) {
                for g in groups {
                    let mut group_gems: Vec<(String, usize)> = Vec::new();
                    if let Some(gems) = g.get("gems").and_then(Value::as_array) {
                        for gm in gems {
                            let raw_id = gm
                                .get("id")
                                .or_else(|| gm.get("name"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .unwrap_or_default();
                            if raw_id.is_empty()
                                || raw_id
                                    .eq_ignore_ascii_case("Metadata/Items/Gems/SkillGemDodgeRoll")
                            {
                                continue;
                            }
                            let display = gem_catalog
                                .lookup(raw_id)
                                .map(|e| e.name.clone())
                                .unwrap_or_else(|| humanize_maxroll_gem_id(raw_id));
                            if let Some(existing) = group_gems
                                .iter_mut()
                                .find(|(name, _)| name.eq_ignore_ascii_case(&display))
                            {
                                existing.1 += 1;
                            } else {
                                group_gems.push((display, 1));
                            }
                        }
                    }
                    let extra = g
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or_default();
                    let formatted_gems: Vec<String> = group_gems
                        .iter()
                        .map(|(name, count)| {
                            if *count > 1 {
                                format!("{name} x{count}")
                            } else {
                                name.clone()
                            }
                        })
                        .collect();
                    let gem_chain = formatted_gems.join(" + ");
                    let redundant_hint = !extra.is_empty()
                        && ((group_gems.len() == 1
                            && extra.eq_ignore_ascii_case(&group_gems[0].0))
                            || extra.eq_ignore_ascii_case(&gem_chain));
                    if !gem_chain.is_empty() && !extra.is_empty() && !redundant_hint {
                        steps.push(format!("{gem_chain} ({extra})"));
                    } else if !gem_chain.is_empty() {
                        steps.push(gem_chain);
                    } else if !extra.is_empty() {
                        steps.push(extra.to_string());
                    }
                }
            }
            if !steps.is_empty() {
                legacy_rotations.push(format!("{rot_name}: {}", steps.join(" -> ")));
            }
        }
    }

    let merged_rotations = merge_lexical_and_legacy_rotations(lexical_rotations, legacy_rotations);
    if !merged_rotations.is_empty() {
        sections.insert("rotations".to_string(), merged_rotations.join("\n"));
    }

    sections
}

fn extract_step_gem_order(
    step: &Value,
    gem_catalog: &crate::gem_catalog::GemCatalog,
) -> Option<String> {
    let arr = step.get("gemOrder").and_then(Value::as_array)?;
    let mut names = Vec::new();
    for entry in arr {
        let raw_id = entry
            .as_str()
            .or_else(|| entry.get("id").and_then(Value::as_str))
            .map(str::trim)
            .unwrap_or_default();
        if raw_id.is_empty() {
            continue;
        }
        let display = gem_catalog
            .lookup(raw_id)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| humanize_maxroll_gem_id(raw_id));
        if !names.contains(&display) {
            names.push(display);
        }
    }
    (!names.is_empty()).then(|| names.join(", "))
}

#[allow(clippy::too_many_arguments)]
fn synthesize_stage_note(
    profile_name: &str,
    step_name: &str,
    s_idx: usize,
    step_count: usize,
    sections: &BTreeMap<String, String>,
    guide_notes: &BTreeMap<String, String>,
    skill_links: &[SkillLink],
    spirit_gems: &[String],
    newly_added_gems: &[String],
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let act_num = parse_act_from_hint(step_name);

    // 1. Act-aligned Ascendancy line if `widgetNotes.ascendancy` mentions this Act.
    if let Some(asc_text) = sections.get("ascendancy") {
        let act_token = act_num.map(|a| format!("act {a}"));
        let prof_low = profile_name.to_ascii_lowercase();
        let matched_lines: Vec<&str> = asc_text
            .lines()
            .filter(|line| {
                let l = line.to_ascii_lowercase();
                if let Some(tok) = &act_token {
                    l.contains(tok.as_str())
                } else if prof_low.contains("endgame") || prof_low.contains("aspirational") {
                    l.contains("endgame")
                } else {
                    false
                }
            })
            .collect();
        if !matched_lines.is_empty() {
            parts.push(format!("Ascendancy: {}", matched_lines.join(" / ")));
        }
    }

    // 2. Stage-relevant coaching highlight from `widgetNotes.*` or `skillRotations`.
    if step_count <= 1 || s_idx == 0 {
        if let Some(skills_note) = sections.get("skills") {
            let first_line = skills_note.lines().next().unwrap_or(skills_note.as_str());
            parts.push(truncate_prose_concise(first_line, 180));
        } else if let Some(equip_note) = sections.get("equipment") {
            let first_line = equip_note.lines().next().unwrap_or(equip_note.as_str());
            parts.push(truncate_prose_concise(first_line, 180));
        } else if let Some(passives_note) = sections.get("passives") {
            let first_line = passives_note
                .lines()
                .next()
                .unwrap_or(passives_note.as_str());
            parts.push(truncate_prose_concise(first_line, 180));
        }
        // For single-step endgame profiles (`Maps`, `Endgame`, `Aspirational`), add equipment highlight if room.
        if step_count <= 1
            && parts.join(" ").chars().count() < 150
            && let Some(equip_note) = sections.get("equipment")
        {
            let first_line = equip_note.lines().next().unwrap_or(equip_note.as_str());
            if !parts.iter().any(|p| p.contains(first_line)) {
                parts.push(truncate_prose_concise(first_line, 120));
            }
        }
    } else {
        // Multi-step profile (e.g. Campaign Act 2, Act 3, Act 4, Act 5+): give each stage tailored context!
        if !newly_added_gems.is_empty() {
            let preview: Vec<&str> = newly_added_gems
                .iter()
                .take(4)
                .map(String::as_str)
                .collect();
            parts.push(format!("Unlocks: {}.", preview.join(", ")));
        }

        // Pull a stage-relevant line from `skills`, `equipment`, `passives`, `skillPriority`, or `rotations`.
        let extra_candidates: &[(&str, &str)] = match s_idx % 4 {
            1 => &[
                ("equipment", "Gear"),
                ("rotations", "Rotation"),
                ("skills", "Skills"),
            ],
            2 => &[
                ("passives", "Passives"),
                ("skillPriority", "Gems"),
                ("rotations", "Rotation"),
            ],
            3 => &[
                ("rotations", "Rotation"),
                ("equipment", "Gear"),
                ("skills", "Skills"),
            ],
            _ => &[
                ("skills", "Skills"),
                ("passives", "Passives"),
                ("equipment", "Gear"),
            ],
        };
        for &(sec_key, prefix) in extra_candidates {
            if let Some(sec_val) = sections.get(sec_key) {
                let chosen_line = sec_val
                    .lines()
                    .find(|l| {
                        let low = l.to_ascii_lowercase();
                        newly_added_gems
                            .iter()
                            .any(|g| low.contains(&g.to_ascii_lowercase()))
                    })
                    .or_else(|| sec_val.lines().next())
                    .unwrap_or(sec_val.as_str());
                let snippet = truncate_prose_concise(chosen_line, 130);
                if !snippet.is_empty() {
                    parts.push(format!("{prefix}: {snippet}"));
                    break;
                }
            }
        }
    }

    // 3. Fallback when profile had no widgetNotes: use rotations, global summary, or active skills.
    if parts.is_empty() {
        if let Some(rot) = sections.get("rotations") {
            parts.push(truncate_prose_concise(rot, 180));
        } else if let Some(summary) = guide_notes
            .get("summary")
            .or_else(|| guide_notes.get("intro"))
        {
            parts.push(truncate_prose_concise(summary, 180));
        } else if !skill_links.is_empty() || !spirit_gems.is_empty() {
            let core: Vec<&str> = skill_links
                .iter()
                .take(3)
                .map(|l| l.primary_gem.as_str())
                .collect();
            if !core.is_empty() {
                parts.push(format!("Core skills: {}.", core.join(", ")));
            }
        }
    }

    truncate_prose_concise(&parts.join(" "), 260)
}

fn derive_passive_milestones(
    bracket_id: &str,
    passive_node_ids: &[u32],
    prev_nodes: &HashSet<u32>,
    base_class: &str,
    ascendancy: Option<&str>,
    tree_graph: Option<&PassiveTreeGraph>,
) -> Vec<PassiveMilestone> {
    let Some(graph) = tree_graph else {
        return Vec::new();
    };
    if passive_node_ids.is_empty() {
        return Vec::new();
    }

    let collect_notables = |only_new: bool| -> Vec<(u32, String, bool)> {
        let mut out = Vec::new();
        for &sid in passive_node_ids {
            if only_new && prev_nodes.contains(&sid) {
                continue;
            }
            let Some(idx) = graph.index_by_skill_id(sid) else {
                continue;
            };
            let node = &graph.nodes[idx];
            let is_milestone = matches!(node.kind, NodeKind::Keystone | NodeKind::Notable)
                || (node.ascendancy.is_some()
                    && !node.name.is_empty()
                    && node.kind != NodeKind::Small);
            if !is_milestone {
                continue;
            }
            let (eff_name, _) = graph.effective_node(idx, base_class, ascendancy);
            if eff_name.trim().is_empty() {
                continue;
            }
            let is_priority = matches!(node.kind, NodeKind::Keystone) || node.ascendancy.is_some();
            out.push((sid, eff_name.to_string(), is_priority));
        }
        out
    };

    let mut candidates = collect_notables(true);
    if candidates.is_empty() {
        candidates = collect_notables(false);
    }

    // Keep ascendancy notables & keystones first, then regular notables in click order (up to 6).
    let mut selected: Vec<(u32, String)> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    for &(sid, ref name, is_prio) in &candidates {
        if is_prio && seen_names.insert(name.to_ascii_lowercase()) {
            selected.push((sid, name.clone()));
            if selected.len() >= 6 {
                break;
            }
        }
    }
    if selected.len() < 6 {
        for &(sid, ref name, is_prio) in &candidates {
            if !is_prio && seen_names.insert(name.to_ascii_lowercase()) {
                selected.push((sid, name.clone()));
                if selected.len() >= 6 {
                    break;
                }
            }
        }
    }

    if selected.is_empty() {
        return vec![PassiveMilestone {
            id: format!("{bracket_id}_p1"),
            label: format!("Passive Path ({} nodes)", passive_node_ids.len()),
            passive_ids: passive_node_ids.to_vec(),
            allocated: false,
        }];
    }

    selected
        .into_iter()
        .enumerate()
        .map(|(i, (sid, label))| PassiveMilestone {
            id: format!("{bracket_id}_p{}", i + 1),
            label,
            passive_ids: vec![sid],
            allocated: false,
        })
        .collect()
}

fn derive_weapon_bases(
    gear_priorities: &[GearSlotPriority],
    reference_gear: &BTreeMap<EquippedSlot, EquippedItem>,
) -> Vec<String> {
    let mut bases = Vec::new();
    let mut push_unique = |raw: &str| {
        let clean = raw.trim();
        if !clean.is_empty()
            && !bases
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(clean))
        {
            bases.push(clean.to_string());
        }
    };

    for slot in [GearSlot::Weapon, GearSlot::Offhand] {
        if let Some(gp) = gear_priorities.iter().find(|p| p.slot == slot) {
            if let Some(base) = gp.recommended_base.as_deref() {
                push_unique(base);
            }
            if let Some(uniq) = gp.leveling_unique.as_deref() {
                push_unique(uniq);
            }
        }
    }
    for eq_slot in [
        EquippedSlot::Weapon,
        EquippedSlot::Offhand,
        EquippedSlot::Weapon2,
        EquippedSlot::Offhand2,
    ] {
        if let Some(item) = reference_gear.get(&eq_slot) {
            if !item.base_type.is_empty() {
                push_unique(&item.base_type);
            }
            if item.rarity == ItemRarity::Unique && !item.item_name.is_empty() {
                push_unique(&item.item_name);
            }
        }
    }
    bases.truncate(4);
    bases
}

fn derive_stage_gear_stats(gear_priorities: &[GearSlotPriority]) -> Vec<String> {
    let mut stats = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // Pass 1: Top Trade2-mappable stats across primary slots (Weapon, Boots, BodyArmour, Rings, Amulet, Gloves, Helmet, Belt).
    let slot_order = [
        GearSlot::Weapon,
        GearSlot::Boots,
        GearSlot::BodyArmour,
        GearSlot::Rings,
        GearSlot::Amulet,
        GearSlot::Gloves,
        GearSlot::Helmet,
        GearSlot::Offhand,
        GearSlot::Belt,
    ];
    for slot in slot_order {
        let Some(gp) = gear_priorities.iter().find(|p| p.slot == slot) else {
            continue;
        };
        for st in &gp.ranked_stats {
            if resolve_trade2_stat_id(st).is_some() {
                let key = st.to_ascii_lowercase();
                if seen.insert(key) {
                    stats.push(st.clone());
                    break;
                }
            }
        }
        if stats.len() >= 6 {
            return stats;
        }
    }

    // Pass 2: Fill from remaining ranked stats if < 4.
    if stats.len() < 4 {
        for gp in gear_priorities {
            for st in &gp.ranked_stats {
                let key = st.to_ascii_lowercase();
                if seen.insert(key) {
                    stats.push(st.clone());
                    if stats.len() >= 6 {
                        return stats;
                    }
                }
            }
        }
    }
    stats
}

fn build_stage_vendor_regex(
    weapon_bases: &[String],
    gear_stats: &[String],
    gear_priorities: &[GearSlotPriority],
) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    fn push_tok(tokens: &mut Vec<String>, seen: &mut HashSet<String>, raw: &str) {
        let tok = sanitize_literal_token(raw);
        if !tok.is_empty() && seen.insert(tok.clone()) {
            tokens.push(tok);
        }
    }

    // 1. Primary weapon base / class keyword.
    if let Some(first_wb) = weapon_bases.first() {
        for tok in base_hint_to_tokens(first_wb) {
            push_tok(&mut tokens, &mut seen, &tok);
            if tokens.len() >= 2 {
                break;
            }
        }
    }

    // 2. Concise stat tokens from `gear_stats` (or `gear_priorities` fallback).
    for st in gear_stats {
        if let Some(tok) = stat_phrase_to_token(st) {
            push_tok(&mut tokens, &mut seen, &tok);
            if tokens.len() >= 6 {
                break;
            }
        }
    }
    if tokens.len() < 4 {
        for gp in gear_priorities {
            for st in &gp.ranked_stats {
                if let Some(tok) = stat_phrase_to_token(st) {
                    push_tok(&mut tokens, &mut seen, &tok);
                    if tokens.len() >= 6 {
                        break;
                    }
                }
            }
            if tokens.len() >= 6 {
                break;
            }
        }
    }

    // Assemble `|`-joined PoE 2 vendor regex strictly <= 250 chars with balanced quotes.
    let mut regex = String::new();
    for tok in tokens {
        let piece = if tok.contains(' ') {
            format!("\"{tok}\"")
        } else {
            tok
        };
        let candidate = if regex.is_empty() {
            piece
        } else {
            format!("{regex}|{piece}")
        };
        let check = validate_poe2_regex(&candidate);
        if !check.exceeds_limit
            && !check.has_unbalanced_quotes
            && candidate.chars().count() <= POE2_REGEX_MAX_CHARS
        {
            regex = candidate;
        }
    }
    regex
}

// ============================================================================
// F4, F5, F6, F7, F8 — Passive History Replay, Connectivity Repair, Jewels
// ============================================================================

#[derive(Debug, Clone, Default)]
struct MaxrollPassiveSnapshot {
    ordered_ids: Vec<u32>,
    weapon_set_nodes: BTreeMap<u8, Vec<u32>>,
    socketed_jewels: BTreeMap<u32, PassiveJewel>,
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
    tree_graph: Option<&PassiveTreeGraph>,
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
    base_class: &str,
    ascendancy: Option<&str>,
    tree_graph: Option<&PassiveTreeGraph>,
) -> MaxrollPassiveSnapshot {
    let mut ordered_ids: Vec<u32> = Vec::new();
    let mut weapon_set_nodes: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
    let mut had_remove = false;

    for item in history {
        if let Some((sid, ws)) = parse_history_node_entry(item) {
            apply_history_add(&mut ordered_ids, &mut weapon_set_nodes, sid, ws, tree_graph);
            continue;
        }
        if let Some(obj) = item.as_object() {
            // Apply `remove` BEFORE `add` so atomic respec objects (`{"remove":[..],"add":[..]}`)
            // keep re-added nodes cleanly in final order.
            if let Some(removes) = obj.get("remove").and_then(Value::as_array) {
                if !removes.is_empty() {
                    had_remove = true;
                }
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

    // F6: After applying `remove` respecs, repair prefix click-order connectivity while
    // preserving the exact allocated node set and as much of the author's order as possible.
    if had_remove
        && !ordered_ids.is_empty()
        && let Some(graph) = tree_graph
    {
        ordered_ids =
            repair_post_respec_prefix_connectivity(&ordered_ids, base_class, ascendancy, graph);
    }

    MaxrollPassiveSnapshot {
        ordered_ids,
        weapon_set_nodes,
        socketed_jewels: BTreeMap::new(),
    }
}

/// Topologically repairs prefix click-order connectivity after in-place `remove` respecs
/// without adding or removing any nodes, keeping the author's order as closely as possible (`F6`).
fn repair_post_respec_prefix_connectivity(
    ordered_ids: &[u32],
    base_class: &str,
    ascendancy: Option<&str>,
    graph: &PassiveTreeGraph,
) -> Vec<u32> {
    if graph
        .validate_connected_path(base_class, ascendancy, ordered_ids)
        .is_ok()
    {
        return ordered_ids.to_vec();
    }

    let Some(class_start_idx) = graph
        .class_start_id(base_class)
        .and_then(|id| graph.index_by_skill_id(id))
    else {
        return ordered_ids.to_vec();
    };
    let asc_start_idx = ascendancy
        .and_then(|a| graph.ascendancy_start_id(a))
        .and_then(|id| graph.index_by_skill_id(id));

    let mut seen_main: HashSet<usize> = HashSet::with_capacity(ordered_ids.len() + 1);
    seen_main.insert(class_start_idx);
    let mut seen_asc: HashSet<usize> = HashSet::new();
    if let Some(asc_idx) = asc_start_idx {
        seen_asc.insert(asc_idx);
    }

    let is_connectable =
        |sid: u32, seen_m: &HashSet<usize>, seen_a: &HashSet<usize>| -> Option<(usize, bool)> {
            let idx = graph.index_by_skill_id(sid)?;
            let node = &graph.nodes[idx];
            match &node.ascendancy {
                None => {
                    if idx == class_start_idx
                        || graph.adjacency[idx]
                            .iter()
                            .any(|&nb| graph.nodes[nb].ascendancy.is_none() && seen_m.contains(&nb))
                    {
                        Some((idx, false))
                    } else {
                        None
                    }
                }
                Some(node_asc) => {
                    let expected_idx = asc_start_idx?;
                    if idx == expected_idx
                        || graph.adjacency[idx].iter().any(|&nb| {
                            graph.nodes[nb].ascendancy.as_deref() == Some(node_asc.as_str())
                                && seen_a.contains(&nb)
                        })
                    {
                        Some((idx, true))
                    } else {
                        None
                    }
                }
            }
        };

    let mut repaired: Vec<u32> = Vec::with_capacity(ordered_ids.len());
    let mut deferred: Vec<u32> = Vec::new();

    for &sid in ordered_ids {
        if let Some((idx, is_asc)) = is_connectable(sid, &seen_main, &seen_asc) {
            repaired.push(sid);
            if is_asc {
                seen_asc.insert(idx);
            } else {
                seen_main.insert(idx);
            }
            // Immediately attach any deferred nodes (in author order) unlocked by this bridge!
            loop {
                let mut attached_any = false;
                let mut i = 0;
                while i < deferred.len() {
                    let d_sid = deferred[i];
                    if let Some((d_idx, d_is_asc)) = is_connectable(d_sid, &seen_main, &seen_asc) {
                        deferred.remove(i);
                        repaired.push(d_sid);
                        if d_is_asc {
                            seen_asc.insert(d_idx);
                        } else {
                            seen_main.insert(d_idx);
                        }
                        attached_any = true;
                    } else {
                        i += 1;
                    }
                }
                if !attached_any {
                    break;
                }
            }
        } else {
            deferred.push(sid);
        }
    }

    // Preserve any truly unreachable nodes in their original order so the node set never changes.
    repaired.extend(deferred);
    repaired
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

fn filter_socketed_jewels(
    jewels: &BTreeMap<u32, PassiveJewel>,
    kept_nodes: &[u32],
) -> BTreeMap<u32, PassiveJewel> {
    if jewels.is_empty() {
        return BTreeMap::new();
    }
    let allowed: HashSet<u32> = kept_nodes.iter().copied().collect();
    jewels
        .iter()
        .filter(|&(sid, _)| allowed.contains(sid))
        .map(|(&sid, j)| (sid, j.clone()))
        .collect()
}

fn cap_campaign_passives_in_order(
    passive_node_ids: &[u32],
    max_level: u8,
    tree_graph: Option<&PassiveTreeGraph>,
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

#[allow(clippy::too_many_arguments)]
fn collect_passive_variants(
    profile: &Value,
    default_min_lv: u8,
    base_class: &str,
    ascendancy: Option<&str>,
    tree_graph: Option<&PassiveTreeGraph>,
    items_dict: &serde_json::Map<String, Value>,
    static_catalog: Option<&MaxrollStaticCatalog>,
    recommended_attribute_hints: &mut BTreeMap<u32, AttributeChoice>,
    warnings: &mut MaxrollImportWarnings,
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
        let mut snap = var
            .get("history")
            .and_then(Value::as_array)
            .map(|hist| replay_passive_history(hist, base_class, ascendancy, tree_graph))
            .unwrap_or_default();

        // F8: Read `passives.variants[].jewels` (`{ "<socket_skill_id>": <item_id> }`).
        if let Some(jewels_obj) = var.get("jewels").and_then(Value::as_object) {
            for (socket_key, item_id_val) in jewels_obj {
                let Ok(socket_id) = socket_key.trim().parse::<u32>() else {
                    continue;
                };
                let lookup_key = match item_id_val {
                    Value::Number(n) => n.to_string(),
                    Value::String(s) => s.clone(),
                    _ => continue,
                };
                if let Some(raw_item) = items_dict.get(&lookup_key)
                    && let Some(jewel) =
                        parse_maxroll_jewel(raw_item, static_catalog, tree_graph, warnings)
                {
                    snap.socketed_jewels.insert(socket_id, jewel);
                }
            }
        }

        // Extract `attributes{}` (`0 = Str`, `1 = Dex`, `2 = Int`) STRICTLY as ADR-0006 hover hints!
        // Final filtering to allocated `is_attribute` nodes occurs after all steps are finalized (`F7`).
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

fn parse_maxroll_jewel(
    raw: &Value,
    static_catalog: Option<&MaxrollStaticCatalog>,
    tree_graph: Option<&PassiveTreeGraph>,
    warnings: &mut MaxrollImportWarnings,
) -> Option<PassiveJewel> {
    let obj = raw.as_object()?;
    let base_raw = obj.get("base").and_then(Value::as_str).unwrap_or_default();
    let base_type = resolve_maxroll_base_name(base_raw, static_catalog, warnings);
    let rarity = parse_maxroll_rarity(obj);
    let name =
        resolve_maxroll_item_name(obj, rarity, &base_type, "Jewel", static_catalog, warnings);

    let mut implicit_mods = Vec::new();
    let mut mods = Vec::new();
    if let Some(stats_obj) = obj.get("stats").and_then(Value::as_object) {
        if let Some(imp) = stats_obj.get("implicit") {
            collect_maxroll_stat_lines(imp, tree_graph, &mut implicit_mods);
        }
        for key in ["explicit", "crafted", "fractured", "enchant", "rune"] {
            if let Some(bucket) = stats_obj.get(key) {
                collect_maxroll_stat_lines(bucket, tree_graph, &mut mods);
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

    Some(PassiveJewel {
        name,
        base_type,
        rarity,
        implicit_mods,
        mods,
    })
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

#[allow(clippy::too_many_arguments)]
fn select_passives_for_step(
    variants: &[(u8, MaxrollPassiveSnapshot)],
    step_min_lv: u8,
    step_max_lv: u8,
    step_name: &str,
    step_idx: usize,
    step_count: usize,
    tree_graph: Option<&PassiveTreeGraph>,
    fallback: &MaxrollPassiveSnapshot,
) -> MaxrollPassiveSnapshot {
    let Some(base) = select_variant_for_level(variants, step_min_lv) else {
        return fallback.clone();
    };
    if base.ordered_ids.is_empty() {
        return base.clone();
    }
    // F4: When multiple skill steps share ONE passive variant history[], slice main-tree
    // and ascendancy subtrees independently so Act ascendancy milestones (Act 2 = 2 asc,
    // Act 3 = 4 asc e.g. `In for the Kill`, Act 4/5+ = 6 asc) are never cut off by uniform
    // fractional slicing across the combined array.
    if variants.len() == 1 && step_count > 1 && step_idx + 1 < step_count {
        if let Some(graph) = tree_graph {
            let is_asc = |sid: u32| -> bool {
                graph
                    .index_by_skill_id(sid)
                    .and_then(|idx| graph.nodes[idx].ascendancy.as_ref())
                    .is_some()
            };
            let total_main = base.ordered_ids.iter().filter(|&&id| !is_asc(id)).count();
            let total_asc = base.ordered_ids.len().saturating_sub(total_main);

            let frac = (step_idx + 1) as f32 / step_count as f32;
            let main_take = if total_main == 0 {
                0
            } else {
                ((total_main as f32) * frac).ceil() as usize
            }
            .min(total_main);

            let act_asc_budget = match parse_act_from_hint(step_name) {
                Some(1) => 0,
                Some(2) => 2,
                Some(3) => 4,
                Some(4..=6) => 6,
                _ => realistic_campaign_ascendancy_budget(step_max_lv),
            };
            let asc_budget = act_asc_budget.min(realistic_campaign_ascendancy_budget(step_max_lv));
            let asc_take = asc_budget.min(total_asc);

            let mut taken_main = 0usize;
            let mut taken_asc = 0usize;
            let mut sliced = Vec::with_capacity(main_take + asc_take);
            for &sid in &base.ordered_ids {
                if is_asc(sid) {
                    if taken_asc < asc_take {
                        sliced.push(sid);
                        taken_asc += 1;
                    }
                } else if taken_main < main_take {
                    sliced.push(sid);
                    taken_main += 1;
                }
            }
            let filtered_ws = filter_weapon_set_nodes(&base.weapon_set_nodes, &sliced);
            let filtered_jewels = filter_socketed_jewels(&base.socketed_jewels, &sliced);
            return MaxrollPassiveSnapshot {
                ordered_ids: sliced,
                weapon_set_nodes: filtered_ws,
                socketed_jewels: filtered_jewels,
            };
        }

        let frac = (step_idx + 1) as f32 / step_count as f32;
        let take = ((base.ordered_ids.len() as f32) * frac).ceil() as usize;
        let sliced: Vec<u32> = base
            .ordered_ids
            .iter()
            .copied()
            .take(take.clamp(1, base.ordered_ids.len()))
            .collect();
        let filtered_ws = filter_weapon_set_nodes(&base.weapon_set_nodes, &sliced);
        let filtered_jewels = filter_socketed_jewels(&base.socketed_jewels, &sliced);
        return MaxrollPassiveSnapshot {
            ordered_ids: sliced,
            weapon_set_nodes: filtered_ws,
            socketed_jewels: filtered_jewels,
        };
    }
    base.clone()
}

// ============================================================================
// F1 & F2 — Step Gem Extraction (Unified Spirit Detection + `weaponSet`)
// ============================================================================

fn extract_step_gems(
    step: &Value,
    catalog: &crate::gem_catalog::GemCatalog,
    warnings: &mut MaxrollImportWarnings,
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
        // F2: Preserve `weaponSet` (`1` or `2`) on imported skill groups.
        let weapon_set = group
            .get("weaponSet")
            .and_then(Value::as_u64)
            .and_then(|n| {
                if n == 1 || n == 2 {
                    Some(n as u8)
                } else {
                    None
                }
            });

        let mut resolved: Vec<(String, String)> = Vec::new();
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
            let display = match catalog.lookup(raw_id) {
                Some(entry) => entry.name.clone(),
                None => {
                    let humanized = humanize_maxroll_gem_id(raw_id);
                    warnings.unresolved_gems.insert(humanized.clone());
                    humanized
                }
            };
            resolved.push((raw_id.to_string(), display));
        }
        if resolved.is_empty() {
            continue;
        }
        let (primary_raw_id, primary) = resolved.remove(0);
        let supports: Vec<String> = resolved.into_iter().map(|(_, name)| name).collect();

        // F1: Unified Spirit gem detection delegating to `importers::is_known_spirit_gem`.
        if is_spirit_reservation_gem(&primary, Some(&primary_raw_id)) {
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
                note: weapon_set
                    .map(|ws| format!("Weapon Set {}", if ws == 1 { "I" } else { "II" })),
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
                weapon_set,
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

fn is_spirit_reservation_gem(gem_name: &str, raw_id: Option<&str>) -> bool {
    is_known_spirit_gem(gem_name, raw_id)
}

// ============================================================================
// F9, F10, F11, F12, F13, F14 — Equipment Variants, Slot Merge, Sockets, Stats
// ============================================================================

type EquipVariantData = (Vec<GearSlotPriority>, BTreeMap<EquippedSlot, EquippedItem>);

fn is_secondary_slot_key(slot_key: &str) -> bool {
    matches!(
        slot_key.trim().to_ascii_lowercase().as_str(),
        "weapon2" | "mainhand2" | "offhand2" | "ring2"
    )
}

fn equipped_slots_for_gear_slot(slot: GearSlot) -> &'static [EquippedSlot] {
    match slot {
        GearSlot::Weapon => &[EquippedSlot::Weapon, EquippedSlot::Weapon2],
        GearSlot::Offhand => &[EquippedSlot::Offhand, EquippedSlot::Offhand2],
        GearSlot::Helmet => &[EquippedSlot::Helmet],
        GearSlot::BodyArmour => &[EquippedSlot::BodyArmour],
        GearSlot::Gloves => &[EquippedSlot::Gloves],
        GearSlot::Boots => &[EquippedSlot::Boots],
        GearSlot::Amulet => &[EquippedSlot::Amulet],
        GearSlot::Rings => &[EquippedSlot::Ring1, EquippedSlot::Ring2],
        GearSlot::Belt => &[EquippedSlot::Belt],
    }
}

fn maxroll_slot_metadata_keys_for_gear_slot(slot: GearSlot) -> &'static [&'static str] {
    match slot {
        GearSlot::Weapon => &["Weapon", "Weapon1", "Weapon2"],
        GearSlot::Offhand => &["Offhand", "Offhand1", "Offhand2"],
        GearSlot::Helmet => &["Helm", "Helmet"],
        GearSlot::BodyArmour => &["BodyArmour", "Body", "Chest"],
        GearSlot::Gloves => &["Gloves"],
        GearSlot::Boots => &["Boots"],
        GearSlot::Amulet => &["Amulet"],
        GearSlot::Rings => &["Ring", "Ring1", "Ring2"],
        GearSlot::Belt => &["Belt"],
    }
}

fn collect_equipment_variants(
    profile: &Value,
    default_min_lv: u8,
    items_dict: &serde_json::Map<String, Value>,
    static_catalog: Option<&MaxrollStaticCatalog>,
    tree_graph: Option<&PassiveTreeGraph>,
    warnings: &mut MaxrollImportWarnings,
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
                    && let Some(parsed) =
                        parse_maxroll_item(eq_slot, raw_item, static_catalog, tree_graph, warnings)
                {
                    ref_gear.insert(eq_slot, parsed);
                }
            }
        }

        let mut priorities_by_slot: HashMap<GearSlot, GearSlotPriority> = HashMap::new();
        if let Some(prio_obj) = var.get("priority").and_then(Value::as_object) {
            // F10: Sort primary keys (`Weapon`, `Offhand`, `Ring`) strictly BEFORE secondary
            // keys (`Weapon2`, `Offhand2`, `Ring2`) so alphabetical iteration never clobbers primary slots!
            let mut ordered_prio: Vec<(&String, &Value)> = prio_obj.iter().collect();
            ordered_prio.sort_by_key(|(k, _)| (is_secondary_slot_key(k), k.as_str()));

            for (slot_key, spec) in ordered_prio {
                let Some(eq_slot) = map_maxroll_equipped_slot(slot_key) else {
                    continue;
                };
                let Some(gear_slot) = eq_slot.to_gear_slot() else {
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
                            let (label, mapped) = map_maxroll_stat_id_with_hit(stat_id);
                            if !mapped {
                                warnings
                                    .unmapped_priority_stats
                                    .insert(stat_id.trim().to_string());
                            }
                            let key = label.to_ascii_lowercase();
                            if seen.insert(key) && ranked_stats.len() < 6 {
                                ranked_stats.push(label);
                            }
                        }
                    }
                }

                // F10: Resolve `ref_item` from the exact `eq_slot` first (so `"Offhand2"` finds
                // `EquippedSlot::Offhand2` / `Lycosidae`!), falling back to sibling slot if absent.
                let ref_item = ref_gear.get(&eq_slot).or_else(|| {
                    equipped_slots_for_gear_slot(gear_slot)
                        .iter()
                        .find_map(|s| ref_gear.get(s))
                });
                let recommended_base = ref_item
                    .filter(|i| !i.base_type.is_empty())
                    .map(|i| i.base_type.clone());
                let leveling_unique = ref_item
                    .filter(|i| i.rarity == ItemRarity::Unique && !i.item_name.is_empty())
                    .map(|i| i.item_name.clone());
                let base_implicit_advice = var
                    .pointer(&format!("/slotMetadata/{slot_key}/notes"))
                    .map(extract_lexical_plain_text)
                    .map(|s| normalize_prose_text(&s))
                    .filter(|s| !s.is_empty());

                if ranked_stats.is_empty()
                    && recommended_base.is_none()
                    && leveling_unique.is_none()
                {
                    continue;
                }

                if let Some(existing) = priorities_by_slot.get_mut(&gear_slot) {
                    // Secondary slot (`Weapon2`, `Offhand2`, `Ring2`) encountered after primary!
                    if existing.recommended_base.is_none() {
                        existing.recommended_base = recommended_base;
                    }
                    if existing.leveling_unique.is_none() {
                        existing.leveling_unique = leveling_unique;
                    }
                    if existing.base_implicit_advice.is_none() {
                        existing.base_implicit_advice = base_implicit_advice;
                    }
                    match gear_slot {
                        GearSlot::Rings => {
                            // Both rings are worn simultaneously: keep primary Ring's stats first,
                            // then merge distinct Ring2 priority stats up to 6!
                            let mut existing_keys: HashSet<String> = existing
                                .ranked_stats
                                .iter()
                                .map(|s| s.to_ascii_lowercase())
                                .collect();
                            for st in ranked_stats {
                                if existing.ranked_stats.len() >= 6 {
                                    break;
                                }
                                if existing_keys.insert(st.to_ascii_lowercase()) {
                                    existing.ranked_stats.push(st);
                                }
                            }
                        }
                        GearSlot::Weapon | GearSlot::Offhand
                            if existing.ranked_stats.is_empty() =>
                        {
                            // Weapon Set II is a swap set: never overwrite primary Weapon/Offhand!
                            // Only fill ranked_stats if primary had none.
                            existing.ranked_stats = ranked_stats;
                        }
                        _ => {}
                    }
                } else {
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

        // F11: Emit equipped gear slots (especially uniques like Aspirational `Belt` -> `Mageblood`)
        // into `gear_priorities` even when Maxroll omits that slot from `var["priority"]`!
        for gear_slot in GearSlot::ALL {
            if priorities_by_slot.contains_key(&gear_slot) {
                continue;
            }
            let Some(ref_item) = equipped_slots_for_gear_slot(gear_slot)
                .iter()
                .find_map(|s| ref_gear.get(s))
            else {
                continue;
            };
            let recommended_base =
                (!ref_item.base_type.is_empty()).then(|| ref_item.base_type.clone());
            let leveling_unique = (ref_item.rarity == ItemRarity::Unique
                && !ref_item.item_name.is_empty())
            .then(|| ref_item.item_name.clone());
            let base_implicit_advice = maxroll_slot_metadata_keys_for_gear_slot(gear_slot)
                .iter()
                .find_map(|k| {
                    var.pointer(&format!("/slotMetadata/{k}/notes"))
                        .map(extract_lexical_plain_text)
                        .map(|s| normalize_prose_text(&s))
                        .filter(|s| !s.is_empty())
                })
                .or_else(|| {
                    (!ref_item.implicit_mods.is_empty()).then(|| ref_item.implicit_mods.join(" · "))
                });

            let mut ranked_stats: Vec<String> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            for m in ref_item.implicit_mods.iter().chain(ref_item.mods.iter()) {
                if resolve_trade2_stat_id(m).is_some() && seen.insert(m.to_ascii_lowercase()) {
                    ranked_stats.push(m.clone());
                    if ranked_stats.len() >= 6 {
                        break;
                    }
                }
            }
            if ranked_stats.len() < 4 {
                for m in ref_item.mods.iter() {
                    if seen.insert(m.to_ascii_lowercase()) {
                        ranked_stats.push(m.clone());
                        if ranked_stats.len() >= 6 {
                            break;
                        }
                    }
                }
            }

            if recommended_base.is_some() || leveling_unique.is_some() || !ranked_stats.is_empty() {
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

fn parse_maxroll_rarity(obj: &serde_json::Map<String, Value>) -> ItemRarity {
    match obj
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
    }
}

fn resolve_maxroll_base_name(
    base_raw: &str,
    static_catalog: Option<&MaxrollStaticCatalog>,
    warnings: &mut MaxrollImportWarnings,
) -> String {
    if let Some(cat) = static_catalog
        && let Some(human) = cat.lookup_base_name(base_raw)
    {
        return human.to_string();
    }
    let humanized = humanize_maxroll_base_path(base_raw);
    if looks_like_opaque_internal_id(base_raw) && !humanized.is_empty() {
        warnings.unresolved_bases.insert(humanized.clone());
    }
    humanized
}

fn resolve_maxroll_item_name(
    obj: &serde_json::Map<String, Value>,
    rarity: ItemRarity,
    base_type: &str,
    slot_fallback: &str,
    static_catalog: Option<&MaxrollStaticCatalog>,
    warnings: &mut MaxrollImportWarnings,
) -> String {
    let raw_name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_unique = obj
        .get("unique")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // F9: Prefer human-readable `name` (`Mageblood`, `Lycosidae`, `Beacon of Azis`,
    // `Nascent Hope`, `The Fall of the Axe`) AND/OR static-data unique name lookup
    // over raw internal unique IDs (`FourUniqueBelt24`, `FourUniqueShieldStr6`, etc.).
    if rarity == ItemRarity::Unique || raw_unique.is_some() {
        if let Some(name) = raw_name
            && !looks_like_opaque_internal_id(name)
        {
            return name.to_string();
        }
        if let Some(uid) = raw_unique {
            if let Some(cat) = static_catalog
                && let Some(human) = cat.lookup_unique_name(uid)
            {
                return human.to_string();
            }
            if !looks_like_opaque_internal_id(uid) {
                return uid.to_string();
            }
            warnings.unresolved_uniques.insert(uid.to_string());
            return uid.to_string();
        }
    }

    if let Some(name) = raw_name {
        return name.to_string();
    }
    if !base_type.is_empty() {
        return base_type.to_string();
    }
    slot_fallback.to_string()
}

fn resolve_maxroll_socket_name(
    raw: &str,
    static_catalog: Option<&MaxrollStaticCatalog>,
    warnings: &mut MaxrollImportWarnings,
) -> String {
    if let Some(cat) = static_catalog
        && let Some(human) = cat.lookup_base_name(raw)
    {
        return human.to_string();
    }
    let humanized = humanize_maxroll_socket_id(raw);
    if looks_like_opaque_internal_id(raw) && !humanized.is_empty() {
        warnings.unresolved_sockets.insert(humanized.clone());
    }
    humanized
}

fn humanize_maxroll_socket_id(raw: &str) -> String {
    let tail = raw.trim().rsplit('/').next().unwrap_or(raw.trim());
    if let Some(rest) = tail.strip_prefix("SoulCore") {
        let words = split_camel_words(rest);
        if !words.is_empty() {
            return format!("Soul Core of {words}");
        }
    }
    if let Some(rest) = tail.strip_prefix("Talisman") {
        let words = split_camel_words(rest);
        if !words.is_empty() {
            return format!("{words} Talisman");
        }
    }
    if let Some(rest) = tail.strip_prefix("Rune") {
        let words = split_camel_words(rest);
        let parts: Vec<&str> = words.split_whitespace().collect();
        if let Some(&last) = parts.last()
            && matches!(last, "Lesser" | "Greater" | "Perfect")
            && parts.len() >= 2
        {
            let middle = parts[..parts.len() - 1].join(" ");
            return format!("{last} {middle} Rune");
        }
        if !words.is_empty() {
            return format!("{words} Rune");
        }
    }
    split_camel_words(tail)
}

fn split_camel_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 6);
    let chars: Vec<char> = s.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0
            && (ch.is_ascii_uppercase() || (ch.is_ascii_digit() && !chars[i - 1].is_ascii_digit()))
            && !out.ends_with(' ')
        {
            out.push(' ');
        }
        if ch == '_' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn parse_maxroll_item(
    slot: EquippedSlot,
    raw: &Value,
    static_catalog: Option<&MaxrollStaticCatalog>,
    tree_graph: Option<&PassiveTreeGraph>,
    warnings: &mut MaxrollImportWarnings,
) -> Option<EquippedItem> {
    let obj = raw.as_object()?;
    let base_raw = obj.get("base").and_then(Value::as_str).unwrap_or_default();
    let base_type = resolve_maxroll_base_name(base_raw, static_catalog, warnings);
    let rarity = parse_maxroll_rarity(obj);
    let item_name = resolve_maxroll_item_name(
        obj,
        rarity,
        &base_type,
        slot.display_name(),
        static_catalog,
        warnings,
    );
    let item_level = obj
        .get("ilvl")
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 100) as u8);

    // F12: Prefer static catalog canonical item class (or fixed `derive_pob2_item_class`
    // which cleanly maps Left Ring / Right Ring / Life Flask / Mana Flask).
    let item_class = static_catalog
        .and_then(|cat| cat.lookup_item_class(base_raw))
        .map(canonicalize_static_item_class)
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| {
            derive_pob2_item_class(
                slot.display_name(),
                (!base_type.is_empty()).then_some(base_type.as_str()),
            )
        });

    let mut implicit_mods = Vec::new();
    let mut mods = Vec::new();
    if let Some(stats_obj) = obj.get("stats").and_then(Value::as_object) {
        if let Some(imp) = stats_obj.get("implicit") {
            collect_maxroll_stat_lines(imp, tree_graph, &mut implicit_mods);
        }
        for key in ["explicit", "crafted", "fractured", "enchant", "rune"] {
            if let Some(bucket) = stats_obj.get(key) {
                collect_maxroll_stat_lines(bucket, tree_graph, &mut mods);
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

    // F13: Read `obj.get("sockets")` (socketed Runes, Soul Cores, Talismans).
    let mut socketed_items = Vec::new();
    if let Some(sockets) = obj.get("sockets").and_then(Value::as_array) {
        for sock in sockets {
            let raw_sock = sock
                .as_str()
                .or_else(|| {
                    sock.get("name")
                        .or_else(|| sock.get("base"))
                        .or_else(|| sock.get("id"))
                        .and_then(Value::as_str)
                })
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(s) = raw_sock {
                let resolved = resolve_maxroll_socket_name(s, static_catalog, warnings);
                if !resolved.is_empty() {
                    socketed_items.push(resolved);
                }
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
        socketed_items,
        is_unidentified: false,
        pasted_at_ms: 0,
        raw_clipboard_text: None,
    })
}

fn extract_stat_numeric_value(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_i64() {
        Some(n as f64)
    } else if let Some(n) = v.as_f64() {
        Some(n)
    } else if let Some(arr) = v.as_array() {
        arr.first().and_then(extract_stat_numeric_value)
    } else {
        None
    }
}

fn format_clean_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn is_internal_non_display_stat(stat_id_lower: &str) -> bool {
    stat_id_lower.starts_with("visual_")
        || stat_id_lower.starts_with("warping_rune_add_item_tag_")
        || stat_id_lower.starts_with("local_unique_mages_legacy_")
}

fn is_boolean_flag_stat(stat_id_lower: &str) -> bool {
    matches!(
        stat_id_lower,
        "accuracy_rating_is_doubled"
            | "critical_strikes_ignore_elemental_resistances"
            | "local_weapon_no_physical_damage"
            | "slows_have_no_potency_on_you_while_sprinting"
            | "enemies_in_presence_elemental_damage_resisted_by_lowest_elemental_resistance"
            | "has_unique_lightning_shrine_effect"
            | "local_item_can_be_instilled"
            | "charm_energy_shield_recharge_starts_when_used"
            | "charm_gain_onslaught_during_effect"
            | "charm_grants_up_to_your_maximum_rage_when_used"
            | "critical_strikes_have_culling_strike"
    ) || stat_id_lower.starts_with("keystone_")
}

fn collect_maxroll_stat_lines(
    val: &Value,
    tree_graph: Option<&PassiveTreeGraph>,
    out: &mut Vec<String>,
) {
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
                        if let Some(v) = obj.get("value").and_then(extract_stat_numeric_value) {
                            out.push(format_stat_with_value(&base, v));
                        } else {
                            out.push(base);
                        }
                    }
                }
            }
        }
        Value::Object(map) => {
            // F14: Pre-detect paired `*_minimum_*` + `*_maximum_*` range keys so they format
            // as clean `Adds X to Y <Type> Damage` lines with ZERO literal `#` placeholders
            // and zero duplicate split max lines!
            let mut consumed_max_keys: HashSet<String> = HashSet::new();
            for k in map.keys() {
                if k.contains("_minimum_") {
                    let paired = k.replacen("_minimum_", "_maximum_", 1);
                    if map.contains_key(&paired) {
                        consumed_max_keys.insert(paired);
                    }
                }
            }

            for (k, v) in map {
                if consumed_max_keys.contains(k) {
                    continue;
                }
                let low = k.trim().to_ascii_lowercase();
                if is_internal_non_display_stat(&low) {
                    continue;
                }

                // Paired min/max range formatting (`Adds 9 to 18 Physical Damage (local)`).
                if k.contains("_minimum_") {
                    let max_key = k.replacen("_minimum_", "_maximum_", 1);
                    if let Some(max_v_raw) = map.get(&max_key)
                        && let (Some(min_n), Some(max_n)) = (
                            extract_stat_numeric_value(v),
                            extract_stat_numeric_value(max_v_raw),
                        )
                    {
                        let template = map_maxroll_stat_id(k);
                        out.push(format_stat_with_range(&template, min_n, max_n));
                        continue;
                    }
                }

                // Anoint passive hash (`mod_granted_passive_hash`: `58016` -> `Allocates <Notable>`).
                if low == "mod_granted_passive_hash" {
                    if let Some(hash_f) = extract_stat_numeric_value(v) {
                        let sid = hash_f.round().max(0.0) as u32;
                        if let Some(node) = tree_graph.and_then(|g| g.node_by_skill_id(sid)) {
                            out.push(format!("Allocates {}", node.name));
                        } else {
                            out.push(format!("Allocates Passive #{sid}"));
                        }
                    }
                    continue;
                }

                // Boolean / flag stats render cleanly without `+0` / `+1` prefix.
                if is_boolean_flag_stat(&low) {
                    let template = map_maxroll_stat_id(k);
                    out.push(template);
                    continue;
                }

                // Scaled PoE 2 stat values (hundredths of %, permyriad leech, per-minute regen).
                if let Some(num) = extract_stat_numeric_value(v) {
                    let (template, scaled) = match low.as_str() {
                        "local_critical_strike_chance" => (map_maxroll_stat_id(k), num / 100.0),
                        "base_mana_leech_from_physical_attack_damage_permyriad"
                        | "base_life_leech_from_physical_attack_damage_permyriad" => {
                            (map_maxroll_stat_id(k), num / 100.0)
                        }
                        "total_base_life_regeneration_rate_per_minute_%_granted_to_allies_in_your_presence"
                        | "allies_in_presence_life_regeneration_rate_per_minute_equal_to_their_maximum_life_%" => {
                            (map_maxroll_stat_id(k), num / 60.0)
                        }
                        _ => (map_maxroll_stat_id(k), num),
                    };
                    out.push(format_stat_with_value(&template, scaled));
                } else {
                    out.push(map_maxroll_stat_id(k));
                }
            }
        }
        _ => {}
    }
}

fn format_stat_with_range(template: &str, min_val: f64, max_val: f64) -> String {
    let min_s = format_clean_number(min_val);
    let max_s = format_clean_number(max_val);
    let hash_count = template.matches('#').count();
    if hash_count >= 2 {
        let first = template.replacen('#', &min_s, 1);
        first.replacen('#', &max_s, 1)
    } else if hash_count == 1 {
        template.replacen('#', &format!("{min_s} to {max_s}"), 1)
    } else {
        format!("Adds {min_s} to {max_s} {template}")
    }
}

fn format_stat_with_value(template: &str, value: f64) -> String {
    let val_s = format_clean_number(value);
    let hash_count = template.matches('#').count();
    if hash_count >= 2 {
        // Never emit a literal `#` even when a range stat lacks its paired max key!
        template.replace("# to #", &val_s).replace('#', &val_s)
    } else if hash_count == 1 {
        template.replacen('#', &val_s, 1)
    } else if value >= 0.0 {
        format!("+{val_s} {template}")
    } else {
        format!("{val_s} {template}")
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
/// `pseudo.pseudo_total_resistance`, etc.) into Trade2-compatible priority phrases (`F14`).
pub fn map_maxroll_stat_id(stat_id: &str) -> String {
    map_maxroll_stat_id_with_hit(stat_id).0
}

fn map_maxroll_stat_id_with_hit(stat_id: &str) -> (String, bool) {
    let trimmed = stat_id.trim();
    let mapped: Option<&'static str> = match trimmed.to_ascii_lowercase().as_str() {
        // Core
        "base_maximum_life" | "pseudo.pseudo_total_life" => Some("+# to maximum Life"),
        "maximum_life_+%" => Some("#% increased maximum Life"),
        "base_maximum_mana" | "pseudo.pseudo_total_mana" => Some("+# to maximum Mana"),
        "base_spirit" | "local_spirit" | "base_spirit_from_equipment" => Some("+# to Spirit"),
        "local_spirit_+%" => Some("#% increased Spirit (local)"),
        "base_movement_velocity_+%" | "pseudo.pseudo_increased_movement_speed" => {
            Some("#% increased Movement Speed")
        }
        // Resistances
        "pseudo.pseudo_total_resistance"
        | "pseudo.pseudo_total_elemental_resistance"
        | "pseudo.pseudo_total_all_elemental_resistances"
        | "base_resist_all_elements_%" => Some("+#% to all Elemental Resistances"),
        "base_fire_damage_resistance_%" | "pseudo.pseudo_total_fire_resistance" => {
            Some("+#% to Fire Resistance")
        }
        "base_cold_damage_resistance_%" | "pseudo.pseudo_total_cold_resistance" => {
            Some("+#% to Cold Resistance")
        }
        "base_lightning_damage_resistance_%" | "pseudo.pseudo_total_lightning_resistance" => {
            Some("+#% to Lightning Resistance")
        }
        "base_chaos_damage_resistance_%" | "pseudo.pseudo_total_chaos_resistance" => {
            Some("+#% to Chaos Resistance")
        }
        // Attributes
        "additional_strength" | "pseudo.pseudo_total_strength" => Some("+# to Strength"),
        "additional_dexterity" | "pseudo.pseudo_total_dexterity" => Some("+# to Dexterity"),
        "additional_intelligence" | "pseudo.pseudo_total_intelligence" => {
            Some("+# to Intelligence")
        }
        "additional_all_attributes" | "pseudo.pseudo_total_attributes" => {
            Some("+# to all Attributes")
        }
        // Gem levels
        "projectile_skill_gem_level_+" => Some("+# to Level of all Projectile Skills"),
        "melee_skill_gem_level_+" => Some("+# to Level of all Melee Skills"),
        "minion_skill_gem_level_+" => Some("+# to Level of all Minion Skills"),
        "attack_skill_gem_level_+" => Some("+# to Level of all Attack Skills"),
        "all_spell_skill_gem_level_+" | "spell_skill_gem_level_+" => {
            Some("+# to Level of all Spell Skills")
        }
        "fire_spell_skill_gem_level_+" => Some("+# to Level of all Fire Spell Skills"),
        "cold_spell_skill_gem_level_+" => Some("+# to Level of all Cold Spell Skills"),
        "lightning_spell_skill_gem_level_+" => Some("+# to Level of all Lightning Spell Skills"),
        "chaos_spell_skill_gem_level_+" => Some("+# to Level of all Chaos Spell Skills"),
        "physical_spell_skill_gem_level_+" => Some("+# to Level of all Physical Spell Skills"),
        // Offense
        "local_physical_damage_+%" => Some("#% increased Physical Damage (local)"),
        "local_minimum_added_physical_damage" | "local_added_physical_damage" => {
            Some("Adds # to # Physical Damage (local)")
        }
        "local_minimum_added_fire_damage" | "local_added_fire_damage" => {
            Some("Adds # to # Fire Damage (local)")
        }
        "local_minimum_added_cold_damage" | "local_added_cold_damage" => {
            Some("Adds # to # Cold Damage (local)")
        }
        "local_minimum_added_lightning_damage" | "local_added_lightning_damage" => {
            Some("Adds # to # Lightning Damage (local)")
        }
        "attack_minimum_added_physical_damage" => Some("Adds # to # Physical Damage to Attacks"),
        "attack_minimum_added_cold_damage" => Some("Adds # to # Cold Damage to Attacks"),
        "attack_minimum_added_fire_damage" => Some("Adds # to # Fire Damage to Attacks"),
        "attack_minimum_added_lightning_damage" => Some("Adds # to # Lightning Damage to Attacks"),
        "local_attack_speed_+%" => Some("#% increased Attack Speed (local)"),
        "attack_speed_+%" => Some("#% increased Attack Speed"),
        "local_critical_strike_chance_+%" => Some("#% increased Critical Hit Chance (local)"),
        "local_critical_strike_chance" => Some("+#% to Critical Hit Chance (local)"),
        "critical_strike_chance_+%" => Some("#% increased Critical Hit Chance"),
        "attack_critical_strike_chance_+%" => Some("#% increased Critical Hit Chance for Attacks"),
        "base_critical_strike_multiplier_+" => Some("#% increased Critical Damage Bonus"),
        "attack_critical_strike_multiplier_+" => {
            Some("#% increased Critical Damage Bonus for Attack Damage")
        }
        "elemental_damage_with_attack_skills_+%" => {
            Some("#% increased Elemental Damage with Attacks")
        }
        "bow_damage_+%" => Some("#% increased Damage with Bow Skills"),
        "local_accuracy_rating" => Some("+# to Accuracy Rating (local)"),
        "accuracy_rating" => Some("+# to Accuracy Rating"),
        "number_of_additional_arrows" => Some("Bow Attacks fire # additional Arrows"),
        "critical_strikes_have_culling_strike" => Some("Critical Strikes have Culling Strike"),
        "mana_gained_on_kill" | "base_mana_gained_on_kill" => Some("Gain # Mana per Enemy Killed"),
        "spell_damage_+%" => Some("#% increased Spell Damage"),
        "base_cast_speed_+%" | "cast_speed_+%" => Some("#% increased Cast Speed"),
        "mana_regeneration_rate_+%" => Some("#% increased Mana Regeneration Rate"),
        // Defences
        "local_evasion_rating_+%" => Some("#% increased Evasion Rating (local)"),
        "evasion_rating_+%" => Some("#% increased Evasion Rating"),
        "local_base_evasion_rating" => Some("+# to Evasion Rating (local)"),
        "base_evasion_rating" => Some("+# to Evasion Rating"),
        "local_energy_shield" => Some("+# to maximum Energy Shield (local)"),
        "local_energy_shield_+%" => Some("#% increased Energy Shield (local)"),
        "maximum_energy_shield_+%" => Some("#% increased maximum Energy Shield"),
        "base_maximum_energy_shield" => Some("+# to maximum Energy Shield"),
        "local_evasion_and_energy_shield_+%" => {
            Some("#% increased Evasion and Energy Shield (local)")
        }
        "local_armour_and_energy_shield_+%" => {
            Some("#% increased Armour and Energy Shield (local)")
        }
        "base_physical_damage_reduction_rating" => Some("+# to Armour"),
        "local_physical_damage_reduction_rating_+%" => Some("#% increased Armour (local)"),
        "global_armour_evasion_energy_shield_+%" => {
            Some("#% increased Global Armour, Evasion and Energy Shield")
        }
        "local_armour_and_evasion_and_energy_shield_+%" => {
            Some("#% increased Armour, Evasion and Energy Shield (local)")
        }
        "local_block_chance_+%" => Some("#% increased Block Chance (local)"),
        "base_deflection_rating_%_of_evasion_rating" => {
            Some("Gain Deflection Rating equal to #% of Evasion Rating")
        }
        // Allies in Presence & Minions
        "allies_in_presence_damage_+%" => Some("Allies in your Presence deal #% increased Damage"),
        "allies_in_presence_attack_minimum_added_physical_damage" => {
            Some("Allies in your Presence deal # to # added Attack Physical Damage")
        }
        "allies_in_presence_attack_minimum_added_lightning_damage" => {
            Some("Allies in your Presence deal # to # added Attack Lightning Damage")
        }
        "allies_in_presence_attack_minimum_added_cold_damage" => {
            Some("Allies in your Presence deal # to # added Attack Cold Damage")
        }
        "allies_in_presence_attack_minimum_added_fire_damage" => {
            Some("Allies in your Presence deal # to # added Attack Fire Damage")
        }
        "allies_in_presence_attack_speed_+%" => {
            Some("Allies in your Presence have #% increased Attack Speed")
        }
        "allies_in_presence_critical_strike_multiplier_+" => {
            Some("Allies in your Presence have #% increased Critical Damage Bonus")
        }
        "allies_in_presence_damage_%_to_gain_as_chaos" => {
            Some("Allies in your Presence gain #% of Damage as Extra Chaos Damage")
        }
        "allies_in_presence_damage_%_to_gain_as_fire" => {
            Some("Allies in your Presence gain #% of Damage as Extra Fire Damage")
        }
        "presence_area_of_effect_+%" => Some("#% increased Presence Area of Effect"),
        "minion_damage_+%" => Some("Minions deal #% increased Damage"),
        "minion_attack_and_cast_speed_+%" => {
            Some("Minions have #% increased Attack and Cast Speed")
        }
        "minion_critical_strike_multiplier_+" => {
            Some("Minions have #% increased Critical Damage Bonus")
        }
        "minion_critical_strike_chance_+%" => Some("Minions have #% increased Critical Hit Chance"),
        "minion_maximum_life_+%" => Some("Minions have #% increased maximum Life"),
        "minion_elemental_resistance_%" => Some("Minions have +#% to all Elemental Resistances"),
        // Utility & common PoE 2 build/item stats
        "item_found_rarity_+%" | "base_item_found_rarity_+%" => {
            Some("#% increased Rarity of Items found")
        }
        "flask_life_recovery_rate_+%" => Some("#% increased Flask Life Recovery rate"),
        "flask_mana_recovery_rate_+%" => Some("#% increased Flask Mana Recovery rate"),
        "base_mana_leech_from_physical_attack_damage_permyriad" => {
            Some("Leech #% of Physical Attack Damage as Mana")
        }
        "base_life_leech_from_physical_attack_damage_permyriad" => {
            Some("Leech #% of Physical Attack Damage as Life")
        }
        "projectile_damage_+%" => Some("#% increased Projectile Damage"),
        "spear_damage_+%" => Some("#% increased Spear Damage"),
        "spear_critical_strike_multiplier_+" => {
            Some("#% increased Critical Damage Bonus with Spears")
        }
        "lightning_damage_+%" => Some("#% increased Lightning Damage"),
        "shock_chance_+%" => Some("#% increased chance to Shock"),
        "shock_effect_+%" => Some("#% increased Magnitude of Shock you inflict"),
        "lightning_skill_additional_chains" => Some("Lightning Skills Chain +# additional times"),
        "non_skill_base_all_damage_%_to_gain_as_fire" => {
            Some("Gain #% of Damage as Extra Fire Damage")
        }
        "non_skill_base_all_damage_%_to_gain_as_lightning" => {
            Some("Gain #% of Damage as Extra Lightning Damage")
        }
        "total_base_life_regeneration_rate_per_minute_%_granted_to_allies_in_your_presence"
        | "allies_in_presence_life_regeneration_rate_per_minute_equal_to_their_maximum_life_%" => {
            Some("Allies in your Presence Regenerate #% of their Maximum Life per second")
        }
        "accuracy_rating_is_doubled" => Some("Accuracy Rating is Doubled"),
        "critical_strikes_ignore_elemental_resistances" => {
            Some("Critical Hits ignore Enemy Monster Elemental Resistances")
        }
        "enemies_in_presence_elemental_damage_resisted_by_lowest_elemental_resistance" => Some(
            "Enemies in your Presence have Elemental Damage resisted by their lowest Resistance",
        ),
        "has_unique_lightning_shrine_effect" => Some("Triggers Lightning Shrine while Equipped"),
        "local_weapon_no_physical_damage" => Some("Deals no Physical Damage"),
        "local_charm_slots" => Some("+# Charm Slots"),
        "local_life_gain_per_target" => Some("Gain # Life per Enemy Hit with Attacks"),
        "light_radius_+%" => Some("#% increased Light Radius"),
        "local_item_can_be_instilled" => Some("Can be Instilled"),
        "slows_have_no_potency_on_you_while_sprinting" => {
            Some("Slows have no potency on you while Sprinting")
        }
        "mod_granted_passive_hash" => Some("Allocates Passive Skill"),
        "poison_as_though_dealing_x_damage_on_block" => Some("Poisons Enemies on Block"),
        _ => None,
    };

    if let Some(phrase) = mapped {
        return (phrase.to_string(), true);
    }

    // Fallback: humanize snake_case stat IDs cleanly (flagged as unmapped for F16 warning telemetry).
    let stripped = trimmed
        .strip_prefix("pseudo.")
        .or_else(|| trimmed.strip_prefix("explicit."))
        .unwrap_or(trimmed);
    let humanized = stripped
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
        .join(" ");
    (humanized, false)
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

fn flush_lexical_line(current: &mut String, lines: &mut Vec<String>) {
    if !current.trim().is_empty() {
        lines.push(current.trim().to_string());
    }
    current.clear();
}

fn format_lexical_rotation_entries(entries: &[Value]) -> Vec<String> {
    let mut steps = Vec::new();
    for entry in entries {
        let entity = entry.get("entity").and_then(Value::as_object);
        let raw_name = entity
            .and_then(|e| e.get("name").or_else(|| e.get("id")))
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let skill_name = if raw_name.is_empty() {
            String::new()
        } else if raw_name.contains('/') {
            humanize_maxroll_gem_id(raw_name)
        } else {
            raw_name.to_string()
        };
        let hint = entry
            .get("hint")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if !skill_name.is_empty() && !hint.is_empty() && !hint.eq_ignore_ascii_case(&skill_name) {
            steps.push(format!("{skill_name} ({hint})"));
        } else if !skill_name.is_empty() {
            steps.push(skill_name);
        } else if !hint.is_empty() {
            steps.push(hint.to_string());
        }
    }
    steps
}

fn emit_canonical_rotation_pair(
    title: &str,
    opener: &[String],
    loop_steps: &[String],
    out: &mut Vec<String>,
) {
    let clean_title = title.trim();
    match (!opener.is_empty(), !loop_steps.is_empty()) {
        (true, true) => {
            if clean_title.is_empty() {
                out.push(format!("Opener: {}", opener.join(" -> ")));
                out.push(format!("Loop: {}", loop_steps.join(" -> ")));
            } else {
                out.push(format!("{clean_title} (Opener): {}", opener.join(" -> ")));
                out.push(format!("{clean_title} (Loop): {}", loop_steps.join(" -> ")));
            }
        }
        (true, false) => {
            if clean_title.is_empty() {
                out.push(format!("Opener: {}", opener.join(" -> ")));
            } else {
                out.push(format!("{clean_title}: {}", opener.join(" -> ")));
            }
        }
        (false, true) => {
            if clean_title.is_empty() {
                out.push(format!("Loop: {}", loop_steps.join(" -> ")));
            } else {
                out.push(format!("{clean_title}: {}", loop_steps.join(" -> ")));
            }
        }
        (false, false) => {}
    }
}

fn collect_lexical_rotations(node: &Value, out: &mut Vec<String>) {
    match node {
        Value::Array(arr) => {
            for item in arr {
                collect_lexical_rotations(item, out);
            }
        }
        Value::Object(map) => {
            if let Some(root) = map.get("root") {
                collect_lexical_rotations(root, out);
                return;
            }
            let node_type = map.get("type").and_then(Value::as_str).unwrap_or_default();
            if node_type == "rotation-container" {
                let mut title = String::new();
                let mut opener: Vec<String> = Vec::new();
                let mut loop_steps: Vec<String> = Vec::new();
                if let Some(children) = map.get("children").and_then(Value::as_array) {
                    for child in children {
                        let ctype = child
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if ctype == "rotation-title" {
                            let t = normalize_prose_text(&extract_lexical_plain_text(child));
                            if !t.is_empty() {
                                title = t;
                            }
                        } else if ctype == "rotation"
                            && let Some(data) = child.get("data").and_then(Value::as_object)
                        {
                            if let Some(arr) = data.get("opener").and_then(Value::as_array) {
                                opener.extend(format_lexical_rotation_entries(arr));
                            }
                            if let Some(arr) = data.get("loop").and_then(Value::as_array) {
                                loop_steps.extend(format_lexical_rotation_entries(arr));
                            }
                        }
                    }
                }
                emit_canonical_rotation_pair(&title, &opener, &loop_steps, out);
                return;
            }
            if node_type == "rotation" {
                if let Some(data) = map.get("data").and_then(Value::as_object) {
                    let opener = data
                        .get("opener")
                        .and_then(Value::as_array)
                        .map(|a| format_lexical_rotation_entries(a))
                        .unwrap_or_default();
                    let loop_steps = data
                        .get("loop")
                        .and_then(Value::as_array)
                        .map(|a| format_lexical_rotation_entries(a))
                        .unwrap_or_default();
                    emit_canonical_rotation_pair("", &opener, &loop_steps, out);
                }
                return;
            }
            if let Some(children) = map.get("children") {
                collect_lexical_rotations(children, out);
            }
        }
        _ => {}
    }
}

/// Extracts Maxroll `notesVersion 4` Lexical `rotation-container` / `rotation`
/// nodes into canonical `stage_sections["rotations"]` lines (`V060 N1`).
pub fn extract_lexical_rotation_lines(node: &Value) -> Vec<String> {
    let mut out = Vec::new();
    collect_lexical_rotations(node, &mut out);
    out
}

fn strip_balanced_parens_local(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn strip_trailing_repeat_suffix(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.rfind(" x").or_else(|| trimmed.rfind(" X")) {
        let suffix = &trimmed[pos + 2..];
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            return trimmed[..pos].trim_end();
        }
    }
    trimmed
}

fn canonical_rotation_dedup_key(line: &str) -> (String, Vec<String>) {
    let (raw_title, raw_chain) = line
        .split_once(':')
        .map(|(t, c)| (t.trim(), c.trim()))
        .unwrap_or(("Rotation", line.trim()));
    let mut base_title = raw_title.to_ascii_lowercase();
    for suffix in [" (opener)", " (loop)"] {
        if let Some(stripped) = base_title.strip_suffix(suffix) {
            base_title = stripped.trim().to_string();
            break;
        }
    }
    let mut gems = Vec::new();
    for step in raw_chain.split("->") {
        for part in step.split('+') {
            let no_parens = strip_balanced_parens_local(part);
            let no_count = strip_trailing_repeat_suffix(&no_parens);
            let norm = no_count
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase();
            if !norm.is_empty() {
                gems.push(norm);
            }
        }
    }
    (base_title, gems)
}

fn merge_lexical_and_legacy_rotations(
    lexical_lines: Vec<String>,
    legacy_lines: Vec<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_exact_lexical: HashSet<(String, Vec<String>)> = HashSet::new();
    let mut seen_base_keys: HashSet<(String, Vec<String>)> = HashSet::new();

    for line in lexical_lines {
        let raw_title_lower = line
            .split_once(':')
            .map(|(t, _)| t.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let base_key = canonical_rotation_dedup_key(&line);
        let exact_key = (raw_title_lower, base_key.1.clone());
        if seen_exact_lexical.insert(exact_key) {
            seen_base_keys.insert(base_key);
            out.push(line);
        }
    }

    for line in legacy_lines {
        let base_key = canonical_rotation_dedup_key(&line);
        if seen_base_keys.insert(base_key) {
            out.push(line);
        }
    }

    out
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

            // B2: Maxroll notesVersion 4 `rotation` node with `data.opener` / `data.loop`.
            if node_type == "rotation" {
                flush_lexical_line(current, lines);
                if let Some(data) = map.get("data").and_then(Value::as_object) {
                    for (key, label) in [("opener", "Opener"), ("loop", "Loop")] {
                        if let Some(arr) = data.get(key).and_then(Value::as_array) {
                            let steps = format_lexical_rotation_entries(arr);
                            if !steps.is_empty() {
                                lines.push(format!("{label}: {}", steps.join(" -> ")));
                            }
                        }
                    }
                }
                if let Some(children) = map.get("children") {
                    collect_lexical_text(children, current, lines);
                    flush_lexical_line(current, lines);
                }
                return;
            }

            // B4: Separate `pros-cons-column` nodes by `prosConsType` ("pros" vs "cons").
            if node_type == "pros-cons-column" {
                flush_lexical_line(current, lines);
                let heading = map
                    .get("prosConsType")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .and_then(|t| {
                        if t.eq_ignore_ascii_case("pros") {
                            Some("Pros:")
                        } else if t.eq_ignore_ascii_case("cons") {
                            Some("Cons:")
                        } else {
                            None
                        }
                    });
                let mut col_lines = Vec::new();
                let mut col_cur = String::new();
                if let Some(text) = map.get("text").and_then(Value::as_str) {
                    col_cur.push_str(text);
                }
                if let Some(children) = map.get("children") {
                    collect_lexical_text(children, &mut col_cur, &mut col_lines);
                }
                flush_lexical_line(&mut col_cur, &mut col_lines);
                if !col_lines.is_empty() {
                    if let Some(h) = heading {
                        lines.push(h.to_string());
                    }
                    lines.extend(col_lines);
                }
                return;
            }

            let is_block = matches!(
                node_type,
                "paragraph"
                    | "heading"
                    | "listitem"
                    | "checklist-item"
                    | "linebreak"
                    | "rotation-title"
                    | "rotation-description"
                    | "rotation-container"
                    | "pros-cons-container"
            );
            if is_block && node_type != "linebreak" {
                flush_lexical_line(current, lines);
            }
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                current.push_str(text);
            }
            if let Some(children) = map.get("children") {
                collect_lexical_text(children, current, lines);
            }
            if is_block {
                flush_lexical_line(current, lines);
            }
        }
        _ => {}
    }
}

#[allow(dead_code)]
fn _keep_arc_import_for_parity(_: Option<Arc<()>>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn b1_lootfilter_links_maps_ggg_slugs_preserves_safe_https_and_rejects_unsafe() {
        assert_eq!(
            normalize_and_validate_loot_filter_url("poe-item-filter/Qm23zWsZ").as_deref(),
            Some("https://www.pathofexile.com/item-filter/Qm23zWsZ")
        );
        assert_eq!(
            normalize_and_validate_loot_filter_url("/poe-item-filter/Qm23zWsZ").as_deref(),
            Some("https://www.pathofexile.com/item-filter/Qm23zWsZ")
        );
        assert_eq!(
            normalize_and_validate_loot_filter_url(
                "poe-account/view-profile/Havoc6-1629/item-filters"
            )
            .as_deref(),
            Some("https://www.pathofexile.com/account/view-profile/Havoc6-1629/item-filters")
        );
        assert_eq!(
            normalize_and_validate_loot_filter_url(
                "/poe-account/view-profile/Havoc6-1629/item-filters"
            )
            .as_deref(),
            Some("https://www.pathofexile.com/account/view-profile/Havoc6-1629/item-filters")
        );
        // Preserves already-absolute safe HTTPS URLs without double-prefixing.
        assert_eq!(
            normalize_and_validate_loot_filter_url("https://www.pathofexile.com/item-filter/Abc12")
                .as_deref(),
            Some("https://www.pathofexile.com/item-filter/Abc12")
        );
        assert_eq!(
            normalize_and_validate_loot_filter_url("https://www.filterblade.xyz/?game=Poe2")
                .as_deref(),
            Some("https://www.filterblade.xyz/?game=Poe2")
        );
        // Query strings and fragments with `%2F` or `..` must NOT trigger path traversal rejection.
        assert_eq!(
            normalize_and_validate_loot_filter_url("https://www.filterblade.xyz/?param=a%2Fb")
                .as_deref(),
            Some("https://www.filterblade.xyz/?param=a%2Fb")
        );
        assert_eq!(
            normalize_and_validate_loot_filter_url(
                "https://www.pathofexile.com/item-filter/Qm23zWsZ#.."
            )
            .as_deref(),
            Some("https://www.pathofexile.com/item-filter/Qm23zWsZ#..")
        );
        assert_eq!(
            normalize_and_validate_loot_filter_url(
                "https://maxroll.gg/poe2/getting-started/loot-filter"
            )
            .as_deref(),
            Some("https://maxroll.gg/poe2/getting-started/loot-filter")
        );
        // Rejects unsafe schemes, disallowed hosts, control chars, and whitespace.
        for bad in [
            "javascript:alert(1)",
            "http://www.pathofexile.com/item-filter/Qm23zWsZ",
            "file:///C:/Windows/System32/cmd.exe",
            "https://evil.example.com/item-filter/Qm23zWsZ",
            "https://user:pass@www.pathofexile.com/item-filter/Qm23zWsZ",
            "https://www.pathofexile.com:8443/item-filter/Qm23zWsZ",
            "poe-item-filter/Qm23zWsZ\nfoo",
            "poe-item-filter/Qm23zWsZ extra",
            "poe-item-filter/../../etc/passwd",
            // BL1: non-ASCII / multi-byte UTF-8 boundary inputs (must never panic).
            "abcdefgé",
            "éééééééé",
            "日本語フィルター",
            // BL3: raw & percent-encoded traversal and disallowed pathofexile.com paths.
            "poe-item-filter/%2e%2e/logout",
            "poe-item-filter/%2E%2E/logout",
            "poe-item-filter/Qm23zWsZ%2f..%2flogout",
            "poe-item-filter/Qm23zWsZ%5c..%5clogout",
            "/item-filter/../logout",
            "https://www.pathofexile.com/item-filter/../logout",
            "https://www.pathofexile.com/item-filter/%2e%2e/logout",
            "https://www.pathofexile.com/item-filter/%2E%2E/logout",
            "https://www.pathofexile.com/item-filter/%252e%252e/logout",
            "poe-item-filter/%252e%252e/logout",
            "https://www.pathofexile.com/account/../logout",
            "https://www.pathofexile.com/logout",
            "https://pathofexile.com/logout",
            "https://www.pathofexile.com/item-filter/",
            "https://www.pathofexile.com/account/",
        ] {
            assert!(
                normalize_and_validate_loot_filter_url(bad).is_none(),
                "must reject unsafe lootfilter URL: {bad:?}"
            );
        }

        // End-to-end extract_top_level_guide_prose check.
        let data = json!({
            "lootfilterLinks": [
                { "name": "Leveling Filter", "link": "poe-item-filter/Qm23zWsZ" },
                { "name": "Havoc Filters", "link": "/poe-account/view-profile/Havoc6-1629/item-filters" },
                { "name": "Direct", "link": "https://www.pathofexile.com/item-filter/Direct99" },
                { "name": "BadJS", "link": "javascript:alert(1)" },
                { "name": "BadHTTP", "link": "http://www.pathofexile.com/item-filter/Insecure" }
            ]
        });
        let (_notes, links) = extract_top_level_guide_prose(&data);
        assert_eq!(links.len(), 3);
        assert_eq!(
            links[0],
            "Leveling Filter: https://www.pathofexile.com/item-filter/Qm23zWsZ"
        );
        assert_eq!(
            links[1],
            "Havoc Filters: https://www.pathofexile.com/account/view-profile/Havoc6-1629/item-filters"
        );
        assert_eq!(
            links[2],
            "Direct: https://www.pathofexile.com/item-filter/Direct99"
        );
    }

    #[test]
    fn b2_lexical_rotation_container_emits_opener_loop_hints_and_descriptions() {
        let doc = json!({
            "root": {
                "type": "root",
                "children": [
                    {
                        "type": "rotation-container",
                        "children": [
                            {
                                "type": "rotation-title",
                                "children": [{ "type": "text", "text": "Boss Rotation" }]
                            },
                            {
                                "type": "rotation",
                                "data": {
                                    "opener": [
                                        {
                                            "entity": {
                                                "type": "poe2-active-skill",
                                                "id": "Metadata/Items/Gems/SkillGemSnipersMark",
                                                "name": "Sniper's Mark",
                                                "icon": "snipers_mark.png"
                                            },
                                            "hint": "Pre-cast on boss",
                                            "descriptionId": "d1"
                                        },
                                        {
                                            "entity": {
                                                "type": "poe2-active-skill",
                                                "id": "Metadata/Items/Gems/SkillGemStormLance",
                                                "name": "Storm Lance",
                                                "icon": "storm_lance.png"
                                            },
                                            "descriptionId": "d2"
                                        }
                                    ],
                                    "loop": [
                                        {
                                            "entity": {
                                                "type": "poe2-active-skill",
                                                "id": "Metadata/Items/Gems/SkillGemExplosiveSpear",
                                                "name": "Explosive Spear",
                                                "icon": "explosive_spear.png"
                                            },
                                            "hint": "Detonate frenzy charges",
                                            "descriptionId": "d3"
                                        }
                                    ]
                                }
                            },
                            {
                                "type": "rotation-description",
                                "id": "d1",
                                "children": [{ "type": "text", "text": "Apply Sniper's Mark before throwing spears." }]
                            }
                        ]
                    },
                    {
                        "type": "rotation-container",
                        "children": [
                            {
                                "type": "rotation",
                                "data": {
                                    "opener": [],
                                    "loop": [
                                        {
                                            "entity": { "name": "Lightning Spear" }
                                        }
                                    ]
                                }
                            }
                        ]
                    }
                ]
            }
        });

        let text = extract_lexical_plain_text(&doc);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"Boss Rotation"), "got lines: {lines:?}");
        assert!(
            lines.contains(&"Opener: Sniper's Mark (Pre-cast on boss) -> Storm Lance"),
            "got lines: {lines:?}"
        );
        assert!(
            lines.contains(&"Loop: Explosive Spear (Detonate frenzy charges)"),
            "got lines: {lines:?}"
        );
        assert!(
            lines.contains(&"Apply Sniper's Mark before throwing spears."),
            "got lines: {lines:?}"
        );
        assert!(
            lines.contains(&"Loop: Lightning Spear"),
            "got lines: {lines:?}"
        );
        // Empty opener array must NOT emit an empty "Opener:" label.
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("Opener:")).count(),
            1,
            "empty opener should be omitted, got: {lines:?}"
        );
    }

    #[test]
    fn b3_lexical_checklist_items_emit_newline_breaks() {
        let doc = json!({
            "root": {
                "type": "root",
                "children": [
                    {
                        "type": "heading",
                        "children": [{ "type": "text", "text": "Act 1 Gear Checklist" }]
                    },
                    {
                        "type": "checklist",
                        "children": [
                            {
                                "type": "checklist-item",
                                "children": [{ "type": "text", "text": "Check Renly for Movement Speed boots" }]
                            },
                            {
                                "type": "checklist-item",
                                "children": [{ "type": "text", "text": "Craft Iron Runes into your Spear" }]
                            },
                            {
                                "type": "checklist-item",
                                "children": [{ "type": "text", "text": "Keep Cold Resistance capped for Count Geonor" }]
                            }
                        ]
                    }
                ]
            }
        });

        let text = extract_lexical_plain_text(&doc);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            vec![
                "Act 1 Gear Checklist",
                "Check Renly for Movement Speed boots",
                "Craft Iron Runes into your Spear",
                "Keep Cold Resistance capped for Count Geonor",
            ]
        );
    }

    #[test]
    fn b4_lexical_pros_cons_columns_separate_with_headings() {
        let doc = json!({
            "root": {
                "type": "root",
                "children": [
                    {
                        "type": "paragraph",
                        "children": [{ "type": "text", "text": "Fast spear build for campaign and endgame." }]
                    },
                    {
                        "type": "pros-cons-container",
                        "children": [
                            {
                                "type": "pros-cons-column",
                                "prosConsType": "PROS",
                                "children": [
                                    { "type": "listitem", "children": [{ "type": "text", "text": "Screen-wide clear speed" }] },
                                    { "type": "listitem", "children": [{ "type": "text", "text": "Smooth campaign scaling" }] }
                                ]
                            },
                            {
                                "type": "pros-cons-column",
                                "prosConsType": "cons",
                                "children": [
                                    { "type": "listitem", "children": [{ "type": "text", "text": "Needs accuracy investment" }] },
                                    { "type": "listitem", "children": [{ "type": "text", "text": "Two-button boss rotation" }] }
                                ]
                            }
                        ]
                    }
                ]
            }
        });

        let text = extract_lexical_plain_text(&doc);
        let lines: Vec<&str> = text.lines().collect();
        let pros_idx = lines
            .iter()
            .position(|l| *l == "Pros:")
            .expect("must emit Pros: heading");
        let cons_idx = lines
            .iter()
            .position(|l| *l == "Cons:")
            .expect("must emit Cons: heading");
        assert!(pros_idx < cons_idx);
        assert_eq!(lines[pros_idx + 1], "Screen-wide clear speed");
        assert_eq!(lines[pros_idx + 2], "Smooth campaign scaling");
        assert_eq!(lines[cons_idx + 1], "Needs accuracy investment");
        assert_eq!(lines[cons_idx + 2], "Two-button boss rotation");
    }

    #[test]
    fn b5_skill_rotations_preserves_multicast_and_dedups_redundant_hint() {
        let catalog = load_embedded_gem_catalog();
        let profile = json!({
            "skillRotations": [
                {
                    "name": "Single Target",
                    "groups": [
                        {
                            "gems": [{ "id": "Metadata/Items/Gems/SkillGemStormLance" }],
                            "text": "Apply Shock"
                        },
                        {
                            "gems": [
                                { "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" },
                                { "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" },
                                { "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" }
                            ],
                            "text": ""
                        }
                    ]
                },
                {
                    "name": "Redundant Hint Check",
                    "groups": [
                        {
                            "gems": [{ "id": "Metadata/Items/Gems/SkillGemContagion" }],
                            "text": "Contagion"
                        },
                        {
                            "gems": [{ "id": "Metadata/Items/Gems/SkillGemEssenceDrain" }],
                            "text": "  essence drain "
                        }
                    ]
                }
            ]
        });

        let sections = extract_profile_sections(&profile, catalog);
        let rotations = sections.get("rotations").expect("rotations section");
        assert!(
            rotations.contains("Single Target: Storm Lance (Apply Shock) -> Explosive Spear x3"),
            "must preserve repeated casts as x3, got:\n{rotations}"
        );
        assert!(
            rotations.contains("Redundant Hint Check: Contagion -> Essence Drain"),
            "must omit redundant parenthetical hint matching gem name, got:\n{rotations}"
        );
        assert!(!rotations.contains("Contagion (Contagion)"));
        assert!(!rotations.contains("Essence Drain (essence drain)"));
    }
}

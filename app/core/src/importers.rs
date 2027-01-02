use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use base64::Engine;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::{Compression, GzBuilder};
use quick_xml::events::Event;
use quick_xml::{Reader, Writer};
use regex::Regex;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::bundled_packs::bundled_build_pack_by_id;
use crate::gear_paste::{EquippedItem, EquippedSlot, ItemDefenseStats, ItemRarity};
use crate::model::{
    AttributeChoice, BuildPack, BuildSource, GearSlot, GearSlotPriority, LevelBracket,
    PassiveMilestone, PassiveTreeStep, SkillLink, SpiritGemEntry,
};
use crate::tree_diff::branch_first_order_new_nodes;
use crate::tree_graph::{PassiveTreeGraph, load_embedded_tree};

/// Maximum accepted raw GGG `.build` JSON size (`2 MiB`).
pub const MAX_GGG_BUILD_BYTES: usize = 2 * 1024 * 1024;

/// Maximum accepted decompressed PoB2 XML payload size (`4 MiB`).
pub const MAX_POB2_DECOMPRESSED_BYTES: usize = 4 * 1024 * 1024;

/// Maximum accepted compressed gzip payload size for persisted PoB2 XML (`512 KiB`).
pub const MAX_POB2_COMPRESSED_XML_BYTES: usize = 512 * 1024;

/// Maximum number of `.build` files returned by [`scan_build_planner_dir`].
const MAX_DISCOVERED_BUILD_FILES: usize = 64;

/// Ownership marker key injected into exported `.build` JSON documents (`D6`).
pub const MANAGED_BY_KEY: &str = "managed_by";

/// Ownership marker value injected into exported `.build` JSON documents (`D6`).
pub const MANAGED_BY_VALUE: &str = "Nem-PoE2-Companion";

/// Metadata for one `.build` file discovered inside `<poe2_user_dir>/BuildPlanner/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredBuildFile {
    pub path: PathBuf,
    pub filename: String,
    pub modified_ms: u64,
    pub byte_len: u64,
}

/// Strictly read-only scan of `<poe2_user_dir>/BuildPlanner/` returning up to
/// `64` `.build` files (`<= MAX_GGG_BUILD_BYTES`) sorted newest-first.
///
/// Returns an empty `Vec` cleanly if the directory is missing or unreadable.
pub fn scan_build_planner_dir(poe2_user_dir: &Path) -> Vec<DiscoveredBuildFile> {
    let planner_dir = poe2_user_dir.join("BuildPlanner");
    let Ok(entries) = fs::read_dir(&planner_dir) else {
        return Vec::new();
    };

    let mut discovered = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let byte_len = meta.len();
        if byte_len > MAX_GGG_BUILD_BYTES as u64 {
            continue;
        }
        let is_build_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("build"));
        if !is_build_ext {
            continue;
        }
        let Some(filename) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis().min(u64::MAX as u128) as u64)
            .unwrap_or(0);

        discovered.push(DiscoveredBuildFile {
            path,
            filename,
            modified_ms,
            byte_len,
        });
    }

    discovered.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.filename.cmp(&b.filename))
    });
    discovered.truncate(MAX_DISCOVERED_BUILD_FILES);
    discovered
}

/// Unified build import source accepted by [`import_build`].
#[derive(Debug, Clone, Copy)]
pub enum BuildImportInput<'a> {
    BundledPreset(&'a str),
    GggBuildJson(&'a str),
    Pob2ShareCode(&'a str),
}

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("unknown bundled build preset '{0}'")]
    UnknownPreset(String),
    #[error("GGG .build JSON payload exceeds 2 MiB limit ({size} bytes)")]
    PayloadTooLarge { size: usize },
    #[error("invalid GGG .build JSON: {0}")]
    InvalidGggJson(String),
    #[error("invalid PoB2 Base64 share code: {0}")]
    InvalidBase64(String),
    #[error("PoB2 decompressed XML exceeds 4 MiB limit")]
    DecompressedPayloadTooLarge,
    #[error("PoB2 compressed XML exceeds 512 KiB limit")]
    CompressedPayloadTooLarge,
    #[error("PoB2 zlib decompression failed: {0}")]
    ZlibError(String),
    #[error("PoB2 XML contains forbidden DTD or entity declaration")]
    ForbiddenXmlEntity,
    #[error("invalid PoB2 XML document: {0}")]
    InvalidPob2Xml(String),
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("GGG .build export requires a pack originally imported from an official .build file")]
    RequiresImportedGggSource,
    #[error("invalid export filename '{0}' (must match ^Nem-[A-Za-z0-9_-]+\\.build$)")]
    InvalidExportFilename(String),
    #[error("export payload is missing required managed_by ownership marker")]
    MissingManagedMarker,
    #[error("refusing to overwrite unmanaged existing .build file: {0}")]
    UnmanagedExistingFile(PathBuf),
    #[error("JSON error during .build export: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error during .build export: {0}")]
    Io(#[from] std::io::Error),
}

/// Pure output of [`export_ggg_build`] ready for [`write_ggg_build_export`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GggBuildExport {
    pub filename: String,
    pub content: String,
}

/// Receipt returned by [`write_ggg_build_export`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildExportReceipt {
    pub target_path: PathBuf,
    pub backup_path: Option<PathBuf>,
}

/// Unified build importer normalizing bundled presets, official GGG
/// `BuildPlanner\*.build` JSON files, and PoB2 share codes into [`BuildPack`].
pub fn import_build(input: BuildImportInput<'_>) -> Result<BuildPack, ImportError> {
    match input {
        BuildImportInput::BundledPreset(id) => {
            bundled_build_pack_by_id(id).ok_or_else(|| ImportError::UnknownPreset(id.to_string()))
        }
        BuildImportInput::GggBuildJson(raw) => import_ggg_build_json(raw),
        BuildImportInput::Pob2ShareCode(code) => import_pob2_share_code(code),
    }
}

fn import_ggg_build_json(raw: &str) -> Result<BuildPack, ImportError> {
    if raw.len() > MAX_GGG_BUILD_BYTES {
        return Err(ImportError::PayloadTooLarge { size: raw.len() });
    }

    let raw_doc: Value =
        serde_json::from_str(raw).map_err(|e| ImportError::InvalidGggJson(e.to_string()))?;
    let obj = raw_doc
        .as_object()
        .ok_or_else(|| ImportError::InvalidGggJson("top-level JSON must be an object".into()))?;

    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ImportError::InvalidGggJson("missing non-empty 'name' field".into()))?
        .to_string();

    let author = obj
        .get("author")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("GGG Build Planner")
        .to_string();

    let description = obj
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    let link = obj
        .get("link")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let raw_ascendancy = obj
        .get("ascendancy")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Shadow");

    let resolved_ascendancy = canonical_ascendancy_name(raw_ascendancy)
        .map(str::to_string)
        .or_else(|| {
            load_embedded_tree().ok().and_then(|g| {
                g.ascendancy_starts
                    .keys()
                    .find(|k| k.eq_ignore_ascii_case(raw_ascendancy))
                    .cloned()
            })
        });

    let accepted_class_names = class_family_for_name(raw_ascendancy);
    let parsed_skills = extract_ggg_skills(obj.get("skills"));
    let parsed_passives = extract_ggg_passives(obj.get("passives"));
    let parsed_inventory = extract_ggg_inventory(obj.get("inventory_slots"));

    let mut notes = strip_ggg_markup(&description);
    if let Some(url) = link {
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes.push_str("Link: ");
        notes.push_str(url);
    }

    let source_url = link.map(str::to_string);
    let slug = sanitize_slug(&name);
    let tree = load_embedded_tree().ok();
    let (brackets, tree_steps) = build_ggg_brackets_and_steps(
        &slug,
        &parsed_skills,
        &parsed_passives,
        &parsed_inventory,
        &notes,
        tree,
        &accepted_class_names,
        resolved_ascendancy.as_deref(),
    );

    let recommended_attribute_hints = extract_ggg_attribute_hints(&parsed_passives, tree);

    Ok(BuildPack {
        id: format!("ggg_{slug}"),
        name,
        author,
        source: BuildSource::GggBuildJson,
        accepted_class_names,
        character_name: None,
        brackets,
        raw_ggg_doc: Some(raw_doc),
        source_url,
        ascendancy: resolved_ascendancy,
        tree_steps,
        user_renamed: false,
        user_modified: false,
        recommended_quest_choices: BTreeMap::new(),
        recommended_attribute_hints,
        default_active_stage_idx: None,
        guide_notes: BTreeMap::new(),
        loot_filter_links: Vec::new(),
        armor_defense_archetype: None,
        raw_pob2_xml_b64_gz: None,
    })
}

/// Parses `<rgb(R, G, B)>` color markup from Maxroll / official `.build` passive
/// `additional_text` into a non-counted hover-only attribute hint (`ADR-0006`).
///
/// Prefers the `Option:` section (`... is recommended`) over `Next node:` text so
/// chained selectable `+5 Attribute` nodes never inherit the *next* node's color.
fn parse_rgb_attribute_hint(additional_text: &str) -> Option<AttributeChoice> {
    static RGB_RE: OnceLock<Regex> = OnceLock::new();
    let re = RGB_RE.get_or_init(|| {
        Regex::new(r"(?i)<rgb\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*\)>")
            .expect("valid rgb hint regex")
    });

    let lower = additional_text.to_ascii_lowercase();
    let search_slice = if let Some(opt_idx) = lower.find("option:") {
        &additional_text[opt_idx..]
    } else if let Some(rec_idx) = lower.find("is recommended") {
        let start = additional_text[..rec_idx]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        &additional_text[start..rec_idx]
    } else if lower.contains("next node:") {
        return None;
    } else {
        additional_text
    };

    let caps = re.captures(search_slice)?;
    let r: u16 = caps.get(1)?.as_str().parse().ok()?;
    let g: u16 = caps.get(2)?.as_str().parse().ok()?;
    let b: u16 = caps.get(3)?.as_str().parse().ok()?;

    // Exact Maxroll PoE 2 RGB tokens:
    // Str: (200, 103, 110), Dex: (134, 189, 163), Int: (162, 207, 251).
    if r > g && r > b {
        Some(AttributeChoice::Str)
    } else if g >= r && g >= b {
        Some(AttributeChoice::Dex)
    } else if b > r && b > g {
        Some(AttributeChoice::Int)
    } else {
        None
    }
}

fn extract_ggg_attribute_hints(
    passives: &[ParsedGggPassive],
    tree: Option<&PassiveTreeGraph>,
) -> BTreeMap<u32, AttributeChoice> {
    let mut hints = BTreeMap::new();
    let Some(graph) = tree else {
        return hints;
    };
    for p in passives {
        let Some(text) = p.raw_additional_text.as_deref() else {
            continue;
        };
        let Some(node) = graph.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
        else {
            continue;
        };
        if !node.is_attribute {
            continue;
        }
        if let Some(choice) = parse_rgb_attribute_hint(text) {
            hints.insert(node.skill_id, choice);
        }
    }
    hints
}

#[derive(Debug, Clone)]
struct ParsedGggSupport {
    name: String,
    interval: Option<(u8, u8)>,
}

#[derive(Debug, Clone)]
struct ParsedGggSkill {
    primary_gem: String,
    raw_id: Option<String>,
    supports: Vec<ParsedGggSupport>,
    note: Option<String>,
    interval: Option<(u8, u8)>,
}

#[derive(Debug, Clone)]
struct ParsedGggPassive {
    raw_id: String,
    numeric_id: Option<u32>,
    label: Option<String>,
    additional_text: Option<String>,
    raw_additional_text: Option<String>,
    weapon_set: Option<u8>,
    interval: Option<(u8, u8)>,
}

#[derive(Debug, Clone)]
struct ParsedGggInventorySlot {
    raw_slot: String,
    slot_label: String,
    is_weapon_or_offhand: bool,
    recommended_base: Option<String>,
    leveling_unique: Option<String>,
    ranked_stats: Vec<String>,
    summary: String,
    interval: Option<(u8, u8)>,
}

fn parse_level_interval(val: Option<&Value>) -> Option<(u8, u8)> {
    match val? {
        Value::Number(n) => {
            let lo = n.as_u64()?.clamp(1, 100) as u8;
            Some((lo, 100))
        }
        Value::Array(arr) if !arr.is_empty() => {
            let first = arr.first()?.as_u64()?.clamp(1, 100) as u8;
            if let Some(second) = arr.get(1).and_then(Value::as_u64) {
                let hi = second.clamp(1, 100) as u8;
                if first <= hi {
                    Some((first, hi))
                } else {
                    Some((hi, first))
                }
            } else {
                Some((first, 100))
            }
        }
        _ => None,
    }
}

fn is_universal_interval(interval: (u8, u8)) -> bool {
    interval.0 <= 1 && interval.1 >= 100
}

fn interval_overlaps(item_interval: Option<(u8, u8)>, bracket: (u8, u8)) -> bool {
    match item_interval {
        None => true,
        Some((lo, hi)) => lo <= bracket.1 && hi >= bracket.0,
    }
}

/// Exact 17 persistent Spirit skill internal IDs (`persistent && !support`)
/// extracted from pinned PoB2 `1.0` `src/Data/Gems.lua` (`F2`).
const POE2_1_0_PERSISTENT_SPIRIT_IDS: &[&str] = &[
    "SkillGemAscendancyMirageDeadeye",
    "SkillGemConvalescence",
    "SkillGemEternalRage",
    "SkillGemGhostDance",
    "SkillGemGrimBargain",
    "SkillGemHeraldOfIce",
    "SkillGemJaggedEdge",
    "SkillGemManaRemnants",
    "SkillGemMirageArcher",
    "SkillGemRavenousSwarm",
    "SkillGemSkeletalCleric",
    "SkillGemSkeletalSniper",
    "SkillGemSkeletalWarriorWeaponSkill",
    "SkillGemSummonBeast",
    "SkillGemWarBanner",
    "SkillGemWildProtector",
    "SkillGemWindDancer",
    "SkillGemWolfPack",
];

pub(crate) fn is_known_spirit_gem(gem_name: &str, raw_id: Option<&str>) -> bool {
    if let Some(raw) = raw_id {
        if raw.contains("SpiritGem") || raw.contains("MetaGem") {
            return true;
        }
        let leaf = raw
            .trim()
            .rsplit('/')
            .find(|seg| !seg.is_empty())
            .unwrap_or(raw.trim());
        if POE2_1_0_PERSISTENT_SPIRIT_IDS
            .iter()
            .any(|id| id.eq_ignore_ascii_case(leaf))
        {
            return true;
        }
    }
    let normalized = gem_name.trim().to_ascii_lowercase();
    normalized.starts_with("herald of ")
        || normalized.starts_with("cast on ")
        || normalized.starts_with("cast when ")
        || normalized.starts_with("skeletal ")
        || matches!(
            normalized.as_str(),
            "herald of ice"
                | "herald of ash"
                | "herald of thunder"
                | "herald of plague"
                | "eternal rage"
                | "ghost dance"
                | "wind dancer"
                | "grim feast"
                | "grim bargain"
                | "jagged edge"
                | "mana remnants"
                | "projected mirage"
                | "mirage archer"
                | "mirage deadeye"
                | "ravenous swarm"
                | "war banner"
                | "wolf pack"
                | "tame beast (companion)"
                | "tame beast"
                | "summon beast"
                | "companion"
                | "combat frenzy"
                | "charge infusion"
                | "blasphemy"
                | "raging spirits"
                | "skeletal warriors"
                | "skeletal warrior"
                | "skeletal warrior weapon skill"
                | "skeletal arsonists"
                | "skeletal arsonist"
                | "skeletal cleric"
                | "skeletal clerics"
                | "skeletal sniper"
                | "skeletal snipers"
                | "skeletal frost mage"
                | "skeletal storm mage"
                | "skeletal brute"
                | "skeletal reaver"
                | "cast on freeze"
                | "cast on shock"
                | "cast on ignite"
                | "cast on critical"
                | "cast on minion death"
                | "archmage"
                | "blink"
                | "withering presence"
                | "lingering illusion"
                | "time of need"
                | "scavenged plating"
                | "overwhelming presence"
                | "arctic armour"
                | "alchemist's boon"
                | "alchemists boon"
                | "berserk"
                | "magma barrier"
                | "attritional aura"
                | "elemental conflux"
                | "trinity"
                | "convalescence"
                | "barkskin"
                | "wild protector"
        )
}

fn map_slot_to_gear_slot(raw: &str) -> Option<GearSlot> {
    let lower = raw.trim().to_ascii_lowercase();
    // F3: Skip weapon-swap slots (e.g., "Weapon 1 Swap", "Weapon 2 Swap") and map
    // "Weapon 2" / "Weapon2" (offhand / quiver / shield / focus) BEFORE stripping digits
    // so "Weapon2" never collides with or overwrites "Weapon1".
    if lower.contains("swap") {
        return None;
    }
    if lower == "weapon 2" || lower == "weapon2" {
        return Some(GearSlot::Offhand);
    }

    let cleaned: String = lower.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    match cleaned.as_str() {
        "weapon" | "mainhand" => Some(GearSlot::Weapon),
        "offhand" | "shield" | "quiver" | "focus" => Some(GearSlot::Offhand),
        "helm" | "helmet" => Some(GearSlot::Helmet),
        "body" | "bodyarmour" | "bodyarmor" | "chest" | "armour" | "armor" => {
            Some(GearSlot::BodyArmour)
        }
        "glove" | "gloves" => Some(GearSlot::Gloves),
        "boot" | "boots" => Some(GearSlot::Boots),
        "amulet" => Some(GearSlot::Amulet),
        "ring" | "rings" => Some(GearSlot::Rings),
        "belt" => Some(GearSlot::Belt),
        _ => None,
    }
}

fn is_divider_line(s: &str) -> bool {
    let non_ws: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    non_ws.len() >= 3
        && non_ws
            .iter()
            .all(|&c| matches!(c, '-' | '=' | '_' | '*' | '—' | '–'))
}

fn is_inventory_header_token(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() || is_divider_line(trimmed) {
        return true;
    }
    let normalized = trimmed.trim_end_matches(':').trim().to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "base"
            | "base type"
            | "stat priority"
            | "stat priorities"
            | "required"
            | "optional"
            | "notes"
            | "note"
    )
}

fn strip_leading_rank_number(s: &str) -> &str {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i < bytes.len() && matches!(bytes[i], b'.' | b')') {
        let rest = &trimmed[i + 1..];
        // F5: Never strip a leading `N.` when the next character is a digit
        // (so decimal stats like "1.5% Life Leech" or "0.5% Mana Leech" stay intact).
        if bytes[i] == b'.' && rest.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return trimmed;
        }
        if !rest.trim().is_empty() {
            return rest.trim();
        }
    }
    trimmed
}

fn push_unique_stat(out: &mut Vec<String>, candidate: &str) {
    let cleaned = candidate.trim().trim_end_matches('.').trim();
    if cleaned.is_empty() || is_inventory_header_token(cleaned) {
        return;
    }
    if !out
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(cleaned))
    {
        out.push(cleaned.to_string());
    }
}

/// Parses `inventory_slots[].additional_text` (`F4`), extracting an optional
/// leading base-type line before `Stat Priority`, stripping `Base`, `Stat Priority`,
/// dashed/equals dividers (`---`/`===`), and `Required`/`Optional` headers so real
/// priority stats fill `ranked_stats` `#1..#4` (up to 6).
fn parse_inventory_additional_text(raw: &str) -> (Option<String>, Vec<String>) {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().map(str::trim).collect();

    let has_structured_layout = lines.iter().any(|l| {
        let low = l.trim_end_matches(':').trim().to_ascii_lowercase();
        matches!(
            low.as_str(),
            "stat priority" | "stat priorities" | "required" | "optional" | "base"
        ) || is_divider_line(l)
            || low.starts_with("base:")
    });

    if !has_structured_layout {
        let stats = split_stat_phrases(&normalized);
        return (None, stats);
    }

    let mut extracted_base: Option<String> = None;
    let mut in_stats_section = false;
    let mut saw_stat_priority_header = lines.iter().any(|l| {
        let low = l.trim_end_matches(':').trim().to_ascii_lowercase();
        matches!(low.as_str(), "stat priority" | "stat priorities") || is_divider_line(l)
    });
    if !saw_stat_priority_header {
        // Structured only by Required:/Optional: or Base: prefix.
        saw_stat_priority_header = false;
    }

    let mut out = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let low = line.trim_end_matches(':').trim().to_ascii_lowercase();

        if let Some(rest) = line
            .strip_prefix("Base:")
            .or_else(|| line.strip_prefix("base:"))
            .or_else(|| line.strip_prefix("BASE:"))
        {
            let rest = rest.trim();
            if !rest.is_empty() && extracted_base.is_none() {
                extracted_base = Some(rest.to_string());
            }
            continue;
        }

        if low == "base" || low == "base type" {
            continue;
        }

        if matches!(low.as_str(), "stat priority" | "stat priorities") || is_divider_line(line) {
            in_stats_section = true;
            continue;
        }

        if matches!(low.as_str(), "required" | "optional" | "notes" | "note") {
            in_stats_section = true;
            continue;
        }

        if !in_stats_section && saw_stat_priority_header {
            // Line(s) strictly before `Stat Priority` / `---` carry the item's Base / Unique name.
            if extracted_base.is_none() {
                extracted_base = Some(line.to_string());
            }
            continue;
        }

        let stat = strip_leading_rank_number(line);
        push_unique_stat(&mut out, stat);
    }

    (extracted_base, out)
}

fn split_stat_phrases(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in raw.split([',', ';', '\n']) {
        let trimmed = strip_leading_rank_number(piece);
        push_unique_stat(&mut out, trimmed);
    }
    out
}

fn is_disjoint_intervals(ivs: &[(u8, u8)]) -> bool {
    !ivs.is_empty() && ivs.len() <= 16 && ivs.windows(2).all(|w| w[0].1 < w[1].0)
}

/// Subtracts sorted disjoint `covered` intervals from `span`, returning all
/// uncovered contiguous sub-intervals within `span`.
fn subtract_intervals(span: (u8, u8), covered: &[(u8, u8)]) -> Vec<(u8, u8)> {
    let mut cur_lo = span.0;
    let hi = span.1;
    let mut out = Vec::new();
    for &(c_lo, c_hi) in covered {
        if c_hi < cur_lo {
            continue;
        }
        if c_lo > hi {
            break;
        }
        if c_lo > cur_lo {
            out.push((cur_lo, c_lo - 1));
        }
        if c_hi >= hi {
            return out;
        }
        cur_lo = c_hi + 1;
    }
    if cur_lo <= hi {
        out.push((cur_lo, hi));
    }
    out
}

/// Coalesces overlapping (but not merely adjacent) intervals into minimal disjoint spans.
fn coalesce_overlapping_intervals(mut ivs: Vec<(u8, u8)>) -> Vec<(u8, u8)> {
    if ivs.len() <= 1 {
        return ivs;
    }
    ivs.sort_unstable();
    let mut merged: Vec<(u8, u8)> = Vec::with_capacity(ivs.len());
    for (lo, hi) in ivs {
        if let Some(last) = merged.last_mut()
            && lo <= last.1
        {
            last.1 = last.1.max(hi);
            continue;
        }
        merged.push((lo, hi));
    }
    merged
}

/// Drops wrapper intervals `(a, b)` that span >= 2 other intervals contained within `[a, b]`
/// (`F5`), while preserving any uncovered remainder sub-intervals of stripped wrappers (`F1`).
fn strip_wrapper_intervals(ivs: &[(u8, u8)]) -> Vec<(u8, u8)> {
    if ivs.len() <= 1 {
        return ivs.to_vec();
    }
    let mut kept = Vec::new();
    let mut stripped_wrappers = Vec::new();
    for &(a, b) in ivs {
        let contained_count = ivs
            .iter()
            .filter(|&&(x, y)| (x, y) != (a, b) && x >= a && y <= b)
            .count();
        if contained_count >= 2 {
            stripped_wrappers.push((a, b));
        } else {
            kept.push((a, b));
        }
    }
    if kept.is_empty() {
        return ivs.to_vec();
    }
    if !stripped_wrappers.is_empty() {
        let covered = coalesce_overlapping_intervals(kept.clone());
        for wrapper in stripped_wrappers {
            for rem in subtract_intervals(wrapper, &covered) {
                kept.push(rem);
            }
        }
        kept.sort_unstable();
        kept.dedup();
    }
    kept
}

/// Keeps disjoint `base` brackets and appends sorted disjoint brackets for any
/// passive, gear, or stripped-wrapper span in `all_candidates` not covered by `base` (`F1`).
fn append_uncovered_spans(base: &[(u8, u8)], all_candidates: &[(u8, u8)]) -> Vec<(u8, u8)> {
    let mut sorted_base = base.to_vec();
    sorted_base.sort_unstable();

    let mut uncovered = Vec::new();
    for &cand in all_candidates {
        for piece in subtract_intervals(cand, &sorted_base) {
            uncovered.push(piece);
        }
    }
    if uncovered.is_empty() {
        return sorted_base;
    }

    uncovered.sort_unstable();
    uncovered.dedup();
    let uncovered = strip_wrapper_intervals(&uncovered);
    let uncovered = if is_disjoint_intervals(&uncovered) {
        uncovered
    } else {
        coalesce_overlapping_intervals(uncovered)
    };

    let mut combined = sorted_base;
    combined.extend(uncovered);
    combined.sort_unstable();
    combined.dedup();
    combined
}

/// Priority-preserving connected BFS ordering over `passives` (`F6`).
///
/// Preserves the original allocation-step order whenever nodes are already
/// prefix-connected to `class_start` / `asc_start`, and defers out-of-order
/// cluster nodes (e.g. Spirit Walker leveling files) until their bridge node
/// is visited so every prefix `0..k` is graph-connected.
fn order_passives_bfs_connected(
    passives: &[ParsedGggPassive],
    tree: Option<&PassiveTreeGraph>,
    accepted_class_names: &[String],
    ascendancy: Option<&str>,
) -> Vec<usize> {
    let n = passives.len();
    let Some(g) = tree else {
        return (0..n).collect();
    };
    if n <= 1 {
        return (0..n).collect();
    }

    let class_start_idx = accepted_class_names
        .iter()
        .find_map(|c| g.class_start_id(c))
        .or_else(|| {
            ascendancy.and_then(|asc| {
                g.ascendancy_internal_ids
                    .iter()
                    .find(|e| e.ascendancy_name.eq_ignore_ascii_case(asc))
                    .and_then(|e| g.class_start_id(&e.base_class))
            })
        })
        .and_then(|id| g.index_by_skill_id(id));

    let asc_start_idx = ascendancy
        .and_then(|asc| g.ascendancy_start_id(asc))
        .and_then(|id| g.index_by_skill_id(id));

    let Some(cs_idx) = class_start_idx else {
        return (0..n).collect();
    };

    let resolved: Vec<Option<usize>> = passives
        .iter()
        .map(|p| {
            g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
                .map(|node| g.index_by_skill_id(node.skill_id).unwrap())
        })
        .collect();

    if resolved.iter().all(Option::is_none) {
        return (0..n).collect();
    }

    let mut seen_main: std::collections::HashSet<usize> =
        std::collections::HashSet::with_capacity(n + 1);
    seen_main.insert(cs_idx);
    let mut seen_asc: std::collections::HashSet<usize> = std::collections::HashSet::new();
    if let Some(a_idx) = asc_start_idx {
        seen_asc.insert(a_idx);
    }

    let mut used = vec![false; n];
    let mut ordered = Vec::with_capacity(n);

    loop {
        let mut picked = None;
        for i in 0..n {
            if used[i] {
                continue;
            }
            let Some(node_idx) = resolved[i] else {
                // Keep unresolved/synthetic fixture entries in original order.
                picked = Some(i);
                break;
            };
            let node = &g.nodes[node_idx];
            let connectable = match &node.ascendancy {
                None => {
                    node_idx == cs_idx
                        || g.adjacency[node_idx]
                            .iter()
                            .any(|&nb| g.nodes[nb].ascendancy.is_none() && seen_main.contains(&nb))
                }
                Some(asc_name) => {
                    asc_start_idx == Some(node_idx)
                        || g.adjacency[node_idx].iter().any(|&nb| {
                            g.nodes[nb].ascendancy.as_deref() == Some(asc_name.as_str())
                                && seen_asc.contains(&nb)
                        })
                }
            };
            if connectable {
                picked = Some(i);
                break;
            }
        }

        let Some(i) = picked else {
            break;
        };
        used[i] = true;
        ordered.push(i);
        if let Some(node_idx) = resolved[i] {
            if g.nodes[node_idx].ascendancy.is_none() {
                seen_main.insert(node_idx);
            } else {
                seen_asc.insert(node_idx);
            }
        }
    }

    // Append any truly disconnected nodes (e.g. partial user imports) in original order.
    for (i, &was_used) in used.iter().enumerate() {
        if !was_used {
            ordered.push(i);
        }
    }

    ordered
}

/// Exact locked `v0.2.6` / `v0.3.1` gapless PoE 2 `1.0` Act + Mapping table:
/// Act 1 (`1-15`), Act 2 (`16-32`), Act 3 (`33-45`), Act 4 (`46-53`),
/// Act 5 (`54-60`), Act 6 (`61-65`), Mapping (`66-100`).
const LOCKED_ACT_RANGES: &[(u8, u8, &str)] = &[
    (1, 15, "Act 1"),
    (16, 32, "Act 2"),
    (33, 45, "Act 3"),
    (46, 53, "Act 4"),
    (54, 60, "Act 5"),
    (61, 65, "Act 6"),
    (66, 100, "Mapping"),
];

/// Returns the single-Act (or `"Mapping"`) display label for a level range
/// aligned to the locked PoE 2 `1.0` Act table.
fn single_act_label_for_range(min_level: u8, max_level: u8) -> Option<&'static str> {
    if min_level >= 66 {
        return Some("Mapping");
    }
    if max_level <= 15 {
        return Some("Act 1");
    }
    if min_level >= 14 && max_level <= 32 {
        return Some("Act 2");
    }
    if min_level >= 30 && max_level <= 45 {
        return Some("Act 3");
    }
    if min_level >= 44 && max_level <= 53 {
        return Some("Act 4");
    }
    if min_level >= 52 && max_level <= 60 {
        return Some("Act 5");
    }
    if min_level >= 60 && max_level <= 65 {
        return Some("Act 6");
    }
    None
}

/// Splits a level range `(lo, hi)` along the locked PoE 2 `1.0` Act + Mapping
/// boundaries, keeping purely-Mapping ranges (`lo >= 66`) intact and absorbing
/// narrow leading campaign boundary slivers (`<= 3` levels, e.g. `15..15` in
/// `15..30`, `31..32` in `31..65`, or `52..53` in `52..74`) into the next Act.
fn split_range_into_locked_acts(lo: u8, hi: u8) -> Vec<(u8, u8)> {
    if lo >= 66 {
        return vec![(lo, hi)];
    }
    let mut pieces: Vec<(u8, u8)> = LOCKED_ACT_RANGES
        .iter()
        .filter_map(|&(a_lo, a_hi, _)| {
            let s = lo.max(a_lo);
            let e = hi.min(a_hi);
            (s <= e).then_some((s, e))
        })
        .collect();
    if pieces.is_empty() {
        return vec![(lo, hi)];
    }
    if pieces.len() >= 2 && pieces[0].1 < 65 && pieces[0].1.saturating_sub(pieces[0].0) < 3 {
        let leading_lo = pieces[0].0;
        pieces.remove(0);
        pieces[0].0 = leading_lo;
    }
    pieces
}

/// Orders `passives` (subset given by `candidate_indices`) using deterministic
/// branch-first DFS (`branch_first_order_new_nodes`) split into `(main, asc, unresolved)`.
/// Any nodes in `prev_anchor_nodes` are kept at the front in their existing order so
/// consecutive Act brackets never suffer prefix breaks.
fn order_ggg_passives_branch_first(
    passives: &[ParsedGggPassive],
    candidate_indices: &[usize],
    prev_main_indices: &[usize],
    prev_asc_indices: &[usize],
    tree: Option<&PassiveTreeGraph>,
    accepted_class_names: &[String],
    ascendancy: Option<&str>,
) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    let Some(g) = tree else {
        return (candidate_indices.to_vec(), Vec::new(), Vec::new());
    };

    let class_start_idx = accepted_class_names
        .iter()
        .find_map(|c| g.class_start_id(c))
        .or_else(|| {
            ascendancy.and_then(|asc| {
                g.ascendancy_internal_ids
                    .iter()
                    .find(|e| e.ascendancy_name.eq_ignore_ascii_case(asc))
                    .and_then(|e| g.class_start_id(&e.base_class))
            })
        })
        .and_then(|id| g.index_by_skill_id(id));

    let asc_start_idx = ascendancy
        .and_then(|asc| g.ascendancy_start_id(asc))
        .and_then(|id| g.index_by_skill_id(id));

    if class_start_idx.is_none() && asc_start_idx.is_none() {
        return (candidate_indices.to_vec(), Vec::new(), Vec::new());
    }

    let mut idx_to_orig_list: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    let mut current_set: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut unresolved: Vec<usize> = Vec::new();

    for &orig_idx in candidate_indices {
        let p = &passives[orig_idx];
        if let Some(node) = g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
            && let Some(node_idx) = g.index_by_skill_id(node.skill_id)
        {
            current_set.insert(node_idx);
            idx_to_orig_list.entry(node_idx).or_default().push(orig_idx);
        } else {
            unresolved.push(orig_idx);
        }
    }

    let mut prev_kept: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut main_order: Vec<usize> = Vec::new();
    let mut asc_order: Vec<usize> = Vec::new();
    let mut emitted_nodes: std::collections::HashSet<usize> = std::collections::HashSet::new();

    for &orig_idx in prev_main_indices {
        let p = &passives[orig_idx];
        if let Some(node) = g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
            && let Some(node_idx) = g.index_by_skill_id(node.skill_id)
            && current_set.contains(&node_idx)
            && emitted_nodes.insert(node_idx)
        {
            prev_kept.insert(node_idx);
            if let Some(list) = idx_to_orig_list.get(&node_idx) {
                main_order.extend_from_slice(list);
            }
        }
    }
    for &orig_idx in prev_asc_indices {
        let p = &passives[orig_idx];
        if let Some(node) = g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
            && let Some(node_idx) = g.index_by_skill_id(node.skill_id)
            && current_set.contains(&node_idx)
            && emitted_nodes.insert(node_idx)
        {
            prev_kept.insert(node_idx);
            if let Some(list) = idx_to_orig_list.get(&node_idx) {
                asc_order.extend_from_slice(list);
            }
        }
    }

    let new_set: std::collections::HashSet<usize> = current_set
        .iter()
        .copied()
        .filter(|idx| !prev_kept.contains(idx))
        .collect();

    let ordered_new = branch_first_order_new_nodes(
        g,
        &current_set,
        &prev_kept,
        &new_set,
        class_start_idx,
        asc_start_idx,
    );
    for node_idx in ordered_new {
        if let Some(list) = idx_to_orig_list.get(&node_idx) {
            if g.nodes[node_idx].ascendancy.is_none() {
                main_order.extend_from_slice(list);
            } else {
                asc_order.extend_from_slice(list);
            }
        }
    }

    (main_order, asc_order, unresolved)
}

/// Realistic PoE 2 `1.0` campaign main-tree passive point budget for `max_level`:
/// `(max_level - 1) + campaign_quest_points`, calibrated to the exact locked gapless
/// Act monster-level table:
/// - Act 1 (`1-15`): `14 + 4 = 18` (`6` at Lv 5)
/// - Act 2 (`16-32`): `31 + 8 = 39`
/// - Act 3 (`33-45`): `44 + 12 = 56`
/// - Act 4 (`46-53`): `52 + 16 = 68`
/// - Act 5 (`54-60`): `59 + 20 = 79`
/// - Act 6 (`61-65`): `64 + 24 = 88`
/// - Mapping (`66-100`): `99 + 24 = 123` max
pub fn realistic_campaign_main_passive_budget(max_level: u8) -> usize {
    let level_pts = max_level.saturating_sub(1) as usize;
    let quest_pts = match max_level {
        0..=5 => 2,
        6..=15 => 4,
        16..=32 => 8,
        33..=45 => 12,
        46..=53 => 16,
        54..=60 => 20,
        _ => 24,
    };
    level_pts + quest_pts
}

/// Realistic PoE 2 `1.0` campaign ascendancy point cap for `max_level` (kept separate
/// from the main-tree passive budget): `0` before Lv 22, `<= 2` in Act 2 (`22-32`),
/// `<= 4` in Act 3 (`33-45`), `<= 6` in Acts 4-6 (`46-65`), and full `8` in Mapping (`66+`).
pub fn realistic_campaign_ascendancy_budget(max_level: u8) -> usize {
    match max_level {
        0..=21 => 0,
        22..=32 => 2,
        33..=45 => 4,
        46..=65 => 6,
        _ => 8,
    }
}

fn compute_prefix_cutpoints(ranges: &[(u8, u8)], total_main: usize) -> Vec<usize> {
    let n = ranges.len();
    if total_main == 0 {
        return vec![0; n];
    }
    let mut cuts = Vec::with_capacity(n);
    for (idx, &(_, max_lvl)) in ranges.iter().enumerate() {
        let target = if max_lvl >= 66 || (idx + 1 == n && max_lvl < 65) {
            total_main
        } else {
            realistic_campaign_main_passive_budget(max_lvl).min(total_main)
        };
        let prev = cuts.last().copied().unwrap_or(0);
        cuts.push(target.max(prev));
    }
    cuts
}

fn compute_ascendancy_cutpoints(ranges: &[(u8, u8)], total_asc: usize) -> Vec<usize> {
    let n = ranges.len();
    let mut cuts = Vec::with_capacity(n);
    for (idx, &(_, max_lvl)) in ranges.iter().enumerate() {
        let cap = if max_lvl >= 66 || (idx + 1 == n && max_lvl < 65) {
            total_asc
        } else {
            realistic_campaign_ascendancy_budget(max_lvl).min(total_asc)
        };
        let prev = cuts.last().copied().unwrap_or(0);
        cuts.push(cap.max(prev));
    }
    cuts
}

#[allow(clippy::too_many_arguments)]
fn build_ggg_brackets_and_steps(
    slug: &str,
    skills: &[ParsedGggSkill],
    passives: &[ParsedGggPassive],
    inventory: &[ParsedGggInventorySlot],
    notes: &str,
    tree: Option<&PassiveTreeGraph>,
    accepted_class_names: &[String],
    ascendancy: Option<&str>,
) -> (Vec<LevelBracket>, Vec<PassiveTreeStep>) {
    // F5: Derive brackets from disjoint `skills` intervals first (ignoring wrapper
    // intervals spanning their union, e.g., Late.build [90,91]/[92,100] vs passives [90,100],
    // and Campaign Crossbow [1,1]/[2,7]/[8,12]/[13,100]).
    let mut primary_skill_intervals: Vec<(u8, u8)> = skills
        .iter()
        .filter_map(|s| s.interval.filter(|&iv| !is_universal_interval(iv)))
        .collect();
    primary_skill_intervals.sort_unstable();
    primary_skill_intervals.dedup();
    let primary_skill_intervals = strip_wrapper_intervals(&primary_skill_intervals);

    let mut all_specific_intervals: Vec<(u8, u8)> = Vec::new();
    for s in skills {
        if let Some(iv) = s.interval
            && !is_universal_interval(iv)
        {
            all_specific_intervals.push(iv);
        }
        for sup in &s.supports {
            if let Some(iv) = sup.interval
                && !is_universal_interval(iv)
            {
                all_specific_intervals.push(iv);
            }
        }
    }
    for p in passives {
        if let Some(iv) = p.interval
            && !is_universal_interval(iv)
        {
            all_specific_intervals.push(iv);
        }
    }
    for inv in inventory {
        if let Some(iv) = inv.interval
            && !is_universal_interval(iv)
        {
            all_specific_intervals.push(iv);
        }
    }
    all_specific_intervals.sort_unstable();
    all_specific_intervals.dedup();
    let stripped_all_intervals = strip_wrapper_intervals(&all_specific_intervals);

    let count_resolved_main_overlapping = |span: (u8, u8)| -> usize {
        let Some(g) = tree else {
            return 0;
        };
        let mut seen = std::collections::HashSet::new();
        for p in passives {
            if !interval_overlaps(p.interval, span) {
                continue;
            }
            if let Some(node) = g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
                && node.ascendancy.is_none()
            {
                seen.insert(node.skill_id);
            }
        }
        seen.len()
    };

    let count_resolved_asc_overlapping = |span: (u8, u8)| -> usize {
        let Some(g) = tree else {
            return 0;
        };
        let mut seen = std::collections::HashSet::new();
        for p in passives {
            if !interval_overlaps(p.interval, span) {
                continue;
            }
            if let Some(node) = g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
                && node.ascendancy.is_some()
            {
                seen.insert(node.skill_id);
            }
        }
        seen.len()
    };

    let raw_ranges: Vec<(u8, u8)> = if is_disjoint_intervals(&primary_skill_intervals) {
        append_uncovered_spans(&primary_skill_intervals, &all_specific_intervals)
    } else if is_disjoint_intervals(&stripped_all_intervals) {
        append_uncovered_spans(&stripped_all_intervals, &all_specific_intervals)
    } else if all_specific_intervals.is_empty() {
        let total_main = count_resolved_main_overlapping((1, 100));
        if total_main > 18 {
            vec![(1, 100)]
        } else {
            vec![(1, 65)]
        }
    } else {
        let populated: Vec<(u8, u8)> = LOCKED_ACT_RANGES
            .iter()
            .map(|&(lo, hi, _)| (lo, hi))
            .filter(|&tier| {
                skills.iter().any(|s| interval_overlaps(s.interval, tier))
                    || passives.iter().any(|p| interval_overlaps(p.interval, tier))
                    || inventory
                        .iter()
                        .any(|inv| interval_overlaps(inv.interval, tier))
            })
            .collect();
        if populated.is_empty() {
            vec![(1, 65)]
        } else {
            populated
        }
    };

    struct ExpandedBracketRange {
        piece: (u8, u8),
        source: (u8, u8),
        was_split: bool,
    }

    // v0.3.1 Per-Act Slicing (F1 + F2 + N1): expand EVERY campaign progression range that
    // spans multiple locked Acts (e.g. [31, 65], [30, 51], [52, 74], or universal [1, 100])
    // into every individual Act bracket in the span whenever overlapping resolved main passives
    // exceed 18 nodes (repeating the full available node set once passives run out rather
    // than merging Acts back together). Whenever a range ends at Lv 65 with passives exceeding
    // the Act 6 cap (88 main / 6 asc) — whether or not it was multi-Act split — append a
    // synthetic Mapping (66..=mapping_hi) bracket ONLY when NO later raw range covers Lv 66+.
    let mut expanded_ranges: Vec<ExpandedBracketRange> = Vec::new();
    for (raw_idx, &(lo, hi)) in raw_ranges.iter().enumerate() {
        let pieces = split_range_into_locked_acts(lo, hi);
        let overlap_main = count_resolved_main_overlapping((lo, hi));
        let overlap_asc = count_resolved_asc_overlapping((lo, hi));
        let mut kept_pieces = if pieces.len() > 1 && overlap_main > 18 {
            pieces
        } else {
            vec![(lo, hi)]
        };
        let later_covers_66 = raw_ranges[raw_idx + 1..]
            .iter()
            .any(|&(r_lo, r_hi)| r_lo <= 66 && r_hi >= 66);
        if !later_covers_66
            && kept_pieces.last().is_some_and(|&(_, e)| e == 65)
            && (overlap_main > realistic_campaign_main_passive_budget(65) || overlap_asc > 6)
        {
            let mapping_hi = raw_ranges[raw_idx + 1..]
                .iter()
                .map(|&(r_lo, _)| r_lo.saturating_sub(1))
                .min()
                .unwrap_or(100);
            if mapping_hi >= 66 {
                kept_pieces.push((66, mapping_hi));
            }
        }
        let was_split = kept_pieces.len() > 1;
        for piece in kept_pieces {
            expanded_ranges.push(ExpandedBracketRange {
                piece,
                source: (lo, hi),
                was_split,
            });
        }
    }

    let ranges: Vec<(u8, u8)> = expanded_ranges.iter().map(|e| e.piece).collect();

    // F6: When leveling skills split into multiple disjoint brackets (`ranges[0].0 < 66`)
    // and ALL passives span the entire union of `ranges` (e.g. universal `[1, 100]` or `[20, 100]`),
    // branch-first order passives for connected prefixes and slice progressively across brackets
    // using the locked per-Act mechanical budgets instead of dumping all nodes into Lv 1-5.
    let min_span = ranges.first().map(|r| r.0).unwrap_or(1);
    let max_span = ranges.last().map(|r| r.1).unwrap_or(100);
    let all_passives_span_all_brackets = ranges.len() > 1
        && min_span < 66
        && passives.len() >= ranges.len()
        && passives.iter().all(|p| match p.interval {
            None => true,
            Some((lo, hi)) => lo <= min_span && hi >= max_span.min(65),
        });

    let all_indices: Vec<usize> = (0..passives.len()).collect();
    let (connected_main_order, connected_asc_order, connected_unresolved): (
        Vec<usize>,
        Vec<usize>,
        Vec<usize>,
    ) = if all_passives_span_all_brackets {
        let (bf_main, bf_asc, bf_unres) = order_ggg_passives_branch_first(
            passives,
            &all_indices,
            &[],
            &[],
            tree,
            accepted_class_names,
            ascendancy,
        );
        if bf_main.is_empty() && bf_asc.is_empty() {
            let fallback =
                order_passives_bfs_connected(passives, tree, accepted_class_names, ascendancy);
            (fallback, Vec::new(), Vec::new())
        } else {
            (bf_main, bf_asc, bf_unres)
        }
    } else {
        (all_indices, Vec::new(), Vec::new())
    };
    let prefix_cuts: Option<(Vec<usize>, Vec<usize>)> = if all_passives_span_all_brackets {
        Some((
            compute_prefix_cutpoints(&ranges, connected_main_order.len()),
            compute_ascendancy_cutpoints(&ranges, connected_asc_order.len()),
        ))
    } else {
        None
    };

    // Precompute per-bracket passive slices for stage-scoped ranges that were split into
    // multiple individual Acts (when `!all_passives_span_all_brackets`).
    let mut split_stage_slices: Vec<Option<Vec<usize>>> = vec![None; ranges.len()];
    if prefix_cuts.is_none() {
        let mut prev_emitted_main: Vec<usize> = Vec::new();
        let mut prev_emitted_asc: Vec<usize> = Vec::new();
        let mut idx = 0usize;
        while idx < expanded_ranges.len() {
            let entry = &expanded_ranges[idx];
            if !entry.was_split {
                // Record resolved passives from non-split bracket as prefix anchors for later splits.
                let overlapping: Vec<usize> = (0..passives.len())
                    .filter(|&i| interval_overlaps(passives[i].interval, entry.piece))
                    .collect();
                let (m_ord, a_ord, _) = order_ggg_passives_branch_first(
                    passives,
                    &overlapping,
                    &prev_emitted_main,
                    &prev_emitted_asc,
                    tree,
                    accepted_class_names,
                    ascendancy,
                );
                prev_emitted_main = m_ord;
                prev_emitted_asc = a_ord;
                idx += 1;
                continue;
            }
            // Collect contiguous group split from the same `source`.
            let src_span = entry.source;
            let group_start = idx;
            while idx < expanded_ranges.len()
                && expanded_ranges[idx].source == src_span
                && expanded_ranges[idx].was_split
            {
                idx += 1;
            }
            let group_end = idx;
            let group_ranges: Vec<(u8, u8)> = expanded_ranges[group_start..group_end]
                .iter()
                .map(|e| e.piece)
                .collect();
            let overlapping: Vec<usize> = (0..passives.len())
                .filter(|&i| interval_overlaps(passives[i].interval, src_span))
                .collect();
            let (m_ord, a_ord, unres) = order_ggg_passives_branch_first(
                passives,
                &overlapping,
                &prev_emitted_main,
                &prev_emitted_asc,
                tree,
                accepted_class_names,
                ascendancy,
            );
            let m_cuts = compute_prefix_cutpoints(&group_ranges, m_ord.len());
            let a_cuts = compute_ascendancy_cutpoints(&group_ranges, a_ord.len());
            for (offset, b_idx) in (group_start..group_end).enumerate() {
                let mut slice = Vec::with_capacity(m_cuts[offset] + a_cuts[offset] + unres.len());
                slice.extend_from_slice(&m_ord[..m_cuts[offset]]);
                slice.extend_from_slice(&a_ord[..a_cuts[offset]]);
                if b_idx + 1 == group_end {
                    slice.extend_from_slice(&unres);
                }
                split_stage_slices[b_idx] = Some(slice);
            }
            prev_emitted_main = m_ord;
            prev_emitted_asc = a_ord;
        }
    }

    let multi = ranges.len() > 1;
    let total_brackets = ranges.len();
    let mut brackets = Vec::with_capacity(total_brackets);
    let mut tree_steps = Vec::with_capacity(total_brackets);
    let mut any_resolved_step_nodes = false;

    for (b_idx, (min_level, max_level)) in ranges.into_iter().enumerate() {
        let bracket_range = (min_level, max_level);
        let source_range = expanded_ranges[b_idx].source;
        let query_range = if expanded_ranges[b_idx].was_split {
            // Skills/gear on a split source span still overlap the sub-bracket; use sub-bracket
            // first and fall back to source_range if needed (e.g. appended Mapping tail for >88 pts).
            if min_level >= 66 && source_range.1 < 66 {
                source_range
            } else {
                bracket_range
            }
        } else {
            bracket_range
        };

        let mut skill_links = Vec::new();
        let mut spirit_gems = Vec::new();
        let mut spirit_gem_entries = Vec::new();
        for s in skills {
            if !interval_overlaps(s.interval, query_range) {
                continue;
            }
            let mut support_gems = Vec::new();
            for sup in &s.supports {
                if interval_overlaps(sup.interval, query_range) && !support_gems.contains(&sup.name)
                {
                    support_gems.push(sup.name.clone());
                }
            }
            if is_known_spirit_gem(&s.primary_gem, s.raw_id.as_deref()) {
                if !spirit_gems.contains(&s.primary_gem) {
                    spirit_gems.push(s.primary_gem.clone());
                }
                // F2: Preserve duplicate spirit setups (e.g. two Tame Beast setups)
                // and keep linked support_skills structured as support_gems (never flattened into note).
                spirit_gem_entries.push(SpiritGemEntry {
                    name: s.primary_gem.clone(),
                    spirit_cost: None,
                    support_gems,
                    note: s.note.clone(),
                });
            } else {
                skill_links.push(SkillLink {
                    primary_gem: s.primary_gem.clone(),
                    support_gems,
                    note: s.note.clone(),
                    change_tag: None,
                    weapon_set: None,
                });
            }
        }

        // Preserve EVERY ID in passive_priority (including synthetic fixture IDs like 10201, D3)
        // AND resolve real PoE 2 1.0 IDs into cumulative PassiveTreeStep snapshots + weapon_set_nodes.
        let mut numeric_ids = Vec::new();
        let mut plain_string_nodes = Vec::new();
        let mut passive_priority = Vec::new();
        let mut resolved_snapshot_nodes: Vec<u32> = Vec::new();
        let mut weapon_set_nodes: BTreeMap<u8, Vec<u32>> = BTreeMap::new();

        let (passive_slice_indices, prefiltered_passives): (Vec<usize>, bool) = match &prefix_cuts {
            Some((main_cuts, asc_cuts)) => {
                let main_slice = &connected_main_order[..main_cuts[b_idx]];
                let asc_slice = &connected_asc_order[..asc_cuts[b_idx]];
                let mut combined = Vec::with_capacity(
                    main_slice.len() + asc_slice.len() + connected_unresolved.len(),
                );
                combined.extend_from_slice(main_slice);
                combined.extend_from_slice(asc_slice);
                if b_idx + 1 == total_brackets {
                    combined.extend_from_slice(&connected_unresolved);
                }
                (combined, true)
            }
            None => match &split_stage_slices[b_idx] {
                Some(slice) => (slice.clone(), true),
                None => (connected_main_order.clone(), false),
            },
        };

        for &orig_idx in &passive_slice_indices {
            let p = &passives[orig_idx];
            if !prefiltered_passives && !interval_overlaps(p.interval, query_range) {
                continue;
            }
            if let Some(g) = tree
                && let Some(node) =
                    g.resolve_node(p.numeric_id, Some(&p.raw_id), p.label.as_deref())
            {
                if !resolved_snapshot_nodes.contains(&node.skill_id) {
                    resolved_snapshot_nodes.push(node.skill_id);
                }
                if let Some(ws) = p.weapon_set
                    && (ws == 1 || ws == 2)
                {
                    let ws_vec = weapon_set_nodes.entry(ws).or_default();
                    if !ws_vec.contains(&node.skill_id) {
                        ws_vec.push(node.skill_id);
                    }
                }
            }

            let ws_tag = match p.weapon_set {
                Some(1) => " [WS1]",
                Some(2) => " [WS2]",
                _ => "",
            };
            if p.label.is_some() || p.additional_text.is_some() {
                let base_name = p
                    .label
                    .clone()
                    .unwrap_or_else(|| clean_ggg_display_name(&p.raw_id));
                let full_label = match &p.additional_text {
                    Some(extra) if !extra.is_empty() && !base_name.is_empty() => {
                        format!("{base_name}{ws_tag}: {extra}")
                    }
                    Some(extra) if !extra.is_empty() => format!("{extra}{ws_tag}"),
                    _ => format!("{base_name}{ws_tag}"),
                };
                passive_priority.push(PassiveMilestone {
                    id: format!("ggg_b{b_idx}_p_{orig_idx}"),
                    label: full_label,
                    passive_ids: p.numeric_id.into_iter().collect(),
                    allocated: false,
                });
            } else if let Some(num) = p.numeric_id {
                if !numeric_ids.contains(&num) {
                    numeric_ids.push(num);
                }
            } else {
                let cleaned = clean_ggg_display_name(&p.raw_id);
                if !cleaned.is_empty() {
                    let labeled = format!("{cleaned}{ws_tag}");
                    if !plain_string_nodes.contains(&labeled) {
                        plain_string_nodes.push(labeled);
                    }
                }
            }
        }

        if !plain_string_nodes.is_empty() {
            if plain_string_nodes.len() <= 16 {
                for (s_idx, node_label) in plain_string_nodes.into_iter().enumerate() {
                    passive_priority.push(PassiveMilestone {
                        id: format!("ggg_b{b_idx}_sp_{s_idx}"),
                        label: node_label,
                        passive_ids: Vec::new(),
                        allocated: false,
                    });
                }
            } else {
                let preview = plain_string_nodes
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                passive_priority.push(PassiveMilestone {
                    id: format!("ggg_b{b_idx}_sp_all"),
                    label: format!(
                        "Imported Passive Nodes ({} nodes: {preview}, ...)",
                        plain_string_nodes.len()
                    ),
                    passive_ids: Vec::new(),
                    allocated: false,
                });
            }
        }

        if !numeric_ids.is_empty() {
            passive_priority.insert(
                0,
                PassiveMilestone {
                    id: if multi {
                        format!("ggg_b{b_idx}_passives_all")
                    } else {
                        "ggg_passives_all".to_string()
                    },
                    label: format!("Imported Passive Tree ({} nodes)", numeric_ids.len()),
                    passive_ids: numeric_ids,
                    allocated: false,
                },
            );
        }

        // Legacy weapon_bases + gear_stats AND structured 9-slot GearSlotPriority.
        let mut weapon_bases = Vec::new();
        let mut gear_stats = Vec::new();
        let mut gear_by_slot: BTreeMap<GearSlot, GearSlotPriority> = BTreeMap::new();
        let bracket_has_explicit_offhand1 = inventory.iter().any(|inv| {
            interval_overlaps(inv.interval, query_range) && {
                let low = inv.raw_slot.trim().to_ascii_lowercase();
                low == "offhand1" || low == "offhand" || low == "offhand 1"
            }
        });
        for inv in inventory {
            if !interval_overlaps(inv.interval, query_range) {
                continue;
            }
            if inv.is_weapon_or_offhand && !weapon_bases.contains(&inv.summary) {
                weapon_bases.push(inv.summary.clone());
            }
            let entry = format!("{}: {}", inv.slot_label, inv.summary);
            if !gear_stats.contains(&entry) {
                gear_stats.push(entry);
            }

            // When a bracket already has an authoritative Offhand1, skip secondary swap
            // Weapon2/Offhand2 so Offhand1 (e.g. Belmund's Bane) stays intact.
            let low_raw = inv.raw_slot.trim().to_ascii_lowercase();
            if bracket_has_explicit_offhand1 && (low_raw == "weapon2" || low_raw == "offhand2") {
                continue;
            }

            if let Some(slot) = map_slot_to_gear_slot(&inv.raw_slot) {
                let slot_entry = gear_by_slot
                    .entry(slot)
                    .or_insert_with(|| GearSlotPriority {
                        slot,
                        recommended_base: None,
                        base_implicit_advice: None,
                        ranked_stats: Vec::new(),
                        leveling_unique: None,
                    });
                if slot_entry.recommended_base.is_none() && inv.recommended_base.is_some() {
                    slot_entry.recommended_base = inv.recommended_base.clone();
                }
                if slot_entry.leveling_unique.is_none() && inv.leveling_unique.is_some() {
                    slot_entry.leveling_unique = inv.leveling_unique.clone();
                }
                for stat in &inv.ranked_stats {
                    if slot_entry.ranked_stats.len() < 6
                        && !slot_entry
                            .ranked_stats
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case(stat))
                    {
                        slot_entry.ranked_stats.push(stat.clone());
                    }
                }
            }
        }
        let gear_priorities: Vec<GearSlotPriority> = GearSlot::ALL
            .into_iter()
            .filter_map(|slot| gear_by_slot.remove(&slot))
            .collect();

        let act_label = single_act_label_for_range(min_level, max_level);
        let act_hint = match (multi, act_label) {
            (true, Some(lbl)) => format!("Imported GGG · {lbl}"),
            (true, None) => format!("Imported GGG Build (Lv {min_level}-{max_level})"),
            (false, Some("Mapping")) => "Imported GGG · Mapping".to_string(),
            (false, _) => "Imported GGG Build Planner".to_string(),
        };
        let step_label = match act_label {
            Some(lbl) => format!("Lv {min_level}-{max_level} ({lbl})"),
            None => format!("Lv {min_level}-{max_level}"),
        };

        if !resolved_snapshot_nodes.is_empty() {
            any_resolved_step_nodes = true;
        }
        tree_steps.push(PassiveTreeStep {
            id: format!("ggg_{slug}_step_{}", b_idx + 1),
            label: step_label,
            min_level: Some(min_level),
            max_level: Some(max_level),
            nodes: resolved_snapshot_nodes.clone(),
            weapon_set_nodes,
            socketed_jewels: BTreeMap::new(),
            note: None,
        });

        brackets.push(LevelBracket {
            id: format!("ggg_{slug}_b{}", b_idx + 1),
            min_level,
            max_level,
            act_hint,
            skill_links,
            spirit_gems,
            passive_priority,
            vendor_regex: String::new(),
            weapon_bases,
            gear_stats,
            notes: notes.to_string(),
            gear_priorities,
            spirit_gem_entries,
            passive_node_ids: resolved_snapshot_nodes,
            pob2_reference_gear: BTreeMap::new(),
            stage_sections: BTreeMap::new(),
            pob2_spec_ordinal: None,
            pob2_skill_set_id: None,
        });
    }

    if !any_resolved_step_nodes {
        tree_steps.clear();
    }
    (brackets, tree_steps)
}

fn extract_ggg_skills(val: Option<&Value>) -> Vec<ParsedGggSkill> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in arr {
        if let Some(obj) = entry.as_object() {
            let raw_id = obj
                .get("id")
                .or_else(|| obj.get("skill"))
                .or_else(|| obj.get("gem"))
                .map(json_scalar_to_string)
                .filter(|s| !s.is_empty());

            let primary = obj
                .get("skill")
                .or_else(|| obj.get("gem"))
                .or_else(|| obj.get("name"))
                .or_else(|| obj.get("id"))
                .map(json_scalar_to_string)
                .map(|s| clean_ggg_display_name(&s))
                .filter(|s| !s.is_empty());

            let interval = parse_level_interval(obj.get("level_interval"));

            let supports = obj
                .get("support_skills")
                .or_else(|| obj.get("supports"))
                .or_else(|| obj.get("support_gems"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            if let Some(sub) = item.as_object() {
                                let raw_name = sub
                                    .get("name")
                                    .or_else(|| sub.get("id"))
                                    .map(json_scalar_to_string)
                                    .unwrap_or_default();
                                let name = clean_ggg_display_name(&raw_name);
                                if name.is_empty() {
                                    None
                                } else {
                                    Some(ParsedGggSupport {
                                        name,
                                        interval: parse_level_interval(sub.get("level_interval")),
                                    })
                                }
                            } else {
                                let name = clean_ggg_display_name(&json_scalar_to_string(item));
                                if name.is_empty() {
                                    None
                                } else {
                                    Some(ParsedGggSupport {
                                        name,
                                        interval: None,
                                    })
                                }
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            let note = obj
                .get("additional_text")
                .or_else(|| obj.get("note"))
                .and_then(Value::as_str)
                .map(strip_ggg_markup)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

            if let Some(primary_gem) = primary {
                out.push(ParsedGggSkill {
                    primary_gem,
                    raw_id,
                    supports,
                    note,
                    interval,
                });
            }
        } else if let Some(s) = entry.as_str() {
            let cleaned = clean_ggg_display_name(s);
            if !cleaned.is_empty() {
                out.push(ParsedGggSkill {
                    primary_gem: cleaned,
                    raw_id: Some(s.to_string()),
                    supports: Vec::new(),
                    note: None,
                    interval: None,
                });
            }
        }
    }
    out
}

fn extract_ggg_passives(val: Option<&Value>) -> Vec<ParsedGggPassive> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    for item in arr {
        if let Some(id) = item.as_u64().and_then(|v| u32::try_from(v).ok()) {
            out.push(ParsedGggPassive {
                raw_id: id.to_string(),
                numeric_id: Some(id),
                label: None,
                additional_text: None,
                raw_additional_text: None,
                weapon_set: None,
                interval: None,
            });
        } else if let Some(s) = item.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                let numeric_id = trimmed.parse::<u32>().ok();
                out.push(ParsedGggPassive {
                    raw_id: trimmed.to_string(),
                    numeric_id,
                    label: None,
                    additional_text: None,
                    raw_additional_text: None,
                    weapon_set: None,
                    interval: None,
                });
            }
        } else if let Some(obj) = item.as_object() {
            let raw_id = obj.get("id").map(json_scalar_to_string).unwrap_or_default();
            let numeric_id = obj.get("id").and_then(|v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
            });
            let label = obj
                .get("name")
                .or_else(|| obj.get("label"))
                .and_then(Value::as_str)
                .map(strip_ggg_markup)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let raw_additional_text = obj
                .get("additional_text")
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty());
            let additional_text = raw_additional_text
                .as_deref()
                .map(strip_ggg_markup)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let weapon_set = obj
                .get("weapon_set")
                .and_then(Value::as_u64)
                .and_then(|v| u8::try_from(v).ok());
            let interval = parse_level_interval(obj.get("level_interval"));

            if !raw_id.is_empty() || label.is_some() || additional_text.is_some() {
                out.push(ParsedGggPassive {
                    raw_id,
                    numeric_id,
                    label,
                    additional_text,
                    raw_additional_text,
                    weapon_set,
                    interval,
                });
            }
        }
    }

    out
}

fn extract_ggg_inventory(val: Option<&Value>) -> Vec<ParsedGggInventorySlot> {
    let mut out = Vec::new();

    match val {
        Some(Value::Object(map)) => {
            for (slot, item) in map {
                let (recommended_base, leveling_unique, ranked_stats, summary) = match item {
                    Value::String(s) => {
                        let cleaned = clean_ggg_display_name(s);
                        (Some(cleaned.clone()), None, Vec::new(), cleaned)
                    }
                    Value::Object(o) => extract_inventory_object_fields(o),
                    _ => {
                        let s = json_scalar_to_string(item);
                        (None, None, Vec::new(), s)
                    }
                };
                if !summary.is_empty() {
                    let lower = slot.to_ascii_lowercase();
                    out.push(ParsedGggInventorySlot {
                        raw_slot: slot.clone(),
                        slot_label: clean_inventory_slot_label(slot),
                        is_weapon_or_offhand: lower.contains("weapon") || lower.contains("offhand"),
                        recommended_base,
                        leveling_unique,
                        ranked_stats,
                        summary,
                        interval: item
                            .as_object()
                            .and_then(|o| parse_level_interval(o.get("level_interval"))),
                    });
                }
            }
        }
        Some(Value::Array(arr)) => {
            for entry in arr {
                if let Some(obj) = entry.as_object() {
                    let raw_slot = obj
                        .get("inventory_id")
                        .or_else(|| obj.get("slot"))
                        .and_then(Value::as_str)
                        .unwrap_or("Slot");
                    let (recommended_base, leveling_unique, ranked_stats, summary) =
                        extract_inventory_object_fields(obj);
                    if !summary.is_empty() {
                        let lower = raw_slot.to_ascii_lowercase();
                        out.push(ParsedGggInventorySlot {
                            raw_slot: raw_slot.to_string(),
                            slot_label: clean_inventory_slot_label(raw_slot),
                            is_weapon_or_offhand: lower.contains("weapon")
                                || lower.contains("offhand"),
                            recommended_base,
                            leveling_unique,
                            ranked_stats,
                            summary,
                            interval: parse_level_interval(obj.get("level_interval")),
                        });
                    }
                }
            }
        }
        _ => {}
    }

    out
}

fn extract_inventory_object_fields(
    obj: &Map<String, Value>,
) -> (Option<String>, Option<String>, Vec<String>, String) {
    let unique_name = obj
        .get("unique_name")
        .and_then(Value::as_str)
        .map(strip_ggg_markup)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let base_name = obj
        .get("base_type")
        .or_else(|| obj.get("name"))
        .or_else(|| obj.get("id"))
        .and_then(Value::as_str)
        .map(clean_ggg_display_name)
        .filter(|s| !s.is_empty());

    let extra = obj
        .get("additional_text")
        .and_then(Value::as_str)
        .map(strip_ggg_markup)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let (extracted_base, ranked_stats) = extra
        .as_deref()
        .map(parse_inventory_additional_text)
        .unwrap_or_else(|| (None, Vec::new()));

    let base_name = base_name.or_else(|| {
        extracted_base.filter(|eb| {
            unique_name
                .as_deref()
                .is_none_or(|u| !u.eq_ignore_ascii_case(eb))
        })
    });

    let primary = unique_name.clone().or_else(|| base_name.clone());
    let summary = match (primary, extra) {
        (Some(p), Some(e)) => format!("{p} — {e}"),
        (Some(p), None) => p,
        (None, Some(e)) => e,
        (None, None) => String::new(),
    };

    (base_name, unique_name, ranked_stats, summary)
}

fn clean_inventory_slot_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Slot".to_string();
    }
    let normalized = trimmed.replace('_', " ");
    split_pascal_words(&normalized)
}

fn strip_ggg_markup(raw: &str) -> String {
    static MARKUP_RE: OnceLock<Regex> = OnceLock::new();
    let re = MARKUP_RE
        .get_or_init(|| Regex::new(r"<[^>\r\n]+>\{([^}]*)\}").expect("valid GGG markup regex"));
    let mut current = raw.to_string();
    for _ in 0..8 {
        let next = re.replace_all(&current, "$1").into_owned();
        if next == current {
            break;
        }
        current = next;
    }
    current
}

/// Exact 77-entry PoE 2 `1.0` internal-to-display gem rename & tier table
/// extracted from pinned PoB2 `1.0` `src/Data/Gems.lua` (`F1`).
const POE2_1_0_GEM_RENAMES: &[(&str, &str)] = &[
    ("SkillGemAscendancyBloodstalker", "Bloodstalker"),
    ("SkillGemAscendancyIntoTheShadows", "Into The Shadows"),
    ("SkillGemAscendancyMirageDeadeye", "Mirage Deadeye"),
    ("SkillGemMirageArcher", "Projected Mirage"),
    ("SkillGemPlayerDefaultCrossbow", "Crossbow Shot"),
    ("SkillGemSkeletalWarriorWeaponSkill", "Skeletal Warrior"),
    ("SkillGemSummonBeast", "Tame Beast (Companion)"),
    ("SupportGemAblation", "Sacrificial Offering"),
    ("SupportGemAdditionalRemnantTwo", "Abundant Remnants II"),
    ("SupportGemAncestralCallTwo", "Ancestral Call II"),
    ("SupportGemArcaneTempoTwo", "Rapid Casting II"),
    ("SupportGemBlind", "Surprise Attack"),
    ("SupportGemBlindTwo", "Blinding Potency"),
    ("SupportGemBludgeon", "Knockback"),
    ("SupportGemBrutality", "Brutality I"),
    ("SupportGemBrutalityTwo", "Brutality II"),
    ("SupportGemBurgeon", "Burgeon I"),
    ("SupportGemCannibalismTwo", "Cannibalism II"),
    ("SupportGemChainTwo", "Chain II"),
    ("SupportGemChaosInfusion", "Chaos Attunement"),
    ("SupportGemCloseCombat", "Close Combat I"),
    ("SupportGemCloseCombatTwo", "Close Combat II"),
    ("SupportGemColdInfusion", "Cold Attunement"),
    ("SupportGemComorbidity", "Escalating Poison"),
    ("SupportGemConcentratedEffect", "Concentrated Area"),
    ("SupportGemCrescendo", "Crescendo I"),
    ("SupportGemCrescendoThree", "Ancestral Crescendo"),
    ("SupportGemCrescendoTwo", "Crescendo II"),
    ("SupportGemDeadlyPoison", "Deadly Poison I"),
    ("SupportGemDeadlyPoisonTwo", "Deadly Poison II"),
    ("SupportGemDissipateTwo", "Harmonic Remnants II"),
    ("SupportGemDurability", "Durability I"),
    ("SupportGemEnormity", "Hulking Minions"),
    ("SupportGemExpedite", "Short Fuse I"),
    ("SupportGemFeedingFrenzy", "Feeding Frenzy I"),
    ("SupportGemFeedingFrenzyTwo", "Feeding Frenzy II"),
    ("SupportGemGlaciation", "Freeze"),
    ("SupportGemIceBite", "Ice Bite I"),
    ("SupportGemIceBiteTwo", "Ice Bite II"),
    ("SupportGemIngenuityTwo", "Cooldown Recovery II"),
    ("SupportGemInspiration", "Efficiency I"),
    ("SupportGemInspirationTwo", "Efficiency II"),
    ("SupportGemInterlude", "Remnant Potency"),
    ("SupportGemLightningInfusion", "Lightning Attunement"),
    ("SupportGemLongshotTwo", "Longshot II"),
    ("SupportGemMagnifiedEffect", "Magnified Area I"),
    ("SupportGemMagnifiedEffectTwo", "Magnified Area II"),
    ("SupportGemMarkOfSiphoningTwo", "Mark of Siphoning II"),
    ("SupportGemMartialTempo", "Rapid Attacks I"),
    ("SupportGemMartialTempoTwo", "Rapid Attacks II"),
    ("SupportGemMeatShield", "Meat Shield I"),
    ("SupportGemMeatShieldTwo", "Meat Shield II"),
    ("SupportGemMinionMeleeSplash", "Minion Splash I"),
    ("SupportGemMinionMeleeSplashTwo", "Minion Splash II"),
    ("SupportGemOverabundance", "Overabundance I"),
    ("SupportGemOverabundanceTwo", "Overabundance II"),
    ("SupportGemPersistence", "Prolonged Duration I"),
    ("SupportGemPersistenceTwo", "Prolonged Duration II"),
    ("SupportGemPrimalArmament", "Elemental Armament I"),
    ("SupportGemPrimalArmamentTwo", "Elemental Armament II"),
    ("SupportGemPuppetMaster", "Puppet Master I"),
    ("SupportGemRageThree", "Rage III"),
    ("SupportGemResilientShadesTwo", "Resilient Shades II"),
    ("SupportGemRetreat", "Retreat I"),
    ("SupportGemRetreatTwo", "Retreat II"),
    ("SupportGemRicochetTwo", "Ricochet II"),
    ("SupportGemScattershot", "Multishot I"),
    ("SupportGemSecondWind", "Second Wind I"),
    ("SupportGemSecondWindThree", "Second Wind III"),
    ("SupportGemSecondWindTwo", "Second Wind II"),
    ("SupportGemSingleOut", "Mark for Death I"),
    ("SupportGemSingleOutTwo", "Mark for Death II"),
    ("SupportGemSwiftAffliction", "Swift Affliction I"),
    ("SupportGemSwiftAfflictionTwo", "Swift Affliction II"),
    ("SupportGemVitality", "Vitality I"),
    ("SupportGemWindowOfOpportunity", "Window of Opportunity I"),
    (
        "SupportGemWindowOfOpportunityTwo",
        "Window of Opportunity II",
    ),
];

fn lookup_poe2_1_0_gem_rename(leaf: &str) -> Option<&'static str> {
    POE2_1_0_GEM_RENAMES
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(leaf))
        .map(|(_, display)| *display)
}

fn clean_ggg_display_name(raw: &str) -> String {
    let cleaned_markup = strip_ggg_markup(raw);
    let trimmed = cleaned_markup.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let is_metadata_path = trimmed.contains('/');
    let leaf = if is_metadata_path {
        trimmed
            .rsplit('/')
            .find(|seg| !seg.is_empty())
            .unwrap_or(trimmed)
    } else {
        trimmed
    };

    if let Some(renamed) = lookup_poe2_1_0_gem_rename(leaf) {
        return renamed.to_string();
    }

    // Preserve already human-formatted names containing spaces when not a Metadata path.
    if !is_metadata_path && leaf.contains(' ') && !leaf.contains('_') {
        return leaf.to_string();
    }

    let stripped = strip_ggg_gem_prefix(leaf);
    let with_spaces = stripped.replace('_', " ");
    split_pascal_words(&with_spaces)
}

fn strip_ggg_gem_prefix(s: &str) -> &str {
    for prefix in [
        "VaalSkillGem",
        "ActiveSkillGem",
        "SupportGem",
        "SkillGem",
        "SpiritGem",
        "MetaGem",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let rest = rest.trim_start_matches('_');
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    s
}

fn split_pascal_words(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    if chars.is_empty() {
        return String::new();
    }

    let mut raw_words = String::with_capacity(input.len() + 8);
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0 && ch != ' ' {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            let boundary = (prev.is_ascii_lowercase() && ch.is_ascii_uppercase())
                || (prev.is_ascii_alphabetic() && ch.is_ascii_digit())
                || (prev.is_ascii_digit() && ch.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && ch.is_ascii_uppercase()
                    && next.is_some_and(|n| n.is_ascii_lowercase()));
            if boundary && prev != ' ' {
                raw_words.push(' ');
            }
        }
        raw_words.push(ch);
    }

    raw_words
        .split_whitespace()
        .enumerate()
        .map(|(idx, word)| {
            if idx > 0
                && matches!(
                    word,
                    "Of" | "The" | "And" | "To" | "In" | "On" | "With" | "For"
                )
            {
                word.to_ascii_lowercase()
            } else if word.chars().all(|c| c.is_ascii_lowercase()) && !word.is_empty() {
                let mut w_chars = word.chars();
                match w_chars.next() {
                    Some(first) => {
                        let mut cap = String::with_capacity(word.len());
                        cap.push(first.to_ascii_uppercase());
                        cap.push_str(w_chars.as_str());
                        cap
                    }
                    None => String::new(),
                }
            } else {
                word.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn json_scalar_to_string(val: &Value) -> String {
    match val {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// Pure re-exporter for imported official GGG `.build` packs (`D6`, `P2-F5`).
///
/// Refuses hand-authored bundled or PoB2 packs (`RequiresImportedGggSource`) so
/// zero fake numeric GGG passive/gem IDs are ever fabricated. Injects
/// `"managed_by": "Nem-PoE2-Companion"` while preserving all unknown fields and
/// numeric IDs verbatim.
pub fn export_ggg_build(pack: &BuildPack) -> Result<GggBuildExport, ExportError> {
    let Some(raw_doc) = &pack.raw_ggg_doc else {
        return Err(ExportError::RequiresImportedGggSource);
    };

    let mut cloned = raw_doc.clone();
    let obj = match cloned.as_object_mut() {
        Some(map) => map,
        None => {
            cloned = Value::Object(Map::new());
            cloned.as_object_mut().expect("just inserted object")
        }
    };

    obj.insert("name".to_string(), Value::String(pack.name.clone()));
    obj.insert("author".to_string(), Value::String(pack.author.clone()));
    obj.insert(
        MANAGED_BY_KEY.to_string(),
        Value::String(MANAGED_BY_VALUE.to_string()),
    );

    let slug = sanitize_slug(&pack.name);
    let filename = format!("Nem-{slug}.build");
    validate_export_filename(&filename)?;

    let content = serde_json::to_string_pretty(&cloned)?;
    Ok(GggBuildExport { filename, content })
}

/// Writes a [`GggBuildExport`] into `<poe2_user_dir>/BuildPlanner/Nem-<slug>.build`
/// with strict ownership and `.bak` backup guards (`D6`, `P2-F4`).
///
/// - Enforces `^Nem-[A-Za-z0-9_-]+\.build$`.
/// - Refuses to overwrite any existing file lacking `"managed_by": "Nem-PoE2-Companion"`.
/// - Copies an existing managed target to `<name>.build.bak` before atomic rename.
pub fn write_ggg_build_export(
    poe2_user_dir: &Path,
    export: &GggBuildExport,
) -> Result<BuildExportReceipt, ExportError> {
    validate_export_filename(&export.filename)?;

    let parsed: Value = serde_json::from_str(&export.content)?;
    if !has_managed_by_marker(&parsed) {
        return Err(ExportError::MissingManagedMarker);
    }

    let planner_dir = poe2_user_dir.join("BuildPlanner");
    fs::create_dir_all(&planner_dir)?;

    let target_path = planner_dir.join(&export.filename);
    let mut backup_path = None;

    if target_path.exists() {
        let existing_bytes = fs::read(&target_path)?;
        let existing_doc: Value = serde_json::from_slice(&existing_bytes)
            .map_err(|_| ExportError::UnmanagedExistingFile(target_path.clone()))?;
        if !has_managed_by_marker(&existing_doc) {
            return Err(ExportError::UnmanagedExistingFile(target_path));
        }

        let bak = planner_dir.join(format!("{}.bak", export.filename));
        fs::copy(&target_path, &bak)?;
        backup_path = Some(bak);
    }

    let tmp_path = planner_dir.join(format!("{}.tmp.{}", export.filename, std::process::id()));
    let mut tmp_file = File::create(&tmp_path)?;
    tmp_file.write_all(export.content.as_bytes())?;
    tmp_file.sync_all()?;
    drop(tmp_file);

    fs::rename(&tmp_path, &target_path)?;

    Ok(BuildExportReceipt {
        target_path,
        backup_path,
    })
}

fn has_managed_by_marker(doc: &Value) -> bool {
    doc.get(MANAGED_BY_KEY)
        .and_then(Value::as_str)
        .is_some_and(|val| val == MANAGED_BY_VALUE)
}

fn validate_export_filename(filename: &str) -> Result<(), ExportError> {
    static FILENAME_RE: OnceLock<Regex> = OnceLock::new();
    let re = FILENAME_RE.get_or_init(|| {
        Regex::new(r"^Nem-[A-Za-z0-9_-]+\.build$").expect("valid export filename regex")
    });
    if !re.is_match(filename) {
        return Err(ExportError::InvalidExportFilename(filename.to_string()));
    }
    Ok(())
}

/// Strips all `<Import .../>` and `<Import>...</Import>` elements (account/character
/// hashes, import links) from PoB2 XML and rejects any `Event::DocType` (`V060 F13`).
pub fn sanitize_pob2_xml_strip_import(xml_text: &str) -> Result<String, ImportError> {
    if xml_text.len() > MAX_POB2_DECOMPRESSED_BYTES {
        return Err(ImportError::DecompressedPayloadTooLarge);
    }
    let mut reader = Reader::from_str(xml_text);
    let mut writer = Writer::new(Cursor::new(Vec::with_capacity(xml_text.len())));
    let mut buf = Vec::new();
    let mut skip_import_depth: usize = 0;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::DocType(_)) => return Err(ImportError::ForbiddenXmlEntity),
            Ok(Event::Start(ref e)) => {
                let is_import = e.name().as_ref().eq_ignore_ascii_case(b"Import");
                if skip_import_depth > 0 || is_import {
                    skip_import_depth += 1;
                } else {
                    writer
                        .write_event(Event::Start(e.to_owned()))
                        .map_err(|err| ImportError::InvalidPob2Xml(err.to_string()))?;
                }
            }
            Ok(Event::Empty(ref e)) => {
                let is_import = e.name().as_ref().eq_ignore_ascii_case(b"Import");
                if skip_import_depth == 0 && !is_import {
                    writer
                        .write_event(Event::Empty(e.to_owned()))
                        .map_err(|err| ImportError::InvalidPob2Xml(err.to_string()))?;
                }
            }
            Ok(Event::End(ref e)) => {
                if skip_import_depth > 0 {
                    skip_import_depth -= 1;
                } else {
                    writer
                        .write_event(Event::End(e.to_owned()))
                        .map_err(|err| ImportError::InvalidPob2Xml(err.to_string()))?;
                }
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                if skip_import_depth == 0 {
                    writer
                        .write_event(ev.into_owned())
                        .map_err(|err| ImportError::InvalidPob2Xml(err.to_string()))?;
                }
            }
            Err(err) => return Err(ImportError::InvalidPob2Xml(err.to_string())),
        }
        buf.clear();
    }

    let bytes = writer.into_inner().into_inner();
    String::from_utf8(bytes)
        .map_err(|err| ImportError::InvalidPob2Xml(format!("non-UTF-8 XML: {err}")))
}

/// Sanitizes `xml_text` (`<Import>` stripped, `Event::DocType` rejected, `<= 4 MiB`),
/// deterministically gzip-compresses (`mtime = 0`, `<= 512 KiB`), and base64-encodes it.
pub fn encode_sanitized_pob2_xml_b64_gz(xml_text: &str) -> Result<String, ImportError> {
    let sanitized = sanitize_pob2_xml_strip_import(xml_text)?;
    let mut encoder = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::best());
    encoder
        .write_all(sanitized.as_bytes())
        .map_err(|err| ImportError::ZlibError(err.to_string()))?;
    let compressed = encoder
        .finish()
        .map_err(|err| ImportError::ZlibError(err.to_string()))?;
    if compressed.len() > MAX_POB2_COMPRESSED_XML_BYTES {
        return Err(ImportError::CompressedPayloadTooLarge);
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(&compressed))
}

/// Decodes and validates a persisted `raw_pob2_xml_b64_gz` payload, strictly enforcing
/// `<= 512 KiB` compressed cap, streaming `<= 4 MiB` decompressed cap, `Event::DocType`
/// rejection, and `<Import>` stripping (`V060 F13`).
pub fn decode_sanitized_pob2_xml_b64_gz(b64_gz: &str) -> Result<String, ImportError> {
    let trimmed = b64_gz.trim();
    if trimmed.is_empty() {
        return Err(ImportError::InvalidBase64("empty PoB2 gzip payload".into()));
    }
    if trimmed.len() > ((MAX_POB2_COMPRESSED_XML_BYTES / 3) + 2) * 4 {
        return Err(ImportError::CompressedPayloadTooLarge);
    }
    let compressed = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|err| ImportError::InvalidBase64(err.to_string()))?;
    if compressed.len() > MAX_POB2_COMPRESSED_XML_BYTES {
        return Err(ImportError::CompressedPayloadTooLarge);
    }

    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut xml_bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = decoder
            .read(&mut chunk)
            .map_err(|err| ImportError::ZlibError(err.to_string()))?;
        if n == 0 {
            break;
        }
        if xml_bytes.len().saturating_add(n) > MAX_POB2_DECOMPRESSED_BYTES {
            return Err(ImportError::DecompressedPayloadTooLarge);
        }
        xml_bytes.extend_from_slice(&chunk[..n]);
    }

    let xml_text = String::from_utf8(xml_bytes)
        .map_err(|err| ImportError::InvalidPob2Xml(format!("non-UTF-8 XML: {err}")))?;
    sanitize_pob2_xml_strip_import(&xml_text)
}

fn import_pob2_share_code(raw_code: &str) -> Result<BuildPack, ImportError> {
    let cleaned: String = raw_code
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim_end_matches('=');
    if trimmed.is_empty() {
        return Err(ImportError::InvalidBase64("empty share code".into()));
    }

    let compressed = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|e| ImportError::InvalidBase64(e.to_string()))?;

    // Bounded zlib decompression: read at most MAX_POB2_DECOMPRESSED_BYTES + 1
    // actual decompressed bytes so decompression bombs are rejected cleanly.
    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut xml_bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = decoder
            .read(&mut chunk)
            .map_err(|e| ImportError::ZlibError(e.to_string()))?;
        if n == 0 {
            break;
        }
        if xml_bytes.len().saturating_add(n) > MAX_POB2_DECOMPRESSED_BYTES {
            return Err(ImportError::DecompressedPayloadTooLarge);
        }
        xml_bytes.extend_from_slice(&chunk[..n]);
    }

    let xml_text = String::from_utf8(xml_bytes)
        .map_err(|e| ImportError::InvalidPob2Xml(format!("non-UTF-8 XML: {e}")))?;

    let mut pack = parse_pob2_xml(&xml_text)?;
    pack.raw_pob2_xml_b64_gz = Some(encode_sanitized_pob2_xml_b64_gz(&xml_text)?);
    Ok(pack)
}

#[derive(Debug, Clone)]
struct ParsedPob2Spec {
    raw_ordinal: u32,
    title: String,
    nodes: Vec<u32>,
}

#[derive(Debug, Clone)]
struct ParsedPob2SkillSet {
    raw_ordinal: u32,
    id: String,
    title: Option<String>,
    skill_links: Vec<SkillLink>,
}

#[derive(Debug, Clone)]
struct ParsedPob2ItemSet {
    id: String,
    title: Option<String>,
    slots: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct ParsedPob2Item {
    rarity: ItemRarity,
    item_name: Option<String>,
    base_type: Option<String>,
    unique_name: Option<String>,
    requires_level: Option<u8>,
    item_level: Option<u8>,
    physical_dps: Option<u32>,
    total_dps: Option<u32>,
    defenses: ItemDefenseStats,
    implicit_mods: Vec<String>,
    mods: Vec<String>,
}

/// Deterministic same-Act / Mapping Act window table matching PoE 2 `1.0` (`01-Spec.md`).
const POB2_ACT_WINDOWS: [(u8, u8, u8, &str); 7] = [
    (1, 1, 15, "Act 1"),
    (2, 16, 32, "Act 2"),
    (3, 33, 45, "Act 3"),
    (4, 46, 53, "Act 4"),
    (5, 54, 60, "Act 5"),
    (6, 61, 65, "Act 6"),
    (7, 66, 100, "Mapping"),
];

fn act_window_for_level(level: u8) -> (u8, u8, u8, &'static str) {
    match level {
        0..=15 => POB2_ACT_WINDOWS[0],
        16..=32 => POB2_ACT_WINDOWS[1],
        33..=45 => POB2_ACT_WINDOWS[2],
        46..=53 => POB2_ACT_WINDOWS[3],
        54..=60 => POB2_ACT_WINDOWS[4],
        61..=65 => POB2_ACT_WINDOWS[5],
        _ => POB2_ACT_WINDOWS[6],
    }
}

fn act_window_by_id(act_id: u8) -> (u8, u8, u8, &'static str) {
    POB2_ACT_WINDOWS
        .get(act_id.saturating_sub(1) as usize)
        .copied()
        .unwrap_or(POB2_ACT_WINDOWS[6])
}

/// Extracts an explicit level range (`Lv 1-14`, `Level 15-32`, `Lv 15`, `[16, 32]`)
/// from a PoB2 `<SkillSet>`, `<Spec>`, or `<ItemSet>` title.
fn parse_explicit_level_range_from_title(title: &str) -> Option<(u8, Option<u8>)> {
    static LV_RANGE_RE: OnceLock<Regex> = OnceLock::new();
    let lv_re = LV_RANGE_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:lv\.?|lvl\.?|level)\s*(\d{1,3})(?:\s*[-–—]\s*(\d{1,3}))?")
            .expect("valid lv range regex")
    });
    if let Some(caps) = lv_re.captures(title)
        && let Some(lo) = caps.get(1).and_then(|m| m.as_str().parse::<u8>().ok())
    {
        let lo = lo.clamp(1, 100);
        let hi = caps
            .get(2)
            .and_then(|m| m.as_str().parse::<u8>().ok())
            .map(|v| v.clamp(lo, 100));
        return Some((lo, hi));
    }

    static BRACKET_RANGE_RE: OnceLock<Regex> = OnceLock::new();
    let br_re = BRACKET_RANGE_RE
        .get_or_init(|| Regex::new(r"\[\s*(\d{1,3})\s*[,-]\s*(\d{1,3})\s*\]").expect("bracket re"));
    if let Some(caps) = br_re.captures(title)
        && let (Some(lo), Some(hi)) = (
            caps.get(1).and_then(|m| m.as_str().parse::<u8>().ok()),
            caps.get(2).and_then(|m| m.as_str().parse::<u8>().ok()),
        )
    {
        let lo = lo.clamp(1, 100);
        let hi = hi.clamp(lo, 100);
        return Some((lo, Some(hi)));
    }

    None
}

struct ParsedTitleActSpan {
    act_id: u8,
    explicit: Option<(u8, Option<u8>)>,
}

/// Extracts an Act (`1..=6`) or Mapping (`7`) window ID from a title using:
/// `(1)` explicit level range -> `(2)` `Act N` / `Map(s)` / `Endgame` keyword.
fn parse_title_act_span(title: &str) -> Option<ParsedTitleActSpan> {
    if let Some((lo, hi)) = parse_explicit_level_range_from_title(title) {
        let (act_id, _, _, _) = act_window_for_level(lo);
        return Some(ParsedTitleActSpan {
            act_id,
            explicit: Some((lo, hi)),
        });
    }
    if let Some(act) = crate::bonuses::parse_act_from_hint(title) {
        return Some(ParsedTitleActSpan {
            act_id: act.clamp(1, 6),
            explicit: None,
        });
    }
    let lower = title.to_ascii_lowercase();
    if lower.contains("mapping")
        || lower.contains("endgame")
        || lower.contains("waystone")
        || lower.contains("maps")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == "map")
    {
        return Some(ParsedTitleActSpan {
            act_id: 7,
            explicit: None,
        });
    }
    None
}

/// Deterministic even partition of an Act window `[act_lo, act_hi]` across `count`
/// sets in document order (`01-Spec.md` `B3`):
/// `span = act_hi - act_lo + 1`, `buckets = count.min(span)`, `base = span / buckets`,
/// `rem = span % buckets`, bucket `i` gets length `base + (1 if i < rem else 0)`;
/// excess sets beyond `span` attach to the final bucket `[act_hi, act_hi]`.
pub fn partition_act_window_evenly(act_lo: u8, act_hi: u8, count: usize) -> Vec<(u8, u8)> {
    if count == 0 {
        return Vec::new();
    }
    let lo = act_lo.min(act_hi);
    let hi = act_hi.max(act_lo);
    let span = (hi - lo) as usize + 1;
    let buckets = count.min(span);
    let base = span / buckets;
    let rem = span % buckets;

    let mut out = Vec::with_capacity(count);
    let mut cur = lo;
    for i in 0..buckets {
        let len = base + usize::from(i < rem);
        let end = cur.saturating_add(len.saturating_sub(1) as u8).min(hi);
        out.push((cur, end));
        cur = end.saturating_add(1);
    }
    while out.len() < count {
        out.push((hi, hi));
    }
    out
}

/// Deterministic monotonic index ratio (`round(stage_idx * (set_count - 1) / (stage_count - 1).max(1))`)
/// with document-order tie-break on exact half-way fractions (`6. Auditor` guardrail `I1`).
fn monotonic_ratio_index(stage_idx: usize, stage_count: usize, set_count: usize) -> usize {
    if set_count <= 1 || stage_count <= 1 {
        return 0;
    }
    let denom = (stage_count - 1).max(1);
    let num = stage_idx * (set_count - 1);
    let q = num / denom;
    let r = num % denom;
    // Exact half-way (`r * 2 == denom`) breaks toward earlier document order (`q`),
    // while strictly `> 0.5` (`r * 2 > denom`) rounds up to `q + 1`.
    let idx = if r * 2 > denom { q + 1 } else { q };
    idx.min(set_count - 1)
}

fn title_level_span(title: &str) -> Option<(u8, u8)> {
    let parsed = parse_title_act_span(title)?;
    let (_, act_lo, act_hi, _) = act_window_by_id(parsed.act_id);
    if let Some((lo, hi_opt)) = parsed.explicit {
        Some((lo, hi_opt.unwrap_or(act_hi).max(lo)))
    } else {
        Some((act_lo, act_hi))
    }
}

fn span_overlap(a: (u8, u8), b: (u8, u8)) -> u16 {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    if lo <= hi { (hi - lo) as u16 + 1 } else { 0 }
}

/// Matches a `<Spec>` to `stage_idx` (`0..stage_count`) via:
/// `(1)` exact case-insensitive title -> `(2)` Act/level overlap (document-order tie-break) ->
/// `(3)` monotonic index ratio (`I1`) when `specs.len() >= 2` -> `(4)` `None` (caller runs
/// single-spec cumulative passive slicing interpolated by stage `max_level`).
fn match_pob2_spec_for_stage(
    specs: &[ParsedPob2Spec],
    stage_title: Option<&str>,
    stage_span: (u8, u8),
    stage_idx: usize,
    stage_count: usize,
) -> Option<usize> {
    if specs.len() <= 1 {
        return None;
    }
    if let Some(st) = stage_title
        && let Some(pos) = specs
            .iter()
            .position(|s| s.title.trim().eq_ignore_ascii_case(st.trim()))
    {
        return Some(pos);
    }
    let mut best_overlap: Option<(usize, u16)> = None;
    for (idx, spec) in specs.iter().enumerate() {
        if let Some(sp) = title_level_span(&spec.title) {
            let ov = span_overlap(stage_span, sp);
            if ov > 0 && best_overlap.is_none_or(|(_, best)| ov > best) {
                best_overlap = Some((idx, ov));
            }
        }
    }
    if let Some((idx, _)) = best_overlap {
        return Some(idx);
    }
    Some(monotonic_ratio_index(stage_idx, stage_count, specs.len()))
}

fn item_set_has_valid_items(
    set: &ParsedPob2ItemSet,
    items_by_id: &BTreeMap<String, ParsedPob2Item>,
) -> bool {
    set.slots.iter().any(|(_, item_id)| {
        item_id != "0" && !item_id.is_empty() && items_by_id.contains_key(item_id)
    })
}

/// Matches a non-empty `<ItemSet>` to `stage_idx` (`0..stage_count`) via (`B2` + `I1`):
/// `(1)` exact case-insensitive title -> `(2)` Act/level overlap (document-order tie-break) ->
/// `(3)` monotonic index ratio (`round(stage_idx * (non_empty.len() - 1) / (stages - 1).max(1))`,
/// document-order tie-break) when `non_empty.len() >= 2` -> `(4)` `activeItemSet` if valid &
/// non-empty, else first non-empty `<ItemSet>`.
fn match_pob2_item_set_for_stage<'a>(
    item_sets: &'a [ParsedPob2ItemSet],
    items_by_id: &BTreeMap<String, ParsedPob2Item>,
    active_item_set_id: Option<&str>,
    stage_title: Option<&str>,
    stage_span: (u8, u8),
    stage_idx: usize,
    stage_count: usize,
) -> Option<&'a ParsedPob2ItemSet> {
    let non_empty: Vec<&ParsedPob2ItemSet> = item_sets
        .iter()
        .filter(|s| item_set_has_valid_items(s, items_by_id))
        .collect();
    if non_empty.is_empty() {
        return None;
    }

    if stage_count > 1 && non_empty.len() >= 2 {
        if let Some(st) = stage_title
            && let Some(found) = non_empty.iter().find(|s| {
                s.title
                    .as_deref()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case(st.trim()))
            })
        {
            return Some(*found);
        }

        let mut best_overlap: Option<(usize, u16)> = None;
        for (idx, set) in non_empty.iter().enumerate() {
            if let Some(t) = set.title.as_deref()
                && let Some(sp) = title_level_span(t)
            {
                let ov = span_overlap(stage_span, sp);
                if ov > 0 && best_overlap.is_none_or(|(_, best)| ov > best) {
                    best_overlap = Some((idx, ov));
                }
            }
        }
        if let Some((idx, _)) = best_overlap {
            return Some(non_empty[idx]);
        }

        let ratio_idx = monotonic_ratio_index(stage_idx, stage_count, non_empty.len());
        return Some(non_empty[ratio_idx]);
    }

    // Single-stage or single non-empty ItemSet fallback (`I1`):
    // prefer valid non-empty `activeItemSet`, else first non-empty `<ItemSet>`.
    if let Some(aid) = active_item_set_id
        && let Some(found) = non_empty.iter().find(|s| s.id == aid)
    {
        return Some(*found);
    }
    non_empty.first().copied()
}

/// Maps a PoB2 `<Slot name="...">` string to one of the 17 logical [`EquippedSlot`]s.
fn map_pob2_slot_to_equipped_slot(slot_name: &str) -> Option<EquippedSlot> {
    match slot_name.trim().to_ascii_lowercase().as_str() {
        "weapon 1" | "weapon1" => Some(EquippedSlot::Weapon),
        "weapon 2" | "weapon2" => Some(EquippedSlot::Offhand),
        "weapon 1 swap" | "weapon1 swap" => Some(EquippedSlot::Weapon2),
        "weapon 2 swap" | "weapon2 swap" => Some(EquippedSlot::Offhand2),
        "helmet" | "helm" => Some(EquippedSlot::Helmet),
        "body armour" | "body armor" => Some(EquippedSlot::BodyArmour),
        "gloves" => Some(EquippedSlot::Gloves),
        "boots" => Some(EquippedSlot::Boots),
        "amulet" => Some(EquippedSlot::Amulet),
        "ring 1" | "ring1" => Some(EquippedSlot::Ring1),
        "ring 2" | "ring2" => Some(EquippedSlot::Ring2),
        "belt" => Some(EquippedSlot::Belt),
        "flask 1" | "flask1" => Some(EquippedSlot::LifeFlask),
        "flask 2" | "flask2" => Some(EquippedSlot::ManaFlask),
        "charm 1" | "charm1" => Some(EquippedSlot::Charm1),
        "charm 2" | "charm2" => Some(EquippedSlot::Charm2),
        "charm 3" | "charm3" => Some(EquippedSlot::Charm3),
        _ => None,
    }
}

/// Deterministically derives a PoE 2 `1.0` `Item Class` string from a PoB2 `<Slot>`
/// name and optional base type (`01-Spec.md` `B1`/`N6` + `6. Auditor` guardrail `I3`).
pub fn derive_pob2_item_class(slot_name: &str, base_type: Option<&str>) -> String {
    let slot_low = slot_name.trim().to_ascii_lowercase();
    let base_low = base_type.unwrap_or("").trim().to_ascii_lowercase();

    match slot_low.as_str() {
        "helmet" | "helm" => return "Helmets".to_string(),
        "body armour" | "body armor" => return "Body Armours".to_string(),
        "gloves" => return "Gloves".to_string(),
        "boots" => return "Boots".to_string(),
        "amulet" => return "Amulets".to_string(),
        "ring 1" | "ring1" | "ring 2" | "ring2" | "left ring" | "right ring" | "ring" => {
            return "Rings".to_string();
        }
        "belt" => return "Belts".to_string(),
        "flask 1" | "flask1" | "life flask" => {
            return if base_low.contains("mana") {
                "Mana Flasks".to_string()
            } else {
                "Life Flasks".to_string()
            };
        }
        "flask 2" | "flask2" | "mana flask" => {
            return if base_low.contains("life") {
                "Life Flasks".to_string()
            } else {
                "Mana Flasks".to_string()
            };
        }
        "charm 1" | "charm1" | "charm 2" | "charm2" | "charm 3" | "charm3" | "charm" => {
            return "Charms".to_string();
        }
        _ => {}
    }

    // Offhand-specific classes checked first so Buckler/Quiver/Focus/Shield resolve cleanly.
    if base_low.contains("buckler") {
        return "Bucklers".to_string();
    }
    if base_low.contains("quiver") {
        return "Quivers".to_string();
    }
    if base_low.contains("focus") || base_low.contains("foci") {
        return "Foci".to_string();
    }
    if base_low.contains("shield") || base_low.contains("targe") {
        return "Shields".to_string();
    }

    // Weapon base-type keyword table (covering all PoE 2 1.0 weapon classes including I3).
    if base_low.contains("crossbow") {
        return "Crossbows".to_string();
    }
    if base_low.contains("quarterstaff") || base_low.contains("warstaff") {
        return "Quarterstaves".to_string();
    }
    if base_low.contains("bow") {
        return "Bows".to_string();
    }
    if base_low.contains("wand") {
        return "Wands".to_string();
    }
    if base_low.contains("sceptre") {
        return "Sceptres".to_string();
    }
    if base_low.contains("staff") {
        return "Staves".to_string();
    }
    if base_low.contains("spear") {
        return "Spears".to_string();
    }
    if base_low.contains("flail") {
        return "Flails".to_string();
    }
    if base_low.contains("talisman") {
        return "Talismans".to_string();
    }
    if base_low.contains("claw") {
        return "Claws".to_string();
    }
    if base_low.contains("dagger")
        || base_low.contains("kris")
        || base_low.contains("shank")
        || base_low.contains("skean")
        || base_low.contains("stiletto")
        || base_low.contains("piercer")
        || base_low.contains("breaker")
        || base_low.contains("knife")
        || base_low.contains("shiv")
    {
        return "Daggers".to_string();
    }
    if base_low.contains("greatsword")
        || base_low.contains("two-handed sword")
        || base_low.contains("two hand sword")
    {
        return "Two Hand Swords".to_string();
    }
    if base_low.contains("sword") {
        return "One Hand Swords".to_string();
    }
    if base_low.contains("greataxe")
        || base_low.contains("two-handed axe")
        || base_low.contains("two hand axe")
    {
        return "Two Hand Axes".to_string();
    }
    if base_low.contains("axe") {
        return "One Hand Axes".to_string();
    }
    if base_low.contains("greathammer")
        || base_low.contains("greatclub")
        || base_low.contains("maul")
        || base_low.contains("two-handed mace")
        || base_low.contains("two hand mace")
    {
        return "Two Hand Maces".to_string();
    }
    if base_low.contains("mace") || base_low.contains("hammer") || base_low.contains("club") {
        return "One Hand Maces".to_string();
    }

    // Accessories / flasks / charms fallback by whole-word base name (after weapons so e.g.
    // "Dualstring Bow" never matches "ring").
    if base_low.contains("life flask") {
        return "Life Flasks".to_string();
    }
    if base_low.contains("mana flask") {
        return "Mana Flasks".to_string();
    }
    let has_word = |needle: &str| {
        base_low
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|w| w == needle)
    };
    if has_word("charm") || has_word("charms") {
        return "Charms".to_string();
    }
    if has_word("ring") || has_word("rings") {
        return "Rings".to_string();
    }
    if has_word("amulet") || has_word("amulets") {
        return "Amulets".to_string();
    }
    if has_word("belt") || has_word("belts") || has_word("sash") {
        return "Belts".to_string();
    }

    if slot_low.contains("weapon 2")
        || slot_low.contains("weapon2")
        || slot_low.contains("off hand")
        || slot_low.contains("offhand")
    {
        "Shields".to_string()
    } else {
        "One Hand Maces".to_string()
    }
}

struct ExtractedPob2Gear {
    gear_priorities: Vec<GearSlotPriority>,
    weapon_bases: Vec<String>,
    gear_stats: Vec<String>,
    reference_gear: BTreeMap<EquippedSlot, EquippedItem>,
}

fn extract_pob2_gear_for_slots(
    chosen_slots: &[(String, String)],
    items_by_id: &BTreeMap<String, ParsedPob2Item>,
) -> ExtractedPob2Gear {
    let mut gear_by_slot: BTreeMap<GearSlot, GearSlotPriority> = BTreeMap::new();
    let mut weapon_bases = Vec::new();
    let mut gear_stats = Vec::new();
    let mut reference_gear: BTreeMap<EquippedSlot, EquippedItem> = BTreeMap::new();

    for (slot_name, item_id) in chosen_slots {
        if item_id == "0" || item_id.is_empty() {
            continue;
        }
        let Some(item) = items_by_id.get(item_id) else {
            continue;
        };

        // 1. Populate full 17-slot reference gear (`LevelBracket::pob2_reference_gear`).
        if let Some(eq_slot) = map_pob2_slot_to_equipped_slot(slot_name) {
            let item_class = derive_pob2_item_class(slot_name, item.base_type.as_deref());
            let base_type = item
                .base_type
                .clone()
                .or_else(|| item.item_name.clone())
                .unwrap_or_else(|| item_class.clone());
            let item_name = item
                .unique_name
                .clone()
                .or_else(|| item.item_name.clone())
                .unwrap_or_else(|| base_type.clone());
            reference_gear.insert(
                eq_slot,
                EquippedItem {
                    slot: eq_slot,
                    item_class,
                    rarity: item.rarity,
                    item_name,
                    base_type,
                    requires_level: item.requires_level,
                    item_level: item.item_level,
                    physical_dps: item.physical_dps,
                    total_dps: item.total_dps,
                    defenses: item.defenses.clone(),
                    implicit_mods: item.implicit_mods.clone(),
                    mods: item.mods.clone(),
                    socketed_items: Vec::new(),
                    is_unidentified: false,
                    pasted_at_ms: 0,
                    raw_clipboard_text: None,
                },
            );
        }

        // 2. Populate 9-slot GearSlotPriority (skipping swap slots as in v0.2/v0.3,
        //    with cap raised from 4 -> 6 per Ticket 02).
        let Some(gear_slot) = map_slot_to_gear_slot(slot_name) else {
            continue;
        };
        if matches!(gear_slot, GearSlot::Weapon | GearSlot::Offhand)
            && let Some(label) = item.unique_name.as_ref().or(item.base_type.as_ref())
            && !weapon_bases.contains(label)
        {
            weapon_bases.push(label.clone());
        }
        if let Some(label) = item.unique_name.as_ref().or(item.base_type.as_ref()) {
            let line = format!("{}: {label}", gear_slot.display_name());
            if !gear_stats.contains(&line) {
                gear_stats.push(line);
            }
        }

        let entry = gear_by_slot
            .entry(gear_slot)
            .or_insert_with(|| GearSlotPriority {
                slot: gear_slot,
                recommended_base: None,
                base_implicit_advice: None,
                ranked_stats: Vec::new(),
                leveling_unique: None,
            });
        if entry.recommended_base.is_none() {
            entry.recommended_base = item.base_type.clone();
        }
        if entry.base_implicit_advice.is_none() && !item.implicit_mods.is_empty() {
            entry.base_implicit_advice = Some(item.implicit_mods.join(" · "));
        }
        if entry.leveling_unique.is_none() {
            entry.leveling_unique = item.unique_name.clone();
        }
        for stat in item.implicit_mods.iter().chain(item.mods.iter()) {
            if entry.ranked_stats.len() < 6
                && !entry
                    .ranked_stats
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(stat))
            {
                entry.ranked_stats.push(stat.clone());
            }
        }
    }

    let gear_priorities: Vec<GearSlotPriority> = GearSlot::ALL
        .into_iter()
        .filter_map(|slot| gear_by_slot.remove(&slot))
        .collect();

    ExtractedPob2Gear {
        gear_priorities,
        weapon_bases,
        gear_stats,
        reference_gear,
    }
}

fn order_nodes_for_single_spec_slicing(
    active_nodes: &[u32],
    accepted_class_names: &[String],
    ascendancy: Option<&str>,
) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    let mut ordered_main: Vec<u32> = Vec::new();
    let mut ordered_asc: Vec<u32> = Vec::new();
    let mut unresolved: Vec<u32> = Vec::new();

    if let Ok(graph) = load_embedded_tree() {
        let class_start_idx = accepted_class_names
            .iter()
            .find_map(|c| graph.class_start_id(c))
            .or_else(|| {
                ascendancy.and_then(|asc| {
                    graph
                        .ascendancy_internal_ids
                        .iter()
                        .find(|e| e.ascendancy_name.eq_ignore_ascii_case(asc))
                        .and_then(|e| graph.class_start_id(&e.base_class))
                })
            })
            .and_then(|id| graph.index_by_skill_id(id));

        let asc_start_idx = ascendancy
            .and_then(|asc| graph.ascendancy_start_id(asc))
            .and_then(|id| graph.index_by_skill_id(id));

        let mut resolved_set: std::collections::HashSet<usize> =
            std::collections::HashSet::with_capacity(active_nodes.len());
        let mut seen_unresolved: std::collections::HashSet<u32> = std::collections::HashSet::new();

        for &skill_id in active_nodes {
            if let Some(idx) = graph.index_by_skill_id(skill_id) {
                resolved_set.insert(idx);
            } else if seen_unresolved.insert(skill_id) {
                unresolved.push(skill_id);
            }
        }

        if !resolved_set.is_empty() {
            let empty_prev = std::collections::HashSet::new();
            let ordered_indices = branch_first_order_new_nodes(
                graph,
                &resolved_set,
                &empty_prev,
                &resolved_set,
                class_start_idx,
                asc_start_idx,
            );
            for idx in ordered_indices {
                let node = &graph.nodes[idx];
                if node.ascendancy.is_none() {
                    ordered_main.push(node.skill_id);
                } else {
                    ordered_asc.push(node.skill_id);
                }
            }
        }
    }

    if ordered_main.is_empty() && ordered_asc.is_empty() {
        if !unresolved.is_empty() {
            ordered_main = std::mem::take(&mut unresolved);
        } else {
            ordered_main = active_nodes.to_vec();
        }
    }

    (ordered_main, ordered_asc, unresolved)
}

fn slice_ordered_nodes_for_level(
    ordered_main: &[u32],
    ordered_asc: &[u32],
    unresolved: &[u32],
    max_level: u8,
) -> Vec<u32> {
    let is_mapping = max_level >= 66;
    let main_take = if is_mapping {
        ordered_main.len()
    } else {
        realistic_campaign_main_passive_budget(max_level).min(ordered_main.len())
    };
    let asc_take = if is_mapping {
        ordered_asc.len()
    } else {
        realistic_campaign_ascendancy_budget(max_level).min(ordered_asc.len())
    };
    let include_unresolved =
        is_mapping || (main_take >= ordered_main.len() && asc_take >= ordered_asc.len());
    let mut out = Vec::with_capacity(
        main_take
            + asc_take
            + if include_unresolved {
                unresolved.len()
            } else {
                0
            },
    );
    out.extend_from_slice(&ordered_main[..main_take]);
    out.extend_from_slice(&ordered_asc[..asc_take]);
    if include_unresolved {
        out.extend_from_slice(unresolved);
    }
    out
}

fn parse_pob2_xml(xml_text: &str) -> Result<BuildPack, ImportError> {
    let mut reader = Reader::from_str(xml_text);
    reader.config_mut().trim_text(true);

    let mut saw_root = false;
    let mut class_name = String::new();
    let mut ascend_name = String::new();
    let mut build_level: u8 = 1;

    // Tree specs
    let mut active_spec_1based: usize = 1;
    let mut raw_spec_ordinal: u32 = 0;
    let mut in_tree = false;
    let mut parsed_specs: Vec<ParsedPob2Spec> = Vec::new();

    // Skills & SkillSets (kept strictly separate per Ticket 02, skipping enabled="false" <Skill>)
    let mut active_skill_set_attr: Option<String> = None;
    let mut skill_sets: Vec<ParsedPob2SkillSet> = Vec::new();
    let mut current_skill_set_idx: Option<usize> = None;
    let mut direct_skill_links: Vec<SkillLink> = Vec::new();
    let mut current_skill_gems: Vec<(String, bool)> = Vec::new();
    let mut in_skill = false;
    let mut current_skill_enabled = true;
    let mut current_skill_label: Option<String> = None;

    // Items & ItemSets (strictly zero DPS/EHP math)
    let mut active_item_set_id: Option<String> = None;
    let mut items_by_id: BTreeMap<String, ParsedPob2Item> = BTreeMap::new();
    let mut in_item_id: Option<String> = None;
    let mut current_item_text = String::new();
    let mut current_item_set_id: Option<String> = None;
    let mut item_sets: Vec<ParsedPob2ItemSet> = Vec::new();
    let mut direct_slots: Vec<(String, String)> = Vec::new();

    // Notes
    let mut in_notes = false;
    let mut notes = String::new();

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::DocType(_)) => return Err(ImportError::ForbiddenXmlEntity),
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match tag.as_str() {
                    "PathOfBuilding2" | "PathOfBuilding" => saw_root = true,
                    "Build" => {
                        extract_build_attrs(e, &mut class_name, &mut ascend_name, &mut build_level)
                    }
                    "Tree" => {
                        in_tree = true;
                        if let Some(active) =
                            extract_attr(e, "activeSpec").and_then(|v| v.parse::<usize>().ok())
                            && active >= 1
                        {
                            active_spec_1based = active;
                        }
                    }
                    "Spec" => {
                        if in_tree {
                            raw_spec_ordinal = raw_spec_ordinal.saturating_add(1);
                            if let Some(spec) =
                                extract_pob2_spec(e, parsed_specs.len() + 1, raw_spec_ordinal)
                            {
                                parsed_specs.push(spec);
                            }
                        }
                    }
                    "Skills" => {
                        active_skill_set_attr = extract_attr(e, "activeSkillSet")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                    }
                    "SkillSet" => {
                        let raw_ordinal = (skill_sets.len() + 1) as u32;
                        let id = extract_attr(e, "id")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| raw_ordinal.to_string());
                        let title = extract_attr(e, "title")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        let idx = skill_sets.len();
                        skill_sets.push(ParsedPob2SkillSet {
                            raw_ordinal,
                            id,
                            title,
                            skill_links: Vec::new(),
                        });
                        current_skill_set_idx = Some(idx);
                    }
                    "Skill" => {
                        in_skill = true;
                        current_skill_enabled = extract_attr(e, "enabled")
                            .map(|v| !v.trim().eq_ignore_ascii_case("false"))
                            .unwrap_or(true);
                        current_skill_label = extract_attr(e, "label")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        current_skill_gems.clear();
                    }
                    "Gem" if in_skill && current_skill_enabled => {
                        if let Some((name, enabled)) = extract_gem_attrs(e) {
                            current_skill_gems.push((name, enabled));
                        }
                    }
                    "Items" => {
                        active_item_set_id = extract_attr(e, "activeItemSet")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                    }
                    "Item" => {
                        in_item_id = extract_attr(e, "id")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        current_item_text.clear();
                    }
                    "ItemSet" => {
                        let id = extract_attr(e, "id")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| (item_sets.len() + 1).to_string());
                        let title = extract_attr(e, "title")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        current_item_set_id = Some(id.clone());
                        item_sets.push(ParsedPob2ItemSet {
                            id,
                            title,
                            slots: Vec::new(),
                        });
                    }
                    "Slot" => {
                        record_pob2_slot(
                            e,
                            current_item_set_id.as_deref(),
                            &mut item_sets,
                            &mut direct_slots,
                        );
                    }
                    "Notes" => in_notes = true,
                    _ => {}
                }
            }
            Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match tag.as_str() {
                    "Build" => {
                        extract_build_attrs(e, &mut class_name, &mut ascend_name, &mut build_level)
                    }
                    "Tree" => {
                        if let Some(active) =
                            extract_attr(e, "activeSpec").and_then(|v| v.parse::<usize>().ok())
                            && active >= 1
                        {
                            active_spec_1based = active;
                        }
                    }
                    "Spec" => {
                        if in_tree {
                            raw_spec_ordinal = raw_spec_ordinal.saturating_add(1);
                            if let Some(spec) =
                                extract_pob2_spec(e, parsed_specs.len() + 1, raw_spec_ordinal)
                            {
                                parsed_specs.push(spec);
                            }
                        }
                    }
                    "SkillSet" => {
                        let raw_ordinal = (skill_sets.len() + 1) as u32;
                        let id = extract_attr(e, "id")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| raw_ordinal.to_string());
                        let title = extract_attr(e, "title")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        skill_sets.push(ParsedPob2SkillSet {
                            raw_ordinal,
                            id,
                            title,
                            skill_links: Vec::new(),
                        });
                    }
                    "Gem" if in_skill && current_skill_enabled => {
                        if let Some((name, enabled)) = extract_gem_attrs(e) {
                            current_skill_gems.push((name, enabled));
                        }
                    }
                    "ItemSet" => {
                        let id = extract_attr(e, "id")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| (item_sets.len() + 1).to_string());
                        let title = extract_attr(e, "title")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        item_sets.push(ParsedPob2ItemSet {
                            id,
                            title,
                            slots: Vec::new(),
                        });
                    }
                    "Slot" => {
                        record_pob2_slot(
                            e,
                            current_item_set_id.as_deref(),
                            &mut item_sets,
                            &mut direct_slots,
                        );
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_notes {
                    let text = e
                        .unescape()
                        .map_err(|err| ImportError::InvalidPob2Xml(err.to_string()))?;
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(text.trim());
                } else if in_item_id.is_some() {
                    let text = e
                        .unescape()
                        .map_err(|err| ImportError::InvalidPob2Xml(err.to_string()))?;
                    if !current_item_text.is_empty() {
                        current_item_text.push('\n');
                    }
                    current_item_text.push_str(&text);
                }
            }
            Ok(Event::CData(ref e)) => {
                if in_notes {
                    let text = String::from_utf8_lossy(e.as_ref());
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(text.trim());
                } else if in_item_id.is_some() {
                    let text = String::from_utf8_lossy(e.as_ref());
                    if !current_item_text.is_empty() {
                        current_item_text.push('\n');
                    }
                    current_item_text.push_str(&text);
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match tag.as_str() {
                    "Tree" => {
                        in_tree = false;
                    }
                    "SkillSet" => {
                        current_skill_set_idx = None;
                    }
                    "Skill" => {
                        if current_skill_enabled {
                            let enabled_gems: Vec<String> = current_skill_gems
                                .iter()
                                .filter(|(_, enabled)| *enabled)
                                .map(|(name, _)| name.clone())
                                .collect();
                            if let Some((primary, supports)) = enabled_gems.split_first() {
                                let set_title = current_skill_set_idx
                                    .and_then(|idx| skill_sets.get(idx))
                                    .and_then(|ss| ss.title.clone());
                                let note = match (&set_title, &current_skill_label) {
                                    (Some(set_t), Some(lbl)) => Some(format!("{set_t} · {lbl}")),
                                    (Some(set_t), None) => Some(set_t.clone()),
                                    (None, Some(lbl)) => Some(lbl.clone()),
                                    (None, None) => None,
                                };
                                let link = SkillLink {
                                    primary_gem: primary.clone(),
                                    support_gems: supports.to_vec(),
                                    note,
                                    change_tag: set_title,
                                    weapon_set: None,
                                };
                                if let Some(idx) = current_skill_set_idx
                                    && let Some(ss) = skill_sets.get_mut(idx)
                                {
                                    ss.skill_links.push(link);
                                } else {
                                    direct_skill_links.push(link);
                                }
                            }
                        }
                        in_skill = false;
                        current_skill_enabled = true;
                        current_skill_label = None;
                        current_skill_gems.clear();
                    }
                    "Item" => {
                        if let Some(id) = in_item_id.take()
                            && let Some(parsed) = parse_pob2_item_text(&current_item_text)
                        {
                            items_by_id.insert(id, parsed);
                        }
                        current_item_text.clear();
                    }
                    "ItemSet" => {
                        current_item_set_id = None;
                    }
                    "Notes" => {
                        in_notes = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(ImportError::InvalidPob2Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    if !saw_root {
        return Err(ImportError::InvalidPob2Xml(
            "missing <PathOfBuilding2> or <PathOfBuilding> root element".into(),
        ));
    }

    // Attach bare <Skill> entries outside any <SkillSet> as a fallback set.
    if !direct_skill_links.is_empty() {
        let raw_ordinal = (skill_sets.len() + 1) as u32;
        skill_sets.push(ParsedPob2SkillSet {
            raw_ordinal,
            id: raw_ordinal.to_string(),
            title: None,
            skill_links: direct_skill_links,
        });
    }

    let primary_class = if !ascend_name.is_empty() && !ascend_name.eq_ignore_ascii_case("None") {
        ascend_name.clone()
    } else if !class_name.is_empty() {
        class_name.clone()
    } else {
        "Ranger".to_string()
    };

    let resolved_ascendancy =
        if !ascend_name.is_empty() && !ascend_name.eq_ignore_ascii_case("None") {
            Some(
                canonical_ascendancy_name(&ascend_name)
                    .map(str::to_string)
                    .unwrap_or_else(|| ascend_name.clone()),
            )
        } else {
            None
        };

    let mut accepted_class_names = class_family_for_name(&primary_class);
    for extra in [&class_name, &ascend_name] {
        let trimmed = extra.trim();
        if !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case("None")
            && !accepted_class_names
                .iter()
                .any(|c| c.eq_ignore_ascii_case(trimmed))
        {
            accepted_class_names.push(trimmed.to_string());
        }
    }

    // Identify non-empty <SkillSet>s in document order alongside their original index.
    let non_empty_sets: Vec<(usize, &ParsedPob2SkillSet)> = skill_sets
        .iter()
        .enumerate()
        .filter(|(_, ss)| !ss.skill_links.is_empty())
        .collect();

    // Resolve `activeSkillSet` (1-based index OR matching `id` attribute) into `non_empty_sets`.
    let active_non_empty_pos: Option<usize> = active_skill_set_attr.as_deref().and_then(|raw| {
        if let Some(pos) = non_empty_sets.iter().position(|(_, ss)| ss.id == raw) {
            return Some(pos);
        }
        let one_based = raw.parse::<usize>().ok()?;
        if one_based >= 1 {
            let target_orig = one_based - 1;
            non_empty_sets
                .iter()
                .position(|(orig_idx, _)| *orig_idx == target_orig)
        } else {
            None
        }
    });

    let active_spec_idx = if parsed_specs.is_empty() {
        0
    } else if let Some(pos) = parsed_specs
        .iter()
        .position(|s| s.raw_ordinal as usize == active_spec_1based)
    {
        pos
    } else {
        active_spec_1based
            .saturating_sub(1)
            .min(parsed_specs.len() - 1)
    };
    let active_nodes = parsed_specs
        .get(active_spec_idx)
        .map(|s| s.nodes.clone())
        .unwrap_or_default();

    let title_skill = active_non_empty_pos
        .and_then(|pos| non_empty_sets.get(pos))
        .or_else(|| non_empty_sets.first())
        .and_then(|(_, ss)| {
            crate::model::primary_skill_of_links(&ss.skill_links)
                .map(str::to_string)
                .or_else(|| ss.skill_links.first().map(|l| l.primary_gem.clone()))
        });
    let title = if let Some(first_skill) = title_skill {
        format!("{first_skill} {primary_class} (PoB2)")
    } else {
        format!("{primary_class} (PoB2)")
    };
    let slug = sanitize_slug(&title);

    // =========================================================================
    // Multi-<SkillSet> Act-bounded alignment path (`non_empty_sets.len() >= 2`)
    // =========================================================================
    if non_empty_sets.len() >= 2 {
        let n_sets = non_empty_sets.len();

        struct StageSeed<'a> {
            doc_idx: usize,
            is_active: bool,
            ss: &'a ParsedPob2SkillSet,
            act_id: u8,
            explicit_min: Option<u8>,
            explicit_max: Option<u8>,
            min_level: u8,
            max_level: u8,
        }

        let default_active_pos = active_non_empty_pos.unwrap_or(0);
        let mut seeds: Vec<StageSeed<'_>> = Vec::with_capacity(n_sets);
        for (pos, (_, ss)) in non_empty_sets.iter().enumerate() {
            let parsed_span = ss.title.as_deref().and_then(parse_title_act_span);
            let (act_id, explicit_min, explicit_max) = if let Some(parsed) = parsed_span {
                match parsed.explicit {
                    Some((lo, hi)) => (parsed.act_id, Some(lo), hi),
                    None => (parsed.act_id, None, None),
                }
            } else {
                // Fallback: even ordered partition across Act 1..6 + Mapping checkpoints.
                let act_idx = monotonic_ratio_index(pos, n_sets, POB2_ACT_WINDOWS.len());
                (POB2_ACT_WINDOWS[act_idx].0, None, None)
            };
            let (_, act_lo, act_hi, _) = act_window_by_id(act_id);
            seeds.push(StageSeed {
                doc_idx: pos,
                is_active: pos == default_active_pos,
                ss,
                act_id,
                explicit_min,
                explicit_max,
                min_level: act_lo,
                max_level: act_hi,
            });
        }

        // Resolve same-Act groups deterministically (`B3` + `6. Auditor` guardrail `I2`):
        // - If any set in the Act has an explicit `min_level`: assign implicit sets clamped
        //   levels in `[act_lo, act_hi]`, sort ascending by `(min_level, doc_idx)`, clamp
        //   bounds within `[act_lo, act_hi]` ensuring `max_level >= min_level`, and NEVER
        //   drop any stage (including the stage containing `activeSkillSet`).
        // - If no set in the Act has explicit levels: partition `[act_lo, act_hi]` evenly in
        //   document order via `partition_act_window_evenly`.
        let mut act_groups: BTreeMap<u8, Vec<usize>> = BTreeMap::new();
        for (idx, seed) in seeds.iter().enumerate() {
            act_groups.entry(seed.act_id).or_default().push(idx);
        }

        let mut final_order: Vec<usize> = Vec::with_capacity(n_sets);
        // Preserve document order across distinct Act groups while ordering within each Act group.
        let mut seen_acts: Vec<u8> = Vec::new();
        for seed in &seeds {
            if !seen_acts.contains(&seed.act_id) {
                seen_acts.push(seed.act_id);
            }
        }

        for act_id in seen_acts {
            let group = &act_groups[&act_id];
            let (_, act_lo, act_hi, _) = act_window_by_id(act_id);
            let effective_hi = if act_id == 7 {
                build_level.max(act_hi)
            } else {
                act_hi
            };

            if group.len() == 1 {
                let s = &mut seeds[group[0]];
                let lo = s.explicit_min.unwrap_or(act_lo).clamp(act_lo, effective_hi);
                let hi = s
                    .explicit_max
                    .unwrap_or(effective_hi)
                    .clamp(lo, effective_hi);
                s.min_level = lo;
                s.max_level = hi;
                final_order.push(group[0]);
                continue;
            }

            let has_any_explicit = group.iter().any(|&i| seeds[i].explicit_min.is_some());
            if !has_any_explicit {
                let parts = partition_act_window_evenly(act_lo, effective_hi, group.len());
                for (&seed_idx, &(lo, hi)) in group.iter().zip(parts.iter()) {
                    seeds[seed_idx].min_level = lo;
                    seeds[seed_idx].max_level = hi.max(lo);
                    final_order.push(seed_idx);
                }
            } else {
                // Guardrail I2: mixed explicit/implicit or duplicate `min_level` in one Act.
                let even_hints = partition_act_window_evenly(act_lo, effective_hi, group.len());
                let mut entries: Vec<(usize, u8, Option<u8>, usize)> = group
                    .iter()
                    .enumerate()
                    .map(|(k, &seed_idx)| {
                        let s = &seeds[seed_idx];
                        let clamped_min = s
                            .explicit_min
                            .unwrap_or(even_hints[k].0)
                            .clamp(act_lo, effective_hi);
                        let clamped_exp_max =
                            s.explicit_max.map(|mx| mx.clamp(clamped_min, effective_hi));
                        (seed_idx, clamped_min, clamped_exp_max, s.doc_idx)
                    })
                    .collect();
                entries.sort_by_key(|&(_, min_l, _, doc_i)| (min_l, doc_i));

                for i in 0..entries.len() {
                    let (seed_idx, min_l, exp_max, _) = entries[i];
                    let max_l = if i + 1 < entries.len() {
                        let next_min = entries[i + 1].1;
                        let candidate = next_min.saturating_sub(1);
                        // Clamp within `[min_l, effective_hi]` so `max_level >= min_level`
                        // ALWAYS holds (even on duplicate `min_level`) and never drops a stage!
                        candidate.clamp(min_l, effective_hi)
                    } else {
                        exp_max.unwrap_or(effective_hi).clamp(min_l, effective_hi)
                    };
                    seeds[seed_idx].min_level = min_l;
                    seeds[seed_idx].max_level = max_l;
                    final_order.push(seed_idx);
                }
            }
        }

        let (ordered_main, ordered_asc, unresolved) = order_nodes_for_single_spec_slicing(
            &active_nodes,
            &accepted_class_names,
            resolved_ascendancy.as_deref(),
        );

        let mut brackets = Vec::with_capacity(final_order.len());
        let mut tree_steps = Vec::with_capacity(final_order.len());
        let mut default_active_stage_idx = 0usize;

        for (stage_idx, &seed_idx) in final_order.iter().enumerate() {
            let seed = &seeds[seed_idx];
            if seed.is_active {
                default_active_stage_idx = stage_idx;
            }
            let (_, _, _, act_name) = act_window_by_id(seed.act_id);
            let stage_title = seed.ss.title.as_deref();
            let stage_span = (seed.min_level, seed.max_level);

            let matched_spec_idx = match_pob2_spec_for_stage(
                &parsed_specs,
                stage_title,
                stage_span,
                stage_idx,
                final_order.len(),
            );
            let stage_nodes = if let Some(spec_idx) = matched_spec_idx {
                parsed_specs[spec_idx].nodes.clone()
            } else {
                slice_ordered_nodes_for_level(
                    &ordered_main,
                    &ordered_asc,
                    &unresolved,
                    seed.max_level,
                )
            };
            let pob2_spec_ordinal = matched_spec_idx.map(|idx| parsed_specs[idx].raw_ordinal);
            let pob2_skill_set_id = Some(
                seed.ss
                    .id
                    .parse::<u32>()
                    .ok()
                    .filter(|&v| v > 0)
                    .unwrap_or(seed.ss.raw_ordinal),
            );

            let matched_slots: &[(String, String)] = if !item_sets.is_empty() {
                match_pob2_item_set_for_stage(
                    &item_sets,
                    &items_by_id,
                    active_item_set_id.as_deref(),
                    stage_title,
                    stage_span,
                    stage_idx,
                    final_order.len(),
                )
                .map(|s| s.slots.as_slice())
                .unwrap_or(&[])
            } else {
                direct_slots.as_slice()
            };
            let extracted_gear = extract_pob2_gear_for_slots(matched_slots, &items_by_id);

            let act_hint = match stage_title {
                Some(t) if !t.is_empty() => {
                    if t.to_ascii_lowercase()
                        .contains(&act_name.to_ascii_lowercase())
                    {
                        t.to_string()
                    } else {
                        format!("{act_name} · {t}")
                    }
                }
                _ => format!("Imported PoB2 · {act_name}"),
            };

            let passive_priority = if stage_nodes.is_empty() {
                Vec::new()
            } else {
                vec![PassiveMilestone {
                    id: format!("pob2_stage_{}", stage_idx + 1),
                    label: format!("{act_hint} ({} nodes)", stage_nodes.len()),
                    passive_ids: stage_nodes.clone(),
                    allocated: false,
                }]
            };

            tree_steps.push(PassiveTreeStep {
                id: format!("pob2_step_{}", stage_idx + 1),
                label: format!("Lv {}-{} ({act_hint})", seed.min_level, seed.max_level),
                min_level: Some(seed.min_level),
                max_level: Some(seed.max_level),
                nodes: stage_nodes.clone(),
                weapon_set_nodes: BTreeMap::new(),
                socketed_jewels: BTreeMap::new(),
                note: seed.is_active.then(|| "Active SkillSet".to_string()),
            });

            brackets.push(LevelBracket {
                id: format!("pob2_{slug}_b{}", stage_idx + 1),
                min_level: seed.min_level,
                max_level: seed.max_level,
                act_hint,
                skill_links: seed.ss.skill_links.clone(),
                spirit_gems: Vec::new(),
                passive_priority,
                vendor_regex: String::new(),
                weapon_bases: extracted_gear.weapon_bases,
                gear_stats: extracted_gear.gear_stats,
                notes: notes.clone(),
                gear_priorities: extracted_gear.gear_priorities,
                spirit_gem_entries: Vec::new(),
                passive_node_ids: stage_nodes,
                pob2_reference_gear: extracted_gear.reference_gear,
                stage_sections: BTreeMap::new(),
                pob2_spec_ordinal,
                pob2_skill_set_id,
            });
        }

        return Ok(BuildPack {
            id: format!("pob2_{slug}"),
            name: title,
            author: "PoB2 Import".to_string(),
            source: BuildSource::Pob2ShareCode,
            accepted_class_names,
            character_name: None,
            brackets,
            raw_ggg_doc: None,
            source_url: None,
            ascendancy: resolved_ascendancy,
            tree_steps,
            user_renamed: false,
            user_modified: false,
            recommended_quest_choices: BTreeMap::new(),
            recommended_attribute_hints: BTreeMap::new(),
            default_active_stage_idx: Some(default_active_stage_idx),
            guide_notes: BTreeMap::new(),
            loot_filter_links: Vec::new(),
            armor_defense_archetype: None,
            raw_pob2_xml_b64_gz: None,
        });
    }

    // =========================================================================
    // Single-non-empty-<SkillSet> (or empty) path (`I4`: even when activeSkillSet
    // is absent, out-of-range, or points to an empty <SkillSet>, use the sole
    // non-empty <SkillSet>!)
    // =========================================================================
    let skill_links: Vec<SkillLink> = non_empty_sets
        .first()
        .map(|(_, ss)| ss.skill_links.clone())
        .unwrap_or_default();

    let tree_steps: Vec<PassiveTreeStep> = parsed_specs
        .iter()
        .enumerate()
        .map(|(idx, spec)| PassiveTreeStep {
            id: format!("pob2_spec_{}", idx + 1),
            label: spec.title.clone(),
            min_level: None,
            max_level: None,
            nodes: spec.nodes.clone(),
            weapon_set_nodes: BTreeMap::new(),
            socketed_jewels: BTreeMap::new(),
            note: (idx == active_spec_idx && parsed_specs.len() > 1)
                .then(|| "Active Spec".to_string()),
        })
        .collect();

    let passive_priority = if active_nodes.is_empty() {
        Vec::new()
    } else {
        vec![PassiveMilestone {
            id: "pob2_tree_nodes".to_string(),
            label: format!("PoB2 Tree ({} nodes)", active_nodes.len()),
            passive_ids: active_nodes.clone(),
            allocated: false,
        }]
    };

    // Guardrail I1 fallback: use activeItemSet if valid & non-empty, else first non-empty ItemSet.
    let chosen_slots: &[(String, String)] = if !item_sets.is_empty() {
        match_pob2_item_set_for_stage(
            &item_sets,
            &items_by_id,
            active_item_set_id.as_deref(),
            None,
            (1, build_level.max(65)),
            0,
            1,
        )
        .map(|s| s.slots.as_slice())
        .unwrap_or(&[])
    } else {
        direct_slots.as_slice()
    };
    let extracted_gear = extract_pob2_gear_for_slots(chosen_slots, &items_by_id);

    let active_spec_raw_ordinal = parsed_specs.get(active_spec_idx).map(|s| s.raw_ordinal);
    let active_skill_set_id_num = non_empty_sets.first().map(|(_, ss)| {
        ss.id
            .parse::<u32>()
            .ok()
            .filter(|&v| v > 0)
            .unwrap_or(ss.raw_ordinal)
    });

    let (brackets, tree_steps) = if parsed_specs.len() <= 1 && active_nodes.len() > 18 {
        slice_single_tree_pob2_brackets(
            &slug,
            &active_nodes,
            build_level,
            &accepted_class_names,
            resolved_ascendancy.as_deref(),
            &skill_links,
            &extracted_gear.weapon_bases,
            &extracted_gear.gear_stats,
            &notes,
            &extracted_gear.gear_priorities,
            &extracted_gear.reference_gear,
            active_spec_raw_ordinal,
            active_skill_set_id_num,
        )
    } else {
        let bracket = LevelBracket {
            id: format!("pob2_{slug}_b1"),
            min_level: 1,
            max_level: build_level.max(65),
            act_hint: format!("Imported PoB2 (Lv {build_level})"),
            skill_links,
            spirit_gems: Vec::new(),
            passive_priority,
            vendor_regex: String::new(),
            weapon_bases: extracted_gear.weapon_bases,
            gear_stats: extracted_gear.gear_stats,
            notes,
            gear_priorities: extracted_gear.gear_priorities,
            spirit_gem_entries: Vec::new(),
            passive_node_ids: active_nodes,
            pob2_reference_gear: extracted_gear.reference_gear,
            stage_sections: BTreeMap::new(),
            pob2_spec_ordinal: active_spec_raw_ordinal,
            pob2_skill_set_id: active_skill_set_id_num,
        };
        (vec![bracket], tree_steps)
    };

    Ok(BuildPack {
        id: format!("pob2_{slug}"),
        name: title,
        author: "PoB2 Import".to_string(),
        source: BuildSource::Pob2ShareCode,
        accepted_class_names,
        character_name: None,
        brackets,
        raw_ggg_doc: None,
        source_url: None,
        ascendancy: resolved_ascendancy,
        tree_steps,
        user_renamed: false,
        user_modified: false,
        recommended_quest_choices: BTreeMap::new(),
        recommended_attribute_hints: BTreeMap::new(),
        default_active_stage_idx: None,
        guide_notes: BTreeMap::new(),
        loot_filter_links: Vec::new(),
        armor_defense_archetype: None,
        raw_pob2_xml_b64_gz: None,
    })
}

/// Deterministic Act 1–6 + Mapping checkpoints for single-tree PoB2 level-budget
/// slicing (`v0.3.1`, aligned with the locked gapless PoE 2 `1.0` Act table).
/// Main-tree caps come strictly from [`realistic_campaign_main_passive_budget`]:
/// `18, 39, 56, 68, 79, 88`, and `Mapping (Lv 66-100)` carries the remaining points
/// (`123` max for standard 100-level trees).
const POB2_SINGLE_TREE_CHECKPOINTS: &[(u8, u8, &str, Option<usize>)] = &[
    (1, 15, "Imported PoB2 · Act 1", Some(0)),
    (16, 32, "Imported PoB2 · Act 2", Some(2)),
    (33, 45, "Imported PoB2 · Act 3", Some(4)),
    (46, 53, "Imported PoB2 · Act 4", Some(6)),
    (54, 60, "Imported PoB2 · Act 5", Some(6)),
    (61, 65, "Imported PoB2 · Act 6", Some(6)),
    (66, 100, "Imported PoB2 · Mapping", None),
];

#[allow(clippy::too_many_arguments)]
fn slice_single_tree_pob2_brackets(
    slug: &str,
    active_nodes: &[u32],
    build_level: u8,
    accepted_class_names: &[String],
    ascendancy: Option<&str>,
    skill_links: &[SkillLink],
    weapon_bases: &[String],
    gear_stats: &[String],
    notes: &str,
    gear_priorities: &[GearSlotPriority],
    reference_gear: &BTreeMap<EquippedSlot, EquippedItem>,
    pob2_spec_ordinal: Option<u32>,
    pob2_skill_set_id: Option<u32>,
) -> (Vec<LevelBracket>, Vec<PassiveTreeStep>) {
    let (ordered_main, ordered_asc, trailing_unresolved) =
        order_nodes_for_single_spec_slicing(active_nodes, accepted_class_names, ascendancy);

    let mut brackets: Vec<LevelBracket> = Vec::with_capacity(POB2_SINGLE_TREE_CHECKPOINTS.len());
    let mut tree_steps: Vec<PassiveTreeStep> =
        Vec::with_capacity(POB2_SINGLE_TREE_CHECKPOINTS.len());

    // F2 + F4: Always emit every individual Act 1..6 + Mapping (Lv 66-100) checkpoint.
    for &(min_lvl, max_lvl, act_hint, asc_override) in POB2_SINGLE_TREE_CHECKPOINTS {
        let is_mapping = asc_override.is_none();
        let main_take = if is_mapping {
            ordered_main.len()
        } else {
            realistic_campaign_main_passive_budget(max_lvl).min(ordered_main.len())
        };
        let asc_take = match asc_override {
            Some(cap) => cap
                .min(realistic_campaign_ascendancy_budget(max_lvl))
                .min(ordered_asc.len()),
            None => ordered_asc.len(),
        };

        let include_unresolved =
            is_mapping || (main_take >= ordered_main.len() && asc_take >= ordered_asc.len());

        let mut slice_nodes = Vec::with_capacity(
            main_take
                + asc_take
                + if include_unresolved {
                    trailing_unresolved.len()
                } else {
                    0
                },
        );
        slice_nodes.extend_from_slice(&ordered_main[..main_take]);
        slice_nodes.extend_from_slice(&ordered_asc[..asc_take]);
        if include_unresolved {
            slice_nodes.extend_from_slice(&trailing_unresolved);
        }

        let effective_max = if is_mapping {
            build_level.max(100)
        } else {
            max_lvl
        };

        let idx = brackets.len() + 1;
        let short_act = act_hint
            .strip_prefix("Imported PoB2 · ")
            .unwrap_or(act_hint);

        let passive_priority = if slice_nodes.is_empty() {
            Vec::new()
        } else {
            vec![PassiveMilestone {
                id: format!("pob2_slice_{idx}"),
                label: format!("{act_hint} ({} nodes)", slice_nodes.len()),
                passive_ids: slice_nodes.clone(),
                allocated: false,
            }]
        };

        brackets.push(LevelBracket {
            id: format!("pob2_{slug}_b{idx}"),
            min_level: min_lvl,
            max_level: effective_max,
            act_hint: act_hint.to_string(),
            skill_links: skill_links.to_vec(),
            spirit_gems: Vec::new(),
            passive_priority,
            vendor_regex: String::new(),
            weapon_bases: weapon_bases.to_vec(),
            gear_stats: gear_stats.to_vec(),
            notes: notes.to_string(),
            gear_priorities: gear_priorities.to_vec(),
            spirit_gem_entries: Vec::new(),
            passive_node_ids: slice_nodes.clone(),
            pob2_reference_gear: reference_gear.clone(),
            stage_sections: BTreeMap::new(),
            pob2_spec_ordinal,
            pob2_skill_set_id,
        });

        tree_steps.push(PassiveTreeStep {
            id: format!("pob2_spec_slice_{idx}"),
            label: format!("Lv {min_lvl}-{effective_max} ({short_act})"),
            min_level: Some(min_lvl),
            max_level: Some(effective_max),
            nodes: slice_nodes,
            weapon_set_nodes: BTreeMap::new(),
            socketed_jewels: BTreeMap::new(),
            note: None,
        });
    }

    (brackets, tree_steps)
}

fn decode_attr_value(attr: &quick_xml::events::attributes::Attribute<'_>) -> String {
    attr.unescape_value()
        .map(|v| v.into_owned())
        .unwrap_or_else(|_| String::from_utf8_lossy(&attr.value).into_owned())
}

fn extract_attr(e: &quick_xml::events::BytesStart<'_>, target: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref());
        if key == target {
            return Some(decode_attr_value(&attr));
        }
    }
    None
}

fn extract_build_attrs(
    e: &quick_xml::events::BytesStart<'_>,
    class_name: &mut String,
    ascend_name: &mut String,
    build_level: &mut u8,
) {
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref());
        let val = decode_attr_value(&attr);
        match key.as_ref() {
            "className" => *class_name = val.trim().to_string(),
            "ascendClassName" => *ascend_name = val.trim().to_string(),
            "level" => {
                if let Ok(lvl) = val.trim().parse::<u8>() {
                    *build_level = lvl;
                }
            }
            _ => {}
        }
    }
}

fn extract_gem_attrs(e: &quick_xml::events::BytesStart<'_>) -> Option<(String, bool)> {
    let mut name_spec = None;
    let mut enabled = true;
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref());
        let val = decode_attr_value(&attr);
        match key.as_ref() {
            "nameSpec" => {
                let s = val.trim();
                if !s.is_empty() {
                    name_spec = Some(s.to_string());
                }
            }
            "enabled" => {
                enabled = !val.trim().eq_ignore_ascii_case("false");
            }
            _ => {}
        }
    }
    name_spec.map(|n| (n, enabled))
}

fn extract_pob2_spec(
    e: &quick_xml::events::BytesStart<'_>,
    ordinal: usize,
    raw_ordinal: u32,
) -> Option<ParsedPob2Spec> {
    let mut title: Option<String> = None;
    let mut nodes: Vec<u32> = Vec::new();
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref());
        let val = decode_attr_value(&attr);
        match key.as_ref() {
            "title" => {
                let t = val.trim();
                if !t.is_empty() {
                    title = Some(t.to_string());
                }
            }
            "nodes" => {
                for token in val.split(',') {
                    if let Ok(node_id) = token.trim().parse::<u32>()
                        && !nodes.contains(&node_id)
                    {
                        nodes.push(node_id);
                    }
                }
            }
            _ => {}
        }
    }
    if nodes.is_empty() && title.is_none() {
        return None;
    }
    Some(ParsedPob2Spec {
        raw_ordinal,
        title: title.unwrap_or_else(|| format!("Tree Spec {ordinal}")),
        nodes,
    })
}

fn record_pob2_slot(
    e: &quick_xml::events::BytesStart<'_>,
    current_item_set_id: Option<&str>,
    item_sets: &mut [ParsedPob2ItemSet],
    direct_slots: &mut Vec<(String, String)>,
) {
    let Some(name) = extract_attr(e, "name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let Some(item_id) = extract_attr(e, "itemId")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return;
    };

    if let Some(set_id) = current_item_set_id
        && let Some(set) = item_sets.iter_mut().rev().find(|s| s.id == set_id)
    {
        set.slots.push((name, item_id));
    } else {
        direct_slots.push((name, item_id));
    }
}

fn parse_pob_first_u32(s: &str) -> Option<u32> {
    let mut digits = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse::<u32>().ok()
}

fn parse_pob_first_f64(s: &str) -> Option<f64> {
    let mut buf = String::new();
    let mut saw_dot = false;
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            buf.push(ch);
        } else if ch == '.' && !buf.is_empty() && !saw_dot {
            saw_dot = true;
            buf.push('.');
        } else if !buf.is_empty() {
            break;
        }
    }
    buf.trim_end_matches('.').parse::<f64>().ok()
}

fn parse_pob_damage_avg(val: &str) -> Option<f64> {
    let mut sum = 0.0;
    let mut found = false;
    for part in val.split(',') {
        let tok = part.split_whitespace().next().unwrap_or("");
        if let Some((a, b)) = tok.split_once('-').or_else(|| tok.split_once('\u{2013}'))
            && let (Some(lo), Some(hi)) = (parse_pob_first_f64(a), parse_pob_first_f64(b))
        {
            sum += (lo + hi) * 0.5;
            found = true;
        }
    }
    found.then_some(sum)
}

/// Resolves unrolled `(A-B)` ranges in a PoB2 item modifier line using `{range:t}`
/// interpolation (`round(A + t * (B - A))`, default `t = 0.5` midpoint) BEFORE
/// stripping leading `{...}` tags (`01-Spec.md` `B1`/`N6`).
pub fn resolve_pob2_mod_line(line: &str) -> String {
    let mut s = line.trim();
    let mut range_t: f64 = 0.5;

    // Parse leading `{...}` tags, capturing `{range:t}` before stripping them.
    while let Some(rest) = s.strip_prefix('{') {
        let Some(end) = rest.find('}') else {
            break;
        };
        let tag = rest[..end].trim();
        if let Some(after) = tag
            .strip_prefix("range:")
            .or_else(|| tag.strip_prefix("Range:"))
            && let Ok(t) = after.trim().parse::<f64>()
        {
            range_t = t.clamp(0.0, 1.0);
        }
        s = rest[end + 1..].trim();
    }

    // Resolve any `(A-B)` numeric range tokens using `round(A + t * (B - A))`.
    static RANGE_RE: OnceLock<Regex> = OnceLock::new();
    let re = RANGE_RE.get_or_init(|| {
        Regex::new(r"\((\d+(?:\.\d+)?)\s*[-–]\s*(\d+(?:\.\d+)?)\)").expect("valid range regex")
    });
    let resolved = re.replace_all(s, |caps: &regex::Captures<'_>| {
        let a_str = &caps[1];
        let b_str = &caps[2];
        let (Ok(a), Ok(b)) = (a_str.parse::<f64>(), b_str.parse::<f64>()) else {
            return caps[0].to_string();
        };
        let interp = a + range_t * (b - a);
        if !a_str.contains('.') && !b_str.contains('.') {
            format!("{}", interp.round() as i64)
        } else {
            let formatted = format!("{interp:.2}");
            formatted
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
    });
    resolved.trim().to_string()
}

/// Pure factual PoB2 `<Item>` text parser (`v0.5.0`, strictly zero DPS/EHP math):
/// - Removes the v0.4.0 4-mod cap (uncapped modifier retention).
/// - Reads `"Implicits: N"` and routes the following `N` modifier lines into
///   `implicit_mods` (and remaining lines into `mods`).
/// - Resolves unrolled `(A-B)` ranges via `{range:t}` before stripping `{...}` tags.
fn parse_pob2_item_text(raw: &str) -> Option<ParsedPob2Item> {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }

    let mut rarity = ItemRarity::Rare;
    let mut header_lines: Vec<String> = Vec::new();
    let mut implicit_mods: Vec<String> = Vec::new();
    let mut mod_lines: Vec<String> = Vec::new();
    let mut past_header = false;
    let mut remaining_implicits: usize = 0;

    let mut requires_level: Option<u8> = None;
    let mut item_level: Option<u8> = None;
    let mut defenses = ItemDefenseStats::default();
    let mut phys_avg: Option<f64> = None;
    let mut elem_avg: Option<f64> = None;
    let mut aps: Option<f64> = None;

    for line in lines {
        if let Some(rest) = line.strip_prefix("Rarity:") {
            rarity = match rest.trim().to_ascii_lowercase().as_str() {
                "normal" => ItemRarity::Normal,
                "magic" => ItemRarity::Magic,
                "rare" => ItemRarity::Rare,
                "unique" | "relic" => ItemRarity::Unique,
                _ => ItemRarity::Rare,
            };
            continue;
        }
        if line.starts_with("--------") {
            past_header = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("Implicits:") {
            past_header = true;
            remaining_implicits = parse_pob_first_u32(rest).unwrap_or(0) as usize;
            continue;
        }
        if let Some(rest) = line.strip_prefix("Item Level:") {
            past_header = true;
            item_level = parse_pob_first_u32(rest).map(|v| v.min(100) as u8);
            continue;
        }
        if let Some(rest) = line.strip_prefix("LevelReq:") {
            past_header = true;
            requires_level = parse_pob_first_u32(rest).map(|v| v.min(100) as u8);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Armour:") {
            past_header = true;
            defenses.armour = parse_pob_first_u32(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Evasion:") {
            past_header = true;
            defenses.evasion = parse_pob_first_u32(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Energy Shield:") {
            past_header = true;
            defenses.energy_shield = parse_pob_first_u32(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Block Chance:") {
            past_header = true;
            defenses.block_chance = parse_pob_first_u32(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Spirit:") {
            past_header = true;
            defenses.spirit = parse_pob_first_u32(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Physical Damage:") {
            past_header = true;
            phys_avg = parse_pob_damage_avg(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Elemental Damage:") {
            past_header = true;
            elem_avg = parse_pob_damage_avg(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Attacks per Second:") {
            past_header = true;
            aps = parse_pob_first_f64(rest);
            continue;
        }
        if is_pob_item_metadata_line(line) {
            past_header = true;
            continue;
        }
        if !past_header && header_lines.len() < 2 {
            header_lines.push(line.to_string());
        } else {
            let cleaned = resolve_pob2_mod_line(line);
            if !cleaned.is_empty() {
                if remaining_implicits > 0 {
                    implicit_mods.push(cleaned);
                    remaining_implicits -= 1;
                } else {
                    mod_lines.push(cleaned);
                }
            }
        }
    }

    let (item_name, unique_name, base_type) = match rarity {
        ItemRarity::Unique => match header_lines.len() {
            0 => (None, None, None),
            1 => (
                Some(header_lines[0].clone()),
                Some(header_lines[0].clone()),
                None,
            ),
            _ => (
                Some(header_lines[0].clone()),
                Some(header_lines[0].clone()),
                Some(header_lines[1].clone()),
            ),
        },
        ItemRarity::Rare => match header_lines.len() {
            0 => (None, None, None),
            1 => (
                Some(header_lines[0].clone()),
                None,
                Some(header_lines[0].clone()),
            ),
            _ => (
                Some(header_lines[0].clone()),
                None,
                Some(header_lines[1].clone()),
            ),
        },
        ItemRarity::Normal | ItemRarity::Magic => match header_lines.len() {
            0 => (None, None, None),
            1 => (
                Some(header_lines[0].clone()),
                None,
                Some(header_lines[0].clone()),
            ),
            _ => (
                Some(header_lines[0].clone()),
                None,
                Some(header_lines[1].clone()),
            ),
        },
    };

    if unique_name.is_none()
        && base_type.is_none()
        && implicit_mods.is_empty()
        && mod_lines.is_empty()
    {
        return None;
    }

    let (physical_dps, total_dps) = if let Some(speed) = aps.filter(|&v| v > 0.0) {
        let p_dps = phys_avg.map(|avg| (avg * speed).round().max(0.0) as u32);
        let sum = phys_avg.unwrap_or(0.0) + elem_avg.unwrap_or(0.0);
        let t_dps = (sum > 0.0).then(|| (sum * speed).round().max(0.0) as u32);
        (p_dps, t_dps)
    } else {
        (None, None)
    };

    Some(ParsedPob2Item {
        rarity,
        item_name,
        base_type,
        unique_name,
        requires_level,
        item_level,
        physical_dps,
        total_dps,
        defenses,
        implicit_mods,
        mods: mod_lines,
    })
}

fn is_pob_item_metadata_line(line: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "Unique ID:",
        "Item Level:",
        "Quality:",
        "Sockets:",
        "LevelReq:",
        "Implicits:",
        "Radius:",
        "Limited to:",
        "Armour:",
        "Evasion:",
        "Energy Shield:",
        "Physical Damage:",
        "Elemental Damage:",
        "Critical Hit Chance:",
        "Attacks per Second:",
        "Block Chance:",
        "Spirit:",
        "Requires ",
        "Corrupted",
        "Mirrored",
        "Crafted:",
        "Prefix:",
        "Suffix:",
        "Variant:",
        "Selected Variant:",
        "League:",
        "Charm Slots:",
        "ArmourBasePercentile:",
        "EvasionBasePercentile:",
        "EnergyShieldBasePercentile:",
        "Item Class:",
        "Rune:",
    ];
    PREFIXES.iter().any(|p| line.starts_with(p))
}

/// Canonical PoE 2 `1.0` ascendancy internal-ID map derived from pinned `tree.json`
/// `classes[].ascendancies[].internalId` (`27` entries) plus legacy `Ranger2` alias (`V2-F8`).
pub(crate) fn canonical_ascendancy_name(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        // Ranger (tree.json: Ranger1=Deadeye, Ranger3=Pathfinder; legacy alias Ranger2=Pathfinder)
        "ranger1" => Some("Deadeye"),
        "ranger2" | "ranger3" => Some("Pathfinder"),
        // Huntress (tree.json: Huntress1=Amazon, Huntress2=Spirit Walker, Huntress3=Ritualist)
        "huntress1" => Some("Amazon"),
        "huntress2" => Some("Spirit Walker"),
        "huntress3" => Some("Ritualist"),
        // Warrior (tree.json: Warrior1=Titan, Warrior2=Warbringer, Warrior3=Smith of Kitava)
        "warrior1" => Some("Titan"),
        "warrior2" => Some("Warbringer"),
        "warrior3" => Some("Smith of Kitava"),
        // Duelist (tree.json: Duelist1=Master at Arms, Duelist2=Knight)
        "duelist1" => Some("Master at Arms"),
        "duelist2" => Some("Knight"),
        // Mercenary (tree.json: Mercenary1=Tactician, Mercenary2=Witchhunter, Mercenary3=Gemling Legionnaire)
        "mercenary1" => Some("Tactician"),
        "mercenary2" => Some("Witchhunter"),
        "mercenary3" => Some("Gemling Legionnaire"),
        // Druid (tree.json: Druid1=Oracle, Druid2=Shaman)
        "druid1" => Some("Oracle"),
        "druid2" => Some("Shaman"),
        // Witch (tree.json: Witch1=Infernalist, Witch2=Blood Mage, Witch3=Lich, Witch3b=Abyssal Lich)
        "witch1" => Some("Infernalist"),
        "witch2" => Some("Blood Mage"),
        "witch3" => Some("Lich"),
        "witch3b" => Some("Abyssal Lich"),
        // Sorceress (tree.json: Sorceress1=Stormweaver, Sorceress2=Chronomancer, Sorceress3=Disciple of Varashta)
        "sorceress1" => Some("Stormweaver"),
        "sorceress2" => Some("Chronomancer"),
        "sorceress3" => Some("Disciple of Varashta"),
        // Shadow (tree.json: Shadow1=Assassin, Shadow2=Infiltrator)
        "shadow1" => Some("Assassin"),
        "shadow2" => Some("Infiltrator"),
        // Monk (tree.json: Monk1=Martial Artist, Monk2=Invoker, Monk3=Acolyte of Chayula)
        "monk1" => Some("Martial Artist"),
        "monk2" => Some("Invoker"),
        "monk3" => Some("Acolyte of Chayula"),
        // Legacy PoE 1 fallback internal IDs
        "marauder1" => Some("Juggernaut"),
        "marauder2" => Some("Berserker"),
        "marauder3" => Some("Chieftain"),
        "templar1" => Some("Inquisitor"),
        "templar2" => Some("Hierophant"),
        "templar3" => Some("Guardian"),
        "scion1" => Some("Ascendant"),
        _ => None,
    }
}

/// Maps any base class, PoE 2 `1.0` ascendancy name (all 27 ascendancies, `D2`),
/// or internal ID to its accepted class/ascendancy family.
fn class_family_for_name(name: &str) -> Vec<String> {
    let trimmed = name.trim();
    let canonical = canonical_ascendancy_name(trimmed).unwrap_or(trimmed);
    let lower = canonical.to_ascii_lowercase();
    let stripped_digits = lower.trim_end_matches(|c: char| c.is_ascii_digit());

    let mut family: Vec<String> = match stripped_digits {
        "shadow" | "assassin" | "infiltrator" | "trickster" | "saboteur" => {
            vec!["Shadow".into(), "Assassin".into(), "Infiltrator".into()]
        }
        "huntress" | "amazon" | "spirit walker" | "ritualist" => vec![
            "Huntress".into(),
            "Amazon".into(),
            "Spirit Walker".into(),
            "Ritualist".into(),
        ],
        "ranger" | "deadeye" | "pathfinder" => {
            vec!["Ranger".into(), "Deadeye".into(), "Pathfinder".into()]
        }
        "mercenary" | "tactician" | "witchhunter" | "gemling legionnaire" => vec![
            "Mercenary".into(),
            "Tactician".into(),
            "Witchhunter".into(),
            "Gemling Legionnaire".into(),
        ],
        "witch" | "infernalist" | "blood mage" | "lich" | "abyssal lich" => vec![
            "Witch".into(),
            "Infernalist".into(),
            "Blood Mage".into(),
            "Lich".into(),
            "Abyssal Lich".into(),
        ],
        "sorceress" | "stormweaver" | "chronomancer" | "disciple of varashta" => vec![
            "Sorceress".into(),
            "Stormweaver".into(),
            "Chronomancer".into(),
            "Disciple of Varashta".into(),
        ],
        "monk" | "martial artist" | "invoker" | "acolyte of chayula" => vec![
            "Monk".into(),
            "Martial Artist".into(),
            "Invoker".into(),
            "Acolyte of Chayula".into(),
        ],
        "warrior" | "titan" | "warbringer" | "smith of kitava" => vec![
            "Warrior".into(),
            "Titan".into(),
            "Warbringer".into(),
            "Smith of Kitava".into(),
        ],
        "druid" | "oracle" | "shaman" => {
            vec!["Druid".into(), "Oracle".into(), "Shaman".into()]
        }
        "duelist" | "master at arms" | "knight" | "gladiator" | "slayer" | "champion" => {
            vec!["Duelist".into(), "Master at Arms".into(), "Knight".into()]
        }
        "marauder" | "juggernaut" | "berserker" | "chieftain" => vec![
            "Marauder".into(),
            "Juggernaut".into(),
            "Berserker".into(),
            "Chieftain".into(),
        ],
        "templar" | "inquisitor" | "hierophant" | "guardian" => vec![
            "Templar".into(),
            "Inquisitor".into(),
            "Hierophant".into(),
            "Guardian".into(),
        ],
        "scion" | "ascendant" => vec!["Scion".into(), "Ascendant".into()],
        _ => vec![trimmed.to_string()],
    };

    if !canonical.eq_ignore_ascii_case(trimmed)
        && !family.iter().any(|c| c.eq_ignore_ascii_case(canonical))
    {
        family.push(canonical.to_string());
    }
    family
}

fn sanitize_slug(input: &str) -> String {
    let mut slug = String::new();
    let mut prev_sep = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            prev_sep = false;
        } else if !prev_sep && !slug.is_empty() {
            slug.push('-');
            prev_sep = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "ImportedBuild".to_string()
    } else {
        trimmed
    }
}

//! Embedded PoE 2 `1.0` gem attribute catalog (`Str` / `Dex` / `Int` / `Neutral`)
//! built deterministically from pinned upstream `PathOfBuilding-PoE2` `src/Data/Gems.lua`
//! via `Scripts/Build-Gem-Catalog.py`.

use std::collections::HashMap;
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use serde::Deserialize;

use crate::model::{BuildPack, LevelBracket};

const EMBEDDED_GEMS_1_0_GZ: &[u8] = include_bytes!("../data/gems_1_0.json.gz");

/// Primary PoE 2 attribute color of a skill, spirit, or support gem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GemAttribute {
    /// Strength (Red).
    Str,
    /// Dexterity (Green).
    Dex,
    /// Intelligence (Blue).
    Int,
    /// Neutral / White (0 Str / 0 Dex / 0 Int, e.g. weapon basic skills or lineage supports).
    Neutral,
}

impl GemAttribute {
    /// Short uppercase label (`STR`, `DEX`, `INT`, `NEUTRAL`).
    pub fn short_label(self) -> &'static str {
        match self {
            GemAttribute::Str => "STR",
            GemAttribute::Dex => "DEX",
            GemAttribute::Int => "INT",
            GemAttribute::Neutral => "NEUTRAL",
        }
    }

    /// Classifies PoE 2 `(req_str, req_dex, req_int)` weights into primary color
    /// (`1=Str, 2=Dex, 3=Int, 4=Neutral`, tie-break `Str >= Dex >= Int`).
    pub fn from_requirements(req_str: u8, req_dex: u8, req_int: u8) -> Self {
        if req_str == 0 && req_dex == 0 && req_int == 0 {
            return GemAttribute::Neutral;
        }
        if req_str >= req_dex && req_str >= req_int {
            GemAttribute::Str
        } else if req_dex >= req_int {
            GemAttribute::Dex
        } else {
            GemAttribute::Int
        }
    }
}

/// Summary counts of gem primary attributes across a level bracket's active,
/// support, and spirit gems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GemAttributeCounts {
    pub str_count: usize,
    pub dex_count: usize,
    pub int_count: usize,
    pub neutral_count: usize,
}

impl GemAttributeCounts {
    pub fn total(self) -> usize {
        self.str_count + self.dex_count + self.int_count + self.neutral_count
    }

    fn record(&mut self, attr: GemAttribute) {
        match attr {
            GemAttribute::Str => self.str_count += 1,
            GemAttribute::Dex => self.dex_count += 1,
            GemAttribute::Int => self.int_count += 1,
            GemAttribute::Neutral => self.neutral_count += 1,
        }
    }
}

/// One entry in the embedded PoE 2 `1.0` gem catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GemCatalogEntry {
    pub name: String,
    pub base_type: String,
    pub variant_id: String,
    pub granted_effect_id: String,
    pub game_id: String,
    pub req_str: u8,
    pub req_dex: u8,
    pub req_int: u8,
    pub is_support: bool,
}

impl GemCatalogEntry {
    pub fn attribute(&self) -> GemAttribute {
        GemAttribute::from_requirements(self.req_str, self.req_dex, self.req_int)
    }
}

/// In-memory lookup table for all PoE 2 `1.0` gems.
#[derive(Debug)]
pub struct GemCatalog {
    pub tree_version: String,
    pub upstream_commit: String,
    pub upstream_sha256: String,
    pub entries: Vec<GemCatalogEntry>,
    by_exact_key: HashMap<String, usize>,
    by_stripped_roman: HashMap<String, usize>,
}

#[derive(Deserialize)]
struct CompactGemPayload {
    #[allow(dead_code)]
    schema: u32,
    tree_version: String,
    upstream_commit: String,
    upstream_sha256: String,
    gems: Vec<CompactGemRow>,
}

#[derive(Deserialize)]
struct CompactGemRow(
    String, // name
    String, // base_type
    String, // variant_id
    String, // granted_effect_id
    String, // game_id
    u8,     // req_str
    u8,     // req_dex
    u8,     // req_int
    u8,     // is_support
);

impl GemCatalog {
    fn from_gzip_bytes(bytes: &[u8]) -> Self {
        let decoder = GzDecoder::new(bytes);
        let payload: CompactGemPayload =
            serde_json::from_reader(decoder).expect("embedded gems_1_0.json.gz must be valid JSON");

        let mut entries = Vec::with_capacity(payload.gems.len());
        let mut by_exact_key: HashMap<String, usize> =
            HashMap::with_capacity(payload.gems.len() * 4);
        let mut by_stripped_roman: HashMap<String, usize> =
            HashMap::with_capacity(payload.gems.len());

        for row in payload.gems {
            let idx = entries.len();
            let entry = GemCatalogEntry {
                name: row.0,
                base_type: row.1,
                variant_id: row.2,
                granted_effect_id: row.3,
                game_id: row.4,
                req_str: row.5,
                req_dex: row.6,
                req_int: row.7,
                is_support: row.8 != 0,
            };

            // Primary display name always wins on exact lookup.
            let name_lower = entry.name.to_ascii_lowercase();
            by_exact_key.insert(name_lower.clone(), idx);
            let stripped = strip_roman_tier_suffix(&name_lower);
            if stripped != name_lower {
                by_stripped_roman.entry(stripped.to_string()).or_insert(idx);
            }

            if !entry.base_type.is_empty() {
                by_exact_key
                    .entry(entry.base_type.to_ascii_lowercase())
                    .or_insert(idx);
            }
            if !entry.variant_id.is_empty() {
                by_exact_key
                    .entry(entry.variant_id.to_ascii_lowercase())
                    .or_insert(idx);
            }
            if !entry.granted_effect_id.is_empty() {
                by_exact_key
                    .entry(entry.granted_effect_id.to_ascii_lowercase())
                    .or_insert(idx);
            }
            if !entry.game_id.is_empty() {
                let gid_lower = entry.game_id.to_ascii_lowercase();
                if let Some(tail) = gid_lower.rsplit('/').next()
                    && !tail.is_empty()
                {
                    by_exact_key.entry(tail.to_string()).or_insert(idx);
                }
                by_exact_key.entry(gid_lower).or_insert(idx);
            }

            entries.push(entry);
        }

        Self {
            tree_version: payload.tree_version,
            upstream_commit: payload.upstream_commit,
            upstream_sha256: payload.upstream_sha256,
            entries,
            by_exact_key,
            by_stripped_roman,
        }
    }

    /// Resolves a gem by display name (including Roman numeral tiers like
    /// `"Rapid Attacks I"` or parenthetical tags like `"Tame Beast (Companion)"`)
    /// or internal ID (`variantId`, `grantedEffectId`, `gameId`).
    pub fn lookup(&self, name_or_id: &str) -> Option<&GemCatalogEntry> {
        let trimmed = name_or_id.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();

        if let Some(&idx) = self.by_exact_key.get(&lower) {
            return self.entries.get(idx);
        }

        // Strip trailing parenthetical annotation (e.g. "Tame Beast (Companion)" -> "Tame Beast").
        let no_paren = strip_trailing_parenthetical(&lower);
        if no_paren != lower
            && let Some(&idx) = self.by_exact_key.get(no_paren)
        {
            return self.entries.get(idx);
        }

        // Strip trailing " support" if present.
        let no_support = no_paren.strip_suffix(" support").unwrap_or(no_paren).trim();
        if no_support != no_paren
            && let Some(&idx) = self.by_exact_key.get(no_support)
        {
            return self.entries.get(idx);
        }

        // Strip Roman numeral tier suffix (I..V) and check exact or stripped-tier index.
        let no_roman = strip_roman_tier_suffix(no_support);
        if let Some(&idx) = self
            .by_exact_key
            .get(no_roman)
            .or_else(|| self.by_stripped_roman.get(no_roman))
        {
            return self.entries.get(idx);
        }

        // Check basename after '/' for full Metadata paths.
        if let Some(tail) = lower.rsplit('/').next()
            && tail != lower
            && let Some(&idx) = self.by_exact_key.get(tail)
        {
            return self.entries.get(idx);
        }

        None
    }
}

fn strip_trailing_parenthetical(s: &str) -> &str {
    let trimmed = s.trim_end();
    if let Some(without_close) = trimmed.strip_suffix(')')
        && let Some((head, _)) = without_close.rsplit_once('(')
    {
        return head.trim_end();
    }
    trimmed
}

fn strip_roman_tier_suffix(s: &str) -> &str {
    let trimmed = s.trim_end();
    for suffix in [" v", " iv", " iii", " ii", " i"] {
        if let Some(head) = trimmed.strip_suffix(suffix) {
            return head.trim_end();
        }
    }
    trimmed
}

/// Returns the lazily decoded static PoE 2 `1.0` gem catalog (`1,249` entries).
pub fn load_embedded_gem_catalog() -> &'static GemCatalog {
    static CATALOG: OnceLock<GemCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| GemCatalog::from_gzip_bytes(EMBEDDED_GEMS_1_0_GZ))
}

/// Resolves the primary PoE 2 attribute color (`Str`, `Dex`, `Int`, `Neutral`)
/// for a gem display name or internal ID.
pub fn gem_attribute(name_or_id: &str) -> GemAttribute {
    load_embedded_gem_catalog()
        .lookup(name_or_id)
        .map(GemCatalogEntry::attribute)
        .unwrap_or(GemAttribute::Neutral)
}

/// Returns the `(req_str, req_dex, req_int)` weights for a gem, if known.
pub fn lookup_gem_requirements(name_or_id: &str) -> Option<(u8, u8, u8)> {
    load_embedded_gem_catalog()
        .lookup(name_or_id)
        .map(|e| (e.req_str, e.req_dex, e.req_int))
}

/// Counts primary gem attributes (`STR`, `DEX`, `INT`, `NEUTRAL`) across all
/// active skill gems, support gems, and spirit gems in `bracket`.
pub fn count_bracket_gem_attributes(bracket: &LevelBracket) -> GemAttributeCounts {
    let mut counts = GemAttributeCounts::default();
    for link in &bracket.skill_links {
        counts.record(gem_attribute(&link.primary_gem));
        for sup in &link.support_gems {
            counts.record(gem_attribute(sup));
        }
    }
    if !bracket.spirit_gem_entries.is_empty() {
        for entry in &bracket.spirit_gem_entries {
            counts.record(gem_attribute(&entry.name));
            for sup in &entry.support_gems {
                counts.record(gem_attribute(sup));
            }
        }
    } else {
        for sp in &bracket.spirit_gems {
            counts.record(gem_attribute(sp));
        }
    }
    counts
}

/// PoE 2 `1.0` active/spirit gem character-level upper-bound attribute requirement
/// matching `PathOfBuilding-PoE2` `CalcTools.lua` (`calcLib.getGemStatRequirement`):
/// `floor((5 + (L - 3) * 1.7) * (weight / 100)^0.9 + 0.5) + 4`, returning `0` when
/// `weight == 0` or the computed value is `< 8`.
///
/// Golden vectors (`01-Spec.md`):
/// - `weight = 100`: `L1=0, L3=9, L6=14, L12=24, L14=28, L22=41, L65=114`
/// - `weight = 50`:  `L14=17, L65=63`
pub fn active_gem_stat_requirement(level: u8, weight: u8) -> u16 {
    if weight == 0 {
        return 0;
    }
    let scaled = (5.0 + (f64::from(level) - 3.0) * 1.7) * (f64::from(weight) / 100.0).powf(0.9);
    let req = (scaled + 0.5).floor() + 4.0;
    if req < 8.0 {
        0
    } else {
        req.clamp(0.0, f64::from(u16::MAX)) as u16
    }
}

/// Evaluates a single gem's `(str, dex, int)` floor contribution at `level`.
///
/// Returns `None` when `name_or_id` is absent from the embedded PoE 2 `1.0` gem
/// catalog so callers flag it explicitly as `Unknown` rather than silently `0`.
pub fn evaluate_single_gem_floor(
    name_or_id: &str,
    level: u8,
    as_support: bool,
) -> Option<(u16, u16, u16)> {
    let entry = load_embedded_gem_catalog().lookup(name_or_id)?;
    if as_support || entry.is_support {
        Some((
            if entry.req_str > 0 { 5 } else { 0 },
            if entry.req_dex > 0 { 5 } else { 0 },
            if entry.req_int > 0 { 5 } else { 0 },
        ))
    } else {
        Some((
            active_gem_stat_requirement(level, entry.req_str),
            active_gem_stat_requirement(level, entry.req_dex),
            active_gem_stat_requirement(level, entry.req_int),
        ))
    }
}

/// Deterministic **Gem Attribute Floor** evaluation for one [`LevelBracket`]
/// at a specific character `level` (`01-Spec.md` `F3`).
///
/// - Support gems contribute exact `+5` per socketed support of each nonzero color.
/// - Active and spirit gems contribute character-level upper bounds via
///   [`active_gem_stat_requirement`].
/// - Per-attribute floor = `max(support_total, max_active_and_spirit_req)`.
/// - Unrecognized gems are recorded explicitly in `unknown_gems` (never silently `0`).
/// - `% increased Attributes` and `reduced Attribute Requirements` are excluded
///   (covered by additive manual offsets).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GemFloorTotals {
    pub evaluated_level: u8,
    pub str_req: u16,
    pub dex_req: u16,
    pub int_req: u16,
    pub support_str: u16,
    pub support_dex: u16,
    pub support_int: u16,
    pub support_str_count: usize,
    pub support_dex_count: usize,
    pub support_int_count: usize,
    pub active_str: u16,
    pub active_dex: u16,
    pub active_int: u16,
    pub str_driver: Option<String>,
    pub dex_driver: Option<String>,
    pub int_driver: Option<String>,
    pub unknown_gems: Vec<String>,
}

impl GemFloorTotals {
    pub fn has_unknown_gems(&self) -> bool {
        !self.unknown_gems.is_empty()
    }
}

/// Current and next-stage **Gem Attribute Floor** lookahead (`01-Spec.md` `F3`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GemFloorLookahead {
    pub now: GemFloorTotals,
    pub next: Option<GemFloorTotals>,
    pub next_stage_peak: Option<GemFloorTotals>,
    pub next_stage_label: Option<String>,
}

fn push_unique_unknown(unknown: &mut Vec<String>, name: &str) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return;
    }
    if !unknown.iter().any(|u| u.eq_ignore_ascii_case(trimmed)) {
        unknown.push(trimmed.to_string());
    }
}

/// Evaluates the exact [`GemFloorTotals`] for `bracket` at character `level`.
pub fn evaluate_bracket_gem_floor(bracket: &LevelBracket, level: u8) -> GemFloorTotals {
    let catalog = load_embedded_gem_catalog();
    let eval_level = level.max(1);
    let mut out = GemFloorTotals {
        evaluated_level: eval_level,
        ..GemFloorTotals::default()
    };

    let mut active_str_driver: Option<String> = None;
    let mut active_dex_driver: Option<String> = None;
    let mut active_int_driver: Option<String> = None;

    let mut record_active_or_spirit = |raw_name: &str, out: &mut GemFloorTotals| {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(entry) = catalog.lookup(trimmed) else {
            push_unique_unknown(&mut out.unknown_gems, trimmed);
            return;
        };
        let s = active_gem_stat_requirement(eval_level, entry.req_str);
        let d = active_gem_stat_requirement(eval_level, entry.req_dex);
        let i = active_gem_stat_requirement(eval_level, entry.req_int);
        if s > out.active_str {
            out.active_str = s;
            active_str_driver = Some(format!("{} (Lv {})", entry.name, eval_level));
        }
        if d > out.active_dex {
            out.active_dex = d;
            active_dex_driver = Some(format!("{} (Lv {})", entry.name, eval_level));
        }
        if i > out.active_int {
            out.active_int = i;
            active_int_driver = Some(format!("{} (Lv {})", entry.name, eval_level));
        }
    };

    let record_support = |raw_name: &str, out: &mut GemFloorTotals| {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(entry) = catalog.lookup(trimmed) else {
            push_unique_unknown(&mut out.unknown_gems, trimmed);
            return;
        };
        if entry.req_str > 0 {
            out.support_str_count += 1;
            out.support_str = out.support_str.saturating_add(5);
        }
        if entry.req_dex > 0 {
            out.support_dex_count += 1;
            out.support_dex = out.support_dex.saturating_add(5);
        }
        if entry.req_int > 0 {
            out.support_int_count += 1;
            out.support_int = out.support_int.saturating_add(5);
        }
    };

    for link in &bracket.skill_links {
        record_active_or_spirit(&link.primary_gem, &mut out);
        for sup in &link.support_gems {
            record_support(sup, &mut out);
        }
    }
    if !bracket.spirit_gem_entries.is_empty() {
        for entry in &bracket.spirit_gem_entries {
            record_active_or_spirit(&entry.name, &mut out);
            for sup in &entry.support_gems {
                record_support(sup, &mut out);
            }
        }
    } else {
        for sp in &bracket.spirit_gems {
            record_active_or_spirit(sp, &mut out);
        }
    }

    out.str_req = out.support_str.max(out.active_str);
    out.dex_req = out.support_dex.max(out.active_dex);
    out.int_req = out.support_int.max(out.active_int);

    if out.str_req > 0 {
        out.str_driver = if out.support_str >= out.active_str && out.support_str > 0 {
            Some(format!(
                "{} Red support(s) (+{})",
                out.support_str_count, out.support_str
            ))
        } else {
            active_str_driver
        };
    }
    if out.dex_req > 0 {
        out.dex_driver = if out.support_dex >= out.active_dex && out.support_dex > 0 {
            Some(format!(
                "{} Green support(s) (+{})",
                out.support_dex_count, out.support_dex
            ))
        } else {
            active_dex_driver
        };
    }
    if out.int_req > 0 {
        out.int_driver = if out.support_int >= out.active_int && out.support_int > 0 {
            Some(format!(
                "{} Blue support(s) (+{})",
                out.support_int_count, out.support_int
            ))
        } else {
            active_int_driver
        };
    }

    out
}

/// Evaluates **Now** (clamped into viewed stage `[min_level, max_level]`) and
/// **Next** (next stage entry `next.min_level`, plus hover peak at `next.max_level`)
/// Gem Attribute Floors for `pack` at `stage_idx`.
pub fn evaluate_stage_gem_lookahead(
    pack: &BuildPack,
    stage_idx: usize,
    effective_level: u8,
) -> GemFloorLookahead {
    let Some(stage) = pack.brackets.get(stage_idx) else {
        return GemFloorLookahead::default();
    };
    let stage_lo = stage.min_level.max(1);
    let stage_hi = stage.max_level.max(stage_lo);
    let now_level = effective_level.clamp(stage_lo, stage_hi);
    let now = evaluate_bracket_gem_floor(stage, now_level);

    let (next, next_stage_peak, next_stage_label) =
        if let Some(next_stage) = pack.brackets.get(stage_idx + 1) {
            let next_lo = next_stage.min_level.max(1);
            let next_hi = next_stage.max_level.max(next_lo);
            let label = format!("Lv {next_lo}-{next_hi} · {}", next_stage.act_hint);
            (
                Some(evaluate_bracket_gem_floor(next_stage, next_lo)),
                Some(evaluate_bracket_gem_floor(next_stage, next_hi)),
                Some(label),
            )
        } else {
            (None, None, None)
        };

    GemFloorLookahead {
        now,
        next,
        next_stage_peak,
        next_stage_label,
    }
}

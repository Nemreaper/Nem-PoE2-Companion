//! Embedded PoE 2 `1.0` gem attribute catalog (`Str` / `Dex` / `Int` / `Neutral`)
//! built deterministically from pinned upstream `PathOfBuilding-PoE2` `src/Data/Gems.lua`
//! via `Scripts/Build-Gem-Catalog.py`.

use std::collections::HashMap;
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use serde::Deserialize;

use crate::model::LevelBracket;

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

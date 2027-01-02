use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::gear_paste::{EquippedItem, EquippedSlot, ItemRarity};

/// Schema version for plan-only Build Loadout JSON share envelopes (`v0.5.0`).
pub const BUILD_LOADOUT_SCHEMA_VERSION: u32 = 1;

/// Canonical format identifier for plan-only Build Loadout JSON share envelopes (`v0.5.0`).
pub const BUILD_LOADOUT_FORMAT: &str = "nem-poe2-build-loadout";

/// Hard upper bound (`2 MiB`) on raw Build Loadout JSON share payloads (`v0.5.0`).
pub const MAX_BUILD_LOADOUT_JSON_BYTES: usize = 2 * 1024 * 1024;

/// Explicit Strength, Dexterity, or Intelligence choice for selectable `+5 Attribute`
/// passive nodes (`ADR-0006`) and non-counted guide hover hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AttributeChoice {
    Str,
    Dex,
    Int,
}

impl AttributeChoice {
    pub const ALL: [AttributeChoice; 3] = [
        AttributeChoice::Str,
        AttributeChoice::Dex,
        AttributeChoice::Int,
    ];

    /// Single-letter canvas badge (`S`, `D`, `I`).
    pub fn short_letter(self) -> &'static str {
        match self {
            AttributeChoice::Str => "S",
            AttributeChoice::Dex => "D",
            AttributeChoice::Int => "I",
        }
    }

    /// Three-letter code (`STR`, `DEX`, `INT`).
    pub fn short_code(self) -> &'static str {
        match self {
            AttributeChoice::Str => "STR",
            AttributeChoice::Dex => "DEX",
            AttributeChoice::Int => "INT",
        }
    }

    /// Full display name (`Strength`, `Dexterity`, `Intelligence`).
    pub fn display_name(self) -> &'static str {
        match self {
            AttributeChoice::Str => "Strength",
            AttributeChoice::Dex => "Dexterity",
            AttributeChoice::Int => "Intelligence",
        }
    }
}

/// Last observed PoE 2 `[Item Filter]` reload result from `Client.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterReloadStatus {
    pub filter_name: String,
    pub succeeded: bool,
    pub is_online: bool,
}

fn default_player_level() -> u8 {
    1
}

/// Live local character & zone status parsed strictly read-only from `Client.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerStatus {
    pub character_name: Option<String>,
    pub class_name: Option<String>,
    #[serde(default = "default_player_level")]
    pub level: u8,
    pub zone_id: Option<String>,
    pub friendly_zone: Option<String>,
    pub area_level: Option<u8>,
    pub build_id: Option<String>,
    pub build_name: Option<String>,
    pub filter_last_reloaded: Option<FilterReloadStatus>,
    pub updated_at_ms: u64,
}

impl Default for PlayerStatus {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerStatus {
    pub fn new() -> Self {
        Self {
            character_name: None,
            class_name: None,
            level: 1,
            zone_id: None,
            friendly_zone: None,
            area_level: None,
            build_id: None,
            build_name: None,
            filter_last_reloaded: None,
            updated_at_ms: 0,
        }
    }
}

/// Canonical 9-slot PoE 2 leveling gear taxonomy (`D4A`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GearSlot {
    Weapon,
    Offhand,
    Helmet,
    BodyArmour,
    Gloves,
    Boots,
    Amulet,
    Rings,
    Belt,
}

impl GearSlot {
    /// Canonical 9-slot display order.
    pub const ALL: [GearSlot; 9] = [
        GearSlot::Weapon,
        GearSlot::Offhand,
        GearSlot::Helmet,
        GearSlot::BodyArmour,
        GearSlot::Gloves,
        GearSlot::Boots,
        GearSlot::Amulet,
        GearSlot::Rings,
        GearSlot::Belt,
    ];

    /// Human-readable UI label for this gear slot.
    pub fn display_name(self) -> &'static str {
        match self {
            GearSlot::Weapon => "Weapon",
            GearSlot::Offhand => "Off Hand",
            GearSlot::Helmet => "Helmet",
            GearSlot::BodyArmour => "Body Armour",
            GearSlot::Gloves => "Gloves",
            GearSlot::Boots => "Boots",
            GearSlot::Amulet => "Amulet",
            GearSlot::Rings => "Rings",
            GearSlot::Belt => "Belt",
        }
    }
}

/// Ranked leveling stat priorities for one [`GearSlot`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GearSlotPriority {
    pub slot: GearSlot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_implicit_advice: Option<String>,
    #[serde(default)]
    pub ranked_stats: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leveling_unique: Option<String>,
}

/// Structured Spirit reservation gem entry for a level bracket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiritGemEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spirit_cost: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub support_gems: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Passive-tree jewel item socketed into a jewel socket `skill_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassiveJewel {
    pub name: String,
    pub base_type: String,
    pub rarity: ItemRarity,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implicit_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<String>,
}

/// One cumulative passive tree snapshot step inside a [`BuildPack`] (`V2-F6`).
///
/// `nodes` stores the **full cumulative snapshot** of allocated PoE 2 `1.0`
/// passive `skill_id`s at this step (not a delta).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassiveTreeStep {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_level: Option<u8>,
    #[serde(default)]
    pub nodes: Vec<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub weapon_set_nodes: BTreeMap<u8, Vec<u32>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub socketed_jewels: BTreeMap<u32, PassiveJewel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One primary skill gem paired with its bracket-appropriate support gems.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillLink {
    pub primary_gem: String,
    pub support_gems: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_tag: Option<String>,
    /// Optional PoE 2 weapon set assignment (`1` or `2`, imported from Maxroll `weaponSet`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_set: Option<u8>,
}

/// Ordered passive-tree goal inside a level bracket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassiveMilestone {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub passive_ids: Vec<u32>,
    #[serde(default)]
    pub allocated: bool,
}

/// Contiguous character-level range inside a [`BuildPack`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelBracket {
    pub id: String,
    pub min_level: u8,
    pub max_level: u8,
    pub act_hint: String,
    pub skill_links: Vec<SkillLink>,
    pub spirit_gems: Vec<String>,
    pub passive_priority: Vec<PassiveMilestone>,
    pub vendor_regex: String,
    pub weapon_bases: Vec<String>,
    pub gear_stats: Vec<String>,
    pub notes: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gear_priorities: Vec<GearSlotPriority>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spirit_gem_entries: Vec<SpiritGemEntry>,
    /// Full cumulative snapshot of allocated PoE 2 `1.0` passive `skill_id`s
    /// for this bracket (`V2-F6`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passive_node_ids: Vec<u32>,
    /// Optional 17-slot PoB2 reference gear parsed from this stage's matched
    /// `<ItemSet>` (`v0.5.0`), stored strictly separate from live equipped gear.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pob2_reference_gear: BTreeMap<EquippedSlot, EquippedItem>,
    /// Optional structured guide coaching sections imported from Maxroll
    /// (`skills`, `equipment`, `passives`, `ascendancy`, `skillPriority`, `rotations`, `gemOrder`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_sections: BTreeMap<String, String>,
    /// Raw pre-filter 1-based XML ordinal of the matched `<Spec>` under `<Tree>`
    /// (populated by PoB2 share-code imports; `None` elsewhere) (`V060`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pob2_spec_ordinal: Option<u32>,
    /// Matched `<SkillSet>` numeric `id` attribute (or 1-based ordinal fallback)
    /// (populated by PoB2 share-code imports; `None` elsewhere) (`V060`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pob2_skill_set_id: Option<u32>,
}

/// Per-build PoE 2 armor defense archetype used to scope Trade2 queries on core
/// armour slots (`Helmet`, `Body Armour`, `Gloves`, `Boots`) (`v0.5.6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmorDefenseArchetype {
    Armour,
    Evasion,
    EnergyShield,
    EvasionEnergyShield,
    ArmourEvasion,
    ArmourEnergyShield,
    Any,
}

impl ArmorDefenseArchetype {
    /// All 7 archetypes in canonical UI order: 3 Pure, 3 Hybrid, then Unrestricted.
    pub const ALL: [ArmorDefenseArchetype; 7] = [
        ArmorDefenseArchetype::Armour,
        ArmorDefenseArchetype::Evasion,
        ArmorDefenseArchetype::EnergyShield,
        ArmorDefenseArchetype::EvasionEnergyShield,
        ArmorDefenseArchetype::ArmourEvasion,
        ArmorDefenseArchetype::ArmourEnergyShield,
        ArmorDefenseArchetype::Any,
    ];

    pub fn display_label(self) -> &'static str {
        match self {
            ArmorDefenseArchetype::Armour => "Armour (STR)",
            ArmorDefenseArchetype::Evasion => "Evasion (DEX)",
            ArmorDefenseArchetype::EnergyShield => "Energy Shield (INT)",
            ArmorDefenseArchetype::EvasionEnergyShield => "Evasion + Energy Shield (DEX/INT)",
            ArmorDefenseArchetype::ArmourEvasion => "Armour + Evasion (STR/DEX)",
            ArmorDefenseArchetype::ArmourEnergyShield => "Armour + Energy Shield (STR/INT)",
            ArmorDefenseArchetype::Any => "Any (No Defense Filter)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ArmorDefenseArchetype::Armour => "AR",
            ArmorDefenseArchetype::Evasion => "EV",
            ArmorDefenseArchetype::EnergyShield => "ES",
            ArmorDefenseArchetype::EvasionEnergyShield => "EV + ES",
            ArmorDefenseArchetype::ArmourEvasion => "AR + EV",
            ArmorDefenseArchetype::ArmourEnergyShield => "AR + ES",
            ArmorDefenseArchetype::Any => "Any",
        }
    }
}

/// Derives the class-themed smart default [`ArmorDefenseArchetype`] directly from
/// [`crate::character_stats::class_base_attributes`] so all 12 PoE 2 `1.0` classes
/// and 27 ascendancies share one single source of truth.
pub fn default_armor_defense_archetype_for_class(
    class_or_ascendancy: &str,
) -> ArmorDefenseArchetype {
    match crate::character_stats::class_base_attributes(class_or_ascendancy) {
        (15, 7, 7) => ArmorDefenseArchetype::Armour,
        (7, 15, 7) => ArmorDefenseArchetype::Evasion,
        (7, 7, 15) => ArmorDefenseArchetype::EnergyShield,
        (11, 11, 7) => ArmorDefenseArchetype::ArmourEvasion,
        (11, 7, 11) => ArmorDefenseArchetype::ArmourEnergyShield,
        (7, 11, 11) => ArmorDefenseArchetype::EvasionEnergyShield,
        _ => ArmorDefenseArchetype::Any,
    }
}

/// Resolves the class-themed smart default [`ArmorDefenseArchetype`] for `pack`:
/// checks `pack.ascendancy` first (if it maps to a non-`Any` archetype), then scans
/// `pack.accepted_class_names` in order for the first non-`Any` match, otherwise `Any`.
pub fn default_armor_defense_archetype_for_build(pack: &BuildPack) -> ArmorDefenseArchetype {
    if let Some(asc) = pack.ascendancy.as_deref() {
        let arch = default_armor_defense_archetype_for_class(asc);
        if arch != ArmorDefenseArchetype::Any {
            return arch;
        }
    }
    for cls in &pack.accepted_class_names {
        let arch = default_armor_defense_archetype_for_class(cls);
        if arch != ArmorDefenseArchetype::Any {
            return arch;
        }
    }
    ArmorDefenseArchetype::Any
}

/// Returns the active [`ArmorDefenseArchetype`] for `pack`, honoring any explicit
/// per-build override (including `Some(ArmorDefenseArchetype::Any)`) and otherwise
/// falling back to [`default_armor_defense_archetype_for_build`].
pub fn effective_armor_defense_archetype(pack: &BuildPack) -> ArmorDefenseArchetype {
    pack.armor_defense_archetype
        .unwrap_or_else(|| default_armor_defense_archetype_for_build(pack))
}

/// Provenance of a [`BuildPack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildSource {
    BundledPreset,
    GggBuildJson,
    Pob2ShareCode,
    MaxrollUrl,
    CustomJson,
}

/// Canonical leveling guide pack for one character archetype.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildPack {
    pub id: String,
    pub name: String,
    pub author: String,
    pub source: BuildSource,
    pub accepted_class_names: Vec<String>,
    #[serde(default)]
    pub character_name: Option<String>,
    pub brackets: Vec<LevelBracket>,
    /// Verbatim official GGG `.build` JSON document retained for lossless
    /// re-export (populated only by `BuildImportInput::GggBuildJson`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_ggg_doc: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ascendancy: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tree_steps: Vec<PassiveTreeStep>,
    /// Preserves a user's custom inline rename across bundled preset refreshes (`v0.3.0`).
    #[serde(default)]
    pub user_renamed: bool,
    /// Marks a bundled starter as user-modified so future starter refreshes
    /// skip overwriting user edits (`v0.5.0`).
    #[serde(default)]
    pub user_modified: bool,
    /// Optional recommended Campaign Quest Choices keyed by stable Choice ID
    /// (`venom_crypts`, `tribal_medicine`, `tawhoa_test`, `tasalio_test`,
    /// `ngamahu_test`, `goddess_of_justice`) (`v0.5.0`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub recommended_quest_choices: BTreeMap<String, String>,
    /// Optional non-counted hover-only attribute recommendations keyed by
    /// passive `skill_id` (`ADR-0006`, parsed from `.build` RGB markup).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub recommended_attribute_hints: BTreeMap<u32, AttributeChoice>,
    /// Optional initial default active Progression Stage index (populated by
    /// multi-`<SkillSet>` PoB2 imports from `activeSkillSet`, `v0.5.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_active_stage_idx: Option<usize>,
    /// Optional guide-level structured prose imported from Maxroll
    /// (`intro`, `summary`, `faqs`, `changelog`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub guide_notes: BTreeMap<String, String>,
    /// Optional loot filter links imported from Maxroll (`name: url`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loot_filter_links: Vec<String>,
    /// Optional per-build Armor Defense Archetype override for Trade2 core armour
    /// queries (`v0.5.6`). `None` uses the class smart default; `Some(Any)`
    /// explicitly suppresses the class default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub armor_defense_archetype: Option<ArmorDefenseArchetype>,
    /// Sanitized gzip+base64 native PoB2 XML (`<Import>` elements stripped,
    /// `<= 512 KiB` compressed / `<= 4 MiB` decompressed, zero `Event::DocType`) (`V060`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_pob2_xml_b64_gz: Option<String>,
}

/// Errors returned while validating or decoding a plan-only Build Loadout JSON share file.
#[derive(Debug, Error)]
pub enum BuildLoadoutJsonError {
    #[error("build loadout JSON exceeds 2 MiB limit ({bytes} bytes; max {max} bytes)")]
    TooLarge { bytes: usize, max: usize },
    #[error("invalid build loadout JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
    #[error("unsupported build loadout schema_version {found} (expected {expected})")]
    UnsupportedSchemaVersion { found: u32, expected: u32 },
    #[error("unexpected build loadout format '{found}' (expected '{expected}')")]
    InvalidFormat {
        found: String,
        expected: &'static str,
    },
    #[error("build loadout pack has an empty name or no stages")]
    InvalidPack(&'static str),
}

/// Versioned, plan-only Build Loadout JSON share envelope (`v0.5.0`).
///
/// Strictly forbids duplicate top-level envelope keys via `#[serde(deny_unknown_fields)]`:
/// `recommended_quest_choices` and `recommended_attribute_hints` live strictly inside `pack`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildLoadoutEnvelope {
    pub schema_version: u32,
    pub format: String,
    pub exported_at_ms: u64,
    pub pack: BuildPack,
}

/// Serializes `pack` as a plan-only [`BuildLoadoutEnvelope`] JSON string,
/// stripping personal character bindings while retaining stage plans,
/// `recommended_quest_choices`, `recommended_attribute_hints`, and per-stage
/// `pob2_reference_gear` strictly inside `pack`.
pub fn export_build_loadout_json(
    pack: &BuildPack,
    exported_at_ms: u64,
) -> Result<String, BuildLoadoutJsonError> {
    let mut clean_pack = pack.clone();
    clean_pack.character_name = None;
    if let Some(ref b64_gz) = clean_pack.raw_pob2_xml_b64_gz {
        // Defensively decode, strip any `<Import>` elements, enforce size/DocType caps,
        // and re-encode before exporting (`V060 F13`).
        let sanitized_xml =
            crate::importers::decode_sanitized_pob2_xml_b64_gz(b64_gz).map_err(|_| {
                BuildLoadoutJsonError::InvalidPack("invalid or oversized PoB2 XML payload")
            })?;
        let reencoded = crate::importers::encode_sanitized_pob2_xml_b64_gz(&sanitized_xml)
            .map_err(|_| {
                BuildLoadoutJsonError::InvalidPack("PoB2 XML payload exceeds compressed cap")
            })?;
        clean_pack.raw_pob2_xml_b64_gz = Some(reencoded);
    }
    let envelope = BuildLoadoutEnvelope {
        schema_version: BUILD_LOADOUT_SCHEMA_VERSION,
        format: BUILD_LOADOUT_FORMAT.to_string(),
        exported_at_ms,
        pack: clean_pack,
    };
    let json = serde_json::to_string_pretty(&envelope)?;
    if json.len() > MAX_BUILD_LOADOUT_JSON_BYTES {
        return Err(BuildLoadoutJsonError::TooLarge {
            bytes: json.len(),
            max: MAX_BUILD_LOADOUT_JSON_BYTES,
        });
    }
    Ok(json)
}

/// Strictly validates and parses a plan-only [`BuildLoadoutEnvelope`] payload
/// (`<= 2 MiB`), forcing `BuildSource::CustomJson`, `user_modified = true`,
/// and clearing any personal `character_name`.
pub fn parse_build_loadout_json(raw: &[u8]) -> Result<BuildLoadoutEnvelope, BuildLoadoutJsonError> {
    if raw.len() > MAX_BUILD_LOADOUT_JSON_BYTES {
        return Err(BuildLoadoutJsonError::TooLarge {
            bytes: raw.len(),
            max: MAX_BUILD_LOADOUT_JSON_BYTES,
        });
    }
    let mut envelope: BuildLoadoutEnvelope = serde_json::from_slice(raw)?;
    if envelope.schema_version != BUILD_LOADOUT_SCHEMA_VERSION {
        return Err(BuildLoadoutJsonError::UnsupportedSchemaVersion {
            found: envelope.schema_version,
            expected: BUILD_LOADOUT_SCHEMA_VERSION,
        });
    }
    if envelope.format != BUILD_LOADOUT_FORMAT {
        return Err(BuildLoadoutJsonError::InvalidFormat {
            found: envelope.format,
            expected: BUILD_LOADOUT_FORMAT,
        });
    }
    if envelope.pack.name.trim().is_empty() {
        return Err(BuildLoadoutJsonError::InvalidPack("pack name is empty"));
    }
    if envelope.pack.brackets.is_empty() {
        return Err(BuildLoadoutJsonError::InvalidPack(
            "pack must contain at least one progression stage",
        ));
    }
    if let Some(ref b64_gz) = envelope.pack.raw_pob2_xml_b64_gz {
        let sanitized_xml =
            crate::importers::decode_sanitized_pob2_xml_b64_gz(b64_gz).map_err(|_| {
                BuildLoadoutJsonError::InvalidPack(
                    "invalid, forbidden, or oversized PoB2 XML payload",
                )
            })?;
        let reencoded = crate::importers::encode_sanitized_pob2_xml_b64_gz(&sanitized_xml)
            .map_err(|_| {
                BuildLoadoutJsonError::InvalidPack("PoB2 XML payload exceeds compressed cap")
            })?;
        envelope.pack.raw_pob2_xml_b64_gz = Some(reencoded);
    }
    envelope.pack.source = BuildSource::CustomJson;
    envelope.pack.user_modified = true;
    envelope.pack.character_name = None;
    Ok(envelope)
}

impl BuildPack {
    /// Returns the index of the bracket covering `level`, clamping to the
    /// first or last bracket if `level` falls outside the defined bounds.
    pub fn bracket_index_for_level(&self, level: u8) -> Option<usize> {
        if self.brackets.is_empty() {
            return None;
        }
        if let Some(idx) = self
            .brackets
            .iter()
            .position(|b| level >= b.min_level && level <= b.max_level)
        {
            return Some(idx);
        }
        if level < self.brackets[0].min_level {
            Some(0)
        } else {
            Some(self.brackets.len() - 1)
        }
    }

    pub fn bracket_for_level(&self, level: u8) -> Option<&LevelBracket> {
        self.bracket_index_for_level(level)
            .and_then(|idx| self.brackets.get(idx))
    }

    /// Safely clamps an arbitrary bracket index into `0..self.brackets.len()`,
    /// returning `0` if the pack has no brackets.
    pub fn clamp_bracket_index(&self, idx: usize) -> usize {
        if self.brackets.is_empty() {
            0
        } else {
            idx.min(self.brackets.len() - 1)
        }
    }

    /// Case-insensitive check whether `class_name` is a base class or
    /// ascendancy accepted by this build pack (`P2-N6`).
    pub fn accepts_class(&self, class_name: &str) -> bool {
        let needle = class_name.trim();
        self.accepted_class_names
            .iter()
            .any(|accepted| accepted.eq_ignore_ascii_case(needle))
    }

    /// Case-insensitive check whether `char_name` matches this build's bound
    /// character name.
    pub fn matches_character(&self, char_name: &str) -> bool {
        self.character_name
            .as_deref()
            .is_some_and(|bound| bound.eq_ignore_ascii_case(char_name.trim()))
    }
}

/// Static case-insensitive utility exclusion list for primary skill identification
/// (`01-Spec.md` `F5`/`N2`: movement/utility, curses, marks, offerings & secondary buffs).
pub const PRIMARY_SKILL_UTILITY_EXCLUSIONS: &[&str] = &[
    // Movement and utility
    "escape shot",
    "blink",
    "shield charge",
    "leap slam",
    "whirling slash",
    "disengage",
    "frostblink",
    // Curses
    "despair",
    "enfeeble",
    "elemental weakness",
    "flammability",
    "hypothermia",
    "conductivity",
    "temporal chains",
    "vulnerability",
    // Marks
    "sniper's mark",
    "freezing mark",
    "voltaic mark",
    "alchemist's mark",
    // Offerings, buffs, debuffs, banners, heralds, and utility/companion spirit gems
    "pain offering",
    "soul offering",
    "frost bomb",
    "barrage",
    "bloodstalker",
    "batwing brume",
    "sandblast",
    "shroud",
    "into the shadows",
    "grim bargain",
    "jagged edge",
    "mana remnants",
    "wind dancer",
    "ghost dance",
    "war banner",
    "dread banner",
    "defiance banner",
    "convalescence",
    "blasphemy",
    "warcry",
    "infernal cry",
    "seismic cry",
    "combat frenzy",
    "grim feast",
    "archmage",
    "mirage deadeye",
    "projected mirage",
    "skeletal cleric",
    "tame beast",
    "tame beast (companion)",
];

/// Returns `true` when `gem_name` is excluded by the primary-skill utility list
/// (case-insensitive exact match plus aura/herald/trigger/companion family prefixes).
pub fn is_excluded_primary_utility_skill(gem_name: &str) -> bool {
    let needle = gem_name.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }
    if PRIMARY_SKILL_UTILITY_EXCLUSIONS
        .iter()
        .any(|&ex| ex == needle)
    {
        return true;
    }
    needle.starts_with("herald of ")
        || needle.starts_with("cast on ")
        || needle.starts_with("cast when ")
        || needle.starts_with("tame beast")
        || needle.ends_with(" mark")
}

/// Selects the 0-based index of the first non-spirit, non-utility active skill inside `links`
/// in listed priority order (preserving native first-listed primary skills such as Snipe).
fn primary_active_link_index(links: &[SkillLink]) -> Option<usize> {
    for (idx, link) in links.iter().enumerate() {
        let name = link.primary_gem.trim();
        if name.is_empty() {
            continue;
        }
        if crate::importers::is_known_spirit_gem(name, None)
            || is_excluded_primary_utility_skill(name)
        {
            continue;
        }
        return Some(idx);
    }
    None
}

/// Selects the primary skill of `links`: the first active gem that is neither a
/// known spirit gem nor on [`PRIMARY_SKILL_UTILITY_EXCLUSIONS`], falling back to
/// `links[0]` (`01-Spec.md` `F5`/`N2`).
pub fn primary_skill_of_links(links: &[SkillLink]) -> Option<&str> {
    if let Some(idx) = primary_active_link_index(links) {
        return Some(links[idx].primary_gem.as_str());
    }
    links.first().map(|l| l.primary_gem.as_str())
}

/// Selects the 1-based socket-group ordinal (spanning `bracket.skill_links` followed by
/// `bracket.spirit_gem_entries`) of the stage's primary damage-dealing skill (`Blocker 1`, `N5`).
///
/// Uses listed stage priority (never support-gem count):
/// 1. First non-spirit, non-utility active damage skill in `skill_links`.
/// 2. First non-utility damaging spirit gem in `spirit_gem_entries` (e.g. `Wild Protector`
///    on minion stages whose `skill_links` contain only curses/offerings/marks).
/// 3. Falls back to group `1` if any skill or spirit entry exists.
pub fn primary_skill_group_index_of_stage(bracket: &LevelBracket) -> Option<usize> {
    if let Some(idx) = primary_active_link_index(&bracket.skill_links) {
        return Some(idx + 1);
    }
    let spirit_offset = bracket.skill_links.len();
    for (idx, spirit) in bracket.spirit_gem_entries.iter().enumerate() {
        let name = spirit.name.trim();
        if name.is_empty() || is_excluded_primary_utility_skill(name) {
            continue;
        }
        return Some(spirit_offset + idx + 1);
    }
    if !bracket.skill_links.is_empty() || !bracket.spirit_gem_entries.is_empty() {
        Some(1)
    } else {
        None
    }
}

/// Selects the primary skill of a Progression Stage (`LevelBracket`), aligned with
/// [`primary_skill_group_index_of_stage`] across both `skill_links` and `spirit_gem_entries`.
pub fn primary_skill_of_stage(bracket: &LevelBracket) -> Option<&str> {
    let group_1based = primary_skill_group_index_of_stage(bracket)?;
    let idx = group_1based - 1;
    if let Some(link) = bracket.skill_links.get(idx) {
        Some(link.primary_gem.as_str())
    } else {
        bracket
            .spirit_gem_entries
            .get(idx.saturating_sub(bracket.skill_links.len()))
            .map(|s| s.name.as_str())
    }
}

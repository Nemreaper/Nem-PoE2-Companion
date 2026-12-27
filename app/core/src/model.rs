use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Co-Op participant identity (`P2-N7`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
pub enum PlayerSlot {
    #[default]
    David,
    Dj,
}

impl PlayerSlot {
    /// Deterministic CRDT `writer_id` string for this slot.
    pub fn as_writer_id(self) -> &'static str {
        match self {
            PlayerSlot::David => "david",
            PlayerSlot::Dj => "dj",
        }
    }

    /// Human-readable default label for UI display.
    pub fn display_name(self) -> &'static str {
        match self {
            PlayerSlot::David => "Player 1",
            PlayerSlot::Dj => "Partner",
        }
    }

    /// Returns the opposite co-op slot.
    pub const fn other(self) -> Self {
        match self {
            PlayerSlot::David => PlayerSlot::Dj,
            PlayerSlot::Dj => PlayerSlot::David,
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

/// Live character & zone status shared locally and over LAN (`P2-N5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerStatus {
    pub player_slot: PlayerSlot,
    pub character_name: Option<String>,
    pub class_name: Option<String>,
    pub level: u8,
    pub zone_id: Option<String>,
    pub friendly_zone: Option<String>,
    pub area_level: Option<u8>,
    pub build_id: Option<String>,
    pub build_name: Option<String>,
    pub filter_last_reloaded: Option<FilterReloadStatus>,
    pub updated_at_ms: u64,
}

impl PlayerStatus {
    pub fn new(player_slot: PlayerSlot) -> Self {
        Self {
            player_slot,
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
            GearSlot::Offhand => "Offhand",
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

/// Ranked plain-English leveling stat priorities for one [`GearSlot`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GearSlotPriority {
    pub slot: GearSlot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_base: Option<String>,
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
}

/// Provenance of a [`BuildPack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildSource {
    BundledPreset,
    GggBuildJson,
    Pob2ShareCode,
}

/// Canonical leveling guide pack for one character archetype.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildPack {
    pub id: String,
    pub name: String,
    pub author: String,
    pub source: BuildSource,
    pub default_player_slot: PlayerSlot,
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

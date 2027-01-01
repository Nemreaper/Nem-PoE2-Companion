use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::{LevelBracket, PlayerStatus};

/// Aggregated permanent campaign bonus KPI totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusRewardSummary {
    pub weapon_set_passives: u32,
    pub max_spirit: u32,
    pub cold_res: u32,
    pub lightning_res: u32,
    pub fire_res: u32,
    pub flat_max_life: u32,
    pub percent_max_life: u32,
}

impl BonusRewardSummary {
    /// Total elemental resistance percentage across Cold, Lightning, and Fire.
    pub fn total_elemental_res(self) -> u32 {
        self.cold_res + self.lightning_res + self.fire_res
    }
}

/// Static metadata for one row of the 16-row PoE 2 `1.0` Acts 1-6 permanent
/// campaign bonus catalog (`P2-F6`, `P2-N1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BonusCatalogRow {
    pub id: &'static str,
    pub act: u8,
    pub label: &'static str,
    pub verified_zone_ids: &'static [&'static str],
    pub zone_id_verified: bool,
    pub auto_prompt_enabled: bool,
    pub reward_summary: &'static str,
    pub requires_right_click: bool,
    pub weapon_set_passives: u32,
    pub max_spirit: u32,
    pub cold_res: u32,
    pub lightning_res: u32,
    pub fire_res: u32,
    pub flat_max_life: u32,
    pub percent_max_life: u32,
}

/// Exact 16-row PoE 2 `1.0` Acts 1-6 Permanent Bonus Catalog (`01-Spec.md`).
///
/// Deterministic KPI totals:
/// - Weapon Set Passives: `24`
/// - Maximum Spirit: `100`
/// - Elemental Resists: `30` (`10` Cold, `10` Lightning, `10` Fire)
/// - Flat Max Life: `20`
/// - Percent Max Life: `5%`
///
/// Verified internal zone IDs are strictly limited to `b1 = G1_2`,
/// `b2 = G1_12`, and `b3 = G1_15` until live Acts 2-6 logs verify additional IDs.
pub const BONUS_CATALOG: [BonusCatalogRow; 16] = [
    BonusCatalogRow {
        id: "b1",
        act: 1,
        label: "Clearfell",
        verified_zone_ids: &["G1_2"],
        zone_id_verified: true,
        auto_prompt_enabled: true,
        reward_summary: "+10% Cold Resistance",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 10,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b2",
        act: 1,
        label: "Freythorn",
        verified_zone_ids: &["G1_12"],
        zone_id_verified: true,
        auto_prompt_enabled: true,
        reward_summary: "+30 Maximum Spirit",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 30,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b3",
        act: 1,
        label: "Ogham Manor",
        verified_zone_ids: &["G1_15"],
        zone_id_verified: true,
        auto_prompt_enabled: true,
        reward_summary: "+20 Maximum Life",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 20,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b4",
        act: 1,
        label: "Act 1 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 Weapon Set Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b5",
        act: 2,
        label: "Spires of Garukhan",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+10% Lightning Resistance",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 10,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b6",
        act: 2,
        label: "Valley of the Titans",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+1 Charm Slot & Relic",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b7",
        act: 2,
        label: "Act 2 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 Weapon Set Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b8",
        act: 3,
        label: "Azak Bog",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+30 Maximum Spirit",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 30,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b9",
        act: 3,
        label: "Jiquani's Machinarium",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+10% Fire Resistance",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 10,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b10",
        act: 3,
        label: "Venom Crypts",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "Permanent Venom Draught",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b11",
        act: 3,
        label: "Act 3 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 Weapon Set Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b12",
        act: 4,
        label: "Tribal Medicine / Act 4",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 Passives & Karui Lesson",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b13",
        act: 5,
        label: "Blighted Crypt",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+40 Maximum Spirit",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 40,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b14",
        act: 5,
        label: "The Cistern",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+5% Maximum Life",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 5,
    },
    BonusCatalogRow {
        id: "b15",
        act: 5,
        label: "Act 5 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 Weapon Set Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b16",
        act: 6,
        label: "Ziggurat Milestones",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 Weapon Set Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
];

/// Looks up a catalog row by its stable ID (`"b1"`..`"b16"`).
pub fn bonus_by_id(id: &str) -> Option<&'static BonusCatalogRow> {
    BONUS_CATALOG.iter().find(|row| row.id == id)
}

/// Looks up an auto-prompting row matching a verified internal PoE 2 zone ID
/// (`G1_2`, `G1_12`, `G1_15`).
pub fn bonus_for_verified_zone_id(zone_id: &str) -> Option<&'static BonusCatalogRow> {
    let needle = zone_id.trim();
    BONUS_CATALOG.iter().find(|row| {
        row.auto_prompt_enabled
            && row.zone_id_verified
            && row
                .verified_zone_ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(needle))
    })
}

/// Looks up an auto-prompting row matching a player-facing `[SCENE]` zone name.
/// Aggregate quest rows (`auto_prompt_enabled == false`) never match.
pub fn bonus_for_friendly_zone_name(zone_name: &str) -> Option<&'static BonusCatalogRow> {
    let needle = zone_name.trim();
    if needle.is_empty() {
        return None;
    }
    BONUS_CATALOG
        .iter()
        .find(|row| row.auto_prompt_enabled && row.label.eq_ignore_ascii_case(needle))
}

/// Computes the deterministic KPI sums across all 16 rows in [`BONUS_CATALOG`].
pub fn catalog_totals() -> BonusRewardSummary {
    let mut sum = BonusRewardSummary::default();
    for row in &BONUS_CATALOG {
        sum.weapon_set_passives += row.weapon_set_passives;
        sum.max_spirit += row.max_spirit;
        sum.cold_res += row.cold_res;
        sum.lightning_res += row.lightning_res;
        sum.fire_res += row.fire_res;
        sum.flat_max_life += row.flat_max_life;
        sum.percent_max_life += row.percent_max_life;
    }
    sum
}

/// Computes the claimed KPI totals for a per-build set of claimed bonus IDs (`v0.2.4`).
pub fn claimed_totals_for_ids(claimed_ids: &BTreeSet<String>) -> BonusRewardSummary {
    let mut sum = BonusRewardSummary::default();
    for row in &BONUS_CATALOG {
        if claimed_ids.contains(row.id) {
            sum.weapon_set_passives += row.weapon_set_passives;
            sum.max_spirit += row.max_spirit;
            sum.cold_res += row.cold_res;
            sum.lightning_res += row.lightning_res;
            sum.fire_res += row.fire_res;
            sum.flat_max_life += row.flat_max_life;
            sum.percent_max_life += row.percent_max_life;
        }
    }
    sum
}

/// Source used to determine the active campaign Act displayed on Tab 1's
/// Permanent Bonuses quick card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActSource {
    LiveZone,
    BracketFallback,
}

const CAMPAIGN_TOWN_ACT_TABLE: &[(&str, u8)] = &[
    ("Clearfell Encampment", 1),
    ("The Ardura Caravan", 2),
    ("Ziggurat Encampment", 3),
    ("Kingsmarch", 4),
];

/// Extracts the PoE 2 campaign Act (`1..=6`) from an internal `Client.txt`
/// `zone_id` (`G1_`..`G6_`). Non-campaign zone IDs (`Map*`, `Hideout_*`,
/// `Endgame*`, etc.) return `None`.
pub fn infer_live_act_from_zone_id(zone_id: &str) -> Option<u8> {
    let trimmed = zone_id.trim();
    let mut chars = trimmed.chars();
    if let (Some(g), Some(d), Some(u)) = (chars.next(), chars.next(), chars.next())
        && g.eq_ignore_ascii_case(&'G')
        && ('1'..='6').contains(&d)
        && u == '_'
    {
        return Some((d as u8) - b'0');
    }
    None
}

/// Returns `true` when `zone_id` is a PoE 2 campaign act zone (`G1_`..`G6_`).
pub fn is_campaign_zone_id(zone_id: &str) -> bool {
    infer_live_act_from_zone_id(zone_id).is_some()
}

/// Returns `true` when `zone_id` is a PoE 2 Hideout instance (`Hideout*`).
/// In PoE 2 `1.0`, hideouts always report `area_level = 65` regardless of the
/// visiting character's level, so hideout `area_level` must never trigger
/// Mapping resistance penalties or cross-character level proximity routing.
pub fn is_hideout_zone_id(zone_id: &str) -> bool {
    zone_id.trim().to_ascii_lowercase().starts_with("hideout")
}

/// Returns `true` when a `[SCENE]` friendly zone name is a Hideout.
pub fn is_hideout_scene_name(zone_name: &str) -> bool {
    zone_name.trim().to_ascii_lowercase().contains("hideout")
}

/// Infers the campaign Act (`1..=6`) strictly from a `[SCENE]` friendly zone name
/// (known campaign towns or catalog bonus zones).
pub fn infer_live_act_from_friendly_zone(friendly_zone: &str) -> Option<u8> {
    let trimmed = friendly_zone.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(row) = bonus_for_friendly_zone_name(trimmed) {
        return Some(row.act);
    }
    if let Some(&(_, act)) = CAMPAIGN_TOWN_ACT_TABLE
        .iter()
        .find(|&&(town, _)| town.eq_ignore_ascii_case(trimmed))
    {
        return Some(act);
    }
    None
}

/// Returns `true` when a `[SCENE]` friendly zone name unambiguously indicates
/// a non-campaign zone (hideout, endgame refuge, atlas/map, or trial) (`F3`).
pub fn is_non_campaign_scene_name(zone_name: &str) -> bool {
    let lower = zone_name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    lower.contains("hideout")
        || lower.contains("ziggurat refuge")
        || lower.contains("atlas")
        || lower.contains("simulacrum")
        || lower.contains("trial of")
        || lower.contains("sanctum")
        || lower.contains("ultimatum")
        || lower.starts_with("map ")
        || lower.starts_with("map_")
}

/// Infers the campaign Act (`1..=6`) from `Client.txt` live `zone_id`
/// (`G1_`..`G6_`) or `friendly_zone`.
///
/// When `zone_id` is present and non-empty, it is authoritative: non-campaign
/// zone IDs (`Hideout_*`, `Endgame*`, `Map*`, `Sanctum*`, `Ultimatum*`,
/// `Trial*`) return `None` immediately without falling back to a potentially
/// stale `friendly_zone` (`F3`).
pub fn infer_live_act(status: &PlayerStatus) -> Option<u8> {
    if let Some(zone_id) = status.zone_id.as_deref()
        && !zone_id.trim().is_empty()
    {
        return infer_live_act_from_zone_id(zone_id);
    }

    if let Some(friendly) = status.friendly_zone.as_deref() {
        return infer_live_act_from_friendly_zone(friendly);
    }

    None
}

/// Infers the displayed PoE 2 campaign Act (`1..=6`) from a guide bracket,
/// honoring an explicit `Act N` / `Acts N-M` mention in `bracket.act_hint`
/// before falling back to level range.
pub fn infer_act_from_bracket(bracket: &LevelBracket) -> u8 {
    if let Some(act) = parse_act_from_hint(&bracket.act_hint) {
        return act;
    }
    let mid = ((bracket.min_level as u16) + (bracket.max_level.min(65) as u16)) / 2;
    match mid {
        0..=15 => 1,
        16..=32 => 2,
        33..=45 => 3,
        46..=53 => 4,
        54..=60 => 5,
        _ => 6,
    }
}

/// Parses an explicit `Act N` or `Acts N-M` token (`1..=6`) from `hint` using
/// strictly UTF-8-safe char iteration.
pub fn parse_act_from_hint(hint: &str) -> Option<u8> {
    let chars: Vec<char> = hint.chars().map(|c| c.to_ascii_lowercase()).collect();
    let len = chars.len();
    let mut i = 0;
    while i + 4 <= len {
        let is_word_start = i == 0 || !chars[i - 1].is_ascii_alphabetic();
        if is_word_start && chars[i] == 'a' && chars[i + 1] == 'c' && chars[i + 2] == 't' {
            let mut j = i + 3;
            if j < len && chars[j] == 's' {
                j += 1;
            }
            if j < len && !chars[j].is_ascii_alphabetic() {
                while j < len && matches!(chars[j], ' ' | '\t' | ':' | '-') {
                    j += 1;
                }
                if j < len && ('1'..='6').contains(&chars[j]) {
                    return Some((chars[j] as u8) - b'0');
                }
            }
        }
        i += 1;
    }
    None
}

/// Resolves the campaign Act (`1..=6`) for Tab 1's Permanent Bonuses card,
/// prioritizing live `Client.txt` zone data over the guide bracket fallback.
pub fn resolve_display_act(status: &PlayerStatus, bracket: &LevelBracket) -> (u8, ActSource) {
    if let Some(live_act) = infer_live_act(status) {
        (live_act, ActSource::LiveZone)
    } else {
        (infer_act_from_bracket(bracket), ActSource::BracketFallback)
    }
}

/// Active PoE 2 campaign Act (`1..=6`) or endgame Mapping elemental resistance
/// penalty stage (`0%` in Act 1 down to `-50%` in Act 6 and `-60%` in Mapping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ResistancePenaltyStage {
    Act(u8),
    Mapping,
}

impl Default for ResistancePenaltyStage {
    fn default() -> Self {
        Self::Act(1)
    }
}

impl ResistancePenaltyStage {
    pub const ALL: [ResistancePenaltyStage; 7] = [
        ResistancePenaltyStage::Act(1),
        ResistancePenaltyStage::Act(2),
        ResistancePenaltyStage::Act(3),
        ResistancePenaltyStage::Act(4),
        ResistancePenaltyStage::Act(5),
        ResistancePenaltyStage::Act(6),
        ResistancePenaltyStage::Mapping,
    ];

    /// Normalized stage clamping `Act(n)` into `1..=6`.
    pub fn normalized(self) -> Self {
        match self {
            ResistancePenaltyStage::Act(a) => ResistancePenaltyStage::Act(a.clamp(1, 6)),
            ResistancePenaltyStage::Mapping => ResistancePenaltyStage::Mapping,
        }
    }

    /// Elemental resistance penalty applied to Fire, Cold, and Lightning
    /// resistances (`0`, `-10`, `-20`, `-30`, `-40`, `-50`, `-60`).
    /// Chaos resistance carries `0%` campaign/mapping penalty in PoE 2 `1.0`.
    pub fn penalty_percent(self) -> i32 {
        match self.normalized() {
            ResistancePenaltyStage::Act(act) => -((i32::from(act) - 1) * 10),
            ResistancePenaltyStage::Mapping => -60,
        }
    }

    /// Concise display label (`"Act 1"`..`"Act 6"`, `"Maps"`).
    pub fn short_label(self) -> &'static str {
        match self.normalized() {
            ResistancePenaltyStage::Act(1) => "Act 1",
            ResistancePenaltyStage::Act(2) => "Act 2",
            ResistancePenaltyStage::Act(3) => "Act 3",
            ResistancePenaltyStage::Act(4) => "Act 4",
            ResistancePenaltyStage::Act(5) => "Act 5",
            ResistancePenaltyStage::Act(6) => "Act 6",
            _ => "Maps",
        }
    }

    /// Maps a character level (`1..=100`) to its default campaign Act or Mapping stage.
    pub fn from_level(level: u8) -> Self {
        match level {
            0..=15 => ResistancePenaltyStage::Act(1),
            16..=32 => ResistancePenaltyStage::Act(2),
            33..=45 => ResistancePenaltyStage::Act(3),
            46..=53 => ResistancePenaltyStage::Act(4),
            54..=60 => ResistancePenaltyStage::Act(5),
            61..=65 => ResistancePenaltyStage::Act(6),
            _ => ResistancePenaltyStage::Mapping,
        }
    }

    /// Maps a guide bracket to its default stage (`min_level >= 66` -> `Mapping`,
    /// otherwise `Act(infer_act_from_bracket(bracket))`).
    pub fn from_bracket(bracket: &LevelBracket) -> Self {
        if bracket.min_level >= 66 {
            ResistancePenaltyStage::Mapping
        } else {
            ResistancePenaltyStage::Act(infer_act_from_bracket(bracket))
        }
    }
}

/// Signed attribute and resistance contribution from chosen Campaign Quest Choices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuestStatDelta {
    pub strength: i32,
    pub dexterity: i32,
    pub intelligence: i32,
    pub fire_res: i32,
    pub cold_res: i32,
    pub lightning_res: i32,
    pub chaos_res: i32,
}

/// One selectable option inside a mutually exclusive Campaign Quest Choice (`02-Domain-Model.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampaignQuestOptionDef {
    pub id: &'static str,
    pub short_label: &'static str,
    pub label: &'static str,
    pub strength: i32,
    pub dexterity: i32,
    pub intelligence: i32,
    pub fire_res: i32,
    pub cold_res: i32,
    pub lightning_res: i32,
}

/// Static definition of one of the 6 verified PoE 2 `1.0` Campaign Quest Choices
/// (`Path of Building Community (PoE2) Data/QuestRewards.lua:110-230`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampaignQuestChoiceDef {
    pub id: &'static str,
    pub act: u8,
    pub quest_name: &'static str,
    pub parent_bonus_id: &'static str,
    pub options: &'static [CampaignQuestOptionDef],
}

const VENOM_CRYPTS_OPTIONS: &[CampaignQuestOptionDef] = &[
    CampaignQuestOptionDef {
        id: "stun_threshold",
        short_label: "25% Stun Threshold",
        label: "25% increased Stun Threshold",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "ailment_threshold",
        short_label: "30% Ailment Threshold",
        label: "30% increased Elemental Ailment Threshold",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "mana_regen",
        short_label: "25% Mana Regen",
        label: "25% increased Mana Regeneration Rate",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
];

const TRIBAL_MEDICINE_OPTIONS: &[CampaignQuestOptionDef] = &[
    CampaignQuestOptionDef {
        id: "global_defences",
        short_label: "30% Global Defences",
        label: "30% increased Global Armour, Evasion and Energy Shield",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "ele_deflection_es",
        short_label: "Ele Armour / Deflect / ES",
        label: "+15% of Armour also applies to Elemental Damage, Deflection Rating equal to 12% of Evasion Rating, 12% faster start of Energy Shield Recharge",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
];

const TAWHOA_TEST_OPTIONS: &[CampaignQuestOptionDef] = &[
    CampaignQuestOptionDef {
        id: "dex_5",
        short_label: "+5 Dex",
        label: "+5 to Dexterity",
        strength: 0,
        dexterity: 5,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "lightning_res_5",
        short_label: "+5% Light Res",
        label: "+5% to Lightning Resistance",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 5,
    },
];

const TASALIO_TEST_OPTIONS: &[CampaignQuestOptionDef] = &[
    CampaignQuestOptionDef {
        id: "int_5",
        short_label: "+5 Int",
        label: "+5 to Intelligence",
        strength: 0,
        dexterity: 0,
        intelligence: 5,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "cold_res_5",
        short_label: "+5% Cold Res",
        label: "+5% to Cold Resistance",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 5,
        lightning_res: 0,
    },
];

const NGAMAHU_TEST_OPTIONS: &[CampaignQuestOptionDef] = &[
    CampaignQuestOptionDef {
        id: "str_5",
        short_label: "+5 Str",
        label: "+5 to Strength",
        strength: 5,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "fire_res_5",
        short_label: "+5% Fire Res",
        label: "+5% to Fire Resistance",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 5,
        cold_res: 0,
        lightning_res: 0,
    },
];

const GODDESS_OF_JUSTICE_OPTIONS: &[CampaignQuestOptionDef] = &[
    CampaignQuestOptionDef {
        id: "life_flask_30",
        short_label: "30% Life Flask",
        label: "30% increased Life Recovery from Flasks",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
    CampaignQuestOptionDef {
        id: "mana_flask_30",
        short_label: "30% Mana Flask",
        label: "30% increased Mana Recovery from Flasks",
        strength: 0,
        dexterity: 0,
        intelligence: 0,
        fire_res: 0,
        cold_res: 0,
        lightning_res: 0,
    },
];

/// Exact 6-row verified PoE 2 `1.0` Campaign Quest Choices catalog (`02-Domain-Model.md`).
///
/// `BONUS_CATALOG` remains strictly 16 rows (`N/16`); `venom_crypts` binds to `b10`
/// and the 5 Act 4 choices attach under `b12`.
pub const CAMPAIGN_QUEST_CHOICES: [CampaignQuestChoiceDef; 6] = [
    CampaignQuestChoiceDef {
        id: "venom_crypts",
        act: 3,
        quest_name: "Venom Crypts (Venom Draught)",
        parent_bonus_id: "b10",
        options: VENOM_CRYPTS_OPTIONS,
    },
    CampaignQuestChoiceDef {
        id: "tribal_medicine",
        act: 4,
        quest_name: "Eye of Hinekora (Tribal Medicine)",
        parent_bonus_id: "b12",
        options: TRIBAL_MEDICINE_OPTIONS,
    },
    CampaignQuestChoiceDef {
        id: "tawhoa_test",
        act: 4,
        quest_name: "Halls of the Dead (Tawhoa's Test)",
        parent_bonus_id: "b12",
        options: TAWHOA_TEST_OPTIONS,
    },
    CampaignQuestChoiceDef {
        id: "tasalio_test",
        act: 4,
        quest_name: "Halls of the Dead (Tasalio's Test)",
        parent_bonus_id: "b12",
        options: TASALIO_TEST_OPTIONS,
    },
    CampaignQuestChoiceDef {
        id: "ngamahu_test",
        act: 4,
        quest_name: "Halls of the Dead (Ngamahu's Test)",
        parent_bonus_id: "b12",
        options: NGAMAHU_TEST_OPTIONS,
    },
    CampaignQuestChoiceDef {
        id: "goddess_of_justice",
        act: 4,
        quest_name: "Abandoned Prison (Goddess of Justice)",
        parent_bonus_id: "b12",
        options: GODDESS_OF_JUSTICE_OPTIONS,
    },
];

/// Looks up one of the 6 verified Campaign Quest Choices by stable Choice ID.
pub fn quest_choice_by_id(choice_id: &str) -> Option<&'static CampaignQuestChoiceDef> {
    CAMPAIGN_QUEST_CHOICES
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(choice_id.trim()))
}

/// Looks up a valid option inside `choice_id` matching either option `id`,
/// `short_label`, or full `label` (case-insensitive).
pub fn quest_choice_option(
    choice_id: &str,
    option_id_or_label: &str,
) -> Option<&'static CampaignQuestOptionDef> {
    let def = quest_choice_by_id(choice_id)?;
    let needle = option_id_or_label.trim();
    def.options.iter().find(|opt| {
        opt.id.eq_ignore_ascii_case(needle)
            || opt.short_label.eq_ignore_ascii_case(needle)
            || opt.label.eq_ignore_ascii_case(needle)
    })
}

/// Sums attribute and resistance bonuses granted by a build's chosen Campaign Quest Choices.
pub fn quest_choices_totals(chosen: &BTreeMap<String, String>) -> QuestStatDelta {
    let mut sum = QuestStatDelta::default();
    for (choice_id, option_val) in chosen {
        if let Some(opt) = quest_choice_option(choice_id, option_val) {
            sum.strength += opt.strength;
            sum.dexterity += opt.dexterity;
            sum.intelligence += opt.intelligence;
            sum.fire_res += opt.fire_res;
            sum.cold_res += opt.cold_res;
            sum.lightning_res += opt.lightning_res;
        }
    }
    sum
}

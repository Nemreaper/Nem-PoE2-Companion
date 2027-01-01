//! Pure deterministic 6-source **Character Stat Tally**, 4-tier Level/Act
//! precedence, `ResistancePenaltyStage` resolution, and **Resistance Flexing**
//! ranking for PoE 2 `1.0` (`v0.5.0`, `01-Spec.md`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::bonuses::{
    ResistancePenaltyStage, claimed_totals_for_ids, infer_live_act, is_campaign_zone_id,
    is_hideout_scene_name, is_hideout_zone_id, is_non_campaign_scene_name, quest_choices_totals,
};
use crate::gear_paste::{
    EquippedItem, EquippedSlot, WeaponSet, aggregate_equipped_totals_for_weapon_set,
    parse_leading_signed_stat,
};
use crate::model::{AttributeChoice, BuildPack, LevelBracket, PlayerStatus};
use crate::tree_diff::{pack_ascendancy, pack_base_class};
use crate::tree_graph::PassiveTreeGraph;

/// Verified PoE 2 `1.0` starting `(Strength, Dexterity, Intelligence)` base
/// attributes for all 12 classes (and all 27 ascendancies mapped to their base
/// class, verified against `PathOfBuilding-PoE2` `TreeData/1_0/tree.lua`).
pub fn class_base_attributes(class_or_ascendancy: &str) -> (i32, i32, i32) {
    match class_or_ascendancy.trim().to_ascii_lowercase().as_str() {
        // Pure Strength (15 / 7 / 7)
        "warrior" | "titan" | "warbringer" | "smith of kitava" | "marauder" => (15, 7, 7),
        // Pure Dexterity (7 / 15 / 7)
        "ranger" | "deadeye" | "pathfinder" | "huntress" | "amazon" | "spirit walker"
        | "ritualist" => (7, 15, 7),
        // Pure Intelligence (7 / 7 / 15)
        "witch"
        | "infernalist"
        | "blood mage"
        | "lich"
        | "abyssal lich"
        | "sorceress"
        | "stormweaver"
        | "chronomancer"
        | "disciple of varashta" => (7, 7, 15),
        // Strength / Dexterity (11 / 11 / 7)
        "mercenary"
        | "tactician"
        | "witchhunter"
        | "gemling legionnaire"
        | "duelist"
        | "master at arms"
        | "knight" => (11, 11, 7),
        // Strength / Intelligence (11 / 7 / 11)
        "druid" | "oracle" | "shaman" | "templar" => (11, 7, 11),
        // Dexterity / Intelligence (7 / 11 / 11)
        "monk" | "martial artist" | "invoker" | "acolyte of chayula" | "shadow" | "assassin"
        | "infiltrator" => (7, 11, 11),
        _ => (7, 7, 7),
    }
}

/// Additive signed manual stat offsets per build (`01-Spec.md`, `± Offset` popover).
///
/// Stacks cleanly on top of auto-tallied sources so pasting new gear or picking
/// passive nodes continues updating totals live.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManualStatOffset {
    pub str_offset: i32,
    pub dex_offset: i32,
    pub int_offset: i32,
    pub fire_res_offset: i32,
    pub cold_res_offset: i32,
    pub lightning_res_offset: i32,
    pub chaos_res_offset: i32,
}

impl ManualStatOffset {
    pub fn is_zero(&self) -> bool {
        self.str_offset == 0
            && self.dex_offset == 0
            && self.int_offset == 0
            && self.fire_res_offset == 0
            && self.cold_res_offset == 0
            && self.lightning_res_offset == 0
            && self.chaos_res_offset == 0
    }
}

/// Offline manual Level and Act/Mapping override persisted per build when
/// `Client.txt` is inactive (`01-Spec.md` `F6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineManualOverride {
    pub level: u8,
    pub stage: ResistancePenaltyStage,
}

impl OfflineManualOverride {
    pub fn normalized(self) -> Self {
        Self {
            level: self.level.clamp(1, 100),
            stage: self.stage.normalized(),
        }
    }
}

/// Highest-to-lowest 4-tier Level & Act/Mapping precedence source (`01-Spec.md` `F6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelPrecedenceSource {
    /// Authoritative live `SessionEvent::Log` received during this run.
    Live,
    /// Player-configured offline manual Level & Act/Mapping override.
    OfflineManual,
    /// Historical `SeedLogEvents` replay or persisted log status without live update.
    Seeded,
    /// Fallback derived strictly from the currently selected Progression Stage.
    StageFallback,
}

impl LevelPrecedenceSource {
    pub fn label(self) -> &'static str {
        match self {
            LevelPrecedenceSource::Live => "Live",
            LevelPrecedenceSource::OfflineManual => "Offline",
            LevelPrecedenceSource::Seeded => "Last Log",
            LevelPrecedenceSource::StageFallback => "Stage",
        }
    }
}

/// Resolved effective character level, resistance penalty stage, and source tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedLevelAndStage {
    pub level: u8,
    pub stage: ResistancePenaltyStage,
    pub source: LevelPrecedenceSource,
}

fn is_status_non_campaign_zone(status: &PlayerStatus) -> bool {
    if let Some(zid) = status.zone_id.as_deref()
        && !zid.trim().is_empty()
    {
        return !is_campaign_zone_id(zid);
    }
    if let Some(fz) = status.friendly_zone.as_deref()
        && !fz.trim().is_empty()
    {
        return is_non_campaign_scene_name(fz);
    }
    false
}

fn is_status_hideout_zone(status: &PlayerStatus) -> bool {
    if let Some(zid) = status.zone_id.as_deref()
        && !zid.trim().is_empty()
    {
        return is_hideout_zone_id(zid);
    }
    if let Some(fz) = status.friendly_zone.as_deref()
        && !fz.trim().is_empty()
    {
        return is_hideout_scene_name(fz);
    }
    false
}

fn resolve_log_resistance_stage(
    status: &PlayerStatus,
    effective_level: u8,
    last_campaign_act: Option<u8>,
    selected_bracket: Option<&LevelBracket>,
) -> ResistancePenaltyStage {
    // 1. Explicit campaign zone (`G1_`..`G6_` or known campaign town/zone).
    if let Some(act) = infer_live_act(status) {
        return ResistancePenaltyStage::Act(act.clamp(1, 6));
    }

    // 2. Non-campaign zone (Hideout, Ziggurat Refuge, Atlas/Map, Trial).
    //    `Mapping (-60%)` activates when `level >= 65`, OR for non-hideout endgame
    //    instances with `area_level >= 65`. Campaign hideout visits below level 65
    //    stay on the campaign Act penalty even though PoE 2 hideouts report
    //    `area_level = 65` (`01-Spec.md` `F6`).
    if is_status_non_campaign_zone(status) {
        let is_hideout = is_status_hideout_zone(status);
        let area_endgame = !is_hideout && status.area_level.is_some_and(|al| al >= 65);
        if effective_level >= 65 || area_endgame {
            return ResistancePenaltyStage::Mapping;
        }
        if let Some(prev_act) = last_campaign_act {
            return ResistancePenaltyStage::Act(prev_act.clamp(1, 6));
        }
        if let Some(bracket) = selected_bracket
            && bracket.min_level < 66
        {
            return ResistancePenaltyStage::from_bracket(bracket);
        }
        return ResistancePenaltyStage::from_level(effective_level.min(64));
    }

    // 3. No zone recorded yet: fall back to last campaign Act, selected stage, or level.
    if let Some(prev_act) = last_campaign_act
        && effective_level < 65
    {
        return ResistancePenaltyStage::Act(prev_act.clamp(1, 6));
    }
    if let Some(bracket) = selected_bracket {
        return ResistancePenaltyStage::from_bracket(bracket);
    }
    ResistancePenaltyStage::from_level(effective_level)
}

/// Resolves effective character level and [`ResistancePenaltyStage`] using strict
/// 4-tier precedence: `Live > OfflineManual > Seeded > StageFallback` (`01-Spec.md` `F6`).
pub fn resolve_effective_level_and_stage(
    status: &PlayerStatus,
    has_live_log: bool,
    offline_override: Option<OfflineManualOverride>,
    last_campaign_act: Option<u8>,
    selected_bracket: Option<&LevelBracket>,
) -> ResolvedLevelAndStage {
    let fallback_level = selected_bracket.map(|b| b.min_level.max(1)).unwrap_or(1);

    if has_live_log {
        let level = if status.level > 1 || status.character_name.is_some() {
            status.level.clamp(1, 100)
        } else {
            status.area_level.unwrap_or(fallback_level).clamp(1, 100)
        };
        let stage =
            resolve_log_resistance_stage(status, level, last_campaign_act, selected_bracket);
        return ResolvedLevelAndStage {
            level,
            stage,
            source: LevelPrecedenceSource::Live,
        };
    }

    if let Some(ov) = offline_override {
        let norm = ov.normalized();
        return ResolvedLevelAndStage {
            level: norm.level,
            stage: norm.stage,
            source: LevelPrecedenceSource::OfflineManual,
        };
    }

    let has_seeded_status = status.level > 1
        || status.character_name.is_some()
        || status.zone_id.is_some()
        || status.friendly_zone.is_some()
        || status.area_level.is_some();

    if has_seeded_status {
        let level = if status.level > 1 || status.character_name.is_some() {
            status.level.clamp(1, 100)
        } else {
            status.area_level.unwrap_or(fallback_level).clamp(1, 100)
        };
        let stage =
            resolve_log_resistance_stage(status, level, last_campaign_act, selected_bracket);
        return ResolvedLevelAndStage {
            level,
            stage,
            source: LevelPrecedenceSource::Seeded,
        };
    }

    let stage = selected_bracket
        .map(ResistancePenaltyStage::from_bracket)
        .unwrap_or(ResistancePenaltyStage::Act(1));
    ResolvedLevelAndStage {
        level: fallback_level,
        stage,
        source: LevelPrecedenceSource::StageFallback,
    }
}

/// Resistance type for **Resistance Flexing** and Trade2 Auto-Flex (`01-Spec.md` `A7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResistanceKind {
    Fire,
    Cold,
    Lightning,
    Chaos,
}

impl ResistanceKind {
    pub fn display_name(self) -> &'static str {
        match self {
            ResistanceKind::Fire => "Fire Resistance",
            ResistanceKind::Cold => "Cold Resistance",
            ResistanceKind::Lightning => "Lightning Resistance",
            ResistanceKind::Chaos => "Chaos Resistance",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ResistanceKind::Fire => "Fire Res",
            ResistanceKind::Cold => "Cold Res",
            ResistanceKind::Lightning => "Light Res",
            ResistanceKind::Chaos => "Chaos Res",
        }
    }

    pub fn trade2_stat_id(self) -> &'static str {
        match self {
            ResistanceKind::Fire => "pseudo.pseudo_total_fire_resistance",
            ResistanceKind::Cold => "pseudo.pseudo_total_cold_resistance",
            ResistanceKind::Lightning => "pseudo.pseudo_total_lightning_resistance",
            ResistanceKind::Chaos => "pseudo.pseudo_total_chaos_resistance",
        }
    }

    pub fn trade2_priority_phrase(self) -> &'static str {
        match self {
            ResistanceKind::Fire => "+#% to Fire Resistance",
            ResistanceKind::Cold => "+#% to Cold Resistance",
            ResistanceKind::Lightning => "+#% to Lightning Resistance",
            ResistanceKind::Chaos => "+#% to Chaos Resistance",
        }
    }
}

/// Deterministic **Resistance Flexing** ranking computed from net character resistances.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResistanceFlexRanking {
    /// Highest-priority uncapped resistance target (`Fire`/`Cold`/`Lightning` `< 75%`,
    /// or `Chaos` `< 75%` once all three elemental resistances reach `>= 75%` net).
    pub primary_target: Option<ResistanceKind>,
    /// All uncapped targets in priority order `(kind, net_percent)`.
    pub ordered_targets: Vec<(ResistanceKind, i32)>,
    /// True iff Fire, Cold, and Lightning are all `>= 75%` net.
    pub all_elemental_capped: bool,
}

/// Ranks uncapped resistances deterministically (`01-Spec.md` `A7`):
/// - Uncapped elemental resistances (`< 75%` net) sorted ascending by net value
///   with deterministic tie-break `Fire -> Cold -> Lightning`.
/// - Promotes Chaos Resistance (`< 75%` net) once all three elemental
///   resistances reach `>= 75%` net.
pub fn rank_resistance_flex(
    fire_res: i32,
    cold_res: i32,
    lightning_res: i32,
    chaos_res: i32,
) -> ResistanceFlexRanking {
    let mut elemental = [
        (ResistanceKind::Fire, fire_res, 0u8),
        (ResistanceKind::Cold, cold_res, 1u8),
        (ResistanceKind::Lightning, lightning_res, 2u8),
    ];
    let all_elemental_capped = elemental.iter().all(|&(_, val, _)| val >= 75);

    if !all_elemental_capped {
        let mut uncapped: Vec<(ResistanceKind, i32, u8)> = elemental
            .into_iter()
            .filter(|&(_, val, _)| val < 75)
            .collect();
        uncapped.sort_by_key(|&(_, val, tie)| (val, tie));
        let ordered_targets: Vec<(ResistanceKind, i32)> =
            uncapped.into_iter().map(|(k, v, _)| (k, v)).collect();
        let primary_target = ordered_targets.first().map(|&(k, _)| k);
        return ResistanceFlexRanking {
            primary_target,
            ordered_targets,
            all_elemental_capped: false,
        };
    }

    // All three elemental resistances are >= 75% net -> promote Chaos if < 75%.
    elemental.sort_by_key(|&(_, val, tie)| (val, tie));
    let mut ordered_targets = Vec::new();
    if chaos_res < 75 {
        ordered_targets.push((ResistanceKind::Chaos, chaos_res));
    }
    let primary_target = ordered_targets.first().map(|&(k, _)| k);
    ResistanceFlexRanking {
        primary_target,
        ordered_targets,
        all_elemental_capped: true,
    }
}

/// Complete deterministic 6-source **Character Stat Tally** (`01-Spec.md`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterStatTally {
    pub strength: i32,
    pub dexterity: i32,
    pub intelligence: i32,
    pub fire_res: i32,
    pub cold_res: i32,
    pub lightning_res: i32,
    pub chaos_res: i32,
    pub penalty_stage: ResistancePenaltyStage,
    pub elemental_penalty: i32,
    pub equipped_count: usize,
    pub gear_max_life: i32,
    pub weapon_total_dps: u32,
    pub unpicked_attribute_nodes: usize,
    pub unpicked_attribute_skill_ids: Vec<u32>,
    // Per-source breakdowns for hover inspection and verification.
    pub base_attrs: (i32, i32, i32),
    pub passive_fixed_attrs: (i32, i32, i32),
    pub passive_picked_attrs: (i32, i32, i32),
    pub passive_fixed_res: (i32, i32, i32, i32),
    pub bonus_attrs: (i32, i32, i32),
    pub bonus_res: (i32, i32, i32),
    pub gear_attrs: (i32, i32, i32),
    pub gear_res: (i32, i32, i32, i32),
    pub manual_offset: ManualStatOffset,
}

impl CharacterStatTally {
    /// Computes deterministic **Resistance Flexing** priority from this tally's net resistances.
    pub fn resistance_flex(&self) -> ResistanceFlexRanking {
        rank_resistance_flex(
            self.fire_res,
            self.cold_res,
            self.lightning_res,
            self.chaos_res,
        )
    }
}

fn accumulate_fixed_passive_stat(
    raw_stat: &str,
    attrs: &mut (i32, i32, i32),
    res: &mut (i32, i32, i32, i32),
) {
    let lower = raw_stat.trim().to_ascii_lowercase();
    if lower.starts_with("minions ")
        || lower.starts_with("allies ")
        || lower.starts_with("enemies ")
        || lower.starts_with("companions ")
        || lower.starts_with("totems ")
        || lower.contains("maximum ")
    {
        return;
    }
    let Some((val, has_percent, suffix)) = parse_leading_signed_stat(&lower) else {
        return;
    };
    if !has_percent {
        match suffix {
            "to strength" => attrs.0 = attrs.0.saturating_add(val),
            "to dexterity" => attrs.1 = attrs.1.saturating_add(val),
            "to intelligence" => attrs.2 = attrs.2.saturating_add(val),
            "to strength and dexterity" | "to dexterity and strength" => {
                attrs.0 = attrs.0.saturating_add(val);
                attrs.1 = attrs.1.saturating_add(val);
            }
            "to strength and intelligence" | "to intelligence and strength" => {
                attrs.0 = attrs.0.saturating_add(val);
                attrs.2 = attrs.2.saturating_add(val);
            }
            "to dexterity and intelligence" | "to intelligence and dexterity" => {
                attrs.1 = attrs.1.saturating_add(val);
                attrs.2 = attrs.2.saturating_add(val);
            }
            "to all attributes" => {
                attrs.0 = attrs.0.saturating_add(val);
                attrs.1 = attrs.1.saturating_add(val);
                attrs.2 = attrs.2.saturating_add(val);
            }
            _ => {}
        }
    } else {
        match suffix {
            "to fire resistance" => res.0 = res.0.saturating_add(val),
            "to cold resistance" => res.1 = res.1.saturating_add(val),
            "to lightning resistance" => res.2 = res.2.saturating_add(val),
            "to chaos resistance" => res.3 = res.3.saturating_add(val),
            "to all elemental resistances" => {
                res.0 = res.0.saturating_add(val);
                res.1 = res.1.saturating_add(val);
                res.2 = res.2.saturating_add(val);
            }
            _ => {}
        }
    }
}

/// Computes the deterministic 6-source **Character Stat Tally** (`01-Spec.md`):
/// 1. Class base attributes (all 12 PoE 2 `1.0` classes)
/// 2. Allocated fixed passive stats (honoring `isSwitchable`)
/// 3. Explicit `+5` Selectable Attribute Picks ONLY (unpicked `?` nodes contribute `0`
///    and increment `unpicked_attribute_nodes`)
/// 4. Claimed Act 1–3 resistance bonuses + chosen Act 4 Karui Test quest choices
/// 5. Active Weapon Set `[I]`/`[II]` pasted gear (including `implicit_mods` + `mods`)
/// 6. Additive `ManualStatOffset` minus `ResistancePenaltyStage` elemental penalty
#[allow(clippy::too_many_arguments)]
pub fn compute_character_stat_tally(
    graph: Option<&PassiveTreeGraph>,
    pack: &BuildPack,
    allocated_passives: &BTreeSet<u32>,
    selectable_picks: &BTreeMap<u32, AttributeChoice>,
    claimed_bonus_ids: &BTreeSet<String>,
    chosen_quest_choices: &BTreeMap<String, String>,
    equipped_gear: &BTreeMap<EquippedSlot, EquippedItem>,
    active_weapon_set: WeaponSet,
    manual_offset: ManualStatOffset,
    penalty_stage: ResistancePenaltyStage,
) -> CharacterStatTally {
    let base_class = graph
        .map(|g| pack_base_class(g, pack))
        .or_else(|| pack.accepted_class_names.first().cloned())
        .unwrap_or_else(|| "Ranger".to_string());
    let ascendancy = graph
        .and_then(|g| pack_ascendancy(g, pack))
        .or_else(|| pack.ascendancy.clone());

    // 1. Class base attributes
    let base_attrs = class_base_attributes(&base_class);

    // 2 & 3. Allocated fixed passives (honoring `isSwitchable`) + explicit `+5` picks
    let mut passive_fixed_attrs = (0i32, 0i32, 0i32);
    let mut passive_picked_attrs = (0i32, 0i32, 0i32);
    let mut passive_fixed_res = (0i32, 0i32, 0i32, 0i32);
    let mut unpicked_attribute_skill_ids = Vec::new();
    let mut visited_node_indices = BTreeSet::new();

    if let Some(g) = graph {
        for &skill_id in allocated_passives {
            let Some(idx) = g.index_by_skill_id(skill_id) else {
                continue;
            };
            if !visited_node_indices.insert(idx) {
                continue;
            }
            let node = &g.nodes[idx];
            if node.is_attribute {
                // Check primary skill_id first, then the requested alias if different.
                let pick = selectable_picks
                    .get(&node.skill_id)
                    .or_else(|| selectable_picks.get(&skill_id))
                    .copied();
                match pick {
                    Some(AttributeChoice::Str) => passive_picked_attrs.0 += 5,
                    Some(AttributeChoice::Dex) => passive_picked_attrs.1 += 5,
                    Some(AttributeChoice::Int) => passive_picked_attrs.2 += 5,
                    None => unpicked_attribute_skill_ids.push(node.skill_id),
                }
            } else {
                let (_, stats) = g.effective_node(idx, &base_class, ascendancy.as_deref());
                for stat in stats {
                    accumulate_fixed_passive_stat(
                        stat,
                        &mut passive_fixed_attrs,
                        &mut passive_fixed_res,
                    );
                }
            }
        }
    }

    // 4. Claimed Act 1-3 permanent bonus resists + chosen Act 4 Karui Test quest choices
    let claimed = claimed_totals_for_ids(claimed_bonus_ids);
    let quest_delta = quest_choices_totals(chosen_quest_choices);
    let bonus_attrs = (
        quest_delta.strength,
        quest_delta.dexterity,
        quest_delta.intelligence,
    );
    let bonus_res = (
        claimed.fire_res as i32 + quest_delta.fire_res,
        claimed.cold_res as i32 + quest_delta.cold_res,
        claimed.lightning_res as i32 + quest_delta.lightning_res,
    );

    // 5. Active Weapon Set pasted gear (iterates both `implicit_mods` and `mods`)
    let gear_totals = aggregate_equipped_totals_for_weapon_set(equipped_gear, active_weapon_set);
    let gear_attrs = (
        gear_totals.strength,
        gear_totals.dexterity,
        gear_totals.intelligence,
    );
    let gear_res = (
        gear_totals.fire_res,
        gear_totals.cold_res,
        gear_totals.lightning_res,
        gear_totals.chaos_res,
    );

    // 6. Additive manual offset minus ResistancePenaltyStage elemental penalty
    let norm_stage = penalty_stage.normalized();
    let elemental_penalty = norm_stage.penalty_percent();

    let strength = base_attrs.0
        + passive_fixed_attrs.0
        + passive_picked_attrs.0
        + bonus_attrs.0
        + gear_attrs.0
        + manual_offset.str_offset;
    let dexterity = base_attrs.1
        + passive_fixed_attrs.1
        + passive_picked_attrs.1
        + bonus_attrs.1
        + gear_attrs.1
        + manual_offset.dex_offset;
    let intelligence = base_attrs.2
        + passive_fixed_attrs.2
        + passive_picked_attrs.2
        + bonus_attrs.2
        + gear_attrs.2
        + manual_offset.int_offset;

    let fire_res = passive_fixed_res.0
        + bonus_res.0
        + gear_res.0
        + manual_offset.fire_res_offset
        + elemental_penalty;
    let cold_res = passive_fixed_res.1
        + bonus_res.1
        + gear_res.1
        + manual_offset.cold_res_offset
        + elemental_penalty;
    let lightning_res = passive_fixed_res.2
        + bonus_res.2
        + gear_res.2
        + manual_offset.lightning_res_offset
        + elemental_penalty;
    let chaos_res = passive_fixed_res.3 + gear_res.3 + manual_offset.chaos_res_offset;

    CharacterStatTally {
        strength,
        dexterity,
        intelligence,
        fire_res,
        cold_res,
        lightning_res,
        chaos_res,
        penalty_stage: norm_stage,
        elemental_penalty,
        equipped_count: gear_totals.equipped_count,
        gear_max_life: gear_totals.max_life,
        weapon_total_dps: gear_totals.weapon_total_dps,
        unpicked_attribute_nodes: unpicked_attribute_skill_ids.len(),
        unpicked_attribute_skill_ids,
        base_attrs,
        passive_fixed_attrs,
        passive_picked_attrs,
        passive_fixed_res,
        bonus_attrs,
        bonus_res,
        gear_attrs,
        gear_res,
        manual_offset,
    }
}

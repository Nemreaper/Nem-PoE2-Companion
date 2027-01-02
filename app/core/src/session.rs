use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bonuses::{
    BonusRewardSummary, ResistancePenaltyStage, bonus_by_id, bonus_for_friendly_zone_name,
    bonus_for_verified_zone_id, claimed_totals_for_ids, infer_act_from_bracket, infer_live_act,
    infer_live_act_from_friendly_zone, infer_live_act_from_zone_id, is_campaign_zone_id,
    is_hideout_zone_id, is_non_campaign_scene_name, quest_choice_by_id, quest_choice_option,
};
use crate::bundled_packs::{
    STARTER_BUILD_IDS, bundled_build_packs, canonicalize_legacy_build_id,
    is_shipped_bundled_default_notes, is_shipped_bundled_default_regex, is_starter_build_id,
    map_legacy_starter_bracket_id,
};
use crate::character_stats::{
    CharacterStatTally, ManualStatOffset, OfflineManualOverride, ResolvedLevelAndStage,
    compute_character_stat_tally, resolve_effective_level_and_stage,
};
use crate::gear_paste::{
    EquippedItem, EquippedSlot, GearEvaluationSummary, WeaponSet,
    evaluate_equipped_gear_for_weapon_set_at_level, parse_poe2_clipboard_items,
    resolve_target_slot_in_set,
};
use crate::importers::{
    realistic_campaign_ascendancy_budget, realistic_campaign_main_passive_budget,
};
use crate::log_parser::LogEvent;
use crate::model::{
    ArmorDefenseArchetype, AttributeChoice, BuildPack, BuildSource, FilterReloadStatus, GearSlot,
    GearSlotPriority, LevelBracket, PassiveTreeStep, PlayerStatus,
    default_armor_defense_archetype_for_build, parse_build_loadout_json,
};
use crate::neversink::{DeployedFilterInfo, NeverSinkStrictness};
use crate::storage::STATE_SCHEMA_VERSION;
use crate::trade_search::{Trade2Settings, Trade2SlotUserPrefs, resolve_affix_and_gear_level};
use crate::tree_graph::{PassiveTreeGraph, load_embedded_tree};

/// Persisted `Client.txt` byte watermark preventing already-processed passive
/// log lines from replaying across restarts (`F1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientLogWatermark {
    pub log_path: PathBuf,
    pub byte_offset: u64,
}

/// Per-build manual passive allocation overrides merged on top of `Client.txt`
/// `live_allocated_passives` without overwriting real log history (`v0.2.5 F1`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ManualPassiveOverrides {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub added: BTreeSet<u32>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub removed: BTreeSet<u32>,
}

impl ManualPassiveOverrides {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

fn default_build_progress_level() -> u8 {
    1
}

/// Per-build saved character & guide progression persisted under
/// `STATE_SCHEMA_VERSION = 1` so switching builds immediately restores each
/// character's level, live zone/Act, and selected bracket/tree step (`v0.3.3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildProgress {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(default = "default_build_progress_level")]
    pub level: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friendly_zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_level: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_bracket_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_tree_step_idx: Option<usize>,
    /// Last campaign Act (`1..=6`) observed via `Client.txt`, preserved across
    /// campaign hideout visits at `level < 65` (`v0.5.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_campaign_act: Option<u8>,
}

impl Default for BuildProgress {
    fn default() -> Self {
        Self {
            character_name: None,
            class_name: None,
            level: 1,
            zone_id: None,
            friendly_zone: None,
            area_level: None,
            active_bracket_id: None,
            selected_tree_step_idx: None,
            last_campaign_act: None,
        }
    }
}

impl BuildProgress {
    /// Returns `true` when no non-default character or bracket progress is stored.
    pub fn is_default(&self) -> bool {
        self.level <= 1
            && self.character_name.is_none()
            && self.class_name.is_none()
            && self.zone_id.is_none()
            && self.friendly_zone.is_none()
            && self.area_level.is_none()
            && self.active_bracket_id.is_none()
            && self.selected_tree_step_idx.is_none()
            && self.last_campaign_act.is_none()
    }
}

/// Active zone-entry reminder card surfaced by the session reducer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveZonePrompt {
    pub bonus_id: String,
    pub zone_label: String,
    pub reward_summary: String,
    pub requires_right_click: bool,
}

/// Summary returned by [`CompanionSession::apply_paste_equipped_gear`] for
/// user-facing toast/drawer feedback.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GearPasteOutcome {
    pub equipped_slots: Vec<(EquippedSlot, String)>,
    pub skipped_non_equipment: Vec<String>,
    pub errors: Vec<String>,
    pub upgrade_count: usize,
}

/// Side-effect variants emitted by [`CompanionSession::apply`].
///
/// Zero hidden I/O happens inside the reducer; the host shell interprets this
/// returned `Vec<SessionEffect>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEffect {
    PromptPermanentBonus {
        bonus_id: String,
        zone_label: String,
        requires_right_click: bool,
    },
    BracketAdvanced {
        build_id: String,
        bracket_index: usize,
        min_level: u8,
        max_level: u8,
    },
    SuggestBuildSwitch {
        suggested_build_id: String,
        suggested_build_name: String,
        character_name: String,
        class_name: String,
        level: u8,
    },
    EquippedGearReevaluated {
        upgrade_count: usize,
    },
    PersistSnapshot,
}

/// All inputs accepted by [`CompanionSession::apply`].
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum SessionEvent {
    /// Live parsed line from `Client.txt`.
    Log(LogEvent),
    /// Historical trailing lines read at startup (up to `256 KiB`) applied
    /// silently to restore zone, level, bracket, and filter status without
    /// firing historical alerts.
    SeedLogEvents(Vec<LogEvent>),
    /// Switch active build pack by ID.
    SelectBuild { build_id: String },
    /// Inline rename of any build pack (starter or imported), setting `user_renamed = true` (`v0.3.0`).
    RenameBuildPack { build_id: String, new_name: String },
    /// Delete any build pack (starter or imported) and purge its per-build state (`v0.3.0`).
    DeleteBuildPack { build_id: String },
    /// Restore any deleted/missing bundled starter builds without overwriting existing builds (`v0.3.0`).
    RestoreStarterBuilds,
    /// Inline edit of a level bracket's vendor regex and/or coaching notes.
    UpdateBracket {
        build_id: String,
        bracket_index: usize,
        vendor_regex: Option<String>,
        notes: Option<String>,
    },
    /// Manual toggle of a passive milestone checkbox.
    TogglePassiveMilestone {
        build_id: String,
        bracket_index: usize,
        milestone_id: String,
        allocated: bool,
    },
    /// Manual toggle of a live-allocated passive node (`skill_id`) on the Passive Tree rail.
    ToggleLiveAllocatedPassive { build_id: String, skill_id: u32 },
    /// Explicitly mark/unmark a passive node via per-build `ManualPassiveOverrides`
    /// without erasing `Client.txt` `live_allocated_passives` (`v0.2.5 F1`).
    SetManualPassiveTaken {
        build_id: String,
        skill_id: u32,
        taken: bool,
    },
    /// Mark an entire connected passive path as taken in a single event (`v0.2.5 F1`).
    MarkPassivePathTaken {
        build_id: String,
        skill_ids: Vec<u32>,
    },
    /// Reconcile effective taken passives along `ordered_step_ids` to match an
    /// exact in-game passive count (`v0.2.5 F1`).
    SyncPassivesFromCount {
        build_id: String,
        ordered_step_ids: Vec<u32>,
        count: usize,
    },
    /// Clear all manual passive overrides for `build_id`, restoring `Client.txt`
    /// `live_allocated_passives` (`v0.2.5 F1`).
    ResetManualPassives { build_id: String },
    /// Add or replace a build pack (e.g. from GGG `.build` or PoB2 import) and
    /// optionally select it.
    RegisterBuildPack { pack: BuildPack, select: bool },
    /// Toggle a permanent campaign bonus completion for a specific `build_id`.
    /// When `claimed == true` on the active build, immediately clears any
    /// matching `active_zone_prompt` and persists (`v0.4.0` bugfix).
    ToggleBuildBonus {
        build_id: String,
        bonus_id: String,
        claimed: bool,
        now_ms: u64,
    },
    /// Update persisted official Trade2 search preferences (`v0.2.3`).
    UpdateTradeSettings(Trade2Settings),
    /// Parse and store single or batch pasted PoE 2 items into the active build (`v0.2.3`).
    PasteEquippedGear {
        raw_text: String,
        target_slot: Option<EquippedSlot>,
        now_ms: u64,
    },
    /// Clear one equipped gear slot on the active build (`v0.2.3`).
    ClearEquippedSlot { slot: EquippedSlot },
    /// Clear all equipped gear slots on the active build (`v0.2.3`).
    ClearAllEquippedGear,
    /// Restore a snapshotted set of equipped gear slots on `build_id` (e.g. Undo clear).
    /// When `replace_all` is `false`, restores strictly into currently empty slots so
    /// Undo Clear can NEVER overwrite a newer item pasted after the clear.
    /// When `replace_all` is `true`, replaces the build's equipped map verbatim (used
    /// for exact PoB2-load rollback when no subsequent manual paste occurred).
    RestoreEquippedGear {
        build_id: String,
        items: BTreeMap<EquippedSlot, EquippedItem>,
        replace_all: bool,
    },
    /// Switch active PoE 2 Weapon Set (`[I]` / `[II]`) on the active build (`v0.3.2`).
    SetActiveWeaponSet { weapon_set: WeaponSet },
    /// Persist the selected bracket ID and passive tree step index for `build_id` (`v0.3.3`).
    SetBuildSelection {
        build_id: String,
        bracket_id: Option<String>,
        tree_step_idx: Option<usize>,
    },
    /// Select preferred NeverSink PoE 2 strictness preset (`v0.4.0`).
    SetNeverSinkStrictness(NeverSinkStrictness),
    /// Record a successfully deployed NeverSink preset (`v0.4.0`).
    RecordNeverSinkDeployed(DeployedFilterInfo),
    /// Dismiss the active zone prompt card, recording `(active_build_id, bonus_id)`
    /// in `dismissed_zone_bonuses_by_build` and persisting immediately (`v0.4.0` bugfix).
    DismissZonePrompt,
    /// Explicitly pick (`Some(Str|Dex|Int)`) or unpick (`None` -> `?`) a selectable
    /// `+5 Attribute` passive node on `build_id` (`v0.5.0`, `ADR-0006`).
    SetSelectableAttributePick {
        build_id: String,
        skill_id: u32,
        choice: Option<AttributeChoice>,
    },
    /// Set additive manual stat offsets for `build_id` (`v0.5.0`).
    SetManualStatOffset {
        build_id: String,
        offset: ManualStatOffset,
    },
    /// Reset additive manual stat offsets to zero for `build_id` (`v0.5.0`).
    ResetManualStatOffset { build_id: String },
    /// Set offline manual Level & Act/Mapping override for `build_id` (`v0.5.0`).
    SetOfflineManualOverride {
        build_id: String,
        level: u8,
        stage: ResistancePenaltyStage,
    },
    /// Clear offline manual override for `build_id` (`v0.5.0`).
    ClearOfflineManualOverride { build_id: String },
    /// Pick (`Some(option_id)`) or clear (`None`) one of the 6 verified Campaign
    /// Quest Choices on `build_id` (`v0.5.0`). Selecting `venom_crypts` auto-claims `b10`.
    SetCampaignQuestChoice {
        build_id: String,
        choice_id: String,
        option_id: Option<String>,
    },
    /// Create a brand-new blank custom Build Loadout with default Act 1–6 + Mapping stages (`v0.5.0`).
    CreateBlankLoadout {
        name: String,
        class_name: String,
        ascendancy: Option<String>,
        armor_defense_archetype: Option<ArmorDefenseArchetype>,
    },
    /// Set (`Some(arch)`) or clear (`None`) the per-build Armor Defense Archetype override
    /// for Trade2 core armour queries (`v0.5.6`). Canonicalizes values matching the build's
    /// class smart default back to `None` and persists without flipping `user_modified`.
    SetBuildArmorDefenseArchetype {
        build_id: String,
        archetype: Option<ArmorDefenseArchetype>,
    },
    /// Duplicate an existing Build Loadout plan-only (`" (Copy)"`, clean character state) (`v0.5.0`).
    DuplicateBuildPack { build_id: String },
    /// Bind or unbind a PoE 2 character name to `build_id` (`v0.5.0`).
    BindCharacter {
        build_id: String,
        character_name: Option<String>,
    },
    /// Replace a full Progression Stage (`LevelBracket`) inside `build_id`, marking
    /// `user_modified = true` (`v0.5.0`).
    UpdateStage {
        build_id: String,
        stage_idx: usize,
        stage: LevelBracket,
    },
    /// Split stage `stage_idx` at `min_level < split_level <= max_level` into two contiguous
    /// stages, slicing lower passives to the lower budget and marking `user_modified = true` (`v0.5.0`).
    SplitStage {
        build_id: String,
        stage_idx: usize,
        split_level: u8,
    },
    /// Merge contiguous same-Act stages `first_stage_idx` (`[a, b]`) and `first_stage_idx + 1`
    /// (`[b+1, c]`), keeping the later stage's skills/gear/passives and concatenating distinct notes (`v0.5.0`).
    MergeAdjacentStages {
        build_id: String,
        first_stage_idx: usize,
    },
    /// Import a plan-only Build Loadout JSON envelope (`<= 2 MiB`, reserved starter ID protection) (`v0.5.0`).
    ImportBuildLoadoutJson { raw_bytes: Vec<u8> },
    /// Explicitly set or clear Story 16 manual stage override for `build_id` (`v0.5.0`).
    SetManualStageOverride { build_id: String, manual: bool },
    /// Clear Story 16 manual stage override and jump back to the live character level's stage (`v0.5.0`).
    ResumeLiveStage { build_id: String },
    /// Opt-in load of PoB2 reference gear for `stage_idx` (falling back to nearest earlier
    /// non-empty stage, or first non-empty stage if none earlier), replacing ONLY supplied
    /// slots unless `clear_other_slots` is `true` (`v0.5.0`).
    LoadPob2ReferenceGear {
        build_id: String,
        stage_idx: usize,
        clear_other_slots: bool,
    },
}

/// Minimal read-only deserialization shim for legacy `v0.1.0`–`v0.2.3`
/// `bonus_claims` map entries (`<bonus_id>:<slot>`) migrated once into
/// `bonuses_by_build` (`v0.4.0 F4`). Never serialized in `v0.4.0+`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct LegacyBonusClaimEntry {
    #[serde(default)]
    claimed: bool,
}

/// Single-owner pure solo-first session state & reducer for Nem PoE2 Companion (`ADR-0001`).
///
/// Never add `#[serde(deny_unknown_fields)]`: legacy `v0.1.0`–`v0.3.3` `state.json`
/// snapshots containing removed LAN/co-op/filter fields must deserialize losslessly
/// under `STATE_SCHEMA_VERSION = 1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompanionSession {
    pub schema_version: u32,
    pub active_build_id: String,
    pub builds: Vec<BuildPack>,
    #[serde(default)]
    pub local_status: PlayerStatus,
    #[serde(default)]
    pub active_zone_prompt: Option<ActiveZonePrompt>,
    #[serde(default)]
    pub last_player_slain: Option<String>,
    /// Live allocated passive `skill_id`s per `build_id` updated from real
    /// PoE 2 `1.0` `Client.txt` allocate/unallocate events or manual toggles (`V2-F2`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live_allocated_passives: BTreeMap<String, BTreeSet<u32>>,
    /// Per-build manual passive overrides (`added` / `removed`) merged on top of
    /// `live_allocated_passives` (`v0.2.5 F1`, `STATE_SCHEMA_VERSION = 1` compatible).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub manual_passive_overrides: BTreeMap<String, ManualPassiveOverrides>,
    /// Local build ID of the most recent local `LevelUp` or confirmed zone
    /// observed in `Client.txt`, used to route subsequent zone log lines while
    /// preserving per-build isolation (`F1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_local_log_build_id: Option<String>,
    /// Persisted `Client.txt` read watermark so already-processed passive lines
    /// are never replayed after a restart (`F1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_log_watermark: Option<ClientLogWatermark>,
    /// Persisted official Trade2 search settings (`v0.2.3`, backward-compatible
    /// under `STATE_SCHEMA_VERSION = 1`).
    #[serde(default)]
    pub trade2_settings: Trade2Settings,
    /// Persisted equipped gear snapshots keyed by `build_id` -> `EquippedSlot`
    /// (`v0.2.3`, expanded in `v0.3.2` for Weapon Set I/II, Flasks & Charms).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub equipped_gear: BTreeMap<String, BTreeMap<EquippedSlot, EquippedItem>>,
    /// Persisted active Weapon Set (`I` or `II`) per `build_id` (`v0.3.2`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub active_weapon_set: BTreeMap<String, WeaponSet>,
    /// Per-build permanent campaign bonus completions (`build_id` -> set of
    /// `bonus_id`s) (`v0.2.4`, backward-compatible under `STATE_SCHEMA_VERSION = 1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bonuses_by_build: BTreeMap<String, BTreeSet<String>>,
    /// One-time migration guard ensuring legacy `v0.1.0`–`v0.2.3` `bonus_claims`
    /// are migrated into `bonuses_by_build` at most once (`v0.4.0 F4`).
    #[serde(default)]
    pub bonuses_migrated_v024: bool,
    /// Read-only legacy `v0.1.0`–`v0.2.3` `bonus_claims` shim (deserialized
    /// once on upgrade, never written back to disk).
    #[serde(default, rename = "bonus_claims", skip_serializing)]
    legacy_bonus_claims: BTreeMap<String, LegacyBonusClaimEntry>,
    /// Per-build dismissed zone-bonus prompt IDs (`build_id` -> set of `bonus_id`s)
    /// so repeated PoE 2 `[SCENE]` / `AreaGenerated` lines never re-pop a dismissed
    /// reminder for that build (`v0.4.0` bugfix, `STATE_SCHEMA_VERSION = 1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dismissed_zone_bonuses_by_build: BTreeMap<String, BTreeSet<String>>,
    /// One-time migration guard ensuring legacy `v0.1.0`–`v0.2.6` starter IDs
    /// migrate losslessly to generic `v0.3.0` starter IDs strictly once.
    #[serde(default)]
    pub v030_presets_migrated: bool,
    /// Canonical starter build IDs explicitly deleted by the user so startup
    /// preset refreshes never silently re-add them (`v0.3.0` `O1`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub deleted_starter_build_ids: BTreeSet<String>,
    /// Per-build saved character level, zone/Act, and selected bracket/step
    /// (`v0.3.3`, backward-compatible under `STATE_SCHEMA_VERSION = 1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub build_progress: BTreeMap<String, BuildProgress>,
    /// Selected official NeverSink PoE 2 strictness preset (`v0.4.0`, defaults to `SemiStrict`).
    #[serde(default)]
    pub neversink_strictness: NeverSinkStrictness,
    /// Last deployed NeverSink preset receipt metadata (`v0.4.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neversink_deployed: Option<DeployedFilterInfo>,
    /// Per-build explicit `+5 Attribute` passive picks (`build_id` -> `skill_id` -> `Str|Dex|Int`).
    /// Absent entries stay unpicked (`?`) and never inflate Character Stat Tally (`v0.5.0`, `ADR-0006`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub selectable_attribute_picks: BTreeMap<String, BTreeMap<u32, AttributeChoice>>,
    /// Per-build additive signed manual stat offsets (`v0.5.0`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub manual_stat_offsets: BTreeMap<String, ManualStatOffset>,
    /// Per-build offline manual Level & Act/Mapping override (`v0.5.0`, `F6`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub offline_overrides: BTreeMap<String, OfflineManualOverride>,
    /// Per-build flag indicating the player manually picked a Progression Stage
    /// differing from live auto-advance (`v0.5.0`, Story 16).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub manual_stage_overrides: BTreeSet<String>,
    /// Per-build chosen Campaign Quest Choices (`build_id` -> `choice_id` -> `option_id`) (`v0.5.0`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quest_choices_by_build: BTreeMap<String, BTreeMap<String, String>>,
    /// Per-`(build_id, bracket.id, EquippedSlot)` Trade2 search preferences (`#1-#6` selection,
    /// Good-to-Haves, min overrides, `Level Gate`, `Match rule`) (`v0.5.8 F11`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trade2_slot_preferences:
        BTreeMap<String, BTreeMap<String, BTreeMap<EquippedSlot, Trade2SlotUserPrefs>>>,
    /// Per-build persisted user collapse choice for the Tab 1 `COMBOS & ROTATION` strip
    /// (`absent` or `false` => expanded by default when the active stage has rotations) (`v0.5.8`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rotations_strip_collapsed_by_build: BTreeMap<String, bool>,
    /// Transient routing flag set on explicit user build selection (`handle_select_build`)
    /// so subsequent `Client.txt` zone events route to the selected local build until a
    /// live `LevelUp` arrives for a different local character (`v0.3.3 F3`).
    #[serde(skip)]
    zone_follows_active_build: bool,
    /// Transient flag set when PoE 2 emits `LoginScreenConnected` (returned to character
    /// select), allowing the next campaign `AreaGenerated` to identify which character
    /// logged in without overwriting a different character's saved zone.
    #[serde(skip)]
    awaiting_character_after_login: bool,
    /// Transient set of build IDs that received a live (non-seed) `SessionEvent::Log`
    /// during this runtime session (`v0.5.0` 4-tier Level/Act precedence).
    #[serde(skip)]
    live_log_observed_builds: BTreeSet<String>,
}

impl Default for CompanionSession {
    fn default() -> Self {
        Self::new()
    }
}

impl CompanionSession {
    /// Creates a new solo session preloaded with the three live Maxroll PoE 2 `1.0`
    /// starter build packs.
    pub fn new() -> Self {
        let builds = bundled_build_packs();
        let active_build_id = "eclipse_blade_assassin".to_string();
        let mut local_status = PlayerStatus::new();
        if let Some(active) = builds.iter().find(|b| b.id == active_build_id) {
            local_status.build_id = Some(active.id.clone());
            local_status.build_name = Some(active.name.clone());
        }

        Self {
            schema_version: STATE_SCHEMA_VERSION,
            active_build_id,
            builds,
            local_status,
            active_zone_prompt: None,
            last_player_slain: None,
            live_allocated_passives: BTreeMap::new(),
            manual_passive_overrides: BTreeMap::new(),
            last_local_log_build_id: None,
            client_log_watermark: None,
            trade2_settings: Trade2Settings::default(),
            equipped_gear: BTreeMap::new(),
            active_weapon_set: BTreeMap::new(),
            bonuses_by_build: BTreeMap::new(),
            bonuses_migrated_v024: true,
            legacy_bonus_claims: BTreeMap::new(),
            dismissed_zone_bonuses_by_build: BTreeMap::new(),
            v030_presets_migrated: true,
            deleted_starter_build_ids: BTreeSet::new(),
            build_progress: BTreeMap::new(),
            neversink_strictness: NeverSinkStrictness::SemiStrict,
            neversink_deployed: None,
            selectable_attribute_picks: BTreeMap::new(),
            manual_stat_offsets: BTreeMap::new(),
            offline_overrides: BTreeMap::new(),
            manual_stage_overrides: BTreeSet::new(),
            quest_choices_by_build: BTreeMap::new(),
            trade2_slot_preferences: BTreeMap::new(),
            rotations_strip_collapsed_by_build: BTreeMap::new(),
            zone_follows_active_build: false,
            awaiting_character_after_login: false,
            live_log_observed_builds: BTreeSet::new(),
        }
    }

    /// Allocates a unique build ID for an imported `.build` or PoB2 pack so
    /// re-importing an existing slug never overwrites a renamed build or
    /// collides with its passives, gear, or bonuses (`v0.3.0 F2`).
    pub fn allocate_unique_build_id(&self, base_id: &str) -> String {
        if !self.builds.iter().any(|b| b.id == base_id) {
            return base_id.to_string();
        }
        let mut suffix = 2u32;
        loop {
            let candidate = format!("{base_id}-{suffix}");
            if !self.builds.iter().any(|b| b.id == candidate) {
                return candidate;
            }
            suffix = suffix.saturating_add(1);
        }
    }

    /// Registers a newly imported `.build` or PoB2 pack under a guaranteed-unique
    /// ID (`<base>`, `<base>-2`, `<base>-3`, ...) and returns `(assigned_id, effects)`.
    pub fn register_imported_build(
        &mut self,
        mut pack: BuildPack,
        select: bool,
    ) -> (String, Vec<SessionEffect>) {
        disambiguate_imported_pack_id(&self.builds, &mut pack);
        let assigned_id = pack.id.clone();
        let effects = self.apply(SessionEvent::RegisterBuildPack { pack, select });
        (assigned_id, effects)
    }

    /// Returns how many of the three canonical starter builds are currently
    /// absent from `self.builds` (used to enable/disable `Restore Starter Builds`).
    pub fn missing_starter_build_count(&self) -> usize {
        STARTER_BUILD_IDS
            .iter()
            .filter(|&&starter_id| !self.builds.iter().any(|b| b.id == starter_id))
            .count()
    }

    /// One-time lossless migration from legacy `v0.1.0`–`v0.2.6` starter build IDs
    /// (`david_deadeye`, `david_assassin`, `dj_huntress`) and `dj_p*` milestone IDs
    /// to generic `v0.3.0` canonical IDs (`ice_shot_deadeye`,
    /// `eclipse_blade_assassin`, `minion_army_spirit_walker`, `sw_p*`).
    ///
    /// Must run **strictly BEFORE** [`Self::refresh_bundled_presets`].
    pub fn migrate_v030_legacy_build_ids(&mut self) -> bool {
        if self.v030_presets_migrated {
            return false;
        }

        self.active_build_id = canonicalize_legacy_build_id(&self.active_build_id).to_string();
        if let Some(last_id) = self.last_local_log_build_id.as_deref() {
            self.last_local_log_build_id = Some(canonicalize_legacy_build_id(last_id).to_string());
        }
        if let Some(bid) = self.local_status.build_id.as_deref() {
            self.local_status.build_id = Some(canonicalize_legacy_build_id(bid).to_string());
        }

        // Canonicalize deleted_starter_build_ids if any legacy IDs were ever stored.
        let old_deleted = std::mem::take(&mut self.deleted_starter_build_ids);
        for id in old_deleted {
            self.deleted_starter_build_ids
                .insert(canonicalize_legacy_build_id(&id).to_string());
        }

        // Rewrite builds and merge any legacy/canonical collisions without duplicating packs.
        let old_builds = std::mem::take(&mut self.builds);
        let mut merged_builds: Vec<BuildPack> = Vec::with_capacity(old_builds.len());
        for mut pack in old_builds {
            rewrite_legacy_pack_ids(&mut pack);
            if let Some(existing) = merged_builds.iter_mut().find(|b| b.id == pack.id) {
                merge_colliding_build_packs(existing, pack);
            } else {
                merged_builds.push(pack);
            }
        }
        self.builds = merged_builds;

        // Remap bonuses_by_build (union sets on collision).
        let old_bonuses = std::mem::take(&mut self.bonuses_by_build);
        for (key, bonus_set) in old_bonuses {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            self.bonuses_by_build
                .entry(canonical)
                .or_default()
                .extend(bonus_set);
        }

        // Remap dismissed_zone_bonuses_by_build (union sets on collision).
        let old_dismissed = std::mem::take(&mut self.dismissed_zone_bonuses_by_build);
        for (key, dismissed_set) in old_dismissed {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            self.dismissed_zone_bonuses_by_build
                .entry(canonical)
                .or_default()
                .extend(dismissed_set);
        }

        // Remap equipped_gear (never overwrite already-populated canonical slots).
        let old_gear = std::mem::take(&mut self.equipped_gear);
        let mut canonical_gear: BTreeMap<String, BTreeMap<EquippedSlot, EquippedItem>> =
            BTreeMap::new();
        let mut legacy_gear: Vec<(String, BTreeMap<EquippedSlot, EquippedItem>)> = Vec::new();
        for (key, slots) in old_gear {
            let canonical = canonicalize_legacy_build_id(&key);
            if canonical == key {
                canonical_gear.insert(key, slots);
            } else {
                legacy_gear.push((canonical.to_string(), slots));
            }
        }
        for (canonical_key, slots) in legacy_gear {
            let target = canonical_gear.entry(canonical_key).or_default();
            for (slot, item) in slots {
                target.entry(slot).or_insert(item);
            }
        }
        self.equipped_gear = canonical_gear;

        // Remap active_weapon_set (canonical takes precedence).
        let old_weapon_sets = std::mem::take(&mut self.active_weapon_set);
        let mut canonical_ws: BTreeMap<String, WeaponSet> = BTreeMap::new();
        let mut legacy_ws: Vec<(String, WeaponSet)> = Vec::new();
        for (key, ws) in old_weapon_sets {
            let canonical = canonicalize_legacy_build_id(&key);
            if canonical == key {
                canonical_ws.insert(key, ws);
            } else {
                legacy_ws.push((canonical.to_string(), ws));
            }
        }
        for (canonical_key, ws) in legacy_ws {
            canonical_ws.entry(canonical_key).or_insert(ws);
        }
        self.active_weapon_set = canonical_ws;

        // Remap live_allocated_passives (union node sets on collision).
        let old_live = std::mem::take(&mut self.live_allocated_passives);
        for (key, nodes) in old_live {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            self.live_allocated_passives
                .entry(canonical)
                .or_default()
                .extend(nodes);
        }

        // Remap manual_passive_overrides (union added/removed on collision with canonical precedence).
        let old_manual = std::mem::take(&mut self.manual_passive_overrides);
        let mut canonical_manual: BTreeMap<String, ManualPassiveOverrides> = BTreeMap::new();
        let mut legacy_manual: Vec<(String, ManualPassiveOverrides)> = Vec::new();
        for (key, ov) in old_manual {
            let canonical = canonicalize_legacy_build_id(&key);
            if canonical == key {
                canonical_manual.insert(key, ov);
            } else {
                legacy_manual.push((canonical.to_string(), ov));
            }
        }
        for (canonical_key, leg_ov) in legacy_manual {
            let entry = canonical_manual.entry(canonical_key).or_default();
            for id in leg_ov.added {
                if !entry.removed.contains(&id) {
                    entry.added.insert(id);
                }
            }
            for id in leg_ov.removed {
                if !entry.added.contains(&id) {
                    entry.removed.insert(id);
                }
            }
        }
        canonical_manual.retain(|_, ov| !ov.is_empty());
        self.manual_passive_overrides = canonical_manual;

        // Remap build_progress (canonical takes precedence).
        let old_progress = std::mem::take(&mut self.build_progress);
        let mut canonical_prog: BTreeMap<String, BuildProgress> = BTreeMap::new();
        let mut legacy_prog: Vec<(String, BuildProgress)> = Vec::new();
        for (key, prog) in old_progress {
            let canonical = canonicalize_legacy_build_id(&key);
            if canonical == key {
                canonical_prog.insert(key, prog);
            } else {
                legacy_prog.push((canonical.to_string(), prog));
            }
        }
        for (canonical_key, prog) in legacy_prog {
            canonical_prog.entry(canonical_key).or_insert(prog);
        }
        self.build_progress = canonical_prog;

        // Remap v0.5.0 per-build maps cleanly if any legacy keys ever appear.
        let old_picks = std::mem::take(&mut self.selectable_attribute_picks);
        for (key, picks) in old_picks {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            let entry = self
                .selectable_attribute_picks
                .entry(canonical)
                .or_default();
            for (sid, choice) in picks {
                entry.entry(sid).or_insert(choice);
            }
        }
        let old_offsets = std::mem::take(&mut self.manual_stat_offsets);
        for (key, offset) in old_offsets {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            self.manual_stat_offsets.entry(canonical).or_insert(offset);
        }
        let old_offline = std::mem::take(&mut self.offline_overrides);
        for (key, ov) in old_offline {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            self.offline_overrides.entry(canonical).or_insert(ov);
        }
        let old_stage_ov = std::mem::take(&mut self.manual_stage_overrides);
        for key in old_stage_ov {
            self.manual_stage_overrides
                .insert(canonicalize_legacy_build_id(&key).to_string());
        }
        let old_quests = std::mem::take(&mut self.quest_choices_by_build);
        for (key, qmap) in old_quests {
            let canonical = canonicalize_legacy_build_id(&key).to_string();
            let entry = self.quest_choices_by_build.entry(canonical).or_default();
            for (cid, opt) in qmap {
                entry.entry(cid).or_insert(opt);
            }
        }

        self.v030_presets_migrated = true;
        true
    }

    /// One-time lossless read-only migration of legacy `v0.1.0`–`v0.2.3`
    /// `bonus_claims` (`<bonus_id>:<slot>`) into per-build `bonuses_by_build`
    /// (`v0.4.0 F4`, keeping `STATE_SCHEMA_VERSION = 1`).
    pub fn migrate_legacy_bonus_claims(&mut self) -> bool {
        let legacy = std::mem::take(&mut self.legacy_bonus_claims);
        if self.bonuses_migrated_v024 {
            return false;
        }
        if !self.bonuses_by_build.is_empty() {
            self.bonuses_migrated_v024 = true;
            return false;
        }
        if legacy.is_empty() {
            self.bonuses_migrated_v024 = true;
            return false;
        }

        let mut slot1_claimed = BTreeSet::new();
        let mut slot2_claimed = BTreeSet::new();
        for (raw_key, reg) in legacy {
            if !reg.claimed {
                continue;
            }
            let Some((bonus_id, slot_str)) = raw_key.split_once(':') else {
                continue;
            };
            if bonus_by_id(bonus_id).is_none() {
                continue;
            }
            match slot_str.to_ascii_lowercase().as_str() {
                "dj" | "player2" | "p2" => {
                    slot2_claimed.insert(bonus_id.to_string());
                }
                _ => {
                    slot1_claimed.insert(bonus_id.to_string());
                }
            }
        }

        let slot1_target = if !self.active_build_id.is_empty()
            && self.active_build_id != "minion_army_spirit_walker"
            && self.builds.iter().any(|b| b.id == self.active_build_id)
        {
            Some(self.active_build_id.clone())
        } else if self.builds.iter().any(|b| b.id == "ice_shot_deadeye") {
            Some("ice_shot_deadeye".to_string())
        } else if self.builds.iter().any(|b| b.id == "eclipse_blade_assassin") {
            Some("eclipse_blade_assassin".to_string())
        } else {
            self.builds.first().map(|b| b.id.clone())
        };

        let slot2_target = if self
            .builds
            .iter()
            .any(|b| b.id == "minion_army_spirit_walker")
        {
            Some("minion_army_spirit_walker".to_string())
        } else if !self.active_build_id.is_empty()
            && self.builds.iter().any(|b| b.id == self.active_build_id)
        {
            Some(self.active_build_id.clone())
        } else {
            self.builds.first().map(|b| b.id.clone())
        };

        let mut migrated = false;
        if !slot1_claimed.is_empty()
            && let Some(target_id) = slot1_target
        {
            self.bonuses_by_build
                .entry(target_id)
                .or_default()
                .extend(slot1_claimed);
            migrated = true;
        }
        if !slot2_claimed.is_empty()
            && let Some(target_id) = slot2_target
        {
            self.bonuses_by_build
                .entry(target_id)
                .or_default()
                .extend(slot2_claimed);
            migrated = true;
        }

        self.bonuses_migrated_v024 = true;
        migrated
    }

    /// Startup self-healing sanitization (`v0.4.0` bugfix): clears any stale
    /// `active_zone_prompt` whose `bonus_id` is unknown, already claimed, or
    /// previously dismissed for the active build. Returns `true` if state changed.
    pub fn sanitize_active_zone_prompt(&mut self) -> bool {
        let should_clear = self.active_zone_prompt.as_ref().is_some_and(|prompt| {
            bonus_by_id(&prompt.bonus_id).is_none()
                || self.is_active_build_bonus_claimed(&prompt.bonus_id)
                || self.is_active_build_bonus_dismissed(&prompt.bonus_id)
        });
        if should_clear {
            self.active_zone_prompt = None;
            true
        } else {
            false
        }
    }

    /// Startup self-healing sanitization for cross-character state leakage:
    /// - Clears dangling `last_local_log_build_id` pointing to deleted builds.
    /// - Restores authoritative bound `BuildPack::character_name` over any
    ///   contradicting `build_progress[id].character_name`.
    /// - Clears stale mismatched `zone_id`/`area_level` when `zone_id` and
    ///   `friendly_zone` disagree on campaign Act (e.g. stale Act 3 `G3_1` paired
    ///   with Act 1 `Clearfell Encampment`).
    /// - Clears physically impossible high-Act leaked zones (e.g. Lv 13 character
    ///   holding Act 3 `area_level 33` from a higher-level sibling character).
    /// - Re-synchronizes `local_status` with `active_build` and its `build_progress`.
    ///
    /// Returns `true` if any persisted state field was repaired.
    pub fn sanitize_cross_character_state(&mut self) -> bool {
        let mut changed = false;

        if let Some(last_id) = self.last_local_log_build_id.as_deref()
            && !self.builds.iter().any(|b| b.id == last_id)
        {
            self.last_local_log_build_id = None;
            changed = true;
        }

        let bound_chars: HashMap<String, Option<String>> = self
            .builds
            .iter()
            .map(|b| (b.id.clone(), b.character_name.clone()))
            .collect();

        for (bid, prog) in &mut self.build_progress {
            if let Some(Some(bound)) = bound_chars.get(bid)
                && prog
                    .character_name
                    .as_deref()
                    .is_some_and(|saved| !saved.eq_ignore_ascii_case(bound))
            {
                prog.character_name = Some(bound.clone());
                changed = true;
            }

            let zone_act = prog
                .zone_id
                .as_deref()
                .and_then(infer_live_act_from_zone_id);
            let friendly_act = prog
                .friendly_zone
                .as_deref()
                .and_then(infer_live_act_from_friendly_zone);

            if let (Some(za), Some(fa)) = (zone_act, friendly_act)
                && za != fa
            {
                prog.zone_id = None;
                prog.area_level = None;
                prog.last_campaign_act = Some(fa);
                changed = true;
            } else if prog.level > 1 {
                let expected_act = expected_campaign_act_for_level(prog.level);
                let impossible_zone_leak = zone_act.is_some_and(|za| {
                    prog.area_level
                        .is_some_and(|al| al >= prog.level.saturating_add(15))
                        && za > expected_act.saturating_add(1)
                });
                if impossible_zone_leak {
                    prog.zone_id = None;
                    prog.area_level = None;
                    prog.friendly_zone = None;
                    if prog.last_campaign_act == zone_act {
                        prog.last_campaign_act = None;
                    }
                    changed = true;
                } else if prog.zone_id.is_none()
                    && prog.friendly_zone.is_none()
                    && prog
                        .last_campaign_act
                        .is_some_and(|a| a > expected_act.saturating_add(1))
                {
                    prog.last_campaign_act = None;
                    changed = true;
                }
            }
        }

        if let Some((act_id, act_name, act_char)) = self
            .active_build()
            .map(|b| (b.id.clone(), b.name.clone(), b.character_name.clone()))
        {
            let before = self.local_status.clone();
            let saved_filter = self.local_status.filter_last_reloaded.clone();
            let saved_updated_at = self.local_status.updated_at_ms;
            self.restore_build_progress_into_local_status(&act_id, &act_name, act_char.as_deref());
            self.local_status.filter_last_reloaded = saved_filter;
            self.local_status.updated_at_ms = saved_updated_at;
            if self.local_status != before {
                changed = true;
            }
        }

        changed
    }

    /// Returns the persisted byte offset watermark for `log_path`, if it matches.
    pub fn watermark_offset_for(&self, log_path: &std::path::Path) -> Option<u64> {
        self.client_log_watermark
            .as_ref()
            .filter(|w| w.log_path == log_path)
            .map(|w| w.byte_offset)
    }

    /// Updates the persisted `Client.txt` byte watermark; returns `true` if it changed.
    pub fn set_client_log_watermark(&mut self, log_path: PathBuf, byte_offset: u64) -> bool {
        let next = Some(ClientLogWatermark {
            log_path,
            byte_offset,
        });
        if self.client_log_watermark == next {
            return false;
        }
        self.client_log_watermark = next;
        true
    }

    /// Refreshes embedded [`BuildSource::BundledPreset`] packs inside a loaded
    /// session while preserving user customizations and character bindings.
    pub fn refresh_bundled_presets(&mut self) {
        let fresh_by_id: HashMap<String, BuildPack> = bundled_build_packs()
            .into_iter()
            .filter(|p| !self.deleted_starter_build_ids.contains(&p.id))
            .map(|p| (p.id.clone(), p))
            .collect();

        let embedded_tree = load_embedded_tree().ok();
        let mut carried_milestone_overrides: Vec<(String, u32)> = Vec::new();
        let mut upgraded_bracket_index_maps: HashMap<String, HashMap<usize, usize>> =
            HashMap::new();

        for existing in &mut self.builds {
            if existing.source != BuildSource::BundledPreset {
                continue;
            }
            if existing.user_modified {
                continue;
            }
            if self.deleted_starter_build_ids.contains(&existing.id) {
                continue;
            }
            let Some(fresh) = fresh_by_id.get(&existing.id) else {
                continue;
            };

            let mut old_idx_to_new_idx: HashMap<usize, usize> = HashMap::new();
            for (old_idx, old_b) in existing.brackets.iter().enumerate() {
                let mapped_id = map_legacy_starter_bracket_id(&existing.id, &old_b.id);
                if let Some(new_idx) = fresh.brackets.iter().position(|nb| nb.id == mapped_id) {
                    old_idx_to_new_idx.insert(old_idx, new_idx);
                }
            }
            upgraded_bracket_index_maps.insert(existing.id.clone(), old_idx_to_new_idx);

            let saved_character_name = existing.character_name.clone();
            let saved_name = existing.name.clone();
            let saved_user_renamed = existing.user_renamed;
            let saved_armor_defense_archetype = existing.armor_defense_archetype;
            let saved_allocated_passive_ids: HashSet<u32> = existing
                .brackets
                .iter()
                .flat_map(|b| b.passive_priority.iter())
                .filter(|m| m.allocated)
                .flat_map(|m| m.passive_ids.iter().copied())
                .collect();

            let mut upgraded = fresh.clone();
            upgraded.character_name = saved_character_name;
            upgraded.armor_defense_archetype = saved_armor_defense_archetype;
            if saved_user_renamed {
                upgraded.name = saved_name;
                upgraded.user_renamed = true;
            }

            let mut target_custom_regexes: Vec<Vec<String>> =
                vec![Vec::new(); upgraded.brackets.len()];
            let mut target_custom_notes: Vec<Vec<String>> =
                vec![Vec::new(); upgraded.brackets.len()];

            for old_bracket in &existing.brackets {
                let old_regex = old_bracket.vendor_regex.as_str();
                let has_custom_regex = !old_regex.trim().is_empty()
                    && !is_shipped_bundled_default_regex(&existing.id, old_regex);

                let old_notes = old_bracket.notes.as_str();
                let has_custom_notes = !old_notes.trim().is_empty()
                    && !is_shipped_bundled_default_notes(&existing.id, old_notes);

                if !has_custom_regex && !has_custom_notes {
                    continue;
                }

                let old_span = (old_bracket.min_level, old_bracket.max_level);
                for target_idx in overlapping_target_bracket_indices(old_span, &upgraded.brackets) {
                    if has_custom_regex {
                        target_custom_regexes[target_idx].push(old_bracket.vendor_regex.clone());
                    }
                    if has_custom_notes {
                        target_custom_notes[target_idx].push(old_bracket.notes.clone());
                    }
                }
            }

            for (target_idx, bracket) in upgraded.brackets.iter_mut().enumerate() {
                let mut overflow_regex_note: Option<String> = None;
                if !target_custom_regexes[target_idx].is_empty() {
                    let (merged_rx, overflow_terms) =
                        merge_custom_vendor_regexes(&target_custom_regexes[target_idx]);
                    bracket.vendor_regex = merged_rx;
                    if !overflow_terms.is_empty() {
                        overflow_regex_note = Some(format!(
                            "Preserved overflow vendor regex: {}",
                            overflow_terms.join("|")
                        ));
                    }
                }
                if !target_custom_notes[target_idx].is_empty() {
                    bracket.notes = merge_custom_notes(&target_custom_notes[target_idx]);
                }
                if let Some(overflow_note) = overflow_regex_note
                    && !bracket
                        .notes
                        .lines()
                        .any(|line| line.trim() == overflow_note)
                {
                    if !bracket.notes.is_empty() {
                        bracket.notes.push('\n');
                    }
                    bracket.notes.push_str(&overflow_note);
                }
            }

            let mut matched_milestone_pids: HashSet<u32> = HashSet::new();
            for fresh_bracket in &mut upgraded.brackets {
                for milestone in &mut fresh_bracket.passive_priority {
                    if !milestone.passive_ids.is_empty()
                        && milestone
                            .passive_ids
                            .iter()
                            .any(|pid| saved_allocated_passive_ids.contains(pid))
                    {
                        milestone.allocated = true;
                        for &pid in &milestone.passive_ids {
                            if saved_allocated_passive_ids.contains(&pid) {
                                matched_milestone_pids.insert(pid);
                            }
                        }
                    }
                }
            }

            if let Some(graph) = embedded_tree {
                for &pid in &saved_allocated_passive_ids {
                    if !matched_milestone_pids.contains(&pid)
                        && graph.index_by_skill_id(pid).is_some()
                    {
                        carried_milestone_overrides.push((existing.id.clone(), pid));
                    }
                }
            }

            *existing = upgraded;
        }

        for (build_id, pid) in carried_milestone_overrides {
            let ov = self.manual_passive_overrides.entry(build_id).or_default();
            if !ov.removed.contains(&pid) {
                ov.added.insert(pid);
            }
        }

        if let Some(active) = self.builds.iter().find(|b| b.id == self.active_build_id) {
            self.local_status.build_id = Some(active.id.clone());
            self.local_status.build_name = Some(active.name.clone());
        }

        let valid_bracket_ids: HashMap<String, HashMap<String, usize>> = self
            .builds
            .iter()
            .map(|b| {
                (
                    b.id.clone(),
                    b.brackets
                        .iter()
                        .enumerate()
                        .map(|(i, bk)| (bk.id.clone(), i))
                        .collect(),
                )
            })
            .collect();
        for (bid, prog) in &mut self.build_progress {
            if let Some(saved_bk) = prog.active_bracket_id.clone() {
                let mapped = map_legacy_starter_bracket_id(bid, &saved_bk).to_string();
                if let Some(id_map) = valid_bracket_ids.get(bid) {
                    if let Some(&new_idx) = id_map.get(&mapped) {
                        prog.active_bracket_id = Some(mapped);
                        if let Some(idx_map) = upgraded_bracket_index_maps.get(bid)
                            && let Some(old_step) = prog.selected_tree_step_idx
                        {
                            prog.selected_tree_step_idx =
                                idx_map.get(&old_step).copied().or(Some(new_idx));
                        }
                    } else {
                        prog.active_bracket_id = None;
                        prog.selected_tree_step_idx = None;
                    }
                }
            } else if let Some(old_step) = prog.selected_tree_step_idx
                && let Some(idx_map) = upgraded_bracket_index_maps.get(bid)
                && let Some(&mapped_step) = idx_map.get(&old_step)
            {
                prog.selected_tree_step_idx = Some(mapped_step);
            }
        }

        if self.build_progress.is_empty() {
            let status_class = self.local_status.class_name.as_deref();
            let active_accepts = status_class
                .is_some_and(|cls| self.active_build().is_some_and(|b| b.accepts_class(cls)));
            let other_log_local = self
                .last_local_log_build_id
                .as_deref()
                .filter(|&log_id| log_id != self.active_build_id)
                .and_then(|log_id| {
                    self.builds
                        .iter()
                        .find(|b| {
                            b.id == log_id
                                && status_class.is_some_and(|cls| b.accepts_class(cls))
                                && !active_accepts
                        })
                        .map(|b| b.id.clone())
                });
            if let Some(log_bid) = other_log_local {
                self.seed_build_progress_from_status(&log_bid);
                if let Some((act_id, act_name, act_char)) = self
                    .active_build()
                    .map(|b| (b.id.clone(), b.name.clone(), b.character_name.clone()))
                {
                    self.restore_build_progress_into_local_status(
                        &act_id,
                        &act_name,
                        act_char.as_deref(),
                    );
                }
            } else if !self.active_build_id.is_empty() && self.active_build().is_some() {
                self.sync_active_build_progress_from_status();
            }
        } else if !self.active_build_id.is_empty()
            && !self.build_progress.contains_key(&self.active_build_id)
            && self.active_build().is_some()
        {
            self.sync_active_build_progress_from_status();
        }
    }

    /// Returns whether `bonus_id` is completed on `build_id` (`v0.2.4`).
    pub fn is_build_bonus_claimed(&self, build_id: &str, bonus_id: &str) -> bool {
        self.bonuses_by_build
            .get(build_id)
            .is_some_and(|set| set.contains(bonus_id))
    }

    /// Returns whether `bonus_id` is completed on the currently selected build.
    pub fn is_active_build_bonus_claimed(&self, bonus_id: &str) -> bool {
        self.is_build_bonus_claimed(&self.active_build_id, bonus_id)
    }

    /// Returns whether `bonus_id` was explicitly dismissed as a zone popup for `build_id` (`v0.4.0`).
    pub fn is_build_bonus_dismissed(&self, build_id: &str, bonus_id: &str) -> bool {
        self.dismissed_zone_bonuses_by_build
            .get(build_id)
            .is_some_and(|set| set.contains(bonus_id))
    }

    /// Returns whether `bonus_id` was explicitly dismissed as a zone popup for the active build (`v0.4.0`).
    pub fn is_active_build_bonus_dismissed(&self, bonus_id: &str) -> bool {
        self.is_build_bonus_dismissed(&self.active_build_id, bonus_id)
    }

    /// Returns the number of completed catalog bonuses on the currently selected build.
    pub fn active_build_claimed_bonus_count(&self) -> usize {
        self.bonuses_by_build
            .get(&self.active_build_id)
            .map(|set| set.iter().filter(|id| bonus_by_id(id).is_some()).count())
            .unwrap_or(0)
    }

    /// Returns the aggregated KPI totals for the currently selected build.
    pub fn active_build_claimed_totals(&self) -> BonusRewardSummary {
        self.bonuses_by_build
            .get(&self.active_build_id)
            .map(claimed_totals_for_ids)
            .unwrap_or_default()
    }

    /// Returns the currently selected [`BuildPack`], if present.
    pub fn active_build(&self) -> Option<&BuildPack> {
        self.builds.iter().find(|b| b.id == self.active_build_id)
    }

    /// Returns a mutable reference to the currently selected [`BuildPack`].
    pub fn active_build_mut(&mut self) -> Option<&mut BuildPack> {
        let id = self.active_build_id.clone();
        self.builds.iter_mut().find(|b| b.id == id)
    }

    /// Returns the active [`LevelBracket`] for the local player's current level.
    pub fn active_bracket(&self) -> Option<&LevelBracket> {
        self.active_build()?
            .bracket_for_level(self.local_status.level)
    }

    /// Returns the active bracket index for the local player's current level.
    pub fn active_bracket_index(&self) -> Option<usize> {
        self.active_build()?
            .bracket_index_for_level(self.local_status.level)
    }

    fn seed_build_progress_from_status(&mut self, target_build_id: &str) {
        if target_build_id.is_empty() {
            return;
        }
        let Some(bound_char) = self
            .builds
            .iter()
            .find(|b| b.id == target_build_id)
            .map(|b| b.character_name.clone())
        else {
            return;
        };
        let bid = target_build_id.to_string();
        let entry = self.build_progress.entry(bid.clone()).or_default();
        entry.character_name = bound_char.or_else(|| self.local_status.character_name.clone());
        entry.class_name = self.local_status.class_name.clone();
        entry.level = self.local_status.level.max(1);
        entry.zone_id = self.local_status.zone_id.clone();
        entry.friendly_zone = self.local_status.friendly_zone.clone();
        entry.area_level = self.local_status.area_level;
        if entry.is_default() {
            self.build_progress.remove(&bid);
        }
    }

    /// Snapshots `self.local_status` into `self.build_progress[self.active_build_id]`,
    /// preserving any saved `active_bracket_id` and `selected_tree_step_idx` (`v0.3.3`).
    pub fn sync_active_build_progress_from_status(&mut self) {
        let bid = self.active_build_id.clone();
        self.seed_build_progress_from_status(&bid);
    }

    fn restore_build_progress_into_local_status(
        &mut self,
        pack_id: &str,
        pack_name: &str,
        pack_char: Option<&str>,
    ) {
        if let Some(prog) = self.build_progress.get(pack_id).cloned() {
            self.local_status.character_name =
                pack_char.map(str::to_string).or(prog.character_name);
            self.local_status.class_name = prog.class_name;
            self.local_status.level = prog.level.max(1);
            self.local_status.zone_id = prog.zone_id;
            self.local_status.friendly_zone = prog.friendly_zone;
            self.local_status.area_level = prog.area_level;
        } else {
            self.local_status.character_name = pack_char.map(str::to_string);
            self.local_status.class_name = None;
            self.local_status.level = 1;
            self.local_status.zone_id = None;
            self.local_status.friendly_zone = None;
            self.local_status.area_level = None;
        }
        self.local_status.build_id = Some(pack_id.to_string());
        self.local_status.build_name = Some(pack_name.to_string());
    }

    /// Returns the saved bracket index for the active build, preferring its
    /// persisted `active_bracket_id`, then `default_active_stage_idx` when
    /// at level 1, and falling back to its saved character level (`v0.3.3`/`v0.5.0`).
    pub fn saved_bracket_index_for_active_build(&self) -> Option<usize> {
        let build = self.active_build()?;
        if let Some(prog) = self.build_progress.get(&build.id)
            && let Some(saved_id) = prog.active_bracket_id.as_deref()
            && let Some(idx) = build.brackets.iter().position(|b| b.id == saved_id)
        {
            return Some(idx);
        }
        if self.local_status.level <= 1
            && let Some(def_idx) = build.default_active_stage_idx
            && !build.brackets.is_empty()
        {
            return Some(def_idx.min(build.brackets.len() - 1));
        }
        build.bracket_index_for_level(self.local_status.level)
    }

    /// Returns the saved passive tree step index for the active build, if persisted (`v0.3.3`).
    pub fn saved_tree_step_index_for_active_build(&self) -> Option<usize> {
        let build = self.active_build()?;
        let step_len = if !build.tree_steps.is_empty() {
            build.tree_steps.len()
        } else {
            build.brackets.len()
        };
        if step_len == 0 {
            return None;
        }
        self.build_progress
            .get(&build.id)
            .and_then(|prog| prog.selected_tree_step_idx)
            .map(|idx| idx.min(step_len - 1))
    }

    /// Returns the effective taken passive set for `build_id`:
    /// `(live_allocated_passives[build_id] \ manual.removed) ∪ manual.added` (`v0.2.5 F1`).
    pub fn effective_allocated_passives(&self, build_id: &str) -> BTreeSet<u32> {
        let mut effective = self
            .live_allocated_passives
            .get(build_id)
            .cloned()
            .unwrap_or_default();
        if let Some(manual) = self.manual_passive_overrides.get(build_id) {
            for &id in &manual.removed {
                effective.remove(&id);
            }
            for &id in &manual.added {
                effective.insert(id);
            }
        }
        effective
    }

    /// Returns `true` when `build_id` has any non-empty manual passive overrides.
    pub fn has_manual_passive_overrides(&self, build_id: &str) -> bool {
        self.manual_passive_overrides
            .get(build_id)
            .is_some_and(|m| !m.is_empty())
    }

    fn set_manual_passive_taken(&mut self, build_id: &str, skill_id: u32, taken: bool) -> bool {
        let in_live = self
            .live_allocated_passives
            .get(build_id)
            .is_some_and(|set| set.contains(&skill_id));
        let mut changed = false;

        if taken {
            if let Some(manual) = self.manual_passive_overrides.get_mut(build_id) {
                changed |= manual.removed.remove(&skill_id);
                if !in_live {
                    changed |= manual.added.insert(skill_id);
                } else {
                    changed |= manual.added.remove(&skill_id);
                }
                if manual.is_empty() {
                    self.manual_passive_overrides.remove(build_id);
                }
            } else if !in_live {
                let entry = self
                    .manual_passive_overrides
                    .entry(build_id.to_string())
                    .or_default();
                changed |= entry.added.insert(skill_id);
            }
        } else if let Some(manual) = self.manual_passive_overrides.get_mut(build_id) {
            changed |= manual.added.remove(&skill_id);
            if in_live {
                changed |= manual.removed.insert(skill_id);
            } else {
                changed |= manual.removed.remove(&skill_id);
            }
            if manual.is_empty() {
                self.manual_passive_overrides.remove(build_id);
            }
        } else if in_live {
            let entry = self
                .manual_passive_overrides
                .entry(build_id.to_string())
                .or_default();
            changed |= entry.removed.insert(skill_id);
        }

        changed
    }

    fn prune_manual_passive_override_if_empty(&mut self, build_id: &str) {
        if self
            .manual_passive_overrides
            .get(build_id)
            .is_some_and(ManualPassiveOverrides::is_empty)
        {
            self.manual_passive_overrides.remove(build_id);
        }
    }

    /// Returns the equipped gear map for the currently active build, if any.
    pub fn active_equipped_gear(&self) -> Option<&BTreeMap<EquippedSlot, EquippedItem>> {
        self.equipped_gear.get(&self.active_build_id)
    }

    /// Returns the active [`WeaponSet`] (`Set1` or `Set2`) for the active build.
    pub fn active_weapon_set(&self) -> WeaponSet {
        self.active_weapon_set
            .get(&self.active_build_id)
            .copied()
            .unwrap_or(WeaponSet::Set1)
    }

    /// Returns whether `build_id` has observed a live (non-seed) `Client.txt` log event.
    pub fn has_live_log_for_build(&self, build_id: &str) -> bool {
        self.live_log_observed_builds.contains(build_id)
    }

    /// Returns explicit selectable `+5 Attribute` picks for `build_id`.
    pub fn selectable_attribute_picks_for(
        &self,
        build_id: &str,
    ) -> Option<&BTreeMap<u32, AttributeChoice>> {
        self.selectable_attribute_picks.get(build_id)
    }

    /// Returns explicit selectable `+5 Attribute` picks for the active build.
    pub fn active_selectable_attribute_picks(&self) -> Option<&BTreeMap<u32, AttributeChoice>> {
        self.selectable_attribute_picks_for(&self.active_build_id)
    }

    /// Returns additive manual stat offsets for `build_id` (defaulting to zero).
    pub fn manual_stat_offset_for(&self, build_id: &str) -> ManualStatOffset {
        self.manual_stat_offsets
            .get(build_id)
            .copied()
            .unwrap_or_default()
    }

    /// Returns additive manual stat offsets for the active build.
    pub fn active_manual_stat_offset(&self) -> ManualStatOffset {
        self.manual_stat_offset_for(&self.active_build_id)
    }

    /// Returns the persisted offline manual Level/Act override for `build_id`, if set.
    pub fn offline_override_for(&self, build_id: &str) -> Option<OfflineManualOverride> {
        self.offline_overrides.get(build_id).copied()
    }

    /// Returns the persisted offline manual Level/Act override for the active build.
    pub fn active_offline_override(&self) -> Option<OfflineManualOverride> {
        self.offline_override_for(&self.active_build_id)
    }

    /// Returns chosen Campaign Quest Choices for `build_id`.
    pub fn quest_choices_for(&self, build_id: &str) -> Option<&BTreeMap<String, String>> {
        self.quest_choices_by_build.get(build_id)
    }

    /// Returns chosen Campaign Quest Choices for the active build.
    pub fn active_quest_choices(&self) -> Option<&BTreeMap<String, String>> {
        self.quest_choices_for(&self.active_build_id)
    }

    /// Resolves effective level, [`ResistancePenaltyStage`], and precedence tier for `build_id`.
    pub fn effective_level_and_stage(
        &self,
        build_id: &str,
        selected_bracket: Option<&LevelBracket>,
    ) -> ResolvedLevelAndStage {
        let status = if build_id == self.active_build_id {
            self.local_status.clone()
        } else if let Some(prog) = self.build_progress.get(build_id) {
            PlayerStatus {
                character_name: prog.character_name.clone(),
                class_name: prog.class_name.clone(),
                level: prog.level,
                zone_id: prog.zone_id.clone(),
                friendly_zone: prog.friendly_zone.clone(),
                area_level: prog.area_level,
                build_id: Some(build_id.to_string()),
                build_name: None,
                filter_last_reloaded: None,
                updated_at_ms: 0,
            }
        } else {
            PlayerStatus::new()
        };
        let last_campaign_act = self
            .build_progress
            .get(build_id)
            .and_then(|p| p.last_campaign_act);
        resolve_effective_level_and_stage(
            &status,
            self.live_log_observed_builds.contains(build_id),
            self.offline_overrides.get(build_id).copied(),
            last_campaign_act,
            selected_bracket,
        )
    }

    /// Resolves effective level, [`ResistancePenaltyStage`], and precedence tier for the active build.
    pub fn active_effective_level_and_stage(
        &self,
        selected_bracket: Option<&LevelBracket>,
    ) -> ResolvedLevelAndStage {
        self.effective_level_and_stage(&self.active_build_id, selected_bracket)
    }

    /// Resolves the per-build campaign display Act (`1..=6`) honoring the exact
    /// 4-tier precedence (`Live > OfflineManual > Seeded > StageFallback`) so the
    /// Left Rail Act dropdown, Net Resists, Campaign Bonuses drawer, and Tab 1 Act
    /// tip always agree for `build_id`.
    pub fn display_act_for_build(
        &self,
        build_id: &str,
        selected_bracket: Option<&LevelBracket>,
    ) -> u8 {
        match self
            .effective_level_and_stage(build_id, selected_bracket)
            .stage
        {
            ResistancePenaltyStage::Act(act) => act.clamp(1, 6),
            ResistancePenaltyStage::Mapping => 6,
        }
    }

    /// Resolves the active build's campaign display Act (`1..=6`).
    pub fn active_display_act(&self, selected_bracket: Option<&LevelBracket>) -> u8 {
        self.display_act_for_build(&self.active_build_id, selected_bracket)
    }

    /// Computes the deterministic 6-source [`CharacterStatTally`] for `build_id`.
    pub fn character_stat_tally(
        &self,
        build_id: &str,
        graph: Option<&PassiveTreeGraph>,
        selected_bracket: Option<&LevelBracket>,
    ) -> Option<CharacterStatTally> {
        let pack = self.builds.iter().find(|b| b.id == build_id)?;
        let resolved = self.effective_level_and_stage(build_id, selected_bracket);
        let allocated = self.effective_allocated_passives(build_id);
        let empty_picks = BTreeMap::new();
        let picks = self
            .selectable_attribute_picks
            .get(build_id)
            .unwrap_or(&empty_picks);
        let empty_bonuses = BTreeSet::new();
        let bonuses = self
            .bonuses_by_build
            .get(build_id)
            .unwrap_or(&empty_bonuses);
        let empty_quests = BTreeMap::new();
        let quests = self
            .quest_choices_by_build
            .get(build_id)
            .unwrap_or(&empty_quests);
        let empty_gear = BTreeMap::new();
        let gear = self.equipped_gear.get(build_id).unwrap_or(&empty_gear);
        let ws = self
            .active_weapon_set
            .get(build_id)
            .copied()
            .unwrap_or(WeaponSet::Set1);
        let offset = self.manual_stat_offset_for(build_id);

        Some(compute_character_stat_tally(
            graph,
            pack,
            &allocated,
            picks,
            bonuses,
            quests,
            gear,
            ws,
            offset,
            resolved.stage,
        ))
    }

    /// Computes the deterministic 6-source [`CharacterStatTally`] for the active build.
    pub fn active_character_stat_tally(
        &self,
        graph: Option<&PassiveTreeGraph>,
        selected_bracket: Option<&LevelBracket>,
    ) -> Option<CharacterStatTally> {
        self.character_stat_tally(&self.active_build_id, graph, selected_bracket)
    }

    /// Returns `true` when `build_id` has an active Story 16 manual stage override
    /// (suppressing live `Client.txt` bracket auto-advance until `"Resume Live"`).
    pub fn is_manual_stage_override(&self, build_id: &str) -> bool {
        self.manual_stage_overrides.contains(build_id)
    }

    /// Resolves the character's authoritative level for `build_id` strictly from
    /// live log, offline manual override, or seeded log progress (never from the
    /// currently inspected progression stage).
    pub fn character_progress_level(&self, build_id: &str) -> Option<u8> {
        let is_live = self.live_log_observed_builds.contains(build_id);
        let prog_level = if build_id == self.active_build_id {
            self.local_status.level
        } else {
            self.build_progress
                .get(build_id)
                .map(|p| p.level)
                .unwrap_or(1)
        };
        if is_live {
            return Some(prog_level.clamp(1, 100));
        }
        if let Some(ov) = self.offline_overrides.get(build_id) {
            return Some(ov.level.clamp(1, 100));
        }
        let has_seeded_progress = if build_id == self.active_build_id {
            self.local_status.level > 1
                || self.local_status.zone_id.is_some()
                || self.local_status.friendly_zone.is_some()
        } else {
            self.build_progress
                .get(build_id)
                .is_some_and(|p| p.level > 1 || p.zone_id.is_some() || p.friendly_zone.is_some())
        };
        if has_seeded_progress {
            Some(prog_level.clamp(1, 100))
        } else {
            None
        }
    }

    /// Returns the Progression Stage (`brackets`) index matching the character's
    /// live/current level for `build_id`, independent of whichever stage is
    /// currently manually selected for inspection.
    pub fn live_stage_index_for_build(&self, build_id: &str) -> Option<usize> {
        let level = self.character_progress_level(build_id)?;
        let pack = self.builds.iter().find(|b| b.id == build_id)?;
        pack.bracket_index_for_level(level)
    }

    /// Returns `Some(level)` when `build_id` can show the `"Resume Live (Lv X)"` chip
    /// (manual stage override is active and live, offline-manual, or seeded character
    /// progress exists).
    pub fn live_resume_level(&self, build_id: &str) -> Option<u8> {
        if !self.manual_stage_overrides.contains(build_id) {
            return None;
        }
        self.character_progress_level(build_id)
    }

    /// Returns the graph node index of the first allocated selectable `+5 Attribute`
    /// node on `build_id` that is currently unpicked (`?`), ordered by the active
    /// stage's passive order (falling back to ascending `skill_id`).
    pub fn first_unpicked_allocated_attribute_node(
        &self,
        build_id: &str,
        graph: &PassiveTreeGraph,
        stage_idx: Option<usize>,
    ) -> Option<usize> {
        let allocated = self.effective_allocated_passives(build_id);
        if allocated.is_empty() {
            return None;
        }
        let picks = self.selectable_attribute_picks.get(build_id);
        let is_unpicked_attr = |skill_id: u32| -> Option<usize> {
            if picks.and_then(|m| m.get(&skill_id)).is_some() {
                return None;
            }
            let idx = graph.index_by_skill_id(skill_id)?;
            if graph.nodes[idx].is_attribute {
                Some(idx)
            } else {
                None
            }
        };

        if let Some(pack) = self.builds.iter().find(|b| b.id == build_id) {
            let bracket = stage_idx
                .and_then(|i| pack.brackets.get(i))
                .or_else(|| pack.brackets.last());
            if let Some(bk) = bracket {
                for &sid in &bk.passive_node_ids {
                    if allocated.contains(&sid)
                        && let Some(idx) = is_unpicked_attr(sid)
                    {
                        return Some(idx);
                    }
                }
            }
        }
        for &sid in &allocated {
            if let Some(idx) = is_unpicked_attr(sid) {
                return Some(idx);
            }
        }
        None
    }

    /// Creates a brand-new blank Build Loadout with default Act 1–6 + Mapping stages,
    /// selects it, and returns `(created_build_id, effects)`.
    pub fn create_blank_loadout(
        &mut self,
        name: &str,
        class_name: &str,
        ascendancy: Option<&str>,
        armor_defense_archetype: Option<ArmorDefenseArchetype>,
    ) -> (String, Vec<SessionEffect>) {
        let clean_name =
            sanitize_display_name(name, 48).unwrap_or_else(|| "Custom Build".to_string());
        let clean_class =
            sanitize_display_name(class_name, 32).unwrap_or_else(|| "Ranger".to_string());
        let clean_asc = ascendancy.and_then(|a| sanitize_display_name(a, 32));
        let mut accepted_class_names = vec![clean_class];
        if let Some(asc) = &clean_asc
            && !accepted_class_names
                .iter()
                .any(|c| c.eq_ignore_ascii_case(asc))
        {
            accepted_class_names.push(asc.clone());
        }
        let base_slug = slugify_build_id(&clean_name);

        let mut pack = BuildPack {
            id: base_slug,
            name: clean_name,
            author: "Custom".to_string(),
            accepted_class_names,
            ascendancy: clean_asc,
            character_name: None,
            source: BuildSource::CustomJson,
            source_url: None,
            brackets: Vec::new(),
            tree_steps: Vec::new(),
            raw_ggg_doc: None,
            user_renamed: true,
            user_modified: true,
            recommended_quest_choices: BTreeMap::new(),
            recommended_attribute_hints: BTreeMap::new(),
            default_active_stage_idx: Some(0),
            guide_notes: BTreeMap::new(),
            loot_filter_links: Vec::new(),
            armor_defense_archetype: None,
            raw_pob2_xml_b64_gz: None,
        };
        let class_default = default_armor_defense_archetype_for_build(&pack);
        pack.armor_defense_archetype =
            armor_defense_archetype.filter(|&arch| arch != class_default);
        disambiguate_imported_pack_id(&self.builds, &mut pack);
        let id = pack.id.clone();

        let default_acts: &[(u8, u8, &str, &str)] = &[
            (1, 15, "Act 1", "b1"),
            (16, 32, "Act 2", "b2"),
            (33, 45, "Act 3", "b3"),
            (46, 53, "Act 4", "b4"),
            (54, 60, "Act 5", "b5"),
            (61, 65, "Act 6", "b6"),
            (66, 100, "Mapping", "b7"),
        ];
        for &(min_l, max_l, act_hint, suffix) in default_acts {
            let gear_priorities = GearSlot::ALL
                .iter()
                .map(|&slot| GearSlotPriority {
                    slot,
                    recommended_base: None,
                    base_implicit_advice: None,
                    ranked_stats: default_blank_slot_stats(slot),
                    leveling_unique: None,
                })
                .collect();
            pack.brackets.push(LevelBracket {
                id: format!("{id}_{suffix}"),
                min_level: min_l,
                max_level: max_l,
                act_hint: act_hint.to_string(),
                skill_links: Vec::new(),
                spirit_gems: Vec::new(),
                gear_priorities,
                spirit_gem_entries: Vec::new(),
                passive_priority: Vec::new(),
                passive_node_ids: Vec::new(),
                vendor_regex: String::new(),
                weapon_bases: Vec::new(),
                gear_stats: Vec::new(),
                notes: String::new(),
                pob2_reference_gear: BTreeMap::new(),
                stage_sections: BTreeMap::new(),
                pob2_spec_ordinal: None,
                pob2_skill_set_id: None,
            });
        }
        rebuild_tree_steps_for_build(&mut pack);

        self.builds.push(pack);
        let mut effects = vec![SessionEffect::PersistSnapshot];
        effects.extend(self.handle_select_build(&id));
        (id, effects)
    }

    /// Duplicates `build_id` as a plan-only copy suffixed `" (Copy)"` (`CustomJson`,
    /// `user_modified = true`, clean character state, preserving per-stage
    /// `pob2_reference_gear`, `recommended_quest_choices`, and `recommended_attribute_hints`).
    pub fn duplicate_build_pack(&mut self, build_id: &str) -> Option<(String, Vec<SessionEffect>)> {
        let source = self.builds.iter().find(|b| b.id == build_id)?.clone();
        let copy_name = build_copy_display_name(&source.name);
        let mut copy = source;
        copy.name = copy_name;
        copy.character_name = None;
        copy.source = BuildSource::CustomJson;
        copy.raw_ggg_doc = None;
        copy.user_renamed = true;
        copy.user_modified = true;
        for b in &mut copy.brackets {
            for m in &mut b.passive_priority {
                m.allocated = false;
            }
        }
        disambiguate_imported_pack_id(&self.builds, &mut copy);
        let new_id = copy.id.clone();

        self.builds.push(copy);
        let mut effects = vec![SessionEffect::PersistSnapshot];
        effects.extend(self.handle_select_build(&new_id));
        Some((new_id, effects))
    }

    /// Validates and imports a plan-only Build Loadout JSON envelope (`<= 2 MiB`),
    /// forcing `BuildSource::CustomJson` + `user_modified = true`, stripping any
    /// personal character binding, and reserving ALL canonical `STARTER_BUILD_IDS`
    /// (even deleted starters) during ID disambiguation.
    pub fn import_build_loadout_json(
        &mut self,
        raw_bytes: &[u8],
    ) -> Result<(String, Vec<SessionEffect>), String> {
        let env = parse_build_loadout_json(raw_bytes).map_err(|e| e.to_string())?;
        let mut pack = env.pack;
        if pack.id.trim().is_empty() {
            pack.id = slugify_build_id(&pack.name);
        }
        pack.name =
            sanitize_display_name(&pack.name, 48).unwrap_or_else(|| "Imported Build".to_string());
        pack.source = BuildSource::CustomJson;
        pack.user_modified = true;
        pack.user_renamed = true;
        pack.character_name = None;
        pack.raw_ggg_doc = None;
        for b in &mut pack.brackets {
            for m in &mut b.passive_priority {
                m.allocated = false;
            }
        }
        if pack.tree_steps.len() != pack.brackets.len() {
            rebuild_tree_steps_for_build(&mut pack);
        }
        disambiguate_imported_pack_id(&self.builds, &mut pack);
        let new_id = pack.id.clone();

        self.builds.push(pack);
        let mut effects = vec![SessionEffect::PersistSnapshot];
        effects.extend(self.handle_select_build(&new_id));
        Ok((new_id, effects))
    }

    /// Resolves `pob2_reference_gear` for `stage_idx` on `build_id` using the
    /// Ticket 06 fallback chain: selected stage -> nearest earlier non-empty stage
    /// -> first non-empty stage in the build.
    pub fn pob2_reference_gear_for(
        &self,
        build_id: &str,
        stage_idx: usize,
    ) -> Option<(usize, &BTreeMap<EquippedSlot, EquippedItem>)> {
        let pack = self.builds.iter().find(|b| b.id == build_id)?;
        resolve_pob2_reference_gear_for_stage(pack, stage_idx)
    }

    /// Lists live equipped slots on `build_id` that would be overwritten by
    /// loading PoB2 reference gear for `stage_idx`.
    pub fn pob2_reference_gear_conflicts(
        &self,
        build_id: &str,
        stage_idx: usize,
    ) -> Vec<EquippedSlot> {
        let Some((_, ref_gear)) = self.pob2_reference_gear_for(build_id, stage_idx) else {
            return Vec::new();
        };
        let Some(live) = self.equipped_gear.get(build_id) else {
            return Vec::new();
        };
        ref_gear
            .keys()
            .copied()
            .filter(|slot| live.contains_key(slot))
            .collect()
    }

    /// Evaluates equipped gear for the active build against `bracket_index`
    /// (or the effective level bracket when `None`) scoped to the active Weapon Set.
    pub fn evaluate_active_equipped_gear(
        &self,
        bracket_index: Option<usize>,
    ) -> GearEvaluationSummary {
        let Some(equipped) = self.active_equipped_gear() else {
            return GearEvaluationSummary::default();
        };
        if equipped.is_empty() {
            return GearEvaluationSummary::default();
        }
        let Some(build) = self.active_build() else {
            return GearEvaluationSummary::default();
        };
        let eff_for_bracket = self.active_effective_level_and_stage(None);
        let bracket = bracket_index
            .and_then(|idx| build.brackets.get(idx))
            .or_else(|| build.bracket_for_level(eff_for_bracket.level))
            .or_else(|| build.brackets.first());
        let Some(bracket) = bracket else {
            return GearEvaluationSummary::default();
        };
        let eval_level = resolve_affix_and_gear_level(
            self.active_effective_level_and_stage(Some(bracket)),
            Some(bracket),
        );
        evaluate_equipped_gear_for_weapon_set_at_level(
            equipped,
            self.active_weapon_set(),
            bracket,
            eval_level,
        )
    }

    /// Reads persisted Trade2 inspector preferences for `(build_id, bracket_id, slot)`.
    pub fn trade2_slot_prefs(
        &self,
        build_id: &str,
        bracket_id: &str,
        slot: EquippedSlot,
    ) -> Option<&Trade2SlotUserPrefs> {
        self.trade2_slot_preferences
            .get(build_id)
            .and_then(|by_bracket| by_bracket.get(bracket_id))
            .and_then(|by_slot| by_slot.get(&slot))
    }

    /// Returns a mutable entry for persisted Trade2 inspector preferences keyed by
    /// stable `(build_id, bracket_id, slot)`.
    pub fn trade2_slot_prefs_mut(
        &mut self,
        build_id: &str,
        bracket_id: &str,
        slot: EquippedSlot,
    ) -> &mut Trade2SlotUserPrefs {
        self.trade2_slot_preferences
            .entry(build_id.to_string())
            .or_default()
            .entry(bracket_id.to_string())
            .or_default()
            .entry(slot)
            .or_default()
    }

    /// Returns whether the user explicitly collapsed the Tab 1 `COMBOS & ROTATION`
    /// strip for `build_id` (defaults to `false` => expanded).
    pub fn is_rotations_strip_collapsed(&self, build_id: &str) -> bool {
        self.rotations_strip_collapsed_by_build
            .get(build_id)
            .copied()
            .unwrap_or(false)
    }

    /// Persists the user's collapse choice for the Tab 1 `COMBOS & ROTATION` strip.
    pub fn set_rotations_strip_collapsed(&mut self, build_id: &str, collapsed: bool) -> bool {
        let prev = self.is_rotations_strip_collapsed(build_id);
        if prev == collapsed {
            return false;
        }
        if collapsed {
            self.rotations_strip_collapsed_by_build
                .insert(build_id.to_string(), true);
        } else {
            self.rotations_strip_collapsed_by_build.remove(build_id);
        }
        true
    }

    fn active_has_equipped_gear(&self) -> bool {
        self.active_equipped_gear()
            .is_some_and(|map| !map.is_empty())
    }

    fn active_upgrade_priority_count(&self) -> usize {
        self.evaluate_active_equipped_gear(None)
            .upgrade_priority_count
    }

    /// Parses and routes pasted PoE 2 item tooltips into the active build's
    /// equipped gear map (using active Weapon Set and optional selected slot),
    /// returning both a user-facing [`GearPasteOutcome`] and deterministic
    /// [`SessionEffect`]s.
    pub fn apply_paste_equipped_gear_with_context(
        &mut self,
        raw_text: &str,
        target_slot: Option<EquippedSlot>,
        selected_slot: Option<EquippedSlot>,
        now_ms: u64,
    ) -> (GearPasteOutcome, Vec<SessionEffect>) {
        let parsed = parse_poe2_clipboard_items(raw_text);
        let mut outcome = GearPasteOutcome {
            equipped_slots: Vec::new(),
            skipped_non_equipment: parsed.skipped_non_equipment,
            errors: parsed.errors,
            upgrade_count: 0,
        };

        if parsed.items.is_empty() {
            outcome.upgrade_count = self.active_upgrade_priority_count();
            return (outcome, Vec::new());
        }

        let active_bracket = self.active_bracket().cloned();
        let active_ws = self.active_weapon_set();
        let build_id = self.active_build_id.clone();
        if build_id.is_empty() || self.active_build().is_none() {
            outcome
                .errors
                .push("No active build selected. Import or restore a build first.".to_string());
            return (outcome, Vec::new());
        }
        let mut changed = false;
        let is_single_item = parsed.items.len() == 1;

        // Transactional staging: mutate a clone of existing gear and commit ONLY
        // when at least one valid parsed item resolves cleanly to a slot so failed
        // or partial parses can never clear or corrupt existing equipped gear.
        let mut staged = self
            .equipped_gear
            .get(&build_id)
            .cloned()
            .unwrap_or_default();
        for (idx, item) in parsed.items.into_iter().enumerate() {
            let ts = now_ms.saturating_add(idx as u64);
            let sel_hint = if is_single_item { selected_slot } else { None };
            match resolve_target_slot_in_set(
                &item,
                target_slot,
                active_ws,
                sel_hint,
                &staged,
                active_bracket.as_ref(),
            ) {
                Ok(slot) => {
                    let name = item.item_name.clone();
                    staged.insert(slot, item.into_equipped(slot, ts));
                    outcome.equipped_slots.push((slot, name));
                    changed = true;
                }
                Err(err) => {
                    outcome.errors.push(err);
                }
            }
        }

        if changed && !staged.is_empty() {
            self.equipped_gear.insert(build_id, staged);
        }

        let upgrade_count = self.active_upgrade_priority_count();
        outcome.upgrade_count = upgrade_count;

        let effects = if changed {
            vec![
                SessionEffect::PersistSnapshot,
                SessionEffect::EquippedGearReevaluated { upgrade_count },
            ]
        } else {
            Vec::new()
        };
        (outcome, effects)
    }

    /// Parses and routes pasted PoE 2 item tooltips into the active build's
    /// equipped gear map, returning both a user-facing [`GearPasteOutcome`] and
    /// the deterministic [`SessionEffect`] list.
    pub fn apply_paste_equipped_gear(
        &mut self,
        raw_text: &str,
        target_slot: Option<EquippedSlot>,
        now_ms: u64,
    ) -> (GearPasteOutcome, Vec<SessionEffect>) {
        self.apply_paste_equipped_gear_with_context(raw_text, target_slot, None, now_ms)
    }

    /// Pure deterministic reducer returning explicit side-effect descriptions.
    pub fn apply(&mut self, event: SessionEvent) -> Vec<SessionEffect> {
        match event {
            SessionEvent::Log(log_event) => self.apply_log_event(log_event, false),
            SessionEvent::SeedLogEvents(events) => {
                for ev in events {
                    let _ = self.apply_log_event(ev, true);
                }
                Vec::new()
            }
            SessionEvent::SelectBuild { build_id } => self.handle_select_build(&build_id),
            SessionEvent::RenameBuildPack { build_id, new_name } => {
                self.handle_rename_build_pack(&build_id, &new_name)
            }
            SessionEvent::DeleteBuildPack { build_id } => self.handle_delete_build_pack(&build_id),
            SessionEvent::RestoreStarterBuilds => self.handle_restore_starter_builds(),
            SessionEvent::UpdateBracket {
                build_id,
                bracket_index,
                vendor_regex,
                notes,
            } => self.handle_update_bracket(&build_id, bracket_index, vendor_regex, notes),
            SessionEvent::TogglePassiveMilestone {
                build_id,
                bracket_index,
                milestone_id,
                allocated,
            } => self.handle_toggle_passive(&build_id, bracket_index, &milestone_id, allocated),
            SessionEvent::ToggleLiveAllocatedPassive { build_id, skill_id } => {
                let currently_taken = self
                    .effective_allocated_passives(&build_id)
                    .contains(&skill_id);
                if self.set_manual_passive_taken(&build_id, skill_id, !currently_taken) {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SetManualPassiveTaken {
                build_id,
                skill_id,
                taken,
            } => {
                if self.set_manual_passive_taken(&build_id, skill_id, taken) {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::MarkPassivePathTaken {
                build_id,
                skill_ids,
            } => {
                let mut changed = false;
                for skill_id in skill_ids {
                    changed |= self.set_manual_passive_taken(&build_id, skill_id, true);
                }
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SyncPassivesFromCount {
                build_id,
                ordered_step_ids,
                count,
            } => {
                let k = count.min(ordered_step_ids.len());
                let step_set: BTreeSet<u32> = ordered_step_ids.iter().copied().collect();
                let mut changed = false;
                for (idx, &skill_id) in ordered_step_ids.iter().enumerate() {
                    changed |= self.set_manual_passive_taken(&build_id, skill_id, idx < k);
                }
                let extras: Vec<u32> = self
                    .effective_allocated_passives(&build_id)
                    .into_iter()
                    .filter(|sid| !step_set.contains(sid))
                    .collect();
                for extra_id in extras {
                    changed |= self.set_manual_passive_taken(&build_id, extra_id, false);
                }
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::ResetManualPassives { build_id } => {
                if self.manual_passive_overrides.remove(&build_id).is_some() {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::RegisterBuildPack { mut pack, select } => {
                if pack.source == BuildSource::CustomJson
                    || (matches!(
                        pack.source,
                        BuildSource::GggBuildJson
                            | BuildSource::Pob2ShareCode
                            | BuildSource::MaxrollUrl
                    ) && !is_starter_build_id(&pack.id))
                {
                    disambiguate_imported_pack_id(&self.builds, &mut pack);
                }
                let pack_id = pack.id.clone();
                let pack_name = pack.name.clone();
                self.deleted_starter_build_ids.remove(&pack_id);
                if let Some(existing) = self.builds.iter_mut().find(|b| b.id == pack_id) {
                    *existing = pack;
                } else {
                    self.builds.push(pack);
                }
                let mut effects = vec![SessionEffect::PersistSnapshot];
                if select {
                    effects.extend(self.handle_select_build(&pack_id));
                } else if self.active_build_id == pack_id {
                    self.local_status.build_id = Some(pack_id);
                    self.local_status.build_name = Some(pack_name);
                }
                effects
            }
            SessionEvent::ToggleBuildBonus {
                build_id,
                bonus_id,
                claimed,
                now_ms: _,
            } => {
                if build_id.is_empty() || bonus_by_id(&bonus_id).is_none() {
                    return Vec::new();
                }
                let changed = if claimed {
                    self.bonuses_by_build
                        .entry(build_id.clone())
                        .or_default()
                        .insert(bonus_id.clone())
                } else if let Some(set) = self.bonuses_by_build.get_mut(&build_id) {
                    let removed = set.remove(&bonus_id);
                    if set.is_empty() {
                        self.bonuses_by_build.remove(&build_id);
                    }
                    removed
                } else {
                    false
                };

                // Root cause #2 fix (`v0.4.0`): claiming a bonus immediately clears
                // any matching `active_zone_prompt` on the active build and persists.
                let mut cleared_prompt = false;
                if claimed
                    && build_id == self.active_build_id
                    && self
                        .active_zone_prompt
                        .as_ref()
                        .is_some_and(|p| p.bonus_id == bonus_id)
                {
                    self.active_zone_prompt = None;
                    cleared_prompt = true;
                }

                if changed || cleared_prompt {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::UpdateTradeSettings(settings) => {
                if self.trade2_settings == settings {
                    return Vec::new();
                }
                self.trade2_settings = settings;
                vec![SessionEffect::PersistSnapshot]
            }
            SessionEvent::PasteEquippedGear {
                raw_text,
                target_slot,
                now_ms,
            } => {
                let (_, effects) = self.apply_paste_equipped_gear(&raw_text, target_slot, now_ms);
                effects
            }
            SessionEvent::ClearEquippedSlot { slot } => {
                let build_id = self.active_build_id.clone();
                let removed = self
                    .equipped_gear
                    .get_mut(&build_id)
                    .and_then(|m| m.remove(&slot))
                    .is_some();
                if self
                    .equipped_gear
                    .get(&build_id)
                    .is_some_and(BTreeMap::is_empty)
                {
                    self.equipped_gear.remove(&build_id);
                }
                if removed {
                    let upgrade_count = self.active_upgrade_priority_count();
                    vec![
                        SessionEffect::PersistSnapshot,
                        SessionEffect::EquippedGearReevaluated { upgrade_count },
                    ]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::ClearAllEquippedGear => {
                let build_id = self.active_build_id.clone();
                let removed = self
                    .equipped_gear
                    .remove(&build_id)
                    .is_some_and(|m| !m.is_empty());
                if removed {
                    vec![
                        SessionEffect::PersistSnapshot,
                        SessionEffect::EquippedGearReevaluated { upgrade_count: 0 },
                    ]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::RestoreEquippedGear {
                build_id,
                items,
                replace_all,
            } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let mut changed = false;
                if replace_all {
                    let mut normalized = BTreeMap::new();
                    for (slot, mut item) in items {
                        item.slot = slot;
                        normalized.insert(slot, item);
                    }
                    let existing = self.equipped_gear.get(&build_id);
                    if normalized.is_empty() {
                        changed = self
                            .equipped_gear
                            .remove(&build_id)
                            .is_some_and(|m| !m.is_empty());
                    } else if existing != Some(&normalized) {
                        self.equipped_gear.insert(build_id.clone(), normalized);
                        changed = true;
                    }
                } else {
                    if items.is_empty() {
                        return Vec::new();
                    }
                    let entry = self.equipped_gear.entry(build_id.clone()).or_default();
                    for (slot, mut item) in items {
                        // F1 guard: restore strictly into empty slots so Undo Clear
                        // can NEVER overwrite a newer equipped item.
                        if let std::collections::btree_map::Entry::Vacant(vacant) =
                            entry.entry(slot)
                        {
                            item.slot = slot;
                            vacant.insert(item);
                            changed = true;
                        }
                    }
                    if entry.is_empty() {
                        self.equipped_gear.remove(&build_id);
                    }
                }
                if changed {
                    let upgrade_count = if build_id == self.active_build_id {
                        self.active_upgrade_priority_count()
                    } else {
                        0
                    };
                    vec![
                        SessionEffect::PersistSnapshot,
                        SessionEffect::EquippedGearReevaluated { upgrade_count },
                    ]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::LoadPob2ReferenceGear {
                build_id,
                stage_idx,
                clear_other_slots,
            } => {
                let Some((_, ref_gear_cloned)) = self
                    .pob2_reference_gear_for(&build_id, stage_idx)
                    .map(|(idx, map)| (idx, map.clone()))
                else {
                    return Vec::new();
                };
                if ref_gear_cloned.is_empty() {
                    return Vec::new();
                }
                let entry = self.equipped_gear.entry(build_id.clone()).or_default();
                if clear_other_slots {
                    entry.clear();
                }
                for (slot, item) in ref_gear_cloned {
                    entry.insert(slot, item);
                }
                let upgrade_count = if build_id == self.active_build_id {
                    self.active_upgrade_priority_count()
                } else {
                    0
                };
                vec![
                    SessionEffect::PersistSnapshot,
                    SessionEffect::EquippedGearReevaluated { upgrade_count },
                ]
            }
            SessionEvent::SetActiveWeaponSet { weapon_set } => {
                if self.active_build_id.is_empty() || self.active_build().is_none() {
                    return Vec::new();
                }
                if self.active_weapon_set() == weapon_set {
                    return Vec::new();
                }
                if weapon_set == WeaponSet::Set1 {
                    self.active_weapon_set.remove(&self.active_build_id);
                } else {
                    self.active_weapon_set
                        .insert(self.active_build_id.clone(), weapon_set);
                }
                let upgrade_count = self.active_upgrade_priority_count();
                vec![
                    SessionEffect::PersistSnapshot,
                    SessionEffect::EquippedGearReevaluated { upgrade_count },
                ]
            }
            SessionEvent::SetBuildSelection {
                build_id,
                bracket_id,
                tree_step_idx,
            } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let entry = self.build_progress.entry(build_id.clone()).or_default();
                let mut changed = false;
                if entry.active_bracket_id != bracket_id {
                    entry.active_bracket_id = bracket_id;
                    changed = true;
                }
                if entry.selected_tree_step_idx != tree_step_idx {
                    entry.selected_tree_step_idx = tree_step_idx;
                    changed = true;
                }
                if build_id == self.active_build_id {
                    entry.character_name = self.local_status.character_name.clone();
                    entry.class_name = self.local_status.class_name.clone();
                    entry.level = self.local_status.level.max(1);
                    entry.zone_id = self.local_status.zone_id.clone();
                    entry.friendly_zone = self.local_status.friendly_zone.clone();
                    entry.area_level = self.local_status.area_level;
                }
                if entry.is_default() {
                    self.build_progress.remove(&build_id);
                }
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SetNeverSinkStrictness(strictness) => {
                if self.neversink_strictness == strictness {
                    return Vec::new();
                }
                self.neversink_strictness = strictness;
                vec![SessionEffect::PersistSnapshot]
            }
            SessionEvent::RecordNeverSinkDeployed(info) => {
                self.neversink_strictness = info.strictness;
                self.neversink_deployed = Some(info);
                // Clear prior [Item Filter] reload confirmation until a subsequent
                // Client.txt reload event is observed for this new deployment (`v0.4.0 F8`).
                self.local_status.filter_last_reloaded = None;
                vec![SessionEffect::PersistSnapshot]
            }
            SessionEvent::DismissZonePrompt => {
                // Root cause #1 fix (`v0.4.0`): record per-build dismissed
                // `(active_build_id, bonus_id)` and persist immediately so
                // repeated zone/scene lines never re-trigger the dismissed prompt.
                let Some(prompt) = self.active_zone_prompt.take() else {
                    return Vec::new();
                };
                if !self.active_build_id.is_empty() {
                    self.dismissed_zone_bonuses_by_build
                        .entry(self.active_build_id.clone())
                        .or_default()
                        .insert(prompt.bonus_id);
                }
                vec![SessionEffect::PersistSnapshot]
            }
            SessionEvent::SetSelectableAttributePick {
                build_id,
                skill_id,
                choice,
            } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let changed = match choice {
                    Some(attr) => {
                        let map = self
                            .selectable_attribute_picks
                            .entry(build_id.clone())
                            .or_default();
                        map.insert(skill_id, attr) != Some(attr)
                    }
                    None => {
                        if let Some(map) = self.selectable_attribute_picks.get_mut(&build_id) {
                            let removed = map.remove(&skill_id).is_some();
                            if map.is_empty() {
                                self.selectable_attribute_picks.remove(&build_id);
                            }
                            removed
                        } else {
                            false
                        }
                    }
                };
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SetManualStatOffset { build_id, offset } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let prev = self.manual_stat_offset_for(&build_id);
                if prev == offset {
                    return Vec::new();
                }
                if offset.is_zero() {
                    self.manual_stat_offsets.remove(&build_id);
                } else {
                    self.manual_stat_offsets.insert(build_id, offset);
                }
                vec![SessionEffect::PersistSnapshot]
            }
            SessionEvent::ResetManualStatOffset { build_id } => {
                if self.manual_stat_offsets.remove(&build_id).is_some() {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SetOfflineManualOverride {
                build_id,
                level,
                stage,
            } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let next = OfflineManualOverride { level, stage }.normalized();
                let had_live = self.live_log_observed_builds.remove(&build_id);
                let prev = self.offline_overrides.get(&build_id).copied();
                if prev == Some(next) && !had_live {
                    return Vec::new();
                }
                self.offline_overrides.insert(build_id, next);
                vec![SessionEffect::PersistSnapshot]
            }
            SessionEvent::ClearOfflineManualOverride { build_id } => {
                if self.offline_overrides.remove(&build_id).is_some() {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SetCampaignQuestChoice {
                build_id,
                choice_id,
                option_id,
            } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let Some(def) = quest_choice_by_id(&choice_id) else {
                    return Vec::new();
                };
                let canonical_choice_id = def.id.to_string();
                let mut changed = false;
                match option_id {
                    Some(raw_opt) => {
                        let Some(opt_def) = quest_choice_option(def.id, &raw_opt) else {
                            return Vec::new();
                        };
                        let map = self
                            .quest_choices_by_build
                            .entry(build_id.clone())
                            .or_default();
                        if map.get(&canonical_choice_id).map(String::as_str) != Some(opt_def.id) {
                            map.insert(canonical_choice_id, opt_def.id.to_string());
                            changed = true;
                        }
                        // Selecting a Venom Crypts option auto-claims `b10` (`02-Domain-Model.md`).
                        if def.id == "venom_crypts" {
                            let claimed = self
                                .bonuses_by_build
                                .entry(build_id.clone())
                                .or_default()
                                .insert(def.parent_bonus_id.to_string());
                            changed |= claimed;
                            if build_id == self.active_build_id
                                && self
                                    .active_zone_prompt
                                    .as_ref()
                                    .is_some_and(|p| p.bonus_id == def.parent_bonus_id)
                            {
                                self.active_zone_prompt = None;
                                changed = true;
                            }
                        }
                    }
                    None => {
                        if let Some(map) = self.quest_choices_by_build.get_mut(&build_id) {
                            if map.remove(&canonical_choice_id).is_some() {
                                changed = true;
                            }
                            if map.is_empty() {
                                self.quest_choices_by_build.remove(&build_id);
                            }
                        }
                    }
                }
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::CreateBlankLoadout {
                name,
                class_name,
                ascendancy,
                armor_defense_archetype,
            } => {
                let (_, fx) = self.create_blank_loadout(
                    &name,
                    &class_name,
                    ascendancy.as_deref(),
                    armor_defense_archetype,
                );
                fx
            }
            SessionEvent::SetBuildArmorDefenseArchetype {
                build_id,
                archetype,
            } => {
                let Some(pack) = self.builds.iter_mut().find(|b| b.id == build_id) else {
                    return Vec::new();
                };
                let class_default = default_armor_defense_archetype_for_build(pack);
                let canonical = archetype.filter(|&arch| arch != class_default);
                if pack.armor_defense_archetype != canonical {
                    pack.armor_defense_archetype = canonical;
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::DuplicateBuildPack { build_id } => self
                .duplicate_build_pack(&build_id)
                .map(|(_, fx)| fx)
                .unwrap_or_default(),
            SessionEvent::BindCharacter {
                build_id,
                character_name,
            } => self.handle_bind_character(&build_id, character_name),
            SessionEvent::UpdateStage {
                build_id,
                stage_idx,
                stage,
            } => self.handle_update_stage(&build_id, stage_idx, stage),
            SessionEvent::SplitStage {
                build_id,
                stage_idx,
                split_level,
            } => self.handle_split_stage(&build_id, stage_idx, split_level),
            SessionEvent::MergeAdjacentStages {
                build_id,
                first_stage_idx,
            } => self.handle_merge_adjacent_stages(&build_id, first_stage_idx),
            SessionEvent::ImportBuildLoadoutJson { raw_bytes } => self
                .import_build_loadout_json(&raw_bytes)
                .map(|(_, fx)| fx)
                .unwrap_or_default(),
            SessionEvent::SetManualStageOverride { build_id, manual } => {
                if build_id.is_empty() || !self.builds.iter().any(|b| b.id == build_id) {
                    return Vec::new();
                }
                let changed = if manual {
                    self.manual_stage_overrides.insert(build_id)
                } else {
                    self.manual_stage_overrides.remove(&build_id)
                };
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::ResumeLiveStage { build_id } => self.handle_resume_live_stage(&build_id),
        }
    }

    fn handle_select_build(&mut self, build_id: &str) -> Vec<SessionEffect> {
        let Some((pack_id, pack_name, pack_char)) = self
            .builds
            .iter()
            .find(|b| b.id == build_id)
            .map(|p| (p.id.clone(), p.name.clone(), p.character_name.clone()))
        else {
            return Vec::new();
        };

        if self.active_build_id != pack_id {
            self.sync_active_build_progress_from_status();
            self.active_build_id = pack_id.clone();
            self.restore_build_progress_into_local_status(
                &pack_id,
                &pack_name,
                pack_char.as_deref(),
            );
            self.active_zone_prompt = None;
            self.zone_follows_active_build = true;
            self.awaiting_character_after_login = false;
        } else {
            self.local_status.build_id = Some(pack_id);
            self.local_status.build_name = Some(pack_name);
            if let Some(char_name) = pack_char {
                self.local_status.character_name = Some(char_name);
            }
            self.zone_follows_active_build = true;
            self.awaiting_character_after_login = false;
        }

        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_rename_build_pack(&mut self, build_id: &str, new_name: &str) -> Vec<SessionEffect> {
        let Some(clean_name) = sanitize_display_name(new_name, 48) else {
            return Vec::new();
        };
        let Some(pack) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        if pack.name == clean_name && pack.user_renamed {
            return Vec::new();
        }
        pack.name = clean_name.clone();
        pack.user_renamed = true;
        if self.active_build_id == build_id {
            self.local_status.build_name = Some(clean_name);
        }
        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_delete_build_pack(&mut self, build_id: &str) -> Vec<SessionEffect> {
        let Some(pos) = self.builds.iter().position(|b| b.id == build_id) else {
            return Vec::new();
        };
        let removed = self.builds.remove(pos);
        let canonical = canonicalize_legacy_build_id(&removed.id).to_string();
        if is_starter_build_id(&canonical) {
            self.deleted_starter_build_ids.insert(canonical);
        }

        self.bonuses_by_build.remove(&removed.id);
        self.dismissed_zone_bonuses_by_build.remove(&removed.id);
        self.equipped_gear.remove(&removed.id);
        self.active_weapon_set.remove(&removed.id);
        self.live_allocated_passives.remove(&removed.id);
        self.manual_passive_overrides.remove(&removed.id);
        self.build_progress.remove(&removed.id);
        self.selectable_attribute_picks.remove(&removed.id);
        self.manual_stat_offsets.remove(&removed.id);
        self.offline_overrides.remove(&removed.id);
        self.manual_stage_overrides.remove(&removed.id);
        self.quest_choices_by_build.remove(&removed.id);
        self.trade2_slot_preferences.remove(&removed.id);
        self.rotations_strip_collapsed_by_build.remove(&removed.id);
        self.live_log_observed_builds.remove(&removed.id);
        if self.last_local_log_build_id.as_deref() == Some(removed.id.as_str()) {
            self.last_local_log_build_id = None;
        }

        if self.active_build_id == removed.id {
            if let Some((next_id, next_name, next_char)) = self
                .builds
                .first()
                .map(|p| (p.id.clone(), p.name.clone(), p.character_name.clone()))
            {
                self.active_build_id = next_id.clone();
                self.restore_build_progress_into_local_status(
                    &next_id,
                    &next_name,
                    next_char.as_deref(),
                );
                self.active_zone_prompt = None;
            } else {
                self.active_build_id.clear();
                self.local_status.build_id = None;
                self.local_status.build_name = None;
                self.local_status.character_name = None;
                self.local_status.class_name = None;
                self.local_status.level = 1;
                self.local_status.zone_id = None;
                self.local_status.friendly_zone = None;
                self.local_status.area_level = None;
                self.active_zone_prompt = None;
            }
        }

        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_restore_starter_builds(&mut self) -> Vec<SessionEffect> {
        let mut changed = !self.deleted_starter_build_ids.is_empty();
        self.deleted_starter_build_ids.clear();

        for starter in bundled_build_packs() {
            if !self.builds.iter().any(|b| b.id == starter.id) {
                self.builds.push(starter);
                changed = true;
            }
        }

        let active_valid = !self.active_build_id.is_empty()
            && self.builds.iter().any(|b| b.id == self.active_build_id);
        if !active_valid
            && let Some((sel_id, sel_name, sel_char)) = self
                .builds
                .iter()
                .find(|b| b.id == "ice_shot_deadeye")
                .or_else(|| self.builds.first())
                .map(|p| (p.id.clone(), p.name.clone(), p.character_name.clone()))
        {
            self.active_build_id = sel_id.clone();
            self.restore_build_progress_into_local_status(&sel_id, &sel_name, sel_char.as_deref());
            changed = true;
        }

        if !changed {
            return Vec::new();
        }

        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_update_bracket(
        &mut self,
        build_id: &str,
        bracket_index: usize,
        vendor_regex: Option<String>,
        notes: Option<String>,
    ) -> Vec<SessionEffect> {
        let Some(build) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        let Some(bracket) = build.brackets.get_mut(bracket_index) else {
            return Vec::new();
        };
        let mut changed = false;
        if let Some(regex) = vendor_regex
            && bracket.vendor_regex != regex
        {
            bracket.vendor_regex = regex;
            changed = true;
        }
        if let Some(new_notes) = notes
            && bracket.notes != new_notes
        {
            bracket.notes = new_notes;
            changed = true;
        }
        if changed {
            build.user_modified = true;
            vec![SessionEffect::PersistSnapshot]
        } else {
            Vec::new()
        }
    }

    fn handle_bind_character(
        &mut self,
        build_id: &str,
        character_name: Option<String>,
    ) -> Vec<SessionEffect> {
        let clean = character_name.and_then(|raw| sanitize_display_name(&raw, 40));
        let Some(build) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        if build.character_name == clean {
            return Vec::new();
        }
        build.character_name = clean.clone();
        if self.active_build_id == build_id {
            self.local_status.character_name = clean.clone();
        }
        if let Some(prog) = self.build_progress.get_mut(build_id) {
            prog.character_name = clean;
        }
        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_update_stage(
        &mut self,
        build_id: &str,
        stage_idx: usize,
        mut stage: LevelBracket,
    ) -> Vec<SessionEffect> {
        let Some(build) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        if stage_idx >= build.brackets.len() {
            return Vec::new();
        }
        stage.min_level = stage.min_level.clamp(1, 100);
        stage.max_level = stage.max_level.clamp(stage.min_level, 100);
        if build.brackets[stage_idx] == stage {
            return Vec::new();
        }
        build.brackets[stage_idx] = stage;
        build.user_modified = true;
        rebuild_tree_steps_for_build(build);
        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_split_stage(
        &mut self,
        build_id: &str,
        stage_idx: usize,
        split_level: u8,
    ) -> Vec<SessionEffect> {
        let Some(build) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        let Some(orig) = build.brackets.get(stage_idx).cloned() else {
            return Vec::new();
        };
        if split_level <= orig.min_level || split_level > orig.max_level {
            return Vec::new();
        }

        let lower_max = split_level.saturating_sub(1);
        let mut lower = orig.clone();
        lower.max_level = lower_max;
        lower.passive_node_ids = slice_passives_to_level_budget(&orig.passive_node_ids, lower_max);

        let mut upper = orig;
        upper.min_level = split_level;
        let base_upper_id = format!("{}_lv{}", lower.id, split_level);
        let mut upper_id = base_upper_id.clone();
        let mut suffix = 2u32;
        while build.brackets.iter().any(|b| b.id == upper_id) || upper_id == lower.id {
            upper_id = format!("{base_upper_id}_{suffix}");
            suffix = suffix.saturating_add(1);
        }
        upper.id = upper_id;

        if build.tree_steps.len() == build.brackets.len() {
            let mut upper_step = build.tree_steps[stage_idx].clone();
            build.tree_steps[stage_idx].id = lower.id.clone();
            upper_step.id = upper.id.clone();
            build.tree_steps.insert(stage_idx + 1, upper_step);
        }
        build.brackets[stage_idx] = lower;
        build.brackets.insert(stage_idx + 1, upper);
        build.user_modified = true;
        rebuild_tree_steps_for_build(build);
        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_merge_adjacent_stages(
        &mut self,
        build_id: &str,
        first_stage_idx: usize,
    ) -> Vec<SessionEffect> {
        let Some(build) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        if first_stage_idx + 1 >= build.brackets.len() {
            return Vec::new();
        }
        let first = &build.brackets[first_stage_idx];
        let second = &build.brackets[first_stage_idx + 1];

        let first_is_maps = is_mapping_bracket(first);
        let second_is_maps = is_mapping_bracket(second);
        let same_act = first_is_maps == second_is_maps
            && (first_is_maps || infer_act_from_bracket(first) == infer_act_from_bracket(second));
        let contiguous = first.max_level.saturating_add(1) == second.min_level;
        if !same_act || !contiguous {
            return Vec::new();
        }

        let merged_notes = {
            let a = first.notes.trim();
            let b = second.notes.trim();
            match (a.is_empty(), b.is_empty()) {
                (true, true) => String::new(),
                (false, true) => a.to_string(),
                (true, false) => b.to_string(),
                (false, false) if a == b => b.to_string(),
                (false, false) => format!("{a}\n{b}"),
            }
        };

        let mut merged = second.clone();
        merged.id = first.id.clone();
        merged.min_level = first.min_level;
        merged.max_level = second.max_level;
        if merged.vendor_regex.trim().is_empty() && !first.vendor_regex.trim().is_empty() {
            merged.vendor_regex = first.vendor_regex.clone();
        }
        if merged.pob2_reference_gear.is_empty() && !first.pob2_reference_gear.is_empty() {
            merged.pob2_reference_gear = first.pob2_reference_gear.clone();
        }
        merged.notes = merged_notes;

        let removed_id = build.brackets[first_stage_idx + 1].id.clone();
        let kept_id = merged.id.clone();
        if build.tree_steps.len() == build.brackets.len() {
            let second_step = build.tree_steps.remove(first_stage_idx + 1);
            let first_step = &mut build.tree_steps[first_stage_idx];
            first_step.id = kept_id.clone();
            first_step.weapon_set_nodes = second_step.weapon_set_nodes;
        }
        build.brackets[first_stage_idx] = merged;
        build.brackets.remove(first_stage_idx + 1);
        build.user_modified = true;
        rebuild_tree_steps_for_build(build);

        if let Some(prog) = self.build_progress.get_mut(build_id)
            && prog.active_bracket_id.as_deref() == Some(removed_id.as_str())
        {
            prog.active_bracket_id = Some(kept_id);
            prog.selected_tree_step_idx = Some(first_stage_idx);
        }

        vec![SessionEffect::PersistSnapshot]
    }

    fn handle_resume_live_stage(&mut self, build_id: &str) -> Vec<SessionEffect> {
        let Some(pack) = self.builds.iter().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        let was_manual = self.manual_stage_overrides.remove(build_id);
        let level = self.character_progress_level(build_id).unwrap_or_else(|| {
            if build_id == self.active_build_id {
                self.local_status.level
            } else {
                self.build_progress
                    .get(build_id)
                    .map(|p| p.level)
                    .unwrap_or(1)
            }
        });
        let target_idx = pack.bracket_index_for_level(level).unwrap_or(0);
        let target_id = pack.brackets.get(target_idx).map(|b| b.id.clone());
        let entry = self.build_progress.entry(build_id.to_string()).or_default();
        let mut changed = was_manual;
        if entry.active_bracket_id != target_id {
            entry.active_bracket_id = target_id;
            changed = true;
        }
        if entry.selected_tree_step_idx != Some(target_idx) {
            entry.selected_tree_step_idx = Some(target_idx);
            changed = true;
        }
        if changed {
            vec![SessionEffect::PersistSnapshot]
        } else {
            Vec::new()
        }
    }

    fn handle_toggle_passive(
        &mut self,
        build_id: &str,
        bracket_index: usize,
        milestone_id: &str,
        allocated: bool,
    ) -> Vec<SessionEffect> {
        let Some(build) = self.builds.iter_mut().find(|b| b.id == build_id) else {
            return Vec::new();
        };
        let Some(bracket) = build.brackets.get_mut(bracket_index) else {
            return Vec::new();
        };
        let Some(milestone) = bracket
            .passive_priority
            .iter_mut()
            .find(|m| m.id == milestone_id)
        else {
            return Vec::new();
        };
        if milestone.allocated == allocated {
            return Vec::new();
        }
        milestone.allocated = allocated;
        vec![SessionEffect::PersistSnapshot]
    }

    fn build_level_for_routing(&self, build_id: &str) -> u8 {
        let prog_lvl = self
            .build_progress
            .get(build_id)
            .map(|p| p.level)
            .unwrap_or(1);
        if build_id == self.active_build_id {
            prog_lvl.max(self.local_status.level)
        } else {
            prog_lvl
        }
    }

    fn is_build_character_confirmed(&self, build_id: &str) -> bool {
        if self
            .builds
            .iter()
            .find(|b| b.id == build_id)
            .is_some_and(|b| b.character_name.is_some())
        {
            return true;
        }
        if self
            .build_progress
            .get(build_id)
            .is_some_and(|p| p.character_name.is_some() || p.level > 1)
        {
            return true;
        }
        build_id == self.active_build_id
            && (self.local_status.character_name.is_some() || self.local_status.level > 1)
    }

    fn is_build_locally_established(&self, build_id: &str) -> bool {
        if self.is_build_character_confirmed(build_id) {
            return true;
        }
        self.live_allocated_passives
            .get(build_id)
            .is_some_and(|s| !s.is_empty())
    }

    fn build_effectively_holds_passive(&self, build_id: &str, skill_id: u32) -> bool {
        if let Some(manual) = self.manual_passive_overrides.get(build_id) {
            if manual.added.contains(&skill_id) {
                return true;
            }
            if manual.removed.contains(&skill_id) {
                return false;
            }
        }
        self.live_allocated_passives
            .get(build_id)
            .is_some_and(|s| s.contains(&skill_id))
    }

    fn log_zone_target(
        &mut self,
        incoming_area_level: Option<u8>,
        incoming_zone_id: Option<&str>,
    ) -> LogZoneTarget {
        let has_active = !self.active_build_id.is_empty() && self.active_build().is_some();
        let is_campaign_area =
            incoming_area_level.is_some() && incoming_zone_id.is_some_and(is_campaign_zone_id);
        let is_non_hideout_leveled_area = incoming_area_level.is_some()
            && incoming_zone_id.is_some_and(|z| !is_campaign_zone_id(z) && !is_hideout_zone_id(z));

        // After returning to the PoE 2 login / character-select screen, the first
        // campaign or uniquely identifiable leveled non-hideout zone identifies
        // which saved character logged in without overwriting an unrelated
        // character's saved zone. Hideouts (which always report area_level 65)
        // and ambiguous multi-character non-campaign zones are deferred until a
        // character-confirming event (campaign zone or level-up) arrives.
        if self.awaiting_character_after_login {
            if let (true, Some(area_lvl)) = (is_campaign_area, incoming_area_level) {
                self.awaiting_character_after_login = false;
                if has_active && !self.zone_follows_active_build {
                    let active_lvl = self.build_level_for_routing(&self.active_build_id);
                    if active_lvl > 1 {
                        let active_diff = active_lvl.abs_diff(area_lvl);
                        let mut best: Option<(String, u8, bool)> = None;
                        for b in &self.builds {
                            if b.id == self.active_build_id {
                                continue;
                            }
                            let sibling_lvl = self.build_level_for_routing(&b.id);
                            if sibling_lvl <= 1 {
                                continue;
                            }
                            let diff = sibling_lvl.abs_diff(area_lvl);
                            match &mut best {
                                None => best = Some((b.id.clone(), diff, false)),
                                Some((best_id, best_diff, tied)) => {
                                    if diff < *best_diff {
                                        *best_id = b.id.clone();
                                        *best_diff = diff;
                                        *tied = false;
                                    } else if diff == *best_diff {
                                        *tied = true;
                                    }
                                }
                            }
                        }
                        if let Some((best_id, best_diff, false)) = best
                            && best_diff < active_diff
                            && active_diff >= 10
                        {
                            self.last_local_log_build_id = Some(best_id.clone());
                            self.zone_follows_active_build = false;
                            return LogZoneTarget::Other(best_id);
                        }
                    }
                }
                if has_active {
                    self.zone_follows_active_build = true;
                    if self.is_build_locally_established(&self.active_build_id) {
                        self.last_local_log_build_id = Some(self.active_build_id.clone());
                    }
                    return LogZoneTarget::Active;
                }
            }

            if let (true, Some(area_lvl)) = (is_non_hideout_leveled_area, incoming_area_level) {
                let established: Vec<(String, u8)> = self
                    .builds
                    .iter()
                    .filter(|b| self.is_build_locally_established(&b.id))
                    .map(|b| (b.id.clone(), self.build_level_for_routing(&b.id)))
                    .collect();

                if !established.is_empty() {
                    let plausible: Vec<&String> = established
                        .iter()
                        .filter(|(_, lvl)| {
                            if area_lvl >= 65 {
                                *lvl >= 60 || lvl.abs_diff(area_lvl) <= 15
                            } else {
                                *lvl > 1 && lvl.abs_diff(area_lvl) <= 15
                            }
                        })
                        .map(|(id, _)| id)
                        .collect();

                    if plausible.len() == 1 {
                        let only_id = plausible[0].clone();
                        self.awaiting_character_after_login = false;
                        self.last_local_log_build_id = Some(only_id.clone());
                        if only_id == self.active_build_id {
                            self.zone_follows_active_build = true;
                            return LogZoneTarget::Active;
                        }
                        self.zone_follows_active_build = false;
                        return LogZoneTarget::Other(only_id);
                    }
                }
                if has_active
                    && self.builds.len() == 1
                    && !self.is_build_character_confirmed(&self.active_build_id)
                {
                    self.awaiting_character_after_login = false;
                    self.last_local_log_build_id = Some(self.active_build_id.clone());
                    self.zone_follows_active_build = true;
                    return LogZoneTarget::Active;
                }
            }

            if let Some(last) = self.last_local_log_build_id.clone()
                && self.builds.iter().any(|b| b.id == last)
            {
                return if last == self.active_build_id {
                    LogZoneTarget::Active
                } else {
                    LogZoneTarget::Other(last)
                };
            }
            return LogZoneTarget::DeferUnconfirmedPostLogin;
        }

        if self.zone_follows_active_build && has_active {
            if let (true, Some(area_lvl)) = (is_campaign_area, incoming_area_level)
                && let Some(last) = self.last_local_log_build_id.clone()
                && last != self.active_build_id
                && self.builds.iter().any(|b| b.id == last)
            {
                let active_lvl = self.build_level_for_routing(&self.active_build_id);
                let sibling_lvl = self.build_level_for_routing(&last);
                if active_lvl > 1
                    && sibling_lvl > 1
                    && sibling_lvl.abs_diff(area_lvl) < active_lvl.abs_diff(area_lvl)
                {
                    self.zone_follows_active_build = false;
                    return LogZoneTarget::Other(last);
                }
                // Campaign zone matches the explicitly selected active build -> move
                // log zone routing onto the active build too.
                self.last_local_log_build_id = Some(self.active_build_id.clone());
            }
            return LogZoneTarget::Active;
        }

        if let Some(last) = self.last_local_log_build_id.clone()
            && self.builds.iter().any(|b| b.id == last)
        {
            if last != self.active_build_id
                && has_active
                && let (true, Some(area_lvl)) = (is_campaign_area, incoming_area_level)
            {
                let active_lvl = self.build_level_for_routing(&self.active_build_id);
                let sibling_lvl = self.build_level_for_routing(&last);
                if active_lvl > 1
                    && sibling_lvl > 1
                    && active_lvl.abs_diff(area_lvl) < sibling_lvl.abs_diff(area_lvl)
                {
                    self.zone_follows_active_build = true;
                    self.last_local_log_build_id = Some(self.active_build_id.clone());
                    return LogZoneTarget::Active;
                }
            }
            return if last == self.active_build_id {
                LogZoneTarget::Active
            } else {
                LogZoneTarget::Other(last)
            };
        }

        LogZoneTarget::Active
    }

    /// Strictly resolves a `Client.txt` passive allocate/refund event to
    /// `active_build_id` only (O1 contract):
    /// - Never routes to any non-active sibling build.
    /// - Never mutates routing flags, `last_local_log_build_id`, zone, or Act.
    /// - Rejects allocating any passive belonging to an ascendancy incompatible with the active
    ///   build; refunds of already-owned nodes are allowed regardless of ascendancy.
    /// - Enforces effective-ownership idempotency: allocate is a no-op if already
    ///   effectively held; refund mutates only when effectively held.
    fn resolve_active_passive_log_target(&self, skill_id: u32, is_refund: bool) -> Option<String> {
        let active_pack = self.active_build()?;
        let log_class = self
            .build_progress
            .get(&active_pack.id)
            .and_then(|p| p.class_name.as_deref())
            .or(self.local_status.class_name.as_deref());
        if !is_refund
            && let Ok(graph) = load_embedded_tree()
            && !is_passive_ascendancy_compatible(graph, active_pack, log_class, skill_id)
        {
            return None;
        }
        let effectively_holds = self.build_effectively_holds_passive(&active_pack.id, skill_id);
        if is_refund {
            if !effectively_holds {
                return None;
            }
        } else if effectively_holds {
            return None;
        }
        Some(active_pack.id.clone())
    }

    fn apply_log_event(&mut self, event: LogEvent, silent_seed: bool) -> Vec<SessionEffect> {
        let mut effects = Vec::new();
        match event {
            LogEvent::AreaGenerated {
                area_level,
                zone_id,
                ..
            } => {
                let was_awaiting_login = self.awaiting_character_after_login;
                let other_id = match self.log_zone_target(Some(area_level), Some(zone_id.as_str()))
                {
                    LogZoneTarget::DeferUnconfirmedPostLogin => return effects,
                    LogZoneTarget::Other(id) => Some(id),
                    LogZoneTarget::Active => None,
                };
                if let Some(other_id) = other_id.as_deref()
                    && other_id != self.active_build_id
                {
                    let prog = self.build_progress.entry(other_id.to_string()).or_default();
                    let zone_changed = prog.zone_id.as_deref() != Some(zone_id.as_str());
                    let changed = prog.area_level != Some(area_level) || zone_changed;
                    prog.zone_id = Some(zone_id.clone());
                    prog.area_level = Some(area_level);
                    if let Some(act) = infer_live_act_from_zone_id(&zone_id) {
                        prog.last_campaign_act = Some(act);
                    }
                    if zone_changed {
                        prog.friendly_zone = None;
                    }
                    if !silent_seed {
                        self.offline_overrides.remove(other_id);
                        self.live_log_observed_builds.insert(other_id.to_string());
                        if was_awaiting_login
                            && let Some(pack) = self.builds.iter().find(|b| b.id == other_id)
                            && let Some(prog_ref) = self.build_progress.get(other_id)
                        {
                            let char_name = pack
                                .character_name
                                .clone()
                                .or_else(|| prog_ref.character_name.clone());
                            if let Some(ch) = char_name {
                                let cls = prog_ref
                                    .class_name
                                    .clone()
                                    .or_else(|| pack.ascendancy.clone())
                                    .or_else(|| pack.accepted_class_names.first().cloned())
                                    .unwrap_or_default();
                                effects.push(SessionEffect::SuggestBuildSwitch {
                                    suggested_build_id: pack.id.clone(),
                                    suggested_build_name: pack.name.clone(),
                                    character_name: ch,
                                    class_name: cls,
                                    level: prog_ref.level.max(1),
                                });
                            }
                        }
                        if changed {
                            effects.push(SessionEffect::PersistSnapshot);
                        }
                    }
                    return effects;
                }

                let prev_area_level = self.local_status.area_level;
                let prev_zone_id = self.local_status.zone_id.clone();
                let zone_changed = prev_zone_id.as_deref() != Some(zone_id.as_str());
                let changed = prev_area_level != Some(area_level) || zone_changed;
                self.local_status.zone_id = Some(zone_id.clone());
                self.local_status.area_level = Some(area_level);
                if zone_changed {
                    self.local_status.friendly_zone = None;
                }
                self.sync_active_build_progress_from_status();
                if let Some(act) = infer_live_act_from_zone_id(&zone_id)
                    && let Some(prog) = self.build_progress.get_mut(&self.active_build_id)
                {
                    prog.last_campaign_act = Some(act);
                }
                if !silent_seed {
                    if !self.active_build_id.is_empty() {
                        self.offline_overrides.remove(&self.active_build_id);
                        self.live_log_observed_builds
                            .insert(self.active_build_id.clone());
                    }
                    if let Some(row) = bonus_for_verified_zone_id(&zone_id) {
                        self.maybe_prompt_bonus(row, &mut effects);
                    }
                    if changed && self.active_has_equipped_gear() {
                        effects.push(SessionEffect::EquippedGearReevaluated {
                            upgrade_count: self.active_upgrade_priority_count(),
                        });
                    }
                }
            }
            LogEvent::SceneEntered { zone_name } => {
                let other_id = match self.log_zone_target(None, None) {
                    LogZoneTarget::DeferUnconfirmedPostLogin => return effects,
                    LogZoneTarget::Other(id) => Some(id),
                    LogZoneTarget::Active => None,
                };
                if let Some(other_id) = other_id.as_deref()
                    && other_id != self.active_build_id
                {
                    let prog = self.build_progress.entry(other_id.to_string()).or_default();
                    let mut changed = prog.friendly_zone.as_deref() != Some(zone_name.as_str());
                    prog.friendly_zone = Some(zone_name.clone());
                    if is_non_campaign_scene_name(&zone_name) {
                        if prog.zone_id.take().is_some() {
                            changed = true;
                        }
                    } else if let Some(scene_act) = infer_live_act_from_friendly_zone(&zone_name) {
                        if prog
                            .zone_id
                            .as_deref()
                            .and_then(infer_live_act_from_zone_id)
                            .is_some_and(|za| za != scene_act)
                        {
                            prog.zone_id = None;
                            prog.area_level = None;
                            changed = true;
                        }
                        if prog.last_campaign_act != Some(scene_act) {
                            prog.last_campaign_act = Some(scene_act);
                            changed = true;
                        }
                    }
                    if !silent_seed {
                        self.offline_overrides.remove(other_id);
                        self.live_log_observed_builds.insert(other_id.to_string());
                        if changed {
                            effects.push(SessionEffect::PersistSnapshot);
                        }
                    }
                    return effects;
                }

                let mut changed =
                    self.local_status.friendly_zone.as_deref() != Some(zone_name.as_str());
                self.local_status.friendly_zone = Some(zone_name.clone());
                if is_non_campaign_scene_name(&zone_name) {
                    if self.local_status.zone_id.take().is_some() {
                        changed = true;
                    }
                } else if let Some(scene_act) = infer_live_act_from_friendly_zone(&zone_name)
                    && self
                        .local_status
                        .zone_id
                        .as_deref()
                        .and_then(infer_live_act_from_zone_id)
                        .is_some_and(|za| za != scene_act)
                {
                    self.local_status.zone_id = None;
                    self.local_status.area_level = None;
                    changed = true;
                }
                self.sync_active_build_progress_from_status();
                if let Some(act) = infer_live_act(&self.local_status)
                    && let Some(prog) = self.build_progress.get_mut(&self.active_build_id)
                {
                    prog.last_campaign_act = Some(act);
                }
                if !silent_seed {
                    if !self.active_build_id.is_empty() {
                        self.offline_overrides.remove(&self.active_build_id);
                        self.live_log_observed_builds
                            .insert(self.active_build_id.clone());
                    }
                    if let Some(row) = bonus_for_friendly_zone_name(&zone_name) {
                        self.maybe_prompt_bonus(row, &mut effects);
                    }
                    if changed && self.active_has_equipped_gear() {
                        effects.push(SessionEffect::EquippedGearReevaluated {
                            upgrade_count: self.active_upgrade_priority_count(),
                        });
                    }
                }
            }
            LogEvent::LevelUp {
                character_name,
                class_name,
                level,
            } => {
                self.handle_level_up(
                    &character_name,
                    &class_name,
                    level,
                    silent_seed,
                    &mut effects,
                );
            }
            LogEvent::PassiveAllocated { skill_id, name } => {
                let resolved_id = load_embedded_tree()
                    .ok()
                    .and_then(|g| g.resolve_node(Some(skill_id), None, Some(&name)))
                    .map(|n| n.skill_id)
                    .unwrap_or(skill_id);
                let Some(target_build_id) =
                    self.resolve_active_passive_log_target(resolved_id, false)
                else {
                    return effects;
                };

                let mut changed = self
                    .live_allocated_passives
                    .entry(target_build_id.clone())
                    .or_default()
                    .insert(resolved_id);
                if let Some(manual) = self.manual_passive_overrides.get_mut(&target_build_id) {
                    changed |= manual.removed.remove(&resolved_id);
                    changed |= manual.added.remove(&resolved_id);
                }
                self.prune_manual_passive_override_if_empty(&target_build_id);

                if let Some(build) = self.builds.iter_mut().find(|b| b.id == target_build_id) {
                    for bracket in &mut build.brackets {
                        for milestone in &mut bracket.passive_priority {
                            let id_match = milestone.passive_ids.contains(&skill_id)
                                || milestone.passive_ids.contains(&resolved_id);
                            let name_match = milestone.label.eq_ignore_ascii_case(name.trim());
                            if (id_match || name_match) && !milestone.allocated {
                                milestone.allocated = true;
                                changed = true;
                            }
                        }
                    }
                }
                if changed && !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
            LogEvent::PassiveAllocatedByStringId { string_id, name } => {
                let Some(skill_id) = load_embedded_tree()
                    .ok()
                    .and_then(|g| g.resolve_node(None, Some(&string_id), Some(&name)))
                    .map(|n| n.skill_id)
                else {
                    return effects;
                };
                let Some(target_build_id) = self.resolve_active_passive_log_target(skill_id, false)
                else {
                    return effects;
                };

                let mut changed = self
                    .live_allocated_passives
                    .entry(target_build_id.clone())
                    .or_default()
                    .insert(skill_id);
                if let Some(manual) = self.manual_passive_overrides.get_mut(&target_build_id) {
                    changed |= manual.removed.remove(&skill_id);
                    changed |= manual.added.remove(&skill_id);
                }
                self.prune_manual_passive_override_if_empty(&target_build_id);
                if let Some(build) = self.builds.iter_mut().find(|b| b.id == target_build_id) {
                    for bracket in &mut build.brackets {
                        for milestone in &mut bracket.passive_priority {
                            let id_match = milestone.passive_ids.contains(&skill_id);
                            let name_match = milestone.label.eq_ignore_ascii_case(name.trim());
                            if (id_match || name_match) && !milestone.allocated {
                                milestone.allocated = true;
                                changed = true;
                            }
                        }
                    }
                }
                if changed && !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
            LogEvent::PassiveUnallocatedByStringId { string_id, name } => {
                let numeric_hint = string_id.parse::<u32>().ok();
                let Some(skill_id) = load_embedded_tree()
                    .ok()
                    .and_then(|g| g.resolve_node(numeric_hint, Some(&string_id), Some(&name)))
                    .map(|n| n.skill_id)
                    .or(numeric_hint)
                else {
                    return effects;
                };
                let Some(target_build_id) = self.resolve_active_passive_log_target(skill_id, true)
                else {
                    return effects;
                };

                let mut changed = false;
                if let Some(set) = self.live_allocated_passives.get_mut(&target_build_id) {
                    changed |= set.remove(&skill_id);
                }
                if let Some(manual) = self.manual_passive_overrides.get_mut(&target_build_id) {
                    changed |= manual.added.remove(&skill_id);
                    changed |= manual.removed.remove(&skill_id);
                }
                self.prune_manual_passive_override_if_empty(&target_build_id);
                if changed && !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
            LogEvent::PlayerSlain { character_name } => {
                self.last_player_slain = Some(character_name);
            }
            LogEvent::PeerJoinedArea { .. } => {}
            LogEvent::FilterReloaded {
                filter_name,
                succeeded,
                is_online,
            } => {
                self.local_status.filter_last_reloaded = Some(FilterReloadStatus {
                    filter_name,
                    succeeded,
                    is_online,
                });
                if !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
            LogEvent::LoginScreenConnected => {
                let had_last = self.last_local_log_build_id.take().is_some();
                self.zone_follows_active_build = false;
                self.awaiting_character_after_login = true;
                if had_last && !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
        }
        effects
    }

    fn handle_level_up(
        &mut self,
        character_name: &str,
        class_name: &str,
        level: u8,
        silent_seed: bool,
        effects: &mut Vec<SessionEffect>,
    ) {
        let Some(active_idx) = self
            .builds
            .iter()
            .position(|b| b.id == self.active_build_id)
        else {
            return;
        };

        let active_matches_char = self.builds[active_idx].matches_character(character_name);
        let active_is_unbound = self.builds[active_idx].character_name.is_none();
        let active_accepts_class = self.builds[active_idx].accepts_class(class_name);

        let other_explicit_owner = self
            .builds
            .iter()
            .enumerate()
            .find(|(idx, b)| *idx != active_idx && b.matches_character(character_name))
            .map(|(_, b)| (b.id.clone(), b.name.clone()));

        let applies_to_active = if active_matches_char {
            true
        } else if active_is_unbound && other_explicit_owner.is_none() && active_accepts_class {
            self.builds[active_idx].character_name = Some(character_name.to_string());
            true
        } else {
            false
        };

        if applies_to_active {
            let active_id = self.builds[active_idx].id.clone();
            self.last_local_log_build_id = Some(active_id.clone());
            self.zone_follows_active_build = true;
            self.awaiting_character_after_login = false;
            let prev_level = self.local_status.level;
            let prev_bracket =
                self.builds[active_idx].bracket_index_for_level(self.local_status.level);
            self.local_status.character_name = Some(character_name.to_string());
            self.local_status.class_name = Some(class_name.to_string());
            self.local_status.level = level;

            let new_bracket = self.builds[active_idx].bracket_index_for_level(level);
            let new_bracket_id = new_bracket
                .and_then(|idx| self.builds[active_idx].brackets.get(idx))
                .map(|b| b.id.clone());
            self.sync_active_build_progress_from_status();
            if !silent_seed {
                self.offline_overrides.remove(&active_id);
                self.live_log_observed_builds.insert(active_id.clone());
            }
            if let Some(prog) = self.build_progress.get_mut(&active_id)
                && !self.manual_stage_overrides.contains(&active_id)
                && (new_bracket != prev_bracket || prog.active_bracket_id.is_none())
            {
                prog.active_bracket_id = new_bracket_id;
                prog.selected_tree_step_idx = None;
            }

            if !silent_seed {
                if !self.manual_stage_overrides.contains(&active_id)
                    && let (Some(prev), Some(next)) = (prev_bracket, new_bracket)
                    && next != prev
                    && let Some(bracket) = self.builds[active_idx].brackets.get(next)
                {
                    effects.push(SessionEffect::BracketAdvanced {
                        build_id: active_id,
                        bracket_index: next,
                        min_level: bracket.min_level,
                        max_level: bracket.max_level,
                    });
                }
                if prev_level != level && self.active_has_equipped_gear() {
                    effects.push(SessionEffect::EquippedGearReevaluated {
                        upgrade_count: self.active_upgrade_priority_count(),
                    });
                }
                effects.push(SessionEffect::PersistSnapshot);
            }
            return;
        }

        let other_unbound_class_match = if other_explicit_owner.is_none() {
            self.builds
                .iter()
                .enumerate()
                .find(|(idx, b)| {
                    *idx != active_idx && b.character_name.is_none() && b.accepts_class(class_name)
                })
                .map(|(_, b)| (b.id.clone(), b.name.clone()))
        } else {
            None
        };

        // Only mutate routing and sibling progress for an explicitly bound local alt
        // (or when the active build itself is not yet bound). When the active build is
        // already bound to a local character, an unknown/party character leveling an
        // unbound class may still emit `SuggestBuildSwitch` below, but MUST NOT mutate
        // `last_local_log_build_id`, `zone_follows_active_build`, or `build_progress`
        // until the user explicitly accepts the switch (`v0.4.0 F3`).
        let progress_owner = if let Some((id, name)) = &other_explicit_owner {
            Some((id.clone(), name.clone()))
        } else if active_is_unbound {
            other_unbound_class_match.clone()
        } else {
            None
        };

        if let Some((local_build_id, _)) = &progress_owner {
            self.last_local_log_build_id = Some(local_build_id.clone());
            self.zone_follows_active_build = false;
            self.awaiting_character_after_login = false;
            let prev_lvl = self
                .build_progress
                .get(local_build_id)
                .map(|p| p.level)
                .unwrap_or(1);
            let (prev_bracket, new_bracket, next_bracket_id) = self
                .builds
                .iter()
                .find(|b| b.id == *local_build_id)
                .map(|b| {
                    let pb = b.bracket_index_for_level(prev_lvl);
                    let nb = b.bracket_index_for_level(level);
                    let nid = nb
                        .and_then(|idx| b.brackets.get(idx))
                        .map(|bk| bk.id.clone());
                    (pb, nb, nid)
                })
                .unwrap_or((None, None, None));
            let prog = self
                .build_progress
                .entry(local_build_id.clone())
                .or_default();
            prog.character_name = Some(character_name.to_string());
            prog.class_name = Some(class_name.to_string());
            prog.level = level.max(1);
            if !self.manual_stage_overrides.contains(local_build_id)
                && (new_bracket != prev_bracket || prog.active_bracket_id.is_none())
            {
                prog.active_bracket_id = next_bracket_id;
                prog.selected_tree_step_idx = None;
            }
            if !silent_seed {
                self.offline_overrides.remove(local_build_id);
                self.live_log_observed_builds.insert(local_build_id.clone());
                effects.push(SessionEffect::PersistSnapshot);
            }
        }

        if silent_seed {
            return;
        }

        if let Some((suggested_build_id, suggested_build_name)) =
            other_explicit_owner.or(other_unbound_class_match)
        {
            effects.push(SessionEffect::SuggestBuildSwitch {
                suggested_build_id,
                suggested_build_name,
                character_name: character_name.to_string(),
                class_name: class_name.to_string(),
                level,
            });
        }
    }

    fn maybe_prompt_bonus(
        &mut self,
        row: &'static crate::bonuses::BonusCatalogRow,
        effects: &mut Vec<SessionEffect>,
    ) {
        if !row.auto_prompt_enabled {
            return;
        }
        if self.is_active_build_bonus_claimed(row.id) {
            return;
        }
        // Root cause #1 fix (`v0.4.0`): never re-trigger a dismissed prompt for this build.
        if self.is_active_build_bonus_dismissed(row.id) {
            return;
        }
        let already_active = self
            .active_zone_prompt
            .as_ref()
            .is_some_and(|p| p.bonus_id == row.id);
        if already_active {
            return;
        }
        self.active_zone_prompt = Some(ActiveZonePrompt {
            bonus_id: row.id.to_string(),
            zone_label: row.label.to_string(),
            reward_summary: row.reward_summary.to_string(),
            requires_right_click: row.requires_right_click,
        });
        effects.push(SessionEffect::PromptPermanentBonus {
            bonus_id: row.id.to_string(),
            zone_label: row.label.to_string(),
            requires_right_click: row.requires_right_click,
        });
    }
}

enum LogZoneTarget {
    Active,
    Other(String),
    DeferUnconfirmedPostLogin,
}

fn expected_campaign_act_for_level(level: u8) -> u8 {
    match ResistancePenaltyStage::from_level(level) {
        ResistancePenaltyStage::Act(act) => act.clamp(1, 6),
        ResistancePenaltyStage::Mapping => 6,
    }
}

fn is_known_ascendancy_name(graph: &PassiveTreeGraph, name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    graph.ascendancy_start_id(trimmed).is_some()
        || graph
            .ascendancy_internal_ids
            .iter()
            .any(|entry| entry.ascendancy_name.eq_ignore_ascii_case(trimmed))
}

fn ascendancy_matches(expected: &str, node_asc: &str) -> bool {
    node_asc.eq_ignore_ascii_case(expected)
        || (expected.eq_ignore_ascii_case("Abyssal Lich") && node_asc.eq_ignore_ascii_case("Lich"))
}

fn is_passive_ascendancy_compatible(
    graph: &PassiveTreeGraph,
    pack: &BuildPack,
    log_class: Option<&str>,
    skill_id: u32,
) -> bool {
    let Some(idx) = graph.index_by_skill_id(skill_id) else {
        return true;
    };
    let Some(node_asc) = graph.nodes[idx].ascendancy.as_deref() else {
        return true;
    };
    if let Some(confirmed_asc) = log_class
        .map(str::trim)
        .filter(|s| is_known_ascendancy_name(graph, s))
    {
        return ascendancy_matches(confirmed_asc, node_asc);
    }
    if let Some(explicit_asc) = pack
        .ascendancy
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return ascendancy_matches(explicit_asc, node_asc);
    }
    if pack.accepted_class_names.is_empty() {
        return true;
    }
    if pack.accepts_class(node_asc) {
        return true;
    }
    graph.ascendancy_internal_ids.iter().any(|entry| {
        entry.ascendancy_name.eq_ignore_ascii_case(node_asc)
            && pack.accepts_class(&entry.base_class)
    })
}

fn level_range_overlap(a: (u8, u8), b: (u8, u8)) -> u16 {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    if lo <= hi { (hi - lo) as u16 + 1 } else { 0 }
}

fn best_overlapping_bracket_index(
    old_span: (u8, u8),
    brackets: &[LevelBracket],
) -> Option<(usize, u16)> {
    if brackets.is_empty() {
        return None;
    }
    let old_mid2 = (old_span.0 as i32) + (old_span.1 as i32);
    let mut best: Option<(usize, u16, i32)> = None;
    for (idx, b) in brackets.iter().enumerate() {
        let overlap = level_range_overlap(old_span, (b.min_level, b.max_level));
        let b_mid2 = (b.min_level as i32) + (b.max_level as i32);
        let dist = (old_mid2 - b_mid2).abs();
        let is_better = match best {
            None => true,
            Some((_, best_ov, best_dist)) => {
                overlap > best_ov || (overlap == best_ov && dist < best_dist)
            }
        };
        if is_better {
            best = Some((idx, overlap, dist));
        }
    }
    best.map(|(idx, ov, _)| (idx, ov))
}

fn overlapping_target_bracket_indices(old_span: (u8, u8), brackets: &[LevelBracket]) -> Vec<usize> {
    if brackets.is_empty() {
        return Vec::new();
    }
    let mut targets = Vec::new();
    for (idx, b) in brackets.iter().enumerate() {
        let ov = level_range_overlap(old_span, (b.min_level, b.max_level));
        let width = (b.max_level.saturating_sub(b.min_level) as u16) + 1;
        if ov > 0 && ov.saturating_mul(3) >= width {
            targets.push(idx);
        }
    }
    if let Some((best_idx, _)) = best_overlapping_bracket_index(old_span, brackets)
        && !targets.contains(&best_idx)
    {
        targets.push(best_idx);
    }
    targets.sort_unstable();
    targets
}

fn merge_custom_notes(notes: &[String]) -> String {
    if notes.is_empty() {
        return String::new();
    }
    if notes.len() == 1 {
        return notes[0].clone();
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut distinct: Vec<&str> = Vec::new();
    for note in notes {
        if seen.insert(note.as_str()) {
            distinct.push(note.as_str());
        }
    }
    distinct.join("\n")
}

fn split_top_level_regex_terms(raw: &str) -> Vec<&str> {
    let mut terms = Vec::new();
    let mut start = 0usize;
    let mut in_quotes = false;
    for (i, ch) in raw.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '|' if !in_quotes => {
                let piece = raw[start..i].trim();
                if !piece.is_empty() {
                    terms.push(piece);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = raw[start..].trim();
    if !tail.is_empty() {
        terms.push(tail);
    }
    terms
}

fn merge_custom_vendor_regexes(regexes: &[String]) -> (String, Vec<String>) {
    let mut unique_full: Vec<&str> = Vec::new();
    for r in regexes {
        let trimmed = r.trim();
        if !trimmed.is_empty() && !unique_full.contains(&trimmed) {
            unique_full.push(trimmed);
        }
    }
    if unique_full.is_empty() {
        return (String::new(), Vec::new());
    }
    if unique_full.len() == 1 {
        return (unique_full[0].to_string(), Vec::new());
    }

    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut combined = String::new();
    let mut overflow = Vec::new();
    for raw in &unique_full {
        for term in split_top_level_regex_terms(raw) {
            let key = term.to_ascii_lowercase();
            if !seen_lower.insert(key) {
                continue;
            }
            let extra_len = if combined.is_empty() {
                term.chars().count()
            } else {
                1 + term.chars().count()
            };
            if combined.chars().count() + extra_len <= 250 {
                if !combined.is_empty() {
                    combined.push('|');
                }
                combined.push_str(term);
            } else {
                overflow.push(term.to_string());
            }
        }
    }
    (combined, overflow)
}

/// Sanitizes a user-supplied display or build name: trims surrounding
/// whitespace, strips Unicode control characters, caps to `max_chars` scalar
/// values, and returns `None` if nothing remains.
pub fn sanitize_display_name(raw: &str, max_chars: usize) -> Option<String> {
    let stripped: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    let final_trimmed = stripped.trim();
    if final_trimmed.is_empty() {
        None
    } else {
        Some(final_trimmed.to_string())
    }
}

fn is_reserved_or_existing_build_id(existing_builds: &[BuildPack], id: &str) -> bool {
    let canonical = canonicalize_legacy_build_id(id);
    is_starter_build_id(canonical)
        || STARTER_BUILD_IDS
            .iter()
            .any(|&s| s.eq_ignore_ascii_case(id))
        || existing_builds.iter().any(|b| b.id == id)
}

fn slugify_build_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_sep = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep {
            slug.push('_');
            prev_sep = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let trimmed = slug.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "custom_build".to_string()
    } else {
        trimmed
    }
}

fn build_copy_display_name(original: &str) -> String {
    const SUFFIX: &str = " (Copy)";
    let trimmed = original.trim();
    let max_base = 48usize.saturating_sub(SUFFIX.chars().count());
    let base: String = trimmed.chars().take(max_base).collect();
    format!("{}{SUFFIX}", base.trim_end())
}

fn default_blank_slot_stats(slot: GearSlot) -> Vec<String> {
    match slot {
        GearSlot::Weapon => vec![
            "Increased Physical Damage".into(),
            "Added Flat Damage to Attacks".into(),
            "Increased Attack Speed".into(),
            "+1 to Level of All Skills".into(),
            "Increased Critical Hit Chance".into(),
            "Dexterity / Strength / Intelligence".into(),
        ],
        GearSlot::Offhand => vec![
            "Maximum Life".into(),
            "Elemental Resistance".into(),
            "Added Flat Damage".into(),
            "Increased Attack / Cast Speed".into(),
            "Attribute Requirements".into(),
            "Spirit / Defence".into(),
        ],
        GearSlot::Boots => vec![
            "Movement Speed".into(),
            "Maximum Life".into(),
            "Fire Resistance".into(),
            "Cold Resistance".into(),
            "Lightning Resistance".into(),
            "Attributes (Str/Dex/Int)".into(),
        ],
        _ => vec![
            "Maximum Life".into(),
            "Fire Resistance".into(),
            "Cold Resistance".into(),
            "Lightning Resistance".into(),
            "Attributes (Str/Dex/Int)".into(),
            "Chaos Resistance".into(),
        ],
    }
}

fn is_mapping_bracket(b: &LevelBracket) -> bool {
    let lower = b.act_hint.to_ascii_lowercase();
    b.min_level >= 66 || lower.contains("map") || lower.contains("endgame")
}

fn slice_passives_to_level_budget(passive_node_ids: &[u32], max_level: u8) -> Vec<u32> {
    if passive_node_ids.is_empty() {
        return Vec::new();
    }
    let main_cap = realistic_campaign_main_passive_budget(max_level);
    let asc_cap = realistic_campaign_ascendancy_budget(max_level);
    if let Ok(graph) = load_embedded_tree() {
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

fn rebuild_tree_steps_for_build(build: &mut BuildPack) {
    let prev_steps = std::mem::take(&mut build.tree_steps);
    let same_len = prev_steps.len() == build.brackets.len();
    build.tree_steps = build
        .brackets
        .iter()
        .enumerate()
        .map(|(idx, b)| {
            let prev = prev_steps
                .iter()
                .find(|s| s.id == b.id)
                .or_else(|| if same_len { prev_steps.get(idx) } else { None });
            let mut weapon_set_nodes = BTreeMap::new();
            let mut socketed_jewels = BTreeMap::new();
            let mut note = None;
            if let Some(prev_step) = prev {
                let allowed: BTreeSet<u32> = b.passive_node_ids.iter().copied().collect();
                if !prev_step.weapon_set_nodes.is_empty() {
                    for (&ws, ids) in &prev_step.weapon_set_nodes {
                        let kept: Vec<u32> = ids
                            .iter()
                            .copied()
                            .filter(|id| allowed.contains(id))
                            .collect();
                        if !kept.is_empty() {
                            weapon_set_nodes.insert(ws, kept);
                        }
                    }
                }
                if !prev_step.socketed_jewels.is_empty() {
                    for (&sid, jewel) in &prev_step.socketed_jewels {
                        if allowed.contains(&sid) {
                            socketed_jewels.insert(sid, jewel.clone());
                        }
                    }
                }
                note = prev_step.note.clone();
            }
            PassiveTreeStep {
                id: b.id.clone(),
                label: format!("{} (Lv {}-{})", b.act_hint, b.min_level, b.max_level),
                min_level: Some(b.min_level),
                max_level: Some(b.max_level),
                nodes: b.passive_node_ids.clone(),
                weapon_set_nodes,
                socketed_jewels,
                note,
            }
        })
        .collect();
}

fn disambiguate_imported_pack_id(existing_builds: &[BuildPack], pack: &mut BuildPack) {
    if !is_reserved_or_existing_build_id(existing_builds, &pack.id) {
        return;
    }
    let base_id = pack.id.clone();
    let mut suffix = 2u32;
    let unique_id = loop {
        let candidate = format!("{base_id}-{suffix}");
        if !is_reserved_or_existing_build_id(existing_builds, &candidate) {
            break candidate;
        }
        suffix = suffix.saturating_add(1);
    };
    let old_prefix = format!("{base_id}_");
    let new_prefix = format!("{unique_id}_");
    for bracket in &mut pack.brackets {
        if let Some(rest) = bracket.id.strip_prefix(&old_prefix) {
            bracket.id = format!("{new_prefix}{rest}");
        }
    }
    pack.id = unique_id;
}

fn rewrite_legacy_pack_ids(pack: &mut BuildPack) {
    let canonical = canonicalize_legacy_build_id(&pack.id).to_string();
    pack.id = canonical;
    for bracket in &mut pack.brackets {
        if let Some(rest) = bracket.id.strip_prefix("david_deadeye_") {
            bracket.id = format!("ice_shot_deadeye_{rest}");
        } else if let Some(rest) = bracket.id.strip_prefix("david_assassin_") {
            bracket.id = format!("eclipse_blade_assassin_{rest}");
        } else if let Some(rest) = bracket.id.strip_prefix("dj_huntress_") {
            bracket.id = format!("minion_army_spirit_walker_{rest}");
        }
        for milestone in &mut bracket.passive_priority {
            if let Some(rest) = milestone.id.strip_prefix("dj_p") {
                milestone.id = format!("sw_p{rest}");
            }
        }
    }
}

fn pack_progress_score(pack: &BuildPack) -> usize {
    let mut score = 0usize;
    if pack.character_name.is_some() {
        score += 10;
    }
    if pack.user_renamed {
        score += 10;
    }
    for b in &pack.brackets {
        score += b.passive_priority.iter().filter(|m| m.allocated).count() * 2;
        if !b.vendor_regex.trim().is_empty()
            && !is_shipped_bundled_default_regex(&pack.id, &b.vendor_regex)
        {
            score += 3;
        }
        if !b.notes.trim().is_empty() && !is_shipped_bundled_default_notes(&pack.id, &b.notes) {
            score += 3;
        }
    }
    score
}

fn merge_colliding_build_packs(existing: &mut BuildPack, incoming: BuildPack) {
    let (primary, secondary) = if pack_progress_score(&incoming) > pack_progress_score(existing) {
        let old = std::mem::replace(existing, incoming);
        (existing, old)
    } else {
        (existing, incoming)
    };

    if primary.character_name.is_none() {
        primary.character_name = secondary.character_name;
    }
    if primary.armor_defense_archetype.is_none() {
        primary.armor_defense_archetype = secondary.armor_defense_archetype;
    }
    if !primary.user_renamed && secondary.user_renamed {
        primary.name = secondary.name;
        primary.user_renamed = true;
    }

    let secondary_allocated_ids: HashSet<u32> = secondary
        .brackets
        .iter()
        .flat_map(|b| b.passive_priority.iter())
        .filter(|m| m.allocated)
        .flat_map(|m| m.passive_ids.iter().copied())
        .collect();
    let secondary_allocated_milestone_ids: HashSet<String> = secondary
        .brackets
        .iter()
        .flat_map(|b| b.passive_priority.iter())
        .filter(|m| m.allocated)
        .map(|m| m.id.clone())
        .collect();

    for b in &mut primary.brackets {
        for m in &mut b.passive_priority {
            if !m.allocated
                && (secondary_allocated_milestone_ids.contains(&m.id)
                    || (!m.passive_ids.is_empty()
                        && m.passive_ids
                            .iter()
                            .any(|pid| secondary_allocated_ids.contains(pid))))
            {
                m.allocated = true;
            }
        }
    }
}

/// Resolves PoB2 reference gear for `stage_idx` using the locked Ticket 06
/// fallback order:
/// 1. Selected `stage_idx` (if non-empty)
/// 2. Nearest earlier stage `(0..stage_idx).rev()` with non-empty `pob2_reference_gear`
/// 3. First non-empty stage across `0..pack.brackets.len()`
pub fn resolve_pob2_reference_gear_for_stage(
    pack: &BuildPack,
    stage_idx: usize,
) -> Option<(usize, &BTreeMap<EquippedSlot, EquippedItem>)> {
    if pack.brackets.is_empty() {
        return None;
    }
    let idx = stage_idx.min(pack.brackets.len() - 1);
    if !pack.brackets[idx].pob2_reference_gear.is_empty() {
        return Some((idx, &pack.brackets[idx].pob2_reference_gear));
    }
    for earlier in (0..idx).rev() {
        if !pack.brackets[earlier].pob2_reference_gear.is_empty() {
            return Some((earlier, &pack.brackets[earlier].pob2_reference_gear));
        }
    }
    for (i, bk) in pack.brackets.iter().enumerate() {
        if !bk.pob2_reference_gear.is_empty() {
            return Some((i, &bk.pob2_reference_gear));
        }
    }
    None
}

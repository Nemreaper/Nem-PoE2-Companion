use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bonuses::{
    BONUS_CATALOG, BonusClaimRegister, BonusKey, BonusRewardSummary, BonusSyncDelta,
    apply_local_bonus_toggle, apply_remote_bonus_delta, bonus_by_id, bonus_for_friendly_zone_name,
    bonus_for_verified_zone_id, claimed_totals_for_ids, is_non_campaign_scene_name,
};
use crate::bundled_packs::{
    STARTER_BUILD_IDS, bundled_build_packs, canonicalize_legacy_build_id,
    is_shipped_bundled_default_notes, is_shipped_bundled_default_regex, is_starter_build_id,
};
use crate::gear_paste::{
    EquippedItem, EquippedSlot, GearEvaluationSummary, WeaponSet,
    evaluate_equipped_gear_for_weapon_set, parse_poe2_clipboard_items, resolve_target_slot_in_set,
};
use crate::log_parser::LogEvent;
use crate::model::{
    BuildPack, BuildSource, FilterReloadStatus, LevelBracket, PlayerSlot, PlayerStatus,
};
use crate::storage::STATE_SCHEMA_VERSION;
use crate::trade_search::Trade2Settings;
use crate::tree_graph::load_embedded_tree;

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

/// Outgoing LAN payload carried by [`SessionEffect::BroadcastLanDelta`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanDeltaPayload {
    Status(PlayerStatus),
    Bonus(BonusSyncDelta),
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
    FilterAreaLevelChanged {
        area_level: u8,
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
    BroadcastLanDelta(LanDeltaPayload),
}

/// All inputs accepted by [`CompanionSession::apply`].
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// Live parsed line from `Client.txt`.
    Log(LogEvent),
    /// Historical trailing lines read at startup (up to `256 KiB`) applied
    /// silently to restore zone, level, bracket, and filter status without
    /// firing historical alerts.
    SeedLogEvents(Vec<LogEvent>),
    /// Switch active build pack by ID.
    SelectBuild { build_id: String },
    /// Change which co-op slot (Slot 1 or Slot 2) this machine represents.
    SetLocalPlayerSlot(PlayerSlot),
    /// Update editable local player and partner display names (`v0.3.0`).
    UpdatePlayerNames {
        local_name: String,
        partner_name: String,
    },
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
    /// Update the remote duo partner's live status received over LAN.
    UpdateRemoteStatus(PlayerStatus),
    /// Toggle a permanent campaign bonus claim for `player_slot` with causal
    /// LWW stamping (`now_ms`) (legacy / LAN-slot API).
    ToggleBonus {
        bonus_id: String,
        player_slot: PlayerSlot,
        claimed: bool,
        now_ms: u64,
    },
    /// Toggle a permanent campaign bonus completion for a specific `build_id`
    /// (`v0.2.4` per-build tracking). When toggling the active build, mirrors
    /// the claim into `local_player_slot`'s LWW register for optional LAN partner
    /// read-only display.
    ToggleBuildBonus {
        build_id: String,
        bonus_id: String,
        claimed: bool,
        now_ms: u64,
    },
    /// Merge one remote CRDT LWW bonus delta received over LAN.
    ApplyRemoteBonusDelta(BonusSyncDelta),
    /// Merge a full LWW bonus snapshot received on LAN connect/reconnect.
    ApplyRemoteBonusSnapshot(Vec<BonusSyncDelta>),
    /// Persist or clear the user's chosen NeverSink base filter path (`F4`).
    SetBaseFilterPath(Option<PathBuf>),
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
    /// Switch active PoE 2 Weapon Set (`[I]` / `[II]`) on the active build (`v0.3.2`).
    SetActiveWeaponSet { weapon_set: WeaponSet },
    /// Persist the selected bracket ID and passive tree step index for `build_id` (`v0.3.3`).
    SetBuildSelection {
        build_id: String,
        bracket_id: Option<String>,
        tree_step_idx: Option<usize>,
    },
    /// Dismiss the active zone prompt card.
    DismissZonePrompt,
}

/// Single-owner pure session state & reducer for Nem PoE2 Companion (`ADR-0001`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompanionSession {
    pub schema_version: u32,
    pub local_player_slot: PlayerSlot,
    pub active_build_id: String,
    pub builds: Vec<BuildPack>,
    pub local_status: PlayerStatus,
    pub remote_status: Option<PlayerStatus>,
    #[serde(default)]
    pub active_zone_prompt: Option<ActiveZonePrompt>,
    #[serde(default)]
    pub bonus_claims: BTreeMap<BonusKey, BonusClaimRegister>,
    #[serde(default)]
    pub last_peer_joined: Option<String>,
    #[serde(default)]
    pub last_player_slain: Option<String>,
    /// Persisted path to the user's chosen NeverSink base filter (including
    /// extensionless `OnlineFilters\...` files) so restarts never silently
    /// downgrade to the small built-in baseline (`F4`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_filter_path: Option<PathBuf>,
    /// Live allocated passive `skill_id`s per `build_id` updated from real
    /// PoE 2 `1.0` `Client.txt` allocate/unallocate events or manual toggles (`V2-F2`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live_allocated_passives: BTreeMap<String, BTreeSet<u32>>,
    /// Per-build manual passive overrides (`added` / `removed`) merged on top of
    /// `live_allocated_passives` (`v0.2.5 F1`, `STATE_SCHEMA_VERSION = 1` compatible).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub manual_passive_overrides: BTreeMap<String, ManualPassiveOverrides>,
    /// Local build ID of the most recent local `LevelUp` observed in `Client.txt`,
    /// used to route subsequent passive allocate/unallocate lines without
    /// cross-contaminating other characters or partner builds (`F1`).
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
    /// (`v0.2.3`, expanded in `v0.3.2` for Weapon Set I/II, Flasks & Charms;
    /// backward-compatible under `STATE_SCHEMA_VERSION = 1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub equipped_gear: BTreeMap<String, BTreeMap<EquippedSlot, EquippedItem>>,
    /// Persisted active Weapon Set (`I` or `II`) per `build_id` (`v0.3.2`,
    /// backward-compatible under `STATE_SCHEMA_VERSION = 1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub active_weapon_set: BTreeMap<String, WeaponSet>,
    /// Per-build permanent campaign bonus completions (`build_id` -> set of
    /// `bonus_id`s) (`v0.2.4`, backward-compatible under `STATE_SCHEMA_VERSION = 1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bonuses_by_build: BTreeMap<String, BTreeSet<String>>,
    /// One-time migration guard ensuring legacy `v0.1.0`–`v0.2.3` slot-based
    /// `bonus_claims` are migrated into `bonuses_by_build` at most once.
    #[serde(default)]
    pub bonuses_migrated_v024: bool,
    /// Optional user-configured local player display name (`v0.3.0`, defaults to `"Player 1"` / `"Partner"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_player_name: Option<String>,
    /// Optional user-configured co-op partner display name (`v0.3.0`, defaults to `"Partner"` / `"Player 1"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner_name: Option<String>,
    /// One-time migration guard ensuring legacy `v0.1.0`–`v0.2.6` starter IDs
    /// (`david_deadeye`, `david_assassin`, `dj_huntress`) migrate losslessly to
    /// generic `v0.3.0` starter IDs strictly once.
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
    /// Transient routing flag set on explicit user build selection (`handle_select_build`)
    /// so subsequent `Client.txt` zone events route to the selected local build until a
    /// live `LevelUp` arrives for a different local character (`v0.3.3 F3`).
    #[serde(skip)]
    zone_follows_active_build: bool,
}

impl CompanionSession {
    /// Creates a new session preloaded with the three live Maxroll PoE 2 `1.0`
    /// starter build packs (`7` Assassin, `8` Spirit Walker, `6` Deadeye).
    pub fn new(local_player_slot: PlayerSlot) -> Self {
        let builds = bundled_build_packs();
        let active_build_id = match local_player_slot {
            PlayerSlot::David => "eclipse_blade_assassin".to_string(),
            PlayerSlot::Dj => "minion_army_spirit_walker".to_string(),
        };
        let mut local_status = PlayerStatus::new(local_player_slot);
        if let Some(active) = builds.iter().find(|b| b.id == active_build_id) {
            local_status.build_id = Some(active.id.clone());
            local_status.build_name = Some(active.name.clone());
        }

        Self {
            schema_version: STATE_SCHEMA_VERSION,
            local_player_slot,
            active_build_id,
            builds,
            local_status,
            remote_status: None,
            active_zone_prompt: None,
            bonus_claims: BTreeMap::new(),
            last_peer_joined: None,
            last_player_slain: None,
            base_filter_path: None,
            live_allocated_passives: BTreeMap::new(),
            manual_passive_overrides: BTreeMap::new(),
            last_local_log_build_id: None,
            client_log_watermark: None,
            trade2_settings: Trade2Settings::default(),
            equipped_gear: BTreeMap::new(),
            active_weapon_set: BTreeMap::new(),
            bonuses_by_build: BTreeMap::new(),
            bonuses_migrated_v024: true,
            local_player_name: None,
            partner_name: None,
            v030_presets_migrated: true,
            deleted_starter_build_ids: BTreeSet::new(),
            build_progress: BTreeMap::new(),
            zone_follows_active_build: false,
        }
    }

    /// Returns the effective UI display name for the local player.
    pub fn effective_local_name(&self) -> &str {
        self.local_player_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.local_player_slot.display_name())
    }

    /// Returns the effective UI display name for the co-op partner.
    pub fn effective_partner_name(&self) -> &str {
        self.partner_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.local_player_slot.other().display_name())
    }

    /// Returns the effective UI display name for `slot`, routing the local slot
    /// to [`Self::effective_local_name`] and the opposite slot to
    /// [`Self::effective_partner_name`].
    pub fn display_name_for_slot(&self, slot: PlayerSlot) -> &str {
        if slot == self.local_player_slot {
            self.effective_local_name()
        } else {
            self.effective_partner_name()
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
    /// Must run **strictly BEFORE** [`Self::refresh_bundled_presets`] and is
    /// strictly independent of `bonuses_migrated_v024`.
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
        if let Some(remote) = &mut self.remote_status
            && let Some(bid) = remote.build_id.as_deref()
        {
            remote.build_id = Some(canonicalize_legacy_build_id(bid).to_string());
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

        self.v030_presets_migrated = true;
        true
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
    /// session while preserving user customizations and character bindings (`V2-F9`, `V2-N5`, `D1`, `D7`, `F3`, `F4`, `F7`).
    ///
    /// - Replaces structural fields (skills, spirit gems with structured supports,
    ///   9-slot gear priorities, graph-verified passive snapshots, `accepted_class_names`,
    ///   `source_url`, `ascendancy`, and dynamic bracket counts `6` / `7` / `8`).
    /// - Preserves `BuildPack.character_name` so already-bound characters stay bound (`D1`).
    /// - Carries milestone `allocated` flags strictly by **`passive_ids` overlap** so reused
    ///   milestone IDs naming different passives never inherit stale checkmarks (`F4`).
    /// - Upgrades bracket `vendor_regex` / `notes` whenever empty **or** equal to any
    ///   shipped `v0.1.0` or `v0.2.0` default string; maps genuinely user-edited strings
    ///   to the upgraded bracket with the **largest level-range overlap** (`V2-F9`, `F3`, `F7`).
    /// - Synchronizes `local_status.build_name` with the active pack's current name (`V2-N5`).
    pub fn refresh_bundled_presets(&mut self) {
        let fresh_by_id: HashMap<String, BuildPack> = bundled_build_packs()
            .into_iter()
            .filter(|p| !self.deleted_starter_build_ids.contains(&p.id))
            .map(|p| (p.id.clone(), p))
            .collect();

        let embedded_tree = load_embedded_tree().ok();
        let mut carried_milestone_overrides: Vec<(String, u32)> = Vec::new();

        for existing in &mut self.builds {
            if existing.source != BuildSource::BundledPreset {
                continue;
            }
            if self.deleted_starter_build_ids.contains(&existing.id) {
                continue;
            }
            let Some(fresh) = fresh_by_id.get(&existing.id) else {
                continue;
            };

            let saved_character_name = existing.character_name.clone();
            let saved_name = existing.name.clone();
            let saved_user_renamed = existing.user_renamed;
            // F4: Carry milestone checkmarks by allocated `passive_ids` overlap rather
            // than blindly by reused milestone ID.
            let saved_allocated_passive_ids: HashSet<u32> = existing
                .brackets
                .iter()
                .flat_map(|b| b.passive_priority.iter())
                .filter(|m| m.allocated)
                .flat_map(|m| m.passive_ids.iter().copied())
                .collect();

            let mut upgraded = fresh.clone();
            upgraded.character_name = saved_character_name;
            if saved_user_renamed {
                upgraded.name = saved_name;
                upgraded.user_renamed = true;
            }

            // F3: Propagate each user custom `vendor_regex` / `notes` edit to EVERY
            // substantially overlapping new bracket (plus its single best-overlapping target),
            // and deterministically merge multiple old customized brackets overlapping the
            // same new bracket instead of silently overwriting earlier edits.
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

            // F5: Any previously ticked real PoE 2 1.0 graph passive milestone not matched
            // by a refreshed milestone list is carried losslessly into manual_passive_overrides.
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

        // Prune stale bracket IDs from build_progress after preset bracket refreshes,
        // and seed legacy v0.3.2 saves' active local_status into build_progress on first load.
        let valid_bracket_ids: HashMap<String, HashSet<String>> = self
            .builds
            .iter()
            .map(|b| {
                (
                    b.id.clone(),
                    b.brackets.iter().map(|bk| bk.id.clone()).collect(),
                )
            })
            .collect();
        for (bid, prog) in &mut self.build_progress {
            if let Some(saved_bk) = prog.active_bracket_id.as_deref()
                && valid_bracket_ids
                    .get(bid)
                    .is_some_and(|set| !set.contains(saved_bk))
            {
                prog.active_bracket_id = None;
                prog.selected_tree_step_idx = None;
            }
        }
        // Seed legacy v0.3.2 saves' `local_status` into `build_progress` on first load (`F1`/`N1`).
        // Seed `last_local_log_build_id` from `local_status` ONLY when `local_status.class_name`
        // fits `last_local_log_build_id` AND does NOT fit `active_build_id`; otherwise seed
        // `active_build_id` so a sibling LevelUp without build switch never wipes active progress.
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
                                && b.default_player_slot == self.local_player_slot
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

        // Preserve any existing `bonuses_by_build` across preset refreshes and
        // seamlessly migrate legacy v0.1.0-v0.2.3 `bonus_claims` on first load.
        self.migrate_legacy_bonus_claims();
    }

    /// One-time seamless migration of legacy `v0.1.0`–`v0.2.3` slot-based
    /// `bonus_claims` (`<bonus_id>:david` / `<bonus_id>:dj`) into per-build
    /// `bonuses_by_build`.
    ///
    /// Migration rule:
    /// - Skips if `bonuses_migrated_v024` is already `true` or `bonuses_by_build`
    ///   is already populated.
    /// - Maps claimed `PlayerSlot::David` bonuses into **one** Slot 1 build:
    ///   the active build if its `default_player_slot == David`, else
    ///   `"ice_shot_deadeye"` if present, else the first Slot 1 build.
    /// - Maps claimed `PlayerSlot::Dj` bonuses into **one** Slot 2 build:
    ///   the active build if its `default_player_slot == Dj`, else
    ///   `"minion_army_spirit_walker"` if present, else the first Slot 2 build.
    pub fn migrate_legacy_bonus_claims(&mut self) -> bool {
        if self.bonuses_migrated_v024 {
            return false;
        }
        if !self.bonuses_by_build.is_empty() {
            self.bonuses_migrated_v024 = true;
            return false;
        }

        let mut david_claimed = BTreeSet::new();
        let mut dj_claimed = BTreeSet::new();
        for (key, reg) in &self.bonus_claims {
            if reg.claimed && bonus_by_id(&key.bonus_id).is_some() {
                match key.player_slot {
                    PlayerSlot::David => {
                        david_claimed.insert(key.bonus_id.clone());
                    }
                    PlayerSlot::Dj => {
                        dj_claimed.insert(key.bonus_id.clone());
                    }
                }
            }
        }

        let mut migrated = false;
        if !david_claimed.is_empty()
            && let Some(target_id) = self.legacy_migration_target_build_id(PlayerSlot::David)
        {
            self.bonuses_by_build.insert(target_id, david_claimed);
            migrated = true;
        }
        if !dj_claimed.is_empty()
            && let Some(target_id) = self.legacy_migration_target_build_id(PlayerSlot::Dj)
        {
            self.bonuses_by_build.insert(target_id, dj_claimed);
            migrated = true;
        }

        self.bonuses_migrated_v024 = true;
        if migrated {
            let _ = self.sync_local_slot_bonus_claims_to_active_build();
        }
        migrated
    }

    /// Reconciles `self.local_player_slot`'s 16 LWW bonus registers in
    /// `self.bonus_claims` against the currently active build's
    /// `bonuses_by_build` set, returning only the changed [`BonusSyncDelta`]s
    /// for LAN broadcast (`F2`).
    fn sync_local_slot_bonus_claims_to_active_build(&mut self) -> Vec<BonusSyncDelta> {
        let local_slot = self.local_player_slot;
        let writer_id = local_slot.as_writer_id();
        let sync_ts = self
            .bonus_claims
            .values()
            .map(|reg| reg.updated_at_ms)
            .max()
            .unwrap_or(0)
            .saturating_add(1);

        let mut deltas = Vec::new();
        for row in &BONUS_CATALOG {
            let desired = self.is_active_build_bonus_claimed(row.id);
            let current = self.is_bonus_claimed(row.id, local_slot);
            if desired != current
                && let Some(delta) = apply_local_bonus_toggle(
                    &mut self.bonus_claims,
                    row.id,
                    local_slot,
                    desired,
                    sync_ts,
                    writer_id,
                )
            {
                deltas.push(delta);
            }
        }
        deltas
    }

    fn legacy_migration_target_build_id(&self, slot: PlayerSlot) -> Option<String> {
        if let Some(active) = self.active_build()
            && active.default_player_slot == slot
        {
            return Some(active.id.clone());
        }
        let preferred_id = match slot {
            PlayerSlot::David => "ice_shot_deadeye",
            PlayerSlot::Dj => "minion_army_spirit_walker",
        };
        if self.builds.iter().any(|b| b.id == preferred_id) {
            return Some(preferred_id.to_string());
        }
        self.builds
            .iter()
            .find(|b| b.default_player_slot == slot)
            .map(|b| b.id.clone())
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

    /// Returns whether `(bonus_id, player_slot)` is currently claimed.
    pub fn is_bonus_claimed(&self, bonus_id: &str, player_slot: PlayerSlot) -> bool {
        let key = BonusKey::new(bonus_id, player_slot);
        self.bonus_claims.get(&key).is_some_and(|reg| reg.claimed)
    }

    /// Exports all recorded LWW bonus registers as [`BonusSyncDelta`] entries
    /// for LAN connect/reconnect full-state resync.
    pub fn export_bonus_snapshot(&self) -> Vec<BonusSyncDelta> {
        self.bonus_claims
            .iter()
            .map(|(key, reg)| BonusSyncDelta {
                bonus_id: key.bonus_id.clone(),
                player_slot: key.player_slot,
                claimed: reg.claimed,
                updated_at_ms: reg.updated_at_ms,
                seq: reg.seq,
                writer_id: reg.writer_id.clone(),
            })
            .collect()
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
        if target_build_id.is_empty() || !self.builds.iter().any(|b| b.id == target_build_id) {
            return;
        }
        let bid = target_build_id.to_string();
        let entry = self.build_progress.entry(bid.clone()).or_default();
        entry.character_name = self.local_status.character_name.clone();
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
            self.local_status.character_name = prog
                .character_name
                .or_else(|| pack_char.map(str::to_string));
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
    /// persisted `active_bracket_id` and falling back to its saved character level (`v0.3.3`).
    pub fn saved_bracket_index_for_active_build(&self) -> Option<usize> {
        let build = self.active_build()?;
        if let Some(prog) = self.build_progress.get(&build.id)
            && let Some(saved_id) = prog.active_bracket_id.as_deref()
            && let Some(idx) = build.brackets.iter().position(|b| b.id == saved_id)
        {
            return Some(idx);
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

    /// Evaluates equipped gear for the active build against `bracket_index`
    /// (or the live level bracket when `None`) scoped to the active Weapon Set.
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
        let bracket = bracket_index
            .and_then(|idx| build.brackets.get(idx))
            .or_else(|| build.bracket_for_level(self.local_status.level))
            .or_else(|| build.brackets.first());
        let Some(bracket) = bracket else {
            return GearEvaluationSummary::default();
        };
        evaluate_equipped_gear_for_weapon_set(
            equipped,
            self.active_weapon_set(),
            bracket,
            &self.local_status,
        )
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

        {
            let map = self.equipped_gear.entry(build_id).or_default();
            for (idx, item) in parsed.items.into_iter().enumerate() {
                let ts = now_ms.saturating_add(idx as u64);
                let sel_hint = if is_single_item { selected_slot } else { None };
                match resolve_target_slot_in_set(
                    &item,
                    target_slot,
                    active_ws,
                    sel_hint,
                    map,
                    active_bracket.as_ref(),
                ) {
                    Ok(slot) => {
                        let name = item.item_name.clone();
                        map.insert(slot, item.into_equipped(slot, ts));
                        outcome.equipped_slots.push((slot, name));
                        changed = true;
                    }
                    Err(err) => {
                        outcome.errors.push(err);
                    }
                }
            }
        }

        // Remove empty outer map entry if nothing was inserted.
        if self
            .equipped_gear
            .get(&self.active_build_id)
            .is_some_and(BTreeMap::is_empty)
        {
            self.equipped_gear.remove(&self.active_build_id);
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
            SessionEvent::SetLocalPlayerSlot(slot) => {
                if self.local_player_slot == slot {
                    return Vec::new();
                }
                self.local_player_slot = slot;
                self.local_status.player_slot = slot;
                vec![
                    SessionEffect::PersistSnapshot,
                    SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(
                        self.local_status.clone(),
                    )),
                ]
            }
            SessionEvent::UpdatePlayerNames {
                local_name,
                partner_name,
            } => {
                let next_local = sanitize_display_name(&local_name, 32);
                let next_partner = sanitize_display_name(&partner_name, 32);
                if self.local_player_name == next_local && self.partner_name == next_partner {
                    return Vec::new();
                }
                self.local_player_name = next_local;
                self.partner_name = next_partner;
                vec![
                    SessionEffect::PersistSnapshot,
                    SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(
                        self.local_status.clone(),
                    )),
                ]
            }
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
                let mut changed = false;
                for (idx, &skill_id) in ordered_step_ids.iter().enumerate() {
                    changed |= self.set_manual_passive_taken(&build_id, skill_id, idx < k);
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
                if matches!(
                    pack.source,
                    BuildSource::GggBuildJson | BuildSource::Pob2ShareCode
                ) && !is_starter_build_id(&pack.id)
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
            SessionEvent::UpdateRemoteStatus(status) => {
                self.remote_status = Some(status);
                Vec::new()
            }
            SessionEvent::ToggleBonus {
                bonus_id,
                player_slot,
                claimed,
                now_ms,
            } => {
                let writer_id = self.local_player_slot.as_writer_id();
                if let Some(delta) = apply_local_bonus_toggle(
                    &mut self.bonus_claims,
                    &bonus_id,
                    player_slot,
                    claimed,
                    now_ms,
                    writer_id,
                ) {
                    vec![
                        SessionEffect::PersistSnapshot,
                        SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(delta)),
                    ]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::ToggleBuildBonus {
                build_id,
                bonus_id,
                claimed,
                now_ms,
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

                if !changed {
                    return Vec::new();
                }

                let mut effects = vec![SessionEffect::PersistSnapshot];
                if build_id == self.active_build_id {
                    let writer_id = self.local_player_slot.as_writer_id();
                    if let Some(delta) = apply_local_bonus_toggle(
                        &mut self.bonus_claims,
                        &bonus_id,
                        self.local_player_slot,
                        claimed,
                        now_ms,
                        writer_id,
                    ) {
                        effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(
                            delta,
                        )));
                    }
                }
                effects
            }
            SessionEvent::ApplyRemoteBonusDelta(delta) => {
                if apply_remote_bonus_delta(&mut self.bonus_claims, &delta) {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::ApplyRemoteBonusSnapshot(deltas) => {
                let mut changed = false;
                for delta in &deltas {
                    if apply_remote_bonus_delta(&mut self.bonus_claims, delta) {
                        changed = true;
                    }
                }
                if changed {
                    vec![SessionEffect::PersistSnapshot]
                } else {
                    Vec::new()
                }
            }
            SessionEvent::SetBaseFilterPath(path) => {
                if self.base_filter_path == path {
                    return Vec::new();
                }
                self.base_filter_path = path;
                vec![SessionEffect::PersistSnapshot]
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
            SessionEvent::DismissZonePrompt => {
                self.active_zone_prompt = None;
                Vec::new()
            }
        }
    }

    fn handle_select_build(&mut self, build_id: &str) -> Vec<SessionEffect> {
        let Some((pack_id, pack_name, pack_char, pack_slot)) =
            self.builds.iter().find(|b| b.id == build_id).map(|p| {
                (
                    p.id.clone(),
                    p.name.clone(),
                    p.character_name.clone(),
                    p.default_player_slot,
                )
            })
        else {
            return Vec::new();
        };

        if self.active_build_id != pack_id {
            // Save outgoing build's exact character/zone progress before switching (`v0.3.3`).
            self.sync_active_build_progress_from_status();
            self.active_build_id = pack_id.clone();
            self.restore_build_progress_into_local_status(
                &pack_id,
                &pack_name,
                pack_char.as_deref(),
            );
            self.active_zone_prompt = None;
            self.zone_follows_active_build = pack_slot == self.local_player_slot;
        } else {
            self.local_status.build_id = Some(pack_id);
            self.local_status.build_name = Some(pack_name);
            if let Some(char_name) = pack_char {
                self.local_status.character_name = Some(char_name);
            }
            if pack_slot == self.local_player_slot {
                self.zone_follows_active_build = true;
            }
        }

        let mut effects = vec![
            SessionEffect::PersistSnapshot,
            SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(self.local_status.clone())),
        ];
        for delta in self.sync_local_slot_bonus_claims_to_active_build() {
            effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(
                delta,
            )));
        }
        effects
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
        vec![
            SessionEffect::PersistSnapshot,
            SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(self.local_status.clone())),
        ]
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
        self.equipped_gear.remove(&removed.id);
        self.active_weapon_set.remove(&removed.id);
        self.live_allocated_passives.remove(&removed.id);
        self.manual_passive_overrides.remove(&removed.id);
        self.build_progress.remove(&removed.id);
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

        let mut effects = vec![
            SessionEffect::PersistSnapshot,
            SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(self.local_status.clone())),
        ];
        for delta in self.sync_local_slot_bonus_claims_to_active_build() {
            effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(
                delta,
            )));
        }
        effects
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

        let mut effects = vec![
            SessionEffect::PersistSnapshot,
            SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(self.local_status.clone())),
        ];
        for delta in self.sync_local_slot_bonus_claims_to_active_build() {
            effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(
                delta,
            )));
        }
        effects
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

    fn log_zone_target_build_id(&mut self, incoming_area_level: Option<u8>) -> Option<String> {
        let active_is_local = self
            .active_build()
            .is_some_and(|b| b.default_player_slot == self.local_player_slot);

        // F3 / N3: After an explicit user build switch to a local build, incoming zone
        // events route to the selected active build UNLESS `last_local_log_build_id`
        // points to another local build whose known saved level (> 1) fits `area_level`
        // strictly closer than the active build's known saved level (> 1). Ties and
        // uninitialized (`level <= 1`) active builds keep routing to the active build.
        if self.zone_follows_active_build && active_is_local && !self.active_build_id.is_empty() {
            if let Some(area_lvl) = incoming_area_level
                && let Some(last) = self.last_local_log_build_id.clone()
                && last != self.active_build_id
                && self
                    .builds
                    .iter()
                    .any(|b| b.id == last && b.default_player_slot == self.local_player_slot)
            {
                let active_lvl = self.local_status.level;
                let sibling_lvl = self.build_progress.get(&last).map(|p| p.level).unwrap_or(1);
                if active_lvl > 1
                    && sibling_lvl > 1
                    && sibling_lvl.abs_diff(area_lvl) < active_lvl.abs_diff(area_lvl)
                {
                    self.zone_follows_active_build = false;
                    return Some(last);
                }
            }
            return Some(self.active_build_id.clone());
        }

        if let Some(last) = self.last_local_log_build_id.clone()
            && self.builds.iter().any(|b| b.id == last)
        {
            // When `last_local_log_build_id` differs from the active local build and we
            // have an area_level, check whether the active build's saved level fits this
            // zone strictly better than the sibling build's saved level.
            if last != self.active_build_id
                && active_is_local
                && let Some(area_lvl) = incoming_area_level
            {
                let active_lvl = self.local_status.level;
                let sibling_lvl = self.build_progress.get(&last).map(|p| p.level).unwrap_or(1);
                if active_lvl > 1
                    && sibling_lvl > 1
                    && active_lvl.abs_diff(area_lvl) < sibling_lvl.abs_diff(area_lvl)
                {
                    self.zone_follows_active_build = true;
                    return Some(self.active_build_id.clone());
                }
            }
            return Some(last);
        }

        if !self.active_build_id.is_empty() && self.active_build().is_some() {
            return Some(self.active_build_id.clone());
        }
        None
    }

    fn apply_log_event(&mut self, event: LogEvent, silent_seed: bool) -> Vec<SessionEffect> {
        let mut effects = Vec::new();
        match event {
            LogEvent::AreaGenerated {
                area_level,
                zone_id,
                ..
            } => {
                let target_bid = self.log_zone_target_build_id(Some(area_level));
                if let Some(other_id) = target_bid.as_deref()
                    && other_id != self.active_build_id
                {
                    let prog = self.build_progress.entry(other_id.to_string()).or_default();
                    let zone_changed = prog.zone_id.as_deref() != Some(zone_id.as_str());
                    let changed = prog.area_level != Some(area_level) || zone_changed;
                    prog.zone_id = Some(zone_id);
                    prog.area_level = Some(area_level);
                    if zone_changed {
                        prog.friendly_zone = None;
                    }
                    if !silent_seed && changed {
                        effects.push(SessionEffect::PersistSnapshot);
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
                    // Clear stale friendly_zone from the previous area (`F3`) so
                    // entering an endgame map/hideout never retains an old campaign
                    // friendly scene name.
                    self.local_status.friendly_zone = None;
                }
                self.sync_active_build_progress_from_status();
                if !silent_seed {
                    if prev_area_level != Some(area_level) {
                        effects.push(SessionEffect::FilterAreaLevelChanged { area_level });
                    }
                    if let Some(row) = bonus_for_verified_zone_id(&zone_id) {
                        self.maybe_prompt_bonus(row, &mut effects);
                    }
                    if changed && self.active_has_equipped_gear() {
                        effects.push(SessionEffect::EquippedGearReevaluated {
                            upgrade_count: self.active_upgrade_priority_count(),
                        });
                    }
                    effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(
                        self.local_status.clone(),
                    )));
                }
            }
            LogEvent::SceneEntered { zone_name } => {
                let target_bid = self.log_zone_target_build_id(None);
                if let Some(other_id) = target_bid.as_deref()
                    && other_id != self.active_build_id
                {
                    let prog = self.build_progress.entry(other_id.to_string()).or_default();
                    let changed = prog.friendly_zone.as_deref() != Some(zone_name.as_str());
                    prog.friendly_zone = Some(zone_name.clone());
                    if is_non_campaign_scene_name(&zone_name) {
                        prog.zone_id = None;
                    }
                    if !silent_seed && changed {
                        effects.push(SessionEffect::PersistSnapshot);
                    }
                    return effects;
                }

                let changed =
                    self.local_status.friendly_zone.as_deref() != Some(zone_name.as_str());
                self.local_status.friendly_zone = Some(zone_name.clone());
                if is_non_campaign_scene_name(&zone_name) {
                    // Clear stale campaign zone_id when a non-campaign scene
                    // (hideout/refuge/atlas/map/trial) is entered (`F3`).
                    self.local_status.zone_id = None;
                }
                self.sync_active_build_progress_from_status();
                if !silent_seed {
                    if let Some(row) = bonus_for_friendly_zone_name(&zone_name) {
                        self.maybe_prompt_bonus(row, &mut effects);
                    }
                    if changed && self.active_has_equipped_gear() {
                        effects.push(SessionEffect::EquippedGearReevaluated {
                            upgrade_count: self.active_upgrade_priority_count(),
                        });
                    }
                    effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(
                        self.local_status.clone(),
                    )));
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
                let Some(target_build_id) = self.last_local_log_build_id.clone() else {
                    return effects;
                };
                let resolved_id = load_embedded_tree()
                    .ok()
                    .and_then(|g| g.resolve_node(Some(skill_id), None, Some(&name)))
                    .map(|n| n.skill_id)
                    .unwrap_or(skill_id);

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
                let Some(target_build_id) = self.last_local_log_build_id.clone() else {
                    return effects;
                };
                let resolved_id = load_embedded_tree()
                    .ok()
                    .and_then(|g| g.resolve_node(None, Some(&string_id), Some(&name)))
                    .map(|n| n.skill_id);

                let mut changed = false;
                if let Some(skill_id) = resolved_id {
                    changed |= self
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
                }
                if changed && !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
            LogEvent::PassiveUnallocatedByStringId { string_id, name } => {
                let Some(target_build_id) = self.last_local_log_build_id.clone() else {
                    return effects;
                };
                let numeric_hint = string_id.parse::<u32>().ok();
                let resolved_id = load_embedded_tree()
                    .ok()
                    .and_then(|g| g.resolve_node(numeric_hint, Some(&string_id), Some(&name)))
                    .map(|n| n.skill_id)
                    .or(numeric_hint);

                let mut changed = false;
                if let Some(skill_id) = resolved_id {
                    if let Some(set) = self.live_allocated_passives.get_mut(&target_build_id) {
                        changed |= set.remove(&skill_id);
                    }
                    if let Some(manual) = self.manual_passive_overrides.get_mut(&target_build_id) {
                        changed |= manual.added.remove(&skill_id);
                        changed |= manual.removed.remove(&skill_id);
                    }
                    self.prune_manual_passive_override_if_empty(&target_build_id);
                }
                if changed && !silent_seed {
                    effects.push(SessionEffect::PersistSnapshot);
                }
            }
            LogEvent::PlayerSlain { character_name } => {
                self.last_player_slain = Some(character_name);
            }
            LogEvent::PeerJoinedArea { character_name } => {
                self.last_peer_joined = Some(character_name);
            }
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

        let active_is_local = self.builds[active_idx].default_player_slot == self.local_player_slot;
        let active_matches_char = self.builds[active_idx].matches_character(character_name);
        let active_is_unbound = self.builds[active_idx].character_name.is_none();
        let active_accepts_class = self.builds[active_idx].accepts_class(class_name);

        // Check if another build explicitly owns this character name.
        let other_explicit_owner = self
            .builds
            .iter()
            .enumerate()
            .find(|(idx, b)| *idx != active_idx && b.matches_character(character_name))
            .map(|(_, b)| (b.id.clone(), b.name.clone(), b.default_player_slot));

        // A character explicitly bound to a partner build (whether currently viewed
        // as active or not) must NEVER route to local passive state or fall through
        // into an unbound local build of the same class (`F1`).
        let explicit_owner_is_partner = (!active_is_local && active_matches_char)
            || other_explicit_owner
                .as_ref()
                .is_some_and(|(_, _, slot)| *slot != self.local_player_slot);

        let applies_to_active = if !active_is_local {
            false
        } else if active_matches_char {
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
            if let Some(prog) = self.build_progress.get_mut(&active_id)
                && (new_bracket != prev_bracket || prog.active_bracket_id.is_none())
            {
                prog.active_bracket_id = new_bracket_id;
                prog.selected_tree_step_idx = None;
            }

            if !silent_seed {
                if let (Some(prev), Some(next)) = (prev_bracket, new_bracket)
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
                effects.push(SessionEffect::BroadcastLanDelta(LanDeltaPayload::Status(
                    self.local_status.clone(),
                )));
            }
            return;
        }

        // Did not match active build: check if another LOCAL build (matching
        // `self.local_player_slot`) owns this character or accepts this class.
        // Only run the unbound-local same-class fallback when NO build explicitly
        // owns `character_name` (so partner level-ups never fall through into an
        // unbound local build of the same class).
        let other_local_match = if explicit_owner_is_partner {
            None
        } else if let Some((id, name, slot)) = &other_explicit_owner {
            (*slot == self.local_player_slot).then(|| (id.clone(), name.clone()))
        } else {
            self.builds
                .iter()
                .enumerate()
                .find(|(idx, b)| {
                    *idx != active_idx
                        && b.default_player_slot == self.local_player_slot
                        && b.character_name.is_none()
                        && b.accepts_class(class_name)
                })
                .map(|(_, b)| (b.id.clone(), b.name.clone()))
        };

        if let Some((local_build_id, _)) = &other_local_match {
            self.last_local_log_build_id = Some(local_build_id.clone());
            self.zone_follows_active_build = false;
            // Record this sibling local build's latest level/bracket in its own
            // `build_progress` entry without clobbering the currently viewed build (`v0.3.3`).
            // F5: Preserve manual bracket/tree-step selection when the new level stays
            // within the same bracket.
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
            if new_bracket != prev_bracket || prog.active_bracket_id.is_none() {
                prog.active_bracket_id = next_bracket_id;
                prog.selected_tree_step_idx = None;
            }
            if !silent_seed {
                effects.push(SessionEffect::PersistSnapshot);
            }
        }

        if silent_seed {
            return;
        }

        let suggestion = if explicit_owner_is_partner {
            None
        } else {
            other_explicit_owner
                .filter(|(_, _, slot)| *slot == self.local_player_slot)
                .map(|(id, name, _)| (id, name))
                .or(other_local_match)
        };

        if let Some((suggested_build_id, suggested_build_name)) = suggestion {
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

fn level_range_overlap(a: (u8, u8), b: (u8, u8)) -> u16 {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    if lo <= hi { (hi - lo) as u16 + 1 } else { 0 }
}

/// Finds the bracket index in `brackets` with the largest level-range overlap
/// against `old_span`, breaking ties by smaller midpoint distance then earlier index (`F3`).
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

/// Returns every upgraded bracket index that substantially overlaps `old_span`
/// (covering at least 1/3 of the upgraded bracket's level span, plus the single
/// best-overlapping fallback bracket) so custom edits from split multi-Act
/// brackets propagate cleanly to every split Act without bleeding across tiny
/// 1–3 level boundary slivers (`v0.3.1 F3`).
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

/// Deterministically merges custom bracket notes targeting the same upgraded
/// bracket (`v0.3.1 F3 + N2`):
/// - A single custom note is returned verbatim (preserving blank lines, whitespace,
///   and repeated lines untouched).
/// - Multiple overlapping custom notes are deduplicated as whole notes (preserving
///   every distinct note's internal lines and formatting intact) and joined by `\n`.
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

/// Splits a PoE 2 vendor regex string on top-level `|` delimiters outside quotes.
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

/// Deterministically merges multiple custom `vendor_regex` strings targeting the
/// same upgraded bracket without silently overwriting earlier edits, deduplicating
/// top-level `|` clauses and respecting PoE 2's 250-character search cap (`v0.3.1 F3 + N3`).
/// Returns `(merged_regex, overflow_terms)` so any terms exceeding 250 chars are
/// preserved verbatim in the bracket's `notes`.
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

fn disambiguate_imported_pack_id(existing_builds: &[BuildPack], pack: &mut BuildPack) {
    if !existing_builds.iter().any(|b| b.id == pack.id) {
        return;
    }
    let base_id = pack.id.clone();
    let mut suffix = 2u32;
    let unique_id = loop {
        let candidate = format!("{base_id}-{suffix}");
        if !existing_builds.iter().any(|b| b.id == candidate) {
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

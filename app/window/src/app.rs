//! Main desktop application state (`CompanionApp`), pure session effect
//! dispatch, read-only `Client.txt` polling, user-initiated NeverSink quick-deploy,
//! and locked Option A1 update apply ordering.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;
use nem_poe2_core::{
    AppPaths, ArmorDefenseArchetype, BuildImportInput, CompanionSession, DeployedFilterInfo,
    DiscoveredBuildFile, EquippedItem, EquippedSlot, GearPasteOutcome, GearSlot, GearSlotPriority,
    GoodToHaveCandidate, LevelBracket, MAX_BUILD_PRIORITY_STATS, MAX_GGG_BUILD_BYTES,
    MAX_GOOD_TO_HAVE_STATS, NeverSinkDeployReceipt, NeverSinkStrictness, RegexMatchMode,
    ResistanceKind, STATE_FILENAME, SessionEffect, SessionEvent, SlotRegexSelection,
    Trade2AttrCaps, Trade2CountMatchRule, Trade2QueryOptions, Trade2SearchPlan, Trade2Settings,
    Trade2SlotUserPrefs, Trade2Status, TreeHitIndex, WeaponSet, build_slot_regex,
    build_trade2_equipped_slot_search_with_query_options, build_trade2_unique_search,
    canonicalize_legacy_build_id, detect_default_client_log_path,
    effective_armor_defense_archetype, evaluate_affix, export_build_loadout_json, export_ggg_build,
    good_to_have_catalog_for_slot, import_build, is_generic_elemental_resistance_priority,
    load_embedded_tree, load_session_for_startup, parse_maxroll_poe2_url,
    parse_poe2_clipboard_items, preserve_corrupt_state_file, resolve_affix_and_gear_level,
    resolve_trade2_category_for_equipped_slot, resolve_trade2_stat_id, sanitize_display_name,
    save_session_atomic_with_warning, scan_build_planner_dir, trade2_slot_uses_priority_stats,
    warm_embedded_tree_async, write_ggg_build_export,
};
use nem_poe2_pob2_bridge::{
    Pob2AdapterFactory, Pob2DeltaReport, Pob2Error, Pob2EvalTarget, Pob2XmlInput, SwapEvalRequest,
    WorkerSwapRequest, build_pob2_eval_xml, equipped_slot_to_pob2_slot_name, pob2_item_fingerprint,
    reconstruct_pob2_item_text,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::batch_paste::{
    BatchPasteController, BatchPastePollResult, resolve_batch_paste_ring_target,
};
use crate::paper_doll_icons::PaperDollIconCache;
use crate::self_update::{
    RealExtractor, RealFileOps, RetryPolicy, SelfUpdateConfig, SelfUpdateError, StagedUpdate,
    TargetPlatform, apply_staged_update_with,
};
use crate::self_update_config::poe2_companion_self_update_config;
use crate::theme::install_theme;
use crate::tree_canvas::TreeViewport;
use crate::updater::{DesktopLauncher, Updater};
use crate::window_mode::{WindowMode, WindowModeController};
use crate::workers::{BackgroundWorkers, default_pob2_adapter_factory};

/// UI state for one Tab 3 PoB2 upgrade delta slot or paste-drawer candidate (`V060`).
#[derive(Debug, Clone, PartialEq)]
pub enum Pob2UiDeltaStatus {
    Computing,
    Ready(Pob2DeltaReport),
    Unavailable(String),
}

/// Cached Tab 3 PoB2 delta evaluation keyed by deterministic `request_key`.
#[derive(Debug, Clone, PartialEq)]
pub struct Pob2UiDeltaState {
    pub request_key: String,
    pub status: Pob2UiDeltaStatus,
}

const PATHS_OVERRIDES_FILENAME: &str = "paths.json";

/// Active top-level navigation tab (3-tab Solo-First Obsidian Forge shell, `Ctrl+1..3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    LevelingGuide,
    PassiveTree,
    GearAndTrade,
}

/// Parsed CLI launch arguments (`--data-dir`, `--tab`, `--build`, `--step`, `--size`,
/// `--drawer`, `--popover`, `--version`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CliLaunchOptions {
    pub show_version: bool,
    pub data_dir: Option<PathBuf>,
    pub initial_tab: Option<AppTab>,
    pub initial_build_id: Option<String>,
    pub initial_step: Option<usize>,
    pub initial_size: Option<[f32; 2]>,
    pub open_bonus_drawer: bool,
    pub open_settings_popover: bool,
}

/// Pure CLI argument parser shared by `main.rs` and unit tests (`V2-N3`).
pub fn parse_cli_args<I, S>(args: I) -> CliLaunchOptions
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = CliLaunchOptions::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        match s {
            "--version" => out.show_version = true,
            "--data-dir" => {
                if let Some(val) = iter.next() {
                    out.data_dir = Some(PathBuf::from(val.as_ref()));
                }
            }
            "--tab" => {
                if let Some(val) = iter.next() {
                    let lower = val.as_ref().trim().to_ascii_lowercase();
                    match lower.as_str() {
                        "bonuses" | "campaign" | "campaign-bonuses" => {
                            out.open_bonus_drawer = true;
                        }
                        "settings" => {
                            out.open_settings_popover = true;
                        }
                        _ => {
                            out.initial_tab = parse_tab_arg(&lower);
                        }
                    }
                }
            }
            "--drawer" => {
                if let Some(val) = iter.next()
                    && matches!(
                        val.as_ref().trim().to_ascii_lowercase().as_str(),
                        "bonuses" | "campaign" | "campaign-bonuses"
                    )
                {
                    out.open_bonus_drawer = true;
                }
            }
            "--popover" => {
                if let Some(val) = iter.next()
                    && val.as_ref().trim().eq_ignore_ascii_case("settings")
                {
                    out.open_settings_popover = true;
                }
            }
            "--build" => {
                if let Some(val) = iter.next() {
                    let trimmed = val.as_ref().trim();
                    if !trimmed.is_empty() {
                        out.initial_build_id = Some(trimmed.to_string());
                    }
                }
            }
            "--step" => {
                if let Some(val) = iter.next()
                    && let Ok(step) = val.as_ref().trim().parse::<usize>()
                {
                    out.initial_step = Some(step);
                }
            }
            "--size" => {
                if let Some(val) = iter.next() {
                    out.initial_size = parse_size_arg(val.as_ref());
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_tab_arg(raw: &str) -> Option<AppTab> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "guide" | "leveling" | "leveling-guide" | "1" => Some(AppTab::LevelingGuide),
        "tree" | "passive" | "passive-tree" | "2" => Some(AppTab::PassiveTree),
        "gear" | "doll" | "paper-doll" | "gear-trade" | "trade" | "3" => Some(AppTab::GearAndTrade),
        _ => None,
    }
}

fn parse_size_arg(raw: &str) -> Option<[f32; 2]> {
    let lower = raw.trim().to_ascii_lowercase();
    let (w_str, h_str) = lower.split_once('x')?;
    let w = w_str.trim().parse::<f32>().ok()?;
    let h = h_str.trim().parse::<f32>().ok()?;
    if w >= 640.0 && h >= 480.0 && w <= 7680.0 && h <= 4320.0 {
        Some([w, h])
    } else {
        None
    }
}

/// Selected sub-tab inside the Build Import & Editor modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportModalTab {
    GggBuild,
    Pob2,
    MaxrollUrl,
    EditBracket,
}

/// Active lightweight dialog opened from the top-bar `⋯` Loadout Actions Menu (`v0.5.0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadoutActionModal {
    Rename {
        build_id: String,
        input: String,
    },
    NewBlank {
        name: String,
        class_name: String,
        ascendancy: String,
        armor_defense_archetype: Option<ArmorDefenseArchetype>,
    },
    BindCharacter {
        build_id: String,
        input: String,
    },
    ImportJson {
        text: String,
        error: Option<String>,
    },
    ConfirmDelete {
        build_id: String,
        build_name: String,
    },
}

/// Active build-switch suggestion banner populated by `SessionEffect::SuggestBuildSwitch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSwitchSuggestion {
    pub suggested_build_id: String,
    pub suggested_build_name: String,
    pub character_name: String,
    pub class_name: String,
    pub level: u8,
}

/// Transient status toast rendered at bottom-right.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub is_error: bool,
    pub expires_at: f64,
}

const MAX_GEAR_UNDO_HISTORY: usize = 16;

/// In-memory undo snapshot captured before destructive equipped-gear clears or
/// PoB2 reference gear loads so changes can be undone cleanly without ever
/// overwriting newer manually pasted items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedGearUndoSnapshot {
    pub build_id: String,
    pub slots: BTreeMap<EquippedSlot, EquippedItem>,
    pub description: String,
    /// When `true`, restoring replaces the build's equipped map verbatim (used
    /// for PoB2-load rollback; automatically invalidated if any item is pasted).
    /// When `false`, restoring only fills currently empty slots.
    pub replace_all: bool,
}

/// Interactive per-slot PoE 2 stash/vendor upgrade regex builder state (Tab 1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SlotRegexBuilderState {
    pub selected_slot: Option<GearSlot>,
    pub selection: SlotRegexSelection,
    pub regex_text: String,
    pub is_manually_edited: bool,
    pub was_truncated: bool,
    pub included_count: usize,
    pub dropped_count: usize,
    pub copied_until: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedPathOverrides {
    client_log_path: Option<PathBuf>,
    poe2_user_dir: Option<PathBuf>,
}

fn load_path_overrides(data_dir: &Path) -> PersistedPathOverrides {
    let path = data_dir.join(PATHS_OVERRIDES_FILENAME);
    let Ok(bytes) = fs::read(path) else {
        return PersistedPathOverrides::default();
    };
    let clean = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(clean).unwrap_or_default()
}

fn save_path_overrides_atomic(
    data_dir: &Path,
    overrides: &PersistedPathOverrides,
) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(overrides).map_err(|e| e.to_string())?;
    let tmp = data_dir.join(format!(
        "{PATHS_OVERRIDES_FILENAME}.tmp.{}",
        std::process::id()
    ));
    let final_path = data_dir.join(PATHS_OVERRIDES_FILENAME);
    let mut f = File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    fs::rename(&tmp, &final_path).map_err(|e| e.to_string())
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

/// Default production clipboard text reader backed by already-locked `arboard 3.7.0`.
pub fn read_system_clipboard_text() -> Result<String, String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    clipboard
        .get_text()
        .map_err(|e| format!("Could not read text from clipboard: {e}"))
}

/// Top-level `eframe 0.38` solo-first desktop application uniting `nem-poe2-core`,
/// `WindowModeController`, and Option A1 self-updater.
pub struct CompanionApp {
    pub paths: AppPaths,
    pub cli_data_dir: Option<PathBuf>,
    pub session: CompanionSession,
    pub window_mode: WindowModeController,
    pub workers: BackgroundWorkers,
    pub updater: Updater,

    pub active_tab: AppTab,
    pub selected_bracket_idx: usize,
    pub selected_tree_step_idx: usize,

    // C7 Campaign Bonuses slide-over drawer, Guide Notes slide-over drawer & C8 Settings gear popover state.
    pub bonus_drawer_open: bool,
    pub bonus_drawer_completed_expanded: bool,
    pub guide_drawer_open: bool,
    pub guide_drawer_overview_expanded: bool,
    pub guide_drawer_open_faqs: BTreeSet<usize>,
    pub rotations_strip_expanded: bool,
    pub settings_popover_open: bool,
    pub show_regex_builder: bool,

    // Ephemeral Passive Tree & BuildPlanner UI state (never persisted in state.json).
    pub tree_viewport: TreeViewport,
    pub tree_needs_fit: bool,
    pub tree_search: String,
    pub tree_focus_node: Option<usize>,
    pub tree_selected_node: Option<usize>,
    pub tree_context_menu_node: Option<usize>,
    pub tree_sync_count_input: String,
    pub tree_attr_hud_expanded: bool,
    pub tree_notables_hud_open: bool,
    pub cached_hit_index: Option<TreeHitIndex>,
    pub discovered_build_files: Vec<DiscoveredBuildFile>,
    pub cli_forced_size: Option<[f32; 2]>,
    pub selected_paper_doll_slot: EquippedSlot,
    pub paper_doll_icons: PaperDollIconCache,
    pub brand_icon_tex: Option<egui::TextureHandle>,
    /// Active Passive Tree camera toolbar preset (`0=Fit Step, 1=Class Start, 2=Ascendancy, 3=Full Tree`).
    pub tree_active_preset: u8,
    /// Ephemeral UI expand/collapse override for Tab 3 `GOOD TO HAVES` keyed by `(build_id, bracket.id, slot)`.
    pub trade2_gth_expanded_slots: BTreeMap<(String, String, EquippedSlot), bool>,
    /// Ephemeral Tab 3 inline `Min:` text edit buffers keyed by
    /// `(build_id, bracket.id, slot, section_id, row_idx, stat_id)` (`B1`).
    pub trade2_min_edit_buffers:
        BTreeMap<(String, String, EquippedSlot, u8, usize, String), String>,
    /// Ephemeral Tab 3 PoB2 delta states for equipped slots and candidate paste drawer (`V060`).
    pub pob2_equipped_delta_state: BTreeMap<EquippedSlot, Pob2UiDeltaState>,
    pub pob2_candidate_delta_state: Option<Pob2UiDeltaState>,

    // C6 Official NeverSink PoE 2 Quick-Deploy ephemeral UI state.
    pub neversink_deploying: bool,
    pub neversink_last_error: Option<String>,
    pub neversink_last_receipt: Option<NeverSinkDeployReceipt>,

    pub build_switch_suggestion: Option<BuildSwitchSuggestion>,
    pub last_log_summary: String,
    pub startup_notice: Option<String>,

    pub import_modal_open: bool,
    pub import_modal_tab: ImportModalTab,
    pub import_ggg_input: String,
    pub import_pob2_input: String,
    pub import_maxroll_url_input: String,
    pub maxroll_importing: bool,
    pub import_modal_feedback: Option<(String, bool)>,
    pub edit_regex_buf: String,
    pub edit_notes_buf: String,

    pub slot_regex_builder: SlotRegexBuilderState,

    // Trade2 & external link launcher + Equipped Gear Paste seams + ephemeral UI state.
    pub trade_url_launcher: fn(&str) -> Result<(), String>,
    pub external_url_launcher: fn(&str) -> Result<(), String>,
    pub clipboard_reader: fn() -> Result<String, String>,
    pub gear_paste_drawer_open: bool,
    pub gear_paste_drawer_text: String,
    pub gear_paste_target_slot: Option<EquippedSlot>,
    pub last_gear_paste_feedback: Option<(String, bool)>,
    pub trade2_url_copied_until: Option<f64>,
    pub settings_trade_league_input: String,
    pub settings_trade_max_buyout_input: String,
    pub settings_trade_max_fee_input: String,

    pub settings_client_log_input: String,
    pub settings_poe2_dir_input: String,
    pub settings_editing_client_log: bool,
    pub settings_editing_poe2_dir: bool,
    pub settings_focus_client_log_once: bool,
    pub settings_focus_poe2_dir_once: bool,

    // Ephemeral inline Build Manager UI state (v0.5.0 Top-Bar Loadout Actions + Left Rail).
    pub renaming_build_id: Option<String>,
    pub rename_build_input: String,
    pub confirm_delete_build_id: Option<String>,
    pub left_rail_collapsed: bool,
    pub loadout_action_modal: Option<LoadoutActionModal>,
    pub offset_popover_open: bool,
    pub edit_stage_drawer_open: bool,
    pub edit_stage_draft: Option<LevelBracket>,
    pub edit_stage_split_level_input: String,
    pub edit_stage_selected_slot: GearSlot,
    pub tab1_slot_filter: Option<GearSlot>,
    pub pending_tree_focus_node: Option<usize>,

    // Ticket 06: Batch Paste controller + opt-in PoB2 reference gear loading UI state.
    pub batch_paste: BatchPasteController,
    pub import_pob2_load_gear: bool,
    pub pob2_gear_confirm_open: bool,
    pub pob2_gear_clear_others: bool,

    // Destructive gear-clear confirmation modal & Undo stack safeguard.
    pub confirm_clear_all_gear_open: bool,
    pub gear_clear_undo_stack: Vec<ClearedGearUndoSnapshot>,
    /// Set when an unreadable `state.json` could not be safely copied to a
    /// `.corrupt.*` backup on startup, blocking any overwrite of `state.json`.
    pub state_persist_blocked: bool,

    pub toast: Option<Toast>,
    pub current_ui_time: f64,
    initial_window_applied: bool,
}

impl CompanionApp {
    /// Production constructor used by `main.rs`.
    pub fn new(ctx: &egui::Context, cli_data_dir: Option<PathBuf>, mut paths: AppPaths) -> Self {
        let overrides = load_path_overrides(&paths.data_dir);
        if let Some(log_override) = overrides.client_log_path {
            paths.client_log_path = Some(log_override);
        }
        if let Some(poe2_override) = overrides.poe2_user_dir {
            paths.poe2_user_dir = poe2_override;
        }
        Self::new_with_config(
            ctx,
            cli_data_dir,
            paths,
            BackgroundWorkers::default_poll_interval(),
            !cfg!(test),
        )
    }

    /// Fully injectable constructor used by both production startup and
    /// isolated `TempDir` seam tests.
    pub fn new_with_config(
        ctx: &egui::Context,
        cli_data_dir: Option<PathBuf>,
        paths: AppPaths,
        tail_poll_interval: Duration,
        auto_check_updates: bool,
    ) -> Self {
        install_theme(ctx);
        warm_embedded_tree_async();

        let mut startup_notice = None;
        let mut persist_seed_state = false;
        let mut state_persist_blocked = false;
        let mut load_failed = false;
        let mut session = match load_session_for_startup(&paths.data_dir) {
            Ok(Some(report)) => {
                if report.needs_persist {
                    persist_seed_state = true;
                }
                if report.recovered_from_backup {
                    if let Some(preserved_path) = report.preserved_corrupt_path {
                        startup_notice = Some(format!(
                            "Recovered previous backup state.json.bak because state.json was unreadable; preserved corrupt file at {}.",
                            preserved_path.display()
                        ));
                    } else if let Some(copy_err) = report.preservation_error {
                        state_persist_blocked = true;
                        startup_notice = Some(format!(
                            "Recovered previous backup state.json.bak in memory, but failed to back up corrupt state.json ({copy_err}); saving to state.json is paused to protect the existing file on disk."
                        ));
                    }
                }
                report.session
            }
            Ok(None) => CompanionSession::new(),
            Err(err) => {
                load_failed = true;
                let state_path = paths.data_dir.join(STATE_FILENAME);
                if state_path.exists() {
                    match preserve_corrupt_state_file(&paths.data_dir) {
                        Ok(preserved_path) => {
                            startup_notice = Some(format!(
                                "Could not load saved state.json ({err}); preserved corrupt copy at {} and started fresh session.",
                                preserved_path.display()
                            ));
                        }
                        Err(copy_err) => {
                            state_persist_blocked = true;
                            startup_notice = Some(format!(
                                "Could not load saved state.json ({err}) and failed to preserve a backup copy ({copy_err}); saving to state.json is paused to protect the existing file on disk."
                            ));
                        }
                    }
                } else {
                    startup_notice = Some(format!(
                        "Could not load saved state.json ({err}); started fresh session."
                    ));
                }
                CompanionSession::new()
            }
        };

        let saved_watermark = paths
            .client_log_path
            .as_deref()
            .and_then(|p| session.watermark_offset_for(p));

        let (mut workers, seed_events, seed_end_offset, warnings) =
            BackgroundWorkers::spawn_with_watermark(
                paths.client_log_path.clone(),
                saved_watermark,
                tail_poll_interval,
            );
        // Strictly lazy PoB2 worker registration (zero startup extraction or subprocess spawn).
        workers.set_pob2_factory(default_pob2_adapter_factory(paths.data_dir.clone()));
        if !warnings.is_empty() {
            let joined = warnings.join(" | ");
            startup_notice = Some(match startup_notice {
                Some(prev) => format!("{prev} | {joined}"),
                None => joined,
            });
        }

        if !seed_events.is_empty() {
            let fx = session.apply(SessionEvent::SeedLogEvents(seed_events));
            if !fx.is_empty() {
                persist_seed_state = true;
            }
        }
        if let (Some(log_path), Some(end_offset)) = (&paths.client_log_path, seed_end_offset) {
            if saved_watermark != Some(end_offset) && end_offset > 0 {
                session.set_client_log_watermark(log_path.clone(), end_offset);
                persist_seed_state = true;
            } else if saved_watermark.is_none() && end_offset == 0 {
                session.set_client_log_watermark(log_path.clone(), 0);
            }
        }
        if persist_seed_state && !load_failed && !state_persist_blocked {
            match save_session_atomic_with_warning(&paths.data_dir, &session) {
                Ok((_, Some(warn))) => {
                    let msg = format!("Saved startup state.json, but {warn}.");
                    startup_notice = Some(match startup_notice {
                        Some(prev) => format!("{prev} | {msg}"),
                        None => msg,
                    });
                }
                Ok((_, None)) => {}
                Err(save_err) => {
                    let msg = format!("Could not persist startup state.json ({save_err}).");
                    startup_notice = Some(match startup_notice {
                        Some(prev) => format!("{prev} | {msg}"),
                        None => msg,
                    });
                }
            }
        }

        let window_mode = WindowModeController::load_from_dir(&paths.data_dir);
        let updater = Updater::spawn(ctx.clone(), auto_check_updates);

        let selected_bracket_idx = session.saved_bracket_index_for_active_build().unwrap_or(0);
        let selected_tree_step_idx = session
            .saved_tree_step_index_for_active_build()
            .unwrap_or(selected_bracket_idx);
        let settings_client_log_input = paths
            .client_log_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let settings_poe2_dir_input = paths.poe2_user_dir.display().to_string();
        let settings_trade_league_input = session.trade2_settings.league.clone();
        let settings_trade_max_buyout_input = session
            .trade2_settings
            .max_buyout_amount
            .filter(|&v| v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let settings_trade_max_fee_input = session
            .trade2_settings
            .max_gold_fee
            .filter(|&v| v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let last_log_summary = match (&paths.client_log_path, &session.local_status.friendly_zone) {
            (Some(_), Some(zone)) => format!(
                "Seeded from Client.txt -> {} (Lv {})",
                zone, session.local_status.level
            ),
            (Some(p), None) => format!("Watching {} (read-only)", p.display()),
            (None, _) => {
                "Client.txt not auto-detected. Configure in Settings (gear icon).".to_string()
            }
        };

        let initial_paper_doll_slot = session.active_weapon_set().main_hand_slot();
        let mut app = Self {
            paths,
            cli_data_dir,
            session,
            window_mode,
            workers,
            updater,
            active_tab: AppTab::LevelingGuide,
            selected_bracket_idx,
            selected_tree_step_idx,
            bonus_drawer_open: false,
            bonus_drawer_completed_expanded: false,
            guide_drawer_open: false,
            guide_drawer_overview_expanded: false,
            guide_drawer_open_faqs: BTreeSet::new(),
            rotations_strip_expanded: false,
            settings_popover_open: false,
            show_regex_builder: false,
            tree_viewport: TreeViewport::default(),
            tree_needs_fit: true,
            tree_search: String::new(),
            tree_focus_node: None,
            tree_selected_node: None,
            tree_context_menu_node: None,
            tree_sync_count_input: String::new(),
            tree_attr_hud_expanded: true,
            tree_notables_hud_open: false,
            cached_hit_index: None,
            discovered_build_files: Vec::new(),
            cli_forced_size: None,
            selected_paper_doll_slot: initial_paper_doll_slot,
            paper_doll_icons: PaperDollIconCache::default(),
            brand_icon_tex: crate::theme::load_brand_icon_texture(ctx),
            tree_active_preset: 0,
            trade2_gth_expanded_slots: BTreeMap::new(),
            trade2_min_edit_buffers: BTreeMap::new(),
            pob2_equipped_delta_state: BTreeMap::new(),
            pob2_candidate_delta_state: None,
            neversink_deploying: false,
            neversink_last_error: None,
            neversink_last_receipt: None,
            build_switch_suggestion: None,
            last_log_summary,
            startup_notice,
            import_modal_open: false,
            import_modal_tab: ImportModalTab::GggBuild,
            import_ggg_input: String::new(),
            import_pob2_input: String::new(),
            import_maxroll_url_input: String::new(),
            maxroll_importing: false,
            import_modal_feedback: None,
            edit_regex_buf: String::new(),
            edit_notes_buf: String::new(),
            slot_regex_builder: SlotRegexBuilderState::default(),
            trade_url_launcher: crate::updater::open_trade2_url,
            external_url_launcher: crate::updater::open_validated_external_url,
            clipboard_reader: read_system_clipboard_text,
            gear_paste_drawer_open: false,
            gear_paste_drawer_text: String::new(),
            gear_paste_target_slot: None,
            last_gear_paste_feedback: None,
            trade2_url_copied_until: None,
            settings_trade_league_input,
            settings_trade_max_buyout_input,
            settings_trade_max_fee_input,
            settings_client_log_input,
            settings_poe2_dir_input,
            settings_editing_client_log: false,
            settings_editing_poe2_dir: false,
            settings_focus_client_log_once: false,
            settings_focus_poe2_dir_once: false,
            renaming_build_id: None,
            rename_build_input: String::new(),
            confirm_delete_build_id: None,
            left_rail_collapsed: false,
            loadout_action_modal: None,
            offset_popover_open: false,
            edit_stage_drawer_open: false,
            edit_stage_draft: None,
            edit_stage_split_level_input: String::new(),
            edit_stage_selected_slot: GearSlot::Weapon,
            tab1_slot_filter: None,
            pending_tree_focus_node: None,
            batch_paste: BatchPasteController::new(),
            import_pob2_load_gear: false,
            pob2_gear_confirm_open: false,
            pob2_gear_clear_others: false,
            confirm_clear_all_gear_open: false,
            gear_clear_undo_stack: Vec::new(),
            state_persist_blocked,
            toast: None,
            current_ui_time: 0.0,
            initial_window_applied: false,
        };
        app.clamp_selected_indices();
        app.sync_edit_buffers_from_selected_bracket();
        app.refresh_slot_regex_builder_for_current_bracket(true);
        app.sync_rotations_strip_expanded();
        app
    }

    /// Synchronizes `rotations_strip_expanded` for the active build & bracket:
    /// defaults to expanded (`true`) whenever the active stage has rotations and
    /// `session.rotations_strip_collapsed_by_build` does not record explicit collapse (`V060`).
    pub fn sync_rotations_strip_expanded(&mut self) {
        let active_stage_has_rotations = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx))
            .and_then(|bk| bk.stage_sections.get("rotations"))
            .is_some_and(|r| !r.trim().is_empty());
        let collapsed_flag = self
            .session
            .is_rotations_strip_collapsed(&self.session.active_build_id);
        self.rotations_strip_expanded = active_stage_has_rotations && !collapsed_flag;
    }

    /// Persists `self.session` atomically while honoring `state_persist_blocked`.
    pub(crate) fn persist_session(&mut self) {
        if self.state_persist_blocked {
            return;
        }
        match save_session_atomic_with_warning(&self.paths.data_dir, &self.session) {
            Ok((_, Some(warn))) => {
                self.set_toast(format!("Saved state.json, but {warn}."), true);
            }
            Ok((_, None)) => {}
            Err(err) => {
                self.set_toast(format!("Failed saving state.json: {err}"), true);
            }
        }
    }

    /// Toggles the Tab 1 `COMBOS & ROTATION` strip and persists the user's collapse choice per build.
    pub fn toggle_rotations_strip_expanded(&mut self) {
        self.rotations_strip_expanded = !self.rotations_strip_expanded;
        let build_id = self.session.active_build_id.clone();
        if !build_id.is_empty()
            && self
                .session
                .set_rotations_strip_collapsed(&build_id, !self.rotations_strip_expanded)
        {
            self.persist_session();
        }
    }

    /// Safely clamps `selected_bracket_idx` and `selected_tree_step_idx` to the
    /// active build's current bracket/step counts (`F7`).
    pub fn clamp_selected_indices(&mut self) {
        if let Some(build) = self.session.active_build() {
            self.selected_bracket_idx = build.clamp_bracket_index(self.selected_bracket_idx);
            let step_len = if !build.tree_steps.is_empty() {
                build.tree_steps.len()
            } else {
                build.brackets.len()
            };
            self.selected_tree_step_idx = if step_len == 0 {
                0
            } else {
                self.selected_tree_step_idx.min(step_len - 1)
            };
        } else {
            self.selected_bracket_idx = 0;
            self.selected_tree_step_idx = 0;
        }
    }

    /// Maps a Tab 1 9-slot `GearSlot` click straight to the matching `EquippedSlot`
    /// on Tab 3 (`Gear & Trade`), selecting it and switching tabs (`v0.4.0 C3`).
    pub fn open_slot_on_gear_and_trade(&mut self, slot: GearSlot) {
        let ws = self.active_weapon_set();
        let target = match slot {
            GearSlot::Weapon => ws.main_hand_slot(),
            GearSlot::Offhand => ws.off_hand_slot(),
            GearSlot::Helmet => EquippedSlot::Helmet,
            GearSlot::BodyArmour => EquippedSlot::BodyArmour,
            GearSlot::Gloves => EquippedSlot::Gloves,
            GearSlot::Boots => EquippedSlot::Boots,
            GearSlot::Amulet => EquippedSlot::Amulet,
            GearSlot::Rings => EquippedSlot::Ring1,
            GearSlot::Belt => EquippedSlot::Belt,
        };
        self.selected_paper_doll_slot = target;
        self.select_gear_slot_for_regex(slot);
        self.active_tab = AppTab::GearAndTrade;
    }

    /// Selects the preferred NeverSink PoE 2 strictness preset and persists it.
    pub fn select_neversink_strictness(&mut self, strictness: NeverSinkStrictness) {
        self.neversink_last_error = None;
        self.dispatch_session_event(SessionEvent::SetNeverSinkStrictness(strictness));
    }

    /// Strictly user-initiated NeverSink official PoE 2 filter deploy (zero background polling).
    pub fn deploy_neversink_filter_now(&mut self, ctx: &egui::Context) {
        if self.updater.install_in_progress() || self.neversink_deploying {
            return;
        }
        let strictness = self.session.neversink_strictness;
        self.neversink_last_error = None;
        match self.workers.start_neversink_deploy(
            ctx.clone(),
            strictness,
            self.paths.data_dir.clone(),
            self.paths.poe2_user_dir.clone(),
        ) {
            Ok(()) => {
                self.neversink_deploying = true;
                self.set_toast(
                    format!(
                        "Deploying official NeverSink {} filter...",
                        strictness.display_name()
                    ),
                    false,
                );
            }
            Err(err) => {
                self.neversink_last_error = Some(err.clone());
                self.set_toast(err, true);
            }
        }
    }

    /// Returns `true` when `Client.txt` `[Item Filter]` confirmed a successful reload
    /// of the currently deployed NeverSink filter.
    pub fn is_deployed_neversink_reloaded(&self) -> bool {
        let Some(deployed) = &self.session.neversink_deployed else {
            return false;
        };
        let Some(reloaded) = &self.session.local_status.filter_last_reloaded else {
            return false;
        };
        if !reloaded.succeeded {
            return false;
        }
        let deployed_stem = deployed
            .filename
            .strip_suffix(".filter")
            .unwrap_or(&deployed.filename)
            .to_ascii_lowercase();
        let reloaded_lower = reloaded.filter_name.to_ascii_lowercase();
        reloaded_lower.contains(&deployed_stem)
            || reloaded_lower.contains(&deployed.strictness.type_code().to_ascii_lowercase())
    }

    /// Commits an inline Build Manager rename for `self.renaming_build_id`.
    pub fn commit_inline_build_rename(&mut self) -> bool {
        let Some(build_id) = self.renaming_build_id.clone() else {
            return false;
        };
        let Some(clean) = sanitize_display_name(&self.rename_build_input, 48) else {
            self.set_toast("Build name cannot be empty.", true);
            return false;
        };
        self.dispatch_session_event(SessionEvent::RenameBuildPack {
            build_id,
            new_name: clean.clone(),
        });
        self.renaming_build_id = None;
        self.rename_build_input.clear();
        self.set_toast(format!("Renamed build to '{clean}'."), false);
        true
    }

    /// Confirms deletion of `build_id` (starter or imported) and resynchronizes UI state.
    pub fn confirm_delete_build(&mut self, build_id: String) {
        let deleted_name = self
            .session
            .builds
            .iter()
            .find(|b| b.id == build_id)
            .map(|b| b.name.clone())
            .unwrap_or_else(|| build_id.clone());
        self.dispatch_session_event(SessionEvent::DeleteBuildPack {
            build_id: build_id.clone(),
        });
        self.gear_clear_undo_stack
            .retain(|u| u.build_id != build_id);
        self.trade2_gth_expanded_slots
            .retain(|(bid, _, _), _| bid != &build_id);
        self.trade2_min_edit_buffers
            .retain(|(bid, _, _, _, _, _), _| bid != &build_id);
        self.confirm_clear_all_gear_open = false;
        self.confirm_delete_build_id = None;
        self.renaming_build_id = None;
        self.rename_build_input.clear();
        self.clear_transient_per_build_ui_state();
        self.selected_bracket_idx = self
            .session
            .saved_bracket_index_for_active_build()
            .unwrap_or(0);
        self.selected_tree_step_idx = self
            .session
            .saved_tree_step_index_for_active_build()
            .unwrap_or(self.selected_bracket_idx);
        self.clamp_selected_indices();
        self.sync_selected_paper_doll_slot_to_active_weapon_set();
        self.tree_needs_fit = true;
        self.sync_edit_buffers_from_selected_bracket();
        self.refresh_slot_regex_builder_for_current_bracket(true);
        self.set_toast(format!("Deleted build '{deleted_name}'."), false);
    }

    /// Restores any deleted/missing bundled starter builds without overwriting existing builds.
    pub fn restore_starter_builds(&mut self) {
        let missing_before = self.session.missing_starter_build_count();
        self.dispatch_session_event(SessionEvent::RestoreStarterBuilds);
        self.confirm_delete_build_id = None;
        self.renaming_build_id = None;
        self.selected_bracket_idx = self
            .session
            .saved_bracket_index_for_active_build()
            .unwrap_or(0);
        self.selected_tree_step_idx = self
            .session
            .saved_tree_step_index_for_active_build()
            .unwrap_or(self.selected_bracket_idx);
        self.clamp_selected_indices();
        self.sync_selected_paper_doll_slot_to_active_weapon_set();
        self.tree_needs_fit = true;
        self.sync_edit_buffers_from_selected_bracket();
        self.refresh_slot_regex_builder_for_current_bracket(true);
        if missing_before > 0 {
            self.set_toast(
                format!("Restored {missing_before} starter build(s)."),
                false,
            );
        } else {
            self.set_toast("All 3 starter builds are already loaded.", false);
        }
    }

    pub fn apply_startup_overrides(&mut self, cli: &CliLaunchOptions) {
        if let Some(build_id) = &cli.initial_build_id {
            let resolved = if self.session.builds.iter().any(|b| b.id == *build_id) {
                Some(build_id.clone())
            } else {
                let canonical = canonicalize_legacy_build_id(build_id);
                self.session
                    .builds
                    .iter()
                    .find(|b| b.id == canonical)
                    .map(|b| b.id.clone())
            };
            if let Some(target_id) = resolved {
                self.select_build_and_sync(target_id);
            }
        }
        if let Some(step) = cli.initial_step {
            self.select_tree_step_and_sync_bracket(step);
        }
        if let Some(tab) = cli.initial_tab {
            self.active_tab = tab;
            if tab == AppTab::PassiveTree {
                self.tree_needs_fit = true;
            }
        }
        if cli.open_bonus_drawer {
            self.bonus_drawer_open = true;
            self.guide_drawer_open = false;
            self.close_settings_popover();
        } else if cli.open_settings_popover {
            self.settings_popover_open = true;
            self.bonus_drawer_open = false;
            self.guide_drawer_open = false;
        }
        self.cli_forced_size = cli.initial_size;
        self.clamp_selected_indices();
    }

    /// Opens the right-docked `Guide Notes` slide-over drawer, closing any
    /// mutually exclusive drawers or popovers.
    pub fn open_guide_drawer(&mut self) {
        self.guide_drawer_open = true;
        self.bonus_drawer_open = false;
        self.close_settings_popover();
        self.offset_popover_open = false;
    }

    /// Toggles the right-docked `Guide Notes` slide-over drawer.
    pub fn toggle_guide_drawer(&mut self) {
        if self.guide_drawer_open {
            self.guide_drawer_open = false;
        } else {
            self.open_guide_drawer();
        }
    }

    /// Validates and opens an allowlisted external HTTPS link (Maxroll guide
    /// or author loot filter) via the injectable `external_url_launcher` seam.
    pub fn open_external_url(&mut self, raw_url: &str) {
        let trimmed = raw_url.trim();
        let safe = nem_poe2_core::validate_maxroll_source_url(trimmed)
            .or_else(|| nem_poe2_core::normalize_and_validate_loot_filter_url(trimmed));
        let Some(valid_url) = safe else {
            self.set_toast("Blocked invalid or unsafe external URL.".to_string(), true);
            return;
        };
        if let Err(err) = (self.external_url_launcher)(&valid_url) {
            self.set_toast(err, true);
        }
    }

    /// Closes the `C8` Settings gear popover and clears all path edit and
    /// one-shot focus flags (`v0.4.0 N1`).
    pub fn close_settings_popover(&mut self) {
        self.settings_popover_open = false;
        self.settings_editing_client_log = false;
        self.settings_editing_poe2_dir = false;
        self.settings_focus_client_log_once = false;
        self.settings_focus_poe2_dir_once = false;
    }

    /// Dispatches `Escape` (closing drawer/popover/modals) and `Ctrl+1..3` tab switches.
    pub fn handle_tab_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.confirm_clear_all_gear_open {
                self.confirm_clear_all_gear_open = false;
                return true;
            }
            if self.pob2_gear_confirm_open {
                self.pob2_gear_confirm_open = false;
                return true;
            }
            if self.loadout_action_modal.is_some() {
                self.loadout_action_modal = None;
                return true;
            }
            if self.offset_popover_open {
                self.offset_popover_open = false;
                return true;
            }
            if self.edit_stage_drawer_open {
                self.edit_stage_drawer_open = false;
                self.edit_stage_draft = None;
                return true;
            }
            if self.guide_drawer_open {
                self.guide_drawer_open = false;
                return true;
            }
            if self.bonus_drawer_open {
                self.bonus_drawer_open = false;
                return true;
            }
            if self.settings_popover_open {
                self.close_settings_popover();
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                return true;
            }
        }
        if ctx.text_edit_focused()
            || self.import_modal_open
            || self.bonus_drawer_open
            || self.guide_drawer_open
            || self.settings_popover_open
            || self.loadout_action_modal.is_some()
            || self.edit_stage_drawer_open
            || self.confirm_clear_all_gear_open
            || self.pob2_gear_confirm_open
            || self.window_mode.is_minibar()
        {
            return false;
        }
        let target = ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::CTRL, egui::Key::Num1) {
                Some(AppTab::LevelingGuide)
            } else if i.consume_key(egui::Modifiers::CTRL, egui::Key::Num2) {
                Some(AppTab::PassiveTree)
            } else if i.consume_key(egui::Modifiers::CTRL, egui::Key::Num3) {
                Some(AppTab::GearAndTrade)
            } else {
                None
            }
        });
        if let Some(tab) = target {
            self.active_tab = tab;
            if tab == AppTab::PassiveTree {
                self.tree_needs_fit = true;
            }
            return true;
        }
        false
    }

    /// Persists the active build's currently selected bracket and passive-tree step (`v0.3.3`).
    fn persist_active_build_selection(&mut self) {
        let Some(build) = self.session.active_build() else {
            return;
        };
        let build_id = build.id.clone();
        let bracket_id = build
            .brackets
            .get(self.selected_bracket_idx)
            .map(|b| b.id.clone());
        let tree_step_idx = Some(self.selected_tree_step_idx);
        self.dispatch_session_event(SessionEvent::SetBuildSelection {
            build_id,
            bracket_id,
            tree_step_idx,
        });
    }

    /// Clears all transient UI overlays, drafts, filters, and input state that
    /// belong strictly to the previous build so switching or deleting builds
    /// leaves zero cross-build UI leakage.
    fn clear_transient_per_build_ui_state(&mut self) {
        self.confirm_clear_all_gear_open = false;
        self.renaming_build_id = None;
        self.confirm_delete_build_id = None;
        self.build_switch_suggestion = None;
        self.offset_popover_open = false;
        self.guide_drawer_open = false;
        self.guide_drawer_overview_expanded = false;
        self.guide_drawer_open_faqs.clear();
        self.rotations_strip_expanded = false;
        self.edit_stage_drawer_open = false;
        self.edit_stage_draft = None;
        self.edit_stage_split_level_input.clear();
        self.pob2_gear_confirm_open = false;
        self.pob2_gear_clear_others = false;
        self.gear_paste_drawer_open = false;
        self.gear_paste_drawer_text.clear();
        self.gear_paste_target_slot = None;
        self.last_gear_paste_feedback = None;
        self.tab1_slot_filter = None;
        self.batch_paste.disable();
        self.tree_search.clear();
        self.tree_focus_node = None;
        self.tree_selected_node = None;
        self.tree_context_menu_node = None;
        self.pending_tree_focus_node = None;
        self.tree_sync_count_input.clear();
        self.tree_active_preset = 0;
        self.trade2_min_edit_buffers.clear();
    }

    /// Selects a build pack and immediately restores its persisted character level,
    /// zone/Act, bracket, tree step, weapon set, and UI state (`v0.3.3`).
    pub fn select_build_and_sync(&mut self, build_id: String) {
        let switched = self.session.active_build_id != build_id;
        if switched {
            self.persist_active_build_selection();
        }
        self.dispatch_session_event(SessionEvent::SelectBuild { build_id });
        self.clear_transient_per_build_ui_state();

        let restored_bracket = self
            .session
            .saved_bracket_index_for_active_build()
            .unwrap_or(0);
        let restored_step = self.session.saved_tree_step_index_for_active_build();
        self.apply_bracket_and_step_ui(restored_bracket, restored_step);
        self.sync_rotations_strip_expanded();
        self.sync_selected_paper_doll_slot_to_active_weapon_set();
        self.refresh_slot_regex_builder_for_current_bracket(true);
    }

    fn apply_bracket_and_step_ui(&mut self, bracket_idx: usize, explicit_step: Option<usize>) {
        if let Some(build) = self.session.active_build() {
            let b_len = build.brackets.len();
            if b_len == 0 {
                self.selected_bracket_idx = 0;
                self.selected_tree_step_idx = 0;
                return;
            }
            let clamped = bracket_idx.min(b_len - 1);
            self.selected_bracket_idx = clamped;

            let s_len = if !build.tree_steps.is_empty() {
                build.tree_steps.len()
            } else {
                b_len
            };
            if let Some(step) = explicit_step {
                self.selected_tree_step_idx = step.min(s_len.saturating_sub(1));
            } else if build.tree_steps.is_empty() || build.tree_steps.len() == b_len {
                self.selected_tree_step_idx = clamped;
            } else if let Some(bk) = build.brackets.get(clamped) {
                let mapped = build
                    .tree_steps
                    .iter()
                    .position(|s| {
                        let lo = s.min_level.unwrap_or(1);
                        let hi = s.max_level.unwrap_or(100);
                        lo <= bk.max_level && hi >= bk.min_level
                    })
                    .unwrap_or_else(|| clamped.min(build.tree_steps.len() - 1));
                self.selected_tree_step_idx = mapped;
            }
        }
        self.tree_needs_fit = true;
        self.sync_edit_buffers_from_selected_bracket();
        self.refresh_slot_regex_builder_for_current_bracket(false);
        self.sync_rotations_strip_expanded();
    }

    /// Selects a level bracket on Tab 1 and synchronizes Tab 2's passive tree step.
    pub fn select_bracket_and_sync_step(&mut self, bracket_idx: usize) {
        self.apply_bracket_and_step_ui(bracket_idx, None);
        self.persist_active_build_selection();
    }

    /// Manually selects a Progression Stage from the Left Command Rail (Story 16),
    /// setting `manual_stage_override = true` and synchronizing Tabs 1, 2, and 3.
    pub fn select_stage_manual(&mut self, bracket_idx: usize) {
        if !self.session.active_build_id.is_empty() {
            let build_id = self.session.active_build_id.clone();
            self.dispatch_session_event(SessionEvent::SetManualStageOverride {
                build_id,
                manual: true,
            });
        }
        self.select_bracket_and_sync_step(bracket_idx);
    }

    /// Clears Story 16 manual stage override and snaps back to the live character level's stage.
    pub fn resume_live_stage(&mut self) {
        let build_id = self.session.active_build_id.clone();
        if build_id.is_empty() {
            return;
        }
        let target_lv = self
            .session
            .character_progress_level(&build_id)
            .unwrap_or(self.session.local_status.level);
        self.dispatch_session_event(SessionEvent::ResumeLiveStage { build_id });
        let target_idx = self
            .session
            .saved_bracket_index_for_active_build()
            .unwrap_or(0);
        self.apply_bracket_and_step_ui(target_idx, None);
        self.set_toast(format!("Resumed live tracking (Lv {target_lv})."), false);
    }

    /// Opens the slide-over `Edit Stage` drawer for `stage_idx`.
    pub fn open_edit_stage_drawer(&mut self, stage_idx: usize) {
        self.select_bracket_and_sync_step(stage_idx);
        if let Some(bk) = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx))
            .cloned()
        {
            let mid = bk
                .min_level
                .saturating_add(bk.max_level.saturating_sub(bk.min_level) / 2);
            let default_split = mid.max(bk.min_level.saturating_add(1)).min(bk.max_level);
            self.edit_stage_split_level_input = default_split.to_string();
            self.edit_stage_draft = Some(bk);
            self.edit_stage_drawer_open = true;
            self.bonus_drawer_open = false;
            self.guide_drawer_open = false;
            self.close_settings_popover();
            self.offset_popover_open = false;
        }
    }

    /// Switches to Tab 2 (`2. Passive Tree`) and centers the camera on the first
    /// unpicked allocated selectable `+5 Attribute` node (`ADR-0006`).
    pub fn jump_to_first_unpicked_attribute_node(&mut self) {
        let Ok(graph) = load_embedded_tree() else {
            return;
        };
        let build_id = self.session.active_build_id.clone();
        if let Some(node_idx) = self.session.first_unpicked_allocated_attribute_node(
            &build_id,
            graph,
            Some(self.selected_bracket_idx),
        ) {
            let n = &graph.nodes[node_idx];
            self.active_tab = AppTab::PassiveTree;
            self.tree_selected_node = Some(node_idx);
            self.tree_focus_node = Some(node_idx);
            self.pending_tree_focus_node = Some(node_idx);
            self.tree_viewport.focus_world_point([n.x, n.y], 0.22);
            self.tree_needs_fit = false;
        } else {
            self.active_tab = AppTab::PassiveTree;
            self.set_toast("All allocated +5 Attribute nodes are picked.", false);
        }
    }

    /// Creates a brand-new blank Build Loadout and synchronizes UI state.
    pub fn create_blank_build(
        &mut self,
        name: String,
        class_name: String,
        ascendancy: Option<String>,
        armor_defense_archetype: Option<ArmorDefenseArchetype>,
    ) {
        let (new_id, fx) = self.session.create_blank_loadout(
            &name,
            &class_name,
            ascendancy.as_deref(),
            armor_defense_archetype,
        );
        self.apply_session_effects(fx);
        self.select_build_and_sync(new_id);
        let disp = self
            .session
            .active_build()
            .map(|b| b.name.clone())
            .unwrap_or(name);
        self.set_toast(format!("Created blank build '{disp}'."), false);
    }

    /// Returns the active build's resolved [`ArmorDefenseArchetype`] (explicit
    /// per-build override or class-themed smart default) (`v0.5.6`).
    pub fn active_armor_defense_archetype(&self) -> Option<ArmorDefenseArchetype> {
        self.session
            .active_build()
            .map(effective_armor_defense_archetype)
    }

    /// Sets (`Some(arch)`) or resets (`None`) the active build's per-build
    /// Armor Defense Archetype override (`v0.5.6`).
    pub fn set_active_build_armor_defense_archetype(
        &mut self,
        archetype: Option<ArmorDefenseArchetype>,
    ) {
        let build_id = self.session.active_build_id.clone();
        self.dispatch_session_event(SessionEvent::SetBuildArmorDefenseArchetype {
            build_id,
            archetype,
        });
    }

    /// Duplicates the active build plan-only (`" (Copy)"`) with clean character state.
    pub fn duplicate_active_build(&mut self) {
        let src_id = self.session.active_build_id.clone();
        if let Some((copy_id, fx)) = self.session.duplicate_build_pack(&src_id) {
            self.apply_session_effects(fx);
            self.select_build_and_sync(copy_id);
            let disp = self
                .session
                .active_build()
                .map(|b| b.name.clone())
                .unwrap_or_else(|| "Build (Copy)".into());
            self.set_toast(format!("Duplicated build as '{disp}'."), false);
        }
    }

    /// Binds or unbinds a character name on `build_id`.
    pub fn bind_character_to_build(&mut self, build_id: String, character_name: Option<String>) {
        let label = character_name
            .as_deref()
            .and_then(|s| sanitize_display_name(s, 40));
        self.dispatch_session_event(SessionEvent::BindCharacter {
            build_id,
            character_name: label.clone(),
        });
        match label {
            Some(ch) => self.set_toast(format!("Bound character '{ch}'."), false),
            None => self.set_toast("Cleared character binding.", false),
        }
    }

    /// Exports the active build as a plan-only Build Loadout JSON envelope (`v0.5.0`),
    /// copying it to clipboard and optionally writing to a chosen `.json` file.
    pub fn export_active_build_loadout_json(&mut self, ctx: &egui::Context, save_to_disk: bool) {
        let Some(pack) = self.session.active_build().cloned() else {
            self.set_toast("No active build to export.", true);
            return;
        };
        match export_build_loadout_json(&pack, now_unix_ms()) {
            Ok(json_str) => {
                ctx.copy_text(json_str.clone());
                if save_to_disk
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title("Export Build Loadout JSON")
                        .set_file_name(format!("{}.json", pack.id))
                        .add_filter("Build Loadout JSON", &["json"])
                        .save_file()
                {
                    match fs::write(&path, json_str.as_bytes()) {
                        Ok(()) => {
                            self.set_toast(
                                format!(
                                    "Exported '{}' to {} (and copied to clipboard).",
                                    pack.name,
                                    path.display()
                                ),
                                false,
                            );
                            return;
                        }
                        Err(err) => {
                            self.set_toast(format!("Failed writing JSON file: {err}"), true);
                            return;
                        }
                    }
                }
                self.set_toast(
                    format!("Copied plan-only Build Loadout JSON for '{}'.", pack.name),
                    false,
                );
            }
            Err(err) => {
                self.set_toast(format!("Could not export Build Loadout JSON: {err}"), true);
            }
        }
    }

    /// Validates and imports a plan-only Build Loadout JSON payload (`<= 2 MiB`).
    pub fn import_build_loadout_json_bytes(&mut self, raw: &[u8]) -> Result<String, String> {
        let (new_id, fx) = self.session.import_build_loadout_json(raw)?;
        self.apply_session_effects(fx);
        self.select_build_and_sync(new_id.clone());
        let disp = self
            .session
            .active_build()
            .map(|b| b.name.clone())
            .unwrap_or_else(|| new_id.clone());
        self.set_toast(format!("Imported Build Loadout '{disp}'."), false);
        Ok(new_id)
    }

    /// Selects a passive tree step on Tab 2 and synchronizes Tab 1's level bracket.
    pub fn select_tree_step_and_sync_bracket(&mut self, step_idx: usize) {
        if let Some(build) = self.session.active_build() {
            let b_len = build.brackets.len();
            let s_len = if !build.tree_steps.is_empty() {
                build.tree_steps.len()
            } else {
                b_len
            };
            if s_len == 0 {
                self.selected_tree_step_idx = 0;
                self.selected_bracket_idx = 0;
                return;
            }
            let clamped_step = step_idx.min(s_len - 1);
            self.selected_tree_step_idx = clamped_step;

            if build.tree_steps.is_empty() || build.tree_steps.len() == b_len {
                self.selected_bracket_idx = clamped_step.min(b_len.saturating_sub(1));
            } else if let Some(step) = build.tree_steps.get(clamped_step)
                && let Some(lo) = step.min_level
                && let Some(b_idx) = build.bracket_index_for_level(lo)
            {
                self.selected_bracket_idx = b_idx;
            }
        }
        self.tree_needs_fit = true;
        self.sync_edit_buffers_from_selected_bracket();
        self.refresh_slot_regex_builder_for_current_bracket(false);
        self.persist_active_build_selection();
    }

    /// Opens the Build Import & Editor modal and scans `<poe2_user_dir>/BuildPlanner/*.build`.
    pub fn open_import_modal(&mut self, tab: ImportModalTab) {
        self.import_modal_tab = tab;
        self.import_modal_feedback = None;
        self.close_settings_popover();
        self.bonus_drawer_open = false;
        self.guide_drawer_open = false;
        if tab == ImportModalTab::EditBracket {
            self.sync_edit_buffers_from_selected_bracket();
        }
        self.rescan_build_planner_dir();
        self.import_modal_open = true;
    }

    /// Refreshes the discovered `BuildPlanner\*.build` list strictly read-only.
    pub fn rescan_build_planner_dir(&mut self) {
        self.discovered_build_files = scan_build_planner_dir(&self.paths.poe2_user_dir);
    }

    /// Imports an official `.build` JSON file chosen explicitly from the BuildPlanner picker.
    pub fn import_ggg_build_from_file(&mut self, path: &Path) {
        match fs::metadata(path) {
            Ok(meta) if meta.len() > MAX_GGG_BUILD_BYTES as u64 => {
                self.import_modal_feedback = Some((
                    format!(
                        "File '{}' exceeds the 2 MiB .build limit ({} bytes).",
                        path.display(),
                        meta.len()
                    ),
                    true,
                ));
                return;
            }
            Err(err) => {
                self.import_modal_feedback = Some((format!("Could not stat file: {err}"), true));
                return;
            }
            Ok(_) => {}
        }
        match fs::read_to_string(path) {
            Ok(raw) => {
                self.import_ggg_input = raw;
                self.import_ggg_build_from_text();
            }
            Err(err) => {
                self.import_modal_feedback = Some((format!("Could not read file: {err}"), true));
            }
        }
    }

    pub fn self_update_config(&self) -> SelfUpdateConfig {
        poe2_companion_self_update_config(self.paths.data_dir.clone(), self.cli_data_dir.as_deref())
    }

    pub fn set_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
            expires_at: self.current_ui_time + if is_error { 6.0 } else { 3.5 },
        });
    }

    /// Flushes `state.json` and `window_state.json` atomically into `data_dir`.
    pub fn flush_state_atomic(&mut self) -> Result<(), String> {
        if self.state_persist_blocked {
            return Err(
                "saving state.json is paused because an unreadable state.json could not be backed up"
                    .to_string(),
            );
        }
        let (_, bak_warning) =
            save_session_atomic_with_warning(&self.paths.data_dir, &self.session)
                .map_err(|err| format!("failed to persist state.json: {err}"))?;
        if let Some(warn) = bak_warning {
            self.set_toast(format!("Saved state.json, but {warn}."), true);
        }
        self.window_mode
            .save_atomic(&self.paths.data_dir)
            .map_err(|err| format!("failed to persist window_state.json: {err}"))?;
        Ok(())
    }

    /// Releases and joins ALL background workers (`LogTailer`, NeverSink deploy
    /// worker, PoB2 worker controller, and `Updater` check/download worker) strictly
    /// BEFORE binary swap, clearing any in-flight PoB2 `Computing` states so a rolled-back
    /// restart re-evaluates cleanly (`B1`).
    pub fn release_background_workers(&mut self) {
        self.workers.release_all();
        self.pob2_equipped_delta_state
            .retain(|_, state| !matches!(state.status, Pob2UiDeltaStatus::Computing));
        if self
            .pob2_candidate_delta_state
            .as_ref()
            .is_some_and(|s| matches!(s.status, Pob2UiDeltaStatus::Computing))
        {
            self.pob2_candidate_delta_state = None;
        }
        self.neversink_deploying = false;
        self.maxroll_importing = false;
        self.updater.shutdown_check_worker();
    }

    /// Restarts `LogTailer` and the `Updater` check worker cleanly after a
    /// rolled-back update swap/spawn failure.
    pub fn restart_background_workers(&mut self) {
        let saved_watermark = self
            .paths
            .client_log_path
            .as_deref()
            .and_then(|p| self.session.watermark_offset_for(p));
        let warnings = self
            .workers
            .restart_all_with_watermark(self.paths.client_log_path.clone(), saved_watermark);
        self.updater.restart_check_worker();
        if !warnings.is_empty() {
            self.set_toast(warnings.join(" | "), true);
        }
    }

    /// Triggers the 1-click stationary in-place update flow directly from the top bar
    /// or Settings popover (download -> verify -> 1-frame `Installing...` paint ->
    /// swap -> `SHChangeNotify` -> relaunch). On non-retryable errors, re-checks for
    /// updates so the user can recover without restarting the app.
    pub fn trigger_in_place_update(&mut self, ctx: &egui::Context) {
        match self.updater.status.clone() {
            crate::updater::UpdateStatus::Available(info) => {
                let cfg = self.self_update_config();
                self.updater.start_download(info, cfg);
            }
            crate::updater::UpdateStatus::ReadyToInstall { .. } => {
                let _ = self.request_deferred_install(ctx);
            }
            crate::updater::UpdateStatus::Error {
                retry_info,
                can_retry: true,
                ..
            } => {
                if let Some(info) = retry_info {
                    let cfg = self.self_update_config();
                    self.updater.start_download(info, cfg);
                } else {
                    self.updater.start_check(true);
                }
            }
            crate::updater::UpdateStatus::Error {
                can_retry: false, ..
            } => {
                self.updater.start_check(true);
            }
            _ => {}
        }
    }

    /// Arms a 1-frame deferred binary swap so `"Installing..."` visibly paints before
    /// the synchronous exe replacement and relaunch run.
    pub fn request_deferred_install(&mut self, ctx: &egui::Context) -> bool {
        if self.updater.arm_deferred_install() {
            ctx.request_repaint();
            true
        } else {
            false
        }
    }

    /// Executes an armed deferred install after its `"Installing..."` frame has painted.
    pub fn run_deferred_install_with<F>(&mut self, ctx: &egui::Context, apply_fn: F) -> bool
    where
        F: FnOnce(&Self, &StagedUpdate) -> Result<(), SelfUpdateError>,
    {
        let Some((info, staged)) = self.updater.take_ready_deferred_install() else {
            return false;
        };
        self.execute_staged_install(ctx, info, staged, apply_fn)
    }

    /// Production deferred-install step executed at the start of the frame after
    /// `"Installing..."` has been painted.
    pub fn run_deferred_install_now(&mut self, ctx: &egui::Context) -> bool {
        let Some((info, staged)) = self.updater.take_ready_deferred_install() else {
            return false;
        };
        let config = self.self_update_config();
        let platform = TargetPlatform::current();
        let pid = std::process::id();
        let cwd = std::env::current_dir().ok();
        self.execute_staged_install(ctx, info, staged, |_app, staged| {
            let files = RealFileOps;
            let extractor = RealExtractor;
            let launcher = DesktopLauncher;
            apply_staged_update_with(
                &config,
                platform,
                staged,
                pid,
                cwd.as_deref(),
                RetryPolicy::production_swap(),
                &files,
                &extractor,
                &launcher,
            )
        })
    }

    /// Production **Close & Install Now** handler executing the locked Option A1
    /// synchronous apply order.
    pub fn apply_update_now(&mut self, ctx: &egui::Context) -> bool {
        let config = self.self_update_config();
        let platform = TargetPlatform::current();
        let pid = std::process::id();
        let cwd = std::env::current_dir().ok();
        self.apply_update_with(ctx, |_app, staged| {
            let files = RealFileOps;
            let extractor = RealExtractor;
            let launcher = DesktopLauncher;
            apply_staged_update_with(
                &config,
                platform,
                staged,
                pid,
                cwd.as_deref(),
                RetryPolicy::production_swap(),
                &files,
                &extractor,
                &launcher,
            )
        })
    }

    /// Testable core of **Close & Install Now** enforcing the locked Option A1 order.
    pub fn apply_update_with<F>(&mut self, ctx: &egui::Context, apply_fn: F) -> bool
    where
        F: FnOnce(&Self, &StagedUpdate) -> Result<(), SelfUpdateError>,
    {
        if self.updater.install_in_progress() {
            return false;
        }
        let Some((info, staged)) = self.updater.begin_install() else {
            return false;
        };
        self.execute_staged_install(ctx, info, staged, apply_fn)
    }

    fn execute_staged_install<F>(
        &mut self,
        ctx: &egui::Context,
        info: crate::updater::ReleaseInfo,
        staged: StagedUpdate,
        apply_fn: F,
    ) -> bool
    where
        F: FnOnce(&Self, &StagedUpdate) -> Result<(), SelfUpdateError>,
    {
        if let Err(flush_err) = self.flush_state_atomic() {
            self.updater
                .finish_install_error(info, SelfUpdateError::SwapFailed(flush_err));
            return false;
        }

        self.release_background_workers();

        match apply_fn(self, &staged) {
            Ok(()) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                true
            }
            Err(err) => {
                self.restart_background_workers();
                self.updater.finish_install_error(info, err);
                false
            }
        }
    }

    /// Applies a `SessionEvent` through the pure `CompanionSession` reducer and
    /// executes the returned `Vec<SessionEffect>` on the main UI loop.
    pub fn dispatch_session_event(&mut self, event: SessionEvent) {
        let _ = self.dispatch_session_event_with_persist_status(event);
    }

    fn dispatch_session_event_with_persist_status(
        &mut self,
        event: SessionEvent,
    ) -> Option<String> {
        let effects = self.session.apply(event);
        self.apply_session_effects(effects)
    }

    fn apply_session_effects(&mut self, effects: Vec<SessionEffect>) -> Option<String> {
        let mut persist_needed = false;

        for effect in effects {
            match effect {
                SessionEffect::PromptPermanentBonus {
                    zone_label,
                    requires_right_click,
                    ..
                } => {
                    let note = if requires_right_click {
                        format!("Bonus zone entered: {zone_label} (Right-click in game!)")
                    } else {
                        format!("Bonus zone entered: {zone_label}")
                    };
                    self.set_toast(note, false);
                }
                SessionEffect::BracketAdvanced {
                    bracket_index,
                    min_level,
                    max_level,
                    ..
                } => {
                    self.select_bracket_and_sync_step(bracket_index);
                    self.set_toast(
                        format!("Auto-advanced to Level Bracket Lv {min_level}-{max_level}"),
                        false,
                    );
                }
                SessionEffect::SuggestBuildSwitch {
                    suggested_build_id,
                    suggested_build_name,
                    character_name,
                    class_name,
                    level,
                } => {
                    self.build_switch_suggestion = Some(BuildSwitchSuggestion {
                        suggested_build_id,
                        suggested_build_name,
                        character_name,
                        class_name,
                        level,
                    });
                }
                SessionEffect::EquippedGearReevaluated { .. } => {}
                SessionEffect::PersistSnapshot => {
                    persist_needed = true;
                }
            }
        }

        if persist_needed {
            if self.state_persist_blocked {
                let msg =
                    "Saving state.json is paused to protect an unbacked-up unreadable state.json."
                        .to_string();
                self.set_toast(msg.clone(), true);
                return Some(msg);
            }
            match save_session_atomic_with_warning(&self.paths.data_dir, &self.session) {
                Ok((_, Some(warn))) => {
                    let msg = format!("Saved state.json, but {warn}.");
                    self.set_toast(msg.clone(), true);
                    return Some(msg);
                }
                Ok((_, None)) => {}
                Err(err) => {
                    let msg = format!("Failed saving state.json: {err}");
                    self.set_toast(msg.clone(), true);
                    return Some(msg);
                }
            }
        }
        None
    }

    /// Updates official Trade2 settings via the session reducer and syncs Settings inputs.
    pub fn update_trade2_settings(&mut self, settings: Trade2Settings) {
        self.settings_trade_league_input = settings.league.clone();
        self.settings_trade_max_buyout_input = settings
            .max_buyout_amount
            .filter(|&v| v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.settings_trade_max_fee_input = settings
            .max_gold_fee
            .filter(|&v| v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.dispatch_session_event(SessionEvent::UpdateTradeSettings(settings));
    }

    /// 1-click toggle between Instant Buyout Only (`Trade2Status::Securable`)
    /// and Instant Buyout & In Person (`Trade2Status::Available`) (`R10`).
    pub fn toggle_trade2_instant_buyout_only(&mut self) {
        let mut settings = self.session.trade2_settings.clone();
        let now_instant = settings.status != Trade2Status::Securable;
        settings.status = if now_instant {
            Trade2Status::Securable
        } else {
            Trade2Status::Available
        };
        self.update_trade2_settings(settings);
        self.set_toast(
            if now_instant {
                "Trade2: Instant Buyout Only ON (securable)."
            } else {
                "Trade2: Instant Buyout & In Person (available)."
            },
            false,
        );
    }

    /// Computes live `req_filters.str/dex/int.max` caps from the active build's
    /// 6-source Character Stat Tally when `trade2_settings.cap_req_attributes` is ON (`R10`).
    pub fn active_trade2_attr_caps(&self) -> Option<Trade2AttrCaps> {
        if !self.session.trade2_settings.cap_req_attributes {
            return None;
        }
        let selected_bracket = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx));
        let tally = self
            .session
            .active_character_stat_tally(load_embedded_tree().ok(), selected_bracket)?;
        Some(Trade2AttrCaps {
            max_str: Some(tally.strength.max(0) as u32),
            max_dex: Some(tally.dexterity.max(0) as u32),
            max_int: Some(tally.intelligence.max(0) as u32),
        })
    }

    /// Returns the active PoE 2 [`WeaponSet`] (`Set1` or `Set2`) for the active build.
    pub fn active_weapon_set(&self) -> WeaponSet {
        self.session.active_weapon_set()
    }

    /// Ensures `selected_paper_doll_slot` never remains pinned to an inactive
    /// Weapon Set after switching, deleting, or restoring builds (`v0.3.2 F1`).
    pub fn sync_selected_paper_doll_slot_to_active_weapon_set(&mut self) {
        let ws = self.session.active_weapon_set();
        if self.selected_paper_doll_slot.is_main_hand() {
            self.selected_paper_doll_slot = ws.main_hand_slot();
        } else if self.selected_paper_doll_slot.is_off_hand() {
            self.selected_paper_doll_slot = ws.off_hand_slot();
        }
    }

    /// Atomically swaps the active Weapon Set (`[I]` <-> `[II]`) for both Main Hand
    /// and Off Hand.
    pub fn set_active_weapon_set(&mut self, weapon_set: WeaponSet) {
        self.dispatch_session_event(SessionEvent::SetActiveWeaponSet { weapon_set });
        self.sync_selected_paper_doll_slot_to_active_weapon_set();
    }

    /// Returns the active build's highest-priority uncapped resistance target
    /// for Trade2 Auto-Flex (`v0.5.0` Ticket 06), or `None` when all resistances
    /// are capped or no build is active.
    pub fn active_resistance_flex_target(&self) -> Option<ResistanceKind> {
        let selected_bracket = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx));
        let tally = self
            .session
            .active_character_stat_tally(load_embedded_tree().ok(), selected_bracket)?;
        tally.resistance_flex().primary_target
    }

    /// Returns the stable `bracket.id` of the currently selected stage (`F11`).
    pub fn active_bracket_id(&self) -> Option<String> {
        self.session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx))
            .map(|bk| bk.id.clone())
    }

    /// Resolves the character level (`1..=100`) used for Tab 3 affix roll ranges,
    /// `Requires Lv X` gating, recommended mins, and Good-to-Have sorting.
    pub fn active_affix_eval_level(&self) -> u8 {
        let bracket = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx));
        let resolved = self.session.active_effective_level_and_stage(bracket);
        resolve_affix_and_gear_level(resolved, bracket)
    }

    /// Reads persisted Trade2 inspector preferences for `(active_build, active_bracket.id, slot)`.
    pub fn trade2_slot_prefs_or_default(&self, slot: EquippedSlot) -> Trade2SlotUserPrefs {
        let Some(bracket_id) = self.active_bracket_id() else {
            return Trade2SlotUserPrefs::default();
        };
        self.session
            .trade2_slot_prefs(&self.session.active_build_id, &bracket_id, slot)
            .cloned()
            .unwrap_or_default()
    }

    /// Resolves the Trade2 category slug for `slot` in the active bracket.
    pub fn trade2_category_for_equipped_slot(&self, slot: EquippedSlot) -> Option<&'static str> {
        let bracket = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx));
        let priority = slot
            .to_gear_slot()
            .and_then(|gs| bracket.and_then(|b| b.gear_priorities.iter().find(|gp| gp.slot == gs)));
        let recommended_base = priority.and_then(|gp| gp.recommended_base.as_deref());
        let equipped_item = self
            .session
            .active_equipped_gear()
            .and_then(|map| map.get(&slot));
        resolve_trade2_category_for_equipped_slot(slot, recommended_base, equipped_item)
    }

    /// Resolves a single priority stat string to its verified Trade2 stat ID
    /// (applying active Resistance Auto-Flex when applicable).
    pub fn trade2_stat_id_for_priority_stat(&self, raw_stat: &str) -> Option<&'static str> {
        let flex_target = self.active_resistance_flex_target();
        if let Some(target) = flex_target
            && is_generic_elemental_resistance_priority(raw_stat)
        {
            Some(target.trade2_stat_id())
        } else {
            resolve_trade2_stat_id(raw_stat)
        }
    }

    fn is_stat_level_locked_for_slot(
        &self,
        slot: EquippedSlot,
        stat_id: &'static str,
        prefs: &Trade2SlotUserPrefs,
    ) -> bool {
        if prefs.level_gate_disabled {
            return false;
        }
        let Some(cat) = self.trade2_category_for_equipped_slot(slot) else {
            return false;
        };
        let clvl = self.active_affix_eval_level();
        evaluate_affix(stat_id, cat, clvl).is_locked()
    }

    /// Shared helper collecting up to `MAX_BUILD_PRIORITY_STATS` (6) distinct mappable
    /// priority stat indices for `(slot, gp)` (`NB-B`).
    fn default_trade2_priority_indices(
        &self,
        slot: EquippedSlot,
        gp: &GearSlotPriority,
        prefs: &Trade2SlotUserPrefs,
        skip_locked: bool,
    ) -> BTreeSet<usize> {
        let total = gp.ranked_stats.len().min(MAX_BUILD_PRIORITY_STATS);
        let mut seen_ids: HashSet<&'static str> = HashSet::new();
        let mut out = BTreeSet::new();
        for (idx, raw_stat) in gp.ranked_stats.iter().take(total).enumerate() {
            if out.len() >= MAX_BUILD_PRIORITY_STATS {
                break;
            }
            if let Some(id) = self.trade2_stat_id_for_priority_stat(raw_stat)
                && (!skip_locked || !self.is_stat_level_locked_for_slot(slot, id, prefs))
                && seen_ids.insert(id)
            {
                out.insert(idx);
            }
        }
        out
    }

    /// Computes the exact active Trade2 priority stat indices (`<= MAX_BUILD_PRIORITY_STATS = 6`)
    /// for `(active_build, active_bracket.id, slot)` so UI `USE` checkboxes, chips, and the
    /// generated Trade2 URL always agree 100%, honoring level gating and Weapon Set II checks.
    pub fn effective_trade2_stat_indices(
        &self,
        slot: EquippedSlot,
        gp: &GearSlotPriority,
    ) -> BTreeSet<usize> {
        let equipped_item = self
            .session
            .active_equipped_gear()
            .and_then(|map| map.get(&slot));
        if !trade2_slot_uses_priority_stats(slot, gp, equipped_item) {
            return BTreeSet::new();
        }
        let total = gp.ranked_stats.len().min(MAX_BUILD_PRIORITY_STATS);
        let prefs = self.trade2_slot_prefs_or_default(slot);
        let mut seen_ids: HashSet<&'static str> = HashSet::new();
        let mut out = BTreeSet::new();
        if let Some(custom) = &prefs.selected_priority_indices {
            for &idx in custom {
                if out.len() >= MAX_BUILD_PRIORITY_STATS {
                    break;
                }
                if let Some(raw_stat) = gp.ranked_stats.get(idx)
                    && idx < total
                    && let Some(id) = self.trade2_stat_id_for_priority_stat(raw_stat)
                    && !self.is_stat_level_locked_for_slot(slot, id, &prefs)
                    && seen_ids.insert(id)
                {
                    out.insert(idx);
                }
            }
            return out;
        }
        // Default selection mirrors trade_search.rs resolution: up to 6 distinct mappable non-locked stats.
        self.default_trade2_priority_indices(slot, gp, &prefs, true)
    }

    /// Returns whether priority stat `rank_idx` (`0..6`) for `slot` in the active
    /// build and stage is checked for inclusion in the dynamic Trade2 query.
    pub fn is_trade2_stat_included(&self, slot: EquippedSlot, rank_idx: usize) -> bool {
        if let Some(gs) = slot.to_gear_slot()
            && let Some(gp) = self
                .session
                .active_build()
                .and_then(|b| b.brackets.get(self.selected_bracket_idx))
                .and_then(|bk| bk.gear_priorities.iter().find(|g| g.slot == gs))
        {
            return self
                .effective_trade2_stat_indices(slot, gp)
                .contains(&rank_idx);
        }
        let prefs = self.trade2_slot_prefs_or_default(slot);
        if let Some(selected) = &prefs.selected_priority_indices {
            selected.contains(&rank_idx)
        } else {
            rank_idx < MAX_BUILD_PRIORITY_STATS
        }
    }

    /// Toggles the `USE` checkbox for priority stat `rank_idx` on `(active_build, bracket.id, slot)`,
    /// persisting to `session.trade2_slot_preferences` (`F11`) and enforcing `MAX_BUILD_PRIORITY_STATS` (6),
    /// category compatibility, level gating, and mappable stat IDs.
    pub fn toggle_trade2_stat_included(
        &mut self,
        slot: EquippedSlot,
        rank_idx: usize,
        total_stats: usize,
    ) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let gp_opt = slot.to_gear_slot().and_then(|gs| {
            self.session
                .active_build()
                .and_then(|b| b.brackets.get(self.selected_bracket_idx))
                .and_then(|bk| bk.gear_priorities.iter().find(|g| g.slot == gs))
                .cloned()
        });
        if let Some(gp) = gp_opt.as_ref() {
            let equipped_item = self
                .session
                .active_equipped_gear()
                .and_then(|map| map.get(&slot));
            if !trade2_slot_uses_priority_stats(slot, gp, equipped_item) {
                return;
            }
        }
        let prefs_snapshot = self.trade2_slot_prefs_or_default(slot);
        // NB1: Seed from stored selection (or all distinct mappable defaults including
        // currently level-locked rows) so toggling an unlocked stat while another priority
        // is level-locked never permanently unchecks the locked stat.
        let mut stored: BTreeSet<usize> =
            if let Some(custom) = &prefs_snapshot.selected_priority_indices {
                custom.iter().copied().collect()
            } else if let Some(gp) = gp_opt.as_ref() {
                self.default_trade2_priority_indices(slot, gp, &prefs_snapshot, false)
            } else {
                (0..total_stats.min(MAX_BUILD_PRIORITY_STATS)).collect()
            };

        let candidate_stat_id = gp_opt
            .as_ref()
            .and_then(|gp| gp.ranked_stats.get(rank_idx))
            .and_then(|raw| self.trade2_stat_id_for_priority_stat(raw));

        if let Some(stat_id) = candidate_stat_id
            && self.is_stat_level_locked_for_slot(slot, stat_id, &prefs_snapshot)
        {
            return;
        }

        let existing_ids: HashSet<&'static str> = gp_opt
            .as_ref()
            .map(|gp| {
                stored
                    .iter()
                    .filter_map(|&i| gp.ranked_stats.get(i))
                    .filter_map(|raw| self.trade2_stat_id_for_priority_stat(raw))
                    .collect()
            })
            .unwrap_or_default();

        if !stored.remove(&rank_idx) && stored.len() < MAX_BUILD_PRIORITY_STATS {
            if gp_opt.is_some() {
                if let Some(stat_id) = candidate_stat_id
                    && !existing_ids.contains(stat_id)
                {
                    stored.insert(rank_idx);
                }
            } else {
                stored.insert(rank_idx);
            }
        }

        let build_id = self.session.active_build_id.clone();
        self.session
            .trade2_slot_prefs_mut(&build_id, &bracket_id, slot)
            .selected_priority_indices = Some(stored.into_iter().collect());
        self.persist_session();
    }

    /// Returns deduplicated Good-to-Have fallback candidates for `slot` at the active level.
    pub fn effective_good_to_have_candidates(
        &self,
        slot: EquippedSlot,
        gp: Option<&GearSlotPriority>,
    ) -> Vec<GoodToHaveCandidate> {
        let Some(cat) = self.trade2_category_for_equipped_slot(slot) else {
            return Vec::new();
        };
        let mut exclude_ids: HashSet<&str> = HashSet::new();
        if let Some(gp) = gp {
            for raw in gp.ranked_stats.iter().take(MAX_BUILD_PRIORITY_STATS) {
                if let Some(id) = self.trade2_stat_id_for_priority_stat(raw) {
                    exclude_ids.insert(id);
                }
            }
        }
        let clvl = self.active_affix_eval_level();
        good_to_have_catalog_for_slot(
            cat,
            self.active_armor_defense_archetype(),
            &exclude_ids,
            clvl,
        )
    }

    /// Returns the active selected Good-to-Have raw phrases (`<= 6`), strictly filtered
    /// to the currently rendered candidate catalog for `(slot, armor_defense, clvl)` so
    /// no ghost unrendered stat can ever bleed into Tab 1 or Tab 3 Trade2 queries (`B2`).
    pub fn effective_selected_good_to_haves(
        &self,
        slot: EquippedSlot,
        gp: Option<&GearSlotPriority>,
    ) -> Vec<String> {
        let prefs = self.trade2_slot_prefs_or_default(slot);
        if prefs.selected_good_to_haves.is_empty() {
            return Vec::new();
        }
        let rendered_ids: HashSet<&'static str> = self
            .effective_good_to_have_candidates(slot, gp)
            .into_iter()
            .map(|c| c.stat_id)
            .collect();
        if rendered_ids.is_empty() {
            return Vec::new();
        }
        let mut seen_ids: HashSet<&'static str> = HashSet::new();
        if let Some(gp) = gp {
            for idx in self.effective_trade2_stat_indices(slot, gp) {
                if let Some(raw) = gp.ranked_stats.get(idx)
                    && let Some(id) = self.trade2_stat_id_for_priority_stat(raw)
                {
                    seen_ids.insert(id);
                }
            }
        }
        let mut out = Vec::new();
        for raw in &prefs.selected_good_to_haves {
            if out.len() >= MAX_GOOD_TO_HAVE_STATS {
                break;
            }
            // NB-A: Resolve Good-to-Have stats directly (without Resistance Auto-Flex
            // rewriting "#% to all Elemental Resistances" into Fire/Cold/Lightning).
            if let Some(id) = resolve_trade2_stat_id(raw)
                && rendered_ids.contains(id)
                && !self.is_stat_level_locked_for_slot(slot, id, &prefs)
                && seen_ids.insert(id)
            {
                out.push(raw.clone());
            }
        }
        out
    }

    /// Toggles one Good-to-Have fallback stat phrase for `(active_build, bracket.id, slot)` (`<= 6`).
    pub fn toggle_trade2_good_to_have(&mut self, slot: EquippedSlot, raw_phrase: &str) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let prefs_snapshot = self.trade2_slot_prefs_or_default(slot);
        // NB-A: Resolve Good-to-Have phrases strictly without Resistance Auto-Flex rewriting.
        let Some(stat_id) = resolve_trade2_stat_id(raw_phrase) else {
            return;
        };
        let gp = slot.to_gear_slot().and_then(|gs| {
            self.session
                .active_build()
                .and_then(|b| b.brackets.get(self.selected_bracket_idx))
                .and_then(|bk| bk.gear_priorities.iter().find(|g| g.slot == gs))
                .cloned()
        });
        let rendered_ids: HashSet<&'static str> = self
            .effective_good_to_have_candidates(slot, gp.as_ref())
            .into_iter()
            .map(|c| c.stat_id)
            .collect();
        let active_selected_count = self
            .effective_selected_good_to_haves(slot, gp.as_ref())
            .len();

        let build_id = self.session.active_build_id.clone();
        let mut list = prefs_snapshot.selected_good_to_haves.clone();
        if let Some(pos) = list
            .iter()
            .position(|s| resolve_trade2_stat_id(s) == Some(stat_id))
        {
            list.remove(pos);
        } else if rendered_ids.contains(stat_id)
            && active_selected_count < MAX_GOOD_TO_HAVE_STATS
            && !self.is_stat_level_locked_for_slot(slot, stat_id, &prefs_snapshot)
        {
            list.push(raw_phrase.to_string());
        } else {
            return;
        }
        self.session
            .trade2_slot_prefs_mut(&build_id, &bracket_id, slot)
            .selected_good_to_haves = list;
        self.persist_session();
    }

    /// Expands `GOOD TO HAVES` for `slot` and checks the first unlocked fallback candidate.
    pub fn swap_locked_priority_for_good_to_have(&mut self, slot: EquippedSlot) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let build_id = self.session.active_build_id.clone();
        self.trade2_gth_expanded_slots
            .insert((build_id.clone(), bracket_id.clone(), slot), true);

        let gp = slot.to_gear_slot().and_then(|gs| {
            self.session
                .active_build()
                .and_then(|b| b.brackets.get(self.selected_bracket_idx))
                .and_then(|bk| bk.gear_priorities.iter().find(|g| g.slot == gs))
                .cloned()
        });
        let cands = self.effective_good_to_have_candidates(slot, gp.as_ref());
        let prefs = self.trade2_slot_prefs_or_default(slot);
        let selected_ids: HashSet<&'static str> = prefs
            .selected_good_to_haves
            .iter()
            .filter_map(|s| resolve_trade2_stat_id(s))
            .collect();
        if let Some(first_unlocked) = cands
            .into_iter()
            .find(|c| !c.availability.is_locked() && !selected_ids.contains(c.stat_id))
        {
            self.toggle_trade2_good_to_have(slot, first_unlocked.raw_phrase);
        }
    }

    /// Replaces the background PoB2 adapter factory (used by tests to inject
    /// `InMemoryFakePob2Adapter` and clear stale UI delta caches).
    pub fn set_pob2_adapter_factory(&mut self, factory: Pob2AdapterFactory) {
        self.workers.set_pob2_factory(factory);
        self.pob2_equipped_delta_state.clear();
        self.pob2_candidate_delta_state = None;
    }

    fn effective_allocated_nodes_for_pob2(&self, bracket: &LevelBracket) -> Vec<u32> {
        let allocated = self
            .session
            .effective_allocated_passives(&self.session.active_build_id);
        if !allocated.is_empty() {
            return allocated.into_iter().collect();
        }
        bracket.passive_node_ids.clone()
    }

    /// Computes a lightweight deterministic cache key BEFORE building or decompressing
    /// PoB2 XML so idle UI frames perform zero XML synthesis/serialization (`NB3`).
    pub fn compute_pob2_cache_key(
        target: Pob2EvalTarget,
        build: &nem_poe2_core::BuildPack,
        bracket: &LevelBracket,
        effective_level: u8,
        allocated_nodes: &[u32],
        equipped_gear: &BTreeMap<EquippedSlot, EquippedItem>,
        candidate_raw: &str,
    ) -> String {
        let mut h = Sha256::new();
        match target {
            Pob2EvalTarget::Equipped(s) => {
                h.update(b"eq:");
                h.update(s.display_name().as_bytes());
            }
            Pob2EvalTarget::Candidate(s) => {
                h.update(b"cand:");
                h.update(s.display_name().as_bytes());
            }
        }
        h.update(b"|b:");
        h.update(build.id.as_bytes());
        h.update([u8::from(build.user_modified)]);
        if let Some(raw_xml) = build.raw_pob2_xml_b64_gz.as_deref() {
            h.update((raw_xml.len() as u64).to_le_bytes());
            let head = &raw_xml.as_bytes()[..raw_xml.len().min(64)];
            let tail = &raw_xml.as_bytes()[raw_xml.len().saturating_sub(64)..];
            h.update(head);
            h.update(tail);
        }
        h.update(b"|bk:");
        h.update(bracket.id.as_bytes());
        h.update([effective_level]);
        if let Some(ord) = bracket.pob2_spec_ordinal {
            h.update(ord.to_le_bytes());
        }
        if let Some(ss) = bracket.pob2_skill_set_id {
            h.update(ss.to_le_bytes());
        }
        for link in &bracket.skill_links {
            h.update(link.primary_gem.as_bytes());
            h.update(b";");
            for sup in &link.support_gems {
                h.update(sup.as_bytes());
                h.update(b",");
            }
        }
        h.update(b"|sp:");
        for sp in &bracket.spirit_gem_entries {
            h.update(sp.name.as_bytes());
            h.update(b";");
            for sup in &sp.support_gems {
                h.update(sup.as_bytes());
                h.update(b",");
            }
        }
        h.update(b"|wb:");
        for wb in &bracket.weapon_bases {
            h.update(wb.as_bytes());
            h.update(b",");
        }
        h.update(b"|ref:");
        for (slot, item) in &bracket.pob2_reference_gear {
            h.update(slot.display_name().as_bytes());
            h.update(b"=");
            h.update(pob2_item_fingerprint(item));
        }
        for &node in allocated_nodes {
            h.update(node.to_le_bytes());
        }
        h.update(b"|eq:");
        for (slot, item) in equipped_gear {
            h.update(slot.display_name().as_bytes());
            h.update(b"=");
            h.update(pob2_item_fingerprint(item));
        }
        h.update(b"|cand:");
        h.update(candidate_raw.as_bytes());
        let digest = h.finalize();
        let mut hex = String::with_capacity(32);
        for b in digest.iter().take(16) {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    /// Unified lazy PoB2 evaluation dispatcher shared by Equipped Item Card and Paste Box
    /// candidate comparison (`B1`, `NB3`, `NB4`). Checks lightweight cache key BEFORE XML build.
    fn ensure_pob2_delta_requested(
        &mut self,
        target: Pob2EvalTarget,
        candidate_raw: String,
        use_reference_baseline: bool,
        ctx: &egui::Context,
    ) {
        let Some(build) = self.session.active_build().cloned() else {
            return;
        };
        let Some(bracket) = build.brackets.get(self.selected_bracket_idx).cloned() else {
            return;
        };
        let equipped_gear = self
            .session
            .active_equipped_gear()
            .cloned()
            .unwrap_or_default();
        let effective_level = self.active_affix_eval_level();
        let allocated_nodes = self.effective_allocated_nodes_for_pob2(&bracket);
        let slot = target.slot();

        // NB3: Fast cache-key check strictly BEFORE build_pob2_eval_xml so idle UI frames
        // never decompress or synthesize XML.
        let request_key = Self::compute_pob2_cache_key(
            target,
            &build,
            &bracket,
            effective_level,
            &allocated_nodes,
            &equipped_gear,
            &candidate_raw,
        );
        let already_cached = match target {
            Pob2EvalTarget::Equipped(s) => self
                .pob2_equipped_delta_state
                .get(&s)
                .is_some_and(|st| st.request_key == request_key),
            Pob2EvalTarget::Candidate(_) => self
                .pob2_candidate_delta_state
                .as_ref()
                .is_some_and(|st| st.request_key == request_key),
        };
        if already_cached {
            return;
        }

        let baseline_slot_override =
            use_reference_baseline.then(|| (slot, bracket.pob2_reference_gear.get(&slot)));
        let built = match build_pob2_eval_xml(&Pob2XmlInput {
            build: &build,
            bracket: &bracket,
            effective_level,
            effective_allocated_nodes: &allocated_nodes,
            equipped_gear: &equipped_gear,
            baseline_slot_override,
        }) {
            Ok(b) => b,
            Err(err) => {
                let st = Pob2UiDeltaState {
                    request_key,
                    status: Pob2UiDeltaStatus::Unavailable(err.to_string()),
                };
                match target {
                    Pob2EvalTarget::Equipped(s) => {
                        self.pob2_equipped_delta_state.insert(s, st);
                    }
                    Pob2EvalTarget::Candidate(_) => {
                        self.pob2_candidate_delta_state = Some(st);
                    }
                }
                return;
            }
        };

        let computing_state = Pob2UiDeltaState {
            request_key: request_key.clone(),
            status: Pob2UiDeltaStatus::Computing,
        };
        match target {
            Pob2EvalTarget::Equipped(s) => {
                self.pob2_equipped_delta_state.insert(s, computing_state);
            }
            Pob2EvalTarget::Candidate(_) => {
                self.pob2_candidate_delta_state = Some(computing_state);
            }
        }

        let req = SwapEvalRequest {
            request_key,
            target,
            worker_req: WorkerSwapRequest {
                build_hash: built.build_hash,
                build_xml: built.xml,
                slot,
                slot_name: equipped_slot_to_pob2_slot_name(slot),
                candidate_item_raw: candidate_raw,
                include_ehp: true,
                fidelity: built.fidelity,
            },
        };
        if self.workers.request_pob2_eval(req, ctx.clone()).is_none() {
            let unavail = Pob2UiDeltaState {
                request_key: String::new(),
                status: Pob2UiDeltaStatus::Unavailable("PoB2 worker unavailable".to_string()),
            };
            match target {
                Pob2EvalTarget::Equipped(s) => {
                    self.pob2_equipped_delta_state.insert(s, unavail);
                }
                Pob2EvalTarget::Candidate(_) => {
                    self.pob2_candidate_delta_state = Some(unavail);
                }
            }
        }
    }

    /// Lazily triggers a PoB2 evaluation for an already-equipped item in `slot`
    /// (comparing against the active stage's PoB2 reference item or empty slot).
    /// Zero XML work is performed when the lightweight cache key matches (`NB3`).
    pub fn ensure_pob2_equipped_delta_requested(
        &mut self,
        slot: EquippedSlot,
        ctx: &egui::Context,
    ) {
        let Some(item) = self
            .session
            .active_equipped_gear()
            .and_then(|map| map.get(&slot))
            .cloned()
        else {
            return;
        };
        let candidate_raw = item
            .raw_clipboard_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| reconstruct_pob2_item_text(&item));
        self.ensure_pob2_delta_requested(Pob2EvalTarget::Equipped(slot), candidate_raw, true, ctx);
    }

    /// Lazily triggers a PoB2 evaluation comparing a pasted candidate item in the
    /// Tab 3 Paste Box drawer against the currently equipped gear in `slot`.
    pub fn ensure_pob2_candidate_delta_requested(
        &mut self,
        slot: EquippedSlot,
        candidate_raw: &str,
        ctx: &egui::Context,
    ) {
        if candidate_raw.trim().is_empty() {
            self.pob2_candidate_delta_state = None;
            return;
        }
        self.ensure_pob2_delta_requested(
            Pob2EvalTarget::Candidate(slot),
            candidate_raw.to_string(),
            false,
            ctx,
        );
    }

    /// Drains ALL completed and superseded PoB2 worker outcomes into the equipped/candidate
    /// UI state maps (`B1`, `NB4`). Superseded/cancelled outcomes clear `Computing` entries
    /// so any still-visible slot immediately re-requests on the next frame.
    pub fn poll_pob2_outcomes(&mut self) {
        for outcome in self.workers.poll_pob2_outcomes() {
            let is_transient_abort = matches!(
                outcome.result,
                Err(Pob2Error::Superseded | Pob2Error::Cancelled)
            );
            match outcome.target {
                Pob2EvalTarget::Candidate(_) => {
                    if let Some(cur) = self.pob2_candidate_delta_state.as_mut()
                        && cur.request_key == outcome.request_key
                    {
                        if is_transient_abort {
                            self.pob2_candidate_delta_state = None;
                        } else {
                            cur.status = match outcome.result {
                                Ok(report) => Pob2UiDeltaStatus::Ready(report),
                                Err(err) => Pob2UiDeltaStatus::Unavailable(err.to_string()),
                            };
                        }
                    }
                }
                Pob2EvalTarget::Equipped(slot) => {
                    if let Some(cur) = self.pob2_equipped_delta_state.get_mut(&slot)
                        && cur.request_key == outcome.request_key
                    {
                        if is_transient_abort {
                            self.pob2_equipped_delta_state.remove(&slot);
                        } else {
                            cur.status = match outcome.result {
                                Ok(report) => Pob2UiDeltaStatus::Ready(report),
                                Err(err) => Pob2UiDeltaStatus::Unavailable(err.to_string()),
                            };
                        }
                    }
                }
            }
        }
    }

    /// Returns whether the `GOOD TO HAVES` collapsible card is expanded for `slot`,
    /// auto-expanding whenever any `#1-#6` priority is level-locked or any currently
    /// rendered Good-to-Have candidate is selected (`V060`, `B2`).
    pub fn is_trade2_gth_expanded(
        &self,
        slot: EquippedSlot,
        any_priority_locked: bool,
        has_active_rendered_gth: bool,
    ) -> bool {
        let Some(bracket_id) = self.active_bracket_id() else {
            return any_priority_locked;
        };
        let key = (self.session.active_build_id.clone(), bracket_id, slot);
        if let Some(&explicit) = self.trade2_gth_expanded_slots.get(&key) {
            return explicit;
        }
        any_priority_locked || has_active_rendered_gth
    }

    /// Toggles manual expand/collapse of the `GOOD TO HAVES` card for `slot`.
    pub fn toggle_trade2_gth_expanded(&mut self, slot: EquippedSlot, currently_expanded: bool) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let key = (self.session.active_build_id.clone(), bracket_id, slot);
        self.trade2_gth_expanded_slots
            .insert(key, !currently_expanded);
    }

    /// Updates persisted `Level Gate: Auto | Show All` (`level_gate_disabled`) for `slot`.
    pub fn set_trade2_level_gate_disabled(&mut self, slot: EquippedSlot, disabled: bool) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let build_id = self.session.active_build_id.clone();
        let entry = self
            .session
            .trade2_slot_prefs_mut(&build_id, &bracket_id, slot);
        if entry.level_gate_disabled != disabled {
            entry.level_gate_disabled = disabled;
            self.persist_session();
        }
    }

    /// Updates persisted `Match rule` (`Auto`, `AtLeast(k)`, `StrictAnd`) for `slot`.
    pub fn set_trade2_count_match_rule(&mut self, slot: EquippedSlot, rule: Trade2CountMatchRule) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let build_id = self.session.active_build_id.clone();
        let entry = self
            .session
            .trade2_slot_prefs_mut(&build_id, &bracket_id, slot);
        if entry.count_match_rule != rule {
            entry.count_match_rule = rule;
            self.persist_session();
        }
    }

    /// Updates persisted per-stat minimum override (`Some(x100)` or `None` for explicit `Any`).
    pub fn set_trade2_stat_min_override(
        &mut self,
        slot: EquippedSlot,
        stat_id: &str,
        override_x100: Option<i32>,
    ) {
        let Some(bracket_id) = self.active_bracket_id() else {
            return;
        };
        let build_id = self.session.active_build_id.clone();
        let entry = self
            .session
            .trade2_slot_prefs_mut(&build_id, &bracket_id, slot);
        if entry.min_overrides_x100.get(stat_id).copied() != Some(override_x100) {
            entry
                .min_overrides_x100
                .insert(stat_id.to_string(), override_x100);
            self.persist_session();
        }
    }

    /// Maps a 9-slot [`GearSlot`] to its canonical [`EquippedSlot`] for the active Weapon Set.
    pub fn canonical_equipped_slot_for_gear_slot(&self, slot: GearSlot) -> EquippedSlot {
        let ws = self.active_weapon_set();
        match slot {
            GearSlot::Weapon => ws.main_hand_slot(),
            GearSlot::Offhand => ws.off_hand_slot(),
            GearSlot::Helmet => EquippedSlot::Helmet,
            GearSlot::BodyArmour => EquippedSlot::BodyArmour,
            GearSlot::Gloves => EquippedSlot::Gloves,
            GearSlot::Boots => EquippedSlot::Boots,
            GearSlot::Amulet => EquippedSlot::Amulet,
            GearSlot::Rings => EquippedSlot::Ring1,
            GearSlot::Belt => EquippedSlot::Belt,
        }
    }

    /// Unified Tab 1 / Tab 3 Trade2 plan builder (`V060`): guarantees byte-for-byte
    /// identical URLs across both tabs for every slot, checkbox, Good-to-Have, min override,
    /// `Level Gate`, and `Match rule`.
    pub fn effective_trade2_plan_for_gear_slot(&self, slot: GearSlot) -> Trade2SearchPlan {
        let equipped_slot = self.canonical_equipped_slot_for_gear_slot(slot);
        self.build_trade2_plan_for_equipped_slot(equipped_slot)
    }

    /// Builds a deterministic official Trade2 search plan for ANY of the 17 logical
    /// [`EquippedSlot`]s with persisted Top-6 checkboxes, Good-to-Haves, min overrides,
    /// `Level Gate`, `Match rule`, Resistance Auto-Flex, and Armor Defense Archetype.
    pub fn build_trade2_plan_for_equipped_slot(&self, slot: EquippedSlot) -> Trade2SearchPlan {
        let bracket = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx));
        let gp_orig = slot
            .to_gear_slot()
            .and_then(|gs| bracket.and_then(|bk| bk.gear_priorities.iter().find(|g| g.slot == gs)));
        let filtered_bracket: Option<LevelBracket> =
            if let (Some(bk), Some(gs)) = (bracket, slot.to_gear_slot()) {
                let mut cloned = bk.clone();
                if let Some(gp) = cloned.gear_priorities.iter_mut().find(|g| g.slot == gs) {
                    let included = self.effective_trade2_stat_indices(slot, gp);
                    gp.ranked_stats = gp
                        .ranked_stats
                        .iter()
                        .enumerate()
                        .filter(|(idx, _)| included.contains(idx))
                        .map(|(_, s)| s.clone())
                        .collect();
                }
                Some(cloned)
            } else {
                None
            };
        let effective_bracket = filtered_bracket.as_ref().or(bracket);
        let equipped_item = self
            .session
            .active_equipped_gear()
            .and_then(|map| map.get(&slot));
        let prefs = self.trade2_slot_prefs_or_default(slot);
        let extra_gth = self.effective_selected_good_to_haves(slot, gp_orig);

        build_trade2_equipped_slot_search_with_query_options(
            slot,
            effective_bracket,
            equipped_item,
            &self.session.local_status,
            &self.session.trade2_settings,
            Trade2QueryOptions {
                flex_target: self.active_resistance_flex_target(),
                attr_caps: self.active_trade2_attr_caps(),
                armor_defense: self.active_armor_defense_archetype(),
                resolved_level: Some(
                    self.session
                        .active_effective_level_and_stage(effective_bracket),
                ),
                level_gate_disabled: prefs.level_gate_disabled,
                count_match_rule: prefs.count_match_rule,
                stat_min_overrides: prefs.min_overrides_x100,
                extra_good_to_have_stats: extra_gth,
            },
        )
    }

    /// Launches a 1-click official Trade2 search URL for ANY [`EquippedSlot`].
    pub fn launch_trade2_equipped_slot_search(&mut self, slot: EquippedSlot) {
        let plan = self.build_trade2_plan_for_equipped_slot(slot);
        match (self.trade_url_launcher)(&plan.url) {
            Ok(()) => {
                let detail = if !plan.mapped_stats.is_empty() {
                    format!("{} priority stats", plan.mapped_stats.len())
                } else if let Some(cat) = plan.category_option {
                    format!("{cat} + level filter")
                } else {
                    "level filter".to_string()
                };
                self.set_toast(
                    format!(
                        "Opened Trade2 search for {} ({detail}).",
                        slot.display_name()
                    ),
                    false,
                );
            }
            Err(err) => {
                self.set_toast(format!("Trade2 search blocked: {err}"), true);
            }
        }
    }

    /// Copies the verified official Trade2 URL for `slot` to the system clipboard.
    pub fn copy_trade2_url_for_equipped_slot(
        &mut self,
        ctx: &egui::Context,
        slot: EquippedSlot,
    ) -> Option<String> {
        let plan = self.build_trade2_plan_for_equipped_slot(slot);
        match crate::updater::validate_trade2_url(&plan.url) {
            Ok(valid) => {
                ctx.copy_text(valid.clone());
                self.trade2_url_copied_until = Some(self.current_ui_time + 2.0);
                self.set_toast(
                    format!("Copied Trade2 URL for {}!", slot.display_name()),
                    false,
                );
                Some(valid)
            }
            Err(err) => {
                self.set_toast(format!("Trade2 URL rejected: {err}"), true);
                None
            }
        }
    }

    /// Launches a 1-click official Trade2 search URL for `slot` in the active bracket
    /// using the exact same unified plan builder as Tab 3 (`V060` Tab 1/3 parity).
    pub fn launch_trade2_slot_search(&mut self, slot: GearSlot) {
        if self.session.active_build().is_none() {
            self.set_toast("No active build selected.", true);
            return;
        }
        let plan = self.effective_trade2_plan_for_gear_slot(slot);
        match (self.trade_url_launcher)(&plan.url) {
            Ok(()) => {
                let stat_note = if plan.mapped_stats.is_empty() {
                    "category + level filter".to_string()
                } else {
                    format!("{} stats", plan.mapped_stats.len())
                };
                self.set_toast(
                    format!(
                        "Opened Trade2 search for {} ({stat_note}).",
                        slot.display_name()
                    ),
                    false,
                );
            }
            Err(err) => {
                self.set_toast(format!("Trade2 search blocked: {err}"), true);
            }
        }
    }

    /// Launches a 1-click official Trade2 search URL for a recommended leveling unique.
    pub fn launch_trade2_unique_search(&mut self, unique_name: &str) {
        let trimmed = unique_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let plan = build_trade2_unique_search(trimmed, &self.session.trade2_settings);
        match (self.trade_url_launcher)(&plan.url) {
            Ok(()) => {
                self.set_toast(format!("Opened Trade2 unique search for {trimmed}."), false);
            }
            Err(err) => {
                self.set_toast(format!("Trade2 unique search blocked: {err}"), true);
            }
        }
    }

    /// Parses and equips single-item or batch PoE 2 tooltip text into the active build.
    pub fn paste_equipped_gear_from_text_with_selected(
        &mut self,
        raw_text: String,
        target_slot: Option<EquippedSlot>,
        selected_slot: Option<EquippedSlot>,
    ) -> GearPasteOutcome {
        let (outcome, effects) = self.session.apply_paste_equipped_gear_with_context(
            &raw_text,
            target_slot,
            selected_slot,
            now_unix_ms(),
        );
        if !outcome.equipped_slots.is_empty() {
            let written_slots: Vec<EquippedSlot> =
                outcome.equipped_slots.iter().map(|(s, _)| *s).collect();
            self.prune_gear_undo_on_manual_write(&written_slots);
        }
        let persist_issue = self.apply_session_effects(effects);

        let (msg, is_error) = if !outcome.equipped_slots.is_empty() {
            let mut summary = if outcome.equipped_slots.len() == 1 {
                let (slot, name) = &outcome.equipped_slots[0];
                format!("Equipped '{name}' into {}.", slot.display_name())
            } else {
                let slots: Vec<&str> = outcome
                    .equipped_slots
                    .iter()
                    .map(|(s, _)| s.display_name())
                    .collect();
                format!(
                    "Equipped {} items ({}).",
                    outcome.equipped_slots.len(),
                    slots.join(", ")
                )
            };
            if !outcome.skipped_non_equipment.is_empty() {
                summary.push_str(&format!(
                    " Skipped {} non-equipment item(s).",
                    outcome.skipped_non_equipment.len()
                ));
            }
            if !outcome.errors.is_empty() {
                summary.push_str(&format!(" ({})", outcome.errors[0]));
            }
            (summary, false)
        } else if !outcome.errors.is_empty() {
            (outcome.errors[0].clone(), true)
        } else if !outcome.skipped_non_equipment.is_empty() {
            (
                format!(
                    "Skipped non-equipment item(s): {}.",
                    outcome.skipped_non_equipment.join(", ")
                ),
                false,
            )
        } else {
            (
                "No equipment items parsed from clipboard.".to_string(),
                true,
            )
        };

        if let Some(err_msg) = persist_issue {
            let combined = format!("{msg} ({err_msg})");
            self.last_gear_paste_feedback = Some((combined.clone(), true));
            self.set_toast(combined, true);
        } else {
            self.last_gear_paste_feedback = Some((msg.clone(), is_error));
            self.set_toast(msg, is_error);
        }
        outcome
    }

    pub fn paste_equipped_gear_from_text(
        &mut self,
        raw_text: String,
        target_slot: Option<EquippedSlot>,
    ) -> GearPasteOutcome {
        self.paste_equipped_gear_from_text_with_selected(raw_text, target_slot, None)
    }

    pub fn paste_equipped_gear_from_clipboard(&mut self, target_slot: Option<EquippedSlot>) {
        match (self.clipboard_reader)() {
            Ok(text) => {
                let _ = self.paste_equipped_gear_from_text(text, target_slot);
            }
            Err(err) => {
                self.last_gear_paste_feedback = Some((err.clone(), true));
                self.set_toast(err, true);
            }
        }
    }

    /// Smart slot-direct `egui::Event::Paste` handler active on Tab 1 and Tab 3.
    pub fn handle_gear_paste_event(&mut self, ctx: &egui::Context) -> bool {
        if !matches!(
            self.active_tab,
            AppTab::LevelingGuide | AppTab::GearAndTrade
        ) || ctx.text_edit_focused()
            || self.import_modal_open
            || self.bonus_drawer_open
            || self.guide_drawer_open
            || self.settings_popover_open
            || self.window_mode.is_minibar()
        {
            return false;
        }
        let pasted: Option<String> = ctx.input(|i| {
            i.events.iter().find_map(|ev| match ev {
                egui::Event::Paste(text) if text.contains("Item Class:") => Some(text.clone()),
                _ => None,
            })
        });
        let Some(text) = pasted else {
            return false;
        };

        if self.active_tab == AppTab::GearAndTrade {
            self.paste_equipped_gear_smart_on_paper_doll(text);
        } else {
            let _ = self.paste_equipped_gear_from_text(text, None);
        }
        true
    }

    pub fn paste_equipped_gear_smart_on_paper_doll(&mut self, text: String) -> GearPasteOutcome {
        let active_ws = self.active_weapon_set();
        self.sync_selected_paper_doll_slot_to_active_weapon_set();
        let selected = self.selected_paper_doll_slot;

        let parsed = parse_poe2_clipboard_items(&text);
        if parsed.items.len() == 1 {
            let item = &parsed.items[0];
            let explicit = if item.is_compatible_with_slot(selected)
                && selected.weapon_set().is_none_or(|ws| ws == active_ws)
            {
                Some(selected)
            } else {
                None
            };
            let outcome =
                self.paste_equipped_gear_from_text_with_selected(text, explicit, Some(selected));
            if explicit.is_none()
                && let Some(&(routed_slot, _)) = outcome.equipped_slots.first()
            {
                self.selected_paper_doll_slot = routed_slot;
            }
            outcome
        } else {
            let outcome = self.paste_equipped_gear_from_text_with_selected(text, None, None);
            if outcome.equipped_slots.len() == 1 {
                self.selected_paper_doll_slot = outcome.equipped_slots[0].0;
            }
            outcome
        }
    }

    /// Backward-compatible alias for [`Self::handle_gear_paste_event`].
    pub fn handle_tab1_gear_paste_event(&mut self, ctx: &egui::Context) -> bool {
        self.handle_gear_paste_event(ctx)
    }

    /// Toggles Batch Paste Mode ON/OFF on Tab 3, capturing the current clipboard
    /// hash as baseline upon enable so pre-existing clipboard text is ignored.
    pub fn toggle_batch_paste(&mut self, now_ms: u64) {
        if self.batch_paste.is_enabled() {
            self.batch_paste.disable();
            self.set_toast("Batch Paste paused.", false);
        } else {
            let baseline = (self.clipboard_reader)().ok();
            self.batch_paste.enable(baseline.as_deref(), now_ms);
            self.set_toast(
                "Batch Paste ON — press Ctrl+C on items in PoE 2 to equip automatically.",
                false,
            );
        }
    }

    /// Polls `BatchPasteController` at `now_ms`. Strictly never touches the
    /// clipboard while Batch Paste is OFF, and auto-pauses when leaving Tab 3
    /// or after `120,000 ms` idle.
    pub fn poll_batch_paste_at(&mut self, now_ms: u64) -> BatchPastePollResult {
        if !self.batch_paste.is_enabled() {
            return BatchPastePollResult::Inactive;
        }
        if self.active_tab != AppTab::GearAndTrade {
            let res = self.batch_paste.poll(None, self.active_tab, now_ms);
            self.set_toast("Batch Paste auto-paused (left Gear & Trade).", false);
            return res;
        }
        let clip = (self.clipboard_reader)().ok();
        let res = self
            .batch_paste
            .poll(clip.as_deref(), self.active_tab, now_ms);
        match &res {
            BatchPastePollResult::AutoPausedIdle => {
                self.set_toast("Batch Paste auto-paused after 2 min idle.", false);
            }
            BatchPastePollResult::AutoPausedTabLeave => {
                self.set_toast("Batch Paste auto-paused (left Gear & Trade).", false);
            }
            BatchPastePollResult::RejectedOversized => {
                self.set_toast("Batch Paste skipped clipboard payload over 64 KiB.", true);
            }
            BatchPastePollResult::ReadyPayload(raw) => {
                self.sync_selected_paper_doll_slot_to_active_weapon_set();
                let parsed = parse_poe2_clipboard_items(raw);
                let explicit_target = if parsed.items.len() == 1
                    && parsed.items[0].item_class.eq_ignore_ascii_case("rings")
                {
                    let equipped = self
                        .session
                        .active_equipped_gear()
                        .cloned()
                        .unwrap_or_default();
                    Some(resolve_batch_paste_ring_target(
                        &equipped,
                        self.selected_paper_doll_slot,
                    ))
                } else {
                    None
                };
                let outcome = self.paste_equipped_gear_from_text_with_selected(
                    raw.clone(),
                    explicit_target,
                    Some(self.selected_paper_doll_slot),
                );
                if let Some(&(routed_slot, _)) = outcome.equipped_slots.first() {
                    if let Some(ws) = routed_slot.weapon_set()
                        && ws != self.active_weapon_set()
                    {
                        self.set_active_weapon_set(ws);
                    }
                    self.selected_paper_doll_slot = routed_slot;
                }
            }
            BatchPastePollResult::Inactive
            | BatchPastePollResult::NoChange
            | BatchPastePollResult::IgnoredNonItem => {}
        }
        res
    }

    /// Initiates opt-in loading of PoB2 reference gear for the currently selected
    /// stage. Opens a confirmation dialog whenever any target slot already holds
    /// live gear; otherwise loads supplied slots immediately.
    pub fn request_load_pob2_reference_gear(&mut self) {
        let build_id = self.session.active_build_id.clone();
        if self
            .session
            .pob2_reference_gear_for(&build_id, self.selected_bracket_idx)
            .is_none()
        {
            self.set_toast("This build has no PoB2 reference gear.", true);
            return;
        }
        let conflicts = self
            .session
            .pob2_reference_gear_conflicts(&build_id, self.selected_bracket_idx);
        if conflicts.is_empty() {
            let _ = self.apply_load_pob2_reference_gear(false);
        } else {
            self.pob2_gear_clear_others = false;
            self.pob2_gear_confirm_open = true;
        }
    }

    /// Requests clearing all equipped gear on the active build by opening a
    /// confirmation modal (never wipes gear on a single click).
    pub fn request_clear_all_equipped_gear(&mut self) -> bool {
        let has_gear = self
            .session
            .active_equipped_gear()
            .is_some_and(|m| !m.is_empty());
        if !has_gear {
            self.confirm_clear_all_gear_open = false;
            return false;
        }
        self.confirm_clear_all_gear_open = true;
        true
    }

    /// Dismisses the Clear All Gear confirmation modal without modifying equipped gear.
    pub fn cancel_clear_all_equipped_gear(&mut self) {
        self.confirm_clear_all_gear_open = false;
    }

    fn push_gear_undo_snapshot(&mut self, snapshot: ClearedGearUndoSnapshot) {
        self.gear_clear_undo_stack.push(snapshot);
        if self.gear_clear_undo_stack.len() > MAX_GEAR_UNDO_HISTORY {
            let overflow = self.gear_clear_undo_stack.len() - MAX_GEAR_UNDO_HISTORY;
            self.gear_clear_undo_stack.drain(0..overflow);
        }
    }

    /// Updates active-build undo snapshots whenever slots are manually pasted:
    /// - For `replace_all` (PoB2-load) snapshots, writes the newly equipped item(s)
    ///   into `snap.slots` so Undo still restores all untouched pre-load slots (and
    ///   removes PoB2-added non-pasted slots) while keeping the newly pasted item(s)
    ///   intact; drops a `replace_all` snapshot ONLY when it becomes identical to its
    ///   immediate successor state on the undo timeline (current gear for the topmost
    ///   snapshot, or the next kept `replace_all` snapshot above it), preserving cyclic
    ///   multi-step reloads (`empty -> Load A -> Load B -> Load A -> paste Amulet`, `F10`).
    /// - For clear-undo snapshots (`replace_all == false`), removes written slots so
    ///   Undo Clear can never overwrite newer items (`F1`).
    fn prune_gear_undo_on_manual_write(&mut self, written_slots: &[EquippedSlot]) {
        if written_slots.is_empty() {
            return;
        }
        let active_id = self.session.active_build_id.clone();
        let current_gear = self
            .session
            .equipped_gear
            .get(&active_id)
            .cloned()
            .unwrap_or_default();

        // Walk top-to-bottom (newest to oldest) so each `replace_all` snapshot is
        // compared only against the state immediately following it, never skipping
        // intermediate states in cyclic PoB2 reloads (`A -> B -> A`).
        let mut next_state: Option<BTreeMap<EquippedSlot, EquippedItem>> =
            Some(current_gear.clone());
        let mut keep = vec![true; self.gear_clear_undo_stack.len()];

        for idx in (0..self.gear_clear_undo_stack.len()).rev() {
            let snap = &mut self.gear_clear_undo_stack[idx];
            if snap.build_id != active_id {
                continue;
            }
            if snap.replace_all {
                for slot in written_slots {
                    if let Some(item) = current_gear.get(slot) {
                        snap.slots.insert(*slot, item.clone());
                    }
                }
                if next_state.as_ref().is_some_and(|next| next == &snap.slots) {
                    keep[idx] = false;
                } else {
                    next_state = Some(snap.slots.clone());
                }
            } else {
                for slot in written_slots {
                    snap.slots.remove(slot);
                }
                if snap.slots.is_empty() {
                    keep[idx] = false;
                } else {
                    // A partial clear snapshot mutates state when undone, so the
                    // `replace_all` snapshot beneath it is not adjacent to `next_state`.
                    next_state = None;
                }
            }
        }

        let mut i = 0usize;
        self.gear_clear_undo_stack.retain(|_| {
            let k = keep[i];
            i += 1;
            k
        });
    }

    fn set_toast_preserving_persist_issue(
        &mut self,
        msg: String,
        is_error: bool,
        persist_issue: Option<String>,
    ) {
        if let Some(err_msg) = persist_issue {
            self.set_toast(format!("{msg} ({err_msg})"), true);
        } else {
            self.set_toast(msg, is_error);
        }
    }

    /// Executes a confirmed Clear All Equipped Gear action, pushing an in-memory
    /// Undo snapshot onto the stack so cleared gear can be restored in 1 click.
    pub fn confirm_clear_all_equipped_gear(&mut self) -> usize {
        self.confirm_clear_all_gear_open = false;
        let build_id = self.session.active_build_id.clone();
        let Some(existing) = self.session.active_equipped_gear().cloned() else {
            return 0;
        };
        if existing.is_empty() {
            return 0;
        }
        let count = existing.len();
        self.push_gear_undo_snapshot(ClearedGearUndoSnapshot {
            build_id,
            slots: existing,
            description: format!("all {count} cleared slot(s)"),
            replace_all: false,
        });
        let persist_issue =
            self.dispatch_session_event_with_persist_status(SessionEvent::ClearAllEquippedGear);
        self.set_toast_preserving_persist_issue(
            format!("Cleared {count} equipped gear slot(s). Click Undo Clear to restore."),
            false,
            persist_issue,
        );
        count
    }

    /// Clears a single equipped gear slot on the active build while pushing an
    /// Undo snapshot onto the stack without clobbering prior Clear All snapshots (`F4`).
    pub fn clear_equipped_slot_with_undo(&mut self, slot: EquippedSlot) -> bool {
        let build_id = self.session.active_build_id.clone();
        let Some(item) = self
            .session
            .active_equipped_gear()
            .and_then(|m| m.get(&slot))
            .cloned()
        else {
            return false;
        };
        let mut slots = BTreeMap::new();
        slots.insert(slot, item);
        self.push_gear_undo_snapshot(ClearedGearUndoSnapshot {
            build_id,
            slots,
            description: slot.display_name().to_string(),
            replace_all: false,
        });
        let persist_issue = self
            .dispatch_session_event_with_persist_status(SessionEvent::ClearEquippedSlot { slot });
        self.set_toast_preserving_persist_issue(
            format!(
                "Cleared {} slot. Click Undo Clear to restore.",
                slot.display_name()
            ),
            false,
            persist_issue,
        );
        true
    }

    /// Restores the most recent Undo snapshot for the active build if available.
    /// Non-PoB2 snapshots restore strictly into empty slots so newer items are
    /// never overwritten (`F1`); PoB2-load snapshots restore the exact pre-load map (`F5`).
    pub fn undo_last_gear_clear(&mut self) -> usize {
        let active_id = self.session.active_build_id.as_str();
        let Some(pos) = self
            .gear_clear_undo_stack
            .iter()
            .rposition(|u| u.build_id == active_id)
        else {
            return 0;
        };
        let snapshot = self.gear_clear_undo_stack.remove(pos);
        let desc = snapshot.description;
        let restored_count = if snapshot.replace_all {
            let before = self
                .session
                .active_equipped_gear()
                .cloned()
                .unwrap_or_default();
            if before == snapshot.slots {
                0
            } else {
                snapshot.slots.len().max(before.len())
            }
        } else {
            let occupied = self.session.active_equipped_gear();
            snapshot
                .slots
                .keys()
                .filter(|slot| occupied.is_none_or(|m| !m.contains_key(slot)))
                .count()
        };
        let persist_issue =
            self.dispatch_session_event_with_persist_status(SessionEvent::RestoreEquippedGear {
                build_id: snapshot.build_id,
                items: snapshot.slots,
                replace_all: snapshot.replace_all,
            });
        if restored_count > 0 {
            self.set_toast_preserving_persist_issue(
                format!("Restored {desc}."),
                false,
                persist_issue,
            );
        } else {
            self.set_toast_preserving_persist_issue(
                "Skipped Undo Clear because those slot(s) already contain newer gear.".to_string(),
                false,
                persist_issue,
            );
        }
        restored_count
    }

    /// Returns `true` when an Undo snapshot is available for the active build.
    pub fn has_gear_clear_undo_for_active_build(&self) -> bool {
        let active_id = self.session.active_build_id.as_str();
        self.gear_clear_undo_stack
            .iter()
            .any(|u| u.build_id == active_id && (u.replace_all || !u.slots.is_empty()))
    }

    /// Loads PoB2 reference gear for the currently selected stage (with Ticket 06
    /// fallback to nearest earlier / first non-empty stage), replacing ONLY
    /// supplied slots unless `clear_other_slots` is `true`.
    pub fn apply_load_pob2_reference_gear(&mut self, clear_other_slots: bool) -> usize {
        let build_id = self.session.active_build_id.clone();
        let Some((resolved_stage_idx, count)) = self
            .session
            .pob2_reference_gear_for(&build_id, self.selected_bracket_idx)
            .map(|(idx, map)| (idx, map.len()))
        else {
            self.pob2_gear_confirm_open = false;
            return 0;
        };
        let existing = self
            .session
            .equipped_gear
            .get(&build_id)
            .cloned()
            .unwrap_or_default();
        let persist_issue =
            self.dispatch_session_event_with_persist_status(SessionEvent::LoadPob2ReferenceGear {
                build_id: build_id.clone(),
                stage_idx: self.selected_bracket_idx,
                clear_other_slots,
            });
        self.pob2_gear_confirm_open = false;
        let after = self
            .session
            .equipped_gear
            .get(&build_id)
            .cloned()
            .unwrap_or_default();
        // N3: only push an undo snapshot if the PoB2 load actually changed equipped gear.
        if after != existing {
            self.push_gear_undo_snapshot(ClearedGearUndoSnapshot {
                build_id,
                slots: existing,
                description: "previous equipped gear".to_string(),
                replace_all: true,
            });
            let stage_note = if resolved_stage_idx != self.selected_bracket_idx {
                format!(" (from stage #{})", resolved_stage_idx + 1)
            } else {
                String::new()
            };
            self.set_toast_preserving_persist_issue(
                format!("Loaded {count} PoB2 reference gear slot(s){stage_note}."),
                false,
                persist_issue,
            );
        } else {
            self.set_toast_preserving_persist_issue(
                "PoB2 reference gear already matches equipped slots.".to_string(),
                false,
                persist_issue,
            );
        }
        count
    }

    /// Polls updater events, `LogTailer` lines, Batch Paste (when ON), and on-demand NeverSink deploy results.
    pub fn poll_all(&mut self) {
        self.updater.poll();
        if self.updater.install_in_progress() {
            return;
        }
        self.poll_batch_paste_at(now_unix_ms());

        while let Some(tail_ev) = self.workers.poll_tailer_event() {
            if let Some(path) = self.paths.client_log_path.clone() {
                self.session
                    .set_client_log_watermark(path, tail_ev.end_offset);
            }
            self.last_log_summary = format_log_summary(&tail_ev.event);
            self.dispatch_session_event(SessionEvent::Log(tail_ev.event));
        }

        if let Some(deploy_res) = self.workers.poll_neversink_deploy() {
            self.neversink_deploying = false;
            match deploy_res {
                Ok(receipt) => {
                    let info = DeployedFilterInfo {
                        strictness: receipt.strictness,
                        tag: receipt.tag.clone(),
                        filter_version: receipt.filter_version.clone(),
                        filename: receipt.filename.clone(),
                        sha256_hex: receipt.sha256_hex.clone(),
                        deployed_at_ms: now_unix_ms(),
                        from_offline_cache: receipt.from_offline_cache,
                    };
                    self.dispatch_session_event(SessionEvent::RecordNeverSinkDeployed(info));
                    let source_note = if receipt.from_offline_cache {
                        " (from local cache)"
                    } else if receipt.reused_cache_via_etag {
                        " (up to date)"
                    } else {
                        ""
                    };
                    let msg = format!(
                        "Deployed NeverSink {} v{}{source_note}. Select it in PoE 2 -> Options -> Game -> Item Filter.",
                        receipt.strictness.display_name(),
                        receipt.filter_version
                    );
                    self.neversink_last_receipt = Some(receipt);
                    self.neversink_last_error = None;
                    self.set_toast(msg, false);
                }
                Err(err) => {
                    let msg = format!("NeverSink deploy failed: {err}");
                    self.neversink_last_error = Some(msg.clone());
                    self.set_toast(msg, true);
                }
            }
        }

        self.poll_pob2_outcomes();

        if let Some(maxroll_res) = self.workers.poll_maxroll_import() {
            self.maxroll_importing = false;
            match maxroll_res {
                Ok(receipt) => {
                    let name = receipt.pack.name.clone();
                    let default_stage = receipt.pack.default_active_stage_idx;
                    let (pack_id, fx) = self.session.register_imported_build(receipt.pack, false);
                    self.apply_session_effects(fx);
                    self.select_build_and_sync(pack_id);
                    if let Some(stage_idx) = default_stage {
                        self.select_bracket_and_sync_step(stage_idx);
                    }
                    let cache_note = if receipt.from_cache { " (cached)" } else { "" };
                    if receipt.warnings.is_empty() {
                        let msg = format!("Imported Maxroll build '{name}'{cache_note}.");
                        self.import_modal_feedback = Some((msg.clone(), false));
                        self.set_toast(msg, false);
                    } else {
                        let warn_count = receipt.warnings.len();
                        let joined = receipt.warnings.join(" | ");
                        let toast_msg = format!(
                            "Imported Maxroll build '{name}'{cache_note} with {warn_count} warning(s): {}",
                            receipt.warnings[0]
                        );
                        let modal_msg = format!(
                            "Imported Maxroll build '{name}'{cache_note} ({warn_count} warning(s)):\n• {}",
                            receipt.warnings.join("\n• ")
                        );
                        self.startup_notice = Some(format!(
                            "Maxroll import warnings ({warn_count}) for '{name}': {joined}"
                        ));
                        self.import_modal_feedback = Some((modal_msg, false));
                        self.set_toast(toast_msg, false);
                    }
                }
                Err(err) => {
                    let msg = format!("Maxroll import failed: {err}");
                    self.import_modal_feedback = Some((msg.clone(), true));
                    self.set_toast(msg, true);
                }
            }
        }
    }

    pub fn toggle_window_mode(&mut self, ctx: &egui::Context) {
        if self.updater.install_in_progress() {
            return;
        }
        let cmds = self.window_mode.toggle();
        WindowModeController::apply_commands(ctx, cmds);
        let _ = self.window_mode.save_atomic(&self.paths.data_dir);
    }

    pub fn set_window_mode(&mut self, ctx: &egui::Context, target: WindowMode) {
        if self.updater.install_in_progress() {
            return;
        }
        let cmds = self.window_mode.set_mode(target);
        WindowModeController::apply_commands(ctx, cmds);
        let _ = self.window_mode.save_atomic(&self.paths.data_dir);
    }

    pub fn sync_edit_buffers_from_selected_bracket(&mut self) {
        if let Some(build) = self.session.active_build() {
            let clamped = self
                .selected_bracket_idx
                .min(build.brackets.len().saturating_sub(1));
            self.selected_bracket_idx = clamped;
            if let Some(bracket) = build.brackets.get(clamped) {
                self.edit_regex_buf = bracket.vendor_regex.clone();
                self.edit_notes_buf = bracket.notes.clone();
            }
        }
    }

    fn current_bracket_gear_priorities(&self) -> Option<Vec<GearSlotPriority>> {
        let build = self.session.active_build()?;
        let bracket = build.brackets.get(self.selected_bracket_idx)?;
        Some(bracket.gear_priorities.clone())
    }

    fn active_gear_slot_priority(&self, slot: GearSlot) -> Option<GearSlotPriority> {
        self.current_bracket_gear_priorities()?
            .into_iter()
            .find(|gp| gp.slot == slot)
    }

    pub fn refresh_slot_regex_builder_for_current_bracket(&mut self, reset_slot_and_mode: bool) {
        let Some(priorities) = self.current_bracket_gear_priorities() else {
            self.slot_regex_builder = SlotRegexBuilderState::default();
            return;
        };
        if priorities.is_empty() {
            self.slot_regex_builder = SlotRegexBuilderState::default();
            return;
        }

        let mode = if reset_slot_and_mode {
            RegexMatchMode::Any
        } else {
            self.slot_regex_builder.selection.mode
        };

        let target = if reset_slot_and_mode {
            priorities.first().cloned()
        } else {
            self.slot_regex_builder
                .selected_slot
                .and_then(|slot| priorities.iter().find(|gp| gp.slot == slot).cloned())
                .or_else(|| priorities.first().cloned())
        };

        if let Some(gp) = target {
            self.slot_regex_builder.selected_slot = Some(gp.slot);
            self.slot_regex_builder.selection =
                SlotRegexSelection::default_for_slot_with_mode(&gp, mode);
            self.slot_regex_builder.is_manually_edited = false;
            self.slot_regex_builder.copied_until = None;
            self.apply_built_slot_regex(&gp);
        } else {
            self.slot_regex_builder = SlotRegexBuilderState::default();
        }
    }

    fn apply_built_slot_regex(&mut self, gp: &GearSlotPriority) {
        let built = build_slot_regex(gp, &self.slot_regex_builder.selection);
        self.slot_regex_builder.regex_text = built.regex;
        self.slot_regex_builder.was_truncated = built.was_truncated;
        self.slot_regex_builder.included_count = built.included_count;
        self.slot_regex_builder.dropped_count = built.dropped_count;
    }

    fn rebuild_slot_regex_from_selection(&mut self) {
        if let Some(slot) = self.slot_regex_builder.selected_slot
            && let Some(gp) = self.active_gear_slot_priority(slot)
        {
            self.slot_regex_builder.copied_until = None;
            self.apply_built_slot_regex(&gp);
        }
    }

    pub fn select_gear_slot_for_regex(&mut self, slot: GearSlot) {
        let Some(gp) = self.active_gear_slot_priority(slot) else {
            return;
        };
        let mode = self.slot_regex_builder.selection.mode;
        self.slot_regex_builder.selected_slot = Some(gp.slot);
        self.slot_regex_builder.selection =
            SlotRegexSelection::default_for_slot_with_mode(&gp, mode);
        self.slot_regex_builder.is_manually_edited = false;
        self.slot_regex_builder.copied_until = None;
        self.apply_built_slot_regex(&gp);
    }

    pub fn toggle_slot_regex_stat(&mut self, stat_idx: usize) {
        self.slot_regex_builder.selection.toggle_stat(stat_idx);
        self.slot_regex_builder.is_manually_edited = false;
        self.rebuild_slot_regex_from_selection();
    }

    pub fn toggle_slot_regex_base(&mut self) {
        self.slot_regex_builder.selection.include_base =
            !self.slot_regex_builder.selection.include_base;
        self.slot_regex_builder.is_manually_edited = false;
        self.rebuild_slot_regex_from_selection();
    }

    pub fn toggle_slot_regex_unique(&mut self) {
        self.slot_regex_builder.selection.include_unique =
            !self.slot_regex_builder.selection.include_unique;
        self.slot_regex_builder.is_manually_edited = false;
        self.rebuild_slot_regex_from_selection();
    }

    pub fn set_slot_regex_mode(&mut self, mode: RegexMatchMode) {
        self.slot_regex_builder.selection.mode = mode;
        self.slot_regex_builder.is_manually_edited = false;
        self.rebuild_slot_regex_from_selection();
    }

    pub fn reset_slot_regex_builder(&mut self) {
        let slot = self.slot_regex_builder.selected_slot.or_else(|| {
            self.current_bracket_gear_priorities()
                .and_then(|v| v.first().map(|gp| gp.slot))
        });
        if let Some(slot) = slot
            && let Some(gp) = self.active_gear_slot_priority(slot)
        {
            self.slot_regex_builder.selected_slot = Some(gp.slot);
            self.slot_regex_builder.selection = SlotRegexSelection::default_for_slot(&gp);
            self.slot_regex_builder.is_manually_edited = false;
            self.slot_regex_builder.copied_until = None;
            self.apply_built_slot_regex(&gp);
        }
    }

    pub fn set_slot_regex_manual_text(&mut self, text: String) {
        self.slot_regex_builder.regex_text = text;
        self.slot_regex_builder.is_manually_edited = true;
        self.slot_regex_builder.was_truncated = false;
        self.slot_regex_builder.copied_until = None;
    }

    pub fn mark_slot_regex_copied(&mut self) {
        self.slot_regex_builder.copied_until = Some(self.current_ui_time + 2.0);
        let slot_label = self
            .slot_regex_builder
            .selected_slot
            .map(|s| s.display_name())
            .unwrap_or("Slot");
        self.set_toast(
            format!("Copied {slot_label} upgrade regex to clipboard!"),
            false,
        );
    }

    pub fn apply_paths_from_settings(&mut self) {
        if self.updater.install_in_progress() {
            return;
        }
        let trimmed_log = self.settings_client_log_input.trim();
        let new_log = if trimmed_log.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed_log))
        };
        let trimmed_poe2 = self.settings_poe2_dir_input.trim();
        let new_poe2 = if trimmed_poe2.is_empty() {
            self.paths.poe2_user_dir.clone()
        } else {
            PathBuf::from(trimmed_poe2)
        };

        let log_changed = self.paths.client_log_path != new_log;

        self.paths.client_log_path = new_log.clone();
        self.paths.poe2_user_dir = new_poe2;

        let overrides = PersistedPathOverrides {
            client_log_path: self.paths.client_log_path.clone(),
            poe2_user_dir: Some(self.paths.poe2_user_dir.clone()),
        };
        if let Err(err) = save_path_overrides_atomic(&self.paths.data_dir, &overrides) {
            self.set_toast(format!("Failed saving paths.json: {err}"), true);
            return;
        }

        let mut persist_issue: Option<String> = None;
        let mut client_log_warning: Option<String> = None;
        if log_changed {
            let (seed_events, seed_end_offset, err) =
                self.workers.restart_tailer_with_offset(new_log.clone());
            if !seed_events.is_empty() {
                persist_issue = self.dispatch_session_event_with_persist_status(
                    SessionEvent::SeedLogEvents(seed_events),
                );
            }
            match (&new_log, seed_end_offset) {
                (Some(path), Some(end_offset)) => {
                    self.session
                        .set_client_log_watermark(path.clone(), end_offset);
                }
                _ => {
                    self.session.client_log_watermark = None;
                }
            }
            if !self.state_persist_blocked {
                match save_session_atomic_with_warning(&self.paths.data_dir, &self.session) {
                    Ok((_, Some(warn))) => {
                        persist_issue = Some(format!("Saved state.json, but {warn}."));
                    }
                    Ok((_, None)) => {}
                    Err(save_err) => {
                        persist_issue = Some(format!("Failed saving state.json: {save_err}"));
                    }
                }
            }
            if let Some(msg) = err {
                client_log_warning = Some(format!("Client.txt warning: {msg}"));
            } else {
                self.last_log_summary = match &new_log {
                    Some(p) => format!("Watching {} (read-only)", p.display()),
                    None => "Client.txt watcher disabled (empty path)".to_string(),
                };
            }
        }

        if let Some(err_msg) = persist_issue {
            self.set_toast(format!("Saved local paths ({err_msg})"), true);
        } else if let Some(warn_msg) = client_log_warning {
            self.set_toast(warn_msg, true);
        } else {
            self.set_toast("Saved local paths.", false);
        }
    }

    pub fn auto_detect_client_log(&mut self) {
        match detect_default_client_log_path() {
            Some(found) => {
                self.settings_client_log_input = found.display().to_string();
                self.apply_paths_from_settings();
                self.set_toast(format!("Detected Client.txt: {}", found.display()), false);
            }
            None => {
                self.set_toast(
                    "Could not auto-detect Client.txt via Steam libraryfolders.vdf or standalone paths. Browse manually.",
                    true,
                );
            }
        }
    }

    pub fn import_ggg_build_from_text(&mut self) {
        let raw = self.import_ggg_input.trim();
        if raw.is_empty() {
            self.import_modal_feedback = Some(("Paste or load a .build JSON first.".into(), true));
            return;
        }
        match import_build(BuildImportInput::GggBuildJson(raw)) {
            Ok(pack) => {
                let name = pack.name.clone();
                let (pack_id, fx) = self.session.register_imported_build(pack, false);
                self.apply_session_effects(fx);
                self.select_build_and_sync(pack_id);
                self.import_modal_feedback = Some((
                    format!(
                        "Imported GGG .build pack '{name}' (raw document retained for lossless re-export)."
                    ),
                    false,
                ));
                self.set_toast(format!("Imported GGG build '{name}'"), false);
            }
            Err(err) => {
                self.import_modal_feedback = Some((err.to_string(), true));
            }
        }
    }

    pub fn export_active_ggg_build(&mut self) {
        let Some(active) = self.session.active_build() else {
            self.import_modal_feedback = Some(("No active build selected.".into(), true));
            return;
        };
        match export_ggg_build(active) {
            Ok(export) => match write_ggg_build_export(&self.paths.poe2_user_dir, &export) {
                Ok(receipt) => {
                    let msg = format!(
                        "Exported {} into BuildPlanner\\ (managed_by marker preserved).",
                        receipt.target_path.display()
                    );
                    self.import_modal_feedback = Some((msg.clone(), false));
                    self.set_toast(msg, false);
                }
                Err(err) => {
                    self.import_modal_feedback = Some((err.to_string(), true));
                }
            },
            Err(err) => {
                self.import_modal_feedback = Some((err.to_string(), true));
            }
        }
    }

    pub fn import_pob2_from_text(&mut self) {
        let code = self.import_pob2_input.trim();
        if code.is_empty() {
            self.import_modal_feedback = Some(("Paste a PoB2 share code first.".into(), true));
            return;
        }
        match import_build(BuildImportInput::Pob2ShareCode(code)) {
            Ok(pack) => {
                let name = pack.name.clone();
                let active_spec_step = pack
                    .tree_steps
                    .iter()
                    .position(|s| s.note.as_deref() == Some("Active Spec"));
                let (pack_id, fx) = self.session.register_imported_build(pack, false);
                self.apply_session_effects(fx);
                self.select_build_and_sync(pack_id.clone());
                if let Some(step_idx) = active_spec_step {
                    self.select_tree_step_and_sync_bracket(step_idx);
                }
                let mut loaded_gear_note = String::new();
                if self.import_pob2_load_gear {
                    let loaded = self.apply_load_pob2_reference_gear(false);
                    if loaded > 0 {
                        loaded_gear_note = format!(" Loaded {loaded} reference gear slot(s).");
                    }
                }
                self.import_modal_feedback = Some((
                    format!("Imported PoB2 share code '{name}'.{loaded_gear_note}"),
                    false,
                ));
                self.set_toast(
                    format!("Imported PoB2 build '{name}'.{loaded_gear_note}"),
                    false,
                );
            }
            Err(err) => {
                self.import_modal_feedback = Some((err.to_string(), true));
            }
        }
    }

    /// Strictly user-initiated Maxroll PoE 2 Planner / Build Guide URL import (`Track U1`).
    pub fn import_maxroll_from_url(&mut self, ctx: &egui::Context) {
        if self.maxroll_importing || self.updater.install_in_progress() {
            return;
        }
        let raw_url = self.import_maxroll_url_input.trim().to_string();
        if raw_url.is_empty() {
            self.import_modal_feedback = Some((
                "Paste a Maxroll PoE 2 planner or build-guide URL first.".into(),
                true,
            ));
            return;
        }
        if let Err(err) = parse_maxroll_poe2_url(&raw_url) {
            self.import_modal_feedback = Some((err.to_string(), true));
            return;
        }
        match self
            .workers
            .start_maxroll_import(ctx.clone(), raw_url, self.paths.data_dir.clone())
        {
            Ok(()) => {
                self.maxroll_importing = true;
                self.import_modal_feedback =
                    Some(("Fetching Maxroll PoE 2 profile...".to_string(), false));
            }
            Err(err) => {
                self.import_modal_feedback = Some((err, true));
            }
        }
    }

    pub fn save_inline_bracket_edits(&mut self) {
        let build_id = self.session.active_build_id.clone();
        let idx = self.selected_bracket_idx;
        let regex = self.edit_regex_buf.clone();
        let notes = self.edit_notes_buf.clone();
        self.dispatch_session_event(SessionEvent::UpdateBracket {
            build_id,
            bracket_index: idx,
            vendor_regex: Some(regex),
            notes: Some(notes),
        });
        self.import_modal_feedback = Some(("Saved bracket edits to state.json.".into(), false));
        self.set_toast("Saved inline bracket edits.", false);
    }
}

fn format_log_summary(ev: &nem_poe2_core::LogEvent) -> String {
    match ev {
        nem_poe2_core::LogEvent::AreaGenerated {
            area_level,
            zone_id,
            ..
        } => format!("AreaGenerated: {zone_id} (AreaLevel {area_level})"),
        nem_poe2_core::LogEvent::SceneEntered { zone_name } => {
            format!("SceneEntered: [{zone_name}]")
        }
        nem_poe2_core::LogEvent::LevelUp {
            character_name,
            class_name,
            level,
        } => format!("LevelUp: {character_name} ({class_name}) reached Lv {level}"),
        nem_poe2_core::LogEvent::PassiveAllocated { skill_id, name } => {
            format!("PassiveAllocated: {name} (#{skill_id})")
        }
        nem_poe2_core::LogEvent::PassiveAllocatedByStringId { string_id, name } => {
            format!("PassiveAllocated: {name} ({string_id})")
        }
        nem_poe2_core::LogEvent::PassiveUnallocatedByStringId { string_id, name } => {
            format!("PassiveUnallocated: {name} ({string_id})")
        }
        nem_poe2_core::LogEvent::PlayerSlain { character_name } => {
            format!("PlayerSlain: {character_name}")
        }
        nem_poe2_core::LogEvent::PeerJoinedArea { character_name } => {
            format!("PeerJoinedArea: {character_name}")
        }
        nem_poe2_core::LogEvent::FilterReloaded {
            filter_name,
            succeeded,
            is_online,
        } => format!(
            "FilterReloaded: {} ({}) -> Result: {succeeded}",
            filter_name,
            if *is_online { "online" } else { "local" }
        ),
        nem_poe2_core::LogEvent::LoginScreenConnected => {
            "LoginScreenConnected (character select)".to_string()
        }
    }
}

impl eframe::App for CompanionApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        crate::theme::BG_VOID.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.current_ui_time = ctx.input(|i| i.time);

        if !self.initial_window_applied {
            self.initial_window_applied = true;
            if let Some([w, h]) = self.cli_forced_size {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            } else {
                let cmds = self.window_mode.commands_for_current_mode();
                WindowModeController::apply_commands(&ctx, cmds);
            }
        }

        self.handle_tab_shortcuts(&ctx);

        let (outer_pos, inner_size) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.outer_rect.map(|r| r.min),
                vp.inner_rect.map(|r| r.size()),
            )
        });
        self.window_mode.observe_viewport(outer_pos, inner_size);
        if self.window_mode.is_dirty() {
            let _ = self.window_mode.save_atomic(&self.paths.data_dir);
        }

        if self.run_deferred_install_now(&ctx) {
            return;
        }

        self.poll_all();
        if self.updater.take_pending_auto_install() {
            let _ = self.request_deferred_install(&ctx);
        }

        let installing_armed_before_paint = self.updater.has_deferred_install();

        ctx.request_repaint_after(Duration::from_millis(250));

        if self.window_mode.is_minibar() {
            crate::tabs::render_compact_minibar(self, ui);
        } else {
            crate::tabs::render_full_shell(self, ui);
            crate::modals::render_campaign_bonuses_drawer(self, &ctx);
            crate::modals::render_guide_notes_drawer(self, &ctx);
            crate::modals::render_settings_popover(self, &ctx);
            crate::modals::render_import_modal(self, &ctx);
            crate::modals::render_loadout_action_modal(self, &ctx);
            crate::modals::render_offset_popover(self, &ctx);
            crate::modals::render_edit_stage_drawer(self, &ctx);
            crate::modals::render_pob2_gear_confirm_modal(self, &ctx);
            crate::modals::render_clear_gear_confirm_modal(self, &ctx);
        }

        crate::tabs::render_toast(self, &ctx);

        if installing_armed_before_paint {
            self.updater.mark_deferred_install_painted();
            ctx.request_repaint();
        }
    }
}

//! Main desktop application state (`CompanionApp`), pure session effect
//! dispatch, read-only `Client.txt` polling, user-initiated NeverSink quick-deploy,
//! and locked Option A1 update apply ordering.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;
use nem_poe2_core::{
    AppPaths, BuildImportInput, CompanionSession, DeployedFilterInfo, DiscoveredBuildFile,
    EquippedSlot, GearPasteOutcome, GearSlot, GearSlotPriority, MAX_GGG_BUILD_BYTES,
    NeverSinkDeployReceipt, NeverSinkStrictness, RegexMatchMode, SessionEffect, SessionEvent,
    SlotRegexSelection, Trade2SearchPlan, Trade2Settings, TreeHitIndex, WeaponSet,
    build_slot_regex, build_trade2_equipped_slot_search, build_trade2_slot_search,
    build_trade2_unique_search, canonicalize_legacy_build_id, detect_default_client_log_path,
    export_ggg_build, import_build, load_session_with_migration_flag, parse_poe2_clipboard_items,
    sanitize_display_name, save_session_atomic, scan_build_planner_dir, warm_embedded_tree_async,
    write_ggg_build_export,
};
use serde::{Deserialize, Serialize};

use crate::paper_doll_icons::PaperDollIconCache;
use crate::self_update::{
    RealExtractor, RealFileOps, RealLauncher, RetryPolicy, SelfUpdateConfig, SelfUpdateError,
    StagedUpdate, TargetPlatform, apply_staged_update_with,
};
use crate::self_update_config::poe2_companion_self_update_config;
use crate::theme::install_theme;
use crate::tree_canvas::TreeViewport;
use crate::updater::Updater;
use crate::window_mode::{WindowMode, WindowModeController};
use crate::workers::BackgroundWorkers;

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
    EditBracket,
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

    // C7 Campaign Bonuses slide-over drawer & C8 Settings gear popover state.
    pub bonus_drawer_open: bool,
    pub bonus_drawer_completed_expanded: bool,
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
    pub cached_hit_index: Option<TreeHitIndex>,
    pub discovered_build_files: Vec<DiscoveredBuildFile>,
    pub cli_forced_size: Option<[f32; 2]>,
    pub selected_paper_doll_slot: EquippedSlot,
    pub paper_doll_icons: PaperDollIconCache,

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
    pub import_modal_feedback: Option<(String, bool)>,
    pub edit_regex_buf: String,
    pub edit_notes_buf: String,

    pub slot_regex_builder: SlotRegexBuilderState,

    // Trade2 launcher & Equipped Gear Paste seams + ephemeral UI state.
    pub trade_url_launcher: fn(&str) -> Result<(), String>,
    pub clipboard_reader: fn() -> Result<String, String>,
    pub gear_paste_drawer_open: bool,
    pub gear_paste_drawer_text: String,
    pub gear_paste_target_slot: Option<EquippedSlot>,
    pub last_gear_paste_feedback: Option<(String, bool)>,
    pub trade2_url_copied_until: Option<f64>,
    pub settings_trade_league_input: String,
    pub settings_trade_max_buyout_input: String,

    pub settings_client_log_input: String,
    pub settings_poe2_dir_input: String,
    pub settings_editing_client_log: bool,
    pub settings_editing_poe2_dir: bool,
    pub settings_focus_client_log_once: bool,
    pub settings_focus_poe2_dir_once: bool,

    // Ephemeral inline Build Manager UI state (inside C8 Settings popover).
    pub renaming_build_id: Option<String>,
    pub rename_build_input: String,
    pub confirm_delete_build_id: Option<String>,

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
        let mut session = match load_session_with_migration_flag(&paths.data_dir) {
            Ok(Some((loaded, migrated_or_sanitized))) => {
                if migrated_or_sanitized {
                    persist_seed_state = true;
                }
                loaded
            }
            Ok(None) => CompanionSession::new(),
            Err(err) => {
                startup_notice = Some(format!(
                    "Could not load saved state.json ({err}); started fresh session."
                ));
                CompanionSession::new()
            }
        };

        let saved_watermark = paths
            .client_log_path
            .as_deref()
            .and_then(|p| session.watermark_offset_for(p));

        let (workers, seed_events, seed_end_offset, warnings) =
            BackgroundWorkers::spawn_with_watermark(
                paths.client_log_path.clone(),
                saved_watermark,
                tail_poll_interval,
            );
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
        if persist_seed_state {
            let _ = save_session_atomic(&paths.data_dir, &session);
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
            settings_popover_open: false,
            show_regex_builder: false,
            tree_viewport: TreeViewport::default(),
            tree_needs_fit: true,
            tree_search: String::new(),
            tree_focus_node: None,
            tree_selected_node: None,
            tree_context_menu_node: None,
            tree_sync_count_input: String::new(),
            cached_hit_index: None,
            discovered_build_files: Vec::new(),
            cli_forced_size: None,
            selected_paper_doll_slot: initial_paper_doll_slot,
            paper_doll_icons: PaperDollIconCache::default(),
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
            import_modal_feedback: None,
            edit_regex_buf: String::new(),
            edit_notes_buf: String::new(),
            slot_regex_builder: SlotRegexBuilderState::default(),
            trade_url_launcher: crate::updater::open_trade2_url,
            clipboard_reader: read_system_clipboard_text,
            gear_paste_drawer_open: false,
            gear_paste_drawer_text: String::new(),
            gear_paste_target_slot: None,
            last_gear_paste_feedback: None,
            trade2_url_copied_until: None,
            settings_trade_league_input,
            settings_trade_max_buyout_input,
            settings_client_log_input,
            settings_poe2_dir_input,
            settings_editing_client_log: false,
            settings_editing_poe2_dir: false,
            settings_focus_client_log_once: false,
            settings_focus_poe2_dir_once: false,
            renaming_build_id: None,
            rename_build_input: String::new(),
            confirm_delete_build_id: None,
            toast: None,
            current_ui_time: 0.0,
            initial_window_applied: false,
        };
        app.clamp_selected_indices();
        app.sync_edit_buffers_from_selected_bracket();
        app.refresh_slot_regex_builder_for_current_bracket(true);
        app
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
        self.dispatch_session_event(SessionEvent::DeleteBuildPack { build_id });
        self.confirm_delete_build_id = None;
        self.renaming_build_id = None;
        self.rename_build_input.clear();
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
        self.tree_focus_node = None;
        self.tree_selected_node = None;
        self.tree_context_menu_node = None;
        self.tree_sync_count_input.clear();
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
            self.close_settings_popover();
        } else if cli.open_settings_popover {
            self.settings_popover_open = true;
            self.bonus_drawer_open = false;
        }
        self.cli_forced_size = cli.initial_size;
        self.clamp_selected_indices();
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

    /// Dispatches `Escape` (closing drawer/popover) and `Ctrl+1..3` tab switches.
    pub fn handle_tab_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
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
            || self.settings_popover_open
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

    /// Selects a build pack and immediately restores its persisted character level,
    /// zone/Act, bracket, tree step, weapon set, and UI state (`v0.3.3`).
    pub fn select_build_and_sync(&mut self, build_id: String) {
        if self.session.active_build_id != build_id {
            self.persist_active_build_selection();
        }
        self.dispatch_session_event(SessionEvent::SelectBuild { build_id });
        self.renaming_build_id = None;
        self.confirm_delete_build_id = None;

        let restored_bracket = self
            .session
            .saved_bracket_index_for_active_build()
            .unwrap_or(0);
        let restored_step = self.session.saved_tree_step_index_for_active_build();
        self.apply_bracket_and_step_ui(restored_bracket, restored_step);
        self.sync_selected_paper_doll_slot_to_active_weapon_set();
        self.refresh_slot_regex_builder_for_current_bracket(true);
        self.tree_focus_node = None;
        self.tree_selected_node = None;
        self.tree_context_menu_node = None;
        self.tree_sync_count_input.clear();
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
    }

    /// Selects a level bracket on Tab 1 and synchronizes Tab 2's passive tree step.
    pub fn select_bracket_and_sync_step(&mut self, bracket_idx: usize) {
        self.apply_bracket_and_step_ui(bracket_idx, None);
        self.persist_active_build_selection();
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
        save_session_atomic(&self.paths.data_dir, &self.session)
            .map_err(|err| format!("failed to persist state.json: {err}"))?;
        self.window_mode
            .save_atomic(&self.paths.data_dir)
            .map_err(|err| format!("failed to persist window_state.json: {err}"))?;
        Ok(())
    }

    /// Releases and joins ALL background workers (`LogTailer`, NeverSink deploy
    /// worker, and `Updater` check/download worker) strictly BEFORE binary swap.
    pub fn release_background_workers(&mut self) {
        self.workers.release_all();
        self.neversink_deploying = false;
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
            let launcher = RealLauncher;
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
        let effects = self.session.apply(event);
        self.apply_session_effects(effects);
    }

    fn apply_session_effects(&mut self, effects: Vec<SessionEffect>) {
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

        if persist_needed && let Err(err) = save_session_atomic(&self.paths.data_dir, &self.session)
        {
            self.set_toast(format!("Failed saving state.json: {err}"), true);
        }
    }

    /// Updates official Trade2 settings via the session reducer and syncs Settings inputs.
    pub fn update_trade2_settings(&mut self, settings: Trade2Settings) {
        self.settings_trade_league_input = settings.league.clone();
        self.settings_trade_max_buyout_input = settings
            .max_buyout_amount
            .filter(|&v| v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.dispatch_session_event(SessionEvent::UpdateTradeSettings(settings));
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

    /// Builds a deterministic official Trade2 search plan for ANY of the 17 logical
    /// [`EquippedSlot`]s.
    pub fn build_trade2_plan_for_equipped_slot(&self, slot: EquippedSlot) -> Trade2SearchPlan {
        let bracket = self
            .session
            .active_build()
            .and_then(|b| b.brackets.get(self.selected_bracket_idx));
        let equipped_item = self
            .session
            .active_equipped_gear()
            .and_then(|map| map.get(&slot));
        build_trade2_equipped_slot_search(
            slot,
            bracket,
            equipped_item,
            &self.session.local_status,
            &self.session.trade2_settings,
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

    /// Launches a 1-click official Trade2 search URL for `slot` in the active bracket.
    pub fn launch_trade2_slot_search(&mut self, slot: GearSlot) {
        let Some(build) = self.session.active_build() else {
            self.set_toast("No active build selected.", true);
            return;
        };
        let Some(bracket) = build.brackets.get(self.selected_bracket_idx).cloned() else {
            self.set_toast("No active level bracket selected.", true);
            return;
        };
        let Some(gp) = bracket
            .gear_priorities
            .iter()
            .find(|g| g.slot == slot)
            .cloned()
        else {
            self.set_toast(
                format!("No gear priorities found for {}.", slot.display_name()),
                true,
            );
            return;
        };
        let plan = build_trade2_slot_search(
            &gp,
            &bracket,
            &self.session.local_status,
            &self.session.trade2_settings,
        );
        match (self.trade_url_launcher)(&plan.url) {
            Ok(()) => {
                let stat_note = if plan.mapped_stats.is_empty() {
                    "category + level filter".to_string()
                } else {
                    format!("{} priority stats", plan.mapped_stats.len())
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
        self.apply_session_effects(effects);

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

        self.last_gear_paste_feedback = Some((msg.clone(), is_error));
        self.set_toast(msg, is_error);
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

    /// Polls updater events, `LogTailer` lines, and on-demand NeverSink deploy results.
    pub fn poll_all(&mut self) {
        self.updater.poll();
        if self.updater.install_in_progress() {
            return;
        }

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

        if log_changed {
            let (seed_events, seed_end_offset, err) =
                self.workers.restart_tailer_with_offset(new_log.clone());
            if !seed_events.is_empty() {
                self.dispatch_session_event(SessionEvent::SeedLogEvents(seed_events));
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
            let _ = save_session_atomic(&self.paths.data_dir, &self.session);
            if let Some(msg) = err {
                self.set_toast(format!("Client.txt warning: {msg}"), true);
            } else {
                self.last_log_summary = match &new_log {
                    Some(p) => format!("Watching {} (read-only)", p.display()),
                    None => "Client.txt watcher disabled (empty path)".to_string(),
                };
            }
        }

        self.set_toast("Saved local paths.", false);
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
                self.select_build_and_sync(pack_id);
                if let Some(step_idx) = active_spec_step {
                    self.select_tree_step_and_sync_bracket(step_idx);
                }
                self.import_modal_feedback =
                    Some((format!("Imported PoB2 share code '{name}'."), false));
                self.set_toast(format!("Imported PoB2 build '{name}'"), false);
            }
            Err(err) => {
                self.import_modal_feedback = Some((err.to_string(), true));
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

        self.poll_all();

        ctx.request_repaint_after(Duration::from_millis(250));

        if self.window_mode.is_minibar() {
            crate::tabs::render_compact_minibar(self, ui);
        } else {
            crate::tabs::render_full_shell(self, ui);
            crate::modals::render_campaign_bonuses_drawer(self, &ctx);
            crate::modals::render_settings_popover(self, &ctx);
            crate::modals::render_import_modal(self, &ctx);
        }

        crate::tabs::render_toast(self, &ctx);
    }
}

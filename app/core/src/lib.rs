#![forbid(unsafe_code)]
//! Core domain crate for Nem PoE2 Companion (`Client.txt` parser, `LogTailer`,
//! pure solo-first `CompanionSession` reducer, bundled build packs, GGG `.build`
//! and PoB2 importers/exporter, 16-row Acts 1-6 permanent bonus catalog,
//! user-initiated official NeverSink PoE 2 filter quick-deploy, and atomic
//! `state.json` persistence).

pub mod bonuses;
pub mod bundled_packs;
pub mod gear_paste;
pub mod gem_catalog;
pub mod importers;
pub mod log_parser;
pub mod log_tailer;
pub mod model;
pub mod neversink;
pub mod paths;
pub mod regex_builder;
pub mod session;
pub mod storage;
pub mod trade_search;
pub mod tree_diff;
pub mod tree_graph;

pub use bonuses::{
    ActSource, BONUS_CATALOG, BonusCatalogRow, BonusRewardSummary, bonus_by_id,
    bonus_for_friendly_zone_name, bonus_for_verified_zone_id, catalog_totals,
    claimed_totals_for_ids, infer_act_from_bracket, infer_live_act, infer_live_act_from_zone_id,
    is_campaign_zone_id, is_non_campaign_scene_name, parse_act_from_hint, resolve_display_act,
};
pub use bundled_packs::{
    STARTER_BUILD_IDS, bundled_build_pack_by_id, bundled_build_packs, canonicalize_legacy_build_id,
    is_starter_build_id,
};
pub use gear_paste::{
    ClipboardItemCategory, EquippedGearTotals, EquippedItem, EquippedSlot, EquippedSlotEvaluation,
    GearEvaluationSummary, ItemDefenseStats, ItemRarity, MAX_GEAR_PASTE_BYTES, ParsedClipboardItem,
    PasteParseResult, SlotUpgradeGrade, WeaponSet, aggregate_equipped_totals,
    aggregate_equipped_totals_for_weapon_set, evaluate_equipped_gear,
    evaluate_equipped_gear_for_weapon_set, is_weapon_item_class, parse_poe2_clipboard_items,
    resolve_target_slot, resolve_target_slot_in_set,
};
pub use gem_catalog::{
    GemAttribute, GemAttributeCounts, GemCatalog, GemCatalogEntry, count_bracket_gem_attributes,
    gem_attribute, load_embedded_gem_catalog, lookup_gem_requirements,
};
pub use importers::{
    BuildExportReceipt, BuildImportInput, DiscoveredBuildFile, ExportError, GggBuildExport,
    ImportError, MANAGED_BY_KEY, MANAGED_BY_VALUE, MAX_GGG_BUILD_BYTES,
    MAX_POB2_DECOMPRESSED_BYTES, export_ggg_build, import_build,
    realistic_campaign_ascendancy_budget, realistic_campaign_main_passive_budget,
    scan_build_planner_dir, write_ggg_build_export,
};
pub use log_parser::{LogEvent, is_ignored_scene_name, parse_client_log_line};
pub use log_tailer::{DEFAULT_TAIL_POLL_INTERVAL, LogTailer, MAX_SEED_TAIL_BYTES, TailerEvent};
pub use model::{
    BuildPack, BuildSource, FilterReloadStatus, GearSlot, GearSlotPriority, LevelBracket,
    PassiveMilestone, PassiveTreeStep, PlayerStatus, SkillLink, SpiritGemEntry,
};
pub use neversink::{
    DeployedFilterInfo, FILTERBLADE_POE2_URL, HttpGetOutcome, NEVERSINK_CACHE_DIRNAME,
    NEVERSINK_LATEST_RELEASE_API_URL, NEVERSINK_MAX_FILTER_BYTES, NEVERSINK_MAX_METADATA_BYTES,
    NEVERSINK_REPO_URL, NEVERSINK_TAGS_API_URL, NEVERSINK_USER_AGENT, NeverSinkDeployReceipt,
    NeverSinkError, NeverSinkStrictness, NeverSinkTransport, UreqNeverSinkTransport,
    ValidatedFilterPayload, deploy_neversink_filter, deploy_neversink_filter_with,
    parse_latest_release_tag, parse_tags_fallback_tag, read_bounded_stream,
    resolve_neversink_redirect, sha256_hex, validate_deploy_directory, validate_filter_filename,
    validate_neversink_filter_bytes, validate_neversink_url, validate_release_tag,
};
pub use paths::{
    AppPaths, detect_client_log_path, detect_default_client_log_path,
    parse_steam_library_folders_vdf,
};
pub use regex_builder::{
    BuiltSlotRegex, POE2_REGEX_MAX_CHARS, RegexMatchMode, RegexValidation, SlotRegexSelection,
    base_hint_to_tokens, build_slot_regex, sanitize_literal_token, stat_phrase_to_token,
    unique_callout_to_token, validate_poe2_regex,
};
pub use session::{
    ActiveZonePrompt, BuildProgress, ClientLogWatermark, CompanionSession, GearPasteOutcome,
    ManualPassiveOverrides, SessionEffect, SessionEvent, sanitize_display_name,
};
pub use storage::{
    STATE_FILENAME, STATE_SCHEMA_VERSION, StorageError, atomic_write_with_backup, load_session,
    load_session_with_migration_flag, save_session_atomic,
};
pub use trade_search::{
    DEFAULT_TRADE2_LEAGUE, MAX_TRADE2_STATS_PER_QUERY, MappedTrade2Stat, TRADE2_SEARCH_URL_PREFIX,
    Trade2Currency, Trade2SearchPlan, Trade2Settings, Trade2Status, VERIFIED_TRADE2_LEAGUES,
    VERIFIED_TRADE2_STAT_TABLE, build_trade2_equipped_slot_search, build_trade2_slot_search,
    build_trade2_unique_search, humanize_stat_priority_label, normalize_stat_phrase,
    resolve_trade2_category, resolve_trade2_category_for_equipped_slot,
    resolve_trade2_category_from_item_class, resolve_trade2_stat_id, rfc3986_percent_encode,
};
pub use tree_diff::{
    EdgeVisualState, HIT_INDEX_CELL_SIZE, NodeVisualState, StepNodeSummary, TreeHitIndex,
    TreeStepDiff, WorldRect, branch_first_order_new_nodes, ordered_cumulative_step_nodes,
    pack_ascendancy, pack_base_class, project_step_diff, search_nodes,
    shortest_connected_path_to_node,
};
pub use tree_graph::{
    AscendancyInternalEntry, EdgeGeometry, NodeKind, PassiveTreeGraph, SwitchableOverride,
    TreeConnectivityError, TreeEdge, TreeGraphError, TreeNode, load_embedded_tree,
    warm_embedded_tree_async,
};

#![forbid(unsafe_code)]
//! Core domain crate for Nem PoE2 Companion (`Client.txt` parser, `LogTailer`,
//! pure solo-first `CompanionSession` reducer, bundled build packs, GGG `.build`
//! and PoB2 importers/exporter, 16-row Acts 1-6 permanent bonus catalog,
//! user-initiated official NeverSink PoE 2 filter quick-deploy, and atomic
//! `state.json` persistence).

pub mod affix_thresholds;
pub mod bonuses;
pub mod bundled_packs;
pub mod character_stats;
pub mod gear_paste;
pub mod gem_catalog;
pub mod importers;
pub mod log_parser;
pub mod log_tailer;
pub mod maxroll;
pub mod model;
pub mod neversink;
pub mod paths;
pub mod regex_builder;
pub mod session;
pub mod storage;
pub mod trade_search;
pub mod tree_diff;
pub mod tree_graph;

pub use affix_thresholds::{
    AffixAvailability, AffixSlotTiers, AffixStatEntry, AffixThresholdCatalog, AffixTier,
    AffixValueKind, GoodToHaveCandidate, LevelBracketTier, MAX_GOOD_TO_HAVE_CANDIDATES,
    ROLL_VALUE_SCALE, evaluate_affix, format_affix_range, format_scaled_roll,
    good_to_have_catalog_for_slot, is_min_prefill_exempt, is_percentage_trade2_stat,
    load_embedded_affix_thresholds, min_req_lvl_for_ilvl, parse_scaled_roll_input,
};
pub use bonuses::{
    ActSource, BONUS_CATALOG, BonusCatalogRow, BonusRewardSummary, CAMPAIGN_QUEST_CHOICES,
    CampaignQuestChoiceDef, CampaignQuestOptionDef, QuestStatDelta, ResistancePenaltyStage,
    bonus_by_id, bonus_for_friendly_zone_name, bonus_for_verified_zone_id, catalog_totals,
    claimed_totals_for_ids, infer_act_from_bracket, infer_live_act,
    infer_live_act_from_friendly_zone, infer_live_act_from_zone_id, is_campaign_zone_id,
    is_hideout_scene_name, is_hideout_zone_id, is_non_campaign_scene_name, parse_act_from_hint,
    quest_choice_by_id, quest_choice_option, quest_choices_totals, resolve_display_act,
};
pub use bundled_packs::{
    STARTER_BUILD_IDS, bundled_build_pack_by_id, bundled_build_packs, canonicalize_legacy_build_id,
    is_starter_build_id, map_legacy_starter_bracket_id,
};
pub use character_stats::{
    CharacterStatTally, LevelPrecedenceSource, ManualStatOffset, OfflineManualOverride,
    ResistanceFlexRanking, ResistanceKind, ResolvedLevelAndStage, class_base_attributes,
    compute_character_stat_tally, rank_resistance_flex, resolve_effective_level_and_stage,
};
pub use gear_paste::{
    ClipboardItemCategory, EquippedGearTotals, EquippedItem, EquippedSlot, EquippedSlotEvaluation,
    GearEvaluationSummary, ItemDefenseStats, ItemRarity, MAX_GEAR_PASTE_BYTES, ParsedClipboardItem,
    PasteParseResult, SlotUpgradeGrade, WeaponSet, aggregate_equipped_totals,
    aggregate_equipped_totals_for_weapon_set, evaluate_equipped_gear,
    evaluate_equipped_gear_for_weapon_set, evaluate_equipped_gear_for_weapon_set_at_level,
    is_weapon_item_class, parse_poe2_clipboard_items, resolve_target_slot,
    resolve_target_slot_in_set,
};
pub use gem_catalog::{
    GemAttribute, GemAttributeCounts, GemCatalog, GemCatalogEntry, GemFloorLookahead,
    GemFloorTotals, active_gem_stat_requirement, count_bracket_gem_attributes,
    evaluate_bracket_gem_floor, evaluate_single_gem_floor, evaluate_stage_gem_lookahead,
    gem_attribute, load_embedded_gem_catalog, lookup_gem_requirements,
};
pub use importers::{
    BuildExportReceipt, BuildImportInput, DiscoveredBuildFile, ExportError, GggBuildExport,
    ImportError, MANAGED_BY_KEY, MANAGED_BY_VALUE, MAX_GGG_BUILD_BYTES,
    MAX_POB2_COMPRESSED_XML_BYTES, MAX_POB2_DECOMPRESSED_BYTES, decode_sanitized_pob2_xml_b64_gz,
    derive_pob2_item_class, encode_sanitized_pob2_xml_b64_gz, export_ggg_build, import_build,
    partition_act_window_evenly, realistic_campaign_ascendancy_budget,
    realistic_campaign_main_passive_budget, resolve_pob2_mod_line, sanitize_pob2_xml_strip_import,
    scan_build_planner_dir, write_ggg_build_export,
};
pub use log_parser::{LogEvent, is_ignored_scene_name, parse_client_log_line};
pub use log_tailer::{DEFAULT_TAIL_POLL_INTERVAL, LogTailer, MAX_SEED_TAIL_BYTES, TailerEvent};
pub use maxroll::{
    MAXROLL_CACHE_DIRNAME, MAXROLL_DEFAULT_STATIC_DATA_HASH, MAXROLL_DEFAULT_UNIQUES_PROFILE_ID,
    MAXROLL_MAX_PROFILE_BYTES, MAXROLL_MAX_STATIC_DATA_BYTES, MAXROLL_PROFILE_TTL_SECS,
    MAXROLL_USER_AGENT, MaxrollError, MaxrollHttpResponse, MaxrollImportReceipt,
    MaxrollParsedBuild, MaxrollStaticCatalog, MaxrollStaticDataReceipt, MaxrollTransport,
    MaxrollUrlKind, UreqMaxrollTransport, build_maxroll_http_agent, extract_lexical_plain_text,
    extract_lexical_rotation_lines, extract_maxroll_guide_remix_profile,
    extract_maxroll_quest_mods, extract_validated_loot_filter_link, import_maxroll_url,
    import_maxroll_url_with, load_or_fetch_maxroll_static_data_with,
    load_or_fetch_maxroll_uniques_with, map_maxroll_class, map_maxroll_stat_id,
    normalize_and_validate_loot_filter_url, parse_cache_control_ttl_secs, parse_maxroll_guide_html,
    parse_maxroll_guide_html_with_warnings, parse_maxroll_planner_json,
    parse_maxroll_planner_json_with_warnings, parse_maxroll_planner_value,
    parse_maxroll_planner_value_with_warnings, parse_maxroll_poe2_url, validate_maxroll_fetch_url,
    validate_maxroll_source_url,
};
pub use model::{
    ArmorDefenseArchetype, AttributeChoice, BUILD_LOADOUT_FORMAT, BUILD_LOADOUT_SCHEMA_VERSION,
    BuildLoadoutEnvelope, BuildLoadoutJsonError, BuildPack, BuildSource, FilterReloadStatus,
    GearSlot, GearSlotPriority, LevelBracket, MAX_BUILD_LOADOUT_JSON_BYTES,
    PRIMARY_SKILL_UTILITY_EXCLUSIONS, PassiveJewel, PassiveMilestone, PassiveTreeStep,
    PlayerStatus, SkillLink, SpiritGemEntry, default_armor_defense_archetype_for_build,
    default_armor_defense_archetype_for_class, effective_armor_defense_archetype,
    export_build_loadout_json, is_excluded_primary_utility_skill, parse_build_loadout_json,
    primary_skill_group_index_of_stage, primary_skill_of_links, primary_skill_of_stage,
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
    ManualPassiveOverrides, SessionEffect, SessionEvent, resolve_pob2_reference_gear_for_stage,
    sanitize_display_name,
};
pub use storage::{
    STATE_BACKUP_FILENAME, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionLoadReport, StorageError,
    atomic_write_with_backup, load_session, load_session_for_startup,
    load_session_with_migration_flag, preserve_corrupt_state_file, save_session_atomic,
    save_session_atomic_with_warning,
};
pub use trade_search::{
    DEFAULT_TRADE2_LEAGUE, MAX_BUILD_PRIORITY_STATS, MAX_GOOD_TO_HAVE_STATS,
    MAX_TRADE2_STATS_PER_QUERY, MappedTrade2Stat, TRADE2_SEARCH_URL_PREFIX, Trade2AttrCaps,
    Trade2CountMatchRule, Trade2Currency, Trade2MinValue, Trade2QueryOptions, Trade2SearchPlan,
    Trade2Settings, Trade2SlotUserPrefs, Trade2Status, VERIFIED_TRADE2_LEAGUES,
    VERIFIED_TRADE2_STAT_TABLE, build_trade2_equipped_slot_search,
    build_trade2_equipped_slot_search_with_flex, build_trade2_equipped_slot_search_with_options,
    build_trade2_equipped_slot_search_with_query_options, build_trade2_slot_search,
    build_trade2_slot_search_with_flex, build_trade2_slot_search_with_options,
    build_trade2_slot_search_with_query_options, build_trade2_unique_search,
    humanize_stat_priority_label, is_generic_elemental_resistance_priority, normalize_stat_phrase,
    resolve_affix_and_gear_level, resolve_auto_count_min, resolve_req_level_max_from_effective,
    resolve_trade2_category, resolve_trade2_category_for_equipped_slot,
    resolve_trade2_category_from_item_class, resolve_trade2_stat_id, rfc3986_percent_encode,
    trade2_slot_uses_priority_stats,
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

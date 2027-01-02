use std::collections::BTreeMap;
use std::io::Write;

use base64::Engine;
use flate2::Compression;
use flate2::write::{GzEncoder, ZlibEncoder};
use nem_poe2_core::{
    BuildImportInput, CompanionSession, EquippedSlot, GearSlot, GearSlotPriority, ImportError,
    LevelBracket, MAX_BUILD_PRIORITY_STATS, MAX_POB2_COMPRESSED_XML_BYTES,
    MAX_POB2_DECOMPRESSED_BYTES, MAX_TRADE2_STATS_PER_QUERY, OfflineManualOverride, PlayerStatus,
    ResistancePenaltyStage, STATE_SCHEMA_VERSION, SessionEvent, SlotUpgradeGrade,
    Trade2CountMatchRule, Trade2MinValue, Trade2QueryOptions, Trade2Settings, Trade2SlotUserPrefs,
    build_trade2_equipped_slot_search_with_query_options,
    build_trade2_slot_search_with_query_options, bundled_build_pack_by_id,
    decode_sanitized_pob2_xml_b64_gz, encode_sanitized_pob2_xml_b64_gz, export_build_loadout_json,
    import_build, load_session, parse_build_loadout_json, parse_poe2_clipboard_items,
    resolve_auto_count_min, sanitize_pob2_xml_strip_import, save_session_atomic,
};

fn encode_pob2_share(xml: &str) -> String {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).unwrap();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(enc.finish().unwrap())
}

fn raw_gzip_b64(bytes: &[u8]) -> String {
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(bytes).unwrap();
    base64::engine::general_purpose::STANDARD.encode(enc.finish().unwrap())
}

#[test]
fn trade2_min_value_serializes_clean_integers_and_decimals() {
    assert_eq!(
        serde_json::to_string(&Trade2MinValue::from_x100(1500)).unwrap(),
        r#"{"min":15}"#
    );
    assert_eq!(
        serde_json::to_string(&Trade2MinValue::from_x100(2910)).unwrap(),
        r#"{"min":29.1}"#
    );
    assert_eq!(
        serde_json::to_string(&Trade2MinValue::from_x100(35)).unwrap(),
        r#"{"min":0.35}"#
    );
}

#[test]
fn trade2_hard_6_plus_6_partition_mixed_mins_count_clamping_and_show_all() {
    let default_opts = Trade2QueryOptions::default();
    assert!(!default_opts.level_gate_disabled);
    assert_eq!(default_opts.count_match_rule, Trade2CountMatchRule::Auto);

    // Real-fixture check: bundled eclipse_blade_assassin Rings entry carries > 6 ranked_stats.
    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    let ring_stage = assassin
        .brackets
        .iter()
        .find(|b| {
            b.gear_priorities
                .iter()
                .any(|g| g.slot == GearSlot::Rings && g.ranked_stats.len() > 6)
        })
        .expect("bundled assassin has a Rings priority with > 6 ranked_stats");
    let ring_gp = ring_stage
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Rings)
        .unwrap();
    assert!(ring_gp.ranked_stats.len() > MAX_BUILD_PRIORITY_STATS);

    let settings = Trade2Settings::default();
    let status = PlayerStatus {
        level: 65,
        ..PlayerStatus::new()
    };
    let ring_plan = build_trade2_slot_search_with_query_options(
        ring_gp,
        ring_stage,
        &status,
        &settings,
        Trade2QueryOptions::default(),
    );
    assert!(ring_plan.mapped_stats.len() <= MAX_BUILD_PRIORITY_STATS);

    // Synthetic 8 priorities + 8 Good-to-Haves on Boots at Lv 45 -> strictly 6 + 6 = 12 max!
    let gp = GearSlotPriority {
        slot: GearSlot::Boots,
        recommended_base: Some("Embossed Boots".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "#% increased Movement Speed".to_string(),
            "# to maximum Life".to_string(),
            "#% increased Evasion Rating (local)".to_string(),
            "#% to Fire Resistance".to_string(),
            "#% to Cold Resistance".to_string(),
            "#% to Chaos Resistance".to_string(),
            "# to Dexterity".to_string(), // #7 -> dropped by 6-priority cap
            "# to Strength".to_string(),  // #8 -> dropped by 6-priority cap
        ],
        leveling_unique: None,
    };
    let bracket = LevelBracket {
        id: "act3_boots".to_string(),
        min_level: 33,
        max_level: 45,
        act_hint: "Act 3".to_string(),
        skill_links: vec![],
        spirit_gems: vec![],
        passive_priority: vec![],
        vendor_regex: String::new(),
        weapon_bases: vec![],
        gear_stats: vec![],
        notes: String::new(),
        gear_priorities: vec![gp.clone()],
        spirit_gem_entries: vec![],
        passive_node_ids: vec![],
        pob2_reference_gear: BTreeMap::new(),
        stage_sections: BTreeMap::new(),
        pob2_spec_ordinal: None,
        pob2_skill_set_id: None,
    };
    let mut overrides = BTreeMap::new();
    // Explicit override to Any for Life, explicit decimal override for Dexterity.
    overrides.insert("pseudo.pseudo_total_life".to_string(), None);
    overrides.insert("pseudo.pseudo_total_dexterity".to_string(), Some(1250));

    let opts = Trade2QueryOptions {
        stat_min_overrides: overrides,
        extra_good_to_have_stats: vec![
            "# to Dexterity".to_string(),
            "# to Strength".to_string(),
            "# to Intelligence".to_string(),
            "#% to Lightning Resistance".to_string(),
            "#% increased Rarity of Items found".to_string(),
            "# to maximum Mana".to_string(),
            "# to Evasion Rating (local)".to_string(), // #7 GTH -> dropped by 6-GTH cap
        ],
        ..Default::default()
    };
    let status45 = PlayerStatus {
        level: 45,
        ..PlayerStatus::new()
    };
    let plan =
        build_trade2_slot_search_with_query_options(&gp, &bracket, &status45, &settings, opts);
    assert_eq!(plan.mapped_stats.len(), MAX_TRADE2_STATS_PER_QUERY);
    let parsed: serde_json::Value = serde_json::from_str(&plan.payload_json).unwrap();
    let group = &parsed["query"]["stats"][0];
    assert_eq!(group["type"], "count");
    assert_eq!(
        group["value"]["min"],
        resolve_auto_count_min(12, 45).unwrap()
    );
    let filters = group["filters"].as_array().unwrap();
    assert_eq!(filters.len(), 12);

    // Boots pure % EV at Lv 45 must emit {"min":55}, MS {"min":25}, Life omitted (override None),
    // Fire/Cold/Chaos/Lightning Res omitted (strictly exempt), Dexterity {"min":12.5}.
    let find_filter = |id: &str| {
        filters
            .iter()
            .find(|f| f["id"] == id)
            .unwrap_or_else(|| panic!("missing filter {id}"))
    };
    assert_eq!(find_filter("explicit.stat_124859000")["value"]["min"], 55);
    assert_eq!(
        find_filter("pseudo.pseudo_increased_movement_speed")["value"]["min"],
        25
    );
    assert!(
        find_filter("pseudo.pseudo_total_life")
            .get("value")
            .is_none()
    );
    assert!(
        find_filter("pseudo.pseudo_total_fire_resistance")
            .get("value")
            .is_none()
    );
    assert!(
        find_filter("pseudo.pseudo_total_chaos_resistance")
            .get("value")
            .is_none()
    );
    assert_eq!(
        find_filter("pseudo.pseudo_total_dexterity")["value"]["min"],
        12.5
    );

    // Level Gate ON at Lv 10 on Amulet with Spirit (Requires Lv 12) + AtLeast(99) clamps to 1..=N!
    let amulet_gp = GearSlotPriority {
        slot: GearSlot::Amulet,
        recommended_base: Some("Jade Amulet".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "# to maximum Life".to_string(),
            "# to Spirit".to_string(), // locked at Lv 10 (Requires Lv 12)
        ],
        leveling_unique: None,
    };
    let status10 = PlayerStatus {
        level: 10,
        ..PlayerStatus::new()
    };
    let gated_plan = build_trade2_slot_search_with_query_options(
        &amulet_gp,
        &bracket,
        &status10,
        &settings,
        Trade2QueryOptions {
            count_match_rule: Trade2CountMatchRule::AtLeast(99),
            ..Default::default()
        },
    );
    assert_eq!(gated_plan.req_level_max, Some(10));
    assert_eq!(gated_plan.mapped_stats.len(), 1);
    assert_eq!(gated_plan.level_locked_stats.len(), 1);
    assert_eq!(gated_plan.count_min, Some(1)); // clamped from 99 -> 1!

    // Show All (`level_gate_disabled = true`) omits req_filters.lvl.max AND includes locked Spirit!
    let show_all_plan = build_trade2_slot_search_with_query_options(
        &amulet_gp,
        &bracket,
        &status10,
        &settings,
        Trade2QueryOptions {
            level_gate_disabled: true,
            count_match_rule: Trade2CountMatchRule::StrictAnd,
            ..Default::default()
        },
    );
    assert_eq!(show_all_plan.req_level_max, None);
    assert_eq!(show_all_plan.mapped_stats.len(), 2);
    let show_all_json: serde_json::Value =
        serde_json::from_str(&show_all_plan.payload_json).unwrap();
    assert!(
        show_all_json
            .pointer("/query/filters/req_filters")
            .is_none()
    );
    assert_eq!(show_all_json["query"]["stats"][0]["type"], "and");
    assert!(show_all_json["query"]["stats"][0].get("value").is_none());
}

#[test]
fn bracketless_legacy_trade2_calls_clamp_levels_per_rev4_f1() {
    let settings = Trade2Settings::default();

    // status.level == 1, bracket == None -> req_level_max = None, affix_eval_level = 100.
    let s1 = PlayerStatus {
        level: 1,
        ..PlayerStatus::new()
    };
    let p1 = build_trade2_equipped_slot_search_with_query_options(
        EquippedSlot::Boots,
        None,
        None,
        &s1,
        &settings,
        Trade2QueryOptions::default(),
    );
    assert_eq!(p1.req_level_max, None);
    assert_eq!(p1.affix_eval_level, 100);

    // status.level == 24, bracket == None -> req_level_max = Some(24), affix_eval_level = 24.
    let s24 = PlayerStatus {
        level: 24,
        ..PlayerStatus::new()
    };
    let p24 = build_trade2_equipped_slot_search_with_query_options(
        EquippedSlot::Boots,
        None,
        None,
        &s24,
        &settings,
        Trade2QueryOptions::default(),
    );
    assert_eq!(p24.req_level_max, Some(24));
    assert_eq!(p24.affix_eval_level, 24);

    // status.level == 101, bracket == None -> clamps to 100 for both outputs!
    let s101 = PlayerStatus {
        level: 101,
        ..PlayerStatus::new()
    };
    let p101 = build_trade2_equipped_slot_search_with_query_options(
        EquippedSlot::Boots,
        None,
        None,
        &s101,
        &settings,
        Trade2QueryOptions::default(),
    );
    assert_eq!(p101.req_level_max, Some(100));
    assert_eq!(p101.affix_eval_level, 100);
}

#[test]
fn offline_manual_lv1_on_high_min_level_bracket_evaluates_gear_at_lv1() {
    let mut session = CompanionSession::new();
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    // Set OfflineManual Lv 1 override while selecting Act 3 (Lv 33-45) bracket.
    session.offline_overrides.insert(
        "ice_shot_deadeye".to_string(),
        OfflineManualOverride {
            level: 1,
            stage: ResistancePenaltyStage::Act(1),
        },
    );

    // Paste a Lv 1 boots item with 2 matched stats. At Lv 33 it would be severely outdated
    // (gap = 32 >= 16 -> UpgradePriority), whereas at OfflineManual Lv 1 (gap = 0) it is Strong/Keep!
    let boots_raw = "Item Class: Boots\nRarity: Rare\nStarter Treads\nRawhide Boots\n--------\nRequires: Level 1\n--------\nItem Level: 2\n--------\n10% increased Movement Speed\n+18 to maximum Life\n+12% to Fire Resistance\n";
    let parsed = parse_poe2_clipboard_items(boots_raw);
    assert_eq!(parsed.items.len(), 1);
    assert_eq!(
        parsed.items[0].raw_clipboard_text.as_deref(),
        Some(boots_raw.trim_end())
    );
    let item = parsed.items[0]
        .clone()
        .into_equipped(EquippedSlot::Boots, 100);
    assert!(item.raw_clipboard_text.is_some());
    session
        .equipped_gear
        .entry("ice_shot_deadeye".to_string())
        .or_default()
        .insert(EquippedSlot::Boots, item);

    // Bracket index 3 is Act 3 (min_level = 33 > 1).
    let act3_idx = 3;
    assert!(session.active_build().unwrap().brackets[act3_idx].min_level > 1);
    let eval = session.evaluate_active_equipped_gear(Some(act3_idx));
    let boots_eval = eval
        .evaluations
        .iter()
        .find(|e| e.slot == EquippedSlot::Boots)
        .expect("boots evaluated");
    assert_ne!(
        boots_eval.grade,
        SlotUpgradeGrade::UpgradePriority,
        "OfflineManual Lv 1 must evaluate gear at Lv 1 instead of bracket.min_level (33): {:?}",
        boots_eval
    );
}

#[test]
fn pob2_raw_spec_ordinal_tracks_empty_spec_1_and_usable_idless_spec_2() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="40" className="Ranger" ascendClassName="Deadeye"/>
  <Import lastAccountHash="PRIVATE_ACCOUNT_HASH_123" lastCharacterHash="PRIVATE_CHAR_HASH_456" importLink="https://poe.ninja/secret"/>
  <Tree activeSpec="2">
    <Spec/>
    <Spec treeVersion="1_0" nodes="50459,23738"/>
    <Spec title="Titled Empty Note"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 2">
      <Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
</PathOfBuilding2>"#;

    let code = encode_pob2_share(xml);
    let pack = import_build(BuildImportInput::Pob2ShareCode(&code)).expect("import PoB2");

    // Empty untitled <Spec/> at ordinal 1 was skipped; usable id-less <Spec> at ordinal 2
    // MUST record pob2_spec_ordinal == Some(2) (`Rev4-F3` / `IN2`).
    assert_eq!(pack.brackets[0].pob2_spec_ordinal, Some(2));
    assert_eq!(pack.brackets[0].pob2_skill_set_id, Some(1));
    assert_eq!(pack.brackets[0].passive_node_ids, vec![50459, 23738]);
    // Titled nodeless <Spec title="Titled Empty Note"/> is still retained (`:4181-4186`).
    assert_eq!(pack.tree_steps.len(), 2);
    assert_eq!(pack.tree_steps[1].label, "Titled Empty Note");

    // `<Import>` element MUST be stripped before storage in raw_pob2_xml_b64_gz (`F13`).
    let b64_gz = pack
        .raw_pob2_xml_b64_gz
        .as_deref()
        .expect("raw_pob2_xml_b64_gz persisted");
    let decoded_xml = decode_sanitized_pob2_xml_b64_gz(b64_gz).expect("decode sanitized XML");
    assert!(!decoded_xml.contains("PRIVATE_ACCOUNT_HASH_123"));
    assert!(!decoded_xml.contains("PRIVATE_CHAR_HASH_456"));
    assert!(!decoded_xml.contains("<Import"));
    assert!(decoded_xml.contains("50459,23738"));

    // Out-of-range activeSpec="99" preserves compatibility fallback (`:3564-3574`).
    let oob_xml = xml.replace(r#"activeSpec="2""#, r#"activeSpec="99""#);
    let oob_pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_share(
        &oob_xml,
    )))
    .expect("oob activeSpec falls back safely");
    assert_eq!(oob_pack.brackets[0].pob2_spec_ordinal, Some(3));
}

#[test]
fn persistence_bracket_id_stability_v057_load_and_f13_security_caps() {
    let temp = tempfile::tempdir().expect("tempdir");

    // 1. Trade2 preferences keyed by stable bracket.id survive stage reorder and STATE_SCHEMA_VERSION=1 round-trip.
    let mut session = CompanionSession::new();
    let build_id = "ice_shot_deadeye".to_string();
    let act2_id = session
        .builds
        .iter()
        .find(|b| b.id == build_id)
        .unwrap()
        .brackets[1]
        .id
        .clone();

    let mut min_overrides = BTreeMap::new();
    min_overrides.insert("pseudo.pseudo_total_life".to_string(), Some(3500));
    let prefs = Trade2SlotUserPrefs {
        selected_priority_indices: Some(vec![0, 1, 2, 5]),
        level_gate_disabled: true,
        count_match_rule: Trade2CountMatchRule::AtLeast(3),
        min_overrides_x100: min_overrides,
        selected_good_to_haves: vec!["# to Dexterity".to_string()],
    };
    *session.trade2_slot_prefs_mut(&build_id, &act2_id, EquippedSlot::Boots) = prefs.clone();
    session.set_rotations_strip_collapsed(&build_id, true);

    // Reorder brackets (move Act 2 from idx 1 to idx 0) and save/load: bracket.id lookup stays intact!
    session
        .builds
        .iter_mut()
        .find(|b| b.id == build_id)
        .unwrap()
        .brackets
        .swap(0, 1);
    save_session_atomic(temp.path(), &session).expect("save session");
    let loaded = load_session(temp.path()).expect("load session").unwrap();
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(
        loaded.trade2_slot_prefs(&build_id, &act2_id, EquippedSlot::Boots),
        Some(&prefs)
    );
    assert!(loaded.is_rotations_strip_collapsed(&build_id));

    // 2. Lossless load of a v0.5.7 state.json lacking trade2_slot_preferences / rotations_strip_collapsed_by_build.
    let v057_dir = tempfile::tempdir().expect("v057 dir");
    let raw_json = serde_json::to_string(&CompanionSession::new()).unwrap();
    assert!(!raw_json.contains("trade2_slot_preferences"));
    assert!(!raw_json.contains("rotations_strip_collapsed_by_build"));
    std::fs::write(v057_dir.path().join("state.json"), &raw_json).unwrap();
    let v057_loaded = load_session(v057_dir.path()).unwrap().unwrap();
    assert!(v057_loaded.trade2_slot_preferences.is_empty());
    assert!(!v057_loaded.is_rotations_strip_collapsed(&build_id));

    // 3. BuildLoadoutEnvelope export defensively strips `<Import>` even if unsanitized XML was injected!
    let mut pack = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let dirty_xml = r#"<PathOfBuilding2><Import lastAccountHash="LEAK_TEST"><Child/></Import><Build level="50"/></PathOfBuilding2>"#;
    pack.raw_pob2_xml_b64_gz = Some(raw_gzip_b64(dirty_xml.as_bytes()));
    let exported = export_build_loadout_json(&pack, 12345).expect("export strips Import");
    let parsed_env = parse_build_loadout_json(exported.as_bytes()).expect("round-trip envelope");
    let round_xml =
        decode_sanitized_pob2_xml_b64_gz(parsed_env.pack.raw_pob2_xml_b64_gz.as_deref().unwrap())
            .expect("decode round-trip xml");
    assert!(!round_xml.contains("LEAK_TEST"));
    assert!(!round_xml.contains("<Import"));

    // 4. Reject Event::DocType on every path.
    let doctype_xml = r#"<!DOCTYPE foo [<!ENTITY xxe "boom">]><PathOfBuilding2/>"#;
    assert!(matches!(
        sanitize_pob2_xml_strip_import(doctype_xml),
        Err(ImportError::ForbiddenXmlEntity)
    ));
    let doctype_b64 = raw_gzip_b64(doctype_xml.as_bytes());
    assert!(matches!(
        decode_sanitized_pob2_xml_b64_gz(&doctype_b64),
        Err(ImportError::ForbiddenXmlEntity)
    ));

    // 5. Reject > 4 MiB decompressed payload (gzip bomb: 4.5 MiB spaces compresses to ~5 KiB!).
    let bomb = format!(
        "<PathOfBuilding2>{}</PathOfBuilding2>",
        " ".repeat(MAX_POB2_DECOMPRESSED_BYTES + 1024)
    );
    let bomb_b64 = raw_gzip_b64(bomb.as_bytes());
    assert!(matches!(
        decode_sanitized_pob2_xml_b64_gz(&bomb_b64),
        Err(ImportError::DecompressedPayloadTooLarge)
    ));
    // Also rejected inside state.json load!
    let mut bad_session = CompanionSession::new();
    bad_session.builds[0].raw_pob2_xml_b64_gz = Some(bomb_b64.clone());
    let bad_dir = tempfile::tempdir().expect("bad dir");
    std::fs::write(
        bad_dir.path().join("state.json"),
        serde_json::to_string(&bad_session).unwrap(),
    )
    .unwrap();
    assert!(load_session(bad_dir.path()).is_err());

    // 6. Reject > 512 KiB compressed payload.
    let huge_compressed = vec![0xA5u8; MAX_POB2_COMPRESSED_XML_BYTES + 1024];
    let huge_b64 = base64::engine::general_purpose::STANDARD.encode(&huge_compressed);
    assert!(matches!(
        decode_sanitized_pob2_xml_b64_gz(&huge_b64),
        Err(ImportError::CompressedPayloadTooLarge)
    ));

    // Valid small XML encodes & decodes cleanly.
    let ok_b64 = encode_sanitized_pob2_xml_b64_gz(
        "<PathOfBuilding2><Build level=\"20\"/></PathOfBuilding2>",
    )
    .unwrap();
    assert!(
        decode_sanitized_pob2_xml_b64_gz(&ok_b64)
            .unwrap()
            .contains("level=\"20\"")
    );
}

#[test]
fn b3_deleting_build_prunes_trade2_slot_prefs_and_rotations_collapse_state() {
    let mut session = CompanionSession::new();
    let victim_id = "ice_shot_deadeye".to_string();
    let sibling_id = "eclipse_blade_assassin".to_string();
    let victim_bracket_id = session
        .builds
        .iter()
        .find(|b| b.id == victim_id)
        .expect("victim starter")
        .brackets[0]
        .id
        .clone();
    let sibling_bracket_id = session
        .builds
        .iter()
        .find(|b| b.id == sibling_id)
        .expect("sibling starter")
        .brackets[0]
        .id
        .clone();

    // Populate custom Trade2 slot preferences and collapsed rotations strip on both builds.
    let victim_prefs =
        session.trade2_slot_prefs_mut(&victim_id, &victim_bracket_id, EquippedSlot::Amulet);
    victim_prefs.selected_priority_indices = Some(vec![0, 2]);
    victim_prefs.selected_good_to_haves = vec!["# to maximum Mana".to_string()];
    victim_prefs.level_gate_disabled = true;
    victim_prefs.count_match_rule = Trade2CountMatchRule::StrictAnd;
    victim_prefs
        .min_overrides_x100
        .insert("explicit.stat_3981240776".to_string(), Some(3500));
    session.set_rotations_strip_collapsed(&victim_id, true);

    let sibling_prefs =
        session.trade2_slot_prefs_mut(&sibling_id, &sibling_bracket_id, EquippedSlot::Boots);
    sibling_prefs.level_gate_disabled = true;
    session.set_rotations_strip_collapsed(&sibling_id, true);

    assert!(session.trade2_slot_preferences.contains_key(&victim_id));
    assert!(session.is_rotations_strip_collapsed(&victim_id));

    // Delete victim build -> must prune BOTH maps for victim while preserving sibling.
    let _ = session.apply(SessionEvent::DeleteBuildPack {
        build_id: victim_id.clone(),
    });
    assert!(
        !session.trade2_slot_preferences.contains_key(&victim_id),
        "B3: deleting build must prune trade2_slot_preferences for deleted build_id"
    );
    assert!(
        !session
            .rotations_strip_collapsed_by_build
            .contains_key(&victim_id),
        "B3: deleting build must prune rotations_strip_collapsed_by_build for deleted build_id"
    );
    assert!(
        session.trade2_slot_preferences.contains_key(&sibling_id),
        "B3: sibling build trade2_slot_preferences must not be affected"
    );
    assert!(
        session.is_rotations_strip_collapsed(&sibling_id),
        "B3: sibling build rotations collapse state must not be affected"
    );

    // Re-importing / restoring the exact same build ID starts clean with defaults!
    let _ = session.apply(SessionEvent::RestoreStarterBuilds);
    assert!(
        session
            .trade2_slot_prefs(&victim_id, &victim_bracket_id, EquippedSlot::Amulet)
            .is_none(),
        "B3: restored/re-imported build must start with clean default Trade2 slot prefs"
    );
    assert!(
        !session.is_rotations_strip_collapsed(&victim_id),
        "B3: restored/re-imported build must start with expanded rotations strip"
    );
}

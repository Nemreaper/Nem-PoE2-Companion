use std::fs;
use std::io::Write;

use base64::Engine;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{
    BONUS_CATALOG, BonusSyncDelta, BuildImportInput, BuildSource, CompanionSession, ExportError,
    ImportError, LanDeltaPayload, LogEvent, MANAGED_BY_KEY, MANAGED_BY_VALUE, MAX_GGG_BUILD_BYTES,
    MAX_POB2_DECOMPRESSED_BYTES, PlayerSlot, SessionEffect, SessionEvent, bonus_by_id,
    bonus_for_friendly_zone_name, bonus_for_verified_zone_id, catalog_totals, claimed_totals,
    export_ggg_build, import_build, write_ggg_build_export,
};
use serde_json::Value;
use tempfile::TempDir;

const MAXROLL_ASSASSIN_BUILD_FIXTURE: &str = include_str!("fixtures/maxroll_poe2_assassin.build");
const GGG_TITAN_OFFICIAL_FIXTURE: &str = include_str!("fixtures/ggg_poe2_titan_official.build");
const POB2_V025_DEADEYE_FIXTURE: &str = include_str!("fixtures/pob2_v025_deadeye.txt");

#[test]
fn ggg_build_fixture_imports_real_schema_honors_level_intervals_and_round_trips_with_managed_by() {
    let pack = import_build(BuildImportInput::GggBuildJson(
        MAXROLL_ASSASSIN_BUILD_FIXTURE,
    ))
    .expect("import maxroll real-schema .build fixture");

    assert_eq!(pack.source, BuildSource::GggBuildJson);
    assert_eq!(pack.name, "Eclipse Blade of Night Assassin (Maxroll 1.0)");
    assert_eq!(pack.author, "milkybk_");
    // Shadow1 internal GGG ascendancy ID must resolve cleanly to Shadow + Assassin.
    assert!(pack.accepts_class("Shadow"));
    assert!(pack.accepts_class("Assassin"));
    assert!(pack.raw_ggg_doc.is_some());

    // Distinct level_interval ranges [1, 20] and [21, 65] map into 2 ordered brackets.
    assert_eq!(pack.brackets.len(), 2);
    let early = pack.bracket_for_level(10).expect("early bracket");
    let mid = pack.bracket_for_level(40).expect("mid bracket");
    assert_eq!((early.min_level, early.max_level), (1, 20));
    assert_eq!((mid.min_level, mid.max_level), (21, 65));

    // Early bracket gets Viper Strike + universal Assassin's Mark with live PoE 2 1.0 gem names (F1).
    assert!(
        early
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Viper Strike"
                && s.support_gems == vec!["Rapid Attacks I", "Close Combat I"])
    );
    assert!(early.skill_links.iter().any(|s| {
        s.primary_gem == "Assassins Mark" && s.support_gems == vec!["Prolonged Duration I"]
    }));

    // Mid bracket gets Eclipse Blade of Night with all 4 support_skills renamed to 1.0 display names.
    let eclipse = mid
        .skill_links
        .iter()
        .find(|s| s.primary_gem == "Eclipse Blade of Night")
        .expect("mid bracket must contain Eclipse Blade of Night");
    assert_eq!(
        eclipse.support_gems,
        vec![
            "Rapid Attacks I",
            "Close Combat I",
            "Critical Damage",
            "Heft"
        ]
    );

    // Non-zero parsed passives (both string/numeric IDs and object entries with additional_text).
    assert!(!early.passive_priority.is_empty());
    assert!(!mid.passive_priority.is_empty());
    assert!(
        early
            .passive_priority
            .iter()
            .any(|m| m.passive_ids.contains(&10101) && m.passive_ids.contains(&10102))
    );
    assert!(
        early
            .passive_priority
            .iter()
            .any(|m| m.passive_ids.contains(&10201) && m.label.contains("[WS1]"))
    );
    assert!(
        mid.passive_priority
            .iter()
            .any(|m| m.passive_ids.contains(&10301))
    );

    // Non-zero parsed array inventory_slots keyed by inventory_id (weapons + gear rows).
    assert!(!early.weapon_bases.is_empty());
    assert!(!early.gear_stats.is_empty());
    assert!(!mid.weapon_bases.is_empty());
    assert!(
        mid.gear_stats
            .iter()
            .any(|g| g.contains("Kalandra's Touch"))
    );
    assert!(mid.gear_stats.iter().any(|g| g.contains("Movement Speed")));

    // Zero raw Metadata/Items/... leaks anywhere across all brackets.
    for bracket in &pack.brackets {
        for skill in &bracket.skill_links {
            assert!(!skill.primary_gem.contains("Metadata/"));
            assert!(!skill.primary_gem.contains("SkillGem"));
            for sup in &skill.support_gems {
                assert!(!sup.contains("Metadata/"));
                assert!(!sup.contains("SupportGem"));
            }
        }
        for g in &bracket.gear_stats {
            assert!(!g.contains("Metadata/"));
        }
    }

    // Pure export injects managed_by and preserves all unknown fields verbatim.
    let exported = export_ggg_build(&pack).expect("pure export");
    assert!(exported.filename.starts_with("Nem-"));
    assert!(exported.filename.ends_with(".build"));

    let exported_doc: Value = serde_json::from_str(&exported.content).expect("valid JSON");
    assert_eq!(
        exported_doc.get(MANAGED_BY_KEY).and_then(Value::as_str),
        Some(MANAGED_BY_VALUE)
    );
    assert_eq!(
        exported_doc["maxroll_planner_meta"]["preserve_unknown_numeric_flag"].as_u64(),
        Some(42)
    );
    assert_eq!(
        exported_doc["skills"][1]["id"].as_str(),
        Some("Metadata/Items/Gems/SkillGemEclipseBladeOfNight")
    );
    assert_eq!(exported_doc["passives"][0].as_str(), Some("10101"));
}

#[test]
fn ggg_official_titan_fixture_and_all_internal_ascendancy_ids_parse_cleanly() {
    let titan = import_build(BuildImportInput::GggBuildJson(GGG_TITAN_OFFICIAL_FIXTURE))
        .expect("import official Titan .build fixture");

    assert!(titan.accepts_class("Warrior"));
    assert!(titan.accepts_class("Titan"));

    let bracket = &titan.brackets[0];
    assert_eq!(bracket.skill_links.len(), 1);
    assert_eq!(bracket.skill_links[0].primary_gem, "Earthquake");
    assert_eq!(
        bracket.skill_links[0].support_gems,
        vec!["Fast Forward", "Brutality I"]
    );
    assert!(!bracket.passive_priority.is_empty());
    assert!(
        bracket
            .passive_priority
            .iter()
            .any(|p| p.label.contains("Heavy Stun"))
    );
    assert!(!bracket.weapon_bases.is_empty());
    assert!(bracket.gear_stats.len() >= 2);

    // Verify GGG internal ascendancy IDs across PoE 2 1.0 classes (derived from pinned tree.json, V2-F8).
    for (internal_id, expected_base, expected_asc) in [
        ("Warrior1", "Warrior", "Titan"),
        ("Warrior2", "Warrior", "Warbringer"),
        ("Warrior3", "Warrior", "Smith of Kitava"),
        ("Duelist1", "Duelist", "Master at Arms"),
        ("Duelist2", "Duelist", "Knight"),
        ("Ranger1", "Ranger", "Deadeye"),
        ("Ranger2", "Ranger", "Pathfinder"),
        ("Ranger3", "Ranger", "Pathfinder"),
        ("Shadow1", "Shadow", "Assassin"),
        ("Shadow2", "Shadow", "Infiltrator"),
        ("Huntress1", "Huntress", "Amazon"),
        ("Huntress2", "Huntress", "Spirit Walker"),
        ("Huntress3", "Huntress", "Ritualist"),
        ("Witch1", "Witch", "Infernalist"),
        ("Witch2", "Witch", "Blood Mage"),
        ("Witch3", "Witch", "Lich"),
        ("Witch3b", "Witch", "Abyssal Lich"),
        ("Sorceress1", "Sorceress", "Stormweaver"),
        ("Sorceress2", "Sorceress", "Chronomancer"),
        ("Sorceress3", "Sorceress", "Disciple of Varashta"),
        ("Mercenary1", "Mercenary", "Tactician"),
        ("Mercenary2", "Mercenary", "Witchhunter"),
        ("Mercenary3", "Mercenary", "Gemling Legionnaire"),
        ("Monk1", "Monk", "Martial Artist"),
        ("Monk2", "Monk", "Invoker"),
        ("Monk3", "Monk", "Acolyte of Chayula"),
        ("Druid1", "Druid", "Oracle"),
        ("Druid2", "Druid", "Shaman"),
    ] {
        let doc = format!(
            r#"{{"name":"Test {internal_id}","ascendancy":"{internal_id}","passives":["strength1"],"skills":["Metadata/Items/Gems/SkillGemEarthquake"]}}"#
        );
        let pack = import_build(BuildImportInput::GggBuildJson(&doc))
            .unwrap_or_else(|e| panic!("failed importing {internal_id}: {e}"));
        assert!(
            pack.accepts_class(expected_base),
            "{internal_id} should accept base class {expected_base} (got {:?})",
            pack.accepted_class_names
        );
        assert!(
            pack.accepts_class(expected_asc),
            "{internal_id} should accept ascendancy {expected_asc} (got {:?})",
            pack.accepted_class_names
        );
    }
}

#[test]
fn ggg_build_rejects_over_2mib_and_bundled_pack_refuses_export() {
    let oversized = " ".repeat(MAX_GGG_BUILD_BYTES + 1);
    let err = import_build(BuildImportInput::GggBuildJson(&oversized)).unwrap_err();
    assert!(matches!(err, ImportError::PayloadTooLarge { .. }));

    let bundled =
        import_build(BuildImportInput::BundledPreset("david_assassin")).expect("bundled preset");
    assert!(bundled.raw_ggg_doc.is_none());
    let export_err = export_ggg_build(&bundled).unwrap_err();
    assert!(matches!(export_err, ExportError::RequiresImportedGggSource));
}

#[test]
fn write_ggg_build_export_enforces_ownership_creates_bak_and_rejects_unmanaged_files() {
    let dir = TempDir::new().expect("tempdir");
    let poe2_user_dir = dir.path().join("Path of Exile 2");

    let pack = import_build(BuildImportInput::GggBuildJson(
        MAXROLL_ASSASSIN_BUILD_FIXTURE,
    ))
    .unwrap();
    let exported = export_ggg_build(&pack).unwrap();

    // Pre-create an UNMANAGED file at the exact target path (missing managed_by).
    let planner_dir = poe2_user_dir.join("BuildPlanner");
    fs::create_dir_all(&planner_dir).unwrap();
    let target = planner_dir.join(&exported.filename);
    let original_unmanaged = r#"{"name": "User Personal Build", "passives": [1, 2, 3]}"#;
    fs::write(&target, original_unmanaged).unwrap();

    let err = write_ggg_build_export(&poe2_user_dir, &exported).unwrap_err();
    assert!(matches!(err, ExportError::UnmanagedExistingFile(_)));
    // Unmanaged file must remain untouched.
    assert_eq!(fs::read_to_string(&target).unwrap(), original_unmanaged);

    // Now remove unmanaged file, write fresh managed file, then overwrite it to confirm .bak creation.
    fs::remove_file(&target).unwrap();
    let first_receipt = write_ggg_build_export(&poe2_user_dir, &exported).unwrap();
    assert_eq!(first_receipt.target_path, target);
    assert!(first_receipt.backup_path.is_none());

    let mut edited_pack = pack.clone();
    edited_pack.author = "milkybk_edited".to_string();
    let exported_v2 = export_ggg_build(&edited_pack).unwrap();
    let second_receipt = write_ggg_build_export(&poe2_user_dir, &exported_v2).unwrap();
    let bak_path = second_receipt
        .backup_path
        .expect("second write must create .bak");
    assert!(bak_path.is_file());
    assert!(
        fs::read_to_string(&bak_path)
            .unwrap()
            .contains("\"author\": \"milkybk_\"")
    );
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("\"author\": \"milkybk_edited\"")
    );
}

#[test]
fn pob2_v025_fixture_imports_cleanly_and_zlib_bomb_over_4mib_is_rejected() {
    let pack = import_build(BuildImportInput::Pob2ShareCode(POB2_V025_DEADEYE_FIXTURE))
        .expect("import PoB2 v0.25.0 fixture");

    assert_eq!(pack.source, BuildSource::Pob2ShareCode);
    assert!(pack.raw_ggg_doc.is_none());
    assert!(pack.accepts_class("Ranger"));
    assert!(pack.accepts_class("Deadeye"));

    let bracket = &pack.brackets[0];
    assert_eq!(bracket.skill_links.len(), 2);
    assert_eq!(bracket.skill_links[0].primary_gem, "Ice Shot");
    // Disabled gem must be excluded.
    assert_eq!(
        bracket.skill_links[0].support_gems,
        vec!["Martial Tempo", "Cold Infusion", "Primal Armament"]
    );
    assert_eq!(bracket.skill_links[1].primary_gem, "Freezing Salvo");
    assert_eq!(
        bracket.passive_priority[0].passive_ids,
        vec![30101, 30102, 30201, 30301, 30401, 30501]
    );
    assert!(bracket.notes.contains("Ice Shot Arrow Deadeye"));

    // Construct a > 4 MiB highly compressible zlib bomb (tiny compressed size,
    // > 4 MiB actual decompressed bytes).
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    let zeros = vec![b'A'; 64 * 1024];
    let chunks = (MAX_POB2_DECOMPRESSED_BYTES / zeros.len()) + 2;
    for _ in 0..chunks {
        encoder.write_all(&zeros).unwrap();
    }
    let compressed_bomb = encoder.finish().unwrap();
    assert!(
        compressed_bomb.len() < 64 * 1024,
        "bomb should compress very small"
    );
    let bomb_code = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&compressed_bomb);

    let err = import_build(BuildImportInput::Pob2ShareCode(&bomb_code)).unwrap_err();
    assert!(matches!(err, ImportError::DecompressedPayloadTooLarge));
}

#[test]
fn bonus_catalog_has_exact_16_rows_kpi_sums_verified_ids_and_non_prompting_aggregates() {
    assert_eq!(BONUS_CATALOG.len(), 16);

    let totals = catalog_totals();
    assert_eq!(totals.weapon_set_passives, 24);
    assert_eq!(totals.max_spirit, 100);
    assert_eq!(totals.cold_res, 10);
    assert_eq!(totals.lightning_res, 10);
    assert_eq!(totals.fire_res, 10);
    assert_eq!(totals.total_elemental_res(), 30);
    assert_eq!(totals.flat_max_life, 20);
    assert_eq!(totals.percent_max_life, 5);

    // Strictly only b1=G1_2, b2=G1_12, b3=G1_15 are verified.
    let verified: Vec<(&str, &[&str])> = BONUS_CATALOG
        .iter()
        .filter(|r| r.zone_id_verified)
        .map(|r| (r.id, r.verified_zone_ids))
        .collect();
    assert_eq!(
        verified,
        vec![
            ("b1", &["G1_2"][..]),
            ("b2", &["G1_12"][..]),
            ("b3", &["G1_15"][..]),
        ]
    );
    assert_eq!(bonus_for_verified_zone_id("G1_2").unwrap().id, "b1");
    assert_eq!(bonus_for_verified_zone_id("G1_12").unwrap().id, "b2");
    assert_eq!(bonus_for_verified_zone_id("G1_15").unwrap().id, "b3");
    assert!(bonus_for_verified_zone_id("G2_1").is_none());

    // Friendly-name rows b5, b6, b8-b10, b13, b14 have empty verified_zone_ids and zone_id_verified=false.
    for id in ["b5", "b6", "b8", "b9", "b10", "b13", "b14"] {
        let row = bonus_by_id(id).unwrap();
        assert!(!row.zone_id_verified);
        assert!(row.verified_zone_ids.is_empty());
        assert!(row.auto_prompt_enabled);
        assert_eq!(bonus_for_friendly_zone_name(row.label).unwrap().id, id);
    }

    // Aggregate quest rows b4, b7, b11, b12, b15, b16 never auto-prompt.
    for id in ["b4", "b7", "b11", "b12", "b15", "b16"] {
        let row = bonus_by_id(id).unwrap();
        assert!(!row.zone_id_verified);
        assert!(row.verified_zone_ids.is_empty());
        assert!(!row.auto_prompt_enabled);
        assert!(bonus_for_friendly_zone_name(row.label).is_none());
    }

    // Session reducer prompts on verified G1_12 (Freythorn) and friendly "Azak Bog",
    // and never prompts on aggregate "Act 1 Quests" or "Ziggurat Milestones".
    let mut session = CompanionSession::new(PlayerSlot::David);
    let effects = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 6,
        zone_id: "G1_12".to_string(),
        seed: 1,
    }));
    assert!(effects.contains(&SessionEffect::PromptPermanentBonus {
        bonus_id: "b2".to_string(),
        zone_label: "Freythorn".to_string(),
        requires_right_click: true,
    }));

    let effects = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Act 1 Quests".to_string(),
    }));
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, SessionEffect::PromptPermanentBonus { .. }))
    );

    let effects = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Azak Bog".to_string(),
    }));
    assert!(effects.contains(&SessionEffect::PromptPermanentBonus {
        bonus_id: "b8".to_string(),
        zone_label: "Azak Bog".to_string(),
        requires_right_click: true,
    }));
}

#[test]
fn lww_bonus_crdt_converges_deterministically_under_clock_skew_and_tie_breakers() {
    let mut p1_session = CompanionSession::new(PlayerSlot::David);
    let mut p2_session = CompanionSession::new(PlayerSlot::Dj);

    // Slot 1 toggles b2 (Freythorn +30 Spirit) at t=1000.
    let effects_a = p1_session.apply(SessionEvent::ToggleBonus {
        bonus_id: "b2".to_string(),
        player_slot: PlayerSlot::David,
        claimed: true,
        now_ms: 1000,
    });
    let delta_a = effects_a
        .into_iter()
        .find_map(|e| match e {
            SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(d)) => Some(d),
            _ => None,
        })
        .expect("broadcast delta");
    assert_eq!(delta_a.updated_at_ms, 1000);
    assert_eq!(delta_a.seq, 1);
    assert_eq!(delta_a.writer_id, "david");

    // Local clock skew backwards (now_ms = 500 < prev 1000): monotonic bump to 1001, seq 2.
    let effects_b = p1_session.apply(SessionEvent::ToggleBonus {
        bonus_id: "b2".to_string(),
        player_slot: PlayerSlot::David,
        claimed: false,
        now_ms: 500,
    });
    let delta_b = effects_b
        .into_iter()
        .find_map(|e| match e {
            SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(d)) => Some(d),
            _ => None,
        })
        .expect("second broadcast delta");
    assert_eq!(delta_b.updated_at_ms, 1001);
    assert_eq!(delta_b.seq, 2);

    // Concurrent edit from Slot 2 at the exact same timestamp (1001) and seq (2):
    // writer_id "dj" > "david" deterministically wins on BOTH peers regardless of arrival order!
    let concurrent_p2 = BonusSyncDelta {
        bonus_id: "b2".to_string(),
        player_slot: PlayerSlot::David,
        claimed: true,
        updated_at_ms: 1001,
        seq: 2,
        writer_id: "dj".to_string(),
    };

    // Apply in order (delta_b -> concurrent_p2) on Slot 1, and (concurrent_p2 -> delta_b -> delta_a) on Slot 2.
    p1_session.apply(SessionEvent::ApplyRemoteBonusDelta(concurrent_p2.clone()));

    p2_session.apply(SessionEvent::ApplyRemoteBonusDelta(concurrent_p2));
    p2_session.apply(SessionEvent::ApplyRemoteBonusDelta(delta_b));
    p2_session.apply(SessionEvent::ApplyRemoteBonusDelta(delta_a));

    assert!(p1_session.is_bonus_claimed("b2", PlayerSlot::David));
    assert!(p2_session.is_bonus_claimed("b2", PlayerSlot::David));
    assert_eq!(p1_session.bonus_claims, p2_session.bonus_claims);

    let p1_totals = claimed_totals(&p1_session.bonus_claims, PlayerSlot::David);
    assert_eq!(p1_totals.max_spirit, 30);
}

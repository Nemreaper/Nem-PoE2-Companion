use std::collections::BTreeSet;
use std::fs;

use nem_poe2_core::{
    CompanionSession, EquippedSlot, GearSlot, LogEvent, ManualPassiveOverrides, PlayerSlot,
    PlayerStatus, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionEffect, SessionEvent,
    Trade2Settings, WeaponSet, build_trade2_equipped_slot_search, build_trade2_slot_search,
    bundled_build_pack_by_id, load_session, resolve_display_act, save_session_atomic,
};
use tempfile::TempDir;

const BOW_ACT3: &str = "Item Class: Bows\nRarity: Rare\nBramble Song\nDualstring Bow\n--------\nPhysical Damage: 58-120 (augmented)\nAttacks per Second: 1.50\n--------\nRequires: Level 36\n--------\nItem Level: 40\n--------\n+24 to 48 Added Cold Damage\n+2 to Level of all Projectile Skills\n";
const DAGGER_ACT1: &str = "Item Class: Daggers\nRarity: Magic\nKeen Mail Breaker\nMail Breaker\n--------\nPhysical Damage: 12-24\nAttacks per Second: 1.55\n--------\nRequires: Level 8\n--------\nItem Level: 10\n--------\n+20% increased Physical Damage\n";

#[test]
fn v033_multi_build_high_low_level_switch_preserves_and_restores_exact_progress_without_bleed() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // --- Build A: Ice Shot Deadeye at Lv 42, Act 3 (Sandswept Marsh, G3_1) ---
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHigh".to_string(),
        class_name: "Deadeye".to_string(),
        level: 42,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 38,
        zone_id: "G3_1".to_string(),
        seed: 101,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Sandswept Marsh".to_string(),
    }));
    let _ = session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: 56651,
        taken: true,
    });
    let _ = session.apply_paste_equipped_gear(BOW_ACT3, None, 10_000);
    let _ = session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 10_001,
    });

    assert_eq!(session.local_status.level, 42);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G3_1"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );
    let deadeye_act3_idx = session
        .saved_bracket_index_for_active_build()
        .expect("deadeye Act 3 bracket");
    assert_eq!(
        session.active_build().unwrap().brackets[deadeye_act3_idx].act_hint,
        "Act 3"
    );

    // --- Switch to Build B: Eclipse Blade Assassin at Lv 12, Act 1 (Clearfell, G1_1) ---
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    // Fresh Build B must start clean at Lv 1 with ZERO bleed from Build A!
    assert_eq!(session.local_status.level, 1);
    assert_eq!(session.local_status.zone_id, None);
    assert_eq!(session.local_status.friendly_zone, None);
    assert_eq!(session.local_status.character_name, None);

    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowLow".to_string(),
        class_name: "Assassin".to_string(),
        level: 12,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 12,
        zone_id: "G1_1".to_string(),
        seed: 202,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell".to_string(),
    }));
    let _ = session.apply_paste_equipped_gear(DAGGER_ACT1, None, 20_000);

    assert_eq!(session.local_status.level, 12);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G1_1"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Clearfell")
    );
    let assn_act1_idx = session
        .saved_bracket_index_for_active_build()
        .expect("assassin Act 1 bracket");
    assert_eq!(
        session.active_build().unwrap().brackets[assn_act1_idx].act_hint,
        "Act 1"
    );

    // --- Switch back to Build A -> MUST immediately restore Lv 42, Act 3, Sandswept Marsh, passives & gear! ---
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(session.active_build_id, "ice_shot_deadeye");
    assert_eq!(session.local_status.level, 42);
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("RangerHigh")
    );
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G3_1"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );
    assert_eq!(session.local_status.area_level, Some(38));
    assert_eq!(
        session.saved_bracket_index_for_active_build(),
        Some(deadeye_act3_idx)
    );
    let (act_a, _) = resolve_display_act(
        &session.local_status,
        &session.active_build().unwrap().brackets[deadeye_act3_idx],
    );
    assert_eq!(act_a, 3);
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&56651)
    );
    assert_eq!(
        session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "Bramble Song"
    );
    assert!(session.is_active_build_bonus_claimed("b1"));

    // --- Live Client.txt events for ShadowLow while viewing Build A must NOT clobber Build A! ---
    let fx_other_lvl = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowLow".to_string(),
        class_name: "Assassin".to_string(),
        level: 13,
    }));
    assert!(
        fx_other_lvl
            .iter()
            .any(|e| matches!(e, SessionEffect::SuggestBuildSwitch { suggested_build_id, .. } if suggested_build_id == "eclipse_blade_assassin"))
    );
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 13,
        zone_id: "G1_4".to_string(),
        seed: 203,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "The Grelwood".to_string(),
    }));

    // Build A remains completely untouched at Lv 42 / Act 3 / Sandswept Marsh!
    assert_eq!(session.local_status.level, 42);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G3_1"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );

    // Switching back to Build B immediately reflects ShadowLow's new Lv 13 / G1_4 / The Grelwood!
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(session.local_status.level, 13);
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("ShadowLow")
    );
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G1_4"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("The Grelwood")
    );
    assert_eq!(
        session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "Keen Mail Breaker"
    );

    // Persist and reload from disk -> A <-> B progress survives restart!
    let dir = TempDir::new().expect("tempdir");
    save_session_atomic(dir.path(), &session).expect("save");
    let mut reloaded = load_session(dir.path()).expect("load").expect("session");
    assert_eq!(reloaded.local_status.level, 13);
    let _ = reloaded.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(reloaded.local_status.level, 42);
    assert_eq!(
        reloaded.local_status.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );
}

#[test]
fn v033_lossless_v032_state_json_migration_seeds_active_build_progress_and_preserves_all_state() {
    let mut v032 = CompanionSession::new(PlayerSlot::David);
    v032.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    v032.local_status.character_name = Some("RangerLegacy".to_string());
    v032.local_status.class_name = Some("Deadeye".to_string());
    v032.local_status.level = 38;
    v032.local_status.zone_id = Some("G3_1".to_string());
    v032.local_status.friendly_zone = Some("Sandswept Marsh".to_string());
    v032.local_status.area_level = Some(36);
    v032.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    let _ = v032.apply_paste_equipped_gear(BOW_ACT3, None, 5_000);
    v032.manual_passive_overrides.insert(
        "ice_shot_deadeye".to_string(),
        ManualPassiveOverrides {
            added: BTreeSet::from([56651]),
            removed: BTreeSet::new(),
        },
    );
    v032.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b2".to_string(),
        claimed: true,
        now_ms: 5_001,
    });

    // Serialize stripping the new v0.3.3 `build_progress` field to simulate a real v0.3.2 file.
    let mut val = serde_json::to_value(&v032).expect("serialize");
    val.as_object_mut().unwrap().remove("build_progress");
    assert_eq!(
        val["schema_version"].as_u64(),
        Some(STATE_SCHEMA_VERSION as u64)
    );

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&val).unwrap(),
    )
    .expect("write v0.3.2 state.json");

    let mut loaded = load_session(dir.path()).expect("load").expect("session");
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.active_build_id, "ice_shot_deadeye");
    assert_eq!(loaded.local_status.level, 38);
    assert_eq!(loaded.active_weapon_set(), WeaponSet::Set2);
    assert!(loaded.build_progress.contains_key("ice_shot_deadeye"));
    assert_eq!(loaded.build_progress["ice_shot_deadeye"].level, 38);

    // Switching away to Assassin and back to Deadeye preserves the migrated v0.3.2 Lv 38 state!
    let _ = loaded.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(loaded.local_status.level, 1);

    let _ = loaded.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(loaded.local_status.level, 38);
    assert_eq!(
        loaded.local_status.character_name.as_deref(),
        Some("RangerLegacy")
    );
    assert_eq!(loaded.local_status.zone_id.as_deref(), Some("G3_1"));
    assert_eq!(
        loaded.local_status.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );
    assert_eq!(loaded.active_weapon_set(), WeaponSet::Set2);
    assert!(
        loaded
            .active_equipped_gear()
            .unwrap()
            .contains_key(&EquippedSlot::Weapon2)
    );
    assert!(loaded.is_active_build_bonus_claimed("b2"));
    assert!(
        loaded
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&56651)
    );
}

#[test]
fn f1_v032_migration_seeds_last_local_log_build_id_when_different_from_active_build_id() {
    // Simulate a real v0.3.2 save where the user was last playing Assassin (Lv 24, Vastiri Outskirts)
    // in Client.txt (`last_local_log_build_id = eclipse_blade_assassin`), then viewed Deadeye
    // (`active_build_id = ice_shot_deadeye`) before upgrading to v0.3.3.
    let mut v032 = CompanionSession::new(PlayerSlot::David);
    v032.active_build_id = "ice_shot_deadeye".to_string();
    v032.last_local_log_build_id = Some("eclipse_blade_assassin".to_string());
    v032.local_status.character_name = Some("ShadowLog".to_string());
    v032.local_status.class_name = Some("Assassin".to_string());
    v032.local_status.level = 24;
    v032.local_status.zone_id = Some("G2_1".to_string());
    v032.local_status.friendly_zone = Some("Vastiri Outskirts".to_string());
    v032.local_status.area_level = Some(24);
    v032.local_status.build_id = Some("ice_shot_deadeye".to_string());

    let mut val = serde_json::to_value(&v032).expect("serialize");
    val.as_object_mut().unwrap().remove("build_progress");

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&val).unwrap(),
    )
    .expect("write v0.3.2 state.json");

    let mut loaded = load_session(dir.path()).expect("load").expect("session");
    // Assassin (`last_local_log_build_id`) MUST receive the Lv 24 / Vastiri Outskirts progress.
    let assn_prog = loaded
        .build_progress
        .get("eclipse_blade_assassin")
        .expect("F1: last_local_log_build_id must be seeded from local_status");
    assert_eq!(assn_prog.level, 24);
    assert_eq!(assn_prog.zone_id.as_deref(), Some("G2_1"));
    assert_eq!(
        assn_prog.friendly_zone.as_deref(),
        Some("Vastiri Outskirts")
    );

    // Active Deadeye MUST NOT be polluted with Assassin's Lv 24 / Vastiri Outskirts!
    assert!(
        !loaded.build_progress.contains_key("ice_shot_deadeye"),
        "F1: active_build_id must not inherit sibling last_local_log_build_id progress"
    );
    assert_eq!(loaded.active_build_id, "ice_shot_deadeye");
    assert_eq!(loaded.local_status.level, 1);
    assert_eq!(loaded.local_status.zone_id, None);
    assert_eq!(loaded.local_status.friendly_zone, None);

    // Switching to Assassin immediately restores Assassin's seeded Lv 24 / Act 2 state.
    let _ = loaded.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(loaded.local_status.level, 24);
    assert_eq!(loaded.local_status.zone_id.as_deref(), Some("G2_1"));
    assert_eq!(
        loaded.local_status.friendly_zone.as_deref(),
        Some("Vastiri Outskirts")
    );
}

#[test]
fn f2_fresh_bound_build_at_default_level_1_uses_bracket_fallback_in_trade2_while_leveled_uses_real_level()
 {
    let mut session = CompanionSession::new(PlayerSlot::David);
    // Bind a character name on Deadeye with NO observed LevelUp yet (level remains default 1).
    session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap()
        .character_name = Some("RangerBound".to_string());

    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("RangerBound")
    );
    assert_eq!(session.local_status.level, 1);

    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let act3_bracket = &deadeye.brackets[3]; // Act 3: Lv 33-45
    let settings = Trade2Settings::default();

    // F2: Default level == 1 even with character_name.is_some() MUST fall back to bracket max_level (45),
    // never capping Trade2 at req_level_max = 1!
    let eq_plan = build_trade2_equipped_slot_search(
        EquippedSlot::Weapon,
        Some(act3_bracket),
        None,
        &session.local_status,
        &settings,
    );
    assert_eq!(
        eq_plan.req_level_max,
        Some(act3_bracket.max_level),
        "F2: uninitialized level 1 with bound character_name must use bracket max_level fallback"
    );

    let weapon_gp = act3_bracket
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Weapon)
        .unwrap();
    let mut named_lvl1 = PlayerStatus::new(PlayerSlot::David);
    named_lvl1.character_name = Some("RangerBound".to_string());
    named_lvl1.level = 1;
    let slot_plan = build_trade2_slot_search(weapon_gp, act3_bracket, &named_lvl1, &settings);
    assert_eq!(slot_plan.req_level_max, Some(act3_bracket.max_level));

    // Once a real LevelUp is observed (level > 1), Trade2 uses the observed character level.
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerBound".to_string(),
        class_name: "Deadeye".to_string(),
        level: 36,
    }));
    let leveled_plan = build_trade2_equipped_slot_search(
        EquippedSlot::Weapon,
        Some(act3_bracket),
        None,
        &session.local_status,
        &settings,
    );
    assert_eq!(leveled_plan.req_level_max, Some(36));
}

#[test]
fn f3_explicit_build_switch_routes_subsequent_zone_events_to_selected_build_and_emits_effects() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Build A (Deadeye) plays at Lv 42 in Act 3 Sandswept Marsh (`last_local_log_build_id = ice_shot_deadeye`).
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerMain".to_string(),
        class_name: "Deadeye".to_string(),
        level: 42,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 38,
        zone_id: "G3_1".to_string(),
        seed: 10,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Sandswept Marsh".to_string(),
    }));
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye")
    );

    // User explicitly switches to Build B (Assassin) BEFORE Assassin levels up, then zones into Freythorn (G1_12).
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let fx_area = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 12,
        zone_id: "G1_12".to_string(),
        seed: 11,
    }));
    assert!(
        fx_area.contains(&SessionEffect::FilterAreaLevelChanged { area_level: 12 }),
        "F3: AreaGenerated after explicit build switch must emit FilterAreaLevelChanged"
    );
    assert!(
        fx_area.contains(&SessionEffect::PromptPermanentBonus {
            bonus_id: "b2".to_string(),
            zone_label: "Freythorn".to_string(),
            requires_right_click: true,
        }),
        "F3: AreaGenerated after explicit build switch must emit PromptPermanentBonus for active build"
    );

    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Freythorn".to_string(),
    }));

    // Selected Assassin build owns the new zone.
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G1_12"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Freythorn")
    );
    assert_eq!(session.local_status.area_level, Some(12));

    // Previous Deadeye build's Act 3 Sandswept Marsh zone was NEVER overwritten!
    let deadeye_prog = session
        .build_progress
        .get("ice_shot_deadeye")
        .expect("deadeye progress preserved");
    assert_eq!(deadeye_prog.level, 42);
    assert_eq!(deadeye_prog.zone_id.as_deref(), Some("G3_1"));
    assert_eq!(
        deadeye_prog.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );
    assert_eq!(deadeye_prog.area_level, Some(38));
}

#[test]
fn f5_sibling_level_up_within_same_bracket_preserves_manual_bracket_and_tree_step() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Establish Assassin at Lv 20 (Act 2: Lv 16-32) and save a manual bracket/step selection (Act 4, step 3).
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowManual".to_string(),
        class_name: "Assassin".to_string(),
        level: 20,
    }));
    let _ = session.apply(SessionEvent::SetBuildSelection {
        build_id: "eclipse_blade_assassin".to_string(),
        bracket_id: Some("eclipse_blade_assassin_b4".to_string()),
        tree_step_idx: Some(3),
    });

    // Switch to Deadeye, then observe Assassin leveling 20 -> 22 (still inside Act 2 bracket Lv 16-32).
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowManual".to_string(),
        class_name: "Assassin".to_string(),
        level: 22,
    }));

    let prog_same = &session.build_progress["eclipse_blade_assassin"];
    assert_eq!(prog_same.level, 22);
    assert_eq!(
        prog_same.active_bracket_id.as_deref(),
        Some("eclipse_blade_assassin_b4"),
        "F5: sibling LevelUp within same bracket must preserve manual active_bracket_id"
    );
    assert_eq!(
        prog_same.selected_tree_step_idx,
        Some(3),
        "F5: sibling LevelUp within same bracket must preserve manual selected_tree_step_idx"
    );

    // Leveling 22 -> 34 crosses into Act 3 (Lv 33-45) -> advances bracket cleanly!
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowManual".to_string(),
        class_name: "Assassin".to_string(),
        level: 34,
    }));
    let prog_next = &session.build_progress["eclipse_blade_assassin"];
    assert_eq!(prog_next.level, 34);
    assert_eq!(
        prog_next.active_bracket_id.as_deref(),
        Some("eclipse_blade_assassin_b3")
    );
    assert_eq!(prog_next.selected_tree_step_idx, None);
}

#[test]
fn n1_v032_migration_distinguishes_switched_before_save_from_sibling_levelup_without_switch() {
    // (a) Switched-before-save: local_status belongs to last_local_log_build_id (Assassin),
    //     does NOT fit active_build_id (Deadeye) -> seeds Assassin and restores Deadeye cleanly.
    {
        let mut v032 = CompanionSession::new(PlayerSlot::David);
        v032.active_build_id = "ice_shot_deadeye".to_string();
        v032.last_local_log_build_id = Some("eclipse_blade_assassin".to_string());
        v032.local_status.character_name = Some("ShadowSwitched".to_string());
        v032.local_status.class_name = Some("Assassin".to_string());
        v032.local_status.level = 24;
        v032.local_status.zone_id = Some("G2_1".to_string());
        v032.local_status.friendly_zone = Some("Vastiri Outskirts".to_string());
        v032.local_status.area_level = Some(24);

        let mut val = serde_json::to_value(&v032).expect("serialize");
        val.as_object_mut().unwrap().remove("build_progress");
        let dir = TempDir::new().expect("tempdir");
        fs::write(
            dir.path().join(STATE_FILENAME),
            serde_json::to_vec_pretty(&val).unwrap(),
        )
        .expect("write state.json");

        let loaded = load_session(dir.path()).expect("load").expect("session");
        assert_eq!(loaded.build_progress["eclipse_blade_assassin"].level, 24);
        assert!(!loaded.build_progress.contains_key("ice_shot_deadeye"));
        assert_eq!(loaded.local_status.level, 1);
        assert_eq!(loaded.local_status.zone_id, None);
    }

    // (b) Sibling-levelup-without-switch: local_status belongs to active_build_id (Deadeye Lv 42),
    //     while last_local_log_build_id points to a sibling Assassin -> MUST seed Deadeye and
    //     NEVER wipe active Deadeye down to Lv 1!
    {
        let mut v032 = CompanionSession::new(PlayerSlot::David);
        v032.active_build_id = "ice_shot_deadeye".to_string();
        v032.last_local_log_build_id = Some("eclipse_blade_assassin".to_string());
        v032.local_status.character_name = Some("RangerMain".to_string());
        v032.local_status.class_name = Some("Deadeye".to_string());
        v032.local_status.level = 42;
        v032.local_status.zone_id = Some("G3_1".to_string());
        v032.local_status.friendly_zone = Some("Sandswept Marsh".to_string());
        v032.local_status.area_level = Some(38);

        let mut val = serde_json::to_value(&v032).expect("serialize");
        val.as_object_mut().unwrap().remove("build_progress");
        let dir = TempDir::new().expect("tempdir");
        fs::write(
            dir.path().join(STATE_FILENAME),
            serde_json::to_vec_pretty(&val).unwrap(),
        )
        .expect("write state.json");

        let loaded = load_session(dir.path()).expect("load").expect("session");
        assert_eq!(loaded.active_build_id, "ice_shot_deadeye");
        assert_eq!(
            loaded.local_status.level, 42,
            "N1b: active build matching local_status.class_name must NOT be wiped to Lv 1"
        );
        assert_eq!(loaded.local_status.zone_id.as_deref(), Some("G3_1"));
        assert_eq!(
            loaded.local_status.friendly_zone.as_deref(),
            Some("Sandswept Marsh")
        );
        let deadeye_prog = loaded
            .build_progress
            .get("ice_shot_deadeye")
            .expect("N1b: active Deadeye must be seeded from local_status");
        assert_eq!(deadeye_prog.level, 42);
        assert_eq!(deadeye_prog.zone_id.as_deref(), Some("G3_1"));
        assert!(
            !loaded.build_progress.contains_key("eclipse_blade_assassin"),
            "N1b: sibling Assassin must NOT receive Deadeye's Lv 42 progress"
        );
    }
}

#[test]
fn n3_area_level_proximity_protects_viewed_build_when_sibling_zones_and_routes_matching_zone_to_selected_build()
 {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Establish Build B (Assassin) at Lv 12 in Act 1 Clearfell.
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowAlt".to_string(),
        class_name: "Assassin".to_string(),
        level: 12,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 12,
        zone_id: "G1_1".to_string(),
        seed: 1,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell".to_string(),
    }));

    // Establish Build A (Deadeye) at Lv 42 in Act 3 Sandswept Marsh (`last_local_log_build_id = ice_shot_deadeye`).
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerMain".to_string(),
        class_name: "Deadeye".to_string(),
        level: 42,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 38,
        zone_id: "G3_1".to_string(),
        seed: 2,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Sandswept Marsh".to_string(),
    }));

    // (a) User switches UI to view Lv 12 Assassin while still playing Lv 42 Deadeye in PoE 2,
    //     and Deadeye enters a Lv 39 Act 3 zone (`G3_2` / "Jungle Ruins").
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(session.local_status.level, 12);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G1_1"));

    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 39,
        zone_id: "G3_2".to_string(),
        seed: 3,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Jungle Ruins".to_string(),
    }));

    // Assassin's Lv 12 Clearfell zone MUST remain untouched!
    assert_eq!(
        session.local_status.zone_id.as_deref(),
        Some("G1_1"),
        "N3a: Lv 39 zone must NOT overwrite viewed Lv 12 Assassin"
    );
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Clearfell")
    );
    // Deadeye (Lv 42) receives the Lv 39 Jungle Ruins update!
    let deadeye_prog = &session.build_progress["ice_shot_deadeye"];
    assert_eq!(deadeye_prog.zone_id.as_deref(), Some("G3_2"));
    assert_eq!(deadeye_prog.friendly_zone.as_deref(), Some("Jungle Ruins"));
    assert_eq!(deadeye_prog.area_level, Some(39));

    // (b) Now the player switches into Assassin in-game and enters Lv 12 Freythorn (`G1_12`):
    //     area_level 12 fits Lv 12 Assassin strictly closer than Lv 42 Deadeye -> routes to Assassin
    //     and emits FilterAreaLevelChanged + PromptPermanentBonus!
    let _ = session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let fx_area = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 11,
        zone_id: "G1_12".to_string(),
        seed: 4,
    }));
    assert!(
        fx_area.contains(&SessionEffect::FilterAreaLevelChanged { area_level: 11 }),
        "N3b: matching-level zone must emit FilterAreaLevelChanged for selected Assassin"
    );
    assert!(
        fx_area.contains(&SessionEffect::PromptPermanentBonus {
            bonus_id: "b2".to_string(),
            zone_label: "Freythorn".to_string(),
            requires_right_click: true,
        }),
        "N3b: matching-level zone must emit PromptPermanentBonus for selected Assassin"
    );
    let _ = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Freythorn".to_string(),
    }));
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G1_12"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Freythorn")
    );
    // Deadeye STILL keeps Jungle Ruins untouched!
    assert_eq!(
        session.build_progress["ice_shot_deadeye"]
            .zone_id
            .as_deref(),
        Some("G3_2")
    );
}

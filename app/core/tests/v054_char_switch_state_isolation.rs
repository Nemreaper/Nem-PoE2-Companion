//! Regression tests for full per-character / per-build state isolation across
//! character switches, `Client.txt` login boundaries, hideout visits, passive
//! routing, `SyncPassivesFromCount`, `SceneEntered` act reconciliation, and
//! startup self-healing of already-leaked `state.json` files.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use nem_poe2_core::{
    AttributeChoice, CompanionSession, EquippedSlot, LogEvent, ManualPassiveOverrides,
    ManualStatOffset, ResistancePenaltyStage, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionEffect,
    SessionEvent, WeaponSet, bundled_build_pack_by_id, bundled_build_packs, load_embedded_tree,
    load_session_for_startup, ordered_cumulative_step_nodes, parse_client_log_line,
    save_session_atomic,
};
use tempfile::TempDir;

const DEADEYE_BOW: &str = "Item Class: Bows\nRarity: Rare\nStorm Song\nDualstring Bow\n--------\nPhysical Damage: 70-130\nAttacks per Second: 1.50\n--------\nRequires: Level 42\n--------\nItem Level: 45\n--------\n+28% to Fire Resistance\n+22 to Dexterity\n";
const ASSASSIN_DAGGER: &str = "Item Class: Daggers\nRarity: Rare\nApocalypse Barb\nSimple Dagger\n--------\nPhysical Damage: 18-32\nAttacks per Second: 1.55\n--------\nRequires: Level 10\n--------\nItem Level: 14\n--------\n+12% to Cold Resistance\n+10 to Intelligence\n";

#[test]
fn login_screen_connected_parses_real_poe2_line_and_rejects_chat_spoofs() {
    let real_line = "2027/01/01 09:12:45 1057098906 4f3e48c6 [INFO Client 45968] Connected to sjc.login.pathofexile2.com in 0ms.";
    assert_eq!(
        parse_client_log_line(real_line),
        Some(LogEvent::LoginScreenConnected)
    );

    let spoofed_chat = "2027/01/01 09:12:45 1057098906 4f3e48c6 [INFO Client 45968] #GlobalUser: Connected to sjc.login.pathofexile2.com in 0ms.";
    assert_eq!(parse_client_log_line(spoofed_chat), None);
}

#[test]
fn lv47_to_lv13_character_switch_isolates_all_state_fields_and_roundtrips_cleanly() {
    let graph = load_embedded_tree().expect("embedded tree");
    let deadeye_node = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let deadeye_attr = bundled_build_pack_by_id("ice_shot_deadeye")
        .unwrap()
        .brackets[4]
        .passive_node_ids
        .iter()
        .copied()
        .find(|&sid| {
            graph
                .index_by_skill_id(sid)
                .is_some_and(|i| graph.nodes[i].is_attribute)
        })
        .expect("deadeye attribute node");
    let shadow_node = graph.node_by_string_id("attack_speed25").unwrap().skill_id;
    let shadow_live_node = graph
        .node_by_string_id("shadow_monk_notable1")
        .unwrap()
        .skill_id;
    let shadow_attr = graph.node_by_string_id("attributes28").unwrap().skill_id;

    let mut session = CompanionSession::new();

    // 1. Establish Lv 13 Shadow (`ShadowLow`) in Act 1 Clearfell Encampment first.
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowLow".to_string(),
        class_name: "Shadow".to_string(),
        level: 13,
    }));
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 15,
        zone_id: "G1_town".to_string(),
        seed: 1,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell Encampment".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attributes28".to_string(),
        name: "Attribute".to_string(),
    }));
    session.apply(SessionEvent::SetSelectableAttributePick {
        build_id: "eclipse_blade_assassin".to_string(),
        skill_id: shadow_attr,
        choice: Some(AttributeChoice::Int),
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "eclipse_blade_assassin".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 100,
    });
    let _ = session.apply_paste_equipped_gear(ASSASSIN_DAGGER, Some(EquippedSlot::Weapon), 101);

    // 2. Switch to Lv 47 Deadeye (`RangerHigh`) in Act 3/4, populate every per-build field.
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHigh".to_string(),
        class_name: "Deadeye".to_string(),
        level: 47,
    }));
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 44,
        zone_id: "G3_town".to_string(),
        seed: 1,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Ziggurat Encampment".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: deadeye_attr,
        taken: true,
    });
    session.apply(SessionEvent::SetSelectableAttributePick {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: deadeye_attr,
        choice: Some(AttributeChoice::Dex),
    });
    for bonus_id in ["b1", "b2", "b3", "b5", "b8", "b9", "b10"] {
        session.apply(SessionEvent::ToggleBuildBonus {
            build_id: "ice_shot_deadeye".to_string(),
            bonus_id: bonus_id.to_string(),
            claimed: true,
            now_ms: 200,
        });
    }
    session.apply(SessionEvent::SetCampaignQuestChoice {
        build_id: "ice_shot_deadeye".to_string(),
        choice_id: "venom_crypts".to_string(),
        option_id: Some("mana_regen".to_string()),
    });
    session.apply(SessionEvent::SetCampaignQuestChoice {
        build_id: "ice_shot_deadeye".to_string(),
        choice_id: "tawhoa_test".to_string(),
        option_id: Some("dex_5".to_string()),
    });
    session.apply(SessionEvent::SetManualStatOffset {
        build_id: "ice_shot_deadeye".to_string(),
        offset: ManualStatOffset {
            str_offset: 10,
            fire_res_offset: 5,
            ..Default::default()
        },
    });
    session.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    let _ = session.apply_paste_equipped_gear(DEADEYE_BOW, Some(EquippedSlot::Weapon2), 201);
    session.apply(SessionEvent::SetManualStageOverride {
        build_id: "ice_shot_deadeye".to_string(),
        manual: true,
    });

    // Deadeye reaches Act 4 Kingsmarch (`G4_town`, area_level 53), then logs out to Character Select.
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 53,
        zone_id: "G4_town".to_string(),
        seed: 1,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Kingsmarch".to_string(),
    }));
    let fx_login = session.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    assert!(fx_login.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.last_local_log_build_id, None);

    // 3. Player logs into Lv 13 `ShadowLow` in Act 1 `G1_town` BEFORE switching UI dropdown!
    let fx_area = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 15,
        zone_id: "G1_town".to_string(),
        seed: 1,
    }));
    assert!(
        fx_area.iter().any(|e| matches!(
            e,
            SessionEffect::SuggestBuildSwitch {
                suggested_build_id,
                character_name,
                level: 13,
                ..
            } if suggested_build_id == "eclipse_blade_assassin" && character_name == "ShadowLow"
        )),
        "post-login campaign zone matching ShadowLow must suggest switching to Assassin"
    );
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell Encampment".to_string(),
    }));

    // Deadeye's Act 4 Kingsmarch zone MUST NOT be clobbered by ShadowLow logging into Act 1!
    assert_eq!(session.active_build_id, "ice_shot_deadeye");
    assert_eq!(session.local_status.level, 47);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G4_town"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Kingsmarch")
    );
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("eclipse_blade_assassin")
    );

    // 4. ShadowLow visits HideoutShoreline (area_level 65 in real PoE 2 1.0!) before switching UI:
    //    must route to ShadowLow (NOT Lv 47 Deadeye!) and MUST NOT apply Mapping -60% penalty!
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "HideoutShoreline".to_string(),
        seed: 1,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Shoreline Hideout".to_string(),
    }));
    assert_eq!(
        session.local_status.zone_id.as_deref(),
        Some("G4_town"),
        "ShadowLow's HideoutShoreline (area_level 65) must NOT clobber Lv 47 Deadeye!"
    );

    // 5. User switches UI to `eclipse_blade_assassin` (`ShadowLow`).
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let assn_b1 = session.active_build().unwrap().brackets[0].clone();
    let assn_resolved = session.active_effective_level_and_stage(Some(&assn_b1));
    assert_eq!(assn_resolved.level, 13);
    assert_eq!(
        assn_resolved.stage,
        ResistancePenaltyStage::Act(1),
        "Lv 13 ShadowLow in Shoreline Hideout (area_level 65) must stay Act 1 (0%), not Mapping (-60%)"
    );
    assert_eq!(assn_resolved.stage.penalty_percent(), 0);
    assert_eq!(session.active_display_act(Some(&assn_b1)), 1);

    // ShadowLow returns to Clearfell Encampment and allocates a passive BEFORE leveling up.
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 15,
        zone_id: "G1_town".to_string(),
        seed: 1,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell Encampment".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attack_speed25".to_string(),
        name: "Attack Damage".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "shadow_monk_notable1".to_string(),
        name: "Flow Like Water".to_string(),
    }));

    // Verify COMPLETE isolation on `eclipse_blade_assassin`:
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("ShadowLow")
    );
    assert_eq!(session.local_status.level, 13);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G1_town"));
    assert_eq!(
        session.effective_allocated_passives("eclipse_blade_assassin"),
        BTreeSet::from([shadow_attr, shadow_node, shadow_live_node])
    );
    assert!(!session.has_manual_passive_overrides("eclipse_blade_assassin"));
    assert_eq!(
        session.active_selectable_attribute_picks(),
        Some(&BTreeMap::from([(shadow_attr, AttributeChoice::Int)]))
    );
    assert_eq!(session.active_build_claimed_bonus_count(), 1);
    assert!(session.is_active_build_bonus_claimed("b1"));
    assert!(!session.is_active_build_bonus_claimed("b8"));
    assert!(session.active_quest_choices().is_none());
    assert_eq!(session.active_weapon_set(), WeaponSet::Set1);
    assert_eq!(
        session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "Apocalypse Barb"
    );
    assert!(session.active_manual_stat_offset().is_zero());
    assert!(!session.is_manual_stage_override("eclipse_blade_assassin"));
    assert_eq!(session.live_resume_level("eclipse_blade_assassin"), None);
    let assn_tally = session
        .active_character_stat_tally(Some(graph), Some(&assn_b1))
        .expect("assassin tally");
    assert_eq!(assn_tally.elemental_penalty, 0);
    assert_eq!(assn_tally.fire_res, 0);
    // Act 1 b1 (+10% Cold) + Dagger (+12% Cold) + 0% Act 1 penalty = +22% Cold.
    assert_eq!(assn_tally.cold_res, 22);
    assert_eq!(assn_tally.unpicked_attribute_nodes, 0);

    // Verify `ice_shot_deadeye` received ZERO of ShadowLow's passives or Act 1 state!
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&shadow_node)
    );
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&shadow_live_node)
    );

    // 6. Switch back to `ice_shot_deadeye` -> EVERY Deadeye field restores intact!
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let deadeye_b5 = session.active_build().unwrap().brackets[5].clone();
    let deadeye_resolved = session.active_effective_level_and_stage(Some(&deadeye_b5));
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("RangerHigh")
    );
    assert_eq!(deadeye_resolved.level, 47);
    assert_eq!(deadeye_resolved.stage, ResistancePenaltyStage::Act(4));
    assert_eq!(deadeye_resolved.stage.penalty_percent(), -30);
    assert_eq!(session.active_display_act(Some(&deadeye_b5)), 4);
    assert_eq!(
        session.effective_allocated_passives("ice_shot_deadeye"),
        BTreeSet::from([deadeye_node, deadeye_attr])
    );
    assert_eq!(
        session.active_selectable_attribute_picks(),
        Some(&BTreeMap::from([(deadeye_attr, AttributeChoice::Dex)]))
    );
    assert_eq!(session.active_build_claimed_bonus_count(), 7);
    assert_eq!(session.active_quest_choices().map(BTreeMap::len), Some(2));
    assert_eq!(session.active_weapon_set(), WeaponSet::Set2);
    assert_eq!(
        session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon2].item_name,
        "Storm Song"
    );
    assert_eq!(session.active_manual_stat_offset().str_offset, 10);
    assert!(session.is_manual_stage_override("ice_shot_deadeye"));
    assert_eq!(session.live_resume_level("ice_shot_deadeye"), Some(47));

    // 7. Switch to fresh untouched third build (`minion_army_spirit_walker`) -> clean Act 1 / Lv 1!
    session.apply(SessionEvent::SelectBuild {
        build_id: "minion_army_spirit_walker".to_string(),
    });
    let sw_b1 = session.active_build().unwrap().brackets[0].clone();
    let sw_resolved = session.active_effective_level_and_stage(Some(&sw_b1));
    assert_eq!(session.local_status.character_name, None);
    assert_eq!(sw_resolved.level, 1);
    assert_eq!(sw_resolved.stage, ResistancePenaltyStage::Act(1));
    assert_eq!(sw_resolved.stage.penalty_percent(), 0);
    assert_eq!(session.active_display_act(Some(&sw_b1)), 1);
    assert!(
        session
            .effective_allocated_passives("minion_army_spirit_walker")
            .is_empty()
    );
    assert_eq!(session.active_build_claimed_bonus_count(), 0);
    assert!(session.active_equipped_gear().is_none());
    assert!(session.active_quest_choices().is_none());
    assert!(session.active_manual_stat_offset().is_zero());

    // 8. Persist & reload round-trip preserves full isolation for all 3 builds.
    let dir = TempDir::new().expect("tempdir");
    save_session_atomic(dir.path(), &session).expect("save");
    let mut reloaded = load_session_for_startup(dir.path())
        .expect("load")
        .expect("report")
        .session;
    reloaded.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(
        reloaded.local_status.character_name.as_deref(),
        Some("ShadowLow")
    );
    assert_eq!(reloaded.local_status.level, 13);
    assert_eq!(reloaded.active_display_act(Some(&assn_b1)), 1);
    reloaded.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(
        reloaded.local_status.character_name.as_deref(),
        Some("RangerHigh")
    );
    assert_eq!(reloaded.local_status.level, 47);
    assert_eq!(reloaded.active_display_act(Some(&deadeye_b5)), 4);
}

#[test]
fn o1_explicit_build_switch_routes_passives_strictly_to_active_build_without_touching_sibling() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_es5 = graph
        .node_by_string_id("energy_shield_recovery5")
        .unwrap()
        .skill_id;

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHigh".to_string(),
        class_name: "Deadeye".to_string(),
        level: 47,
    }));
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye")
    );

    // User explicitly switches UI to Assassin without a LoginScreenConnected line.
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });

    // O1: Main-tree passive events target ONLY `active_build_id` (`eclipse_blade_assassin`),
    // NEVER mutate background sibling `ice_shot_deadeye`, and NEVER mutate `last_local_log_build_id`.
    let fx1 = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert_eq!(fx1, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_p15)
    );
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye"),
        "O1: passive allocate must never mutate last_local_log_build_id"
    );

    let fx2 = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "energy_shield_recovery5".to_string(),
        name: "Energy Shield Delay".to_string(),
    }));
    assert_eq!(fx2, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_es5)
    );
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_es5)
    );
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye"),
        "O1: passive allocate must never mutate last_local_log_build_id"
    );
}

#[test]
fn scene_entered_clears_stale_mismatched_act_zone_id_and_restores_act1_penalty() {
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    session.local_status.character_name = Some("ShadowLow".to_string());
    session.local_status.level = 13;
    session.local_status.zone_id = Some("G3_1".to_string());
    session.local_status.area_level = Some(33);
    session.sync_active_build_progress_from_status();
    session
        .build_progress
        .get_mut("eclipse_blade_assassin")
        .unwrap()
        .last_campaign_act = Some(3);

    // Before SceneEntered, stale G3_1 makes it look like Act 3 (-20%).
    let b1 = session.active_build().unwrap().brackets[0].clone();
    assert_eq!(
        session.active_effective_level_and_stage(Some(&b1)).stage,
        ResistancePenaltyStage::Act(3)
    );

    // Live SceneEntered for Act 1 Clearfell Encampment must clear stale Act 3 zone_id & area_level!
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell Encampment".to_string(),
    }));

    assert_eq!(session.local_status.zone_id, None);
    assert_eq!(session.local_status.area_level, None);
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Clearfell Encampment")
    );
    assert_eq!(
        session.build_progress["eclipse_blade_assassin"].last_campaign_act,
        Some(1)
    );
    let resolved = session.active_effective_level_and_stage(Some(&b1));
    assert_eq!(resolved.stage, ResistancePenaltyStage::Act(1));
    assert_eq!(resolved.stage.penalty_percent(), 0);
    assert_eq!(session.active_display_act(Some(&b1)), 1);
}

#[test]
fn sync_passives_from_count_prunes_dangling_higher_bracket_nodes_and_attributes() {
    let graph = load_embedded_tree().expect("embedded tree");
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let pack = session.active_build().unwrap().clone();
    let step0 = ordered_cumulative_step_nodes(graph, &pack, 0);
    let step1 = ordered_cumulative_step_nodes(graph, &pack, 1);
    assert!(step1.len() > step0.len());

    // Simulate 11 real Act 1 live nodes + 15 manual nodes spilling into Act 2 (26 total,
    // including an Act 2 `+5 Attribute` node outside Act 1).
    let live_ids: BTreeSet<u32> = step0.iter().copied().take(11).collect();
    session
        .live_allocated_passives
        .insert("eclipse_blade_assassin".to_string(), live_ids.clone());
    let extra_b2_nodes: Vec<u32> = step1
        .iter()
        .copied()
        .filter(|id| !step0.contains(id))
        .take(8)
        .collect();
    assert_eq!(extra_b2_nodes.len(), 8);
    let mut manual_added: BTreeSet<u32> = step0.iter().copied().skip(11).collect();
    manual_added.extend(extra_b2_nodes.iter().copied());
    session.manual_passive_overrides.insert(
        "eclipse_blade_assassin".to_string(),
        ManualPassiveOverrides {
            added: manual_added,
            removed: BTreeSet::new(),
        },
    );
    assert_eq!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .len(),
        step0.len() + 8
    );

    // Syncing Act 1 (step 0) to 13 points MUST prune ALL 8 dangling Act 2 nodes too!
    session.apply(SessionEvent::SyncPassivesFromCount {
        build_id: "eclipse_blade_assassin".to_string(),
        ordered_step_ids: step0.clone(),
        count: 13,
    });
    let eff = session.effective_allocated_passives("eclipse_blade_assassin");
    assert_eq!(eff.len(), 13);
    for &sid in &step0[..13] {
        assert!(eff.contains(&sid));
    }
    for &sid in &extra_b2_nodes {
        assert!(
            !eff.contains(&sid),
            "dangling Act 2 node {sid} must be cleared when syncing Act 1 to 13 pts"
        );
    }

    // ResetManualPassives still restores the original Client.txt live_allocated_passives.
    session.apply(SessionEvent::ResetManualPassives {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(
        session.effective_allocated_passives("eclipse_blade_assassin"),
        live_ids
    );
}

#[test]
fn persisted_corrupted_state_json_fixture_heals_cross_character_leak_on_startup() {
    let tmp = TempDir::new().expect("tempdir");

    // Reconstruct the exact persisted cross-character leak pattern observed in the field:
    // - `eclipse_blade_assassin` bound to `ShadowLow` (Lv 13), but `build_progress` and
    //   `local_status` leaked `character_name: "RangerHigh"`, `zone_id: "G3_1"`, `area_level: 33`,
    //   `last_campaign_act: 3` alongside `friendly_zone: "Clearfell Encampment"`.
    // - `minion_army_spirit_walker` at Lv 12 with impossible Act 3 leak (`G3_1`, `Sandswept Marsh`, `area_level: 33`).
    // - `ice_shot_deadeye` bound to `RangerHigh` at Lv 47 with valid Act 3/4 data.
    let mut packs = bundled_build_packs();
    for p in &mut packs {
        if p.id == "eclipse_blade_assassin" {
            p.character_name = Some("ShadowLow".to_string());
        } else if p.id == "ice_shot_deadeye" {
            p.character_name = Some("RangerHigh".to_string());
        }
    }

    let corrupted_json = serde_json::json!({
        "schema_version": STATE_SCHEMA_VERSION,
        "active_build_id": "eclipse_blade_assassin",
        "builds": packs,
        "local_status": {
            "character_name": "RangerHigh",
            "class_name": "Shadow",
            "level": 13,
            "zone_id": "G3_1",
            "friendly_zone": "Clearfell Encampment",
            "area_level": 33,
            "build_id": "eclipse_blade_assassin",
            "build_name": "Eclipse Blade of Night Assassin",
            "filter_last_reloaded": null,
            "updated_at_ms": 0
        },
        "last_local_log_build_id": "deleted_ghost_build",
        "bonuses_by_build": {
            "eclipse_blade_assassin": ["b1"],
            "ice_shot_deadeye": ["b1", "b2", "b3", "b5", "b8", "b9", "b10"]
        },
        "bonuses_migrated_v024": true,
        "v030_presets_migrated": true,
        "build_progress": {
            "eclipse_blade_assassin": {
                "character_name": "RangerHigh",
                "class_name": "Shadow",
                "level": 13,
                "zone_id": "G3_1",
                "friendly_zone": "Clearfell Encampment",
                "area_level": 33,
                "active_bracket_id": "eclipse_blade_assassin_b1",
                "selected_tree_step_idx": 0,
                "last_campaign_act": 3
            },
            "minion_army_spirit_walker": {
                "character_name": "LowAlt",
                "class_name": "Huntress",
                "level": 12,
                "zone_id": "G3_1",
                "friendly_zone": "Sandswept Marsh",
                "area_level": 33,
                "last_campaign_act": 3
            },
            "ice_shot_deadeye": {
                "character_name": "RangerHigh",
                "class_name": "Deadeye",
                "level": 47,
                "zone_id": "G4_town",
                "friendly_zone": "Kingsmarch",
                "area_level": 53,
                "active_bracket_id": "ice_shot_deadeye_b5",
                "selected_tree_step_idx": 5,
                "last_campaign_act": 4
            }
        }
    });

    fs::write(
        tmp.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&corrupted_json).unwrap(),
    )
    .expect("write fixture");

    let report = load_session_for_startup(tmp.path())
        .expect("load corrupted fixture")
        .expect("session report");
    assert!(
        report.needs_persist,
        "startup cross-character sanitization must mark needs_persist=true"
    );

    let mut session = report.session;
    // Dangling last_local_log_build_id cleared.
    assert_eq!(session.last_local_log_build_id, None);

    // Assassin healed cleanly to ShadowLow / Lv 13 / Act 1 / Clearfell Encampment / 0% penalty!
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("ShadowLow")
    );
    assert_eq!(session.local_status.level, 13);
    assert_eq!(session.local_status.zone_id, None);
    assert_eq!(session.local_status.area_level, None);
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Clearfell Encampment")
    );
    let assn_b1 = session.active_build().unwrap().brackets[0].clone();
    let resolved_assn = session.active_effective_level_and_stage(Some(&assn_b1));
    assert_eq!(resolved_assn.stage, ResistancePenaltyStage::Act(1));
    assert_eq!(resolved_assn.stage.penalty_percent(), 0);
    assert_eq!(session.active_display_act(Some(&assn_b1)), 1);

    // Impossible Lv 12 + Act 3 G3_1 (area_level 33) leak healed to Act 1!
    let sw_prog = &session.build_progress["minion_army_spirit_walker"];
    assert_eq!(sw_prog.zone_id, None);
    assert_eq!(sw_prog.area_level, None);
    assert_eq!(sw_prog.friendly_zone, None);
    assert_eq!(sw_prog.last_campaign_act, None);

    // Deadeye's valid Lv 47 / Act 4 Kingsmarch / 7 bonuses remained 100% intact!
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("RangerHigh")
    );
    assert_eq!(session.local_status.level, 47);
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G4_town"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Kingsmarch")
    );
    assert_eq!(session.active_build_claimed_bonus_count(), 7);
}

#[test]
fn b1_bound_lv80_deadeye_post_login_hideout_tracks_allocate_and_refund() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_as25 = graph.node_by_string_id("attack_speed25").unwrap().skill_id;

    // Order A: allocate attack_speed25 then refund projectiles15 after Hideout login.
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeEndgame".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );

    let fx_login = session.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    assert!(fx_login.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.last_local_log_build_id, None);

    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "HideoutShoreline".to_string(),
        seed: 101,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Shoreline Hideout".to_string(),
    }));

    let fx_alloc = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attack_speed25".to_string(),
        name: "Attack Damage".to_string(),
    }));
    assert!(
        fx_alloc.contains(&SessionEffect::PersistSnapshot),
        "B1: post-login Hideout allocate must persist on bound Deadeye"
    );
    let fx_refund = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(
        fx_refund.contains(&SessionEffect::PersistSnapshot),
        "B1: post-login Hideout refund must persist on bound Deadeye"
    );

    let eff = session.effective_allocated_passives("ice_shot_deadeye");
    assert!(
        eff.contains(&id_as25),
        "B1: attack_speed25 allocate must be tracked on ice_shot_deadeye"
    );
    assert!(
        !eff.contains(&id_p15),
        "B1: projectiles15 refund must be tracked on ice_shot_deadeye"
    );
    assert_eq!(
        session.last_local_log_build_id, None,
        "O1: passive events in Hideout must NEVER mutate last_local_log_build_id"
    );
    assert!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .is_empty(),
        "B1: untouched sibling build must not receive bound Deadeye passives"
    );

    // Order B: refund projectiles15 FIRST then allocate attack_speed25 after Hideout login.
    let mut rev = CompanionSession::new();
    rev.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    rev.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeEndgame".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    rev.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    rev.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    rev.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "HideoutShoreline".to_string(),
        seed: 102,
    }));
    let fx_rev_refund = rev.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(fx_rev_refund.contains(&SessionEffect::PersistSnapshot));
    let fx_rev_alloc = rev.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attack_speed25".to_string(),
        name: "Attack Damage".to_string(),
    }));
    assert!(fx_rev_alloc.contains(&SessionEffect::PersistSnapshot));
    let rev_eff = rev.effective_allocated_passives("ice_shot_deadeye");
    assert!(!rev_eff.contains(&id_p15));
    assert!(rev_eff.contains(&id_as25));
    assert_eq!(rev.last_local_log_build_id, None);
}

#[test]
fn b1_bound_lv80_deadeye_post_login_map_tracks_allocate_and_refund() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_as25 = graph.node_by_string_id("attack_speed25").unwrap().skill_id;

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeEndgame".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));

    session.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    assert_eq!(session.last_local_log_build_id, None);

    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 79,
        zone_id: "MapSteppe".to_string(),
        seed: 201,
    }));
    assert_eq!(
        session.local_status.zone_id.as_deref(),
        Some("MapSteppe"),
        "B1: unique endgame Deadeye entering MapSteppe must update live zone"
    );
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye")
    );

    let fx_alloc = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attack_speed25".to_string(),
        name: "Attack Damage".to_string(),
    }));
    assert!(fx_alloc.contains(&SessionEffect::PersistSnapshot));
    let fx_refund = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(fx_refund.contains(&SessionEffect::PersistSnapshot));

    let eff = session.effective_allocated_passives("ice_shot_deadeye");
    assert!(
        eff.contains(&id_as25),
        "B1: MapSteppe allocate attack_speed25 must be tracked on ice_shot_deadeye"
    );
    assert!(
        !eff.contains(&id_p15),
        "B1: MapSteppe refund projectiles15 must be tracked on ice_shot_deadeye"
    );
    assert!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .is_empty()
    );
}

#[test]
fn o1_f1_incompatible_ascendancy_rejected_on_single_and_multi_build() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_gathering_winds = graph
        .node_by_string_id("AscendancyRanger1Notable3")
        .expect("Gathering Winds")
        .skill_id;
    assert_eq!(id_gathering_winds, 30);
    let id_pathfinder_node = graph
        .node_by_string_id("AscendancyRanger3Notable5")
        .expect("Pathfinder notable")
        .skill_id;
    let id_assassin_node = graph
        .node_by_string_id("AscendancyShadow1Notable5")
        .expect("Assassin notable")
        .skill_id;

    // 1. Single-build Assassin session: Deadeye `Gathering Winds` (node 30) MUST be rejected
    //    on BOTH string-id allocate and numeric allocate.
    let mut single = CompanionSession::new();
    single.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    single.builds.retain(|b| b.id == "eclipse_blade_assassin");
    assert_eq!(single.builds.len(), 1);

    let fx_str = single.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert!(
        fx_str.is_empty(),
        "F1: single-build Assassin must reject Deadeye Gathering Winds (node 30)"
    );
    assert!(
        !single
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_gathering_winds)
    );
    assert!(
        single
            .live_allocated_passives
            .get("eclipse_blade_assassin")
            .is_none_or(|s| !s.contains(&id_gathering_winds))
    );

    let fx_num = single.apply(SessionEvent::Log(LogEvent::PassiveAllocated {
        skill_id: id_gathering_winds,
        name: "Gathering Winds".to_string(),
    }));
    assert!(
        fx_num.is_empty(),
        "F1: single-build Assassin must also reject numeric PassiveAllocated(30)"
    );
    assert!(
        !single
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_gathering_winds)
    );

    // Refund ownership guard: refunding an unowned incompatible ascendancy node is a no-op,
    // while refunding an already-owned node cleanly removes it regardless of ascendancy.
    let fx_unowned_bad_refund =
        single.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
            string_id: "AscendancyRanger1Notable3".to_string(),
            name: "Gathering Winds".to_string(),
        }));
    assert!(
        fx_unowned_bad_refund.is_empty(),
        "F1: refunding unowned incompatible node 30 must be a no-op"
    );
    single
        .live_allocated_passives
        .entry("eclipse_blade_assassin".to_string())
        .or_default()
        .insert(id_gathering_winds);
    let fx_owned_refund = single.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert_eq!(
        fx_owned_refund,
        vec![SessionEffect::PersistSnapshot],
        "F1: refunding already-owned node 30 must cleanly remove it regardless of ascendancy"
    );
    assert!(
        !single.live_allocated_passives["eclipse_blade_assassin"].contains(&id_gathering_winds)
    );

    // Compatible Assassin ascendancy node IS accepted (allocate + refund).
    let fx_assn_ok = single.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyShadow1Notable5".to_string(),
        name: "Prospero's Blade".to_string(),
    }));
    assert_eq!(fx_assn_ok, vec![SessionEffect::PersistSnapshot]);
    assert!(
        single
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_assassin_node)
    );
    let fx_assn_refund = single.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "AscendancyShadow1Notable5".to_string(),
        name: "Prospero's Blade".to_string(),
    }));
    assert_eq!(fx_assn_refund, vec![SessionEffect::PersistSnapshot]);
    assert!(
        !single
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_assassin_node)
    );

    // 2. Multi-build session (Assassin active, Deadeye sibling): Deadeye node 30 is rejected
    //    on Assassin AND NEVER routed onto background Deadeye sibling!
    let mut multi = CompanionSession::new();
    multi.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    multi.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeMain".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    multi.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let fx_multi = multi.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert!(fx_multi.is_empty());
    assert!(
        !multi
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_gathering_winds)
    );
    assert!(
        !multi
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_gathering_winds),
        "O1/F1: incompatible ascendancy node must never route to background Deadeye sibling"
    );

    // 3. Same base class, different ascendancy: Pathfinder node rejected on Deadeye build,
    //    while Deadeye's own Gathering Winds (30) is accepted.
    multi.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let fx_pf = multi.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger3Notable5".to_string(),
        name: "Sustainable Practices".to_string(),
    }));
    assert!(
        fx_pf.is_empty(),
        "F1: Deadeye build must reject sibling Pathfinder ascendancy node"
    );
    assert!(
        !multi
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_pathfinder_node)
    );
    let fx_de = multi.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert_eq!(fx_de, vec![SessionEffect::PersistSnapshot]);
    assert!(
        multi
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_gathering_winds)
    );
}

#[test]
fn o1_f2_allocate_idempotent_on_active_build_and_never_spills_to_sibling() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_as25 = graph.node_by_string_id("attack_speed25").unwrap().skill_id;

    let mut session = CompanionSession::new();
    let (alt_deadeye_id, _) = session
        .duplicate_build_pack("ice_shot_deadeye")
        .expect("duplicate deadeye");
    session.apply(SessionEvent::SelectBuild {
        build_id: alt_deadeye_id.clone(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeAlt20".to_string(),
        class_name: "Deadeye".to_string(),
        level: 20,
    }));

    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeMain80".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert!(
        !session
            .effective_allocated_passives(&alt_deadeye_id)
            .contains(&id_p15)
    );
    assert!(
        !session
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_p15)
    );

    // Duplicate allocate while active already holds node via live_allocated_passives:
    // clean idempotent no-op, NEVER spills to same-class or cross-class sibling!
    session.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "HideoutShoreline".to_string(),
        seed: 202,
    }));
    let fx_dup_str = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(
        fx_dup_str.is_empty(),
        "F2: duplicate PassiveAllocatedByStringId must be an idempotent no-op"
    );
    let fx_dup_num = session.apply(SessionEvent::Log(LogEvent::PassiveAllocated {
        skill_id: id_p15,
        name: "Projectile Damage".to_string(),
    }));
    assert!(
        fx_dup_num.is_empty(),
        "F2: duplicate PassiveAllocated must be an idempotent no-op"
    );
    assert!(
        !session
            .effective_allocated_passives(&alt_deadeye_id)
            .contains(&id_p15),
        "F2: duplicate allocate must NEVER spill onto same-class sibling"
    );
    assert!(
        !session
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_p15),
        "F2: duplicate allocate must NEVER spill onto cross-class sibling"
    );
    assert_eq!(session.last_local_log_build_id, None);

    // Node already effectively held via manual.added -> idempotent no-op, zero sibling spill.
    session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_as25,
        taken: true,
    });
    let fx_manual_dup = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attack_speed25".to_string(),
        name: "Attack Damage".to_string(),
    }));
    assert!(
        fx_manual_dup.is_empty(),
        "F2: node already effectively held via manual.added must be an idempotent no-op"
    );
    assert!(
        !session
            .effective_allocated_passives(&alt_deadeye_id)
            .contains(&id_as25)
    );

    // Re-allocating a manually-unticked node (in raw live, in manual.removed -> NOT effectively
    // held) cleans up manual.removed on active build and restores effective ownership without
    // touching any sibling.
    session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_p15,
        taken: false,
    });
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    let fx_realloc = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert_eq!(fx_realloc, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert!(
        !session
            .manual_passive_overrides
            .get("ice_shot_deadeye")
            .is_some_and(|m| m.removed.contains(&id_p15))
    );
    assert!(
        !session
            .effective_allocated_passives(&alt_deadeye_id)
            .contains(&id_p15)
    );
}

#[test]
fn o1_f3_fresh_session_and_post_login_passive_behavior_identical_and_deterministic() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_as25 = graph.node_by_string_id("attack_speed25").unwrap().skill_id;

    let run_passive_probe = |session: &mut CompanionSession| {
        let fx_alloc = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
            string_id: "projectiles15".to_string(),
            name: "Projectile Damage".to_string(),
        }));
        assert_eq!(fx_alloc, vec![SessionEffect::PersistSnapshot]);
        assert!(
            session
                .effective_allocated_passives("ice_shot_deadeye")
                .contains(&id_p15)
        );
        let fx_alloc2 = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
            string_id: "attack_speed25".to_string(),
            name: "Attack Damage".to_string(),
        }));
        assert_eq!(fx_alloc2, vec![SessionEffect::PersistSnapshot]);
        let fx_refund = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
            string_id: "projectiles15".to_string(),
            name: "Projectile Damage".to_string(),
        }));
        assert_eq!(fx_refund, vec![SessionEffect::PersistSnapshot]);
        assert_eq!(
            session.effective_allocated_passives("ice_shot_deadeye"),
            BTreeSet::from([id_as25])
        );
        assert!(
            session
                .effective_allocated_passives("eclipse_blade_assassin")
                .is_empty()
        );
    };

    // Scenario 1: Fresh session (zero LevelUp, zero LoginScreenConnected), default multi-build.
    let mut fresh = CompanionSession::new();
    fresh.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    run_passive_probe(&mut fresh);
    assert_eq!(fresh.last_local_log_build_id, None);

    // Scenario 2: Post-LoginScreenConnected -> HideoutShoreline on unbound active build.
    let mut post_login_hideout = CompanionSession::new();
    post_login_hideout.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    post_login_hideout.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    post_login_hideout.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "HideoutShoreline".to_string(),
        seed: 301,
    }));
    run_passive_probe(&mut post_login_hideout);
    assert_eq!(post_login_hideout.last_local_log_build_id, None);

    // Scenario 3: Post-LoginScreenConnected -> explicit SelectBuild -> campaign zone transition.
    let mut post_login_select = CompanionSession::new();
    post_login_select.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    post_login_select.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    post_login_select.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 20,
        zone_id: "G2_town".to_string(),
        seed: 302,
    }));
    run_passive_probe(&mut post_login_select);
    assert_eq!(post_login_select.last_local_log_build_id, None);

    // Scenario 4: Single unbound build after LoginScreenConnected -> MapSteppe.
    let mut single_map = CompanionSession::new();
    single_map.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    single_map.builds.retain(|b| b.id == "ice_shot_deadeye");
    single_map.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    single_map.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 79,
        zone_id: "MapSteppe".to_string(),
        seed: 303,
    }));
    run_passive_probe(&mut single_map);

    // Scenario 5: Empty build list (no active build) -> clean no-op.
    let mut empty = CompanionSession::new();
    let all_ids: Vec<String> = empty.builds.iter().map(|b| b.id.clone()).collect();
    for id in all_ids {
        empty.apply(SessionEvent::DeleteBuildPack { build_id: id });
    }
    assert!(empty.active_build().is_none());
    assert!(
        empty
            .apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
                string_id: "projectiles15".to_string(),
                name: "Projectile Damage".to_string(),
            }))
            .is_empty()
    );
    assert!(
        empty
            .apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
                string_id: "projectiles15".to_string(),
                name: "Projectile Damage".to_string(),
            }))
            .is_empty()
    );
}

#[test]
fn o1_f4_unowned_and_manually_unticked_refund_is_strict_noop() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_attr28 = graph.node_by_string_id("attributes28").unwrap().skill_id;
    let id_es5 = graph
        .node_by_string_id("energy_shield_recovery5")
        .unwrap()
        .skill_id;

    // Set up sibling Assassin holding both `attributes28` and `energy_shield_recovery5`.
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowAlt13".to_string(),
        class_name: "Shadow".to_string(),
        level: 13,
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attributes28".to_string(),
        name: "Attribute".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "energy_shield_recovery5".to_string(),
        name: "Energy Shield Delay".to_string(),
    }));

    // Set up active Deadeye holding `attributes28` in raw live, then manually unticked
    // (`manual.removed`), and NOT holding `energy_shield_recovery5` at all.
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeMain80".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attributes28".to_string(),
        name: "Attribute".to_string(),
    }));
    session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_attr28,
        taken: false,
    });
    assert!(session.live_allocated_passives["ice_shot_deadeye"].contains(&id_attr28));
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_attr28)
    );
    assert!(session.has_manual_passive_overrides("ice_shot_deadeye"));

    let live_before = session.live_allocated_passives.clone();
    let manual_before = session.manual_passive_overrides.clone();

    // 1. Refund of completely unowned node (`energy_shield_recovery5`, owned by sibling):
    //    strict no-op on active build AND never touches sibling!
    let fx_unowned = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "energy_shield_recovery5".to_string(),
        name: "Energy Shield Delay".to_string(),
    }));
    assert!(
        fx_unowned.is_empty(),
        "F4: refund of completely unowned node must be a strict no-op"
    );
    assert_eq!(session.live_allocated_passives, live_before);
    assert_eq!(session.manual_passive_overrides, manual_before);
    assert!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_es5),
        "O1/F4: refund on active build must never remove node from sibling"
    );

    // 2. Refund of manually-unticked node (`attributes28`, present in raw live AND manual.removed,
    //    so NOT effectively held on active build, and also held on sibling):
    //    strict no-op! Must NEVER clear raw `live_allocated_passives` or `manual.removed`!
    let fx_unticked = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "attributes28".to_string(),
        name: "Attribute".to_string(),
    }));
    assert!(
        fx_unticked.is_empty(),
        "F4: refund of manually-unticked node must be a strict no-op"
    );
    assert_eq!(
        session.live_allocated_passives, live_before,
        "F4: refund of manually-unticked node must NEVER clear raw live_allocated_passives"
    );
    assert_eq!(
        session.manual_passive_overrides, manual_before,
        "F4: refund of manually-unticked node must NEVER mutate manual_passive_overrides"
    );
    assert!(session.has_manual_passive_overrides("ice_shot_deadeye"));
    assert!(
        session
            .effective_allocated_passives("eclipse_blade_assassin")
            .contains(&id_attr28),
        "O1/F4: refund of manually-unticked node must never touch sibling"
    );
}

#[test]
fn o1_passive_events_never_mutate_routing_zone_or_act_and_preserve_g1_5_disambiguation() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_as25 = graph.node_by_string_id("attack_speed25").unwrap().skill_id;
    let id_attr28 = graph.node_by_string_id("attributes28").unwrap().skill_id;

    let mut session = CompanionSession::new();

    // Establish Lv 13 ShadowLow in Act 1 (`G1_town`).
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowAlt13".to_string(),
        class_name: "Shadow".to_string(),
        level: 13,
    }));
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 15,
        zone_id: "G1_town".to_string(),
        seed: 31,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell Encampment".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attributes28".to_string(),
        name: "Attribute".to_string(),
    }));

    // Establish Lv 80 DeadeyeMain80 in Act 4 (`G4_town` / Kingsmarch).
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeMain80".to_string(),
        class_name: "Deadeye".to_string(),
        level: 80,
    }));
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 53,
        zone_id: "G4_town".to_string(),
        seed: 32,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Kingsmarch".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));

    // Login -> HideoutShoreline (N1 deferred: Deadeye keeps G4_town / Kingsmarch / Act 4).
    session.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    assert_eq!(session.last_local_log_build_id, None);
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "HideoutShoreline".to_string(),
        seed: 33,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Shoreline Hideout".to_string(),
    }));
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G4_town"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Kingsmarch")
    );

    // Allocate + refund passives in Hideout on active Deadeye:
    // MUST NOT clear `awaiting_character_after_login`, MUST NOT set `last_local_log_build_id`,
    // and MUST NOT touch any build's zone/Act or Assassin's passives!
    let fx_alloc = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attack_speed25".to_string(),
        name: "Attack Damage".to_string(),
    }));
    assert_eq!(fx_alloc, vec![SessionEffect::PersistSnapshot]);
    let fx_refund = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert_eq!(fx_refund, vec![SessionEffect::PersistSnapshot]);

    assert_eq!(
        session.last_local_log_build_id, None,
        "O1: hideout passive allocate/refund must never set last_local_log_build_id"
    );
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G4_town"));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Kingsmarch")
    );
    assert_eq!(
        session.build_progress["ice_shot_deadeye"].last_campaign_act,
        Some(4)
    );
    assert_eq!(
        session.effective_allocated_passives("ice_shot_deadeye"),
        BTreeSet::from([id_as25])
    );
    assert_eq!(
        session.effective_allocated_passives("eclipse_blade_assassin"),
        BTreeSet::from([id_attr28])
    );

    // Now Lv 13 alt enters `G1_5` (area level 7): because passive events NEVER cleared
    // `awaiting_character_after_login`, post-login level disambiguation STILL routes `G1_5`
    // to Assassin, suggests switching, and preserves Deadeye's `G4_town` / Act 4!
    let fx_g1_5 = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 7,
        zone_id: "G1_5".to_string(),
        seed: 34,
    }));
    assert!(
        fx_g1_5.iter().any(|e| matches!(
            e,
            SessionEffect::SuggestBuildSwitch {
                suggested_build_id,
                level: 13,
                ..
            } if suggested_build_id == "eclipse_blade_assassin"
        )),
        "O1: G1_5 after hideout passive event must still suggest switching to Lv 13 Assassin"
    );
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("eclipse_blade_assassin")
    );
    assert_eq!(
        session.build_progress["eclipse_blade_assassin"]
            .zone_id
            .as_deref(),
        Some("G1_5")
    );
    assert_eq!(
        session.build_progress["eclipse_blade_assassin"].last_campaign_act,
        Some(1)
    );
    assert_eq!(
        session.local_status.zone_id.as_deref(),
        Some("G4_town"),
        "O1: Deadeye's G4_town must remain preserved after alt enters G1_5"
    );
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Kingsmarch")
    );
    assert_eq!(
        session.build_progress["ice_shot_deadeye"].last_campaign_act,
        Some(4)
    );
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
}

#[test]
fn o1_base_only_ranger_import_ascendancy_guard_respects_confirmed_log_class() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_deadeye_30 = graph
        .node_by_string_id("AscendancyRanger1Notable3")
        .expect("Deadeye node 30")
        .skill_id;
    assert_eq!(id_deadeye_30, 30);
    let id_pathfinder_40 = graph
        .node_by_string_id("AscendancyRanger3Notable5")
        .expect("Pathfinder node 40")
        .skill_id;
    assert_eq!(id_pathfinder_40, 40);
    let id_assassin = graph
        .node_by_string_id("AscendancyShadow1Notable5")
        .expect("Assassin notable")
        .skill_id;
    let id_amazon = graph
        .node_by_string_id("AscendancyHuntress2Notable3")
        .expect("Amazon notable")
        .skill_id;

    let mut base_ranger = bundled_build_pack_by_id("ice_shot_deadeye").expect("deadeye preset");
    base_ranger.id = "base_ranger_import".to_string();
    base_ranger.name = "Base Ranger Import".to_string();
    base_ranger.ascendancy = None;
    base_ranger.character_name = None;
    base_ranger.accepted_class_names = vec![
        "Ranger".to_string(),
        "Deadeye".to_string(),
        "Pathfinder".to_string(),
    ];

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::RegisterBuildPack {
        pack: base_ranger,
        select: true,
    });
    assert_eq!(session.active_build_id, "base_ranger_import");

    // 1. Before any LevelUp (log_class == None): both Ranger ascendancies (Pathfinder 40,
    //    Deadeye 30) are accepted, while unrelated base classes (Assassin, Amazon) are rejected.
    assert!(
        session
            .apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
                string_id: "AscendancyShadow1Notable5".to_string(),
                name: "Prospero's Blade".to_string(),
            }))
            .is_empty(),
        "base-only Ranger import must reject unrelated Assassin ascendancy"
    );
    assert!(
        session
            .apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
                string_id: "AscendancyHuntress2Notable3".to_string(),
                name: "Amazon Notable".to_string(),
            }))
            .is_empty(),
        "base-only Ranger import must reject unrelated Amazon ascendancy"
    );
    assert!(
        !session
            .effective_allocated_passives("base_ranger_import")
            .contains(&id_assassin)
    );
    assert!(
        !session
            .effective_allocated_passives("base_ranger_import")
            .contains(&id_amazon)
    );

    let fx_pf_pre = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger3Notable5".to_string(),
        name: "Sustainable Practices".to_string(),
    }));
    assert_eq!(
        fx_pf_pre,
        vec![SessionEffect::PersistSnapshot],
        "base-only Ranger import before ascendancy LevelUp must accept Pathfinder node 40"
    );
    let fx_de_pre = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert_eq!(
        fx_de_pre,
        vec![SessionEffect::PersistSnapshot],
        "base-only Ranger import before ascendancy LevelUp must accept Deadeye node 30"
    );
    assert!(
        session
            .effective_allocated_passives("base_ranger_import")
            .contains(&id_pathfinder_40)
    );
    assert!(
        session
            .effective_allocated_passives("base_ranger_import")
            .contains(&id_deadeye_30)
    );

    // Refund both before testing base-class and ascendancy LevelUps.
    session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "AscendancyRanger3Notable5".to_string(),
        name: "Sustainable Practices".to_string(),
    }));
    session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));

    // 2. Base-class LevelUp (`log_class = Some("Ranger")`): still not an ascendancy, so both
    //    Ranger ascendancies remain allowed while unrelated classes stay rejected.
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerSolo".to_string(),
        class_name: "Ranger".to_string(),
        level: 22,
    }));
    assert_eq!(
        session
            .build_progress
            .get("base_ranger_import")
            .and_then(|p| p.class_name.as_deref()),
        Some("Ranger")
    );
    assert_eq!(
        session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
            string_id: "AscendancyRanger3Notable5".to_string(),
            name: "Sustainable Practices".to_string(),
        })),
        vec![SessionEffect::PersistSnapshot]
    );
    session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "AscendancyRanger3Notable5".to_string(),
        name: "Sustainable Practices".to_string(),
    }));

    // 3. Confirmed Pathfinder LevelUp (`log_class = Some("Pathfinder")`):
    //    MUST enforce Pathfinder -> accept node 40, REJECT Deadeye node 30 and Assassin!
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerSolo".to_string(),
        class_name: "Pathfinder".to_string(),
        level: 25,
    }));
    assert_eq!(
        session
            .build_progress
            .get("base_ranger_import")
            .and_then(|p| p.class_name.as_deref()),
        Some("Pathfinder")
    );

    let fx_pf_post = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger3Notable5".to_string(),
        name: "Sustainable Practices".to_string(),
    }));
    assert_eq!(
        fx_pf_post,
        vec![SessionEffect::PersistSnapshot],
        "confirmed Pathfinder log_class must accept Pathfinder node 40"
    );
    assert!(
        session
            .effective_allocated_passives("base_ranger_import")
            .contains(&id_pathfinder_40)
    );

    let fx_de_post_str = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert!(
        fx_de_post_str.is_empty(),
        "confirmed Pathfinder log_class must reject Deadeye node 30 (string id)"
    );
    let fx_de_post_num = session.apply(SessionEvent::Log(LogEvent::PassiveAllocated {
        skill_id: id_deadeye_30,
        name: "Gathering Winds".to_string(),
    }));
    assert!(
        fx_de_post_num.is_empty(),
        "confirmed Pathfinder log_class must reject Deadeye node 30 (numeric id)"
    );
    assert!(
        !session
            .effective_allocated_passives("base_ranger_import")
            .contains(&id_deadeye_30)
    );
    assert!(
        session
            .apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
                string_id: "AscendancyShadow1Notable5".to_string(),
                name: "Prospero's Blade".to_string(),
            }))
            .is_empty(),
        "confirmed Pathfinder log_class must reject unrelated Assassin node"
    );
}

#[test]
fn o1_single_unbound_build_passive_before_login_routes_post_login_map_steppe() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;

    // 1. Single unbound build (level = 1, character_name = None) allocates a passive BEFORE
    //    first login, then receives LoginScreenConnected -> MapSteppe (area_level 79).
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.builds.retain(|b| b.id == "ice_shot_deadeye");
    assert_eq!(session.builds.len(), 1);
    assert_eq!(session.local_status.character_name, None);
    assert_eq!(session.local_status.level, 1);

    let fx_alloc = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert_eq!(fx_alloc, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );

    session.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    assert_eq!(session.last_local_log_build_id, None);

    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 79,
        zone_id: "MapSteppe".to_string(),
        seed: 401,
    }));
    assert_eq!(
        session.local_status.zone_id.as_deref(),
        Some("MapSteppe"),
        "single unbound build zone must update to MapSteppe"
    );
    assert_eq!(session.local_status.area_level, Some(79));
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye"),
        "single unbound build must route last_local_log_build_id to sole build"
    );
    assert_eq!(
        session
            .build_progress
            .get("ice_shot_deadeye")
            .and_then(|p| p.zone_id.as_deref()),
        Some("MapSteppe")
    );

    // 2. Bound single-build level-mismatch protection must remain intact: a confirmed Lv 13
    //    build must still defer an endgame MapSteppe (Lv 79) after LoginScreenConnected.
    let mut bound_low = CompanionSession::new();
    bound_low.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    bound_low.builds.retain(|b| b.id == "ice_shot_deadeye");
    bound_low.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "LowRanger".to_string(),
        class_name: "Ranger".to_string(),
        level: 13,
    }));
    bound_low.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 15,
        zone_id: "G1_town".to_string(),
        seed: 402,
    }));
    bound_low.apply(SessionEvent::Log(LogEvent::LoginScreenConnected));
    bound_low.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 79,
        zone_id: "MapSteppe".to_string(),
        seed: 403,
    }));
    assert_eq!(
        bound_low.local_status.zone_id.as_deref(),
        Some("G1_town"),
        "confirmed Lv 13 single build must still reject mismatched post-login MapSteppe (Lv 79)"
    );
    assert_eq!(bound_low.last_local_log_build_id, None);
}

#[test]
fn o1_passive_refund_removes_already_owned_node_after_ascendancy_confirmation() {
    let graph = load_embedded_tree().expect("embedded tree");
    let id_deadeye_30 = graph
        .node_by_string_id("AscendancyRanger1Notable3")
        .expect("Deadeye node 30")
        .skill_id;
    assert_eq!(id_deadeye_30, 30);

    let mut base_ranger = bundled_build_pack_by_id("ice_shot_deadeye").expect("deadeye preset");
    base_ranger.id = "base_ranger_refund_test".to_string();
    base_ranger.name = "Base Ranger Refund Test".to_string();
    base_ranger.ascendancy = None;
    base_ranger.character_name = None;
    base_ranger.accepted_class_names = vec![
        "Ranger".to_string(),
        "Deadeye".to_string(),
        "Pathfinder".to_string(),
    ];

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::RegisterBuildPack {
        pack: base_ranger,
        select: true,
    });
    assert_eq!(session.active_build_id, "base_ranger_refund_test");

    // 1. Before ascendancy confirmation, Deadeye node 30 is owned on the base-only Ranger build.
    let fx_alloc_pre = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert_eq!(fx_alloc_pre, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session
            .effective_allocated_passives("base_ranger_refund_test")
            .contains(&id_deadeye_30)
    );
    assert!(
        session
            .live_allocated_passives
            .get("base_ranger_refund_test")
            .is_some_and(|set| set.contains(&id_deadeye_30))
    );

    // 2. Pathfinder is subsequently confirmed via `log_class` (`LevelUp` as Pathfinder).
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerRespec".to_string(),
        class_name: "Pathfinder".to_string(),
        level: 25,
    }));
    assert_eq!(
        session
            .build_progress
            .get("base_ranger_refund_test")
            .and_then(|p| p.class_name.as_deref()),
        Some("Pathfinder")
    );

    // 3. Refunding already-owned Deadeye node 30 cleanly removes it from effective and live passives
    //    despite the newly confirmed Pathfinder ascendancy.
    let fx_refund = session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert_eq!(
        fx_refund,
        vec![SessionEffect::PersistSnapshot],
        "refunding already-owned Deadeye node 30 after Pathfinder confirmation must succeed"
    );
    assert!(
        !session
            .effective_allocated_passives("base_ranger_refund_test")
            .contains(&id_deadeye_30),
        "Deadeye node 30 must be removed from effective passives after refund"
    );
    assert!(
        !session
            .live_allocated_passives
            .get("base_ranger_refund_test")
            .is_some_and(|set| set.contains(&id_deadeye_30)),
        "Deadeye node 30 must be removed from live passives after refund"
    );

    // 4. Re-allocating Deadeye node 30 afterward is still rejected by the ascendancy guard.
    let fx_realloc_str = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "AscendancyRanger1Notable3".to_string(),
        name: "Gathering Winds".to_string(),
    }));
    assert!(
        fx_realloc_str.is_empty(),
        "allocating Deadeye node 30 after Pathfinder confirmation must still be rejected (string id)"
    );
    let fx_realloc_num = session.apply(SessionEvent::Log(LogEvent::PassiveAllocated {
        skill_id: id_deadeye_30,
        name: "Gathering Winds".to_string(),
    }));
    assert!(
        fx_realloc_num.is_empty(),
        "allocating Deadeye node 30 after Pathfinder confirmation must still be rejected (numeric id)"
    );
    assert!(
        !session
            .effective_allocated_passives("base_ranger_refund_test")
            .contains(&id_deadeye_30)
    );

    // 5. A second refund when node 30 is no longer owned is a strict no-op.
    let fx_second_refund =
        session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
            string_id: "AscendancyRanger1Notable3".to_string(),
            name: "Gathering Winds".to_string(),
        }));
    assert!(
        fx_second_refund.is_empty(),
        "second refund of unowned Deadeye node 30 must be a strict no-op"
    );
}

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{
    BonusKey, BuildImportInput, BuildSource, CompanionSession, EquippedSlot,
    ManualPassiveOverrides, PlayerSlot, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionEffect,
    SessionEvent, bundled_build_pack_by_id, bundled_build_packs, canonicalize_legacy_build_id,
    import_build, is_starter_build_id, load_embedded_tree, load_session,
    load_session_with_migration_flag, realistic_campaign_main_passive_budget,
    sanitize_display_name, save_session_atomic,
};
use tempfile::TempDir;

fn encode_pob2_xml(xml: &str) -> String {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).expect("zlib write");
    let compressed = enc.finish().expect("zlib finish");
    URL_SAFE.encode(compressed)
}

#[test]
fn editable_player_and_partner_names_sanitize_persist_and_preserve_wire_compatibility() {
    // 1. Default display names are generic while CRDT writer_id stays wire-compatible.
    assert_eq!(PlayerSlot::David.display_name(), "Player 1");
    assert_eq!(PlayerSlot::Dj.display_name(), "Partner");
    assert_eq!(PlayerSlot::David.as_writer_id(), "david");
    assert_eq!(PlayerSlot::Dj.as_writer_id(), "dj");

    // 2. BonusKey accepts legacy + generic read aliases and always serializes to wire tokens.
    for (raw, expected_slot, expected_ser) in [
        ("\"b1:david\"", PlayerSlot::David, "\"b1:david\""),
        ("\"b1:David\"", PlayerSlot::David, "\"b1:david\""),
        ("\"b1:Player1\"", PlayerSlot::David, "\"b1:david\""),
        ("\"b1:p1\"", PlayerSlot::David, "\"b1:david\""),
        ("\"b2:dj\"", PlayerSlot::Dj, "\"b2:dj\""),
        ("\"b2:Dj\"", PlayerSlot::Dj, "\"b2:dj\""),
        ("\"b2:DJ\"", PlayerSlot::Dj, "\"b2:dj\""),
        ("\"b2:Player2\"", PlayerSlot::Dj, "\"b2:dj\""),
        ("\"b2:p2\"", PlayerSlot::Dj, "\"b2:dj\""),
    ] {
        let key: BonusKey = serde_json::from_str(raw).expect("parse BonusKey alias");
        assert_eq!(key.player_slot, expected_slot, "alias {raw}");
        let roundtrip = serde_json::to_string(&key).expect("serialize BonusKey");
        assert_eq!(roundtrip, expected_ser, "wire format for {raw}");
    }

    // 3. Sanitization trims, strips control chars, and enforces scalar char cap.
    assert_eq!(
        sanitize_display_name("  \x07Alex\n\t  ", 32).as_deref(),
        Some("Alex")
    );
    assert_eq!(sanitize_display_name("   \n\r\t  ", 32), None);
    let long_name = "é".repeat(50);
    assert_eq!(
        sanitize_display_name(&long_name, 32)
            .unwrap()
            .chars()
            .count(),
        32
    );

    // 4. UpdatePlayerNames persists across atomic save/reload and reverts to defaults on empty.
    let mut session = CompanionSession::new(PlayerSlot::David);
    assert_eq!(session.effective_local_name(), "Player 1");
    assert_eq!(session.effective_partner_name(), "Partner");
    assert_eq!(session.display_name_for_slot(PlayerSlot::David), "Player 1");
    assert_eq!(session.display_name_for_slot(PlayerSlot::Dj), "Partner");

    let fx = session.apply(SessionEvent::UpdatePlayerNames {
        local_name: "  Alex\x1b  ".to_string(),
        partner_name: format!("  Sam{}  ", "x".repeat(40)),
    });
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.effective_local_name(), "Alex");
    assert_eq!(session.effective_partner_name().chars().count(), 32);
    assert!(session.effective_partner_name().starts_with("Sam"));
    assert_eq!(session.display_name_for_slot(PlayerSlot::David), "Alex");

    let dir = TempDir::new().expect("tempdir");
    save_session_atomic(dir.path(), &session).expect("save");
    let mut reloaded = load_session(dir.path()).expect("load").expect("session");
    assert_eq!(reloaded.effective_local_name(), "Alex");
    assert_eq!(reloaded.effective_partner_name().chars().count(), 32);

    // Clearing reverts cleanly to "Player 1" / "Partner".
    let fx_clear = reloaded.apply(SessionEvent::UpdatePlayerNames {
        local_name: "   ".to_string(),
        partner_name: "\n\t".to_string(),
    });
    assert!(fx_clear.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(reloaded.local_player_name, None);
    assert_eq!(reloaded.partner_name, None);
    assert_eq!(reloaded.effective_local_name(), "Player 1");
    assert_eq!(reloaded.effective_partner_name(), "Partner");
}

#[test]
fn v026_live_shaped_state_migrates_losslessly_once_and_preserves_all_progress() {
    assert_eq!(
        canonicalize_legacy_build_id("david_deadeye"),
        "ice_shot_deadeye"
    );
    assert_eq!(
        canonicalize_legacy_build_id("david_assassin"),
        "eclipse_blade_assassin"
    );
    assert_eq!(
        canonicalize_legacy_build_id("dj_huntress"),
        "minion_army_spirit_walker"
    );
    assert_eq!(canonicalize_legacy_build_id("custom_pob"), "custom_pob");
    assert!(is_starter_build_id("ice_shot_deadeye"));
    assert!(is_starter_build_id("eclipse_blade_assassin"));
    assert!(is_starter_build_id("minion_army_spirit_walker"));
    assert!(!is_starter_build_id("david_deadeye"));

    // Build a realistic v0.2.6 session snapshot using legacy starter IDs and dj_p* milestones,
    // matching live state.json (schema_version = 1, bonuses_migrated_v024 = true, v030 absent).
    let mut legacy = CompanionSession::new(PlayerSlot::David);
    let deadeye_pack = bundled_build_pack_by_id("david_deadeye").expect("alias lookup");
    assert_eq!(deadeye_pack.id, "ice_shot_deadeye");

    // Mutate into exact legacy v0.2.6 representation.
    legacy.v030_presets_migrated = false;
    legacy.bonuses_migrated_v024 = true;
    legacy.active_build_id = "david_deadeye".to_string();
    legacy.last_local_log_build_id = Some("david_deadeye".to_string());
    legacy.local_status.character_name = Some("RangerHero".to_string());
    legacy.local_status.class_name = Some("Deadeye".to_string());
    legacy.local_status.level = 33;
    legacy.local_status.zone_id = Some("G3_1".to_string());
    legacy.local_status.friendly_zone = Some("Sandswept Marsh".to_string());
    legacy.local_status.area_level = Some(33);
    legacy.local_status.build_id = Some("david_deadeye".to_string());
    legacy.local_status.build_name = Some("Ice Shot Arrow Deadeye".to_string());
    legacy.base_filter_path = Some(PathBuf::from(r"C:\Filters\NeverSink_1_0.filter"));

    for pack in &mut legacy.builds {
        match pack.id.as_str() {
            "ice_shot_deadeye" => {
                pack.id = "david_deadeye".to_string();
                pack.character_name = Some("RangerHero".to_string());
                for b in &mut pack.brackets {
                    b.id = b.id.replace("ice_shot_deadeye_", "david_deadeye_");
                }
                pack.brackets[2].vendor_regex = "dualstring|custom|cold".to_string();
                pack.brackets[2].notes = "Custom Act 2-3 deadeye note.".to_string();
                pack.brackets[0].passive_priority[0].allocated = true;
            }
            "eclipse_blade_assassin" => {
                pack.id = "david_assassin".to_string();
                pack.character_name = Some("NemBlade".to_string());
                for b in &mut pack.brackets {
                    b.id = b.id.replace("eclipse_blade_assassin_", "david_assassin_");
                }
            }
            "minion_army_spirit_walker" => {
                pack.id = "dj_huntress".to_string();
                for b in &mut pack.brackets {
                    b.id = b.id.replace("minion_army_spirit_walker_", "dj_huntress_");
                    for m in &mut b.passive_priority {
                        m.id = m.id.replace("sw_p", "dj_p");
                    }
                }
                pack.brackets[0].passive_priority[0].allocated = true;
            }
            _ => {}
        }
    }

    // Legacy keyed maps.
    legacy.bonuses_by_build.insert(
        "david_deadeye".to_string(),
        BTreeSet::from(["b1".to_string(), "b2".to_string(), "b7".to_string()]),
    );
    legacy.live_allocated_passives.insert(
        "david_deadeye".to_string(),
        BTreeSet::from([56651, 35234, 6789]),
    );
    legacy
        .live_allocated_passives
        .insert("david_assassin".to_string(), BTreeSet::from([44683]));
    legacy.manual_passive_overrides.insert(
        "david_deadeye".to_string(),
        ManualPassiveOverrides {
            added: BTreeSet::from([28992]),
            removed: BTreeSet::from([6789]),
        },
    );
    // Paste equipped gear under legacy key.
    legacy.apply(SessionEvent::PasteEquippedGear {
        raw_text: "Item Class: Bows\nRarity: Rare\nFrost String\nDualstring Bow\n--------\nRequires: Level 28\n--------\n+25% increased Attack Speed\n".to_string(),
        target_slot: None,
        now_ms: 42_000,
    });
    assert!(legacy.equipped_gear.contains_key("david_deadeye"));

    // Serialize removing v030_presets_migrated just like a real v0.2.6 file on disk.
    let mut raw_json = serde_json::to_value(&legacy).expect("serialize legacy");
    raw_json
        .as_object_mut()
        .unwrap()
        .remove("v030_presets_migrated");
    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&raw_json).unwrap(),
    )
    .expect("write v0.2.6 state.json");

    // First load MUST migrate once and return migrated == true.
    let (migrated_session, did_migrate) = load_session_with_migration_flag(dir.path())
        .expect("load migrated")
        .expect("session present");
    assert!(did_migrate, "v0.2.6 -> v0.3.0 migration must run once");
    assert!(migrated_session.v030_presets_migrated);
    assert_eq!(migrated_session.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(migrated_session.active_build_id, "ice_shot_deadeye");
    assert_eq!(
        migrated_session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye")
    );
    assert_eq!(
        migrated_session.local_status.build_id.as_deref(),
        Some("ice_shot_deadeye")
    );
    assert_eq!(
        migrated_session.base_filter_path,
        Some(PathBuf::from(r"C:\Filters\NeverSink_1_0.filter"))
    );

    // All 3 starter packs renamed cleanly with zero legacy IDs remaining.
    let ids: Vec<&str> = migrated_session
        .builds
        .iter()
        .map(|b| b.id.as_str())
        .collect();
    assert!(ids.contains(&"ice_shot_deadeye"));
    assert!(ids.contains(&"eclipse_blade_assassin"));
    assert!(ids.contains(&"minion_army_spirit_walker"));
    assert!(!ids.contains(&"david_deadeye"));
    assert!(!ids.contains(&"david_assassin"));
    assert!(!ids.contains(&"dj_huntress"));

    // Preserved character binding, custom regex/note, milestone allocation, sw_p* rename.
    let dd = migrated_session
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(dd.character_name.as_deref(), Some("RangerHero"));
    assert_eq!(dd.brackets[0].id, "ice_shot_deadeye_b1");
    assert!(dd.brackets[0].passive_priority[0].allocated);
    assert_eq!(dd.brackets[2].vendor_regex, "dualstring|custom|cold");
    assert_eq!(dd.brackets[2].notes, "Custom Act 2-3 deadeye note.");

    let sw = migrated_session
        .builds
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap();
    assert_eq!(sw.brackets[0].id, "minion_army_spirit_walker_b1");
    assert_eq!(sw.brackets[0].passive_priority[0].id, "sw_p1");
    assert!(sw.brackets[0].passive_priority[0].allocated);

    // Preserved per-build maps cleanly re-keyed.
    assert!(migrated_session.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(migrated_session.is_build_bonus_claimed("ice_shot_deadeye", "b2"));
    assert!(migrated_session.is_build_bonus_claimed("ice_shot_deadeye", "b7"));
    assert!(
        !migrated_session
            .bonuses_by_build
            .contains_key("david_deadeye")
    );

    assert!(
        migrated_session
            .equipped_gear
            .get("ice_shot_deadeye")
            .is_some_and(|m| m.contains_key(&EquippedSlot::Weapon))
    );
    assert!(!migrated_session.equipped_gear.contains_key("david_deadeye"));

    assert_eq!(
        migrated_session
            .live_allocated_passives
            .get("ice_shot_deadeye"),
        Some(&BTreeSet::from([56651, 35234, 6789]))
    );
    assert_eq!(
        migrated_session
            .live_allocated_passives
            .get("eclipse_blade_assassin"),
        Some(&BTreeSet::from([44683]))
    );
    let eff = migrated_session.effective_allocated_passives("ice_shot_deadeye");
    assert!(eff.contains(&56651));
    assert!(eff.contains(&28992));
    assert!(!eff.contains(&6789));

    // Persist and reload -> idempotent (did_migrate == false, state preserved).
    save_session_atomic(dir.path(), &migrated_session).expect("save migrated");
    let (reloaded, did_migrate_2) = load_session_with_migration_flag(dir.path())
        .expect("reload")
        .expect("session");
    assert!(
        !did_migrate_2,
        "second load must be a no-op for v0.3.0 migration"
    );
    assert_eq!(reloaded.active_build_id, "ice_shot_deadeye");
    assert_eq!(reloaded.bonuses_by_build, migrated_session.bonuses_by_build);
    assert_eq!(reloaded.equipped_gear, migrated_session.equipped_gear);
    assert_eq!(
        reloaded.manual_passive_overrides,
        migrated_session.manual_passive_overrides
    );
}

#[test]
fn v030_migration_merges_colliding_legacy_and_canonical_entries_without_data_loss() {
    let mut session = CompanionSession::new(PlayerSlot::David);
    session.v030_presets_migrated = false;

    // Duplicate pack: canonical ice_shot_deadeye + legacy david_deadeye with extra character binding.
    let mut legacy_dd = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    legacy_dd.id = "david_deadeye".to_string();
    legacy_dd.character_name = Some("LegacyArcher".to_string());
    legacy_dd.brackets[0].passive_priority[0].allocated = true;
    session.builds.push(legacy_dd);

    session.bonuses_by_build.insert(
        "david_deadeye".to_string(),
        BTreeSet::from(["b1".to_string(), "b2".to_string()]),
    );
    session.bonuses_by_build.insert(
        "ice_shot_deadeye".to_string(),
        BTreeSet::from(["b2".to_string(), "b5".to_string()]),
    );

    session
        .live_allocated_passives
        .insert("david_deadeye".to_string(), BTreeSet::from([100, 200]));
    session
        .live_allocated_passives
        .insert("ice_shot_deadeye".to_string(), BTreeSet::from([200, 300]));

    session.manual_passive_overrides.insert(
        "david_deadeye".to_string(),
        ManualPassiveOverrides {
            added: BTreeSet::from([11, 22]),
            removed: BTreeSet::from([33]),
        },
    );
    session.manual_passive_overrides.insert(
        "ice_shot_deadeye".to_string(),
        ManualPassiveOverrides {
            added: BTreeSet::from([44]),
            removed: BTreeSet::from([22]), // canonical removes 22 -> beats legacy added 22
        },
    );

    // Colliding equipped gear: canonical has Boots; legacy has Boots (must NOT clobber) + Weapon (must merge).
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::PasteEquippedGear {
        raw_text: "Item Class: Boots\nRarity: Rare\nCanonical Steps\nRawhide Boots\n--------\nRequires: Level 12\n--------\n+30 to maximum Life\n".to_string(),
        target_slot: None,
        now_ms: 1000,
    });
    let canonical_boots = session.equipped_gear["ice_shot_deadeye"][&EquippedSlot::Boots].clone();
    let mut legacy_boots = canonical_boots.clone();
    legacy_boots.item_name = "Legacy Old Boots".to_string();
    let mut legacy_weapon = canonical_boots.clone();
    legacy_weapon.slot = EquippedSlot::Weapon;
    legacy_weapon.item_name = "Legacy Bow".to_string();
    let mut leg_map = BTreeMap::new();
    leg_map.insert(EquippedSlot::Boots, legacy_boots);
    leg_map.insert(EquippedSlot::Weapon, legacy_weapon);
    session
        .equipped_gear
        .insert("david_deadeye".to_string(), leg_map);

    assert!(session.migrate_v030_legacy_build_ids());

    // Zero duplicate packs; character_name and milestone allocation preserved.
    let dd_packs: Vec<_> = session
        .builds
        .iter()
        .filter(|b| b.id == "ice_shot_deadeye")
        .collect();
    assert_eq!(dd_packs.len(), 1);
    assert_eq!(dd_packs[0].character_name.as_deref(), Some("LegacyArcher"));
    assert!(dd_packs[0].brackets[0].passive_priority[0].allocated);

    // Bonuses & live passives unioned cleanly.
    assert_eq!(
        session.bonuses_by_build.get("ice_shot_deadeye"),
        Some(&BTreeSet::from([
            "b1".to_string(),
            "b2".to_string(),
            "b5".to_string()
        ]))
    );
    assert_eq!(
        session.live_allocated_passives.get("ice_shot_deadeye"),
        Some(&BTreeSet::from([100, 200, 300]))
    );

    // Manual overrides merged with canonical precedence (22 stays removed, 11+44 added, 33 removed).
    let merged_ov = &session.manual_passive_overrides["ice_shot_deadeye"];
    assert_eq!(merged_ov.added, BTreeSet::from([11, 44]));
    assert_eq!(merged_ov.removed, BTreeSet::from([22, 33]));

    // Canonical Boots NOT clobbered; legacy Weapon merged.
    let gear = &session.equipped_gear["ice_shot_deadeye"];
    assert_eq!(gear[&EquippedSlot::Boots].item_name, "Canonical Steps");
    assert_eq!(gear[&EquippedSlot::Weapon].item_name, "Legacy Bow");
}

#[test]
fn starter_rename_delete_empty_state_and_restore_persist_across_restarts() {
    let dir = TempDir::new().expect("tempdir");
    let mut session = CompanionSession::new(PlayerSlot::David);
    assert_eq!(session.builds.len(), 3);
    assert_eq!(session.missing_starter_build_count(), 0);

    // 1. Rename rejects empty/whitespace-only names, enforces 48-char cap, and persists across refresh.
    let noop = session.apply(SessionEvent::RenameBuildPack {
        build_id: "ice_shot_deadeye".to_string(),
        new_name: "   \n\t ".to_string(),
    });
    assert!(noop.is_empty());

    let long_title = format!("  My League Starter {}  ", "A".repeat(60));
    let fx_ren = session.apply(SessionEvent::RenameBuildPack {
        build_id: "ice_shot_deadeye".to_string(),
        new_name: long_title,
    });
    assert!(fx_ren.contains(&SessionEffect::PersistSnapshot));
    let renamed_dd = session
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert!(renamed_dd.user_renamed);
    assert_eq!(renamed_dd.name.chars().count(), 48);
    let expected_custom_name = renamed_dd.name.clone();

    // 2. Delete a starter build with per-build state -> stays deleted across save + restart!
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "eclipse_blade_assassin".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 1000,
    });
    let fx_del = session.apply(SessionEvent::DeleteBuildPack {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert!(fx_del.contains(&SessionEffect::PersistSnapshot));
    assert!(
        session
            .deleted_starter_build_ids
            .contains("eclipse_blade_assassin")
    );
    assert!(
        !session
            .bonuses_by_build
            .contains_key("eclipse_blade_assassin")
    );
    assert_eq!(session.builds.len(), 2);
    assert_eq!(session.missing_starter_build_count(), 1);
    assert_ne!(session.active_build_id, "eclipse_blade_assassin");

    save_session_atomic(dir.path(), &session).expect("save");
    let mut reloaded = load_session(dir.path()).expect("reload").expect("session");
    assert_eq!(
        reloaded.builds.len(),
        2,
        "deleted starter must NEVER reappear after restart/refresh"
    );
    let dd_reloaded = reloaded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(
        dd_reloaded.name, expected_custom_name,
        "user_renamed starter name must survive refresh_bundled_presets"
    );
    assert!(dd_reloaded.user_renamed);

    // 3. RestoreStarterBuilds brings back ONLY missing starter and keeps renamed starter intact!
    let fx_rest = reloaded.apply(SessionEvent::RestoreStarterBuilds);
    assert!(fx_rest.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(reloaded.builds.len(), 3);
    assert!(reloaded.deleted_starter_build_ids.is_empty());
    assert_eq!(
        reloaded
            .builds
            .iter()
            .find(|b| b.id == "ice_shot_deadeye")
            .unwrap()
            .name,
        expected_custom_name
    );

    // 4. Delete ALL builds -> safe empty state with ZERO panics, then Restore recovers cleanly.
    let all_ids: Vec<String> = reloaded.builds.iter().map(|b| b.id.clone()).collect();
    for id in all_ids {
        reloaded.apply(SessionEvent::DeleteBuildPack { build_id: id });
    }
    assert!(reloaded.builds.is_empty());
    assert!(reloaded.active_build_id.is_empty());
    assert!(reloaded.active_build().is_none());
    assert!(reloaded.active_bracket().is_none());
    assert_eq!(reloaded.local_status.build_id, None);
    assert_eq!(reloaded.local_status.build_name, None);
    assert_eq!(reloaded.missing_starter_build_count(), 3);
    assert_eq!(
        reloaded
            .evaluate_active_equipped_gear(None)
            .upgrade_priority_count,
        0
    );
    let (paste_out, paste_fx) = reloaded.apply_paste_equipped_gear(
        "Item Class: Boots\nRarity: Rare\nTest\nRawhide Boots\n",
        None,
        10,
    );
    assert!(paste_fx.is_empty());
    assert!(!paste_out.errors.is_empty());

    reloaded.apply(SessionEvent::RestoreStarterBuilds);
    assert_eq!(reloaded.builds.len(), 3);
    assert_eq!(reloaded.active_build_id, "ice_shot_deadeye");
    assert_eq!(
        reloaded.local_status.build_id.as_deref(),
        Some("ice_shot_deadeye")
    );
}

#[test]
fn single_tree_pob2_auto_slices_into_connected_gapless_act_brackets_while_preserving_small_and_multi_spec()
 {
    let graph = load_embedded_tree().expect("load embedded PoE 2 1.0 tree");
    // Grab a real connected Deadeye tree (75 main nodes + 6 ascendancy nodes) from the bundled Deadeye pack!
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").expect("deadeye pack");
    let endgame_nodes = &deadeye.brackets.last().unwrap().passive_node_ids;
    let mut main_nodes: Vec<u32> = Vec::new();
    let mut asc_nodes: Vec<u32> = Vec::new();
    for &id in endgame_nodes {
        if let Some(idx) = graph.index_by_skill_id(id) {
            if graph.nodes[idx].ascendancy.is_none() {
                main_nodes.push(id);
            } else {
                asc_nodes.push(id);
            }
        }
    }
    assert!(
        main_nodes.len() >= 75,
        "real Deadeye fixture must provide >= 75 main nodes (got {})",
        main_nodes.len()
    );
    let sample_main: Vec<u32> = main_nodes.iter().copied().take(75).collect();
    let sample_asc: Vec<u32> = asc_nodes.iter().copied().take(6).collect();
    let mut all_nodes = sample_main.clone();
    all_nodes.extend_from_slice(&sample_asc);
    let nodes_attr = all_nodes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");

    let single_tree_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="90" className="Ranger" ascendClassName="Deadeye" />
  <Tree activeSpec="1">
    <Spec title="Endgame Tree" nodes="{nodes_attr}" />
  </Tree>
  <Skills>
    <Skill enabled="true">
      <Gem nameSpec="Ice Shot" enabled="true" />
      <Gem nameSpec="Cold Attunement" enabled="true" />
    </Skill>
  </Skills>
  <Notes>Single-tree PoB2 test build</Notes>
</PathOfBuilding2>"#
    );
    let pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(
        &single_tree_xml,
    )))
    .expect("import single-tree PoB2");
    assert_eq!(pack.source, BuildSource::Pob2ShareCode);
    assert_eq!(
        pack.brackets.len(),
        7,
        "75+6 node single-tree PoB2 must emit all 7 individual Act 1..6 + Mapping brackets, got {}",
        pack.brackets.len()
    );
    assert_eq!(
        pack.brackets.len(),
        pack.tree_steps.len(),
        "tree_steps must align 1:1 with sliced brackets"
    );

    // Check gapless level ranges aligned with locked act table (15/32/45/53/60/65/100),
    // Act 1..6 + Mapping monotonic supersets, and 100% BFS-connected prefixes!
    assert_eq!(
        (pack.brackets[0].min_level, pack.brackets[0].max_level),
        (1, 15)
    );
    assert_eq!(
        (pack.brackets[1].min_level, pack.brackets[1].max_level),
        (16, 32)
    );
    assert_eq!(
        (pack.brackets[2].min_level, pack.brackets[2].max_level),
        (33, 45)
    );
    assert_eq!(
        (pack.brackets[3].min_level, pack.brackets[3].max_level),
        (46, 53)
    );
    assert_eq!(
        (pack.brackets[4].min_level, pack.brackets[4].max_level),
        (54, 60)
    );
    assert_eq!(
        (pack.brackets[5].min_level, pack.brackets[5].max_level),
        (61, 65)
    );
    assert_eq!(
        (pack.brackets[6].min_level, pack.brackets[6].max_level),
        (66, 100)
    );
    assert_eq!(
        pack.brackets[0].passive_node_ids.len(),
        realistic_campaign_main_passive_budget(15)
    );
    assert_eq!(
        pack.brackets[1].passive_node_ids.len(),
        realistic_campaign_main_passive_budget(32) + 2
    );
    assert_eq!(pack.brackets.last().unwrap().max_level, 100);
    assert_eq!(
        pack.brackets.last().unwrap().act_hint,
        "Imported PoB2 · Mapping"
    );
    assert_eq!(
        pack.brackets.last().unwrap().passive_node_ids.len(),
        all_nodes.len()
    );

    let ranger_start_idx = graph
        .class_start_id("Ranger")
        .and_then(|id| graph.index_by_skill_id(id))
        .expect("Ranger class start");

    for win in pack.brackets.windows(2) {
        assert_eq!(
            win[0].max_level + 1,
            win[1].min_level,
            "sliced brackets must be strictly gapless: {}..{} -> {}..{}",
            win[0].min_level,
            win[0].max_level,
            win[1].min_level,
            win[1].max_level
        );
        let prev_set: HashSet<u32> = win[0].passive_node_ids.iter().copied().collect();
        let next_set: HashSet<u32> = win[1].passive_node_ids.iter().copied().collect();
        assert!(
            prev_set.is_subset(&next_set) && next_set.len() >= prev_set.len(),
            "consecutive sliced brackets must be monotonic supersets"
        );
    }

    // Verify every single bracket's main-tree nodes form ONE connected component from Ranger start.
    for b in &pack.brackets {
        let main_indices: HashSet<usize> = b
            .passive_node_ids
            .iter()
            .filter_map(|&id| graph.index_by_skill_id(id))
            .filter(|&idx| graph.nodes[idx].ascendancy.is_none())
            .collect();
        let mut visited: HashSet<usize> = HashSet::from([ranger_start_idx]);
        let mut stack = vec![ranger_start_idx];
        while let Some(u) = stack.pop() {
            for &nb in &graph.adjacency[u] {
                if main_indices.contains(&nb) && visited.insert(nb) {
                    stack.push(nb);
                }
            }
        }
        let disconnected: Vec<usize> = main_indices.difference(&visited).copied().collect();
        assert!(
            disconnected.is_empty(),
            "bracket {} ({}) has disconnected main-tree nodes: {:?}",
            b.id,
            b.act_hint,
            disconnected
        );
    }

    // Early small tree (<= 18 nodes) emits exactly 1 bracket.
    let small_nodes = sample_main[..12]
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let small_xml = format!(
        r#"<PathOfBuilding2>
  <Build level="14" className="Ranger" ascendClassName="None" />
  <Tree activeSpec="1"><Spec title="Early" nodes="{small_nodes}" /></Tree>
</PathOfBuilding2>"#
    );
    let small_pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(
        &small_xml,
    )))
    .expect("small PoB2");
    assert_eq!(small_pack.brackets.len(), 1);
    assert_eq!(small_pack.brackets[0].min_level, 1);
    assert_eq!(small_pack.brackets[0].max_level, 65);

    // Multi-<Spec> export preserves existing multi-spec tree_steps without re-slicing.
    let multi_xml = format!(
        r#"<PathOfBuilding2>
  <Build level="80" className="Ranger" ascendClassName="Deadeye" />
  <Tree activeSpec="2">
    <Spec title="Act 1" nodes="{small_nodes}" />
    <Spec title="Maps" nodes="{nodes_attr}" />
  </Tree>
</PathOfBuilding2>"#
    );
    let multi_pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(
        &multi_xml,
    )))
    .expect("multi-spec PoB2");
    assert_eq!(multi_pack.brackets.len(), 1);
    assert_eq!(multi_pack.tree_steps.len(), 2);
    assert_eq!(multi_pack.tree_steps[0].label, "Act 1");
    assert_eq!(multi_pack.tree_steps[1].label, "Maps");
}

#[test]
fn static_repo_scan_confirms_zero_personal_display_strings_and_zero_dev_urls() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();

    let needle_p1 = concat!("da", "vid");
    let needle_p2 = concat!("d", "j");
    let needle_char = concat!("nem", "shot");

    // 1. Check all bundled starter pack JSON files have canonical IDs and zero personal names
    //    outside the backward-compatible PlayerSlot wire field.
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);
    for pack in &packs {
        assert!(is_starter_build_id(&pack.id));
        for b in &pack.brackets {
            assert!(!b.id.to_ascii_lowercase().contains(needle_p1));
            assert!(!b.id.to_ascii_lowercase().contains(needle_p2));
            for m in &b.passive_priority {
                assert!(!m.id.to_ascii_lowercase().contains(concat!("d", "j_p")));
            }
        }
    }

    // 2. Scan production UI (app/window/src/), filter (app/filter/src/), and README.md.
    let scan_targets = [
        repo_root.join("app/window/src"),
        repo_root.join("app/filter/src"),
    ];
    for dir in &scan_targets {
        for entry in fs::read_dir(dir).expect("read_dir") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) != Some("rs") {
                continue;
            }
            let content = fs::read_to_string(&path).expect("read .rs");
            for (line_idx, line) in content.lines().enumerate() {
                // Allow only enum identifier `PlayerSlot::David` / `PlayerSlot::Dj`.
                let scrubbed = line
                    .replace("PlayerSlot::David", "")
                    .replace("PlayerSlot::Dj", "")
                    .replace("GggBuildJson", "")
                    .replace("adjacency", "")
                    .replace("adjacent", "");
                let lower = scrubbed.to_ascii_lowercase();
                assert!(
                    !lower.contains(needle_p1) && !lower.contains(needle_p2),
                    "forbidden personal name token in {}:{}: {}",
                    path.display(),
                    line_idx + 1,
                    line
                );
            }
        }
    }

    // 3. README.md, CHANGELOG.md, updater.rs, self_update_config.rs, and Installer script:
    //    zero -dev URLs & zero personal names/paths.
    for rel in [
        "README.md",
        "CHANGELOG.md",
        "app/window/src/updater.rs",
        "app/window/src/self_update_config.rs",
        "Installer/Nem-PoE2-Companion.iss",
    ] {
        let content = fs::read_to_string(repo_root.join(rel)).expect("read release file");
        assert!(
            !content.contains("Nem-PoE2-Companion-dev"),
            "{rel} must not contain -dev repository URL"
        );
        if matches!(rel, "README.md" | "CHANGELOG.md") {
            let lower = content.to_ascii_lowercase();
            assert!(
                !lower.contains(needle_p1),
                "{rel} must not contain personal slot 1 name"
            );
            assert!(
                !lower.contains(needle_p2),
                "{rel} must not contain personal slot 2 name"
            );
            assert!(
                !lower.contains(needle_char),
                "{rel} must not contain personal character handle"
            );
            assert!(
                !content.contains(r"C:\Users\"),
                "{rel} must not contain local user file paths"
            );
        }
    }

    // 4. Scan all app/*/tests/*.rs for personal path/character/machine privacy leaks (F1/R1).
    let test_dirs = [
        repo_root.join("app/core/tests"),
        repo_root.join("app/filter/tests"),
        repo_root.join("app/lan/tests"),
        repo_root.join("app/window/tests"),
    ];
    let forbidden_test_patterns = [
        concat!("c:\\users\\da", "vid"),
        concat!("nem", "shot"),
        concat!("da", "vid desktop"),
        concat!("d", "j laptop"),
        concat!("da", "vid custom"),
        concat!("exact da", "vid"),
        concat!("da", "vid personal"),
        concat!("d", "j custom"),
        concat!("d", "jwalker"),
        concat!("d", "jbolts"),
        concat!("d", "jminions"),
        concat!("d", "jspirit"),
        concat!("\"author\": \"da", "vid\""),
    ];
    for dir in &test_dirs {
        for entry in fs::read_dir(dir).expect("read test dir") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) != Some("rs") {
                continue;
            }
            let content = fs::read_to_string(&path).expect("read test .rs");
            let lower = content.to_ascii_lowercase();
            for pat in forbidden_test_patterns {
                assert!(
                    !lower.contains(pat),
                    "F1/R1 privacy violation ({pat:?}) found in {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn f2_reimporting_same_pob2_or_ggg_build_assigns_unique_suffixed_ids_without_overwriting() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    let pob2_xml = r#"<PathOfBuilding2>
  <Build level="45" className="Ranger" ascendClassName="Deadeye" />
  <Tree activeSpec="1"><Spec title="Main" nodes="56651,35234,6789" /></Tree>
  <Skills>
    <Skill enabled="true">
      <Gem nameSpec="Ice Shot" enabled="true" />
      <Gem nameSpec="Cold Attunement" enabled="true" />
    </Skill>
  </Skills>
</PathOfBuilding2>"#;
    let code = encode_pob2_xml(pob2_xml);

    // 1. First PoB2 import -> base ID, then user renames and attaches bonus + passive + gear.
    let first = import_build(BuildImportInput::Pob2ShareCode(&code)).expect("first PoB2");
    let base_id = first.id.clone();
    let (id1, _) = session.register_imported_build(first, true);
    assert_eq!(id1, base_id);

    session.apply(SessionEvent::RenameBuildPack {
        build_id: id1.clone(),
        new_name: "My Renamed League Deadeye".to_string(),
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: id1.clone(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 1000,
    });
    session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: id1.clone(),
        skill_id: 56651,
        taken: true,
    });
    session.apply(SessionEvent::PasteEquippedGear {
        raw_text: "Item Class: Boots\nRarity: Rare\nSwift Treads\nRawhide Boots\n--------\nRequires: Level 10\n--------\n+25 to maximum Life\n".to_string(),
        target_slot: None,
        now_ms: 1001,
    });

    // 2. Second & third imports of the EXACT same PoB2 -> get -2 and -3, NEVER clobbering id1!
    let second = import_build(BuildImportInput::Pob2ShareCode(&code)).expect("second PoB2");
    let (id2, _) = session.register_imported_build(second, true);
    assert_eq!(id2, format!("{base_id}-2"));

    let third = import_build(BuildImportInput::Pob2ShareCode(&code)).expect("third PoB2");
    session.apply(SessionEvent::RegisterBuildPack {
        pack: third,
        select: false,
    });
    let id3 = format!("{base_id}-3");
    assert!(session.builds.iter().any(|b| b.id == id3));

    // Verify first build kept its custom name, bonus, manual passive, and equipped gear.
    let kept_first = session.builds.iter().find(|b| b.id == id1).unwrap();
    assert_eq!(kept_first.name, "My Renamed League Deadeye");
    assert!(kept_first.user_renamed);
    assert!(session.is_build_bonus_claimed(&id1, "b1"));
    assert!(session.effective_allocated_passives(&id1).contains(&56651));
    assert!(
        session
            .equipped_gear
            .get(&id1)
            .is_some_and(|m| m.contains_key(&EquippedSlot::Boots))
    );

    // Verify second build is completely isolated.
    assert!(!session.is_build_bonus_claimed(&id2, "b1"));
    assert!(!session.effective_allocated_passives(&id2).contains(&56651));
    assert!(!session.equipped_gear.contains_key(&id2));

    // 3. Same guarantee for duplicate GGG `.build` JSON imports.
    let ggg_json = r#"{
      "name": "Duplicate GGG Brew",
      "author": "Tester",
      "class": "Ranger",
      "ascendancy": "Deadeye",
      "skills": [],
      "passives": []
    }"#;
    let g1 = import_build(BuildImportInput::GggBuildJson(ggg_json)).expect("first ggg");
    let g_base = g1.id.clone();
    let (gid1, _) = session.register_imported_build(g1, false);
    let g2 = import_build(BuildImportInput::GggBuildJson(ggg_json)).expect("second ggg");
    let (gid2, _) = session.register_imported_build(g2, false);
    assert_eq!(gid1, g_base);
    assert_eq!(gid2, format!("{g_base}-2"));
}

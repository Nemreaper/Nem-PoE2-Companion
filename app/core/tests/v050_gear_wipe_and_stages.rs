//! Regression tests for:
//! - Objective 1: 15-slot real-fixture gear preservation across invalid/partial/non-item
//!   pastes, `RestoreEquippedGear` undo snapshot, and `save_session_atomic` `.bak` recovery.
//! - Objective 2: `live_stage_index_for_build`, `character_progress_level`, `manual_stage_overrides`
//!   suppression on active AND sibling builds, and `ResumeLiveStage`.

use std::collections::BTreeMap;
use std::fs;

use nem_poe2_core::{
    CompanionSession, EquippedItem, EquippedSlot, LogEvent, ResistancePenaltyStage,
    STATE_BACKUP_FILENAME, STATE_FILENAME, SessionEffect, SessionEvent, WeaponSet,
    load_session_for_startup, load_session_with_migration_flag, preserve_corrupt_state_file,
    save_session_atomic, save_session_atomic_with_warning,
};
use tempfile::TempDir;

pub const FIXTURE_15_SLOTS: &[(EquippedSlot, &str)] = &[
    (
        EquippedSlot::Weapon,
        "Item Class: Bows\nRarity: Rare\nFrostbite Arc\nDualstring Bow\n--------\nPhysical Damage: 48-92\nElemental Damage: 24-48\nAttacks per Second: 1.45\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\nBow Attacks fire an additional Arrow (implicit)\n--------\n84% increased Physical Damage\nAdds 18 to 34 Cold Damage\n+2 to Level of all Projectile Skills\n",
    ),
    (
        EquippedSlot::Offhand,
        "Item Class: Quivers\nRarity: Rare\nGale Fletching\nBroadhead Quiver\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\nAdds 4 to 8 Physical Damage to Attacks (implicit)\n--------\nAdds 12 to 22 Cold Damage to Attacks\n11% increased Attack Speed\n+42 to maximum Life\n",
    ),
    (
        EquippedSlot::Helmet,
        "Item Class: Helmets\nRarity: Rare\nViper Visage\nLeather Hood\n--------\nEvasion Rating: 162\n--------\nRequires: Level 31\n--------\nItem Level: 34\n--------\n+68 to maximum Life\n+28% to Fire Resistance\n+24% to Cold Resistance\n",
    ),
    (
        EquippedSlot::BodyArmour,
        "Item Class: Body Armours\nRarity: Rare\nShadow Shroud\nStudded Vest\n--------\nEvasion Rating: 384\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n+88 to maximum Life\n+32% to Lightning Resistance\n+26% to Fire Resistance\n+22 to Dexterity\n",
    ),
    (
        EquippedSlot::Gloves,
        "Item Class: Gloves\nRarity: Rare\nRime Grips\nSuede Bracers\n--------\nEvasion Rating: 118\n--------\nRequires: Level 30\n--------\nItem Level: 33\n--------\nAdds 8 to 15 Cold Damage to Attacks\n10% increased Attack Speed\n+49 to maximum Life\n",
    ),
    (
        EquippedSlot::Boots,
        "Item Class: Boots\nRarity: Rare\nTempest Stride\nRawhide Boots\n--------\nEvasion Rating: 148\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n25% increased Movement Speed\n+64 to maximum Life\n+29% to Cold Resistance\n+21% to Lightning Resistance\n",
    ),
    (
        EquippedSlot::Amulet,
        "Item Class: Amulets\nRarity: Rare\nSol Pendant\nJade Amulet\n--------\nRequires: Level 29\n--------\nItem Level: 34\n--------\n+18 to Dexterity (implicit)\n--------\n+54 to maximum Life\n+14% to all Elemental Resistances\n+16 to Intelligence\n",
    ),
    (
        EquippedSlot::Ring1,
        "Item Class: Rings\nRarity: Rare\nStorm Coil\nSapphire Ring\n--------\nRequires: Level 28\n--------\nItem Level: 34\n--------\n+24% to Cold Resistance (implicit)\n--------\n+52 to maximum Life\n+28% to Fire Resistance\n+14 to Strength\n",
    ),
    (
        EquippedSlot::Ring2,
        "Item Class: Rings\nRarity: Rare\nViper Band\nRuby Ring\n--------\nRequires: Level 28\n--------\nItem Level: 34\n--------\n+25% to Fire Resistance (implicit)\n--------\n+48 to maximum Life\n+31% to Lightning Resistance\n+16 to Dexterity\n",
    ),
    (
        EquippedSlot::Belt,
        "Item Class: Belts\nRarity: Rare\nGale Strap\nRawhide Belt\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n20% increased Life Recovery from Flasks (implicit)\n--------\n+66 to maximum Life\n+27% to Cold Resistance\n+18 to Strength\n",
    ),
    (
        EquippedSlot::LifeFlask,
        "Item Class: Life Flasks\nRarity: Magic\nSeething Greater Life Flask\n--------\nRecovers 360 Life over 3 Seconds\nConsumes 10 of 70 Charges on use\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n50% of Recovery applied Instantly\n",
    ),
    (
        EquippedSlot::ManaFlask,
        "Item Class: Mana Flasks\nRarity: Magic\nAmple Greater Mana Flask\n--------\nRecovers 180 Mana over 3 Seconds\nConsumes 10 of 70 Charges on use\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n25% increased Charges\n",
    ),
    (
        EquippedSlot::Charm1,
        "Item Class: Charms\nRarity: Magic\nThawing Charm of the Bear\n--------\nLasts 3 Seconds\nConsumes 40 of 80 Charges on use\nUsed when you become Frozen\n--------\nItem Level: 32\n--------\n20% increased Duration\n",
    ),
    (
        EquippedSlot::Charm2,
        "Item Class: Charms\nRarity: Magic\nStaunching Charm of Relief\n--------\nLasts 3 Seconds\nConsumes 40 of 80 Charges on use\nUsed when you start Bleeding\n--------\nItem Level: 32\n--------\n15% increased Charges gained\n",
    ),
    (
        EquippedSlot::Charm3,
        "Item Class: Charms\nRarity: Magic\nStone Charm of Steadiness\n--------\nLasts 2.5 Seconds\nConsumes 40 of 80 Charges on use\nUsed when you are Stunned\n--------\nItem Level: 32\n--------\n18% increased Duration\n",
    ),
];

fn equip_all_15_slots(session: &mut CompanionSession) {
    for &(slot, raw) in FIXTURE_15_SLOTS {
        let (outcome, fx) = session.apply_paste_equipped_gear(raw, Some(slot), 1000);
        assert_eq!(
            outcome.equipped_slots.len(),
            1,
            "failed equipping fixture for {slot:?}: {:?}",
            outcome.errors
        );
        assert!(fx.contains(&SessionEffect::PersistSnapshot));
    }
    assert_eq!(
        session.active_equipped_gear().map(BTreeMap::len),
        Some(15),
        "all 15 visible paper doll slots must be populated"
    );
}

#[test]
fn invalid_partial_non_item_and_incompatible_pastes_never_wipe_or_mutate_15_slot_gear() {
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    equip_all_15_slots(&mut session);
    let snapshot_before: BTreeMap<EquippedSlot, EquippedItem> =
        session.active_equipped_gear().unwrap().clone();

    let invalid_payloads = [
        "",
        "   \r\n\t  ",
        "https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast?q=%7B%7D",
        "Rarity: Rare\nBroken Bow\nShortbow\n--------\n+20 to Dexterity\n", // missing Item Class:
        "Item Class: Currency\nRarity: Currency\nExalted Orb\n--------\nStack Size: 1/20\n",
        "Item Class: Unknown Future Class\nRarity: Rare\nMystery\nMystery Base\n",
        &format!("Item Class: Bows\n{}", "X".repeat(70 * 1024)), // > 64 KiB cap
    ];

    for payload in invalid_payloads {
        for target in [None, Some(EquippedSlot::Weapon), Some(EquippedSlot::Ring1)] {
            let (outcome, fx) = session.apply_paste_equipped_gear_with_context(
                payload,
                target,
                Some(EquippedSlot::Weapon),
                2000,
            );
            assert!(outcome.equipped_slots.is_empty());
            assert!(
                fx.is_empty(),
                "invalid paste must not emit PersistSnapshot or re-eval effects"
            );
            assert_eq!(
                session.active_equipped_gear().unwrap(),
                &snapshot_before,
                "15-slot gear must remain 100% identical after invalid payload {payload:?} target={target:?}"
            );
        }
    }

    // Incompatible slot paste (Boots into Main Hand) must also leave all 15 slots untouched!
    let boots_raw = FIXTURE_15_SLOTS
        .iter()
        .find(|(s, _)| *s == EquippedSlot::Boots)
        .unwrap()
        .1;
    let (mismatch_outcome, mismatch_fx) = session.apply_paste_equipped_gear_with_context(
        boots_raw,
        Some(EquippedSlot::Weapon),
        Some(EquippedSlot::Weapon),
        3000,
    );
    assert!(mismatch_outcome.equipped_slots.is_empty());
    assert!(!mismatch_outcome.errors.is_empty());
    assert!(mismatch_fx.is_empty());
    assert_eq!(session.active_equipped_gear().unwrap(), &snapshot_before);

    // Weapon set switch Set1 <-> Set2 <-> Set1 preserves all 15 slots.
    session.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    session.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set1,
    });
    assert_eq!(session.active_equipped_gear().unwrap(), &snapshot_before);

    // RestoreEquippedGear restores full 15-slot snapshot cleanly after ClearAllEquippedGear.
    let clear_fx = session.apply(SessionEvent::ClearAllEquippedGear);
    assert!(clear_fx.contains(&SessionEffect::PersistSnapshot));
    assert!(session.active_equipped_gear().is_none());

    let restore_fx = session.apply(SessionEvent::RestoreEquippedGear {
        build_id: "ice_shot_deadeye".to_string(),
        items: snapshot_before.clone(),
        replace_all: false,
    });
    assert!(restore_fx.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.active_equipped_gear().unwrap(), &snapshot_before);

    // F1 guard: RestoreEquippedGear with replace_all=false MUST NOT overwrite an occupied slot!
    session.apply(SessionEvent::ClearAllEquippedGear);
    let newer_bow = "Item Class: Bows\nRarity: Rare\nNewer Bow\nGuardian Bow\n--------\nPhysical Damage: 90-160\nAttacks per Second: 1.50\n--------\nRequires: Level 40\n--------\nItem Level: 42\n--------\n+3 to Level of all Projectile Skills\n";
    let (new_out, _) =
        session.apply_paste_equipped_gear(newer_bow, Some(EquippedSlot::Weapon), 4000);
    assert_eq!(new_out.equipped_slots.len(), 1);

    let partial_restore_fx = session.apply(SessionEvent::RestoreEquippedGear {
        build_id: "ice_shot_deadeye".to_string(),
        items: snapshot_before.clone(),
        replace_all: false,
    });
    assert!(partial_restore_fx.contains(&SessionEffect::PersistSnapshot));
    let after_partial = session.active_equipped_gear().unwrap();
    assert_eq!(after_partial.len(), 15);
    assert_eq!(
        after_partial[&EquippedSlot::Weapon].item_name,
        "Newer Bow",
        "F1: RestoreEquippedGear(replace_all=false) must never overwrite a newly equipped weapon"
    );
    assert_eq!(
        after_partial[&EquippedSlot::Helmet].item_name,
        snapshot_before[&EquippedSlot::Helmet].item_name
    );

    // F5 guard: RestoreEquippedGear(replace_all=true) performs exact rollback (removing extra slots).
    let mut single_slot_only = BTreeMap::new();
    single_slot_only.insert(
        EquippedSlot::Weapon,
        snapshot_before[&EquippedSlot::Weapon].clone(),
    );
    let exact_fx = session.apply(SessionEvent::RestoreEquippedGear {
        build_id: "ice_shot_deadeye".to_string(),
        items: single_slot_only.clone(),
        replace_all: true,
    });
    assert!(exact_fx.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.active_equipped_gear().unwrap(), &single_slot_only);
}

#[test]
fn atomic_storage_rolls_backup_preserves_unique_corrupt_copies_and_recovers_15_slot_gear() {
    let dir = TempDir::new().expect("tempdir");

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    equip_all_15_slots(&mut session);
    let expected_gear = session.active_equipped_gear().unwrap().clone();

    // First save writes state.json without creating state.json.bak.
    save_session_atomic(dir.path(), &session).expect("first save");
    assert!(dir.path().join(STATE_FILENAME).exists());
    assert!(!dir.path().join(STATE_BACKUP_FILENAME).exists());

    // Second distinct save rolls previous valid state.json into state.json.bak!
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 34,
    }));
    save_session_atomic(dir.path(), &session).expect("second save");
    assert!(dir.path().join(STATE_BACKUP_FILENAME).exists());

    // F3: Corrupt primary state.json -> load_session_for_startup preserves the corrupt file
    // to a unique .corrupt.<ts> copy AND recovers all 15 slots from state.json.bak!
    let corrupt_bytes = b"{ truncated corrupt json with latest edits";
    fs::write(dir.path().join(STATE_FILENAME), corrupt_bytes).unwrap();
    let report = load_session_for_startup(dir.path())
        .expect("recover from backup")
        .expect("recovered report");
    assert!(report.recovered_from_backup);
    assert!(
        report.needs_persist,
        "backup recovery must flag needs_persist=true when corrupt file was safely preserved"
    );
    let preserved_path = report
        .preserved_corrupt_path
        .expect("F3: corrupt state.json must be preserved before backup recovery");
    assert_eq!(fs::read(&preserved_path).unwrap(), corrupt_bytes);
    assert_eq!(
        report.session.active_equipped_gear().unwrap(),
        &expected_gear,
        "all 15 equipped slots must survive primary state.json corruption via state.json.bak"
    );

    // F2: Calling preserve_corrupt_state_file repeatedly allocates unique filenames and
    // NEVER overwrites earlier corrupt copies!
    let corrupt_bytes_2 = b"{ second corrupt json payload";
    fs::write(dir.path().join(STATE_FILENAME), corrupt_bytes_2).unwrap();
    let preserved_2 = preserve_corrupt_state_file(dir.path()).expect("preserve second corrupt");
    assert_ne!(preserved_2, preserved_path);
    assert_eq!(fs::read(&preserved_path).unwrap(), corrupt_bytes);
    assert_eq!(fs::read(&preserved_2).unwrap(), corrupt_bytes_2);

    // F7: Deleting state.json intentionally resets to Ok(None) even when state.json.bak exists.
    fs::remove_file(dir.path().join(STATE_FILENAME)).unwrap();
    assert!(
        load_session_with_migration_flag(dir.path())
            .expect("missing state.json")
            .is_none(),
        "deleting state.json must reset cleanly instead of resurrecting state.json.bak"
    );

    // N2: An unwritable state.json.bak must NOT block state.json saves, and must return a warning.
    let n2_dir = TempDir::new().expect("n2_tempdir");
    save_session_atomic(n2_dir.path(), &session).expect("initial save");
    fs::create_dir_all(n2_dir.path().join(STATE_BACKUP_FILENAME)).unwrap();
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 40,
    }));
    let (saved_path, bak_warn) =
        save_session_atomic_with_warning(n2_dir.path(), &session).expect("save despite bad .bak");
    assert_eq!(saved_path, n2_dir.path().join(STATE_FILENAME));
    assert!(
        bak_warn
            .as_deref()
            .is_some_and(|w| w.contains(STATE_BACKUP_FILENAME)),
        "N2: failed .bak update must return a warning naming state.json.bak, got {bak_warn:?}"
    );
    let reloaded = load_session_for_startup(n2_dir.path())
        .expect("reload after bad .bak save")
        .expect("reloaded report");
    assert_eq!(
        reloaded.session.local_status.level, 40,
        "N2: primary state.json must contain the newly saved state even when .bak is unwritable"
    );
}

#[test]
fn manual_stage_override_preserves_selected_stage_across_live_ticks_and_identifies_live_stage() {
    let mut session = CompanionSession::new();
    let bid = "ice_shot_deadeye".to_string();
    session.apply(SessionEvent::SelectBuild {
        build_id: bid.clone(),
    });

    // Live Lv 34 -> Act 3 (index 4).
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 34,
    }));
    assert_eq!(session.live_stage_index_for_build(&bid), Some(4));
    assert_eq!(session.saved_bracket_index_for_active_build(), Some(4));

    // Manually inspect Maps (index 8).
    let maps_id = session.active_build().unwrap().brackets[8].id.clone();
    session.apply(SessionEvent::SetManualStageOverride {
        build_id: bid.clone(),
        manual: true,
    });
    session.apply(SessionEvent::SetBuildSelection {
        build_id: bid.clone(),
        bracket_id: Some(maps_id.clone()),
        tree_step_idx: Some(8),
    });

    // Live level tick to Lv 35 and zone changes must NOT snap back from Maps!
    let fx_lvl = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 35,
    }));
    assert!(
        !fx_lvl
            .iter()
            .any(|e| matches!(e, SessionEffect::BracketAdvanced { .. })),
        "manual stage override must block BracketAdvanced"
    );
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 35,
        zone_id: "G3_2".to_string(),
        seed: 42,
    }));
    assert_eq!(session.saved_bracket_index_for_active_build(), Some(8));
    assert_eq!(
        session.live_stage_index_for_build(&bid),
        Some(4),
        "live stage must still identify Act 3 (index 4) while inspecting Maps"
    );
    assert_eq!(session.live_resume_level(&bid), Some(35));

    // Offline manual override level also exposes live_stage_index_for_build & ResumeLiveStage cleanly.
    let other_bid = "eclipse_blade_assassin".to_string();
    session.apply(SessionEvent::SelectBuild {
        build_id: other_bid.clone(),
    });
    session.apply(SessionEvent::SetOfflineManualOverride {
        build_id: other_bid.clone(),
        level: 34,
        stage: ResistancePenaltyStage::Act(3),
    });
    session.apply(SessionEvent::SetManualStageOverride {
        build_id: other_bid.clone(),
        manual: true,
    });
    assert_eq!(session.live_resume_level(&other_bid), Some(34));
    assert_eq!(session.live_stage_index_for_build(&other_bid), Some(2));

    // Sibling build (`ice_shot_deadeye`) still keeps manual Maps selection even if FrostRanger levels up!
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 46, // Act 4 boundary!
    }));
    assert_eq!(
        session
            .build_progress
            .get(&bid)
            .and_then(|p| p.active_bracket_id.as_deref()),
        Some(maps_id.as_str()),
        "sibling build manual stage override must not be overwritten on level-up"
    );
}

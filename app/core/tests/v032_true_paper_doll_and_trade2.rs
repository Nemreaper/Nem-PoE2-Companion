use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use nem_poe2_core::{
    ClipboardItemCategory, CompanionSession, EquippedItem, EquippedSlot, ManualPassiveOverrides,
    PlayerSlot, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionEffect, SessionEvent,
    SlotUpgradeGrade, TRADE2_SEARCH_URL_PREFIX, Trade2Currency, Trade2Settings, Trade2Status,
    WeaponSet, aggregate_equipped_totals_for_weapon_set, build_trade2_equipped_slot_search,
    evaluate_equipped_gear_for_weapon_set, load_session, parse_poe2_clipboard_items,
    resolve_target_slot_in_set, resolve_trade2_category_for_equipped_slot,
    resolve_trade2_category_from_item_class, save_session_atomic,
};
use tempfile::TempDir;

const FIXTURE_LIFE_FLASK: &str = "\
Item Class: Life Flasks\n\
Rarity: Magic\n\
Bubbling Ultimate Life Flask of the Brewer\n\
--------\n\
Recovers 920 Life over 3.00 Seconds\n\
Consumes 10 of 75 Charges on use\n\
Currently has 75 Charges\n\
--------\n\
Requires: Level 60\n\
--------\n\
Item Level: 64\n\
--------\n\
50% of Recovery applied Instantly\n\
Gains 0.25 Charges per Second\n\
--------\n\
Right click to drink. Can only hold charges while in belt. Refill at Wells or by killing monsters.\n";

const FIXTURE_LOW_LIFE_FLASK: &str = "\
Item Class: Life Flasks\n\
Rarity: Magic\n\
Lesser Life Flask\n\
--------\n\
Recovers 60 Life over 3.00 Seconds\n\
--------\n\
Requires: Level 4\n\
--------\n\
Item Level: 6\n\
--------\n\
18% increased Amount Recovered\n";

const FIXTURE_MANA_FLASK: &str = "\
Item Class: Mana Flasks\n\
Rarity: Magic\n\
Ample Ultimate Mana Flask of Abundance\n\
--------\n\
Recovers 310 Mana over 3.00 Seconds\n\
Consumes 10 of 75 Charges on use\n\
Currently has 75 Charges\n\
--------\n\
Requires: Level 60\n\
--------\n\
Item Level: 62\n\
--------\n\
28% increased Charges\n\
35% increased Amount Recovered\n\
--------\n\
Right click to drink. Can only hold charges while in belt. Refill at Wells or by killing monsters.\n";

const FIXTURE_CHARM_BLEED: &str = "\
Item Class: Charms\n\
Rarity: Magic\n\
Staunching Charm of Guarding\n\
--------\n\
Lasts 3.00 Seconds\n\
Consumes 40 of 40 Charges on use\n\
Currently has 40 Charges\n\
--------\n\
Requires: Level 12\n\
--------\n\
Item Level: 24\n\
--------\n\
Used when you start Bleeding (implicit)\n\
--------\n\
25% increased Duration\n\
Grants +12 to Guard while active\n\
--------\n\
Used automatically when condition is met. Can only hold charges while in belt. Refill at Wells or by killing monsters.\n";

const FIXTURE_CHARM_FREEZE: &str = "\
Item Class: Charms\n\
Rarity: Magic\n\
Thawing Charm of Resilience\n\
--------\n\
Lasts 3.00 Seconds\n\
--------\n\
Requires: Level 12\n\
--------\n\
Item Level: 28\n\
--------\n\
Used when you become Frozen (implicit)\n\
--------\n\
+25% to Cold Resistance\n\
20% increased Charges\n";

const FIXTURE_CHARM_STONE: &str = "\
Item Class: Charms\n\
Rarity: Rare\n\
Stone Charm\n\
Stone Charm\n\
--------\n\
Requires: Level 12\n\
--------\n\
Item Level: 32\n\
--------\n\
Used when you become Stunned (implicit)\n\
--------\n\
22% increased Duration\n";

const FIXTURE_BOW_SET1: &str = "\
Item Class: Bows\n\
Rarity: Rare\n\
Storm Song\n\
Dualstring Bow\n\
--------\n\
Physical Damage: 48-92 (augmented)\n\
Attacks per Second: 1.40\n\
--------\n\
Requires: Level 22\n\
--------\n\
Item Level: 26\n\
--------\n\
84% increased Physical Damage\n\
+20 to Dexterity\n";

const FIXTURE_QUIVER_SET1: &str = "\
Item Class: Quivers\n\
Rarity: Rare\n\
Fletcher Point\n\
Primed Quiver\n\
--------\n\
Requires: Level 22\n\
--------\n\
Item Level: 25\n\
--------\n\
+42 to maximum Life\n\
+24% to Fire Resistance\n";

const FIXTURE_WAND_SET2: &str = "\
Item Class: Wands\n\
Rarity: Rare\n\
Rune Branch\n\
Siphoning Wand\n\
--------\n\
Physical Damage: 12-22\n\
Attacks per Second: 1.20\n\
--------\n\
Requires: Level 24\n\
--------\n\
Item Level: 28\n\
--------\n\
+2 to Level of all Cold Spell Skills\n\
+28 to Intelligence\n";

const FIXTURE_FOCUS_SET2: &str = "\
Item Class: Foci\n\
Rarity: Rare\n\
Aether Ward\n\
Crystal Focus\n\
--------\n\
Energy Shield: 95\n\
--------\n\
Requires: Level 24\n\
--------\n\
Item Level: 28\n\
--------\n\
+30% to Cold Resistance\n\
+55 to maximum Life\n";

const FIXTURE_RING_LEFT: &str = "\
Item Class: Rings\n\
Rarity: Rare\n\
Ember Band\n\
Ruby Ring\n\
--------\n\
Requires: Level 20\n\
--------\n\
Item Level: 24\n\
--------\n\
+25% to Fire Resistance (implicit)\n\
+48 to maximum Life\n";

const FIXTURE_RING_RIGHT: &str = "\
Item Class: Rings\n\
Rarity: Rare\n\
Frost Loop\n\
Sapphire Ring\n\
--------\n\
Requires: Level 22\n\
--------\n\
Item Level: 26\n\
--------\n\
+28% to Cold Resistance (implicit)\n\
+18 to Dexterity\n";

#[test]
fn v032_parses_and_routes_life_flask_mana_flask_charms_rings_and_weapon_sets() {
    // 1. Parse Life Flask, Mana Flask, and Charm tooltips cleanly.
    let life = parse_poe2_clipboard_items(FIXTURE_LIFE_FLASK);
    assert!(life.errors.is_empty(), "life errors: {:?}", life.errors);
    assert!(life.skipped_non_equipment.is_empty());
    assert_eq!(life.items.len(), 1);
    assert_eq!(life.items[0].category, ClipboardItemCategory::LifeFlask);
    assert_eq!(life.items[0].gear_slot, None);
    assert_eq!(life.items[0].requires_level, Some(60));
    assert_eq!(life.items[0].item_level, Some(64));
    assert!(
        life.items[0]
            .mods
            .iter()
            .any(|m| m.contains("50% of Recovery applied Instantly"))
    );
    assert!(
        !life.items[0]
            .mods
            .iter()
            .any(|m| m.contains("Right click to drink")),
        "instructional footer must be stripped"
    );

    let mana = parse_poe2_clipboard_items(FIXTURE_MANA_FLASK);
    assert!(mana.errors.is_empty(), "mana errors: {:?}", mana.errors);
    assert_eq!(mana.items.len(), 1);
    assert_eq!(mana.items[0].category, ClipboardItemCategory::ManaFlask);
    assert_eq!(mana.items[0].requires_level, Some(60));

    let charm1 = parse_poe2_clipboard_items(FIXTURE_CHARM_BLEED);
    assert!(
        charm1.errors.is_empty(),
        "charm errors: {:?}",
        charm1.errors
    );
    assert_eq!(charm1.items.len(), 1);
    assert_eq!(charm1.items[0].category, ClipboardItemCategory::Charm);
    assert!(
        charm1.items[0]
            .mods
            .iter()
            .any(|m| m == "Used when you start Bleeding")
    );
    assert!(
        !charm1.items[0]
            .mods
            .iter()
            .any(|m| m.contains("Used automatically when"))
    );

    // 2. Guard: incompatible explicit target is rejected cleanly (never silently overwrites).
    let empty_map: BTreeMap<EquippedSlot, EquippedItem> = BTreeMap::new();
    assert!(
        resolve_target_slot_in_set(
            &charm1.items[0],
            Some(EquippedSlot::Helmet),
            WeaponSet::Set1,
            None,
            &empty_map,
            None
        )
        .is_err()
    );
    assert!(
        resolve_target_slot_in_set(
            &life.items[0],
            Some(EquippedSlot::ManaFlask),
            WeaponSet::Set1,
            None,
            &empty_map,
            None
        )
        .is_err()
    );

    // 3. Session routing: Weapon Set I, Weapon Set II, Rings (selected vs first empty),
    //    Charms (selected Charm2 vs first empty Charm1/Charm3), and Flasks.
    let mut session = CompanionSession::new(PlayerSlot::David);
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(session.active_weapon_set(), WeaponSet::Set1);

    // Paste Bow + Quiver on Set I -> Weapon & Offhand.
    let (out_s1, _) = session.apply_paste_equipped_gear(
        &format!("{FIXTURE_BOW_SET1}\n\n{FIXTURE_QUIVER_SET1}"),
        None,
        1_000,
    );
    assert!(out_s1.errors.is_empty());
    assert_eq!(
        out_s1.equipped_slots,
        vec![
            (EquippedSlot::Weapon, "Storm Song".to_string()),
            (EquippedSlot::Offhand, "Fletcher Point".to_string()),
        ]
    );

    // Switch atomically to Weapon Set II and paste Wand + Focus -> Weapon2 & Offhand2.
    let fx_ws = session.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    assert!(fx_ws.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.active_weapon_set(), WeaponSet::Set2);

    let (out_s2, _) = session.apply_paste_equipped_gear(
        &format!("{FIXTURE_WAND_SET2}\n\n{FIXTURE_FOCUS_SET2}"),
        None,
        2_000,
    );
    assert!(out_s2.errors.is_empty());
    assert_eq!(
        out_s2.equipped_slots,
        vec![
            (EquippedSlot::Weapon2, "Rune Branch".to_string()),
            (EquippedSlot::Offhand2, "Aether Ward".to_string()),
        ]
    );

    // Paste Life Flask & Mana Flask.
    let (out_fl, _) = session.apply_paste_equipped_gear(
        &format!("{FIXTURE_LIFE_FLASK}\n\n{FIXTURE_MANA_FLASK}"),
        None,
        3_000,
    );
    assert_eq!(
        out_fl.equipped_slots,
        vec![
            (
                EquippedSlot::LifeFlask,
                "Bubbling Ultimate Life Flask of the Brewer".to_string()
            ),
            (
                EquippedSlot::ManaFlask,
                "Ample Ultimate Mana Flask of Abundance".to_string()
            ),
        ]
    );

    // Charm routing: selected Charm2 equips directly into Charm2; next Charm with Helmet
    // selected falls back to first empty Charm (Charm1); third Charm fills Charm3.
    let (out_c2, _) = session.apply_paste_equipped_gear_with_context(
        FIXTURE_CHARM_FREEZE,
        None,
        Some(EquippedSlot::Charm2),
        4_000,
    );
    assert_eq!(out_c2.equipped_slots[0].0, EquippedSlot::Charm2);

    let (out_c1, _) = session.apply_paste_equipped_gear_with_context(
        FIXTURE_CHARM_BLEED,
        None,
        Some(EquippedSlot::Helmet),
        4_100,
    );
    assert_eq!(out_c1.equipped_slots[0].0, EquippedSlot::Charm1);

    let (out_c3, _) =
        session.apply_paste_equipped_gear_with_context(FIXTURE_CHARM_STONE, None, None, 4_200);
    assert_eq!(out_c3.equipped_slots[0].0, EquippedSlot::Charm3);

    // Ring routing: selected Right Ring -> Ring2, then next ring fills empty Ring1.
    let (out_r2, _) = session.apply_paste_equipped_gear_with_context(
        FIXTURE_RING_RIGHT,
        None,
        Some(EquippedSlot::Ring2),
        5_000,
    );
    assert_eq!(out_r2.equipped_slots[0].0, EquippedSlot::Ring2);
    let (out_r1, _) = session.apply_paste_equipped_gear_with_context(
        FIXTURE_RING_LEFT,
        None,
        Some(EquippedSlot::Belt),
        5_100,
    );
    assert_eq!(out_r1.equipped_slots[0].0, EquippedSlot::Ring1);

    // Totals must switch cleanly between Set I and Set II without double-counting,
    // and Charm cold res (+25%) must NOT leak into passive character sheet totals.
    let map = session.active_equipped_gear().unwrap();
    let totals_s1 = aggregate_equipped_totals_for_weapon_set(map, WeaponSet::Set1);
    let totals_s2 = aggregate_equipped_totals_for_weapon_set(map, WeaponSet::Set2);
    assert_eq!(totals_s1.weapon_total_dps, 98); // Bow Set I only
    assert_eq!(totals_s2.weapon_total_dps, 20); // Wand Set II only: ((12+22)/2)*1.2 = 20.4 -> 20
    assert_eq!(totals_s1.fire_res, 49); // Quiver (24) + Left Ring (25)
    assert_eq!(totals_s2.fire_res, 25); // Left Ring (25) only (Set I Quiver excluded!)
    assert_eq!(totals_s1.cold_res, 28); // Right Ring (28); Freeze Charm (+25%) excluded!
    assert_eq!(totals_s2.cold_res, 58); // Right Ring (28) + Focus (30); Freeze Charm excluded!
    assert_eq!(totals_s1.equipped_count, 9); // 2 weapons + 2 rings + 2 flasks + 3 charms
    assert_eq!(totals_s2.equipped_count, 9);

    // Flask staleness: low-level Life Flask at Lv 30 is flagged UpgradePriority while Charms stay Strong/Ok.
    session.local_status.character_name = Some("RangerQA".to_string());
    session.local_status.level = 30;
    let _ = session.apply_paste_equipped_gear(FIXTURE_LOW_LIFE_FLASK, None, 6_000);
    let map2 = session.active_equipped_gear().unwrap();
    let bracket = session.active_bracket().unwrap();
    let eval = evaluate_equipped_gear_for_weapon_set(
        map2,
        WeaponSet::Set1,
        bracket,
        &session.local_status,
    );
    let life_ev = eval
        .evaluations
        .iter()
        .find(|e| e.slot == EquippedSlot::LifeFlask)
        .expect("life flask eval");
    assert_eq!(life_ev.grade, SlotUpgradeGrade::UpgradePriority);
    let charm_ev = eval
        .evaluations
        .iter()
        .find(|e| e.slot == EquippedSlot::Charm1)
        .expect("charm1 eval");
    assert_ne!(
        charm_ev.grade,
        SlotUpgradeGrade::UpgradePriority,
        "low-level utility charms must not be flagged stale"
    );
}

#[test]
fn v032_direct_trade2_urls_work_for_all_17_logical_slots_including_flasks_charms_and_set2() {
    let mut session = CompanionSession::new(PlayerSlot::David);
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.local_status.character_name = Some("RangerTrade".to_string());
    session.local_status.level = 28;
    session.trade2_settings = Trade2Settings {
        league: "Conquerors of Wraeclast".to_string(),
        status: Trade2Status::Securable,
        max_buyout_amount: Some(5),
        max_buyout_currency: Trade2Currency::Exalted,
        cap_req_level: true,
    };

    // Equip Weapon Set II Wand + Focus so Set II resolves exact Wand/Focus categories.
    session.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    let _ = session.apply_paste_equipped_gear(
        &format!("{FIXTURE_WAND_SET2}\n\n{FIXTURE_FOCUS_SET2}"),
        None,
        1_000,
    );

    let bracket = session.active_bracket().unwrap();
    let equipped = session.active_equipped_gear().unwrap();

    for slot in EquippedSlot::ALL {
        let plan = build_trade2_equipped_slot_search(
            slot,
            Some(bracket),
            equipped.get(&slot),
            &session.local_status,
            &session.trade2_settings,
        );
        assert!(
            plan.url.starts_with(TRADE2_SEARCH_URL_PREFIX),
            "slot {slot:?} invalid URL prefix: {}",
            plan.url
        );
        assert!(
            plan.url.contains("Conquerors%20of%20Wraeclast?q="),
            "slot {slot:?} missing RFC3986 league encoding"
        );
        let json: serde_json::Value =
            serde_json::from_str(&plan.payload_json).expect("valid Trade2 JSON payload");
        assert_eq!(json["query"]["status"]["option"], "securable");
        assert_eq!(
            json["query"]["filters"]["req_filters"]["filters"]["lvl"]["max"],
            28
        );
        assert_eq!(
            json["query"]["filters"]["trade_filters"]["filters"]["price"]["option"],
            "exalted"
        );
        assert_eq!(
            json["query"]["filters"]["trade_filters"]["filters"]["price"]["max"],
            5
        );
        assert_eq!(json["sort"]["price"], "asc");

        // Never emit an empty `filters: []` stat group.
        if let Some(stats) = json["query"].get("stats") {
            let arr = stats.as_array().expect("stats array");
            assert!(!arr.is_empty());
            assert!(!arr[0]["filters"].as_array().unwrap().is_empty());
        }
    }

    // Exact verified official PoE 2 1.0 category IDs for Flasks, Charms & Set II.
    assert_eq!(
        resolve_trade2_category_for_equipped_slot(EquippedSlot::LifeFlask, None, None),
        Some("flask.life")
    );
    assert_eq!(
        resolve_trade2_category_for_equipped_slot(EquippedSlot::ManaFlask, None, None),
        Some("flask.mana")
    );
    for charm in EquippedSlot::CHARMS {
        assert_eq!(
            resolve_trade2_category_for_equipped_slot(charm, None, None),
            Some("flask.charm")
        );
        let plan = build_trade2_equipped_slot_search(
            charm,
            Some(bracket),
            None,
            &session.local_status,
            &session.trade2_settings,
        );
        assert_eq!(plan.category_option, Some("flask.charm"));
        assert!(
            plan.mapped_stats.is_empty(),
            "charms omit empty stats group"
        );
        assert!(!plan.payload_json.contains("\"stats\""));
    }

    let wand_plan = build_trade2_equipped_slot_search(
        EquippedSlot::Weapon2,
        Some(bracket),
        equipped.get(&EquippedSlot::Weapon2),
        &session.local_status,
        &session.trade2_settings,
    );
    assert_eq!(wand_plan.category_option, Some("weapon.wand"));
    assert!(
        wand_plan.mapped_stats.is_empty(),
        "Set II Wand on a Bow build must not inherit incompatible Bow-only priority stats"
    );

    let focus_plan = build_trade2_equipped_slot_search(
        EquippedSlot::Offhand2,
        Some(bracket),
        equipped.get(&EquippedSlot::Offhand2),
        &session.local_status,
        &session.trade2_settings,
    );
    assert_eq!(focus_plan.category_option, Some("armour.focus"));
}

#[test]
fn v032_lossless_v031_state_migration_legacy_slot_aliases_and_17_slot_roundtrip() {
    // 1. Verify legacy JSON key aliases: MainHand -> Weapon, OffHand -> Offhand,
    //    Ring -> Ring1 (LeftRing), LeftRing -> Ring1, RightRing -> Ring2.
    let alias_json = r#"{
        "MainHand": {
            "slot": "MainHand",
            "item_class": "Bows",
            "rarity": "Rare",
            "item_name": "Legacy Bow",
            "base_type": "Dualstring Bow"
        },
        "OffHand": {
            "slot": "OffHand",
            "item_class": "Quivers",
            "rarity": "Rare",
            "item_name": "Legacy Quiver",
            "base_type": "Primed Quiver"
        },
        "Ring": {
            "slot": "Ring",
            "item_class": "Rings",
            "rarity": "Rare",
            "item_name": "Legacy Single Ring",
            "base_type": "Ruby Ring"
        },
        "RightRing": {
            "slot": "RightRing",
            "item_class": "Rings",
            "rarity": "Rare",
            "item_name": "Legacy Right Ring",
            "base_type": "Sapphire Ring"
        }
    }"#;
    let parsed_map: BTreeMap<EquippedSlot, EquippedItem> =
        serde_json::from_str(alias_json).expect("deserialize legacy aliases");
    assert_eq!(parsed_map[&EquippedSlot::Weapon].item_name, "Legacy Bow");
    assert_eq!(
        parsed_map[&EquippedSlot::Offhand].item_name,
        "Legacy Quiver"
    );
    assert_eq!(
        parsed_map[&EquippedSlot::Ring1].item_name,
        "Legacy Single Ring"
    );
    assert_eq!(
        parsed_map[&EquippedSlot::Ring2].item_name,
        "Legacy Right Ring"
    );

    // 2. Full v0.3.1 state.json (no active_weapon_set field) loads losslessly preserving
    //    bonuses_by_build, custom bracket notes/regex, manual_passive_overrides, player names,
    //    and equipped gear.
    let mut v031_session = CompanionSession::new(PlayerSlot::David);
    v031_session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    v031_session.apply(SessionEvent::UpdatePlayerNames {
        local_name: "ArcherOne".to_string(),
        partner_name: "MinionTwo".to_string(),
    });
    v031_session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 100,
    });
    v031_session.apply(SessionEvent::UpdateBracket {
        build_id: "ice_shot_deadeye".to_string(),
        bracket_index: 1,
        vendor_regex: Some("custom|bow|regex".to_string()),
        notes: Some("Keep custom Act 2 note".to_string()),
    });
    v031_session.manual_passive_overrides.insert(
        "ice_shot_deadeye".to_string(),
        ManualPassiveOverrides {
            added: BTreeSet::from([28992]),
            removed: BTreeSet::new(),
        },
    );
    let _ = v031_session.apply_paste_equipped_gear(
        &format!("{FIXTURE_BOW_SET1}\n\n{FIXTURE_RING_LEFT}"),
        None,
        1_000,
    );

    let mut raw = serde_json::to_value(&v031_session).expect("serialize v0.3.1 state");
    raw.as_object_mut().unwrap().remove("active_weapon_set");
    let temp = TempDir::new().expect("tempdir");
    fs::write(
        temp.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&raw).unwrap(),
    )
    .expect("write v0.3.1 state.json");

    let mut loaded = load_session(temp.path())
        .expect("load v0.3.1")
        .expect("session");
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.active_weapon_set(), WeaponSet::Set1);
    assert_eq!(loaded.effective_local_name(), "ArcherOne");
    assert_eq!(loaded.effective_partner_name(), "MinionTwo");
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert_eq!(
        loaded.active_build().unwrap().brackets[1].vendor_regex,
        "custom|bow|regex"
    );
    assert_eq!(
        loaded.active_build().unwrap().brackets[1].notes,
        "Keep custom Act 2 note"
    );
    assert!(
        loaded.manual_passive_overrides["ice_shot_deadeye"]
            .added
            .contains(&28992)
    );
    assert_eq!(
        loaded.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "Storm Song"
    );
    assert_eq!(
        loaded.active_equipped_gear().unwrap()[&EquippedSlot::Ring1].item_name,
        "Ember Band"
    );

    // 3. Atomic round-trip with Weapon Set II active + Flasks + Charms persisted.
    loaded.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    let _ = loaded.apply_paste_equipped_gear(
        &format!(
            "{FIXTURE_WAND_SET2}\n\n{FIXTURE_FOCUS_SET2}\n\n{FIXTURE_LIFE_FLASK}\n\n{FIXTURE_MANA_FLASK}\n\n{FIXTURE_CHARM_BLEED}"
        ),
        None,
        2_000,
    );
    save_session_atomic(temp.path(), &loaded).expect("save v0.3.2");
    let reloaded = load_session(temp.path())
        .expect("reload v0.3.2")
        .expect("reloaded session");
    assert_eq!(reloaded.schema_version, 1);
    assert_eq!(reloaded.active_weapon_set(), WeaponSet::Set2);
    let eq = reloaded.active_equipped_gear().unwrap();
    assert_eq!(eq[&EquippedSlot::Weapon].item_name, "Storm Song");
    assert_eq!(eq[&EquippedSlot::Weapon2].item_name, "Rune Branch");
    assert_eq!(eq[&EquippedSlot::Offhand2].item_name, "Aether Ward");
    assert_eq!(
        eq[&EquippedSlot::LifeFlask].item_name,
        "Bubbling Ultimate Life Flask of the Brewer"
    );
    assert_eq!(
        eq[&EquippedSlot::ManaFlask].item_name,
        "Ample Ultimate Mana Flask of Abundance"
    );
    assert_eq!(
        eq[&EquippedSlot::Charm1].item_name,
        "Staunching Charm of Guarding"
    );
}

#[test]
fn r3_1_overflow_vendor_regex_idempotency_uses_exact_line_equality() {
    let mut session = CompanionSession::new(PlayerSlot::David);
    let pack = session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        .expect("deadeye pack");

    // Craft two overlapping old brackets whose combined custom regexes overflow 250 chars
    // with ONLY the short overflow token (`tailtok`), while an existing note already contains
    // a LONGER superstring line (`Preserved overflow vendor regex: tailtok_longer`).
    let mut long_prefix_a = (0..15)
        .map(|i| format!("custom_alpha_{i:02}"))
        .collect::<Vec<_>>()
        .join("|"); // 15*15 + 14 = 239 chars
    long_prefix_a.push_str("|pad123456"); // 249 chars (fits within 250-char PoE 2 cap)
    assert_eq!(long_prefix_a.chars().count(), 249);

    let overflow_short = "tailtok";
    pack.brackets[0].min_level = 1;
    pack.brackets[0].max_level = 15;
    pack.brackets[0].vendor_regex = long_prefix_a.clone();
    pack.brackets[0].notes = format!("Preserved overflow vendor regex: {overflow_short}_longer");

    let mut b_overlap = pack.brackets[0].clone();
    b_overlap.id = "ice_shot_deadeye_overlap_extra".to_string();
    b_overlap.vendor_regex = overflow_short.to_string();
    b_overlap.notes = String::new();
    pack.brackets.insert(1, b_overlap);

    // First refresh MUST append the exact shorter overflow line even though a longer
    // superstring line exists in notes.
    session.refresh_bundled_presets();
    let notes_after_first = session
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap()
        .brackets[0]
        .notes
        .clone();
    let exact_short_line = format!("Preserved overflow vendor regex: {overflow_short}");
    assert_eq!(
        notes_after_first
            .lines()
            .filter(|l| l.trim() == exact_short_line)
            .count(),
        1,
        "exact shorter overflow line must be preserved alongside longer superstring line: {notes_after_first:?}"
    );
    assert_eq!(
        notes_after_first
            .lines()
            .filter(
                |l| l.trim() == format!("Preserved overflow vendor regex: {overflow_short}_longer")
            )
            .count(),
        1
    );

    // Second refresh MUST remain idempotent (still exactly 1 copy of each line).
    session.refresh_bundled_presets();
    let notes_after_second = session
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap()
        .brackets[0]
        .notes
        .clone();
    assert_eq!(notes_after_second, notes_after_first);
}

#[test]
fn f2_exact_poe2_item_class_takes_precedence_over_base_type_keywords_for_all_weapons() {
    let session = CompanionSession::new(PlayerSlot::David);
    let settings = Trade2Settings::default();

    // Every PoE 2 1.0 weapon Item Class, explicitly including Two-Hand bases whose names
    // contain 1H substrings ("Greathammer", "Iron Sword", "Executioner Axe").
    let weapon_cases = [
        ("Two Hand Maces", "Greathammer", "weapon.twomace"),
        ("Two Hand Maces", "Forge Maul", "weapon.twomace"),
        ("Two Hand Swords", "Broad Greatsword", "weapon.twosword"),
        ("Two Hand Swords", "Iron Sword", "weapon.twosword"),
        ("Two Hand Axes", "Executioner Axe", "weapon.twoaxe"),
        ("One Hand Maces", "Warhammer", "weapon.onemace"),
        ("One Hand Swords", "Short Sword", "weapon.onesword"),
        ("One Hand Axes", "Cleaver Axe", "weapon.oneaxe"),
        ("Bows", "Dualstring Bow", "weapon.bow"),
        ("Crossbows", "Dyad Crossbow", "weapon.crossbow"),
        ("Quarterstaves", "Gothic Quarterstaff", "weapon.warstaff"),
        ("Staves", "Ashen Staff", "weapon.staff"),
        ("Wands", "Siphoning Wand", "weapon.wand"),
        ("Sceptres", "Rattling Sceptre", "weapon.sceptre"),
        ("Spears", "Hunting Spear", "weapon.spear"),
        ("Daggers", "Phantom Kris", "weapon.dagger"),
        ("Claws", "Terror Claw", "weapon.claw"),
        ("Flails", "Slender Flail", "weapon.flail"),
        ("Talismans", "Ashbark Talisman", "weapon.talisman"),
    ];

    for (item_class, base_type, expected_slug) in weapon_cases {
        assert_eq!(
            resolve_trade2_category_from_item_class(item_class),
            Some(expected_slug),
            "exact Item Class '{item_class}' must map to '{expected_slug}'"
        );

        let raw = format!(
            "Item Class: {item_class}\nRarity: Rare\nTest Weapon\n{base_type}\n--------\nRequires: Level 30\n--------\n+20 to Strength\n"
        );
        let parsed = parse_poe2_clipboard_items(&raw);
        assert!(
            parsed.errors.is_empty(),
            "parse error for {item_class}/{base_type}: {:?}",
            parsed.errors
        );
        let equipped_w2 = parsed.items[0]
            .clone()
            .into_equipped(EquippedSlot::Weapon2, 100);
        let equipped_w1 = parsed.items[0]
            .clone()
            .into_equipped(EquippedSlot::Weapon, 100);

        // Both Weapon2 (regardless of Set I recommended_base) and Weapon (when no base hint)
        // must resolve the exact verified Trade2 slug from Item Class first.
        assert_eq!(
            resolve_trade2_category_for_equipped_slot(
                EquippedSlot::Weapon2,
                Some("Dualstring Bow"),
                Some(&equipped_w2)
            ),
            Some(expected_slug),
            "Weapon2 {item_class}/{base_type}"
        );
        assert_eq!(
            resolve_trade2_category_for_equipped_slot(
                EquippedSlot::Weapon,
                None,
                Some(&equipped_w1)
            ),
            Some(expected_slug),
            "Weapon1 {item_class}/{base_type}"
        );

        let plan = build_trade2_equipped_slot_search(
            EquippedSlot::Weapon2,
            session.active_bracket(),
            Some(&equipped_w2),
            &session.local_status,
            &settings,
        );
        assert_eq!(plan.category_option, Some(expected_slug));
        let json: serde_json::Value =
            serde_json::from_str(&plan.payload_json).expect("valid Trade2 JSON");
        assert_eq!(
            json["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
            expected_slug,
            "payload category for {item_class}/{base_type}"
        );
    }

    // Offhand Item Classes & Shield subtype refinement.
    for (item_class, base_type, expected_slug) in [
        ("Quivers", "Primed Quiver", "armour.quiver"),
        ("Foci", "Crystal Focus", "armour.focus"),
        ("Bucklers", "Iron Buckler", "armour.buckler"),
        ("Shields", "Braced Tower Shield", "armour.towershield"),
        ("Shields", "Sigil Crest Shield", "armour.crestshield"),
        ("Shields", "Pelted Targe", "armour.targe"),
        ("Shields", "Oak Barrier", "armour.shield"),
    ] {
        let item = EquippedItem {
            slot: EquippedSlot::Offhand2,
            item_class: item_class.to_string(),
            rarity: nem_poe2_core::ItemRarity::Rare,
            item_name: "Test Offhand".to_string(),
            base_type: base_type.to_string(),
            requires_level: Some(25),
            item_level: Some(28),
            physical_dps: None,
            total_dps: None,
            defenses: Default::default(),
            mods: Vec::new(),
            is_unidentified: false,
            pasted_at_ms: 200,
        };
        assert_eq!(
            resolve_trade2_category_for_equipped_slot(
                EquippedSlot::Offhand2,
                Some("Primed Quiver"),
                Some(&item)
            ),
            Some(expected_slug),
            "Offhand2 {item_class}/{base_type}"
        );
    }

    // Fallback to base-type keywords ONLY when item_class is absent/unmapped.
    let unmapped_item = EquippedItem {
        slot: EquippedSlot::Weapon2,
        item_class: String::new(),
        rarity: nem_poe2_core::ItemRarity::Rare,
        item_name: "Crushing Blow".to_string(),
        base_type: "Greathammer".to_string(),
        requires_level: Some(25),
        item_level: Some(28),
        physical_dps: None,
        total_dps: None,
        defenses: Default::default(),
        mods: Vec::new(),
        is_unidentified: false,
        pasted_at_ms: 300,
    };
    assert_eq!(
        resolve_trade2_category_for_equipped_slot(
            EquippedSlot::Weapon2,
            None,
            Some(&unmapped_item)
        ),
        Some("weapon.twomace")
    );
}

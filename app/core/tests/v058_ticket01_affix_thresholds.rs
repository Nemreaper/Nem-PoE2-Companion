use std::collections::HashSet;

use nem_poe2_core::{
    AffixAvailability, ArmorDefenseArchetype, LevelBracketTier, ROLL_VALUE_SCALE, evaluate_affix,
    format_affix_range, format_scaled_roll, good_to_have_catalog_for_slot, is_min_prefill_exempt,
    load_embedded_affix_thresholds, min_req_lvl_for_ilvl, parse_scaled_roll_input,
    resolve_trade2_stat_id,
};

#[test]
fn embedded_catalog_loads_and_matches_pinned_schema() {
    let catalog = load_embedded_affix_thresholds();
    assert_eq!(catalog.schema_version, 1);
    assert_eq!(catalog.value_scale, ROLL_VALUE_SCALE);
    assert_eq!(catalog.game_version, "1.0");
    assert_eq!(
        catalog.pob2_commit,
        "4565cdc831ca446750b17095cd60c135c72c1a65"
    );
    assert!(
        catalog.entries.len() >= 150,
        "expected full PoE 2 1.0 affix catalog, got {}",
        catalog.entries.len()
    );
}

#[test]
fn integer_equippability_boundaries_match_ilvl_16_at_lv_12() {
    assert_eq!(min_req_lvl_for_ilvl(1), 0);
    assert_eq!(min_req_lvl_for_ilvl(12), 9);
    assert_eq!(min_req_lvl_for_ilvl(16), 12);
    assert_eq!(min_req_lvl_for_ilvl(18), 14);
    assert_eq!(min_req_lvl_for_ilvl(33), 26);
    assert_eq!(min_req_lvl_for_ilvl(37), 29);
    assert_eq!(min_req_lvl_for_ilvl(46), 36);

    // Chaos Resistance on boots: ilvl 16 -> locked at Lv 11, unlocked at Lv 12.
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_total_chaos_resistance", "armour.boots", 11),
        AffixAvailability::Locked {
            min_ilvl: 16,
            min_req_lvl: 12,
            first_tier_min_x100: 400,
            first_tier_max_x100: 700,
        }
    ));
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_total_chaos_resistance", "armour.boots", 12),
        AffixAvailability::Available {
            bracket_tier: LevelBracketTier::Lv1To15,
            available_min_x100: 400,
            available_max_x100: 700,
            unlocked_tier_count: 1,
            recommended_min_x100: None,
            ..
        }
    ));
}

#[test]
fn boots_amulet_and_bow_real_fixtures_at_lv_10_12_24_45() {
    // Boots Movement Speed at Lv 10 (1 tier -> Any), Lv 12 (2 tiers -> 15%), Lv 24 (next 20% at Lv 26), Lv 45 (25%).
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_increased_movement_speed", "armour.boots", 10),
        AffixAvailability::Available {
            available_min_x100: 1000,
            available_max_x100: 1000,
            unlocked_tier_count: 1,
            recommended_min_x100: None,
            next_tier_req_lvl: Some(12),
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_increased_movement_speed", "armour.boots", 12),
        AffixAvailability::Available {
            available_min_x100: 1000,
            available_max_x100: 1500,
            unlocked_tier_count: 2,
            recommended_min_x100: Some(1500),
            next_tier_req_lvl: Some(26),
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_increased_movement_speed", "armour.boots", 24),
        AffixAvailability::Available {
            bracket_tier: LevelBracketTier::Lv16To32,
            available_min_x100: 1000,
            available_max_x100: 1500,
            recommended_min_x100: Some(1500),
            next_tier_min_x100: Some(2000),
            next_tier_req_lvl: Some(26),
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_increased_movement_speed", "armour.boots", 45),
        AffixAvailability::Available {
            bracket_tier: LevelBracketTier::Lv33To45,
            available_min_x100: 1000,
            available_max_x100: 2500,
            recommended_min_x100: Some(2500),
            ..
        }
    ));

    // Boots pure % increased Evasion Rating at Lv 45: pure-over-hybrid yields 55% (5500), NOT hybrid 25%.
    assert!(matches!(
        evaluate_affix("explicit.stat_124859000", "armour.boots", 45),
        AffixAvailability::Available {
            available_min_x100: 1500,
            available_max_x100: 7900,
            recommended_min_x100: Some(5500),
            ..
        }
    ));

    // Amulet Spirit at Lv 10 (locked, Requires Lv 12) vs Lv 12 (1 unlocked tier -> Any) vs Lv 24 (2 tiers -> 30).
    assert!(matches!(
        evaluate_affix("explicit.stat_3981240776", "accessory.amulet", 10),
        AffixAvailability::Locked {
            min_ilvl: 16,
            min_req_lvl: 12,
            first_tier_min_x100: 3000,
            first_tier_max_x100: 3300,
        }
    ));
    assert!(matches!(
        evaluate_affix("explicit.stat_3981240776", "accessory.amulet", 12),
        AffixAvailability::Available {
            unlocked_tier_count: 1,
            recommended_min_x100: None,
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix("explicit.stat_3981240776", "accessory.amulet", 24),
        AffixAvailability::Available {
            unlocked_tier_count: 2,
            recommended_min_x100: Some(3000),
            ..
        }
    ));

    // Amulet +Projectile Skills at Lv 10 (+1 only -> Any, next +2 at Lv 32).
    assert!(matches!(
        evaluate_affix("explicit.stat_1202301673", "accessory.amulet", 10),
        AffixAvailability::Available {
            available_min_x100: 100,
            available_max_x100: 100,
            unlocked_tier_count: 1,
            recommended_min_x100: None,
            next_tier_min_x100: Some(200),
            next_tier_req_lvl: Some(32),
            ..
        }
    ));
    // At Lv 70, Amulet +Projectile Skills unlocks +1/+2/+3 -> recommended_min = +2 (200).
    assert!(matches!(
        evaluate_affix("explicit.stat_1202301673", "accessory.amulet", 70),
        AffixAvailability::Available {
            available_max_x100: 300,
            recommended_min_x100: Some(200),
            ..
        }
    ));

    // Bow +Projectile Skills: locked at Lv 12 (Requires Lv 14), unlocked at Lv 14.
    assert!(matches!(
        evaluate_affix("explicit.stat_1202301673", "weapon.bow", 12),
        AffixAvailability::Locked {
            min_ilvl: 18,
            min_req_lvl: 14,
            first_tier_min_x100: 100,
            first_tier_max_x100: 100,
        }
    ));
    assert!(matches!(
        evaluate_affix("explicit.stat_1202301673", "weapon.bow", 14),
        AffixAvailability::Available {
            available_min_x100: 100,
            available_max_x100: 100,
            recommended_min_x100: None,
            ..
        }
    ));

    // Bow Attack Speed caps at 17-19% (ilvl 37 -> req_lvl 29), NOT 28%.
    assert!(matches!(
        evaluate_affix("explicit.stat_210067635", "weapon.bow", 80),
        AffixAvailability::Available {
            available_min_x100: 500,
            available_max_x100: 1900,
            next_tier_req_lvl: None,
            ..
        }
    ));
}

#[test]
fn all_16_pseudo_stat_ids_are_bridged_correctly() {
    // 1-6: Core non-res pseudos
    let non_res_cases = [
        ("pseudo.pseudo_total_life", "armour.boots"),
        ("pseudo.pseudo_total_mana", "armour.boots"),
        ("pseudo.pseudo_increased_movement_speed", "armour.boots"),
        ("pseudo.pseudo_total_strength", "armour.boots"),
        ("pseudo.pseudo_total_dexterity", "armour.boots"),
        ("pseudo.pseudo_total_intelligence", "armour.boots"),
    ];
    for (stat_id, slot) in non_res_cases {
        assert!(
            !is_min_prefill_exempt(stat_id),
            "{stat_id} must not be min-prefill exempt"
        );
        match evaluate_affix(stat_id, slot, 60) {
            AffixAvailability::Available {
                recommended_min_x100: Some(min_val),
                ..
            } => assert!(min_val > 0, "{stat_id} on {slot} should have positive min"),
            other => panic!(
                "expected Available with recommended_min for {stat_id} on {slot}, got {other:?}"
            ),
        }
    }

    // 7: pseudo_total_attributes -> Available on jewellery, intentionally Unknown on non-jewellery.
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_total_attributes", "accessory.amulet", 60),
        AffixAvailability::Available {
            recommended_min_x100: Some(_),
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_total_attributes", "accessory.ring", 60),
        AffixAvailability::Available {
            recommended_min_x100: Some(_),
            ..
        }
    ));
    assert_eq!(
        evaluate_affix("pseudo.pseudo_total_attributes", "armour.boots", 60),
        AffixAvailability::Unknown
    );

    // 8-9: Slot-aware Energy Shield bridges (local on armour.*, global on accessory.amulet).
    for stat_id in [
        "pseudo.pseudo_total_energy_shield",
        "pseudo.pseudo_increased_energy_shield",
    ] {
        for slot in ["armour.chest", "accessory.amulet"] {
            assert!(
                matches!(
                    evaluate_affix(stat_id, slot, 60),
                    AffixAvailability::Available {
                        recommended_min_x100: Some(_),
                        ..
                    }
                ),
                "expected Available with recommended_min for {stat_id} on {slot}"
            );
        }
    }

    // 10-16: All 7 resistance pseudo IDs strictly exempt (recommended_min_x100 == None even at Lv 80).
    let res_pseudos = [
        ("pseudo.pseudo_total_fire_resistance", "armour.boots"),
        ("pseudo.pseudo_total_cold_resistance", "armour.boots"),
        ("pseudo.pseudo_total_lightning_resistance", "armour.boots"),
        ("pseudo.pseudo_total_chaos_resistance", "armour.boots"),
        (
            "pseudo.pseudo_total_all_elemental_resistances",
            "accessory.amulet",
        ),
        (
            "pseudo.pseudo_total_all_elemental_resistances",
            "armour.boots",
        ),
        ("pseudo.pseudo_total_elemental_resistance", "armour.boots"),
        ("pseudo.pseudo_total_resistance", "armour.boots"),
    ];
    for (stat_id, slot) in res_pseudos {
        assert!(
            is_min_prefill_exempt(stat_id),
            "{stat_id} must be min-prefill exempt"
        );
        match evaluate_affix(stat_id, slot, 80) {
            AffixAvailability::Available {
                recommended_min_x100: None,
                ..
            } => {}
            other => panic!(
                "expected Available with recommended_min=None for {stat_id} on {slot}, got {other:?}"
            ),
        }
    }

    // All Ele Res requires Lv 9 on amulet; composite res never level-locked at Lv 1.
    assert!(matches!(
        evaluate_affix(
            "pseudo.pseudo_total_all_elemental_resistances",
            "accessory.amulet",
            8
        ),
        AffixAvailability::Locked {
            min_ilvl: 12,
            min_req_lvl: 9,
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix(
            "pseudo.pseudo_total_elemental_resistance",
            "armour.boots",
            1
        ),
        AffixAvailability::Available {
            recommended_min_x100: None,
            ..
        }
    ));
    assert!(matches!(
        evaluate_affix("pseudo.pseudo_total_resistance", "armour.boots", 1),
        AffixAvailability::Available {
            recommended_min_x100: None,
            ..
        }
    ));
}

#[test]
fn flat_added_damage_is_strictly_exempt_and_decimals_preserve_precision() {
    assert!(is_min_prefill_exempt("explicit.stat_1940865751"));
    assert!(matches!(
        evaluate_affix("explicit.stat_1940865751", "weapon.bow", 70),
        AffixAvailability::Available {
            recommended_min_x100: None,
            ..
        }
    ));

    // Decimal formatting & parsing round-trip.
    assert_eq!(format_scaled_roll(1500), "15");
    assert_eq!(format_scaled_roll(2910), "29.1");
    assert_eq!(format_scaled_roll(35), "0.35");
    assert_eq!(format_scaled_roll(0), "0");
    assert_eq!(
        format_affix_range("explicit.stat_2250533757", 1000, 1500),
        "10-15%"
    );
    assert_eq!(
        format_affix_range("explicit.stat_1202301673", 100, 100),
        "+1"
    );
    assert_eq!(
        format_affix_range("explicit.stat_3325883026", 2910, 3300),
        "29.1-33"
    );
    assert_eq!(
        format_affix_range("explicit.stat_731781020", 30, 35),
        "0.3-0.35"
    );

    assert_eq!(parse_scaled_roll_input("15"), Some(1500));
    assert_eq!(parse_scaled_roll_input("15%"), Some(1500));
    assert_eq!(parse_scaled_roll_input("29.1"), Some(2910));
    assert_eq!(parse_scaled_roll_input("0.35"), Some(35));
    assert_eq!(parse_scaled_roll_input(""), None);
    assert_eq!(parse_scaled_roll_input("abc"), None);

    // Decimal continuous mods preserve exact tenths/hundredths in recommended_min_x100 (no integer rounding).
    match evaluate_affix("explicit.stat_731781020", "accessory.belt", 75) {
        AffixAvailability::Available {
            available_min_x100: 30,
            available_max_x100: 62,
            recommended_min_x100: Some(50),
            ..
        } => {}
        other => panic!("unexpected BeltFlaskChargeGeneration eval: {other:?}"),
    }
    match evaluate_affix("explicit.stat_3325883026", "armour.chest", 80) {
        AffixAvailability::Available {
            recommended_min_x100: Some(2910),
            ..
        } => {}
        other => panic!("unexpected LifeRegeneration eval at Lv 80: {other:?}"),
    }
    match evaluate_affix("explicit.stat_2557965901", "armour.gloves", 70) {
        AffixAvailability::Available {
            available_max_x100: 990,
            recommended_min_x100: Some(800),
            ..
        } => {}
        other => panic!("unexpected LifeLeech eval at Lv 70: {other:?}"),
    }
}

#[test]
fn good_to_have_catalog_deduplicates_resolves_and_sorts_unlocked_first() {
    let exclude: HashSet<&str> = HashSet::from([
        "pseudo.pseudo_total_life",
        "pseudo.pseudo_increased_movement_speed",
    ]);
    let cands = good_to_have_catalog_for_slot(
        "armour.boots",
        Some(ArmorDefenseArchetype::Evasion),
        &exclude,
        10,
    );
    assert!(
        (5..=6).contains(&cands.len()),
        "expected 5-6 GTH candidates on boots, got {}",
        cands.len()
    );
    let mut seen = HashSet::new();
    let mut saw_locked = false;
    for cand in &cands {
        assert!(
            !exclude.contains(cand.stat_id),
            "excluded stat leaked: {}",
            cand.stat_id
        );
        assert!(
            seen.insert(cand.stat_id),
            "duplicate stat_id: {}",
            cand.stat_id
        );
        assert_eq!(
            resolve_trade2_stat_id(cand.raw_phrase),
            Some(cand.stat_id),
            "GTH raw_phrase '{}' must resolve to '{}'",
            cand.raw_phrase,
            cand.stat_id
        );
        if cand.availability.is_locked() {
            saw_locked = true;
        } else {
            assert!(
                !saw_locked,
                "unlocked candidate appeared after locked candidate"
            );
        }
    }

    // Verify all major slot pools resolve every candidate cleanly via resolve_trade2_stat_id.
    let empty: HashSet<&str> = HashSet::new();
    for slot in [
        "armour.helmet",
        "armour.chest",
        "armour.gloves",
        "armour.boots",
        "accessory.amulet",
        "accessory.ring",
        "accessory.belt",
        "armour.quiver",
        "armour.focus",
        "armour.shield",
        "weapon.bow",
        "weapon.wand",
        "weapon.sceptre",
    ] {
        let list = good_to_have_catalog_for_slot(
            slot,
            Some(ArmorDefenseArchetype::EnergyShield),
            &empty,
            12,
        );
        assert!(!list.is_empty(), "slot {slot} should have GTH candidates");
        for cand in list {
            assert_eq!(
                resolve_trade2_stat_id(cand.raw_phrase),
                Some(cand.stat_id),
                "slot {slot}: '{}' must resolve to '{}'",
                cand.raw_phrase,
                cand.stat_id
            );
        }
    }
}

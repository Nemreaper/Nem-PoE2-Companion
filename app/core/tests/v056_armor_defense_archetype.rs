//! Regression suite for `Nem-PoE2-Companion` `v0.5.6` — Per-Build Armor Defense Archetype Filter.
//!
//! Covers:
//! 1. `ArmorDefenseArchetype` enum variants, labels, and `snake_case` serde round-trips.
//! 2. Single-source class smart defaults across all 12 PoE 2 `1.0` base classes, all 27
//!    ascendancies, and unknown fallback (`Any`), plus build resolution precedence.
//! 3. Per-build persistence on `BuildPack` under `STATE_SCHEMA_VERSION = 1` (lossless
//!    deserialization of pre-v0.5.6 `state.json`, canonicalization of matching defaults to `None`,
//!    explicit `Some(Any)` suppression, preservation across `refresh_bundled_presets`,
//!    `merge_colliding_build_packs`, `DuplicateBuildPack`, `export_build_loadout_json` /
//!    `parse_build_loadout_json`, and `CreateBlankLoadout`).

use std::collections::BTreeMap;

use nem_poe2_core::{
    ArmorDefenseArchetype, BuildPack, BuildSource, CompanionSession, EquippedItem, EquippedSlot,
    GearSlot, GearSlotPriority, ItemRarity, LevelBracket, PlayerStatus, STATE_SCHEMA_VERSION,
    SessionEffect, SessionEvent, Trade2QueryOptions, Trade2Settings,
    build_trade2_equipped_slot_search_with_options,
    build_trade2_equipped_slot_search_with_query_options, build_trade2_slot_search_with_options,
    build_trade2_slot_search_with_query_options, build_trade2_unique_search,
    default_armor_defense_archetype_for_build, default_armor_defense_archetype_for_class,
    effective_armor_defense_archetype, export_build_loadout_json, load_session_with_migration_flag,
    parse_build_loadout_json, save_session_atomic,
};

fn find_build<'a>(session: &'a CompanionSession, id: &str) -> Option<&'a BuildPack> {
    session.builds.iter().find(|b| b.id == id)
}

#[test]
fn enum_all_order_labels_and_snake_case_serde() {
    let expected = [
        (
            ArmorDefenseArchetype::Armour,
            "\"armour\"",
            "Armour (STR)",
            "AR",
        ),
        (
            ArmorDefenseArchetype::Evasion,
            "\"evasion\"",
            "Evasion (DEX)",
            "EV",
        ),
        (
            ArmorDefenseArchetype::EnergyShield,
            "\"energy_shield\"",
            "Energy Shield (INT)",
            "ES",
        ),
        (
            ArmorDefenseArchetype::EvasionEnergyShield,
            "\"evasion_energy_shield\"",
            "Evasion + Energy Shield (DEX/INT)",
            "EV + ES",
        ),
        (
            ArmorDefenseArchetype::ArmourEvasion,
            "\"armour_evasion\"",
            "Armour + Evasion (STR/DEX)",
            "AR + EV",
        ),
        (
            ArmorDefenseArchetype::ArmourEnergyShield,
            "\"armour_energy_shield\"",
            "Armour + Energy Shield (STR/INT)",
            "AR + ES",
        ),
        (
            ArmorDefenseArchetype::Any,
            "\"any\"",
            "Any (No Defense Filter)",
            "Any",
        ),
    ];

    assert_eq!(ArmorDefenseArchetype::ALL.len(), expected.len());
    for (idx, (variant, json_lit, display, short)) in expected.iter().enumerate() {
        assert_eq!(ArmorDefenseArchetype::ALL[idx], *variant);
        assert_eq!(variant.display_label(), *display);
        assert_eq!(variant.short_label(), *short);
        let serialized = serde_json::to_string(variant).expect("serialize archetype");
        assert_eq!(serialized, *json_lit);
        let roundtrip: ArmorDefenseArchetype =
            serde_json::from_str(&serialized).expect("deserialize archetype");
        assert_eq!(roundtrip, *variant);
    }
}

#[test]
fn class_smart_defaults_cover_all_12_classes_27_ascendancies_and_unknown_fallback() {
    let cases: &[(&str, ArmorDefenseArchetype)] = &[
        // Pure STR (15, 7, 7)
        ("Warrior", ArmorDefenseArchetype::Armour),
        ("Titan", ArmorDefenseArchetype::Armour),
        ("Warbringer", ArmorDefenseArchetype::Armour),
        ("Smith of Kitava", ArmorDefenseArchetype::Armour),
        ("Marauder", ArmorDefenseArchetype::Armour),
        // Pure DEX (7, 15, 7)
        ("Ranger", ArmorDefenseArchetype::Evasion),
        ("Deadeye", ArmorDefenseArchetype::Evasion),
        ("Pathfinder", ArmorDefenseArchetype::Evasion),
        ("Huntress", ArmorDefenseArchetype::Evasion),
        ("Amazon", ArmorDefenseArchetype::Evasion),
        ("Spirit Walker", ArmorDefenseArchetype::Evasion),
        ("Ritualist", ArmorDefenseArchetype::Evasion),
        // Pure INT (7, 7, 15)
        ("Witch", ArmorDefenseArchetype::EnergyShield),
        ("Infernalist", ArmorDefenseArchetype::EnergyShield),
        ("Blood Mage", ArmorDefenseArchetype::EnergyShield),
        ("Lich", ArmorDefenseArchetype::EnergyShield),
        ("Abyssal Lich", ArmorDefenseArchetype::EnergyShield),
        ("Sorceress", ArmorDefenseArchetype::EnergyShield),
        ("Stormweaver", ArmorDefenseArchetype::EnergyShield),
        ("Chronomancer", ArmorDefenseArchetype::EnergyShield),
        ("Disciple of Varashta", ArmorDefenseArchetype::EnergyShield),
        // Hybrid STR/DEX (11, 11, 7)
        ("Mercenary", ArmorDefenseArchetype::ArmourEvasion),
        ("Tactician", ArmorDefenseArchetype::ArmourEvasion),
        ("Witchhunter", ArmorDefenseArchetype::ArmourEvasion),
        ("Gemling Legionnaire", ArmorDefenseArchetype::ArmourEvasion),
        ("Duelist", ArmorDefenseArchetype::ArmourEvasion),
        ("Master at Arms", ArmorDefenseArchetype::ArmourEvasion),
        ("Knight", ArmorDefenseArchetype::ArmourEvasion),
        // Hybrid STR/INT (11, 7, 11)
        ("Druid", ArmorDefenseArchetype::ArmourEnergyShield),
        ("Oracle", ArmorDefenseArchetype::ArmourEnergyShield),
        ("Shaman", ArmorDefenseArchetype::ArmourEnergyShield),
        ("Templar", ArmorDefenseArchetype::ArmourEnergyShield),
        // Hybrid DEX/INT (7, 11, 11)
        ("Monk", ArmorDefenseArchetype::EvasionEnergyShield),
        ("Martial Artist", ArmorDefenseArchetype::EvasionEnergyShield),
        ("Invoker", ArmorDefenseArchetype::EvasionEnergyShield),
        (
            "Acolyte of Chayula",
            ArmorDefenseArchetype::EvasionEnergyShield,
        ),
        ("Shadow", ArmorDefenseArchetype::EvasionEnergyShield),
        ("Assassin", ArmorDefenseArchetype::EvasionEnergyShield),
        ("Infiltrator", ArmorDefenseArchetype::EvasionEnergyShield),
        // Unknown / empty fallback -> Any
        ("", ArmorDefenseArchetype::Any),
        ("Unknown Class", ArmorDefenseArchetype::Any),
    ];

    for (name, expected) in cases {
        assert_eq!(
            default_armor_defense_archetype_for_class(name),
            *expected,
            "class smart default mismatch for '{name}'"
        );
    }
}

#[test]
fn build_default_resolution_prefers_ascendancy_then_accepted_classes_then_any() {
    let mut pack = BuildPack {
        id: "test_pack".to_string(),
        name: "Test".to_string(),
        author: "Test".to_string(),
        source: BuildSource::CustomJson,
        accepted_class_names: vec!["Unknown".to_string(), "Ranger".to_string()],
        character_name: None,
        brackets: Vec::new(),
        raw_ggg_doc: None,
        source_url: None,
        ascendancy: Some("Assassin".to_string()),
        tree_steps: Vec::new(),
        user_renamed: false,
        user_modified: false,
        recommended_quest_choices: BTreeMap::new(),
        recommended_attribute_hints: BTreeMap::new(),
        default_active_stage_idx: None,
        guide_notes: BTreeMap::new(),
        loot_filter_links: Vec::new(),
        armor_defense_archetype: None,
        raw_pob2_xml_b64_gz: None,
    };

    // Ascendancy ("Assassin") takes precedence over accepted_class_names ("Ranger").
    assert_eq!(
        default_armor_defense_archetype_for_build(&pack),
        ArmorDefenseArchetype::EvasionEnergyShield
    );
    assert_eq!(
        effective_armor_defense_archetype(&pack),
        ArmorDefenseArchetype::EvasionEnergyShield
    );

    // Explicit override (including Some(Any)) takes precedence over class default.
    pack.armor_defense_archetype = Some(ArmorDefenseArchetype::Any);
    assert_eq!(
        effective_armor_defense_archetype(&pack),
        ArmorDefenseArchetype::Any
    );

    // Unknown ascendancy falls back to first non-Any accepted_class_names entry.
    pack.armor_defense_archetype = None;
    pack.ascendancy = Some("Mystery Ascendancy".to_string());
    assert_eq!(
        default_armor_defense_archetype_for_build(&pack),
        ArmorDefenseArchetype::Evasion
    );

    // No known class anywhere -> Any.
    pack.accepted_class_names = vec!["Unknown".to_string()];
    assert_eq!(
        default_armor_defense_archetype_for_build(&pack),
        ArmorDefenseArchetype::Any
    );
}

#[test]
fn reducer_canonicalization_isolation_refresh_duplicate_export_and_blank_loadout() {
    assert_eq!(STATE_SCHEMA_VERSION, 1);

    let mut session = CompanionSession::new();
    // Bundled starters: ice_shot_deadeye (Ranger/Deadeye -> EV), eclipse_blade_assassin (Shadow/Assassin -> EV+ES).
    let deadeye_id = "ice_shot_deadeye".to_string();
    let assassin_id = "eclipse_blade_assassin".to_string();

    let deadeye = find_build(&session, &deadeye_id).expect("deadeye starter");
    assert_eq!(deadeye.armor_defense_archetype, None);
    assert_eq!(
        effective_armor_defense_archetype(deadeye),
        ArmorDefenseArchetype::Evasion
    );

    // 1. Override Deadeye to EV+ES -> persists without flipping user_modified = true!
    let fx = session.apply(SessionEvent::SetBuildArmorDefenseArchetype {
        build_id: deadeye_id.clone(),
        archetype: Some(ArmorDefenseArchetype::EvasionEnergyShield),
    });
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    let deadeye = find_build(&session, &deadeye_id).unwrap();
    assert_eq!(
        deadeye.armor_defense_archetype,
        Some(ArmorDefenseArchetype::EvasionEnergyShield)
    );
    assert!(
        !deadeye.user_modified,
        "setting armor defense archetype must not flip user_modified on bundled starter"
    );

    // 2. Per-build isolation: Assassin remains untouched (None -> EV+ES).
    let assassin = find_build(&session, &assassin_id).unwrap();
    assert_eq!(assassin.armor_defense_archetype, None);
    assert_eq!(
        effective_armor_defense_archetype(assassin),
        ArmorDefenseArchetype::EvasionEnergyShield
    );

    // 3. Explicit Some(Any) stays Some(Any) to suppress class default.
    let fx_any = session.apply(SessionEvent::SetBuildArmorDefenseArchetype {
        build_id: assassin_id.clone(),
        archetype: Some(ArmorDefenseArchetype::Any),
    });
    assert!(fx_any.contains(&SessionEffect::PersistSnapshot));
    let assassin = find_build(&session, &assassin_id).unwrap();
    assert_eq!(
        assassin.armor_defense_archetype,
        Some(ArmorDefenseArchetype::Any)
    );
    assert_eq!(
        effective_armor_defense_archetype(assassin),
        ArmorDefenseArchetype::Any
    );

    // 4. refresh_bundled_presets preserves armor_defense_archetype without flipping user_modified.
    session.refresh_bundled_presets();
    let deadeye = find_build(&session, &deadeye_id).unwrap();
    assert_eq!(
        deadeye.armor_defense_archetype,
        Some(ArmorDefenseArchetype::EvasionEnergyShield)
    );
    assert!(!deadeye.user_modified);
    let assassin = find_build(&session, &assassin_id).unwrap();
    assert_eq!(
        assassin.armor_defense_archetype,
        Some(ArmorDefenseArchetype::Any)
    );

    // 5. DuplicateBuildPack preserves armor_defense_archetype.
    let (copy_id, _) = session
        .duplicate_build_pack(&deadeye_id)
        .expect("duplicate deadeye");
    let copy_pack = find_build(&session, &copy_id).unwrap();
    assert_eq!(
        copy_pack.armor_defense_archetype,
        Some(ArmorDefenseArchetype::EvasionEnergyShield)
    );

    // 6. Export/import Build Loadout JSON round-trips armor_defense_archetype.
    let exported = export_build_loadout_json(copy_pack, 1_700_000_000_000).expect("export");
    assert!(exported.contains("\"armor_defense_archetype\": \"evasion_energy_shield\""));
    let parsed = parse_build_loadout_json(exported.as_bytes()).expect("parse");
    assert_eq!(
        parsed.pack.armor_defense_archetype,
        Some(ArmorDefenseArchetype::EvasionEnergyShield)
    );

    // 7. Setting Deadeye back to its class default (Evasion) canonicalizes to None!
    let fx_canon = session.apply(SessionEvent::SetBuildArmorDefenseArchetype {
        build_id: deadeye_id.clone(),
        archetype: Some(ArmorDefenseArchetype::Evasion),
    });
    assert!(fx_canon.contains(&SessionEffect::PersistSnapshot));
    let deadeye = find_build(&session, &deadeye_id).unwrap();
    assert_eq!(deadeye.armor_defense_archetype, None);
    // Setting None again is a no-op (no PersistSnapshot).
    let fx_noop = session.apply(SessionEvent::SetBuildArmorDefenseArchetype {
        build_id: deadeye_id.clone(),
        archetype: None,
    });
    assert!(fx_noop.is_empty());

    // 8. CreateBlankLoadout retains explicit override and canonicalizes class default to None.
    let (blank_override_id, _) = session.create_blank_loadout(
        "Hybrid Ranger",
        "Ranger",
        Some("Deadeye"),
        Some(ArmorDefenseArchetype::ArmourEnergyShield),
    );
    assert_eq!(
        find_build(&session, &blank_override_id)
            .unwrap()
            .armor_defense_archetype,
        Some(ArmorDefenseArchetype::ArmourEnergyShield)
    );
    let (blank_default_id, _) = session.create_blank_loadout(
        "Default Warrior",
        "Warrior",
        None,
        Some(ArmorDefenseArchetype::Armour),
    );
    assert_eq!(
        find_build(&session, &blank_default_id)
            .unwrap()
            .armor_defense_archetype,
        None
    );
}

#[test]
fn lossless_deserialization_of_pre_v056_state_json_without_armor_defense_archetype() {
    let temp = tempfile::tempdir().expect("tempdir");

    // Generate a real state.json snapshot, confirm `armor_defense_archetype` is omitted
    // (identical to an authentic v0.5.5 state.json on disk), and reload losslessly.
    let session = CompanionSession::new();
    let state_file = save_session_atomic(temp.path(), &session).expect("save state");
    let raw = std::fs::read_to_string(&state_file).expect("read raw state");
    assert!(
        !raw.contains("armor_defense_archetype"),
        "unset armor_defense_archetype must be skipped during serialization"
    );

    let (loaded, _migrated) = load_session_with_migration_flag(temp.path())
        .expect("load pre-v0.5.6 state")
        .expect("state file present");
    assert_eq!(loaded.builds.len(), session.builds.len());
    let assassin = find_build(&loaded, "eclipse_blade_assassin").expect("assassin present");
    assert_eq!(assassin.armor_defense_archetype, None);
    assert_eq!(
        effective_armor_defense_archetype(assassin),
        ArmorDefenseArchetype::EvasionEnergyShield
    );
}

#[test]
fn colliding_build_pack_merge_preserves_armor_defense_archetype() {
    let temp = tempfile::tempdir().expect("tempdir");

    let mut session = CompanionSession::new();
    session.v030_presets_migrated = false;
    let mut legacy_dup = find_build(&session, "ice_shot_deadeye")
        .expect("deadeye")
        .clone();
    legacy_dup.id = "david_deadeye".to_string();
    legacy_dup.armor_defense_archetype = Some(ArmorDefenseArchetype::ArmourEvasion);
    // Push a colliding legacy starter entry so load-time migration runs merge_colliding_build_packs.
    session.builds.push(legacy_dup);
    save_session_atomic(temp.path(), &session).expect("save colliding state");

    let (loaded, migrated) = load_session_with_migration_flag(temp.path())
        .expect("load")
        .expect("present");
    assert!(migrated);
    let deadeye = find_build(&loaded, "ice_shot_deadeye").expect("merged deadeye");
    assert_eq!(
        deadeye.armor_defense_archetype,
        Some(ArmorDefenseArchetype::ArmourEvasion)
    );
}

fn sample_bracket_with_slot(slot: GearSlot, base: Option<&str>) -> LevelBracket {
    LevelBracket {
        id: "b1".to_string(),
        min_level: 1,
        max_level: 65,
        act_hint: "Act 3".to_string(),
        skill_links: Vec::new(),
        spirit_gems: Vec::new(),
        gear_priorities: vec![GearSlotPriority {
            slot,
            recommended_base: base.map(str::to_string),
            base_implicit_advice: None,
            ranked_stats: vec!["Maximum Life".to_string()],
            leveling_unique: None,
        }],
        spirit_gem_entries: Vec::new(),
        passive_priority: Vec::new(),
        passive_node_ids: Vec::new(),
        vendor_regex: String::new(),
        weapon_bases: Vec::new(),
        gear_stats: Vec::new(),
        notes: String::new(),
        pob2_reference_gear: BTreeMap::new(),
        stage_sections: BTreeMap::new(),
        pob2_spec_ordinal: None,
        pob2_skill_set_id: None,
    }
}

#[test]
fn trade2_payload_emits_verified_equipment_filters_for_all_7_archetypes_on_core_armour_slots() {
    let settings = Trade2Settings::default();
    let status = PlayerStatus {
        level: 45,
        ..Default::default()
    };

    let matrix: &[(ArmorDefenseArchetype, Option<serde_json::Value>)] = &[
        (
            ArmorDefenseArchetype::Armour,
            Some(serde_json::json!({"ar":{"min":1},"ev":{"max":0},"es":{"max":0}})),
        ),
        (
            ArmorDefenseArchetype::Evasion,
            Some(serde_json::json!({"ar":{"max":0},"ev":{"min":1},"es":{"max":0}})),
        ),
        (
            ArmorDefenseArchetype::EnergyShield,
            Some(serde_json::json!({"ar":{"max":0},"ev":{"max":0},"es":{"min":1}})),
        ),
        (
            ArmorDefenseArchetype::EvasionEnergyShield,
            Some(serde_json::json!({"ar":{"max":0},"ev":{"min":1},"es":{"min":1}})),
        ),
        (
            ArmorDefenseArchetype::ArmourEvasion,
            Some(serde_json::json!({"ar":{"min":1},"ev":{"min":1},"es":{"max":0}})),
        ),
        (
            ArmorDefenseArchetype::ArmourEnergyShield,
            Some(serde_json::json!({"ar":{"min":1},"ev":{"max":0},"es":{"min":1}})),
        ),
        (ArmorDefenseArchetype::Any, None),
    ];

    let core_slots = [
        (GearSlot::Helmet, EquippedSlot::Helmet, "armour.helmet"),
        (
            GearSlot::BodyArmour,
            EquippedSlot::BodyArmour,
            "armour.chest",
        ),
        (GearSlot::Gloves, EquippedSlot::Gloves, "armour.gloves"),
        (GearSlot::Boots, EquippedSlot::Boots, "armour.boots"),
    ];

    for &(gear_slot, eq_slot, expected_cat) in &core_slots {
        let bracket = sample_bracket_with_slot(gear_slot, None);
        let priority = &bracket.gear_priorities[0];

        for (archetype, expected_eq_filters) in matrix {
            let opts = Trade2QueryOptions {
                armor_defense: Some(*archetype),
                ..Default::default()
            };
            let plan_slot = build_trade2_slot_search_with_query_options(
                priority,
                &bracket,
                &status,
                &settings,
                opts.clone(),
            );
            let plan_eq = build_trade2_equipped_slot_search_with_query_options(
                eq_slot,
                Some(&bracket),
                None,
                &status,
                &settings,
                opts.clone(),
            );

            assert_eq!(plan_slot.payload_json, plan_eq.payload_json);
            assert_eq!(plan_slot.category_option, Some(expected_cat));
            assert!(!plan_slot.payload_json.contains("armour_filters"));

            let v: serde_json::Value =
                serde_json::from_str(&plan_slot.payload_json).expect("valid JSON");
            let eq_block = v.pointer("/query/filters/equipment_filters");
            match expected_eq_filters {
                Some(expected_inner) => {
                    assert_eq!(plan_slot.armor_defense, Some(*archetype));
                    assert_eq!(plan_eq.armor_defense, Some(*archetype));
                    let actual_inner = eq_block
                        .and_then(|b| b.get("filters"))
                        .expect("equipment_filters.filters must be present");
                    assert_eq!(actual_inner, expected_inner);
                }
                None => {
                    assert_eq!(plan_slot.armor_defense, None);
                    assert_eq!(plan_eq.armor_defense, None);
                    assert!(
                        eq_block.is_none(),
                        "Any archetype must omit equipment_filters completely"
                    );
                }
            }
        }
    }
}

#[test]
fn trade2_payload_strictly_omits_equipment_filters_for_offhands_non_armour_and_uniques() {
    let settings = Trade2Settings::default();
    let status = PlayerStatus {
        level: 45,
        ..Default::default()
    };
    let opts = Trade2QueryOptions {
        armor_defense: Some(ArmorDefenseArchetype::EvasionEnergyShield),
        ..Default::default()
    };

    // All Offhand subtypes (Shield, Tower Shield, Targe, Crest Shield, Buckler, Focus, Quiver, offhand weapon)
    let offhand_bases = [
        ("Shield", "Shields"),
        ("Tower Shield", "Tower Shields"),
        ("Targe", "Targes"),
        ("Emblem Crest Shield (Str/Int Base)", "Crest Shields"),
        ("Buckler", "Bucklers"),
        ("Crystal Focus", "Foci"),
        ("Primed Quiver", "Quivers"),
        ("Phantom Kris", "Daggers"),
    ];
    for (base_hint, item_class) in offhand_bases {
        let eq_item = EquippedItem {
            slot: EquippedSlot::Offhand,
            item_class: item_class.to_string(),
            rarity: ItemRarity::Rare,
            item_name: "Test Offhand".to_string(),
            base_type: base_hint.to_string(),
            requires_level: Some(45),
            item_level: Some(45),
            physical_dps: None,
            total_dps: None,
            defenses: Default::default(),
            implicit_mods: Vec::new(),
            mods: Vec::new(),
            socketed_items: Vec::new(),
            is_unidentified: false,
            pasted_at_ms: 0,
            raw_clipboard_text: None,
        };
        for off_slot in [EquippedSlot::Offhand, EquippedSlot::Offhand2] {
            let plan = build_trade2_equipped_slot_search_with_query_options(
                off_slot,
                None,
                Some(&eq_item),
                &status,
                &settings,
                opts.clone(),
            );
            assert_eq!(
                plan.armor_defense, None,
                "offhand {base_hint} must omit defense"
            );
            assert!(
                !plan.payload_json.contains("equipment_filters"),
                "offhand {base_hint} must not emit equipment_filters"
            );
        }
    }

    // Weapons, Jewelry, Flasks, Charms
    let non_armour_slots = [
        EquippedSlot::Weapon,
        EquippedSlot::Weapon2,
        EquippedSlot::Amulet,
        EquippedSlot::Ring1,
        EquippedSlot::Ring2,
        EquippedSlot::Belt,
        EquippedSlot::LifeFlask,
        EquippedSlot::ManaFlask,
        EquippedSlot::Charm1,
        EquippedSlot::Charm2,
        EquippedSlot::Charm3,
    ];
    for slot in non_armour_slots {
        let plan = build_trade2_equipped_slot_search_with_query_options(
            slot,
            None,
            None,
            &status,
            &settings,
            opts.clone(),
        );
        assert_eq!(plan.armor_defense, None, "slot {slot:?} must omit defense");
        assert!(
            !plan.payload_json.contains("equipment_filters"),
            "slot {slot:?} must not emit equipment_filters"
        );
    }

    // Unique search
    let uniq_plan = build_trade2_unique_search("Wanderlust", &settings);
    assert_eq!(uniq_plan.armor_defense, None);
    assert!(!uniq_plan.payload_json.contains("equipment_filters"));

    // Backward-compatible `_with_options` helpers remain armor_defense = None
    let bracket = sample_bracket_with_slot(GearSlot::Helmet, None);
    let legacy_slot = build_trade2_slot_search_with_options(
        &bracket.gear_priorities[0],
        &bracket,
        &status,
        &settings,
        None,
        None,
    );
    let legacy_eq = build_trade2_equipped_slot_search_with_options(
        EquippedSlot::Helmet,
        Some(&bracket),
        None,
        &status,
        &settings,
        None,
        None,
    );
    assert_eq!(legacy_slot.armor_defense, None);
    assert_eq!(legacy_eq.armor_defense, None);
    assert!(!legacy_slot.payload_json.contains("equipment_filters"));
    assert!(!legacy_eq.payload_json.contains("equipment_filters"));
}

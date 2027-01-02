use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use nem_poe2_core::{
    AttributeChoice, BONUS_CATALOG, BUILD_LOADOUT_FORMAT, BUILD_LOADOUT_SCHEMA_VERSION,
    BuildLoadoutJsonError, BuildSource, CAMPAIGN_QUEST_CHOICES, CompanionSession, EquippedItem,
    EquippedSlot, GearSlot, GearSlotPriority, ItemDefenseStats, ItemRarity, LevelBracket,
    LevelPrecedenceSource, LogEvent, MAX_BUILD_LOADOUT_JSON_BYTES, ManualStatOffset, PlayerStatus,
    ResistanceKind, ResistancePenaltyStage, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionEvent,
    SkillLink, SlotUpgradeGrade, WeaponSet, active_gem_stat_requirement,
    aggregate_equipped_totals_for_weapon_set, bundled_build_pack_by_id, bundled_build_packs,
    class_base_attributes, compute_character_stat_tally, evaluate_bracket_gem_floor,
    evaluate_equipped_gear_for_weapon_set, evaluate_stage_gem_lookahead, export_build_loadout_json,
    load_embedded_tree, load_session, parse_build_loadout_json, parse_poe2_clipboard_items,
    rank_resistance_flex, save_session_atomic,
};
use tempfile::TempDir;

#[test]
fn v040_state_json_fixture_round_trips_with_zero_data_loss() {
    let tmp = TempDir::new().unwrap();
    let v040_json = serde_json::json!({
        "schema_version": STATE_SCHEMA_VERSION,
        "active_build_id": "ice_shot_deadeye",
        "builds": bundled_build_packs().into_iter().map(|b| serde_json::to_value(b).unwrap()).collect::<Vec<_>>(),
        "local_status": {
            "character_name": "ArrowHero",
            "class_name": "Deadeye",
            "level": 24,
            "zone_id": "G2_3",
            "friendly_zone": "Mawdun Quarry",
            "area_level": 22,
            "build_id": "ice_shot_deadeye",
            "build_name": "Ice Shot Deadeye",
            "updated_at_ms": 123456
        },
        "equipped_gear": {
            "ice_shot_deadeye": {
                "Ring1": {
                    "slot": "Ring1",
                    "item_class": "Rings",
                    "rarity": "Rare",
                    "item_name": "Legacy Band",
                    "base_type": "Ruby Ring",
                    "requires_level": 16,
                    "item_level": 20,
                    "defenses": {},
                    "mods": ["+24% to Fire Resistance", "+40 to maximum Life"],
                    "is_unidentified": false,
                    "pasted_at_ms": 5000
                }
            }
        },
        "bonuses_by_build": {
            "ice_shot_deadeye": ["b1", "b2"]
        },
        "bonuses_migrated_v024": true,
        "v030_presets_migrated": true
    });

    fs::write(
        tmp.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&v040_json).unwrap(),
    )
    .unwrap();

    let loaded = load_session(tmp.path()).unwrap().expect("session loads");
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.active_build_id, "ice_shot_deadeye");
    assert_eq!(
        loaded.local_status.character_name.as_deref(),
        Some("ArrowHero")
    );
    assert_eq!(loaded.local_status.level, 24);
    assert!(loaded.is_active_build_bonus_claimed("b1"));
    assert!(loaded.is_active_build_bonus_claimed("b2"));

    // Legacy EquippedItem loads cleanly with empty implicit_mods and preserved mods.
    let ring = loaded
        .active_equipped_gear()
        .unwrap()
        .get(&EquippedSlot::Ring1)
        .unwrap();
    assert!(ring.implicit_mods.is_empty());
    assert_eq!(ring.mods.len(), 2);

    // All new v0.5.0 per-build maps default empty.
    assert!(loaded.selectable_attribute_picks.is_empty());
    assert!(loaded.manual_stat_offsets.is_empty());
    assert!(loaded.offline_overrides.is_empty());
    assert!(loaded.quest_choices_by_build.is_empty());

    // Round-trip save + reload preserves everything identically.
    save_session_atomic(tmp.path(), &loaded).unwrap();
    let reloaded = load_session(tmp.path()).unwrap().expect("reloaded");
    assert_eq!(reloaded.active_build_id, loaded.active_build_id);
    assert_eq!(reloaded.equipped_gear, loaded.equipped_gear);
    assert_eq!(reloaded.bonuses_by_build, loaded.bonuses_by_build);
}

#[test]
fn equipped_item_implicit_mods_route_separately_and_feed_all_consumers() {
    // 1. Real PoE 2 ring tooltip with implicit Strength & Fire Resistance.
    const HEAVY_RUBY_RING: &str = "\
Item Class: Rings\n\
Rarity: Rare\n\
Forge Loop\n\
Ruby Ring\n\
--------\n\
Requires: Level 20\n\
--------\n\
Item Level: 24\n\
--------\n\
+28% to Fire Resistance (implicit)\n\
+18 to Strength (implicit)\n\
--------\n\
+44 to maximum Life\n\
+12% to Cold Resistance\n";

    // 2. Real PoE 2 Charm with 1 implicit + 1 explicit mod (total_mod_count == 2 -> Strong).
    const CHARM_ONE_IMP_ONE_EXP: &str = "\
Item Class: Charms\n\
Rarity: Magic\n\
Staunching Charm\n\
--------\n\
Requires: Level 12\n\
--------\n\
Item Level: 24\n\
--------\n\
Used when you start Bleeding (implicit)\n\
--------\n\
22% increased Duration\n";

    let parsed =
        parse_poe2_clipboard_items(&format!("{HEAVY_RUBY_RING}\n\n{CHARM_ONE_IMP_ONE_EXP}"));
    assert!(parsed.errors.is_empty(), "errors: {:?}", parsed.errors);
    assert_eq!(parsed.items.len(), 2);

    let ring = parsed.items[0]
        .clone()
        .into_equipped(EquippedSlot::Ring1, 1000);
    assert_eq!(
        ring.implicit_mods,
        vec!["+28% to Fire Resistance", "+18 to Strength"]
    );
    assert_eq!(
        ring.mods,
        vec!["+44 to maximum Life", "+12% to Cold Resistance"]
    );
    assert!(!ring.implicit_mods.iter().any(|m| m.contains("(implicit)")));
    assert!(!ring.mods.iter().any(|m| m.contains("(implicit)")));

    let charm = parsed.items[1]
        .clone()
        .into_equipped(EquippedSlot::Charm1, 1001);
    assert_eq!(charm.implicit_mods, vec!["Used when you start Bleeding"]);
    assert_eq!(charm.mods, vec!["22% increased Duration"]);
    assert_eq!(charm.total_mod_count(), 2);

    let mut equipped = BTreeMap::new();
    equipped.insert(EquippedSlot::Ring1, ring);
    equipped.insert(EquippedSlot::Charm1, charm);

    // Consumer 1: aggregate_equipped_totals_for_weapon_set sums implicit Strength and Fire Res.
    let totals = aggregate_equipped_totals_for_weapon_set(&equipped, WeaponSet::Set1);
    assert_eq!(totals.strength, 18);
    assert_eq!(totals.fire_res, 28);
    assert_eq!(totals.cold_res, 12);
    assert_eq!(totals.max_life, 44);

    // Consumer 2: CharacterStatTally & ResistanceFlexRanking see the implicit Strength & Fire Res.
    let pack = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let tally = compute_character_stat_tally(
        None,
        &pack,
        &BTreeSet::new(),
        &BTreeMap::new(),
        &BTreeSet::new(),
        &BTreeMap::new(),
        &equipped,
        WeaponSet::Set1,
        ManualStatOffset::default(),
        ResistancePenaltyStage::Act(1),
    );
    // Ranger base Str = 7 + 18 implicit = 25.
    assert_eq!(tally.strength, 25);
    assert_eq!(tally.fire_res, 28);
    assert_eq!(tally.cold_res, 12);
    assert_eq!(tally.lightning_res, 0);
    // Lightning (0%) is lowest uncapped resist because implicit Fire Res pushed Fire to 28%.
    assert_eq!(
        tally.resistance_flex().primary_target,
        Some(ResistanceKind::Lightning)
    );

    // Consumer 3: evaluate_equipped_gear_for_weapon_set grades using BOTH implicit_mods & mods
    // and counts charm implicit + explicit towards Strong (>= 2 mods).
    let bracket = LevelBracket {
        id: "test_b1".to_string(),
        min_level: 16,
        max_level: 32,
        act_hint: "Act 2".to_string(),
        skill_links: Vec::new(),
        spirit_gems: Vec::new(),
        passive_priority: Vec::new(),
        vendor_regex: String::new(),
        weapon_bases: Vec::new(),
        gear_stats: Vec::new(),
        notes: String::new(),
        gear_priorities: vec![GearSlotPriority {
            slot: GearSlot::Rings,
            recommended_base: Some("Ruby Ring".to_string()),
            base_implicit_advice: Some("Ruby Ring for Fire Res implicit".to_string()),
            ranked_stats: vec![
                "# to Strength".to_string(),
                "#% to Fire Resistance".to_string(),
                "# to maximum Life".to_string(),
            ],
            leveling_unique: None,
        }],
        spirit_gem_entries: Vec::new(),
        passive_node_ids: Vec::new(),
        pob2_reference_gear: BTreeMap::new(),
        stage_sections: BTreeMap::new(),
        pob2_spec_ordinal: None,
        pob2_skill_set_id: None,
    };
    let mut status = PlayerStatus::new();
    status.level = 24;
    let eval = evaluate_equipped_gear_for_weapon_set(&equipped, WeaponSet::Set1, &bracket, &status);

    let ring_eval = eval
        .evaluations
        .iter()
        .find(|e| e.slot == EquippedSlot::Ring1)
        .unwrap();
    assert_eq!(ring_eval.matched_stats.len(), 3);
    assert!(ring_eval.top_stat_matched);
    assert_eq!(ring_eval.grade, SlotUpgradeGrade::Strong);

    let charm_eval = eval
        .evaluations
        .iter()
        .find(|e| e.slot == EquippedSlot::Charm1)
        .unwrap();
    assert_eq!(charm_eval.grade, SlotUpgradeGrade::Strong);
}

#[test]
fn build_loadout_json_envelope_enforces_schema_2mib_cap_plan_only_and_no_duplicate_keys() {
    let mut pack = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    pack.character_name = Some("PrivatePersonalChar".to_string());
    pack.recommended_quest_choices
        .insert("venom_crypts".to_string(), "mana_regen".to_string());
    pack.recommended_quest_choices
        .insert("tawhoa_test".to_string(), "dex_5".to_string());
    pack.recommended_attribute_hints
        .insert(12345, AttributeChoice::Dex);
    pack.brackets[0].pob2_reference_gear.insert(
        EquippedSlot::Weapon,
        EquippedItem {
            slot: EquippedSlot::Weapon,
            item_class: "Bows".to_string(),
            rarity: ItemRarity::Rare,
            item_name: "Ref Bow".to_string(),
            base_type: "Shortbow".to_string(),
            requires_level: Some(5),
            item_level: Some(8),
            physical_dps: Some(25),
            total_dps: Some(32),
            defenses: ItemDefenseStats::default(),
            implicit_mods: vec!["Bow Attacks fire an additional Arrow".to_string()],
            mods: vec!["+12 to Dexterity".to_string()],
            socketed_items: Vec::new(),
            is_unidentified: false,
            pasted_at_ms: 0,
            raw_clipboard_text: None,
        },
    );

    let exported = export_build_loadout_json(&pack, 1_700_000_000_000).unwrap();
    let val: serde_json::Value = serde_json::from_str(&exported).unwrap();
    let obj = val.as_object().unwrap();
    assert_eq!(obj.len(), 4);
    assert_eq!(obj["schema_version"], BUILD_LOADOUT_SCHEMA_VERSION);
    assert_eq!(obj["format"], BUILD_LOADOUT_FORMAT);
    assert_eq!(obj["exported_at_ms"], 1_700_000_000_000u64);
    assert!(obj["pack"].is_object());
    assert!(!obj.contains_key("recommended_quest_choices"));
    assert!(!obj.contains_key("recommended_attribute_hints"));
    assert!(obj["pack"]["character_name"].is_null());

    // Round-trip import forces CustomJson + user_modified = true + strips character_name.
    let parsed = parse_build_loadout_json(exported.as_bytes()).unwrap();
    assert_eq!(parsed.pack.source, BuildSource::CustomJson);
    assert!(parsed.pack.user_modified);
    assert_eq!(parsed.pack.character_name, None);
    assert_eq!(
        parsed
            .pack
            .recommended_quest_choices
            .get("venom_crypts")
            .map(String::as_str),
        Some("mana_regen")
    );
    assert_eq!(
        parsed.pack.recommended_attribute_hints.get(&12345).copied(),
        Some(AttributeChoice::Dex)
    );
    assert!(
        parsed.pack.brackets[0]
            .pob2_reference_gear
            .contains_key(&EquippedSlot::Weapon)
    );

    // Reject duplicate top-level key (`deny_unknown_fields`).
    let mut bad_top = val.clone();
    bad_top["recommended_quest_choices"] = serde_json::json!({"venom_crypts": "mana_regen"});
    let bad_bytes = serde_json::to_vec(&bad_top).unwrap();
    assert!(matches!(
        parse_build_loadout_json(&bad_bytes),
        Err(BuildLoadoutJsonError::InvalidJson(_))
    ));

    // Reject oversized > 2 MiB payload.
    let oversized = vec![b' '; MAX_BUILD_LOADOUT_JSON_BYTES + 1];
    assert!(matches!(
        parse_build_loadout_json(&oversized),
        Err(BuildLoadoutJsonError::TooLarge { .. })
    ));

    // Reject wrong schema_version or format.
    let mut bad_ver = val.clone();
    bad_ver["schema_version"] = serde_json::json!(2);
    assert!(matches!(
        parse_build_loadout_json(&serde_json::to_vec(&bad_ver).unwrap()),
        Err(BuildLoadoutJsonError::UnsupportedSchemaVersion {
            found: 2,
            expected: 1
        })
    ));

    let mut bad_fmt = val;
    bad_fmt["format"] = serde_json::json!("wrong-format");
    assert!(matches!(
        parse_build_loadout_json(&serde_json::to_vec(&bad_fmt).unwrap()),
        Err(BuildLoadoutJsonError::InvalidFormat { .. })
    ));
}

#[test]
fn gem_attribute_floor_golden_vectors_support_5x_max_active_and_unknown_flagging() {
    // Exact golden vectors from 01-Spec.md (`weight = 100` and `weight = 50`).
    for (level, expected) in [
        (1u8, 0u16),
        (3, 9),
        (6, 14),
        (12, 24),
        (14, 28),
        (22, 41),
        (65, 114),
    ] {
        assert_eq!(
            active_gem_stat_requirement(level, 100),
            expected,
            "weight=100 at L={level}"
        );
    }
    assert_eq!(active_gem_stat_requirement(14, 50), 17);
    assert_eq!(active_gem_stat_requirement(65, 50), 63);
    assert_eq!(active_gem_stat_requirement(65, 0), 0);

    // 3 Red supports = 15 Str vs active gem requirement via max(), plus Unknown flagging.
    let bracket = LevelBracket {
        id: "gem_test".to_string(),
        min_level: 1,
        max_level: 15,
        act_hint: "Act 1".to_string(),
        skill_links: vec![
            SkillLink {
                primary_gem: "Lightning Arrow".to_string(), // Dex 100
                support_gems: vec![
                    "Heavy Swing".to_string(),     // Str support (+5)
                    "Heft".to_string(),            // Str support (+5)
                    "Brutality I".to_string(),     // Str support (+5) -> 15 Str total!
                    "Rapid Attacks I".to_string(), // Dex support (+5)
                ],
                note: None,
                change_tag: None,
                weapon_set: None,
            },
            SkillLink {
                primary_gem: "Totally Unknown Custom Skill".to_string(),
                support_gems: vec!["Mystery Homebrew Support".to_string()],
                note: None,
                change_tag: None,
                weapon_set: None,
            },
        ],
        spirit_gems: vec!["Herald of Ice".to_string()],
        passive_priority: Vec::new(),
        vendor_regex: String::new(),
        weapon_bases: Vec::new(),
        gear_stats: Vec::new(),
        notes: String::new(),
        gear_priorities: Vec::new(),
        spirit_gem_entries: Vec::new(),
        passive_node_ids: Vec::new(),
        pob2_reference_gear: BTreeMap::new(),
        stage_sections: BTreeMap::new(),
        pob2_spec_ordinal: None,
        pob2_skill_set_id: None,
    };

    let floor_l12 = evaluate_bracket_gem_floor(&bracket, 12);
    assert_eq!(floor_l12.support_str, 15);
    assert_eq!(floor_l12.support_str_count, 3);
    assert_eq!(
        floor_l12.str_req, 15,
        "3 red supports must require 15 Str, never 3"
    );
    // Lightning Arrow (Dex 100) at L12 = 24 > 5 Dex from Rapid Attacks I.
    assert_eq!(floor_l12.dex_req, 24);
    assert!(floor_l12.has_unknown_gems());
    assert_eq!(
        floor_l12.unknown_gems,
        vec![
            "Totally Unknown Custom Skill".to_string(),
            "Mystery Homebrew Support".to_string()
        ]
    );

    // Every real bundled pack bracket evaluates cleanly with zero unknown gems.
    for pack in bundled_build_packs() {
        for (idx, _) in pack.brackets.iter().enumerate() {
            let lookahead = evaluate_stage_gem_lookahead(&pack, idx, pack.brackets[idx].min_level);
            assert!(
                !lookahead.now.has_unknown_gems(),
                "bundled pack {} stage {} had unknown gems: {:?}",
                pack.id,
                idx,
                lookahead.now.unknown_gems
            );
            if idx + 1 < pack.brackets.len() {
                let next = lookahead.next.expect("next stage lookahead");
                assert_eq!(
                    next.evaluated_level,
                    pack.brackets[idx + 1].min_level.max(1)
                );
                let peak = lookahead.next_stage_peak.expect("next stage peak");
                assert_eq!(peak.evaluated_level, pack.brackets[idx + 1].max_level);
            } else {
                assert!(lookahead.next.is_none());
            }
        }
    }
}

#[test]
fn character_stat_tally_all_12_classes_fixed_switchable_passives_unpicked_exclusion_quests_and_offset()
 {
    // 1. All 12 verified PoE 2 1.0 base classes.
    for (cls, expected) in [
        ("Warrior", (15, 7, 7)),
        ("Marauder", (15, 7, 7)),
        ("Ranger", (7, 15, 7)),
        ("Huntress", (7, 15, 7)),
        ("Witch", (7, 7, 15)),
        ("Sorceress", (7, 7, 15)),
        ("Mercenary", (11, 11, 7)),
        ("Duelist", (11, 11, 7)),
        ("Druid", (11, 7, 11)),
        ("Templar", (11, 7, 11)),
        ("Monk", (7, 11, 11)),
        ("Shadow", (7, 11, 11)),
    ] {
        assert_eq!(class_base_attributes(cls), expected, "class={cls}");
    }

    // 2. Real embedded tree_1_0.json.gz: verify fixed attribute node, isSwitchable attribute node,
    //    and unpicked vs picked selectable `+5 Attribute` nodes.
    let graph = load_embedded_tree().expect("embedded tree");
    let attr_nodes: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.is_attribute)
        .take(2)
        .map(|n| n.skill_id)
        .collect();
    assert_eq!(attr_nodes.len(), 2);

    // Find a real isSwitchable node whose override grants a flat attribute for a known base class.
    let (sw_node_skill_id, sw_class, sw_expected_delta) = graph
        .nodes
        .iter()
        .find_map(|n| {
            if n.is_attribute {
                return None;
            }
            for ov in &n.overrides {
                if let Some(stats) = &ov.stats {
                    for s in stats {
                        if s == "+10 to Dexterity" && graph.class_start_id(&ov.key).is_some() {
                            return Some((n.skill_id, ov.key.clone(), (0, 10, 0)));
                        }
                        if s == "+10 to Intelligence" && graph.class_start_id(&ov.key).is_some() {
                            return Some((n.skill_id, ov.key.clone(), (0, 0, 10)));
                        }
                        if s == "+10 to Strength" && graph.class_start_id(&ov.key).is_some() {
                            return Some((n.skill_id, ov.key.clone(), (10, 0, 0)));
                        }
                    }
                }
            }
            None
        })
        .expect("real tree_1_0 must contain an isSwitchable attribute node");

    let mut pack = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    pack.accepted_class_names = vec![sw_class.clone()];
    pack.ascendancy = None;

    let mut allocated = BTreeSet::new();
    allocated.insert(sw_node_skill_id);
    allocated.insert(attr_nodes[0]);
    allocated.insert(attr_nodes[1]);

    // Initially BOTH selectable attribute nodes are unpicked (`?`): must contribute 0!
    let base = class_base_attributes(&sw_class);
    let tally_unpicked = compute_character_stat_tally(
        Some(graph),
        &pack,
        &allocated,
        &BTreeMap::new(),
        &BTreeSet::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        WeaponSet::Set1,
        ManualStatOffset::default(),
        ResistancePenaltyStage::Act(1),
    );
    assert_eq!(tally_unpicked.unpicked_attribute_nodes, 2);
    assert_eq!(tally_unpicked.passive_picked_attrs, (0, 0, 0));
    assert_eq!(tally_unpicked.strength, base.0 + sw_expected_delta.0);
    assert_eq!(tally_unpicked.dexterity, base.1 + sw_expected_delta.1);
    assert_eq!(tally_unpicked.intelligence, base.2 + sw_expected_delta.2);

    // Pick Dex on node 0 ONLY -> +5 Dex, unpicked drops 2 -> 1!
    let mut picks = BTreeMap::new();
    picks.insert(attr_nodes[0], AttributeChoice::Dex);

    // Claim Act 1 Cold Res (`b1`), Act 2 Light Res (`b5`), Act 3 Fire Res (`b9`)
    // plus Act 4 Karui choices (`tawhoa_test` -> +5 Dex, `tasalio_test` -> +5% Cold Res, `ngamahu_test` -> +5% Fire Res).
    assert_eq!(BONUS_CATALOG.len(), 16);
    assert_eq!(CAMPAIGN_QUEST_CHOICES.len(), 6);
    let mut claimed = BTreeSet::new();
    claimed.insert("b1".to_string()); // +10% Cold
    claimed.insert("b5".to_string()); // +10% Light
    claimed.insert("b9".to_string()); // +10% Fire

    let mut quests = BTreeMap::new();
    quests.insert("tawhoa_test".to_string(), "dex_5".to_string());
    quests.insert("tasalio_test".to_string(), "cold_res_5".to_string());
    quests.insert("ngamahu_test".to_string(), "fire_res_5".to_string());

    let offset = ManualStatOffset {
        str_offset: 6,
        dex_offset: -2,
        int_offset: 4,
        fire_res_offset: 3,
        cold_res_offset: 0,
        lightning_res_offset: 5,
        chaos_res_offset: 12,
    };

    // Act 4 penalty = -30% elemental, 0% chaos.
    let tally = compute_character_stat_tally(
        Some(graph),
        &pack,
        &allocated,
        &picks,
        &claimed,
        &quests,
        &BTreeMap::new(),
        WeaponSet::Set1,
        offset,
        ResistancePenaltyStage::Act(4),
    );
    assert_eq!(tally.unpicked_attribute_nodes, 1);
    assert_eq!(tally.passive_picked_attrs, (0, 5, 0));
    assert_eq!(tally.strength, base.0 + sw_expected_delta.0 + 6);
    assert_eq!(tally.dexterity, base.1 + sw_expected_delta.1 + 5 + 5 - 2);
    assert_eq!(tally.intelligence, base.2 + sw_expected_delta.2 + 4);
    assert_eq!(tally.fire_res, 10 + 5 + 3 - 30); // -12
    assert_eq!(tally.cold_res, 10 + 5 - 30); // -15
    assert_eq!(tally.lightning_res, 10 + 5 - 30); // -15
    assert_eq!(tally.chaos_res, 12); // Chaos has 0% campaign penalty!

    // Session reducer: picking venom_crypts auto-claims b10 while keeping BONUS_CATALOG at 16 rows.
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SetCampaignQuestChoice {
        build_id: session.active_build_id.clone(),
        choice_id: "venom_crypts".to_string(),
        option_id: Some("mana_regen".to_string()),
    });
    assert!(session.is_active_build_bonus_claimed("b10"));
    assert_eq!(session.active_build_claimed_bonus_count(), 1);
}

#[test]
fn resistance_penalty_stage_hideout_guard_and_4_tier_precedence() {
    // 1. Exact penalty table (`Act 1: 0%`..`Act 6: -50%`, `Mapping: -60%`).
    assert_eq!(ResistancePenaltyStage::Act(1).penalty_percent(), 0);
    assert_eq!(ResistancePenaltyStage::Act(2).penalty_percent(), -10);
    assert_eq!(ResistancePenaltyStage::Act(3).penalty_percent(), -20);
    assert_eq!(ResistancePenaltyStage::Act(4).penalty_percent(), -30);
    assert_eq!(ResistancePenaltyStage::Act(5).penalty_percent(), -40);
    assert_eq!(ResistancePenaltyStage::Act(6).penalty_percent(), -50);
    assert_eq!(ResistancePenaltyStage::Mapping.penalty_percent(), -60);

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let act1_bracket = session.active_build().unwrap().brackets[0].clone();
    let map_bracket = session
        .active_build()
        .unwrap()
        .brackets
        .last()
        .unwrap()
        .clone();

    // Tier 4: StageFallback when no live, offline, or seeded data exists.
    let fallback_a1 = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(fallback_a1.source, LevelPrecedenceSource::StageFallback);
    assert_eq!(fallback_a1.stage, ResistancePenaltyStage::Act(1));

    let fallback_map = session.active_effective_level_and_stage(Some(&map_bracket));
    assert_eq!(fallback_map.source, LevelPrecedenceSource::StageFallback);
    assert_eq!(fallback_map.stage, ResistancePenaltyStage::Mapping);

    // Tier 2: OfflineManual overrides StageFallback AND survives SeedLogEvents!
    session.apply(SessionEvent::SetOfflineManualOverride {
        build_id: "ice_shot_deadeye".to_string(),
        level: 48,
        stage: ResistancePenaltyStage::Act(4),
    });
    let off = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(off.source, LevelPrecedenceSource::OfflineManual);
    assert_eq!(off.level, 48);
    assert_eq!(off.stage, ResistancePenaltyStage::Act(4));

    // SeedLogEvents MUST NOT clobber persisted OfflineManual override!
    session.apply(SessionEvent::SeedLogEvents(vec![
        LogEvent::LevelUp {
            character_name: "DeadeyeSeed".to_string(),
            class_name: "Ranger".to_string(),
            level: 36,
        },
        LogEvent::AreaGenerated {
            area_level: 36,
            zone_id: "G3_1".to_string(),
            seed: 1,
        },
    ]));
    let still_off = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(still_off.source, LevelPrecedenceSource::OfflineManual);
    assert_eq!(still_off.level, 48);
    assert_eq!(still_off.stage, ResistancePenaltyStage::Act(4));

    // Clearing OfflineManual exposes Tier 3: Seeded (`Lv 36`, `Act 3`).
    session.apply(SessionEvent::ClearOfflineManualOverride {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let seeded = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(seeded.source, LevelPrecedenceSource::Seeded);
    assert_eq!(seeded.level, 36);
    assert_eq!(seeded.stage, ResistancePenaltyStage::Act(3));

    // Re-set OfflineManual, then prove live SessionEvent::Log clears it and takes Tier 1: Live.
    session.apply(SessionEvent::SetOfflineManualOverride {
        build_id: "ice_shot_deadeye".to_string(),
        level: 68,
        stage: ResistancePenaltyStage::Mapping,
    });
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 38,
        zone_id: "G3_4".to_string(),
        seed: 2,
    }));
    assert!(session.active_offline_override().is_none());
    let live_a3 = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(live_a3.source, LevelPrecedenceSource::Live);
    assert_eq!(live_a3.stage, ResistancePenaltyStage::Act(3));

    // Campaign Hideout Guard: entering Hideout at level 36 (< 65) stays on Act 3 (-20%), NOT Mapping (-60%)!
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 36,
        zone_id: "Hideout_Limestone".to_string(),
        seed: 3,
    }));
    let hideout_low = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(hideout_low.source, LevelPrecedenceSource::Live);
    assert_eq!(
        hideout_low.stage,
        ResistancePenaltyStage::Act(3),
        "campaign hideout visit below level 65 must NOT trigger Mapping -60% penalty"
    );

    // Non-campaign zone at level >= 65 (or area_level >= 65) activates Mapping (-60%).
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "DeadeyeSeed".to_string(),
        class_name: "Ranger".to_string(),
        level: 65,
    }));
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 65,
        zone_id: "Hideout_Limestone".to_string(),
        seed: 4,
    }));
    let hideout_endgame = session.active_effective_level_and_stage(Some(&act1_bracket));
    assert_eq!(hideout_endgame.stage, ResistancePenaltyStage::Mapping);
    assert_eq!(hideout_endgame.stage.penalty_percent(), -60);
}

#[test]
fn resistance_flex_ranking_tiebreak_and_chaos_promotion() {
    // All equal uncapped -> deterministic tie-break Fire -> Cold -> Lightning.
    let tied = rank_resistance_flex(20, 20, 20, 0);
    assert!(!tied.all_elemental_capped);
    assert_eq!(tied.primary_target, Some(ResistanceKind::Fire));
    assert_eq!(
        tied.ordered_targets,
        vec![
            (ResistanceKind::Fire, 20),
            (ResistanceKind::Cold, 20),
            (ResistanceKind::Lightning, 20),
        ]
    );

    // Ascending order with tie-break Cold -> Lightning when Fire is capped.
    let mixed = rank_resistance_flex(75, 30, 30, -10);
    assert_eq!(mixed.primary_target, Some(ResistanceKind::Cold));
    assert_eq!(
        mixed.ordered_targets,
        vec![(ResistanceKind::Cold, 30), (ResistanceKind::Lightning, 30)]
    );

    // All three elemental >= 75% net -> Chaos (< 75%) promoted!
    let capped_ele = rank_resistance_flex(75, 82, 76, 15);
    assert!(capped_ele.all_elemental_capped);
    assert_eq!(capped_ele.primary_target, Some(ResistanceKind::Chaos));
    assert_eq!(
        capped_ele.ordered_targets,
        vec![(ResistanceKind::Chaos, 15)]
    );

    // All four >= 75% -> no flex needed.
    let all_capped = rank_resistance_flex(75, 75, 75, 75);
    assert!(all_capped.all_elemental_capped);
    assert_eq!(all_capped.primary_target, None);
    assert!(all_capped.ordered_targets.is_empty());
}

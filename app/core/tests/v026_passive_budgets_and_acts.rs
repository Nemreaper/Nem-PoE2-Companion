use std::collections::BTreeSet;

use nem_poe2_core::{
    BuildImportInput, CompanionSession, EquippedSlot, LevelBracket, SessionEvent,
    bundled_build_pack_by_id, bundled_build_packs, import_build, infer_act_from_bracket,
    load_embedded_tree, load_session, ordered_cumulative_step_nodes, pack_ascendancy,
    pack_base_class, realistic_campaign_ascendancy_budget, realistic_campaign_main_passive_budget,
    save_session_atomic,
};

fn split_main_and_asc(
    graph: &nem_poe2_core::PassiveTreeGraph,
    node_ids: &[u32],
) -> (Vec<u32>, Vec<u32>) {
    let mut main = Vec::new();
    let mut asc = Vec::new();
    for &sid in node_ids {
        let node = graph
            .node_by_skill_id(sid)
            .unwrap_or_else(|| panic!("unresolved skill_id {sid}"));
        if node.ascendancy.is_some() {
            asc.push(sid);
        } else {
            main.push(sid);
        }
    }
    (main, asc)
}

#[test]
fn v026_exact_gapless_act_boundaries_and_dj_huntress_b5_act_hint() {
    let make_bracket = |min_level: u8, max_level: u8| LevelBracket {
        id: format!("lv_{min_level}_{max_level}"),
        min_level,
        max_level,
        act_hint: "Level Fallback".to_string(),
        skill_links: Vec::new(),
        spirit_gems: Vec::new(),
        passive_priority: Vec::new(),
        vendor_regex: String::new(),
        weapon_bases: Vec::new(),
        gear_stats: Vec::new(),
        notes: String::new(),
        gear_priorities: Vec::new(),
        spirit_gem_entries: Vec::new(),
        passive_node_ids: Vec::new(),
        pob2_reference_gear: Default::default(),
        stage_sections: Default::default(),
        pob2_spec_ordinal: None,
        pob2_skill_set_id: None,
    };

    // Exact gapless PoE 2 1.0 monster-level Act boundaries:
    // Act 1: 1-15, Act 2: 16-32, Act 3: 33-45, Act 4: 46-53,
    // Act 5: 54-60, Act 6: 61-65, Maps/Endgame: 66+ (maps to Act 6 on 1..=6 card).
    for (lvl, expected_act) in [
        (1u8, 1u8),
        (15, 1),
        (16, 2),
        (32, 2),
        (33, 3),
        (45, 3),
        (46, 4),
        (53, 4),
        (54, 5),
        (60, 5),
        (61, 6),
        (65, 6),
        (66, 6),
        (90, 6),
    ] {
        assert_eq!(
            infer_act_from_bracket(&make_bracket(lvl, lvl)),
            expected_act,
            "level {lvl} must map to Act {expected_act}"
        );
    }

    let huntress =
        bundled_build_pack_by_id("minion_army_spirit_walker").expect("minion_army_spirit_walker");
    let b5 = huntress
        .brackets
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker_b5")
        .expect("minion_army_spirit_walker_b5");
    assert_eq!((b5.min_level, b5.max_level), (46, 53));
    assert!(
        b5.act_hint.contains("Act 4"),
        "minion_army_spirit_walker_b5 (Lv 46-53) act_hint must contain 'Act 4', got {:?}",
        b5.act_hint
    );
    assert_eq!(infer_act_from_bracket(b5), 4);
}

#[test]
fn v026_all_21_bundled_brackets_connected_branch_first_ordered_and_zero_orphaned_milestones() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);

    let mut total_brackets = 0usize;
    for pack in &packs {
        let base_class = pack_base_class(graph, pack);
        let ascendancy = pack_ascendancy(graph, pack);
        let class_start_idx = graph
            .class_start_id(&base_class)
            .and_then(|id| graph.index_by_skill_id(id))
            .expect("class start");

        for (step_idx, bracket) in pack.brackets.iter().enumerate() {
            total_brackets += 1;

            // 1. Strict connected-path validation on raw snapshot.
            graph
                .validate_connected_path(
                    &base_class,
                    ascendancy.as_deref(),
                    &bracket.passive_node_ids,
                )
                .unwrap_or_else(|e| {
                    panic!(
                        "{} b{} failed validate_connected_path: {e}",
                        pack.id,
                        step_idx + 1
                    )
                });

            // 2. Branch-first cumulative ordering is also 100% connected from class/asc starts.
            let ordered = ordered_cumulative_step_nodes(graph, pack, step_idx);
            assert_eq!(ordered.len(), bracket.passive_node_ids.len());
            graph
                .validate_connected_path(&base_class, ascendancy.as_deref(), &ordered)
                .unwrap_or_else(|e| {
                    panic!(
                        "{} b{} branch-first cumulative order failed connectivity: {e}",
                        pack.id,
                        step_idx + 1
                    )
                });
            if let Some(&first_sid) = ordered.first() {
                let first_idx = graph.index_by_skill_id(first_sid).unwrap();
                assert!(
                    graph.adjacency[class_start_idx].contains(&first_idx),
                    "{} b{} first branch-first node {first_sid} must touch class start",
                    pack.id,
                    step_idx + 1
                );
            }

            // 3. Zero orphaned milestone passive_ids.
            let snap_set: BTreeSet<u32> = bracket.passive_node_ids.iter().copied().collect();
            for ms in &bracket.passive_priority {
                assert!(
                    !ms.passive_ids.is_empty(),
                    "{} b{} milestone {} has empty passive_ids",
                    pack.id,
                    step_idx + 1,
                    ms.id
                );
                for &pid in &ms.passive_ids {
                    assert!(
                        snap_set.contains(&pid),
                        "{} b{} milestone {} ({}) references passive_id {pid} missing from bracket snapshot",
                        pack.id,
                        step_idx + 1,
                        ms.id,
                        ms.label
                    );
                }
            }
        }
    }
    assert_eq!(total_brackets, 29);
}

#[test]
fn v026_realistic_campaign_passive_budgets_prefix_monotonicity_and_importer_slicing() {
    let graph = load_embedded_tree().expect("load embedded tree");

    // 1. Exact verified Deadeye campaign budgets + untouched endgame (10 stages: b1, b2 Lv 6-14, b2_swap Lv 15, b3..b9).
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").expect("ice_shot_deadeye");
    let deadeye_split: Vec<(Vec<u32>, Vec<u32>)> = deadeye
        .brackets
        .iter()
        .map(|b| split_main_and_asc(graph, &b.passive_node_ids))
        .collect();

    assert!(deadeye_split[0].0.len() <= 8, "Deadeye Lv 1-5 main <= 8");
    assert_eq!(deadeye_split[0].0.len(), 6);
    assert_eq!(deadeye_split[0].1.len(), 0);

    assert!(deadeye_split[1].0.len() <= 17, "Deadeye Lv 6-14 main <= 17");
    assert_eq!(deadeye_split[1].0.len(), 17);
    assert_eq!(deadeye_split[1].1.len(), 0);

    assert!(
        deadeye_split[2].0.len() <= 18,
        "Deadeye Lv 15 swap main <= 18"
    );
    assert_eq!(deadeye_split[2].0.len(), 18);
    assert_eq!(deadeye_split[2].1.len(), 0);

    assert!(
        deadeye_split[3].0.len() <= 39,
        "Deadeye Lv 16-32 main <= 39"
    );
    assert_eq!(deadeye_split[3].0.len(), 39);
    assert_eq!(deadeye_split[3].1.len(), 2);
    assert_eq!(deadeye.brackets[3].passive_node_ids.len(), 41);

    // Individual Acts 3..6 and Mapping brackets preserved cleanly.
    assert_eq!(deadeye_split[4].0.len(), 56);
    assert_eq!(deadeye_split[4].1.len(), 4);
    assert_eq!(deadeye_split[5].0.len(), 68);
    assert_eq!(deadeye_split[5].1.len(), 6);
    assert_eq!(deadeye_split[6].0.len(), 79);
    assert_eq!(deadeye_split[6].1.len(), 6);
    assert_eq!(deadeye_split[7].0.len(), 88);
    assert_eq!(deadeye_split[7].1.len(), 6);
    assert_eq!(deadeye.brackets[8].passive_node_ids.len(), 131);
    assert_eq!(deadeye.brackets[9].passive_node_ids.len(), 131);

    // Zero prefix breaks across Deadeye campaign brackets b1 -> b7.
    for w in deadeye_split[..8].windows(2) {
        assert_eq!(
            w[0].0.as_slice(),
            &w[1].0[..w[0].0.len()],
            "Deadeye campaign main-tree prefix break"
        );
        assert_eq!(
            w[0].1.as_slice(),
            &w[1].1[..w[0].1.len()],
            "Deadeye campaign ascendancy prefix break"
        );
    }

    // 2. Audit ALL campaign brackets (max_level <= 65) across all 3 bundled presets
    //    against the locked realistic main-tree & ascendancy budgets.
    for pack in bundled_build_packs() {
        for b in &pack.brackets {
            if b.max_level > 65 {
                continue;
            }
            let (main, asc) = split_main_and_asc(graph, &b.passive_node_ids);
            let max_main = realistic_campaign_main_passive_budget(b.max_level);
            let max_asc = realistic_campaign_ascendancy_budget(b.max_level);
            assert!(
                main.len() <= max_main,
                "{} {} (Lv {}-{}) main-tree count {} exceeds realistic budget {max_main}",
                pack.id,
                b.id,
                b.min_level,
                b.max_level,
                main.len()
            );
            assert!(
                asc.len() <= max_asc,
                "{} {} (Lv {}-{}) ascendancy count {} exceeds realistic budget {max_asc}",
                pack.id,
                b.id,
                b.min_level,
                b.max_level,
                asc.len()
            );
        }
    }

    // Check Assassin campaign prefix monotonicity (b1..b6) and Spirit Walker (b1->b2, b3..b8).
    let assassin =
        bundled_build_pack_by_id("eclipse_blade_assassin").expect("eclipse_blade_assassin");
    let assassin_split: Vec<(Vec<u32>, Vec<u32>)> = assassin
        .brackets
        .iter()
        .map(|b| split_main_and_asc(graph, &b.passive_node_ids))
        .collect();
    for w in assassin_split[..6].windows(2) {
        assert_eq!(w[0].0.as_slice(), &w[1].0[..w[0].0.len()]);
    }

    let huntress =
        bundled_build_pack_by_id("minion_army_spirit_walker").expect("minion_army_spirit_walker");
    let huntress_split: Vec<(Vec<u32>, Vec<u32>)> = huntress
        .brackets
        .iter()
        .map(|b| split_main_and_asc(graph, &b.passive_node_ids))
        .collect();
    assert_eq!(
        huntress_split[0].0.as_slice(),
        &huntress_split[1].0[..huntress_split[0].0.len()]
    );
    for w in huntress_split[2..8].windows(2) {
        assert_eq!(w[0].0.as_slice(), &w[1].0[..w[0].0.len()]);
    }

    // 3. Universal [1, 100] GGG .build importer slicing splits multi-Act [31, 65] into
    //    individual Acts 3..6 with exact locked campaign budgets and separate Ascendancy.
    let passives_json: Vec<String> = deadeye.brackets[7]
        .passive_node_ids
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,100]}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "name": "Deadeye Campaign Universal Budget Test",
  "ascendancy": "Ranger1",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level_interval": [1, 5] }},
    {{ "id": "Metadata/Items/Gems/SkillGemFreezingSalvo", "level_interval": [6, 14] }},
    {{ "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [15, 30] }},
    {{ "id": "Metadata/Items/Gems/SkillGemSnipe", "level_interval": [31, 65] }}
  ]
}}"#,
        passives_json.join(",")
    );
    let imported = import_build(BuildImportInput::GggBuildJson(&doc)).expect("import deadeye");
    assert_eq!(imported.brackets.len(), 7);
    let imp_counts: Vec<(usize, usize)> = imported
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        imp_counts,
        vec![(6, 0), (17, 0), (37, 2), (56, 4), (68, 6), (79, 6), (88, 6)]
    );
    for (idx, b) in imported.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("imported bracket {idx} disconnected: {e}"));
    }
}

#[test]
fn v026_refresh_bundled_presets_upgrades_v025_state_preserving_user_data() {
    let mut legacy = CompanionSession::new();
    legacy.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    legacy.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 1_000,
    });
    legacy.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b4".to_string(),
        claimed: true,
        now_ms: 1_100,
    });
    legacy.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: 56651,
        taken: true,
    });
    legacy.apply(SessionEvent::PasteEquippedGear {
        raw_text: "Item Class: Bows\nRarity: Rare\nFrost String\nDualstring Bow\n--------\nRequires: Level 28\n--------\nAdds 20 to 40 Cold Damage\n".to_string(),
        target_slot: None,
        now_ms: 2_000,
    });
    legacy.apply(SessionEvent::UpdateBracket {
        build_id: "ice_shot_deadeye".to_string(),
        bracket_index: 3,
        vendor_regex: Some("dualstring|cold|proj".to_string()),
        notes: Some("My custom Lv 15-30 Deadeye note.".to_string()),
    });

    // Simulate v0.2.5 persisted snapshots (over-allocated b1/b2/b3 + old dj_huntress_b5 act_hint
    // + superseded v0.2.5 dj_huntress b2/b5 default notes + custom user note on dj_huntress_b3).
    if let Some(dd) = legacy
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
    {
        dd.user_modified = false;
        let full_b4 = dd.brackets[4].passive_node_ids.clone();
        dd.brackets[0].passive_node_ids = full_b4[..15].to_vec();
        dd.brackets[1].passive_node_ids = full_b4[..30].to_vec();
        dd.brackets[3].passive_node_ids = full_b4[..55].to_vec();
    }
    if let Some(sw) = legacy
        .builds
        .iter_mut()
        .find(|b| b.id == "minion_army_spirit_walker")
    {
        sw.brackets[1].notes =
            "Full Campaign Crossbow tree (41 nodes) right before Lv 22 minion swap.".to_string();
        sw.brackets[2].notes = "Partner custom minion swap note.".to_string();
        sw.brackets[4].act_hint = "Minions · Acts 4-5".to_string();
        sw.brackets[4].notes =
            "Combines [40,49] and [50,100] setups; full 101-node Campaign Minions tree."
                .to_string();
    }

    let temp = tempfile::tempdir().expect("tempdir");
    save_session_atomic(temp.path(), &legacy).expect("save v0.2.5 state");
    let upgraded = load_session(temp.path())
        .expect("load upgraded state")
        .expect("session");

    let dd = upgraded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(dd.brackets[0].passive_node_ids.len(), 6);
    assert_eq!(dd.brackets[1].passive_node_ids.len(), 17);
    assert_eq!(dd.brackets[2].passive_node_ids.len(), 18);
    assert_eq!(dd.brackets[3].passive_node_ids.len(), 41);
    assert_eq!(dd.brackets[3].vendor_regex, "dualstring|cold|proj");
    assert_eq!(dd.brackets[3].notes, "My custom Lv 15-30 Deadeye note.");

    let sw = upgraded
        .builds
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap();
    assert_eq!(
        sw.brackets[1].notes,
        "Full Campaign Crossbow tree (28 nodes) right before the Lv 22 Minions swap."
    );
    assert_eq!(sw.brackets[2].notes, "Partner custom minion swap note.");
    assert_eq!(sw.brackets[4].act_hint, "Minions · Act 4");
    assert_eq!(sw.brackets[4].passive_node_ids.len(), 74);
    assert!(sw.brackets[4].notes.contains("The Mórrigan's Balance"));

    assert!(upgraded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(upgraded.is_build_bonus_claimed("ice_shot_deadeye", "b4"));
    assert!(
        upgraded
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&56651)
    );
    assert!(upgraded.has_manual_passive_overrides("ice_shot_deadeye"));
    assert!(
        upgraded
            .equipped_gear
            .get("ice_shot_deadeye")
            .is_some_and(|m| m.contains_key(&EquippedSlot::Weapon))
    );
}

#[test]
fn v026_f1_ascendancy_only_ggg_build_import_never_panics_across_multiple_ranges() {
    let graph = load_embedded_tree().expect("load embedded tree");
    // Deadeye ascendancy-only universal [1,100] passives (0 main-tree nodes) across 3 level ranges.
    let doc = r#"{
  "name": "Deadeye Ascendancy Only",
  "ascendancy": "Ranger1",
  "passives": [
    { "id": "3987", "level_interval": [1, 100] },
    { "id": "30", "level_interval": [1, 100] },
    { "id": "39723", "level_interval": [1, 100] },
    { "id": "5817", "level_interval": [1, 100] }
  ],
  "skills": [
    { "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level_interval": [1, 14] },
    { "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [15, 30] },
    { "id": "Metadata/Items/Gems/SkillGemSnipe", "level_interval": [31, 65] }
  ]
}"#;
    let imported =
        import_build(BuildImportInput::GggBuildJson(doc)).expect("import ascendancy-only .build");
    assert_eq!(imported.brackets.len(), 3);

    let (m0, a0) = split_main_and_asc(graph, &imported.brackets[0].passive_node_ids);
    let (m1, a1) = split_main_and_asc(graph, &imported.brackets[1].passive_node_ids);
    let (m2, a2) = split_main_and_asc(graph, &imported.brackets[2].passive_node_ids);
    assert_eq!((m0.len(), a0.len()), (0, 0));
    assert_eq!((m1.len(), a1.len()), (0, 2));
    assert_eq!((m2.len(), a2.len()), (0, 4));
    for (idx, b) in imported.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("ascendancy-only bracket {idx} disconnected: {e}"));
    }
}

#[test]
fn v026_f3_exact_literal_main_tree_and_ascendancy_budget_boundaries() {
    for (level, expected_main) in [
        (1u8, 2usize),
        (5, 6),
        (6, 9),
        (15, 18),
        (16, 23),
        (32, 39),
        (33, 44),
        (45, 56),
        (46, 61),
        (53, 68),
        (54, 73),
        (60, 79),
        (61, 84),
        (65, 88),
    ] {
        assert_eq!(
            realistic_campaign_main_passive_budget(level),
            expected_main,
            "level {level} main-tree budget must be {expected_main}"
        );
    }

    for (level, expected_asc) in [
        (21u8, 0usize),
        (22, 2),
        (32, 2),
        (33, 4),
        (45, 4),
        (46, 6),
        (65, 6),
        (66, 8),
    ] {
        assert_eq!(
            realistic_campaign_ascendancy_budget(level),
            expected_asc,
            "level {level} ascendancy budget must be {expected_asc}"
        );
    }
}

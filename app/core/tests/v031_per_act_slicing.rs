use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{
    BuildImportInput, CompanionSession, EquippedSlot, GearSlot, ManualPassiveOverrides, PlayerSlot,
    STATE_SCHEMA_VERSION, SessionEvent, bundled_build_pack_by_id, bundled_build_packs,
    import_build, infer_act_from_bracket, load_embedded_gem_catalog, load_embedded_tree,
    load_session, ordered_cumulative_step_nodes, pack_ascendancy, pack_base_class,
    realistic_campaign_ascendancy_budget, realistic_campaign_main_passive_budget,
    save_session_atomic,
};
use tempfile::TempDir;

fn encode_pob2_xml(xml: &str) -> String {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).expect("zlib write");
    let compressed = enc.finish().expect("zlib finish");
    URL_SAFE.encode(compressed)
}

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

/// Returns the single locked Act window (`1..=6`) containing `(min_lvl, max_lvl)`,
/// or `Some(7)` for Mapping (`66..=100`), or `None` if the bracket spans multiple Acts!
fn locked_single_window(min_lvl: u8, max_lvl: u8) -> Option<u8> {
    const WINDOWS: &[(u8, u8, u8)] = &[
        (1, 15, 1),
        (16, 32, 2),
        (33, 45, 3),
        (46, 53, 4),
        (54, 60, 5),
        (61, 65, 6),
        (66, 100, 7),
    ];
    WINDOWS
        .iter()
        .find(|&&(lo, hi, _)| min_lvl >= lo && max_lvl <= hi)
        .map(|&(_, _, id)| id)
}

#[test]
fn v031_locked_cumulative_main_tree_and_ascendancy_budget_table() {
    for (max_level, expected_main, expected_asc) in [
        (5u8, 6usize, 0usize),
        (15, 18, 0),
        (21, 28, 0),
        (32, 39, 2),
        (45, 56, 4),
        (53, 68, 6),
        (60, 79, 6),
        (65, 88, 6),
        (100, 123, 8),
    ] {
        assert_eq!(
            realistic_campaign_main_passive_budget(max_level),
            expected_main,
            "Lv {max_level} main budget mismatch"
        );
        assert_eq!(
            realistic_campaign_ascendancy_budget(max_level),
            expected_asc,
            "Lv {max_level} ascendancy budget mismatch"
        );
    }
}

#[test]
fn v031_all_28_starter_brackets_single_act_locked_budgets_connected_gems_and_mapping_labels() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let gem_catalog = load_embedded_gem_catalog();
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);

    let total_brackets: usize = packs.iter().map(|p| p.brackets.len()).sum();
    assert_eq!(
        total_brackets, 28,
        "expected 9 + 9 + 10 = 28 starter brackets"
    );

    let forbidden_multi_act = [
        "Acts 3-6", "Acts 3-5", "Acts 3-4", "Acts 5-6", "Acts 2-3", "Acts 1-2", "Acts 4-5",
        "Acts 4-6",
    ];
    let stale_ea_gems = [
        "Martial Tempo",
        "Glaciation",
        "Hourglass",
        "Cold Infusion",
        "Concentrated Effect",
        "Enormity",
    ];

    for pack in &packs {
        let base_class = pack_base_class(graph, pack);
        let ascendancy = pack_ascendancy(graph, pack);
        let class_start_idx = graph
            .class_start_id(&base_class)
            .and_then(|id| graph.index_by_skill_id(id))
            .expect("class start");

        // Strictly gapless from Lv 1 to Lv 100.
        assert_eq!(pack.brackets.first().unwrap().min_level, 1);
        assert_eq!(pack.brackets.last().unwrap().max_level, 100);
        for w in pack.brackets.windows(2) {
            assert_eq!(
                w[0].max_level + 1,
                w[1].min_level,
                "{} must be strictly gapless ({}..{} -> {}..{})",
                pack.id,
                w[0].min_level,
                w[0].max_level,
                w[1].min_level,
                w[1].max_level
            );
        }

        // Every starter preset must cover individual Acts 1..6 + Mapping (7).
        let mut covered_windows: BTreeSet<u8> = BTreeSet::new();

        for (b_idx, b) in pack.brackets.iter().enumerate() {
            // 1. ZERO multi-Act merged labels or spans!
            for banned in forbidden_multi_act {
                assert!(
                    !b.act_hint.contains(banned),
                    "{} {} has forbidden merged act_hint {:?}",
                    pack.id,
                    b.id,
                    b.act_hint
                );
            }
            let win = locked_single_window(b.min_level, b.max_level).unwrap_or_else(|| {
                panic!(
                    "{} {} (Lv {}-{}) spans multiple locked Act windows!",
                    pack.id, b.id, b.min_level, b.max_level
                )
            });
            covered_windows.insert(win);

            if win <= 6 {
                assert_eq!(
                    infer_act_from_bracket(b),
                    win,
                    "{} {} act_hint {:?} must resolve to Act {win}",
                    pack.id,
                    b.id,
                    b.act_hint
                );
                assert!(
                    b.act_hint.contains(&format!("Act {win}")),
                    "{} {} act_hint {:?} must explicitly name 'Act {win}'",
                    pack.id,
                    b.id,
                    b.act_hint
                );
            } else {
                assert!(
                    b.act_hint.contains("Mapping"),
                    "{} {} (Lv {}-{}) must be labeled 'Mapping', got {:?}",
                    pack.id,
                    b.id,
                    b.min_level,
                    b.max_level,
                    b.act_hint
                );
            }

            // 2. Exact mechanical passive budgets for Acts 1..6.
            let (main, asc) = split_main_and_asc(graph, &b.passive_node_ids);
            if b.max_level <= 65 {
                let max_main = realistic_campaign_main_passive_budget(b.max_level);
                let max_asc = realistic_campaign_ascendancy_budget(b.max_level);
                assert!(
                    main.len() <= max_main,
                    "{} {} (Lv {}-{}) main {} exceeds locked budget {max_main}",
                    pack.id,
                    b.id,
                    b.min_level,
                    b.max_level,
                    main.len()
                );
                assert!(
                    asc.len() <= max_asc,
                    "{} {} (Lv {}-{}) asc {} exceeds locked budget {max_asc}",
                    pack.id,
                    b.id,
                    b.min_level,
                    b.max_level,
                    asc.len()
                );
            }

            // 3. 100% BFS-connectedness + branch-first connectedness from class start.
            graph
                .validate_connected_path(&base_class, ascendancy.as_deref(), &b.passive_node_ids)
                .unwrap_or_else(|e| panic!("{} {} disconnected: {e}", pack.id, b.id));
            let ordered = ordered_cumulative_step_nodes(graph, pack, b_idx);
            assert_eq!(ordered.len(), b.passive_node_ids.len());
            graph
                .validate_connected_path(&base_class, ascendancy.as_deref(), &ordered)
                .unwrap_or_else(|e| panic!("{} {} branch-first disconnected: {e}", pack.id, b.id));
            if let Some(&first_sid) = ordered.first() {
                let first_idx = graph.index_by_skill_id(first_sid).unwrap();
                assert!(
                    graph.adjacency[class_start_idx].contains(&first_idx),
                    "{} {} first node {first_sid} must touch class start",
                    pack.id,
                    b.id
                );
            }

            // 4. Zero orphaned milestone passive_ids.
            let snap_set: HashSet<u32> = b.passive_node_ids.iter().copied().collect();
            assert!(!b.passive_priority.is_empty());
            for ms in &b.passive_priority {
                assert!(!ms.passive_ids.is_empty());
                for &pid in &ms.passive_ids {
                    assert!(
                        snap_set.contains(&pid),
                        "{} {} milestone {} references orphaned passive_id {pid}",
                        pack.id,
                        b.id,
                        ms.id
                    );
                }
            }

            // 5. All 9 GearSlots in canonical order.
            let slots: Vec<GearSlot> = b.gear_priorities.iter().map(|g| g.slot).collect();
            assert_eq!(slots, GearSlot::ALL.to_vec());

            // 6. 100% gem resolution in gems_1_0.json.gz + zero stale EA names.
            assert!(!b.skill_links.is_empty());
            for link in &b.skill_links {
                assert!(
                    gem_catalog.lookup(&link.primary_gem).is_some(),
                    "{} {} unresolved active gem {:?}",
                    pack.id,
                    b.id,
                    link.primary_gem
                );
                for stale in stale_ea_gems {
                    assert!(!link.primary_gem.contains(stale));
                }
                for sup in &link.support_gems {
                    assert!(
                        gem_catalog.lookup(sup).is_some(),
                        "{} {} unresolved support gem {:?}",
                        pack.id,
                        b.id,
                        sup
                    );
                    for stale in stale_ea_gems {
                        assert!(!sup.contains(stale));
                    }
                }
            }
            for sp in &b.spirit_gem_entries {
                assert!(
                    gem_catalog.lookup(&sp.name).is_some(),
                    "{} {} unresolved spirit gem {:?}",
                    pack.id,
                    b.id,
                    sp.name
                );
                for sup in &sp.support_gems {
                    assert!(
                        gem_catalog.lookup(sup).is_some(),
                        "{} {} unresolved spirit support gem {:?}",
                        pack.id,
                        b.id,
                        sup
                    );
                }
            }
        }

        assert_eq!(
            covered_windows,
            BTreeSet::from([1, 2, 3, 4, 5, 6, 7]),
            "{} must cover individual Acts 1..6 + Mapping",
            pack.id
        );
    }

    // Verify exact per-Act main+asc counts and prefix monotonicity across all 3 starter packs.
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let dd_counts: Vec<(usize, usize)> = deadeye
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        dd_counts,
        vec![
            (6, 0),
            (18, 0),
            (39, 2),
            (56, 4),
            (68, 6),
            (79, 6),
            (88, 6),
            (125, 6),
            (125, 6),
        ]
    );
    for w in deadeye.brackets[..7].windows(2) {
        let (m0, a0) = split_main_and_asc(graph, &w[0].passive_node_ids);
        let (m1, a1) = split_main_and_asc(graph, &w[1].passive_node_ids);
        assert_eq!(m0.as_slice(), &m1[..m0.len()], "Deadeye main prefix break");
        assert_eq!(a0.as_slice(), &a1[..a0.len()], "Deadeye asc prefix break");
    }

    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    let da_counts: Vec<(usize, usize)> = assassin
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        da_counts,
        vec![
            (18, 0),
            (39, 2),
            (56, 4),
            (68, 4),
            (79, 4),
            (86, 4),
            (115, 8),
            (122, 8),
            (120, 8),
        ]
    );
    for w in assassin.brackets[..6].windows(2) {
        let (m0, a0) = split_main_and_asc(graph, &w[0].passive_node_ids);
        let (m1, a1) = split_main_and_asc(graph, &w[1].passive_node_ids);
        assert_eq!(m0.as_slice(), &m1[..m0.len()], "Assassin main prefix break");
        assert_eq!(a0.as_slice(), &a1[..a0.len()], "Assassin asc prefix break");
    }

    let sw = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    let sw_counts: Vec<(usize, usize)> = sw
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        sw_counts,
        vec![
            (18, 0),
            (28, 0),
            (39, 2),
            (56, 4),
            (68, 6),
            (79, 6),
            (88, 6),
            (110, 6),
            (124, 8),
            (124, 8),
        ]
    );
    // Crossbow b1 -> b2 prefix-monotonic; Minions b3 -> b8 (Early Maps) prefix-monotonic!
    let (xm0, _) = split_main_and_asc(graph, &sw.brackets[0].passive_node_ids);
    let (xm1, _) = split_main_and_asc(graph, &sw.brackets[1].passive_node_ids);
    assert_eq!(xm0.as_slice(), &xm1[..xm0.len()]);
    for w in sw.brackets[2..8].windows(2) {
        let (m0, a0) = split_main_and_asc(graph, &w[0].passive_node_ids);
        let (m1, a1) = split_main_and_asc(graph, &w[1].passive_node_ids);
        assert_eq!(m0.as_slice(), &m1[..m0.len()], "SW Minions prefix break");
        assert_eq!(a0.as_slice(), &a1[..a0.len()], "SW Asc prefix break");
    }
}

#[test]
fn v031_ggg_build_importer_splits_multi_act_31_65_and_universal_1_100_into_per_act_and_mapping() {
    let graph = load_embedded_tree().expect("load embedded tree");

    // 1. Multi-Act .build with [1,5], [6,14], [15,30], [31,65] and real 110m+6a Spirit Walker tree
    //    (universal [1,100] passives) -> MUST split [31,65] into Act 3, Act 4, Act 5, Act 6 + Mapping!
    let sw = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    let full_nodes = &sw.brackets[7].passive_node_ids; // 110m + 6a = 116 nodes
    let passives_json: Vec<String> = full_nodes
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,100]}}"#))
        .collect();
    let multi_act_doc = format!(
        r#"{{
  "name": "SW Multi-Act 31-65 Split Test",
  "ascendancy": "Huntress2",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemPlayerDefaultCrossbow", "level_interval": [1, 5] }},
    {{ "id": "Metadata/Items/Gems/SkillGemExplosiveGrenade", "level_interval": [6, 14] }},
    {{ "id": "Metadata/Items/Gems/SkillGemPainOffering", "level_interval": [15, 30] }},
    {{ "id": "Metadata/Items/Gems/SkillGemDespair", "level_interval": [31, 65] }}
  ]
}}"#,
        passives_json.join(",")
    );
    let imported = import_build(BuildImportInput::GggBuildJson(&multi_act_doc))
        .expect("import multi-act .build");
    let ranges: Vec<(u8, u8)> = imported
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        ranges,
        vec![
            (1, 5),
            (6, 14),
            (15, 30),
            (31, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 100),
        ]
    );
    let counts: Vec<(usize, usize)> = imported
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        counts,
        vec![
            (6, 0),
            (17, 0),
            (37, 2),
            (56, 4),
            (68, 6),
            (79, 6),
            (88, 6),
            (110, 6),
        ]
    );
    assert!(imported.brackets[3].act_hint.contains("Act 3"));
    assert!(imported.brackets[4].act_hint.contains("Act 4"));
    assert!(imported.brackets[5].act_hint.contains("Act 5"));
    assert!(imported.brackets[6].act_hint.contains("Act 6"));
    assert!(imported.brackets[7].act_hint.contains("Mapping"));
    assert!(imported.tree_steps[7].label.contains("Mapping"));
    for (i, b) in imported.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Huntress", Some("Spirit Walker"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("multi-act bracket {i} disconnected: {e}"));
    }

    // 2. Universal single-stage .build with NO skill intervals and real Assassin Midgame tree (115m+8a)
    //    -> emits all 7 locked slices: Act 1..Act 6 (18, 39, 56, 68, 79, 88) + Mapping (115m+8a)!
    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    let mid_nodes = &assassin.brackets[6].passive_node_ids; // 115m + 8a = 123
    let ass_passives: Vec<String> = mid_nodes
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,100]}}"#))
        .collect();
    let universal_doc = format!(
        r#"{{
  "name": "Assassin Universal Single-Stage",
  "ascendancy": "Shadow1",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemBladeOfNight", "level_interval": [1, 100] }}
  ]
}}"#,
        ass_passives.join(",")
    );
    let uni_pack = import_build(BuildImportInput::GggBuildJson(&universal_doc))
        .expect("import universal .build");
    let uni_ranges: Vec<(u8, u8)> = uni_pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        uni_ranges,
        vec![
            (1, 15),
            (16, 32),
            (33, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 100),
        ]
    );
    let uni_counts: Vec<(usize, usize)> = uni_pack
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        uni_counts,
        vec![
            (18, 0),
            (39, 2),
            (56, 4),
            (68, 6),
            (79, 6),
            (88, 6),
            (115, 8),
        ]
    );
    assert_eq!(uni_pack.brackets[6].act_hint, "Imported GGG · Mapping");
    for (i, b) in uni_pack.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Shadow", Some("Assassin"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("universal bracket {i} disconnected: {e}"));
    }

    // 3. Stage-scoped multi-Act passives ([1,32] + [33,65] with 88m+6a) -> splits [33,65]
    //    into individual Act 3, Act 4, Act 5, Act 6 preserving earlier prefix!
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let act2_nodes = &deadeye.brackets[2].passive_node_ids; // 39m + 2a
    let act6_nodes = &deadeye.brackets[6].passive_node_ids; // 88m + 6a
    let act2_set: HashSet<u32> = act2_nodes.iter().copied().collect();
    let mut staged_passives: Vec<String> = act2_nodes
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,65]}}"#))
        .collect();
    for &id in act6_nodes {
        if !act2_set.contains(&id) {
            staged_passives.push(format!(r#"{{"id":"{id}","level_interval":[33,65]}}"#));
        }
    }
    let staged_doc = format!(
        r#"{{
  "name": "Deadeye Stage-Scoped 33-65 Split",
  "ascendancy": "Ranger1",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level_interval": [1, 15] }},
    {{ "id": "Metadata/Items/Gems/SkillGemFreezingSalvo", "level_interval": [16, 32] }},
    {{ "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [33, 65] }}
  ]
}}"#,
        staged_passives.join(",")
    );
    let staged_pack = import_build(BuildImportInput::GggBuildJson(&staged_doc))
        .expect("import stage-scoped .build");
    let staged_ranges: Vec<(u8, u8)> = staged_pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        staged_ranges,
        vec![(1, 15), (16, 32), (33, 45), (46, 53), (54, 60), (61, 65)]
    );
    let staged_counts: Vec<(usize, usize)> = staged_pack
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    // [1,15] and [16,32] keep their stage nodes (39m+2a), then [33,65] slices cleanly at 56, 68, 79, 88!
    assert_eq!(staged_counts[2], (56, 4));
    assert_eq!(staged_counts[3], (68, 6));
    assert_eq!(staged_counts[4], (79, 6));
    assert_eq!(staged_counts[5], (88, 6));
    for (i, b) in staged_pack.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("staged bracket {i} disconnected: {e}"));
    }
}

#[test]
fn v031_single_tree_pob2_emits_acts_1_through_6_and_mapping_with_exact_budgets() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    let full_nodes = &assassin.brackets[6].passive_node_ids; // 115m + 8a = 123
    let nodes_attr = full_nodes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");

    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="95" className="Shadow" ascendClassName="Assassin" />
  <Tree activeSpec="1">
    <Spec title="Endgame Mapping" nodes="{nodes_attr}" />
  </Tree>
  <Skills>
    <Skill enabled="true">
      <Gem nameSpec="Blade of Night" enabled="true" />
      <Gem nameSpec="Brutality II" enabled="true" />
    </Skill>
  </Skills>
</PathOfBuilding2>"#
    );
    let pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(&xml)))
        .expect("import full PoB2");
    assert_eq!(pack.brackets.len(), 7);
    assert_eq!(pack.tree_steps.len(), 7);

    let ranges: Vec<(u8, u8)> = pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        ranges,
        vec![
            (1, 15),
            (16, 32),
            (33, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 100),
        ]
    );
    let counts: Vec<(usize, usize)> = pack
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        counts,
        vec![
            (18, 0),
            (39, 2),
            (56, 4),
            (68, 6),
            (79, 6),
            (88, 6),
            (115, 8),
        ]
    );
    assert_eq!(pack.brackets[6].act_hint, "Imported PoB2 · Mapping");
    assert_eq!(pack.tree_steps[6].label, "Lv 66-100 (Mapping)");
    for (i, b) in pack.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Shadow", Some("Assassin"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("PoB2 bracket {i} disconnected: {e}"));
    }
}

#[test]
fn v031_lossless_v030_to_v031_migration_preserves_all_user_data_and_upgrades_defaults() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Populate user data: editable names, bonuses, gear, manual passives, renamed build,
    // deleted starter build, base_filter_path, character_name, and custom bracket edits.
    session.apply(SessionEvent::UpdatePlayerNames {
        local_name: "Alex".to_string(),
        partner_name: "Sam".to_string(),
    });
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::RenameBuildPack {
        build_id: "ice_shot_deadeye".to_string(),
        new_name: "Alex League Deadeye".to_string(),
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 1000,
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b8".to_string(),
        claimed: true,
        now_ms: 1100,
    });
    session.apply(SessionEvent::SetBaseFilterPath(Some(PathBuf::from(
        r"C:\Filters\NeverSink_v1.filter",
    ))));
    session.apply(SessionEvent::PasteEquippedGear {
        raw_text: "Item Class: Bows\nRarity: Rare\nFrost String\nDualstring Bow\n--------\nRequires: Level 36\n--------\nAdds 20 to 40 Cold Damage\n".to_string(),
        target_slot: None,
        now_ms: 2000,
    });
    session.manual_passive_overrides.insert(
        "ice_shot_deadeye".to_string(),
        ManualPassiveOverrides {
            added: BTreeSet::from([56651, 35234]),
            removed: BTreeSet::from([6789]),
        },
    );
    // Delete Spirit Walker starter -> must STAY deleted across v0.3.0 -> v0.3.1 upgrade!
    session.apply(SessionEvent::DeleteBuildPack {
        build_id: "minion_army_spirit_walker".to_string(),
    });

    // Mutate Deadeye & Assassin packs into exact v0.3.0 shapes (6 Deadeye brackets with shipped
    // v0.3.0 defaults on b4 Lv 31-65 + custom edit on b3 Lv 15-30; 7 Assassin brackets with
    // custom edit on b3 Lv 30-51 + shipped v0.3.0 default on b4 Lv 52-74).
    if let Some(dd) = session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
    {
        dd.character_name = Some("RangerHero".to_string());
        dd.brackets.truncate(6);
        dd.brackets[0].min_level = 1;
        dd.brackets[0].max_level = 5;
        dd.brackets[0].vendor_regex = "bow|quiver|cold|attack speed|movespeed".to_string();
        dd.brackets[0].notes = "Opener: Escape Shot, Lightning Arrow, Frost Bomb.".to_string();
        dd.brackets[0].passive_priority[0].allocated = true;

        dd.brackets[2].min_level = 15;
        dd.brackets[2].max_level = 30;
        dd.brackets[2].vendor_regex = "dualstring|my_custom_act2".to_string();
        dd.brackets[2].notes = "Custom Act 2 Deadeye note.".to_string();

        // Untouched v0.3.0 b4 default (Lv 31-65) must NOT overwrite v0.3.1 Act 3/4/5/6 notes!
        dd.brackets[3].min_level = 31;
        dd.brackets[3].max_level = 65;
        dd.brackets[3].act_hint = "Campaign · Acts 3-6".to_string();
        dd.brackets[3].vendor_regex = "bow|quiver|cold|evasion|life".to_string();
        dd.brackets[3].notes =
            "Full Campaign tree with Tornado Shot, Wind Dancer, Projected Mirage, and Mirage Deadeye."
                .to_string();
    }

    if let Some(da) = session
        .builds
        .iter_mut()
        .find(|b| b.id == "eclipse_blade_assassin")
    {
        da.brackets.truncate(7);
        da.brackets[2].min_level = 30;
        da.brackets[2].max_level = 51;
        da.brackets[2].act_hint = "Early Game · Acts 3-4".to_string();
        da.brackets[2].notes = "My custom Act 3 Assassin note.".to_string();
        da.brackets[3].min_level = 52;
        da.brackets[3].max_level = 74;
        da.brackets[3].act_hint = "Early Game · Acts 5-6".to_string();
        da.brackets[3].vendor_regex = "dagger|phys|crit|melee|life".to_string();
        da.brackets[3].notes =
            "Full Early Game tree (90 nodes) from Lv 52 into early maps.".to_string();
    }

    let dir = TempDir::new().expect("tempdir");
    save_session_atomic(dir.path(), &session).expect("save v0.3.0 snapshot");

    let upgraded = load_session(dir.path())
        .expect("load v0.3.1 upgraded")
        .expect("session");
    assert_eq!(upgraded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(upgraded.effective_local_name(), "Alex");
    assert_eq!(upgraded.effective_partner_name(), "Sam");
    assert_eq!(
        upgraded.base_filter_path,
        Some(PathBuf::from(r"C:\Filters\NeverSink_v1.filter"))
    );
    assert!(upgraded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(upgraded.is_build_bonus_claimed("ice_shot_deadeye", "b8"));
    assert!(
        upgraded
            .equipped_gear
            .get("ice_shot_deadeye")
            .is_some_and(|m| m.contains_key(&EquippedSlot::Weapon))
    );
    let eff = upgraded.effective_allocated_passives("ice_shot_deadeye");
    assert!(eff.contains(&56651));
    assert!(eff.contains(&35234));
    assert!(!eff.contains(&6789));

    // Deleted starter stays deleted!
    assert!(
        upgraded
            .deleted_starter_build_ids
            .contains("minion_army_spirit_walker")
    );
    assert!(
        !upgraded
            .builds
            .iter()
            .any(|b| b.id == "minion_army_spirit_walker")
    );

    // Deadeye upgraded cleanly to 9 per-Act brackets; custom rename, character_name,
    // milestone allocation, and custom Lv 15-30 edit (mapped onto Act 2 Lv 16-32!) preserved,
    // while untouched v0.3.0 b4 default upgraded cleanly to v0.3.1 Act 3..6 notes!
    let dd = upgraded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(dd.name, "Alex League Deadeye");
    assert!(dd.user_renamed);
    assert_eq!(dd.character_name.as_deref(), Some("RangerHero"));
    assert_eq!(dd.brackets.len(), 9);
    assert!(dd.brackets[0].passive_priority[0].allocated);
    assert_eq!(dd.brackets[2].vendor_regex, "dualstring|my_custom_act2");
    assert_eq!(dd.brackets[2].notes, "Custom Act 2 Deadeye note.");
    assert_eq!(dd.brackets[3].act_hint, "Act 3");
    assert!(
        dd.brackets[3].notes.contains("Azak Bog"),
        "untouched v0.3.0 Lv 31-65 default must upgrade to v0.3.1 Act 3 note, got {:?}",
        dd.brackets[3].notes
    );
    assert_eq!(dd.clamp_bracket_index(99), 8);

    // Assassin upgraded cleanly to 9 per-Act brackets; custom Lv 30-51 note propagates to
    // BOTH overlapping Acts (Act 3 Lv 33-45 AND Act 4 Lv 46-53), while untouched v0.3.0
    // Lv 52-74 default upgraded cleanly!
    let da = upgraded
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert_eq!(da.brackets.len(), 9);
    assert_eq!(da.brackets[2].act_hint, "Act 3");
    assert_eq!(da.brackets[2].notes, "My custom Act 3 Assassin note.");
    assert_eq!(da.brackets[3].act_hint, "Act 4");
    assert_eq!(da.brackets[3].notes, "My custom Act 3 Assassin note.");
    assert_eq!(da.brackets[4].act_hint, "Act 5");
    assert!(da.brackets[4].notes.contains("Blighted Crypt"));
}

#[test]
fn v031_f1_multi_bracket_campaign_plus_endgame_ggg_build_never_emits_overlapping_mapping() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();

    // Multi-bracket .build covering BOTH campaign ([1,5], [6,14], [15,30], [31,65] with >88 passives)
    // AND explicit endgame brackets ([66,89], [90,100]) — F1 guard prevents synthetic [66,100] overlap!
    let passives_json: Vec<String> = deadeye.brackets[7]
        .passive_node_ids
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,100]}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "name": "F1 Campaign Plus Endgame Non-Overlap",
  "ascendancy": "Ranger1",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level_interval": [1, 5] }},
    {{ "id": "Metadata/Items/Gems/SkillGemFreezingSalvo", "level_interval": [6, 14] }},
    {{ "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [15, 30] }},
    {{ "id": "Metadata/Items/Gems/SkillGemSnipe", "level_interval": [31, 65] }},
    {{ "id": "Metadata/Items/Gems/SkillGemTornadoShot", "level_interval": [66, 89] }},
    {{ "id": "Metadata/Items/Gems/SkillGemBarrage", "level_interval": [90, 100] }}
  ],
  "inventory_slots": [
    {{ "inventory_id": "Weapon1", "base_type": "Snakewood Shortbow", "level_interval": [1, 65], "additional_text": "1. Adds # to # Cold Damage (local)" }},
    {{ "inventory_id": "Weapon1", "base_type": "Guardian Bow", "level_interval": [66, 89], "additional_text": "1. #% increased Physical Damage (local)" }},
    {{ "inventory_id": "Weapon1", "base_type": "Warmonger Bow", "level_interval": [90, 100], "additional_text": "1. # to Level of all Projectile Skills" }}
  ]
}}"#,
        passives_json.join(",")
    );

    let pack = import_build(BuildImportInput::GggBuildJson(&doc)).expect("import F1 .build");
    let ranges: Vec<(u8, u8)> = pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        ranges,
        vec![
            (1, 5),
            (6, 14),
            (15, 30),
            (31, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 89),
            (90, 100),
        ],
        "F1: must never insert overlapping synthetic (66, 100) when (66, 89) already covers Lv 66+"
    );

    // Strictly gapless and strictly non-overlapping across every adjacent pair!
    for w in pack.brackets.windows(2) {
        assert_eq!(
            w[0].max_level + 1,
            w[1].min_level,
            "overlapping or gapped brackets: {:?} -> {:?}",
            (w[0].min_level, w[0].max_level),
            (w[1].min_level, w[1].max_level)
        );
    }

    // Zero dropped skills, gear bases, or passives across campaign + endgame.
    let all_skills: HashSet<&str> = pack
        .brackets
        .iter()
        .flat_map(|b| b.skill_links.iter().map(|s| s.primary_gem.as_str()))
        .collect();
    for expected_skill in [
        "Lightning Arrow",
        "Freezing Salvo",
        "Ice Shot",
        "Snipe",
        "Tornado Shot",
        "Barrage",
    ] {
        assert!(
            all_skills.contains(expected_skill),
            "dropped skill {expected_skill}"
        );
    }
    let all_bases: HashSet<&str> = pack
        .brackets
        .iter()
        .flat_map(|b| {
            b.gear_priorities
                .iter()
                .filter_map(|g| g.recommended_base.as_deref())
        })
        .collect();
    for expected_base in ["Snakewood Shortbow", "Guardian Bow", "Warmonger Bow"] {
        assert!(
            all_bases.contains(expected_base),
            "dropped gear base {expected_base}"
        );
    }
    assert_eq!(
        pack.brackets[6].passive_node_ids.len(),
        realistic_campaign_main_passive_budget(65) + 6
    );
    assert_eq!(
        pack.brackets[7].passive_node_ids.len(),
        deadeye.brackets[7].passive_node_ids.len()
    );
    assert_eq!(
        pack.brackets[8].passive_node_ids.len(),
        deadeye.brackets[7].passive_node_ids.len()
    );
    for (i, b) in pack.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("F1 bracket {i} disconnected: {e}"));
    }
}

#[test]
fn v031_f2_f4_low_node_ggg_and_pob2_imports_emit_all_individual_acts_and_mapping_without_drops() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    // 50 main + 4 asc = 54 nodes (exhausts passives during Act 3!).
    let (act3_main, act3_asc) = split_main_and_asc(graph, &deadeye.brackets[3].passive_node_ids);
    let low_nodes: Vec<u32> = act3_main
        .into_iter()
        .take(50)
        .chain(act3_asc.into_iter().take(4))
        .collect();
    assert_eq!(low_nodes.len(), 54);

    // 1. Low-node universal [1,100] .build -> emits ALL 7 individual brackets (Acts 1..6 + Mapping),
    //    repeating the full 54-node tree for Acts 4, 5, 6, and Mapping (zero merges, zero drops).
    let passives_json: Vec<String> = low_nodes
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,100]}}"#))
        .collect();
    let ggg_doc = format!(
        r#"{{
  "name": "F2 Low-Node Universal Build",
  "ascendancy": "Ranger1",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [1, 100] }}
  ],
  "inventory_slots": [
    {{ "inventory_id": "Weapon1", "base_type": "Dualstring Bow", "level_interval": [1, 100], "additional_text": "1. Adds # to # Cold Damage (local)" }}
  ]
}}"#,
        passives_json.join(",")
    );
    let ggg_pack =
        import_build(BuildImportInput::GggBuildJson(&ggg_doc)).expect("import F2 .build");
    let ggg_ranges: Vec<(u8, u8)> = ggg_pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        ggg_ranges,
        vec![
            (1, 15),
            (16, 32),
            (33, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 100),
        ]
    );
    let ggg_counts: Vec<(usize, usize)> = ggg_pack
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        ggg_counts,
        vec![
            (18, 0),
            (39, 2),
            (50, 4),
            (50, 4),
            (50, 4),
            (50, 4),
            (50, 4),
        ]
    );
    for (idx, b) in ggg_pack.brackets.iter().enumerate() {
        assert!(locked_single_window(b.min_level, b.max_level).is_some());
        assert!(b.skill_links.iter().any(|s| s.primary_gem == "Ice Shot"));
        assert!(b.gear_priorities.iter().any(|g| {
            g.slot == GearSlot::Weapon && g.recommended_base.as_deref() == Some("Dualstring Bow")
        }));
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("F2 .build bracket {idx} disconnected: {e}"));
    }
    assert_eq!(ggg_pack.brackets[6].act_hint, "Imported GGG · Mapping");

    // 2. Low-node single-tree PoB2 (50m+4a, build_level=45) -> ALSO emits ALL 7 individual brackets
    //    (Acts 1..6 + Mapping Lv 66-100) with zero level gaps, zero merged Acts, and full node repeat!
    let nodes_attr = low_nodes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let pob_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="45" className="Ranger" ascendClassName="Deadeye" />
  <Tree activeSpec="1">
    <Spec title="Act 3 Snapshot" nodes="{nodes_attr}" />
  </Tree>
  <Skills>
    <Skill enabled="true">
      <Gem nameSpec="Ice Shot" enabled="true" />
      <Gem nameSpec="Cold Attunement" enabled="true" />
    </Skill>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">
Rarity: RARE
Frost Bow
Dualstring Bow
--------
Adds 15 to 30 Cold Damage
    </Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1" />
    </ItemSet>
  </Items>
</PathOfBuilding2>"#
    );
    let pob_pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(&pob_xml)))
        .expect("import F4 low-node PoB2");
    let pob_ranges: Vec<(u8, u8)> = pob_pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        pob_ranges,
        vec![
            (1, 15),
            (16, 32),
            (33, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 100),
        ]
    );
    let pob_counts: Vec<(usize, usize)> = pob_pack
        .brackets
        .iter()
        .map(|b| {
            let (m, a) = split_main_and_asc(graph, &b.passive_node_ids);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        pob_counts,
        vec![
            (18, 0),
            (39, 2),
            (50, 4),
            (50, 4),
            (50, 4),
            (50, 4),
            (50, 4),
        ]
    );
    for (idx, b) in pob_pack.brackets.iter().enumerate() {
        assert!(locked_single_window(b.min_level, b.max_level).is_some());
        assert!(b.skill_links.iter().any(|s| s.primary_gem == "Ice Shot"));
        assert!(b.gear_priorities.iter().any(|g| {
            g.slot == GearSlot::Weapon && g.recommended_base.as_deref() == Some("Dualstring Bow")
        }));
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("F4 PoB2 bracket {idx} disconnected: {e}"));
    }
    assert_eq!(pob_pack.brackets[6].act_hint, "Imported PoB2 · Mapping");
    assert_eq!(pob_pack.tree_steps[6].label, "Lv 66-100 (Mapping)");
}

#[test]
fn v031_f3_f5_f6_full_v030_every_bracket_customized_upgrade_preserves_all_edits_and_sw_milestones()
{
    use nem_poe2_core::{LevelBracket, PassiveMilestone};

    let make_v030_bracket =
        |id: &str, min_l: u8, max_l: u8, regex: &str, note: &str| LevelBracket {
            id: id.to_string(),
            min_level: min_l,
            max_level: max_l,
            act_hint: format!("v030 {min_l}-{max_l}"),
            skill_links: Vec::new(),
            spirit_gems: Vec::new(),
            passive_priority: Vec::new(),
            vendor_regex: regex.to_string(),
            weapon_bases: Vec::new(),
            gear_stats: Vec::new(),
            notes: note.to_string(),
            gear_priorities: Vec::new(),
            spirit_gem_entries: Vec::new(),
            passive_node_ids: Vec::new(),
        };

    let mut v030 = CompanionSession::new(PlayerSlot::David);

    // Replace all 3 starter packs with exact v0.3.0 bracket spans where EVERY single bracket
    // carries a unique user-customized vendor_regex and note!
    if let Some(dd) = v030.builds.iter_mut().find(|b| b.id == "ice_shot_deadeye") {
        dd.brackets = vec![
            make_v030_bracket(
                "ice_shot_deadeye_b1",
                1,
                5,
                "dd_b1_rx",
                "DD custom b1 (1-5)",
            ),
            make_v030_bracket(
                "ice_shot_deadeye_b2",
                6,
                14,
                "dd_b2_rx",
                "DD custom b2 (6-14)",
            ),
            make_v030_bracket(
                "ice_shot_deadeye_b3",
                15,
                30,
                "dd_b3_rx",
                "DD custom b3 (15-30)",
            ),
            make_v030_bracket(
                "ice_shot_deadeye_b4",
                31,
                65,
                "dd_b4_rx",
                "DD custom b4 (31-65)",
            ),
            make_v030_bracket(
                "ice_shot_deadeye_b5",
                66,
                89,
                "dd_b5_rx",
                "DD custom b5 (66-89)",
            ),
            make_v030_bracket(
                "ice_shot_deadeye_b6",
                90,
                100,
                "dd_b6_rx",
                "DD custom b6 (90-100)",
            ),
        ];
    }

    if let Some(da) = v030
        .builds
        .iter_mut()
        .find(|b| b.id == "eclipse_blade_assassin")
    {
        da.brackets = vec![
            make_v030_bracket(
                "eclipse_blade_assassin_b1",
                1,
                13,
                "da_b1_rx",
                "DA custom b1 (1-13)",
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b2",
                14,
                29,
                "da_b2_rx",
                "DA custom b2 (14-29)",
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b3",
                30,
                51,
                "da_b3_rx",
                "DA custom b3 (30-51)",
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b4",
                52,
                74,
                "da_b4_rx|shared_term",
                "Shared line\nDA custom b4 (52-74)",
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b5",
                75,
                84,
                "shared_term|da_b5_rx",
                "Shared line\nDA custom b5 (75-84)",
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b6",
                85,
                94,
                "da_b6_rx",
                "DA custom b6 (85-94)",
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b7",
                95,
                100,
                "da_b7_rx",
                "DA custom b7 (95-100)",
            ),
        ];
    }

    if let Some(sw) = v030
        .builds
        .iter_mut()
        .find(|b| b.id == "minion_army_spirit_walker")
    {
        let mut sw_b4 = make_v030_bracket(
            "minion_army_spirit_walker_b4",
            30,
            39,
            "sw_b4_rx",
            "SW custom b4 (30-39)",
        );
        // F5: Tick v0.3.0 Spirit Walker Act 3 milestones 41861 (Trusted Kinship) and
        // 31826 (Long Distance Relationship), PLUS an unmatched real tree node 1448 (Bond of the Cat).
        sw_b4.passive_priority = vec![
            PassiveMilestone {
                id: "sw_p7".to_string(),
                label: "Trusted Kinship".to_string(),
                passive_ids: vec![41861],
                allocated: true,
            },
            PassiveMilestone {
                id: "sw_p8".to_string(),
                label: "Long Distance Relationship".to_string(),
                passive_ids: vec![31826],
                allocated: true,
            },
            PassiveMilestone {
                id: "sw_legacy_cat".to_string(),
                label: "Bond of the Cat".to_string(),
                passive_ids: vec![1448],
                allocated: true,
            },
        ];
        sw.brackets = vec![
            make_v030_bracket(
                "minion_army_spirit_walker_b1",
                1,
                12,
                "sw_b1_rx",
                "SW custom b1 (1-12)",
            ),
            make_v030_bracket(
                "minion_army_spirit_walker_b2",
                13,
                21,
                "sw_b2_rx",
                "SW custom b2 (13-21)",
            ),
            make_v030_bracket(
                "minion_army_spirit_walker_b3",
                22,
                29,
                "sw_b3_rx",
                "SW custom b3 (22-29)",
            ),
            sw_b4,
            make_v030_bracket(
                "minion_army_spirit_walker_b5",
                40,
                59,
                "sw_b5_rx",
                "SW custom b5 (40-59)",
            ),
            make_v030_bracket(
                "minion_army_spirit_walker_b6",
                60,
                84,
                "sw_b6_rx",
                "SW custom b6 (60-84)",
            ),
            make_v030_bracket(
                "minion_army_spirit_walker_b7",
                85,
                89,
                "sw_b7_rx",
                "SW custom b7 (85-89)",
            ),
            make_v030_bracket(
                "minion_army_spirit_walker_b8",
                90,
                100,
                "sw_b8_rx",
                "SW custom b8 (90-100)",
            ),
        ];
    }

    let dir = TempDir::new().expect("tempdir");
    save_session_atomic(dir.path(), &v030).expect("save customized v0.3.0 snapshot");
    let upgraded = load_session(dir.path())
        .expect("load upgraded v0.3.1")
        .expect("session");

    // 1. Deadeye: old b4 (31-65) custom note & regex MUST propagate to ALL FOUR split Acts 3..6!
    let dd = upgraded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    for idx in 3..=6 {
        assert_eq!(dd.brackets[idx].notes, "DD custom b4 (31-65)");
        assert_eq!(dd.brackets[idx].vendor_regex, "dd_b4_rx");
    }
    assert_eq!(dd.brackets[7].notes, "DD custom b5 (66-89)");
    assert_eq!(dd.brackets[8].notes, "DD custom b6 (90-100)");

    // 2. Assassin: old b4 (52-74) and old b5 (75-84) BOTH overlap new b7 (66-84 Mapping · Waystones);
    //    BOTH custom notes (distinct whole notes preserved intact) and BOTH regex terms MUST survive!
    let da = upgraded
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert_eq!(da.brackets[2].notes, "DA custom b3 (30-51)");
    assert_eq!(da.brackets[3].notes, "DA custom b3 (30-51)");
    assert!(da.brackets[4].notes.contains("DA custom b4 (52-74)"));
    assert!(da.brackets[5].notes.contains("DA custom b4 (52-74)"));
    let da_waystones = &da.brackets[6];
    assert_eq!((da_waystones.min_level, da_waystones.max_level), (66, 84));
    assert_eq!(
        da_waystones.notes, "Shared line\nDA custom b4 (52-74)\nShared line\nDA custom b5 (75-84)",
        "F3 + N2: distinct overlapping custom notes must join cleanly with internal lines preserved"
    );
    assert_eq!(
        da_waystones.vendor_regex, "da_b4_rx|shared_term|da_b5_rx",
        "F3: overlapping custom vendor_regex must merge deterministically without overwriting 52-74 with 75-84"
    );

    // 3. Spirit Walker: F3 overlapping custom notes on Act 3 (b4 30-39 + b5 40-59) BOTH survive,
    //    AND F5 ticked milestones 41861 (Trusted Kinship) + 31826 (Long Distance Relationship)
    //    remain allocated on Act 3, while unmatched real node 1448 carries into manual overrides!
    let sw = upgraded
        .builds
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap();
    assert!(sw.brackets[3].notes.contains("SW custom b4 (30-39)"));
    assert!(sw.brackets[3].notes.contains("SW custom b5 (40-59)"));
    assert_eq!(sw.brackets[3].vendor_regex, "sw_b4_rx|sw_b5_rx");
    assert_eq!(sw.brackets[4].notes, "SW custom b5 (40-59)");
    assert_eq!(sw.brackets[5].notes, "SW custom b5 (40-59)");
    assert_eq!(sw.brackets[6].notes, "SW custom b6 (60-84)");
    assert_eq!(sw.brackets[7].notes, "SW custom b6 (60-84)");

    let sw_act3_milestones = &sw.brackets[3].passive_priority;
    assert!(
        sw_act3_milestones
            .iter()
            .any(|m| m.passive_ids.contains(&41861) && m.allocated),
        "F5: Trusted Kinship (41861) checkmark must survive v0.3.0 -> v0.3.1 upgrade"
    );
    assert!(
        sw_act3_milestones
            .iter()
            .any(|m| m.passive_ids.contains(&31826) && m.allocated),
        "F5: Long Distance Relationship (31826) checkmark must survive v0.3.0 -> v0.3.1 upgrade"
    );
    assert!(
        upgraded
            .effective_allocated_passives("minion_army_spirit_walker")
            .contains(&1448),
        "F5: unmatched real tree milestone (1448) must carry cleanly into manual_passive_overrides"
    );
}

#[test]
fn v031_f6_per_act_skills_and_gear_priorities_are_pinned_accurately_across_all_3_starters() {
    // Deadeye: Act 1 Start -> Escape Shot; Act 1 -> Herald of Ice; Act 2 -> Ice Shot + Barrage;
    // Act 3 -> Wind Dancer + Mirage Deadeye (Tier I supports); Act 4 -> Tier II supports;
    // Act 5 -> Tornado Shot + Projected Mirage; Mapping Early -> Hyrri's Ire; Mapping Rakiata's -> Cadiro's Gambit.
    let dd = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    assert!(
        dd.brackets[0]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Escape Shot")
    );
    assert!(
        dd.brackets[1]
            .spirit_gems
            .contains(&"Herald of Ice".to_string())
    );
    assert!(
        dd.brackets[2]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Ice Shot")
    );
    assert!(
        dd.brackets[3]
            .spirit_gems
            .contains(&"Wind Dancer".to_string())
    );
    assert!(
        dd.brackets[3]
            .spirit_gems
            .contains(&"Mirage Deadeye".to_string())
    );
    assert!(
        !dd.brackets[3]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Tornado Shot")
    );
    assert!(dd.brackets[4].skill_links.iter().any(|s| {
        s.primary_gem == "Ice Shot" && s.support_gems.contains(&"Rapid Attacks II".to_string())
    }));
    assert!(
        dd.brackets[5]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Tornado Shot")
    );
    assert!(
        dd.brackets[5]
            .spirit_gems
            .contains(&"Projected Mirage".to_string())
    );
    assert_eq!(
        dd.brackets[7]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::BodyArmour)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Hyrri's Ire")
    );
    assert_eq!(
        dd.brackets[8]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::Offhand)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Cadiro's Gambit")
    );

    // Assassin: Act 1 -> Blade of Night + Jagged Edge; Act 2 -> Bloodstalker; Act 3 -> Grim Bargain;
    // Act 4 -> Crescendo II; Act 5/6 -> Nightmare + Eclipse; Mapping Belmund's -> Belmund's Bane;
    // Mapping Aspirational -> Mageblood.
    let da = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    assert!(
        da.brackets[0]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Blade of Night")
    );
    assert!(
        da.brackets[1]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Bloodstalker")
    );
    assert!(
        da.brackets[2]
            .spirit_gems
            .contains(&"Grim Bargain".to_string())
    );
    assert!(da.brackets[3].skill_links.iter().any(|s| {
        s.primary_gem == "Shadow Assault" && s.support_gems.contains(&"Crescendo II".to_string())
    }));
    assert!(
        da.brackets[4]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Nightmare")
    );
    assert!(
        da.brackets[4]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Eclipse")
    );
    assert_eq!(
        da.brackets[7]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::Offhand)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Belmund's Bane")
    );
    assert_eq!(
        da.brackets[8]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::Belt)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Mageblood")
    );

    // Spirit Walker: Act 1/2 Crossbow -> Crossbow Shot; Act 2 Swap -> Pain Offering + Wild Protector + Enfolding Dawn;
    // Act 3 -> Tame Beast + Wolf Pack; Act 4 -> Hulking Minions; Act 5/6 -> Sniper's Mark + Skeletal Cleric;
    // Mapping Mid CI -> 2x Tame Beast + Tyranny's Grip.
    let sw = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    assert!(
        sw.brackets[0]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Crossbow Shot")
    );
    assert!(
        sw.brackets[1]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Freezing Mark")
    );
    assert!(
        sw.brackets[2]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Pain Offering")
    );
    assert!(
        sw.brackets[2]
            .spirit_gems
            .contains(&"Wild Protector".to_string())
    );
    assert_eq!(
        sw.brackets[2]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::BodyArmour)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Enfolding Dawn")
    );
    assert!(
        sw.brackets[3]
            .spirit_gems
            .contains(&"Tame Beast (Companion)".to_string())
    );
    assert!(
        sw.brackets[3]
            .spirit_gems
            .contains(&"Wolf Pack".to_string())
    );
    assert!(sw.brackets[4].spirit_gem_entries.iter().any(|s| {
        s.name == "Tame Beast (Companion)"
            && s.support_gems.contains(&"Hulking Minions".to_string())
    }));
    assert!(
        sw.brackets[5]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Sniper's Mark")
    );
    assert!(
        sw.brackets[5]
            .spirit_gems
            .contains(&"Skeletal Cleric".to_string())
    );
    assert_eq!(
        sw.brackets[8]
            .spirit_gem_entries
            .iter()
            .filter(|s| s.name == "Tame Beast (Companion)")
            .count(),
        2
    );
}

#[test]
fn v031_n1_six_single_act_ggg_ranges_with_over_88_passives_append_mapping_without_drops() {
    // N1 regression: 6 already-single-Act raw ranges [1,15], [16,32], [33,45], [46,53],
    // [54,60], [61,65] with >88 real main passives MUST cap Act 6 at 88 main / 6 asc
    // and append a synthetic Mapping (66-100) bracket carrying all remaining passives
    // with zero dropped nodes, zero overlaps, and zero gaps.
    let graph = load_embedded_tree().expect("embedded PoE 2 1.0 tree");
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let full_nodes = &deadeye.brackets[7].passive_node_ids;
    let (expected_main, expected_asc) = split_main_and_asc(graph, full_nodes);
    assert!(
        expected_main.len() > 88,
        "fixture needs >88 real main nodes, got {}",
        expected_main.len()
    );
    assert!(
        expected_asc.len() >= 6,
        "fixture needs >=6 real asc nodes, got {}",
        expected_asc.len()
    );

    let passives_json: Vec<String> = full_nodes
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,65]}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "name": "N1 Six Single-Act Over 88 Passives",
  "ascendancy": "Ranger1",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level_interval": [1, 15] }},
    {{ "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [16, 32] }},
    {{ "id": "Metadata/Items/Gems/SkillGemFreezingSalvo", "level_interval": [33, 45] }},
    {{ "id": "Metadata/Items/Gems/SkillGemSnipe", "level_interval": [46, 53] }},
    {{ "id": "Metadata/Items/Gems/SkillGemTornadoShot", "level_interval": [54, 60] }},
    {{ "id": "Metadata/Items/Gems/SkillGemBarrage", "level_interval": [61, 65] }}
  ],
  "inventory_slots": [
    {{ "inventory_id": "Weapon1", "base_type": "Snakewood Shortbow", "level_interval": [61, 65], "additional_text": "1. Adds # to # Cold Damage (local)" }}
  ]
}}"#,
        passives_json.join(",")
    );

    let pack = import_build(BuildImportInput::GggBuildJson(&doc)).expect("import N1 .build");
    let spans: Vec<(u8, u8)> = pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        spans,
        vec![
            (1, 15),
            (16, 32),
            (33, 45),
            (46, 53),
            (54, 60),
            (61, 65),
            (66, 100),
        ],
        "N1: 6 single-Act ranges ending at Lv 65 with >88 passives must append synthetic Mapping (66-100)"
    );
    assert!(
        pack.brackets[6].act_hint.contains("Mapping"),
        "N1: appended Lv 66-100 act_hint must mention Mapping, got {}",
        pack.brackets[6].act_hint
    );
    assert!(
        pack.tree_steps[6].label.contains("Mapping"),
        "N1: appended Lv 66-100 step label must mention Mapping, got {}",
        pack.tree_steps[6].label
    );
    assert!(
        pack.brackets[6]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Barrage"),
        "N1: appended Mapping bracket must inherit Act 6 skills rather than dropping them"
    );

    let counts: Vec<(usize, usize)> = pack
        .tree_steps
        .iter()
        .map(|s| {
            let (m, a) = split_main_and_asc(graph, &s.nodes);
            (m.len(), a.len())
        })
        .collect();
    assert_eq!(
        counts,
        vec![
            (18, 0),
            (39, 2),
            (56, 4),
            (68, 6),
            (79, 6),
            (88, 6),
            (expected_main.len(), expected_asc.len()),
        ],
        "N1: Act 6 must be capped at 88m+6a and Mapping (66-100) must carry all {}m+{}a with zero drops",
        expected_main.len(),
        expected_asc.len()
    );
    let expected_all: HashSet<u32> = full_nodes.iter().copied().collect();
    let final_all: HashSet<u32> = pack.brackets[6].passive_node_ids.iter().copied().collect();
    assert_eq!(
        final_all, expected_all,
        "N1: synthetic Mapping bracket must preserve 100% of input passives with zero drops"
    );
    for (idx, b) in pack.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Ranger", Some("Deadeye"), &b.passive_node_ids)
            .unwrap_or_else(|e| panic!("N1 bracket {idx} disconnected: {e}"));
    }
    for w in pack.brackets.windows(2) {
        assert_eq!(
            w[0].max_level + 1,
            w[1].min_level,
            "N1: imported brackets must be strictly contiguous with zero overlaps or gaps"
        );
    }
}

#[test]
fn v031_n2_n3_single_note_preserved_verbatim_whole_note_dedup_and_regex_overflow_to_notes() {
    use nem_poe2_core::LevelBracket;

    // N2 + N3 regression across real save_session_atomic -> load_session -> refresh_bundled_presets:
    // 1. Single custom note with intentional blank lines, indentation, and repeated lines
    //    must survive upgrade verbatim without mutation.
    // 2. Identical overlapping whole notes deduplicate to one copy while keeping internal
    //    blank/repeated lines untouched.
    // 3. Two overlapping custom vendor_regex strings combining to >250 chars must cap
    //    bracket.vendor_regex at <=250 chars AND preserve all overflow terms inside bracket.notes.
    let make_v030_bracket =
        |id: &str, min_l: u8, max_l: u8, regex: &str, note: &str| LevelBracket {
            id: id.to_string(),
            min_level: min_l,
            max_level: max_l,
            act_hint: format!("v030 {min_l}-{max_l}"),
            skill_links: Vec::new(),
            spirit_gems: Vec::new(),
            passive_priority: Vec::new(),
            vendor_regex: regex.to_string(),
            weapon_bases: Vec::new(),
            gear_stats: Vec::new(),
            notes: note.to_string(),
            gear_priorities: Vec::new(),
            spirit_gem_entries: Vec::new(),
            passive_node_ids: Vec::new(),
        };

    let mut v030 = CompanionSession::new(PlayerSlot::David);

    let verbatim_single_note = "  Keep leading spaces\n\nRepeat line\nRepeat line\n\nTail line  ";
    let dup_whole_note = "Alpha block\n\nAlpha block\nKeep spacing";

    let rx_part_a = "alpha_term_01|alpha_term_02|alpha_term_03|alpha_term_04|alpha_term_05|\
alpha_term_06|alpha_term_07|alpha_term_08|alpha_term_09|alpha_term_10";
    let rx_part_b = "beta_term_01|beta_term_02|beta_term_03|beta_term_04|beta_term_05|\
beta_term_06|beta_term_07|beta_term_08|beta_term_09|beta_term_10";
    assert!(rx_part_a.len() <= 250 && rx_part_b.len() <= 250);
    assert!(rx_part_a.len() + 1 + rx_part_b.len() > 250);

    if let Some(da) = v030
        .builds
        .iter_mut()
        .find(|b| b.id == "eclipse_blade_assassin")
    {
        da.brackets = vec![
            make_v030_bracket(
                "eclipse_blade_assassin_b1",
                1,
                13,
                "single_custom_rx",
                verbatim_single_note,
            ),
            make_v030_bracket("eclipse_blade_assassin_b2", 14, 29, "", ""),
            make_v030_bracket("eclipse_blade_assassin_b3", 30, 51, "", ""),
            // Both b4 (52-74) and b5 (75-84) overlap new b7 (66-84 Mapping · Waystones):
            make_v030_bracket(
                "eclipse_blade_assassin_b4",
                52,
                74,
                rx_part_a,
                dup_whole_note,
            ),
            make_v030_bracket(
                "eclipse_blade_assassin_b5",
                75,
                84,
                rx_part_b,
                dup_whole_note,
            ),
            make_v030_bracket("eclipse_blade_assassin_b6", 85, 94, "", ""),
            make_v030_bracket("eclipse_blade_assassin_b7", 95, 100, "", ""),
        ];
    }

    let dir = TempDir::new().expect("tempdir");
    save_session_atomic(dir.path(), &v030).expect("save v0.3.0 snapshot");
    let upgraded = load_session(dir.path())
        .expect("load upgraded v0.3.1")
        .expect("session");

    let da = upgraded
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();

    // N2 check 1: Single custom note survives verbatim (blank lines, spaces, repeated lines intact).
    assert_eq!(
        da.brackets[0].notes, verbatim_single_note,
        "N2: single custom note must be returned verbatim without mutating blank/repeated lines"
    );

    // N2 check 2 + N3 check: Overlapping b4 + b5 on b7 (66-84):
    let waystones = &da.brackets[6];
    assert_eq!((waystones.min_level, waystones.max_level), (66, 84));
    assert!(
        waystones.vendor_regex.chars().count() <= 250,
        "N3: merged vendor_regex must stay <= 250 chars, got {}",
        waystones.vendor_regex.chars().count()
    );
    assert!(
        waystones.notes.starts_with(dup_whole_note),
        "N2: duplicate overlapping whole notes must dedupe to one verbatim copy, got:\n{}",
        waystones.notes
    );
    assert_eq!(
        waystones.notes.matches(dup_whole_note).count(),
        1,
        "N2: identical whole note should appear once, not twice"
    );
    assert!(
        waystones.notes.contains("Preserved overflow vendor regex:"),
        "N3: overflow vendor_regex terms must be preserved in bracket.notes, got:\n{}",
        waystones.notes
    );
    // Every single term from BOTH rx_part_a and rx_part_b must survive in either vendor_regex or notes!
    for term in rx_part_a.split('|').chain(rx_part_b.split('|')) {
        assert!(
            waystones.vendor_regex.contains(term) || waystones.notes.contains(term),
            "N3: regex term `{term}` was silently dropped during >250-char merge!"
        );
    }
}

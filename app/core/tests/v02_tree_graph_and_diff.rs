use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use nem_poe2_core::{
    BuildPack, BuildSource, EdgeGeometry, EdgeVisualState, LevelBracket, NodeKind, NodeVisualState,
    PassiveTreeStep, TreeConnectivityError, TreeHitIndex, load_embedded_tree, project_step_diff,
    search_nodes,
};

#[test]
fn embedded_tree_graph_exact_counts_symmetry_arcs_and_zero_long_same_ascendancy_edges() {
    let gz_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join("tree_1_0.json.gz");
    let gz_len = std::fs::metadata(&gz_path)
        .expect("tree_1_0.json.gz must exist")
        .len();
    assert!(
        gz_len <= 280 * 1024,
        "tree_1_0.json.gz must be <= 280 KiB (got {gz_len} bytes)"
    );

    let graph = load_embedded_tree().expect("embedded PoE 2 1.0 tree graph loads cleanly");
    assert_eq!(graph.tree_version, "1_0");
    assert_eq!(
        graph.upstream_commit,
        "4565cdc831ca446750b17095cd60c135c72c1a65"
    );
    assert_eq!(
        graph.upstream_sha256,
        "82e948820506c1334fe60ff70646efa47469d547ce5086428bcad1ade91d2e6f"
    );

    // Exact verified V2-F1 & V2-F7 counts.
    assert_eq!(graph.nodes.len(), 5_023);
    assert_eq!(graph.edges.len(), 5_720);
    assert_eq!(graph.ascendancy_internal_ids.len(), 27);

    let cross_asc_count = graph.edges.iter().filter(|e| e.is_cross_ascendancy).count();
    assert_eq!(cross_asc_count, 30);

    // Zero same-ascendancy edges > 3,000 world units (proves 1-based groups[group - 1]).
    let long_same_asc = graph
        .edges
        .iter()
        .filter(|e| !e.is_cross_ascendancy)
        .filter(|e| {
            let a = &graph.nodes[e.a];
            let b = &graph.nodes[e.b];
            (b.x - a.x).hypot(b.y - a.y) > 3_000.0
        })
        .count();
    assert_eq!(
        long_same_asc, 0,
        "same-ascendancy edges must never exceed 3000 world units"
    );

    // Strictly undirected symmetric adjacency.
    for edge in &graph.edges {
        assert!(graph.adjacency[edge.a].contains(&edge.b));
        assert!(graph.adjacency[edge.b].contains(&edge.a));
    }

    // Curved arc count >= 2,000 and explicit i32::MAX straight sentinel edges remain Straight.
    let arc_count = graph
        .edges
        .iter()
        .filter(|e| matches!(e.geometry, EdgeGeometry::Arc { .. }))
        .count();
    assert!(
        arc_count >= 2_000,
        "expected >= 2,000 curved EdgeGeometry::Arc edges (got {arc_count})"
    );

    let imax_edges: Vec<_> = graph.edges.iter().filter(|e| e.orbit == i32::MAX).collect();
    assert!(
        !imax_edges.is_empty(),
        "pinned 1_0 tree must contain forced-straight i32::MAX sentinel edges"
    );
    for edge in imax_edges {
        assert_eq!(
            edge.geometry,
            EdgeGeometry::Straight,
            "i32::MAX sentinel edge must always resolve to EdgeGeometry::Straight"
        );
    }

    // Generic Attribute travel nodes display V2-N7 note.
    let attr_nodes: Vec<_> = graph.nodes.iter().filter(|n| n.is_attribute).collect();
    assert_eq!(attr_nodes.len(), 305);
    for node in attr_nodes {
        assert!(
            node.stats
                .iter()
                .any(|s| s == "+5 to any Attribute (Str / Dex / Int)"),
            "Attribute node {} should display V2-N7 generic attribute note",
            node.skill_id
        );
    }
}

#[test]
fn switchable_overrides_alt_skill_id_and_unique_only_name_fallback() {
    let graph = load_embedded_tree().expect("load tree");

    // Node 4313 is Projectile Damage for Ranger, Attack Damage (alt_skill_id 55896) for Huntress.
    let idx_4313 = graph.index_by_skill_id(4313).expect("node 4313 must exist");
    let idx_alt = graph
        .index_by_skill_id(55896)
        .expect("Huntress alt_skill_id 55896 must resolve to node 4313");
    assert_eq!(idx_4313, idx_alt);

    let (ranger_name, ranger_stats) = graph.effective_node(idx_4313, "Ranger", Some("Deadeye"));
    assert_eq!(ranger_name, "Projectile Damage");
    assert!(!ranger_stats.is_empty());

    let (huntress_name, huntress_stats) =
        graph.effective_node(idx_4313, "Huntress", Some("Spirit Walker"));
    assert_eq!(huntress_name, "Attack Damage");
    assert!(
        huntress_stats.iter().any(|s| s.contains("Attack Damage")),
        "Huntress override stats should mention Attack Damage (got {huntress_stats:?})"
    );

    // Shadow switchable node 4157 has alt_skill_id 40252 (requires base class "Shadow", D5).
    let idx_4157 = graph.index_by_skill_id(4157).expect("node 4157 must exist");
    assert_eq!(graph.index_by_skill_id(40252), Some(idx_4157));
    let (shadow_name, shadow_stats) = graph.effective_node(idx_4157, "Shadow", Some("Assassin"));
    assert_eq!(shadow_name, "Critical Damage");
    assert!(
        shadow_stats
            .iter()
            .any(|s| s.contains("Critical Damage Bonus"))
    );

    // Unique-only name fallback (V2-N6): ambiguous "Evasion" (30 nodes) MUST return None.
    assert!(
        graph.resolve_node(None, None, Some("Evasion")).is_none(),
        "ambiguous name fallback 'Evasion' must return None"
    );

    // String ID resolution works directly for live Client.txt string IDs.
    let proj15 = graph
        .resolve_node(None, Some("projectiles15"), Some("Projectile Damage"))
        .expect("projectiles15 must resolve");
    assert_eq!(proj15.skill_id, 56651);
}

#[test]
fn validate_connected_path_accepts_valid_prefix_and_rejects_disconnected_or_wrong_ascendancy() {
    let graph = load_embedded_tree().expect("load tree");

    // Valid Shadow + Assassin connected path (from Preset-Data-Table b1 + b2 start).
    let valid = [
        44683, 10364, 42857, 7576, 33866, 49220, 36778, 36479, 5162, 10414, 19530,
    ];
    graph
        .validate_connected_path("Shadow", Some("Assassin"), &valid)
        .expect("connected Shadow + Assassin path must pass");

    // Disconnected jump straight to a far node must fail.
    let err = graph
        .validate_connected_path("Shadow", Some("Assassin"), &[44683, 36479])
        .unwrap_err();
    assert!(matches!(
        err,
        TreeConnectivityError::DisconnectedNode {
            skill_id: 36479,
            ..
        }
    ));

    // Wrong ascendancy node (Deadeye start 46990 under Assassin) must fail.
    let err = graph
        .validate_connected_path("Shadow", Some("Assassin"), &[44683, 46990])
        .unwrap_err();
    assert!(matches!(
        err,
        TreeConnectivityError::WrongAscendancy {
            skill_id: 46990,
            ..
        }
    ));
}

#[test]
fn cumulative_step_diff_tracks_previous_new_removed_bfs_order_and_live_halo() {
    let graph = load_embedded_tree().expect("load tree");

    // Step 0: Shadow start + 3 connected nodes (44683 -> 10364 -> 42857 -> 7576)
    // Step 1: Keeps 44683, 10364, 42857; REMOVES 7576 (respec!); ADDS 21336 -> 62984
    //         and also adds 33866 (connected to 42857? Let's check: in Assassin b1,
    //         44683->10364->42857->7576->33866; and 21336->62984 connects off 10364/44683).
    // Verify with real connected Shadow nodes from b1:
    // b1 = [44683, 10364, 42857, 7576, 33866, 49220, 36778, 36479, 21336, 62984]
    let step0_nodes = vec![44683, 10364, 42857, 7576];
    let step1_nodes = vec![44683, 10364, 42857, 21336, 62984];

    let mut ws_map = BTreeMap::new();
    ws_map.insert(1u8, vec![62984]);

    let pack = BuildPack {
        id: "test_respec".to_string(),
        name: "Test Respec".to_string(),
        author: "Test".to_string(),
        source: BuildSource::Pob2ShareCode,
        accepted_class_names: vec!["Shadow".to_string(), "Assassin".to_string()],
        character_name: None,
        brackets: vec![LevelBracket {
            id: "b1".to_string(),
            min_level: 1,
            max_level: 20,
            act_hint: "Act 1".to_string(),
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
            pob2_reference_gear: BTreeMap::new(),
            stage_sections: BTreeMap::new(),
            pob2_spec_ordinal: None,
            pob2_skill_set_id: None,
        }],
        raw_ggg_doc: None,
        source_url: None,
        ascendancy: Some("Assassin".to_string()),
        tree_steps: vec![
            PassiveTreeStep {
                id: "s0".to_string(),
                label: "Step 0".to_string(),
                min_level: Some(1),
                max_level: Some(10),
                nodes: step0_nodes,
                weapon_set_nodes: BTreeMap::new(),
                socketed_jewels: BTreeMap::new(),
                note: None,
            },
            PassiveTreeStep {
                id: "s1".to_string(),
                label: "Step 1 (Respec)".to_string(),
                min_level: Some(11),
                max_level: Some(20),
                nodes: step1_nodes,
                weapon_set_nodes: ws_map,
                socketed_jewels: BTreeMap::new(),
                note: None,
            },
        ],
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

    let mut live = BTreeSet::new();
    live.insert(10364); // PreviousStep + live
    live.insert(21336); // NewThisStep + live

    let diff = project_step_diff(graph, &pack, 1, &live);
    assert_eq!(diff.step_index, 1);
    assert_eq!(diff.step_count, 2);
    assert_eq!(diff.new_count, 2);
    assert_eq!(diff.removed_count, 1);
    // F6: Free class-start node 44683 is excluded from point totals (5 nodes - 1 Start = 4 pts).
    assert_eq!(diff.total_allocated_count, 4);

    let idx_44683 = graph.index_by_skill_id(44683).unwrap();
    let idx_10364 = graph.index_by_skill_id(10364).unwrap();
    let idx_7576 = graph.index_by_skill_id(7576).unwrap();
    let idx_21336 = graph.index_by_skill_id(21336).unwrap();
    let idx_62984 = graph.index_by_skill_id(62984).unwrap();

    assert_eq!(diff.node_states[idx_44683], NodeVisualState::PreviousStep);
    assert_eq!(diff.node_states[idx_10364], NodeVisualState::PreviousStep);
    assert_eq!(diff.node_states[idx_7576], NodeVisualState::RemovedThisStep);

    // BFS order: 21336 is closer to previous_kept than 62984, so 21336 gets order 1 and 62984 gets order 2.
    assert_eq!(
        diff.node_states[idx_21336],
        NodeVisualState::NewThisStep { order: 1 }
    );
    assert_eq!(
        diff.node_states[idx_62984],
        NodeVisualState::NewThisStep { order: 2 }
    );
    let ordered_ids: Vec<u32> = diff.ordered_new_nodes.iter().map(|n| n.skill_id).collect();
    assert_eq!(ordered_ids, vec![21336, 62984]);

    // Orthogonal live_allocated flags + weapon set tags.
    assert!(diff.is_live_allocated[idx_10364]);
    assert!(diff.is_live_allocated[idx_21336]);
    assert!(!diff.is_live_allocated[idx_62984]);
    assert_eq!(diff.node_weapon_sets[idx_62984], Some(1));

    // Edge states distinguish Previous vs NewThisStep.
    assert!(diff.edge_states.contains(&EdgeVisualState::Previous));
    assert!(diff.edge_states.contains(&EdgeVisualState::NewThisStep));
}

#[test]
fn hit_index_matches_brute_force_under_fixed_seed_prng_and_search_ranks_keystones_first() {
    let graph = load_embedded_tree().expect("load tree");
    let index = TreeHitIndex::build(graph);

    // Deterministic Xorshift64* PRNG (zero external crates).
    let mut seed: u64 = 0x5EED_C0DE_2026_1226;
    let mut next_f32 = || -> f32 {
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        let v = seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as f32) / ((1u32 << 24) as f32)
    };

    // Sample 400 queries: half near actual random nodes, half uniform across full bounds.
    let bounds_min_x = graph
        .nodes
        .iter()
        .map(|n| n.x)
        .fold(f32::INFINITY, f32::min);
    let bounds_max_x = graph
        .nodes
        .iter()
        .map(|n| n.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let bounds_min_y = graph
        .nodes
        .iter()
        .map(|n| n.y)
        .fold(f32::INFINITY, f32::min);
    let bounds_max_y = graph
        .nodes
        .iter()
        .map(|n| n.y)
        .fold(f32::NEG_INFINITY, f32::max);

    for i in 0..400 {
        let (qx, qy) = if i < 200 {
            let n = &graph.nodes[(i * 23) % graph.nodes.len()];
            (
                n.x + (next_f32() - 0.5) * 400.0,
                n.y + (next_f32() - 0.5) * 400.0,
            )
        } else {
            (
                bounds_min_x + next_f32() * (bounds_max_x - bounds_min_x),
                bounds_min_y + next_f32() * (bounds_max_y - bounds_min_y),
            )
        };
        let radius = 220.0_f32;
        let max_d2 = radius * radius;

        let brute = graph
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, n)| {
                let d2 = (n.x - qx).powi(2) + (n.y - qy).powi(2);
                (d2 <= max_d2).then_some((idx, d2))
            })
            .min_by(|(i1, d1), (i2, d2)| d1.total_cmp(d2).then_with(|| i1.cmp(i2)))
            .map(|(idx, _)| idx);

        let fast = index.hit_test(graph, [qx, qy], radius);
        assert_eq!(
            fast, brute,
            "TreeHitIndex mismatch at query #{i} ({qx}, {qy})"
        );
    }

    // Search prioritizes Keystones and Notables ahead of Small travel nodes.
    let results = search_nodes(graph, "evasion", 15);
    assert!(!results.is_empty());
    let first_kind = graph.nodes[results[0]].kind;
    assert!(
        matches!(first_kind, NodeKind::Keystone | NodeKind::Notable),
        "search should rank Keystones/Notables first (got {first_kind:?})"
    );
}

#[test]
fn f6_start_nodes_are_excluded_from_bfs_order_badges_and_point_totals() {
    let graph = load_embedded_tree().expect("load tree");
    let huntress = nem_poe2_core::bundled_build_pack_by_id("dj_huntress").expect("dj_huntress");
    let empty_live = BTreeSet::new();

    // Step 0 has 15 real passives and anchors Huntress Start (50459) as PreviousStep (excluded from counts).
    let diff0 = project_step_diff(graph, &huntress, 0, &empty_live);
    let idx_huntress_start = graph.index_by_skill_id(50459).unwrap();
    assert_eq!(graph.nodes[idx_huntress_start].kind, NodeKind::Start);
    assert_eq!(
        diff0.node_states[idx_huntress_start],
        NodeVisualState::PreviousStep
    );
    assert!(
        diff0
            .ordered_new_nodes
            .iter()
            .all(|n| n.kind != NodeKind::Start),
        "free Start nodes must never consume #1..N badges in ordered_new_nodes"
    );
    assert_eq!(diff0.new_count, 18);
    assert_eq!(diff0.total_allocated_count, 18);
    assert_eq!(diff0.ordered_new_nodes[0].order, 1);

    // Step 1 expands Crossbow tree to 28 real passives (+10 new); Start remains excluded.
    let diff1 = project_step_diff(graph, &huntress, 1, &empty_live);
    assert!(
        diff1
            .ordered_new_nodes
            .iter()
            .all(|n| n.kind != NodeKind::Start),
        "free Start must never consume #1 badge in step 1"
    );
    assert!(
        diff1
            .previous_nodes
            .iter()
            .all(|n| n.kind != NodeKind::Start),
        "free Start nodes must not appear in previous_nodes point list"
    );
    assert_eq!(diff1.new_count, 10);
    assert_eq!(diff1.total_allocated_count, 28);

    // Even when a pack explicitly includes Start node ID 50459 and Ascendancy Start 63493 inside
    // passive_node_ids, both free Start nodes are still excluded from point totals and #1..N badges.
    let mut with_explicit_starts = huntress.clone();
    with_explicit_starts.brackets[0]
        .passive_node_ids
        .insert(0, 50459);
    with_explicit_starts.brackets[2]
        .passive_node_ids
        .insert(0, 63493);
    let diff_explicit = project_step_diff(graph, &with_explicit_starts, 0, &empty_live);
    assert_eq!(diff_explicit.total_allocated_count, 18);
    assert_eq!(diff_explicit.new_count, 18);
    let diff_explicit_asc = project_step_diff(graph, &with_explicit_starts, 2, &empty_live);
    assert!(
        diff_explicit_asc
            .ordered_new_nodes
            .iter()
            .all(|n| n.kind != NodeKind::Start)
    );
    assert_eq!(diff_explicit_asc.total_allocated_count, 41);
}

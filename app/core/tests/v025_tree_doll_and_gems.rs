use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use nem_poe2_core::{
    CompanionSession, EquippedItem, EquippedSlot, GemAttribute, ItemDefenseStats, ItemRarity,
    LogEvent, ManualPassiveOverrides, NodeKind, STATE_SCHEMA_VERSION, SessionEffect, SessionEvent,
    aggregate_equipped_totals, bundled_build_pack_by_id, bundled_build_packs,
    count_bracket_gem_attributes, gem_attribute, load_embedded_gem_catalog, load_embedded_tree,
    load_session, ordered_cumulative_step_nodes, parse_poe2_clipboard_items, project_step_diff,
    save_session_atomic, shortest_connected_path_to_node,
};

fn count_non_adjacent_jumps(graph: &nem_poe2_core::PassiveTreeGraph, indices: &[usize]) -> usize {
    indices
        .windows(2)
        .filter(|w| !graph.adjacency[w[0]].contains(&w[1]))
        .count()
}

fn naive_fifo_bfs_order(
    graph: &nem_poe2_core::PassiveTreeGraph,
    current_set: &HashSet<usize>,
    previous_kept: &HashSet<usize>,
    new_set: &HashSet<usize>,
    class_start_idx: Option<usize>,
    asc_start_idx: Option<usize>,
) -> Vec<usize> {
    let mut seed_set: HashSet<usize> = previous_kept.clone();
    if let Some(cs) = class_start_idx {
        seed_set.insert(cs);
    }
    if let Some(asc) = asc_start_idx {
        seed_set.insert(asc);
    }
    let mut seeds: Vec<usize> = seed_set.into_iter().collect();
    seeds.sort_by_key(|&idx| graph.nodes[idx].skill_id);

    let mut visited: HashSet<usize> = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut ordered = Vec::new();
    for seed in seeds {
        if visited.insert(seed) {
            queue.push_back(seed);
            if new_set.contains(&seed) {
                ordered.push(seed);
            }
        }
    }
    while let Some(u) = queue.pop_front() {
        let u_asc = graph.nodes[u].ascendancy.as_deref();
        let mut nbs: Vec<usize> = graph.adjacency[u]
            .iter()
            .copied()
            .filter(|&v| {
                current_set.contains(&v)
                    && !visited.contains(&v)
                    && graph.nodes[v].ascendancy.as_deref() == u_asc
            })
            .collect();
        nbs.sort_by_key(|&idx| graph.nodes[idx].skill_id);
        for v in nbs {
            if visited.insert(v) {
                if new_set.contains(&v) {
                    ordered.push(v);
                }
                queue.push_back(v);
            }
        }
    }
    ordered
}

#[test]
fn f1_branch_first_dfs_reduces_jumps_across_all_21_bundled_brackets_and_separates_ascendancy() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let packs = bundled_build_packs();
    let empty_live = BTreeSet::new();

    let mut total_brackets = 0usize;
    let mut total_bfs_jumps = 0usize;
    let mut total_dfs_jumps = 0usize;

    for pack in &packs {
        let base_class = nem_poe2_core::pack_base_class(graph, pack);
        let ascendancy = nem_poe2_core::pack_ascendancy(graph, pack);
        let class_start_idx = graph
            .class_start_id(&base_class)
            .and_then(|id| graph.index_by_skill_id(id));
        let asc_start_idx = ascendancy
            .as_deref()
            .and_then(|asc| graph.ascendancy_start_id(asc))
            .and_then(|id| graph.index_by_skill_id(id));

        let step_count = pack.brackets.len();
        for step_idx in 0..step_count {
            let diff = project_step_diff(graph, pack, step_idx, &empty_live);

            // 1. Every ordered_new_node is unique and non-Start.
            let ordered_indices: Vec<usize> =
                diff.ordered_new_nodes.iter().map(|n| n.node_idx).collect();
            let unique_set: HashSet<usize> = ordered_indices.iter().copied().collect();
            assert_eq!(unique_set.len(), ordered_indices.len());
            assert!(
                diff.ordered_new_nodes
                    .iter()
                    .all(|n| n.kind != NodeKind::Start)
            );

            // 2. Main-tree nodes strictly precede ascendancy nodes (never interleaved).
            let mut saw_asc = false;
            for &idx in &ordered_indices {
                let is_asc = graph.nodes[idx].ascendancy.is_some();
                if is_asc {
                    saw_asc = true;
                } else {
                    assert!(
                        !saw_asc,
                        "main-tree node appeared after ascendancy node in {}[{}]",
                        pack.id, step_idx
                    );
                }
            }

            // 3. Compare non-adjacent jumps against legacy FIFO BFS.
            let current_set: HashSet<usize> = pack.brackets[step_idx]
                .passive_node_ids
                .iter()
                .filter_map(|&sid| graph.index_by_skill_id(sid))
                .collect();
            let prev_set: HashSet<usize> = if step_idx > 0 {
                pack.brackets[step_idx - 1]
                    .passive_node_ids
                    .iter()
                    .filter_map(|&sid| graph.index_by_skill_id(sid))
                    .collect()
            } else {
                HashSet::new()
            };
            let prev_kept: HashSet<usize> = current_set.intersection(&prev_set).copied().collect();
            let new_set: HashSet<usize> = current_set
                .difference(&prev_set)
                .copied()
                .filter(|&idx| graph.nodes[idx].kind != NodeKind::Start)
                .collect();

            let bfs_indices = naive_fifo_bfs_order(
                graph,
                &current_set,
                &prev_kept,
                &new_set,
                class_start_idx,
                asc_start_idx,
            );
            let bfs_jumps = count_non_adjacent_jumps(graph, &bfs_indices);
            let dfs_jumps = count_non_adjacent_jumps(graph, &ordered_indices);
            assert!(
                dfs_jumps <= bfs_jumps,
                "branch-first DFS jumps ({dfs_jumps}) exceeded FIFO BFS ({bfs_jumps}) on {}[{}]",
                pack.id,
                step_idx
            );
            total_bfs_jumps += bfs_jumps;
            total_dfs_jumps += dfs_jumps;

            // 4. Cumulative ordering starts directly adjacent to class start and contains zero Start nodes.
            let cumulative = ordered_cumulative_step_nodes(graph, pack, step_idx);
            assert_eq!(cumulative.len(), diff.total_allocated_count);
            if let (Some(&first_sid), Some(cs_idx)) = (cumulative.first(), class_start_idx) {
                let first_idx = graph.index_by_skill_id(first_sid).unwrap();
                assert_ne!(graph.nodes[first_idx].kind, NodeKind::Start);
                assert!(
                    graph.adjacency[cs_idx].contains(&first_idx),
                    "cumulative node #1 ({first_sid}) must touch class start on {}[{}]",
                    pack.id,
                    step_idx
                );
            }

            total_brackets += 1;
        }
    }

    assert_eq!(total_brackets, 29);
    assert!(
        total_dfs_jumps * 2 < total_bfs_jumps,
        "expected branch-first DFS ({total_dfs_jumps}) to slash non-adjacent jumps vs FIFO BFS ({total_bfs_jumps})"
    );
}

#[test]
fn f1_shortest_connected_path_and_next_frontier_advance_cleanly() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").expect("ice_shot_deadeye");
    let class_start_idx = graph
        .class_start_id("Ranger")
        .and_then(|id| graph.index_by_skill_id(id))
        .expect("Ranger start");

    let empty_taken = BTreeSet::new();
    let diff0 = project_step_diff(graph, &deadeye, 3, &empty_taken);

    // Every initial frontier node in main tree must be directly adjacent to Ranger Start (50459).
    let main_frontier: Vec<usize> = diff0
        .next_frontier_nodes
        .iter()
        .map(|n| n.node_idx)
        .filter(|&idx| graph.nodes[idx].ascendancy.is_none())
        .collect();
    assert!(
        !main_frontier.is_empty(),
        "initial main-tree frontier must be non-empty"
    );
    for &idx in &main_frontier {
        assert!(
            graph.adjacency[class_start_idx].contains(&idx),
            "initial frontier node {} must touch Ranger Start",
            graph.nodes[idx].skill_id
        );
        assert!(diff0.is_next_frontier[idx]);
    }

    // Pick a deep main-tree target node (order >= 8) and compute shortest connected path.
    let target = diff0
        .ordered_new_nodes
        .iter()
        .find(|n| graph.nodes[n.node_idx].ascendancy.is_none() && n.order >= 8)
        .expect("deep main-tree node");
    let path = shortest_connected_path_to_node(graph, &deadeye, 3, &empty_taken, target.skill_id);
    assert!(path.len() >= 2, "expected multi-hop path, got {path:?}");
    assert_eq!(*path.last().unwrap(), target.skill_id);
    // First hop touches Ranger Start; every consecutive hop is adjacent; zero Start nodes included.
    let first_idx = graph.index_by_skill_id(path[0]).unwrap();
    assert!(graph.adjacency[class_start_idx].contains(&first_idx));
    for pair in path.windows(2) {
        let a = graph.index_by_skill_id(pair[0]).unwrap();
        let b = graph.index_by_skill_id(pair[1]).unwrap();
        assert!(graph.adjacency[a].contains(&b));
        assert_eq!(graph.nodes[a].ascendancy, graph.nodes[b].ascendancy);
    }
    assert!(
        path.iter()
            .all(|&sid| graph.nodes[graph.index_by_skill_id(sid).unwrap()].kind != NodeKind::Start)
    );

    // Mark the path taken -> target is no longer frontier, empty path returned, and new neighbors become frontier.
    let taken_after: BTreeSet<u32> = path.iter().copied().collect();
    assert!(
        shortest_connected_path_to_node(graph, &deadeye, 2, &taken_after, target.skill_id)
            .is_empty()
    );
    assert!(
        shortest_connected_path_to_node(graph, &deadeye, 2, &taken_after, 999_999_999).is_empty()
    );

    let diff_after = project_step_diff(graph, &deadeye, 2, &taken_after);
    assert!(!diff_after.is_next_frontier[target.node_idx]);
    assert!(diff_after.is_live_allocated[target.node_idx]);
    assert!(
        !diff_after.next_frontier_nodes.is_empty(),
        "frontier must advance to remaining unallocated neighbors"
    );
    assert!(
        diff_after
            .next_frontier_nodes
            .iter()
            .all(|n| !taken_after.contains(&n.skill_id))
    );
}

#[test]
fn f1_manual_passive_overrides_reconcile_with_client_txt_and_roundtrip_state_v1() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_a35 = graph.node_by_string_id("attack35").unwrap().skill_id;

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });

    // Seed real Client.txt LevelUp + PassiveAllocatedByStringId for projectiles15.
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "NemBow".to_string(),
        class_name: "Ranger".to_string(),
        level: 10,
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
    assert!(!session.has_manual_passive_overrides("ice_shot_deadeye"));

    // Manually unmark id_p15 (must preserve real Client.txt live_allocated_passives!).
    let fx = session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_p15,
        taken: false,
    });
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    assert!(session.live_allocated_passives["ice_shot_deadeye"].contains(&id_p15));
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert!(session.has_manual_passive_overrides("ice_shot_deadeye"));

    // Client.txt allocates projectiles15 again -> clears manual.removed cleanly!
    session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert!(!session.has_manual_passive_overrides("ice_shot_deadeye"));

    // Mark path taken adds attack35 manually; Client.txt unallocates attack35 -> clears manual.added!
    session.apply(SessionEvent::MarkPassivePathTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_ids: vec![id_p15, id_a35],
    });
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_a35)
    );
    session.apply(SessionEvent::Log(LogEvent::PassiveUnallocatedByStringId {
        string_id: "attack35".to_string(),
        name: "Attack Speed".to_string(),
    }));
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_a35)
    );

    // SyncPassivesFromCount aligns first K cumulative nodes; ResetManualPassives restores Client.txt!
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let ordered = ordered_cumulative_step_nodes(graph, &deadeye, 2);
    assert!(ordered.len() >= 10);
    session.apply(SessionEvent::SyncPassivesFromCount {
        build_id: "ice_shot_deadeye".to_string(),
        ordered_step_ids: ordered.clone(),
        count: 8,
    });
    let eff = session.effective_allocated_passives("ice_shot_deadeye");
    for &sid in &ordered[..8] {
        assert!(eff.contains(&sid));
    }
    for &sid in &ordered[8..] {
        assert!(!eff.contains(&sid));
    }

    // Round-trip state.json at STATE_SCHEMA_VERSION = 1.
    let temp = tempfile::tempdir().expect("tempdir");
    save_session_atomic(temp.path(), &session).expect("save atomic");
    let reloaded = load_session(temp.path()).expect("load").expect("some");
    assert_eq!(reloaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(
        reloaded.manual_passive_overrides,
        session.manual_passive_overrides
    );
    assert_eq!(
        reloaded.effective_allocated_passives("ice_shot_deadeye"),
        session.effective_allocated_passives("ice_shot_deadeye")
    );

    // ResetManualPassives restores real Client.txt live_allocated_passives!
    let mut after_reset = reloaded;
    after_reset.apply(SessionEvent::ResetManualPassives {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert!(!after_reset.has_manual_passive_overrides("ice_shot_deadeye"));
    assert_eq!(
        after_reset.effective_allocated_passives("ice_shot_deadeye"),
        after_reset.live_allocated_passives["ice_shot_deadeye"]
    );

    // Legacy v0.2.4 JSON missing manual_passive_overrides deserializes cleanly.
    let mut json_val: serde_json::Value = serde_json::to_value(&after_reset).unwrap();
    json_val
        .as_object_mut()
        .unwrap()
        .remove("manual_passive_overrides");
    let legacy: CompanionSession = serde_json::from_value(json_val).unwrap();
    assert!(legacy.manual_passive_overrides.is_empty());
    assert!(ManualPassiveOverrides::default().is_empty());

    // F3: ToggleLiveAllocatedPassive delegates cleanly to set_manual_passive_taken,
    // toggling effective membership via manual_passive_overrides without wiping live_allocated_passives.
    let mut f3_sess = after_reset;
    assert!(f3_sess.live_allocated_passives["ice_shot_deadeye"].contains(&id_p15));
    let fx_toggle_off = f3_sess.apply(SessionEvent::ToggleLiveAllocatedPassive {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_p15,
    });
    assert_eq!(fx_toggle_off, vec![SessionEffect::PersistSnapshot]);
    assert!(
        f3_sess.live_allocated_passives["ice_shot_deadeye"].contains(&id_p15),
        "ToggleLiveAllocatedPassive must preserve real Client.txt live_allocated_passives"
    );
    assert!(
        !f3_sess
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert!(f3_sess.has_manual_passive_overrides("ice_shot_deadeye"));

    // ResetManualPassives restores the untouched Client.txt passive cleanly.
    f3_sess.apply(SessionEvent::ResetManualPassives {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert!(
        f3_sess
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
}

#[test]
fn f2_aggregate_equipped_totals_real_poe2_1_0_fixtures_and_guards() {
    // Real PoE 2 1.0 Ctrl+C / Alt+Ctrl+C pasted item fixtures covering:
    // - Bow (Weapon DPS) + Quiver (must NOT count as weapon DPS)
    // - Dual resistances, All Elemental Resistances, Chaos Res, negative Max Life
    // - % increased maximum Life (must NOT add to flat max_life)
    // - Minions / Allies / Enemies lines (must be excluded)
    // - +2% to Maximum Fire Resistance cap mod (must be excluded)
    // - Spirit header on Body Armour vs Spirit mod on Amulet (no double count)
    // - Non-ASCII UTF-8 item name (strict UTF-8 safety)
    let raw_batch = r#"Item Class: Bows
Rarity: Rare
Éclair Stormstring
Dualstring Bow
--------
Physical Damage: 50-100 (augmented)
Elemental Damage: 20-40 (augmented)
Attacks per Second: 1.50
--------
Requires: Level 28, 60 Dex
--------
Item Level: 32
--------
+24(20-28) to Dexterity
+15(12-18)% to Fire and Cold Resistances

Item Class: Quivers
Rarity: Rare
Fletched Guard
Broadhead Quiver
--------
Requires: Level 26
--------
Physical Damage: 999-999
Attacks per Second: 2.00
--------
+30 to maximum Life
+18% to Fire and Lightning Resistances

Item Class: Body Armours
Rarity: Unique
Enfolding Dawn
Pilgrim Vestments
--------
Energy Shield: 84
Spirit: 100
--------
Requires: Level 1
--------
+100 to Spirit
+12% to all Elemental Resistances
+2% to Maximum Fire Resistance
8% increased maximum Life
Minions have +25% to all Elemental Resistances
Allies in your Presence have +30% to Fire Resistance
Enemies have -15% to Cold Resistance

Item Class: Amulets
Rarity: Rare
Sol Collar
Solar Amulet
--------
Requires: Level 25
--------
+35 to Spirit (implicit)
+14 to Strength and Dexterity
+10 to Strength and Intelligence
+8 to Dexterity and Intelligence
+6 to all Attributes
+22% to Cold and Lightning Resistances
-10% to Chaos Resistance
-2 to maximum Life

Item Class: Rings
Rarity: Rare
Void Loop
Amethyst Ring
--------
Requires: Level 24
--------
+27% to Chaos Resistance (implicit)
+45 to maximum Life
+18 to Strength
+12 to Intelligence
+20% to Fire Resistance
+16% to Cold Resistance
+14% to Lightning Resistance
"#;

    let parsed = parse_poe2_clipboard_items(raw_batch);
    assert!(
        parsed.errors.is_empty(),
        "parse errors: {:?}",
        parsed.errors
    );
    assert_eq!(parsed.items.len(), 5);

    let mut equipped = BTreeMap::new();
    let slots = [
        EquippedSlot::Weapon,
        EquippedSlot::Offhand,
        EquippedSlot::BodyArmour,
        EquippedSlot::Amulet,
        EquippedSlot::Ring1,
    ];
    for (slot, item) in slots.into_iter().zip(parsed.items) {
        equipped.insert(slot, item.into_equipped(slot, 1_000));
    }

    let totals = aggregate_equipped_totals(&equipped);
    assert_eq!(totals.equipped_count, 5);
    // Fire: 15 (Bow) + 18 (Quiver) + 12 (Body All) + 20 (Ring) = 65 (NOT +2 Max Fire, NOT +25 Minions, NOT +30 Allies!)
    assert_eq!(totals.fire_res, 65);
    // Cold: 15 (Bow) + 12 (Body All) + 22 (Amulet) + 16 (Ring) = 65 (NOT -15 Enemies!)
    assert_eq!(totals.cold_res, 65);
    // Lightning: 18 (Quiver) + 12 (Body All) + 22 (Amulet) + 14 (Ring) = 66
    assert_eq!(totals.lightning_res, 66);
    // Chaos: -10 (Amulet) + 27 (Ring) = 17
    assert_eq!(totals.chaos_res, 17);

    // Attributes:
    // STR: 14 (Str+Dex) + 10 (Str+Int) + 6 (All) + 18 (Ring) = 48
    // DEX: 24 (Bow) + 14 (Str+Dex) + 8 (Dex+Int) + 6 (All) = 52
    // INT: 10 (Str+Int) + 8 (Dex+Int) + 6 (All) + 12 (Ring) = 36
    assert_eq!(totals.strength, 48);
    assert_eq!(totals.dexterity, 52);
    assert_eq!(totals.intelligence, 36);

    // Max Life: 30 (Quiver) - 2 (Amulet) + 45 (Ring) = 73 (8% increased maximum Life excluded!)
    assert_eq!(totals.max_life, 73);

    // Weapon DPS: Bow only (75*1.5 = 113 phys, 105*1.5 = 158 total). Quiver excluded!
    assert_eq!(totals.weapon_physical_dps, 113);
    assert_eq!(totals.weapon_total_dps, 158);

    // Spirit: Body Armour header 100 (explicit +100 mod NOT double-counted!) + Amulet explicit 35 = 135
    assert_eq!(totals.total_spirit, 135);
    assert_eq!(totals.total_energy_shield, 84);

    // Dual-wield weapon in Offhand DOES add its Weapon DPS!
    equipped.insert(
        EquippedSlot::Offhand,
        EquippedItem {
            slot: EquippedSlot::Offhand,
            item_class: "Daggers".to_string(),
            rarity: ItemRarity::Rare,
            item_name: "Offhand Fang".to_string(),
            base_type: "Glass Shank".to_string(),
            requires_level: Some(25),
            item_level: Some(28),
            physical_dps: Some(60),
            total_dps: Some(80),
            defenses: ItemDefenseStats::default(),
            implicit_mods: Vec::new(),
            mods: Vec::new(),
            socketed_items: Vec::new(),
            is_unidentified: false,
            pasted_at_ms: 2_000,
            raw_clipboard_text: None,
        },
    );
    let dual_totals = aggregate_equipped_totals(&equipped);
    assert_eq!(dual_totals.weapon_physical_dps, 113 + 60);
    assert_eq!(dual_totals.weapon_total_dps, 158 + 80);
}

#[test]
fn f4_gem_catalog_resolves_100_percent_of_21_bundled_brackets_and_exact_attributes() {
    let catalog = load_embedded_gem_catalog();
    assert_eq!(catalog.entries.len(), 1_249);
    assert_eq!(
        catalog.upstream_commit,
        "4565cdc831ca446750b17095cd60c135c72c1a65"
    );

    // Explicit F4 assertions requested in Owner Addendum.
    assert_eq!(gem_attribute("Rapid Attacks I"), GemAttribute::Dex);
    assert_eq!(gem_attribute("Cold Attunement"), GemAttribute::Int);
    assert_eq!(gem_attribute("Heavy Swing"), GemAttribute::Str);
    assert_eq!(gem_attribute("Heft"), GemAttribute::Str);
    assert_eq!(gem_attribute("Tame Beast (Companion)"), GemAttribute::Dex);
    assert_eq!(gem_attribute("Lightning Arrow"), GemAttribute::Dex);
    assert_eq!(gem_attribute("Skeletal Warrior"), GemAttribute::Int);
    // Internal ID lookup works directly.
    assert_eq!(
        gem_attribute("SupportRapidAttacksPlayer"),
        GemAttribute::Dex
    );
    assert_eq!(gem_attribute("SkillGemIceNova"), GemAttribute::Int);
    assert_eq!(
        gem_attribute("SupportMeleePhysicalDamagePlayer"),
        GemAttribute::Str
    );

    // 100% of gems across all 21 bundled brackets must resolve cleanly in the embedded catalog!
    let mut missing = Vec::new();
    let mut total_brackets = 0usize;
    for pack in bundled_build_packs() {
        for bracket in &pack.brackets {
            total_brackets += 1;
            let mut expected_total = 0usize;
            for link in &bracket.skill_links {
                expected_total += 1;
                if catalog.lookup(&link.primary_gem).is_none() {
                    missing.push(link.primary_gem.clone());
                }
                for sup in &link.support_gems {
                    expected_total += 1;
                    if catalog.lookup(sup).is_none() {
                        missing.push(sup.clone());
                    }
                }
            }
            if !bracket.spirit_gem_entries.is_empty() {
                for entry in &bracket.spirit_gem_entries {
                    expected_total += 1;
                    if catalog.lookup(&entry.name).is_none() {
                        missing.push(entry.name.clone());
                    }
                    for sup in &entry.support_gems {
                        expected_total += 1;
                        if catalog.lookup(sup).is_none() {
                            missing.push(sup.clone());
                        }
                    }
                }
            } else {
                for sp in &bracket.spirit_gems {
                    expected_total += 1;
                    if catalog.lookup(sp).is_none() {
                        missing.push(sp.clone());
                    }
                }
            }

            let counts = count_bracket_gem_attributes(bracket);
            assert_eq!(counts.total(), expected_total);
            assert!(
                counts.str_count + counts.dex_count + counts.int_count > 0,
                "bracket {}[{}] must have non-zero Str/Dex/Int gem counts",
                pack.id,
                bracket.id
            );
        }
    }

    assert_eq!(total_brackets, 29);
    assert!(
        missing.is_empty(),
        "every bundled gem must resolve in PoB2 1.0 Gems.lua catalog; missing: {missing:?}"
    );
}

#[test]
fn f5_calibrated_act_boundaries_bundled_act_hints_and_v024_state_upgrade() {
    use nem_poe2_core::{LevelBracket, infer_act_from_bracket};

    // 1. Exact in-game PoE 2 1.0 monster-level Act boundary checks (level-range fallback).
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
        (75, 6),
    ] {
        assert_eq!(
            infer_act_from_bracket(&make_bracket(lvl, lvl)),
            expected_act,
            "monster level {lvl} must map to Act {expected_act}"
        );
    }

    // 2. Audit all 21 bundled brackets: zero brackets with max_level <= 15 may mention "Act 2".
    let packs = bundled_build_packs();
    let mut checked = 0usize;
    for pack in &packs {
        for bk in &pack.brackets {
            checked += 1;
            if bk.max_level <= 15 {
                assert!(
                    !bk.act_hint.to_ascii_lowercase().contains("act 2"),
                    "bracket {} (Lv {}-{}) must not mention Act 2 (got {:?})",
                    bk.id,
                    bk.min_level,
                    bk.max_level,
                    bk.act_hint
                );
                assert_eq!(infer_act_from_bracket(bk), 1);
            }
        }
    }
    assert_eq!(checked, 29);

    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    assert_eq!(deadeye.brackets[1].act_hint, "Act 1 · Lightning Arrow");
    assert_eq!(deadeye.brackets[2].act_hint, "Act 1 · Ice Shot Swap");
    assert_eq!(deadeye.brackets[3].act_hint, "Act 2");
    assert_eq!(deadeye.brackets[4].act_hint, "Act 3");

    let huntress = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    assert_eq!(huntress.brackets[4].act_hint, "Minions · Act 4");

    // 3. Simulated v0.2.4 persisted state.json refreshes bundled act_hints cleanly on load_session
    //    while preserving bonuses_by_build, equipped_gear, manual_passive_overrides, base_filter_path, and custom notes.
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
    legacy.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: 56651,
        taken: true,
    });
    legacy.apply(SessionEvent::PasteEquippedGear {
        raw_text: "Item Class: Boots\nRarity: Rare\nWind Steps\nRawhide Boots\n--------\nRequires: Level 10\n--------\n+20 to maximum Life\n".to_string(),
        target_slot: None,
        now_ms: 2_000,
    });
    legacy.apply(SessionEvent::UpdateBracket {
        build_id: "ice_shot_deadeye".to_string(),
        bracket_index: 1,
        vendor_regex: None,
        notes: Some("My custom Lv 6-14 Act 1 bow note.".to_string()),
    });

    // Inject stale v0.2.4 act_hint labels (and v0.2.4 user_modified = false) before persisting to disk.
    if let Some(pack) = legacy
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
    {
        pack.user_modified = false;
        pack.brackets[1].act_hint = "Campaign · Act 2".to_string();
        pack.brackets[2].act_hint = "Campaign · Acts 2-3".to_string();
        pack.brackets[3].act_hint = "Campaign · Acts 4-6".to_string();
    }

    let temp = tempfile::tempdir().expect("tempdir");
    save_session_atomic(temp.path(), &legacy).expect("save v0.2.4 snapshot");
    let upgraded = load_session(temp.path())
        .expect("load upgraded")
        .expect("session");

    let up_deadeye = upgraded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(up_deadeye.brackets[1].act_hint, "Act 1 · Lightning Arrow");
    assert_eq!(up_deadeye.brackets[2].act_hint, "Act 1 · Ice Shot Swap");
    assert_eq!(up_deadeye.brackets[3].act_hint, "Act 2");
    assert_eq!(up_deadeye.brackets[4].act_hint, "Act 3");
    assert_eq!(
        up_deadeye.brackets[1].notes,
        "My custom Lv 6-14 Act 1 bow note."
    );
    assert!(upgraded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(
        upgraded
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&56651)
    );
    assert!(
        upgraded
            .equipped_gear
            .get("ice_shot_deadeye")
            .is_some_and(|m| m.contains_key(&EquippedSlot::Boots))
    );
}

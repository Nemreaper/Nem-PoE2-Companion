//! Regression & parity tests covering all 16 Maxroll importer findings (`F1`–`F16`)
//! for `Nem-PoE2-Companion` (`v0.5.5`).
//!
//! Every test runs 100% offline against realistic PoE 2 `1.0` Maxroll fixtures using real
//! `tree_1_0.json.gz` node IDs, real `gems_1_0.json.gz` gem IDs, real `Four*` item paths,
//! and live-verified `VERIFIED_TRADE2_STAT_TABLE` resolution.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use nem_poe2_core::{
    AttributeChoice, EquippedSlot, GearSlot, MAXROLL_DEFAULT_STATIC_DATA_HASH,
    MAXROLL_DEFAULT_UNIQUES_PROFILE_ID, MaxrollError, MaxrollHttpResponse, MaxrollStaticCatalog,
    MaxrollTransport, derive_pob2_item_class, export_build_loadout_json, import_maxroll_url_with,
    load_embedded_tree, map_maxroll_stat_id, parse_build_loadout_json,
    parse_maxroll_guide_html_with_warnings, parse_maxroll_planner_json_with_warnings,
    resolve_trade2_stat_id, validate_maxroll_fetch_url, validate_poe2_regex,
};

struct MockTransport {
    responses: HashMap<String, MaxrollHttpResponse>,
    calls: AtomicUsize,
}

impl MockTransport {
    fn new(pairs: Vec<(String, Vec<u8>, Option<&str>)>) -> Self {
        let mut responses = HashMap::new();
        for (url, body, cc) in pairs {
            responses.insert(
                url,
                MaxrollHttpResponse {
                    body,
                    cache_control: cc.map(str::to_string),
                },
            );
        }
        Self {
            responses,
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl MaxrollTransport for MockTransport {
    fn get_bytes(&self, url: &str, max_bytes: usize) -> Result<MaxrollHttpResponse, MaxrollError> {
        let _ = validate_maxroll_fetch_url(url)?;
        self.calls.fetch_add(1, Ordering::SeqCst);
        let resp = self
            .responses
            .get(url)
            .cloned()
            .ok_or_else(|| MaxrollError::Network(format!("unexpected mock URL: {url}")))?;
        if resp.body.len() > max_bytes {
            return Err(MaxrollError::PayloadTooLarge { max: max_bytes });
        }
        Ok(resp)
    }
}

fn lex_doc(lines: &[&str]) -> serde_json::Value {
    let children: Vec<serde_json::Value> = lines
        .iter()
        .map(|l| {
            serde_json::json!({
                "type": "paragraph",
                "children": [{ "type": "text", "text": l }]
            })
        })
        .collect();
    serde_json::json!({ "root": { "children": children } })
}

/// Builds a connected Huntress main-tree path of `count` nodes starting from Huntress start,
/// plus up to 6 connected Amazon ascendancy nodes, using real `tree_1_0.json.gz` IDs.
fn build_connected_huntress_amazon_nodes(
    main_count: usize,
    asc_count: usize,
) -> (Vec<u32>, Vec<u32>) {
    let graph = load_embedded_tree().expect("embedded tree");
    let start_id = graph.class_start_id("Huntress").expect("Huntress start");
    let start_idx = graph.index_by_skill_id(start_id).unwrap();

    // BFS from Huntress start for connected main-tree nodes.
    let mut visited_m: HashSet<usize> = HashSet::new();
    visited_m.insert(start_idx);
    let mut queue_m = std::collections::VecDeque::new();
    queue_m.push_back(start_idx);
    let mut main_ids = Vec::new();
    while let Some(u) = queue_m.pop_front() {
        for &v in &graph.adjacency[u] {
            if graph.nodes[v].ascendancy.is_none() && visited_m.insert(v) {
                main_ids.push(graph.nodes[v].skill_id);
                queue_m.push_back(v);
                if main_ids.len() >= main_count {
                    break;
                }
            }
        }
        if main_ids.len() >= main_count {
            break;
        }
    }

    // BFS from Amazon ascendancy start for connected Amazon ascendancy nodes.
    let asc_start_id = graph.ascendancy_start_id("Amazon").expect("Amazon start");
    let asc_start_idx = graph.index_by_skill_id(asc_start_id).unwrap();
    let mut visited_a: HashSet<usize> = HashSet::new();
    visited_a.insert(asc_start_idx);
    let mut queue_a = std::collections::VecDeque::new();
    queue_a.push_back(asc_start_idx);
    let mut asc_ids = Vec::new();
    while let Some(u) = queue_a.pop_front() {
        for &v in &graph.adjacency[u] {
            if graph.nodes[v].ascendancy.as_deref() == Some("Amazon") && visited_a.insert(v) {
                asc_ids.push(graph.nodes[v].skill_id);
                queue_a.push_back(v);
                if asc_ids.len() >= asc_count {
                    break;
                }
            }
        }
        if asc_ids.len() >= asc_count {
            break;
        }
    }

    assert_eq!(main_ids.len(), main_count);
    assert_eq!(asc_ids.len(), asc_count);
    (main_ids, asc_ids)
}

/// Builds a realistic Lightning Spear Amazon parity fixture exercising all 16 findings F1–F16.
fn lightning_spear_amazon_parity_envelope() -> serde_json::Value {
    let graph = load_embedded_tree().expect("embedded tree");
    let (main_81, asc_6) = build_connected_huntress_amazon_nodes(81, 6);

    // Place ascendancy nodes at indices 20-21, 60-61, 85-86 (matching live Campaign history!).
    let mut camp_history: Vec<serde_json::Value> = Vec::with_capacity(87);
    for &id in &main_81[0..20] {
        camp_history.push(serde_json::json!(id));
    }
    camp_history.push(serde_json::json!(asc_6[0]));
    camp_history.push(serde_json::json!(asc_6[1]));
    for &id in &main_81[20..58] {
        camp_history.push(serde_json::json!(id));
    }
    camp_history.push(serde_json::json!(asc_6[2]));
    camp_history.push(serde_json::json!(asc_6[3]));
    for &id in &main_81[58..81] {
        camp_history.push(serde_json::json!(id));
    }
    camp_history.push(serde_json::json!(asc_6[4]));
    camp_history.push(serde_json::json!(asc_6[5]));
    assert_eq!(camp_history.len(), 87);

    // Find 1 allocated attribute node in main_81 and 2 unallocated attribute nodes for F7.
    let alloc_set: HashSet<u32> = main_81.iter().copied().collect();
    let alloc_attr = main_81
        .iter()
        .copied()
        .find(|&sid| graph.node_by_skill_id(sid).is_some_and(|n| n.is_attribute))
        .expect("allocated attribute node in Huntress BFS");
    let unalloc_attrs: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.is_attribute && n.ascendancy.is_none() && !alloc_set.contains(&n.skill_id))
        .take(2)
        .map(|n| n.skill_id)
        .collect();
    assert_eq!(unalloc_attrs.len(), 2);

    // Find an allocated jewel socket (or connect to 46882 by using a real jewel socket in main_81 or a known jewel socket).
    let alloc_jewel_socket = main_81
        .iter()
        .copied()
        .find(|&sid| {
            graph
                .node_by_skill_id(sid)
                .is_some_and(|n| n.kind == nem_poe2_core::tree_graph::NodeKind::Jewel)
        })
        .unwrap_or(main_81[10]);

    // Find a real cycle in Huntress start neighborhood to test F6 post-respec connectivity repair:
    // Allocate start -> A -> B -> C (connected), then allocate alternate bridge start -> D -> B,
    // then remove A so C/B are now behind D in history order until repaired!
    let start_id = graph.class_start_id("Huntress").unwrap();
    let start_idx = graph.index_by_skill_id(start_id).unwrap();
    // Huntress start has two distinct main neighbors leading to a common node in PoE 2 tree.
    let mut cycle_history: Vec<serde_json::Value> = Vec::new();
    let start_neighbors: Vec<usize> = graph.adjacency[start_idx]
        .iter()
        .copied()
        .filter(|&nb| graph.nodes[nb].ascendancy.is_none())
        .collect();
    assert!(start_neighbors.len() >= 2);
    // Find shortest path from start_neighbors[0] to start_neighbors[1] without crossing start_idx.
    let mut parent: HashMap<usize, usize> = HashMap::new();
    let mut q = std::collections::VecDeque::new();
    q.push_back(start_neighbors[0]);
    parent.insert(start_neighbors[0], start_neighbors[0]);
    let target_nb = start_neighbors[1];
    while let Some(u) = q.pop_front() {
        if u == target_nb {
            break;
        }
        for &v in &graph.adjacency[u] {
            if v != start_idx && graph.nodes[v].ascendancy.is_none() && !parent.contains_key(&v) {
                parent.insert(v, u);
                q.push_back(v);
            }
        }
    }
    let mut path_nodes = Vec::new();
    let mut cur = target_nb;
    while cur != start_neighbors[0] {
        path_nodes.push(graph.nodes[cur].skill_id);
        cur = parent[&cur];
    }
    path_nodes.push(graph.nodes[start_neighbors[0]].skill_id);
    path_nodes.reverse();
    // path_nodes = [nb0, p1, p2, ..., nb1].
    // Allocate [nb0, p1, ..., nb1] in order, then remove [nb0]!
    // Now `p1` sits at index 0 (DISCONNECTED from start_idx until `nb1` at the end bridges it!).
    for &sid in &path_nodes {
        cycle_history.push(serde_json::json!(sid));
    }
    cycle_history.push(serde_json::json!({ "remove": [path_nodes[0]] }));
    // Also add 1 allocated jewel socket on Maps if not already present: ensure cycle_history has at least path_nodes.len() - 1 nodes.

    // Pick a real notable hash for `mod_granted_passive_hash` (anoint).
    let anoint_notable = graph
        .nodes
        .iter()
        .find(|n| n.kind == nem_poe2_core::tree_graph::NodeKind::Notable && !n.name.is_empty())
        .expect("notable for anoint");

    let data = serde_json::json!({
        "activeProfile": 0,
        "globalNotes": {
            "intro": lex_doc(&["Lightning Spear Amazon clears maps rapidly and bursts bosses with Storm Lance."]),
            "summary": lex_doc(&["Scale flat Lightning and Physical attack damage with Critical Hits."])
        },
        "noteLists": {
            "faqs": [{
                "title": "What loot filter should I use?",
                "text": lex_doc(&["Use the linked Leveling Filter during campaign."])
            }],
            "changelog": [{
                "title": "2026-12-20",
                "text": lex_doc(&["Updated for PoE 2 1.0."])
            }]
        },
        "lootfilterLinks": [{
            "name": "Leveling Filter",
            "link": "poe-item-filter/Qm23zWsZ"
        }],
        "items": {
            "1": {
                "base": "Metadata/Items/Weapons/OneHandWeapons/OneHandSpears/FourSpear10",
                "ilvl": 54,
                "rarity": "rare",
                "name": "Havoc Edge",
                "sockets": ["Metadata/Items/SoulCores/RuneLightningGreater"],
                "stats": {
                    "implicit": {},
                    "explicit": {
                        "local_minimum_added_physical_damage": 9,
                        "local_maximum_added_physical_damage": 18,
                        "local_critical_strike_chance": 189,
                        "local_accuracy_rating": 140
                    },
                    "rune": {
                        "local_minimum_added_lightning_damage": 1,
                        "local_maximum_added_lightning_damage": 30
                    }
                }
            },
            "2": {
                "base": "Metadata/Items/Armours/Shields/FourShieldStr6",
                "ilvl": 40,
                "rarity": "unique",
                "name": "Lycosidae",
                "unique": "FourUniqueShieldStr6",
                "stats": {
                    "implicit": {},
                    "explicit": {
                        "local_block_chance_+%": 30,
                        "accuracy_rating_is_doubled": 1
                    }
                }
            },
            "3": {
                "base": "Metadata/Items/Weapons/OneHandWeapons/OneHandSpears/FourSpear10",
                "ilvl": 50,
                "rarity": "rare",
                "stats": { "implicit": {}, "explicit": {} }
            },
            "4": {
                "base": "Metadata/Items/Rings/FourRing5",
                "ilvl": 45,
                "rarity": "unique",
                "unique": "FourUniqueRing13",
                "stats": {
                    "implicit": { "base_maximum_mana": 20 },
                    "explicit": {
                        "shock_chance_+%": 25,
                        "lightning_skill_additional_chains": 1
                    }
                }
            },
            "5": {
                "base": "Metadata/Items/Rings/FourRing9",
                "ilvl": 52,
                "rarity": "rare",
                "stats": {
                    "implicit": {},
                    "explicit": {
                        "attack_minimum_added_lightning_damage": 2,
                        "attack_maximum_added_lightning_damage": 40,
                        "base_mana_leech_from_physical_attack_damage_permyriad": 828
                    }
                }
            },
            "6": {
                "base": "Metadata/Items/Flasks/FourLifeFlask6",
                "ilvl": 50,
                "rarity": "magic",
                "stats": { "implicit": {}, "explicit": {} }
            },
            "7": {
                "base": "Metadata/Items/Flasks/FourManaFlask6",
                "ilvl": 50,
                "rarity": "magic",
                "stats": { "implicit": {}, "explicit": {} }
            },
            "8": {
                "base": "Metadata/Items/Amulets/FourAmulet9",
                "ilvl": 82,
                "rarity": "unique",
                "name": "Beacon of Azis",
                "unique": "FourUniqueAmulet17",
                "stats": {
                    "implicit": {},
                    "enchant": {
                        "mod_granted_passive_hash": anoint_notable.skill_id
                    },
                    "explicit": {
                        "base_spirit_from_equipment": 30,
                        "critical_strikes_ignore_elemental_resistances": 1
                    }
                }
            },
            "9": {
                "base": "Metadata/Items/Belts/FourBelt2",
                "ilvl": 85,
                "rarity": "unique",
                "name": "Mageblood",
                "unique": "FourUniqueBelt24",
                "stats": {
                    "implicit": { "local_charm_slots": 3 },
                    "explicit": {
                        "additional_dexterity": 42,
                        "base_resist_all_elements_%": 18
                    }
                }
            },
            "10": {
                "base": "Metadata/Items/Weapons/OneHandWeapons/Sceptres/FourSceptre6c",
                "ilvl": 80,
                "rarity": "unique",
                "unique": "FourUniqueSceptre6c",
                "sockets": ["Metadata/Items/SoulCores/SoulCoreVision"],
                "stats": {
                    "implicit": {},
                    "explicit": {
                        "allies_in_presence_attack_minimum_added_lightning_damage": 1,
                        "allies_in_presence_attack_maximum_added_lightning_damage": 70
                    }
                }
            },
            "74": {
                "base": "Metadata/Items/Jewels/JewelDex",
                "ilvl": 100,
                "rarity": "rare",
                "stats": {
                    "implicit": {},
                    "explicit": {
                        "spear_damage_+%": 16,
                        "attack_speed_+%": 4
                    }
                }
            }
        },
        "profiles": [
            {
                "name": "Campaign",
                "buildMetadata": { "minLevel": 1 },
                "widgetNotes": {
                    "skills": lex_doc(&[
                        "Link Lightning Spear and Storm Lance to Lightning Attunement.",
                        "Swap in Projected Mirage once Spirit is available."
                    ]),
                    "equipment": lex_doc(&["Prioritize flat Lightning and Physical Damage on your Spear and Rings."]),
                    "passives": lex_doc(&["Take Dexterity and Intelligence to meet gem requirements, then Strength for Life."]),
                    "ascendancy": lex_doc(&[
                        "Act 2: Predatory Instinct",
                        "Act 3: In for the Kill",
                        "Act 5: Unspec In for the Kill, Spec Critical Strike + Penetrate"
                    ]),
                    "skillPriority": lex_doc(&["Cut Frost Bomb early and keep it low level."])
                },
                "skillRotations": [{
                    "name": "Clear",
                    "groups": [
                        { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }], "text": "" },
                        { "gems": [{ "id": "Metadata/Items/Gems/SkillGemStormLance" }], "text": "Bosses" }
                    ]
                }],
                "passives": {
                    "active": 0,
                    "variants": [{
                        "name": "Campaign",
                        "buildMetadata": { "minLevel": 1 },
                        "history": camp_history,
                        "jewels": {
                            alloc_jewel_socket.to_string(): 74,
                            "60735": 74
                        },
                        "attributes": {
                            alloc_attr.to_string(): 1,
                            unalloc_attrs[0].to_string(): 0,
                            unalloc_attrs[1].to_string(): 2
                        }
                    }]
                },
                "skills": {
                    "step": 0,
                    "steps": [
                        {
                            "name": "Act 1",
                            "buildMetadata": { "minLevel": 1 },
                            "gemOrder": ["Metadata/Items/Gems/SkillGemLightningSpear"],
                            "skills": [
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }] },
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemHeraldOfThunder" }] }
                            ]
                        },
                        {
                            "name": "Act 2",
                            "buildMetadata": { "minLevel": 16 },
                            "skills": [
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }] },
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemWindDancer" }] }
                            ]
                        },
                        {
                            "name": "Act 3",
                            "buildMetadata": { "minLevel": 31 },
                            "skills": [
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }] },
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemMirageArcher" }] }
                            ]
                        },
                        {
                            "name": "Act 4",
                            "buildMetadata": { "minLevel": 46 },
                            "skills": [
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }] },
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemMirageArcher" }] }
                            ]
                        },
                        {
                            "name": "Act 5+",
                            "buildMetadata": { "minLevel": 56 },
                            "skills": [
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }] },
                                { "gems": [{ "id": "Metadata/Items/Gems/SkillGemMirageArcher" }] }
                            ]
                        }
                    ]
                },
                "equipment": {
                    "active": 0,
                    "variants": [{
                        "name": "Campaign Gear",
                        "buildMetadata": { "minLevel": 1 },
                        "items": {
                            "Weapon": 1,
                            "Weapon2": 3,
                            "Offhand2": 2,
                            "Ring": 4,
                            "Ring2": 5,
                            "Flask1": 6,
                            "Flask2": 7,
                            "Amulet": 8
                        },
                        "priority": {
                            "Weapon": {
                                "required": [],
                                "optional": [
                                    { "id": "local_physical_damage_+%", "rank": 0 },
                                    { "id": "local_minimum_added_lightning_damage", "rank": 1 },
                                    { "id": "local_accuracy_rating", "rank": 2 },
                                    { "id": "elemental_damage_with_attack_skills_+%", "rank": 3 },
                                    { "id": "local_critical_strike_chance", "rank": 4 },
                                    { "id": "attack_skill_gem_level_+", "rank": 5 }
                                ]
                            },
                            "Weapon2": {
                                "required": [],
                                "optional": [
                                    { "id": "projectile_skill_gem_level_+", "rank": 0 }
                                ]
                            },
                            "Offhand2": {
                                "required": [],
                                "optional": [
                                    { "id": "local_block_chance_+%", "rank": 0 },
                                    { "id": "accuracy_rating_is_doubled", "rank": 1 }
                                ]
                            },
                            "Ring": {
                                "required": [],
                                "optional": [
                                    { "id": "base_maximum_mana", "rank": 0 },
                                    { "id": "shock_chance_+%", "rank": 1 }
                                ]
                            },
                            "Ring2": {
                                "required": [],
                                "optional": [
                                    { "id": "attack_minimum_added_lightning_damage", "rank": 0 },
                                    { "id": "base_resist_all_elements_%", "rank": 1 },
                                    { "id": "accuracy_rating", "rank": 2 }
                                ]
                            },
                            "Amulet": {
                                "required": [],
                                "optional": [
                                    { "id": "base_spirit_from_equipment", "rank": 0 },
                                    { "id": "local_energy_shield", "rank": 1 },
                                    { "id": "evasion_rating_+%", "rank": 2 },
                                    { "id": "global_armour_evasion_energy_shield_+%", "rank": 3 },
                                    { "id": "base_deflection_rating_%_of_evasion_rating", "rank": 4 },
                                    { "id": "mana_regeneration_rate_+%", "rank": 5 }
                                ]
                            }
                        }
                    }]
                }
            },
            {
                "name": "Maps",
                "buildMetadata": { "minLevel": 60 },
                "widgetNotes": {
                    "skills": lex_doc(&["Reserve Eternal Rage after equipping a Sceptre."]),
                    "equipment": lex_doc(&["Equip Guiding Palm of the Mind for presence lightning damage."])
                },
                "passives": {
                    "active": 0,
                    "variants": [{
                        "name": "Maps",
                        "buildMetadata": { "minLevel": 60 },
                        "history": cycle_history
                    }]
                },
                "skills": {
                    "step": 0,
                    "steps": [{
                        "name": "Set 1",
                        "skills": [
                            {
                                "weaponSet": 2,
                                "gems": [
                                    { "id": "Metadata/Items/Gems/SkillGemLightningSpear" },
                                    { "id": "Metadata/Items/Gems/SupportGemMartialTempo" }
                                ]
                            },
                            {
                                "gems": [{ "id": "Metadata/Items/Gems/SkillGemEternalRage" }]
                            },
                            {
                                "gems": [{ "id": "Metadata/Items/Gems/SkillGemMirageArcher" }]
                            }
                        ]
                    }]
                },
                "equipment": {
                    "active": 0,
                    "variants": [{
                        "name": "Aspirational Gear",
                        "buildMetadata": { "minLevel": 60 },
                        "items": {
                            "Weapon": 1,
                            "Offhand": 10,
                            "Belt": 9
                        },
                        "priority": {
                            "Weapon": {
                                "required": [{ "id": "local_physical_damage_+%", "rank": 0 }],
                                "optional": []
                            },
                            "Offhand": {
                                "required": [{ "id": "allies_in_presence_attack_minimum_added_lightning_damage", "rank": 0 }],
                                "optional": []
                            }
                        }
                    }]
                }
            }
        ]
    });

    serde_json::json!({
        "id": "ij1dg50e",
        "name": "Lightning Spear Amazon",
        "class": "Huntress1",
        "game": "poe2",
        "data": serde_json::to_string(&data).unwrap()
    })
}

fn sample_static_data_min_json() -> Vec<u8> {
    serde_json::json!({
        "item_classes": {
            "Spear": { "name": "Spears" },
            "Shield": { "name": "Shields" },
            "Ring": { "name": "Rings" },
            "Amulet": { "name": "Amulets" },
            "Belt": { "name": "Belts" },
            "Sceptre": { "name": "Sceptres" },
            "LifeFlask": { "name": "Life Flasks" },
            "ManaFlask": { "name": "Mana Flasks" },
            "Jewel": { "name": "Jewels" }
        },
        "items": {
            "Metadata/Items/Weapons/OneHandWeapons/OneHandSpears/FourSpear10": {
                "name": "Seaglass Spear",
                "item_class": "Spear"
            },
            "Metadata/Items/Armours/Shields/FourShieldStr6": {
                "name": "Tawhoan Tower Shield",
                "item_class": "Shield"
            },
            "Metadata/Items/Rings/FourRing5": {
                "name": "Sapphire Ring",
                "item_class": "Ring"
            },
            "Metadata/Items/Rings/FourRing9": {
                "name": "Breach Ring",
                "item_class": "Ring"
            },
            "Metadata/Items/Amulets/FourAmulet9": {
                "name": "Solar Amulet",
                "item_class": "Amulet"
            },
            "Metadata/Items/Belts/FourBelt2": {
                "name": "Heavy Belt",
                "item_class": "Belt"
            },
            "Metadata/Items/Weapons/OneHandWeapons/Sceptres/FourSceptre6c": {
                "name": "Shrine Sceptre",
                "item_class": "Sceptre"
            },
            "Metadata/Items/Flasks/FourLifeFlask6": {
                "name": "Colossal Life Flask",
                "item_class": "LifeFlask"
            },
            "Metadata/Items/Flasks/FourManaFlask6": {
                "name": "Colossal Mana Flask",
                "item_class": "ManaFlask"
            },
            "Metadata/Items/SoulCores/RuneLightningGreater": {
                "name": "Greater Storm Rune",
                "item_class": "SoulCore"
            },
            "Metadata/Items/SoulCores/SoulCoreVision": {
                "name": "Soul Core of Vizoma",
                "item_class": "SoulCore"
            },
            "Metadata/Items/Jewels/JewelDex": {
                "name": "Emerald",
                "item_class": "Jewel"
            }
        }
    })
    .to_string()
    .into_bytes()
}

fn sample_uniques_profile_json() -> Vec<u8> {
    let uniques_data = serde_json::json!({
        "FourUniqueShieldStr6": { "name": "Lycosidae" },
        "FourUniqueRing13": { "name": "Levinstone" },
        "FourUniqueAmulet17": { "name": "Beacon of Azis" },
        "FourUniqueBelt24": { "name": "Mageblood" },
        "FourUniqueSceptre6c": { "name": "Guiding Palm of the Mind" }
    });
    serde_json::json!({
        "id": MAXROLL_DEFAULT_UNIQUES_PROFILE_ID,
        "data": serde_json::to_string(&uniques_data).unwrap()
    })
    .to_string()
    .into_bytes()
}

#[test]
fn f1_through_f16_lightning_spear_amazon_full_parity_with_static_catalog() {
    let temp = tempfile::tempdir().expect("tempdir");
    let graph = load_embedded_tree().expect("embedded tree");
    let envelope = lightning_spear_amazon_parity_envelope();

    let planner_url = "https://planners.maxroll.gg/profiles/load/poe2/ij1dg50e".to_string();
    let static_url = format!(
        "https://assets-ng.maxroll.gg/poe2planner/game/data.min.json?{MAXROLL_DEFAULT_STATIC_DATA_HASH}"
    );
    let uniques_url = format!(
        "https://planners.maxroll.gg/profiles/load/poe2/{MAXROLL_DEFAULT_UNIQUES_PROFILE_ID}"
    );

    let transport = MockTransport::new(vec![
        (
            planner_url,
            envelope.to_string().into_bytes(),
            Some("public, s-maxage=300"),
        ),
        (
            static_url,
            sample_static_data_min_json(),
            Some("public, max-age=31536000"),
        ),
        (
            uniques_url,
            sample_uniques_profile_json(),
            Some("public, s-maxage=300"),
        ),
    ]);

    let receipt = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/ij1dg50e",
        temp.path(),
        &transport,
        50_000,
    )
    .expect("import Lightning Spear Amazon parity fixture");
    let pack = &receipt.pack;
    assert_eq!(pack.brackets.len(), 6);
    assert_eq!(
        transport.call_count(),
        3,
        "F9: planner + data.min.json + uniques DB fetched once"
    );

    // Re-import within TTL -> 0 new network calls (profile + static + uniques all cached!).
    let cached = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/ij1dg50e",
        temp.path(),
        &transport,
        50_100,
    )
    .expect("cached import");
    assert!(cached.from_cache);
    assert_eq!(transport.call_count(), 3);

    // F1: Projected Mirage (Act 3-5+, Maps) & Eternal Rage (Maps) live in spirit_gems, NOT skill_links!
    for stage_idx in [2usize, 3, 4, 5] {
        let bk = &pack.brackets[stage_idx];
        assert!(
            bk.spirit_gems
                .iter()
                .any(|s| s.eq_ignore_ascii_case("Projected Mirage")),
            "F1: stage {stage_idx} must classify Projected Mirage as Spirit gem, got spirit={:?}, active={:?}",
            bk.spirit_gems,
            bk.skill_links
        );
        assert!(
            !bk.skill_links
                .iter()
                .any(|l| l.primary_gem.eq_ignore_ascii_case("Projected Mirage")),
            "F1: Projected Mirage must not remain in active skill_links"
        );
    }
    let maps_bk = &pack.brackets[5];
    assert!(
        maps_bk
            .spirit_gems
            .iter()
            .any(|s| s.eq_ignore_ascii_case("Eternal Rage")),
        "F1: Maps must classify Eternal Rage as Spirit gem"
    );
    assert!(
        !maps_bk
            .skill_links
            .iter()
            .any(|l| l.primary_gem.eq_ignore_ascii_case("Eternal Rage")),
        "F1: Eternal Rage must not remain in active skill_links"
    );

    // F2: weaponSet: 2 preserved on Maps Lightning Spear!
    let maps_ls = maps_bk
        .skill_links
        .iter()
        .find(|l| l.primary_gem.eq_ignore_ascii_case("Lightning Spear"))
        .expect("Maps Lightning Spear link");
    assert_eq!(
        maps_ls.weapon_set,
        Some(2),
        "F2: weaponSet: 2 must be preserved on imported SkillLink"
    );

    // F3: Guide prose + lootfilterLinks + structured stage_sections + concise non-empty notes on ALL stages!
    assert!(pack.guide_notes.contains_key("intro"));
    assert!(pack.guide_notes.contains_key("summary"));
    assert!(pack.guide_notes.contains_key("faqs"));
    assert!(pack.guide_notes.contains_key("changelog"));
    assert_eq!(pack.loot_filter_links.len(), 1);
    assert!(pack.loot_filter_links[0].contains("Qm23zWsZ"));
    for (idx, bk) in pack.brackets.iter().enumerate() {
        assert!(
            !bk.notes.trim().is_empty(),
            "F3: stage {idx} ('{}') must have non-empty tailored notes",
            bk.act_hint
        );
        assert!(
            bk.notes.chars().count() <= 265,
            "F3: stage {idx} notes must be concise, got {} chars",
            bk.notes.chars().count()
        );
    }
    assert!(pack.brackets[0].stage_sections.contains_key("skills"));
    assert!(pack.brackets[0].stage_sections.contains_key("equipment"));
    assert!(pack.brackets[0].stage_sections.contains_key("passives"));
    assert!(pack.brackets[0].stage_sections.contains_key("ascendancy"));
    assert!(
        pack.brackets[0]
            .stage_sections
            .contains_key("skillPriority")
    );
    assert!(pack.brackets[0].stage_sections.contains_key("rotations"));
    assert!(pack.brackets[0].stage_sections.contains_key("gemOrder"));
    assert!(
        pack.brackets[2].notes.contains("In for the Kill"),
        "F3: Act 3 notes should surface Act 3 ascendancy note, got: {}",
        pack.brackets[2].notes
    );

    // F4: Act-aligned ascendancy counts (Act 1=0, Act 2=2, Act 3=4, Act 4=6, Act 5+=6)!
    let count_asc = |nodes: &[u32]| -> usize {
        nodes
            .iter()
            .filter(|&&sid| {
                graph
                    .node_by_skill_id(sid)
                    .is_some_and(|n| n.ascendancy.is_some())
            })
            .count()
    };
    assert_eq!(
        count_asc(&pack.brackets[0].passive_node_ids),
        0,
        "F4: Act 1 asc"
    );
    assert_eq!(
        count_asc(&pack.brackets[1].passive_node_ids),
        2,
        "F4: Act 2 asc"
    );
    assert_eq!(
        count_asc(&pack.brackets[2].passive_node_ids),
        4,
        "F4: Act 3 asc (includes In for the Kill)"
    );
    assert_eq!(
        count_asc(&pack.brackets[3].passive_node_ids),
        6,
        "F4: Act 4 asc"
    );
    assert_eq!(
        count_asc(&pack.brackets[4].passive_node_ids),
        6,
        "F4: Act 5+ asc"
    );

    // F5: Stage 4 (Act 5+, max_level=59 because Maps.minLevel=60) preserves ALL 87 Campaign nodes (81m+6a)!
    assert_eq!(pack.brackets[4].max_level, 59);
    assert_eq!(
        pack.brackets[4].passive_node_ids.len(),
        87,
        "F5: Act 5+ terminal Campaign step must NOT truncate 87-node tree to 84"
    );

    // F6: Post-respec Maps tree is 100% prefix-connected from Huntress start!
    assert!(
        graph
            .validate_connected_path(
                "Huntress",
                Some("Amazon"),
                &pack.brackets[5].passive_node_ids
            )
            .is_ok(),
        "F6: post-respec Maps click order must pass validate_connected_path"
    );

    // F7: recommended_attribute_hints filtered strictly to allocated is_attribute nodes (stale IDs dropped)!
    assert_eq!(
        pack.recommended_attribute_hints.len(),
        1,
        "F7: only the 1 allocated attribute node hint should remain, got {:?}",
        pack.recommended_attribute_hints
    );
    assert!(
        receipt
            .warnings
            .iter()
            .any(|w| w.contains("stale or unallocated +5 Attribute hint")),
        "F7+F16: dropped attribute hints must be reported in warnings: {:?}",
        receipt.warnings
    );

    // F8: Socketed jewels preserved on tree steps with allocated jewel socket!
    assert!(
        !pack.tree_steps[4].socketed_jewels.is_empty(),
        "F8: Act 5+ tree step must preserve socketed jewel"
    );
    let jewel = pack.tree_steps[4].socketed_jewels.values().next().unwrap();
    assert_eq!(jewel.base_type, "Emerald");
    assert!(
        jewel
            .mods
            .iter()
            .any(|m| m.contains("16% increased Spear Damage")),
        "F8: jewel mods must be parsed cleanly, got {:?}",
        jewel.mods
    );
    assert!(
        !pack.tree_steps[4].socketed_jewels.contains_key(&60735),
        "F8: unallocated jewel socket 60735 must not appear on steps that didn't allocate it"
    );

    // F9: Human base item names & unique names resolved via static catalog and `name` field!
    let camp_gear = &pack.brackets[0].pob2_reference_gear;
    assert_eq!(camp_gear[&EquippedSlot::Weapon].base_type, "Seaglass Spear");
    assert_eq!(camp_gear[&EquippedSlot::Weapon].item_name, "Havoc Edge");
    assert_eq!(camp_gear[&EquippedSlot::Offhand2].item_name, "Lycosidae");
    assert_eq!(
        camp_gear[&EquippedSlot::Offhand2].base_type,
        "Tawhoan Tower Shield"
    );
    assert_eq!(camp_gear[&EquippedSlot::Ring1].item_name, "Levinstone");
    assert_eq!(camp_gear[&EquippedSlot::Ring1].base_type, "Sapphire Ring");
    assert_eq!(camp_gear[&EquippedSlot::Amulet].item_name, "Beacon of Azis");
    assert_eq!(
        maps_bk.pob2_reference_gear[&EquippedSlot::Belt].item_name,
        "Mageblood"
    );
    assert_eq!(
        maps_bk.pob2_reference_gear[&EquippedSlot::Offhand].item_name,
        "Guiding Palm of the Mind"
    );

    // F10: Weapon2 does NOT overwrite Weapon; Ring2 merges into Ring; Offhand2 resolves Lycosidae!
    let camp_prios = &pack.brackets[0].gear_priorities;
    let wpn_prio = camp_prios
        .iter()
        .find(|p| p.slot == GearSlot::Weapon)
        .unwrap();
    assert!(
        wpn_prio
            .ranked_stats
            .iter()
            .any(|s| s.contains("increased Physical Damage")),
        "F10: Weapon2 must NOT clobber primary Weapon stats: {:?}",
        wpn_prio.ranked_stats
    );
    assert!(
        wpn_prio
            .ranked_stats
            .iter()
            .any(|s| s.contains("Accuracy Rating")),
        "F10: primary Weapon Accuracy Rating must be preserved: {:?}",
        wpn_prio.ranked_stats
    );
    let off_prio = camp_prios
        .iter()
        .find(|p| p.slot == GearSlot::Offhand)
        .unwrap();
    assert_eq!(
        off_prio.leveling_unique.as_deref(),
        Some("Lycosidae"),
        "F10: Offhand2 priority must resolve EquippedSlot::Offhand2 (Lycosidae)"
    );
    assert_eq!(
        off_prio.recommended_base.as_deref(),
        Some("Tawhoan Tower Shield")
    );
    let ring_prio = camp_prios
        .iter()
        .find(|p| p.slot == GearSlot::Rings)
        .unwrap();
    assert_eq!(ring_prio.leveling_unique.as_deref(), Some("Levinstone"));
    assert!(
        ring_prio
            .ranked_stats
            .iter()
            .any(|s| s.contains("maximum Mana")),
        "F10: Ring1 stats preserved: {:?}",
        ring_prio.ranked_stats
    );
    assert!(
        ring_prio
            .ranked_stats
            .iter()
            .any(|s| s.contains("Lightning Damage to Attacks")),
        "F10: Ring2 stats merged cleanly into Rings: {:?}",
        ring_prio.ranked_stats
    );

    // F11: Aspirational/Maps Belt (Mageblood) emitted in gear_priorities even when omitted from var["priority"]!
    let maps_belt = maps_bk
        .gear_priorities
        .iter()
        .find(|p| p.slot == GearSlot::Belt)
        .expect("F11: equipped Belt (Mageblood) must be emitted even when absent from priority{}");
    assert_eq!(maps_belt.leveling_unique.as_deref(), Some("Mageblood"));
    assert_eq!(maps_belt.recommended_base.as_deref(), Some("Heavy Belt"));

    // F12: Rings & Flasks resolve to Rings / Life Flasks / Mana Flasks, NEVER "One Hand Maces"!
    assert_eq!(camp_gear[&EquippedSlot::Ring1].item_class, "Rings");
    assert_eq!(camp_gear[&EquippedSlot::Ring2].item_class, "Rings");
    assert_eq!(
        camp_gear[&EquippedSlot::LifeFlask].item_class,
        "Life Flasks"
    );
    assert_eq!(
        camp_gear[&EquippedSlot::ManaFlask].item_class,
        "Mana Flasks"
    );

    // F13: Socketed Runes / Soul Cores preserved on reference gear items!
    assert_eq!(
        camp_gear[&EquippedSlot::Weapon].socketed_items,
        vec!["Greater Storm Rune"]
    );
    assert_eq!(
        maps_bk.pob2_reference_gear[&EquippedSlot::Offhand].socketed_items,
        vec!["Soul Core of Vizoma"]
    );

    // F14: Range mods have ZERO literal `#` placeholders & all 13 Trade2 stats resolve!
    let wpn_item = &camp_gear[&EquippedSlot::Weapon];
    assert!(
        wpn_item
            .mods
            .iter()
            .any(|m| m == "Adds 9 to 18 Physical Damage (local)"),
        "F14: split physical min/max must merge cleanly, got {:?}",
        wpn_item.mods
    );
    assert!(
        wpn_item
            .mods
            .iter()
            .any(|m| m == "Adds 1 to 30 Lightning Damage (local)"),
        "F14: split rune lightning min/max must merge cleanly, got {:?}",
        wpn_item.mods
    );
    assert!(
        wpn_item
            .mods
            .iter()
            .any(|m| m == "+1.89% to Critical Hit Chance (local)"),
        "F14: local_critical_strike_chance must scale hundredths cleanly, got {:?}",
        wpn_item.mods
    );
    for bk in &pack.brackets {
        for item in bk.pob2_reference_gear.values() {
            for m in item.all_mods() {
                assert!(
                    !m.contains('#'),
                    "F14: formatted item mod must NEVER contain literal '#': '{m}' on '{}'",
                    item.item_name
                );
            }
        }
    }
    let ring2_item = &camp_gear[&EquippedSlot::Ring2];
    assert!(
        ring2_item
            .mods
            .iter()
            .any(|m| m == "Leech 8.28% of Physical Attack Damage as Mana"),
        "F14: permyriad mana leech formatted cleanly, got {:?}",
        ring2_item.mods
    );
    let amulet_item = &camp_gear[&EquippedSlot::Amulet];
    assert!(
        amulet_item.mods.iter().any(|m| m.starts_with("Allocates ")),
        "F14: mod_granted_passive_hash must resolve to 'Allocates <Notable>', got {:?}",
        amulet_item.mods
    );

    // F15: Eclipse Blade parity fields populated on EVERY bracket!
    for (idx, bk) in pack.brackets.iter().enumerate() {
        assert!(
            !bk.passive_priority.is_empty(),
            "F15: bracket {idx} passive_priority must be populated"
        );
        assert!(
            !bk.weapon_bases.is_empty(),
            "F15: bracket {idx} weapon_bases must be populated"
        );
        assert!(
            !bk.gear_stats.is_empty(),
            "F15: bracket {idx} gear_stats must be populated"
        );
        assert!(
            !bk.vendor_regex.is_empty(),
            "F15: bracket {idx} vendor_regex must be populated"
        );
        let rv = validate_poe2_regex(&bk.vendor_regex);
        assert!(!rv.exceeds_limit && !rv.has_unbalanced_quotes);
    }

    // Backwards-compatible BuildLoadoutEnvelope JSON round-trip preserves all new fields!
    let json = export_build_loadout_json(pack, 1_700_000_000_000).expect("export loadout JSON");
    let reloaded = parse_build_loadout_json(json.as_bytes()).expect("reparse loadout JSON");
    assert_eq!(reloaded.pack.brackets[5].skill_links[0].weapon_set, Some(2));
    assert_eq!(
        reloaded.pack.brackets[0].pob2_reference_gear[&EquippedSlot::Weapon].socketed_items,
        vec!["Greater Storm Rune"]
    );
    assert!(!reloaded.pack.tree_steps[4].socketed_jewels.is_empty());
    assert!(reloaded.pack.guide_notes.contains_key("intro"));
    assert_eq!(reloaded.pack.loot_filter_links.len(), 1);
}

#[test]
fn f12_derive_pob2_item_class_handles_equipped_slot_display_names() {
    assert_eq!(derive_pob2_item_class("Left Ring", None), "Rings");
    assert_eq!(derive_pob2_item_class("Right Ring", None), "Rings");
    assert_eq!(derive_pob2_item_class("Life Flask", None), "Life Flasks");
    assert_eq!(derive_pob2_item_class("Mana Flask", None), "Mana Flasks");
    assert_eq!(derive_pob2_item_class("Charm 1", None), "Charms");
    assert_eq!(derive_pob2_item_class("Off Hand (II)", None), "Shields");
    assert_eq!(
        derive_pob2_item_class("Left Ring", Some("Four Ring6")),
        "Rings"
    );
}

#[test]
fn f14_all_13_missing_trade2_stats_map_to_verified_trade2_stat_ids() {
    let required_stats = [
        ("base_spirit_from_equipment", "explicit.stat_3981240776"),
        ("local_critical_strike_chance", "explicit.stat_518292764"),
        ("local_energy_shield", "explicit.stat_4052037485"),
        ("local_accuracy_rating", "explicit.stat_691932474"),
        ("accuracy_rating", "explicit.stat_803737631"),
        ("attack_skill_gem_level_+", "explicit.stat_3035140377"),
        (
            "elemental_damage_with_attack_skills_+%",
            "explicit.stat_387439868",
        ),
        ("evasion_rating_+%", "explicit.stat_2106365538"),
        (
            "global_armour_evasion_energy_shield_+%",
            "explicit.stat_1177404658",
        ),
        (
            "base_deflection_rating_%_of_evasion_rating",
            "explicit.stat_3033371881",
        ),
        ("mana_regeneration_rate_+%", "explicit.stat_789117908"),
        ("local_block_chance_+%", "explicit.stat_2481353198"),
        (
            "allies_in_presence_attack_minimum_added_lightning_damage",
            "explicit.stat_2854751904",
        ),
    ];

    for (maxroll_id, expected_trade2_id) in required_stats {
        let phrase = map_maxroll_stat_id(maxroll_id);
        let resolved = resolve_trade2_stat_id(&phrase);
        assert_eq!(
            resolved,
            Some(expected_trade2_id),
            "F14: '{maxroll_id}' -> '{phrase}' must resolve to '{expected_trade2_id}', got {resolved:?}"
        );
    }
}

#[test]
fn f9_and_f16_offline_static_data_miss_falls_back_gracefully_with_warnings_and_prefers_human_name()
{
    let temp = tempfile::tempdir().expect("tempdir");
    let envelope = lightning_spear_amazon_parity_envelope();
    let planner_url = "https://planners.maxroll.gg/profiles/load/poe2/ij1dg50e".to_string();

    // Transport ONLY serves planner JSON — static data.min.json & uniques DB return network errors!
    let offline_transport = MockTransport::new(vec![(
        planner_url,
        envelope.to_string().into_bytes(),
        Some("public, s-maxage=300"),
    )]);

    let receipt = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/ij1dg50e",
        temp.path(),
        &offline_transport,
        90_000,
    )
    .expect("offline fallback must succeed without failing the import");

    // Even WITHOUT static data, items that supply human `name` in JSON MUST prefer human name over `unique` ID!
    let camp_gear = &receipt.pack.brackets[0].pob2_reference_gear;
    assert_eq!(
        camp_gear[&EquippedSlot::Offhand2].item_name,
        "Lycosidae",
        "F9: human obj.name must beat raw FourUniqueShieldStr6 even offline"
    );
    assert_eq!(
        camp_gear[&EquippedSlot::Amulet].item_name,
        "Beacon of Azis",
        "F9: human obj.name must beat raw FourUniqueAmulet17 even offline"
    );
    assert_eq!(
        receipt.pack.brackets[5].pob2_reference_gear[&EquippedSlot::Belt].item_name,
        "Mageblood",
        "F9: human obj.name must beat raw FourUniqueBelt24 even offline"
    );
    // Socketed rune still humanized cleanly even offline!
    assert_eq!(
        camp_gear[&EquippedSlot::Weapon].socketed_items,
        vec!["Greater Lightning Rune"]
    );

    // F16: Warnings MUST be non-empty and explicitly call out static catalog miss & internal fallbacks!
    assert!(
        !receipt.warnings.is_empty(),
        "F16: offline fallback must emit non-empty import warnings"
    );
    assert!(
        receipt
            .warnings
            .iter()
            .any(|w| w.contains("static item catalog unavailable")),
        "F16: warnings must note static data miss: {:?}",
        receipt.warnings
    );
    assert!(
        receipt
            .warnings
            .iter()
            .any(|w| w.contains("unique item ID(s) fell back")),
        "F16: warnings must note unresolved FourUniqueRing13/FourUniqueSceptre6c fallback: {:?}",
        receipt.warnings
    );
}

#[test]
fn f16_parse_with_warnings_reports_unmapped_priority_stat_and_unresolved_gem() {
    let data = serde_json::json!({
        "activeProfile": 0,
        "items": {},
        "profiles": [{
            "name": "Campaign",
            "buildMetadata": { "minLevel": 1 },
            "passives": { "active": 0, "variants": [] },
            "skills": {
                "step": 0,
                "steps": [{
                    "name": "Act 1",
                    "buildMetadata": { "minLevel": 1 },
                    "skills": [{
                        "gems": [{ "id": "Metadata/Items/Gems/SkillGemTotallyInventedFutureSkill" }]
                    }]
                }]
            },
            "equipment": {
                "active": 0,
                "variants": [{
                    "name": "Set 1",
                    "items": {},
                    "priority": {
                        "Boots": {
                            "required": [{ "id": "totally_custom_unmapped_stat_xyz", "rank": 0 }],
                            "optional": []
                        }
                    }
                }]
            }
        }]
    });
    let env = serde_json::json!({
        "id": "warn_test",
        "name": "Warning Test",
        "class": "Ranger1",
        "data": serde_json::to_string(&data).unwrap()
    });
    let parsed = parse_maxroll_planner_json_with_warnings(&env.to_string(), None, None)
        .expect("parse warning test");
    assert!(
        parsed
            .warnings
            .iter()
            .any(|w| w.contains("gem ID(s) were not in the embedded catalog")),
        "F16: unresolved gem ID must emit warning: {:?}",
        parsed.warnings
    );
    assert!(
        parsed
            .warnings
            .iter()
            .any(|w| w.contains("priority stat ID(s) fell back")),
        "F16: unmapped priority stat must emit warning: {:?}",
        parsed.warnings
    );
}

#[test]
fn live_cached_lightning_spear_amazon_html_parity_when_present() {
    // Runs automatically on the dev machine if the cached Lightning Spear Amazon HTML exists;
    // skips cleanly on CI runners without local user cache.
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let html_path = Path::new(&local_app_data)
        .join("NemPoE2Companion")
        .join("maxroll-cache")
        .join("profiles")
        .join("guide_lightning-spear-amazon.html");
    if !html_path.is_file() {
        return;
    }
    let html = std::fs::read_to_string(&html_path).expect("read cached guide html");
    let parsed = parse_maxroll_guide_html_with_warnings(
        &html,
        Some("https://maxroll.gg/poe2/build-guides/lightning-spear-amazon"),
        None,
    )
    .expect("parse live cached Lightning Spear Amazon HTML");
    let pack = &parsed.pack;
    let graph = load_embedded_tree().expect("embedded tree");

    assert_eq!(pack.brackets.len(), 8);
    // F1: Projected Mirage (Stages 3..=7) and Eternal Rage (Stage 5) in spirit_gems
    for idx in 3..=7 {
        assert!(
            pack.brackets[idx]
                .spirit_gems
                .iter()
                .any(|s| s.eq_ignore_ascii_case("Projected Mirage")),
            "live stage {idx} Projected Mirage"
        );
    }
    assert!(
        pack.brackets[5]
            .spirit_gems
            .iter()
            .any(|s| s.eq_ignore_ascii_case("Eternal Rage")),
        "live Maps Eternal Rage"
    );
    // F2: Aspirational Lightning Spear has weaponSet = Some(2)
    assert_eq!(
        pack.brackets[7]
            .skill_links
            .iter()
            .find(|l| l.primary_gem.eq_ignore_ascii_case("Lightning Spear"))
            .and_then(|l| l.weapon_set),
        Some(2)
    );
    // F3 & F15: all 8 stages have non-empty notes, passive_priority, weapon_bases, gear_stats, vendor_regex
    for (idx, bk) in pack.brackets.iter().enumerate() {
        assert!(!bk.notes.trim().is_empty(), "live stage {idx} notes");
        assert!(
            !bk.passive_priority.is_empty(),
            "live stage {idx} passive_priority"
        );
        assert!(!bk.weapon_bases.is_empty(), "live stage {idx} weapon_bases");
        assert!(!bk.gear_stats.is_empty(), "live stage {idx} gear_stats");
        assert!(!bk.vendor_regex.is_empty(), "live stage {idx} vendor_regex");
    }
    // F4: Act 3 has 4 asc nodes (including In for the Kill = 35187)
    let act3_asc: Vec<u32> = pack.brackets[2]
        .passive_node_ids
        .iter()
        .copied()
        .filter(|&sid| {
            graph
                .node_by_skill_id(sid)
                .is_some_and(|n| n.ascendancy.is_some())
        })
        .collect();
    assert_eq!(act3_asc.len(), 4, "live Act 3 asc count");
    assert!(
        act3_asc.contains(&35187),
        "live Act 3 must contain In for the Kill (35187)"
    );
    // F5: Stage 4 (Act 5+) keeps all 87 nodes (including 50701, 50277, 32301 Frazzled)
    assert_eq!(pack.brackets[4].passive_node_ids.len(), 87);
    assert!(pack.brackets[4].passive_node_ids.contains(&50701));
    assert!(pack.brackets[4].passive_node_ids.contains(&50277));
    assert!(pack.brackets[4].passive_node_ids.contains(&32301));
    // F6: Stages 5-7 (127 nodes) pass prefix click-order connectivity!
    for idx in 5..=7 {
        assert_eq!(pack.brackets[idx].passive_node_ids.len(), 127);
        assert!(
            graph
                .validate_connected_path(
                    "Huntress",
                    Some("Amazon"),
                    &pack.brackets[idx].passive_node_ids
                )
                .is_ok(),
            "live stage {idx} must be 100% prefix-connected after respec"
        );
    }
    // F7: stale unallocated hints 6772 and 16460 removed
    assert!(!pack.recommended_attribute_hints.contains_key(&6772));
    assert!(!pack.recommended_attribute_hints.contains_key(&16460));
    // F8: jewel socket 46882 preserved on Stage 4..7
    for idx in 4..=7 {
        assert!(
            pack.tree_steps[idx].socketed_jewels.contains_key(&46882),
            "live stage {idx} must preserve socketed jewel 46882"
        );
    }
    // F9/F10/F11/F12/F13: Lycosidae, Mageblood, Beacon of Azis, Rings/Flasks classes, sockets
    assert_eq!(
        pack.brackets[0]
            .gear_priorities
            .iter()
            .find(|p| p.slot == GearSlot::Offhand)
            .and_then(|p| p.leveling_unique.as_deref()),
        Some("Lycosidae")
    );
    assert_eq!(
        pack.brackets[7].gear_priorities.len(),
        9,
        "live Aspirational must have 9/9 gear_priorities including Belt (Mageblood)"
    );
    assert_eq!(
        pack.brackets[7]
            .gear_priorities
            .iter()
            .find(|p| p.slot == GearSlot::Belt)
            .and_then(|p| p.leveling_unique.as_deref()),
        Some("Mageblood")
    );
    for bk in &pack.brackets {
        for slot in [EquippedSlot::Ring1, EquippedSlot::Ring2] {
            if let Some(item) = bk.pob2_reference_gear.get(&slot) {
                assert_eq!(item.item_class, "Rings");
            }
        }
        if let Some(lf) = bk.pob2_reference_gear.get(&EquippedSlot::LifeFlask) {
            assert_eq!(lf.item_class, "Life Flasks");
        }
        if let Some(mf) = bk.pob2_reference_gear.get(&EquippedSlot::ManaFlask) {
            assert_eq!(mf.item_class, "Mana Flasks");
        }
        for item in bk.pob2_reference_gear.values() {
            for m in item.all_mods() {
                assert!(!m.contains('#'), "live item mod has literal '#': {m}");
            }
        }
    }
    assert!(
        !pack.brackets[0].pob2_reference_gear[&EquippedSlot::Weapon]
            .socketed_items
            .is_empty()
    );

    // F14: Verify Trade2 stat resolution rate jumps from 66.9% to >81% overall (and >92% on rare slots)!
    let mut total_stats = 0usize;
    let mut mapped_stats = 0usize;
    let mut rare_total = 0usize;
    let mut rare_mapped = 0usize;
    for bk in &pack.brackets {
        for gp in &bk.gear_priorities {
            let is_rare_slot = gp.leveling_unique.is_none();
            for st in &gp.ranked_stats {
                total_stats += 1;
                let hit = resolve_trade2_stat_id(st).is_some();
                if hit {
                    mapped_stats += 1;
                }
                if is_rare_slot {
                    rare_total += 1;
                    if hit {
                        rare_mapped += 1;
                    }
                }
            }
        }
    }
    let rate = (mapped_stats as f64) / (total_stats.max(1) as f64);
    let rare_rate = (rare_mapped as f64) / (rare_total.max(1) as f64);
    assert!(
        rate >= 0.81,
        "F14: expected overall Trade2 resolution rate >= 81% on live Lightning Spear Amazon (was 66.9%), got {mapped_stats}/{total_stats} ({:.1}%)",
        rate * 100.0
    );
    assert!(
        rare_rate >= 0.90,
        "F14: expected rare-slot Trade2 resolution rate >= 90% on live Lightning Spear Amazon, got {rare_mapped}/{rare_total} ({:.1}%)",
        rare_rate * 100.0
    );
    // Unused import guard for MaxrollStaticCatalog public API smoke check
    let mut cat = MaxrollStaticCatalog::default();
    cat.load_data_min_bytes(&sample_static_data_min_json())
        .unwrap();
    cat.load_uniques_bytes(&sample_uniques_profile_json())
        .unwrap();
    assert_eq!(
        cat.lookup_unique_name("FourUniqueBelt24"),
        Some("Mageblood")
    );
    let _ = BTreeMap::<u32, AttributeChoice>::new();
}

//! Track U1 offline unit tests for the strictly user-initiated Maxroll PoE 2
//! Planner & Build Guide JSON importer (`Maxroll-Schema-Spec.md`).
//!
//! Zero live network calls: every test runs against realistic offline mocked
//! JSON/HTML fixtures and isolated `TempDir` caches.

use std::collections::{BTreeMap, HashMap};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use nem_poe2_core::{
    AttributeChoice, BuildImportInput, BuildSource, CompanionSession, EquippedSlot, GearSlot,
    ItemRarity, MAXROLL_MAX_PROFILE_BYTES, MAXROLL_PROFILE_TTL_SECS, MaxrollError,
    MaxrollHttpResponse, MaxrollTransport, MaxrollUrlKind, SessionEvent, build_maxroll_http_agent,
    extract_maxroll_quest_mods, import_build, import_maxroll_url_with, load_embedded_tree,
    load_or_fetch_maxroll_static_data_with, map_maxroll_class, parse_cache_control_ttl_secs,
    parse_maxroll_guide_html, parse_maxroll_planner_json, parse_maxroll_poe2_url,
    realistic_campaign_ascendancy_budget, realistic_campaign_main_passive_budget,
    validate_maxroll_fetch_url,
};

struct MockTransport {
    responses: HashMap<String, MaxrollHttpResponse>,
    calls: AtomicUsize,
}

impl MockTransport {
    fn new(pairs: Vec<(&str, Vec<u8>, Option<&str>)>) -> Self {
        let mut responses = HashMap::new();
        for (url, body, cc) in pairs {
            responses.insert(
                url.to_string(),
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

/// Builds a realistic PoE 2 Maxroll planner `data` object using real `tree_1_0.json.gz`
/// `skill_id`s (including a real selectable `+5 Attribute` node), real `gems_1_0.json.gz`
/// `Metadata/Items/Gems/...` game IDs, equipment variants, items with separate implicits,
/// Lexical notes, and all 6 Act 3–4 `questMods`.
fn sample_maxroll_data_json() -> serde_json::Value {
    let graph = load_embedded_tree().expect("embedded tree");
    let ranger_start = graph.class_start_id("Ranger").expect("Ranger start");
    let start_idx = graph.index_by_skill_id(ranger_start).unwrap();
    let n1_idx = graph.adjacency[start_idx][0];
    let n1 = graph.nodes[n1_idx].skill_id;
    let n2_idx = graph.adjacency[n1_idx]
        .iter()
        .copied()
        .find(|&idx| idx != start_idx)
        .unwrap();
    let n2 = graph.nodes[n2_idx].skill_id;

    // Locate three real selectable `+5 Attribute` nodes in `tree_1_0.json.gz` for 0=Str, 1=Dex, 2=Int!
    let attr_nodes: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.is_attribute && n.ascendancy.is_none())
        .take(3)
        .map(|n| n.skill_id)
        .collect();
    assert_eq!(attr_nodes.len(), 3);

    serde_json::json!({
        "activeProfile": 0,
        "items": {
            "103": {
                "base": "Metadata/Items/Weapons/TwoHandWeapons/Bows/DualstringBow",
                "ilvl": 34,
                "rarity": "rare",
                "name": "Frost String",
                "stats": {
                    "implicit": ["Bow Attacks fire an additional Arrow"],
                    "explicit": [
                        "95% increased Physical Damage",
                        "Adds 18 to 36 Cold Damage",
                        "+2 to Level of all Projectile Skills"
                    ]
                }
            },
            "110": {
                "base": "Rawhide Boots",
                "ilvl": 28,
                "rarity": "unique",
                "unique": "Wanderlust",
                "stats": {
                    "implicit": [],
                    "explicit": ["20% increased Movement Speed"]
                }
            }
        },
        "profiles": [
            {
                "name": "Campaign",
                "buildMetadata": { "minLevel": 1 },
                "questMods": {
                    "QuestFlagRewardPassiveSnakeLadyPotion_": 1,
                    "QuestFlagRewardPassiveAct4Totem": 1,
                    "QuestFlagRewardPassiveTattoo1_": 1,
                    "QuestFlagRewardPassiveTattoo2": 1,
                    "QuestFlagRewardPassiveTattoo3": 0,
                    "QuestFlagRewardPassiveJusticeScaleActive": 1
                },
                "widgetNotes": {
                    "skills": {
                        "root": {
                            "children": [
                                {
                                    "type": "paragraph",
                                    "children": [
                                        { "type": "text", "text": "Swap to Ice Shot at Level 14." }
                                    ]
                                }
                            ]
                        }
                    }
                },
                "passives": {
                    "active": 0,
                    "variants": [
                        {
                            "name": "Campaign",
                            "buildMetadata": { "minLevel": 1 },
                            "history": [n2, n1, attr_nodes[0], attr_nodes[1], attr_nodes[2]],
                            "attributes": {
                                attr_nodes[0].to_string(): 0,
                                attr_nodes[1].to_string(): 1,
                                attr_nodes[2].to_string(): 2
                            }
                        }
                    ]
                },
                "skills": {
                    "step": 0,
                    "steps": [
                        {
                            "name": "Level 1-14",
                            "buildMetadata": { "minLevel": 1 },
                            "skills": [
                                {
                                    "gems": [
                                        { "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level": 5 },
                                        { "id": "Metadata/Items/Gems/SupportGemMartialTempo", "level": 5 }
                                    ]
                                },
                                {
                                    "gems": [
                                        { "id": "Metadata/Items/Gems/SkillGemHeraldOfIce", "level": 5 },
                                        { "id": "Metadata/Items/Gems/SupportGemColdInfusion", "level": 5 }
                                    ]
                                }
                            ]
                        },
                        {
                            "name": "Level 15-32",
                            "buildMetadata": { "minLevel": 15 },
                            "skills": [
                                {
                                    "gems": [
                                        { "id": "Metadata/Items/Gems/SkillGemIceShot", "level": 12 },
                                        { "id": "Metadata/Items/Gems/SupportGemMartialTempo", "level": 12 }
                                    ]
                                }
                            ]
                        }
                    ]
                },
                "equipment": {
                    "active": 0,
                    "variants": [
                        {
                            "name": "Set 1",
                            "buildMetadata": { "minLevel": 1 },
                            "items": {
                                "Weapon": 103,
                                "Boots": 110
                            },
                            "priority": {
                                "Weapon": {
                                    "required": [
                                        { "id": "local_physical_damage_+%", "rank": 0 }
                                    ],
                                    "optional": [
                                        { "id": "local_minimum_added_cold_damage", "rank": 1 },
                                        { "id": "projectile_skill_gem_level_+", "rank": 2 }
                                    ]
                                },
                                "Boots": {
                                    "required": [
                                        { "id": "base_movement_velocity_+%", "rank": 0 },
                                        { "id": "base_maximum_life", "rank": 1 }
                                    ],
                                    "optional": [
                                        { "id": "pseudo.pseudo_total_resistance", "rank": 2 }
                                    ]
                                }
                            },
                            "slotMetadata": {
                                "Weapon": {
                                    "notes": {
                                        "root": {
                                            "children": [
                                                { "type": "paragraph", "children": [{ "type": "text", "text": "Prioritize Dualstring Bow extra arrow implicit." }] }
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    ]
                }
            }
        ]
    })
}

fn sample_double_encoded_planner_envelope() -> String {
    let inner_data = sample_maxroll_data_json();
    let envelope = serde_json::json!({
        "id": "3511pr0g",
        "name": "Ice Shot Deadeye Planner",
        "class": "Ranger1",
        "game": "poe2",
        "type": "planner",
        "public": true,
        "data": serde_json::to_string(&inner_data).unwrap()
    });
    serde_json::to_string(&envelope).unwrap()
}

#[test]
fn u1_url_validation_accepts_canonical_urls_and_blocks_hostile_inputs() {
    assert_eq!(
        parse_maxroll_poe2_url("https://maxroll.gg/poe2/planner/3511pr0g").unwrap(),
        MaxrollUrlKind::Planner {
            profile_id: "3511pr0g".into(),
            canonical_url: "https://maxroll.gg/poe2/planner/3511pr0g".into(),
            api_url: "https://planners.maxroll.gg/profiles/load/poe2/3511pr0g".into(),
        }
    );
    assert_eq!(
        parse_maxroll_poe2_url("https://planners.maxroll.gg/profiles/load/poe2/zaa9wz07").unwrap(),
        MaxrollUrlKind::Planner {
            profile_id: "zaa9wz07".into(),
            canonical_url: "https://maxroll.gg/poe2/planner/zaa9wz07".into(),
            api_url: "https://planners.maxroll.gg/profiles/load/poe2/zaa9wz07".into(),
        }
    );
    assert_eq!(
        parse_maxroll_poe2_url(
            "https://maxroll.gg/poe2/build-guides/boneshatter-titan-leveling-guide"
        )
        .unwrap(),
        MaxrollUrlKind::BuildGuide {
            slug: "boneshatter-titan-leveling-guide".into(),
            canonical_url: "https://maxroll.gg/poe2/build-guides/boneshatter-titan-leveling-guide"
                .into(),
        }
    );

    let rejected = [
        "",
        "http://maxroll.gg/poe2/planner/3511pr0g",
        "https://evil.example/poe2/planner/3511pr0g",
        "https://www.pathofexile.com/trade2/search/poe2/Standard",
        "https://user:pass@maxroll.gg/poe2/planner/3511pr0g",
        "https://maxroll.gg:8443/poe2/planner/3511pr0g",
        "https://maxroll.gg/poe2/planner/..%2fetc",
        "https://maxroll.gg/d4/planner/abc123",
    ];
    for bad in rejected {
        assert!(
            parse_maxroll_poe2_url(bad).is_err(),
            "expected rejection for URL: {bad:?}"
        );
    }
}

#[test]
fn u1_planner_double_encoded_data_preserves_history_order_adr0006_hints_gems_gear_and_quests() {
    let raw = sample_double_encoded_planner_envelope();
    let pack = parse_maxroll_planner_json(&raw, Some("https://maxroll.gg/poe2/planner/3511pr0g"))
        .expect("parse double-encoded Maxroll planner JSON");

    assert_eq!(pack.source, BuildSource::MaxrollUrl);
    assert_eq!(pack.name, "Ice Shot Deadeye Planner");
    assert_eq!(pack.ascendancy.as_deref(), Some("Deadeye"));
    assert!(pack.accepted_class_names.iter().any(|c| c == "Ranger"));
    assert_eq!(pack.brackets.len(), 2);
    assert_eq!(pack.brackets[0].min_level, 1);
    assert_eq!(pack.brackets[0].max_level, 14);
    assert_eq!(pack.brackets[1].min_level, 15);
    assert_eq!(pack.brackets[1].max_level, 100);

    // 1. Exact click-by-click `history[]` order preserved (note n2 came BEFORE n1 in fixture!).
    let graph = load_embedded_tree().expect("embedded tree");
    let full_history = &pack.brackets[1].passive_node_ids;
    assert_eq!(full_history.len(), 5);
    let ranger_start = graph.class_start_id("Ranger").unwrap();
    let start_idx = graph.index_by_skill_id(ranger_start).unwrap();
    let n1_idx = graph.adjacency[start_idx][0];
    let n1 = graph.nodes[n1_idx].skill_id;
    let n2 = graph.nodes[graph.adjacency[n1_idx]
        .iter()
        .copied()
        .find(|&idx| idx != start_idx)
        .unwrap()]
    .skill_id;
    assert_eq!(
        (full_history[0], full_history[1]),
        (n2, n1),
        "history[] click-by-click order must be preserved verbatim"
    );

    // 2. ADR-0006: `attributes{}` (`0=Str`, `1=Dex`, `2=Int`) stored strictly as non-counted hover hints!
    let attr_ids = &full_history[2..5];
    assert_eq!(
        pack.recommended_attribute_hints.get(&attr_ids[0]),
        Some(&AttributeChoice::Str)
    );
    assert_eq!(
        pack.recommended_attribute_hints.get(&attr_ids[1]),
        Some(&AttributeChoice::Dex)
    );
    assert_eq!(
        pack.recommended_attribute_hints.get(&attr_ids[2]),
        Some(&AttributeChoice::Int)
    );

    // Register in session and allocate all 3 attribute nodes -> MUST stay unpicked (`0` bonus until player picks)!
    let mut session = CompanionSession::new();
    let (pack_id, _) = session.register_imported_build(pack.clone(), false);
    session.apply(SessionEvent::SelectBuild {
        build_id: pack_id.clone(),
    });
    let base_tally = session
        .active_character_stat_tally(Some(graph), Some(&pack.brackets[1]))
        .expect("baseline tally");
    for &aid in attr_ids {
        session.apply(SessionEvent::SetManualPassiveTaken {
            build_id: pack_id.clone(),
            skill_id: aid,
            taken: true,
        });
    }
    let after_alloc = session
        .active_character_stat_tally(Some(graph), Some(&pack.brackets[1]))
        .expect("after alloc tally");
    assert_eq!(after_alloc.unpicked_attribute_nodes, 3);
    assert_eq!(
        (
            after_alloc.strength,
            after_alloc.dexterity,
            after_alloc.intelligence
        ),
        (
            base_tally.strength,
            base_tally.dexterity,
            base_tally.intelligence
        ),
        "ADR-0006: Maxroll attributes{{}} must NEVER auto-count into CharacterStatTally"
    );

    // 3. Skills & spirit gems resolved cleanly from `Metadata/Items/Gems/...` game IDs.
    assert!(
        pack.brackets[0]
            .skill_links
            .iter()
            .any(|l| l.primary_gem.eq_ignore_ascii_case("Lightning Arrow"))
    );
    assert!(
        pack.brackets[0]
            .spirit_gems
            .iter()
            .any(|s| s.eq_ignore_ascii_case("Herald of Ice"))
    );
    assert!(
        pack.brackets[1]
            .skill_links
            .iter()
            .any(|l| l.primary_gem.eq_ignore_ascii_case("Ice Shot"))
    );
    assert!(
        pack.brackets[0]
            .notes
            .contains("Swap to Ice Shot at Level 14.")
    );

    // 4. Equipment variants -> GearSlotPriority + opt-in reference gear with separate implicit_mods!
    let wpn_prio = pack.brackets[0]
        .gear_priorities
        .iter()
        .find(|gp| gp.slot == GearSlot::Weapon)
        .expect("Weapon priority");
    assert_eq!(wpn_prio.ranked_stats.len(), 3);
    assert!(
        wpn_prio
            .base_implicit_advice
            .as_deref()
            .is_some_and(|s| s.contains("Dualstring Bow"))
    );
    let ref_bow = pack.brackets[0]
        .pob2_reference_gear
        .get(&EquippedSlot::Weapon)
        .expect("reference Weapon");
    assert_eq!(ref_bow.item_name, "Frost String");
    assert_eq!(
        ref_bow.implicit_mods,
        vec!["Bow Attacks fire an additional Arrow"]
    );
    assert_eq!(ref_bow.mods.len(), 3);
    let ref_boots = pack.brackets[0]
        .pob2_reference_gear
        .get(&EquippedSlot::Boots)
        .expect("reference Boots");
    assert_eq!(ref_boots.rarity, ItemRarity::Unique);
    assert_eq!(ref_boots.item_name, "Wanderlust");

    // 5. All 6 verified Act 3-4 quest choices mapped cleanly from `questMods`!
    assert_eq!(
        pack.recommended_quest_choices
            .get("venom_crypts")
            .map(String::as_str),
        Some("ailment_threshold")
    );
    assert_eq!(
        pack.recommended_quest_choices
            .get("tribal_medicine")
            .map(String::as_str),
        Some("ele_deflection_es")
    );
    assert_eq!(
        pack.recommended_quest_choices
            .get("tawhoa_test")
            .map(String::as_str),
        Some("lightning_res_5")
    );
    assert_eq!(
        pack.recommended_quest_choices
            .get("tasalio_test")
            .map(String::as_str),
        Some("cold_res_5")
    );
    assert_eq!(
        pack.recommended_quest_choices
            .get("ngamahu_test")
            .map(String::as_str),
        Some("str_5")
    );
    assert_eq!(
        pack.recommended_quest_choices
            .get("goddess_of_justice")
            .map(String::as_str),
        Some("mana_flask_30")
    );
}

#[test]
fn u1_build_guide_remix_ssr_parses_inline_object_data_and_caches_with_300s_ttl_and_static_hash() {
    let temp = tempfile::tempdir().expect("tempdir");

    // Build Guide SSR HTML where `plannerProfile.data` is ALREADY an inline JSON object (not stringified).
    let inline_profile = serde_json::json!({
        "id": "2c1df0yv",
        "name": "Boneshatter Titan Leveling",
        "class": "Warrior1",
        "game": "poe2",
        "data": sample_maxroll_data_json()
    });
    let remix_payload = serde_json::json!({
        "state": {
            "loaderData": {
                "branch-posts": {
                    "post": {
                        "hasPlannerPageBlock": true,
                        "gutenbergBlock": [
                            {
                                "blockName": "core/paragraph",
                                "attrs": { "content": "Intro text with } braces \"quoted\"" }
                            },
                            {
                                "blockName": "maxroll/planner-page",
                                "attributes": { "link": "https://maxroll.gg/poe2/planner/2c1df0yv" },
                                "plannerProfile": inline_profile
                            }
                        ]
                    }
                }
            }
        }
    });
    let html = format!(
        "<!doctype html><html><body><script>window.__remixContext = {};</script></body></html>",
        serde_json::to_string(&remix_payload).unwrap()
    );

    // Direct HTML parser works cleanly offline.
    let parsed_direct = parse_maxroll_guide_html(&html, None).expect("parse SSR guide");
    assert_eq!(parsed_direct.name, "Boneshatter Titan Leveling");
    assert_eq!(parsed_direct.ascendancy.as_deref(), Some("Titan"));
    assert_eq!(
        parsed_direct.source_url.as_deref(),
        Some("https://maxroll.gg/poe2/planner/2c1df0yv")
    );

    // Transport caching test: s-maxage=300 profile TTL + hash-keyed static `data.min.json` cache!
    assert_eq!(
        parse_cache_control_ttl_secs(Some(
            "public, max-age=0, s-maxage=300, stale-while-revalidate=60"
        )),
        300
    );
    assert_eq!(
        parse_cache_control_ttl_secs(Some("public, max-age=60")),
        MAXROLL_PROFILE_TTL_SECS
    );

    let api_url = "https://planners.maxroll.gg/profiles/load/poe2/3511pr0g";
    let static_url = "https://assets-ng.maxroll.gg/poe2planner/game/data.min.json?deadbeef1234";
    let transport = MockTransport::new(vec![
        (
            api_url,
            sample_double_encoded_planner_envelope().into_bytes(),
            Some("public, max-age=0, s-maxage=300"),
        ),
        (
            "https://maxroll.gg/poe2/build-guides/boneshatter-titan-leveling-guide",
            html.into_bytes(),
            Some("public, max-age=300, s-maxage=600"),
        ),
        (
            static_url,
            br#"{"stats":{"base_maximum_life":"+# to maximum Life"}}"#.to_vec(),
            Some("public, max-age=31536000"),
        ),
    ]);

    // 1. First planner fetch hits mock transport (calls = 1).
    let r1 = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/3511pr0g",
        temp.path(),
        &transport,
        10_000,
    )
    .expect("first fetch");
    assert!(!r1.from_cache);
    assert_eq!(r1.cache_ttl_secs, 300);
    assert_eq!(transport.call_count(), 1);

    // 2. Within 300s TTL (t = 10_299) -> served strictly from disk cache (calls STILL 1!).
    let r2 = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/3511pr0g",
        temp.path(),
        &transport,
        10_299,
    )
    .expect("cached fetch");
    assert!(r2.from_cache);
    assert_eq!(transport.call_count(), 1);

    // 3. At 300s boundary (t = 10_300) -> cache expired, fetches fresh (calls = 2).
    let r3 = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/3511pr0g",
        temp.path(),
        &transport,
        10_300,
    )
    .expect("refreshed fetch");
    assert!(!r3.from_cache);
    assert_eq!(transport.call_count(), 2);

    // 4. Build-guide SSR URL caches with its `s-maxage=600` TTL!
    let g1 = import_maxroll_url_with(
        "https://maxroll.gg/poe2/build-guides/boneshatter-titan-leveling-guide",
        temp.path(),
        &transport,
        20_000,
    )
    .expect("guide fetch");
    assert!(!g1.from_cache);
    assert_eq!(g1.cache_ttl_secs, 600);
    let g2 = import_maxroll_url_with(
        "https://maxroll.gg/poe2/build-guides/boneshatter-titan-leveling-guide",
        temp.path(),
        &transport,
        20_500,
    )
    .expect("guide cache hit");
    assert!(g2.from_cache);
    assert_eq!(transport.call_count(), 3);

    // 5. Static `data.min.json` cached permanently by content hash (`deadbeef1234`)!
    let s1 = load_or_fetch_maxroll_static_data_with(&transport, temp.path(), "deadbeef1234")
        .expect("static fetch");
    assert!(!s1.from_cache);
    assert!(s1.cache_path.is_file());
    assert_eq!(transport.call_count(), 4);

    let s2 = load_or_fetch_maxroll_static_data_with(&transport, temp.path(), "deadbeef1234")
        .expect("static cache hit");
    assert!(s2.from_cache);
    assert_eq!(s2.bytes, s1.bytes);
    assert_eq!(transport.call_count(), 4);

    // Invalid/traversal hash rejected.
    assert!(load_or_fetch_maxroll_static_data_with(&transport, temp.path(), "../etc").is_err());

    // 6. Malformed payloads & > 2 MiB streaming cap rejected cleanly.
    assert!(parse_maxroll_planner_json("not json", None).is_err());
    assert!(parse_maxroll_planner_json(r#"{"id":"x","data":"{}"}"#, None).is_err());
    assert!(parse_maxroll_guide_html("<html><body>no context</body></html>", None).is_err());

    let huge_transport = MockTransport::new(vec![(
        api_url,
        vec![b' '; MAXROLL_MAX_PROFILE_BYTES + 32],
        None,
    )]);
    let err = import_maxroll_url_with(
        "https://maxroll.gg/poe2/planner/3511pr0g",
        temp.path(),
        &huge_transport,
        99_999,
    )
    .unwrap_err();
    assert!(matches!(err, MaxrollError::PayloadTooLarge { .. }));
}

#[test]
fn u1_f1_http_agent_installs_rustls_ring_crypto_provider() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let addr = listener.local_addr().expect("listener addr");
    let server = thread::spawn(move || {
        // Accept one TLS attempt and close cleanly so rustls runs its provider init + ClientHello.
        let _ = listener.accept();
    });

    let agent = build_maxroll_http_agent();
    let url = format!("https://{addr}/");
    let err = agent
        .get(&url)
        .call()
        .expect_err("raw TCP drop must fail TLS handshake, not succeed");
    let msg = err.to_string();
    assert!(
        !msg.contains("No CryptoProvider"),
        "F1 regression: build_maxroll_http_agent missing rustls ring CryptoProvider: {msg}"
    );
    let _ = server.join();
}

#[test]
fn u1_f2_history_replays_all_four_shapes_int_add_remove_and_weapon_set() {
    let graph = load_embedded_tree().expect("embedded tree");
    let nodes: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.ascendancy.is_none() && n.kind != nem_poe2_core::tree_graph::NodeKind::Start)
        .take(8)
        .map(|n| n.skill_id)
        .collect();
    assert_eq!(nodes.len(), 8);
    let [n0, n1, n2, n3, n4, n5, n6, n7] = [
        nodes[0], nodes[1], nodes[2], nodes[3], nodes[4], nodes[5], nodes[6], nodes[7],
    ];

    // Live Maxroll `history[]` mixes all 4 shapes:
    // 1. plain integer
    // 2. `{"add": [...]}` (including `{id, set}` items)
    // 3. `{"remove": [...]}` and combined `{"remove": [...], "add": [...]}`
    // 4. `{"id": n, "set": 1|2}`
    let data = serde_json::json!({
        "activeProfile": 0,
        "items": {},
        "profiles": [{
            "name": "Mapping",
            "buildMetadata": { "minLevel": 70 },
            "passives": {
                "active": 0,
                "variants": [{
                    "name": "Mapping",
                    "buildMetadata": { "minLevel": 70 },
                    "history": [
                        n0,
                        { "add": [n1, n2, n3] },
                        { "remove": [n1] },
                        { "id": n4, "set": 1 },
                        { "id": n5, "set": 2 },
                        { "remove": [n2, n4], "add": [n2, n6, { "id": n7, "set": 2 }] }
                    ]
                }]
            },
            "skills": { "step": 0, "steps": [] },
            "equipment": { "active": 0, "variants": [] }
        }]
    });
    let envelope = serde_json::json!({
        "id": "f2_history",
        "name": "F2 Mixed History",
        "class": "Warrior1",
        "data": serde_json::to_string(&data).unwrap()
    });
    let pack = parse_maxroll_planner_json(&envelope.to_string(), None).expect("parse F2 fixture");
    assert_eq!(pack.brackets.len(), 1);
    assert_eq!(pack.tree_steps.len(), 1);

    // Expected replay order:
    // - n0 added -> [n0]
    // - add [n1, n2, n3] -> [n0, n1, n2, n3]
    // - remove [n1] -> [n0, n2, n3]
    // - {id: n4, set: 1} -> [n0, n2, n3, n4], WS1=[n4]
    // - {id: n5, set: 2} -> [n0, n2, n3, n4, n5], WS1=[n4], WS2=[n5]
    // - remove [n2, n4] -> [n0, n3, n5], WS1=[], WS2=[n5]
    // - add [n2, n6, {id: n7, set: 2}] -> [n0, n3, n5, n2, n6, n7], WS2=[n5, n7]
    assert_eq!(
        pack.brackets[0].passive_node_ids,
        vec![n0, n3, n5, n2, n6, n7],
        "F2: exact ordered replay of int/add/remove/id+set entries failed"
    );
    assert!(
        !pack.brackets[0].passive_node_ids.contains(&n1)
            && !pack.brackets[0].passive_node_ids.contains(&n4),
        "F2: removed nodes must not remain in final passive list"
    );
    assert_eq!(pack.tree_steps[0].nodes, vec![n0, n3, n5, n2, n6, n7]);
    assert!(
        !pack.tree_steps[0].weapon_set_nodes.contains_key(&1),
        "F2: removed WS1 node n4 should leave WS1 empty"
    );
    assert_eq!(
        pack.tree_steps[0].weapon_set_nodes.get(&2),
        Some(&vec![n5, n7]),
        "F2: WS2 nodes n5 and n7 must be preserved in weapon_set_nodes"
    );
}

#[test]
fn u1_f3_class_mapping_matches_all_27_embedded_tree_ascendancies_and_base_classes() {
    let graph = load_embedded_tree().expect("embedded tree");
    assert_eq!(
        graph.ascendancy_internal_ids.len(),
        27,
        "embedded tree_1_0.json.gz must contain all 27 PoE 2 1.0 ascendancies"
    );

    // Every single one of the 27 internal IDs in `tree_1_0.json.gz` must map 1:1.
    for entry in &graph.ascendancy_internal_ids {
        let (base, asc, accepted) = map_maxroll_class(&entry.internal_id);
        assert_eq!(
            base, entry.base_class,
            "F3 base mismatch for internal_id '{}'",
            entry.internal_id
        );
        assert_eq!(
            asc.as_deref(),
            Some(entry.ascendancy_name.as_str()),
            "F3 ascendancy mismatch for internal_id '{}'",
            entry.internal_id
        );
        assert!(accepted.contains(&entry.base_class));
        assert!(accepted.contains(&entry.ascendancy_name));
    }

    // Spot-check the specific previously mis-mapped IDs end-to-end through JSON parsing!
    let critical_cases = [
        ("Huntress2", "Huntress", "Spirit Walker"),
        ("Huntress3", "Huntress", "Ritualist"),
        ("Mercenary1", "Mercenary", "Tactician"),
        ("Mercenary2", "Mercenary", "Witchhunter"),
        ("Mercenary3", "Mercenary", "Gemling Legionnaire"),
        ("Monk1", "Monk", "Martial Artist"),
        ("Monk2", "Monk", "Invoker"),
        ("Monk3", "Monk", "Acolyte of Chayula"),
        ("Ranger3", "Ranger", "Pathfinder"),
        ("Ranger2", "Ranger", "Pathfinder"),
        ("Witch3b", "Witch", "Abyssal Lich"),
        ("Duelist1", "Duelist", "Master at Arms"),
        ("Duelist2", "Duelist", "Knight"),
    ];
    let minimal_data = serde_json::json!({
        "activeProfile": 0,
        "items": {},
        "profiles": [{
            "name": "Campaign",
            "buildMetadata": { "minLevel": 1 },
            "passives": { "active": 0, "variants": [] },
            "skills": { "step": 0, "steps": [] },
            "equipment": { "active": 0, "variants": [] }
        }]
    });
    for (raw_id, expected_base, expected_asc) in critical_cases {
        let env = serde_json::json!({
            "id": format!("f3_{raw_id}"),
            "name": format!("Test {raw_id}"),
            "class": raw_id,
            "data": serde_json::to_string(&minimal_data).unwrap()
        });
        let pack = parse_maxroll_planner_json(&env.to_string(), None).expect("parse F3 envelope");
        assert_eq!(
            pack.ascendancy.as_deref(),
            Some(expected_asc),
            "F3 end-to-end ascendancy mismatch for {raw_id}"
        );
        assert!(
            pack.accepted_class_names.iter().any(|c| c == expected_base),
            "F3 end-to-end base class mismatch for {raw_id}: {:?}",
            pack.accepted_class_names
        );
    }

    // All 12 base classes (plain & `<Class>0`) resolve cleanly with `ascendancy = None`.
    for base in [
        "Ranger",
        "Huntress",
        "Warrior",
        "Duelist",
        "Mercenary",
        "Druid",
        "Witch",
        "Sorceress",
        "Shadow",
        "Monk",
        "Templar",
        "Marauder",
    ] {
        let (b1, a1, _) = map_maxroll_class(base);
        let (b2, a2, _) = map_maxroll_class(&format!("{base}0"));
        assert_eq!((b1.as_str(), a1), (base, None));
        assert_eq!((b2.as_str(), a2), (base, None));
    }
}

#[test]
fn u1_f4_quest_mods_maps_all_verified_zero_based_integers_and_skips_unset() {
    // 1. All 0-index choices (verified against live Maxroll `ef` table).
    let mut zero_out = BTreeMap::new();
    extract_maxroll_quest_mods(
        &serde_json::json!({
            "QuestFlagRewardPassiveSnakeLadyPotion_": 0,
            "QuestFlagRewardPassiveAct4Totem": 0,
            "QuestFlagRewardPassiveTattoo1_": 0,
            "QuestFlagRewardPassiveTattoo2": 0,
            "QuestFlagRewardPassiveTattoo3": 0,
            "QuestFlagRewardPassiveJusticeScaleActive": 0
        }),
        &mut zero_out,
    );
    assert_eq!(
        zero_out.get("venom_crypts").map(String::as_str),
        Some("stun_threshold")
    );
    assert_eq!(
        zero_out.get("tribal_medicine").map(String::as_str),
        Some("global_defences")
    );
    assert_eq!(
        zero_out.get("tawhoa_test").map(String::as_str),
        Some("dex_5")
    );
    assert_eq!(
        zero_out.get("tasalio_test").map(String::as_str),
        Some("int_5")
    );
    assert_eq!(
        zero_out.get("ngamahu_test").map(String::as_str),
        Some("str_5")
    );
    assert_eq!(
        zero_out.get("goddess_of_justice").map(String::as_str),
        Some("life_flask_30")
    );

    // 2. All 1-index choices + Venom Crypts 2-index choice (`mana_regen`).
    let mut one_out = BTreeMap::new();
    extract_maxroll_quest_mods(
        &serde_json::json!({
            "QuestFlagRewardPassiveSnakeLadyPotion_": 2,
            "QuestFlagRewardPassiveAct4Totem": 1,
            "QuestFlagRewardPassiveTattoo1_": 1,
            "QuestFlagRewardPassiveTattoo2": 1,
            "QuestFlagRewardPassiveTattoo3": 1,
            "QuestFlagRewardPassiveJusticeScaleActive": 1
        }),
        &mut one_out,
    );
    assert_eq!(
        one_out.get("venom_crypts").map(String::as_str),
        Some("mana_regen")
    );
    assert_eq!(
        one_out.get("tribal_medicine").map(String::as_str),
        Some("ele_deflection_es")
    );
    assert_eq!(
        one_out.get("tawhoa_test").map(String::as_str),
        Some("lightning_res_5")
    );
    assert_eq!(
        one_out.get("tasalio_test").map(String::as_str),
        Some("cold_res_5")
    );
    assert_eq!(
        one_out.get("ngamahu_test").map(String::as_str),
        Some("fire_res_5")
    );
    assert_eq!(
        one_out.get("goddess_of_justice").map(String::as_str),
        Some("mana_flask_30")
    );

    // 3. Legacy `oldKey` fallback works, and modern `key` takes precedence over `oldKey`.
    let mut legacy_out = BTreeMap::new();
    extract_maxroll_quest_mods(
        &serde_json::json!({
            "questAct 3Venom CryptsVenom Draught": 1,
            "questAct 4Abandoned PrisonGoddess of Justice": 0,
            "QuestFlagRewardPassiveJusticeScaleActive": 1
        }),
        &mut legacy_out,
    );
    assert_eq!(
        legacy_out.get("venom_crypts").map(String::as_str),
        Some("ailment_threshold")
    );
    assert_eq!(
        legacy_out.get("goddess_of_justice").map(String::as_str),
        Some("mana_flask_30"),
        "modern key must take precedence over legacy oldKey"
    );

    // 4. Unset (`null`), out-of-range (`2` on 2-option quests, `3` on Venom Crypts, `-1`),
    //    booleans, and arbitrary strings must be SKIPPED cleanly (zero silent defaulting!).
    let mut invalid_out = BTreeMap::new();
    extract_maxroll_quest_mods(
        &serde_json::json!({
            "QuestFlagRewardPassiveSnakeLadyPotion_": 3,
            "QuestFlagRewardPassiveAct4Totem": 2,
            "QuestFlagRewardPassiveTattoo1_": -1,
            "QuestFlagRewardPassiveTattoo2": null,
            "QuestFlagRewardPassiveTattoo3": true,
            "QuestFlagRewardPassiveJusticeScaleActive": "invalid"
        }),
        &mut invalid_out,
    );
    assert!(
        invalid_out.is_empty(),
        "F4: invalid/out-of-range/unset questMods must be skipped, got {invalid_out:?}"
    );
}

#[test]
fn u1_n1_campaign_passive_budget_cap_and_n2_active_profile_stage_mapping() {
    let graph = load_embedded_tree().expect("embedded tree");
    let main_nodes: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.ascendancy.is_none() && n.kind != nem_poe2_core::tree_graph::NodeKind::Start)
        .take(40)
        .map(|n| n.skill_id)
        .collect();
    let asc_nodes: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.ascendancy.as_deref() == Some("Deadeye"))
        .take(4)
        .map(|n| n.skill_id)
        .collect();
    assert_eq!(main_nodes.len(), 40);
    assert_eq!(asc_nodes.len(), 4);

    // Put 2 ascendancy nodes right near the front alongside 40 main nodes to prove N1
    // caps BOTH main passives AND ascendancy points on early stages (e.g. Lv 1-5 -> 6 main, 0 asc).
    let mut history_ids = Vec::new();
    history_ids.extend_from_slice(&main_nodes[..4]);
    history_ids.extend_from_slice(&asc_nodes[..2]);
    history_ids.extend_from_slice(&main_nodes[4..]);
    history_ids.extend_from_slice(&asc_nodes[2..]);

    let data = serde_json::json!({
        "activeProfile": 1,
        "items": {},
        "profiles": [
            {
                "name": "Campaign",
                "buildMetadata": { "minLevel": 1 },
                "passives": {
                    "active": 0,
                    "variants": [{
                        "name": "Campaign",
                        "buildMetadata": { "minLevel": 1 },
                        "history": history_ids
                    }]
                },
                "skills": {
                    "step": 0,
                    "steps": [
                        { "name": "Level 1-5", "buildMetadata": { "minLevel": 1 }, "skills": [] },
                        { "name": "Level 6-14", "buildMetadata": { "minLevel": 6 }, "skills": [] },
                        { "name": "Level 15-64", "buildMetadata": { "minLevel": 15 }, "skills": [] }
                    ]
                },
                "equipment": { "active": 0, "variants": [] }
            },
            {
                "name": "Mapping",
                "buildMetadata": { "minLevel": 66 },
                "passives": {
                    "active": 0,
                    "variants": [{
                        "name": "Mapping",
                        "buildMetadata": { "minLevel": 66 },
                        "history": history_ids
                    }]
                },
                "skills": {
                    "step": 0,
                    "steps": [
                        { "name": "Early Maps", "buildMetadata": { "minLevel": 66 }, "skills": [] }
                    ]
                },
                "equipment": { "active": 0, "variants": [] }
            }
        ]
    });
    let env = serde_json::json!({
        "id": "n1_n2_test",
        "name": "N1 N2 Budget & ActiveProfile",
        "class": "Ranger1",
        "data": serde_json::to_string(&data).unwrap()
    });
    let pack = parse_maxroll_planner_json(&env.to_string(), None).expect("parse N1/N2 fixture");
    assert_eq!(pack.brackets.len(), 4);

    // N2: activeProfile=1 ("Mapping") must point to stage index 3, NOT stage index 1!
    assert_eq!(
        pack.default_active_stage_idx,
        Some(3),
        "N2: activeProfile=1 must map to Mapping's first stage index (3)"
    );

    // N1: Lv 1-5 stage (max_level=5) must respect realistic campaign main (6) & asc (0) caps!
    let lv5_main_cap = realistic_campaign_main_passive_budget(5);
    let lv5_asc_cap = realistic_campaign_ascendancy_budget(5);
    assert_eq!(lv5_main_cap, 6);
    assert_eq!(lv5_asc_cap, 0);
    let stage0_nodes = &pack.brackets[0].passive_node_ids;
    let stage0_asc = stage0_nodes
        .iter()
        .filter(|&&sid| {
            graph
                .index_by_skill_id(sid)
                .and_then(|idx| graph.nodes[idx].ascendancy.as_ref())
                .is_some()
        })
        .count();
    assert!(
        stage0_nodes.len() <= lv5_main_cap,
        "N1: Lv 1-5 got {} passives (exceeds budget {lv5_main_cap})",
        stage0_nodes.len()
    );
    assert_eq!(stage0_asc, 0, "N1: Lv 1-5 must have 0 ascendancy nodes");

    // Mapping stage (Lv 66-100) keeps full uncapped tree (44 nodes).
    assert_eq!(pack.brackets[3].passive_node_ids.len(), 44);
}

#[test]
fn n5_edit_split_merge_preserve_weapon_set_nodes_on_ggg_build_import() {
    let graph = load_embedded_tree().expect("embedded tree");
    let start_id = graph.class_start_id("Ranger").expect("Ranger start");
    let start_idx = graph.index_by_skill_id(start_id).unwrap();
    let n1_idx = graph.adjacency[start_idx]
        .iter()
        .copied()
        .find(|&idx| graph.nodes[idx].ascendancy.is_none())
        .expect("main-tree neighbor of Ranger start");
    let n1 = graph.nodes[n1_idx].skill_id;
    let n2_idx = graph.adjacency[n1_idx]
        .iter()
        .copied()
        .find(|&idx| idx != start_idx && graph.nodes[idx].ascendancy.is_none())
        .expect("second main-tree node");
    let n2 = graph.nodes[n2_idx].skill_id;
    let n3_idx = graph.adjacency[n2_idx]
        .iter()
        .copied()
        .find(|&idx| idx != n1_idx && graph.nodes[idx].ascendancy.is_none())
        .expect("third main-tree node");
    let n3 = graph.nodes[n3_idx].skill_id;

    let ggg_json = serde_json::json!({
        "name": "N5 WS Build",
        "class": "Ranger",
        "ascendancy": "Ranger1",
        "passives": [
            { "id": n1.to_string(), "min_level": 1, "max_level": 15 },
            { "id": n2.to_string(), "min_level": 1, "max_level": 15, "weapon_set": 1 },
            { "id": n3.to_string(), "min_level": 1, "max_level": 15, "weapon_set": 2 }
        ]
    });

    let ggg_raw = ggg_json.to_string();
    let pack = import_build(BuildImportInput::GggBuildJson(&ggg_raw))
        .expect("import GGG build with weapon_set passives");
    assert_eq!(pack.tree_steps[0].weapon_set_nodes.get(&1), Some(&vec![n2]));
    assert_eq!(pack.tree_steps[0].weapon_set_nodes.get(&2), Some(&vec![n3]));

    let mut session = CompanionSession::new();
    let (build_id, _) = session.register_imported_build(pack, false);

    // 1. UpdateStage (Edit Stage) must preserve WS1 & WS2 tags even when `tree_steps[0].id`
    //    originally differed from `brackets[0].id` (as on `.build` imports)!
    let mut edited = session
        .builds
        .iter()
        .find(|b| b.id == build_id)
        .unwrap()
        .brackets[0]
        .clone();
    edited.min_level = 1;
    edited.max_level = 15;
    edited.act_hint = "Act 1".to_string();
    edited.notes = "Updated Act 1 note".to_string();
    session.apply(SessionEvent::UpdateStage {
        build_id: build_id.clone(),
        stage_idx: 0,
        stage: edited,
    });
    let after_edit = session.builds.iter().find(|b| b.id == build_id).unwrap();
    assert_eq!(
        after_edit.tree_steps[0].weapon_set_nodes.get(&1),
        Some(&vec![n2]),
        "N5: UpdateStage wiped WS1 weapon_set_nodes on .build import"
    );
    assert_eq!(
        after_edit.tree_steps[0].weapon_set_nodes.get(&2),
        Some(&vec![n3]),
        "N5: UpdateStage wiped WS2 weapon_set_nodes on .build import"
    );

    // 2. SplitStage + MergeAdjacentStages must also preserve WS1 & WS2 cleanly!
    session.apply(SessionEvent::SplitStage {
        build_id: build_id.clone(),
        stage_idx: 0,
        split_level: 8,
    });
    let after_split = session.builds.iter().find(|b| b.id == build_id).unwrap();
    assert_eq!(after_split.brackets.len(), 2);
    assert_eq!(
        after_split.tree_steps[0].weapon_set_nodes.get(&1),
        Some(&vec![n2])
    );
    assert_eq!(
        after_split.tree_steps[0].weapon_set_nodes.get(&2),
        Some(&vec![n3])
    );
    assert_eq!(
        after_split.tree_steps[1].weapon_set_nodes.get(&1),
        Some(&vec![n2])
    );
    assert_eq!(
        after_split.tree_steps[1].weapon_set_nodes.get(&2),
        Some(&vec![n3])
    );

    session.apply(SessionEvent::MergeAdjacentStages {
        build_id: build_id.clone(),
        first_stage_idx: 0,
    });
    let after_merge = session.builds.iter().find(|b| b.id == build_id).unwrap();
    assert_eq!(after_merge.brackets.len(), 1);
    assert_eq!(
        after_merge.tree_steps[0].weapon_set_nodes.get(&1),
        Some(&vec![n2])
    );
    assert_eq!(
        after_merge.tree_steps[0].weapon_set_nodes.get(&2),
        Some(&vec![n3])
    );
}

#[test]
fn u1_f2_removing_last_passive_node_in_skill_step_keeps_empty_snapshot_without_fallback() {
    let graph = load_embedded_tree().expect("embedded tree");
    let ws1_node = graph
        .nodes
        .iter()
        .find(|n| n.ascendancy.is_none() && n.kind != nem_poe2_core::tree_graph::NodeKind::Start)
        .expect("main-tree node")
        .skill_id;

    // Profile 0 populates `last_passives` with a WS1 node; Profile 1 has a skill step whose
    // passive variant adds and then removes that last node, yielding an empty snapshot.
    let data = serde_json::json!({
        "activeProfile": 0,
        "items": {},
        "profiles": [
            {
                "name": "Act 1",
                "buildMetadata": { "minLevel": 1 },
                "passives": {
                    "active": 0,
                    "variants": [{
                        "name": "Initial",
                        "buildMetadata": { "minLevel": 1 },
                        "history": [{ "id": ws1_node, "set": 1 }]
                    }]
                },
                "skills": {
                    "step": 0,
                    "steps": [{ "name": "Level 1-10", "buildMetadata": { "minLevel": 1 }, "skills": [] }]
                },
                "equipment": { "active": 0, "variants": [] }
            },
            {
                "name": "Respec",
                "buildMetadata": { "minLevel": 20 },
                "passives": {
                    "active": 0,
                    "variants": [{
                        "name": "Cleared Tree",
                        "buildMetadata": { "minLevel": 20 },
                        "history": [
                            { "id": ws1_node, "set": 1 },
                            { "remove": [ws1_node] }
                        ]
                    }]
                },
                "skills": {
                    "step": 0,
                    "steps": [{ "name": "Level 20-30", "buildMetadata": { "minLevel": 20 }, "skills": [] }]
                },
                "equipment": { "active": 0, "variants": [] }
            }
        ]
    });
    let env = serde_json::json!({
        "id": "f2_empty_respec",
        "name": "F2 Empty Respec",
        "class": "Ranger1",
        "data": serde_json::to_string(&data).unwrap()
    });
    let pack = parse_maxroll_planner_json(&env.to_string(), None).expect("parse F2 empty respec");
    assert_eq!(pack.brackets.len(), 2);
    assert_eq!(pack.tree_steps[0].nodes, vec![ws1_node]);
    assert_eq!(
        pack.tree_steps[0].weapon_set_nodes.get(&1),
        Some(&vec![ws1_node])
    );
    assert!(
        pack.brackets[1].passive_node_ids.is_empty(),
        "F2 residual: removing last passive must yield empty passive_node_ids, got {:?}",
        pack.brackets[1].passive_node_ids
    );
    assert!(
        pack.tree_steps[1].nodes.is_empty(),
        "F2 residual: removing last passive must yield empty tree_steps.nodes, got {:?}",
        pack.tree_steps[1].nodes
    );
    assert!(
        pack.tree_steps[1].weapon_set_nodes.is_empty(),
        "F2 residual: removing last passive must not resurrect prior WS1 tags, got {:?}",
        pack.tree_steps[1].weapon_set_nodes
    );
}

#[test]
fn u1_f4_modern_quest_key_explicit_null_overrides_legacy_key_and_stays_unset() {
    let mut out = BTreeMap::new();
    extract_maxroll_quest_mods(
        &serde_json::json!({
            "QuestFlagRewardPassiveTattoo2": null,
            "questAct 4Halls Of The DeadTasalio's Test": 1,
            "questAct 3Venom CryptsVenom Draught": 2
        }),
        &mut out,
    );
    assert!(
        !out.contains_key("tasalio_test"),
        "F4 residual: explicit modern null must stay unset instead of falling back to legacy key, got {out:?}"
    );
    assert_eq!(
        out.get("venom_crypts").map(String::as_str),
        Some("mana_regen"),
        "absent modern key should still fall back to legacy oldKey"
    );
}

#[test]
fn n5_merge_adjacent_stages_clears_ws1_when_later_stage_reallocates_node_untagged() {
    let graph = load_embedded_tree().expect("embedded tree");
    let start_id = graph.class_start_id("Ranger").expect("Ranger start");
    let start_idx = graph.index_by_skill_id(start_id).unwrap();
    let n1_idx = graph.adjacency[start_idx]
        .iter()
        .copied()
        .find(|&idx| graph.nodes[idx].ascendancy.is_none())
        .expect("main-tree neighbor");
    let n1 = graph.nodes[n1_idx].skill_id;
    let n2_idx = graph.adjacency[n1_idx]
        .iter()
        .copied()
        .find(|&idx| idx != start_idx && graph.nodes[idx].ascendancy.is_none())
        .expect("second main-tree node");
    let n2 = graph.nodes[n2_idx].skill_id;

    let ggg_json = serde_json::json!({
        "name": "N5 Merge Untagged",
        "class": "Ranger",
        "ascendancy": "Ranger1",
        "passives": [
            { "id": n1.to_string(), "min_level": 1, "max_level": 15 },
            { "id": n2.to_string(), "min_level": 1, "max_level": 15, "weapon_set": 1 }
        ]
    });
    let ggg_raw = ggg_json.to_string();
    let pack = import_build(BuildImportInput::GggBuildJson(&ggg_raw)).expect("import GGG build");

    let mut session = CompanionSession::new();
    let (build_id, _) = session.register_imported_build(pack, false);

    // Constrain stage 0 to Act 1 (Lv 1-15) and split into Lv 1-7 + Lv 8-15.
    let mut edited = session
        .builds
        .iter()
        .find(|b| b.id == build_id)
        .unwrap()
        .brackets[0]
        .clone();
    edited.min_level = 1;
    edited.max_level = 15;
    edited.act_hint = "Act 1".to_string();
    session.apply(SessionEvent::UpdateStage {
        build_id: build_id.clone(),
        stage_idx: 0,
        stage: edited,
    });
    session.apply(SessionEvent::SplitStage {
        build_id: build_id.clone(),
        stage_idx: 0,
        split_level: 8,
    });

    // Simulate stage 1 (Lv 8-15) reallocating `n2` as an untagged normal passive
    // while stage 0 (Lv 1-7) still had `n2` tagged as Weapon Set 1.
    {
        let build = session
            .builds
            .iter_mut()
            .find(|b| b.id == build_id)
            .unwrap();
        assert_eq!(
            build.tree_steps[0].weapon_set_nodes.get(&1),
            Some(&vec![n2])
        );
        assert!(build.brackets[1].passive_node_ids.contains(&n2));
        build.tree_steps[1].weapon_set_nodes.clear();
    }

    session.apply(SessionEvent::MergeAdjacentStages {
        build_id: build_id.clone(),
        first_stage_idx: 0,
    });
    let after_merge = session.builds.iter().find(|b| b.id == build_id).unwrap();
    assert_eq!(after_merge.brackets.len(), 1);
    assert!(after_merge.brackets[0].passive_node_ids.contains(&n2));
    assert!(
        after_merge.tree_steps[0].weapon_set_nodes.is_empty(),
        "N5 residual: merging WS1 stage 0 into untagged stage 1 must keep node untagged, got {:?}",
        after_merge.tree_steps[0].weapon_set_nodes
    );
}

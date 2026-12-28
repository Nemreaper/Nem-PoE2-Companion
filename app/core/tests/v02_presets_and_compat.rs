use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use nem_poe2_core::{
    BuildPack, BuildSource, CompanionSession, GearSlot, LevelBracket, LogEvent, LogTailer,
    PassiveMilestone, PlayerSlot, STATE_FILENAME, STATE_SCHEMA_VERSION, SessionEffect,
    SessionEvent, SkillLink, bundled_build_pack_by_id, bundled_build_packs, load_embedded_tree,
    load_session, parse_client_log_line, save_session_atomic,
};
use tempfile::TempDir;

#[test]
fn bundled_packs_match_live_maxroll_21_brackets_connectivity_9_slots_and_zero_stale_ea_gems() {
    let graph = load_embedded_tree().expect("embedded PoE 2 1.0 tree graph");
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);
    assert_eq!(packs.iter().map(|p| p.brackets.len()).sum::<usize>(), 28);

    let stale_ea_gems = [
        "Martial Tempo",
        "Glaciation",
        "Hourglass",
        "Cold Infusion",
        "Concentrated Effect",
        "Enormity",
    ];

    struct ExpectedPackMeta {
        id: &'static str,
        name: &'static str,
        author: &'static str,
        base_class: &'static str,
        ascendancy: &'static str,
        ranges: &'static [(u8, u8)],
        snap_counts: &'static [usize],
    }

    let expected_meta = [
        ExpectedPackMeta {
            id: "david_assassin",
            name: "Eclipse Blade of Night Assassin",
            author: "milkybk_",
            base_class: "Shadow",
            ascendancy: "Assassin",
            ranges: &[
                (1, 15),
                (16, 32),
                (33, 45),
                (46, 53),
                (54, 60),
                (61, 65),
                (66, 84),
                (85, 94),
                (95, 100),
            ],
            snap_counts: &[18, 41, 60, 72, 83, 90, 123, 130, 128],
        },
        ExpectedPackMeta {
            id: "dj_huntress",
            name: "Minion Army Spirit Walker",
            author: "Helm Breaker",
            base_class: "Huntress",
            ascendancy: "Spirit Walker",
            ranges: &[
                (1, 15),
                (16, 21),
                (22, 32),
                (33, 45),
                (46, 53),
                (54, 60),
                (61, 65),
                (66, 84),
                (85, 89),
                (90, 100),
            ],
            snap_counts: &[18, 28, 41, 60, 74, 85, 94, 116, 132, 132],
        },
        ExpectedPackMeta {
            id: "david_deadeye",
            name: "Ice Shot Arrow Deadeye",
            author: "aer0",
            base_class: "Ranger",
            ascendancy: "Deadeye",
            ranges: &[
                (1, 5),
                (6, 15),
                (16, 32),
                (33, 45),
                (46, 53),
                (54, 60),
                (61, 65),
                (66, 89),
                (90, 100),
            ],
            snap_counts: &[6, 18, 41, 60, 74, 85, 94, 131, 131],
        },
    ];

    for meta in expected_meta {
        let ExpectedPackMeta {
            id,
            name,
            author,
            base_class,
            ascendancy,
            ranges: expected_ranges,
            snap_counts,
        } = meta;
        let pack = bundled_build_pack_by_id(id).expect("bundled pack present");
        assert_eq!(pack.name, name);
        assert_eq!(pack.author, author);
        assert_eq!(pack.ascendancy.as_deref(), Some(ascendancy));
        assert!(
            pack.source_url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://maxroll.gg/poe2/build-guides/"))
        );
        assert_eq!(pack.brackets.len(), expected_ranges.len());

        let ranges: Vec<(u8, u8)> = pack
            .brackets
            .iter()
            .map(|b| (b.min_level, b.max_level))
            .collect();
        assert_eq!(ranges.as_slice(), expected_ranges);

        // Clamp check for F7.
        assert_eq!(pack.clamp_bracket_index(0), 0);
        assert_eq!(pack.clamp_bracket_index(99), pack.brackets.len() - 1);

        for (b_idx, bracket) in pack.brackets.iter().enumerate() {
            assert_eq!(
                bracket.passive_node_ids.len(),
                snap_counts[b_idx],
                "{id} b{} snapshot count mismatch",
                b_idx + 1
            );
            graph
                .validate_connected_path(base_class, Some(ascendancy), &bracket.passive_node_ids)
                .unwrap_or_else(|e| {
                    panic!("{id} b{} failed validate_connected_path: {e}", b_idx + 1)
                });

            for &nid in &bracket.passive_node_ids {
                assert!(
                    graph.index_by_skill_id(nid).is_some(),
                    "{id} b{} contains unresolved passive ID {nid}",
                    b_idx + 1
                );
            }
            for ms in &bracket.passive_priority {
                assert!(!ms.passive_ids.is_empty());
                for &pid in &ms.passive_ids {
                    assert!(
                        bracket.passive_node_ids.contains(&pid),
                        "{id} milestone {} ID {pid} must exist in bracket snapshot",
                        ms.id
                    );
                }
            }

            // All 9 GearSlots present in canonical order on every bracket.
            let slots: Vec<GearSlot> = bracket.gear_priorities.iter().map(|g| g.slot).collect();
            assert_eq!(
                slots,
                GearSlot::ALL.to_vec(),
                "{id} b{} must contain all 9 GearSlots in canonical order",
                b_idx + 1
            );
            assert!(!bracket.skill_links.is_empty());

            // F1: Zero stale Early Access gem names anywhere across all 21 brackets.
            for link in &bracket.skill_links {
                for stale in stale_ea_gems {
                    assert!(
                        !link.primary_gem.contains(stale),
                        "stale EA gem '{stale}' found in {id} b{} primary '{}'",
                        b_idx + 1,
                        link.primary_gem
                    );
                    for sup in &link.support_gems {
                        assert!(
                            !sup.contains(stale),
                            "stale EA gem '{stale}' found in {id} b{} support '{sup}'",
                            b_idx + 1
                        );
                    }
                }
            }
            for sp in &bracket.spirit_gem_entries {
                for stale in stale_ea_gems {
                    assert!(
                        !sp.name.contains(stale),
                        "stale EA gem '{stale}' found in {id} b{} spirit '{}'",
                        b_idx + 1,
                        sp.name
                    );
                    for sup in &sp.support_gems {
                        assert!(
                            !sup.contains(stale),
                            "stale EA gem '{stale}' found in {id} b{} spirit support '{sup}'",
                            b_idx + 1
                        );
                    }
                }
            }
        }
    }

    // D5: Passing base class "Shadow" (NOT "Assassin") resolves Shadow switchable override on 4157.
    let idx_4157 = graph.index_by_skill_id(4157).unwrap();
    let (eff_name, _) = graph.effective_node(idx_4157, "Shadow", Some("Assassin"));
    assert_eq!(eff_name, "Critical Damage");

    // Verify key live Maxroll 1.0 setups & uniques across all 3 packs.
    let deadeye = bundled_build_pack_by_id("david_deadeye").unwrap();
    // Deadeye Act 2 (b2, Lv 6-14) carries live 1.0 gems Rapid Attacks I, Cold Attunement, Ice Bite I.
    assert!(deadeye.brackets[1].skill_links.iter().any(|l| {
        l.primary_gem == "Lightning Arrow"
            && l.support_gems.contains(&"Rapid Attacks I".to_string())
    }));
    assert!(deadeye.brackets[1].skill_links.iter().any(|l| {
        l.primary_gem == "Freezing Salvo"
            && l.support_gems.contains(&"Cold Attunement".to_string())
            && l.support_gems.contains(&"Ice Bite I".to_string())
    }));
    assert_eq!(
        deadeye.brackets[7]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::BodyArmour)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Hyrri's Ire")
    );
    assert_eq!(
        deadeye.brackets[8]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::Offhand)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Cadiro's Gambit")
    );

    let assassin = bundled_build_pack_by_id("david_assassin").unwrap();
    assert_eq!(
        assassin.brackets[7]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::Offhand)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Belmund's Bane")
    );
    assert_eq!(
        assassin.brackets[8]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::Belt)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Mageblood")
    );

    let huntress = bundled_build_pack_by_id("dj_huntress").unwrap();
    // Spirit Walker b1 starts Crossbow, b3 swaps to Minions with Enfolding Dawn, b9 Mid CI preserves 2x Tame Beast.
    assert!(
        huntress.brackets[0]
            .skill_links
            .iter()
            .any(|l| l.primary_gem == "Crossbow Shot")
    );
    assert_eq!(
        huntress.brackets[2]
            .gear_priorities
            .iter()
            .find(|g| g.slot == GearSlot::BodyArmour)
            .and_then(|g| g.leveling_unique.as_deref()),
        Some("Enfolding Dawn")
    );
    let mid_ci_tame_beasts: Vec<_> = huntress.brackets[8]
        .spirit_gem_entries
        .iter()
        .filter(|s| s.name == "Tame Beast (Companion)")
        .collect();
    assert_eq!(
        mid_ci_tame_beasts.len(),
        2,
        "Spirit Walker Mid CI must preserve both Tame Beast setups"
    );
    assert!(
        mid_ci_tame_beasts[0]
            .support_gems
            .contains(&"Tangmazu's Thurible".to_string())
    );
    assert!(
        mid_ci_tame_beasts[1]
            .support_gems
            .contains(&"Minion Splash II".to_string())
    );
}

#[test]
fn spirit_walker_starter_matches_ascendancy_level_ups() {
    let mut session = CompanionSession::new(PlayerSlot::Dj);
    assert_eq!(session.active_build_id, "minion_army_spirit_walker");
    assert_eq!(
        session.local_status.build_name.as_deref(),
        Some("Minion Army Spirit Walker")
    );

    let effects = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "SpiritHero".to_string(),
        class_name: "Spirit Walker".to_string(),
        level: 22,
    }));
    assert_eq!(session.local_status.level, 22);
    assert_eq!(
        session.local_status.class_name.as_deref(),
        Some("Spirit Walker")
    );
    // Lv 22 enters b3 (Minions Lv 22-32, index 2).
    assert_eq!(session.active_bracket_index(), Some(2));
    assert!(effects.contains(&SessionEffect::BracketAdvanced {
        build_id: "minion_army_spirit_walker".to_string(),
        bracket_index: 2,
        min_level: 22,
        max_level: 32,
    }));
}

#[test]
fn real_poe2_1_0_string_id_allocate_unallocate_and_manual_toggle_update_live_passives() {
    let alloc_lines = [
        "2026/12/25 21:00:01 100001 1a2b3c4d [INFO Client 9001] Successfully allocated passive skill id: projectiles15, name: Projectile Damage",
        "2026/12/25 21:00:02 100002 1a2b3c4d [INFO Client 9001] Successfully allocated passive skill id: projectiles22, name: Projectile Damage",
        "2026/12/25 21:00:03 100003 1a2b3c4d [INFO Client 9001] Successfully allocated passive skill id: projectiles8, name: Projectile Damage",
        "2026/12/25 21:00:04 100004 1a2b3c4d [INFO Client 9001] Successfully allocated passive skill id: attack35, name: Attack Damage",
    ];
    let unalloc_line = "2026/12/25 21:01:00 100100 1a2b3c4d [INFO Client 9001] Successfully unallocated passive skill id: attack35, name: Attack Damage";

    let ev0 = parse_client_log_line(alloc_lines[0]).expect("parse projectiles15");
    assert_eq!(
        ev0,
        LogEvent::PassiveAllocatedByStringId {
            string_id: "projectiles15".to_string(),
            name: "Projectile Damage".to_string(),
        }
    );
    let unalloc_ev = parse_client_log_line(unalloc_line).expect("parse attack35 unalloc");
    assert_eq!(
        unalloc_ev,
        LogEvent::PassiveUnallocatedByStringId {
            string_id: "attack35".to_string(),
            name: "Attack Damage".to_string(),
        }
    );

    // Numeric legacy line still parses as PassiveAllocated.
    assert_eq!(
        parse_client_log_line(
            "2026/12/25 21:02:00 100200 1a2b3c4d [INFO Client 9001] Successfully allocated passive skill id: 10101, name: Blur"
        ),
        Some(LogEvent::PassiveAllocated {
            skill_id: 10101,
            name: "Blur".to_string(),
        })
    );

    // Spoofed chat lines are rejected for both allocate and unallocate.
    assert_eq!(
        parse_client_log_line(
            "2026/12/25 21:02:01 100201 1a2b3c4d [INFO Client 9001] #Global: Successfully allocated passive skill id: projectiles15, name: Projectile Damage"
        ),
        None
    );
    assert_eq!(
        parse_client_log_line(
            "2026/12/25 21:02:02 100202 1a2b3c4d [INFO Client 9001] %Party: Successfully unallocated passive skill id: attack35, name: Attack Damage"
        ),
        None
    );

    // F9: String IDs containing '+' or special suffixes (e.g. spell_suppression11+) parse cleanly.
    assert_eq!(
        parse_client_log_line(
            "2026/12/25 21:02:03 100203 1a2b3c4d [INFO Client 9001] Successfully allocated passive skill id: spell_suppression11+, name: Spell Suppression"
        ),
        Some(LogEvent::PassiveAllocatedByStringId {
            string_id: "spell_suppression11+".to_string(),
            name: "Spell Suppression".to_string(),
        })
    );
    assert_eq!(
        parse_client_log_line(
            "2026/12/25 21:02:04 100204 1a2b3c4d [INFO Client 9001] Successfully unallocated passive skill id: spell_suppression11+, name: Spell Suppression"
        ),
        Some(LogEvent::PassiveUnallocatedByStringId {
            string_id: "spell_suppression11+".to_string(),
            name: "Spell Suppression".to_string(),
        })
    );

    let graph = load_embedded_tree().unwrap();
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_p22 = graph.node_by_string_id("projectiles22").unwrap().skill_id;
    let id_p8 = graph.node_by_string_id("projectiles8").unwrap().skill_id;
    let id_a35 = graph.node_by_string_id("attack35").unwrap().skill_id;

    let mut session = CompanionSession::new(PlayerSlot::David);
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });

    // F1: Before any local LevelUp establishes a matching local build, passive lines are dropped.
    let pre_level_ev = parse_client_log_line(alloc_lines[0]).unwrap();
    assert!(session.apply(SessionEvent::Log(pre_level_ev)).is_empty());
    assert!(session.live_allocated_passives.is_empty());

    // Local Ranger/Deadeye LevelUp establishes last_local_log_build_id = ice_shot_deadeye.
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHero".to_string(),
        class_name: "Deadeye".to_string(),
        level: 10,
    }));

    for line in alloc_lines {
        let ev = parse_client_log_line(line).unwrap();
        let fx = session.apply(SessionEvent::Log(ev));
        assert!(fx.contains(&SessionEffect::PersistSnapshot));
    }

    let live = session
        .live_allocated_passives
        .get("ice_shot_deadeye")
        .expect("live passives set");
    assert_eq!(live, &BTreeSet::from([id_p15, id_p22, id_p8, id_a35]));

    // Unallocate attack35 removes it and persists.
    let fx = session.apply(SessionEvent::Log(unalloc_ev.clone()));
    assert_eq!(fx, vec![SessionEffect::PersistSnapshot]);
    assert!(!session.live_allocated_passives["ice_shot_deadeye"].contains(&id_a35));
    assert!(session.live_allocated_passives["ice_shot_deadeye"].contains(&id_p15));

    // Unallocating again (no-op) emits zero effects.
    let fx_noop = session.apply(SessionEvent::Log(unalloc_ev));
    assert!(fx_noop.is_empty());

    // Manual ToggleLiveAllocatedPassive toggles effective allocation on and off via manual overrides cleanly.
    let fx_on = session.apply(SessionEvent::ToggleLiveAllocatedPassive {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: 28992,
    });
    assert_eq!(fx_on, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&28992)
    );

    let fx_off = session.apply(SessionEvent::ToggleLiveAllocatedPassive {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: 28992,
    });
    assert_eq!(fx_off, vec![SessionEffect::PersistSnapshot]);
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&28992)
    );
}

#[test]
fn v01_state_json_refresh_upgrades_defaults_preserves_custom_edits_character_name_and_milestones() {
    let dir = TempDir::new().expect("tempdir");

    // Construct a realistic v0.1.0 state.json (no v0.2 fields, old placeholder passive IDs,
    // shipped v0.1 defaults on b1, custom user-edited regex & notes on b2, bound character_name,
    // checked da_p1/dj_p1 milestones, bonus claim, base_filter_path, and a custom imported build).
    let v01_state_json = r#"{
  "schema_version": 1,
  "local_player_slot": "Dj",
  "active_build_id": "dj_huntress",
  "builds": [
    {
      "id": "david_assassin",
      "name": "Eclipse Blade of Night Assassin",
      "author": "milkybk_",
      "source": "BundledPreset",
      "default_player_slot": "David",
      "accepted_class_names": ["Shadow", "Assassin"],
      "character_name": "NemBlade",
      "brackets": [
        {
          "id": "david_assassin_b1",
          "min_level": 1,
          "max_level": 12,
          "act_hint": "Act 1",
          "skill_links": [],
          "spirit_gems": ["Herald of Ash"],
          "passive_priority": [
            { "id": "da_p1", "label": "Blur", "passive_ids": [10101], "allocated": true },
            { "id": "da_p2", "label": "Heart of Slaughter", "passive_ids": [10102], "allocated": false }
          ],
          "vendor_regex": "move|cold|dagger|phys|attack speed",
          "weapon_bases": ["Daggers"],
          "gear_stats": [],
          "notes": "Prioritize upgrading Dagger base every 4-5 levels. Pick up +10% Cold Res in Clearfell and +30 Spirit in Freythorn."
        },
        {
          "id": "david_assassin_b2",
          "min_level": 13,
          "max_level": 24,
          "act_hint": "Act 2",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "my|custom|dagger|regex",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "My custom Act 2 personal reminder."
        }
      ]
    },
    {
      "id": "dj_huntress",
      "name": "Minion Crossbow / Grenade Huntress",
      "author": "Nem-CoOp",
      "source": "BundledPreset",
      "default_player_slot": "Dj",
      "accepted_class_names": ["Huntress", "Amazon", "Ritualist"],
      "character_name": "SpiritHero",
      "brackets": [
        {
          "id": "dj_huntress_b1",
          "min_level": 1,
          "max_level": 12,
          "act_hint": "Act 1",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [
            { "id": "dj_p1", "label": "Minion Instability Prep", "passive_ids": [20101], "allocated": true }
          ],
          "vendor_regex": "crossbow|sceptre|spirit|minion|move",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Grab +30 Spirit in Freythorn immediately to add extra Skeletal Arsonists."
        }
      ]
    },
    {
      "id": "user_custom_pob",
      "name": "User Custom PoB",
      "author": "Player",
      "source": "Pob2ShareCode",
      "default_player_slot": "David",
      "accepted_class_names": ["Ranger", "Deadeye"],
      "character_name": "SoloChar",
      "brackets": [
        {
          "id": "u1",
          "min_level": 1,
          "max_level": 65,
          "act_hint": "Custom",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "custom",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Untouched user build"
        }
      ]
    }
  ],
  "local_status": {
    "player_slot": "Dj",
    "character_name": "SpiritHero",
    "class_name": "Huntress",
    "level": 12,
    "zone_id": "G1_12",
    "friendly_zone": "Freythorn",
    "area_level": 11,
    "build_id": "dj_huntress",
    "build_name": "Minion Crossbow / Grenade Huntress",
    "filter_last_reloaded": null,
    "updated_at_ms": 1000
  },
  "remote_status": null,
  "active_zone_prompt": null,
  "bonus_claims": {
    "b2:Dj": {
      "claimed": true,
      "updated_at_ms": 1000,
      "seq": 1,
      "writer_id": "dj"
    }
  },
  "last_peer_joined": null,
  "last_player_slain": null,
  "base_filter_path": "C:\\Temp\\OnlineFilters\\NeverSink_SemiStrict"
}"#;

    fs::write(dir.path().join(STATE_FILENAME), v01_state_json).unwrap();

    let loaded = load_session(dir.path())
        .expect("v0.1 state.json loads cleanly with STATE_SCHEMA_VERSION = 1")
        .expect("session present");

    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.local_player_slot, PlayerSlot::Dj);
    assert_eq!(loaded.active_build_id, "minion_army_spirit_walker");
    // V2-N5: local_status.build_name synced to refreshed v0.2 pack name!
    assert_eq!(
        loaded.local_status.build_name.as_deref(),
        Some("Minion Army Spirit Walker")
    );
    // Preserves bonus claims & base_filter_path.
    assert!(loaded.is_bonus_claimed("b2", PlayerSlot::Dj));
    assert_eq!(
        loaded.base_filter_path,
        Some(PathBuf::from(r"C:\Temp\OnlineFilters\NeverSink_SemiStrict"))
    );

    // Spirit Walker pack migrated & upgraded structurally to 8 live brackets, Spirit Walker added, character_name preserved (D1),
    // untouched v0.1 defaults upgraded to v0.2.1 (V2-F9, F7). Placeholder v0.1 passive_id [20101] does NOT
    // falsely carry allocated=true onto unrelated v0.2.1 milestones (F4).
    let sw = loaded
        .builds
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap();
    assert_eq!(sw.name, "Minion Army Spirit Walker");
    assert_eq!(sw.author, "Helm Breaker");
    assert!(sw.accepts_class("Spirit Walker"));
    assert_eq!(sw.character_name.as_deref(), Some("SpiritHero"));
    assert_eq!(sw.brackets.len(), 10);
    assert_eq!(sw.brackets[0].gear_priorities.len(), 9);
    assert_eq!(sw.brackets[0].passive_node_ids.len(), 18);
    assert_eq!(
        sw.brackets[0].vendor_regex,
        "crossbow|sceptre|phys|lightning|movespeed"
    );
    assert!(sw.brackets[0].notes.contains("Campaign Crossbow"));
    assert!(
        !sw.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "sw_p1")
            .unwrap()
            .allocated
    );

    // Assassin pack: migrated & upgraded to 9 live per-Act brackets, b1 shipped v0.1 defaults upgraded,
    // b2 (Lv 13-24) genuinely user-edited regex & notes preserved onto overlapping Lv 16-32 bracket (F3),
    // character_name preserved (D1), stale placeholder v0.1 ID 10101 does NOT mark Nimble Hands allocated (F4).
    let da = loaded
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert_eq!(da.brackets.len(), 9);
    assert_eq!(da.character_name.as_deref(), Some("NemBlade"));
    assert_eq!(
        da.brackets[0].vendor_regex,
        "dagger|phys|attack speed|crit|movespeed"
    );
    assert!(da.brackets[0].notes.contains("Early Game Act 1"));
    assert_eq!(da.brackets[1].vendor_regex, "my|custom|dagger|regex");
    assert_eq!(da.brackets[1].notes, "My custom Act 2 personal reminder.");
    assert!(
        !da.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "da_p1")
            .unwrap()
            .allocated
    );
    assert!(
        !da.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "da_p2")
            .unwrap()
            .allocated
    );

    // Non-bundled user build stays untouched.
    let user_pack = loaded
        .builds
        .iter()
        .find(|b| b.id == "user_custom_pob")
        .unwrap();
    assert_eq!(user_pack.name, "User Custom PoB");
    assert_eq!(user_pack.character_name.as_deref(), Some("SoloChar"));

    // V2-N5: RegisterBuildPack replacing the active pack with select == false syncs local_status.build_name.
    let mut session = loaded;
    let renamed = BuildPack {
        id: "minion_army_spirit_walker".to_string(),
        name: "Renamed Active Build".to_string(),
        author: "Test".to_string(),
        source: BuildSource::GggBuildJson,
        default_player_slot: PlayerSlot::Dj,
        accepted_class_names: vec!["Huntress".to_string()],
        character_name: Some("SpiritHero".to_string()),
        brackets: vec![LevelBracket {
            id: "b1".to_string(),
            min_level: 1,
            max_level: 65,
            act_hint: "All".to_string(),
            skill_links: vec![SkillLink {
                primary_gem: "Explosive Grenade".to_string(),
                support_gems: vec![],
                note: None,
                change_tag: None,
            }],
            spirit_gems: vec![],
            passive_priority: vec![PassiveMilestone {
                id: "m1".to_string(),
                label: "Test".to_string(),
                passive_ids: vec![],
                allocated: false,
            }],
            vendor_regex: String::new(),
            weapon_bases: vec![],
            gear_stats: vec![],
            notes: String::new(),
            gear_priorities: vec![],
            spirit_gem_entries: vec![],
            passive_node_ids: vec![],
        }],
        raw_ggg_doc: None,
        source_url: None,
        ascendancy: None,
        tree_steps: vec![],
        user_renamed: false,
    };
    session.apply(SessionEvent::RegisterBuildPack {
        pack: renamed,
        select: false,
    });
    assert_eq!(
        session.local_status.build_name.as_deref(),
        Some("Renamed Active Build")
    );

    // Round-trip save & load preserves manual/effective passive allocations.
    session.apply(SessionEvent::ToggleLiveAllocatedPassive {
        build_id: "dj_huntress".to_string(),
        skill_id: 35987,
    });
    save_session_atomic(dir.path(), &session).unwrap();
    let reloaded = load_session(dir.path()).unwrap().unwrap();
    assert!(
        reloaded
            .effective_allocated_passives("dj_huntress")
            .contains(&35987)
    );
}

#[test]
fn f7_v020_state_json_refresh_upgrades_to_v021_preserving_bonuses_base_filter_and_custom_edits() {
    let dir = TempDir::new().expect("tempdir");

    // Realistic v0.2.0 state.json with 5-bracket shipped defaults (including stale Martial Tempo),
    // custom user edit on Deadeye b2, bound character names, claimed campaign bonuses,
    // persisted NeverSink base_filter_path, and a custom user PoB2 pack.
    let v020_state_json = r#"{
  "schema_version": 1,
  "local_player_slot": "David",
  "active_build_id": "david_deadeye",
  "builds": [
    {
      "id": "david_assassin",
      "name": "Eclipse Blade of Night Assassin",
      "author": "milkybk_",
      "source": "BundledPreset",
      "default_player_slot": "David",
      "accepted_class_names": ["Shadow", "Assassin"],
      "character_name": "NemShadow",
      "brackets": [
        {
          "id": "david_assassin_b1",
          "min_level": 1,
          "max_level": 12,
          "act_hint": "Act 1",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [
            { "id": "da_p1", "label": "Weak Points", "passive_ids": [36479], "allocated": true }
          ],
          "vendor_regex": "dagger|phys|crit|movespeed|evasion",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Upgrade Dagger base every 4-5 levels. Claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit)."
        }
      ]
    },
    {
      "id": "dj_huntress",
      "name": "Minion Army Spirit Walker",
      "author": "Helm Breaker",
      "source": "BundledPreset",
      "default_player_slot": "Dj",
      "accepted_class_names": ["Huntress", "Spirit Walker", "Amazon", "Ritualist"],
      "character_name": "SpiritHero",
      "brackets": [
        {
          "id": "dj_huntress_b1",
          "min_level": 1,
          "max_level": 12,
          "act_hint": "Act 1",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "crossbow|sceptre|minion|movespeed|life",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Start Act 1 on Crossbow + Explosive Grenade while skeletons tank bosses."
        }
      ]
    },
    {
      "id": "david_deadeye",
      "name": "Ice Shot Arrow Deadeye",
      "author": "aer0",
      "source": "BundledPreset",
      "default_player_slot": "David",
      "accepted_class_names": ["Ranger", "Deadeye", "Pathfinder"],
      "character_name": "NemArrow",
      "brackets": [
        {
          "id": "david_deadeye_b1",
          "min_level": 1,
          "max_level": 12,
          "act_hint": "Act 1",
          "skill_links": [
            { "primary_gem": "Freezing Salvo", "support_gems": ["Martial Tempo", "Cold Infusion"] }
          ],
          "spirit_gems": ["Herald of Ice"],
          "passive_priority": [
            { "id": "dd_p1", "label": "Honed Instincts", "passive_ids": [28992], "allocated": true }
          ],
          "vendor_regex": "bow|quiver|cold|attack speed|movespeed",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Use Lightning Arrow + Freezing Salvo until Ice Shot unlocks at Lv 14. Claim Freythorn (+30 Spirit)."
        },
        {
          "id": "david_deadeye_b2",
          "min_level": 13,
          "max_level": 24,
          "act_hint": "Act 2",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "player|custom|deadeye|act2",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Player personal Act 2 bow checklist."
        }
      ]
    },
    {
      "id": "custom_user_build",
      "name": "Player Custom Brew",
      "author": "Player",
      "source": "GggBuildJson",
      "default_player_slot": "David",
      "accepted_class_names": ["Ranger", "Deadeye"],
      "character_name": "BrewChar",
      "brackets": [
        {
          "id": "c1",
          "min_level": 1,
          "max_level": 65,
          "act_hint": "Custom",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "brew",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Keep untouched"
        }
      ]
    }
  ],
  "local_status": {
    "player_slot": "David",
    "character_name": "NemArrow",
    "class_name": "Deadeye",
    "level": 12,
    "zone_id": "G1_12",
    "friendly_zone": "Freythorn",
    "area_level": 11,
    "build_id": "david_deadeye",
    "build_name": "Ice Shot Arrow Deadeye",
    "filter_last_reloaded": null,
    "updated_at_ms": 2000
  },
  "remote_status": null,
  "active_zone_prompt": null,
  "bonus_claims": {
    "b1:David": { "claimed": true, "updated_at_ms": 2000, "seq": 1, "writer_id": "david" },
    "b2:Dj": { "claimed": true, "updated_at_ms": 2001, "seq": 1, "writer_id": "dj" }
  },
  "last_peer_joined": null,
  "last_player_slain": null,
  "base_filter_path": "C:\\Users\\Player\\Documents\\My Games\\Path of Exile 2\\OnlineFilters\\NeverSink_1_0"
}"#;

    fs::write(dir.path().join(STATE_FILENAME), v020_state_json).unwrap();

    let loaded = load_session(dir.path())
        .expect("v0.2.0 state.json loads cleanly")
        .expect("session present");

    // Saved bonus checkmarks, NeverSink base_filter_path, and local_player_slot preserved.
    assert_eq!(loaded.local_player_slot, PlayerSlot::David);
    assert!(loaded.is_bonus_claimed("b1", PlayerSlot::David));
    assert!(loaded.is_bonus_claimed("b2", PlayerSlot::Dj));
    assert_eq!(
        loaded.base_filter_path,
        Some(PathBuf::from(
            r"C:\Users\Player\Documents\My Games\Path of Exile 2\OnlineFilters\NeverSink_1_0"
        ))
    );

    // Deadeye upgraded from 5 -> 6 brackets; b1 shipped v0.2.0 default note upgraded to v0.2.1;
    // F3: old b2 (Lv 13-24) custom user regex & note map by largest level overlap onto v0.2.1 b3 (Lv 15-30)!
    // F4: dd_p1 (Honed Instincts, passive_id 28992) matches by passive_ids overlap and stays allocated!
    let deadeye = loaded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(deadeye.brackets.len(), 9);
    assert_eq!(deadeye.character_name.as_deref(), Some("NemArrow"));
    assert_eq!(
        deadeye.brackets[0].notes,
        "Act 1 opener: Escape Shot, Lightning Arrow, and Frost Bomb through Lv 5."
    );
    assert!(
        deadeye.brackets[0]
            .skill_links
            .iter()
            .any(|l| l.support_gems.contains(&"Rapid Attacks I".to_string()))
    );
    assert_eq!(
        deadeye.brackets[2].vendor_regex,
        "player|custom|deadeye|act2"
    );
    assert_eq!(
        deadeye.brackets[2].notes,
        "Player personal Act 2 bow checklist."
    );
    assert!(
        deadeye.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "dd_p1")
            .unwrap()
            .allocated
    );

    // Assassin (7 brackets) and Spirit Walker (8 brackets) upgraded from v0.2.0 defaults cleanly.
    // F4: v0.2.0 da_p1 (Weak Points, passive_id 36479) migrates to v0.2.1 da_p2 (Weak Points, [36479]),
    // NOT da_p1 (Nimble Hands, [49220])!
    let assassin = loaded
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert_eq!(assassin.brackets.len(), 9);
    assert_eq!(assassin.character_name.as_deref(), Some("NemShadow"));
    assert_eq!(
        assassin.brackets[0].vendor_regex,
        "dagger|phys|attack speed|crit|movespeed"
    );
    assert!(assassin.brackets[0].notes.contains("Early Game Act 1"));
    assert!(
        !assassin.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "da_p1")
            .unwrap()
            .allocated,
        "F4: da_p1 (Nimble Hands, 49220) must NOT inherit stale checkmark from old da_p1 (36479)"
    );
    assert!(
        assassin.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "da_p2")
            .unwrap()
            .allocated,
        "F4: da_p2 (Weak Points, 36479) MUST inherit checkmark via passive_ids overlap"
    );

    let sw = loaded
        .builds
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap();
    assert_eq!(sw.brackets.len(), 10);
    assert_eq!(sw.character_name.as_deref(), Some("SpiritHero"));
    assert_eq!(
        sw.brackets[0].vendor_regex,
        "crossbow|sceptre|phys|lightning|movespeed"
    );
    assert!(sw.brackets[0].notes.contains("Campaign Crossbow"));

    // Custom user build untouched.
    let custom = loaded
        .builds
        .iter()
        .find(|b| b.id == "custom_user_build")
        .unwrap();
    assert_eq!(custom.name, "Player Custom Brew");
    assert_eq!(custom.brackets[0].notes, "Keep untouched");
}

#[test]
fn f3_and_f4_upgrade_maps_custom_edits_by_level_overlap_and_milestones_by_passive_ids() {
    let dir = TempDir::new().expect("tempdir");

    let state_json = r#"{
  "schema_version": 1,
  "local_player_slot": "Dj",
  "active_build_id": "dj_huntress",
  "builds": [
    {
      "id": "dj_huntress",
      "name": "Minion Army Spirit Walker",
      "author": "Helm Breaker",
      "source": "BundledPreset",
      "default_player_slot": "Dj",
      "accepted_class_names": ["Huntress", "Spirit Walker"],
      "character_name": "SpiritHero",
      "brackets": [
        {
          "id": "dj_huntress_b1",
          "min_level": 1,
          "max_level": 12,
          "act_hint": "Act 1",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [
            { "id": "dj_p1", "label": "Blur", "passive_ids": [35987], "allocated": true },
            { "id": "dj_p2", "label": "Specialised Shots", "passive_ids": [14602], "allocated": true }
          ],
          "vendor_regex": "crossbow|sceptre|minion|movespeed|life",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Start Act 1 on Crossbow + Explosive Grenade while skeletons tank bosses."
        },
        {
          "id": "dj_huntress_b2",
          "min_level": 13,
          "max_level": 24,
          "act_hint": "Act 2",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [
            { "id": "dj_p3", "label": "Bond of the Cat", "passive_ids": [1448], "allocated": true }
          ],
          "vendor_regex": "sceptre|+1 minion|spirit|light res|movespeed",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "First Ascendancy adds Wild Protector. Grab Freythorn (+30 Spirit) for extra Arsonists."
        },
        {
          "id": "dj_huntress_b3",
          "min_level": 25,
          "max_level": 38,
          "act_hint": "Act 3",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "sceptre|+2 minion|spirit|fire res|life",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Azak Bog (+30 Spirit) supports Skeletal Cleric sustain. Second Ascendancy adds The Natural Order."
        },
        {
          "id": "dj_huntress_b4",
          "min_level": 39,
          "max_level": 52,
          "act_hint": "Acts 4-5",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "partner|custom|act45|sceptre",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Partner custom Acts 4-5 reminder."
        },
        {
          "id": "dj_huntress_b5",
          "min_level": 53,
          "max_level": 65,
          "act_hint": "Act 6",
          "skill_links": [],
          "spirit_gems": [],
          "passive_priority": [],
          "vendor_regex": "+4 minion|spirit|chaos res|30% movement|life",
          "weapon_bases": [],
          "gear_stats": [],
          "notes": "Cap 75% elemental resists and finish Ziggurat (+4 WS Passives) before Tier 1 Waystones."
        }
      ]
    }
  ],
  "local_status": {
    "player_slot": "Dj",
    "character_name": "SpiritHero",
    "class_name": "Spirit Walker",
    "level": 45,
    "zone_id": null,
    "friendly_zone": null,
    "area_level": null,
    "build_id": "dj_huntress",
    "build_name": "Minion Army Spirit Walker",
    "filter_last_reloaded": null,
    "updated_at_ms": 3000
  }
}"#;

    fs::write(dir.path().join(STATE_FILENAME), state_json).unwrap();
    let loaded = load_session(dir.path())
        .expect("load session")
        .expect("session present");

    let sw = loaded
        .builds
        .iter()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap();
    assert_eq!(sw.brackets.len(), 10);

    // F3: Old index 3 (Lv 39-52) maps by largest level overlap (7 levels on Lv 33-45 vs 7 on Lv 46-53;
    // first max-overlap winner is index 3 Act 3 Lv 33-45, or index 4 Act 4 Lv 46-53).
    assert_eq!(
        (sw.brackets[3].min_level, sw.brackets[3].max_level),
        (33, 45)
    );
    assert_eq!(
        (sw.brackets[4].min_level, sw.brackets[4].max_level),
        (46, 53)
    );
    assert!(
        sw.brackets[3].vendor_regex == "partner|custom|act45|sceptre"
            || sw.brackets[4].vendor_regex == "partner|custom|act45|sceptre"
    );
    assert!(
        sw.brackets[3].notes == "Partner custom Acts 4-5 reminder."
            || sw.brackets[4].notes == "Partner custom Acts 4-5 reminder."
    );

    // F4: Matching passive_id [35987] migrated from old dj_p1 -> new sw_p2 (Blur),
    // while new sw_p1 (Primal Instinct, [28992]) and new sw_p3 (Careful Aim, [50795]) stay FALSE!
    assert!(
        !sw.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "sw_p1")
            .unwrap()
            .allocated,
        "F4: reused ID sw_p1 (Primal Instinct, 28992) must NOT carry stale checkmark"
    );
    assert!(
        sw.brackets[0]
            .passive_priority
            .iter()
            .find(|m| m.id == "sw_p2")
            .unwrap()
            .allocated,
        "F4: sw_p2 (Blur, 35987) MUST preserve checkmark via passive_ids overlap"
    );
    assert!(
        !sw.brackets[1]
            .passive_priority
            .iter()
            .find(|m| m.id == "sw_p3")
            .unwrap()
            .allocated,
        "F4: reused ID sw_p3 (Careful Aim, 50795) must NOT carry stale checkmark from Bond of the Cat (1448)"
    );
}

#[test]
fn f1_two_character_seed_routes_passives_strictly_to_matching_local_build_and_ignores_partner() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_p22 = graph.node_by_string_id("projectiles22").unwrap().skill_id;
    let id_a35 = graph.node_by_string_id("attack35").unwrap().skill_id;

    // Interleaved Client.txt:
    // 1. Pre-level-up passive (must be dropped — no local build matched yet)
    // 2. Partner Huntress level-up (must be ignored — Partner's slot, not local Player 1's)
    // 3. Local Ranger level-up -> projectiles15 must route ONLY to ice_shot_deadeye
    // 4. Partner Huntress level-up again -> projectiles22 must STILL route to ice_shot_deadeye (not Partner!)
    // 5. Local Shadow level-up -> attack35 must route ONLY to eclipse_blade_assassin
    let log_excerpt = "\
2026/12/25 20:00:00 1000 1a2b [INFO Client 1] Successfully allocated passive skill id: attack35, name: Attack Damage
2026/12/25 20:00:01 1001 1a2b [INFO Client 1] : PartnerMinions (Huntress) is now level 5
2026/12/25 20:00:02 1002 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles22, name: Projectile Damage
2026/12/25 20:00:03 1003 1a2b [INFO Client 1] : NemArrow (Ranger) is now level 6
2026/12/25 20:00:04 1004 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles15, name: Projectile Damage
2026/12/25 20:00:05 1005 1a2b [INFO Client 1] : PartnerMinions (Spirit Walker) is now level 6
2026/12/25 20:00:06 1006 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles22, name: Projectile Damage
2026/12/25 20:00:07 1007 1a2b [INFO Client 1] : NemBlade (Shadow) is now level 4
2026/12/25 20:00:08 1008 1a2b [INFO Client 1] Successfully allocated passive skill id: attack35, name: Attack Damage
";

    let dir = TempDir::new().expect("tempdir");
    let log_path = dir.path().join("Client.txt");
    fs::write(&log_path, log_excerpt).unwrap();

    let (events, _offset) = LogTailer::seed_from_watermark(&log_path, None).unwrap();
    let mut session = CompanionSession::new(PlayerSlot::David);
    assert_eq!(session.active_build_id, "eclipse_blade_assassin");
    session.apply(SessionEvent::SeedLogEvents(events));

    // Ranger passives landed ONLY on ice_shot_deadeye (not eclipse_blade_assassin, not minion_army_spirit_walker).
    let deadeye_live = session
        .live_allocated_passives
        .get("ice_shot_deadeye")
        .expect("ice_shot_deadeye should receive Ranger passives");
    assert_eq!(deadeye_live, &BTreeSet::from([id_p15, id_p22]));

    // Shadow passive landed ONLY on eclipse_blade_assassin (zero Ranger cross-contamination).
    let assassin_live = session
        .live_allocated_passives
        .get("eclipse_blade_assassin")
        .expect("eclipse_blade_assassin should receive Shadow passives");
    assert_eq!(assassin_live, &BTreeSet::from([id_a35]));

    // Partner build minion_army_spirit_walker received ZERO local passives.
    assert!(
        !session
            .live_allocated_passives
            .contains_key("minion_army_spirit_walker"),
        "partner build must never receive local Client.txt passives"
    );
}

#[test]
fn f1_untick_then_restart_preserves_manual_untick_via_persisted_log_watermark() {
    let graph = load_embedded_tree().expect("load embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let id_p22 = graph.node_by_string_id("projectiles22").unwrap().skill_id;
    let id_a35 = graph.node_by_string_id("attack35").unwrap().skill_id;

    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let log_path = dir.path().join("Client.txt");
    let initial_log = "\
2026/12/25 21:00:01 1001 1a2b [INFO Client 1] : NemArrow (Ranger) is now level 8
2026/12/25 21:00:02 1002 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles15, name: Projectile Damage
2026/12/25 21:00:03 1003 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles22, name: Projectile Damage
";
    fs::write(&log_path, initial_log).unwrap();

    // First launch: seed from start of Client.txt, record watermark, persist state.json.
    let mut session = CompanionSession::new(PlayerSlot::David);
    let saved_wm = session.watermark_offset_for(&log_path);
    assert_eq!(saved_wm, None);
    let (seed_events, end_offset) = LogTailer::seed_from_watermark(&log_path, saved_wm).unwrap();
    session.apply(SessionEvent::SeedLogEvents(seed_events));
    session.set_client_log_watermark(log_path.clone(), end_offset);
    save_session_atomic(&data_dir, &session).unwrap();

    assert_eq!(
        session.live_allocated_passives.get("ice_shot_deadeye"),
        Some(&BTreeSet::from([id_p15, id_p22]))
    );

    // User manually unticks projectiles22 and persists state.json.
    session.apply(SessionEvent::ToggleLiveAllocatedPassive {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_p22,
    });
    save_session_atomic(&data_dir, &session).unwrap();
    assert!(
        !session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p22)
    );

    // Restart: reload fresh session from state.json and re-seed the SAME Client.txt with watermark.
    let mut restarted = load_session(&data_dir).unwrap().unwrap();
    let wm2 = restarted.watermark_offset_for(&log_path);
    assert_eq!(wm2, Some(end_offset));
    let (replay_events, end_offset_2) = LogTailer::seed_from_watermark(&log_path, wm2).unwrap();
    assert!(
        replay_events.is_empty(),
        "already-processed Client.txt lines must not replay after restart"
    );
    assert_eq!(end_offset_2, end_offset);
    restarted.apply(SessionEvent::SeedLogEvents(replay_events));

    // Manually unticked passive MUST remain unticked!
    assert!(
        restarted
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15)
    );
    assert!(
        !restarted
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p22)
    );

    // Appending a brand-new passive line AFTER the watermark still applies on next restart.
    let appended = format!(
        "{initial_log}2026/12/25 21:05:00 1099 1a2b [INFO Client 1] Successfully allocated passive skill id: attack35, name: Attack Damage\n"
    );
    fs::write(&log_path, appended).unwrap();
    let (delta_events, end_offset_3) =
        LogTailer::seed_from_watermark(&log_path, restarted.watermark_offset_for(&log_path))
            .unwrap();
    assert_eq!(delta_events.len(), 1);
    assert!(end_offset_3 > end_offset);
    restarted.apply(SessionEvent::SeedLogEvents(delta_events));
    assert!(
        restarted
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_a35)
    );
    assert!(
        !restarted
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p22)
    );
}

#[test]
fn f1_viewing_partner_build_as_active_never_hijacks_local_routing_or_status() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Local user views partner build (default_player_slot == Dj).
    session.apply(SessionEvent::SelectBuild {
        build_id: "minion_army_spirit_walker".to_string(),
    });
    assert_eq!(session.active_build_id, "minion_army_spirit_walker");
    assert_eq!(session.last_local_log_build_id, None);
    assert_eq!(session.local_status.level, 1);
    assert_eq!(session.local_status.character_name, None);

    // Case A: Partner build is unbound and viewed as active; partner level-up arrives.
    let fx = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "SpiritHero".to_string(),
        class_name: "Spirit Walker".to_string(),
        level: 20,
    }));
    assert!(fx.is_empty(), "partner level-up must emit zero effects");
    assert_eq!(
        session.last_local_log_build_id, None,
        "viewing partner build must never set last_local_log_build_id to partner build"
    );
    assert_eq!(
        session.local_status.character_name, None,
        "viewing partner build must never overwrite local_status.character_name"
    );
    assert_eq!(
        session.local_status.level, 1,
        "viewing partner build must never overwrite local_status.level"
    );

    // Subsequent passive line must be dropped (not routed into partner build).
    let p_fx = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(p_fx.is_empty());
    assert!(
        !session
            .live_allocated_passives
            .contains_key("minion_army_spirit_walker")
    );

    // Case B: Partner build is explicitly bound to SpiritHero and viewed as active.
    session
        .builds
        .iter_mut()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap()
        .character_name = Some("SpiritHero".to_string());
    let fx2 = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "SpiritHero".to_string(),
        class_name: "Spirit Walker".to_string(),
        level: 21,
    }));
    assert!(fx2.is_empty());
    assert_eq!(session.last_local_log_build_id, None);
    assert_eq!(session.local_status.level, 1);
    assert_eq!(session.local_status.character_name, None);
}

#[test]
fn f1_partner_bound_level_up_never_falls_through_to_unbound_local_same_class_build() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Bind partner build minion_army_spirit_walker to "SpiritHero".
    session
        .builds
        .iter_mut()
        .find(|b| b.id == "minion_army_spirit_walker")
        .unwrap()
        .character_name = Some("SpiritHero".to_string());

    // Add an unbound LOCAL build that also accepts Huntress / Spirit Walker.
    let mut local_huntress = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    local_huntress.id = "alt_spirit_walker".to_string();
    local_huntress.name = "Alt Spirit Walker".to_string();
    local_huntress.default_player_slot = PlayerSlot::David;
    local_huntress.character_name = None;
    session.apply(SessionEvent::RegisterBuildPack {
        pack: local_huntress,
        select: false,
    });

    // Sub-case 1: Local Assassin build is active. Partner SpiritHero levels up.
    assert_eq!(session.active_build_id, "eclipse_blade_assassin");
    let fx = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "SpiritHero".to_string(),
        class_name: "Spirit Walker".to_string(),
        level: 18,
    }));
    assert!(
        fx.is_empty(),
        "partner bound character level-up must not suggest or route to unbound local same-class build"
    );
    assert_eq!(session.last_local_log_build_id, None);

    let p_fx = session.apply(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));
    assert!(p_fx.is_empty());
    assert!(
        !session
            .live_allocated_passives
            .contains_key("alt_spirit_walker")
    );
    assert!(
        !session
            .live_allocated_passives
            .contains_key("minion_army_spirit_walker")
    );

    // Sub-case 2: Partner minion_army_spirit_walker is viewed as active; SpiritHero levels up.
    // Must STILL NOT fall through into unbound local alt_spirit_walker!
    session.apply(SessionEvent::SelectBuild {
        build_id: "minion_army_spirit_walker".to_string(),
    });
    let fx2 = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "SpiritHero".to_string(),
        class_name: "Spirit Walker".to_string(),
        level: 19,
    }));
    assert!(fx2.is_empty());
    assert_eq!(session.last_local_log_build_id, None);
}

#[test]
fn f1_seed_from_watermark_ignores_incomplete_trailing_line_until_newline_arrives() {
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = TempDir::new().expect("tempdir");
    let log_path = dir.path().join("Client.txt");

    let line1 =
        "2026/12/25 22:00:01 1001 1a2b [INFO Client 1] : NemArrow (Ranger) is now level 9\n";
    let partial_line2 = "2026/12/25 22:00:02 1002 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles15, name: Projectile Damage";
    fs::write(&log_path, format!("{line1}{partial_line2}")).unwrap();

    // Seed must emit ONLY complete line1 and stop at line1.len() (NOT parse partial_line2!).
    let (seed_events, complete_end) = LogTailer::seed_from_watermark(&log_path, None).unwrap();
    assert_eq!(seed_events.len(), 1);
    assert!(matches!(seed_events[0], LogEvent::LevelUp { level: 9, .. }));
    assert_eq!(complete_end, line1.len() as u64);

    // Spawn live tailer from complete_end; partial_line2 must not fire until '\n' is written.
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let handle = LogTailer::spawn_with_offsets(
        log_path.clone(),
        complete_end,
        Duration::from_millis(10),
        tx,
        Arc::clone(&stop),
    );

    std::thread::sleep(Duration::from_millis(50));
    assert!(
        rx.try_recv().is_err(),
        "unterminated trailing line must not emit before newline arrives"
    );

    // Append '\n' to complete line 2 -> emitted exactly once with exact end_offset.
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_path).unwrap();
        f.write_all(b"\n").unwrap();
        f.flush().unwrap();
    }

    let tail_ev = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("completed line 2 should emit once");
    assert_eq!(
        tail_ev.event,
        LogEvent::PassiveAllocatedByStringId {
            string_id: "projectiles15".to_string(),
            name: "Projectile Damage".to_string(),
        }
    );
    let expected_end = (line1.len() + partial_line2.len() + 1) as u64;
    assert_eq!(tail_ev.end_offset, expected_end);

    std::thread::sleep(Duration::from_millis(50));
    assert!(
        rx.try_recv().is_err(),
        "completed line 2 must not be emitted twice"
    );

    stop.store(true, Ordering::Release);
    handle.join().unwrap();

    // Re-seeding from tail_ev.end_offset yields zero replay.
    let (replay, end2) =
        LogTailer::seed_from_watermark(&log_path, Some(tail_ev.end_offset)).unwrap();
    assert!(replay.is_empty());
    assert_eq!(end2, expected_end);
}

use std::fs;
use std::io::Write;
use std::thread;
use std::time::Duration;

use base64::Engine;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{
    BuildImportInput, BuildSource, GearSlot, ImportError, MAX_GGG_BUILD_BYTES, import_build,
    load_embedded_tree, scan_build_planner_dir,
};
use tempfile::TempDir;

fn encode_pob2_xml(xml: &str) -> String {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(xml.as_bytes()).unwrap();
    let compressed = encoder.finish().unwrap();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(compressed)
}

#[test]
fn scan_build_planner_dir_filters_extension_size_cap_and_orders_newest_first() {
    let dir = TempDir::new().expect("tempdir");

    // Missing BuildPlanner/ returns empty cleanly.
    assert!(scan_build_planner_dir(dir.path()).is_empty());

    let planner = dir.path().join("BuildPlanner");
    fs::create_dir_all(&planner).unwrap();

    // Non-.build file and directory must be skipped.
    fs::write(planner.join("notes.txt"), "ignore me").unwrap();
    fs::create_dir_all(planner.join("subdir.build")).unwrap();

    // Oversized (> 2 MiB) .build file must be skipped.
    let oversized = vec![b' '; MAX_GGG_BUILD_BYTES + 1];
    fs::write(planner.join("too_big.build"), &oversized).unwrap();

    // Create 66 valid .build files; touch the last one slightly later so newest-first order is testable.
    for i in 0..65 {
        fs::write(
            planner.join(format!("build_{i:02}.build")),
            r#"{"name":"Sample"}"#,
        )
        .unwrap();
    }
    thread::sleep(Duration::from_millis(30));
    fs::write(
        planner.join("newest_export.build"),
        r#"{"name":"Newest Export"}"#,
    )
    .unwrap();

    let found = scan_build_planner_dir(dir.path());
    assert_eq!(found.len(), 64, "must cap discovered .build files at 64");
    assert_eq!(found[0].filename, "newest_export.build");
    assert!(found.iter().all(|f| f.filename.ends_with(".build")));
    assert!(found.iter().all(|f| f.filename != "too_big.build"));
    assert!(
        found
            .iter()
            .all(|f| f.byte_len <= MAX_GGG_BUILD_BYTES as u64)
    );
}

#[test]
fn all_27_tree_json_ascendancies_round_trip_through_ggg_importer_and_class_family() {
    let graph = load_embedded_tree().expect("load embedded 1_0 tree");
    assert_eq!(graph.ascendancy_internal_ids.len(), 27);

    for entry in &graph.ascendancy_internal_ids {
        // Test import by internalId (e.g. Huntress2 -> Spirit Walker, Duelist2 -> Knight, Monk1 -> Martial Artist).
        let doc_by_id = format!(
            r#"{{"name":"Test {}","ascendancy":"{}","passives":[],"skills":[]}}"#,
            entry.internal_id, entry.internal_id
        );
        let pack = import_build(BuildImportInput::GggBuildJson(&doc_by_id))
            .unwrap_or_else(|e| panic!("failed importing {}: {e}", entry.internal_id));
        assert_eq!(
            pack.ascendancy.as_deref(),
            Some(entry.ascendancy_name.as_str()),
            "internal_id {} must resolve ascendancy to {}",
            entry.internal_id,
            entry.ascendancy_name
        );
        assert!(
            pack.accepts_class(&entry.base_class),
            "internal_id {} must accept base class {}",
            entry.internal_id,
            entry.base_class
        );
        assert!(
            pack.accepts_class(&entry.ascendancy_name),
            "internal_id {} must accept ascendancy {}",
            entry.internal_id,
            entry.ascendancy_name
        );

        // D2: Test import directly by display ascendancy name (e.g. "Knight", "Martial Artist", "Infiltrator").
        let doc_by_name = format!(
            r#"{{"name":"Display {}","ascendancy":"{}","passives":[],"skills":[]}}"#,
            entry.ascendancy_name, entry.ascendancy_name
        );
        let pack_by_name = import_build(BuildImportInput::GggBuildJson(&doc_by_name))
            .unwrap_or_else(|e| panic!("failed importing display {}: {e}", entry.ascendancy_name));
        assert!(
            pack_by_name.accepts_class(&entry.base_class),
            "display name {} must map to base class {} (got {:?})",
            entry.ascendancy_name,
            entry.base_class,
            pack_by_name.accepted_class_names
        );
        assert!(pack_by_name.accepts_class(&entry.ascendancy_name));
    }
}

#[test]
fn ggg_build_importer_resolves_real_nodes_weapon_sets_nine_slots_spirit_gems_and_preserves_raw_doc()
{
    let doc = r#"{
  "name": "Spirit Walker Real 1.0 Export",
  "author": "Helm Breaker",
  "link": "https://maxroll.gg/poe2/planner/spirit-walker",
  "ascendancy": "Huntress2",
  "passives": [
    { "id": "50459", "level_interval": [1, 100] },
    { "id": "projectiles15", "level_interval": [1, 20], "weapon_set": 1 },
    { "id": "evasion11", "level_interval": [1, 100], "weapon_set": 2 },
    { "id": "10201", "level_interval": [1, 20], "weapon_set": 1, "additional_text": "Keep fixture ID in passive_priority" },
    { "id": "999999", "level_interval": [1, 20], "weapon_set": 1, "additional_text": "Keep unknown synthetic ID in passive_priority" },
    { "id": "AscendancyHuntress2Start", "level_interval": [21, 65] }
  ],
  "skills": [
    {
      "id": "Metadata/Items/Gems/SkillGemExplosiveGrenade",
      "level_interval": [1, 20],
      "support_skills": ["Metadata/Items/Gems/SupportGemScattershot"]
    },
    {
      "id": "Metadata/Items/Gems/SpiritGemHeraldOfIce",
      "level_interval": [1, 100]
    },
    {
      "id": "Metadata/Items/Gems/SkillGemSkeletalArsonists",
      "level_interval": [21, 65],
      "support_skills": ["Metadata/Items/Gems/SupportGemFireInfusion"]
    }
  ],
  "inventory_slots": [
    { "inventory_id": "Weapon1", "base_type": "Rattling Sceptre", "unique_name": "Trenchtimbre", "level_interval": [1, 100], "additional_text": "+Level of Minion Skills, Increased Spirit" },
    { "inventory_id": "Offhand1", "base_type": "Targe", "unique_name": "Oaksworn", "level_interval": [1, 100], "additional_text": "Maximum Spirit, Block Chance" },
    { "inventory_id": "Helm1", "base_type": "ES/EV Hood", "level_interval": [1, 100], "additional_text": "+Minion Skills, Maximum Life" },
    { "inventory_id": "BodyArmour1", "base_type": "Silk Coat", "unique_name": "Enfolding Dawn", "level_interval": [1, 100], "additional_text": "Maximum Spirit, Life" },
    { "inventory_id": "Gloves1", "base_type": "ES/EV Gloves", "level_interval": [1, 100], "additional_text": "Maximum Life, Resistances" },
    { "inventory_id": "Boots1", "base_type": "Movespeed Boots", "unique_name": "Wanderlust", "level_interval": [1, 100], "additional_text": "Movement Speed, Life" },
    { "inventory_id": "Amulet1", "base_type": "Solar Amulet", "level_interval": [1, 100], "additional_text": "Maximum Spirit, +Minion Skills" },
    { "inventory_id": "Ring1", "base_type": "Topaz Ring", "level_interval": [1, 100], "additional_text": "Lightning Res, Maximum Life" },
    { "inventory_id": "Belt1", "base_type": "Heavy Belt", "level_interval": [1, 100], "additional_text": "Maximum Life, Chaos Res" }
  ],
  "custom_vendor_blob": { "keep": true }
}"#;

    let pack = import_build(BuildImportInput::GggBuildJson(doc)).expect("import GGG .build");
    assert_eq!(pack.source, BuildSource::GggBuildJson);
    assert_eq!(pack.ascendancy.as_deref(), Some("Spirit Walker"));
    assert_eq!(
        pack.source_url.as_deref(),
        Some("https://maxroll.gg/poe2/planner/spirit-walker")
    );
    assert!(pack.accepts_class("Huntress"));
    assert!(pack.accepts_class("Spirit Walker"));
    assert!(pack.raw_ggg_doc.is_some());
    assert_eq!(
        pack.raw_ggg_doc.as_ref().unwrap()["custom_vendor_blob"]["keep"],
        true
    );

    // 2 brackets: [1, 20] and [21, 65] -> 2 cumulative PassiveTreeSteps.
    assert_eq!(pack.brackets.len(), 2);
    assert_eq!(pack.tree_steps.len(), 2);

    let graph = load_embedded_tree().unwrap();
    let p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;
    let ev11 = graph.node_by_string_id("evasion11").unwrap().skill_id;
    let sw_start = graph
        .node_by_string_id("AscendancyHuntress2Start")
        .unwrap()
        .skill_id;

    // Step 0 has 50459, p15 (WS1), ev11 (WS2); unknown synthetic 999999 is excluded from graph step.
    assert!(pack.tree_steps[0].nodes.contains(&50459));
    assert!(pack.tree_steps[0].nodes.contains(&p15));
    assert!(pack.tree_steps[0].nodes.contains(&ev11));
    assert!(!pack.tree_steps[0].nodes.contains(&999999));
    assert!(
        pack.tree_steps[0]
            .weapon_set_nodes
            .get(&1)
            .is_some_and(|v| v.contains(&p15))
    );
    assert_eq!(
        pack.tree_steps[0].weapon_set_nodes.get(&2),
        Some(&vec![ev11])
    );

    // Step 1 has 50459, ev11 (WS2), sw_start (and NOT p15 whose interval ended at 20).
    assert!(pack.tree_steps[1].nodes.contains(&50459));
    assert!(pack.tree_steps[1].nodes.contains(&ev11));
    assert!(pack.tree_steps[1].nodes.contains(&sw_start));
    assert!(!pack.tree_steps[1].nodes.contains(&p15));

    // D3: Every passive ID (both fixture ID 10201 and unknown synthetic ID 999999) is preserved in passive_priority!
    assert!(
        pack.brackets[0]
            .passive_priority
            .iter()
            .any(|m| m.passive_ids.contains(&10201))
    );
    assert!(
        pack.brackets[0]
            .passive_priority
            .iter()
            .any(|m| m.passive_ids.contains(&999999))
    );

    // Spirit gems split into spirit_gem_entries + spirit_gems; active skills stay in skill_links.
    assert!(
        pack.brackets[0]
            .spirit_gem_entries
            .iter()
            .any(|s| s.name == "Herald of Ice")
    );
    assert!(
        pack.brackets[0]
            .spirit_gems
            .contains(&"Herald of Ice".to_string())
    );
    assert!(
        pack.brackets[0]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Explosive Grenade")
    );
    assert!(
        pack.brackets[1]
            .spirit_gem_entries
            .iter()
            .any(|s| s.name == "Skeletal Arsonists")
    );

    // All 9 GearSlots populated from inventory_slots + legacy gear_stats intact.
    let slots: Vec<GearSlot> = pack.brackets[0]
        .gear_priorities
        .iter()
        .map(|g| g.slot)
        .collect();
    assert_eq!(slots, GearSlot::ALL.to_vec());
    assert_eq!(
        pack.brackets[0].gear_priorities[0]
            .leveling_unique
            .as_deref(),
        Some("Trenchtimbre")
    );
    assert!(!pack.brackets[0].gear_stats.is_empty());
}

#[test]
fn pob2_multi_spec_xml_preserves_steps_drops_disabled_skills_parses_9_slot_items_and_rejects_doctype()
 {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="55" className="Shadow" ascendClassName="Infiltrator"/>
  <Tree activeSpec="2">
    <Spec title="Act 1-2 Leveling" nodes="44683,10364,42857"/>
    <Spec title="Act 3-5 Midgame" nodes="44683,10364,42857,7576,33866"/>
    <Spec title="Endgame Maps" nodes="44683,10364,42857,7576,33866,49220"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 3 Setup">
      <Skill enabled="true" label="Main Attack">
        <Gem nameSpec="Eclipse Blade of Night" enabled="true"/>
        <Gem nameSpec="Martial Tempo" enabled="true"/>
        <Gem nameSpec="Disabled Support" enabled="false"/>
      </Skill>
      <Skill enabled="false" label="Old Leveling Skill">
        <Gem nameSpec="Shadow Strike" enabled="true"/>
        <Gem nameSpec="Close Combat" enabled="true"/>
      </Skill>
      <Skill label="Omitted Enabled Defaults True">
        <Gem nameSpec="Shadow Shroud" enabled="true"/>
        <Gem nameSpec="Persistence" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="2">
    <Item id="1">
Rarity: UNIQUE
Belmund's Bane
Impaling Dagger
--------
Physical Damage: 120-210
--------
+2 to Level of all Melee Skills
140% increased Physical Damage
25% increased Attack Speed
    </Item>
    <Item id="2">
Rarity: UNIQUE
Wanderlust
Wrapped Sandals
--------
20% increased Movement Speed
Cannot be Frozen
    </Item>
    <Item id="3">
Rarity: RARE
Viper Crest
Hybrid Hood
--------
+85 to maximum Life
+35% to Cold Resistance
+30% to Lightning Resistance
    </Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="2"/>
    </ItemSet>
    <ItemSet id="2">
      <Slot name="Weapon 1" itemId="1"/>
      <Slot name="Helmet" itemId="3"/>
      <Slot name="Boots" itemId="2"/>
    </ItemSet>
  </Items>
  <Notes>Multi-spec test build.</Notes>
</PathOfBuilding2>"#;

    let code = encode_pob2_xml(xml);
    let pack =
        import_build(BuildImportInput::Pob2ShareCode(&code)).expect("import multi-spec PoB2");

    assert_eq!(pack.source, BuildSource::Pob2ShareCode);
    assert_eq!(pack.ascendancy.as_deref(), Some("Infiltrator"));
    assert!(pack.accepts_class("Shadow"));
    assert!(pack.accepts_class("Infiltrator"));

    // All 3 <Spec> snapshots preserved as cumulative PassiveTreeSteps; activeSpec=2 populates bracket.
    assert_eq!(pack.tree_steps.len(), 3);
    assert_eq!(pack.tree_steps[0].label, "Act 1-2 Leveling");
    assert_eq!(pack.tree_steps[0].nodes, vec![44683, 10364, 42857]);
    assert_eq!(pack.tree_steps[1].label, "Act 3-5 Midgame");
    assert_eq!(
        pack.tree_steps[1].nodes,
        vec![44683, 10364, 42857, 7576, 33866]
    );
    assert_eq!(pack.tree_steps[1].note.as_deref(), Some("Active Spec"));
    assert_eq!(pack.tree_steps[2].label, "Endgame Maps");
    assert_eq!(
        pack.brackets[0].passive_node_ids,
        vec![44683, 10364, 42857, 7576, 33866]
    );

    // Disabled <Skill enabled="false"> dropped; omitted enabled kept; disabled <Gem> dropped.
    let links = &pack.brackets[0].skill_links;
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].primary_gem, "Eclipse Blade of Night");
    assert_eq!(links[0].support_gems, vec!["Martial Tempo"]);
    assert_eq!(links[0].change_tag.as_deref(), Some("Act 3 Setup"));
    assert_eq!(links[1].primary_gem, "Shadow Shroud");
    assert_eq!(links[1].support_gems, vec!["Persistence"]);
    assert!(!links.iter().any(|l| l.primary_gem == "Shadow Strike"));

    // Active <ItemSet id="2"> extracted into structured GearSlotPriority summaries (zero DPS math).
    let gear = &pack.brackets[0].gear_priorities;
    assert_eq!(gear.len(), 3);
    let weapon = gear.iter().find(|g| g.slot == GearSlot::Weapon).unwrap();
    assert_eq!(weapon.leveling_unique.as_deref(), Some("Belmund's Bane"));
    assert_eq!(weapon.recommended_base.as_deref(), Some("Impaling Dagger"));
    assert!(
        weapon
            .ranked_stats
            .iter()
            .any(|s| s.contains("increased Physical Damage"))
    );
    let helm = gear.iter().find(|g| g.slot == GearSlot::Helmet).unwrap();
    assert_eq!(helm.leveling_unique, None);
    assert_eq!(helm.recommended_base.as_deref(), Some("Hybrid Hood"));
    assert!(helm.ranked_stats.iter().any(|s| s.contains("maximum Life")));
    let boots = gear.iter().find(|g| g.slot == GearSlot::Boots).unwrap();
    assert_eq!(boots.leveling_unique.as_deref(), Some("Wanderlust"));

    // <!DOCTYPE ...> must stay strictly rejected.
    let hostile_xml =
        r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe "bad">]><PathOfBuilding2/>"#;
    let hostile_code = encode_pob2_xml(hostile_xml);
    let err = import_build(BuildImportInput::Pob2ShareCode(&hostile_code)).unwrap_err();
    assert!(matches!(err, ImportError::ForbiddenXmlEntity));
}

#[test]
fn f3_and_f8_pob2_maps_weapon_2_to_offhand_skips_swap_slots_and_unescapes_xml_spec_titles() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="35" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="2">
    <Spec title="Act 1 &amp; 2 &quot;Start&quot;" nodes="50459,56651"/>
    <Spec title="Act 3 &lt;Mid&gt; &apos;Bow&apos;" nodes="50459,56651,28992"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Main &amp; Clear">
      <Skill enabled="true">
        <Gem nameSpec="Ice Shot" enabled="true"/>
        <Gem nameSpec="Scattershot" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">
Rarity: UNIQUE
Widowhail
Crude Bow
--------
250% increased Bonuses gained from Equipped Quiver
    </Item>
    <Item id="2">
Rarity: RARE
Storm Fletch
Broadhead Quiver
--------
Adds 12 to 24 Cold Damage to Attacks
+2 to Level of all Projectile Skills
    </Item>
    <Item id="3">
Rarity: RARE
Swap Dagger
Glass Shank
--------
+99% Swap Weapon Mod Should Be Ignored
    </Item>
    <Item id="4">
Rarity: RARE
Swap Shield
Buckler
--------
+99% Swap Offhand Mod Should Be Ignored
    </Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1"/>
      <Slot name="Weapon 2" itemId="2"/>
      <Slot name="Weapon 1 Swap" itemId="3"/>
      <Slot name="Weapon 2 Swap" itemId="4"/>
    </ItemSet>
  </Items>
</PathOfBuilding2>"#;

    let code = encode_pob2_xml(xml);
    let pack = import_build(BuildImportInput::Pob2ShareCode(&code)).expect("import PoB2 XML");

    // F8: XML entities in <Spec title="..."> and <SkillSet title="..."> unescape cleanly.
    assert_eq!(pack.tree_steps[0].label, r#"Act 1 & 2 "Start""#);
    assert_eq!(pack.tree_steps[1].label, "Act 3 <Mid> 'Bow'");
    assert_eq!(
        pack.brackets[0].skill_links[0].change_tag.as_deref(),
        Some("Main & Clear")
    );

    // F3: Weapon 1 -> Weapon, Weapon 2 -> Offhand, and Weapon 1/2 Swap are skipped cleanly!
    let gear = &pack.brackets[0].gear_priorities;
    assert_eq!(gear.len(), 2, "swap slots must be skipped (got {gear:?})");

    let weapon = gear
        .iter()
        .find(|g| g.slot == GearSlot::Weapon)
        .expect("Weapon slot present");
    assert_eq!(weapon.leveling_unique.as_deref(), Some("Widowhail"));
    assert_eq!(weapon.recommended_base.as_deref(), Some("Crude Bow"));
    assert!(
        weapon
            .ranked_stats
            .iter()
            .all(|s| !s.contains("Swap Weapon Mod")),
        "Weapon 1 Swap must never bleed into Weapon"
    );

    let offhand = gear
        .iter()
        .find(|g| g.slot == GearSlot::Offhand)
        .expect("Weapon 2 must map to Offhand");
    assert_eq!(
        offhand.recommended_base.as_deref(),
        Some("Broadhead Quiver")
    );
    assert!(
        offhand
            .ranked_stats
            .iter()
            .any(|s| s.contains("Cold Damage to Attacks"))
    );
    assert!(
        offhand
            .ranked_stats
            .iter()
            .all(|s| !s.contains("Swap Offhand Mod")),
        "Weapon 2 Swap must never bleed into Offhand"
    );
}

#[test]
fn f1_ggg_importer_applies_live_poe2_1_0_gem_rename_table() {
    let doc = r#"{
  "name": "F1 Gem Rename Verification",
  "ascendancy": "Ranger1",
  "passives": [],
  "skills": [
    {
      "id": "Metadata/Items/Gems/SkillGemPlayerDefaultCrossbow",
      "level_interval": [1, 100],
      "support_skills": [
        "Metadata/Items/Gems/SupportGemMartialTempo",
        "Metadata/Items/Gems/SupportGemColdInfusion",
        "Metadata/Items/Gems/SupportGemGlaciation",
        "Metadata/Items/Gems/SupportGemConcentratedEffect",
        "Metadata/Items/Gems/SupportGemEnormity"
      ]
    },
    {
      "id": "Metadata/Items/Gem/SkillGemMirageArcher",
      "level_interval": [1, 100],
      "support_skills": [
        "Metadata/Items/Gems/SupportGemMartialTempoTwo",
        "Metadata/Items/Gems/SupportGemPrimalArmamentTwo"
      ]
    }
  ]
}"#;

    let pack = import_build(BuildImportInput::GggBuildJson(doc)).expect("import F1 test doc");
    let b = &pack.brackets[0];

    let xbow = b
        .skill_links
        .iter()
        .find(|s| s.primary_gem == "Crossbow Shot")
        .expect("SkillGemPlayerDefaultCrossbow must rename to Crossbow Shot");
    assert_eq!(
        xbow.support_gems,
        vec![
            "Rapid Attacks I",
            "Cold Attunement",
            "Freeze",
            "Concentrated Area",
            "Hulking Minions"
        ]
    );

    let mirage = b
        .spirit_gem_entries
        .iter()
        .find(|s| s.name == "Projected Mirage")
        .expect("SkillGemMirageArcher must rename to Projected Mirage and detect as Spirit");
    assert_eq!(
        mirage.support_gems,
        vec!["Rapid Attacks II", "Elemental Armament II"]
    );
}

#[test]
fn f2_all_17_persistent_spirit_gems_duplicate_tame_beast_and_structured_supports() {
    let all_17_ids = [
        ("SkillGemAscendancyMirageDeadeye", "Mirage Deadeye"),
        ("SkillGemConvalescence", "Convalescence"),
        ("SkillGemGhostDance", "Ghost Dance"),
        ("SkillGemGrimBargain", "Grim Bargain"),
        ("SkillGemHeraldOfIce", "Herald of Ice"),
        ("SkillGemJaggedEdge", "Jagged Edge"),
        ("SkillGemManaRemnants", "Mana Remnants"),
        ("SkillGemMirageArcher", "Projected Mirage"),
        ("SkillGemRavenousSwarm", "Ravenous Swarm"),
        ("SkillGemSkeletalCleric", "Skeletal Cleric"),
        ("SkillGemSkeletalSniper", "Skeletal Sniper"),
        ("SkillGemSkeletalWarriorWeaponSkill", "Skeletal Warrior"),
        ("SkillGemSummonBeast", "Tame Beast (Companion)"),
        ("SkillGemWarBanner", "War Banner"),
        ("SkillGemWildProtector", "Wild Protector"),
        ("SkillGemWindDancer", "Wind Dancer"),
        ("SkillGemWolfPack", "Wolf Pack"),
    ];

    let mut skill_objs: Vec<String> = all_17_ids
        .iter()
        .map(|(id, _)| {
            format!(
                r#"{{"id":"Metadata/Items/Gems/{id}","level_interval":[1,100],"support_skills":["Metadata/Items/Gems/SupportGemFeedingFrenzy"]}}"#
            )
        })
        .collect();
    // Add a SECOND distinct Tame Beast setup (like Spirit Walker Mid CI) with different supports & note!
    skill_objs.push(
        r#"{"id":"Metadata/Items/Gems/SkillGemSummonBeast","level_interval":[1,100],"additional_text":"Monkey","support_skills":["Metadata/Items/Gems/SupportGemMinionMeleeSplashTwo","Metadata/Items/Gems/SupportGemMartialTempoTwo"]}"#.to_string(),
    );

    let doc = format!(
        r#"{{"name":"F2 All 17 Spirit Gems","ascendancy":"Huntress2","passives":[],"skills":[{}]}}"#,
        skill_objs.join(",")
    );

    let pack = import_build(BuildImportInput::GggBuildJson(&doc)).expect("import F2 doc");
    let b = &pack.brackets[0];

    // Zero persistent spirit gems leak into active skill_links.
    assert!(
        b.skill_links.is_empty(),
        "all 17 persistent spirit gems must route to spirit_gem_entries (leaked: {:?})",
        b.skill_links
    );
    // 17 unique spirit gem names + 18 total entries (duplicate Tame Beast preserved!).
    assert_eq!(b.spirit_gems.len(), 17);
    assert_eq!(b.spirit_gem_entries.len(), 18);

    for (_, expected_name) in all_17_ids {
        assert!(
            b.spirit_gem_entries.iter().any(|e| e.name == expected_name),
            "missing persistent spirit gem {expected_name}"
        );
    }

    let tame_beasts: Vec<_> = b
        .spirit_gem_entries
        .iter()
        .filter(|e| e.name == "Tame Beast (Companion)")
        .collect();
    assert_eq!(
        tame_beasts.len(),
        2,
        "duplicate Tame Beast setups must both be preserved"
    );
    assert_eq!(tame_beasts[0].support_gems, vec!["Feeding Frenzy I"]);
    assert_eq!(tame_beasts[0].note, None);
    assert_eq!(
        tame_beasts[1].support_gems,
        vec!["Minion Splash II", "Rapid Attacks II"]
    );
    assert_eq!(
        tame_beasts[1].note.as_deref(),
        Some("Monkey"),
        "supports must stay in support_gems, not flattened into note"
    );
}

#[test]
fn f3_and_f4_weapon2_maps_to_offhand_without_overwriting_weapon1_and_strips_stat_headers() {
    let doc = r#"{
  "name": "F3 F4 Inventory Parsing",
  "ascendancy": "Ranger1",
  "passives": [],
  "skills": [],
  "inventory_slots": [
    {
      "inventory_id": "Weapon1",
      "level_interval": [1, 100],
      "additional_text": "<rgb(134, 189, 163)>{<b>{<m>{Warmonger Bow (Dex Base)}}}\r\n\r\n<b>{<m>{Stat Priority}}\r\n-------------------\r\n<s>{<b>{Required:}\r\n1. #% increased Physical Damage (local)\r\n2. Adds # to # Cold Damage (local)\r\n\r\n<b>{Optional:}\r\n3. # to Level of all Projectile Skills\r\n4. #% increased Attack Speed (local)}"
    },
    {
      "inventory_id": "Weapon2",
      "level_interval": [1, 100],
      "additional_text": "Base\r\nVolant Quiver\r\nStat Priority\r\n===================\r\nRequired\r\n1. Adds # to # Cold damage to Attacks\r\n2. #% increased Critical Hit Chance for Attacks\r\nOptional\r\n3. #% increased Critical Damage Bonus\r\n4. # to Level of all Projectile Skills"
    }
  ]
}"#;

    let pack = import_build(BuildImportInput::GggBuildJson(doc)).expect("import F3/F4 doc");
    let gear = &pack.brackets[0].gear_priorities;

    let weapon = gear
        .iter()
        .find(|g| g.slot == GearSlot::Weapon)
        .expect("Weapon1 maps to Weapon");
    assert_eq!(
        weapon.recommended_base.as_deref(),
        Some("Warmonger Bow (Dex Base)")
    );
    assert_eq!(
        weapon.ranked_stats,
        vec![
            "#% increased Physical Damage (local)",
            "Adds # to # Cold Damage (local)",
            "# to Level of all Projectile Skills",
            "#% increased Attack Speed (local)",
        ]
    );

    let offhand = gear
        .iter()
        .find(|g| g.slot == GearSlot::Offhand)
        .expect("Weapon2 (without space) must map to Offhand without overwriting Weapon1");
    assert_eq!(offhand.recommended_base.as_deref(), Some("Volant Quiver"));
    assert_eq!(
        offhand.ranked_stats,
        vec![
            "Adds # to # Cold damage to Attacks",
            "#% increased Critical Hit Chance for Attacks",
            "#% increased Critical Damage Bonus",
            "# to Level of all Projectile Skills",
        ]
    );
    for gp in gear {
        for stat in &gp.ranked_stats {
            let low = stat.to_ascii_lowercase();
            assert!(!low.contains("stat priority"));
            assert!(!low.starts_with("---"));
            assert!(!low.starts_with("==="));
            assert!(low != "base" && low != "required" && low != "optional");
        }
    }
}

#[test]
fn f5_and_f6_preserves_late_intervals_and_slices_universal_passives_with_spirit_walker_bfs() {
    // F5: Late.build [90,91] + [92,100] skills/inv vs [90,100] wrapper passives must NOT collapse!
    let late_doc = r#"{
  "name": "Spirit Walker Late Split",
  "ascendancy": "Huntress2",
  "passives": [
    { "id": "evasion11", "level_interval": [90, 100] },
    { "id": "dexterity25", "level_interval": [90, 100] }
  ],
  "skills": [
    { "id": "Metadata/Items/Gems/SkillGemPainOffering", "level_interval": [90, 91], "support_skills": ["Metadata/Items/Gems/SupportGemPersistence"] },
    { "id": "Metadata/Items/Gems/SkillGemPainOffering", "level_interval": [92, 100], "support_skills": ["Metadata/Items/Gems/SupportGemPersistenceTwo"] }
  ],
  "inventory_slots": [
    { "inventory_id": "Weapon1", "level_interval": [90, 91], "unique_name": "Trenchtimbre", "additional_text": "+1 to Minion Skills" },
    { "inventory_id": "Weapon1", "level_interval": [92, 100], "unique_name": "Trenchtimbre", "additional_text": "+2 to Minion Skills" }
  ]
}"#;
    let late_pack = import_build(BuildImportInput::GggBuildJson(late_doc)).expect("import Late");
    let late_ranges: Vec<(u8, u8)> = late_pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        late_ranges,
        vec![(90, 91), (92, 100)],
        "F5: [90,91] and [92,100] must not collapse under [90,100] passive wrapper"
    );

    // F6: Universal [1,100] passives with Spirit Walker out-of-order cluster nodes slice cleanly
    // across disjoint skill brackets AND every sliced prefix passes validate_connected_path!
    let graph = load_embedded_tree().expect("load tree");
    // Out-of-order Spirit Walker nodes straight from Campaign Minions (level 22):
    // `attributes37` (20952) and `companions55` (1448) appear at indices 0..5 BEFORE
    // their start bridge `evasion11` -> `dexterity25` -> ... -> `attributes29`!
    let sw_out_of_order = [
        "attributes37",
        "companions55",
        "dexterity80",
        "attributes9",
        "companions56",
        "companions58",
        "evasion11",
        "dexterity25",
        "dexterity24_",
        "dexterity23_",
        "ranger_huntress_notable1",
        "attributes36",
        "dexterity55",
        "dexterity34",
        "dexterity81",
        "dexterity82_",
        "dexterity54",
        "dexterity12_",
        "companions54",
        "companions69",
        "dexterity22",
        "dexterity21",
        "dexterity20",
        "attributes29",
        "AscendancyHuntress2Small3",
        "AscendancyHuntress2Notable3",
        "companions27",
        "companions60",
        "companions61",
        "companions66",
    ];
    let passives_json: Vec<String> = sw_out_of_order
        .iter()
        .map(|id| format!(r#"{{"id":"{id}","level_interval":[1,100]}}"#))
        .collect();
    let sw_doc = format!(
        r#"{{
  "name": "Spirit Walker Universal Prefix Slice",
  "ascendancy": "Huntress2",
  "passives": [{}],
  "skills": [
    {{ "id": "Metadata/Items/Gems/SkillGemPlayerDefaultCrossbow", "level_interval": [1, 5] }},
    {{ "id": "Metadata/Items/Gems/SkillGemExplosiveGrenade", "level_interval": [6, 14] }},
    {{ "id": "Metadata/Items/Gems/SkillGemPermafrostBolts", "level_interval": [15, 30] }},
    {{ "id": "Metadata/Items/Gems/SkillGemFlashGrenade", "level_interval": [31, 65] }}
  ]
}}"#,
        passives_json.join(",")
    );

    let sw_pack = import_build(BuildImportInput::GggBuildJson(&sw_doc)).expect("import SW");
    let sw_ranges: Vec<(u8, u8)> = sw_pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        sw_ranges,
        vec![
            (1, 5),
            (6, 14),
            (15, 30),
            (31, 45),
            (46, 53),
            (54, 60),
            (61, 65),
        ]
    );

    let counts: Vec<usize> = sw_pack
        .brackets
        .iter()
        .map(|b| b.passive_node_ids.len())
        .collect();
    assert!(
        counts[0] < counts[1] && counts[1] < counts[2] && counts.windows(2).all(|w| w[0] <= w[1]),
        "F6/v0.3.1: universal [1,100] passives must prefix-slice progressively and repeat full set once exhausted (got {counts:?})"
    );
    assert_eq!(*counts.last().unwrap(), sw_out_of_order.len());

    // Every single sliced prefix MUST pass strict connected-prefix validation for Spirit Walker!
    for (idx, b) in sw_pack.brackets.iter().enumerate() {
        graph
            .validate_connected_path("Huntress", Some("Spirit Walker"), &b.passive_node_ids)
            .unwrap_or_else(|e| {
                panic!(
                    "F6 Spirit Walker prefix bracket {idx} ({} nodes) disconnected: {e}",
                    b.passive_node_ids.len()
                )
            });
    }
}

#[test]
fn f1_appends_uncovered_passive_gear_and_stripped_wrapper_spans_without_dropping_data() {
    // Repro 1: passive-only [31, 50] and gear-only [51, 70] spans outside skill intervals [1, 15], [16, 30].
    let uncovered_doc = r#"{
  "name": "F1 Uncovered Passive And Gear Spans",
  "ascendancy": "Ranger1",
  "skills": [
    { "id": "Metadata/Items/Gems/SkillGemLightningArrow", "level_interval": [1, 15] },
    { "id": "Metadata/Items/Gems/SkillGemIceShot", "level_interval": [16, 30] }
  ],
  "passives": [
    { "id": "projectiles15", "level_interval": [1, 15] },
    { "id": "projectiles22", "level_interval": [31, 50] }
  ],
  "inventory_slots": [
    { "inventory_id": "Weapon1", "level_interval": [51, 70], "base_type": "Guardian Bow", "additional_text": "1. #% increased Physical Damage (local)" }
  ]
}"#;
    let pack = import_build(BuildImportInput::GggBuildJson(uncovered_doc))
        .expect("import F1 uncovered spans");
    let ranges: Vec<(u8, u8)> = pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        ranges,
        vec![(1, 15), (16, 30), (31, 50), (51, 70)],
        "F1: passive-only and gear-only intervals outside skill intervals must be appended"
    );
    let graph = load_embedded_tree().expect("load tree");
    let p22 = graph.node_by_string_id("projectiles22").unwrap().skill_id;
    assert!(
        pack.brackets[2].passive_node_ids.contains(&p22),
        "passive on [31, 50] must not be silently dropped"
    );
    assert!(
        pack.brackets[3]
            .gear_priorities
            .iter()
            .any(|g| g.slot == GearSlot::Weapon
                && g.recommended_base.as_deref() == Some("Guardian Bow")),
        "gear on [51, 70] must not be silently dropped"
    );

    // Repro 2: stripped wrapper interval [1, 50] spanning [1, 10] and [11, 20] has uncovered
    // tail [21, 50] carrying passive + gear data that must be preserved.
    let wrapper_doc = r#"{
  "name": "F1 Stripped Wrapper Uncovered Tail",
  "ascendancy": "Shadow1",
  "skills": [
    { "id": "Metadata/Items/Gems/SkillGemViperStrike", "level_interval": [1, 10] },
    { "id": "Metadata/Items/Gems/SkillGemBladeOfNight", "level_interval": [11, 20] },
    { "id": "Metadata/Items/Gems/SkillGemShroud", "level_interval": [1, 50] }
  ],
  "passives": [
    { "id": "attack_speed25", "level_interval": [1, 50] }
  ],
  "inventory_slots": [
    { "inventory_id": "Boots1", "level_interval": [1, 50], "base_type": "Lizardscale Boots", "additional_text": "1. #% increased Movement Speed" }
  ]
}"#;
    let wpack =
        import_build(BuildImportInput::GggBuildJson(wrapper_doc)).expect("import F1 wrapper doc");
    let wranges: Vec<(u8, u8)> = wpack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        wranges,
        vec![(1, 10), (11, 20), (21, 50)],
        "F1: stripped wrapper [1, 50] must preserve uncovered remainder [21, 50]"
    );
    let as25 = graph.node_by_string_id("attack_speed25").unwrap().skill_id;
    assert!(wpack.brackets[2].passive_node_ids.contains(&as25));
    assert!(
        wpack.brackets[2]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Shroud")
    );
    assert!(
        wpack.brackets[2]
            .gear_priorities
            .iter()
            .any(|g| g.slot == GearSlot::Boots
                && g.recommended_base.as_deref() == Some("Lizardscale Boots"))
    );
}

#[test]
fn f5_decimal_stats_are_never_corrupted_while_numbered_prefixes_strip_cleanly() {
    let doc = r#"{
  "name": "F5 Decimal Stat Preservation",
  "ascendancy": "Shadow1",
  "passives": [],
  "skills": [],
  "inventory_slots": [
    {
      "inventory_id": "Ring1",
      "level_interval": [1, 100],
      "additional_text": "Amethyst Ring\r\n\r\nStat Priority\r\n-------------------\r\n1. +Maximum Life\r\n1.5% Life Leech\r\n0.5% Mana Leech\r\n2. 1.5% Critical Hit Chance"
    },
    {
      "inventory_id": "Amulet1",
      "level_interval": [1, 100],
      "additional_text": "1.5% Life Leech, 0.5% Mana Leech, 1. +Maximum Life"
    }
  ]
}"#;
    let pack = import_build(BuildImportInput::GggBuildJson(doc)).expect("import F5 decimal doc");
    let gear = &pack.brackets[0].gear_priorities;

    let rings = gear
        .iter()
        .find(|g| g.slot == GearSlot::Rings)
        .expect("Rings present");
    assert_eq!(
        rings.ranked_stats,
        vec![
            "+Maximum Life",
            "1.5% Life Leech",
            "0.5% Mana Leech",
            "1.5% Critical Hit Chance",
        ]
    );

    let amulet = gear
        .iter()
        .find(|g| g.slot == GearSlot::Amulet)
        .expect("Amulet present");
    assert_eq!(
        amulet.ranked_stats,
        vec!["1.5% Life Leech", "0.5% Mana Leech", "+Maximum Life"]
    );
}

#[test]
fn f7_campaign_crossbow_skills_first_intervals_preserve_all_four_disjoint_brackets() {
    let doc = r#"{
  "name": "Minion Army Spirit Walker - Campaign Crossbow",
  "ascendancy": "Huntress2",
  "skills": [
    { "id": "Metadata/Items/Gems/SkillGemWhirlingSlash", "level_interval": [1, 1] },
    { "id": "Metadata/Items/Gems/SkillGemPlayerDefaultCrossbow", "level_interval": [2, 7], "support_skills": ["Metadata/Items/Gems/SupportGemScattershot"] },
    { "id": "Metadata/Items/Gems/SkillGemPlayerDefaultCrossbow", "level_interval": [8, 12], "support_skills": ["Metadata/Items/Gems/SupportGemScattershot", "Metadata/Items/Gems/SupportGemLightningInfusion"] },
    { "id": "Metadata/Items/Gems/SkillGemFreezingMark", "level_interval": [13, 100] }
  ],
  "passives": [
    { "id": "projectiles15", "level_interval": [1, 19] },
    { "id": "evasion11", "level_interval": [1, 100] },
    { "id": "attributes37", "level_interval": [20, 100] }
  ],
  "inventory_slots": [
    { "inventory_id": "Weapon1", "level_interval": [1, 100], "base_type": "Makeshift Crossbow", "additional_text": "1. #% increased Physical Damage (local)" }
  ]
}"#;
    let pack =
        import_build(BuildImportInput::GggBuildJson(doc)).expect("import Campaign Crossbow doc");
    let ranges: Vec<(u8, u8)> = pack
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(
        ranges,
        vec![(1, 1), (2, 7), (8, 12), (13, 100)],
        "F7: Campaign Crossbow must keep all 4 non-collapsed skills-first intervals"
    );
    assert!(
        pack.brackets[0]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Whirling Slash")
    );
    assert!(
        pack.brackets[1]
            .skill_links
            .iter()
            .any(|s| { s.primary_gem == "Crossbow Shot" && s.support_gems == vec!["Multishot I"] })
    );
    assert!(pack.brackets[2].skill_links.iter().any(|s| {
        s.primary_gem == "Crossbow Shot"
            && s.support_gems == vec!["Multishot I", "Lightning Attunement"]
    }));
    assert!(
        pack.brackets[3]
            .skill_links
            .iter()
            .any(|s| s.primary_gem == "Freezing Mark")
    );
}

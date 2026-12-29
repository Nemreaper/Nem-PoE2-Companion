use std::collections::BTreeSet;
use std::fs;
use std::io::Write;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{
    AttributeChoice, BuildImportInput, CompanionSession, EquippedSlot, GearSlot, STATE_FILENAME,
    STATE_SCHEMA_VERSION, SessionEvent, bundled_build_pack_by_id, bundled_build_packs,
    derive_pob2_item_class, import_build, load_embedded_tree, load_session, pack_ascendancy,
    pack_base_class, partition_act_window_evenly, primary_skill_of_stage, project_step_diff,
    realistic_campaign_main_passive_budget, resolve_pob2_mod_line,
};
use tempfile::TempDir;

fn encode_pob2_xml(xml: &str) -> String {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).expect("zlib write");
    let compressed = enc.finish().expect("zlib finish");
    URL_SAFE.encode(compressed)
}

#[test]
fn v040_untouched_and_customized_starter_migrations_preserve_edits_and_progress() {
    // 1. Untouched v0.4.0 state.json: Deadeye had 9 brackets (b1..b9), saved on b3 (step idx 2)
    //    with verbatim v0.4.0 notes/regex. Must upgrade cleanly to 10-stage v0.5.0 Deadeye,
    //    NOT duplicate old v0.4.0 notes across b2 & b2_swap, and remap active_bracket_id/step idx.
    let tmp_untouched = TempDir::new().unwrap();
    let mut old_deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    // Synthesize exact v0.4.0 9-bracket Deadeye layout from shipped v0.4.0 defaults.
    old_deadeye
        .brackets
        .retain(|b| b.id != "ice_shot_deadeye_b2_swap");
    old_deadeye.brackets[1].max_level = 15;
    old_deadeye.brackets[1].act_hint = "Act 1".to_string();
    old_deadeye.brackets[1].vendor_regex = "bow|quiver|cold|proj|movespeed".to_string();
    old_deadeye.brackets[1].notes = "Adds Freezing Salvo, Herald of Ice, Snipe, Stormcaller Arrow, and Ice-Tipped Arrows; claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit).".to_string();

    let v040_untouched = serde_json::json!({
        "schema_version": STATE_SCHEMA_VERSION,
        "active_build_id": "ice_shot_deadeye",
        "builds": [old_deadeye],
        "build_progress": {
            "ice_shot_deadeye": {
                "level": 20,
                "active_bracket_id": "ice_shot_deadeye_b3",
                "selected_tree_step_idx": 2
            }
        },
        "bonuses_migrated_v024": true,
        "v030_presets_migrated": true
    });
    fs::write(
        tmp_untouched.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&v040_untouched).unwrap(),
    )
    .unwrap();

    let loaded_untouched = load_session(tmp_untouched.path())
        .unwrap()
        .expect("untouched v0.4.0 loads");
    let dd = loaded_untouched.active_build().unwrap();
    assert_eq!(dd.brackets.len(), 10);
    assert_eq!(dd.brackets[1].id, "ice_shot_deadeye_b2");
    assert_eq!(dd.brackets[2].id, "ice_shot_deadeye_b2_swap");
    // Untouched v0.4.0 notes must upgrade cleanly to v0.5.0 without duplicating across b2/b2_swap.
    assert!(dd.brackets[1].notes.contains("Lv 6-14 Lightning Arrow"));
    assert!(dd.brackets[2].notes.contains("Lv 15 Ice Shot swap"));
    assert_ne!(dd.brackets[1].notes, dd.brackets[2].notes);
    // Saved b3 & step index 2 remapped cleanly to new b3 index 3!
    assert_eq!(
        loaded_untouched.saved_bracket_index_for_active_build(),
        Some(3)
    );
    assert_eq!(
        loaded_untouched.saved_tree_step_index_for_active_build(),
        Some(3)
    );

    // 2. Customized v0.4.0 state.json + user_modified=true starter skip.
    let tmp_custom = TempDir::new().unwrap();
    let mut custom_deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    custom_deadeye
        .brackets
        .retain(|b| b.id != "ice_shot_deadeye_b2_swap");
    custom_deadeye.brackets[1].max_level = 15;
    custom_deadeye.brackets[1].vendor_regex = "my_custom_bow_regex".to_string();
    custom_deadeye.brackets[1].notes = "My custom Act 1 reminder!".to_string();

    let mut modified_assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    modified_assassin.user_modified = true;
    modified_assassin.brackets[0].notes = "Edited in-app by player".to_string();
    modified_assassin.brackets.truncate(2);

    let v040_custom = serde_json::json!({
        "schema_version": STATE_SCHEMA_VERSION,
        "active_build_id": "ice_shot_deadeye",
        "builds": [custom_deadeye, modified_assassin],
        "bonuses_migrated_v024": true,
        "v030_presets_migrated": true
    });
    fs::write(
        tmp_custom.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&v040_custom).unwrap(),
    )
    .unwrap();

    let loaded_custom = load_session(tmp_custom.path())
        .unwrap()
        .expect("custom v0.4.0 loads");
    let dd_c = loaded_custom
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(dd_c.brackets[1].vendor_regex, "my_custom_bow_regex");
    assert_eq!(dd_c.brackets[1].notes, "My custom Act 1 reminder!");

    // user_modified=true starter MUST skip refresh completely!
    let assn_c = loaded_custom
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert!(assn_c.user_modified);
    assert_eq!(assn_c.brackets.len(), 2);
    assert_eq!(assn_c.brackets[0].notes, "Edited in-app by player");
}

#[test]
fn starter_packs_29_stages_primary_skills_1_to_6_priorities_advice_quests_and_connectivity() {
    let graph = load_embedded_tree().expect("embedded tree");
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);

    let total_stages: usize = packs.iter().map(|p| p.brackets.len()).sum();
    assert_eq!(total_stages, 29, "10 + 9 + 10 = 29 starter stages");

    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    assert_eq!(deadeye.brackets.len(), 10);
    // b1: Lv 1-5, primary skill skips Escape Shot -> Lightning Arrow.
    assert_eq!(
        (deadeye.brackets[0].min_level, deadeye.brackets[0].max_level),
        (1, 5)
    );
    assert_eq!(
        primary_skill_of_stage(&deadeye.brackets[0]),
        Some("Lightning Arrow")
    );
    // b2: Lv 6-14, trimmed 18 -> 17 main passives respecting Lv 14 budget (17).
    assert_eq!(
        (deadeye.brackets[1].min_level, deadeye.brackets[1].max_level),
        (6, 14)
    );
    assert_eq!(deadeye.brackets[1].passive_node_ids.len(), 17);
    assert!(
        deadeye.brackets[1].passive_node_ids.len() <= realistic_campaign_main_passive_budget(14)
    );
    assert_eq!(
        primary_skill_of_stage(&deadeye.brackets[1]),
        Some("Lightning Arrow")
    );
    // b2_swap: Lv 15 Ice Shot Swap carrying all 18 Act 1 main passives + Ice Shot primary skill.
    assert_eq!(deadeye.brackets[2].id, "ice_shot_deadeye_b2_swap");
    assert_eq!(
        (deadeye.brackets[2].min_level, deadeye.brackets[2].max_level),
        (15, 15)
    );
    assert_eq!(deadeye.brackets[2].passive_node_ids.len(), 18);
    assert_eq!(
        primary_skill_of_stage(&deadeye.brackets[2]),
        Some("Ice Shot")
    );
    assert!(
        deadeye.brackets[2]
            .skill_links
            .iter()
            .any(|l| l.primary_gem == "Escape Shot")
    );
    assert!(
        deadeye.brackets[2]
            .skill_links
            .iter()
            .any(|l| l.primary_gem == "Freezing Salvo")
    );
    assert!(
        deadeye.brackets[2]
            .spirit_gems
            .iter()
            .any(|s| s == "Herald of Ice")
    );

    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    assert_eq!(assassin.brackets.len(), 9);
    let sw = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    assert_eq!(sw.brackets.len(), 10);

    for pack in &packs {
        assert_eq!(
            pack.recommended_quest_choices.len(),
            6,
            "{} must recommend all 6 verified Act 3/4 quest choices",
            pack.id
        );
        let base_class = pack_base_class(graph, pack);
        let asc = pack_ascendancy(graph, pack);
        for b in &pack.brackets {
            graph
                .validate_connected_path(&base_class, asc.as_deref(), &b.passive_node_ids)
                .unwrap_or_else(|e| panic!("{} {} connectivity failed: {e}", pack.id, b.id));
            assert_eq!(b.gear_priorities.len(), 9);
            for gp in &b.gear_priorities {
                assert!(
                    gp.ranked_stats.len() >= 6,
                    "{} {} {:?} must have >= 6 ranked stats, got {}",
                    pack.id,
                    b.id,
                    gp.slot,
                    gp.ranked_stats.len()
                );
                assert!(
                    gp.base_implicit_advice
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty()),
                    "{} {} {:?} missing base_implicit_advice",
                    pack.id,
                    b.id,
                    gp.slot
                );
            }
        }
    }
}

#[test]
fn pob2_same_act_even_partition_golden_vectors_multi_skillset_and_i2_boundary_clamps() {
    // 1. Exact golden vectors from 01-Spec.md (`B3`).
    assert_eq!(partition_act_window_evenly(1, 15, 2), vec![(1, 8), (9, 15)]);
    assert_eq!(
        partition_act_window_evenly(1, 15, 3),
        vec![(1, 5), (6, 10), (11, 15)]
    );
    assert_eq!(
        partition_act_window_evenly(46, 53, 3),
        vec![(46, 48), (49, 51), (52, 53)]
    );

    // 2. Multi-<SkillSet> XML with 3 Act 1 sets lacking explicit levels + activeSkillSet="2".
    let xml_even = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="15" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1">
    <Spec title="Act 1" nodes="56651,35234,6789,4313,28992,13783"/>
  </Tree>
  <Skills activeSkillSet="2">
    <SkillSet id="1" title="Act 1 Opener">
      <Skill enabled="true"><Gem nameSpec="Lightning Arrow" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="2" title="Act 1 Mid">
      <Skill enabled="true"><Gem nameSpec="Freezing Salvo" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="3" title="Act 1 Ice Shot">
      <Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
</PathOfBuilding2>"#;

    let pack_even = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(xml_even)))
        .expect("import even Act 1 split");
    assert_eq!(pack_even.brackets.len(), 3);
    assert_eq!(pack_even.default_active_stage_idx, Some(1));
    let spans: Vec<(u8, u8)> = pack_even
        .brackets
        .iter()
        .map(|b| (b.min_level, b.max_level))
        .collect();
    assert_eq!(spans, vec![(1, 5), (6, 10), (11, 15)]);

    // 3. Guardrail I2: mixed explicit/implicit AND duplicate min_level in one Act (Act 1 [1..15]),
    //    with activeSkillSet pointing to a duplicate-level stage.
    //    Must clamp within [1, 15], keep max_level >= min_level on ALL stages, and NEVER drop
    //    the activeSkillSet stage!
    let xml_i2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="15" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1">
    <Spec title="Act 1" nodes="56651,35234,6789"/>
  </Tree>
  <Skills activeSkillSet="2">
    <SkillSet id="1" title="Act 1 Implicit Starter">
      <Skill enabled="true"><Gem nameSpec="Lightning Arrow" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="2" title="Act 1 Lv 10 Swap A">
      <Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="3" title="Act 1 Lv 10 Swap B">
      <Skill enabled="true"><Gem nameSpec="Snipe" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
</PathOfBuilding2>"#;

    let pack_i2 = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(xml_i2)))
        .expect("import I2 mixed/duplicate Act 1");
    assert_eq!(pack_i2.brackets.len(), 3, "I2: must NEVER drop any stage");
    for b in &pack_i2.brackets {
        assert!(
            b.min_level >= 1 && b.max_level <= 15,
            "I2: bounds must stay clamped within Act 1 [1,15], got {:?}",
            (b.min_level, b.max_level)
        );
        assert!(
            b.max_level >= b.min_level,
            "I2: max_level must be >= min_level even on duplicate min_level, got {:?}",
            (b.min_level, b.max_level)
        );
    }
    let active_idx = pack_i2
        .default_active_stage_idx
        .expect("activeSkillSet stage must be tracked");
    assert_eq!(
        pack_i2.brackets[active_idx].skill_links[0].primary_gem, "Ice Shot",
        "I2: activeSkillSet stage must survive intact"
    );
}

#[test]
fn pob2_i1_item_set_monotonic_ratio_tiebreak_and_empty_active_item_set_fallback() {
    // 1. I1 Monotonic ratio tie-break: 3 stages, 2 untitled non-empty ItemSets ->
    //    stage 0 (0/2=0.0) -> Set 1, stage 1 (1/2=0.5 exact tie -> doc order) -> Set 1,
    //    stage 2 (2/2=1.0) -> Set 2.
    let xml_ratio = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="45" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1"><Spec title="Tree" nodes="56651,35234"/></Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 1"><Skill enabled="true"><Gem nameSpec="Lightning Arrow" enabled="true"/></Skill></SkillSet>
    <SkillSet id="2" title="Act 2"><Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill></SkillSet>
    <SkillSet id="3" title="Act 3"><Skill enabled="true"><Gem nameSpec="Snipe" enabled="true"/></Skill></SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">
Rarity: RARE
Early Bow
Shortbow
--------
+10 to Dexterity
    </Item>
    <Item id="2">
Rarity: RARE
Late Bow
Dualstring Bow
--------
+30 to Dexterity
    </Item>
    <ItemSet id="1"><Slot name="Weapon 1" itemId="1"/></ItemSet>
    <ItemSet id="2"><Slot name="Weapon 1" itemId="2"/></ItemSet>
  </Items>
</PathOfBuilding2>"#;

    let pack_ratio = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(xml_ratio)))
        .expect("import I1 ratio");
    assert_eq!(pack_ratio.brackets.len(), 3);
    assert_eq!(
        pack_ratio.brackets[0].pob2_reference_gear[&EquippedSlot::Weapon].item_name,
        "Early Bow"
    );
    assert_eq!(
        pack_ratio.brackets[1].pob2_reference_gear[&EquippedSlot::Weapon].item_name,
        "Early Bow",
        "I1: exact 0.5 tie must break in document order toward earlier ItemSet"
    );
    assert_eq!(
        pack_ratio.brackets[2].pob2_reference_gear[&EquippedSlot::Weapon].item_name,
        "Late Bow"
    );

    // 2. I1 Fallback: activeItemSet points to an empty set (id="1") or invalid id ("99") ->
    //    must fall back to the first non-empty <ItemSet> (id="2").
    for bad_active in ["1", "99"] {
        let xml_fallback = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="30" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1"><Spec title="Tree" nodes="56651,35234"/></Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 2"><Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill></SkillSet>
  </Skills>
  <Items activeItemSet="{bad_active}">
    <Item id="2">
Rarity: RARE
Fallback Bow
Dualstring Bow
--------
+22 to Dexterity
    </Item>
    <ItemSet id="1"/>
    <ItemSet id="2"><Slot name="Weapon 1" itemId="2"/></ItemSet>
  </Items>
</PathOfBuilding2>"#
        );
        let pack_fb = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(
            &xml_fallback,
        )))
        .expect("import I1 fallback");
        assert_eq!(
            pack_fb.brackets[0].pob2_reference_gear[&EquippedSlot::Weapon].item_name,
            "Fallback Bow",
            "I1: activeItemSet={bad_active} must fall back to first non-empty ItemSet"
        );
    }
}

#[test]
fn pob2_i4_sole_non_empty_skillset_fallback_runs_single_tree_act_slicing() {
    // Use real connected Deadeye nodes (> 18 nodes) so single-tree Act slicing triggers.
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let nodes_csv: String = deadeye.brackets[4]
        .passive_node_ids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");

    for skills_header in [
        r#"<Skills>"#,                     // absent activeSkillSet
        r#"<Skills activeSkillSet="99">"#, // out-of-range activeSkillSet
        r#"<Skills activeSkillSet="1">"#,  // points to empty SkillSet id="1"
    ] {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="55" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1"><Spec title="Default" nodes="{nodes_csv}"/></Tree>
  {skills_header}
    <SkillSet id="1" title="Empty Set"/>
    <SkillSet id="2" title="Sole Real Set">
      <Skill enabled="true">
        <Gem nameSpec="Ice Shot" enabled="true"/>
        <Gem nameSpec="Rapid Attacks I" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
</PathOfBuilding2>"#
        );
        let pack = import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(&xml)))
            .expect("I4 sole non-empty skillset import");
        assert_eq!(
            pack.brackets.len(),
            7,
            "I4 ({skills_header}): sole non-empty SkillSet must run single-tree 7-stage Act slicing"
        );
        assert_eq!(
            pack.brackets[0].skill_links[0].primary_gem, "Ice Shot",
            "I4 ({skills_header}): sole non-empty SkillSet skills must populate sliced stages"
        );
    }
}

#[test]
fn pob2_item_parsing_dual_cap_removal_implicits_n_range_resolution_and_i3_item_classes() {
    // 1. Direct range resolution unit checks (`round(A + t*(B-A))`, default t=0.5).
    assert_eq!(
        resolve_pob2_mod_line("{range:0.75}+(20-40) to Strength"),
        "+35 to Strength"
    );
    assert_eq!(
        resolve_pob2_mod_line("{range:0}+(20-40) to Dexterity"),
        "+20 to Dexterity"
    );
    assert_eq!(
        resolve_pob2_mod_line("{crafted}+(10-20)% to Fire Resistance"),
        "+15% to Fire Resistance"
    );

    // 2. Guardrail I3: exact item_class derivation across Dagger, Buckler, Claw, Sword, Axe, Flail, Talisman, etc.
    for (slot, base, expected_class) in [
        ("Weapon 1", Some("Impaling Dagger"), "Daggers"),
        ("Weapon 1", Some("Glass Shank"), "Daggers"),
        ("Weapon 2", Some("Iron Buckler"), "Bucklers"),
        ("Weapon 1", Some("Bone Claw"), "Claws"),
        ("Weapon 1", Some("Broad Sword"), "One Hand Swords"),
        ("Weapon 1", Some("Iron Greatsword"), "Two Hand Swords"),
        ("Weapon 1", Some("Battle Axe"), "One Hand Axes"),
        ("Weapon 1", Some("Stone Greataxe"), "Two Hand Axes"),
        ("Weapon 1", Some("Spiked Flail"), "Flails"),
        ("Weapon 1", Some("Beast Talisman"), "Talismans"),
        ("Weapon 1", Some("Dualstring Bow"), "Bows"),
        ("Weapon 2", Some("Primed Quiver"), "Quivers"),
        ("Weapon 2", Some("Crystal Focus"), "Foci"),
        ("Flask 1", Some("Ultimate Life Flask"), "Life Flasks"),
        ("Flask 2", Some("Ultimate Mana Flask"), "Mana Flasks"),
        ("Charm 1", Some("Stone Charm"), "Charms"),
    ] {
        assert_eq!(
            derive_pob2_item_class(slot, base),
            expected_class,
            "I3 slot={slot} base={base:?}"
        );
    }

    // 3. Full PoB2 XML item parsing: Implicits: 2 + 8 explicit mods + {range:t} + Swap/Flask/Charm 17-slot gear.
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="65" className="Shadow" ascendClassName="Assassin"/>
  <Tree activeSpec="1"><Spec title="Tree" nodes="44683,10364"/></Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Endgame">
      <Skill enabled="true"><Gem nameSpec="Eclipse Blade" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">
Rarity: RARE
Night Piercer
Impaling Dagger
Item Level: 68
LevelReq: 62
Implicits: 2
{range:0.5}+(10-20) to Dexterity
{range:1}+(20-30)% to Fire Resistance
{range:0.75}+(40-80) to maximum Life
+25% to Cold Resistance
+28% to Lightning Resistance
+19% to Chaos Resistance
+18 to Intelligence
+22 to Strength
14% increased Attack Speed
28% increased Critical Hit Chance
    </Item>
    <Item id="2">
Rarity: RARE
Aegis Shell
Iron Buckler
Implicits: 1
+12% to all Elemental Resistances
+60 to maximum Life
    </Item>
    <Item id="3">
Rarity: RARE
Swap Talon
Bone Claw
Implicits: 0
+15 to Dexterity
    </Item>
    <Item id="4">
Rarity: MAGIC
Ultimate Life Flask
Implicits: 0
50% of Recovery applied Instantly
    </Item>
    <Item id="5">
Rarity: MAGIC
Stone Charm
Implicits: 1
Used when you become Stunned
20% increased Duration
    </Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1"/>
      <Slot name="Weapon 2" itemId="2"/>
      <Slot name="Weapon 1 Swap" itemId="3"/>
      <Slot name="Flask 1" itemId="4"/>
      <Slot name="Charm 1" itemId="5"/>
    </ItemSet>
  </Items>
</PathOfBuilding2>"#;

    let pack =
        import_build(BuildImportInput::Pob2ShareCode(&encode_pob2_xml(xml))).expect("import items");
    let b = &pack.brackets[0];

    // 17-slot pob2_reference_gear preserves Weapon, Offhand, Weapon2 (Swap), LifeFlask, Charm1!
    let wpn = &b.pob2_reference_gear[&EquippedSlot::Weapon];
    assert_eq!(wpn.item_class, "Daggers");
    assert_eq!(
        wpn.implicit_mods,
        vec!["+15 to Dexterity", "+30% to Fire Resistance"]
    );
    assert_eq!(
        wpn.mods.len(),
        8,
        "uncapped explicit mod retention must preserve all 8 mods"
    );
    assert_eq!(wpn.mods[0], "+70 to maximum Life");

    let off = &b.pob2_reference_gear[&EquippedSlot::Offhand];
    assert_eq!(off.item_class, "Bucklers");
    assert_eq!(off.implicit_mods, vec!["+12% to all Elemental Resistances"]);

    assert_eq!(
        b.pob2_reference_gear[&EquippedSlot::Weapon2].item_class,
        "Claws"
    );
    assert_eq!(
        b.pob2_reference_gear[&EquippedSlot::LifeFlask].item_class,
        "Life Flasks"
    );
    assert_eq!(
        b.pob2_reference_gear[&EquippedSlot::Charm1].item_class,
        "Charms"
    );

    // GearSlotPriority cap raised from 4 -> 6!
    let wpn_prio = b
        .gear_priorities
        .iter()
        .find(|gp| gp.slot == GearSlot::Weapon)
        .unwrap();
    assert_eq!(
        wpn_prio.ranked_stats.len(),
        6,
        "GearSlotPriority cap must allow 6 stats (second 4-mod cap removed)"
    );
}

#[test]
fn ggg_build_rgb_hover_hints_extract_option_section_and_keep_nodes_unpicked() {
    let graph = load_embedded_tree().expect("embedded tree");
    let attr_nodes: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.is_attribute)
        .take(3)
        .collect();
    let non_attr_node = graph
        .nodes
        .iter()
        .find(|n| !n.is_attribute && !n.string_id.is_empty())
        .unwrap();

    // Real Maxroll `.build` markup format where chained attribute nodes carry BOTH a
    // `Next node: Attribute (<rgb(...)>)` AND an `Option: <rgb(...)>{Attribute} is recommended`.
    let build_json = serde_json::json!({
        "name": "RGB Hint Real Format",
        "ascendancy": "Shadow1",
        "skills": [{
            "id": "Metadata/Items/Gems/SkillGemIceShot",
            "level_interval": [1, 65],
            "support_skills": []
        }],
        "passives": [
            {
                "id": non_attr_node.string_id,
                "level_interval": [1, 65],
                "additional_text": "<b>{<m>{Allocation Step #1}}\r\n<s>{- }<i>{<s>{Next node: Attribute (<rgb(134, 189, 163)>{Attribute})}}"
            },
            {
                "id": attr_nodes[0].string_id,
                "level_interval": [1, 65],
                "additional_text": "<b>{<m>{Allocation Step #2}}\r\n<s>{- }<i>{<s>{Next node: Attribute (<rgb(162, 207, 251)>{Attribute})}}\r\n\r\n<b>{<m>{Option:}}\r\n<s>{<rgb(134, 189, 163)>{Attribute} is recommended}"
            },
            {
                "id": attr_nodes[1].string_id,
                "level_interval": [1, 65],
                "additional_text": "<b>{<m>{Allocation Step #3}}\r\n<s>{- }<i>{<s>{Next node: Attack Damage}}\r\n\r\n<b>{<m>{Option:}}\r\n<s>{<rgb(200, 103, 110)>{Attribute} is recommended}"
            },
            {
                "id": attr_nodes[2].string_id,
                "level_interval": [1, 65],
                "additional_text": "<b>{<m>{Option:}}\r\n<s>{<rgb(162, 207, 251)>{Attribute} is recommended}"
            }
        ]
    });

    let pack = import_build(BuildImportInput::GggBuildJson(
        &serde_json::to_string(&build_json).unwrap(),
    ))
    .expect("import .build with RGB hints");

    // Non-attribute node must NOT appear in recommended_attribute_hints.
    assert!(
        !pack
            .recommended_attribute_hints
            .contains_key(&non_attr_node.skill_id)
    );
    // Node 0's Option: is Dex (134,189,163), NOT Next node's Int (162,207,251)!
    assert_eq!(
        pack.recommended_attribute_hints
            .get(&attr_nodes[0].skill_id),
        Some(&AttributeChoice::Dex)
    );
    assert_eq!(
        pack.recommended_attribute_hints
            .get(&attr_nodes[1].skill_id),
        Some(&AttributeChoice::Str)
    );
    assert_eq!(
        pack.recommended_attribute_hints
            .get(&attr_nodes[2].skill_id),
        Some(&AttributeChoice::Int)
    );

    // ADR-0006: registering the imported pack leaves ALL selectable attribute nodes unpicked (`?`).
    let mut session = CompanionSession::new();
    let (bid, _) = session.register_imported_build(pack, true);
    assert!(session.selectable_attribute_picks_for(&bid).is_none());
    // Mark node 0 as live-allocated -> still unpicked (`?`), contributes 0 to tally!
    session.apply(SessionEvent::SetManualPassiveTaken {
        build_id: bid.clone(),
        skill_id: attr_nodes[0].skill_id,
        taken: true,
    });
    let tally = session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();
    assert_eq!(tally.unpicked_attribute_nodes, 1);
    assert_eq!(tally.passive_picked_attrs, (0, 0, 0));
}

#[test]
fn tree_step_diff_primary_next_node_matches_first_frontier_node() {
    let graph = load_embedded_tree().expect("embedded tree");
    for pack in bundled_build_packs() {
        // Fresh character (empty live_allocated): primary_next_node == next_frontier_nodes[0].
        let diff = project_step_diff(graph, &pack, 1, &BTreeSet::new());
        assert_eq!(
            diff.primary_next_node,
            diff.next_frontier_nodes.first().map(|s| s.node_idx),
            "primary_next_node must strictly equal next_frontier_nodes.first() for {}",
            pack.id
        );
        assert!(diff.primary_next_node.is_some());

        // Once all nodes in step 1 are allocated, primary_next_node == None.
        let all_taken: BTreeSet<u32> = pack.brackets[1].passive_node_ids.iter().copied().collect();
        let diff_done = project_step_diff(graph, &pack, 1, &all_taken);
        assert_eq!(diff_done.primary_next_node, None);
        assert!(diff_done.next_frontier_nodes.is_empty());
    }
}

//! Ticket 06 core tests:
//! - Offline Trade2 Resistance Auto-Flex (lowest uncapped elemental + Chaos promotion once ele >= 75%)
//! - Strict `MAX_TRADE2_STATS_PER_QUERY = 5` cap and official URL prefix
//! - Opt-in `LoadPob2ReferenceGear` (supplied-slots-only, conflict detection, `clear_other_slots`,
//!   and nearest-earlier / first-non-empty stage fallback)

use std::collections::BTreeMap;
use std::io::Write;

use base64::Engine;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{
    BuildImportInput, CompanionSession, EquippedItem, EquippedSlot, GearSlot, GearSlotPriority,
    ItemRarity, LevelBracket, MAX_BUILD_PRIORITY_STATS, PlayerStatus, ResistanceKind, SessionEvent,
    TRADE2_SEARCH_URL_PREFIX, Trade2Settings, build_trade2_equipped_slot_search_with_flex,
    build_trade2_slot_search_with_flex, import_build, is_generic_elemental_resistance_priority,
    parse_poe2_clipboard_items, rank_resistance_flex, resolve_pob2_reference_gear_for_stage,
};

fn encode_pob2_xml(xml: &str) -> String {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).unwrap();
    let compressed = enc.finish().unwrap();
    base64::engine::general_purpose::URL_SAFE.encode(compressed)
}

#[test]
fn trade2_auto_flex_targets_lowest_uncapped_resist_promotes_chaos_and_caps_at_5_stats() {
    // 1. Generic vs specific resistance classification guard.
    assert!(is_generic_elemental_resistance_priority(
        "+#% to all Elemental Resistances"
    ));
    assert!(is_generic_elemental_resistance_priority(
        "Elemental Resistances"
    ));
    assert!(is_generic_elemental_resistance_priority("Resists"));
    assert!(!is_generic_elemental_resistance_priority(
        "+#% to Fire Resistance"
    ));
    assert!(!is_generic_elemental_resistance_priority(
        "+#% to Cold Resistance"
    ));
    assert!(!is_generic_elemental_resistance_priority(
        "+#% to Lightning Resistance"
    ));
    assert!(!is_generic_elemental_resistance_priority(
        "+#% to Chaos Resistance"
    ));
    assert!(!is_generic_elemental_resistance_priority(
        "Minions have +#% to all Elemental Resistances"
    ));

    // 2. 6-stat ladder with generic elemental resistance flexes to lowest uncapped resist (Cold).
    let gp = GearSlotPriority {
        slot: GearSlot::Boots,
        recommended_base: Some("Rawhide Boots".to_string()),
        base_implicit_advice: Some("Evasion base for Ranger defense".to_string()),
        ranked_stats: vec![
            "#% increased Movement Speed".to_string(),
            "+# to maximum Life".to_string(),
            "+#% to all Elemental Resistances".to_string(),
            "+# to Dexterity".to_string(),
            "+# to Strength".to_string(),
            "+# to Intelligence".to_string(),
        ],
        leveling_unique: None,
    };
    let bracket = LevelBracket {
        id: "act2".to_string(),
        min_level: 17,
        max_level: 33,
        act_hint: "Act 2".to_string(),
        skill_links: vec![],
        spirit_gems: vec![],
        spirit_gem_entries: vec![],
        passive_priority: vec![],
        passive_node_ids: vec![],
        gear_stats: vec![],
        weapon_bases: vec![],
        gear_priorities: vec![gp.clone()],
        pob2_reference_gear: BTreeMap::new(),
        vendor_regex: String::new(),
        notes: String::new(),
        stage_sections: BTreeMap::new(),
        pob2_spec_ordinal: None,
        pob2_skill_set_id: None,
    };
    let status = PlayerStatus {
        level: 28,
        ..PlayerStatus::new()
    };
    let settings = Trade2Settings::default();

    let low_cold = rank_resistance_flex(45, -10, 22, 0);
    assert_eq!(low_cold.primary_target, Some(ResistanceKind::Cold));

    let plan_cold = build_trade2_slot_search_with_flex(
        &gp,
        &bracket,
        &status,
        &settings,
        low_cold.primary_target,
    );
    assert!(plan_cold.url.starts_with(TRADE2_SEARCH_URL_PREFIX));
    assert_eq!(plan_cold.mapped_stats.len(), MAX_BUILD_PRIORITY_STATS);
    assert!(
        plan_cold
            .mapped_stats
            .iter()
            .any(|m| m.stat_id == "pseudo.pseudo_total_cold_resistance"),
        "generic resist priority must flex to Cold Resistance: {:?}",
        plan_cold.mapped_stats
    );
    assert!(
        !plan_cold
            .mapped_stats
            .iter()
            .any(|m| m.stat_id == "explicit.stat_2901986750"),
        "generic all-elemental ID must be replaced by lowest uncapped resistance"
    );

    // 3. Once Fire/Cold/Lightning are all >= 75% net, Chaos Resistance is promoted!
    let ele_capped = rank_resistance_flex(75, 78, 80, -20);
    assert!(ele_capped.all_elemental_capped);
    assert_eq!(ele_capped.primary_target, Some(ResistanceKind::Chaos));

    let plan_chaos = build_trade2_equipped_slot_search_with_flex(
        EquippedSlot::Boots,
        Some(&bracket),
        None,
        &status,
        &settings,
        ele_capped.primary_target,
    );
    assert!(plan_chaos.url.starts_with(TRADE2_SEARCH_URL_PREFIX));
    assert_eq!(plan_chaos.mapped_stats.len(), MAX_BUILD_PRIORITY_STATS);
    assert!(
        plan_chaos
            .mapped_stats
            .iter()
            .any(|m| m.stat_id == "pseudo.pseudo_total_chaos_resistance"),
        "capped elemental resists must promote Chaos Resistance: {:?}",
        plan_chaos.mapped_stats
    );
    assert!(
        plan_chaos
            .payload_json
            .contains("pseudo_total_chaos_resistance")
    );
}

#[test]
fn pob2_reference_gear_load_replaces_supplied_slots_only_detects_conflicts_and_falls_back() {
    let pob2_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="35" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1">
    <Spec title="Act 1" nodes="50459,23738"/>
    <Spec title="Act 2" nodes="50459,23738,61444"/>
    <Spec title="Act 3" nodes="50459,23738,61444,30720"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 1">
      <Skill enabled="true"><Gem nameSpec="Lightning Arrow" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="2" title="Act 2">
      <Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill>
    </SkillSet>
    <SkillSet id="3" title="Act 3">
      <Skill enabled="true"><Gem nameSpec="Ice Shot" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">Rarity: RARE
Storm Needle
Shortbow
Item Level: 12
Implicits: 1
20% increased Projectile Speed
+45 to maximum Life
+22% to Cold Resistance
</Item>
    <Item id="2">Rarity: RARE
Iron Crown
Leather Cap
Item Level: 12
Implicits: 0
+38 to maximum Life
+18% to Fire Resistance
</Item>
    <ItemSet id="1" title="Act 1 Gear">
      <Slot name="Weapon 1" itemId="1"/>
      <Slot name="Helmet" itemId="2"/>
    </ItemSet>
  </Items>
</PathOfBuilding2>"#;

    let code = encode_pob2_xml(pob2_xml);
    let mut pack = import_build(BuildImportInput::Pob2ShareCode(&code)).expect("import PoB2");
    assert!(pack.brackets.len() >= 3);

    // Clear stage 0 and stage 2 gear to test nearest-earlier & first-non-empty fallback explicitly!
    let sample_gear = pack
        .brackets
        .iter()
        .find(|b| !b.pob2_reference_gear.is_empty())
        .expect("PoB2 import must parse reference gear")
        .pob2_reference_gear
        .clone();
    assert!(sample_gear.contains_key(&EquippedSlot::Weapon));
    assert!(sample_gear.contains_key(&EquippedSlot::Helmet));

    for bk in &mut pack.brackets {
        bk.pob2_reference_gear.clear();
    }
    pack.brackets[1].pob2_reference_gear = sample_gear.clone();

    // Stage 1 -> exact stage 1; Stage 2 -> nearest earlier (stage 1); Stage 0 -> first non-empty (stage 1).
    assert_eq!(
        resolve_pob2_reference_gear_for_stage(&pack, 1).map(|(i, _)| i),
        Some(1)
    );
    assert_eq!(
        resolve_pob2_reference_gear_for_stage(&pack, 2).map(|(i, _)| i),
        Some(1)
    );
    assert_eq!(
        resolve_pob2_reference_gear_for_stage(&pack, 0).map(|(i, _)| i),
        Some(1)
    );

    let mut session = CompanionSession::new();
    let (pack_id, _) = session.register_imported_build(pack, false);
    session.apply(SessionEvent::SelectBuild {
        build_id: pack_id.clone(),
    });

    // Equip live Helmet (conflict!) and live Boots (untouched non-supplied slot!).
    let live_boots = parse_poe2_clipboard_items(
        "Item Class: Boots\nRarity: Rare\nWind Striders\nRawhide Boots\n--------\nItem Level: 20\n--------\n20% increased Movement Speed\n+40 to maximum Life\n",
    )
    .items
    .remove(0)
    .into_equipped(EquippedSlot::Boots, 1_000);
    let live_helmet = EquippedItem {
        slot: EquippedSlot::Helmet,
        item_name: "My Live Hood".to_string(),
        base_type: "Leather Cap".to_string(),
        item_class: "Helmets".to_string(),
        rarity: ItemRarity::Rare,
        item_level: Some(25),
        requires_level: Some(20),
        physical_dps: None,
        total_dps: None,
        implicit_mods: vec![],
        mods: vec!["+55 to maximum Life".to_string()],
        socketed_items: vec![],
        defenses: Default::default(),
        is_unidentified: false,
        pasted_at_ms: 1_000,
        raw_clipboard_text: None,
    };
    session
        .equipped_gear
        .entry(pack_id.clone())
        .or_default()
        .insert(EquippedSlot::Helmet, live_helmet);
    session
        .equipped_gear
        .entry(pack_id.clone())
        .or_default()
        .insert(EquippedSlot::Boots, live_boots.clone());

    // Conflict detector reports ONLY Helmet (not Boots or empty Weapon).
    let conflicts = session.pob2_reference_gear_conflicts(&pack_id, 2);
    assert_eq!(conflicts, vec![EquippedSlot::Helmet]);

    // 1. Supplied-slots-only load (`clear_other_slots: false`): overwrites Weapon & Helmet, preserves live Boots!
    let fx = session.apply(SessionEvent::LoadPob2ReferenceGear {
        build_id: pack_id.clone(),
        stage_idx: 2,
        clear_other_slots: false,
    });
    assert!(!fx.is_empty());
    let eq = session.equipped_gear.get(&pack_id).unwrap();
    assert_eq!(eq[&EquippedSlot::Weapon].item_name, "Storm Needle");
    assert_eq!(eq[&EquippedSlot::Helmet].item_name, "Iron Crown");
    assert_eq!(
        eq[&EquippedSlot::Boots].item_name,
        live_boots.item_name,
        "untouched live slots must be preserved when clear_other_slots is false"
    );

    // 2. `clear_other_slots: true` clears Boots and loads only supplied PoB2 slots!
    session.apply(SessionEvent::LoadPob2ReferenceGear {
        build_id: pack_id.clone(),
        stage_idx: 2,
        clear_other_slots: true,
    });
    let eq_cleared = session.equipped_gear.get(&pack_id).unwrap();
    assert!(!eq_cleared.contains_key(&EquippedSlot::Boots));
    assert_eq!(eq_cleared.len(), 2);
    assert_eq!(eq_cleared[&EquippedSlot::Weapon].item_name, "Storm Needle");
}

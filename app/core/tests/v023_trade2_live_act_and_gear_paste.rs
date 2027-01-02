use std::collections::BTreeMap;

use nem_poe2_core::{
    ActSource, CompanionSession, DEFAULT_TRADE2_LEAGUE, EquippedItem, EquippedSlot, GearSlot,
    GearSlotPriority, ItemRarity, LogEvent, MAX_BUILD_PRIORITY_STATS, PlayerStatus,
    STATE_SCHEMA_VERSION, SessionEffect, SessionEvent, SlotUpgradeGrade, TRADE2_SEARCH_URL_PREFIX,
    Trade2Currency, Trade2Settings, Trade2Status, VERIFIED_TRADE2_LEAGUES,
    VERIFIED_TRADE2_STAT_TABLE, build_trade2_slot_search, build_trade2_unique_search,
    bundled_build_pack_by_id, bundled_build_packs, evaluate_equipped_gear, infer_act_from_bracket,
    infer_live_act, load_session, normalize_stat_phrase, parse_act_from_hint,
    parse_poe2_clipboard_items, resolve_auto_count_min, resolve_display_act, resolve_target_slot,
    resolve_trade2_category, resolve_trade2_stat_id, rfc3986_percent_encode, save_session_atomic,
};

// ============================================================================
// PILLAR 1: TRADE2 URL BUILDER TESTS
// ============================================================================

#[test]
fn trade2_rfc3986_encoding_and_default_leagues_are_exact() {
    assert_eq!(DEFAULT_TRADE2_LEAGUE, "Conquerors of Wraeclast");
    assert_eq!(
        VERIFIED_TRADE2_LEAGUES,
        [
            "Conquerors of Wraeclast",
            "HC Conquerors of Wraeclast",
            "Standard",
            "Hardcore",
        ]
    );
    let encoded = rfc3986_percent_encode("Conquerors of Wraeclast");
    assert_eq!(encoded, "Conquerors%20of%20Wraeclast");
    assert!(!encoded.contains('+'), "spaces must encode as %20, never +");

    let json_encoded = rfc3986_percent_encode(r#"{"query":{"status":{"option":"available"}}}"#);
    assert!(json_encoded.contains("%7B%22query%22%3A%7B"));
    assert!(!json_encoded.contains(' '));
}

#[test]
fn trade2_category_mapping_covers_all_9_slots_and_weapon_offhand_subtypes() {
    assert_eq!(
        resolve_trade2_category(GearSlot::Helmet, None),
        Some("armour.helmet")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::BodyArmour, None),
        Some("armour.chest")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Gloves, None),
        Some("armour.gloves")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Boots, None),
        Some("armour.boots")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Amulet, None),
        Some("accessory.amulet")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Rings, None),
        Some("accessory.ring")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Belt, None),
        Some("accessory.belt")
    );

    // Weapon subtypes (with parenthetical tags stripped).
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Snakewood Shortbow (Dex Base)")),
        Some("weapon.bow")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Makeshift Crossbow")),
        Some("weapon.crossbow")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Mail Breaker (Dex/Int Base)")),
        Some("weapon.dagger")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Plate Piercer (Dex/Int Base)")),
        Some("weapon.dagger")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Rattling Sceptre")),
        Some("weapon.sceptre")
    );
    assert_eq!(
        resolve_trade2_category(
            GearSlot::Weapon,
            Some("Runemastered Ironhead Spear (Str/Dex Base)")
        ),
        Some("weapon.spear")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Gothic Quarterstaff")),
        Some("weapon.warstaff")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Ashen Staff")),
        Some("weapon.staff")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Bone Wand")),
        Some("weapon.wand")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Two-Handed Sword")),
        Some("weapon.twosword")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("One-Handed Sword")),
        Some("weapon.onesword")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Greatclub")),
        Some("weapon.twomace")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Weapon, Some("Unknown Relic")),
        Some("weapon")
    );

    // Offhand subtypes + dual-wield fallback + unknown None.
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Primed Quiver")),
        Some("armour.quiver")
    );
    assert_eq!(
        resolve_trade2_category(
            GearSlot::Offhand,
            Some("Emblem Crest Shield (Str/Int Base)")
        ),
        Some("armour.crestshield")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Tower Shield")),
        Some("armour.towershield")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Iron Buckler")),
        Some("armour.buckler")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Crystal Focus")),
        Some("armour.focus")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Phantom Kris (Dex/Int Base)")),
        Some("weapon.dagger")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Rattling Sceptre (Weapon 2 Swap)")),
        Some("weapon.sceptre")
    );
    assert_eq!(
        resolve_trade2_category(GearSlot::Offhand, Some("Mystery Trinket")),
        None
    );
}

#[test]
fn trade2_stat_table_covers_exact_bundled_pack_occurrences_and_omits_empty_stats() {
    // 95 verified entries (+ 1 alias for +# total maximum life -> 96 rows in static table).
    assert!(VERIFIED_TRADE2_STAT_TABLE.len() >= 95);

    let packs = bundled_build_packs();
    let mut total_occurrences = 0usize;
    let mut mapped_occurrences = 0usize;
    let mut unmapped_occurrences = 0usize;

    let settings = Trade2Settings::default();
    let status = PlayerStatus::new();

    for pack in &packs {
        for bracket in &pack.brackets {
            for gp in &bracket.gear_priorities {
                for s in &gp.ranked_stats {
                    total_occurrences += 1;
                    if resolve_trade2_stat_id(s).is_some() {
                        mapped_occurrences += 1;
                    } else {
                        unmapped_occurrences += 1;
                    }
                }
                let plan = build_trade2_slot_search(gp, bracket, &status, &settings);
                assert!(plan.url.starts_with(TRADE2_SEARCH_URL_PREFIX));
                assert!(plan.mapped_stats.len() <= MAX_BUILD_PRIORITY_STATS);
                let parsed: serde_json::Value =
                    serde_json::from_str(&plan.payload_json).expect("valid Trade2 JSON");
                if plan.mapped_stats.is_empty() {
                    assert!(
                        parsed["query"].get("stats").is_none(),
                        "empty stats must be omitted completely"
                    );
                } else {
                    let group = &parsed["query"]["stats"][0];
                    assert_eq!(group["type"], "count");
                    let eval_level = bracket.max_level.clamp(1, 100);
                    let expected_min = resolve_auto_count_min(plan.mapped_stats.len(), eval_level)
                        .expect("non-empty mapped_stats has auto count min");
                    assert_eq!(group["value"]["min"], expected_min);
                    assert_eq!(
                        group["filters"].as_array().unwrap().len(),
                        plan.mapped_stats.len()
                    );
                }
                assert_eq!(parsed["sort"]["price"], "asc");
            }
        }
    }

    assert!(total_occurrences >= 1_500);
    assert!(
        mapped_occurrences * 100 / total_occurrences >= 95,
        "expected >= 95% stat mapping coverage across 29 bundled brackets, got {mapped_occurrences}/{total_occurrences}"
    );
    assert_eq!(mapped_occurrences + unmapped_occurrences, total_occurrences);

    // Explicitly verify a slot with ONLY unmapped prose omits `stats` and unknown Offhand omits `category`.
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let unmapped_gp = GearSlotPriority {
        slot: GearSlot::Offhand,
        recommended_base: Some("Unrecognized Offhand".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "Look for Rings with Physical or Elemental Damage added to Attacks".to_string(),
            "Runemastered!!!!!!!!!".to_string(),
        ],
        leveling_unique: None,
    };
    let plan = build_trade2_slot_search(&unmapped_gp, &deadeye.brackets[0], &status, &settings);
    let parsed: serde_json::Value = serde_json::from_str(&plan.payload_json).unwrap();
    assert!(parsed["query"].get("stats").is_none());
    assert!(parsed["query"]["filters"].get("type_filters").is_none());
    assert_eq!(plan.unmapped_stats.len(), 2);
}

#[test]
fn trade2_req_level_status_buyout_custom_league_and_10_uniques() {
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let b3 = deadeye
        .brackets
        .iter()
        .find(|b| b.id == "ice_shot_deadeye_b3")
        .unwrap();
    let boots = b3
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Boots)
        .unwrap();

    // 1. Offline bracket fallback (<90) -> uses bracket.max_level (32).
    let offline = PlayerStatus::new();
    let mut settings = Trade2Settings {
        league: "  HC Conquerors of Wraeclast  ".to_string(),
        status: Trade2Status::Securable,
        max_buyout_amount: Some(5),
        max_buyout_currency: Trade2Currency::Exalted,
        cap_req_level: true,
        ..Trade2Settings::default()
    };
    let plan = build_trade2_slot_search(boots, b3, &offline, &settings);
    assert!(plan.url.starts_with(
        "https://www.pathofexile.com/trade2/search/poe2/HC%20Conquerors%20of%20Wraeclast?q="
    ));
    let v: serde_json::Value = serde_json::from_str(&plan.payload_json).unwrap();
    assert_eq!(v["query"]["status"]["option"], "securable");
    assert_eq!(
        v["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
        "armour.boots"
    );
    assert_eq!(
        v["query"]["filters"]["req_filters"]["filters"]["lvl"]["max"],
        32
    );
    assert_eq!(
        v["query"]["filters"]["trade_filters"]["filters"]["price"]["option"],
        "exalted"
    );
    assert_eq!(
        v["query"]["filters"]["trade_filters"]["filters"]["price"]["max"],
        5
    );

    // 2. Online character level overrides bracket max_level; ExaltedEquivalent omits option.
    let mut online = PlayerStatus::new();
    online.character_name = Some("RangerHero".to_string());
    online.level = 22;
    settings.max_buyout_currency = Trade2Currency::ExaltedEquivalent;
    settings.league = "   ".to_string(); // empty falls back to default league
    let plan2 = build_trade2_slot_search(boots, &deadeye.brackets[2], &online, &settings);
    assert!(plan2.url.starts_with(
        "https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast?q="
    ));
    let v2: serde_json::Value = serde_json::from_str(&plan2.payload_json).unwrap();
    assert_eq!(
        v2["query"]["filters"]["req_filters"]["filters"]["lvl"]["max"],
        22
    );
    assert!(
        v2["query"]["filters"]["trade_filters"]["filters"]["price"]
            .get("option")
            .is_none()
    );
    assert_eq!(
        v2["query"]["filters"]["trade_filters"]["filters"]["price"]["max"],
        5
    );

    // 3. cap_req_level = false and buyout = Some(0) omit both blocks; endgame bracket (>=90) offline omits req_filters.
    settings.cap_req_level = false;
    settings.max_buyout_amount = Some(0);
    settings.status = Trade2Status::OnlineLeague;
    let plan3 = build_trade2_slot_search(boots, &deadeye.brackets[2], &online, &settings);
    let v3: serde_json::Value = serde_json::from_str(&plan3.payload_json).unwrap();
    assert_eq!(v3["query"]["status"]["option"], "onlineleague");
    assert!(v3["query"]["filters"].get("req_filters").is_none());
    assert!(v3["query"]["filters"].get("trade_filters").is_none());

    settings.cap_req_level = true;
    let endgame_bracket = deadeye.brackets.last().unwrap();
    let plan_endgame_offline =
        build_trade2_slot_search(boots, endgame_bracket, &offline, &settings);
    let v_end: serde_json::Value =
        serde_json::from_str(&plan_endgame_offline.payload_json).unwrap();
    assert!(v_end["query"]["filters"].get("req_filters").is_none());

    // 4. All 10 verified leveling uniques build exact name-only queries.
    let uniques = [
        "Belmund's Bane",
        "Cadiro's Gambit",
        "Enfolding Dawn",
        "Evergrasping Ring",
        "Hyrri's Ire",
        "Kalandra's Touch",
        "Mageblood",
        "Ryslatha's Coil",
        "Trenchtimbre",
        "Tyranny's Grip",
    ];
    settings.max_buyout_amount = Some(10);
    settings.max_buyout_currency = Trade2Currency::Divine;
    for uniq in uniques {
        let uplan = build_trade2_unique_search(uniq, &settings);
        assert!(uplan.url.starts_with(TRADE2_SEARCH_URL_PREFIX));
        let uv: serde_json::Value = serde_json::from_str(&uplan.payload_json).unwrap();
        assert_eq!(uv["query"]["name"], uniq);
        assert!(uv["query"].get("stats").is_none());
        assert!(uv["query"]["filters"].get("type_filters").is_none());
        assert!(uv["query"]["filters"].get("req_filters").is_none());
        assert_eq!(
            uv["query"]["filters"]["trade_filters"]["filters"]["price"]["option"],
            "divine"
        );
        assert_eq!(
            uv["query"]["filters"]["trade_filters"]["filters"]["price"]["max"],
            10
        );
        assert_eq!(uv["sort"]["price"], "asc");
    }
}

// ============================================================================
// PILLAR 2: LIVE-ZONE ACT PERMANENT BONUSES TESTS
// ============================================================================

#[test]
fn live_zone_act_resolution_prioritizes_g1_to_g6_and_friendly_zones_over_bracket() {
    for (zone_id, expected_act) in [
        ("G1_town", 1),
        ("G1_2", 1),
        ("G1_12", 1),
        ("G1_15", 1),
        ("G2_2", 2),
        ("G2_4_1", 2),
        ("g3_1", 3),
        ("G4_1", 4),
        ("G5_1", 5),
        ("G6_1", 6),
    ] {
        let mut st = PlayerStatus::new();
        st.zone_id = Some(zone_id.to_string());
        assert_eq!(infer_live_act(&st), Some(expected_act), "zone_id={zone_id}");
    }

    for non_campaign in [
        "Hideout_Limestone",
        "Endgame_Atlas",
        "Map_Rustbowl",
        "Sanctum_1",
        "Ultimatum_2",
        "Trial_Sekhemas",
    ] {
        let mut st = PlayerStatus::new();
        st.zone_id = Some(non_campaign.to_string());
        assert_eq!(infer_live_act(&st), None, "non_campaign={non_campaign}");
    }

    for (friendly, expected_act) in [
        ("Clearfell Encampment", 1),
        ("The Ardura Caravan", 2),
        ("Azak Bog", 3),
        ("Ziggurat Encampment", 3),
        ("Kingsmarch", 4),
        ("Blighted Crypt", 5),
    ] {
        let mut st = PlayerStatus::new();
        st.friendly_zone = Some(friendly.to_string());
        assert_eq!(
            infer_live_act(&st),
            Some(expected_act),
            "friendly={friendly}"
        );
    }

    // ice_shot_deadeye_b3 carries calibrated "Act 2" (Lv 16-32) -> Act 2 offline.
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let b3 = &deadeye.brackets[3];
    assert_eq!(b3.id, "ice_shot_deadeye_b3");
    assert_eq!(b3.act_hint, "Act 2");
    assert_eq!(infer_act_from_bracket(b3), 2);

    // Offline -> BracketFallback.
    let offline = PlayerStatus::new();
    assert_eq!(
        resolve_display_act(&offline, b3),
        (2, ActSource::BracketFallback)
    );

    // Live Act 3 zone overrides Act 2 bracket hint -> LiveZone.
    let mut live_act3 = PlayerStatus::new();
    live_act3.zone_id = Some("G3_4".to_string());
    assert_eq!(
        resolve_display_act(&live_act3, b3),
        (3, ActSource::LiveZone)
    );

    // Hideout falls back cleanly to BracketFallback.
    let mut hideout = PlayerStatus::new();
    hideout.zone_id = Some("Hideout_Oasis".to_string());
    hideout.friendly_zone = Some("Oasis Hideout".to_string());
    assert_eq!(
        resolve_display_act(&hideout, b3),
        (2, ActSource::BracketFallback)
    );
}

// ============================================================================
// PILLAR 3: EQUIPPED GEAR PASTE, ROUTING, AUTO-STALENESS & UTF-8 FUZZ TESTS
// ============================================================================

const FIXTURE_RARE_BOW_ADV: &str = "\u{feff}Item Class: Bows\r\n\
Rarity: Rare\r\n\
Storm Song\r\n\
Dualstring Bow\r\n\
--------\r\n\
Quality: +20% (augmented)\r\n\
Physical Damage: 48-92 (augmented)\r\n\
Elemental Damage: 12-28 (augmented), 5-44 (augmented)\r\n\
Critical Hit Chance: 5.00%\r\n\
Attacks per Second: 1.40 (augmented)\r\n\
--------\r\n\
Requires: Level 22, 54 Dex (unmet)\r\n\
--------\r\n\
Sockets: S S\r\n\
--------\r\n\
Item Level: 26\r\n\
--------\r\n\
Bow Attacks fire an additional Arrow (implicit)\r\n\
--------\r\n\
{ Prefix Modifier \"Heavy\" (Tier: 4) — Damage, Physical }\r\n\
84(70-99)% increased Physical Damage\r\n\
{ Prefix Modifier \"Frigid\" (Tier: 3) — Damage, Elemental, Cold }\r\n\
Adds 12(10-15) to 28(24-32) Cold Damage\r\n\
{ Suffix Modifier \"of Quickness\" (Tier: 2) — Attack, Speed }\r\n\
14(11-16)% increased Attack Speed\r\n\
+2 to Level of all Projectile Skills\r\n\
--------\r\n\
Corrupted\r\n";

const FIXTURE_UNIQUE_ENFOLDING_DAWN: &str = "Item Class: Body Armours\n\
Rarity: Unique\n\
Enfolding Dawn\n\
Pilgrim Vestments\n\
--------\n\
Energy Shield: 35\n\
--------\n\
Requires: Level 1\n\
--------\n\
Item Level: 12\n\
--------\n\
+100 to Spirit\n\
+15% to all Elemental Resistances\n\
Intelligence provides no inherent bonus to Maximum Mana\n\
--------\n\
\"As the sun rises, the pilgrim walks unburdened.\"\n";

const FIXTURE_LEGACY_MULTILINE_BOOTS: &str = "Item Class: Boots\n\
Rarity: Magic\n\
Sprinter's Rawhide Boots of the Fox\n\
--------\n\
Evasion Rating: 44\n\
--------\n\
Requirements:\n\
Level: 14\n\
Dex: 24\n\
--------\n\
Item Level: 16\n\
--------\n\
20% increased Movement Speed\n\
+42 to maximum Life\n\
+24% to Fire Resistance\n";

const FIXTURE_UNIDENTIFIED_HELMET: &str = "Item Class: Helmets\n\
Rarity: Rare\n\
Battered Cap\n\
--------\n\
Evasion Rating: 32\n\
--------\n\
Requires: Level 10\n\
--------\n\
Item Level: 12\n\
--------\n\
Unidentified\n";

#[test]
fn gear_paste_parses_single_advanced_unique_legacy_unidentified_and_non_equipment() {
    // 1. Alt+Ctrl+C advanced Rare Bow with CRLF + BOM.
    let res = parse_poe2_clipboard_items(FIXTURE_RARE_BOW_ADV);
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    assert_eq!(res.items.len(), 1);
    let bow = &res.items[0];
    assert_eq!(bow.gear_slot, Some(GearSlot::Weapon));
    assert!(bow.is_weapon_class);
    assert_eq!(bow.rarity, ItemRarity::Rare);
    assert_eq!(bow.item_name, "Storm Song");
    assert_eq!(bow.base_type, "Dualstring Bow");
    assert_eq!(bow.requires_level, Some(22));
    assert_eq!(bow.item_level, Some(26));
    assert_eq!(bow.physical_dps, Some(98)); // ((48+92)/2) * 1.4 = 98
    assert_eq!(bow.total_dps, Some(160)); // (70 + 20 + 24.5) * 1.4 = 160.3 -> 160
    assert!(!bow.is_unidentified);
    assert!(
        bow.mods
            .iter()
            .any(|m| m == "84% increased Physical Damage")
    );
    assert!(bow.mods.iter().any(|m| m == "Adds 12 to 28 Cold Damage"));
    assert!(bow.mods.iter().any(|m| m == "14% increased Attack Speed"));
    assert!(
        bow.implicit_mods
            .iter()
            .any(|m| m == "Bow Attacks fire an additional Arrow"),
        "implicit line must route to implicit_mods"
    );
    assert!(!bow.mods.iter().any(|m| m.starts_with('{')));
    assert!(!bow.mods.iter().any(|m| m.contains("(implicit)")));
    assert!(!bow.implicit_mods.iter().any(|m| m.contains("(implicit)")));

    // 2. Unique with flavor text stripped.
    let res_u = parse_poe2_clipboard_items(FIXTURE_UNIQUE_ENFOLDING_DAWN);
    assert!(res_u.errors.is_empty());
    let body = &res_u.items[0];
    assert_eq!(body.gear_slot, Some(GearSlot::BodyArmour));
    assert_eq!(body.rarity, ItemRarity::Unique);
    assert_eq!(body.item_name, "Enfolding Dawn");
    assert_eq!(body.base_type, "Pilgrim Vestments");
    assert_eq!(body.defenses.energy_shield, Some(35));
    assert!(body.mods.iter().any(|m| m == "+100 to Spirit"));
    assert!(!body.mods.iter().any(|m| m.contains("pilgrim walks")));

    // 3. Legacy multi-line Requirements + unidentified + non-equipment skip in batch.
    let batch = format!(
        "{FIXTURE_LEGACY_MULTILINE_BOOTS}\n\n{FIXTURE_UNIDENTIFIED_HELMET}\n\
         Item Class: Flasks\nRarity: Magic\nGiant Life Flask\n--------\nItem Level: 12\n\n\
         Item Class: Currency\nRarity: Currency\nExalted Orb\n\n\
         Item Class: Waystones\nRarity: Normal\nWaystone (Tier 1)\n\n\
         Item Class: Skill Gems\nRarity: Gem\nIce Shot\n"
    );
    let res_b = parse_poe2_clipboard_items(&batch);
    assert!(res_b.errors.is_empty(), "errors: {:?}", res_b.errors);
    assert_eq!(res_b.items.len(), 2);
    assert_eq!(res_b.items[0].requires_level, Some(14));
    assert_eq!(res_b.items[0].defenses.evasion, Some(44));
    assert!(res_b.items[1].is_unidentified);
    assert_eq!(
        res_b.skipped_non_equipment,
        vec!["Flasks", "Currency", "Waystones", "Skill Gems"]
    );
}

#[test]
fn gear_paste_maps_all_plural_item_classes_and_all_10_equipped_slots() {
    let classes = [
        ("Quarterstaves", GearSlot::Weapon, true),
        ("Foci", GearSlot::Offhand, false),
        ("Bucklers", GearSlot::Offhand, false),
        ("Body Armours", GearSlot::BodyArmour, false),
        ("Daggers", GearSlot::Weapon, true),
        ("Sceptres", GearSlot::Weapon, true),
        ("Quivers", GearSlot::Offhand, false),
        ("Crossbows", GearSlot::Weapon, true),
        ("Bows", GearSlot::Weapon, true),
        ("Spears", GearSlot::Weapon, true),
        ("Flails", GearSlot::Weapon, true),
        ("Talismans", GearSlot::Weapon, true),
    ];
    for (cls, expected_slot, expected_weapon) in classes {
        let raw =
            format!("Item Class: {cls}\nRarity: Normal\nTest {cls}\n--------\nItem Level: 20\n");
        let parsed = parse_poe2_clipboard_items(&raw);
        assert!(
            parsed.errors.is_empty(),
            "class={cls} errors={:?}",
            parsed.errors
        );
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(
            parsed.items[0].gear_slot,
            Some(expected_slot),
            "class={cls}"
        );
        assert_eq!(
            parsed.items[0].is_weapon_class, expected_weapon,
            "class={cls}"
        );
    }

    // Batch paste all 10 slots into the Deadeye session.
    let all_10_batch = "\
Item Class: Bows\nRarity: Normal\nBow A\n--------\nRequires: Level 20\n\
Item Class: Quivers\nRarity: Normal\nQuiver A\n--------\nRequires: Level 20\n\
Item Class: Helmets\nRarity: Normal\nHelm A\n--------\nRequires: Level 20\n\
Item Class: Body Armours\nRarity: Normal\nChest A\n--------\nRequires: Level 20\n\
Item Class: Gloves\nRarity: Normal\nGloves A\n--------\nRequires: Level 20\n\
Item Class: Boots\nRarity: Normal\nBoots A\n--------\nRequires: Level 20\n\
Item Class: Amulets\nRarity: Normal\nAmulet A\n--------\nRequires: Level 20\n\
Item Class: Rings\nRarity: Rare\nBand One\nIron Ring\n--------\nRequires: Level 20\n\
Item Class: Rings\nRarity: Rare\nBand Two\nSapphire Ring\n--------\nRequires: Level 20\n\
Item Class: Belts\nRarity: Normal\nBelt A\n--------\nRequires: Level 20\n";

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let (outcome, effects) = session.apply_paste_equipped_gear(all_10_batch, None, 1000);
    assert!(outcome.errors.is_empty());
    assert_eq!(outcome.equipped_slots.len(), 10);
    assert!(effects.contains(&SessionEffect::PersistSnapshot));
    let map = session.active_equipped_gear().unwrap();
    for slot in EquippedSlot::CORE_GEAR_10 {
        assert!(map.contains_key(&slot), "missing equipped slot {slot:?}");
    }
    assert_eq!(map[&EquippedSlot::Ring1].item_name, "Band One");
    assert_eq!(map[&EquippedSlot::Ring2].item_name, "Band Two");
}

#[test]
fn gear_paste_slot_routing_rings_dual_wield_and_explicit_target_validation() {
    let mut equipped: BTreeMap<EquippedSlot, EquippedItem> = BTreeMap::new();
    let ring_a = parse_poe2_clipboard_items(
        "Item Class: Rings\nRarity: Rare\nAlpha Coil\nRuby Ring\n--------\nItem Level: 20\n",
    )
    .items
    .remove(0);
    let ring_b = parse_poe2_clipboard_items(
        "Item Class: Rings\nRarity: Rare\nBeta Loop\nTopaz Ring\n--------\nItem Level: 20\n",
    )
    .items
    .remove(0);
    let ring_c = parse_poe2_clipboard_items(
        "Item Class: Rings\nRarity: Rare\nGamma Band\nSapphire Ring\n--------\nItem Level: 20\n",
    )
    .items
    .remove(0);

    // Fill Ring1 -> Ring2 -> matching name+base -> oldest timestamp.
    let s1 = resolve_target_slot(&ring_a, None, &equipped, None).unwrap();
    assert_eq!(s1, EquippedSlot::Ring1);
    equipped.insert(s1, ring_a.clone().into_equipped(s1, 100));

    let s2 = resolve_target_slot(&ring_b, None, &equipped, None).unwrap();
    assert_eq!(s2, EquippedSlot::Ring2);
    equipped.insert(s2, ring_b.clone().into_equipped(s2, 200));

    // Re-pasting ring_b updates Ring2 (matching name+base).
    let s_match = resolve_target_slot(&ring_b, None, &equipped, None).unwrap();
    assert_eq!(s_match, EquippedSlot::Ring2);
    equipped.insert(s_match, ring_b.into_equipped(s_match, 300));

    // Pasting brand-new ring_c replaces older Ring1 (100 < 300).
    let s_oldest = resolve_target_slot(&ring_c, None, &equipped, None).unwrap();
    assert_eq!(s_oldest, EquippedSlot::Ring1);

    // Dual-wield weapon auto-routing: Assassin bracket has Offhand = Kris (weapon.dagger),
    // whereas Deadeye bracket has Offhand = Quiver (armour.quiver).
    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let dagger1 = parse_poe2_clipboard_items(
        "Item Class: Daggers\nRarity: Rare\nFang One\nPhantom Kris\n--------\nItem Level: 30\n",
    )
    .items
    .remove(0);
    let dagger2 = parse_poe2_clipboard_items(
        "Item Class: Daggers\nRarity: Rare\nFang Two\nSpectral Kris\n--------\nItem Level: 30\n",
    )
    .items
    .remove(0);

    let mut eq_assn = BTreeMap::new();
    let w1 = resolve_target_slot(&dagger1, None, &eq_assn, Some(&assassin.brackets[1])).unwrap();
    assert_eq!(w1, EquippedSlot::Weapon);
    eq_assn.insert(w1, dagger1.clone().into_equipped(w1, 10));
    let w2 = resolve_target_slot(&dagger2, None, &eq_assn, Some(&assassin.brackets[1])).unwrap();
    assert_eq!(
        w2,
        EquippedSlot::Offhand,
        "Assassin offhand Kris should accept 2nd dagger"
    );

    let mut eq_deadeye = BTreeMap::new();
    eq_deadeye.insert(
        EquippedSlot::Weapon,
        dagger1.into_equipped(EquippedSlot::Weapon, 10),
    );
    let w2_deadeye =
        resolve_target_slot(&dagger2, None, &eq_deadeye, Some(&deadeye.brackets[1])).unwrap();
    assert_eq!(
        w2_deadeye,
        EquippedSlot::Weapon,
        "Deadeye offhand Quiver must NOT auto-route a 2nd weapon into Offhand"
    );

    // Explicit target_slot allows weapon into Offhand, rejects Boots into Helmet.
    assert_eq!(
        resolve_target_slot(&dagger2, Some(EquippedSlot::Offhand), &eq_deadeye, None).unwrap(),
        EquippedSlot::Offhand
    );
    let boots = parse_poe2_clipboard_items(FIXTURE_LEGACY_MULTILINE_BOOTS)
        .items
        .remove(0);
    assert!(resolve_target_slot(&boots, Some(EquippedSlot::Helmet), &eq_deadeye, None).is_err());
}

#[test]
fn gear_staleness_scoring_leveling_unique_exemption_and_log_event_reevaluation() {
    let sw = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    // Spirit Walker bracket 2 (Minions Lv 22-35) recommends Enfolding Dawn on BodyArmour.
    let sw_b2 = &sw.brackets[2];
    let enfolding = parse_poe2_clipboard_items(FIXTURE_UNIQUE_ENFOLDING_DAWN)
        .items
        .remove(0)
        .into_equipped(EquippedSlot::BodyArmour, 1);

    let mut st = PlayerStatus::new();
    st.character_name = Some("SpiritHero".to_string());
    st.level = 34;

    let mut eq = BTreeMap::new();
    eq.insert(EquippedSlot::BodyArmour, enfolding);
    let summary = evaluate_equipped_gear(&eq, sw_b2, &st);
    assert_eq!(summary.evaluations[0].grade, SlotUpgradeGrade::Strong);
    assert_eq!(summary.upgrade_priority_count, 0);

    // Campaign weapon level_gap >= 10 -> UpgradePriority; Boots gap >= 15 -> UpgradePriority;
    // Endgame ilvl < 55 -> UpgradePriority; pseudo res & property checks match.
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.local_status.character_name = Some("RangerHero".to_string());
    session.local_status.level = 24;

    let _ = session.apply(SessionEvent::PasteEquippedGear {
        raw_text: format!("{FIXTURE_RARE_BOW_ADV}\n\n{FIXTURE_LEGACY_MULTILINE_BOOTS}"),
        target_slot: None,
        now_ms: 500,
    });
    // At Lv 24: Bow Req Lv 22 (gap 2, 3+ stats matched) -> Strong; Boots Req Lv 14 (gap 10 < 15, 3 stats matched) -> Strong.
    let eval_24 = session.evaluate_active_equipped_gear(None);
    assert_eq!(eval_24.equipped_count, 2);
    assert_eq!(eval_24.upgrade_priority_count, 0);

    // LevelUp to Lv 32 -> Bow gap = 10 -> UpgradePriority; Boots gap = 18 >= 15 -> UpgradePriority.
    let fx_lvl = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHero".to_string(),
        class_name: "Deadeye".to_string(),
        level: 32,
    }));
    assert!(
        fx_lvl.contains(&SessionEffect::EquippedGearReevaluated { upgrade_count: 2 }),
        "expected EquippedGearReevaluated(2) on LevelUp, got: {fx_lvl:?}"
    );
    let eval_32 = session.evaluate_active_equipped_gear(None);
    assert_eq!(eval_32.top_upgrades.len(), 2);
    assert_eq!(
        eval_32.top_upgrades[0].slot,
        EquippedSlot::Weapon,
        "Weapon must sort first in top_upgrades"
    );

    // AreaGenerated and SceneEntered also emit EquippedGearReevaluated when equipped gear exists.
    let fx_area = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 33,
        zone_id: "G3_2".to_string(),
        seed: 123,
    }));
    assert!(fx_area.contains(&SessionEffect::EquippedGearReevaluated { upgrade_count: 2 }));

    let fx_scene = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Azak Bog".to_string(),
    }));
    assert!(fx_scene.contains(&SessionEffect::EquippedGearReevaluated { upgrade_count: 2 }));

    // Endgame (Lv 72): item_level < 55 flagged as UpgradePriority.
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let endgame_b = deadeye.brackets.last().unwrap();
    let mut endgame_st = PlayerStatus::new();
    endgame_st.character_name = Some("RangerHero".to_string());
    endgame_st.level = 72;
    let eval_end = evaluate_equipped_gear(
        session.active_equipped_gear().unwrap(),
        endgame_b,
        &endgame_st,
    );
    assert_eq!(eval_end.upgrade_priority_count, 2);
}

#[test]
fn state_json_v1_backward_compat_and_full_v023_atomic_roundtrip() {
    let temp = tempfile::tempdir().expect("tempdir");

    // 1. Pre-v0.2.3 state.json lacking trade2_settings and equipped_gear loads cleanly.
    let base = CompanionSession::new();
    let mut json_val = serde_json::to_value(&base).unwrap();
    json_val.as_object_mut().unwrap().remove("trade2_settings");
    json_val.as_object_mut().unwrap().remove("equipped_gear");
    let state_path = temp.path().join(nem_poe2_core::STATE_FILENAME);
    std::fs::write(&state_path, serde_json::to_vec_pretty(&json_val).unwrap()).unwrap();

    let loaded = load_session(temp.path()).unwrap().expect("loaded session");
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.schema_version, 1);
    assert_eq!(loaded.trade2_settings, Trade2Settings::default());
    assert!(loaded.equipped_gear.is_empty());

    // 2. Full v0.2.3 session with custom Trade2Settings + equipped_gear round-trips identically.
    let mut updated = loaded;
    updated.apply(SessionEvent::UpdateTradeSettings(Trade2Settings {
        league: "Standard".to_string(),
        status: Trade2Status::Securable,
        max_buyout_amount: Some(15),
        max_buyout_currency: Trade2Currency::Chaos,
        cap_req_level: false,
        ..Trade2Settings::default()
    }));
    updated.apply(SessionEvent::PasteEquippedGear {
        raw_text: FIXTURE_RARE_BOW_ADV.to_string(),
        target_slot: None,
        now_ms: 9999,
    });
    save_session_atomic(temp.path(), &updated).unwrap();
    let reloaded = load_session(temp.path()).unwrap().expect("reloaded");
    assert_eq!(reloaded.schema_version, 1);
    assert_eq!(reloaded.trade2_settings, updated.trade2_settings);
    assert_eq!(reloaded.equipped_gear, updated.equipped_gear);
}

#[test]
fn utf8_non_ascii_and_malformed_tooltip_fuzz_never_panics() {
    let hostile_inputs = [
        "",
        "   \r\n\t  ",
        "\u{feff}\u{200b}\u{0000}\u{0007}\u{001f}",
        "Item Class: 활\nRarity: 희귀\n폭풍 노래\n--------\nRequires: Level 10\n+40 최대 생명력",
        "Item Class: Bows\nRarity: Rare\nÉtoile – 暁 — Звезда\n최대 활 (Dex Base)\n--------\nPhysical Damage: 10–25\nAttacks per Second: 1.35\n--------\nRequires: Level 15 (не выполнено)\n--------\n{ Prefix Modifier \"é\" (Tier: 1) — Damage }\n+84(70–99)% increased Physical Damage (augmented)\n🔥💀\u{200b}+30% to Fire Resistance (implicit)\n(broken range (12-)\n((((()))))",
        "Item Class: Boots\nRarity: Unique\n日本語のブーツ\n--------\n--------\n--------\nUnidentified\n",
        "Item Class:\nRarity:\n----\nRequires: Level 999999999999999999999999999\nItem Level: 99999999999\nPhysical Damage: 999999999999-999999999999\nAttacks per Second: 99999999.99",
        "Item Class: Rings\nRarity: Rare\nОгненное Кольцо\nКольцо\n--------\n+12% к сопротивлению огню\nAdds 12(10–15) to 28(20–30) Cold Damage\n",
    ];

    for input in hostile_inputs {
        let parsed = parse_poe2_clipboard_items(input);
        for item in &parsed.items {
            if let Some(gs) = item.gear_slot {
                let _ = resolve_trade2_category(gs, Some(&item.base_type));
            }
            for m in &item.mods {
                let _ = normalize_stat_phrase(m);
                let _ = resolve_trade2_stat_id(m);
            }
        }
        let _ = normalize_stat_phrase(input);
        let _ = resolve_trade2_stat_id(input);
        let _ = rfc3986_percent_encode(input);
        let _ = parse_act_from_hint(input);
    }
}

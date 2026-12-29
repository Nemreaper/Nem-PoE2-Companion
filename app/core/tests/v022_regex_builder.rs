use nem_poe2_core::{
    GearSlot, GearSlotPriority, POE2_REGEX_MAX_CHARS, RegexMatchMode, SlotRegexSelection,
    base_hint_to_tokens, build_slot_regex, bundled_build_packs, sanitize_literal_token,
    stat_phrase_to_token, validate_poe2_regex,
};

/// Splits a PoE 2 search expression into its individual regex clauses
/// (respecting quoted `"..."` phrases) and verifies each clause compiles with
/// the Rust `regex` engine.
fn assert_valid_poe2_regex_syntax(expr: &str) {
    let validation = validate_poe2_regex(expr);
    assert!(
        !validation.exceeds_limit,
        "regex exceeded 250 chars ({}): {expr}",
        validation.char_count
    );
    assert!(
        !validation.has_unbalanced_quotes,
        "regex has unbalanced quotes: {expr}"
    );

    let mut clauses = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in expr.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                if !in_quotes && !current.is_empty() {
                    clauses.push(std::mem::take(&mut current));
                }
            }
            ' ' if !in_quotes => {
                if !current.is_empty() {
                    clauses.push(std::mem::take(&mut current));
                }
            }
            other => current.push(other),
        }
    }
    assert!(!in_quotes, "unclosed quote in {expr}");
    if !current.is_empty() {
        clauses.push(current);
    }

    for clause in clauses {
        regex::Regex::new(&clause)
            .unwrap_or_else(|err| panic!("invalid regex clause `{clause}` inside `{expr}`: {err}"));
    }
}

#[test]
fn all_21_bundled_brackets_across_all_9_slots_generate_valid_bounded_regexes() {
    let packs = bundled_build_packs();
    let mut total_brackets = 0usize;
    let mut total_slots = 0usize;

    for pack in &packs {
        for bracket in &pack.brackets {
            total_brackets += 1;
            assert_eq!(
                bracket.gear_priorities.len(),
                9,
                "expected 9 slots in {} bracket {}",
                pack.id,
                bracket.id
            );

            for gp in &bracket.gear_priorities {
                total_slots += 1;

                // Every stat phrase shipped in the 21 brackets must map to a clean
                // PoE 2 tooltip token with zero raw Maxroll annotations leaking.
                for stat in &gp.ranked_stats {
                    let tok = stat_phrase_to_token(stat).unwrap_or_else(|| {
                        panic!(
                            "empty token for stat {stat:?} in {} / {} / {:?}",
                            pack.id, bracket.id, gp.slot
                        )
                    });
                    assert!(
                        !tok.contains('#')
                            && !tok.contains("[required]")
                            && !tok.contains("[optional]")
                            && !tok.contains("(local)")
                            && !tok.contains("pseudo "),
                        "uncleaned annotation leaked into token {tok:?} for stat {stat:?}"
                    );
                }

                // Test default selection (all stats) AND full selection (stats + base + unique)
                // in BOTH Any (OR) and All (AND) modes.
                let mut full_sel = SlotRegexSelection::default_for_slot(gp);
                full_sel.include_base = gp.recommended_base.is_some();
                full_sel.include_unique = gp.leveling_unique.is_some();

                for base_sel in [SlotRegexSelection::default_for_slot(gp), full_sel] {
                    for mode in [RegexMatchMode::Any, RegexMatchMode::All] {
                        let mut sel = base_sel.clone();
                        sel.mode = mode;
                        let built = build_slot_regex(gp, &sel);

                        let has_content = !gp.ranked_stats.is_empty()
                            || gp.recommended_base.is_some()
                            || gp.leveling_unique.is_some();
                        if has_content {
                            assert!(
                                !built.regex.is_empty(),
                                "empty regex for {} / {} / {:?} ({:?})",
                                pack.id,
                                bracket.id,
                                gp.slot,
                                mode
                            );
                        }
                        assert_eq!(built.char_count, built.regex.chars().count());
                        assert!(
                            built.char_count <= POE2_REGEX_MAX_CHARS,
                            "exceeded 250 chars ({}) for {} / {} / {:?}",
                            built.char_count,
                            pack.id,
                            bracket.id,
                            gp.slot
                        );
                        assert_valid_poe2_regex_syntax(&built.regex);
                    }
                }
            }
        }
    }

    assert_eq!(total_brackets, 29);
    assert_eq!(total_slots, 29 * 9);
}

#[test]
fn stat_and_base_mappers_strip_annotations_and_match_real_poe2_tooltips() {
    assert_eq!(
        stat_phrase_to_token("[Required] 30% increased Movement Speed").as_deref(),
        Some("movement speed")
    );
    assert_eq!(
        stat_phrase_to_token("[Optional] # to maximum Life").as_deref(),
        Some("to maximum life")
    );
    assert_eq!(
        stat_phrase_to_token("[Required] +(1-2) to Level of all Minion Skills").as_deref(),
        Some("minion skills")
    );
    assert_eq!(
        stat_phrase_to_token("# to Level of all Projectile Skills").as_deref(),
        Some("projectile skills")
    );
    assert_eq!(
        stat_phrase_to_token("[Required] # to Spirit").as_deref(),
        Some("spirit")
    );
    assert_eq!(
        stat_phrase_to_token("[Optional] #% to Chaos Resistance").as_deref(),
        Some("chaos resistance")
    );
    assert_eq!(
        stat_phrase_to_token("Pseudo +#% total Elemental Resistance").as_deref(),
        Some("(cold|fire|light|elemental).*resist")
    );
    assert_eq!(
        stat_phrase_to_token("[Required] Runemastered!!!!!!!!!").as_deref(),
        Some("runemastered")
    );
    assert_eq!(
        stat_phrase_to_token("Look for Rings with Physical or Elemental Damage added to Attacks")
            .as_deref(),
        Some("damage to attacks")
    );
    assert_eq!(
        stat_phrase_to_token("Allies in your Presence have #% increased Attack Speed").as_deref(),
        Some("presence.*attack speed")
    );

    assert_eq!(
        base_hint_to_tokens("Drakeskin Boots (Dex Base)"),
        vec!["drakeskin boots"]
    );
    assert_eq!(
        base_hint_to_tokens("Prismatic Ring / Amethyst Ring"),
        vec!["prismatic ring", "amethyst ring"]
    );
    assert_eq!(
        base_hint_to_tokens("Rattling Sceptre (Weapon 2 Swap)"),
        vec!["rattling sceptre"]
    );
    assert_eq!(
        base_hint_to_tokens("Runemastered Ironhead Spear (Str/Dex Base)"),
        vec!["ironhead spear"]
    );

    // Verify mapped tokens actually match sample PoE 2 tooltip strings case-insensitively.
    let res_tok = stat_phrase_to_token("Pseudo +#% total Elemental Resistance").unwrap();
    let res_re = regex::Regex::new(&format!("(?i){res_tok}")).unwrap();
    assert!(res_re.is_match("+28% to Cold Resistance"));
    assert!(res_re.is_match("+14% to all Elemental Resistances"));
    assert!(!res_re.is_match("Adds 5 to 12 Cold Damage to Attacks"));
}

#[test]
fn hostile_metacharacters_and_quotes_are_sanitized_into_valid_regex() {
    let hostile = GearSlotPriority {
        slot: GearSlot::Weapon,
        recommended_base: Some("Hostile (Bow [Tier 1] +10% \"Quoted\" $a^b*c?\\".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "(foo) [bar] +10% \"quoted\" $a^b*c?".to_string(),
            "weird.{1,3}|pipe\\slash?".to_string(),
        ],
        leveling_unique: Some("Unbalanced \"Unique [Name] (Test".to_string()),
    };

    let mut sel = SlotRegexSelection::default_for_slot(&hostile);
    sel.include_base = true;
    sel.include_unique = true;

    for mode in [RegexMatchMode::Any, RegexMatchMode::All] {
        sel.mode = mode;
        let built = build_slot_regex(&hostile, &sel);
        assert!(!built.regex.is_empty());
        assert_valid_poe2_regex_syntax(&built.regex);
    }

    let sanitized = sanitize_literal_token("(foo) [bar] +10% \"quoted\" $a^b*c?");
    assert!(!sanitized.contains('"'));
    regex::Regex::new(&sanitized).expect("sanitized literal must compile");
}

#[test]
fn deduplication_and_any_vs_all_mode_semantics() {
    let boots = GearSlotPriority {
        slot: GearSlot::Boots,
        recommended_base: Some("Ruby Ring / Sapphire Ring".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "[Required] #% increased Movement Speed".to_string(),
            "# to maximum Energy Shield (local)".to_string(),
            "[Required] #% increased Energy Shield (local)".to_string(), // duplicates "energy shield"
            "#% to Cold Resistance".to_string(),
        ],
        leveling_unique: None,
    };

    let mut sel = SlotRegexSelection::default_for_slot(&boots);
    sel.include_base = true;
    sel.mode = RegexMatchMode::Any;
    let any_built = build_slot_regex(&boots, &sel);
    assert_eq!(
        any_built.regex,
        "\"ruby ring|sapphire ring|movement speed|energy shield|cold resistance\""
    );
    assert_eq!(any_built.included_count, 5);
    assert_valid_poe2_regex_syntax(&any_built.regex);

    sel.mode = RegexMatchMode::All;
    let all_built = build_slot_regex(&boots, &sel);
    assert_eq!(
        all_built.regex,
        "\"ruby ring|sapphire ring\" \"movement speed\" \"energy shield\" \"cold resistance\""
    );
    assert_eq!(all_built.included_count, 4);
    assert_ne!(any_built.regex, all_built.regex);
    assert_valid_poe2_regex_syntax(&all_built.regex);
}

#[test]
fn hard_250_char_cap_drops_trailing_tokens_without_corrupting_syntax() {
    let mut stats = Vec::new();
    for i in 0..25 {
        stats.push(format!(
            "custom_affix_slot_token_number_{i:02}_for_overflow_check"
        ));
    }
    let giant = GearSlotPriority {
        slot: GearSlot::BodyArmour,
        recommended_base: None,
        base_implicit_advice: None,
        ranked_stats: stats,
        leveling_unique: None,
    };

    for mode in [RegexMatchMode::Any, RegexMatchMode::All] {
        let sel = SlotRegexSelection::default_for_slot_with_mode(&giant, mode);
        let built = build_slot_regex(&giant, &sel);
        assert!(built.was_truncated, "expected truncation in {mode:?} mode");
        assert!(built.dropped_count > 0);
        assert!(built.included_count > 0);
        assert!(built.char_count <= POE2_REGEX_MAX_CHARS);
        assert_eq!(built.char_count, built.regex.chars().count());
        assert!(built.regex.contains("custom_affix_slot_token_number_00"));
        assert!(!built.regex.contains("custom_affix_slot_token_number_24"));
        assert_valid_poe2_regex_syntax(&built.regex);
    }

    // Even a single stat > 250 chars must never exceed 250 chars or emit broken syntax.
    let single_huge = GearSlotPriority {
        slot: GearSlot::Helmet,
        recommended_base: None,
        base_implicit_advice: None,
        ranked_stats: vec!["x".repeat(300)],
        leveling_unique: None,
    };
    let built = build_slot_regex(
        &single_huge,
        &SlotRegexSelection::default_for_slot(&single_huge),
    );
    assert!(built.char_count <= POE2_REGEX_MAX_CHARS);
    assert!(built.was_truncated);
    assert_valid_poe2_regex_syntax(&built.regex);
}

#[test]
fn manual_edit_validation_counts_chars_and_detects_limit_or_unbalanced_quotes() {
    let ok = validate_poe2_regex("\"movement speed|to maximum life\"");
    assert_eq!(ok.char_count, 32);
    assert!(!ok.exceeds_limit);
    assert!(!ok.has_unbalanced_quotes);

    let unbalanced = validate_poe2_regex("\"movement speed|to maximum life");
    assert!(!unbalanced.exceeds_limit);
    assert!(unbalanced.has_unbalanced_quotes);

    let over = validate_poe2_regex(&"a".repeat(251));
    assert_eq!(over.char_count, 251);
    assert!(over.exceeds_limit);
    assert!(!over.has_unbalanced_quotes);
}

#[test]
fn f1_multibyte_utf8_stats_and_bases_never_panic_and_produce_valid_regex() {
    let inputs = [
        "최대 생명력",
        "최대 생명력 (local)",
        "[필수] 이동 속도",
        "Скорость передвижения",
        "Скорость передвижения (local)",
        "移動速度增加",
        "所有元素抗性",
        "Jeunesse éternelle",
        "Évasion (local)",
        "Life – as much as possible",
        "–30% Movement Speed",
        "ééé",
        "한",
    ];

    for raw in inputs {
        let tok = stat_phrase_to_token(raw).expect("non-empty UTF-8 stat must yield a token");
        assert!(!tok.is_empty());
        regex::Regex::new(&tok).expect("UTF-8 stat token must compile");

        let bases = base_hint_to_tokens(raw);
        assert!(!bases.is_empty());
        for b in &bases {
            regex::Regex::new(b).expect("UTF-8 base token must compile");
        }
    }

    let unicode_slot = GearSlotPriority {
        slot: GearSlot::BodyArmour,
        recommended_base: Some("Jeunesse éternelle / 최대 갑옷 (Dex Base)".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "Life – as much as possible".to_string(),
            "최대 생명력".to_string(),
            "Скорость передвижения".to_string(),
            "移動速度增加".to_string(),
            "Jeunesse éternelle".to_string(),
        ],
        leveling_unique: Some("Étoile – 暁".to_string()),
    };

    let mut sel = SlotRegexSelection::default_for_slot(&unicode_slot);
    sel.include_base = true;
    sel.include_unique = true;
    for mode in [RegexMatchMode::Any, RegexMatchMode::All] {
        sel.mode = mode;
        let built = build_slot_regex(&unicode_slot, &sel);
        assert!(!built.regex.is_empty());
        assert_eq!(built.char_count, built.regex.chars().count());
        assert!(built.char_count <= POE2_REGEX_MAX_CHARS);
        assert_valid_poe2_regex_syntax(&built.regex);
    }
}

#[test]
fn f2_tooltip_token_mappings_match_real_poe2_item_tooltips() {
    let assert_matches = |stat: &str, expected_token: &str, tooltips: &[&str]| {
        let tok = stat_phrase_to_token(stat)
            .unwrap_or_else(|| panic!("expected token for stat {stat:?}"));
        assert_eq!(tok, expected_token, "unexpected token for {stat:?}");
        let re = regex::Regex::new(&format!("(?i){tok}")).expect("compile tooltip regex");
        for tip in tooltips {
            assert!(
                re.is_match(tip),
                "token `{tok}` (from `{stat}`) failed to match PoE 2 tooltip `{tip}`"
            );
        }
    };

    // 1. Life Regeneration per second
    assert_matches(
        "# Life Regeneration per second",
        "life regeneration",
        &[
            "14.5 Life Regeneration per second",
            "25% increased Life Regeneration rate",
        ],
    );

    // 2. Increased maximum Mana vs flat maximum Mana
    assert_matches(
        "#% increased maximum Mana",
        "maximum mana",
        &["8% increased maximum Mana", "+42 to maximum Mana"],
    );
    assert_matches(
        "# to maximum Mana",
        "to maximum mana",
        &["+42 to maximum Mana"],
    );

    // 3. Mid-phrase `#` and `# to #` placeholders replaced with `.*`
    assert_matches(
        "Gain # Life per Enemy Killed",
        "gain .* life per enemy killed",
        &[
            "Gain 12 Life per Enemy Killed",
            "Gain 4 Life per Enemy Killed",
        ],
    );
    assert_matches(
        "Adds # to # Thorns damage",
        "adds .* thorns damage",
        &["Adds 5 to 11 Thorns damage", "Adds 18 to 32 Thorns damage"],
    );

    // 4. Single and hybrid attributes drop the `to ` prefix so both match cleanly
    assert_matches(
        "# to Strength and Dexterity",
        "strength|dexterity",
        &[
            "+18 to Strength and Dexterity",
            "+24 to Strength",
            "+24 to Dexterity",
        ],
    );
    assert_matches(
        "# to Dexterity",
        "dexterity",
        &[
            "+24 to Dexterity",
            "+18 to Strength and Dexterity",
            "+14 to Dexterity and Intelligence",
        ],
    );
    assert_matches(
        "# to Strength",
        "strength",
        &["+24 to Strength", "+18 to Strength and Dexterity"],
    );
    assert_matches(
        "# to Intelligence",
        "intelligence",
        &["+24 to Intelligence", "+14 to Dexterity and Intelligence"],
    );
}

#[test]
fn f3_multibyte_char_limit_boundary_250_vs_251_and_bundled_tooltip_matches() {
    // 1. Exact 250-char vs 251-char boundary with multi-byte Unicode (3-byte CJK / 2-byte accented).
    let exact_250: String = "한".repeat(250);
    assert_eq!(exact_250.len(), 750);
    let v250 = validate_poe2_regex(&exact_250);
    assert_eq!(v250.char_count, 250);
    assert!(!v250.exceeds_limit);
    assert!(!v250.has_unbalanced_quotes);

    let over_251: String = "한".repeat(251);
    assert_eq!(over_251.len(), 753);
    let v251 = validate_poe2_regex(&over_251);
    assert_eq!(v251.char_count, 251);
    assert!(v251.exceeds_limit);

    // Also verify build_slot_regex counts chars (not UTF-8 bytes): a 250-char multi-byte token fits!
    let slot_250 = GearSlotPriority {
        slot: GearSlot::Amulet,
        recommended_base: None,
        base_implicit_advice: None,
        ranked_stats: vec!["é".repeat(250)],
        leveling_unique: None,
    };
    let built_250 = build_slot_regex(&slot_250, &SlotRegexSelection::default_for_slot(&slot_250));
    assert_eq!(built_250.char_count, 250);
    assert!(!built_250.was_truncated);
    assert_eq!(built_250.included_count, 1);

    let slot_251 = GearSlotPriority {
        slot: GearSlot::Amulet,
        recommended_base: None,
        base_implicit_advice: None,
        ranked_stats: vec!["é".repeat(251)],
        leveling_unique: None,
    };
    let built_251 = build_slot_regex(&slot_251, &SlotRegexSelection::default_for_slot(&slot_251));
    assert!(built_251.was_truncated);
    assert!(built_251.char_count <= POE2_REGEX_MAX_CHARS);

    // 2. Real bundled bracket slots generate tokens that match actual PoE 2 tooltip lines.
    let packs = bundled_build_packs();
    let deadeye = packs.iter().find(|p| p.id == "ice_shot_deadeye").unwrap();
    let deadeye_boots = deadeye.brackets[0]
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Boots)
        .unwrap();
    let boots_built = build_slot_regex(
        deadeye_boots,
        &SlotRegexSelection::default_for_slot(deadeye_boots),
    );
    let boots_clause = boots_built.regex.trim_matches('"');
    let boots_re = regex::Regex::new(&format!("(?i){boots_clause}")).unwrap();
    assert!(boots_re.is_match("25% increased Movement Speed"));
    assert!(boots_re.is_match("+68 to maximum Life"));

    let sw = packs
        .iter()
        .find(|p| p.id == "minion_army_spirit_walker")
        .unwrap();
    let sw_offhand = sw.brackets[8]
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Offhand)
        .unwrap();
    let offhand_built = build_slot_regex(
        sw_offhand,
        &SlotRegexSelection::default_for_slot(sw_offhand),
    );
    let offhand_clause = offhand_built.regex.trim_matches('"');
    let offhand_re = regex::Regex::new(&format!("(?i){offhand_clause}")).unwrap();
    assert!(offhand_re.is_match("+3 to Level of all Minion Skills"));
    assert!(offhand_re.is_match("Allies in your Presence deal 28% increased Damage"));
    assert!(offhand_re.is_match("Allies in your Presence have 14% increased Attack Speed"));

    let assassin = packs
        .iter()
        .find(|p| p.id == "eclipse_blade_assassin")
        .unwrap();
    let assassin_weapon = assassin.brackets[0]
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Weapon)
        .unwrap();
    let weap_built = build_slot_regex(
        assassin_weapon,
        &SlotRegexSelection::default_for_slot(assassin_weapon),
    );
    let weap_clause = weap_built.regex.trim_matches('"');
    let weap_re = regex::Regex::new(&format!("(?i){weap_clause}")).unwrap();
    assert!(weap_re.is_match("112% increased Physical Damage"));
    assert!(weap_re.is_match("+2.4% to Critical Hit Chance"));
}

#[test]
fn f4_leading_bang_negation_stripped_and_control_chars_dropped() {
    assert_eq!(sanitize_literal_token("!movement speed"), "movement speed");
    assert_eq!(sanitize_literal_token("!!! !corrupted"), "corrupted");

    let with_ctrl = sanitize_literal_token("foo\0bar\x07\x1bbaz\nqux\x7f");
    assert!(!with_ctrl.chars().any(char::is_control));
    assert_eq!(with_ctrl, "foobarbaz qux");

    let negated_stat = stat_phrase_to_token("!Reflects Physical Thorns").unwrap();
    assert!(!negated_stat.starts_with('!'));
    assert!(!negated_stat.chars().any(char::is_control));
}

#[test]
fn f5_bare_item_class_words_dropped_when_specific_base_present() {
    assert_eq!(base_hint_to_tokens("Ring / Ruby Ring"), vec!["ruby ring"]);
    assert_eq!(
        base_hint_to_tokens("Sceptre / Rattling Sceptre"),
        vec!["rattling sceptre"]
    );
    assert_eq!(
        base_hint_to_tokens("Boots / Rawhide Boots / Lizardscale Boots"),
        vec!["rawhide boots", "lizardscale boots"]
    );
    // Preserve bare item-class token when it is the only base provided.
    assert_eq!(base_hint_to_tokens("Ring"), vec!["ring"]);
    assert_eq!(
        base_hint_to_tokens("Prismatic Ring / Amethyst Ring"),
        vec!["prismatic ring", "amethyst ring"]
    );
}

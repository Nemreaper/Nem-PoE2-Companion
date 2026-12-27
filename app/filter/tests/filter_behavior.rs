use std::fs;

use nem_poe2_filter::{
    BUILTIN_BASELINE_FILTER, EffectiveTierBucket, FilterError, FilterIoError, FilterMode,
    FilterProfile, MAX_FILTER_BYTES, OVERRIDE_FENCE_BEGIN, OVERRIDE_FENCE_END, ProgressionTier,
    SafetyViolation, SoundAttachment, SoundMode, compile_filter, compile_with_builtin_baseline,
    extract_0301_chancing_bases, is_owned_filter_filename, is_owned_sound_filename,
    load_base_filter, resolve_tier_bucket, sha256_hex, validate_filter_bundle,
    validate_override_fence, validate_whole_filter, write_filter_bundle,
};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Minimal first-match PoE 2 filter evaluator for behavior proofs (P2-F1, D1, D2)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rarity {
    Normal = 0,
    Magic = 1,
    Rare = 2,
    Unique = 3,
}

#[derive(Debug, Clone)]
struct EvalItem<'a> {
    area_level: u8,
    item_level: u8,
    rarity: Rarity,
    identified: bool,
    is_vaal_unique: bool,
    corrupted: bool,
    twice_corrupted: bool,
    mirrored: bool,
    quality: u8,
    unid_tier: u8,
    sockets: u8,
    class: &'a str,
    base_type: &'a str,
}

impl<'a> EvalItem<'a> {
    fn leveling_base(class: &'a str, base_type: &'a str) -> Self {
        Self {
            area_level: 30,
            item_level: 32,
            rarity: Rarity::Rare,
            identified: false,
            is_vaal_unique: false,
            corrupted: false,
            twice_corrupted: false,
            mirrored: false,
            quality: 0,
            unid_tier: 0,
            sockets: 0,
            class,
            base_type,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MatchResult {
    in_override_fence: bool,
    minimap_icon: Option<String>,
    play_effect: Option<String>,
    header_comment: Option<String>,
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn quoted_values(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let mut buf = String::new();
            for inner in chars.by_ref() {
                if inner == '"' {
                    break;
                }
                buf.push(inner);
            }
            out.push(buf);
        }
    }
    out
}

fn cmp_u8(actual: u8, rest: &str) -> bool {
    let toks: Vec<&str> = rest.split_whitespace().collect();
    match toks.as_slice() {
        ["==", n] | ["=", n] | [n] => n.parse::<u8>().is_ok_and(|v| actual == v),
        ["!=", n] => n.parse::<u8>().is_ok_and(|v| actual != v),
        ["<=", n] => n.parse::<u8>().is_ok_and(|v| actual <= v),
        ["<", n] => n.parse::<u8>().is_ok_and(|v| actual < v),
        [">=", n] => n.parse::<u8>().is_ok_and(|v| actual >= v),
        [">", n] => n.parse::<u8>().is_ok_and(|v| actual > v),
        _ => false,
    }
}

fn parse_rarity(tok: &str) -> Option<Rarity> {
    match tok {
        "Normal" => Some(Rarity::Normal),
        "Magic" => Some(Rarity::Magic),
        "Rare" => Some(Rarity::Rare),
        "Unique" => Some(Rarity::Unique),
        _ => None,
    }
}

fn cmp_rarity(actual: Rarity, rest: &str) -> bool {
    let toks: Vec<&str> = rest.split_whitespace().collect();
    match toks.as_slice() {
        ["==", r] | ["=", r] | [r] => parse_rarity(r).is_some_and(|v| actual == v),
        ["!=", r] => parse_rarity(r).is_some_and(|v| actual != v),
        ["<=", r] => parse_rarity(r).is_some_and(|v| actual <= v),
        ["<", r] => parse_rarity(r).is_some_and(|v| actual < v),
        [">=", r] => parse_rarity(r).is_some_and(|v| actual >= v),
        [">", r] => parse_rarity(r).is_some_and(|v| actual > v),
        _ => false,
    }
}

fn cmp_bool(actual: bool, rest: &str) -> bool {
    match rest.trim() {
        "True" => actual,
        "False" => !actual,
        _ => false,
    }
}

fn cmp_string_list(actual: &str, rest: &str) -> bool {
    let vals = quoted_values(rest);
    if rest.starts_with("!=") {
        !vals.iter().any(|v| v == actual)
    } else if rest.starts_with("==") {
        vals.iter().any(|v| v == actual)
    } else {
        vals.iter().any(|v| actual.contains(v.as_str()))
    }
}

fn evaluate_first_match(filter_text: &str, item: &EvalItem<'_>) -> Option<MatchResult> {
    struct Block {
        in_fence: bool,
        has_continue: bool,
        header_comment: Option<String>,
        conditions: Vec<(String, String)>,
        minimap_icon: Option<String>,
        play_effect: Option<String>,
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut in_fence = false;
    let mut current: Option<Block> = None;
    let mut last_comment: Option<String> = None;

    for raw in filter_text.lines() {
        let trimmed = raw.trim();
        if trimmed == OVERRIDE_FENCE_BEGIN {
            if let Some(b) = current.take() {
                blocks.push(b);
            }
            in_fence = true;
            continue;
        }
        if trimmed == OVERRIDE_FENCE_END {
            if let Some(b) = current.take() {
                blocks.push(b);
            }
            in_fence = false;
            continue;
        }
        if trimmed.starts_with('#') {
            last_comment = Some(trimmed.to_owned());
            continue;
        }
        let code = strip_comment(trimmed).trim();
        if code.is_empty() {
            continue;
        }
        let kw = code.split_whitespace().next().unwrap_or("");
        let rest = code[kw.len()..].trim();
        if matches!(kw, "Show" | "Hide" | "Minimal") {
            if let Some(b) = current.take() {
                blocks.push(b);
            }
            current = Some(Block {
                in_fence,
                has_continue: false,
                header_comment: last_comment.take(),
                conditions: Vec::new(),
                minimap_icon: None,
                play_effect: None,
            });
            continue;
        }
        if let Some(block) = current.as_mut() {
            match kw {
                "Continue" => block.has_continue = true,
                "MinimapIcon" => block.minimap_icon = Some(rest.to_owned()),
                "PlayEffect" => block.play_effect = Some(rest.to_owned()),
                "AreaLevel"
                | "ItemLevel"
                | "Rarity"
                | "Identified"
                | "IsVaalUnique"
                | "Corrupted"
                | "TwiceCorrupted"
                | "Mirrored"
                | "Quality"
                | "UnidentifiedItemTier"
                | "Sockets"
                | "Class"
                | "BaseType" => {
                    block.conditions.push((kw.to_owned(), rest.to_owned()));
                }
                _ => {}
            }
        }
    }
    if let Some(b) = current.take() {
        blocks.push(b);
    }

    for block in blocks {
        let matched = block.conditions.iter().all(|(kw, rest)| match kw.as_str() {
            "AreaLevel" => cmp_u8(item.area_level, rest),
            "ItemLevel" => cmp_u8(item.item_level, rest),
            "Rarity" => cmp_rarity(item.rarity, rest),
            "Identified" => cmp_bool(item.identified, rest),
            "IsVaalUnique" => cmp_bool(item.is_vaal_unique, rest),
            "Corrupted" => cmp_bool(item.corrupted, rest),
            "TwiceCorrupted" => cmp_bool(item.twice_corrupted, rest),
            "Mirrored" => cmp_bool(item.mirrored, rest),
            "Quality" => cmp_u8(item.quality, rest),
            "UnidentifiedItemTier" => cmp_u8(item.unid_tier, rest),
            "Sockets" => cmp_u8(item.sockets, rest),
            "Class" => cmp_string_list(item.class, rest),
            "BaseType" => cmp_string_list(item.base_type, rest),
            _ => true,
        });
        if matched && !block.has_continue {
            return Some(MatchResult {
                in_override_fence: block.in_fence,
                minimap_icon: block.minimap_icon,
                play_effect: block.play_effect,
                header_comment: block.header_comment,
            });
        }
    }
    None
}

/// NeverSink 1.0.0a-shaped fixture exercising all 37 live NeverSink keywords,
/// CustomAlertSound / CustomAlertSoundOptional, PlayEffect <color> Temp, and all
/// 12 official MinimapIcon shapes (P2-F3 + D5). Zero copyrighted text copied.
const NEVERSINK_SHAPED_FIXTURE: &str = r#"# Table of Contents
# [[0100]] OVERRIDE AREA 1 - Override ALL rules here
# [[0300]] Exceptional Items
#   [0301] Crafting and Chancing Bases

#===================================================================================================
# [[0100]] Gold
#===================================================================================================
Show
    BaseType == "Gold"
    StackSize >= 50
    SetFontSize 35
    SetTextColor 235 200 110 255
    SetBorderColor 200 160 60 255
    SetBackgroundColor 20 20 20 220
    MinimapIcon 2 Yellow Cross
    PlayEffect Yellow Temp

#===================================================================================================
# [[0300]] Exceptional Items
#===================================================================================================
#   [0301] Crafting and Chancing Bases

Show
    Rarity Normal
    BaseType == "Gemini Bow" "Fierce Greathelm" "Heavy Belt"
    SetFontSize 42
    PlayAlertSound 2 220
    PlayEffect Yellow
    MinimapIcon 1 Yellow Moon

#   [0302] Socketed and High-Quality Exceptional Bases
Show
    Sockets >= 3
    Class == "Bows" "Crossbows"
    SetFontSize 42
    PlayAlertSound 1 300
    PlayEffect Orange
    MinimapIcon 0 Orange Hexagon

Show
    Sockets >= 2
    Class == "Daggers" "Sceptres" "Foci"
    SetFontSize 42
    PlayAlertSound 1 300
    PlayEffect Orange
    MinimapIcon 0 Orange Raindrop

Show
    ItemLevel >= 79
    Class == "Foci"
    BaseType == "Sacred Focus"
    SetFontSize 42
    PlayAlertSound 1 300
    PlayEffect Pink Temp
    MinimapIcon 0 Pink Diamond

#===================================================================================================
# [[1000]] Full Keyword & 12-Shape Coverage
#===================================================================================================
Show
    AlwaysShow True
    AnyEnchantment False
    AreaLevel >= 1
    BaseArmour >= 0
    BaseEvasion >= 0
    BaseEnergyShield >= 0
    DropLevel >= 1
    GemLevel >= 1
    HasExplicitMod >= 0
    HasVaalUniqueMod False
    Height >= 1
    Width >= 1
    Identified False
    IsVaalUnique False
    Corrupted False
    TwiceCorrupted False
    Mirrored False
    Quality >= 0
    UnidentifiedItemTier >= 0
    WaystoneTier >= 1
    DisableDropSound
    CustomAlertSound "test_chime.wav" 200
    CustomAlertSoundOptional "test_opt.mp3" 180
    SetFontSize 38
    PlayEffect Cyan Temp
    MinimapIcon 1 Cyan Circle
    Continue

Show
    Class == "Stackable Currency"
    BaseType == "Divine Orb"
    SetFontSize 45
    PlayAlertSound 6 300
    PlayEffect Red
    MinimapIcon 0 Red Star

Show
    Rarity Unique
    SetFontSize 42
    PlayEffect Brown
    MinimapIcon 1 Brown Kite

Show
    IsVaalUnique True
    SetFontSize 45
    PlayEffect Purple Temp
    MinimapIcon 0 Purple Pentagon

Show
    Class == "Waystones"
    SetFontSize 40
    PlayEffect White Temp
    MinimapIcon 1 White Square

Show
    Class == "Skill Gems"
    SetFontSize 38
    PlayEffect Green Temp
    MinimapIcon 2 Green Triangle

Show
    Class == "Rings"
    SetFontSize 36
    PlayEffect Blue Temp
    MinimapIcon 2 Blue UpsideDownHouse

Hide
    Rarity Normal
    AreaLevel >= 65
    SetFontSize 18
"#;

#[test]
fn coop_and_solo_compile_against_builtin_baseline_and_reinject_idempotently() {
    let coop = compile_with_builtin_baseline(&FilterProfile::default_coop())
        .expect("coop baseline compile");
    assert_eq!(coop.filename, "Nem-CoOp-NeverSink.filter");
    assert_eq!(coop.active_rule_count, 3);
    assert_eq!(coop.effective_tier, EffectiveTierBucket::Acts1To3);
    assert!(coop.content.contains("ItemLevel <= 78"));
    assert!(coop.content.contains("Identified False"));
    assert!(coop.content.contains("MinimapIcon 1 Purple Diamond"));
    assert!(coop.content.contains("MinimapIcon 1 Cyan Triangle"));

    // Idempotent re-injection produces identical content and SHA-256.
    let reinjected = compile_filter(&coop.content, &FilterProfile::default_coop())
        .expect("idempotent reinjection");
    assert_eq!(reinjected.content, coop.content);
    assert_eq!(reinjected.sha256_hex, coop.sha256_hex);

    // Switching an already-injected Co-Op filter to Solo replaces the fence cleanly.
    let solo_profile = FilterProfile {
        mode: FilterMode::Solo,
        tier: ProgressionTier::EarlyMaps,
        sound_mode: SoundMode::ChimesPlusWav,
        output_filename: None,
        sound_attachments: Vec::new(),
    };
    let solo = compile_filter(&coop.content, &solo_profile).expect("switch to solo");
    assert_eq!(solo.filename, "Nem-Solo-NeverSink.filter");
    assert_eq!(solo.active_rule_count, 2);
    assert_eq!(solo.effective_tier, EffectiveTierBucket::EarlyMaps);
    assert_eq!(solo.content.matches(OVERRIDE_FENCE_BEGIN).count(), 1);
    assert_eq!(solo.content.matches(OVERRIDE_FENCE_END).count(), 1);
    assert!(
        solo.content
            .contains("CustomAlertSoundOptional \"nem_solo_bow.wav\" 260")
    );
    assert!(!solo.content.contains("MinimapIcon 1 Purple Diamond"));
}

#[test]
fn missing_override_anchor_fails_closed() {
    let no_anchor = "Show\n    Class == \"Stackable Currency\"\n    SetFontSize 40\n";
    let err = compile_filter(no_anchor, &FilterProfile::default_coop())
        .expect_err("must fail without [[0100]]");
    assert_eq!(err, FilterError::MissingOverrideAnchor);
}

#[test]
fn auto_progression_tier_selects_fixed_buckets() {
    assert_eq!(
        resolve_tier_bucket(ProgressionTier::Auto { live_area_level: 1 }),
        EffectiveTierBucket::Acts1To3
    );
    assert_eq!(
        resolve_tier_bucket(ProgressionTier::Auto {
            live_area_level: 40
        }),
        EffectiveTierBucket::Acts1To3
    );
    assert_eq!(
        resolve_tier_bucket(ProgressionTier::Auto {
            live_area_level: 41
        }),
        EffectiveTierBucket::Acts4To6
    );
    assert_eq!(
        resolve_tier_bucket(ProgressionTier::Auto {
            live_area_level: 64
        }),
        EffectiveTierBucket::Acts4To6
    );
    assert_eq!(
        resolve_tier_bucket(ProgressionTier::Auto {
            live_area_level: 65
        }),
        EffectiveTierBucket::EarlyMaps
    );
    assert_eq!(
        resolve_tier_bucket(ProgressionTier::Auto {
            live_area_level: 82
        }),
        EffectiveTierBucket::EarlyMaps
    );

    let mut profile = FilterProfile::default_coop();
    profile.tier = ProgressionTier::Auto {
        live_area_level: 45,
    };
    profile.sound_mode = SoundMode::ChimesPlusWav;
    let compiled = compile_with_builtin_baseline(&profile).expect("auto compile");
    assert_eq!(compiled.effective_tier, EffectiveTierBucket::Acts4To6);
    assert!(compiled.content.contains("AreaLevel <= 64"));
    assert!(
        compiled
            .content
            .contains("CustomAlertSoundOptional \"nem_coop_slot1_dagger.wav\" 260")
    );
    assert!(
        compiled
            .content
            .contains("CustomAlertSoundOptional \"nem_coop_slot2_ranged.wav\" 260")
    );
}

#[test]
fn first_match_evaluator_proves_neversink_wins_for_all_exceptional_items() {
    let coop_profile = FilterProfile {
        mode: FilterMode::CoOp,
        tier: ProgressionTier::EarlyMaps,
        sound_mode: SoundMode::ChimesOnly,
        output_filename: None,
        sound_attachments: Vec::new(),
    };
    let coop = compile_filter(NEVERSINK_SHAPED_FIXTURE, &coop_profile).expect("coop fixture");

    let solo_profile = FilterProfile {
        mode: FilterMode::Solo,
        tier: ProgressionTier::EarlyMaps,
        sound_mode: SoundMode::ChimesOnly,
        output_filename: None,
        sound_attachments: Vec::new(),
    };
    let solo = compile_filter(NEVERSINK_SHAPED_FIXTURE, &solo_profile).expect("solo fixture");

    // Sanity: normal leveling items DO hit our override fence.
    let normal_dagger = EvalItem::leveling_base("Daggers", "Glass Shank");
    let hit = evaluate_first_match(&coop.content, &normal_dagger).expect("match");
    assert!(hit.in_override_fence);
    assert_eq!(hit.minimap_icon.as_deref(), Some("1 Purple Diamond"));

    let normal_xbow = EvalItem {
        sockets: 2,
        ..EvalItem::leveling_base("Crossbows", "Makeshift Crossbow")
    };
    let hit = evaluate_first_match(&coop.content, &normal_xbow).expect("match");
    assert!(hit.in_override_fence);
    assert_eq!(hit.minimap_icon.as_deref(), Some("1 Cyan Triangle"));

    let ilvl78_focus = EvalItem {
        area_level: 75,
        item_level: 78,
        sockets: 1,
        ..EvalItem::leveling_base("Foci", "Sacred Focus")
    };
    let hit = evaluate_first_match(&coop.content, &ilvl78_focus).expect("match");
    assert!(hit.in_override_fence);

    let normal_bow = EvalItem {
        sockets: 2,
        ..EvalItem::leveling_base("Bows", "Shortbow")
    };
    let hit = evaluate_first_match(&solo.content, &normal_bow).expect("match");
    assert!(hit.in_override_fence);
    assert_eq!(hit.minimap_icon.as_deref(), Some("1 Blue Star"));

    let normal_quiver = EvalItem::leveling_base("Quivers", "Broadhead Quiver");
    let hit = evaluate_first_match(&solo.content, &normal_quiver).expect("match");
    assert!(hit.in_override_fence);

    // 1. 3-socket Bow / Crossbow -> NeverSink wins
    let bow_3s = EvalItem {
        sockets: 3,
        ..EvalItem::leveling_base("Bows", "Shortbow")
    };
    assert!(
        !evaluate_first_match(&solo.content, &bow_3s)
            .unwrap()
            .in_override_fence
    );
    let xbow_3s = EvalItem {
        sockets: 3,
        ..EvalItem::leveling_base("Crossbows", "Makeshift Crossbow")
    };
    assert!(
        !evaluate_first_match(&coop.content, &xbow_3s)
            .unwrap()
            .in_override_fence
    );

    // 2. 2-socket Dagger / Sceptre / Focus and 1-socket Quiver -> NeverSink wins
    for (cls, base) in [
        ("Daggers", "Glass Shank"),
        ("Sceptres", "Rattling Sceptre"),
        ("Foci", "Twig Focus"),
    ] {
        let item_2s = EvalItem {
            sockets: 2,
            ..EvalItem::leveling_base(cls, base)
        };
        assert!(
            !evaluate_first_match(&coop.content, &item_2s)
                .unwrap()
                .in_override_fence,
            "2-socket {cls} must fall through to NeverSink"
        );
    }
    let quiver_1s = EvalItem {
        sockets: 1,
        ..EvalItem::leveling_base("Quivers", "Broadhead Quiver")
    };
    assert!(
        !evaluate_first_match(&solo.content, &quiver_1s)
            .map(|r| r.in_override_fence)
            .unwrap_or(false)
    );

    // 3. D1: ilvl 79 Sacred Focus MUST NOT match our override (falls through to NeverSink!)
    let ilvl79_sacred_focus = EvalItem {
        area_level: 75,
        item_level: 79,
        sockets: 1,
        ..EvalItem::leveling_base("Foci", "Sacred Focus")
    };
    let focus_res = evaluate_first_match(&coop.content, &ilvl79_sacred_focus).expect("match");
    assert!(
        !focus_res.in_override_fence,
        "ilvl 79 Sacred Focus must fall through to NeverSink (D1)"
    );
    assert_eq!(focus_res.minimap_icon.as_deref(), Some("0 Pink Diamond"));

    // 4. D2: Identified rare MUST NOT match our override (falls through to NeverSink!)
    let identified_rare = EvalItem {
        identified: true,
        ..EvalItem::leveling_base("Daggers", "Glass Shank")
    };
    assert!(
        !evaluate_first_match(&coop.content, &identified_rare)
            .map(|r| r.in_override_fence)
            .unwrap_or(false),
        "Identified rare must fall through to NeverSink (D2)"
    );

    // 5. Quality >= 21 -> NeverSink wins
    let high_qual = EvalItem {
        quality: 21,
        ..EvalItem::leveling_base("Daggers", "Glass Shank")
    };
    assert!(
        !evaluate_first_match(&coop.content, &high_qual)
            .map(|r| r.in_override_fence)
            .unwrap_or(false)
    );

    // 6. Corrupted / TwiceCorrupted / Mirrored -> NeverSink wins
    for item in [
        EvalItem {
            corrupted: true,
            ..EvalItem::leveling_base("Daggers", "Glass Shank")
        },
        EvalItem {
            twice_corrupted: true,
            ..EvalItem::leveling_base("Crossbows", "Makeshift Crossbow")
        },
        EvalItem {
            mirrored: true,
            ..EvalItem::leveling_base("Bows", "Shortbow")
        },
    ] {
        let text = if item.class == "Bows" {
            &solo.content
        } else {
            &coop.content
        };
        assert!(
            !evaluate_first_match(text, &item)
                .map(|r| r.in_override_fence)
                .unwrap_or(false)
        );
    }

    // 7. UnidentifiedItemTier >= 2 -> NeverSink wins
    let tier2 = EvalItem {
        unid_tier: 2,
        ..EvalItem::leveling_base("Daggers", "Glass Shank")
    };
    assert!(
        !evaluate_first_match(&coop.content, &tier2)
            .map(|r| r.in_override_fence)
            .unwrap_or(false)
    );

    // 8. ItemLevel >= 81 -> NeverSink wins
    let ilvl81_bow = EvalItem {
        area_level: 80,
        item_level: 81,
        ..EvalItem::leveling_base("Bows", "Shortbow")
    };
    assert!(
        !evaluate_first_match(&solo.content, &ilvl81_bow)
            .map(|r| r.in_override_fence)
            .unwrap_or(false)
    );

    // 9. Active [0301] chancing base ("Gemini Bow") -> NeverSink [0301] wins
    let extracted = extract_0301_chancing_bases(NEVERSINK_SHAPED_FIXTURE);
    assert!(extracted.contains(&"Gemini Bow".to_owned()));
    let chancing_bow = EvalItem {
        rarity: Rarity::Normal,
        ..EvalItem::leveling_base("Bows", "Gemini Bow")
    };
    let chance_res = evaluate_first_match(&solo.content, &chancing_bow).expect("match");
    assert!(
        !chance_res.in_override_fence,
        "Active [0301] chancing base must fall through to NeverSink"
    );
    assert_eq!(chance_res.minimap_icon.as_deref(), Some("1 Yellow Moon"));

    // 10. Unique and Vaal Unique -> NeverSink [[2900]] wins
    let unique_dagger = EvalItem {
        rarity: Rarity::Unique,
        ..EvalItem::leveling_base("Daggers", "Glass Shank")
    };
    assert!(
        !evaluate_first_match(&coop.content, &unique_dagger)
            .unwrap()
            .in_override_fence
    );
    let vaal_unique = EvalItem {
        rarity: Rarity::Unique,
        is_vaal_unique: true,
        ..EvalItem::leveling_base("Crossbows", "Makeshift Crossbow")
    };
    assert!(
        !evaluate_first_match(&coop.content, &vaal_unique)
            .unwrap()
            .in_override_fence
    );

    // 11. Divine Orb -> NeverSink currency wins
    let divine = EvalItem {
        rarity: Rarity::Normal,
        ..EvalItem::leveling_base("Stackable Currency", "Divine Orb")
    };
    let div_res = evaluate_first_match(&coop.content, &divine).expect("match");
    assert!(!div_res.in_override_fence);
    assert_eq!(div_res.minimap_icon.as_deref(), Some("0 Red Star"));
}

#[test]
fn two_tier_validator_accepts_neversink_fixture_and_rejects_hostile_rules() {
    // Full NeverSink 1.0.0a-shaped fixture with all 37 keywords, 12 shapes, PlayEffect Temp PASSES.
    validate_whole_filter(NEVERSINK_SHAPED_FIXTURE)
        .expect("NeverSink-shaped fixture must pass whole-file validation");

    let compiled = compile_filter(NEVERSINK_SHAPED_FIXTURE, &FilterProfile::default_coop())
        .expect("compile against NeverSink-shaped fixture");
    validate_override_fence(&compiled.content).expect("fence valid");
    validate_whole_filter(&compiled.content).expect("whole filter valid");

    // Hostile `Import` outside the fence -> REJECT
    let with_import = format!("{}\nImport \"evil.filter\"\n", compiled.content);
    let err = validate_whole_filter(&with_import).expect_err("must reject Import outside fence");
    assert!(matches!(
        err,
        SafetyViolation::ForbiddenKeyword { keyword, .. } if keyword == "Import"
    ));

    // Hostile path-traversal / drive-letter / UNC sound paths outside fence -> REJECT
    for bad_sound in [
        "CustomAlertSound \"..\\evil.wav\" 300",
        "CustomAlertSoundOptional \"sub/evil.wav\" 200",
        "CustomAlertSound \"C:\\evil.wav\" 200",
        "CustomAlertSound \"\\\\server\\share\\evil.wav\" 200",
    ] {
        let hostile = format!("{}\nShow\n    {bad_sound}\n", compiled.content);
        let err = validate_whole_filter(&hostile).expect_err("must reject non-basename sound path");
        assert!(
            matches!(err, SafetyViolation::InvalidSoundPath { .. }),
            "expected InvalidSoundPath for {bad_sound}, got {err:?}"
        );
    }

    // Fence tamper: removing `Identified False` (D2) -> REJECT
    let missing_id = compiled.content.replacen("    Identified False\n", "", 1);
    assert_eq!(
        validate_override_fence(&missing_id),
        Err(SafetyViolation::MissingRequiredGate {
            block_index: 1,
            gate: "Identified False"
        })
    );

    // Fence tamper: raising Sceptres/Foci ItemLevel to 79 (D1) -> REJECT
    let raised_focus_ilvl =
        compiled
            .content
            .replacen("    ItemLevel <= 78\n", "    ItemLevel <= 79\n", 1);
    assert!(matches!(
        validate_override_fence(&raised_focus_ilvl),
        Err(SafetyViolation::InvalidGateValue { block_index: 3, .. })
    ));

    // Fence tamper: `Hide` or `Continue` inside fence -> REJECT
    let with_hide = compiled.content.replacen(
        OVERRIDE_FENCE_END,
        "Hide\n    Rarity Normal\n# END NEM-POE2-COMPANION",
        1,
    );
    assert!(matches!(
        validate_override_fence(&with_hide),
        Err(SafetyViolation::ForbiddenKeyword { keyword, .. }) if keyword == "Hide"
    ));

    // Oversized filter (> 4 MiB) -> REJECT
    let oversized = "#".repeat(MAX_FILTER_BYTES + 1);
    assert!(matches!(
        validate_whole_filter(&oversized),
        Err(SafetyViolation::SizeLimitExceeded { .. })
    ));
}

#[test]
fn extensionless_base_filter_import_succeeds_in_tempdir() {
    let dir = TempDir::new().expect("tempdir");
    let online_dir = dir.path().join("OnlineFilters");
    fs::create_dir_all(&online_dir).expect("mkdir");
    // Extensionless OnlineFilters\LNvjELiB-style path (D4) with UTF-8 BOM
    let base_path = online_dir.join("LNvjELiB");
    fs::write(&base_path, format!("\u{feff}{NEVERSINK_SHAPED_FIXTURE}")).expect("write base");

    let loaded = load_base_filter(&base_path).expect("load extensionless base filter");
    assert!(!loaded.starts_with('\u{feff}'));
    let compiled = compile_filter(&loaded, &FilterProfile::default_coop())
        .expect("compile from extensionless");
    assert_eq!(compiled.active_rule_count, 3);
}

#[test]
fn writer_enforces_ownership_unmanaged_refusal_backups_and_digests() {
    assert!(is_owned_filter_filename("Nem-CoOp-NeverSink.filter"));
    assert!(!is_owned_filter_filename("NeverSink.filter"));
    assert!(!is_owned_filter_filename("../Nem-CoOp.filter"));
    assert!(!is_owned_filter_filename("LNvjELiB"));

    assert!(is_owned_sound_filename("nem_coop_slot1_dagger.wav"));
    assert!(is_owned_sound_filename("nem_coop_slot2_ranged.mp3"));
    assert!(!is_owned_sound_filename("evil.wav"));
    assert!(!is_owned_sound_filename("../nem_evil.wav"));
    assert!(!is_owned_sound_filename("nem_evil.exe"));

    let dir = TempDir::new().expect("tempdir");
    let mut profile = FilterProfile::default_coop();
    profile.sound_mode = SoundMode::ChimesPlusWav;
    profile.sound_attachments = vec![SoundAttachment::new(
        "nem_coop_slot1_dagger.wav",
        b"RIFF-fake-wav-v1".to_vec(),
    )];
    let compiled = compile_with_builtin_baseline(&profile).expect("compile");
    let bundle = compiled.to_bundle();

    // 1. Unowned filter filename rejected
    let mut bad_name = bundle.clone();
    bad_name.filename = "Personal.filter".to_owned();
    assert!(matches!(
        write_filter_bundle(dir.path(), &bad_name),
        Err(FilterIoError::UnownedFilterFilename(_))
    ));

    // 2. Unowned sound filename rejected
    let mut bad_sound = bundle.clone();
    bad_sound.attachments[0].filename = "other.wav".to_owned();
    assert!(matches!(
        write_filter_bundle(dir.path(), &bad_sound),
        Err(FilterIoError::UnownedSoundFilename(_))
    ));

    // 3. Digest mismatch rejected (both filter and attachment)
    let mut bad_digest = bundle.clone();
    bad_digest.sha256_hex = "0".repeat(64);
    assert!(matches!(
        write_filter_bundle(dir.path(), &bad_digest),
        Err(FilterIoError::DigestMismatch { .. })
    ));
    assert!(matches!(
        validate_filter_bundle(&bad_digest),
        Err(SafetyViolation::DigestMismatch { .. })
    ));

    let mut bad_att_digest = bundle.clone();
    bad_att_digest.attachments[0].sha256_hex = "f".repeat(64);
    assert!(matches!(
        write_filter_bundle(dir.path(), &bad_att_digest),
        Err(FilterIoError::DigestMismatch { .. })
    ));

    // 4. Unmanaged existing `.filter` lacking `# BEGIN NEM-POE2-COMPANION` refused!
    let target = dir.path().join(&bundle.filename);
    fs::write(
        &target,
        "# User's hand-edited filter\nShow\n    SetFontSize 36\n",
    )
    .expect("seed");
    assert!(matches!(
        write_filter_bundle(dir.path(), &bundle),
        Err(FilterIoError::UnmanagedExistingFile { .. })
    ));
    // Verify unmanaged file was not modified
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("User's hand-edited filter")
    );
    fs::remove_file(&target).expect("clean");

    // 5. Fresh write succeeds with no `.bak` yet and zero leftover `.tmp.*` files
    let receipt1 = write_filter_bundle(dir.path(), &bundle).expect("first write");
    assert_eq!(receipt1.filter_path, target);
    assert!(receipt1.filter_backup_path.is_none());
    assert_eq!(receipt1.sound_paths.len(), 1);
    assert!(receipt1.sound_backup_paths.is_empty());
    assert_eq!(fs::read_to_string(&target).unwrap(), bundle.content);
    assert_eq!(
        fs::read(dir.path().join("nem_coop_slot1_dagger.wav")).unwrap(),
        b"RIFF-fake-wav-v1"
    );

    // 6. Second write over existing managed file creates `.bak` backups before atomic rename
    let mut profile_v2 = FilterProfile::default_coop();
    profile_v2.tier = ProgressionTier::Acts4To6;
    profile_v2.sound_mode = SoundMode::ChimesPlusWav;
    profile_v2.sound_attachments = vec![SoundAttachment::new(
        "nem_coop_slot1_dagger.wav",
        b"RIFF-fake-wav-v2".to_vec(),
    )];
    let bundle_v2 = compile_with_builtin_baseline(&profile_v2)
        .expect("compile v2")
        .into_bundle();
    let receipt2 = write_filter_bundle(dir.path(), &bundle_v2).expect("second write");
    let filter_bak = receipt2
        .filter_backup_path
        .expect("filter .bak must be created");
    assert_eq!(fs::read_to_string(&filter_bak).unwrap(), bundle.content);
    assert_eq!(fs::read_to_string(&target).unwrap(), bundle_v2.content);
    assert_eq!(receipt2.sound_backup_paths.len(), 1);
    assert_eq!(
        fs::read(&receipt2.sound_backup_paths[0]).unwrap(),
        b"RIFF-fake-wav-v1"
    );
    assert_eq!(
        fs::read(dir.path().join("nem_coop_slot1_dagger.wav")).unwrap(),
        b"RIFF-fake-wav-v2"
    );

    // Verify no leftover `.tmp.*` files exist in TempDir
    for entry in fs::read_dir(dir.path()).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".tmp."), "leftover temp file found: {name}");
    }

    // Bonus: verify FilterBundle containing hostile `Import` outside fence is rejected by writer
    let mut hostile_bundle = bundle_v2.clone();
    hostile_bundle
        .content
        .push_str("\nImport \"evil.filter\"\n");
    hostile_bundle.sha256_hex = sha256_hex(hostile_bundle.content.as_bytes());
    assert!(matches!(
        write_filter_bundle(dir.path(), &hostile_bundle),
        Err(FilterIoError::SafetyViolation(
            SafetyViolation::ForbiddenKeyword { .. }
        ))
    ));
}

#[test]
fn builtin_baseline_validates_cleanly_standalone() {
    validate_whole_filter(BUILTIN_BASELINE_FILTER).expect("builtin baseline must validate cleanly");
}

#[test]
fn bundled_wav_attachments_produce_valid_riff_pcm16_and_write_cleanly() {
    use nem_poe2_filter::{
        COOP_SLOT1_WAV, COOP_SLOT2_WAV, SOLO_BOW_WAV, bundled_wav_attachments,
        load_custom_sound_attachment,
    };

    let coop_wavs = bundled_wav_attachments(FilterMode::CoOp);
    assert_eq!(coop_wavs.len(), 2);
    assert_eq!(coop_wavs[0].filename, COOP_SLOT1_WAV);
    assert_eq!(coop_wavs[1].filename, COOP_SLOT2_WAV);
    for att in &coop_wavs {
        assert!(att.bytes.len() > 44);
        assert_eq!(&att.bytes[0..4], b"RIFF");
        assert_eq!(&att.bytes[8..12], b"WAVE");
        assert_eq!(&att.bytes[12..16], b"fmt ");
        assert_eq!(&att.bytes[36..40], b"data");
        assert_eq!(att.sha256_hex, sha256_hex(&att.bytes));
    }

    let solo_wavs = bundled_wav_attachments(FilterMode::Solo);
    assert_eq!(solo_wavs.len(), 1);
    assert_eq!(solo_wavs[0].filename, SOLO_BOW_WAV);

    let dir = TempDir::new().expect("tempdir");
    let custom_src = dir.path().join("my_custom_alert.wav");
    fs::write(&custom_src, &coop_wavs[0].bytes).expect("write custom wav");
    let loaded = load_custom_sound_attachment(COOP_SLOT1_WAV, &custom_src)
        .expect("load custom wav into owned slot");
    assert_eq!(loaded.filename, COOP_SLOT1_WAV);
    assert_eq!(loaded.bytes, coop_wavs[0].bytes);

    let mut profile = FilterProfile::default_coop();
    profile.sound_mode = SoundMode::ChimesPlusWav;
    profile.sound_attachments = coop_wavs;
    let bundle = compile_with_builtin_baseline(&profile)
        .expect("compile with bundled wavs")
        .into_bundle();
    validate_filter_bundle(&bundle).expect("validate bundle with bundled wavs");

    let out_dir = TempDir::new().expect("out dir");
    let receipt = write_filter_bundle(out_dir.path(), &bundle).expect("write wav bundle");
    assert_eq!(receipt.sound_paths.len(), 2);
    assert!(out_dir.path().join(COOP_SLOT1_WAV).is_file());
    assert!(out_dir.path().join(COOP_SLOT2_WAV).is_file());
}

#[test]
fn compiled_filters_and_wav_names_contain_zero_personal_names() {
    use nem_poe2_filter::{COOP_SLOT1_WAV, COOP_SLOT2_WAV, SOLO_BOW_WAV, bundled_wav_attachments};

    let p1_needle = concat!("da", "vid");
    let p2_needle = concat!("d", "j");

    for mode in [FilterMode::CoOp, FilterMode::Solo] {
        let mut profile = FilterProfile {
            mode,
            tier: ProgressionTier::Acts1To3,
            sound_mode: SoundMode::ChimesPlusWav,
            output_filename: None,
            sound_attachments: bundled_wav_attachments(mode),
        };
        let compiled = compile_with_builtin_baseline(&profile).expect("compile");
        let lower = compiled.content.to_ascii_lowercase();
        assert!(
            !lower.contains(p1_needle),
            "compiled {mode:?} filter must not contain personal Slot 1 name"
        );
        assert!(
            !lower.contains(p2_needle),
            "compiled {mode:?} filter must not contain personal Slot 2 name"
        );
        for att in &compiled.wav_attachments {
            let fname = att.filename.to_ascii_lowercase();
            assert!(!fname.contains(p1_needle));
            assert!(!fname.contains(p2_needle));
        }
        profile.sound_mode = SoundMode::ChimesOnly;
        let chimes = compile_with_builtin_baseline(&profile).expect("compile chimes");
        assert!(!chimes.content.to_ascii_lowercase().contains(p1_needle));
        assert!(!chimes.content.to_ascii_lowercase().contains(p2_needle));
    }

    assert_eq!(COOP_SLOT1_WAV, "nem_coop_slot1_dagger.wav");
    assert_eq!(COOP_SLOT2_WAV, "nem_coop_slot2_ranged.wav");
    assert_eq!(SOLO_BOW_WAV, "nem_solo_bow.wav");
}

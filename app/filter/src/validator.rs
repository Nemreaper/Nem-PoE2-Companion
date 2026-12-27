//! Two-tier loot filter validator (`P2-F3`, `D1`, `D2`, `D5`):
//! 1. `validate_override_fence`: strict invariants inside `# BEGIN NEM-POE2-COMPANION` .. `# END NEM-POE2-COMPANION`.
//! 2. `validate_whole_filter`: mandatory whole-file validation on every compiled
//!    filter and every LAN-received `FilterBundle`.

use std::sync::OnceLock;

use regex::Regex;

use crate::compiler::{extract_quoted_strings, strip_inline_comment};
use crate::writer::is_owned_sound_filename;
use crate::{
    CompiledFilter, FilterBundle, MAX_BUNDLE_ATTACHMENTS, MAX_FILTER_BYTES, OVERRIDE_FENCE_BEGIN,
    OVERRIDE_FENCE_END, SafetyViolation, sha256_hex,
};

/// All 12 official PoE 2 `MinimapIcon` shapes (`P2-F3` + `D5`).
const OFFICIAL_MINIMAP_SHAPES: &[&str] = &[
    "Circle",
    "Cross",
    "Diamond",
    "Hexagon",
    "Kite",
    "Moon",
    "Pentagon",
    "Raindrop",
    "Square",
    "Star",
    "Triangle",
    "UpsideDownHouse",
];

/// Official PoE 2 `PlayEffect` / `MinimapIcon` colors.
const OFFICIAL_COLORS: &[&str] = &[
    "Blue", "Brown", "Cyan", "Green", "Grey", "Orange", "Pink", "Purple", "Red", "White", "Yellow",
];

/// Full official PoE 2 `1.0` keyword allowlist (including all 37 live NeverSink
/// `1.0.0a` keywords, `AlwaysShow`, `BaseArmour`, `BaseEvasion`, `BaseEnergyShield`,
/// `DropLevel`, `CustomAlertSound`, `CustomAlertSoundOptional`, etc.).
///
/// Explicitly excludes `Import` (which is rejected everywhere).
const OFFICIAL_POE2_KEYWORDS: &[&str] = &[
    // Block headers
    "Show",
    "Hide",
    "Minimal",
    // Conditions
    "AlwaysShow",
    "AnyEnchantment",
    "AreaLevel",
    "BaseArmour",
    "BaseDefencePercentile",
    "BaseEnergyShield",
    "BaseEvasion",
    "BaseType",
    "BaseWard",
    "Class",
    "Corrupted",
    "CorruptedMods",
    "DropLevel",
    "EnchantmentPassiveNode",
    "EnchantmentPassiveNum",
    "FracturedItem",
    "GemLevel",
    "HasEnchantment",
    "HasExplicitMod",
    "HasImplicitMod",
    "HasInfluence",
    "HasVaalUniqueMod",
    "Height",
    "Identified",
    "IsVaalUnique",
    "ItemLevel",
    "LinkedSockets",
    "Mirrored",
    "Quality",
    "Rarity",
    "Replica",
    "Scourged",
    "SocketGroup",
    "Sockets",
    "StackSize",
    "SynthesisedItem",
    "TransfiguredGem",
    "TwiceCorrupted",
    "UnidentifiedItemTier",
    "WaystoneTier",
    "Width",
    // Actions
    "Continue",
    "CustomAlertSound",
    "CustomAlertSoundOptional",
    "DisableDropSound",
    "DisableDropSoundIfAlertSound",
    "EnableDropSound",
    "EnableDropSoundIfAlertSound",
    "MinimapIcon",
    "PlayAlertSound",
    "PlayAlertSoundPositional",
    "PlayEffect",
    "SetBackgroundColor",
    "SetBorderColor",
    "SetFontSize",
    "SetTextColor",
];

fn general_basename_sound_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_.-]*\.(wav|mp3)$").expect("valid sound basename regex")
    })
}

/// Validates a sound file path token for whole-file validation (basename-only,
/// rejecting `..`, `/`, `\`, `:`, drive letters, and UNC paths).
fn validate_basename_sound_path(
    line: usize,
    raw_path: &str,
    require_nem_prefix: bool,
) -> Result<(), SafetyViolation> {
    if raw_path.eq_ignore_ascii_case("None") {
        return Ok(());
    }
    if raw_path.contains("..")
        || raw_path.contains('/')
        || raw_path.contains('\\')
        || raw_path.contains(':')
    {
        return Err(SafetyViolation::InvalidSoundPath {
            line,
            path: raw_path.to_owned(),
            detail: "path traversal, separators, or drive letters are forbidden".to_owned(),
        });
    }
    if require_nem_prefix {
        if !is_owned_sound_filename(raw_path) {
            return Err(SafetyViolation::InvalidSoundPath {
                line,
                path: raw_path.to_owned(),
                detail: "override fence audio must match ^nem_[A-Za-z0-9_-]+\\.(wav|mp3)$"
                    .to_owned(),
            });
        }
    } else if !general_basename_sound_regex().is_match(raw_path) {
        return Err(SafetyViolation::InvalidSoundPath {
            line,
            path: raw_path.to_owned(),
            detail: "sound path must be a plain .wav or .mp3 basename".to_owned(),
        });
    }
    Ok(())
}

/// Tier 1 validator: strictly checks all rules inside `# BEGIN NEM-POE2-COMPANION`
/// .. `# END NEM-POE2-COMPANION` (`P2-F1`, `P2-F3`, `D1`, `D2`).
pub fn validate_override_fence(content: &str) -> Result<(), SafetyViolation> {
    if content.len() > MAX_FILTER_BYTES {
        return Err(SafetyViolation::SizeLimitExceeded {
            actual: content.len(),
            max: MAX_FILTER_BYTES,
        });
    }

    let normalized = content.strip_prefix('\u{feff}').unwrap_or(content);
    let lines: Vec<&str> = normalized.lines().collect();

    let begin_positions: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| (l.trim() == OVERRIDE_FENCE_BEGIN).then_some(i))
        .collect();
    let end_positions: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| (l.trim() == OVERRIDE_FENCE_END).then_some(i))
        .collect();

    if begin_positions.len() != 1
        || end_positions.len() != 1
        || begin_positions[0] >= end_positions[0]
    {
        return Err(SafetyViolation::MissingOverrideFence);
    }

    let start = begin_positions[0] + 1;
    let end = end_positions[0];

    #[derive(Default)]
    struct FenceBlock {
        has_rarity_gate: bool,
        has_identified_false: bool,
        has_vaal_unique_false: bool,
        has_corrupted_false: bool,
        has_twice_corrupted_false: bool,
        has_mirrored_false: bool,
        quality_max: Option<u32>,
        unid_tier_max: Option<u32>,
        item_level_max: Option<u32>,
        area_level_max: Option<u32>,
        has_basetype_exclusion: bool,
        classes: Vec<String>,
        sockets_cap: Option<u32>,
    }

    let mut blocks: Vec<FenceBlock> = Vec::new();
    let mut current: Option<FenceBlock> = None;

    for (offset, raw_line) in lines[start..end].iter().enumerate() {
        let line_no = start + offset + 1;
        let code = strip_inline_comment(raw_line).trim();
        if code.is_empty() {
            continue;
        }
        let mut parts = code.split_whitespace();
        let keyword = parts.next().unwrap_or("");
        let rest = code[keyword.len()..].trim();

        match keyword {
            "Hide" | "Import" | "Continue" | "Minimal" => {
                return Err(SafetyViolation::ForbiddenKeyword {
                    line: line_no,
                    keyword: keyword.to_owned(),
                });
            }
            "Show" => {
                if let Some(prev) = current.take() {
                    blocks.push(prev);
                }
                current = Some(FenceBlock::default());
                continue;
            }
            _ => {}
        }

        if !OFFICIAL_POE2_KEYWORDS.contains(&keyword) {
            return Err(SafetyViolation::UnknownKeyword {
                line: line_no,
                keyword: keyword.to_owned(),
            });
        }

        let Some(block) = current.as_mut() else {
            return Err(SafetyViolation::InvalidDirective {
                line: line_no,
                keyword: keyword.to_owned(),
                detail: "directive appears before any Show block inside override fence".to_owned(),
            });
        };

        validate_directive_syntax(line_no, keyword, rest, true)?;

        match keyword {
            "Rarity" => {
                if rest == "<= Rare"
                    || rest == "< Unique"
                    || rest == "== Normal"
                    || rest == "== Magic"
                    || rest == "== Rare"
                {
                    block.has_rarity_gate = true;
                }
            }
            "Identified" => {
                if rest == "False" {
                    block.has_identified_false = true;
                }
            }
            "IsVaalUnique" => {
                if rest == "False" {
                    block.has_vaal_unique_false = true;
                }
            }
            "Corrupted" => {
                if rest == "False" {
                    block.has_corrupted_false = true;
                }
            }
            "TwiceCorrupted" => {
                if rest == "False" {
                    block.has_twice_corrupted_false = true;
                }
            }
            "Mirrored" => {
                if rest == "False" {
                    block.has_mirrored_false = true;
                }
            }
            "Quality" => {
                if let Some(val) = parse_upper_bound(rest) {
                    block.quality_max = Some(val);
                }
            }
            "UnidentifiedItemTier" => {
                if let Some(val) = parse_upper_bound(rest) {
                    block.unid_tier_max = Some(val);
                }
            }
            "ItemLevel" => {
                if let Some(val) = parse_upper_bound(rest) {
                    block.item_level_max = Some(val);
                }
            }
            "AreaLevel" => {
                if let Some(val) = parse_upper_bound(rest) {
                    block.area_level_max = Some(val);
                }
            }
            "BaseType" => {
                if rest.starts_with("!=") && !extract_quoted_strings(rest).is_empty() {
                    block.has_basetype_exclusion = true;
                }
            }
            "Class" => {
                block.classes = extract_quoted_strings(rest);
            }
            "Sockets" => {
                if let Some(val) = parse_upper_bound(rest) {
                    block.sockets_cap = Some(val);
                }
            }
            _ => {}
        }
    }

    if let Some(last) = current.take() {
        blocks.push(last);
    }

    if blocks.is_empty() {
        return Err(SafetyViolation::EmptyOverrideFence);
    }

    for (idx, block) in blocks.iter().enumerate() {
        let block_index = idx + 1;
        if !block.has_rarity_gate {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "Rarity <= Rare",
            });
        }
        if !block.has_identified_false {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "Identified False",
            });
        }
        if !block.has_vaal_unique_false {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "IsVaalUnique False",
            });
        }
        if !block.has_corrupted_false {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "Corrupted False",
            });
        }
        if !block.has_twice_corrupted_false {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "TwiceCorrupted False",
            });
        }
        if !block.has_mirrored_false {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "Mirrored False",
            });
        }
        match block.quality_max {
            Some(q) if q <= 20 => {}
            Some(q) => {
                return Err(SafetyViolation::InvalidGateValue {
                    block_index,
                    detail: format!("Quality upper bound {q} exceeds 20"),
                });
            }
            None => {
                return Err(SafetyViolation::MissingRequiredGate {
                    block_index,
                    gate: "Quality <= 20",
                });
            }
        }
        match block.unid_tier_max {
            Some(t) if t <= 1 => {}
            Some(t) => {
                return Err(SafetyViolation::InvalidGateValue {
                    block_index,
                    detail: format!("UnidentifiedItemTier upper bound {t} exceeds 1"),
                });
            }
            None => {
                return Err(SafetyViolation::MissingRequiredGate {
                    block_index,
                    gate: "UnidentifiedItemTier <= 1",
                });
            }
        }
        if !block.has_basetype_exclusion {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "BaseType != <chancing bases>",
            });
        }
        if block.classes.is_empty() {
            return Err(SafetyViolation::MissingRequiredGate {
                block_index,
                gate: "Class",
            });
        }

        let is_sceptre_or_focus = block.classes.iter().any(|c| c == "Sceptres" || c == "Foci");
        let max_allowed_ilvl = if is_sceptre_or_focus { 78 } else { 80 };
        match block.item_level_max {
            Some(ilvl) if ilvl <= max_allowed_ilvl => {}
            Some(ilvl) => {
                return Err(SafetyViolation::InvalidGateValue {
                    block_index,
                    detail: format!(
                        "ItemLevel upper bound {ilvl} exceeds {max_allowed_ilvl} for {:?}",
                        block.classes
                    ),
                });
            }
            None => {
                return Err(SafetyViolation::MissingRequiredGate {
                    block_index,
                    gate: if is_sceptre_or_focus {
                        "ItemLevel <= 78"
                    } else {
                        "ItemLevel <= 80"
                    },
                });
            }
        }

        let max_allowed_sockets = max_sockets_for_classes(&block.classes);
        match block.sockets_cap {
            Some(s) if s <= max_allowed_sockets => {}
            Some(s) => {
                return Err(SafetyViolation::InvalidGateValue {
                    block_index,
                    detail: format!(
                        "Sockets upper bound {s} exceeds {max_allowed_sockets} for {:?}",
                        block.classes
                    ),
                });
            }
            None => {
                return Err(SafetyViolation::MissingRequiredGate {
                    block_index,
                    gate: "Sockets cap",
                });
            }
        }

        match block.area_level_max {
            Some(alvl) if (1..=82).contains(&alvl) => {}
            Some(alvl) => {
                return Err(SafetyViolation::InvalidGateValue {
                    block_index,
                    detail: format!("AreaLevel upper bound {alvl} out of 1..=82"),
                });
            }
            None => {
                return Err(SafetyViolation::MissingRequiredGate {
                    block_index,
                    gate: "AreaLevel <= 82",
                });
            }
        }
    }

    Ok(())
}

fn max_sockets_for_classes(classes: &[String]) -> u32 {
    let mut cap = 2u32;
    for cls in classes {
        let cls_cap = match cls.as_str() {
            "Quivers" => 0,
            "Daggers" | "Sceptres" | "Foci" => 1,
            "Bows" | "Crossbows" => 2,
            _ => 1,
        };
        cap = cap.min(cls_cap);
    }
    cap
}

/// Parses an inclusive upper bound from `<= N`, `== N`, or `< N`.
fn parse_upper_bound(rest: &str) -> Option<u32> {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    match tokens.as_slice() {
        ["<=", n] | ["==", n] | ["=", n] => n.parse::<u32>().ok(),
        ["<", n] => n.parse::<u32>().ok().and_then(|v| v.checked_sub(1)),
        [n] => n.parse::<u32>().ok(),
        _ => None,
    }
}

/// Tier 2 validator: mandatory whole-file safety check on EVERY compiled filter
/// AND EVERY LAN-received `FilterBundle` (`P2-F3`, `D5`).
///
/// Enforces:
/// - Size cap `<= 4 MiB`
/// - Zero `Import` directives anywhere in the file
/// - Full official PoE 2 keyword allowlist (all 37 live NeverSink keywords + official PoE 2 actions/conditions)
/// - `PlayEffect <Color> [Temp]` and `PlayEffect None`
/// - All 12 official `MinimapIcon` shapes (`Circle`, `Cross`, `Diamond`, `Hexagon`, `Kite`, `Moon`, `Pentagon`, `Raindrop`, `Square`, `Star`, `Triangle`, `UpsideDownHouse`)
/// - Basename-only sound paths everywhere (rejecting `..`, `/`, `\`, `:`)
pub fn validate_whole_filter(content: &str) -> Result<(), SafetyViolation> {
    if content.len() > MAX_FILTER_BYTES {
        return Err(SafetyViolation::SizeLimitExceeded {
            actual: content.len(),
            max: MAX_FILTER_BYTES,
        });
    }

    let normalized = content.strip_prefix('\u{feff}').unwrap_or(content);
    for (idx, raw_line) in normalized.lines().enumerate() {
        let line_no = idx + 1;
        let code = strip_inline_comment(raw_line).trim();
        if code.is_empty() {
            continue;
        }
        let keyword = code.split_whitespace().next().unwrap_or("");
        let rest = code[keyword.len()..].trim();

        if keyword.eq_ignore_ascii_case("Import") {
            return Err(SafetyViolation::ForbiddenKeyword {
                line: line_no,
                keyword: keyword.to_owned(),
            });
        }

        if !OFFICIAL_POE2_KEYWORDS.contains(&keyword) {
            return Err(SafetyViolation::UnknownKeyword {
                line: line_no,
                keyword: keyword.to_owned(),
            });
        }

        validate_directive_syntax(line_no, keyword, rest, false)?;
    }

    Ok(())
}

fn validate_directive_syntax(
    line: usize,
    keyword: &str,
    rest: &str,
    in_fence: bool,
) -> Result<(), SafetyViolation> {
    match keyword {
        "SetFontSize" => {
            let size: u32 = rest
                .parse()
                .map_err(|_| SafetyViolation::InvalidDirective {
                    line,
                    keyword: keyword.to_owned(),
                    detail: format!("expected integer font size, got '{rest}'"),
                })?;
            if !(18..=45).contains(&size) {
                return Err(SafetyViolation::InvalidDirective {
                    line,
                    keyword: keyword.to_owned(),
                    detail: format!("font size {size} outside 18..=45"),
                });
            }
        }
        "SetTextColor" | "SetBorderColor" | "SetBackgroundColor" => {
            let nums: Vec<&str> = rest.split_whitespace().collect();
            if nums.len() != 3 && nums.len() != 4 {
                return Err(SafetyViolation::InvalidDirective {
                    line,
                    keyword: keyword.to_owned(),
                    detail: format!("expected 3 or 4 RGBA channels, got {}", nums.len()),
                });
            }
            for token in nums {
                let channel: u32 =
                    token
                        .parse()
                        .map_err(|_| SafetyViolation::InvalidDirective {
                            line,
                            keyword: keyword.to_owned(),
                            detail: format!("invalid RGBA channel '{token}'"),
                        })?;
                if channel > 255 {
                    return Err(SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("RGBA channel {channel} exceeds 255"),
                    });
                }
            }
        }
        "PlayAlertSound" | "PlayAlertSoundPositional" => {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            if tokens.is_empty() || tokens.len() > 2 {
                return Err(SafetyViolation::InvalidDirective {
                    line,
                    keyword: keyword.to_owned(),
                    detail: format!("expected '<id> [volume]', got '{rest}'"),
                });
            }
            let id_tok = tokens[0];
            if id_tok != "None" {
                let valid_shaper = !in_fence
                    && matches!(
                        id_tok,
                        "ShAlchemy"
                            | "ShBlessed"
                            | "ShChaos"
                            | "ShDivine"
                            | "ShExalted"
                            | "ShFusing"
                            | "ShGeneral"
                            | "ShMirror"
                            | "ShRegal"
                            | "ShVaal"
                    );
                if !valid_shaper {
                    let id: u32 =
                        id_tok
                            .parse()
                            .map_err(|_| SafetyViolation::InvalidDirective {
                                line,
                                keyword: keyword.to_owned(),
                                detail: format!("invalid sound id '{id_tok}'"),
                            })?;
                    if !(1..=16).contains(&id) {
                        return Err(SafetyViolation::InvalidDirective {
                            line,
                            keyword: keyword.to_owned(),
                            detail: format!("sound id {id} outside 1..=16"),
                        });
                    }
                }
            }
            if let Some(vol_tok) = tokens.get(1) {
                let vol: u32 = vol_tok
                    .parse()
                    .map_err(|_| SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("invalid volume '{vol_tok}'"),
                    })?;
                if vol > 300 {
                    return Err(SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("volume {vol} exceeds 300"),
                    });
                }
            }
        }
        "PlayEffect" => {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            match tokens.as_slice() {
                ["None"] => {}
                [color] if OFFICIAL_COLORS.contains(color) => {}
                [color, "Temp"] if OFFICIAL_COLORS.contains(color) => {}
                _ => {
                    return Err(SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("invalid PlayEffect arguments '{rest}'"),
                    });
                }
            }
        }
        "MinimapIcon" => {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            match tokens.as_slice() {
                ["-1"] => {}
                [size, color, shape]
                    if matches!(*size, "0" | "1" | "2")
                        && OFFICIAL_COLORS.contains(color)
                        && OFFICIAL_MINIMAP_SHAPES.contains(shape) => {}
                _ => {
                    return Err(SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("invalid MinimapIcon arguments '{rest}'"),
                    });
                }
            }
        }
        "CustomAlertSound" | "CustomAlertSoundOptional" => {
            let (sound_path, trailing) = parse_sound_arg_and_volume(line, keyword, rest)?;
            validate_basename_sound_path(line, &sound_path, in_fence)?;
            if let Some(vol_tok) = trailing {
                let vol: u32 = vol_tok
                    .parse()
                    .map_err(|_| SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("invalid volume '{vol_tok}'"),
                    })?;
                if vol > 300 {
                    return Err(SafetyViolation::InvalidDirective {
                        line,
                        keyword: keyword.to_owned(),
                        detail: format!("volume {vol} exceeds 300"),
                    });
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_sound_arg_and_volume<'a>(
    line: usize,
    keyword: &str,
    rest: &'a str,
) -> Result<(String, Option<&'a str>), SafetyViolation> {
    if let Some(after_open) = rest.strip_prefix('"') {
        let Some(close_idx) = after_open.find('"') else {
            return Err(SafetyViolation::InvalidDirective {
                line,
                keyword: keyword.to_owned(),
                detail: "unterminated quoted sound path".to_owned(),
            });
        };
        let path = after_open[..close_idx].to_owned();
        let tail = after_open[close_idx + 1..].trim();
        let vol = if tail.is_empty() {
            None
        } else {
            let tokens: Vec<&str> = tail.split_whitespace().collect();
            if tokens.len() > 1 {
                return Err(SafetyViolation::InvalidDirective {
                    line,
                    keyword: keyword.to_owned(),
                    detail: format!("unexpected extra arguments '{tail}'"),
                });
            }
            Some(tokens[0])
        };
        Ok((path, vol))
    } else {
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        if tokens.is_empty() || tokens.len() > 2 {
            return Err(SafetyViolation::InvalidDirective {
                line,
                keyword: keyword.to_owned(),
                detail: format!("expected '<sound_path> [volume]', got '{rest}'"),
            });
        }
        Ok((tokens[0].to_owned(), tokens.get(1).copied()))
    }
}

/// Runs both tiers plus digest verification on a `CompiledFilter`.
pub fn validate_compiled_filter(compiled: &CompiledFilter) -> Result<(), SafetyViolation> {
    let actual = sha256_hex(compiled.content.as_bytes());
    if !actual.eq_ignore_ascii_case(&compiled.sha256_hex) {
        return Err(SafetyViolation::DigestMismatch {
            target: compiled.filename.clone(),
            expected: compiled.sha256_hex.clone(),
            actual,
        });
    }
    validate_override_fence(&compiled.content)?;
    validate_whole_filter(&compiled.content)?;
    Ok(())
}

/// Runs both tiers, size/count bounds, attachment filename checks, and SHA-256
/// verification on a `FilterBundle` (used on every LAN-received bundle).
pub fn validate_filter_bundle(bundle: &FilterBundle) -> Result<(), SafetyViolation> {
    if bundle.attachments.len() > MAX_BUNDLE_ATTACHMENTS {
        return Err(SafetyViolation::TooManyAttachments {
            actual: bundle.attachments.len(),
            max: MAX_BUNDLE_ATTACHMENTS,
        });
    }
    let actual_filter_hash = sha256_hex(bundle.content.as_bytes());
    if !actual_filter_hash.eq_ignore_ascii_case(&bundle.sha256_hex) {
        return Err(SafetyViolation::DigestMismatch {
            target: bundle.filename.clone(),
            expected: bundle.sha256_hex.clone(),
            actual: actual_filter_hash,
        });
    }
    for att in &bundle.attachments {
        if !is_owned_sound_filename(&att.filename) {
            return Err(SafetyViolation::InvalidAttachmentFilename(
                att.filename.clone(),
            ));
        }
        let actual_att_hash = sha256_hex(&att.bytes);
        if !actual_att_hash.eq_ignore_ascii_case(&att.sha256_hex) {
            return Err(SafetyViolation::DigestMismatch {
                target: att.filename.clone(),
                expected: att.sha256_hex.clone(),
                actual: actual_att_hash,
            });
        }
    }
    validate_override_fence(&bundle.content)?;
    validate_whole_filter(&bundle.content)?;
    Ok(())
}

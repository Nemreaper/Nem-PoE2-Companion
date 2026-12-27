//! NeverSink `[[0100]]` safe merger and class-split override block compiler.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::baseline::{BUILTIN_BASELINE_FILTER, DEFAULT_CHANCING_BASES};
use crate::validator::{validate_override_fence, validate_whole_filter};
use crate::writer::is_owned_filter_filename;
use crate::{
    CompiledFilter, EffectiveTierBucket, FilterError, FilterMode, FilterProfile,
    OVERRIDE_FENCE_BEGIN, OVERRIDE_FENCE_END, ProgressionTier, SoundMode, sha256_hex,
};

/// Resolves a `ProgressionTier` into one of the three fixed `AreaLevel` tier buckets.
///
/// `ProgressionTier::Auto` maps:
/// - `1..=40` (and `0`) -> `Acts1To3` (`AreaLevel <= 40`)
/// - `41..=64` -> `Acts4To6` (`AreaLevel <= 64`)
/// - `65+` -> `EarlyMaps` (`AreaLevel <= 82`)
#[must_use]
pub const fn resolve_tier_bucket(tier: ProgressionTier) -> EffectiveTierBucket {
    match tier {
        ProgressionTier::Acts1To3 => EffectiveTierBucket::Acts1To3,
        ProgressionTier::Acts4To6 => EffectiveTierBucket::Acts4To6,
        ProgressionTier::EarlyMaps => EffectiveTierBucket::EarlyMaps,
        ProgressionTier::Auto { live_area_level } => match live_area_level {
            0..=40 => EffectiveTierBucket::Acts1To3,
            41..=64 => EffectiveTierBucket::Acts4To6,
            65..=u8::MAX => EffectiveTierBucket::EarlyMaps,
        },
    }
}

/// Extracts all quoted `BaseType` names from active `Show` blocks inside the
/// NeverSink `[0301]` chancing/crafting bases section.
#[must_use]
pub fn extract_0301_chancing_bases(base_filter: &str) -> Vec<String> {
    let mut bases = BTreeSet::new();
    let mut in_0301 = false;
    let mut in_show_block = false;

    for raw_line in base_filter.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('#') {
            if trimmed.contains("[0301]") {
                in_0301 = true;
                in_show_block = false;
            } else if in_0301 && (trimmed.contains("[[") || is_subsection_header(trimmed)) {
                in_0301 = false;
                in_show_block = false;
            }
            continue;
        }
        if !in_0301 || trimmed.is_empty() {
            continue;
        }

        let code = strip_inline_comment(trimmed).trim();
        if code.is_empty() {
            continue;
        }
        let first = code.split_whitespace().next().unwrap_or("");
        match first {
            "Show" => in_show_block = true,
            "Hide" | "Minimal" => in_show_block = false,
            "BaseType" if in_show_block => {
                for quoted in extract_quoted_strings(code) {
                    if !quoted.is_empty() {
                        bases.insert(quoted);
                    }
                }
            }
            _ => {}
        }
    }

    bases.into_iter().collect()
}

fn is_subsection_header(comment_line: &str) -> bool {
    let rest = comment_line.trim_start_matches('#').trim_start();
    if let Some(after_open) = rest.strip_prefix('[')
        && let Some((digits, _)) = after_open.split_once(']')
    {
        return digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) && digits != "0301";
    }
    false
}

pub(crate) fn strip_inline_comment(line: &str) -> &str {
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

pub(crate) fn extract_quoted_strings(s: &str) -> Vec<String> {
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

struct RuleSpec<'a> {
    comment: &'a str,
    classes: &'a [&'a str],
    sockets_condition: &'a str,
    max_item_level: u8,
    text_rgba: &'a str,
    border_rgba: &'a str,
    bg_rgba: &'a str,
    effect_color: &'a str,
    icon_color: &'a str,
    icon_shape: &'a str,
    alert_sound_id: u8,
    wav_filename: &'a str,
}

const COOP_RULES: &[RuleSpec<'static>] = &[
    RuleSpec {
        comment: "Co-Op: Slot 1 Daggers (Purple Diamond, Sockets <= 1, ilvl <= 80)",
        classes: &["Daggers"],
        sockets_condition: "Sockets <= 1",
        max_item_level: 80,
        text_rgba: "235 190 255 255",
        border_rgba: "192 107 255 255",
        bg_rgba: "35 12 52 240",
        effect_color: "Purple",
        icon_color: "Purple",
        icon_shape: "Diamond",
        alert_sound_id: 2,
        wav_filename: "nem_coop_slot1_dagger.wav",
    },
    RuleSpec {
        comment: "Co-Op: Slot 2 Crossbows (Cyan Triangle, Sockets <= 2, ilvl <= 80)",
        classes: &["Crossbows"],
        sockets_condition: "Sockets <= 2",
        max_item_level: 80,
        text_rgba: "180 248 255 255",
        border_rgba: "0 229 255 255",
        bg_rgba: "10 38 48 240",
        effect_color: "Cyan",
        icon_color: "Cyan",
        icon_shape: "Triangle",
        alert_sound_id: 4,
        wav_filename: "nem_coop_slot2_ranged.wav",
    },
    RuleSpec {
        comment: "Co-Op: Slot 2 Sceptres & Foci (Cyan Triangle, Sockets <= 1, ilvl <= 78 for Sacred Focus safety)",
        classes: &["Sceptres", "Foci"],
        sockets_condition: "Sockets <= 1",
        max_item_level: 78,
        text_rgba: "180 248 255 255",
        border_rgba: "0 229 255 255",
        bg_rgba: "10 38 48 240",
        effect_color: "Cyan",
        icon_color: "Cyan",
        icon_shape: "Triangle",
        alert_sound_id: 4,
        wav_filename: "nem_coop_slot2_ranged.wav",
    },
];

const SOLO_RULES: &[RuleSpec<'static>] = &[
    RuleSpec {
        comment: "Solo: Bow (Blue Star, Sockets <= 2, ilvl <= 80)",
        classes: &["Bows"],
        sockets_condition: "Sockets <= 2",
        max_item_level: 80,
        text_rgba: "185 220 255 255",
        border_rgba: "88 166 255 255",
        bg_rgba: "14 28 54 240",
        effect_color: "Blue",
        icon_color: "Blue",
        icon_shape: "Star",
        alert_sound_id: 3,
        wav_filename: "nem_solo_bow.wav",
    },
    RuleSpec {
        comment: "Solo: Quiver (Blue Star, Sockets == 0, ilvl <= 80)",
        classes: &["Quivers"],
        sockets_condition: "Sockets == 0",
        max_item_level: 80,
        text_rgba: "185 220 255 255",
        border_rgba: "88 166 255 255",
        bg_rgba: "14 28 54 240",
        effect_color: "Blue",
        icon_color: "Blue",
        icon_shape: "Star",
        alert_sound_id: 3,
        wav_filename: "nem_solo_bow.wav",
    },
];

fn render_override_fence(
    mode: FilterMode,
    bucket: EffectiveTierBucket,
    sound_mode: SoundMode,
    chancing_bases: &[String],
) -> (String, usize) {
    let rules = match mode {
        FilterMode::CoOp => COOP_RULES,
        FilterMode::Solo => SOLO_RULES,
    };

    let chancing_line = format_basetype_exclusion(chancing_bases);
    let mut out = String::new();
    let _ = writeln!(&mut out, "{OVERRIDE_FENCE_BEGIN}");
    let _ = writeln!(
        &mut out,
        "# Mode: {mode:?} | Tier: {} | Sound: {sound_mode:?}",
        bucket.label()
    );
    let _ = writeln!(
        &mut out,
        "# First-time setup: select this Nem-*.filter once in PoE 2 Options -> Game -> Item Filter."
    );

    for rule in rules {
        let _ = writeln!(&mut out);
        let _ = writeln!(&mut out, "# {}", rule.comment);
        let _ = writeln!(&mut out, "Show");
        let _ = writeln!(&mut out, "    AreaLevel <= {}", bucket.max_area_level());
        let _ = writeln!(&mut out, "    Rarity <= Rare");
        let _ = writeln!(&mut out, "    Identified False");
        let _ = writeln!(&mut out, "    IsVaalUnique False");
        let _ = writeln!(&mut out, "    Corrupted False");
        let _ = writeln!(&mut out, "    TwiceCorrupted False");
        let _ = writeln!(&mut out, "    Mirrored False");
        let _ = writeln!(&mut out, "    Quality <= 20");
        let _ = writeln!(&mut out, "    UnidentifiedItemTier <= 1");
        let _ = writeln!(&mut out, "    ItemLevel <= {}", rule.max_item_level);
        let _ = writeln!(&mut out, "    {chancing_line}");
        let classes_joined = rule
            .classes
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(&mut out, "    Class == {classes_joined}");
        let _ = writeln!(&mut out, "    {}", rule.sockets_condition);
        let _ = writeln!(&mut out, "    SetFontSize 40");
        let _ = writeln!(&mut out, "    SetTextColor {}", rule.text_rgba);
        let _ = writeln!(&mut out, "    SetBorderColor {}", rule.border_rgba);
        let _ = writeln!(&mut out, "    SetBackgroundColor {}", rule.bg_rgba);
        let _ = writeln!(&mut out, "    PlayEffect {}", rule.effect_color);
        let _ = writeln!(
            &mut out,
            "    MinimapIcon 1 {} {}",
            rule.icon_color, rule.icon_shape
        );
        let _ = writeln!(&mut out, "    PlayAlertSound {} 220", rule.alert_sound_id);
        if sound_mode == SoundMode::ChimesPlusWav {
            let _ = writeln!(
                &mut out,
                "    CustomAlertSoundOptional \"{}\" 260",
                rule.wav_filename
            );
        }
    }

    let _ = writeln!(&mut out);
    let _ = write!(&mut out, "{OVERRIDE_FENCE_END}");
    (out, rules.len())
}

fn format_basetype_exclusion(chancing_bases: &[String]) -> String {
    let quoted: Vec<String> = if chancing_bases.is_empty() {
        DEFAULT_CHANCING_BASES
            .iter()
            .map(|b| format!("\"{b}\""))
            .collect()
    } else {
        chancing_bases.iter().map(|b| format!("\"{b}\"")).collect()
    };
    format!("BaseType != {}", quoted.join(" "))
}

/// Splices a rendered override fence into a NeverSink base filter.
///
/// - If `# BEGIN NEM-POE2-COMPANION` .. `# END NEM-POE2-COMPANION` already
///   exists, replaces that range in-place (idempotent re-injection).
/// - Otherwise locates the `# [[0100]]` anchor (preferring a body section
///   header bounded by `#===` dividers over a Table-of-Contents entry) and
///   inserts immediately after it.
/// - Fails closed with `FilterError::MissingOverrideAnchor` if `[[0100]]` is absent.
pub fn splice_override_fence(base_filter: &str, fence_block: &str) -> Result<String, FilterError> {
    let normalized = base_filter.strip_prefix('\u{feff}').unwrap_or(base_filter);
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

    if !begin_positions.is_empty() || !end_positions.is_empty() {
        if begin_positions.len() != 1
            || end_positions.len() != 1
            || begin_positions[0] >= end_positions[0]
        {
            return Err(FilterError::MalformedOverrideFence);
        }
        let begin_idx = begin_positions[0];
        let end_idx = end_positions[0];
        let mut out_lines: Vec<&str> = Vec::with_capacity(lines.len() + 40);
        out_lines.extend_from_slice(&lines[..begin_idx]);
        out_lines.extend(fence_block.lines());
        out_lines.extend_from_slice(&lines[end_idx + 1..]);
        let mut joined = out_lines.join("\n");
        joined.push('\n');
        return Ok(joined);
    }

    let anchor_indices: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let trimmed = l.trim();
            (trimmed.starts_with('#') && trimmed.contains("[[0100]]")).then_some(i)
        })
        .collect();

    if anchor_indices.is_empty() {
        return Err(FilterError::MissingOverrideAnchor);
    }

    // Prefer a body section header preceded by a `#===` / `#---` divider (like
    // live NeverSink 1.0.0a's `# [[0100]] Gold` below the Table of Contents).
    // Otherwise use the first `# [[0100]]` comment line (e.g. `# [[0100]] OVERRIDE AREA 1`).
    let chosen_anchor = anchor_indices
        .iter()
        .copied()
        .find(|&idx| idx > 0 && is_divider_comment(lines[idx - 1]))
        .unwrap_or(anchor_indices[0]);

    let mut insert_after = chosen_anchor;
    if insert_after + 1 < lines.len() && is_divider_comment(lines[insert_after + 1]) {
        insert_after += 1;
    }

    let mut out_lines: Vec<&str> = Vec::with_capacity(lines.len() + 40);
    out_lines.extend_from_slice(&lines[..=insert_after]);
    out_lines.push("");
    out_lines.extend(fence_block.lines());
    if insert_after + 1 < lines.len() && !lines[insert_after + 1].trim().is_empty() {
        out_lines.push("");
    }
    out_lines.extend_from_slice(&lines[insert_after + 1..]);
    let mut joined = out_lines.join("\n");
    joined.push('\n');
    Ok(joined)
}

fn is_divider_comment(line: &str) -> bool {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix('#') {
        let rest = rest.trim();
        rest.len() >= 10 && (rest.bytes().all(|b| b == b'=') || rest.bytes().all(|b| b == b'-'))
    } else {
        false
    }
}

/// Compiles a NeverSink-safe Co-Op or Solo filter against `base_neversink`.
///
/// Runs BOTH `validate_override_fence` and `validate_whole_filter` mandatorily
/// before returning `Ok(CompiledFilter)`.
pub fn compile_filter(
    base_neversink: &str,
    profile: &FilterProfile,
) -> Result<CompiledFilter, FilterError> {
    let filename = profile.resolved_filename().to_owned();
    if !is_owned_filter_filename(&filename) {
        return Err(FilterError::UnownedFilterFilename(filename));
    }

    let effective_tier = resolve_tier_bucket(profile.tier);
    let chancing_bases = extract_0301_chancing_bases(base_neversink);
    let (fence_block, active_rule_count) = render_override_fence(
        profile.mode,
        effective_tier,
        profile.sound_mode,
        &chancing_bases,
    );

    let content = splice_override_fence(base_neversink, &fence_block)?;

    validate_override_fence(&content)?;
    validate_whole_filter(&content)?;

    let sha256_hex = sha256_hex(content.as_bytes());
    Ok(CompiledFilter {
        filename,
        content,
        sha256_hex,
        active_rule_count,
        effective_tier,
        wav_attachments: profile.sound_attachments.clone(),
    })
}

/// Convenience wrapper compiling against the built-in PoE 2 `1.0` baseline.
pub fn compile_with_builtin_baseline(
    profile: &FilterProfile,
) -> Result<CompiledFilter, FilterError> {
    compile_filter(BUILTIN_BASELINE_FILTER, profile)
}

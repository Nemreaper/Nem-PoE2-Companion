//! Pure local PoE 2 `1.0` `Ctrl+C` / `Alt+Ctrl+C` item tooltip parser,
//! deterministic 10-slot equipped-gear routing, and auto-staleness evaluation
//! (`Pillar 3`, 100% offline/local — zero memory reading, zero game automation,
//! strictly UTF-8-safe parsing with zero raw byte-offset slicing).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{GearSlot, GearSlotPriority, LevelBracket, PlayerStatus};
use crate::trade_search::{normalize_stat_phrase, resolve_trade2_category, resolve_trade2_stat_id};

/// Maximum raw clipboard byte length accepted by [`parse_poe2_clipboard_items`]
/// (`64 KiB`) to guard against accidental multi-megabyte pastes (`F1`).
pub const MAX_GEAR_PASTE_BYTES: usize = 64 * 1024;

/// Concrete 10-slot equipped gear taxonomy supporting dual rings (`Ring1`/`Ring2`)
/// and dual-wield/offhand weapons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EquippedSlot {
    Weapon,
    Offhand,
    Helmet,
    BodyArmour,
    Gloves,
    Boots,
    Amulet,
    Ring1,
    Ring2,
    Belt,
}

impl EquippedSlot {
    /// Canonical 10-slot display and tie-break order.
    pub const ALL: [EquippedSlot; 10] = [
        EquippedSlot::Weapon,
        EquippedSlot::Offhand,
        EquippedSlot::Helmet,
        EquippedSlot::BodyArmour,
        EquippedSlot::Gloves,
        EquippedSlot::Boots,
        EquippedSlot::Amulet,
        EquippedSlot::Ring1,
        EquippedSlot::Ring2,
        EquippedSlot::Belt,
    ];

    /// Maps this equipped slot back to the 9-slot build guide [`GearSlot`].
    pub fn to_gear_slot(self) -> GearSlot {
        match self {
            EquippedSlot::Weapon => GearSlot::Weapon,
            EquippedSlot::Offhand => GearSlot::Offhand,
            EquippedSlot::Helmet => GearSlot::Helmet,
            EquippedSlot::BodyArmour => GearSlot::BodyArmour,
            EquippedSlot::Gloves => GearSlot::Gloves,
            EquippedSlot::Boots => GearSlot::Boots,
            EquippedSlot::Amulet => GearSlot::Amulet,
            EquippedSlot::Ring1 | EquippedSlot::Ring2 => GearSlot::Rings,
            EquippedSlot::Belt => GearSlot::Belt,
        }
    }

    /// Human-readable UI label.
    pub fn display_name(self) -> &'static str {
        match self {
            EquippedSlot::Weapon => "Weapon",
            EquippedSlot::Offhand => "Offhand",
            EquippedSlot::Helmet => "Helmet",
            EquippedSlot::BodyArmour => "Body Armour",
            EquippedSlot::Gloves => "Gloves",
            EquippedSlot::Boots => "Boots",
            EquippedSlot::Amulet => "Amulet",
            EquippedSlot::Ring1 => "Ring 1",
            EquippedSlot::Ring2 => "Ring 2",
            EquippedSlot::Belt => "Belt",
        }
    }
}

/// PoE 2 item rarity parsed from `Rarity:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ItemRarity {
    #[default]
    Normal,
    Magic,
    Rare,
    Unique,
}

/// Defensive & Spirit property values parsed from an item tooltip.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemDefenseStats {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armour: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evasion: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_shield: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_chance: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spirit: Option<u32>,
}

/// Persisted snapshot of one equipped PoE 2 item pasted by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquippedItem {
    pub slot: EquippedSlot,
    pub item_class: String,
    pub rarity: ItemRarity,
    pub item_name: String,
    pub base_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_dps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_dps: Option<u32>,
    #[serde(default)]
    pub defenses: ItemDefenseStats,
    #[serde(default)]
    pub mods: Vec<String>,
    #[serde(default)]
    pub is_unidentified: bool,
    #[serde(default)]
    pub pasted_at_ms: u64,
}

/// Intermediate parsed item before slot routing into [`EquippedSlot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedClipboardItem {
    pub gear_slot: GearSlot,
    pub is_weapon_class: bool,
    pub item_class: String,
    pub rarity: ItemRarity,
    pub item_name: String,
    pub base_type: String,
    pub requires_level: Option<u8>,
    pub item_level: Option<u8>,
    pub physical_dps: Option<u32>,
    pub total_dps: Option<u32>,
    pub defenses: ItemDefenseStats,
    pub mods: Vec<String>,
    pub is_unidentified: bool,
}

impl ParsedClipboardItem {
    /// Converts this parsed item into a persisted [`EquippedItem`] in `slot`.
    pub fn into_equipped(self, slot: EquippedSlot, pasted_at_ms: u64) -> EquippedItem {
        EquippedItem {
            slot,
            item_class: self.item_class,
            rarity: self.rarity,
            item_name: self.item_name,
            base_type: self.base_type,
            requires_level: self.requires_level,
            item_level: self.item_level,
            physical_dps: self.physical_dps,
            total_dps: self.total_dps,
            defenses: self.defenses,
            mods: self.mods,
            is_unidentified: self.is_unidentified,
            pasted_at_ms,
        }
    }
}

/// Result of parsing single-item or multi-item batch clipboard text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PasteParseResult {
    pub items: Vec<ParsedClipboardItem>,
    pub skipped_non_equipment: Vec<String>,
    pub errors: Vec<String>,
}

/// Deterministic upgrade recommendation grade for an equipped slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotUpgradeGrade {
    UpgradePriority,
    Ok,
    Strong,
}

impl SlotUpgradeGrade {
    pub fn label(self) -> &'static str {
        match self {
            SlotUpgradeGrade::UpgradePriority => "Upgrade Priority",
            SlotUpgradeGrade::Ok => "OK",
            SlotUpgradeGrade::Strong => "Strong",
        }
    }
}

/// Per-slot staleness & stat-alignment evaluation against the active bracket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquippedSlotEvaluation {
    pub slot: EquippedSlot,
    pub gear_slot: GearSlot,
    pub item: EquippedItem,
    pub grade: SlotUpgradeGrade,
    pub level_gap: i16,
    pub matched_stats: Vec<String>,
    pub total_ranked_stats: usize,
    pub top_stat_matched: bool,
    pub reason: String,
}

/// Aggregate evaluation across all equipped slots for the active build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GearEvaluationSummary {
    pub evaluations: Vec<EquippedSlotEvaluation>,
    pub top_upgrades: Vec<EquippedSlotEvaluation>,
    pub equipped_count: usize,
    pub upgrade_priority_count: usize,
    pub evaluated_at_level: u8,
}

// ---------------------------------------------------------------------------
// UTF-8-safe string parsing helpers (ZERO raw byte-offset slicing)
// ---------------------------------------------------------------------------

fn strip_ascii_prefix_ci<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let mut in_chars = input.chars();
    for p_ch in prefix.chars() {
        let ch = in_chars.next()?;
        if !ch.eq_ignore_ascii_case(&p_ch) {
            return None;
        }
    }
    Some(in_chars.as_str())
}

fn strip_ascii_suffix_ci<'a>(input: &'a str, suffix: &str) -> Option<&'a str> {
    let mut in_chars = input.chars();
    for s_ch in suffix.chars().rev() {
        let ch = in_chars.next_back()?;
        if !ch.eq_ignore_ascii_case(&s_ch) {
            return None;
        }
    }
    Some(in_chars.as_str())
}

fn is_separator_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 4 && trimmed.chars().all(|c| c == '-')
}

enum ItemClassKind {
    Equipment {
        gear_slot: GearSlot,
        is_weapon_class: bool,
    },
    NonEquipment,
    Unknown,
}

fn classify_item_class(item_class: &str) -> ItemClassKind {
    match item_class.trim().to_ascii_lowercase().as_str() {
        // Weapon classes
        "bows" | "bow" | "crossbows" | "crossbow" | "claws" | "claw" | "daggers" | "dagger"
        | "one hand swords" | "two hand swords" | "one hand axes" | "two hand axes"
        | "one hand maces" | "two hand maces" | "quarterstaves" | "quarterstaff" | "spears"
        | "spear" | "flails" | "flail" | "staves" | "staff" | "wands" | "wand" | "sceptres"
        | "sceptre" | "talismans" | "talisman" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Weapon,
            is_weapon_class: true,
        },
        // Offhand armour classes
        "quivers" | "quiver" | "shields" | "shield" | "bucklers" | "buckler" | "foci" | "focus"
        | "focuses" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Offhand,
            is_weapon_class: false,
        },
        // Armour & Accessories
        "helmets" | "helmet" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Helmet,
            is_weapon_class: false,
        },
        "body armours" | "body armour" => ItemClassKind::Equipment {
            gear_slot: GearSlot::BodyArmour,
            is_weapon_class: false,
        },
        "gloves" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Gloves,
            is_weapon_class: false,
        },
        "boots" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Boots,
            is_weapon_class: false,
        },
        "amulets" | "amulet" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Amulet,
            is_weapon_class: false,
        },
        "rings" | "ring" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Rings,
            is_weapon_class: false,
        },
        "belts" | "belt" => ItemClassKind::Equipment {
            gear_slot: GearSlot::Belt,
            is_weapon_class: false,
        },
        // Non-equipment items cleanly skipped
        "flasks"
        | "life flasks"
        | "mana flasks"
        | "charms"
        | "jewels"
        | "gems"
        | "skill gems"
        | "support gems"
        | "uncut skill gems"
        | "uncut support gems"
        | "uncut spirit gems"
        | "currency"
        | "stackable currency"
        | "waystones"
        | "tablets"
        | "precursor tablets"
        | "relics"
        | "maps"
        | "divination cards"
        | "omens"
        | "socketable"
        | "socketables"
        | "runes"
        | "soul cores"
        | "quest items"
        | "expedition logbooks"
        | "inscribed ultimatum"
        | "trial coins"
        | "pinnacle keys" => ItemClassKind::NonEquipment,
        _ => ItemClassKind::Unknown,
    }
}

fn parse_first_u32(s: &str) -> Option<u32> {
    let mut digits = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            break;
        }
    }
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

fn parse_first_f64(s: &str) -> Option<f64> {
    let mut buf = String::new();
    let mut saw_dot = false;
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            buf.push(ch);
        } else if ch == '.' && !buf.is_empty() && !saw_dot {
            saw_dot = true;
            buf.push('.');
        } else if !buf.is_empty() {
            break;
        }
    }
    if buf.is_empty() {
        None
    } else {
        buf.trim_end_matches('.').parse::<f64>().ok()
    }
}

/// Parses one or more comma-separated `A-B` damage ranges (ignoring `(augmented)` tags)
/// and returns the summed average damage per hit.
fn parse_damage_ranges_avg(value: &str) -> Option<f64> {
    let mut total_avg = 0.0_f64;
    let mut found = false;
    for part in value.split(',') {
        let trimmed = part.trim();
        let token = trimmed.split_whitespace().next().unwrap_or("");
        if let Some((lo_s, hi_s)) = token
            .split_once('-')
            .or_else(|| token.split_once('\u{2013}'))
            && let (Some(lo), Some(hi)) = (parse_first_f64(lo_s), parse_first_f64(hi_s))
        {
            total_avg += (lo + hi) * 0.5;
            found = true;
        }
    }
    found.then_some(total_avg)
}

fn parse_requires_level_inline(rest: &str) -> Option<u8> {
    for part in rest.split(',') {
        let p = part.trim();
        if let Some(after_lvl) = strip_ascii_prefix_ci(p, "Level") {
            let after_lvl = after_lvl.trim_start_matches([':', ' ', '\t']);
            if let Some(val) = parse_first_u32(after_lvl) {
                return Some(val.min(100) as u8);
            }
        }
    }
    None
}

fn parse_number_token_chars(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    let mut saw_digit = false;
    while i < chars.len() && chars[i].is_ascii_digit() {
        saw_digit = true;
        i += 1;
    }
    if !saw_digit {
        return None;
    }
    if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
        i += 1;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
    }
    Some(i)
}

/// Strips PoE 2 `Alt+Ctrl+C` inline roll-range annotations like `84(70-99)%` -> `84%`
/// and `12(10-15)` -> `12`, plus trailing source tags `(implicit)`, `(rune)`,
/// `(enchant)`, `(fractured)`, `(desecrated)`, `(crafted)`, `(augmented)`.
/// Strictly UTF-8-safe char-indexed processing.
fn clean_mod_line(raw: &str) -> String {
    let mut s = raw.trim();

    // Strip repeated trailing modifier-source tags.
    const SOURCE_TAGS: &[&str] = &[
        "(implicit)",
        "(rune)",
        "(enchant)",
        "(fractured)",
        "(desecrated)",
        "(crafted)",
        "(augmented)",
        "(scourged)",
    ];
    loop {
        let mut stripped_any = false;
        for tag in SOURCE_TAGS {
            if let Some(rest) = strip_ascii_suffix_ci(s, tag) {
                s = rest.trim_end();
                stripped_any = true;
                break;
            }
        }
        if !stripped_any {
            break;
        }
    }

    // Strip inline roll ranges `(<num>-<num>)` immediately following a rolled digit
    // (or separated by one space from a rolled digit).
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < len {
        if chars[i] == '('
            && let Some(after_a) = parse_number_token_chars(&chars, i + 1)
            && after_a < len
            && matches!(chars[after_a], '-' | '\u{2013}')
            && let Some(after_b) = parse_number_token_chars(&chars, after_a + 1)
            && after_b < len
            && chars[after_b] == ')'
        {
            let preceded_by_digit = out.chars().next_back().is_some_and(|c| c.is_ascii_digit());
            if preceded_by_digit {
                i = after_b + 1;
                continue;
            }
            if out.ends_with(' ') {
                let mut iter = out.chars();
                let _ = iter.next_back();
                if iter.next_back().is_some_and(|c| c.is_ascii_digit()) {
                    out.pop();
                    i = after_b + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    // Collapse repeated spaces and trim.
    let mut collapsed = String::with_capacity(out.len());
    let mut prev_space = false;
    for ch in out.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    collapsed
}

fn is_metadata_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    if t.starts_with('{') && t.ends_with('}') {
        return true;
    }
    if t.starts_with('(') && t.ends_with(')') {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "corrupted" | "mirrored" | "unidentified" | "split" | "requirements:" | "desecrated"
    ) {
        return true;
    }
    const META_PREFIXES: &[&str] = &[
        "item class:",
        "rarity:",
        "quality:",
        "sockets:",
        "requires:",
        "item level:",
        "talisman tier:",
        "note:",
        "can only be equipped",
        "place into an allocated",
        "limited to:",
        "grants skill:",
        "physical damage:",
        "elemental damage:",
        "chaos damage:",
        "critical hit chance:",
        "attacks per second:",
        "weapon range:",
        "reload time:",
        "armour:",
        "evasion rating:",
        "energy shield:",
        "block chance:",
        "spirit:",
        "charm slots:",
        "area level:",
        "waystone tier:",
    ];
    META_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn looks_like_stat_line(line: &str) -> bool {
    if line.chars().any(|c| c.is_ascii_digit() || c == '#') {
        return true;
    }
    let lower = line.to_ascii_lowercase();
    const STAT_KEYWORDS: &[&str] = &[
        "resistance",
        "life",
        "mana",
        "spirit",
        "damage",
        "speed",
        "critical",
        "evasion",
        "armour",
        "energy shield",
        "strength",
        "dexterity",
        "intelligence",
        "attribute",
        "minion",
        "allies",
        "skill",
        "chill",
        "culling",
        "block",
        "flask",
        "charm",
        "rarity",
        "accuracy",
        "arrow",
        "recoup",
        "darkness",
        "presence",
        "deflection",
        "impale",
        "leech",
        "bleed",
        "poison",
        "ignite",
        "freeze",
        "shock",
        "curse",
        "aura",
    ];
    STAT_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn is_requirements_section(lines: &[&str]) -> bool {
    lines.iter().any(|l| {
        let t = l.trim();
        strip_ascii_prefix_ci(t, "Requirements:").is_some()
            || strip_ascii_prefix_ci(t, "Requires:").is_some()
    })
}

fn is_property_only_section(lines: &[&str]) -> bool {
    let mut non_empty = 0usize;
    for l in lines {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        non_empty += 1;
        if !is_metadata_line(t) {
            return false;
        }
    }
    non_empty > 0
}

fn parse_single_block(block_lines: &[&str], out: &mut PasteParseResult) {
    // Split into `--------`-delimited sections.
    let mut sections: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for &line in block_lines {
        if is_separator_line(line) {
            if !current.is_empty() {
                sections.push(current);
                current = Vec::new();
            }
        } else if !line.trim().is_empty() {
            current.push(line.trim());
        }
    }
    if !current.is_empty() {
        sections.push(current);
    }
    if sections.is_empty() {
        return;
    }

    // Parse header section (section 0).
    let header = &sections[0];
    let mut item_class = String::new();
    let mut rarity = ItemRarity::Normal;
    let mut name_lines: Vec<&str> = Vec::new();

    for &line in header {
        if let Some(rest) = strip_ascii_prefix_ci(line, "Item Class:") {
            item_class = rest.trim().to_string();
        } else if let Some(rest) = strip_ascii_prefix_ci(line, "Rarity:") {
            rarity = match rest.trim().to_ascii_lowercase().as_str() {
                "normal" => ItemRarity::Normal,
                "magic" => ItemRarity::Magic,
                "rare" => ItemRarity::Rare,
                "unique" => ItemRarity::Unique,
                _ => ItemRarity::Normal,
            };
        } else {
            name_lines.push(line);
        }
    }

    if item_class.is_empty() {
        out.errors
            .push("Tooltip block is missing 'Item Class:'.".to_string());
        return;
    }

    let (gear_slot, is_weapon_class) = match classify_item_class(&item_class) {
        ItemClassKind::Equipment {
            gear_slot,
            is_weapon_class,
        } => (gear_slot, is_weapon_class),
        ItemClassKind::NonEquipment => {
            out.skipped_non_equipment.push(item_class);
            return;
        }
        ItemClassKind::Unknown => {
            out.errors
                .push(format!("Unsupported item class '{item_class}'."));
            return;
        }
    };

    let (item_name, base_type) = match (rarity, name_lines.len()) {
        (ItemRarity::Rare | ItemRarity::Unique, n) if n >= 2 => {
            (name_lines[0].to_string(), name_lines[1].to_string())
        }
        (_, n) if n >= 1 => (name_lines[0].to_string(), name_lines[0].to_string()),
        _ => (item_class.clone(), item_class.clone()),
    };

    let mut requires_level: Option<u8> = None;
    let mut item_level: Option<u8> = None;
    let mut defenses = ItemDefenseStats::default();
    let mut is_unidentified = false;

    let mut phys_avg: Option<f64> = None;
    let mut elem_avg: Option<f64> = None;
    let mut chaos_avg: Option<f64> = None;
    let mut aps: Option<f64> = None;

    // Track candidate modifier sections (index -> cleaned mod lines).
    let mut candidate_mod_sections: Vec<Vec<String>> = Vec::new();

    for section in sections.iter().skip(1) {
        let is_req_sec = is_requirements_section(section);

        for &line in section {
            if line.eq_ignore_ascii_case("Unidentified") {
                is_unidentified = true;
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Requires:") {
                if let Some(lvl) = parse_requires_level_inline(rest) {
                    requires_level = Some(lvl);
                }
            } else if is_req_sec && let Some(rest) = strip_ascii_prefix_ci(line, "Level:") {
                if let Some(val) = parse_first_u32(rest) {
                    requires_level = Some(val.min(100) as u8);
                }
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Item Level:") {
                if let Some(val) = parse_first_u32(rest) {
                    item_level = Some(val.min(100) as u8);
                }
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Physical Damage:") {
                phys_avg = parse_damage_ranges_avg(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Elemental Damage:") {
                elem_avg = parse_damage_ranges_avg(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Chaos Damage:") {
                chaos_avg = parse_damage_ranges_avg(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Attacks per Second:") {
                aps = parse_first_f64(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Armour:") {
                defenses.armour = parse_first_u32(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Evasion Rating:") {
                defenses.evasion = parse_first_u32(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Energy Shield:") {
                defenses.energy_shield = parse_first_u32(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Block chance:") {
                defenses.block_chance = parse_first_u32(rest);
            } else if let Some(rest) = strip_ascii_prefix_ci(line, "Spirit:") {
                defenses.spirit = parse_first_u32(rest);
            }
        }

        if is_req_sec || is_property_only_section(section) {
            continue;
        }

        let mut cleaned_lines = Vec::new();
        for &line in section {
            if is_metadata_line(line) {
                continue;
            }
            let cleaned = clean_mod_line(line);
            if !cleaned.is_empty() {
                cleaned_lines.push(cleaned);
            }
        }
        if !cleaned_lines.is_empty() {
            candidate_mod_sections.push(cleaned_lines);
        }
    }

    // Filter trailing unique flavor-text section when lines have no digits and no stat keywords.
    if rarity == ItemRarity::Unique
        && let Some(last_sec) = candidate_mod_sections.last()
        && last_sec.iter().all(|line| !looks_like_stat_line(line))
    {
        candidate_mod_sections.pop();
    }

    let mods: Vec<String> = candidate_mod_sections.into_iter().flatten().collect();

    let (physical_dps, total_dps) = if let Some(speed) = aps.filter(|&v| v > 0.0) {
        let p_dps = phys_avg.map(|avg| (avg * speed).round().max(0.0) as u32);
        let sum_avg = phys_avg.unwrap_or(0.0) + elem_avg.unwrap_or(0.0) + chaos_avg.unwrap_or(0.0);
        let t_dps = (sum_avg > 0.0).then(|| (sum_avg * speed).round().max(0.0) as u32);
        (p_dps, t_dps)
    } else {
        (None, None)
    };

    out.items.push(ParsedClipboardItem {
        gear_slot,
        is_weapon_class,
        item_class,
        rarity,
        item_name,
        base_type,
        requires_level,
        item_level,
        physical_dps,
        total_dps,
        defenses,
        mods,
        is_unidentified,
    });
}

/// Parses single-item or multi-item batch PoE 2 `1.0` `Ctrl+C` / `Alt+Ctrl+C`
/// clipboard tooltips locally with zero panics on arbitrary UTF-8 input.
///
/// Rejects raw inputs exceeding [`MAX_GEAR_PASTE_BYTES`] (`64 KiB`) before any
/// allocation or parsing (`F1`).
pub fn parse_poe2_clipboard_items(raw: &str) -> PasteParseResult {
    let mut result = PasteParseResult::default();
    if raw.len() > MAX_GEAR_PASTE_BYTES {
        result.errors.push(format!(
            "Clipboard paste is too large ({} bytes; max {} bytes / 64 KB). Copy one or a few PoE 2 items instead.",
            raw.len(),
            MAX_GEAR_PASTE_BYTES
        ));
        return result;
    }
    let without_bom = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = without_bom.replace("\r\n", "\n").replace('\r', "\n");

    if normalized.trim().is_empty() {
        result.errors.push("Clipboard text is empty.".to_string());
        return result;
    }

    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut current_block: Option<Vec<&str>> = None;

    for line in normalized.lines() {
        let trimmed = line.trim();
        if strip_ascii_prefix_ci(trimmed, "Item Class:").is_some() {
            if let Some(prev) = current_block.take() {
                blocks.push(prev);
            }
            current_block = Some(vec![line]);
        } else if let Some(block) = &mut current_block {
            block.push(line);
        }
    }
    if let Some(last) = current_block {
        blocks.push(last);
    }

    if blocks.is_empty() {
        result.errors.push(
            "No PoE 2 item tooltip found (missing 'Item Class:'). Hover an item in PoE 2 and press Ctrl+C."
                .to_string(),
        );
        return result;
    }

    for block in &blocks {
        parse_single_block(block, &mut result);
    }

    result
}

/// Resolves the target [`EquippedSlot`] for a parsed clipboard item according
/// to the deterministic routing rules in `01-Spec.md`.
pub fn resolve_target_slot(
    parsed: &ParsedClipboardItem,
    explicit_target: Option<EquippedSlot>,
    equipped: &BTreeMap<EquippedSlot, EquippedItem>,
    active_bracket: Option<&LevelBracket>,
) -> Result<EquippedSlot, String> {
    if let Some(target) = explicit_target {
        let compatible = parsed.gear_slot == target.to_gear_slot()
            || (parsed.is_weapon_class && target == EquippedSlot::Offhand);
        if compatible {
            return Ok(target);
        }
        return Err(format!(
            "Cannot equip '{}' ({}) into {} slot.",
            parsed.item_name,
            parsed.item_class,
            target.display_name()
        ));
    }

    match parsed.gear_slot {
        GearSlot::Rings => {
            if !equipped.contains_key(&EquippedSlot::Ring1) {
                Ok(EquippedSlot::Ring1)
            } else if !equipped.contains_key(&EquippedSlot::Ring2) {
                Ok(EquippedSlot::Ring2)
            } else {
                let r1 = &equipped[&EquippedSlot::Ring1];
                let r2 = &equipped[&EquippedSlot::Ring2];
                if r1.item_name.eq_ignore_ascii_case(&parsed.item_name)
                    && r1.base_type.eq_ignore_ascii_case(&parsed.base_type)
                {
                    Ok(EquippedSlot::Ring1)
                } else if (r2.item_name.eq_ignore_ascii_case(&parsed.item_name)
                    && r2.base_type.eq_ignore_ascii_case(&parsed.base_type))
                    || r2.pasted_at_ms < r1.pasted_at_ms
                {
                    Ok(EquippedSlot::Ring2)
                } else {
                    Ok(EquippedSlot::Ring1)
                }
            }
        }
        GearSlot::Weapon => {
            if !equipped.contains_key(&EquippedSlot::Weapon) {
                Ok(EquippedSlot::Weapon)
            } else if !equipped.contains_key(&EquippedSlot::Offhand)
                && bracket_offhand_accepts_weapon(active_bracket)
            {
                Ok(EquippedSlot::Offhand)
            } else {
                Ok(EquippedSlot::Weapon)
            }
        }
        GearSlot::Offhand => Ok(EquippedSlot::Offhand),
        GearSlot::Helmet => Ok(EquippedSlot::Helmet),
        GearSlot::BodyArmour => Ok(EquippedSlot::BodyArmour),
        GearSlot::Gloves => Ok(EquippedSlot::Gloves),
        GearSlot::Boots => Ok(EquippedSlot::Boots),
        GearSlot::Amulet => Ok(EquippedSlot::Amulet),
        GearSlot::Belt => Ok(EquippedSlot::Belt),
    }
}

fn bracket_offhand_accepts_weapon(bracket: Option<&LevelBracket>) -> bool {
    let Some(bracket) = bracket else {
        return false;
    };
    let Some(offhand_gp) = bracket
        .gear_priorities
        .iter()
        .find(|gp| gp.slot == GearSlot::Offhand)
    else {
        return false;
    };
    resolve_trade2_category(GearSlot::Offhand, offhand_gp.recommended_base.as_deref())
        .is_some_and(|slug| slug.starts_with("weapon."))
}

/// Returns `true` when `item_class` is a PoE 2 weapon class (used for dual-wield
/// offhand validation and weapon DPS aggregation).
pub fn is_weapon_item_class(item_class: &str) -> bool {
    matches!(
        classify_item_class(item_class),
        ItemClassKind::Equipment {
            is_weapon_class: true,
            ..
        }
    )
}

/// Live aggregated gear totals across all pasted equipped items (`v0.2.5 F2`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EquippedGearTotals {
    pub fire_res: i32,
    pub cold_res: i32,
    pub lightning_res: i32,
    pub chaos_res: i32,
    pub strength: i32,
    pub dexterity: i32,
    pub intelligence: i32,
    pub max_life: i32,
    pub weapon_physical_dps: u32,
    pub weapon_total_dps: u32,
    pub total_spirit: u32,
    pub total_armour: u32,
    pub total_evasion: u32,
    pub total_energy_shield: u32,
    pub equipped_count: usize,
}

/// Parses a signed leading integer (`+25`, `25`, `-10`), an optional `%` sign,
/// and returns `(value, has_percent, trimmed_remainder)` using strictly
/// UTF-8-safe character iteration (zero raw byte-offset slicing).
fn parse_leading_signed_stat(line: &str) -> Option<(i32, bool, &str)> {
    let trimmed = line.trim();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    let (sign, rest_after_sign) = match first {
        '+' => (1i32, chars.as_str()),
        '-' => (-1i32, chars.as_str()),
        c if c.is_ascii_digit() => (1i32, trimmed),
        _ => return None,
    };

    let mut digits = String::new();
    let mut iter = rest_after_sign.chars();
    let mut after_digits = rest_after_sign;
    while let Some(ch) = iter.next() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            after_digits = iter.as_str();
        } else {
            break;
        }
    }
    if digits.is_empty() {
        return None;
    }
    let magnitude = digits.parse::<i32>().ok()?;
    let val = magnitude.checked_mul(sign)?;

    let (has_percent, tail) = if let Some(rest) = after_digits.strip_prefix('%') {
        (true, rest)
    } else {
        (false, after_digits)
    };

    let mut tail_chars = tail.chars();
    if !tail_chars.next().is_some_and(char::is_whitespace) {
        return None;
    }
    Some((val, has_percent, tail.trim()))
}

/// Deterministically sums live Resistances, Attributes, Max Life, Weapon DPS,
/// Spirit, and Defences across all pasted equipped items (`v0.2.5 F2`).
///
/// Strictly UTF-8-safe (zero raw byte slicing, zero per-item regex compilation).
pub fn aggregate_equipped_totals(
    equipped: &BTreeMap<EquippedSlot, EquippedItem>,
) -> EquippedGearTotals {
    let mut totals = EquippedGearTotals {
        equipped_count: equipped.len(),
        ..Default::default()
    };
    let mut spirit_accum: i32 = 0;

    for (&slot, item) in equipped {
        totals.total_armour = totals
            .total_armour
            .saturating_add(item.defenses.armour.unwrap_or(0));
        totals.total_evasion = totals
            .total_evasion
            .saturating_add(item.defenses.evasion.unwrap_or(0));
        totals.total_energy_shield = totals
            .total_energy_shield
            .saturating_add(item.defenses.energy_shield.unwrap_or(0));

        if let Some(sp) = item.defenses.spirit {
            spirit_accum = spirit_accum.saturating_add(sp as i32);
        }

        let include_weapon_dps = slot == EquippedSlot::Weapon
            || (slot == EquippedSlot::Offhand && is_weapon_item_class(&item.item_class));
        if include_weapon_dps {
            totals.weapon_physical_dps = totals
                .weapon_physical_dps
                .saturating_add(item.physical_dps.unwrap_or(0));
            totals.weapon_total_dps = totals
                .weapon_total_dps
                .saturating_add(item.total_dps.unwrap_or(0));
        }

        let count_spirit_mods = item.defenses.spirit.is_none();

        for raw_mod in &item.mods {
            let lower = raw_mod.trim().to_ascii_lowercase();
            if lower.starts_with("minions ")
                || lower.starts_with("allies ")
                || lower.starts_with("enemies ")
            {
                continue;
            }
            if lower.contains("maximum fire resistance")
                || lower.contains("maximum cold resistance")
                || lower.contains("maximum lightning resistance")
                || lower.contains("maximum chaos resistance")
                || lower.contains("maximum elemental resistance")
                || lower.contains("maximum all elemental resistances")
            {
                continue;
            }

            let Some((val, has_percent, suffix)) = parse_leading_signed_stat(&lower) else {
                continue;
            };

            match suffix {
                // Resistances
                "to fire resistance" => totals.fire_res = totals.fire_res.saturating_add(val),
                "to cold resistance" => totals.cold_res = totals.cold_res.saturating_add(val),
                "to lightning resistance" => {
                    totals.lightning_res = totals.lightning_res.saturating_add(val);
                }
                "to chaos resistance" => totals.chaos_res = totals.chaos_res.saturating_add(val),
                "to fire and cold resistances" | "to cold and fire resistances" => {
                    totals.fire_res = totals.fire_res.saturating_add(val);
                    totals.cold_res = totals.cold_res.saturating_add(val);
                }
                "to fire and lightning resistances" | "to lightning and fire resistances" => {
                    totals.fire_res = totals.fire_res.saturating_add(val);
                    totals.lightning_res = totals.lightning_res.saturating_add(val);
                }
                "to cold and lightning resistances" | "to lightning and cold resistances" => {
                    totals.cold_res = totals.cold_res.saturating_add(val);
                    totals.lightning_res = totals.lightning_res.saturating_add(val);
                }
                "to all elemental resistances" => {
                    totals.fire_res = totals.fire_res.saturating_add(val);
                    totals.cold_res = totals.cold_res.saturating_add(val);
                    totals.lightning_res = totals.lightning_res.saturating_add(val);
                }

                // Attributes
                "to strength" if !has_percent => {
                    totals.strength = totals.strength.saturating_add(val);
                }
                "to dexterity" if !has_percent => {
                    totals.dexterity = totals.dexterity.saturating_add(val);
                }
                "to intelligence" if !has_percent => {
                    totals.intelligence = totals.intelligence.saturating_add(val);
                }
                "to strength and dexterity" | "to dexterity and strength" if !has_percent => {
                    totals.strength = totals.strength.saturating_add(val);
                    totals.dexterity = totals.dexterity.saturating_add(val);
                }
                "to strength and intelligence" | "to intelligence and strength" if !has_percent => {
                    totals.strength = totals.strength.saturating_add(val);
                    totals.intelligence = totals.intelligence.saturating_add(val);
                }
                "to dexterity and intelligence" | "to intelligence and dexterity"
                    if !has_percent =>
                {
                    totals.dexterity = totals.dexterity.saturating_add(val);
                    totals.intelligence = totals.intelligence.saturating_add(val);
                }
                "to all attributes" if !has_percent => {
                    totals.strength = totals.strength.saturating_add(val);
                    totals.dexterity = totals.dexterity.saturating_add(val);
                    totals.intelligence = totals.intelligence.saturating_add(val);
                }

                // Flat Maximum Life (strictly excluding `% increased maximum Life`)
                "to maximum life" if !has_percent => {
                    totals.max_life = totals.max_life.saturating_add(val);
                }

                // Flat Spirit (only when `item.defenses.spirit.is_none()` to avoid double-counting)
                "to spirit" | "to maximum spirit" if !has_percent && count_spirit_mods => {
                    spirit_accum = spirit_accum.saturating_add(val);
                }

                _ => {}
            }
        }
    }

    totals.total_spirit = spirit_accum.max(0) as u32;
    totals
}

// ---------------------------------------------------------------------------
// Auto-staleness & build-stat evaluation
// ---------------------------------------------------------------------------

fn strip_leading_plus(s: &str) -> &str {
    s.strip_prefix('+').unwrap_or(s)
}

fn is_player_ele_res_mod(mod_bare: &str) -> bool {
    if mod_bare.starts_with("minions ") {
        return false;
    }
    mod_bare.contains("fire resistance")
        || mod_bare.contains("cold resistance")
        || mod_bare.contains("lightning resistance")
        || mod_bare.contains("all elemental resistances")
}

fn is_player_any_res_mod(mod_bare: &str) -> bool {
    if mod_bare.starts_with("minions ") {
        return false;
    }
    is_player_ele_res_mod(mod_bare) || mod_bare.contains("chaos resistance")
}

fn is_attribute_mod(mod_bare: &str) -> bool {
    if mod_bare.starts_with("minions ") {
        return false;
    }
    mod_bare == "# to strength"
        || mod_bare == "# to dexterity"
        || mod_bare == "# to intelligence"
        || mod_bare == "# to all attributes"
        || mod_bare.starts_with("# to strength and ")
        || mod_bare.starts_with("# to dexterity and ")
        || mod_bare.starts_with("# to intelligence and ")
}

fn collapse_added_damage(norm: &str) -> &str {
    norm.strip_suffix(" to attacks").unwrap_or(norm)
}

fn mod_matches_ranked_stat(ranked_stat: &str, item: &EquippedItem, mod_norms: &[String]) -> bool {
    let (target_norm, _) = normalize_stat_phrase(ranked_stat);
    if target_norm.is_empty() {
        return false;
    }
    let target_bare = strip_leading_plus(&target_norm);

    // Property-based matches from item header stats.
    if target_bare == "weapon filters physical dps" {
        return item.physical_dps.unwrap_or(0) > 0;
    }
    if target_bare == "armour filters evasion" {
        return item.defenses.evasion.unwrap_or(0) > 0;
    }
    if target_bare == "# to spirit" && item.defenses.spirit.unwrap_or(0) > 0 {
        return true;
    }

    let target_stat_id = resolve_trade2_stat_id(ranked_stat);
    let target_collapsed = collapse_added_damage(target_bare);

    for (raw_mod, mod_norm) in item.mods.iter().zip(mod_norms.iter()) {
        let mod_bare = strip_leading_plus(mod_norm);

        // 1. Direct normalized match.
        if mod_bare == target_bare {
            return true;
        }

        // 2. Same verified Trade2 stat ID match.
        if let Some(tid) = target_stat_id
            && resolve_trade2_stat_id(raw_mod) == Some(tid)
        {
            return true;
        }

        // 3. Added damage collapse (`Adds # to # <Elem> Damage` <-> `... to Attacks`).
        if target_collapsed.starts_with("adds # to # ")
            && collapse_added_damage(mod_bare) == target_collapsed
        {
            return true;
        }

        // 4. Bow additional arrow phrasing (`an additional Arrow` <-> `# additional Arrows`).
        if target_bare == "bow attacks fire # additional arrows"
            && mod_bare.starts_with("bow attacks fire ")
            && mod_bare.contains("additional arrow")
        {
            return true;
        }

        // 5. Pseudo rollups.
        match target_bare {
            "#% total resistance" if is_player_any_res_mod(mod_bare) => return true,
            "#% total elemental resistance" | "#% total to all elemental resistances"
                if is_player_ele_res_mod(mod_bare) =>
            {
                return true;
            }
            "# total attributes" if is_attribute_mod(mod_bare) => return true,
            "# total maximum life" if mod_bare == "# to maximum life" => return true,
            "#% increased movement speed" if mod_bare == "#% increased movement speed" => {
                return true;
            }
            "#% total increased maximum energy shield"
                if matches!(
                    mod_bare,
                    "#% increased energy shield"
                        | "#% increased maximum energy shield"
                        | "#% increased evasion and energy shield"
                        | "#% increased armour and energy shield"
                ) =>
            {
                return true;
            }
            _ => {}
        }
    }

    false
}

/// Evaluates every equipped item against the active bracket's ranked stat
/// priorities and the player's current effective level.
pub fn evaluate_equipped_gear(
    equipped: &BTreeMap<EquippedSlot, EquippedItem>,
    bracket: &LevelBracket,
    status: &PlayerStatus,
) -> GearEvaluationSummary {
    let effective_level = if status.level > 1 || status.character_name.is_some() {
        status.level.clamp(1, 100)
    } else {
        bracket.min_level.max(1)
    };

    let mut evaluations = Vec::with_capacity(equipped.len());

    for &slot in &EquippedSlot::ALL {
        let Some(item) = equipped.get(&slot) else {
            continue;
        };
        let gear_slot = slot.to_gear_slot();
        let priority: Option<&GearSlotPriority> = bracket
            .gear_priorities
            .iter()
            .find(|gp| gp.slot == gear_slot);

        let mod_norms: Vec<String> = item
            .mods
            .iter()
            .map(|m| normalize_stat_phrase(m).0)
            .collect();

        let mut matched_stats = Vec::new();
        let mut top_stat_matched = false;
        let total_ranked_stats = priority.map(|gp| gp.ranked_stats.len()).unwrap_or(0);

        if let Some(gp) = priority {
            for (idx, stat) in gp.ranked_stats.iter().enumerate() {
                if mod_matches_ranked_stat(stat, item, &mod_norms) {
                    if idx == 0 {
                        top_stat_matched = true;
                    }
                    matched_stats.push(stat.clone());
                }
            }
        }

        let matched_count = matched_stats.len();
        let is_matching_leveling_unique = item.rarity == ItemRarity::Unique
            && priority
                .and_then(|gp| gp.leveling_unique.as_deref())
                .is_some_and(|u| item.item_name.eq_ignore_ascii_case(u.trim()));

        let item_ref_lvl = if effective_level <= 65 {
            item.requires_level.or(item.item_level).unwrap_or(0)
        } else {
            item.item_level.or(item.requires_level).unwrap_or(0)
        };
        let level_gap = (effective_level as i16) - (item_ref_lvl as i16);

        let is_stale = if is_matching_leveling_unique {
            false
        } else if effective_level <= 65 {
            (slot == EquippedSlot::Weapon && level_gap >= 10)
                || (slot != EquippedSlot::Weapon && level_gap >= 15)
        } else {
            item_ref_lvl < 55
        };

        let (grade, reason) = if is_matching_leveling_unique {
            (
                SlotUpgradeGrade::Strong,
                "Recommended leveling unique".to_string(),
            )
        } else if item.is_unidentified {
            (
                SlotUpgradeGrade::UpgradePriority,
                "Unidentified".to_string(),
            )
        } else if is_stale || (total_ranked_stats >= 2 && matched_count <= 1) {
            let reason = if is_stale && effective_level <= 65 {
                format!("Lv gap {level_gap} · {matched_count}/{total_ranked_stats} stats")
            } else if is_stale {
                format!("ilvl {item_ref_lvl} (<55) · {matched_count}/{total_ranked_stats} stats")
            } else {
                format!("Off-build · {matched_count}/{total_ranked_stats} stats")
            };
            (SlotUpgradeGrade::UpgradePriority, reason)
        } else if matched_count >= 3 || (total_ranked_stats == 2 && matched_count == 2) {
            (
                SlotUpgradeGrade::Strong,
                format!("{matched_count}/{total_ranked_stats} priority stats"),
            )
        } else {
            (
                SlotUpgradeGrade::Ok,
                format!("{matched_count}/{total_ranked_stats} priority stats"),
            )
        };

        evaluations.push(EquippedSlotEvaluation {
            slot,
            gear_slot,
            item: item.clone(),
            grade,
            level_gap,
            matched_stats,
            total_ranked_stats,
            top_stat_matched,
            reason,
        });
    }

    let mut top_upgrades: Vec<EquippedSlotEvaluation> = evaluations
        .iter()
        .filter(|e| e.grade == SlotUpgradeGrade::UpgradePriority)
        .cloned()
        .collect();

    top_upgrades.sort_by(|a, b| {
        let a_is_wpn = u8::from(a.slot != EquippedSlot::Weapon);
        let b_is_wpn = u8::from(b.slot != EquippedSlot::Weapon);
        a_is_wpn
            .cmp(&b_is_wpn)
            .then_with(|| b.level_gap.cmp(&a.level_gap))
            .then_with(|| a.matched_stats.len().cmp(&b.matched_stats.len()))
            .then_with(|| a.slot.cmp(&b.slot))
    });

    let equipped_count = evaluations.len();
    let upgrade_priority_count = top_upgrades.len();

    GearEvaluationSummary {
        evaluations,
        top_upgrades,
        equipped_count,
        upgrade_priority_count,
        evaluated_at_level: effective_level,
    }
}

//! Pure offline official `pathofexile.com/trade2` URL builder and verified
//! PoE 2 `1.0` stat/category catalog (`O1`, 100% GGG ToS safe: zero HTTP calls,
//! zero scraping, zero `POESESSID`, pure local URL string construction).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::affix_thresholds::{AffixAvailability, evaluate_affix};
use crate::bonuses::ResistancePenaltyStage;
use crate::character_stats::{LevelPrecedenceSource, ResistanceKind, ResolvedLevelAndStage};
use crate::gear_paste::{EquippedItem, EquippedSlot};
use crate::model::{ArmorDefenseArchetype, GearSlot, GearSlotPriority, LevelBracket, PlayerStatus};

/// Default active PoE 2 `1.0` Trade2 league (verified 2026-12-27).
pub const DEFAULT_TRADE2_LEAGUE: &str = "Conquerors of Wraeclast";

/// Verified active PoE 2 `1.0` Trade2 leagues (`/api/trade2/data/leagues`).
pub const VERIFIED_TRADE2_LEAGUES: [&str; 4] = [
    "Conquerors of Wraeclast",
    "HC Conquerors of Wraeclast",
    "Standard",
    "Hardcore",
];

/// Strict URL prefix enforced by both the URL builder and browser launcher seam.
pub const TRADE2_SEARCH_URL_PREFIX: &str = "https://www.pathofexile.com/trade2/search/poe2/";

/// Maximum build priority stats (`#1-#6`) included in one Trade2 query (`V060`).
pub const MAX_BUILD_PRIORITY_STATS: usize = 6;

/// Maximum optional Good-to-Have fallback stats included in one Trade2 query (`V060`).
pub const MAX_GOOD_TO_HAVE_STATS: usize = 6;

/// Maximum combined stat filters emitted in one Trade2 stat group (`6 + 6 = 12`).
pub const MAX_TRADE2_STATS_PER_QUERY: usize = MAX_BUILD_PRIORITY_STATS + MAX_GOOD_TO_HAVE_STATS;

/// Match rule for Trade2 stat filter groups (`V060`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trade2CountMatchRule {
    /// Level-scaled safe `count` minimum via [`resolve_auto_count_min`].
    #[default]
    Auto,
    /// Explicit `"type": "count"` minimum clamped to `1..=N`.
    AtLeast(u8),
    /// Strict `"type": "and"` requiring every checked stat.
    StrictAnd,
}

fn serialize_clean_trade2_num<S>(val: &f64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    if !val.is_finite() {
        return serializer.serialize_i64(0);
    }
    let scaled = (val * 100.0).round() as i64;
    if scaled % 100 == 0 {
        serializer.serialize_i64(scaled / 100)
    } else {
        serializer.serialize_f64((scaled as f64) / 100.0)
    }
}

/// Clean-formatted per-stat `value.min` payload (`1500 -> 15`, `2910 -> 29.1`, `35 -> 0.35`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Trade2MinValue {
    #[serde(serialize_with = "serialize_clean_trade2_num")]
    pub min: f64,
}

impl Trade2MinValue {
    /// Builds a Trade2 stat minimum from fixed-point hundredths (`x100`).
    #[must_use]
    pub fn from_x100(x100: i32) -> Self {
        Self {
            min: f64::from(x100) / 100.0,
        }
    }
}

/// Persisted per-`(build_id, bracket.id, EquippedSlot)` Trade2 inspector preferences (`V060 F11`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trade2SlotUserPrefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_priority_indices: Option<Vec<usize>>,
    #[serde(default)]
    pub level_gate_disabled: bool,
    #[serde(default)]
    pub count_match_rule: Trade2CountMatchRule,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub min_overrides_x100: BTreeMap<String, Option<i32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_good_to_haves: Vec<String>,
}

/// Level-scaled safe default `count` minimum for `checked_count` stats at `clvl` (`V060 F10c`).
#[must_use]
pub fn resolve_auto_count_min(checked_count: usize, clvl: u8) -> Option<usize> {
    if checked_count == 0 {
        return None;
    }
    if checked_count <= 2 {
        return Some(1);
    }
    if clvl < 45 {
        Some(2.min(checked_count))
    } else if clvl < 65 {
        Some(checked_count.saturating_sub(3).clamp(2, 3))
    } else {
        Some(checked_count.saturating_sub(2).clamp(2, 4))
    }
}

/// Resolves `req_filters.lvl.max` preserving `v033` fallback and `Show All` bypass (`V060 F7, F10d`).
#[must_use]
pub fn resolve_req_level_max_from_effective(
    resolved: ResolvedLevelAndStage,
    bracket: Option<&LevelBracket>,
    cap_req_level: bool,
    level_gate_disabled: bool,
) -> Option<u8> {
    if !cap_req_level || level_gate_disabled {
        return None;
    }
    match resolved.source {
        LevelPrecedenceSource::OfflineManual => Some(resolved.level.clamp(1, 100)),
        LevelPrecedenceSource::Live | LevelPrecedenceSource::Seeded if resolved.level > 1 => {
            Some(resolved.level.clamp(1, 100))
        }
        // StageFallback or uninitialized Lv 1 with bound character_name: keep v033 bracket.max_level (< 90) fallback.
        _ => bracket
            .filter(|b| b.max_level < 90)
            .map(|b| b.max_level.max(1)),
    }
}

/// Resolves character level `clvl` (`1..=100`) used for affix roll-range / `Requires Lv X`
/// gating and gear staleness evaluation (`V060 F7`).
#[must_use]
pub fn resolve_affix_and_gear_level(
    resolved: ResolvedLevelAndStage,
    bracket: Option<&LevelBracket>,
) -> u8 {
    match resolved.source {
        LevelPrecedenceSource::OfflineManual => resolved.level.clamp(1, 100),
        LevelPrecedenceSource::Live | LevelPrecedenceSource::Seeded if resolved.level > 1 => {
            resolved.level.clamp(1, 100)
        }
        _ => bracket.map(|b| b.max_level.clamp(1, 100)).unwrap_or(100),
    }
}

fn synthesize_legacy_resolved_level(
    status: &PlayerStatus,
    bracket: Option<&LevelBracket>,
) -> ResolvedLevelAndStage {
    let stage = ResistancePenaltyStage::Act(1);
    if status.level > 1 {
        ResolvedLevelAndStage {
            level: status.level,
            stage,
            source: LevelPrecedenceSource::Live,
        }
    } else {
        ResolvedLevelAndStage {
            level: bracket.map(|b| b.min_level.max(1)).unwrap_or(1),
            stage,
            source: LevelPrecedenceSource::StageFallback,
        }
    }
}

/// Verified Trade2 seller status options (`/api/trade2/data/filters`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trade2Status {
    /// `"available"` — Instant Buyout and In Person.
    #[default]
    Available,
    /// `"securable"` — Instant Buyout only.
    Securable,
    /// `"onlineleague"` — In Person (Online in League).
    OnlineLeague,
    /// `"online"` — In Person (Online).
    Online,
    /// `"any"` — Any.
    Any,
}

impl Trade2Status {
    pub const ALL: [Trade2Status; 5] = [
        Trade2Status::Available,
        Trade2Status::Securable,
        Trade2Status::OnlineLeague,
        Trade2Status::Online,
        Trade2Status::Any,
    ];

    pub fn as_query_option(self) -> &'static str {
        match self {
            Trade2Status::Available => "available",
            Trade2Status::Securable => "securable",
            Trade2Status::OnlineLeague => "onlineleague",
            Trade2Status::Online => "online",
            Trade2Status::Any => "any",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Trade2Status::Available => "Instant Buyout & In Person",
            Trade2Status::Securable => "Instant Buyout Only",
            Trade2Status::OnlineLeague => "Online in League",
            Trade2Status::Online => "Online",
            Trade2Status::Any => "Any",
        }
    }
}

/// Verified Trade2 buyout price currency options (`/api/trade2/data/filters`, `PoE2-Trade2-Query-Spec.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trade2Currency {
    /// Omit `option` (Exalted Orb Equivalent).
    ExaltedEquivalent,
    /// `"exalted_divine"` — Exalted or Divine Orb.
    ExaltedDivine,
    /// `"aug"` — Orb of Augmentation.
    Aug,
    /// `"transmute"` — Orb of Transmutation.
    Transmute,
    #[default]
    Exalted,
    Regal,
    Chaos,
    Vaal,
    Alch,
    Divine,
    /// `"annul"` — Orb of Annulment.
    Annul,
    /// `"mirror"` — Mirror of Kalandra.
    Mirror,
}

impl Trade2Currency {
    pub const ALL: [Trade2Currency; 12] = [
        Trade2Currency::ExaltedEquivalent,
        Trade2Currency::ExaltedDivine,
        Trade2Currency::Aug,
        Trade2Currency::Transmute,
        Trade2Currency::Exalted,
        Trade2Currency::Regal,
        Trade2Currency::Chaos,
        Trade2Currency::Vaal,
        Trade2Currency::Alch,
        Trade2Currency::Divine,
        Trade2Currency::Annul,
        Trade2Currency::Mirror,
    ];

    pub fn as_query_option(self) -> Option<&'static str> {
        match self {
            Trade2Currency::ExaltedEquivalent => None,
            Trade2Currency::ExaltedDivine => Some("exalted_divine"),
            Trade2Currency::Aug => Some("aug"),
            Trade2Currency::Transmute => Some("transmute"),
            Trade2Currency::Exalted => Some("exalted"),
            Trade2Currency::Regal => Some("regal"),
            Trade2Currency::Chaos => Some("chaos"),
            Trade2Currency::Vaal => Some("vaal"),
            Trade2Currency::Alch => Some("alch"),
            Trade2Currency::Divine => Some("divine"),
            Trade2Currency::Annul => Some("annul"),
            Trade2Currency::Mirror => Some("mirror"),
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Trade2Currency::ExaltedEquivalent => "Exalted Equiv.",
            Trade2Currency::ExaltedDivine => "Exalted / Divine",
            Trade2Currency::Aug => "Orb of Augmentation",
            Trade2Currency::Transmute => "Orb of Transmutation",
            Trade2Currency::Exalted => "Exalted Orb",
            Trade2Currency::Regal => "Regal Orb",
            Trade2Currency::Chaos => "Chaos Orb",
            Trade2Currency::Vaal => "Vaal Orb",
            Trade2Currency::Alch => "Orb of Alchemy",
            Trade2Currency::Divine => "Divine Orb",
            Trade2Currency::Annul => "Orb of Annulment",
            Trade2Currency::Mirror => "Mirror of Kalandra",
        }
    }
}

/// Optional character attribute requirement caps emitted into `req_filters.str/dex/int.max` (`R10`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Trade2AttrCaps {
    pub max_str: Option<u32>,
    pub max_dex: Option<u32>,
    pub max_int: Option<u32>,
}

impl Trade2AttrCaps {
    pub fn is_empty(self) -> bool {
        self.max_str.is_none() && self.max_dex.is_none() && self.max_int.is_none()
    }
}

/// User-configurable official Trade2 search preferences persisted in `state.json`
/// (`STATE_SCHEMA_VERSION = 1` backward-compatible via `#[serde(default)]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trade2Settings {
    pub league: String,
    pub status: Trade2Status,
    pub max_buyout_amount: Option<u32>,
    pub max_buyout_currency: Trade2Currency,
    /// Optional Gold Fee cap (`trade_filters.filters.fee.max`) for Instant Buyout searches (`R10`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_gold_fee: Option<u32>,
    pub cap_req_level: bool,
    /// When `true`, caps `req_filters.str/dex/int.max` to the character's live Stat Tally (`R10`).
    #[serde(default)]
    pub cap_req_attributes: bool,
}

impl Default for Trade2Settings {
    fn default() -> Self {
        Self {
            league: DEFAULT_TRADE2_LEAGUE.to_string(),
            status: Trade2Status::Available,
            max_buyout_amount: None,
            max_buyout_currency: Trade2Currency::Exalted,
            max_gold_fee: None,
            cap_req_level: true,
            cap_req_attributes: false,
        }
    }
}

impl Trade2Settings {
    /// Returns the trimmed active league string, falling back to
    /// [`DEFAULT_TRADE2_LEAGUE`] when blank.
    pub fn effective_league(&self) -> &str {
        let trimmed = self.league.trim();
        if trimmed.is_empty() {
            DEFAULT_TRADE2_LEAGUE
        } else {
            trimmed
        }
    }
}

/// One build stat priority mapped to a verified official Trade2 stat ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedTrade2Stat {
    pub source_label: String,
    pub stat_id: &'static str,
    pub min_value_x100: Option<i32>,
}

/// Optional per-query parameters for official Trade2 URL generation (`v0.5.6` / `v0.5.8`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trade2QueryOptions {
    pub flex_target: Option<ResistanceKind>,
    pub attr_caps: Option<Trade2AttrCaps>,
    pub armor_defense: Option<ArmorDefenseArchetype>,
    /// Pre-resolved effective level & precedence source from `CompanionSession::active_effective_level_and_stage`.
    pub resolved_level: Option<ResolvedLevelAndStage>,
    /// Defaults to `false` (Level Gate ON). When `true` (`Show All`), omits `req_filters.lvl.max`
    /// and includes level-locked stats without gating.
    pub level_gate_disabled: bool,
    pub count_match_rule: Trade2CountMatchRule,
    /// Per-`stat_id` user minimum overrides in fixed-point hundredths (`x100`); `Some(None)` forces `Any`.
    pub stat_min_overrides: BTreeMap<String, Option<i32>>,
    /// Up to 6 optional Good-to-Have fallback stat phrases appended into the `6 + 6 = 12` stat pool.
    pub extra_good_to_have_stats: Vec<String>,
}

/// Complete deterministic output of a 1-click Trade2 URL build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trade2SearchPlan {
    pub url: String,
    pub payload_json: String,
    pub category_option: Option<&'static str>,
    pub req_level_max: Option<u8>,
    pub req_str_max: Option<u32>,
    pub req_dex_max: Option<u32>,
    pub req_int_max: Option<u32>,
    pub gold_fee_max: Option<u32>,
    pub armor_defense: Option<ArmorDefenseArchetype>,
    pub affix_eval_level: u8,
    pub count_min: Option<usize>,
    pub mapped_stats: Vec<MappedTrade2Stat>,
    pub unmapped_stats: Vec<String>,
    pub level_locked_stats: Vec<String>,
}

/// Pure zero-dependency RFC 3986 percent-encoder (`A-Z`, `a-z`, `0-9`, `-`, `_`, `.`, `~`
/// unencoded; all other UTF-8 bytes encoded as uppercase `%XX`; spaces as `%20`, never `+`).
pub fn rfc3986_percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len() + input.len() / 2);
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[(b >> 4) as usize]));
            out.push(char::from(HEX[(b & 0x0F) as usize]));
        }
    }
    out
}

/// Strips balanced parentheticals from a base hint cleanly (UTF-8 safe).
fn strip_balanced_parentheticals(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => depth = depth.saturating_add(1),
            ')' => {
                depth = depth.saturating_sub(1);
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

const WEAPON_SUBTYPE_KEYWORDS: &[(&str, &str)] = &[
    ("two-handed sword", "weapon.twosword"),
    ("two-handed mace", "weapon.twomace"),
    ("two-handed axe", "weapon.twoaxe"),
    ("two hand sword", "weapon.twosword"),
    ("two hand mace", "weapon.twomace"),
    ("two hand axe", "weapon.twoaxe"),
    ("quarterstaff", "weapon.warstaff"),
    ("greathammer", "weapon.twomace"),
    ("greatsword", "weapon.twosword"),
    ("greatclub", "weapon.twomace"),
    ("crossbow", "weapon.crossbow"),
    ("greataxe", "weapon.twoaxe"),
    ("shortbow", "weapon.bow"),
    ("stiletto", "weapon.dagger"),
    ("talisman", "weapon.talisman"),
    ("warstaff", "weapon.warstaff"),
    ("longbow", "weapon.bow"),
    ("piercer", "weapon.dagger"),
    ("breaker", "weapon.dagger"),
    ("sceptre", "weapon.sceptre"),
    ("dagger", "weapon.dagger"),
    ("hammer", "weapon.onemace"),
    ("knife", "weapon.dagger"),
    ("shank", "weapon.dagger"),
    ("skean", "weapon.dagger"),
    ("spear", "weapon.spear"),
    ("flail", "weapon.flail"),
    ("staff", "weapon.staff"),
    ("sword", "weapon.onesword"),
    ("claw", "weapon.claw"),
    ("kris", "weapon.dagger"),
    ("shiv", "weapon.dagger"),
    ("wand", "weapon.wand"),
    ("maul", "weapon.twomace"),
    ("mace", "weapon.onemace"),
    ("club", "weapon.onemace"),
    ("bow", "weapon.bow"),
    ("axe", "weapon.oneaxe"),
];

const OFFHAND_SUBTYPE_KEYWORDS: &[(&str, &str)] = &[
    ("crest shield", "armour.crestshield"),
    ("tower shield", "armour.towershield"),
    ("buckler", "armour.buckler"),
    ("quiver", "armour.quiver"),
    ("shield", "armour.shield"),
    ("focus", "armour.focus"),
    ("targe", "armour.targe"),
    ("foci", "armour.focus"),
];

fn match_longest_keyword(haystack: &str, table: &[(&str, &'static str)]) -> Option<&'static str> {
    let mut best: Option<(usize, &'static str)> = None;
    for &(kw, slug) in table {
        if haystack.contains(kw) {
            let len = kw.len();
            if best.is_none_or(|(best_len, _)| len > best_len) {
                best = Some((len, slug));
            }
        }
    }
    best.map(|(_, slug)| slug)
}

/// Resolves a verified Trade2 `type_filters.filters.category.option` slug for
/// `slot` and optional `recommended_base` hint.
///
/// Returns `None` only for unrecognized `Offhand` bases (so callers omit
/// `category` cleanly instead of emitting an invalid slug).
pub fn resolve_trade2_category(
    slot: GearSlot,
    recommended_base: Option<&str>,
) -> Option<&'static str> {
    match slot {
        GearSlot::Helmet => Some("armour.helmet"),
        GearSlot::BodyArmour => Some("armour.chest"),
        GearSlot::Gloves => Some("armour.gloves"),
        GearSlot::Boots => Some("armour.boots"),
        GearSlot::Amulet => Some("accessory.amulet"),
        GearSlot::Rings => Some("accessory.ring"),
        GearSlot::Belt => Some("accessory.belt"),
        GearSlot::Weapon => {
            let cleaned = recommended_base
                .map(strip_balanced_parentheticals)
                .unwrap_or_default()
                .to_ascii_lowercase();
            Some(match_longest_keyword(&cleaned, WEAPON_SUBTYPE_KEYWORDS).unwrap_or("weapon"))
        }
        GearSlot::Offhand => {
            let cleaned = recommended_base
                .map(strip_balanced_parentheticals)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if let Some(offhand_slug) = match_longest_keyword(&cleaned, OFFHAND_SUBTYPE_KEYWORDS) {
                return Some(offhand_slug);
            }
            match_longest_keyword(&cleaned, WEAPON_SUBTYPE_KEYWORDS)
        }
    }
}

/// Maps an exact PoE 2 `1.0` clipboard `Item Class:` string directly to its
/// live-verified official `pathofexile.com/trade2` category slug (`v0.3.2 F2`).
///
/// Always preferred over base-type keyword matching so Two-Handed bases such as
/// `Greathammer` (`Item Class: Two Hand Maces`) never collide with 1H keywords.
pub fn resolve_trade2_category_from_item_class(item_class: &str) -> Option<&'static str> {
    match item_class.trim().to_ascii_lowercase().as_str() {
        // Weapons
        "bows" | "bow" => Some("weapon.bow"),
        "crossbows" | "crossbow" => Some("weapon.crossbow"),
        "claws" | "claw" => Some("weapon.claw"),
        "daggers" | "dagger" => Some("weapon.dagger"),
        "one hand swords" | "one hand sword" | "one-handed swords" | "one-handed sword" => {
            Some("weapon.onesword")
        }
        "two hand swords" | "two hand sword" | "two-handed swords" | "two-handed sword" => {
            Some("weapon.twosword")
        }
        "one hand axes" | "one hand axe" | "one-handed axes" | "one-handed axe" => {
            Some("weapon.oneaxe")
        }
        "two hand axes" | "two hand axe" | "two-handed axes" | "two-handed axe" => {
            Some("weapon.twoaxe")
        }
        "one hand maces" | "one hand mace" | "one-handed maces" | "one-handed mace" => {
            Some("weapon.onemace")
        }
        "two hand maces" | "two hand mace" | "two-handed maces" | "two-handed mace" => {
            Some("weapon.twomace")
        }
        "quarterstaves" | "quarterstaff" | "warstaves" | "warstaff" => Some("weapon.warstaff"),
        "staves" | "staff" => Some("weapon.staff"),
        "wands" | "wand" => Some("weapon.wand"),
        "sceptres" | "sceptre" => Some("weapon.sceptre"),
        "spears" | "spear" => Some("weapon.spear"),
        "flails" | "flail" => Some("weapon.flail"),
        "talismans" | "talisman" => Some("weapon.talisman"),
        "fishing rods" | "fishing rod" => Some("weapon.rod"),
        "traps" | "trap" => Some("weapon.trap"),
        // Offhands
        "quivers" | "quiver" => Some("armour.quiver"),
        "bucklers" | "buckler" => Some("armour.buckler"),
        "foci" | "focus" | "focuses" => Some("armour.focus"),
        // Armour & Accessories
        "helmets" | "helmet" => Some("armour.helmet"),
        "body armours" | "body armour" => Some("armour.chest"),
        "gloves" => Some("armour.gloves"),
        "boots" => Some("armour.boots"),
        "amulets" | "amulet" => Some("accessory.amulet"),
        "rings" | "ring" => Some("accessory.ring"),
        "belts" | "belt" => Some("accessory.belt"),
        // Flasks & Charms
        "life flasks" | "life flask" => Some("flask.life"),
        "mana flasks" | "mana flask" => Some("flask.mana"),
        "charms" | "charm" => Some("flask.charm"),
        _ => None,
    }
}

fn resolve_equipped_item_category(slot: GearSlot, item: &EquippedItem) -> Option<&'static str> {
    // 1. Exact PoE 2 `Item Class:` mapping takes strict precedence over base-type keywords.
    if let Some(slug) = resolve_trade2_category_from_item_class(&item.item_class) {
        return Some(slug);
    }
    // 2. Shields refine to specific shield subtypes via base_type before generic `armour.shield`.
    if matches!(
        item.item_class.trim().to_ascii_lowercase().as_str(),
        "shields" | "shield"
    ) {
        let cleaned = strip_balanced_parentheticals(&item.base_type).to_ascii_lowercase();
        return Some(
            match_longest_keyword(&cleaned, OFFHAND_SUBTYPE_KEYWORDS).unwrap_or("armour.shield"),
        );
    }
    // 3. Fallback to base-type keyword matching only when `item_class` is absent or unmapped.
    resolve_trade2_category(slot, Some(&item.base_type))
}

/// Resolves a verified official PoE 2 `1.0` Trade2 `type_filters.filters.category.option`
/// slug for any of the 17 logical [`EquippedSlot`]s — including Weapon Set I/II,
/// all armor/jewelry, `LifeFlask` (`"flask.life"`), `ManaFlask` (`"flask.mana"`),
/// and `Charm1`–`Charm3` (`"flask.charm"`), verified live against
/// `pathofexile.com/api/trade2/data/filters`.
pub fn resolve_trade2_category_for_equipped_slot(
    slot: EquippedSlot,
    recommended_base: Option<&str>,
    equipped_item: Option<&EquippedItem>,
) -> Option<&'static str> {
    match slot {
        EquippedSlot::LifeFlask => Some("flask.life"),
        EquippedSlot::ManaFlask => Some("flask.mana"),
        EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => Some("flask.charm"),
        EquippedSlot::Weapon => {
            if let Some(base) = recommended_base {
                let resolved = resolve_trade2_category(GearSlot::Weapon, Some(base));
                if resolved != Some("weapon") {
                    return resolved;
                }
            }
            if let Some(item) = equipped_item
                && let Some(resolved) = resolve_equipped_item_category(GearSlot::Weapon, item)
            {
                return Some(resolved);
            }
            resolve_trade2_category(GearSlot::Weapon, recommended_base)
        }
        EquippedSlot::Weapon2 => {
            if let Some(item) = equipped_item {
                let resolved = resolve_equipped_item_category(GearSlot::Weapon, item);
                if resolved.is_some() && resolved != Some("weapon") {
                    return resolved;
                }
            }
            resolve_trade2_category(GearSlot::Weapon, recommended_base)
        }
        EquippedSlot::Offhand => {
            if let Some(resolved) = resolve_trade2_category(GearSlot::Offhand, recommended_base) {
                return Some(resolved);
            }
            equipped_item.and_then(|item| resolve_equipped_item_category(GearSlot::Offhand, item))
        }
        EquippedSlot::Offhand2 => {
            if let Some(item) = equipped_item
                && let Some(resolved) = resolve_equipped_item_category(GearSlot::Offhand, item)
            {
                return Some(resolved);
            }
            resolve_trade2_category(GearSlot::Offhand, recommended_base)
        }
        _ => slot
            .to_gear_slot()
            .and_then(|gs| resolve_trade2_category(gs, recommended_base)),
    }
}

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

fn parse_number_token(chars: &[char], start: usize) -> Option<usize> {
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

/// Replaces parenthesized numeric ranges `(A-B)` / `+(A-B)` and standalone
/// signed/unsigned numbers (`+100`, `+-1%`, `-2`, `30%`, `14`) with `#` / `+#`
/// using strictly char-indexed iteration (100% UTF-8 safe).
fn replace_numeric_tokens_with_hash(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < len {
        let prev_is_word = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');

        // 1. Optional sign(s) followed by parenthesized numeric range: `+(A-B)` or `(A-B)`.
        if !prev_is_word {
            let mut j = i;
            let mut had_sign = false;
            while j < len && matches!(chars[j], '+' | '-') {
                had_sign = true;
                j += 1;
            }
            if j < len && chars[j] == '(' {
                let k = j + 1;
                if let Some(after_a) = parse_number_token(&chars, k)
                    && after_a < len
                    && matches!(chars[after_a], '-' | '\u{2013}')
                    && let Some(after_b) = parse_number_token(&chars, after_a + 1)
                    && after_b < len
                    && chars[after_b] == ')'
                {
                    if had_sign {
                        out.push('+');
                    }
                    out.push('#');
                    i = after_b + 1;
                    continue;
                }
            }

            // 2. Optional sign(s) followed by numeric value: `+100`, `+-1%`, `-2`, `30%`, `14.5`.
            let mut s = i;
            let mut saw_sign = false;
            while s < len && matches!(chars[s], '+' | '-') {
                saw_sign = true;
                s += 1;
            }
            if let Some(after_num) = parse_number_token(&chars, s) {
                let next_is_word = after_num < len
                    && (chars[after_num].is_alphabetic() || chars[after_num] == '_');
                if !next_is_word {
                    if saw_sign {
                        out.push('+');
                    }
                    out.push('#');
                    i = after_num;
                    continue;
                }
            }
        }

        out.push(chars[i]);
        i += 1;
    }

    out
}

/// Shared stat phrase normalizer used by both `trade_search` and `gear_paste`.
///
/// Returns `(normalized_lowercase_key, prefer_local)`. Strictly UTF-8 safe.
pub fn normalize_stat_phrase(raw: &str) -> (String, bool) {
    let mut s = raw.trim();

    // Strip repeated leading `[Required]` / `[Optional]` tags.
    loop {
        if let Some(rest) = strip_ascii_prefix_ci(s, "[Required]") {
            s = rest.trim_start();
            continue;
        }
        if let Some(rest) = strip_ascii_prefix_ci(s, "[Optional]") {
            s = rest.trim_start();
            continue;
        }
        break;
    }

    // Strip leading `Pseudo ` prefix if present.
    if let Some(rest) = strip_ascii_prefix_ci(s, "Pseudo ") {
        s = rest.trim_start();
    }

    // Detect and strip trailing ` (local)`.
    let mut prefer_local = false;
    if let Some(rest) = strip_ascii_suffix_ci(s, " (local)") {
        prefer_local = true;
        s = rest.trim_end();
    } else if let Some(rest) = strip_ascii_suffix_ci(s, "(local)") {
        prefer_local = true;
        s = rest.trim_end();
    }

    let replaced = replace_numeric_tokens_with_hash(s);

    // Lowercase ASCII and collapse repeated whitespace.
    let mut normalized = String::with_capacity(replaced.len());
    let mut prev_space = false;
    for ch in replaced.chars() {
        if ch.is_whitespace() {
            if !normalized.is_empty() && !prev_space {
                normalized.push(' ');
                prev_space = true;
            }
        } else {
            normalized.push(ch.to_ascii_lowercase());
            prev_space = false;
        }
    }
    let normalized = normalized.trim_end().to_string();
    (normalized, prefer_local)
}

/// Complete 95-entry live-verified PoE 2 `1.0` Trade2 stat ID catalog
/// (`/api/trade2/data/stats`, verified 2026-12-27).
pub const VERIFIED_TRADE2_STAT_TABLE: &[(&str, bool, &str)] = &[
    // Core (6)
    ("# to maximum life", false, "pseudo.pseudo_total_life"),
    ("+# total maximum life", false, "pseudo.pseudo_total_life"),
    (
        "#% increased maximum life",
        false,
        "explicit.stat_983749596",
    ),
    ("# to maximum mana", false, "pseudo.pseudo_total_mana"),
    ("# to spirit", false, "explicit.stat_3981240776"),
    ("#% increased spirit", true, "explicit.stat_3984865854"),
    (
        "#% increased movement speed",
        false,
        "pseudo.pseudo_increased_movement_speed",
    ),
    // Resistances (8)
    (
        "+#% total resistance",
        false,
        "pseudo.pseudo_total_resistance",
    ),
    (
        "+#% total elemental resistance",
        false,
        "pseudo.pseudo_total_elemental_resistance",
    ),
    (
        "+#% total to all elemental resistances",
        false,
        "pseudo.pseudo_total_all_elemental_resistances",
    ),
    (
        "#% to all elemental resistances",
        false,
        "explicit.stat_2901986750",
    ),
    (
        "#% to fire resistance",
        false,
        "pseudo.pseudo_total_fire_resistance",
    ),
    (
        "#% to cold resistance",
        false,
        "pseudo.pseudo_total_cold_resistance",
    ),
    (
        "#% to lightning resistance",
        false,
        "pseudo.pseudo_total_lightning_resistance",
    ),
    (
        "#% to chaos resistance",
        false,
        "pseudo.pseudo_total_chaos_resistance",
    ),
    // Attributes (5)
    (
        "+# total attributes",
        false,
        "pseudo.pseudo_total_attributes",
    ),
    ("# to all attributes", false, "explicit.stat_1379411836"),
    ("# to strength", false, "pseudo.pseudo_total_strength"),
    ("# to dexterity", false, "pseudo.pseudo_total_dexterity"),
    (
        "# to intelligence",
        false,
        "pseudo.pseudo_total_intelligence",
    ),
    // Gem Levels (3)
    (
        "# to level of all projectile skills",
        false,
        "explicit.stat_1202301673",
    ),
    (
        "# to level of all melee skills",
        false,
        "explicit.stat_9187492",
    ),
    (
        "# to level of all minion skills",
        false,
        "explicit.stat_2162097452",
    ),
    // Offense (23)
    (
        "#% increased physical damage",
        true,
        "explicit.stat_1509134228",
    ),
    (
        "adds # to # physical damage",
        true,
        "explicit.stat_1940865751",
    ),
    ("adds # to # cold damage", true, "explicit.stat_1037193709"),
    (
        "adds # to # lightning damage",
        true,
        "explicit.stat_3336890334",
    ),
    (
        "adds # to # physical damage to attacks",
        false,
        "explicit.stat_3032590688",
    ),
    (
        "adds # to # cold damage to attacks",
        false,
        "explicit.stat_4067062424",
    ),
    (
        "adds # to # fire damage to attacks",
        false,
        "explicit.stat_1573130764",
    ),
    (
        "adds # to # lightning damage to attacks",
        false,
        "explicit.stat_1754445556",
    ),
    ("#% increased attack speed", true, "explicit.stat_210067635"),
    (
        "#% increased attack speed",
        false,
        "explicit.stat_681332047",
    ),
    (
        "#% increased critical hit chance",
        true,
        "explicit.stat_2375316951",
    ),
    (
        "#% increased critical hit chance",
        false,
        "explicit.stat_587431675",
    ),
    ("#% to critical hit chance", true, "explicit.stat_518292764"),
    (
        "#% increased critical hit chance for attacks",
        false,
        "explicit.stat_2194114101",
    ),
    (
        "#% increased critical damage bonus",
        false,
        "explicit.stat_3556824919",
    ),
    (
        "#% increased critical damage bonus for attack damage",
        false,
        "explicit.stat_3714003708",
    ),
    (
        "#% increased damage with bow skills",
        false,
        "explicit.stat_1241625305",
    ),
    (
        "#% increased elemental damage with attacks",
        false,
        "explicit.stat_387439868",
    ),
    ("# to accuracy rating", true, "explicit.stat_691932474"),
    ("# to accuracy rating", false, "explicit.stat_803737631"),
    (
        "bow attacks fire # additional arrows",
        false,
        "explicit.stat_3885405204",
    ),
    (
        "critical strikes have culling strike",
        false,
        "explicit.stat_2996445420",
    ),
    (
        "gain # mana per enemy killed",
        false,
        "explicit.stat_1368271171",
    ),
    // Defences (17)
    (
        "#% increased evasion rating",
        true,
        "explicit.stat_124859000",
    ),
    (
        "#% increased evasion rating",
        false,
        "explicit.stat_2106365538",
    ),
    ("# to evasion rating", true, "explicit.stat_53045048"),
    ("# to evasion rating", false, "explicit.stat_2144192055"),
    (
        "# to maximum energy shield",
        true,
        "explicit.stat_4052037485",
    ),
    (
        "# to maximum energy shield",
        false,
        "pseudo.pseudo_total_energy_shield",
    ),
    (
        "#% increased energy shield",
        true,
        "explicit.stat_4015621042",
    ),
    (
        "#% increased maximum energy shield",
        false,
        "explicit.stat_2482852589",
    ),
    (
        "#% total increased maximum energy shield",
        false,
        "pseudo.pseudo_increased_energy_shield",
    ),
    (
        "#% increased evasion and energy shield",
        true,
        "explicit.stat_1999113824",
    ),
    (
        "#% increased armour and energy shield",
        true,
        "explicit.stat_3321629045",
    ),
    ("# to armour", false, "explicit.stat_809229260"),
    (
        "#% increased global armour, evasion and energy shield",
        false,
        "explicit.stat_1177404658",
    ),
    (
        "#% increased block chance",
        true,
        "explicit.stat_2481353198",
    ),
    (
        "gain deflection rating equal to #% of evasion rating",
        false,
        "explicit.stat_3033371881",
    ),
    (
        "#% of elemental damage taken recouped as energy shield",
        false,
        "explicit.stat_2896115339",
    ),
    ("# to maximum darkness", false, "explicit.stat_1953405407"),
    // Minions (17)
    (
        "allies in your presence deal #% increased damage",
        false,
        "explicit.stat_1798257884",
    ),
    (
        "allies in your presence deal # to # added attack physical damage",
        false,
        "explicit.stat_1574590649",
    ),
    (
        "allies in your presence deal # to # added attack lightning damage",
        false,
        "explicit.stat_2854751904",
    ),
    (
        "allies in your presence deal # to # added attack cold damage",
        false,
        "explicit.stat_2347036682",
    ),
    (
        "allies in your presence deal # to # added attack fire damage",
        false,
        "explicit.stat_849987426",
    ),
    (
        "allies in your presence have #% increased attack speed",
        false,
        "explicit.stat_1998951374",
    ),
    (
        "allies in your presence have #% increased critical damage bonus",
        false,
        "explicit.stat_3057012405",
    ),
    (
        "allies in your presence gain #% of damage as extra chaos damage",
        false,
        "explicit.stat_4258251165",
    ),
    (
        "#% increased presence area of effect",
        false,
        "explicit.stat_101878827",
    ),
    (
        "minions deal #% increased damage",
        false,
        "explicit.stat_1589917703",
    ),
    (
        "minions have #% increased attack and cast speed",
        false,
        "explicit.stat_3091578504",
    ),
    (
        "minions have #% increased critical damage bonus",
        false,
        "explicit.stat_1854213750",
    ),
    (
        "minions have #% increased critical hit chance",
        false,
        "explicit.stat_491450213",
    ),
    (
        "minions have #% increased maximum life",
        false,
        "explicit.stat_770672621",
    ),
    (
        "minions have #% to all elemental resistances",
        false,
        "explicit.stat_1423639565",
    ),
    (
        "minions' strikes have melee splash",
        false,
        "explicit.stat_3249412463",
    ),
    (
        "#% chance to gain archon of undeath when you create an offering",
        false,
        "explicit.stat_933355817",
    ),
    // Utility (5)
    (
        "#% increased rarity of items found",
        false,
        "explicit.stat_3917489142",
    ),
    (
        "#% increased charm effect duration",
        false,
        "explicit.stat_1389754388",
    ),
    (
        "#% increased chill duration on enemies",
        false,
        "explicit.stat_3485067555",
    ),
    (
        "#% increased flask life recovery rate",
        false,
        "explicit.stat_51994685",
    ),
    ("immune to chill", false, "explicit.stat_3510243006"),
    // Imported (11)
    (
        "#% increased spell damage",
        false,
        "explicit.stat_2974417149",
    ),
    ("#% increased cast speed", false, "explicit.stat_2891184298"),
    (
        "#% increased mana regeneration rate",
        false,
        "explicit.stat_789117908",
    ),
    ("adds # to # fire damage", true, "explicit.stat_709508406"),
    (
        "# to level of all spell skills",
        false,
        "explicit.stat_124131830",
    ),
    (
        "# to level of all fire spell skills",
        false,
        "explicit.stat_591105508",
    ),
    (
        "# to level of all cold spell skills",
        false,
        "explicit.stat_2254480358",
    ),
    (
        "# to level of all lightning spell skills",
        false,
        "explicit.stat_1545858329",
    ),
    (
        "# to level of all chaos spell skills",
        false,
        "explicit.stat_4226189338",
    ),
    (
        "# to level of all physical spell skills",
        false,
        "explicit.stat_1600707273",
    ),
    (
        "# to level of all attack skills",
        false,
        "explicit.stat_3035140377",
    ),
];

fn lookup_exact(key: &str, prefer_local: bool) -> Option<&'static str> {
    VERIFIED_TRADE2_STAT_TABLE
        .iter()
        .find(|&&(k, is_local, _)| k == key && is_local == prefer_local)
        .map(|&(_, _, id)| id)
}

/// Maps a raw stat priority phrase to a live-verified Trade2 stat ID.
pub fn resolve_trade2_stat_id(raw: &str) -> Option<&'static str> {
    let (normalized, prefer_local) = normalize_stat_phrase(raw);
    if normalized.is_empty() {
        return None;
    }

    let alt_key = normalized.strip_prefix('+');
    let plus_key = (!normalized.starts_with('+')).then(|| format!("+{normalized}"));

    // 1. Exact `(key, prefer_local)`.
    if let Some(id) = lookup_exact(&normalized, prefer_local) {
        return Some(id);
    }
    if let Some(stripped) = alt_key
        && let Some(id) = lookup_exact(stripped, prefer_local)
    {
        return Some(id);
    }
    if let Some(with_plus) = &plus_key
        && let Some(id) = lookup_exact(with_plus, prefer_local)
    {
        return Some(id);
    }

    // 2. Fallback to opposite locality (`prefer_local == true` -> `false`, or single-entry local stat).
    let fallback_local = !prefer_local;
    if let Some(id) = lookup_exact(&normalized, fallback_local) {
        return Some(id);
    }
    if let Some(stripped) = alt_key
        && let Some(id) = lookup_exact(stripped, fallback_local)
    {
        return Some(id);
    }
    if let Some(with_plus) = &plus_key
        && let Some(id) = lookup_exact(with_plus, fallback_local)
    {
        return Some(id);
    }

    None
}

// ---------------------------------------------------------------------------
// Internal JSON payload wire structs matching official GGG Trade2 schema
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct Trade2QueryPayload<'a> {
    query: Trade2Query<'a>,
    sort: Trade2Sort<'a>,
}

#[derive(Serialize)]
struct Trade2Query<'a> {
    status: OptionObj<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stats: Option<Vec<Trade2StatGroup<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filters: Option<Trade2Filters<'a>>,
}

#[derive(Serialize)]
struct OptionObj<'a> {
    option: &'a str,
}

#[derive(Serialize)]
struct Trade2StatGroup<'a> {
    #[serde(rename = "type")]
    group_type: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Trade2CountMinValue>,
    filters: Vec<Trade2StatFilter<'a>>,
}

#[derive(Serialize)]
struct Trade2CountMinValue {
    min: usize,
}

#[derive(Serialize)]
struct Trade2StatFilter<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Trade2MinValue>,
}

#[derive(Serialize)]
struct Trade2Filters<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    type_filters: Option<TypeFiltersBlock<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    equipment_filters: Option<EquipmentFiltersBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    req_filters: Option<ReqFiltersBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trade_filters: Option<TradeFiltersBlock<'a>>,
}

#[derive(Serialize)]
struct EquipmentFiltersBlock {
    filters: EquipmentFiltersInner,
}

#[derive(Serialize)]
struct EquipmentFiltersInner {
    #[serde(skip_serializing_if = "Option::is_none")]
    ar: Option<EquipmentMinMaxFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ev: Option<EquipmentMinMaxFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    es: Option<EquipmentMinMaxFilter>,
}

#[derive(Serialize)]
struct EquipmentMinMaxFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<u32>,
}

fn is_core_armour_trade2_category(category_option: Option<&str>) -> bool {
    matches!(
        category_option,
        Some("armour.helmet" | "armour.chest" | "armour.gloves" | "armour.boots")
    )
}

fn build_equipment_filters(
    category_option: Option<&str>,
    armor_defense: Option<ArmorDefenseArchetype>,
) -> (Option<EquipmentFiltersBlock>, Option<ArmorDefenseArchetype>) {
    if !is_core_armour_trade2_category(category_option) {
        return (None, None);
    }
    let Some(archetype) = armor_defense else {
        return (None, None);
    };
    let min_one = Some(EquipmentMinMaxFilter {
        min: Some(1),
        max: None,
    });
    let max_zero = Some(EquipmentMinMaxFilter {
        min: None,
        max: Some(0),
    });
    let inner = match archetype {
        ArmorDefenseArchetype::Armour => EquipmentFiltersInner {
            ar: min_one,
            ev: max_zero,
            es: Some(EquipmentMinMaxFilter {
                min: None,
                max: Some(0),
            }),
        },
        ArmorDefenseArchetype::Evasion => EquipmentFiltersInner {
            ar: max_zero,
            ev: min_one,
            es: Some(EquipmentMinMaxFilter {
                min: None,
                max: Some(0),
            }),
        },
        ArmorDefenseArchetype::EnergyShield => EquipmentFiltersInner {
            ar: max_zero,
            ev: Some(EquipmentMinMaxFilter {
                min: None,
                max: Some(0),
            }),
            es: min_one,
        },
        ArmorDefenseArchetype::EvasionEnergyShield => EquipmentFiltersInner {
            ar: max_zero,
            ev: min_one,
            es: Some(EquipmentMinMaxFilter {
                min: Some(1),
                max: None,
            }),
        },
        ArmorDefenseArchetype::ArmourEvasion => EquipmentFiltersInner {
            ar: min_one,
            ev: Some(EquipmentMinMaxFilter {
                min: Some(1),
                max: None,
            }),
            es: max_zero,
        },
        ArmorDefenseArchetype::ArmourEnergyShield => EquipmentFiltersInner {
            ar: min_one,
            ev: max_zero,
            es: Some(EquipmentMinMaxFilter {
                min: Some(1),
                max: None,
            }),
        },
        ArmorDefenseArchetype::Any => return (None, None),
    };
    (
        Some(EquipmentFiltersBlock { filters: inner }),
        Some(archetype),
    )
}

#[derive(Serialize)]
struct TypeFiltersBlock<'a> {
    filters: TypeFiltersInner<'a>,
}

#[derive(Serialize)]
struct TypeFiltersInner<'a> {
    category: OptionObj<'a>,
}

#[derive(Serialize)]
struct ReqFiltersBlock {
    filters: ReqFiltersInner,
}

#[derive(Serialize)]
struct ReqFiltersInner {
    #[serde(skip_serializing_if = "Option::is_none")]
    lvl: Option<MaxLvlFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    str: Option<MaxU32Filter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dex: Option<MaxU32Filter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    int: Option<MaxU32Filter>,
}

#[derive(Serialize)]
struct MaxLvlFilter {
    max: u8,
}

#[derive(Serialize)]
struct MaxU32Filter {
    max: u32,
}

#[derive(Serialize)]
struct TradeFiltersBlock<'a> {
    filters: TradeFiltersInner<'a>,
}

#[derive(Serialize)]
struct TradeFiltersInner<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    price: Option<TradePriceFilter<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fee: Option<MaxU32Filter>,
}

#[derive(Serialize)]
struct TradePriceFilter<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    option: Option<&'a str>,
    max: u32,
}

#[derive(Serialize)]
struct Trade2Sort<'a> {
    price: &'a str,
}

fn build_trade_filters(settings: &Trade2Settings) -> Option<TradeFiltersBlock<'static>> {
    let price = settings
        .max_buyout_amount
        .filter(|&n| n > 0)
        .map(|max| TradePriceFilter {
            option: settings.max_buyout_currency.as_query_option(),
            max,
        });
    let fee = settings
        .max_gold_fee
        .filter(|&n| n > 0)
        .map(|max| MaxU32Filter { max });
    if price.is_none() && fee.is_none() {
        return None;
    }
    Some(TradeFiltersBlock {
        filters: TradeFiltersInner { price, fee },
    })
}

fn assemble_trade2_url(settings: &Trade2Settings, payload_json: &str) -> String {
    let encoded_league = rfc3986_percent_encode(settings.effective_league());
    let encoded_query = rfc3986_percent_encode(payload_json);
    format!("{TRADE2_SEARCH_URL_PREFIX}{encoded_league}?q={encoded_query}")
}

/// Returns `true` when a priority stat line represents a generic elemental or
/// all-resistance priority that should auto-flex to the player's lowest
/// uncapped resistance (`01-Spec.md` `A7`). Specific single-element priorities
/// (`Fire`, `Cold`, `Lightning`, `Chaos`) and minion resistances return `false`.
pub fn is_generic_elemental_resistance_priority(stat: &str) -> bool {
    let lower = stat.to_ascii_lowercase();
    if lower.contains("minion")
        || lower.contains("fire")
        || lower.contains("cold")
        || lower.contains("lightning")
        || lower.contains("chaos")
    {
        return false;
    }
    if let Some(id) = resolve_trade2_stat_id(stat)
        && matches!(
            id,
            "pseudo.pseudo_total_resistance"
                | "pseudo.pseudo_total_elemental_resistance"
                | "pseudo.pseudo_total_all_elemental_resistances"
                | "explicit.stat_2901986750"
        )
    {
        return true;
    }
    let trimmed = lower.trim();
    trimmed.contains("elemental res")
        || trimmed.contains("all res")
        || trimmed == "resistances"
        || trimmed == "resists"
        || trimmed == "resistance"
}

fn build_trade2_plan_internal(
    category_option: Option<&'static str>,
    ranked_stats: &[String],
    req_level_max: Option<u8>,
    affix_eval_level: u8,
    settings: &Trade2Settings,
    options: Trade2QueryOptions,
) -> Trade2SearchPlan {
    let flex_target = options.flex_target;
    let attr_caps = options.attr_caps;
    let mut mapped_stats = Vec::new();
    let mut unmapped_stats = Vec::new();
    let mut level_locked_stats = Vec::new();
    let mut seen_ids: HashSet<&'static str> = HashSet::new();

    let mut process_stat = |raw_stat: &String,
                            bucket_count: &mut usize,
                            bucket_cap: usize,
                            record_unmapped: bool,
                            allow_resistance_flex: bool| {
        let resolved = if allow_resistance_flex
            && let Some(target) = flex_target
            && is_generic_elemental_resistance_priority(raw_stat)
        {
            Some((
                target.trade2_stat_id(),
                format!("{raw_stat} -> {}", target.display_name()),
            ))
        } else {
            resolve_trade2_stat_id(raw_stat).map(|id| (id, raw_stat.clone()))
        };
        match resolved {
            Some((stat_id, source_label)) => {
                if !seen_ids.insert(stat_id) {
                    return;
                }
                let availability = category_option
                    .map(|slug| evaluate_affix(stat_id, slug, affix_eval_level))
                    .unwrap_or(AffixAvailability::Unknown);
                if !options.level_gate_disabled && availability.is_locked() {
                    level_locked_stats.push(source_label);
                    return;
                }
                if *bucket_count >= bucket_cap || mapped_stats.len() >= MAX_TRADE2_STATS_PER_QUERY {
                    return;
                }
                let min_value_x100 = match options.stat_min_overrides.get(stat_id) {
                    Some(explicit_override) => *explicit_override,
                    None => availability.recommended_min_x100(),
                };
                *bucket_count += 1;
                mapped_stats.push(MappedTrade2Stat {
                    source_label,
                    stat_id,
                    min_value_x100,
                });
            }
            None => {
                if record_unmapped {
                    unmapped_stats.push(raw_stat.clone());
                }
            }
        }
    };

    // Hard 6 + 6 = 12 partition (`F10e`): cap ranked priorities at 6 and Good-to-Haves at 6.
    // NB-A: Resistance Auto-Flex applies to generic build priority stats only; Good-to-Have
    // items like Amulet/Shield "#% to all Elemental Resistances" keep their exact stat ID.
    let mut priority_count = 0usize;
    for raw_stat in ranked_stats.iter().take(MAX_BUILD_PRIORITY_STATS) {
        process_stat(
            raw_stat,
            &mut priority_count,
            MAX_BUILD_PRIORITY_STATS,
            true,
            true,
        );
    }
    let mut gth_count = 0usize;
    for raw_stat in options
        .extra_good_to_have_stats
        .iter()
        .take(MAX_GOOD_TO_HAVE_STATS)
    {
        process_stat(
            raw_stat,
            &mut gth_count,
            MAX_GOOD_TO_HAVE_STATS,
            false,
            false,
        );
    }

    let (stats, count_min) = if mapped_stats.is_empty() {
        (None, None)
    } else {
        let filters: Vec<Trade2StatFilter<'_>> = mapped_stats
            .iter()
            .map(|m| Trade2StatFilter {
                id: m.stat_id,
                value: m.min_value_x100.map(Trade2MinValue::from_x100),
            })
            .collect();
        let n = filters.len();
        match options.count_match_rule {
            Trade2CountMatchRule::StrictAnd => (
                Some(vec![Trade2StatGroup {
                    group_type: "and",
                    value: None,
                    filters,
                }]),
                None,
            ),
            Trade2CountMatchRule::AtLeast(k) => {
                let min = (k as usize).clamp(1, n);
                (
                    Some(vec![Trade2StatGroup {
                        group_type: "count",
                        value: Some(Trade2CountMinValue { min }),
                        filters,
                    }]),
                    Some(min),
                )
            }
            Trade2CountMatchRule::Auto => {
                let min = resolve_auto_count_min(n, affix_eval_level).unwrap_or(1);
                (
                    Some(vec![Trade2StatGroup {
                        group_type: "count",
                        value: Some(Trade2CountMinValue { min }),
                        filters,
                    }]),
                    Some(min),
                )
            }
        }
    };

    let type_filters = category_option.map(|option| TypeFiltersBlock {
        filters: TypeFiltersInner {
            category: OptionObj { option },
        },
    });
    let (equipment_filters, applied_armor_defense) =
        build_equipment_filters(category_option, options.armor_defense);
    let effective_caps = attr_caps.unwrap_or_default();
    let req_str_max = effective_caps.max_str;
    let req_dex_max = effective_caps.max_dex;
    let req_int_max = effective_caps.max_int;
    let req_filters = if req_level_max.is_some()
        || req_str_max.is_some()
        || req_dex_max.is_some()
        || req_int_max.is_some()
    {
        Some(ReqFiltersBlock {
            filters: ReqFiltersInner {
                lvl: req_level_max.map(|max| MaxLvlFilter { max }),
                str: req_str_max.map(|max| MaxU32Filter { max }),
                dex: req_dex_max.map(|max| MaxU32Filter { max }),
                int: req_int_max.map(|max| MaxU32Filter { max }),
            },
        })
    } else {
        None
    };
    let gold_fee_max = settings.max_gold_fee.filter(|&n| n > 0);
    let trade_filters = build_trade_filters(settings);

    let filters = if type_filters.is_some()
        || equipment_filters.is_some()
        || req_filters.is_some()
        || trade_filters.is_some()
    {
        Some(Trade2Filters {
            type_filters,
            equipment_filters,
            req_filters,
            trade_filters,
        })
    } else {
        None
    };

    let payload = Trade2QueryPayload {
        query: Trade2Query {
            status: OptionObj {
                option: settings.status.as_query_option(),
            },
            name: None,
            stats,
            filters,
        },
        sort: Trade2Sort { price: "asc" },
    };

    let payload_json =
        serde_json::to_string(&payload).expect("Trade2QueryPayload serialization is infallible");
    let url = assemble_trade2_url(settings, &payload_json);

    Trade2SearchPlan {
        url,
        payload_json,
        category_option,
        req_level_max,
        req_str_max,
        req_dex_max,
        req_int_max,
        gold_fee_max,
        armor_defense: applied_armor_defense,
        affix_eval_level,
        count_min,
        mapped_stats,
        unmapped_stats,
        level_locked_stats,
    }
}

/// Builds a deterministic official Trade2 search URL for one gear slot
/// priority card with full [`Trade2QueryOptions`] (Resistance Auto-Flex,
/// Str/Dex/Int caps, Armor Defense Archetype, level gating, min overrides,
/// and Good-to-Have stats) (`v0.5.6` / `v0.5.8`).
pub fn build_trade2_slot_search_with_query_options(
    priority: &GearSlotPriority,
    bracket: &LevelBracket,
    status: &PlayerStatus,
    settings: &Trade2Settings,
    options: Trade2QueryOptions,
) -> Trade2SearchPlan {
    let category_option =
        resolve_trade2_category(priority.slot, priority.recommended_base.as_deref());
    let resolved = options
        .resolved_level
        .unwrap_or_else(|| synthesize_legacy_resolved_level(status, Some(bracket)));
    let req_level_max = resolve_req_level_max_from_effective(
        resolved,
        Some(bracket),
        settings.cap_req_level,
        options.level_gate_disabled,
    );
    let affix_eval_level = resolve_affix_and_gear_level(resolved, Some(bracket));
    build_trade2_plan_internal(
        category_option,
        &priority.ranked_stats,
        req_level_max,
        affix_eval_level,
        settings,
        options,
    )
}

/// Builds a deterministic official Trade2 search URL for one gear slot
/// priority card with optional Resistance Auto-Flex and Str/Dex/Int caps (`R10`).
pub fn build_trade2_slot_search_with_options(
    priority: &GearSlotPriority,
    bracket: &LevelBracket,
    status: &PlayerStatus,
    settings: &Trade2Settings,
    flex_target: Option<ResistanceKind>,
    attr_caps: Option<Trade2AttrCaps>,
) -> Trade2SearchPlan {
    build_trade2_slot_search_with_query_options(
        priority,
        bracket,
        status,
        settings,
        Trade2QueryOptions {
            flex_target,
            attr_caps,
            ..Default::default()
        },
    )
}

/// Builds a deterministic official Trade2 search URL for one gear slot
/// priority card in the active bracket with optional Resistance Auto-Flex (`v0.5.0`).
pub fn build_trade2_slot_search_with_flex(
    priority: &GearSlotPriority,
    bracket: &LevelBracket,
    status: &PlayerStatus,
    settings: &Trade2Settings,
    flex_target: Option<ResistanceKind>,
) -> Trade2SearchPlan {
    build_trade2_slot_search_with_options(priority, bracket, status, settings, flex_target, None)
}

/// Builds a deterministic official Trade2 search URL for one gear slot
/// priority card in the active bracket.
pub fn build_trade2_slot_search(
    priority: &GearSlotPriority,
    bracket: &LevelBracket,
    status: &PlayerStatus,
    settings: &Trade2Settings,
) -> Trade2SearchPlan {
    build_trade2_slot_search_with_options(priority, bracket, status, settings, None, None)
}

/// Returns whether a Trade2 search for `slot` should include the build's
/// ranked priority stats (`gp.ranked_stats`).
///
/// For Weapon Set II (`Weapon2` / `Offhand2`), Set I build-specific weapon stats
/// are omitted whenever the equipped Set II item belongs to a different Trade2
/// category (e.g. a Bow build swapping to a Wand/Staff) so the user is not
/// locked into incompatible weapon-type mods.
pub fn trade2_slot_uses_priority_stats(
    slot: EquippedSlot,
    priority: &GearSlotPriority,
    equipped_item: Option<&EquippedItem>,
) -> bool {
    match slot {
        EquippedSlot::Weapon2 | EquippedSlot::Offhand2 => {
            let category_option = resolve_trade2_category_for_equipped_slot(
                slot,
                priority.recommended_base.as_deref(),
                equipped_item,
            );
            let set1_cat =
                resolve_trade2_category(priority.slot, priority.recommended_base.as_deref());
            equipped_item.is_none() || category_option == set1_cat
        }
        _ => true,
    }
}

/// Builds a deterministic official Trade2 search URL for ANY of the 17 logical
/// [`EquippedSlot`]s with full [`Trade2QueryOptions`] (Resistance Auto-Flex,
/// Str/Dex/Int caps, and per-build Armor Defense Archetype) (`v0.5.6`).
pub fn build_trade2_equipped_slot_search_with_query_options(
    slot: EquippedSlot,
    bracket: Option<&LevelBracket>,
    equipped_item: Option<&EquippedItem>,
    status: &PlayerStatus,
    settings: &Trade2Settings,
    options: Trade2QueryOptions,
) -> Trade2SearchPlan {
    let priority = slot
        .to_gear_slot()
        .and_then(|gs| bracket.and_then(|b| b.gear_priorities.iter().find(|gp| gp.slot == gs)));
    let recommended_base = priority.and_then(|gp| gp.recommended_base.as_deref());
    let category_option =
        resolve_trade2_category_for_equipped_slot(slot, recommended_base, equipped_item);
    let resolved = options
        .resolved_level
        .unwrap_or_else(|| synthesize_legacy_resolved_level(status, bracket));
    let req_level_max = resolve_req_level_max_from_effective(
        resolved,
        bracket,
        settings.cap_req_level,
        options.level_gate_disabled,
    );
    let affix_eval_level = resolve_affix_and_gear_level(resolved, bracket);

    let use_priority_stats =
        priority.is_some_and(|gp| trade2_slot_uses_priority_stats(slot, gp, equipped_item));
    let ranked_stats: &[String] = if use_priority_stats {
        priority.map(|gp| gp.ranked_stats.as_slice()).unwrap_or(&[])
    } else {
        &[]
    };

    build_trade2_plan_internal(
        category_option,
        ranked_stats,
        req_level_max,
        affix_eval_level,
        settings,
        options,
    )
}

/// Builds a deterministic official Trade2 search URL for ANY of the 17 logical
/// [`EquippedSlot`]s with optional Resistance Auto-Flex and Str/Dex/Int caps (`R10`).
pub fn build_trade2_equipped_slot_search_with_options(
    slot: EquippedSlot,
    bracket: Option<&LevelBracket>,
    equipped_item: Option<&EquippedItem>,
    status: &PlayerStatus,
    settings: &Trade2Settings,
    flex_target: Option<ResistanceKind>,
    attr_caps: Option<Trade2AttrCaps>,
) -> Trade2SearchPlan {
    build_trade2_equipped_slot_search_with_query_options(
        slot,
        bracket,
        equipped_item,
        status,
        settings,
        Trade2QueryOptions {
            flex_target,
            attr_caps,
            ..Default::default()
        },
    )
}

/// Builds a deterministic official Trade2 search URL for ANY of the 17 logical
/// [`EquippedSlot`]s with optional Resistance Auto-Flex (`v0.5.0`).
pub fn build_trade2_equipped_slot_search_with_flex(
    slot: EquippedSlot,
    bracket: Option<&LevelBracket>,
    equipped_item: Option<&EquippedItem>,
    status: &PlayerStatus,
    settings: &Trade2Settings,
    flex_target: Option<ResistanceKind>,
) -> Trade2SearchPlan {
    build_trade2_equipped_slot_search_with_options(
        slot,
        bracket,
        equipped_item,
        status,
        settings,
        flex_target,
        None,
    )
}

/// Builds a deterministic official Trade2 search URL for ANY of the 17 logical
/// [`EquippedSlot`]s (Weapon Set I/II, armor/jewelry, `LifeFlask`, `ManaFlask`,
/// `Charm1`–`Charm3`), even when no bracket gear priority exists for that slot.
pub fn build_trade2_equipped_slot_search(
    slot: EquippedSlot,
    bracket: Option<&LevelBracket>,
    equipped_item: Option<&EquippedItem>,
    status: &PlayerStatus,
    settings: &Trade2Settings,
) -> Trade2SearchPlan {
    build_trade2_equipped_slot_search_with_options(
        slot,
        bracket,
        equipped_item,
        status,
        settings,
        None,
        None,
    )
}

/// Builds a deterministic official Trade2 search URL for an exact leveling
/// unique name (omitting `stats`, `type_filters`, and `req_filters`).
pub fn build_trade2_unique_search(
    unique_name: &str,
    settings: &Trade2Settings,
) -> Trade2SearchPlan {
    let trimmed_name = unique_name.trim();
    let gold_fee_max = settings.max_gold_fee.filter(|&n| n > 0);
    let trade_filters = build_trade_filters(settings);
    let filters = trade_filters.map(|tf| Trade2Filters {
        type_filters: None,
        equipment_filters: None,
        req_filters: None,
        trade_filters: Some(tf),
    });

    let payload = Trade2QueryPayload {
        query: Trade2Query {
            status: OptionObj {
                option: settings.status.as_query_option(),
            },
            name: (!trimmed_name.is_empty()).then_some(trimmed_name),
            stats: None,
            filters,
        },
        sort: Trade2Sort { price: "asc" },
    };

    let payload_json =
        serde_json::to_string(&payload).expect("Trade2QueryPayload serialization is infallible");
    let url = assemble_trade2_url(settings, &payload_json);

    Trade2SearchPlan {
        url,
        payload_json,
        category_option: None,
        req_level_max: None,
        req_str_max: None,
        req_dex_max: None,
        req_int_max: None,
        gold_fee_max,
        armor_defense: None,
        affix_eval_level: 100,
        count_min: None,
        mapped_stats: Vec::new(),
        unmapped_stats: Vec::new(),
        level_locked_stats: Vec::new(),
    }
}

fn title_case_stat_phrase(phrase: &str) -> String {
    const LOWER_WORDS: &[&str] = &[
        "to", "of", "with", "on", "as", "and", "in", "your", "from", "for", "per", "a", "an",
        "the", "all",
    ];
    let mut out = Vec::new();
    for (idx, word) in phrase.split_whitespace().enumerate() {
        let lower = word.to_ascii_lowercase();
        let formatted = match lower.as_str() {
            "dps" => "DPS".to_string(),
            "es" => "ES".to_string(),
            "aoe" => "AoE".to_string(),
            w if idx > 0 && LOWER_WORDS.contains(&w) => w.to_string(),
            _ => {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => {
                        let mut s = String::with_capacity(word.len());
                        s.extend(first.to_uppercase());
                        s.push_str(chars.as_str());
                        s
                    }
                    None => String::new(),
                }
            }
        };
        if !formatted.is_empty() {
            out.push(formatted);
        }
    }
    out.join(" ")
}

/// Converts a raw PoE 2 trade stat priority string (with placeholders like `#%`,
/// `Adds # to #`, `# to`, `(local)`, `[Required]`, or `Pseudo`) into natural
/// readable wording strictly for UI display (`v0.4.0 V-F1`).
///
/// The underlying raw stat strings in [`crate::model::GearSlotPriority::ranked_stats`]
/// remain untouched for [`resolve_trade2_stat_id`] and equipped-item matching.
#[must_use]
pub fn humanize_stat_priority_label(raw: &str) -> String {
    let mut s = raw.trim();
    if s.is_empty() {
        return String::new();
    }

    // 1. Strip optional [Required] / [Optional] tags and trailing (local).
    for prefix in ["[Required]", "[Optional]"] {
        if let Some(rest) = strip_ascii_prefix_ci(s, prefix) {
            s = rest.trim_start();
        }
    }
    if let Some(rest) = strip_ascii_suffix_ci(s, " (local)") {
        s = rest.trim_end();
    } else if let Some(rest) = strip_ascii_suffix_ci(s, "(local)") {
        s = rest.trim_end();
    }

    // Normalize numeric placeholders via the existing trade normalizer without
    // losing original display capitalization of the rest of the phrase.
    let (norm, _) = normalize_stat_phrase(raw);

    // 2. Exact high-frequency PoE 2 plain-English mappings.
    if norm == "weapon filters physical dps" {
        return "Physical DPS".to_string();
    }
    if norm == "armour filters evasion" {
        return "Evasion Rating".to_string();
    }
    if norm == "allocates #" {
        return "Anointed Passive".to_string();
    }
    if norm == "bow attacks fire # additional arrows" {
        return "Additional Bow Arrows".to_string();
    }
    if norm == "gain # mana per enemy killed" {
        return "Mana on Kill".to_string();
    }
    if norm == "gain deflection rating equal to #% of evasion rating" {
        return "Deflection Rating from Evasion".to_string();
    }
    if norm == "ambushing hits inflict corrupted blood equal to #% of damage" {
        return "Ambushing Hits Inflict Corrupted Blood".to_string();
    }
    if norm == "#% of elemental damage taken recouped as energy shield" {
        return "Elemental Damage Recouped as ES".to_string();
    }
    if norm == "+# total maximum life" || norm == "# to maximum life" {
        return "Maximum Life".to_string();
    }
    if norm == "# to maximum mana" {
        return "Maximum Mana".to_string();
    }
    if norm == "# to maximum energy shield" {
        return "Maximum Energy Shield".to_string();
    }
    if norm == "+#% total elemental resistance"
        || norm == "+#% total to all elemental resistances"
        || norm == "#% to all elemental resistances"
    {
        return "All Elemental Resistances".to_string();
    }
    if norm == "+#% total resistance" {
        return "Total Resistances".to_string();
    }
    if norm == "+# total attributes" || norm == "# to all attributes" {
        return "All Attributes".to_string();
    }
    if norm == "#% total increased maximum energy shield" {
        return "Increased Maximum Energy Shield".to_string();
    }

    // 3. Structured pattern transforms (covering all PoE 2 trade placeholder shapes).
    if let Some(rest) = norm.strip_prefix("# to level of all ") {
        return format!("+Level to {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("+# to level of all ") {
        return format!("+Level to {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("adds # to # ") {
        return format!("Added {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("allies in your presence deal # to # added ") {
        return format!("Allies Deal Added {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("allies in your presence deal #% increased ") {
        return format!("Allies Deal Increased {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("allies in your presence have #% increased ") {
        return format!("Allies Have Increased {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("allies in your presence gain #% of ") {
        return format!("Allies Gain Extra {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("minions have #% increased ") {
        return format!("Minions: Increased {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("minions deal #% increased ") {
        return format!("Minions: Increased {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("minions have #% to ") {
        let cleaned = rest.strip_prefix("all ").unwrap_or(rest);
        return format!("Minions: {}", title_case_stat_phrase(cleaned));
    }
    if let Some(rest) = norm.strip_prefix("#% increased ") {
        return format!("Increased {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("#% more ") {
        return format!("More {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("#% less ") {
        return format!("Less {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("#% to ") {
        return title_case_stat_phrase(rest);
    }
    if let Some(rest) = norm.strip_prefix("+#% to ") {
        return title_case_stat_phrase(rest);
    }
    if let Some(rest) = norm.strip_prefix("#% chance to ") {
        return format!("Chance to {}", title_case_stat_phrase(rest));
    }
    if let Some(rest) = norm.strip_prefix("# to ") {
        return title_case_stat_phrase(rest);
    }
    if let Some(rest) = norm.strip_prefix("+# to ") {
        return title_case_stat_phrase(rest);
    }

    // 4. General fallback: strip any remaining `Pseudo `, `#%`, `# to #`, `#`, and collapse spaces.
    let mut cleaned = strip_ascii_prefix_ci(s, "Pseudo ")
        .unwrap_or(s)
        .replace("+#%", "")
        .replace("#%", "")
        .replace("# to #", "")
        .replace("+#", "")
        .replace('#', "");
    cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = cleaned.trim_start_matches(['+', '-', ' ']).trim();
    if trimmed.is_empty() {
        title_case_stat_phrase(&norm.replace('#', ""))
    } else {
        trimmed.to_string()
    }
}

//! Pure, deterministic PoE 2 `1.0` affix roll-range and leveling-tier evaluator.
//!
//! Reads the build-time generated `app/core/data/affix_thresholds_1_0.json.gz`
//! embedded via `include_bytes!` (zero runtime I/O, zero `unsafe`). All roll
//! bounds are stored in fixed-point hundredths (`ROLL_VALUE_SCALE = 100`) so
//! integer, 1-decimal (`LifeRegeneration`, `LifeLeech`), and 2-decimal
//! (`BeltFlaskChargeGeneration`) mods round-trip with zero floating-point drift.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use serde::Deserialize;

use crate::model::ArmorDefenseArchetype;

/// Fixed-point scale factor for all stored roll bounds (`15` -> `1500`, `29.1` -> `2910`, `0.35` -> `35`).
pub const ROLL_VALUE_SCALE: i32 = 100;

/// Maximum Good-to-Have fallback candidates surfaced per slot.
pub const MAX_GOOD_TO_HAVE_CANDIDATES: usize = 6;

static EMBEDDED_AFFIX_THRESHOLDS_GZ: &[u8] = include_bytes!("../data/affix_thresholds_1_0.json.gz");

static EMBEDDED_CATALOG_CACHE: OnceLock<AffixThresholdCatalog> = OnceLock::new();

/// Exact integer minimum required character level for an item-level threshold:
/// `floor(0.8 * min_ilvl)` (e.g. `ilvl 16` -> `req_lvl 12`, avoiding float drift).
#[must_use]
pub const fn min_req_lvl_for_ilvl(min_ilvl: u8) -> u8 {
    ((min_ilvl as u16 * 4) / 5) as u8
}

/// Formats a fixed-point hundredths roll bound cleanly without trailing zeros:
/// `1500 -> "15"`, `2910 -> "29.1"`, `35 -> "0.35"`, `0 -> "0"`.
#[must_use]
pub fn format_scaled_roll(scaled: i32) -> String {
    let sign = if scaled < 0 { "-" } else { "" };
    let abs = scaled.unsigned_abs();
    let whole = abs / (ROLL_VALUE_SCALE as u32);
    let frac = abs % (ROLL_VALUE_SCALE as u32);
    if frac == 0 {
        format!("{sign}{whole}")
    } else if frac.is_multiple_of(10) {
        format!("{sign}{whole}.{}", frac / 10)
    } else {
        format!("{sign}{whole}.{frac:02}")
    }
}

/// Parses a user-entered decimal or integer minimum string (e.g. `"15"`, `"29.1"`,
/// `"0.35"`, `"15%"`, `"+2"`) into fixed-point hundredths (`x100`).
#[must_use]
pub fn parse_scaled_roll_input(raw: &str) -> Option<i32> {
    let trimmed = raw
        .trim()
        .trim_start_matches('+')
        .trim_end_matches('%')
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    if digits.is_empty() {
        return None;
    }
    let mut parts = digits.split('.');
    let whole_str = parts.next()?;
    let frac_str = parts.next();
    if parts.next().is_some() {
        return None;
    }
    if whole_str.is_empty() && frac_str.is_none_or(str::is_empty) {
        return None;
    }
    let whole: i32 = if whole_str.is_empty() {
        0
    } else {
        if !whole_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        whole_str.parse().ok()?
    };
    let frac: i32 = match frac_str {
        None | Some("") => 0,
        Some(f) => {
            if !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let mut bytes = f.bytes();
            let d1 = i32::from(bytes.next().unwrap_or(b'0') - b'0');
            let d2 = i32::from(bytes.next().unwrap_or(b'0') - b'0');
            d1 * 10 + d2
        }
    };
    let scaled = whole.checked_mul(ROLL_VALUE_SCALE)?.checked_add(frac)?;
    if negative {
        scaled.checked_neg()
    } else {
        Some(scaled)
    }
}

/// Leveling bracket band shown in the Tab 3 `Tier:` chip and range tooltips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LevelBracketTier {
    Lv1To15,
    Lv16To32,
    Lv33To45,
    Lv46To64,
    Lv65Plus,
}

impl LevelBracketTier {
    #[must_use]
    pub const fn from_level(clvl: u8) -> Self {
        match clvl {
            0..=15 => Self::Lv1To15,
            16..=32 => Self::Lv16To32,
            33..=45 => Self::Lv33To45,
            46..=64 => Self::Lv46To64,
            65..=u8::MAX => Self::Lv65Plus,
        }
    }

    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Lv1To15 => "Lv 1-15",
            Self::Lv16To32 => "Lv 16-32",
            Self::Lv33To45 => "Lv 33-45",
            Self::Lv46To64 => "Lv 46-64",
            Self::Lv65Plus => "Lv 65+",
        }
    }
}

/// Value classification of an explicit stat in `affix_thresholds_1_0.json.gz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AffixValueKind {
    Continuous,
    Discrete,
    FlatRange,
}

/// One rollable tier `[min_x100, max_x100, min_ilvl]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffixTier {
    pub min_x100: i32,
    pub max_x100: i32,
    pub min_ilvl: u8,
}

/// Slot-specific affix tiers (`prefix` or `suffix`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffixSlotTiers {
    pub generation: String,
    pub tiers: Vec<AffixTier>,
}

/// Catalog entry for one explicit Trade2 stat ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffixStatEntry {
    pub kind: AffixValueKind,
    pub slots: BTreeMap<String, AffixSlotTiers>,
}

/// Loaded offline PoE 2 `1.0` affix threshold catalog.
#[derive(Debug, Clone)]
pub struct AffixThresholdCatalog {
    pub schema_version: u32,
    pub value_scale: i32,
    pub game_version: String,
    pub pob2_commit: String,
    pub entries: BTreeMap<String, AffixStatEntry>,
}

#[derive(Deserialize)]
struct RawAffixCatalog {
    schema_version: u32,
    value_scale: i32,
    game_version: String,
    pob2_commit: String,
    entries: BTreeMap<String, RawAffixEntry>,
}

#[derive(Deserialize)]
struct RawAffixEntry {
    kind: AffixValueKind,
    slots: BTreeMap<String, RawAffixSlot>,
}

#[derive(Deserialize)]
struct RawAffixSlot {
    #[serde(rename = "gen")]
    generation: String,
    tiers: Vec<[i32; 3]>,
}

/// Loads and caches the embedded PoE 2 `1.0` affix threshold catalog (zero I/O).
#[must_use]
pub fn load_embedded_affix_thresholds() -> &'static AffixThresholdCatalog {
    EMBEDDED_CATALOG_CACHE.get_or_init(|| {
        let mut decoder = GzDecoder::new(EMBEDDED_AFFIX_THRESHOLDS_GZ);
        let mut json_text = String::new();
        decoder
            .read_to_string(&mut json_text)
            .expect("embedded affix_thresholds_1_0.json.gz must decompress cleanly");
        let raw: RawAffixCatalog = serde_json::from_str(&json_text)
            .expect("embedded affix_thresholds_1_0.json.gz must deserialize cleanly");
        assert_eq!(
            raw.value_scale, ROLL_VALUE_SCALE,
            "affix_thresholds value_scale must match ROLL_VALUE_SCALE"
        );
        let entries = raw
            .entries
            .into_iter()
            .map(|(stat_id, entry)| {
                let slots = entry
                    .slots
                    .into_iter()
                    .map(|(slug, slot)| {
                        let tiers = slot
                            .tiers
                            .into_iter()
                            .map(|[min_x100, max_x100, ilvl]| AffixTier {
                                min_x100,
                                max_x100,
                                min_ilvl: u8::try_from(ilvl).unwrap_or(u8::MAX),
                            })
                            .collect();
                        (
                            slug,
                            AffixSlotTiers {
                                generation: slot.generation,
                                tiers,
                            },
                        )
                    })
                    .collect();
                (
                    stat_id,
                    AffixStatEntry {
                        kind: entry.kind,
                        slots,
                    },
                )
            })
            .collect();
        AffixThresholdCatalog {
            schema_version: raw.schema_version,
            value_scale: raw.value_scale,
            game_version: raw.game_version,
            pob2_commit: raw.pob2_commit,
            entries,
        }
    })
}

/// Evaluation result for one Trade2 stat on one item category at character level `clvl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AffixAvailability {
    Available {
        bracket_tier: LevelBracketTier,
        available_min_x100: i32,
        available_max_x100: i32,
        unlocked_tier_count: usize,
        recommended_min_x100: Option<i32>,
        next_tier_min_x100: Option<i32>,
        next_tier_max_x100: Option<i32>,
        next_tier_req_lvl: Option<u8>,
    },
    Locked {
        min_ilvl: u8,
        min_req_lvl: u8,
        first_tier_min_x100: i32,
        first_tier_max_x100: i32,
    },
    Unknown,
}

impl AffixAvailability {
    #[must_use]
    pub const fn is_locked(&self) -> bool {
        matches!(self, Self::Locked { .. })
    }

    #[must_use]
    pub const fn recommended_min_x100(&self) -> Option<i32> {
        match self {
            Self::Available {
                recommended_min_x100,
                ..
            } => *recommended_min_x100,
            Self::Locked { .. } | Self::Unknown => None,
        }
    }
}

/// Returns `true` when `stat_id` must ALWAYS leave its prefilled minimum as
/// `Any` (`recommended_min_x100 == None`): all Resistances (individual, Chaos,
/// All Elemental, composite Elemental/Total, Minion Res) and all Flat Added
/// Damage stats.
#[must_use]
pub fn is_min_prefill_exempt(stat_id: &str) -> bool {
    if matches!(
        stat_id,
        // All 7 resistance pseudo IDs
        "pseudo.pseudo_total_fire_resistance"
            | "pseudo.pseudo_total_cold_resistance"
            | "pseudo.pseudo_total_lightning_resistance"
            | "pseudo.pseudo_total_chaos_resistance"
            | "pseudo.pseudo_total_all_elemental_resistances"
            | "pseudo.pseudo_total_elemental_resistance"
            | "pseudo.pseudo_total_resistance"
            // Explicit resistance IDs
            | "explicit.stat_3372524247"
            | "explicit.stat_4220027924"
            | "explicit.stat_1671376347"
            | "explicit.stat_2923486259"
            | "explicit.stat_2901986750"
            | "explicit.stat_1423639565"
            // Flat added damage IDs (local weapon, attack ring/gloves/quiver, ally presence)
            | "explicit.stat_1940865751"
            | "explicit.stat_1037193709"
            | "explicit.stat_3336890334"
            | "explicit.stat_709508406"
            | "explicit.stat_3032590688"
            | "explicit.stat_4067062424"
            | "explicit.stat_1573130764"
            | "explicit.stat_1754445556"
            | "explicit.stat_1574590649"
            | "explicit.stat_2854751904"
            | "explicit.stat_2347036682"
            | "explicit.stat_849987426"
    ) {
        return true;
    }

    let catalog = load_embedded_affix_thresholds();
    catalog
        .entries
        .get(stat_id)
        .is_some_and(|e| e.kind == AffixValueKind::FlatRange)
}

fn is_movement_speed_stat(stat_id: &str) -> bool {
    matches!(
        stat_id,
        "pseudo.pseudo_increased_movement_speed" | "explicit.stat_2250533757"
    )
}

fn is_skill_level_stat(stat_id: &str) -> bool {
    matches!(
        stat_id,
        "explicit.stat_1202301673"
            | "explicit.stat_9187492"
            | "explicit.stat_2162097452"
            | "explicit.stat_124131830"
            | "explicit.stat_591105508"
            | "explicit.stat_2254480358"
            | "explicit.stat_1545858329"
            | "explicit.stat_4226189338"
            | "explicit.stat_1600707273"
            | "explicit.stat_3035140377"
    )
}

/// Complete bridge table mapping all 16 `pseudo.*` stat IDs in `trade_search.rs`
/// to their ordered explicit lookup candidates in `affix_thresholds_1_0.json.gz`.
fn bridged_explicit_candidates(stat_id: &str) -> &'static [&'static str] {
    match stat_id {
        // 9 Non-resistance pseudo IDs
        "pseudo.pseudo_total_life" => &["explicit.stat_3299347043"],
        "pseudo.pseudo_total_mana" => &["explicit.stat_1050105434"],
        "pseudo.pseudo_increased_movement_speed" => &["explicit.stat_2250533757"],
        "pseudo.pseudo_total_strength" => &["explicit.stat_4080418644"],
        "pseudo.pseudo_total_dexterity" => &["explicit.stat_3261801346"],
        "pseudo.pseudo_total_intelligence" => &["explicit.stat_328541901"],
        // Intentionally rolls only on amulet/ring (returns Unknown on non-jewellery slots)
        "pseudo.pseudo_total_attributes" => &["explicit.stat_1379411836"],
        // Slot-aware Energy Shield bridges (local on armour.*, global on jewellery)
        "pseudo.pseudo_total_energy_shield" => {
            &["explicit.stat_4052037485", "explicit.stat_3489782002"]
        }
        "pseudo.pseudo_increased_energy_shield" => {
            &["explicit.stat_4015621042", "explicit.stat_2482852589"]
        }
        // 7 Resistance / exempt pseudo IDs
        "pseudo.pseudo_total_fire_resistance" => &["explicit.stat_3372524247"],
        "pseudo.pseudo_total_cold_resistance" => &["explicit.stat_4220027924"],
        "pseudo.pseudo_total_lightning_resistance" => &["explicit.stat_1671376347"],
        "pseudo.pseudo_total_chaos_resistance" => &["explicit.stat_2923486259"],
        "pseudo.pseudo_total_all_elemental_resistances" => {
            &["explicit.stat_2901986750", "explicit.stat_3372524247"]
        }
        "pseudo.pseudo_total_elemental_resistance" => &["explicit.stat_3372524247"],
        "pseudo.pseudo_total_resistance" => &["explicit.stat_3372524247"],
        _ => &[],
    }
}

fn lookup_entry_and_slot<'a>(
    catalog: &'a AffixThresholdCatalog,
    stat_id: &'a str,
    category_slug: &str,
) -> Option<(&'a str, &'a AffixStatEntry, &'a AffixSlotTiers)> {
    let bridged = bridged_explicit_candidates(stat_id);
    if !bridged.is_empty() {
        for &candidate_id in bridged {
            if let Some(entry) = catalog.entries.get(candidate_id)
                && let Some(slot_tiers) = entry.slots.get(category_slug)
                && !slot_tiers.tiers.is_empty()
            {
                return Some((candidate_id, entry, slot_tiers));
            }
        }
        return None;
    }

    if let Some(entry) = catalog.entries.get(stat_id)
        && let Some(slot_tiers) = entry.slots.get(category_slug)
        && !slot_tiers.tiers.is_empty()
    {
        return Some((stat_id, entry, slot_tiers));
    }
    None
}

/// Evaluates roll availability, leveling-tier range, recommended non-resistance
/// minimum, and next-tier lookahead for `(stat_id, category_slug)` at `clvl`.
#[must_use]
pub fn evaluate_affix(stat_id: &str, category_slug: &str, clvl: u8) -> AffixAvailability {
    let catalog = load_embedded_affix_thresholds();
    let Some((resolved_id, entry, slot_tiers)) =
        lookup_entry_and_slot(catalog, stat_id, category_slug)
    else {
        return AffixAvailability::Unknown;
    };

    let mut unlocked: Vec<AffixTier> = Vec::new();
    let mut locked: Vec<AffixTier> = Vec::new();
    for &tier in &slot_tiers.tiers {
        if min_req_lvl_for_ilvl(tier.min_ilvl) <= clvl {
            unlocked.push(tier);
        } else {
            locked.push(tier);
        }
    }

    if unlocked.is_empty() {
        let first = locked
            .into_iter()
            .min_by_key(|t| (t.min_ilvl, t.min_x100, t.max_x100))
            .expect("slot_tiers.tiers is non-empty");
        return AffixAvailability::Locked {
            min_ilvl: first.min_ilvl,
            min_req_lvl: min_req_lvl_for_ilvl(first.min_ilvl),
            first_tier_min_x100: first.min_x100,
            first_tier_max_x100: first.max_x100,
        };
    }

    let available_min_x100 = unlocked
        .iter()
        .map(|t| t.min_x100)
        .min()
        .expect("unlocked is non-empty");
    let available_max_x100 = unlocked
        .iter()
        .map(|t| t.max_x100)
        .max()
        .expect("unlocked is non-empty");
    let unlocked_tier_count = unlocked.len();

    let next_tier = locked
        .into_iter()
        .min_by_key(|t| (t.min_ilvl, t.min_x100, t.max_x100));

    let exempt = is_min_prefill_exempt(stat_id)
        || is_min_prefill_exempt(resolved_id)
        || entry.kind == AffixValueKind::FlatRange
        || unlocked_tier_count <= 1;

    let recommended_min_x100 = if exempt {
        None
    } else if is_movement_speed_stat(stat_id) || is_movement_speed_stat(resolved_id) {
        unlocked
            .iter()
            .max_by_key(|t| (t.max_x100, t.min_x100, t.min_ilvl))
            .map(|t| t.min_x100)
    } else if is_skill_level_stat(stat_id) || is_skill_level_stat(resolved_id) {
        if available_max_x100 <= 200 {
            None
        } else {
            Some(available_max_x100 - ROLL_VALUE_SCALE)
        }
    } else {
        let mut sorted = unlocked;
        sorted.sort_by_key(|t| (t.max_x100, t.min_x100, t.min_ilvl));
        let second_highest = sorted[sorted.len() - 2];
        let mut rec = second_highest.min_x100;
        if entry.kind == AffixValueKind::Continuous
            && rec % ROLL_VALUE_SCALE == 0
            && rec >= 10 * ROLL_VALUE_SCALE
        {
            let floored = (rec / (5 * ROLL_VALUE_SCALE)) * (5 * ROLL_VALUE_SCALE);
            if floored >= available_min_x100 {
                rec = floored;
            }
        }
        Some(rec)
    };

    AffixAvailability::Available {
        bracket_tier: LevelBracketTier::from_level(clvl),
        available_min_x100,
        available_max_x100,
        unlocked_tier_count,
        recommended_min_x100,
        next_tier_min_x100: next_tier.map(|t| t.min_x100),
        next_tier_max_x100: next_tier.map(|t| t.max_x100),
        next_tier_req_lvl: next_tier.map(|t| min_req_lvl_for_ilvl(t.min_ilvl)),
    }
}

/// Returns `true` if `stat_id` represents a percentage roll for UI display suffixes.
#[must_use]
pub fn is_percentage_trade2_stat(stat_id: &str) -> bool {
    matches!(
        stat_id,
        "explicit.stat_983749596"
            | "explicit.stat_3984865854"
            | "pseudo.pseudo_increased_movement_speed"
            | "explicit.stat_2250533757"
            | "pseudo.pseudo_total_resistance"
            | "pseudo.pseudo_total_elemental_resistance"
            | "pseudo.pseudo_total_all_elemental_resistances"
            | "explicit.stat_2901986750"
            | "pseudo.pseudo_total_fire_resistance"
            | "explicit.stat_3372524247"
            | "pseudo.pseudo_total_cold_resistance"
            | "explicit.stat_4220027924"
            | "pseudo.pseudo_total_lightning_resistance"
            | "explicit.stat_1671376347"
            | "pseudo.pseudo_total_chaos_resistance"
            | "explicit.stat_2923486259"
            | "explicit.stat_1509134228"
            | "explicit.stat_210067635"
            | "explicit.stat_681332047"
            | "explicit.stat_2375316951"
            | "explicit.stat_587431675"
            | "explicit.stat_518292764"
            | "explicit.stat_2194114101"
            | "explicit.stat_3556824919"
            | "explicit.stat_3714003708"
            | "explicit.stat_1241625305"
            | "explicit.stat_387439868"
            | "explicit.stat_124859000"
            | "explicit.stat_2106365538"
            | "explicit.stat_4015621042"
            | "explicit.stat_2482852589"
            | "pseudo.pseudo_increased_energy_shield"
            | "explicit.stat_1999113824"
            | "explicit.stat_3321629045"
            | "explicit.stat_1177404658"
            | "explicit.stat_2481353198"
            | "explicit.stat_3033371881"
            | "explicit.stat_2896115339"
            | "explicit.stat_1798257884"
            | "explicit.stat_1998951374"
            | "explicit.stat_3057012405"
            | "explicit.stat_4258251165"
            | "explicit.stat_101878827"
            | "explicit.stat_1589917703"
            | "explicit.stat_3091578504"
            | "explicit.stat_1854213750"
            | "explicit.stat_491450213"
            | "explicit.stat_770672621"
            | "explicit.stat_1423639565"
            | "explicit.stat_933355817"
            | "explicit.stat_3917489142"
            | "explicit.stat_1389754388"
            | "explicit.stat_3485067555"
            | "explicit.stat_51994685"
            | "explicit.stat_2974417149"
            | "explicit.stat_2891184298"
            | "explicit.stat_789117908"
            | "explicit.stat_2557965901"
    )
}

/// Formats an available or first-tier roll range cleanly for Tab 3 display
/// (e.g. `"10-15%"`, `"29.1-33"`, `"0.3-0.35"`, `"+1"`).
#[must_use]
pub fn format_affix_range(stat_id: &str, min_x100: i32, max_x100: i32) -> String {
    let suffix = if is_percentage_trade2_stat(stat_id) {
        "%"
    } else {
        ""
    };
    let prefix = if is_skill_level_stat(stat_id) {
        "+"
    } else {
        ""
    };
    if min_x100 == max_x100 {
        format!("{prefix}{}{suffix}", format_scaled_roll(min_x100))
    } else {
        format!(
            "{prefix}{}-{}{suffix}",
            format_scaled_roll(min_x100),
            format_scaled_roll(max_x100)
        )
    }
}

/// One deduplicated per-slot Good-to-Have fallback stat candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoodToHaveCandidate {
    /// Raw stat priority phrase resolvable via `resolve_trade2_stat_id`.
    pub raw_phrase: &'static str,
    pub stat_id: &'static str,
    pub availability: AffixAvailability,
}

const DEF_EVASION: &[(&str, &str)] = &[
    ("# to Evasion Rating (local)", "explicit.stat_53045048"),
    (
        "#% increased Evasion Rating (local)",
        "explicit.stat_124859000",
    ),
];
const DEF_ES: &[(&str, &str)] = &[
    (
        "# to maximum Energy Shield (local)",
        "explicit.stat_4052037485",
    ),
    (
        "#% increased Energy Shield (local)",
        "explicit.stat_4015621042",
    ),
];
const DEF_EV_ES: &[(&str, &str)] = &[
    (
        "#% increased Evasion and Energy Shield (local)",
        "explicit.stat_1999113824",
    ),
    ("# to Evasion Rating (local)", "explicit.stat_53045048"),
    (
        "# to maximum Energy Shield (local)",
        "explicit.stat_4052037485",
    ),
];
const DEF_AR_ES: &[(&str, &str)] = &[
    (
        "#% increased Armour and Energy Shield (local)",
        "explicit.stat_3321629045",
    ),
    (
        "# to maximum Energy Shield (local)",
        "explicit.stat_4052037485",
    ),
];

fn defense_candidates_for_archetype(
    archetype: Option<ArmorDefenseArchetype>,
) -> &'static [(&'static str, &'static str)] {
    match archetype {
        Some(ArmorDefenseArchetype::Evasion) => DEF_EVASION,
        Some(ArmorDefenseArchetype::EnergyShield) => DEF_ES,
        Some(ArmorDefenseArchetype::EvasionEnergyShield) => DEF_EV_ES,
        Some(ArmorDefenseArchetype::ArmourEnergyShield) => DEF_AR_ES,
        Some(ArmorDefenseArchetype::ArmourEvasion) => DEF_EVASION,
        Some(ArmorDefenseArchetype::Armour | ArmorDefenseArchetype::Any) | None => &[],
    }
}

fn base_good_to_have_pool(category_slug: &str) -> &'static [(&'static str, &'static str)] {
    match category_slug {
        "armour.boots" => &[
            (
                "#% increased Movement Speed",
                "pseudo.pseudo_increased_movement_speed",
            ),
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            (
                "#% increased Rarity of Items found",
                "explicit.stat_3917489142",
            ),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "armour.helmet" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            (
                "#% increased Rarity of Items found",
                "explicit.stat_3917489142",
            ),
            ("# to Accuracy Rating", "explicit.stat_803737631"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "armour.chest" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            ("# to Spirit", "explicit.stat_3981240776"),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "armour.gloves" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            ("#% increased Attack Speed", "explicit.stat_681332047"),
            ("# to Accuracy Rating", "explicit.stat_803737631"),
            ("Gain # Mana per Enemy Killed", "explicit.stat_1368271171"),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            (
                "#% increased Rarity of Items found",
                "explicit.stat_3917489142",
            ),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "accessory.amulet" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            (
                "#% increased Mana Regeneration Rate",
                "explicit.stat_789117908",
            ),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            ("# to all Attributes", "explicit.stat_1379411836"),
            (
                "#% to all Elemental Resistances",
                "explicit.stat_2901986750",
            ),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            (
                "#% increased Rarity of Items found",
                "explicit.stat_3917489142",
            ),
            ("# to Spirit", "explicit.stat_3981240776"),
            (
                "# to maximum Energy Shield",
                "pseudo.pseudo_total_energy_shield",
            ),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "accessory.ring" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            (
                "#% increased Mana Regeneration Rate",
                "explicit.stat_789117908",
            ),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            ("# to all Attributes", "explicit.stat_1379411836"),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            ("Gain # Mana per Enemy Killed", "explicit.stat_1368271171"),
            (
                "#% increased Rarity of Items found",
                "explicit.stat_3917489142",
            ),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "accessory.belt" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            (
                "#% increased Mana Regeneration Rate",
                "explicit.stat_789117908",
            ),
            ("# to Armour", "explicit.stat_809229260"),
            (
                "#% increased Flask Life Recovery rate",
                "explicit.stat_51994685",
            ),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "armour.quiver" => &[
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Accuracy Rating", "explicit.stat_803737631"),
            ("Gain # Mana per Enemy Killed", "explicit.stat_1368271171"),
            ("#% increased Attack Speed", "explicit.stat_681332047"),
            (
                "#% increased Damage with Bow Skills",
                "explicit.stat_1241625305",
            ),
            (
                "#% increased Critical Hit Chance for Attacks",
                "explicit.stat_2194114101",
            ),
            (
                "#% increased Critical Damage Bonus for Attack Damage",
                "explicit.stat_3714003708",
            ),
            (
                "# to Level of all Projectile Skills",
                "explicit.stat_1202301673",
            ),
        ],
        "armour.focus" => &[
            (
                "# to maximum Energy Shield (local)",
                "explicit.stat_4052037485",
            ),
            (
                "#% increased Energy Shield (local)",
                "explicit.stat_4015621042",
            ),
            ("#% increased Spell Damage", "explicit.stat_2974417149"),
            ("#% increased Cast Speed", "explicit.stat_2891184298"),
            (
                "#% increased Mana Regeneration Rate",
                "explicit.stat_789117908",
            ),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
        ],
        "armour.shield" | "armour.towershield" | "armour.buckler" | "armour.crestshield"
        | "armour.targe" => &[
            ("# to maximum Life", "pseudo.pseudo_total_life"),
            (
                "#% increased Block Chance (local)",
                "explicit.stat_2481353198",
            ),
            (
                "#% to all Elemental Resistances",
                "explicit.stat_2901986750",
            ),
            (
                "#% to Fire Resistance",
                "pseudo.pseudo_total_fire_resistance",
            ),
            (
                "#% to Cold Resistance",
                "pseudo.pseudo_total_cold_resistance",
            ),
            (
                "#% to Lightning Resistance",
                "pseudo.pseudo_total_lightning_resistance",
            ),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            (
                "# to maximum Energy Shield (local)",
                "explicit.stat_4052037485",
            ),
            (
                "#% to Chaos Resistance",
                "pseudo.pseudo_total_chaos_resistance",
            ),
        ],
        "weapon.wand" | "weapon.staff" => &[
            ("#% increased Spell Damage", "explicit.stat_2974417149"),
            ("#% increased Cast Speed", "explicit.stat_2891184298"),
            ("# to maximum Mana", "pseudo.pseudo_total_mana"),
            (
                "#% increased Mana Regeneration Rate",
                "explicit.stat_789117908",
            ),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            (
                "#% increased Critical Hit Chance",
                "explicit.stat_587431675",
            ),
            (
                "#% increased Critical Damage Bonus",
                "explicit.stat_3556824919",
            ),
            ("# to Level of all Spell Skills", "explicit.stat_124131830"),
        ],
        "weapon.sceptre" => &[
            ("#% increased Spirit (local)", "explicit.stat_3984865854"),
            (
                "Allies in your Presence deal #% increased Damage",
                "explicit.stat_1798257884",
            ),
            (
                "Allies in your Presence have #% increased Attack Speed",
                "explicit.stat_1998951374",
            ),
            (
                "#% increased Mana Regeneration Rate",
                "explicit.stat_789117908",
            ),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
            (
                "#% increased Presence Area of Effect",
                "explicit.stat_101878827",
            ),
            (
                "# to Level of all Minion Skills",
                "explicit.stat_2162097452",
            ),
        ],
        "flask.life" => &[(
            "#% increased Flask Life Recovery rate",
            "explicit.stat_51994685",
        )],
        "flask.charm" => &[(
            "#% increased Charm Effect Duration",
            "explicit.stat_1389754388",
        )],
        "flask.mana" => &[],
        // Attack weapons (bow, crossbow, spear, dagger, claw, sword, axe, mace, warstaff, flail, talisman, trap, generic weapon)
        _ => &[
            (
                "#% increased Physical Damage (local)",
                "explicit.stat_1509134228",
            ),
            (
                "#% increased Attack Speed (local)",
                "explicit.stat_210067635",
            ),
            ("# to Accuracy Rating (local)", "explicit.stat_691932474"),
            ("Gain # Mana per Enemy Killed", "explicit.stat_1368271171"),
            (
                "#% increased Elemental Damage with Attacks",
                "explicit.stat_387439868",
            ),
            ("# to Dexterity", "pseudo.pseudo_total_dexterity"),
            ("# to Strength", "pseudo.pseudo_total_strength"),
            (
                "#% increased Critical Hit Chance (local)",
                "explicit.stat_2375316951",
            ),
            (
                "#% increased Critical Damage Bonus",
                "explicit.stat_3556824919",
            ),
            ("# to Intelligence", "pseudo.pseudo_total_intelligence"),
        ],
    }
}

/// Returns up to 6 slot-appropriate Good-to-Have fallback stats deduplicated by
/// resolved `stat_id` against `exclude_stat_ids`, with unlocked candidates
/// sorted ahead of level-locked candidates.
#[must_use]
pub fn good_to_have_catalog_for_slot(
    category_slug: &str,
    armor_defense: Option<ArmorDefenseArchetype>,
    exclude_stat_ids: &HashSet<&str>,
    clvl: u8,
) -> Vec<GoodToHaveCandidate> {
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut unlocked: Vec<GoodToHaveCandidate> = Vec::new();
    let mut locked: Vec<GoodToHaveCandidate> = Vec::new();
    let mut fallback_unknown: Vec<GoodToHaveCandidate> = Vec::new();

    let is_core_armour = matches!(
        category_slug,
        "armour.helmet" | "armour.chest" | "armour.gloves" | "armour.boots"
    );

    let defense_slice: &[(&str, &str)] = if is_core_armour {
        defense_candidates_for_archetype(armor_defense)
    } else {
        &[]
    };
    let base_slice = base_good_to_have_pool(category_slug);

    for &(raw_phrase, stat_id) in defense_slice.iter().chain(base_slice.iter()) {
        if exclude_stat_ids.contains(stat_id) || !seen.insert(stat_id) {
            continue;
        }
        let availability = evaluate_affix(stat_id, category_slug, clvl);
        let cand = GoodToHaveCandidate {
            raw_phrase,
            stat_id,
            availability: availability.clone(),
        };
        match availability {
            AffixAvailability::Available { .. } => unlocked.push(cand),
            AffixAvailability::Locked { .. } => locked.push(cand),
            AffixAvailability::Unknown => {
                // Allow unknown candidates only for generic/flask categories where PoB2 ModItem lacks tags.
                if category_slug == "weapon" || category_slug.starts_with("flask.") {
                    fallback_unknown.push(cand);
                }
            }
        }
    }

    unlocked.extend(locked);
    unlocked.extend(fallback_unknown);
    unlocked.truncate(MAX_GOOD_TO_HAVE_CANDIDATES);
    unlocked
}

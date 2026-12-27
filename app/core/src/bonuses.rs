use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::{LevelBracket, PlayerSlot, PlayerStatus};

/// Aggregated permanent campaign bonus KPI totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusRewardSummary {
    pub weapon_set_passives: u32,
    pub max_spirit: u32,
    pub cold_res: u32,
    pub lightning_res: u32,
    pub fire_res: u32,
    pub flat_max_life: u32,
    pub percent_max_life: u32,
}

impl BonusRewardSummary {
    /// Total elemental resistance percentage across Cold, Lightning, and Fire.
    pub fn total_elemental_res(self) -> u32 {
        self.cold_res + self.lightning_res + self.fire_res
    }
}

/// Static metadata for one row of the 16-row PoE 2 `1.0` Acts 1-6 permanent
/// campaign bonus catalog (`P2-F6`, `P2-N1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BonusCatalogRow {
    pub id: &'static str,
    pub act: u8,
    pub label: &'static str,
    pub verified_zone_ids: &'static [&'static str],
    pub zone_id_verified: bool,
    pub auto_prompt_enabled: bool,
    pub reward_summary: &'static str,
    pub requires_right_click: bool,
    pub weapon_set_passives: u32,
    pub max_spirit: u32,
    pub cold_res: u32,
    pub lightning_res: u32,
    pub fire_res: u32,
    pub flat_max_life: u32,
    pub percent_max_life: u32,
}

/// Exact 16-row PoE 2 `1.0` Acts 1-6 Permanent Bonus Catalog (`01-Spec.md`).
///
/// Deterministic KPI totals:
/// - Weapon Set Passives: `24`
/// - Maximum Spirit: `100`
/// - Elemental Resists: `30` (`10` Cold, `10` Lightning, `10` Fire)
/// - Flat Max Life: `20`
/// - Percent Max Life: `5%`
///
/// Verified internal zone IDs are strictly limited to `b1 = G1_2`,
/// `b2 = G1_12`, and `b3 = G1_15` until live Acts 2-6 logs verify additional IDs.
pub const BONUS_CATALOG: [BonusCatalogRow; 16] = [
    BonusCatalogRow {
        id: "b1",
        act: 1,
        label: "Clearfell",
        verified_zone_ids: &["G1_2"],
        zone_id_verified: true,
        auto_prompt_enabled: true,
        reward_summary: "+10% Cold Res",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 10,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b2",
        act: 1,
        label: "Freythorn",
        verified_zone_ids: &["G1_12"],
        zone_id_verified: true,
        auto_prompt_enabled: true,
        reward_summary: "+30 Spirit",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 30,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b3",
        act: 1,
        label: "Ogham Manor",
        verified_zone_ids: &["G1_15"],
        zone_id_verified: true,
        auto_prompt_enabled: true,
        reward_summary: "+20 Flat Life",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 20,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b4",
        act: 1,
        label: "Act 1 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 WS Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b5",
        act: 2,
        label: "Spires of Garukhan",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+10% Lightning Res",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 10,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b6",
        act: 2,
        label: "Valley of the Titans",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+1 Charm Slot & Relic",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b7",
        act: 2,
        label: "Act 2 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 WS Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b8",
        act: 3,
        label: "Azak Bog",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+30 Spirit",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 30,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b9",
        act: 3,
        label: "Jiquani's Machinarium",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+10% Fire Res",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 10,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b10",
        act: 3,
        label: "Venom Crypts",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "Venom Draught",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b11",
        act: 3,
        label: "Act 3 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 WS Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b12",
        act: 4,
        label: "Tribal Medicine / Act 4",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 WS + Karui Lesson",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b13",
        act: 5,
        label: "Blighted Crypt",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+40 Spirit",
        requires_right_click: true,
        weapon_set_passives: 0,
        max_spirit: 40,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b14",
        act: 5,
        label: "The Cistern",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: true,
        reward_summary: "+5% Max Life",
        requires_right_click: false,
        weapon_set_passives: 0,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 5,
    },
    BonusCatalogRow {
        id: "b15",
        act: 5,
        label: "Act 5 Quests",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 WS Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
    BonusCatalogRow {
        id: "b16",
        act: 6,
        label: "Ziggurat Milestones",
        verified_zone_ids: &[],
        zone_id_verified: false,
        auto_prompt_enabled: false,
        reward_summary: "+4 WS Passives",
        requires_right_click: true,
        weapon_set_passives: 4,
        max_spirit: 0,
        cold_res: 0,
        lightning_res: 0,
        fire_res: 0,
        flat_max_life: 0,
        percent_max_life: 0,
    },
];

/// Looks up a catalog row by its stable ID (`"b1"`..`"b16"`).
pub fn bonus_by_id(id: &str) -> Option<&'static BonusCatalogRow> {
    BONUS_CATALOG.iter().find(|row| row.id == id)
}

/// Looks up an auto-prompting row matching a verified internal PoE 2 zone ID
/// (`G1_2`, `G1_12`, `G1_15`).
pub fn bonus_for_verified_zone_id(zone_id: &str) -> Option<&'static BonusCatalogRow> {
    let needle = zone_id.trim();
    BONUS_CATALOG.iter().find(|row| {
        row.auto_prompt_enabled
            && row.zone_id_verified
            && row
                .verified_zone_ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(needle))
    })
}

/// Looks up an auto-prompting row matching a player-facing `[SCENE]` zone name.
/// Aggregate quest rows (`auto_prompt_enabled == false`) never match.
pub fn bonus_for_friendly_zone_name(zone_name: &str) -> Option<&'static BonusCatalogRow> {
    let needle = zone_name.trim();
    if needle.is_empty() {
        return None;
    }
    BONUS_CATALOG
        .iter()
        .find(|row| row.auto_prompt_enabled && row.label.eq_ignore_ascii_case(needle))
}

/// Computes the deterministic KPI sums across all 16 rows in [`BONUS_CATALOG`].
pub fn catalog_totals() -> BonusRewardSummary {
    let mut sum = BonusRewardSummary::default();
    for row in &BONUS_CATALOG {
        sum.weapon_set_passives += row.weapon_set_passives;
        sum.max_spirit += row.max_spirit;
        sum.cold_res += row.cold_res;
        sum.lightning_res += row.lightning_res;
        sum.fire_res += row.fire_res;
        sum.flat_max_life += row.flat_max_life;
        sum.percent_max_life += row.percent_max_life;
    }
    sum
}

/// Composite key for a per-`(bonus_id, player_slot)` LWW register.
/// Serializes as `"<bonus_id>:<writer_id>"` so JSON maps stay human-readable.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BonusKey {
    pub bonus_id: String,
    pub player_slot: PlayerSlot,
}

impl BonusKey {
    pub fn new(bonus_id: impl Into<String>, player_slot: PlayerSlot) -> Self {
        Self {
            bonus_id: bonus_id.into(),
            player_slot,
        }
    }
}

impl Serialize for BonusKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&format!(
            "{}:{}",
            self.bonus_id,
            self.player_slot.as_writer_id()
        ))
    }
}

impl<'de> Deserialize<'de> for BonusKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        let Some((bonus_id, slot_str)) = raw.split_once(':') else {
            return Err(serde::de::Error::custom(format!(
                "invalid BonusKey '{raw}', expected '<bonus_id>:<david|dj>'"
            )));
        };
        let player_slot = match slot_str {
            "david" | "David" | "Player1" | "player1" | "p1" | "P1" => PlayerSlot::David,
            "dj" | "Dj" | "DJ" | "Player2" | "player2" | "p2" | "P2" => PlayerSlot::Dj,
            other => {
                return Err(serde::de::Error::custom(format!(
                    "unknown player slot '{other}' in BonusKey"
                )));
            }
        };
        Ok(Self {
            bonus_id: bonus_id.to_string(),
            player_slot,
        })
    }
}

/// CRDT LWW register for one `(bonus_id, player_slot)` pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusClaimRegister {
    pub claimed: bool,
    pub updated_at_ms: u64,
    pub seq: u64,
    pub writer_id: String,
}

impl BonusClaimRegister {
    /// Strict total-order comparison key `(updated_at_ms, seq, writer_id)`.
    pub fn order_key(&self) -> (u64, u64, &str) {
        (self.updated_at_ms, self.seq, self.writer_id.as_str())
    }
}

/// Wire DTO for LAN synchronization of permanent campaign bonus claims (`P2-N5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusSyncDelta {
    pub bonus_id: String,
    pub player_slot: PlayerSlot,
    pub claimed: bool,
    pub updated_at_ms: u64,
    pub seq: u64,
    pub writer_id: String,
}

impl BonusSyncDelta {
    pub fn order_key(&self) -> (u64, u64, &str) {
        (self.updated_at_ms, self.seq, self.writer_id.as_str())
    }

    pub fn to_register(&self) -> BonusClaimRegister {
        BonusClaimRegister {
            claimed: self.claimed,
            updated_at_ms: self.updated_at_ms,
            seq: self.seq,
            writer_id: self.writer_id.clone(),
        }
    }
}

/// Applies a local toggle to `claims`, stamping
/// `(updated_at_ms = max(now_ms, prev + 1), seq = prev.seq + 1, writer_id)`
/// and returning the resulting [`BonusSyncDelta`] for LAN broadcast.
pub fn apply_local_bonus_toggle(
    claims: &mut BTreeMap<BonusKey, BonusClaimRegister>,
    bonus_id: &str,
    player_slot: PlayerSlot,
    claimed: bool,
    now_ms: u64,
    writer_id: &str,
) -> Option<BonusSyncDelta> {
    bonus_by_id(bonus_id)?;

    let key = BonusKey::new(bonus_id, player_slot);
    let (next_ts, next_seq) = match claims.get(&key) {
        Some(prev) => (
            now_ms.max(prev.updated_at_ms.saturating_add(1)),
            prev.seq.saturating_add(1),
        ),
        None => (now_ms.max(1), 1),
    };

    let reg = BonusClaimRegister {
        claimed,
        updated_at_ms: next_ts,
        seq: next_seq,
        writer_id: writer_id.to_string(),
    };
    claims.insert(key, reg);

    Some(BonusSyncDelta {
        bonus_id: bonus_id.to_string(),
        player_slot,
        claimed,
        updated_at_ms: next_ts,
        seq: next_seq,
        writer_id: writer_id.to_string(),
    })
}

/// Merges a remote [`BonusSyncDelta`] into `claims` strictly by
/// `(updated_at_ms, seq, writer_id)`. Returns `true` if local state changed.
pub fn apply_remote_bonus_delta(
    claims: &mut BTreeMap<BonusKey, BonusClaimRegister>,
    delta: &BonusSyncDelta,
) -> bool {
    if bonus_by_id(&delta.bonus_id).is_none() {
        return false;
    }

    let key = BonusKey::new(delta.bonus_id.clone(), delta.player_slot);
    match claims.get(&key) {
        Some(current) if delta.order_key() <= current.order_key() => false,
        _ => {
            claims.insert(key, delta.to_register());
            true
        }
    }
}

/// Computes the claimed KPI totals for a single [`PlayerSlot`].
pub fn claimed_totals(
    claims: &BTreeMap<BonusKey, BonusClaimRegister>,
    slot: PlayerSlot,
) -> BonusRewardSummary {
    let mut sum = BonusRewardSummary::default();
    for row in &BONUS_CATALOG {
        let key = BonusKey::new(row.id, slot);
        if claims.get(&key).is_some_and(|reg| reg.claimed) {
            sum.weapon_set_passives += row.weapon_set_passives;
            sum.max_spirit += row.max_spirit;
            sum.cold_res += row.cold_res;
            sum.lightning_res += row.lightning_res;
            sum.fire_res += row.fire_res;
            sum.flat_max_life += row.flat_max_life;
            sum.percent_max_life += row.percent_max_life;
        }
    }
    sum
}

/// Computes the claimed KPI totals for a per-build set of claimed bonus IDs (`v0.2.4`).
pub fn claimed_totals_for_ids(claimed_ids: &BTreeSet<String>) -> BonusRewardSummary {
    let mut sum = BonusRewardSummary::default();
    for row in &BONUS_CATALOG {
        if claimed_ids.contains(row.id) {
            sum.weapon_set_passives += row.weapon_set_passives;
            sum.max_spirit += row.max_spirit;
            sum.cold_res += row.cold_res;
            sum.lightning_res += row.lightning_res;
            sum.fire_res += row.fire_res;
            sum.flat_max_life += row.flat_max_life;
            sum.percent_max_life += row.percent_max_life;
        }
    }
    sum
}

/// Source used to determine the active campaign Act displayed on Tab 1's
/// Permanent Bonuses quick card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActSource {
    LiveZone,
    BracketFallback,
}

const CAMPAIGN_TOWN_ACT_TABLE: &[(&str, u8)] = &[
    ("Clearfell Encampment", 1),
    ("The Ardura Caravan", 2),
    ("Ziggurat Encampment", 3),
    ("Kingsmarch", 4),
];

/// Extracts the PoE 2 campaign Act (`1..=6`) from an internal `Client.txt`
/// `zone_id` (`G1_`..`G6_`). Non-campaign zone IDs (`Map*`, `Hideout_*`,
/// `Endgame*`, etc.) return `None`.
pub fn infer_live_act_from_zone_id(zone_id: &str) -> Option<u8> {
    let trimmed = zone_id.trim();
    let mut chars = trimmed.chars();
    if let (Some(g), Some(d), Some(u)) = (chars.next(), chars.next(), chars.next())
        && g.eq_ignore_ascii_case(&'G')
        && ('1'..='6').contains(&d)
        && u == '_'
    {
        return Some((d as u8) - b'0');
    }
    None
}

/// Returns `true` when `zone_id` is a PoE 2 campaign act zone (`G1_`..`G6_`).
pub fn is_campaign_zone_id(zone_id: &str) -> bool {
    infer_live_act_from_zone_id(zone_id).is_some()
}

/// Returns `true` when a `[SCENE]` friendly zone name unambiguously indicates
/// a non-campaign zone (hideout, endgame refuge, atlas/map, or trial) (`F3`).
pub fn is_non_campaign_scene_name(zone_name: &str) -> bool {
    let lower = zone_name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    lower.contains("hideout")
        || lower.contains("ziggurat refuge")
        || lower.contains("atlas")
        || lower.contains("simulacrum")
        || lower.contains("trial of")
        || lower.contains("sanctum")
        || lower.contains("ultimatum")
        || lower.starts_with("map ")
        || lower.starts_with("map_")
}

/// Infers the campaign Act (`1..=6`) from `Client.txt` live `zone_id`
/// (`G1_`..`G6_`) or `friendly_zone`.
///
/// When `zone_id` is present and non-empty, it is authoritative: non-campaign
/// zone IDs (`Hideout_*`, `Endgame*`, `Map*`, `Sanctum*`, `Ultimatum*`,
/// `Trial*`) return `None` immediately without falling back to a potentially
/// stale `friendly_zone` (`F3`).
pub fn infer_live_act(status: &PlayerStatus) -> Option<u8> {
    if let Some(zone_id) = status.zone_id.as_deref()
        && !zone_id.trim().is_empty()
    {
        return infer_live_act_from_zone_id(zone_id);
    }

    if let Some(friendly) = status.friendly_zone.as_deref() {
        let trimmed = friendly.trim();
        if !trimmed.is_empty() {
            if let Some(row) = bonus_for_friendly_zone_name(trimmed) {
                return Some(row.act);
            }
            if let Some(&(_, act)) = CAMPAIGN_TOWN_ACT_TABLE
                .iter()
                .find(|&&(town, _)| town.eq_ignore_ascii_case(trimmed))
            {
                return Some(act);
            }
        }
    }

    None
}

/// Infers the displayed PoE 2 campaign Act (`1..=6`) from a guide bracket,
/// honoring an explicit `Act N` / `Acts N-M` mention in `bracket.act_hint`
/// before falling back to level range.
pub fn infer_act_from_bracket(bracket: &LevelBracket) -> u8 {
    if let Some(act) = parse_act_from_hint(&bracket.act_hint) {
        return act;
    }
    let mid = ((bracket.min_level as u16) + (bracket.max_level.min(65) as u16)) / 2;
    match mid {
        0..=15 => 1,
        16..=32 => 2,
        33..=45 => 3,
        46..=53 => 4,
        54..=60 => 5,
        _ => 6,
    }
}

/// Parses an explicit `Act N` or `Acts N-M` token (`1..=6`) from `hint` using
/// strictly UTF-8-safe char iteration.
pub fn parse_act_from_hint(hint: &str) -> Option<u8> {
    let chars: Vec<char> = hint.chars().map(|c| c.to_ascii_lowercase()).collect();
    let len = chars.len();
    let mut i = 0;
    while i + 4 <= len {
        let is_word_start = i == 0 || !chars[i - 1].is_ascii_alphabetic();
        if is_word_start && chars[i] == 'a' && chars[i + 1] == 'c' && chars[i + 2] == 't' {
            let mut j = i + 3;
            if j < len && chars[j] == 's' {
                j += 1;
            }
            if j < len && !chars[j].is_ascii_alphabetic() {
                while j < len && matches!(chars[j], ' ' | '\t' | ':' | '-') {
                    j += 1;
                }
                if j < len && ('1'..='6').contains(&chars[j]) {
                    return Some((chars[j] as u8) - b'0');
                }
            }
        }
        i += 1;
    }
    None
}

/// Resolves the campaign Act (`1..=6`) for Tab 1's Permanent Bonuses card,
/// prioritizing live `Client.txt` zone data over the guide bracket fallback.
pub fn resolve_display_act(status: &PlayerStatus, bracket: &LevelBracket) -> (u8, ActSource) {
    if let Some(live_act) = infer_live_act(status) {
        (live_act, ActSource::LiveZone)
    } else {
        (infer_act_from_bracket(bracket), ActSource::BracketFallback)
    }
}

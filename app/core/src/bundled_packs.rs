use crate::model::BuildPack;

const ECLIPSE_BLADE_ASSASSIN_JSON: &str = include_str!("../data/packs/eclipse_blade_assassin.json");
const MINION_ARMY_SPIRIT_WALKER_JSON: &str =
    include_str!("../data/packs/minion_army_spirit_walker.json");
const ICE_SHOT_DEADEYE_JSON: &str = include_str!("../data/packs/ice_shot_deadeye.json");

/// Canonical starter build IDs shipped with `Nem PoE2 Companion` (`v0.3.0`).
pub const STARTER_BUILD_IDS: [&str; 3] = [
    "eclipse_blade_assassin",
    "minion_army_spirit_walker",
    "ice_shot_deadeye",
];

/// Maps legacy `v0.1.0`–`v0.2.6` starter build IDs to their generic `v0.3.0`
/// canonical starter IDs; returns all other IDs unchanged.
#[must_use]
pub fn canonicalize_legacy_build_id(id: &str) -> &str {
    match id {
        "david_deadeye" => "ice_shot_deadeye",
        "david_assassin" => "eclipse_blade_assassin",
        "dj_huntress" => "minion_army_spirit_walker",
        other => other,
    }
}

/// Returns `true` if `id` is one of the three canonical bundled starter build IDs.
#[must_use]
pub fn is_starter_build_id(id: &str) -> bool {
    STARTER_BUILD_IDS.contains(&id)
}

/// Exact verbatim `v0.1.0` (`c3109bd9`) shipped defaults `(pack_id, bracket_idx,
/// v01_vendor_regex, v01_notes)` used by [`crate::session::CompanionSession::refresh_bundled_presets`]
/// to upgrade untouched v0.1 defaults while preserving genuinely customized values (`V2-F9`).
pub(crate) const V01_BUNDLED_BRACKET_DEFAULTS: &[(&str, usize, &str, &str)] = &[
    (
        "eclipse_blade_assassin",
        0,
        "move|cold|dagger|phys|attack speed",
        "Prioritize upgrading Dagger base every 4-5 levels. Pick up +10% Cold Res in Clearfell and +30 Spirit in Freythorn.",
    ),
    (
        "eclipse_blade_assassin",
        1,
        "move|light|crit|dagger|life",
        "Keep Lightning Resistance capped for Act 2 bosses. Grab Spires of Garukhan +10% Lightning Res and Valley of the Titans Charm Slot.",
    ),
    (
        "eclipse_blade_assassin",
        2,
        "fire|crit|es|evasion|move",
        "Complete Azak Bog for +30 Spirit to sustain Ghost Dance alongside Wind Dancer. Grab Fire Res in Jiquani's Machinarium.",
    ),
    (
        "eclipse_blade_assassin",
        3,
        "chaos|crit|dagger|life|move",
        "Watch resistance penalties entering Act 4 and Act 5. Complete Blighted Crypt (+40 Spirit) and The Cistern (+5% Max Life).",
    ),
    (
        "eclipse_blade_assassin",
        4,
        "75|crit|dagger|life|chaos",
        "Finish Ziggurat Milestones (+4 WS Passives) before pushing Tier 1-3 Waystones.",
    ),
    (
        "minion_army_spirit_walker",
        0,
        "crossbow|sceptre|spirit|minion|move",
        "Grab +30 Spirit in Freythorn immediately to add extra Skeletal Arsonists.",
    ),
    (
        "minion_army_spirit_walker",
        1,
        "spirit|minion|fire|crossbow|focus",
        "Weapon-swap between Crossbow grenades and Sceptre/Focus minion buffs smoothly.",
    ),
    (
        "minion_army_spirit_walker",
        2,
        "spirit|minion|fire|life|resist",
        "Azak Bog +30 Spirit unlocks Grim Feast for huge co-op survivability.",
    ),
    (
        "minion_army_spirit_walker",
        3,
        "spirit|minion|crossbow|chaos|life",
        "Claim Blighted Crypt (+40 Spirit) and The Cistern (+5% Max Life) in Act 5.",
    ),
    (
        "minion_army_spirit_walker",
        4,
        "spirit|minion|75|life|move",
        "Complete Ziggurat Milestones (+4 WS Passives) and lock in Spirit thresholds before maps.",
    ),
    (
        "ice_shot_deadeye",
        0,
        "bow|quiver|cold|move|attack speed",
        "Keep Dualstring or highest-base Bow upgraded. Claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit).",
    ),
    (
        "ice_shot_deadeye",
        1,
        "bow|quiver|light|cold|move",
        "First Ascendancy Trial unlocks Tailwind for huge movement and skill speed.",
    ),
    (
        "ice_shot_deadeye",
        2,
        "bow|quiver|fire|crit|life",
        "Azak Bog (+30 Spirit) powers Combat Frenzy alongside Herald of Ice and Wind Dancer.",
    ),
    (
        "ice_shot_deadeye",
        3,
        "bow|quiver|chaos|crit|move",
        "Look for a Dualstring Bow with high flat Cold and +Projectiles. Grab Blighted Crypt (+40 Spirit).",
    ),
    (
        "ice_shot_deadeye",
        4,
        "bow|quiver|75|crit|chaos",
        "Complete Ziggurat Milestones (+4 WS Passives) and keep Solo filter active for Bows & Quivers.",
    ),
];

/// Exact verbatim `v0.2.0` (`ae5e7a5b`) shipped defaults `(pack_id, bracket_idx,
/// v020_vendor_regex, v020_notes)` used by [`crate::session::CompanionSession::refresh_bundled_presets`]
/// to upgrade untouched `v0.2.0` defaults cleanly to `v0.2.1` while preserving user edits (`F7`).
pub(crate) const V020_BUNDLED_BRACKET_DEFAULTS: &[(&str, usize, &str, &str)] = &[
    (
        "eclipse_blade_assassin",
        0,
        "dagger|phys|crit|movespeed|evasion",
        "Upgrade Dagger base every 4-5 levels. Claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit).",
    ),
    (
        "eclipse_blade_assassin",
        1,
        "dagger|impale|crit|light res|movespeed",
        "First Ascendancy adds First Blood (Bloodstalker). Cap Lightning Res for Act 2.",
    ),
    (
        "eclipse_blade_assassin",
        2,
        "dagger|impale|crit|fire res|life",
        "Azak Bog (+30 Spirit) brings Ghost Dance online. Grab Fire Res in Jiquani's Machinarium.",
    ),
    (
        "eclipse_blade_assassin",
        3,
        "dagger|crit|impale|chaos res|life",
        "Act 5 Blighted Crypt (+40 Spirit) adds Wind Dancer. Check Belmund's Bane at Lv 52+.",
    ),
    (
        "eclipse_blade_assassin",
        4,
        "dagger|crit|75|chaos|life",
        "Cap 75% elemental resists and grab Ziggurat (+4 WS Passives) before Waystones.",
    ),
    (
        "minion_army_spirit_walker",
        0,
        "crossbow|sceptre|minion|movespeed|life",
        "Start Act 1 on Crossbow + Explosive Grenade while skeletons tank bosses.",
    ),
    (
        "minion_army_spirit_walker",
        1,
        "sceptre|+1 minion|spirit|light res|movespeed",
        "First Ascendancy adds Wild Protector. Grab Freythorn (+30 Spirit) for extra Arsonists.",
    ),
    (
        "minion_army_spirit_walker",
        2,
        "sceptre|+2 minion|spirit|fire res|life",
        "Azak Bog (+30 Spirit) supports Skeletal Cleric sustain. Second Ascendancy adds The Natural Order.",
    ),
    (
        "minion_army_spirit_walker",
        3,
        "sceptre|+3 minion|spirit|chaos res|life",
        "Act 5 Blighted Crypt (+40 Spirit) brings Grim Feast online alongside two Companions.",
    ),
    (
        "minion_army_spirit_walker",
        4,
        "+4 minion|spirit|chaos res|30% movement|life",
        "Cap 75% elemental resists and finish Ziggurat (+4 WS Passives) before Tier 1 Waystones.",
    ),
    (
        "ice_shot_deadeye",
        0,
        "bow|quiver|cold|attack speed|movespeed",
        "Use Lightning Arrow + Freezing Salvo until Ice Shot unlocks at Lv 14. Claim Freythorn (+30 Spirit).",
    ),
    (
        "ice_shot_deadeye",
        1,
        "dualstring|quiver|cold|proj|light res",
        "First Ascendancy adds Gathering Winds (Tailwind). Prioritize Dualstring Bows (+1 arrow).",
    ),
    (
        "ice_shot_deadeye",
        2,
        "dualstring|cold|crit|evasion|fire res",
        "Azak Bog (+30 Spirit) brings Wind Dancer online. Freeze bosses before timed Snipe.",
    ),
    (
        "ice_shot_deadeye",
        3,
        "dualstring|+3 proj|cold|crit|chaos res",
        "Act 5 Blighted Crypt (+40 Spirit) adds Ghost Dance. Endless Munitions adds +1 projectile.",
    ),
    (
        "ice_shot_deadeye",
        4,
        "dualstring|cold|crit|30% movement|75",
        "Cap 75% elemental resists, claim Ziggurat (+4 WS Passives), and scale Quiver Effect.",
    ),
];

/// Exact verbatim `v0.2.1`–`v0.3.0` shipped defaults `(pack_id, vendor_regex, notes)`
/// used by [`crate::session::CompanionSession::refresh_bundled_presets`] to upgrade
/// untouched persisted defaults cleanly to `v0.3.1` per-Act brackets while preserving
/// genuinely customized user vendor regexes and notes.
pub(crate) const V030_BUNDLED_BRACKET_DEFAULTS: &[(&str, &str, &str)] = &[
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|attack speed|movespeed",
        "Opener: Escape Shot, Lightning Arrow, Frost Bomb.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|proj|movespeed",
        "Adds Freezing Salvo, Herald of Ice, Snipe, Stormcaller Arrow, Ice-Tipped Arrows.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|proj|crit",
        "Ice Shot core unlocks alongside Barrage and Freezing Mark.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|evasion|life",
        "Full Campaign tree with Tornado Shot, Wind Dancer, Projected Mirage, and Mirage Deadeye.",
    ),
    (
        "ice_shot_deadeye",
        "guardian bow|volant|cold|crit|deflect",
        "Transitions into Hyrri's Ire, Guardian Bow, and Volant Quiver.",
    ),
    (
        "ice_shot_deadeye",
        "warmonger|cold|crit|proj|evasion",
        "Final Warmonger Bow, Cadiro's Gambit, and Rakiata's Flow setup.",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|attack speed|crit|movespeed",
        "Early Game Act 1 opener links.",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|melee|movespeed",
        "Early Game Act 2 links.",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|evasion|life",
        "Mid-campaign links before Lv 52 transition.",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|melee|life",
        "Full Early Game tree (90 nodes) from Lv 52 into early maps.",
    ),
    (
        "eclipse_blade_assassin",
        "plate piercer|spectral kris|phys|crit|deflect",
        "Full Midgame tree (123 nodes).",
    ),
    (
        "eclipse_blade_assassin",
        "plate piercer|energy shield|crit|rarity|deflect",
        "Full Endgame tree (130 nodes).",
    ),
    (
        "eclipse_blade_assassin",
        "crescent dagger|crit|accuracy|evasion|deflect",
        "Full Aspirational tree (128 nodes) including Weapon2 swap Runic Shortsword.",
    ),
    (
        "minion_army_spirit_walker",
        "crossbow|sceptre|phys|lightning|movespeed",
        "Active links shown for Lv 8-12; see Campaign Crossbow file for Lv 1 and Lv 2-7 starter links.",
    ),
    (
        "minion_army_spirit_walker",
        "crossbow|sceptre|minion|spirit|movespeed",
        "Full Campaign Crossbow tree (28 nodes) right before Lv 22 minion swap.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|block|movespeed",
        "Combines [20,27] and [28,29] minion swap setups; Weapon2 holds swap club.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|life|resist",
        "Combines [30,34] and [35,39] minion setups.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|energy shield|resist",
        "Combines [40,49] and [50,100] setups; full 84-node Campaign Minions tree.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|energy shield|spirit|movespeed",
        "Full 116-node Early Mapping tree with Tyranny's Grip and Rattling Sceptre.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|energy shield|spirit|chaos",
        "Full 132-node CI transition tree (note: Mid CI file tags skills/gear [90,100] with passives [85,100]).",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|energy shield|deflect|30% movement",
        "Uses [92,100] Min-Max links/gear and full 132-node Late tree (file also includes [90,91] Late step).",
    ),
];

/// Exact verbatim `v0.3.1`–`v0.4.0` shipped defaults `(pack_id, vendor_regex, notes)`
/// covering all 28 shipped starter brackets (`v0.5.0` `F1`), so `refresh_bundled_presets()`
/// upgrades untouched v0.4.0 defaults cleanly to v0.5.0 while preserving custom edits.
pub(crate) const V040_BUNDLED_BRACKET_DEFAULTS: &[(&str, &str, &str)] = &[
    (
        "eclipse_blade_assassin",
        "dagger|phys|attack speed|crit|movespeed",
        "Early Game Act 1 opener links; claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit).",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|melee|movespeed",
        "Early Game Act 2 links with Bloodstalker and 1st Trial (First Blood); cap Lightning Res.",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|fire res|life",
        "2nd Trial unlocks Reaper's Touch; claim Azak Bog (+30 Spirit) and Jiquani's Machinarium (+10% Fire Res).",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|evasion|life",
        "Upgrade supports to Tier II (Crescendo II, Swift Affliction II, Retreat II); prepare for Lv 52 Nightmare and Eclipse.",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|chaos res|life",
        "Nightmare and Eclipse come online; claim Blighted Crypt (+40 Spirit) for Grim Bargain + Jagged Edge and The Cistern (+5% Max Life).",
    ),
    (
        "eclipse_blade_assassin",
        "dagger|phys|crit|melee|life",
        "Full Early Game campaign tree (86 main + 4 asc); cap 75% resists and claim Ziggurat (+4 WS Passives) before Mapping.",
    ),
    (
        "eclipse_blade_assassin",
        "plate piercer|spectral kris|phys|crit|deflect",
        "Full Midgame tree (123 nodes).",
    ),
    (
        "eclipse_blade_assassin",
        "plate piercer|energy shield|crit|rarity|deflect",
        "Full Endgame tree (130 nodes).",
    ),
    (
        "eclipse_blade_assassin",
        "crescent dagger|crit|accuracy|evasion|deflect",
        "Full Aspirational tree (128 nodes) including Weapon2 swap Runic Shortsword.",
    ),
    (
        "minion_army_spirit_walker",
        "crossbow|sceptre|phys|lightning|movespeed",
        "Campaign Crossbow Act 1 opener through Lv 15; claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit).",
    ),
    (
        "minion_army_spirit_walker",
        "crossbow|sceptre|minion|spirit|movespeed",
        "Full Campaign Crossbow tree (28 nodes) right before the Lv 22 Minions swap.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|block|movespeed",
        "Lv 22 Minions swap with Enfolding Dawn and 1st Trial (Wild Protector); Weapon2 holds swap club.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|fire res|life",
        "2nd Trial adds The Natural Order; Azak Bog (+30 Spirit) brings Tame Beast (Companion) and Wolf Pack online.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|life|resist",
        "3rd Trial unlocks The M\u{00f3}rrigan's Balance; upgrade minion supports to Tier II (Meat Shield II, Rapid Attacks II, Hulking Minions).",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|energy shield|resist",
        "Swap to Sniper's Mark, Skeletal Cleric, and Rage III; claim Blighted Crypt (+40 Spirit) and The Cistern (+5% Max Life).",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|spirit|energy shield|chaos",
        "Final campaign setup (88 main + 6 asc); cap 75% resists and claim Ziggurat (+4 WS Passives) before Mapping.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|energy shield|spirit|movespeed",
        "Full 116-node Early Mapping tree with Tyranny's Grip and Rattling Sceptre.",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|energy shield|spirit|chaos",
        "Full 132-node CI transition tree (note: Mid CI file tags skills/gear [90,100] with passives [85,100]).",
    ),
    (
        "minion_army_spirit_walker",
        "sceptre|minion|energy shield|deflect|30% movement",
        "Uses [92,100] Min-Max links/gear and full 132-node Late tree (file also includes [90,91] Late step).",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|attack speed|movespeed",
        "Act 1 opener: Escape Shot, Lightning Arrow, and Frost Bomb through Lv 5.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|proj|movespeed",
        "Adds Freezing Salvo, Herald of Ice, Snipe, Stormcaller Arrow, and Ice-Tipped Arrows; claim Clearfell (+10% Cold Res) and Freythorn (+30 Spirit).",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|proj|crit",
        "Ice Shot core unlocks alongside Barrage, Freezing Mark, and 1st Trial (Gathering Winds).",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|fire res|evasion",
        "Azak Bog (+30 Spirit) brings Wind Dancer online; 2nd Trial unlocks Mirage Deadeye.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|attack speed|evasion",
        "Upgrade supports to Tier II (Rapid Attacks II, Elemental Armament II); 3rd Trial adds Projectile Proximity Specialisation.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|chaos res|life",
        "Tornado Shot unlocks; claim Blighted Crypt (+40 Spirit) to run Projected Mirage alongside Wind Dancer and Herald of Ice.",
    ),
    (
        "ice_shot_deadeye",
        "bow|quiver|cold|evasion|life",
        "Final campaign setup (88 main + 6 asc); cap 75% elemental resists and claim Ziggurat (+4 WS Passives) before Mapping.",
    ),
    (
        "ice_shot_deadeye",
        "guardian bow|volant|cold|crit|deflect",
        "Transitions into Hyrri's Ire, Guardian Bow, and Volant Quiver.",
    ),
    (
        "ice_shot_deadeye",
        "warmonger|cold|crit|proj|evasion",
        "Final Warmonger Bow, Cadiro's Gambit, and Rakiata's Flow setup.",
    ),
];

/// Explicit `old_bracket_id -> new_bracket_id` starter migration map (`v0.5.0` `F1`).
#[must_use]
pub fn map_legacy_starter_bracket_id<'a>(pack_id: &str, old_bracket_id: &'a str) -> &'a str {
    let canonical = canonicalize_legacy_build_id(pack_id);
    match (canonical, old_bracket_id) {
        ("ice_shot_deadeye", "david_deadeye_b1") => "ice_shot_deadeye_b1",
        ("ice_shot_deadeye", "david_deadeye_b2") => "ice_shot_deadeye_b2",
        ("ice_shot_deadeye", "david_deadeye_b3") => "ice_shot_deadeye_b3",
        ("ice_shot_deadeye", "david_deadeye_b4") => "ice_shot_deadeye_b4",
        ("ice_shot_deadeye", "david_deadeye_b5") => "ice_shot_deadeye_b5",
        ("ice_shot_deadeye", "david_deadeye_b6") => "ice_shot_deadeye_b6",
        ("ice_shot_deadeye", "david_deadeye_b7") => "ice_shot_deadeye_b7",
        ("ice_shot_deadeye", "david_deadeye_b8") => "ice_shot_deadeye_b8",
        ("ice_shot_deadeye", "david_deadeye_b9") => "ice_shot_deadeye_b9",
        ("eclipse_blade_assassin", "david_assassin_b1") => "eclipse_blade_assassin_b1",
        ("eclipse_blade_assassin", "david_assassin_b2") => "eclipse_blade_assassin_b2",
        ("eclipse_blade_assassin", "david_assassin_b3") => "eclipse_blade_assassin_b3",
        ("eclipse_blade_assassin", "david_assassin_b4") => "eclipse_blade_assassin_b4",
        ("eclipse_blade_assassin", "david_assassin_b5") => "eclipse_blade_assassin_b5",
        ("eclipse_blade_assassin", "david_assassin_b6") => "eclipse_blade_assassin_b6",
        ("eclipse_blade_assassin", "david_assassin_b7") => "eclipse_blade_assassin_b7",
        ("eclipse_blade_assassin", "david_assassin_b8") => "eclipse_blade_assassin_b8",
        ("eclipse_blade_assassin", "david_assassin_b9") => "eclipse_blade_assassin_b9",
        ("minion_army_spirit_walker", "dj_huntress_b1") => "minion_army_spirit_walker_b1",
        ("minion_army_spirit_walker", "dj_huntress_b2") => "minion_army_spirit_walker_b2",
        ("minion_army_spirit_walker", "dj_huntress_b3") => "minion_army_spirit_walker_b3",
        ("minion_army_spirit_walker", "dj_huntress_b4") => "minion_army_spirit_walker_b4",
        ("minion_army_spirit_walker", "dj_huntress_b5") => "minion_army_spirit_walker_b5",
        ("minion_army_spirit_walker", "dj_huntress_b6") => "minion_army_spirit_walker_b6",
        ("minion_army_spirit_walker", "dj_huntress_b7") => "minion_army_spirit_walker_b7",
        ("minion_army_spirit_walker", "dj_huntress_b8") => "minion_army_spirit_walker_b8",
        ("minion_army_spirit_walker", "dj_huntress_b9") => "minion_army_spirit_walker_b9",
        ("minion_army_spirit_walker", "dj_huntress_b10") => "minion_army_spirit_walker_b10",
        _ => old_bracket_id,
    }
}

/// Returns `true` if `regex` matches any shipped `v0.1.0`–`v0.4.0` default
/// vendor regex for `pack_id` (so `refresh_bundled_presets()` upgrades it cleanly
/// while preserving genuinely customized user regex strings).
pub(crate) fn is_shipped_bundled_default_regex(pack_id: &str, regex: &str) -> bool {
    let canonical = canonicalize_legacy_build_id(pack_id);
    V01_BUNDLED_BRACKET_DEFAULTS
        .iter()
        .chain(V020_BUNDLED_BRACKET_DEFAULTS.iter())
        .any(|(id, _, def_regex, _)| *id == canonical && *def_regex == regex)
        || V030_BUNDLED_BRACKET_DEFAULTS
            .iter()
            .chain(V040_BUNDLED_BRACKET_DEFAULTS.iter())
            .any(|(id, def_regex, _)| *id == canonical && *def_regex == regex)
}

/// Exact verbatim `v0.2.1`–`v0.2.5` shipped default bracket notes that were updated
/// in `v0.2.6` (`F2`), so `refresh_bundled_presets()` upgrades untouched persisted
/// defaults cleanly while preserving genuinely customized user notes.
pub(crate) const V025_SUPERSEDED_BUNDLED_NOTES: &[(&str, &str)] = &[
    (
        "minion_army_spirit_walker",
        "Full Campaign Crossbow tree (41 nodes) right before Lv 22 minion swap.",
    ),
    (
        "minion_army_spirit_walker",
        "Combines [40,49] and [50,100] setups; full 101-node Campaign Minions tree.",
    ),
];

/// Returns `true` if `notes` matches any shipped `v0.1.0`–`v0.4.0` default bracket
/// note for `pack_id` (so `refresh_bundled_presets()` upgrades it cleanly while
/// preserving genuinely customized user notes).
pub(crate) fn is_shipped_bundled_default_notes(pack_id: &str, notes: &str) -> bool {
    let canonical = canonicalize_legacy_build_id(pack_id);
    V01_BUNDLED_BRACKET_DEFAULTS
        .iter()
        .chain(V020_BUNDLED_BRACKET_DEFAULTS.iter())
        .any(|(id, _, _, def_notes)| *id == canonical && *def_notes == notes)
        || V025_SUPERSEDED_BUNDLED_NOTES
            .iter()
            .any(|(id, def_notes)| *id == canonical && *def_notes == notes)
        || V030_BUNDLED_BRACKET_DEFAULTS
            .iter()
            .chain(V040_BUNDLED_BRACKET_DEFAULTS.iter())
            .any(|(id, _, def_notes)| *id == canonical && *def_notes == notes)
}

/// Returns the three embedded live Maxroll PoE 2 `1.0` starter build packs (`29` brackets total):
/// 1. `eclipse_blade_assassin` (`milkybk_`, `9` brackets: Acts 1–6 + 3 Mapping)
/// 2. `minion_army_spirit_walker` (`Helm Breaker`, `10` brackets: Acts 1–6 incl. Lv 22 Swap + 3 Mapping)
/// 3. `ice_shot_deadeye` (`aer0`, `10` brackets: Act 1 Start/LA/Lv 15 Ice Shot Swap + Acts 2–6 + 2 Mapping)
pub fn bundled_build_packs() -> Vec<BuildPack> {
    [
        ECLIPSE_BLADE_ASSASSIN_JSON,
        MINION_ARMY_SPIRIT_WALKER_JSON,
        ICE_SHOT_DEADEYE_JSON,
    ]
    .into_iter()
    .map(|raw| serde_json::from_str::<BuildPack>(raw).expect("valid embedded build pack JSON"))
    .collect()
}

/// Looks up one bundled starter build pack by either its canonical `v0.3.0` ID
/// or its legacy `v0.1.0`–`v0.2.6` ID.
pub fn bundled_build_pack_by_id(id: &str) -> Option<BuildPack> {
    let canonical = canonicalize_legacy_build_id(id);
    bundled_build_packs()
        .into_iter()
        .find(|pack| pack.id == canonical)
}

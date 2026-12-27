//! Built-in PoE 2 `1.0` NeverSink-compatible baseline filter (`P2-N7`).
//!
//! Provides `# [[0100]] OVERRIDE AREA 1`, `[0301]` chancing base exclusions,
//! basic `[[1000]]` Currency/Gold/Waystones/Gems `Show` blocks, and `[[2900]]`
//! Unique/`IsVaalUnique` protection so offline compilation works with zero
//! third-party filter redistribution.

/// Fallback `[0301]` chancing/crafting `BaseType` names excluded when a base
/// filter has no active `[0301]` `Show` blocks.
pub const DEFAULT_CHANCING_BASES: &[&str] = &[
    "Fierce Greathelm",
    "Heavy Belt",
    "Silver Charm",
    "Utility Belt",
];

/// Minimal PoE 2 `1.0` NeverSink-compatible baseline filter.
pub const BUILTIN_BASELINE_FILTER: &str = r#"#===================================================================================================
# Nem PoE2 Companion — Built-In PoE 2 1.0 NeverSink-Compatible Baseline
#===================================================================================================

# [[0100]] OVERRIDE AREA 1

#===================================================================================================
# [[0300]] Exceptional Items
#===================================================================================================
#   [0301] Crafting and Chancing Bases

Show
    Rarity Normal
    BaseType == "Fierce Greathelm" "Heavy Belt" "Utility Belt" "Silver Charm"
    SetFontSize 40
    SetTextColor 255 255 255 255
    SetBorderColor 210 170 60 255
    SetBackgroundColor 40 30 15 240
    PlayAlertSound 2 220
    PlayEffect Yellow
    MinimapIcon 1 Yellow Pentagon

Show
    Sockets >= 3
    Class == "Bows" "Crossbows"
    SetFontSize 42
    SetTextColor 255 255 255 255
    SetBorderColor 255 125 0 255
    SetBackgroundColor 60 20 10 245
    PlayAlertSound 1 300
    PlayEffect Orange
    MinimapIcon 0 Orange Hexagon

Show
    Sockets >= 2
    Class == "Daggers" "Sceptres" "Foci"
    SetFontSize 42
    SetTextColor 255 255 255 255
    SetBorderColor 255 125 0 255
    SetBackgroundColor 60 20 10 245
    PlayAlertSound 1 300
    PlayEffect Orange
    MinimapIcon 0 Orange Hexagon

Show
    Quality >= 21
    SetFontSize 42
    SetTextColor 255 255 255 255
    SetBorderColor 255 125 0 255
    SetBackgroundColor 60 20 10 245
    PlayAlertSound 1 300
    PlayEffect Orange
    MinimapIcon 0 Orange Hexagon

#===================================================================================================
# [[1000]] Currency, Gold, Waystones, and Gems
#===================================================================================================

Show
    Class == "Stackable Currency"
    BaseType == "Mirror of Kalandra" "Divine Orb" "Perfect Jeweller's Orb" "Hinekora's Lock"
    SetFontSize 45
    SetTextColor 255 0 0 255
    SetBorderColor 255 0 0 255
    SetBackgroundColor 255 255 255 255
    PlayAlertSound 6 300
    PlayEffect Red
    MinimapIcon 0 Red Star

Show
    Class == "Stackable Currency"
    SetFontSize 38
    SetTextColor 240 210 150 255
    SetBorderColor 210 170 90 255
    SetBackgroundColor 35 28 16 235
    PlayAlertSound 2 220
    PlayEffect Yellow Temp
    MinimapIcon 2 Yellow Circle

Show
    BaseType == "Gold"
    SetFontSize 34
    SetTextColor 235 200 110 255
    SetBorderColor 180 140 60 220
    SetBackgroundColor 24 20 12 220

Show
    Class == "Waystones"
    SetFontSize 40
    SetTextColor 255 255 255 255
    SetBorderColor 200 200 255 255
    SetBackgroundColor 25 25 50 240
    PlayAlertSound 4 240
    PlayEffect White
    MinimapIcon 1 White Square

Show
    Class == "Skill Gems" "Support Gems" "Spirit Gems" "Uncut Skill Gems" "Uncut Support Gems" "Uncut Spirit Gems"
    SetFontSize 38
    SetTextColor 30 220 200 255
    SetBorderColor 30 220 200 255
    SetBackgroundColor 10 35 35 235
    PlayAlertSound 2 200
    PlayEffect Cyan Temp
    MinimapIcon 2 Cyan Triangle

#===================================================================================================
# [[2900]] Uniques and Vaal Uniques
#===================================================================================================

Show
    IsVaalUnique True
    SetFontSize 45
    SetTextColor 255 80 80 255
    SetBorderColor 255 80 80 255
    SetBackgroundColor 60 10 10 255
    PlayAlertSound 6 300
    PlayEffect Red
    MinimapIcon 0 Red Star

Show
    Rarity Unique
    SetFontSize 42
    SetTextColor 175 96 37 255
    SetBorderColor 175 96 37 255
    SetBackgroundColor 45 20 8 245
    PlayAlertSound 3 280
    PlayEffect Brown
    MinimapIcon 1 Brown Star

#===================================================================================================
# [[9900]] Safety Catch-All
#===================================================================================================

Show
    SetFontSize 32
"#;

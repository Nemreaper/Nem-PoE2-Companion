//! Embedded 64-icon dark-fantasy Paper Doll asset pack (32 Equipped + 32 Empty
//! sculpted reliefs, 100% original zero-GGG-asset PNGs), lazy `egui::TextureHandle`
//! cache, 2-tier dynamic weapon/off-hand resolver, and dual-wield UV mirroring
//! (`v0.3.3`).

use std::collections::HashMap;

use eframe::egui::{self, ColorImage, Rect, TextureHandle, TextureOptions, pos2};
use nem_poe2_core::{BuildPack, EquippedItem, EquippedSlot, GearSlot, LevelBracket};

/// Strongly-typed key covering all 32 dark-fantasy Paper Doll icon archetypes
/// (each backed by both an `Equipped/` full-color RGBA PNG and an `Empty/`
/// sculpted muted-slate relief PNG — 64 embedded assets total).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaperDollIconKey {
    // 15 Weapons
    WeaponBow,
    WeaponBowSet2,
    WeaponCrossbow,
    WeaponDagger,
    WeaponClaw,
    WeaponSpear,
    WeaponWand,
    WeaponSceptre,
    WeaponStaff,
    WeaponQuarterstaff,
    WeaponSword,
    WeaponGreatsword,
    WeaponMace,
    WeaponMaul,
    WeaponAxe,
    // 4 Off-Hands
    OffHandQuiver,
    OffHandShield,
    OffHandBuckler,
    OffHandFocus,
    // 13 Armor, Jewelry, Flasks & Charms
    SlotHelmet,
    SlotBodyArmour,
    SlotAmulet,
    SlotRingLeft,
    SlotRingRight,
    SlotGloves,
    SlotBelt,
    SlotBoots,
    SlotLifeFlask,
    SlotManaFlask,
    SlotCharm1Frost,
    SlotCharm2Bell,
    SlotCharm3Stone,
}

impl PaperDollIconKey {
    /// All 32 icon archetypes (paired with `equipped = true / false` -> 64 embedded PNGs).
    pub const ALL: [PaperDollIconKey; 32] = [
        PaperDollIconKey::WeaponBow,
        PaperDollIconKey::WeaponBowSet2,
        PaperDollIconKey::WeaponCrossbow,
        PaperDollIconKey::WeaponDagger,
        PaperDollIconKey::WeaponClaw,
        PaperDollIconKey::WeaponSpear,
        PaperDollIconKey::WeaponWand,
        PaperDollIconKey::WeaponSceptre,
        PaperDollIconKey::WeaponStaff,
        PaperDollIconKey::WeaponQuarterstaff,
        PaperDollIconKey::WeaponSword,
        PaperDollIconKey::WeaponGreatsword,
        PaperDollIconKey::WeaponMace,
        PaperDollIconKey::WeaponMaul,
        PaperDollIconKey::WeaponAxe,
        PaperDollIconKey::OffHandQuiver,
        PaperDollIconKey::OffHandShield,
        PaperDollIconKey::OffHandBuckler,
        PaperDollIconKey::OffHandFocus,
        PaperDollIconKey::SlotHelmet,
        PaperDollIconKey::SlotBodyArmour,
        PaperDollIconKey::SlotAmulet,
        PaperDollIconKey::SlotRingLeft,
        PaperDollIconKey::SlotRingRight,
        PaperDollIconKey::SlotGloves,
        PaperDollIconKey::SlotBelt,
        PaperDollIconKey::SlotBoots,
        PaperDollIconKey::SlotLifeFlask,
        PaperDollIconKey::SlotManaFlask,
        PaperDollIconKey::SlotCharm1Frost,
        PaperDollIconKey::SlotCharm2Bell,
        PaperDollIconKey::SlotCharm3Stone,
    ];

    /// Returns `true` for any `Weapon-*` icon archetype (used for dual-wield horizontal flip on Off Hand).
    pub const fn is_weapon(self) -> bool {
        matches!(
            self,
            PaperDollIconKey::WeaponBow
                | PaperDollIconKey::WeaponBowSet2
                | PaperDollIconKey::WeaponCrossbow
                | PaperDollIconKey::WeaponDagger
                | PaperDollIconKey::WeaponClaw
                | PaperDollIconKey::WeaponSpear
                | PaperDollIconKey::WeaponWand
                | PaperDollIconKey::WeaponSceptre
                | PaperDollIconKey::WeaponStaff
                | PaperDollIconKey::WeaponQuarterstaff
                | PaperDollIconKey::WeaponSword
                | PaperDollIconKey::WeaponGreatsword
                | PaperDollIconKey::WeaponMace
                | PaperDollIconKey::WeaponMaul
                | PaperDollIconKey::WeaponAxe
        )
    }

    /// Stable texture cache key / filename for `(self, equipped)`.
    pub const fn asset_filename(self, equipped: bool) -> &'static str {
        if equipped {
            match self {
                PaperDollIconKey::WeaponBow => "Weapon-Bow.png",
                PaperDollIconKey::WeaponBowSet2 => "Weapon-Bow-Set2.png",
                PaperDollIconKey::WeaponCrossbow => "Weapon-Crossbow.png",
                PaperDollIconKey::WeaponDagger => "Weapon-Dagger.png",
                PaperDollIconKey::WeaponClaw => "Weapon-Claw.png",
                PaperDollIconKey::WeaponSpear => "Weapon-Spear.png",
                PaperDollIconKey::WeaponWand => "Weapon-Wand.png",
                PaperDollIconKey::WeaponSceptre => "Weapon-Sceptre.png",
                PaperDollIconKey::WeaponStaff => "Weapon-Staff.png",
                PaperDollIconKey::WeaponQuarterstaff => "Weapon-Quarterstaff.png",
                PaperDollIconKey::WeaponSword => "Weapon-Sword.png",
                PaperDollIconKey::WeaponGreatsword => "Weapon-Greatsword.png",
                PaperDollIconKey::WeaponMace => "Weapon-Mace.png",
                PaperDollIconKey::WeaponMaul => "Weapon-Maul.png",
                PaperDollIconKey::WeaponAxe => "Weapon-Axe.png",
                PaperDollIconKey::OffHandQuiver => "OffHand-Quiver.png",
                PaperDollIconKey::OffHandShield => "OffHand-Shield.png",
                PaperDollIconKey::OffHandBuckler => "OffHand-Buckler.png",
                PaperDollIconKey::OffHandFocus => "OffHand-Focus.png",
                PaperDollIconKey::SlotHelmet => "Slot-Helmet.png",
                PaperDollIconKey::SlotBodyArmour => "Slot-Body-Armour.png",
                PaperDollIconKey::SlotAmulet => "Slot-Amulet.png",
                PaperDollIconKey::SlotRingLeft => "Slot-Ring-Left.png",
                PaperDollIconKey::SlotRingRight => "Slot-Ring-Right.png",
                PaperDollIconKey::SlotGloves => "Slot-Gloves.png",
                PaperDollIconKey::SlotBelt => "Slot-Belt.png",
                PaperDollIconKey::SlotBoots => "Slot-Boots.png",
                PaperDollIconKey::SlotLifeFlask => "Slot-Life-Flask.png",
                PaperDollIconKey::SlotManaFlask => "Slot-Mana-Flask.png",
                PaperDollIconKey::SlotCharm1Frost => "Slot-Charm-1-Frost.png",
                PaperDollIconKey::SlotCharm2Bell => "Slot-Charm-2-Bell.png",
                PaperDollIconKey::SlotCharm3Stone => "Slot-Charm-3-Stone.png",
            }
        } else {
            match self {
                PaperDollIconKey::WeaponBow => "Weapon-Bow-Empty.png",
                PaperDollIconKey::WeaponBowSet2 => "Weapon-Bow-Set2-Empty.png",
                PaperDollIconKey::WeaponCrossbow => "Weapon-Crossbow-Empty.png",
                PaperDollIconKey::WeaponDagger => "Weapon-Dagger-Empty.png",
                PaperDollIconKey::WeaponClaw => "Weapon-Claw-Empty.png",
                PaperDollIconKey::WeaponSpear => "Weapon-Spear-Empty.png",
                PaperDollIconKey::WeaponWand => "Weapon-Wand-Empty.png",
                PaperDollIconKey::WeaponSceptre => "Weapon-Sceptre-Empty.png",
                PaperDollIconKey::WeaponStaff => "Weapon-Staff-Empty.png",
                PaperDollIconKey::WeaponQuarterstaff => "Weapon-Quarterstaff-Empty.png",
                PaperDollIconKey::WeaponSword => "Weapon-Sword-Empty.png",
                PaperDollIconKey::WeaponGreatsword => "Weapon-Greatsword-Empty.png",
                PaperDollIconKey::WeaponMace => "Weapon-Mace-Empty.png",
                PaperDollIconKey::WeaponMaul => "Weapon-Maul-Empty.png",
                PaperDollIconKey::WeaponAxe => "Weapon-Axe-Empty.png",
                PaperDollIconKey::OffHandQuiver => "OffHand-Quiver-Empty.png",
                PaperDollIconKey::OffHandShield => "OffHand-Shield-Empty.png",
                PaperDollIconKey::OffHandBuckler => "OffHand-Buckler-Empty.png",
                PaperDollIconKey::OffHandFocus => "OffHand-Focus-Empty.png",
                PaperDollIconKey::SlotHelmet => "Slot-Helmet-Empty.png",
                PaperDollIconKey::SlotBodyArmour => "Slot-Body-Armour-Empty.png",
                PaperDollIconKey::SlotAmulet => "Slot-Amulet-Empty.png",
                PaperDollIconKey::SlotRingLeft => "Slot-Ring-Left-Empty.png",
                PaperDollIconKey::SlotRingRight => "Slot-Ring-Right-Empty.png",
                PaperDollIconKey::SlotGloves => "Slot-Gloves-Empty.png",
                PaperDollIconKey::SlotBelt => "Slot-Belt-Empty.png",
                PaperDollIconKey::SlotBoots => "Slot-Boots-Empty.png",
                PaperDollIconKey::SlotLifeFlask => "Slot-Life-Flask-Empty.png",
                PaperDollIconKey::SlotManaFlask => "Slot-Mana-Flask-Empty.png",
                PaperDollIconKey::SlotCharm1Frost => "Slot-Charm-1-Frost-Empty.png",
                PaperDollIconKey::SlotCharm2Bell => "Slot-Charm-2-Bell-Empty.png",
                PaperDollIconKey::SlotCharm3Stone => "Slot-Charm-3-Stone-Empty.png",
            }
        }
    }

    /// Embedded raw PNG bytes compiled into the binary (`include_bytes!`, zero runtime disk I/O).
    pub const fn png_bytes(self, equipped: bool) -> &'static [u8] {
        if equipped {
            match self {
                PaperDollIconKey::WeaponBow => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Bow.png")
                }
                PaperDollIconKey::WeaponBowSet2 => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Bow-Set2.png")
                }
                PaperDollIconKey::WeaponCrossbow => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Crossbow.png")
                }
                PaperDollIconKey::WeaponDagger => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Dagger.png")
                }
                PaperDollIconKey::WeaponClaw => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Claw.png")
                }
                PaperDollIconKey::WeaponSpear => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Spear.png")
                }
                PaperDollIconKey::WeaponWand => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Wand.png")
                }
                PaperDollIconKey::WeaponSceptre => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Sceptre.png")
                }
                PaperDollIconKey::WeaponStaff => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Staff.png")
                }
                PaperDollIconKey::WeaponQuarterstaff => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Quarterstaff.png")
                }
                PaperDollIconKey::WeaponSword => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Sword.png")
                }
                PaperDollIconKey::WeaponGreatsword => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Greatsword.png")
                }
                PaperDollIconKey::WeaponMace => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Mace.png")
                }
                PaperDollIconKey::WeaponMaul => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Maul.png")
                }
                PaperDollIconKey::WeaponAxe => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Weapon-Axe.png")
                }
                PaperDollIconKey::OffHandQuiver => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/OffHand-Quiver.png")
                }
                PaperDollIconKey::OffHandShield => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/OffHand-Shield.png")
                }
                PaperDollIconKey::OffHandBuckler => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/OffHand-Buckler.png")
                }
                PaperDollIconKey::OffHandFocus => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/OffHand-Focus.png")
                }
                PaperDollIconKey::SlotHelmet => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Helmet.png")
                }
                PaperDollIconKey::SlotBodyArmour => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Body-Armour.png")
                }
                PaperDollIconKey::SlotAmulet => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Amulet.png")
                }
                PaperDollIconKey::SlotRingLeft => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Ring-Left.png")
                }
                PaperDollIconKey::SlotRingRight => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Ring-Right.png")
                }
                PaperDollIconKey::SlotGloves => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Gloves.png")
                }
                PaperDollIconKey::SlotBelt => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Belt.png")
                }
                PaperDollIconKey::SlotBoots => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Boots.png")
                }
                PaperDollIconKey::SlotLifeFlask => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Life-Flask.png")
                }
                PaperDollIconKey::SlotManaFlask => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Mana-Flask.png")
                }
                PaperDollIconKey::SlotCharm1Frost => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Charm-1-Frost.png")
                }
                PaperDollIconKey::SlotCharm2Bell => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Charm-2-Bell.png")
                }
                PaperDollIconKey::SlotCharm3Stone => {
                    include_bytes!("../assets/icons/paper_doll/Equipped/Slot-Charm-3-Stone.png")
                }
            }
        } else {
            match self {
                PaperDollIconKey::WeaponBow => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Bow-Empty.png")
                }
                PaperDollIconKey::WeaponBowSet2 => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Bow-Set2-Empty.png")
                }
                PaperDollIconKey::WeaponCrossbow => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Crossbow-Empty.png")
                }
                PaperDollIconKey::WeaponDagger => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Dagger-Empty.png")
                }
                PaperDollIconKey::WeaponClaw => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Claw-Empty.png")
                }
                PaperDollIconKey::WeaponSpear => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Spear-Empty.png")
                }
                PaperDollIconKey::WeaponWand => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Wand-Empty.png")
                }
                PaperDollIconKey::WeaponSceptre => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Sceptre-Empty.png")
                }
                PaperDollIconKey::WeaponStaff => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Staff-Empty.png")
                }
                PaperDollIconKey::WeaponQuarterstaff => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Quarterstaff-Empty.png")
                }
                PaperDollIconKey::WeaponSword => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Sword-Empty.png")
                }
                PaperDollIconKey::WeaponGreatsword => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Greatsword-Empty.png")
                }
                PaperDollIconKey::WeaponMace => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Mace-Empty.png")
                }
                PaperDollIconKey::WeaponMaul => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Maul-Empty.png")
                }
                PaperDollIconKey::WeaponAxe => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Weapon-Axe-Empty.png")
                }
                PaperDollIconKey::OffHandQuiver => {
                    include_bytes!("../assets/icons/paper_doll/Empty/OffHand-Quiver-Empty.png")
                }
                PaperDollIconKey::OffHandShield => {
                    include_bytes!("../assets/icons/paper_doll/Empty/OffHand-Shield-Empty.png")
                }
                PaperDollIconKey::OffHandBuckler => {
                    include_bytes!("../assets/icons/paper_doll/Empty/OffHand-Buckler-Empty.png")
                }
                PaperDollIconKey::OffHandFocus => {
                    include_bytes!("../assets/icons/paper_doll/Empty/OffHand-Focus-Empty.png")
                }
                PaperDollIconKey::SlotHelmet => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Helmet-Empty.png")
                }
                PaperDollIconKey::SlotBodyArmour => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Body-Armour-Empty.png")
                }
                PaperDollIconKey::SlotAmulet => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Amulet-Empty.png")
                }
                PaperDollIconKey::SlotRingLeft => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Ring-Left-Empty.png")
                }
                PaperDollIconKey::SlotRingRight => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Ring-Right-Empty.png")
                }
                PaperDollIconKey::SlotGloves => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Gloves-Empty.png")
                }
                PaperDollIconKey::SlotBelt => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Belt-Empty.png")
                }
                PaperDollIconKey::SlotBoots => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Boots-Empty.png")
                }
                PaperDollIconKey::SlotLifeFlask => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Life-Flask-Empty.png")
                }
                PaperDollIconKey::SlotManaFlask => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Mana-Flask-Empty.png")
                }
                PaperDollIconKey::SlotCharm1Frost => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Charm-1-Frost-Empty.png")
                }
                PaperDollIconKey::SlotCharm2Bell => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Charm-2-Bell-Empty.png")
                }
                PaperDollIconKey::SlotCharm3Stone => {
                    include_bytes!("../assets/icons/paper_doll/Empty/Slot-Charm-3-Stone-Empty.png")
                }
            }
        }
    }
}

/// Decodes an embedded transparent RGBA PNG using `eframe`'s already-locked
/// decoder (`zero` new external crates).
pub fn decode_png_to_color_image(bytes: &[u8]) -> Result<ColorImage, String> {
    let icon = eframe::icon_data::from_png_bytes(bytes)
        .map_err(|err| format!("PNG decode failed: {err}"))?;
    let w = icon.width as usize;
    let h = icon.height as usize;
    if w == 0 || h == 0 || icon.rgba.len() != w * h * 4 {
        return Err(format!(
            "invalid decoded RGBA dimensions ({w}x{}, {} bytes)",
            h,
            icon.rgba.len()
        ));
    }
    Ok(ColorImage::from_rgba_unmultiplied([w, h], &icon.rgba))
}

/// Neutralizes any cool-blue slate tint on sculpted empty Paper Doll slot
/// reliefs into warm forged Nem-Obsidian gunmetal (`R >= G >= B`), matching
/// Round 4's `grayscale(1) sepia(0.18) brightness(1.72) contrast(1.06)` finish
/// while keeping alpha transparency intact.
pub fn neutralize_empty_paper_doll_rgba(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        let r = f32::from(px[0]) / 255.0;
        let g = f32::from(px[1]) / 255.0;
        let b = f32::from(px[2]) / 255.0;
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let apply = |scale: f32| -> u8 {
            let c = lum * scale * 1.72;
            let c = ((c - 0.5) * 1.06 + 0.5).clamp(0.0, 1.0);
            (c * 255.0).round() as u8
        };
        let nr = apply(1.063);
        let ng = apply(1.036).min(nr);
        let nb = apply(0.988).min(ng);
        px[0] = nr;
        px[1] = ng;
        px[2] = nb;
    }
}

/// Decodes an embedded empty Paper Doll PNG and neutralizes its cool-blue slate
/// cast into warm forged obsidian gunmetal (`R >= G >= B`).
pub fn decode_empty_paper_doll_color_image(bytes: &[u8]) -> Result<ColorImage, String> {
    let mut icon = eframe::icon_data::from_png_bytes(bytes)
        .map_err(|err| format!("PNG decode failed: {err}"))?;
    let w = icon.width as usize;
    let h = icon.height as usize;
    if w == 0 || h == 0 || icon.rgba.len() != w * h * 4 {
        return Err(format!(
            "invalid decoded RGBA dimensions ({w}x{}, {} bytes)",
            h,
            icon.rgba.len()
        ));
    }
    neutralize_empty_paper_doll_rgba(&mut icon.rgba);
    Ok(ColorImage::from_rgba_unmultiplied([w, h], &icon.rgba))
}

/// Lazy `TextureHandle` cache storing decoded Paper Doll icons on the `egui::Context`.
#[derive(Default)]
pub struct PaperDollIconCache {
    textures: HashMap<&'static str, TextureHandle>,
}

impl PaperDollIconCache {
    /// Returns the cached `TextureHandle` for `(key, equipped)`, decoding and
    /// uploading it to `ctx` on first use (`TextureOptions::LINEAR`).
    /// Empty slot reliefs automatically receive warm gunmetal tint neutralization.
    pub fn get_or_load(
        &mut self,
        ctx: &egui::Context,
        key: PaperDollIconKey,
        equipped: bool,
    ) -> Option<&TextureHandle> {
        let name = key.asset_filename(equipped);
        if !self.textures.contains_key(name) {
            let image = if equipped {
                decode_png_to_color_image(key.png_bytes(true)).ok()?
            } else {
                decode_empty_paper_doll_color_image(key.png_bytes(false)).ok()?
            };
            let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
            self.textures.insert(name, handle);
        }
        self.textures.get(name)
    }
}

/// Returns the UV rect for rendering `icon_key` inside `slot`.
///
/// When Off Hand (`Offhand` / `Offhand2`) displays a `Weapon-*` icon (dual-wielding
/// Daggers, Sceptres, Wands, Swords, etc.), flips UV horizontally so the off-hand
/// weapon mirrors symmetrically inward toward the character spine.
pub fn slot_icon_uv(slot: EquippedSlot, icon_key: PaperDollIconKey) -> Rect {
    if slot.is_off_hand() && icon_key.is_weapon() {
        Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0))
    } else {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
    }
}

/// Computes an aspect-ratio-preserving centered rect fitting `(tex_w, tex_h)` inside `bounds`.
pub fn fit_aspect_rect(bounds: Rect, tex_size: egui::Vec2) -> Rect {
    if bounds.width() <= 0.0 || bounds.height() <= 0.0 || tex_size.x <= 0.0 || tex_size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / tex_size.x).min(bounds.height() / tex_size.y);
    let draw_w = tex_size.x * scale;
    let draw_h = tex_size.y * scale;
    Rect::from_center_size(bounds.center(), egui::vec2(draw_w, draw_h))
}

fn strip_parentheticals(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Strict `Item Class:` -> icon archetype mapping (v0.3.2 F2 precedence).
pub fn resolve_icon_from_item_class(
    item_class: &str,
    base_type: &str,
    is_set2: bool,
) -> Option<PaperDollIconKey> {
    match item_class.trim().to_ascii_lowercase().as_str() {
        "bows" | "bow" => Some(if is_set2 {
            PaperDollIconKey::WeaponBowSet2
        } else {
            PaperDollIconKey::WeaponBow
        }),
        "crossbows" | "crossbow" => Some(PaperDollIconKey::WeaponCrossbow),
        "daggers" | "dagger" => Some(PaperDollIconKey::WeaponDagger),
        "claws" | "claw" | "talismans" | "talisman" => Some(PaperDollIconKey::WeaponClaw),
        "spears" | "spear" => Some(PaperDollIconKey::WeaponSpear),
        "wands" | "wand" => Some(PaperDollIconKey::WeaponWand),
        "sceptres" | "sceptre" => Some(PaperDollIconKey::WeaponSceptre),
        "staves" | "staff" => Some(PaperDollIconKey::WeaponStaff),
        "quarterstaves" | "quarterstaff" | "warstaves" | "warstaff" => {
            Some(PaperDollIconKey::WeaponQuarterstaff)
        }
        "one hand swords" | "one hand sword" | "one-handed swords" | "one-handed sword" => {
            Some(PaperDollIconKey::WeaponSword)
        }
        "two hand swords" | "two hand sword" | "two-handed swords" | "two-handed sword" => {
            Some(PaperDollIconKey::WeaponGreatsword)
        }
        "one hand maces" | "one hand mace" | "one-handed maces" | "one-handed mace" | "flails"
        | "flail" => Some(PaperDollIconKey::WeaponMace),
        "two hand maces" | "two hand mace" | "two-handed maces" | "two-handed mace" => {
            Some(PaperDollIconKey::WeaponMaul)
        }
        "one hand axes" | "one hand axe" | "one-handed axes" | "one-handed axe"
        | "two hand axes" | "two hand axe" | "two-handed axes" | "two-handed axe" | "axes"
        | "axe" => Some(PaperDollIconKey::WeaponAxe),
        "quivers" | "quiver" => Some(PaperDollIconKey::OffHandQuiver),
        "bucklers" | "buckler" => Some(PaperDollIconKey::OffHandBuckler),
        "foci" | "focus" | "focuses" => Some(PaperDollIconKey::OffHandFocus),
        "shields" | "shield" => {
            let lower_base = strip_parentheticals(base_type).to_ascii_lowercase();
            if lower_base.contains("buckler") {
                Some(PaperDollIconKey::OffHandBuckler)
            } else {
                Some(PaperDollIconKey::OffHandShield)
            }
        }
        _ => None,
    }
}

const ICON_KEYWORDS: &[(&str, PaperDollIconKey)] = &[
    // Specific multi-word / longer keywords first (longest-match wins).
    ("two-handed sword", PaperDollIconKey::WeaponGreatsword),
    ("two hand sword", PaperDollIconKey::WeaponGreatsword),
    ("two-handed mace", PaperDollIconKey::WeaponMaul),
    ("two hand mace", PaperDollIconKey::WeaponMaul),
    ("two-handed axe", PaperDollIconKey::WeaponAxe),
    ("two hand axe", PaperDollIconKey::WeaponAxe),
    ("quarterstaff", PaperDollIconKey::WeaponQuarterstaff),
    ("crest shield", PaperDollIconKey::OffHandShield),
    ("tower shield", PaperDollIconKey::OffHandShield),
    ("trenchtimbre", PaperDollIconKey::WeaponMace),
    ("greathammer", PaperDollIconKey::WeaponMaul),
    ("greatsword", PaperDollIconKey::WeaponGreatsword),
    ("greatclub", PaperDollIconKey::WeaponMaul),
    ("talisman", PaperDollIconKey::WeaponClaw),
    ("belmund", PaperDollIconKey::WeaponDagger),
    ("crossbow", PaperDollIconKey::WeaponCrossbow),
    ("greataxe", PaperDollIconKey::WeaponAxe),
    ("shortbow", PaperDollIconKey::WeaponBow),
    ("warstaff", PaperDollIconKey::WeaponQuarterstaff),
    ("stiletto", PaperDollIconKey::WeaponDagger),
    ("longbow", PaperDollIconKey::WeaponBow),
    ("buckler", PaperDollIconKey::OffHandBuckler),
    ("javelin", PaperDollIconKey::WeaponSpear),
    ("sceptre", PaperDollIconKey::WeaponSceptre),
    ("piercer", PaperDollIconKey::WeaponDagger),
    ("breaker", PaperDollIconKey::WeaponDagger),
    ("dagger", PaperDollIconKey::WeaponDagger),
    ("quiver", PaperDollIconKey::OffHandQuiver),
    ("shield", PaperDollIconKey::OffHandShield),
    ("hammer", PaperDollIconKey::WeaponMace),
    ("spear", PaperDollIconKey::WeaponSpear),
    ("staff", PaperDollIconKey::WeaponStaff),
    ("sword", PaperDollIconKey::WeaponSword),
    ("flail", PaperDollIconKey::WeaponMace),
    ("focus", PaperDollIconKey::OffHandFocus),
    ("targe", PaperDollIconKey::OffHandShield),
    ("talon", PaperDollIconKey::WeaponClaw),
    ("knife", PaperDollIconKey::WeaponDagger),
    ("shank", PaperDollIconKey::WeaponDagger),
    ("skean", PaperDollIconKey::WeaponDagger),
    ("foci", PaperDollIconKey::OffHandFocus),
    ("claw", PaperDollIconKey::WeaponClaw),
    ("kris", PaperDollIconKey::WeaponDagger),
    ("shiv", PaperDollIconKey::WeaponDagger),
    ("wand", PaperDollIconKey::WeaponWand),
    ("maul", PaperDollIconKey::WeaponMaul),
    ("mace", PaperDollIconKey::WeaponMace),
    ("club", PaperDollIconKey::WeaponMace),
    ("bow", PaperDollIconKey::WeaponBow),
    ("axe", PaperDollIconKey::WeaponAxe),
];

/// Resolves a weapon or off-hand icon archetype from a base-type / recommendation string
/// using longest-keyword match (stripping parentheticals cleanly).
pub fn resolve_icon_from_keywords(raw: &str, is_set2: bool) -> Option<PaperDollIconKey> {
    let cleaned = strip_parentheticals(raw).to_ascii_lowercase();
    if cleaned.trim().is_empty() {
        return None;
    }
    let mut best: Option<(usize, PaperDollIconKey)> = None;
    for &(kw, key) in ICON_KEYWORDS {
        if cleaned.contains(kw) {
            let len = kw.len();
            if best.is_none_or(|(best_len, _)| len > best_len) {
                best = Some((len, key));
            }
        }
    }
    best.map(|(_, key)| {
        if is_set2 && key == PaperDollIconKey::WeaponBow {
            PaperDollIconKey::WeaponBowSet2
        } else {
            key
        }
    })
}

/// 2-Tier Dynamic Paper Doll Icon Resolver (Section 5 of `egui-Paper-Doll-Geometry-Spec.md`):
///
/// - **Tier 1 (Equipped Item Wins):** When an item is equipped in `slot`, resolves from
///   the item's parsed `Item Class:` (strict precedence) with `base_type` keyword fallback.
/// - **Tier 2 (Active Build + Active Act/Bracket Fallback):** When `slot` is empty,
///   resolves from the active `LevelBracket`'s recommended base / leveling unique /
///   `weapon_bases` so switching builds OR switching Acts immediately updates the
///   Main Hand and Off Hand sculpted relief icons.
pub fn resolve_slot_icon_key(
    slot: EquippedSlot,
    equipped_item: Option<&EquippedItem>,
    bracket: Option<&LevelBracket>,
    build: Option<&BuildPack>,
) -> PaperDollIconKey {
    match slot {
        EquippedSlot::Helmet => PaperDollIconKey::SlotHelmet,
        EquippedSlot::BodyArmour => PaperDollIconKey::SlotBodyArmour,
        EquippedSlot::Amulet => PaperDollIconKey::SlotAmulet,
        EquippedSlot::Ring1 => PaperDollIconKey::SlotRingLeft,
        EquippedSlot::Ring2 => PaperDollIconKey::SlotRingRight,
        EquippedSlot::Gloves => PaperDollIconKey::SlotGloves,
        EquippedSlot::Belt => PaperDollIconKey::SlotBelt,
        EquippedSlot::Boots => PaperDollIconKey::SlotBoots,
        EquippedSlot::LifeFlask => PaperDollIconKey::SlotLifeFlask,
        EquippedSlot::ManaFlask => PaperDollIconKey::SlotManaFlask,
        EquippedSlot::Charm1 => PaperDollIconKey::SlotCharm1Frost,
        EquippedSlot::Charm2 => PaperDollIconKey::SlotCharm2Bell,
        EquippedSlot::Charm3 => PaperDollIconKey::SlotCharm3Stone,
        EquippedSlot::Weapon | EquippedSlot::Weapon2 => {
            let is_set2 = slot == EquippedSlot::Weapon2;
            // Tier 1: Equipped item wins.
            if let Some(item) = equipped_item {
                if let Some(key) =
                    resolve_icon_from_item_class(&item.item_class, &item.base_type, is_set2)
                {
                    return key;
                }
                if let Some(key) = resolve_icon_from_keywords(&item.base_type, is_set2) {
                    return key;
                }
            }
            // Tier 2: Active bracket recommended base -> leveling unique -> weapon_bases -> build hint.
            if let Some(bk) = bracket {
                if let Some(gp) = bk
                    .gear_priorities
                    .iter()
                    .find(|g| g.slot == GearSlot::Weapon)
                {
                    if let Some(base) = gp.recommended_base.as_deref()
                        && let Some(key) = resolve_icon_from_keywords(base, is_set2)
                    {
                        return key;
                    }
                    if let Some(uniq) = gp.leveling_unique.as_deref()
                        && let Some(key) = resolve_icon_from_keywords(uniq, is_set2)
                    {
                        return key;
                    }
                }
                if let Some(wb0) = bk.weapon_bases.first()
                    && let Some(key) = resolve_icon_from_keywords(wb0, is_set2)
                {
                    return key;
                }
                if let Some(key) = resolve_icon_from_keywords(&bk.vendor_regex, is_set2) {
                    return key;
                }
            }
            if let Some(b) = build
                && let Some(key) = resolve_icon_from_keywords(&b.name, is_set2)
            {
                return key;
            }
            PaperDollIconKey::WeaponSword
        }
        EquippedSlot::Offhand | EquippedSlot::Offhand2 => {
            let is_set2 = slot == EquippedSlot::Offhand2;
            // Tier 1: Equipped item wins.
            if let Some(item) = equipped_item {
                if let Some(key) =
                    resolve_icon_from_item_class(&item.item_class, &item.base_type, is_set2)
                {
                    return key;
                }
                if let Some(key) = resolve_icon_from_keywords(&item.base_type, is_set2) {
                    return key;
                }
            }
            // Tier 2: Active bracket Offhand priority -> leveling unique -> weapon_bases[1] -> archetype fallback.
            if let Some(bk) = bracket {
                if let Some(gp) = bk
                    .gear_priorities
                    .iter()
                    .find(|g| g.slot == GearSlot::Offhand)
                {
                    if let Some(base) = gp.recommended_base.as_deref()
                        && let Some(key) = resolve_icon_from_keywords(base, is_set2)
                    {
                        return key;
                    }
                    if let Some(uniq) = gp.leveling_unique.as_deref()
                        && let Some(key) = resolve_icon_from_keywords(uniq, is_set2)
                    {
                        return key;
                    }
                }
                if let Some(wb1) = bk.weapon_bases.get(1)
                    && let Some(key) = resolve_icon_from_keywords(wb1, is_set2)
                {
                    return key;
                }
                // Archetype-aware off-hand fallback when Offhand has no explicit base:
                let mh_key = resolve_slot_icon_key(EquippedSlot::Weapon, None, Some(bk), build);
                if matches!(
                    mh_key,
                    PaperDollIconKey::WeaponBow | PaperDollIconKey::WeaponBowSet2
                ) {
                    return PaperDollIconKey::OffHandQuiver;
                }
                if mh_key == PaperDollIconKey::WeaponDagger {
                    return PaperDollIconKey::WeaponDagger;
                }
            }
            PaperDollIconKey::OffHandShield
        }
    }
}

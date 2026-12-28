//! Visual Equipped Gear True PoE 2 Paper-Doll & Direct Trade2 Centerpiece (`Tab 3: 3. Gear & Trade`).
//!
//! 100% local and GGG ToS safe: pure `egui::Painter` vector slot silhouettes,
//! authentic PoE 2 inventory geometry (Main Hand & Off Hand with synced `[I]`/`[II]`
//! Weapon Set swap tabs, Helmet, Body Armour, Amulet, Left/Right Rings, Gloves,
//! Belt, Boots, Life Flask, Mana Flask, and 3-slot horizontal Charm strip),
//! dedicated Upgrade Status summary bar outside the doll, live resistance/attribute/DPS
//! aggregation, slot-direct `Ctrl+V` paste, and explicit-click official
//! `pathofexile.com/trade2` URL launch & copy on every slot.

use std::collections::BTreeMap;

use eframe::egui::{
    self, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use nem_poe2_core::{
    EquippedGearTotals, EquippedItem, EquippedSlot, EquippedSlotEvaluation, GearSlotPriority,
    ItemRarity, SessionEvent, SlotUpgradeGrade, WeaponSet,
    aggregate_equipped_totals_for_weapon_set,
};

use crate::app::CompanionApp;
use crate::theme::{
    self, BG_ELEVATED, BG_OBSIDIAN, BG_PLATE_ALT, BG_STAGE, BG_SURFACE, BG_VOID, BLUE, BORDER,
    BORDER_STRONG, BRAND, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GREEN, GREEN_SOFT, INK,
    INK_DIM, INK_MUTED, INK_SECONDARY, RED, RED_SOFT,
};

/// Exact deterministic geometry of the True PoE 2 Paper Doll inside `doll_rect`.
#[derive(Debug, Clone)]
pub struct PaperDollLayout {
    pub doll_rect: Rect,
    pub main_hand_tabs: [Rect; 2],
    pub off_hand_tabs: [Rect; 2],
    pub charm_strip_rect: Rect,
    pub slot_rects: BTreeMap<EquippedSlot, Rect>,
}

impl PaperDollLayout {
    /// Returns the exact bounding rect of `slot` in this layout, if currently visible.
    pub fn rect_of(&self, slot: EquippedSlot) -> Option<Rect> {
        self.slot_rects.get(&slot).copied()
    }
}

/// Computes the deterministic True PoE 2 inventory silhouette rects inside `doll_rect`
/// for the active `weapon_set`, scaling cleanly across `960x600` and `1280x820`
/// with zero overlap and zero horizontal overflow.
pub fn compute_paper_doll_layout(doll_rect: Rect, weapon_set: WeaponSet) -> PaperDollLayout {
    let pad = 6.0_f32;
    let inner_w = (doll_rect.width() - pad * 2.0).max(280.0);
    let g = 6.0_f32;

    let x0 = doll_rect.left() + pad;
    let y0 = doll_rect.top() + pad;

    // 5 symmetric horizontal tracks matching the in-game PoE 2 inventory silhouette:
    // [Main Hand] [Left Ring] [Helmet / Body Armour / Belt] [Amulet / Right Ring] [Off Hand]
    let u = (inner_w - 4.0 * g) / 5.50;
    let w_wpn = (u * 1.18).floor();
    let w_jewel = (u * 0.86).floor();
    let w_center = (inner_w - 4.0 * g - 2.0 * w_wpn - 2.0 * w_jewel).floor();

    let x_mh = x0;
    let x_lring = x_mh + w_wpn + g;
    let x_center = x_lring + w_jewel + g;
    let x_rj = x_center + w_center + g;
    let x_oh = x_rj + w_jewel + g;

    // Vertical tracks matching exact PoE 2 proportions (all 15 slots fit above the fold at 1280x820).
    let tab_h = 20.0_f32;
    let y_top = y0 + tab_h;
    let h_helm = 66.0_f32;
    let y_body = y_top + h_helm + g;
    let h_body = 130.0_f32;
    let h_jewel = ((h_body - g) * 0.5).floor();
    let y_ring = y_body + h_jewel + g;
    let h_wpn = h_helm + g + h_body;

    let y_belt = y_body + h_body + g;
    let h_belt = 60.0_f32;
    let h_gb = 66.0_f32;
    let w_gb = ((w_wpn + g + w_jewel) * 0.64).floor();

    let y_bot = y_belt + h_gb + g;
    let h_flask = 78.0_f32;
    let h_charm = 66.0_f32;
    let y_charm = y_bot + ((h_flask - h_charm) * 0.5).floor();

    // Attached [I] [II] weapon set swap tabs directly above Main Hand & Off Hand.
    let tab_gap = 3.0_f32;
    let half_tab_w = ((w_wpn - tab_gap) * 0.5).floor();
    let main_hand_tabs = [
        Rect::from_min_size(pos2(x_mh, y0), vec2(half_tab_w, tab_h - 1.0)),
        Rect::from_min_size(
            pos2(x_mh + half_tab_w + tab_gap, y0),
            vec2(w_wpn - half_tab_w - tab_gap, tab_h - 1.0),
        ),
    ];
    let off_hand_tabs = [
        Rect::from_min_size(pos2(x_oh, y0), vec2(half_tab_w, tab_h - 1.0)),
        Rect::from_min_size(
            pos2(x_oh + half_tab_w + tab_gap, y0),
            vec2(w_wpn - half_tab_w - tab_gap, tab_h - 1.0),
        ),
    ];

    // Main slots.
    let main_hand_rect = Rect::from_min_size(pos2(x_mh, y_top), vec2(w_wpn, h_wpn));
    let off_hand_rect = Rect::from_min_size(pos2(x_oh, y_top), vec2(w_wpn, h_wpn));
    let helmet_rect = Rect::from_min_size(pos2(x_center, y_top), vec2(w_center, h_helm));
    let body_rect = Rect::from_min_size(pos2(x_center, y_body), vec2(w_center, h_body));
    let amulet_rect = Rect::from_min_size(pos2(x_rj, y_body), vec2(w_jewel, h_jewel));
    let left_ring_rect = Rect::from_min_size(pos2(x_lring, y_ring), vec2(w_jewel, h_jewel));
    let right_ring_rect = Rect::from_min_size(pos2(x_rj, y_ring), vec2(w_jewel, h_jewel));
    let belt_rect = Rect::from_min_size(pos2(x_center, y_belt), vec2(w_center, h_belt));
    let gloves_rect = Rect::from_min_size(pos2(x_lring + w_jewel - w_gb, y_belt), vec2(w_gb, h_gb));
    let boots_rect = Rect::from_min_size(pos2(x_rj, y_belt), vec2(w_gb, h_gb));

    // Bottom Flask + 3-Charm horizontal strip.
    let w_flask = (w_wpn * 0.86).clamp(80.0, 122.0).floor();
    let charm_pad = 5.0_f32;
    let flask_gap = g + 2.0;
    let charm_strip_max_w = (inner_w - 2.0 * w_flask - 2.0 * flask_gap).max(204.0);
    let charm_strip_w = (w_center + w_jewel * 1.75)
        .min(charm_strip_max_w)
        .max(204.0)
        .floor();
    let center_x = x_center + w_center * 0.5;
    let charm_strip_left = (center_x - charm_strip_w * 0.5).floor();
    let charm_strip_rect = Rect::from_min_size(
        pos2(charm_strip_left, y_charm - charm_pad),
        vec2(charm_strip_w, h_charm + charm_pad * 2.0),
    );

    let charm_gap = 5.0_f32;
    let charm_inner_w = charm_strip_w - charm_pad * 2.0;
    let charm_w = ((charm_inner_w - charm_gap * 2.0) / 3.0).floor();
    let c1_x = charm_strip_left + charm_pad;
    let c2_x = c1_x + charm_w + charm_gap;
    let c3_x = c2_x + charm_w + charm_gap;
    let c3_w = (charm_strip_left + charm_strip_w - charm_pad - c3_x).max(charm_w);

    let charm1_rect = Rect::from_min_size(pos2(c1_x, y_charm), vec2(charm_w, h_charm));
    let charm2_rect = Rect::from_min_size(pos2(c2_x, y_charm), vec2(charm_w, h_charm));
    let charm3_rect = Rect::from_min_size(pos2(c3_x, y_charm), vec2(c3_w, h_charm));

    let life_right = charm_strip_rect.left() - flask_gap;
    let life_left = (life_right - w_flask).max(x0);
    let life_flask_rect = Rect::from_min_size(
        pos2(life_left, y_bot),
        vec2(life_right - life_left, h_flask),
    );

    let mana_left = charm_strip_rect.right() + flask_gap;
    let mana_right = (mana_left + w_flask).min(x0 + inner_w);
    let mana_flask_rect = Rect::from_min_size(
        pos2(mana_left, y_bot),
        vec2(mana_right - mana_left, h_flask),
    );

    let mut slot_rects = BTreeMap::new();
    slot_rects.insert(weapon_set.main_hand_slot(), main_hand_rect);
    slot_rects.insert(weapon_set.off_hand_slot(), off_hand_rect);
    slot_rects.insert(EquippedSlot::Helmet, helmet_rect);
    slot_rects.insert(EquippedSlot::BodyArmour, body_rect);
    slot_rects.insert(EquippedSlot::Amulet, amulet_rect);
    slot_rects.insert(EquippedSlot::Ring1, left_ring_rect);
    slot_rects.insert(EquippedSlot::Ring2, right_ring_rect);
    slot_rects.insert(EquippedSlot::Gloves, gloves_rect);
    slot_rects.insert(EquippedSlot::Belt, belt_rect);
    slot_rects.insert(EquippedSlot::Boots, boots_rect);
    slot_rects.insert(EquippedSlot::LifeFlask, life_flask_rect);
    slot_rects.insert(EquippedSlot::ManaFlask, mana_flask_rect);
    slot_rects.insert(EquippedSlot::Charm1, charm1_rect);
    slot_rects.insert(EquippedSlot::Charm2, charm2_rect);
    slot_rects.insert(EquippedSlot::Charm3, charm3_rect);

    PaperDollLayout {
        doll_rect,
        main_hand_tabs,
        off_hand_tabs,
        charm_strip_rect,
        slot_rects,
    }
}

/// Minimum height of the True PoE 2 Paper Doll coordinate canvas.
pub const PAPER_DOLL_CANVAS_HEIGHT: f32 = 390.0;

/// Renders **`3. Gear & Trade`** (`AppTab::GearAndTrade`) fitting cleanly at
/// both `960x600` and `1280x820` with zero horizontal overflow.
pub fn render_gear_and_trade_tab(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let Some(active_build) = app.session.active_build().cloned() else {
        crate::tabs::render_empty_builds_card(app, ui);
        return;
    };
    app.selected_bracket_idx = active_build.clamp_bracket_index(app.selected_bracket_idx);
    let Some(bracket) = active_build.brackets.get(app.selected_bracket_idx).cloned() else {
        ui.label("No level bracket available for this build.");
        return;
    };

    let active_weapon_set = app.active_weapon_set();
    let equipped_map: BTreeMap<EquippedSlot, EquippedItem> = app
        .session
        .active_equipped_gear()
        .cloned()
        .unwrap_or_default();
    let totals = aggregate_equipped_totals_for_weapon_set(&equipped_map, active_weapon_set);
    let gear_eval = app
        .session
        .evaluate_active_equipped_gear(Some(app.selected_bracket_idx));

    let alt_set = active_weapon_set.opposite();
    let alt_set_equipped_count = [alt_set.main_hand_slot(), alt_set.off_hand_slot()]
        .into_iter()
        .filter(|s| equipped_map.contains_key(s))
        .count();

    let visible_slots = EquippedSlot::visible_for_weapon_set(active_weapon_set);
    let stale_count = gear_eval.upgrade_priority_count;
    let fresh_count = totals.equipped_count.saturating_sub(stale_count);
    let missing_count = visible_slots.len().saturating_sub(totals.equipped_count);

    let mut do_paste_clipboard: Option<Option<EquippedSlot>> = None;
    let mut do_drawer_parse: Option<(String, Option<EquippedSlot>)> = None;
    let mut do_clear_all = false;
    let mut do_clear_slot: Option<EquippedSlot> = None;
    let mut do_trade_slot: Option<EquippedSlot> = None;
    let mut do_copy_trade_url: Option<EquippedSlot> = None;
    let mut do_trade_unique: Option<String> = None;
    let mut select_slot_req: Option<EquippedSlot> = None;
    let mut switch_weapon_set_req: Option<WeaponSet> = None;

    let avail_w = (ui.available_width() - 14.0).floor().max(240.0);
    ui.set_max_width(avail_w);

    // -----------------------------------------------------------------------
    // 1. DEDICATED COMPACT SUMMARY & UPGRADE STATUS BAR (OUTSIDE THE DOLL)
    // -----------------------------------------------------------------------
    theme::card_frame().show(ui, |ui| {
        let card_inner_w = (avail_w - 32.0).max(200.0);
        ui.set_width(card_inner_w);
        ui.set_max_width(card_inner_w);
        ui.spacing_mut().item_spacing.y = 4.0;

        // Row 1: Primary Paste CTA + Equipped / Stale / Fresh / Missing summary pills.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            theme::card_heading(ui, "Equipped Gear & Upgrade Status");
            if theme::accent_button(
                ui,
                "Paste Equipped Item (Ctrl+V)",
                CYAN,
                CYAN_SOFT,
                CYAN,
                true,
            )
            .on_hover_text(
                "Read PoE 2 Ctrl+C / Alt+Ctrl+C item tooltip(s) from clipboard (100% local)",
            )
            .clicked()
            {
                do_paste_clipboard = Some(None);
            }
            let drawer_open = app.gear_paste_drawer_open;
            if theme::seg_button(ui, "Paste Box...", drawer_open, CYAN) {
                app.gear_paste_drawer_open = !app.gear_paste_drawer_open;
            }
            theme::tag_badge(
                ui,
                &format!("{}/15 Equipped", totals.equipped_count),
                if totals.equipped_count > 0 {
                    GREEN
                } else {
                    INK_DIM
                },
                if totals.equipped_count > 0 {
                    GREEN_SOFT
                } else {
                    BG_STAGE
                },
                if totals.equipped_count > 0 {
                    GREEN
                } else {
                    BORDER
                },
            );
            if stale_count > 0 {
                theme::tag_badge(ui, &format!("{stale_count} Stale"), RED, RED_SOFT, RED);
            }
            if fresh_count > 0 {
                theme::tag_badge(
                    ui,
                    &format!("{fresh_count} On-Pace"),
                    GREEN,
                    GREEN_SOFT,
                    GREEN,
                );
            }
            if missing_count > 0 {
                theme::tag_badge(
                    ui,
                    &format!("{missing_count} Empty"),
                    INK_DIM,
                    BG_STAGE,
                    BORDER,
                );
            }
            if alt_set_equipped_count > 0 {
                theme::tag_badge(
                    ui,
                    &format!("Set {}: {alt_set_equipped_count}/2", alt_set.label()),
                    GOLD,
                    GOLD_SOFT,
                    GOLD,
                );
            }
            if totals.equipped_count > 0
                && (totals.fire_res < 75 || totals.cold_res < 75 || totals.lightning_res < 75)
            {
                theme::tag_badge(ui, "UNCAPPED RES", RED, RED_SOFT, RED);
            }
            if !equipped_map.is_empty()
                && theme::accent_button(ui, "Clear Gear", RED, RED_SOFT, RED, true).clicked()
            {
                do_clear_all = true;
            }
        });

        // Collapsible manual/batch Paste Box drawer (all 17 logical slots).
        if app.gear_paste_drawer_open {
            Frame::new()
                .fill(BG_STAGE)
                .stroke(Stroke::new(1.0, CYAN))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let drawer_w = (card_inner_w - 24.0).max(160.0);
                    ui.set_width(drawer_w);
                    ui.set_max_width(drawer_w);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("EQUIPPED GEAR PASTE BOX (SINGLE OR BATCH)")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(CYAN),
                        );
                        let target_label = app
                            .gear_paste_target_slot
                            .map(|s| s.display_name())
                            .unwrap_or("Auto Slot");
                        egui::ComboBox::from_id_salt("doll_paste_target_slot_combo")
                            .selected_text(target_label)
                            .width(135.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut app.gear_paste_target_slot,
                                    None,
                                    "Auto Slot",
                                );
                                for slot in EquippedSlot::ALL {
                                    ui.selectable_value(
                                        &mut app.gear_paste_target_slot,
                                        Some(slot),
                                        slot.display_name(),
                                    );
                                }
                            });
                        if ui.small_button("Close").clicked() {
                            app.gear_paste_drawer_open = false;
                        }
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut app.gear_paste_drawer_text)
                            .desired_rows(4)
                            .desired_width(drawer_w)
                            .font(egui::FontId::monospace(11.0))
                            .hint_text(
                                "Hover item(s) in PoE 2 (weapons, armor, flasks, charms), press Ctrl+C, and paste here...",
                            ),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let has_text = !app.gear_paste_drawer_text.trim().is_empty();
                        if theme::primary_button(ui, "Parse & Equip", has_text).clicked()
                            && has_text
                        {
                            do_drawer_parse = Some((
                                app.gear_paste_drawer_text.clone(),
                                app.gear_paste_target_slot,
                            ));
                        }
                        if ui.button("Clear Box").clicked() {
                            app.gear_paste_drawer_text.clear();
                        }
                        if let Some((fb, is_err)) = &app.last_gear_paste_feedback {
                            ui.label(
                                RichText::new(fb)
                                    .size(11.5)
                                    .color(if *is_err { RED } else { GREEN }),
                            );
                        }
                    });
                });
        }

        // Row 2: Top Upgrades Right Now quick-select strip (strictly OUTSIDE the doll).
        let (status_border, status_fill, status_color) = if stale_count > 0 {
            (RED, RED_SOFT, RED)
        } else if totals.equipped_count > 0 {
            (GREEN, GREEN_SOFT, GREEN)
        } else {
            (BORDER, BG_STAGE, BRONZE)
        };
        Frame::new()
            .fill(status_fill)
            .stroke(Stroke::new(1.0, status_border))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                let bar_w = (card_inner_w - 20.0).max(160.0);
                ui.set_width(bar_w);
                ui.set_max_width(bar_w);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        RichText::new("UPGRADE STATUS")
                            .monospace()
                            .strong()
                            .size(10.0)
                            .color(status_color),
                    );
                    if !gear_eval.top_upgrades.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Top Upgrades Right Now (Lv {}):",
                                gear_eval.evaluated_at_level
                            ))
                            .size(11.0)
                            .color(INK_SECONDARY),
                        );
                        for ev in gear_eval.top_upgrades.iter().take(3) {
                            Frame::new()
                                .fill(BG_OBSIDIAN)
                                .stroke(Stroke::new(1.0, RED))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(format!(
                                                        "{}: {}",
                                                        ev.slot.short_label(),
                                                        truncate_chars(&ev.item.item_name, 16)
                                                    ))
                                                    .size(10.5)
                                                    .strong()
                                                    .color(INK),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "Select {} ({})",
                                                ev.slot.display_name(),
                                                ev.reason
                                            ))
                                            .clicked()
                                        {
                                            select_slot_req = Some(ev.slot);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Trade2")
                                                        .size(9.5)
                                                        .strong()
                                                        .color(CYAN),
                                                )
                                                .fill(CYAN_SOFT)
                                                .stroke(Stroke::new(1.0, CYAN))
                                                .corner_radius(CornerRadius::same(2)),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "Open official Trade2 search for {}",
                                                ev.slot.display_name()
                                            ))
                                            .clicked()
                                        {
                                            do_trade_slot = Some(ev.slot);
                                        }
                                    });
                                });
                        }
                    } else if totals.equipped_count > 0 {
                        ui.label(
                            RichText::new(format!(
                                "All {} pasted slot(s) on-pace for Lv {} (Weapon Set {})",
                                totals.equipped_count,
                                gear_eval.evaluated_at_level,
                                active_weapon_set.label()
                            ))
                            .size(11.0)
                            .color(INK_SECONDARY),
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                "Press Ctrl+C on any PoE 2 item and Ctrl+V here to track upgrades & launch 1-click Trade2 searches (100% Local)",
                            )
                            .size(11.0)
                            .color(INK_MUTED),
                        );
                    }
                });
            });

        // Row 3: Resistances (4 cap tiles) + Core Attribute/DPS strip.
        let res_gap = 8.0_f32;
        let res_tile_w = ((card_inner_w - res_gap * 3.0) / 4.0).floor().max(80.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = res_gap;
            render_resistance_tile(ui, res_tile_w, "FIRE", totals.fire_res, false);
            render_resistance_tile(ui, res_tile_w, "COLD", totals.cold_res, false);
            render_resistance_tile(ui, res_tile_w, "LIGHT", totals.lightning_res, false);
            render_resistance_tile(ui, res_tile_w, "CHAOS", totals.chaos_res, true);
        });

        render_attribute_and_dps_strip(ui, &totals, active_weapon_set);
    });

    ui.add_space(6.0);

    // -----------------------------------------------------------------------
    // 2. MAIN SPLIT BODY: Left True PoE 2 Paper-Doll (~60%) | Right Inspector (~40%)
    // -----------------------------------------------------------------------
    let split_gap = 10.0_f32;
    let left_w = ((avail_w - split_gap) * 0.60).floor().max(380.0);
    let right_w = (avail_w - split_gap - left_w).floor().max(260.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = split_gap;

        // LEFT COLUMN: Authentic PoE 2 Spatial Paper-Doll Silhouette.
        ui.allocate_ui_with_layout(
            vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(left_w);
                ui.set_max_width(left_w);
                theme::card_frame().show(ui, |ui| {
                    let doll_inner_w = (left_w - 32.0).max(300.0);
                    ui.set_width(doll_inner_w);
                    ui.set_max_width(doll_inner_w);
                    ui.spacing_mut().item_spacing.y = 6.0;

                    ui.horizontal_wrapped(|ui| {
                        theme::card_heading(ui, "PoE 2 Paper Doll");
                        theme::tag_badge(
                            ui,
                            &format!("Weapon Set {}", active_weapon_set.label()),
                            GOLD,
                            GOLD_SOFT,
                            GOLD,
                        );
                        ui.label(
                            RichText::new("Click slot to inspect · Ctrl+V to paste")
                                .monospace()
                                .size(10.0)
                                .color(INK_DIM),
                        );
                    });

                    // Allocate the deterministic paper-doll canvas rect.
                    let (doll_rect, _) = ui.allocate_exact_size(
                        vec2(doll_inner_w, PAPER_DOLL_CANVAS_HEIGHT),
                        Sense::hover(),
                    );
                    let layout = compute_paper_doll_layout(doll_rect, active_weapon_set);

                    // Subtle obsidian backdrop & 3-Charm horizontal bezel frame.
                    let painter = ui.painter();
                    painter.rect_filled(doll_rect, CornerRadius::same(4), BG_VOID);
                    painter.rect_stroke(
                        doll_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0, BORDER),
                        StrokeKind::Inside,
                    );
                    painter.rect_filled(
                        layout.charm_strip_rect,
                        CornerRadius::same(3),
                        BG_OBSIDIAN,
                    );
                    painter.rect_stroke(
                        layout.charm_strip_rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0, BRONZE),
                        StrokeKind::Inside,
                    );

                    // Attached [I] [II] Weapon Set swap tabs directly above Main Hand and Off Hand.
                    render_weapon_set_tabs(
                        ui,
                        "mh_swap",
                        layout.main_hand_tabs,
                        active_weapon_set,
                        equipped_map.contains_key(&EquippedSlot::Weapon),
                        equipped_map.contains_key(&EquippedSlot::Weapon2),
                        &mut switch_weapon_set_req,
                    );
                    render_weapon_set_tabs(
                        ui,
                        "oh_swap",
                        layout.off_hand_tabs,
                        active_weapon_set,
                        equipped_map.contains_key(&EquippedSlot::Offhand),
                        equipped_map.contains_key(&EquippedSlot::Offhand2),
                        &mut switch_weapon_set_req,
                    );

                    // Render every one of the 15 visible PoE 2 inventory slots in its exact rect.
                    for (&slot, &slot_rect) in &layout.slot_rects {
                        let priority = slot
                            .to_gear_slot()
                            .and_then(|gs| bracket.gear_priorities.iter().find(|gp| gp.slot == gs));
                        render_positioned_doll_slot(
                            ui,
                            slot_rect,
                            slot,
                            app.selected_paper_doll_slot == slot,
                            equipped_map.get(&slot),
                            gear_eval.evaluations.iter().find(|e| e.slot == slot),
                            priority,
                            &mut select_slot_req,
                            &mut do_paste_clipboard,
                            &mut do_trade_slot,
                        );
                    }
                });
            },
        );

        // RIGHT COLUMN: Selected Slot Inspector & Direct Trade2 Centerpiece.
        ui.allocate_ui_with_layout(
            vec2(right_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(right_w);
                ui.set_max_width(right_w);
                render_selected_slot_inspector(
                    app,
                    ui,
                    right_w,
                    &bracket,
                    &equipped_map,
                    &gear_eval,
                    active_weapon_set,
                    &mut switch_weapon_set_req,
                    &mut do_paste_clipboard,
                    &mut do_clear_slot,
                    &mut do_trade_slot,
                    &mut do_copy_trade_url,
                    &mut do_trade_unique,
                );
            },
        );
    });

    // Apply deferred actions cleanly outside borrow scopes.
    if let Some(ws) = switch_weapon_set_req {
        app.set_active_weapon_set(ws);
    }
    if let Some(slot) = select_slot_req {
        if let Some(ws) = slot.weapon_set()
            && ws != app.active_weapon_set()
        {
            app.set_active_weapon_set(ws);
        }
        app.selected_paper_doll_slot = slot;
    }
    if let Some((raw, target)) = do_drawer_parse {
        // Normalize selected hint to the active Weapon Set before parsing, and if the
        // drawer explicitly targets a specific weapon set slot, sync active_weapon_set
        // so `selected_paper_doll_slot` never desyncs from `active_weapon_set` (`v0.3.2 F1`).
        app.sync_selected_paper_doll_slot_to_active_weapon_set();
        let outcome = app.paste_equipped_gear_from_text_with_selected(
            raw,
            target,
            Some(app.selected_paper_doll_slot),
        );
        if !outcome.equipped_slots.is_empty() {
            app.gear_paste_drawer_text.clear();
            if outcome.equipped_slots.len() == 1 {
                let equipped_slot = outcome.equipped_slots[0].0;
                if let Some(ws) = equipped_slot.weapon_set()
                    && ws != app.active_weapon_set()
                {
                    app.set_active_weapon_set(ws);
                }
                app.selected_paper_doll_slot = equipped_slot;
            }
        }
    } else if let Some(target) = do_paste_clipboard {
        if let Some(slot) = target {
            if let Some(ws) = slot.weapon_set()
                && ws != app.active_weapon_set()
            {
                app.set_active_weapon_set(ws);
            }
            app.selected_paper_doll_slot = slot;
            app.paste_equipped_gear_from_clipboard(Some(slot));
        } else {
            match (app.clipboard_reader)() {
                Ok(text) => {
                    let _ = app.paste_equipped_gear_smart_on_paper_doll(text);
                }
                Err(err) => {
                    app.last_gear_paste_feedback = Some((err.clone(), true));
                    app.set_toast(err, true);
                }
            }
        }
    } else if let Some(slot) = do_clear_slot {
        app.dispatch_session_event(SessionEvent::ClearEquippedSlot { slot });
        app.set_toast(format!("Cleared {} slot.", slot.display_name()), false);
    } else if do_clear_all {
        app.dispatch_session_event(SessionEvent::ClearAllEquippedGear);
        app.set_toast("Cleared all equipped gear for this build.", false);
    } else if let Some(slot) = do_trade_slot {
        app.launch_trade2_equipped_slot_search(slot);
    } else if let Some(slot) = do_copy_trade_url {
        let _ = app.copy_trade2_url_for_equipped_slot(ctx, slot);
    } else if let Some(uniq) = do_trade_unique {
        app.launch_trade2_unique_search(&uniq);
    }
}

fn render_weapon_set_tabs(
    ui: &mut Ui,
    id_prefix: &str,
    tab_rects: [Rect; 2],
    active_set: WeaponSet,
    set1_equipped: bool,
    set2_equipped: bool,
    switch_req: &mut Option<WeaponSet>,
) {
    let entries = [
        (WeaponSet::Set1, tab_rects[0], set1_equipped),
        (WeaponSet::Set2, tab_rects[1], set2_equipped),
    ];
    for (ws, rect, has_item) in entries {
        let is_active = ws == active_set;
        let fill = if is_active { GOLD_SOFT } else { BG_OBSIDIAN };
        let stroke_col = if is_active { GOLD } else { BORDER_STRONG };
        let text_col = if is_active {
            GOLD
        } else if has_item {
            INK_SECONDARY
        } else {
            INK_DIM
        };

        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(2), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(2),
            Stroke::new(if is_active { 1.5 } else { 1.0 }, stroke_col),
            StrokeKind::Inside,
        );
        let label = if has_item && !is_active {
            format!("{}·", ws.label())
        } else {
            ws.label().to_string()
        };
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(11.0),
            text_col,
        );

        let resp = ui
            .interact(rect, ui.scope_id().with((id_prefix, ws)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "Switch both Main Hand & Off Hand to Weapon Set {}",
                ws.label()
            ));
        if resp.clicked() {
            *switch_req = Some(ws);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_positioned_doll_slot(
    ui: &mut Ui,
    slot_rect: Rect,
    slot: EquippedSlot,
    is_selected: bool,
    equipped: Option<&EquippedItem>,
    eval: Option<&EquippedSlotEvaluation>,
    priority: Option<&GearSlotPriority>,
    select_slot_req: &mut Option<EquippedSlot>,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    do_trade_slot: &mut Option<EquippedSlot>,
) {
    let (border_color, border_w) = if is_selected {
        (CYAN, 2.0)
    } else if let Some(ev) = eval {
        match ev.grade {
            SlotUpgradeGrade::UpgradePriority => (RED, 1.5),
            SlotUpgradeGrade::Strong => (GREEN, 1.35),
            SlotUpgradeGrade::Ok => (rarity_color(ev.item.rarity), 1.25),
        }
    } else if let Some(item) = equipped {
        (rarity_color(item.rarity), 1.25)
    } else if slot == EquippedSlot::LifeFlask {
        (Color32::from_rgb(0x6E, 0x2C, 0x33), 1.0)
    } else if slot == EquippedSlot::ManaFlask {
        (Color32::from_rgb(0x28, 0x4E, 0x7A), 1.0)
    } else {
        (BORDER_STRONG, 1.0)
    };

    let fill = if is_selected {
        BG_PLATE_ALT
    } else if let Some(ev) = eval {
        match ev.grade {
            SlotUpgradeGrade::UpgradePriority => Color32::from_rgb(0x2A, 0x16, 0x1A),
            SlotUpgradeGrade::Strong => Color32::from_rgb(0x13, 0x24, 0x1C),
            SlotUpgradeGrade::Ok => BG_OBSIDIAN,
        }
    } else if equipped.is_some() {
        BG_OBSIDIAN
    } else {
        BG_STAGE
    };

    let painter = ui.painter();
    painter.rect_filled(slot_rect, CornerRadius::same(3), fill);
    painter.rect_stroke(
        slot_rect,
        CornerRadius::same(3),
        Stroke::new(border_w, border_color),
        StrokeKind::Inside,
    );

    let is_compact_jewel = matches!(
        slot,
        EquippedSlot::Amulet | EquippedSlot::Ring1 | EquippedSlot::Ring2
    );
    let is_wide_belt = slot == EquippedSlot::Belt;
    let is_tall_slot = slot_rect.height() >= 110.0;
    let is_flask = slot.is_flask();
    let is_charm = slot.is_charm();
    let show_inline_paste = slot_rect.width() >= 106.0 && slot_rect.height() >= 64.0;

    let pad_x = if slot_rect.width() < 92.0 { 4.0 } else { 5.0 };
    let pad_y = if is_compact_jewel || is_wide_belt {
        2.5
    } else {
        4.0
    };
    let inner_rect = slot_rect.shrink2(vec2(pad_x, pad_y));
    let btn_bar_h = if is_compact_jewel { 16.0_f32 } else { 17.0_f32 };
    let body_rect = Rect::from_min_max(
        inner_rect.min,
        pos2(
            inner_rect.max.x,
            (inner_rect.max.y - btn_bar_h - 1.0).max(inner_rect.min.y + 12.0),
        ),
    );
    let action_rect = Rect::from_min_max(
        pos2(
            inner_rect.min.x,
            (inner_rect.max.y - btn_bar_h).max(body_rect.max.y),
        ),
        inner_rect.max,
    );

    // Selectable slot body (strictly clipped to body_rect and disjoint from action_rect).
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(body_rect)
            .id_salt(("doll_slot_body", slot)),
        |ui| {
            ui.set_clip_rect(body_rect.intersect(ui.clip_rect()));
            let bw = body_rect.width().max(30.0);
            ui.set_width(bw);
            ui.set_max_width(bw);
            ui.spacing_mut().item_spacing.y = if is_compact_jewel {
                1.0
            } else if is_wide_belt {
                1.5
            } else {
                2.0
            };

            let display_title = if is_compact_jewel && bw < 84.0 {
                match slot {
                    EquippedSlot::Ring1 => "L. Ring",
                    EquippedSlot::Ring2 => "R. Ring",
                    _ => slot.short_label(),
                }
            } else {
                slot.short_label()
            };

            let icon_color = if is_selected {
                CYAN
            } else if let Some(item) = equipped {
                rarity_color(item.rarity)
            } else if slot == EquippedSlot::LifeFlask {
                RED
            } else if slot == EquippedSlot::ManaFlask {
                BLUE
            } else if is_charm {
                GOLD
            } else {
                INK_DIM
            };

            if is_tall_slot {
                // Tall Main Hand / Off Hand / Body Armour silhouette layout.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(display_title)
                                .strong()
                                .size(10.0)
                                .color(if is_selected { CYAN } else { INK }),
                        )
                        .truncate(),
                    );
                    if let Some(ev) = eval {
                        let (lbl, fg, _) = short_grade_badge(ev.grade);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(lbl).monospace().strong().size(8.0).color(fg));
                        });
                    }
                });

                // Centered iconic vector silhouette.
                let sil_h = if slot_rect.height() >= 165.0 {
                    44.0
                } else {
                    26.0
                };
                let sil_w = (bw * 0.54).clamp(24.0, 52.0);
                ui.vertical_centered(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(sil_w, sil_h), Sense::hover());
                    draw_slot_silhouette(ui.painter(), icon_rect, slot, icon_color);
                });

                if let Some(item) = equipped {
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(&item.item_name, 18))
                                .strong()
                                .size(10.0)
                                .color(rarity_color(item.rarity)),
                        )
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(compact_item_metric_line(item))
                                .monospace()
                                .size(8.5)
                                .color(INK_MUTED),
                        )
                        .truncate(),
                    );
                } else {
                    let hint = priority
                        .and_then(|gp| gp.recommended_base.as_deref())
                        .unwrap_or("Empty · Ctrl+V");
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(hint, 18))
                                .size(9.0)
                                .color(BRONZE),
                        )
                        .truncate(),
                    );
                    if slot_rect.height() >= 150.0
                        && let Some(top_stat) = priority.and_then(|gp| gp.ranked_stats.first())
                    {
                        ui.add(
                            egui::Label::new(
                                RichText::new(truncate_chars(top_stat, 20))
                                    .size(8.5)
                                    .color(INK_DIM),
                            )
                            .truncate(),
                        );
                    }
                }
            } else if is_compact_jewel || is_wide_belt {
                // Compact 1x1 Amulet / Left Ring / Right Ring OR wide 2x1 Belt tile.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let icon_sz = if is_compact_jewel { 13.0 } else { 14.0 };
                    let (icon_rect, _) =
                        ui.allocate_exact_size(vec2(icon_sz, icon_sz), Sense::hover());
                    draw_slot_silhouette(ui.painter(), icon_rect, slot, icon_color);
                    ui.add(
                        egui::Label::new(
                            RichText::new(display_title)
                                .strong()
                                .size(9.5)
                                .color(if is_selected { CYAN } else { INK }),
                        )
                        .truncate(),
                    );
                    if is_wide_belt && let Some(ev) = eval {
                        let (lbl, fg, _) = short_grade_badge(ev.grade);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(lbl).monospace().strong().size(8.0).color(fg));
                        });
                    }
                });
                if let Some(item) = equipped {
                    let badge_txt = if is_wide_belt {
                        format!(
                            "{} · {}",
                            truncate_chars(&item.item_name, 14),
                            compact_item_metric_line(item)
                        )
                    } else {
                        item.requires_level
                            .map(|lv| format!("Lv{lv} {}", item.item_name))
                            .or_else(|| {
                                item.item_level
                                    .map(|lv| format!("i{lv} {}", item.item_name))
                            })
                            .unwrap_or_else(|| item.item_name.clone())
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(
                                &badge_txt,
                                if is_wide_belt { 24 } else { 15 },
                            ))
                            .size(9.0)
                            .color(rarity_color(item.rarity)),
                        )
                        .truncate(),
                    );
                } else {
                    let cue = if is_wide_belt {
                        priority
                            .and_then(|gp| gp.recommended_base.as_deref())
                            .unwrap_or("Empty Belt")
                    } else {
                        "Empty"
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(cue, 20))
                                .size(8.5)
                                .color(if is_wide_belt { BRONZE } else { INK_DIM }),
                        )
                        .truncate(),
                    );
                }
            } else {
                // Standard Helmet / Gloves / Boots / Flasks / Charms tile.
                let icon_dim = if is_flask {
                    vec2(15.0, 20.0)
                } else if is_charm {
                    vec2(14.0, 14.0)
                } else {
                    vec2(16.0, 16.0)
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (icon_rect, _) = ui.allocate_exact_size(icon_dim, Sense::hover());
                    draw_slot_silhouette(ui.painter(), icon_rect, slot, icon_color);
                    ui.add(
                        egui::Label::new(
                            RichText::new(display_title)
                                .strong()
                                .size(if is_charm { 9.5 } else { 10.0 })
                                .color(if is_selected { CYAN } else { INK }),
                        )
                        .truncate(),
                    );
                    if let Some(ev) = eval
                        && !is_charm
                    {
                        let (lbl, fg, _) = short_grade_badge(ev.grade);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(lbl).monospace().strong().size(8.0).color(fg));
                        });
                    }
                });

                if let Some(item) = equipped {
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(&item.item_name, 17))
                                .strong()
                                .size(9.5)
                                .color(rarity_color(item.rarity)),
                        )
                        .truncate(),
                    );
                    if is_flask || slot_rect.height() >= 76.0 {
                        ui.add(
                            egui::Label::new(
                                RichText::new(compact_item_metric_line(item))
                                    .monospace()
                                    .size(8.5)
                                    .color(INK_MUTED),
                            )
                            .truncate(),
                        );
                    }
                } else {
                    let hint = if slot == EquippedSlot::LifeFlask {
                        "Paste Life Flask"
                    } else if slot == EquippedSlot::ManaFlask {
                        "Paste Mana Flask"
                    } else if is_charm {
                        "Paste Charm"
                    } else {
                        priority
                            .and_then(|gp| gp.recommended_base.as_deref())
                            .unwrap_or("Click + Ctrl+V")
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(hint, 18))
                                .size(9.0)
                                .color(BRONZE),
                        )
                        .truncate(),
                    );
                }
            }
        },
    );

    let hover_detail = if let Some(item) = equipped {
        let eval_note = eval.map(|e| format!(" · {}", e.reason)).unwrap_or_default();
        format!(
            "{} — {} ({}){eval_note}\nClick to inspect · Ctrl+V to replace",
            slot.display_name(),
            item.item_name,
            item.base_type
        )
    } else {
        format!(
            "{} (Empty)\nClick to inspect & launch Trade2 · Ctrl+V to paste",
            slot.display_name()
        )
    };
    let select_resp = ui
        .interact(
            body_rect,
            ui.scope_id().with(("paper_doll_card", slot)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hover_detail);
    if select_resp.clicked() {
        *select_slot_req = Some(slot);
    }

    // Disjoint Direct Trade2 (+ Paste on wider tiles) bottom strip on EVERY slot.
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(action_rect)
            .id_salt(("doll_slot_actions", slot)),
        |ui| {
            ui.set_clip_rect(action_rect.intersect(ui.clip_rect()));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.spacing_mut().button_padding = vec2(4.0, 1.0);
                ui.spacing_mut().interact_size = vec2(20.0, 16.0);
                if show_inline_paste
                    && ui
                        .add(
                            egui::Button::new(RichText::new("Paste").size(9.0).strong().color(INK))
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(1.0, BORDER_STRONG))
                                .corner_radius(CornerRadius::same(2)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("Paste clipboard item into {}", slot.display_name()))
                        .clicked()
                {
                    *do_paste_clipboard = Some(Some(slot));
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Trade2").size(9.0).strong().color(CYAN))
                            .fill(CYAN_SOFT)
                            .stroke(Stroke::new(1.0, CYAN))
                            .corner_radius(CornerRadius::same(2)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "Open official pathofexile.com/trade2 search for {}",
                        slot.display_name()
                    ))
                    .clicked()
                {
                    *do_trade_slot = Some(slot);
                }
            });
        },
    );
}

fn render_resistance_tile(ui: &mut Ui, width: f32, label: &str, value: i32, is_chaos: bool) {
    let color = if value >= 75 {
        GREEN
    } else if is_chaos {
        if value >= 1 { GOLD } else { RED }
    } else if value >= 40 {
        GOLD
    } else {
        RED
    };

    ui.allocate_ui_with_layout(
        vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            Frame::new()
                .fill(BG_OBSIDIAN)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    let inner_w = (width - 18.0).max(50.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(label)
                                .monospace()
                                .strong()
                                .size(9.5)
                                .color(INK_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{value}% / 75%"))
                                    .monospace()
                                    .strong()
                                    .size(10.0)
                                    .color(color),
                            );
                        });
                    });
                    ui.add_space(2.0);
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(inner_w, 4.0), Sense::hover());
                    let painter = ui.painter();
                    painter.rect_filled(bar_rect, CornerRadius::same(2), BG_VOID);
                    let frac = (value.clamp(0, 75) as f32) / 75.0;
                    if frac > 0.0 {
                        let fill_rect = Rect::from_min_size(
                            bar_rect.min,
                            vec2(bar_rect.width() * frac, bar_rect.height()),
                        );
                        painter.rect_filled(fill_rect, CornerRadius::same(2), color);
                    }
                    painter.rect_stroke(
                        bar_rect,
                        CornerRadius::same(2),
                        Stroke::new(1.0, BORDER),
                        StrokeKind::Inside,
                    );
                });
        },
    );
}

fn render_attribute_and_dps_strip(
    ui: &mut Ui,
    totals: &EquippedGearTotals,
    active_weapon_set: WeaponSet,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().item_spacing.y = 4.0;
        stat_chip(ui, "STR", &totals.strength.to_string(), RED);
        stat_chip(ui, "DEX", &totals.dexterity.to_string(), GREEN);
        stat_chip(ui, "INT", &totals.intelligence.to_string(), BLUE);
        let life_str = if totals.max_life >= 0 {
            format!("+{}", totals.max_life)
        } else {
            totals.max_life.to_string()
        };
        stat_chip(ui, "MAX LIFE", &life_str, GREEN);
        stat_chip(
            ui,
            &format!("WPN DPS ({})", active_weapon_set.label()),
            &totals.weapon_total_dps.to_string(),
            BRAND,
        );
        if totals.total_spirit > 0 {
            stat_chip(ui, "SPIRIT", &totals.total_spirit.to_string(), CYAN);
        }
        if totals.total_armour > 0 || totals.total_evasion > 0 || totals.total_energy_shield > 0 {
            stat_chip(
                ui,
                "DEF",
                &format!(
                    "AR {} · EV {} · ES {}",
                    totals.total_armour, totals.total_evasion, totals.total_energy_shield
                ),
                INK_SECONDARY,
            );
        }
    });
}

fn stat_chip(ui: &mut Ui, label: &str, value: &str, accent: Color32) {
    Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(label).monospace().size(10.0).color(INK_DIM));
                ui.label(
                    RichText::new(value)
                        .monospace()
                        .strong()
                        .size(10.5)
                        .color(accent),
                );
            });
        });
}

fn rarity_color(rarity: ItemRarity) -> Color32 {
    match rarity {
        ItemRarity::Normal => INK_MUTED,
        ItemRarity::Magic => BLUE,
        ItemRarity::Rare => GOLD,
        ItemRarity::Unique => BRAND,
    }
}

fn rarity_label(rarity: ItemRarity) -> &'static str {
    match rarity {
        ItemRarity::Normal => "NORMAL",
        ItemRarity::Magic => "MAGIC",
        ItemRarity::Rare => "RARE",
        ItemRarity::Unique => "UNIQUE",
    }
}

fn short_grade_badge(grade: SlotUpgradeGrade) -> (&'static str, Color32, Color32) {
    match grade {
        SlotUpgradeGrade::UpgradePriority => ("UPGRADE", RED, RED_SOFT),
        SlotUpgradeGrade::Ok => ("OK", GOLD, GOLD_SOFT),
        SlotUpgradeGrade::Strong => ("STRONG", GREEN, GREEN_SOFT),
    }
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let keep = max_chars.saturating_sub(2);
    let prefix: String = trimmed.chars().take(keep).collect();
    format!("{prefix}..")
}

fn compact_item_metric_line(item: &EquippedItem) -> String {
    let mut parts = Vec::new();
    if let Some(req) = item.requires_level {
        parts.push(format!("Lv {req}"));
    } else if let Some(ilvl) = item.item_level {
        parts.push(format!("ilvl {ilvl}"));
    }
    if let Some(dps) = item.total_dps.or(item.physical_dps) {
        parts.push(format!("{dps} DPS"));
    } else if let Some(ev) = item.defenses.evasion {
        parts.push(format!("EV {ev}"));
    } else if let Some(ar) = item.defenses.armour {
        parts.push(format!("AR {ar}"));
    } else if let Some(es) = item.defenses.energy_shield {
        parts.push(format!("ES {es}"));
    } else if let Some(sp) = item.defenses.spirit {
        parts.push(format!("SP {sp}"));
    }
    if parts.is_empty() {
        item.base_type.clone()
    } else {
        parts.join(" · ")
    }
}

#[allow(clippy::too_many_arguments)]
fn render_selected_slot_inspector(
    app: &CompanionApp,
    ui: &mut Ui,
    right_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
    equipped_map: &BTreeMap<EquippedSlot, EquippedItem>,
    gear_eval: &nem_poe2_core::GearEvaluationSummary,
    active_weapon_set: WeaponSet,
    switch_weapon_set_req: &mut Option<WeaponSet>,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    do_clear_slot: &mut Option<EquippedSlot>,
    do_trade_slot: &mut Option<EquippedSlot>,
    do_copy_trade_url: &mut Option<EquippedSlot>,
    do_trade_unique: &mut Option<String>,
) {
    let slot = app.selected_paper_doll_slot;
    let equipped = equipped_map.get(&slot);
    let eval = gear_eval.evaluations.iter().find(|e| e.slot == slot);
    let priority = slot
        .to_gear_slot()
        .and_then(|gs| bracket.gear_priorities.iter().find(|gp| gp.slot == gs));

    theme::card_frame().show(ui, |ui| {
        let inner_w = (right_w - 32.0).max(180.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 7.0;

        // Inspector header: Silhouette + Slot Title + Grade & Rarity tags + Set swap toggle when on weapons.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (icon_rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            let icon_color = equipped
                .map(|i| rarity_color(i.rarity))
                .unwrap_or_else(|| match slot {
                    EquippedSlot::LifeFlask => RED,
                    EquippedSlot::ManaFlask => BLUE,
                    EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => GOLD,
                    _ => CYAN,
                });
            draw_slot_silhouette(ui.painter(), icon_rect, slot, icon_color);
            ui.label(
                RichText::new(slot.display_name())
                    .strong()
                    .size(14.5)
                    .color(INK),
            );
            if slot.weapon_set().is_some() {
                if theme::seg_button(ui, "Set I", active_weapon_set == WeaponSet::Set1, GOLD) {
                    *switch_weapon_set_req = Some(WeaponSet::Set1);
                }
                if theme::seg_button(ui, "Set II", active_weapon_set == WeaponSet::Set2, GOLD) {
                    *switch_weapon_set_req = Some(WeaponSet::Set2);
                }
            }
            if let Some(ev) = eval {
                let (lbl, fg, bg) = short_grade_badge(ev.grade);
                theme::tag_badge(ui, lbl, fg, bg, fg);
            }
            if let Some(item) = equipped {
                let rc = rarity_color(item.rarity);
                theme::tag_badge(ui, rarity_label(item.rarity), rc, BG_STAGE, rc);
            }
        });

        // Primary Centerpiece CTA: Direct Official Trade2 Search for EVERY slot (including Flasks, Charms & Set II).
        let cta_label = format!("Find Upgrade on Trade2 — {}", slot.display_name());
        let cta_btn = egui::Button::new(
            RichText::new(cta_label)
                .strong()
                .size(12.5)
                .color(theme::BG_BASE),
        )
        .fill(BRAND)
        .stroke(Stroke::new(1.5, BRAND))
        .corner_radius(CornerRadius::same(3))
        .min_size(vec2(inner_w, 32.0));
        if ui
            .add(cta_btn)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(
                "Open pre-filtered official pathofexile.com/trade2 search in your browser (100% local URL)",
            )
            .clicked()
        {
            *do_trade_slot = Some(slot);
        }

        // Copy Trade2 URL + Paste + Clear action row.
        let recently_copied = app
            .trade2_url_copied_until
            .is_some_and(|until| app.current_ui_time <= until);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let copy_lbl = if recently_copied {
                "Copied Trade2 URL!"
            } else {
                "Copy Trade2 URL"
            };
            if theme::accent_button(
                ui,
                copy_lbl,
                if recently_copied { GREEN } else { CYAN },
                if recently_copied {
                    GREEN_SOFT
                } else {
                    CYAN_SOFT
                },
                if recently_copied { GREEN } else { CYAN },
                true,
            )
            .on_hover_text("Copy official pathofexile.com/trade2 search URL to clipboard")
            .clicked()
            {
                *do_copy_trade_url = Some(slot);
            }
            if theme::accent_button(
                ui,
                &format!("Paste to {}", slot.short_label()),
                CYAN,
                CYAN_SOFT,
                CYAN,
                true,
            )
            .clicked()
            {
                *do_paste_clipboard = Some(Some(slot));
            }
            if theme::accent_button(ui, "Clear Slot", RED, RED_SOFT, RED, equipped.is_some())
                .clicked()
            {
                *do_clear_slot = Some(slot);
            }
        });

        // Live query preview line for EVERY slot (including flask.life, flask.mana, flask.charm, Set II).
        let plan = app.build_trade2_plan_for_equipped_slot(slot);
        let mut preview_parts = vec![app.session.trade2_settings.effective_league().to_string()];
        if let Some(cat) = plan.category_option {
            preview_parts.push(cat.to_string());
        }
        if let Some(lvl) = plan.req_level_max {
            preview_parts.push(format!("Lv <= {lvl}"));
        }
        if !plan.mapped_stats.is_empty() {
            preview_parts.push(format!("{} stats", plan.mapped_stats.len()));
        } else {
            preview_parts.push("category filter".to_string());
        }
        ui.add(
            egui::Label::new(
                RichText::new(preview_parts.join(" · "))
                    .monospace()
                    .size(10.0)
                    .color(INK_DIM),
            )
            .wrap(),
        );

        // Optional Gold Unique CTA when active bracket lists a leveling unique.
        if let Some(uniq) = priority.and_then(|gp| gp.leveling_unique.as_ref()) {
            let uniq_btn = egui::Button::new(
                RichText::new(format!("Search Unique: {uniq}"))
                    .strong()
                    .size(11.5)
                    .color(GOLD),
            )
            .fill(GOLD_SOFT)
            .stroke(Stroke::new(1.0, GOLD))
            .corner_radius(CornerRadius::same(3))
            .min_size(vec2(inner_w, 26.0));
            if ui
                .add(uniq_btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *do_trade_unique = Some(uniq.clone());
            }
        }

        // Equipped Item Detail Card OR Empty Onboarding Plate.
        if let Some(item) = equipped {
            theme::plate_frame(rarity_color(item.rarity)).show(ui, |ui| {
                let plate_w = (inner_w - 24.0).max(140.0);
                ui.set_width(plate_w);
                ui.set_max_width(plate_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(&item.item_name)
                            .strong()
                            .size(13.0)
                            .color(rarity_color(item.rarity)),
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{} · {}", item.base_type, item.item_class))
                            .size(11.0)
                            .color(BRONZE),
                    )
                    .wrap(),
                );

                let mut meta = Vec::new();
                if let Some(req) = item.requires_level {
                    meta.push(format!("Req Lv {req}"));
                }
                if let Some(ilvl) = item.item_level {
                    meta.push(format!("ilvl {ilvl}"));
                }
                if let Some(pdps) = item.physical_dps {
                    meta.push(format!("pDPS {pdps}"));
                }
                if let Some(tdps) = item.total_dps {
                    meta.push(format!("Total DPS {tdps}"));
                }
                if let Some(ar) = item.defenses.armour {
                    meta.push(format!("Armour {ar}"));
                }
                if let Some(ev) = item.defenses.evasion {
                    meta.push(format!("Evasion {ev}"));
                }
                if let Some(es) = item.defenses.energy_shield {
                    meta.push(format!("ES {es}"));
                }
                if let Some(sp) = item.defenses.spirit {
                    meta.push(format!("Spirit {sp}"));
                }
                if !meta.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(meta.join(" · "))
                                .monospace()
                                .size(10.5)
                                .color(INK_MUTED),
                        )
                        .wrap(),
                    );
                }

                if let Some(ev) = eval {
                    let (_, fg, _) = short_grade_badge(ev.grade);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Evaluation: {}", ev.reason))
                                .size(11.0)
                                .color(fg),
                        )
                        .wrap(),
                    );
                }

                if !item.mods.is_empty() {
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("PARSED MODS")
                            .monospace()
                            .strong()
                            .size(9.5)
                            .color(INK_DIM),
                    );
                    for m in item.mods.iter().take(8) {
                        ui.add(egui::Label::new(RichText::new(m).size(11.0).color(BLUE)).wrap());
                    }
                    if item.mods.len() > 8 {
                        ui.label(
                            RichText::new(format!("+{} more mod(s)", item.mods.len() - 8))
                                .monospace()
                                .size(10.0)
                                .color(INK_DIM),
                        );
                    }
                }
            });
        } else {
            theme::plate_frame(BORDER).show(ui, |ui| {
                let plate_w = (inner_w - 24.0).max(140.0);
                ui.set_width(plate_w);
                ui.set_max_width(plate_w);
                ui.label(
                    RichText::new(format!("No {} pasted yet", slot.display_name()))
                        .strong()
                        .size(12.0)
                        .color(INK),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "Hover your {} in PoE 2, press Ctrl+C, then press Ctrl+V here (or click 'Paste to {}').",
                            slot.display_name(),
                            slot.short_label()
                        ))
                        .size(11.0)
                        .color(INK_MUTED),
                    )
                    .wrap(),
                );
            });
        }

        // Build Alignment Checklist OR PoE 2 Flask/Charm Guidance Plate.
        if let Some(gp) = priority {
            theme::plate_frame(BORDER).show(ui, |ui| {
                let plate_w = (inner_w - 24.0).max(140.0);
                ui.set_width(plate_w);
                ui.set_max_width(plate_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    RichText::new(format!(
                        "BUILD STAT PRIORITIES (LV {}-{})",
                        bracket.min_level, bracket.max_level
                    ))
                    .monospace()
                    .strong()
                    .size(10.0)
                    .color(BRONZE),
                );
                if let Some(base) = &gp.recommended_base {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Recommended Base: {base}"))
                                .size(11.0)
                                .color(INK_SECONDARY),
                        )
                        .wrap(),
                    );
                }
                for (idx, stat) in gp.ranked_stats.iter().enumerate() {
                    let matched = eval.is_some_and(|e| e.matched_stats.iter().any(|m| m == stat));
                    let marker = if matched { "[OK]" } else { "[  ]" };
                    let marker_color = if matched { GREEN } else { INK_DIM };
                    let text_color = if matched { INK } else { INK_MUTED };
                    let mut job = egui::text::LayoutJob::default();
                    job.wrap.max_width = plate_w;
                    job.append(
                        &format!("{marker} #{} ", idx + 1),
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::monospace(10.5),
                            color: marker_color,
                            ..Default::default()
                        },
                    );
                    job.append(
                        stat,
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(11.0),
                            color: text_color,
                            ..Default::default()
                        },
                    );
                    ui.add(egui::Label::new(job).wrap());
                }
            });
        } else if slot.is_flask_or_charm() {
            theme::plate_frame(BORDER).show(ui, |ui| {
                let plate_w = (inner_w - 24.0).max(140.0);
                ui.set_width(plate_w);
                ui.set_max_width(plate_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                let (title, tips) = match slot {
                    EquippedSlot::LifeFlask => (
                        "LIFE FLASK UPGRADE TIPS",
                        [
                            "Keep base tier current with your character level (Lesser -> Ultimate).",
                            "Look for % of Recovery applied Instantly and Charges gained per Second.",
                            "Click Find Upgrade on Trade2 above to browse flask.life listings.",
                        ],
                    ),
                    EquippedSlot::ManaFlask => (
                        "MANA FLASK UPGRADE TIPS",
                        [
                            "Upgrade tier when skills outpace regen or boss fights drain mana.",
                            "Look for increased Amount Recovered, increased Charges, or Charges/sec.",
                            "Click Find Upgrade on Trade2 above to browse flask.mana listings.",
                        ],
                    ),
                    _ => (
                        "POE 2 CHARM SLOT TIPS",
                        [
                            "Charms trigger automatically on Stun, Freeze, Bleed, Ignite, or Ele hits.",
                            "Belt implicit grants 1–3 active Charm slots; prioritize Freeze/Stun first.",
                            "Click Find Upgrade on Trade2 above to browse flask.charm listings.",
                        ],
                    ),
                };
                ui.label(
                    RichText::new(title)
                        .monospace()
                        .strong()
                        .size(10.0)
                        .color(BRONZE),
                );
                for tip in tips {
                    ui.add(
                        egui::Label::new(RichText::new(format!("• {tip}")).size(10.5).color(INK_MUTED))
                            .wrap(),
                    );
                }
            });
        }
    });
}

/// Draws a crisp pure-vector silhouette icon for `slot` inside `rect` using
/// `egui::Painter` only (zero external sprites, zero scraped GGG assets).
pub fn draw_slot_silhouette(
    painter: &egui::Painter,
    rect: Rect,
    slot: EquippedSlot,
    color: Color32,
) {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36);
    let stroke = Stroke::new(1.4, color);

    // Subtle dark icon backing plate.
    painter.rect_filled(rect, CornerRadius::same(3), BG_VOID);
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, BG_SURFACE),
        StrokeKind::Inside,
    );

    let r = rect.shrink(3.0);
    let p =
        |fx: f32, fy: f32| -> Pos2 { pos2(r.left() + r.width() * fx, r.top() + r.height() * fy) };

    match slot {
        EquippedSlot::Weapon | EquippedSlot::Weapon2 => {
            // Diagonal blade + crossguard + pommel.
            painter.line_segment([p(0.18, 0.84), p(0.84, 0.16)], Stroke::new(2.0, color));
            painter.line_segment([p(0.24, 0.56), p(0.48, 0.78)], stroke);
            painter.circle_filled(p(0.15, 0.87), 1.6, color);
        }
        EquippedSlot::Offhand | EquippedSlot::Offhand2 => {
            // Heater shield silhouette.
            let pts = vec![
                p(0.20, 0.14),
                p(0.80, 0.14),
                p(0.80, 0.55),
                p(0.50, 0.90),
                p(0.20, 0.55),
            ];
            painter.add(Shape::convex_polygon(pts.clone(), fill, stroke));
            painter.add(Shape::closed_line(pts, stroke));
        }
        EquippedSlot::Helmet => {
            // Domed visor helm silhouette.
            let pts = vec![
                p(0.22, 0.34),
                p(0.50, 0.12),
                p(0.78, 0.34),
                p(0.80, 0.78),
                p(0.50, 0.88),
                p(0.20, 0.78),
            ];
            painter.add(Shape::convex_polygon(pts.clone(), fill, stroke));
            painter.add(Shape::closed_line(pts, stroke));
            painter.line_segment([p(0.30, 0.52), p(0.70, 0.52)], stroke);
        }
        EquippedSlot::BodyArmour => {
            // Chestplate / pauldrons polygon.
            let pts = vec![
                p(0.14, 0.24),
                p(0.36, 0.14),
                p(0.64, 0.14),
                p(0.86, 0.24),
                p(0.74, 0.44),
                p(0.74, 0.88),
                p(0.26, 0.88),
                p(0.26, 0.44),
            ];
            painter.add(Shape::closed_line(pts, stroke));
            let core = Rect::from_min_max(p(0.28, 0.22), p(0.72, 0.86));
            painter.rect_filled(core, CornerRadius::same(1), fill);
        }
        EquippedSlot::Gloves => {
            // Gauntlet cuff + hand silhouette.
            let palm = Rect::from_min_max(p(0.24, 0.22), p(0.76, 0.62));
            painter.rect_filled(palm, CornerRadius::same(2), fill);
            painter.rect_stroke(palm, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let cuff = Rect::from_min_max(p(0.28, 0.62), p(0.72, 0.88));
            painter.rect_filled(cuff, CornerRadius::same(1), fill);
            painter.rect_stroke(cuff, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        EquippedSlot::Boots => {
            // Angled boot silhouette.
            let pts = vec![
                p(0.26, 0.16),
                p(0.56, 0.16),
                p(0.56, 0.58),
                p(0.86, 0.68),
                p(0.86, 0.86),
                p(0.22, 0.86),
            ];
            painter.add(Shape::closed_line(pts, stroke));
            painter.rect_filled(
                Rect::from_min_max(p(0.26, 0.62), p(0.84, 0.84)),
                CornerRadius::same(1),
                fill,
            );
        }
        EquippedSlot::Amulet => {
            // Necklace cord + pendant diamond.
            painter.line_segment([p(0.22, 0.16), p(0.50, 0.52)], stroke);
            painter.line_segment([p(0.78, 0.16), p(0.50, 0.52)], stroke);
            let gem = vec![p(0.50, 0.46), p(0.68, 0.68), p(0.50, 0.90), p(0.32, 0.68)];
            painter.add(Shape::convex_polygon(gem.clone(), fill, stroke));
            painter.add(Shape::closed_line(gem, stroke));
        }
        EquippedSlot::Ring1 | EquippedSlot::Ring2 => {
            // Ring band circle + top gem diamond.
            let center = p(0.50, 0.58);
            let rad = (r.width().min(r.height()) * 0.28).max(2.5);
            painter.circle_stroke(center, rad, stroke);
            let gem = vec![p(0.50, 0.12), p(0.64, 0.26), p(0.50, 0.40), p(0.36, 0.26)];
            painter.add(Shape::convex_polygon(gem.clone(), fill, stroke));
            painter.add(Shape::closed_line(gem, stroke));
        }
        EquippedSlot::Belt => {
            // Horizontal strap + rectangular center buckle.
            let strap = Rect::from_min_max(p(0.10, 0.38), p(0.90, 0.62));
            painter.rect_filled(strap, CornerRadius::same(1), fill);
            painter.rect_stroke(strap, CornerRadius::same(1), stroke, StrokeKind::Inside);
            let buckle = Rect::from_min_max(p(0.36, 0.28), p(0.64, 0.72));
            painter.rect_filled(buckle, CornerRadius::same(1), BG_VOID);
            painter.rect_stroke(buckle, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        EquippedSlot::LifeFlask => {
            // Crimson apothecary flask bottle with stopper + liquid fill.
            let stopper = Rect::from_min_max(p(0.38, 0.08), p(0.62, 0.22));
            painter.rect_filled(stopper, CornerRadius::same(1), color);
            let neck = Rect::from_min_max(p(0.40, 0.22), p(0.60, 0.34));
            painter.rect_stroke(neck, CornerRadius::same(1), stroke, StrokeKind::Inside);
            let body = Rect::from_min_max(p(0.20, 0.34), p(0.80, 0.90));
            let liquid = Rect::from_min_max(p(0.23, 0.46), p(0.77, 0.87));
            painter.rect_filled(
                liquid,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(RED.r(), RED.g(), RED.b(), 145),
            );
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        EquippedSlot::ManaFlask => {
            // Sapphire rounded phial with stopper + liquid fill.
            let stopper = Rect::from_min_max(p(0.38, 0.08), p(0.62, 0.22));
            painter.rect_filled(stopper, CornerRadius::same(1), color);
            let neck = Rect::from_min_max(p(0.40, 0.22), p(0.60, 0.34));
            painter.rect_stroke(neck, CornerRadius::same(1), stroke, StrokeKind::Inside);
            let body = Rect::from_min_max(p(0.22, 0.34), p(0.78, 0.90));
            let liquid = Rect::from_min_max(p(0.25, 0.46), p(0.75, 0.87));
            painter.rect_filled(
                liquid,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(BLUE.r(), BLUE.g(), BLUE.b(), 145),
            );
            painter.rect_stroke(body, CornerRadius::same(4), stroke, StrokeKind::Inside);
        }
        EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => {
            // Ornate talisman charm medallion with top clasp ring.
            painter.circle_stroke(p(0.50, 0.20), (r.width() * 0.14).max(2.0), stroke);
            let medallion = vec![
                p(0.50, 0.32),
                p(0.78, 0.56),
                p(0.64, 0.88),
                p(0.36, 0.88),
                p(0.22, 0.56),
            ];
            painter.add(Shape::convex_polygon(medallion.clone(), fill, stroke));
            painter.add(Shape::closed_line(medallion, stroke));
            painter.circle_filled(p(0.50, 0.60), (r.width() * 0.10).max(1.5), color);
        }
    }
}

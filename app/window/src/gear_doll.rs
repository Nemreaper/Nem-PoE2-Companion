//! Visual Equipped Gear Paper-Doll & Trade2 Centerpiece (`Tab 3: 3. Gear & Trade`).
//!
//! 100% local and GGG ToS safe: pure `egui::Painter` vector slot silhouettes,
//! live local resistance/attribute/life/DPS aggregation, slot-direct `Ctrl+V`
//! paste, and explicit-click official `pathofexile.com/trade2` URL launch.

use std::collections::BTreeMap;

use eframe::egui::{
    self, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use nem_poe2_core::{
    EquippedGearTotals, EquippedItem, EquippedSlot, EquippedSlotEvaluation, GearSlot,
    GearSlotPriority, ItemRarity, SessionEvent, SlotUpgradeGrade, aggregate_equipped_totals,
    build_trade2_slot_search,
};

use crate::app::CompanionApp;
use crate::theme::{
    self, BG_ELEVATED, BG_OBSIDIAN, BG_PLATE_ALT, BG_STAGE, BG_SURFACE, BG_VOID, BLUE, BORDER,
    BORDER_STRONG, BRAND, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GREEN, GREEN_SOFT, INK,
    INK_DIM, INK_MUTED, INK_SECONDARY, RED, RED_SOFT,
};

/// Renders **`3. Gear & Trade`** (`AppTab::GearAndTrade`) fitting cleanly at
/// both `960x600` and `1280x820` with zero horizontal overflow.
pub fn render_gear_and_trade_tab(app: &mut CompanionApp, ui: &mut Ui, _ctx: &egui::Context) {
    let Some(active_build) = app.session.active_build().cloned() else {
        crate::tabs::render_empty_builds_card(app, ui);
        return;
    };
    app.selected_bracket_idx = active_build.clamp_bracket_index(app.selected_bracket_idx);
    let Some(bracket) = active_build.brackets.get(app.selected_bracket_idx).cloned() else {
        ui.label("No level bracket available for this build.");
        return;
    };

    let equipped_map: BTreeMap<EquippedSlot, EquippedItem> = app
        .session
        .active_equipped_gear()
        .cloned()
        .unwrap_or_default();
    let totals = aggregate_equipped_totals(&equipped_map);
    let gear_eval = app
        .session
        .evaluate_active_equipped_gear(Some(app.selected_bracket_idx));

    let mut do_paste_clipboard: Option<Option<EquippedSlot>> = None;
    let mut do_drawer_parse: Option<(String, Option<EquippedSlot>)> = None;
    let mut do_clear_all = false;
    let mut do_clear_slot: Option<EquippedSlot> = None;
    let mut do_trade_slot: Option<GearSlot> = None;
    let mut do_trade_unique: Option<String> = None;
    let mut select_slot_req: Option<EquippedSlot> = None;

    let avail_w = (ui.available_width() - 14.0).floor().max(240.0);
    ui.set_max_width(avail_w);

    // -----------------------------------------------------------------------
    // 1. TOP BAR: Batch Paste Controls + Live Resistances & Attribute Totals
    // -----------------------------------------------------------------------
    theme::card_frame().show(ui, |ui| {
        let card_inner_w = (avail_w - 32.0).max(200.0);
        ui.set_width(card_inner_w);
        ui.set_max_width(card_inner_w);
        ui.spacing_mut().item_spacing.y = 8.0;

        // Action strip.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            theme::card_heading(ui, "Equipped Gear & Live Totals");
            if theme::accent_button(ui, "Paste Gear (Ctrl+V)", CYAN, CYAN_SOFT, CYAN, true)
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
            if totals.equipped_count > 0 {
                theme::tag_badge(
                    ui,
                    &format!("{}/10 Equipped", totals.equipped_count),
                    GREEN,
                    GREEN_SOFT,
                    GREEN,
                );
                if theme::accent_button(ui, "Clear Gear", RED, RED_SOFT, RED, true).clicked() {
                    do_clear_all = true;
                }
            } else {
                theme::tag_badge(ui, "0/10 Equipped", INK_DIM, BG_STAGE, BORDER);
            }
            if totals.equipped_count > 0
                && (totals.fire_res < 75 || totals.cold_res < 75 || totals.lightning_res < 75)
            {
                theme::tag_badge(ui, "UNCAPPED RES", RED, RED_SOFT, RED);
            }
            ui.label(
                RichText::new("(Gear Only · 100% Local)")
                    .monospace()
                    .size(10.0)
                    .color(INK_DIM),
            );
        });

        // Collapsible manual/batch Paste Box drawer.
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
                            .width(120.0)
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
                                "Hover item(s) in PoE 2, press Ctrl+C (or Alt+Ctrl+C), and paste here...",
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

        // Resistances row (4 cap progress tiles against 75% cap).
        let res_gap = 8.0_f32;
        let res_tile_w = ((card_inner_w - res_gap * 3.0) / 4.0).floor().max(80.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = res_gap;
            render_resistance_tile(ui, res_tile_w, "FIRE", totals.fire_res, false);
            render_resistance_tile(ui, res_tile_w, "COLD", totals.cold_res, false);
            render_resistance_tile(ui, res_tile_w, "LIGHT", totals.lightning_res, false);
            render_resistance_tile(ui, res_tile_w, "CHAOS", totals.chaos_res, true);
        });

        // Core Stats strip (STR, DEX, INT, MAX LIFE, WPN DPS, + Spirit / Defences).
        render_attribute_and_dps_strip(ui, &totals);
    });

    ui.add_space(6.0);

    // -----------------------------------------------------------------------
    // 2. MAIN SPLIT BODY: Left 10-Slot Paper-Doll (~58%) | Right Inspector (~42%)
    // -----------------------------------------------------------------------
    let split_gap = 10.0_f32;
    let left_w = ((avail_w - split_gap) * 0.58).floor().max(320.0);
    let right_w = (avail_w - split_gap - left_w).floor().max(260.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = split_gap;

        // LEFT COLUMN: 10-Slot Visual RPG Paper-Doll Grid.
        ui.allocate_ui_with_layout(
            vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(left_w);
                ui.set_max_width(left_w);
                theme::card_frame().show(ui, |ui| {
                    let grid_inner_w = (left_w - 32.0).max(200.0);
                    ui.set_width(grid_inner_w);
                    ui.set_max_width(grid_inner_w);
                    ui.spacing_mut().item_spacing.y = 8.0;

                    ui.horizontal_wrapped(|ui| {
                        theme::card_heading(ui, "Character Sheet Paper-Doll");
                        ui.label(
                            RichText::new("Click slot + Ctrl+V to paste directly")
                                .monospace()
                                .size(10.0)
                                .color(INK_DIM),
                        );
                    });

                    let col_gap = 8.0_f32;
                    let col_w = ((grid_inner_w - col_gap * 2.0) / 3.0).floor().max(80.0);

                    // Row 1: Weapon | Helmet | Offhand
                    render_doll_slot_row(
                        ui,
                        col_w,
                        col_gap,
                        [
                            EquippedSlot::Weapon,
                            EquippedSlot::Helmet,
                            EquippedSlot::Offhand,
                        ],
                        app.selected_paper_doll_slot,
                        &equipped_map,
                        &gear_eval.evaluations,
                        &bracket.gear_priorities,
                        &mut select_slot_req,
                        &mut do_paste_clipboard,
                        &mut do_trade_slot,
                    );

                    // Row 2: Gloves | Body Armour | Amulet
                    render_doll_slot_row(
                        ui,
                        col_w,
                        col_gap,
                        [
                            EquippedSlot::Gloves,
                            EquippedSlot::BodyArmour,
                            EquippedSlot::Amulet,
                        ],
                        app.selected_paper_doll_slot,
                        &equipped_map,
                        &gear_eval.evaluations,
                        &bracket.gear_priorities,
                        &mut select_slot_req,
                        &mut do_paste_clipboard,
                        &mut do_trade_slot,
                    );

                    // Row 3: Ring 1 | Belt | Ring 2
                    render_doll_slot_row(
                        ui,
                        col_w,
                        col_gap,
                        [
                            EquippedSlot::Ring1,
                            EquippedSlot::Belt,
                            EquippedSlot::Ring2,
                        ],
                        app.selected_paper_doll_slot,
                        &equipped_map,
                        &gear_eval.evaluations,
                        &bracket.gear_priorities,
                        &mut select_slot_req,
                        &mut do_paste_clipboard,
                        &mut do_trade_slot,
                    );

                    // Row 4: Quick 3-Step Tip | Boots | Flagged Upgrades Pill
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;

                        // Col 1: Quick 3-step tip plate.
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                Frame::new()
                                    .fill(BG_STAGE)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(CornerRadius::same(3))
                                    .inner_margin(Margin::symmetric(8, 7))
                                    .show(ui, |ui| {
                                        let inner = (col_w - 20.0).max(50.0);
                                        ui.set_width(inner);
                                        ui.set_max_width(inner);
                                        ui.set_min_height(92.0);
                                        ui.label(
                                            RichText::new("3-STEP LOOP")
                                                .monospace()
                                                .strong()
                                                .size(9.5)
                                                .color(CYAN),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "1. Ctrl+C in PoE 2\n2. Click slot + Ctrl+V\n3. Find Upgrade on Trade2",
                                                )
                                                .size(10.5)
                                                .color(INK_MUTED),
                                            )
                                            .wrap(),
                                        );
                                    });
                            },
                        );

                        // Col 2: Boots slot card.
                        render_doll_slot_card(
                            ui,
                            col_w,
                            EquippedSlot::Boots,
                            app.selected_paper_doll_slot == EquippedSlot::Boots,
                            equipped_map.get(&EquippedSlot::Boots),
                            gear_eval
                                .evaluations
                                .iter()
                                .find(|e| e.slot == EquippedSlot::Boots),
                            bracket
                                .gear_priorities
                                .iter()
                                .find(|gp| gp.slot == GearSlot::Boots),
                            &mut select_slot_req,
                            &mut do_paste_clipboard,
                            &mut do_trade_slot,
                        );

                        // Col 3: Flagged upgrades summary plate.
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                let has_flagged = gear_eval.upgrade_priority_count > 0;
                                let (border, fill) = if has_flagged {
                                    (RED, RED_SOFT)
                                } else if totals.equipped_count > 0 {
                                    (GREEN, GREEN_SOFT)
                                } else {
                                    (BORDER, BG_STAGE)
                                };
                                Frame::new()
                                    .fill(fill)
                                    .stroke(Stroke::new(1.0, border))
                                    .corner_radius(CornerRadius::same(3))
                                    .inner_margin(Margin::symmetric(8, 7))
                                    .show(ui, |ui| {
                                        let inner = (col_w - 20.0).max(50.0);
                                        ui.set_width(inner);
                                        ui.set_max_width(inner);
                                        ui.set_min_height(92.0);
                                        ui.label(
                                            RichText::new("UPGRADE STATUS")
                                                .monospace()
                                                .strong()
                                                .size(9.5)
                                                .color(if has_flagged {
                                                    RED
                                                } else if totals.equipped_count > 0 {
                                                    GREEN
                                                } else {
                                                    BRONZE
                                                }),
                                        );
                                        ui.add_space(2.0);
                                        let status_msg = if has_flagged {
                                            format!(
                                                "{} slot(s) flagged Upgrade Priority at Lv {}",
                                                gear_eval.upgrade_priority_count,
                                                gear_eval.evaluated_at_level
                                            )
                                        } else if totals.equipped_count > 0 {
                                            format!(
                                                "All {} pasted slot(s) on-pace for Lv {}",
                                                totals.equipped_count, gear_eval.evaluated_at_level
                                            )
                                        } else {
                                            "Paste gear to flag stale slots & Trade2 upgrades"
                                                .to_string()
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(status_msg)
                                                    .size(10.5)
                                                    .color(INK_SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    });
                            },
                        );
                    });
                });
            },
        );

        // RIGHT COLUMN: Selected Slot Inspector (3-Step Trade2 Centerpiece).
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
                    &mut select_slot_req,
                    &mut do_paste_clipboard,
                    &mut do_clear_slot,
                    &mut do_trade_slot,
                    &mut do_trade_unique,
                );
            },
        );
    });

    // Apply deferred actions cleanly outside borrow scopes.
    if let Some(slot) = select_slot_req {
        app.selected_paper_doll_slot = slot;
    }
    if let Some((raw, target)) = do_drawer_parse {
        let outcome = app.paste_equipped_gear_from_text(raw, target);
        if !outcome.equipped_slots.is_empty() {
            app.gear_paste_drawer_text.clear();
            if outcome.equipped_slots.len() == 1 {
                app.selected_paper_doll_slot = outcome.equipped_slots[0].0;
            }
        }
    } else if let Some(target) = do_paste_clipboard {
        if let Some(slot) = target {
            app.selected_paper_doll_slot = slot;
            app.paste_equipped_gear_from_clipboard(Some(slot));
        } else {
            // Top bar "Paste Gear (Ctrl+V)" uses the same smart slot-direct routing.
            match (app.clipboard_reader)() {
                Ok(text) => {
                    let parsed = nem_poe2_core::parse_poe2_clipboard_items(&text);
                    if parsed.items.len() == 1 {
                        let item = &parsed.items[0];
                        let selected = app.selected_paper_doll_slot;
                        let compatible = item.gear_slot == selected.to_gear_slot()
                            || (item.is_weapon_class && selected == EquippedSlot::Offhand);
                        if compatible {
                            let _ = app.paste_equipped_gear_from_text(text, Some(selected));
                        } else {
                            let outcome = app.paste_equipped_gear_from_text(text, None);
                            if let Some(&(routed_slot, _)) = outcome.equipped_slots.first() {
                                app.selected_paper_doll_slot = routed_slot;
                            }
                        }
                    } else {
                        let outcome = app.paste_equipped_gear_from_text(text, None);
                        if outcome.equipped_slots.len() == 1 {
                            app.selected_paper_doll_slot = outcome.equipped_slots[0].0;
                        }
                    }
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
        app.launch_trade2_slot_search(slot);
    } else if let Some(uniq) = do_trade_unique {
        app.launch_trade2_unique_search(&uniq);
    }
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
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let inner_w = (width - 20.0).max(50.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(label)
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(INK_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{value}% / 75%"))
                                    .monospace()
                                    .strong()
                                    .size(11.0)
                                    .color(color),
                            );
                        });
                    });
                    ui.add_space(3.0);
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(inner_w, 6.0), Sense::hover());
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

fn render_attribute_and_dps_strip(ui: &mut Ui, totals: &EquippedGearTotals) {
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
        stat_chip(ui, "WPN DPS", &totals.weapon_total_dps.to_string(), BRAND);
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
                        .size(11.0)
                        .color(accent),
                );
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_doll_slot_row(
    ui: &mut Ui,
    col_w: f32,
    col_gap: f32,
    slots: [EquippedSlot; 3],
    selected_slot: EquippedSlot,
    equipped_map: &BTreeMap<EquippedSlot, EquippedItem>,
    evaluations: &[EquippedSlotEvaluation],
    gear_priorities: &[GearSlotPriority],
    select_slot_req: &mut Option<EquippedSlot>,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    do_trade_slot: &mut Option<GearSlot>,
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = col_gap;
        for slot in slots {
            let gear_slot = slot.to_gear_slot();
            render_doll_slot_card(
                ui,
                col_w,
                slot,
                selected_slot == slot,
                equipped_map.get(&slot),
                evaluations.iter().find(|e| e.slot == slot),
                gear_priorities.iter().find(|gp| gp.slot == gear_slot),
                select_slot_req,
                do_paste_clipboard,
                do_trade_slot,
            );
        }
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

#[allow(clippy::too_many_arguments)]
fn render_doll_slot_card(
    ui: &mut Ui,
    col_w: f32,
    slot: EquippedSlot,
    is_selected: bool,
    equipped: Option<&EquippedItem>,
    eval: Option<&EquippedSlotEvaluation>,
    priority: Option<&GearSlotPriority>,
    select_slot_req: &mut Option<EquippedSlot>,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    do_trade_slot: &mut Option<GearSlot>,
) {
    let (border_color, border_w) = if is_selected {
        (CYAN, 2.0)
    } else if let Some(item) = equipped {
        (rarity_color(item.rarity), 1.25)
    } else {
        (BORDER, 1.0)
    };
    let fill = if is_selected {
        BG_PLATE_ALT
    } else if equipped.is_some() {
        BG_OBSIDIAN
    } else {
        BG_STAGE
    };

    ui.allocate_ui_with_layout(
        vec2(col_w, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(border_w, border_color))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(7, 6))
                .show(ui, |ui| {
                    let inner_w = (col_w - 20.0).max(50.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 4.0;

                    // Selectable body region (strictly disjoint from Paste/Trade2 buttons below).
                    let body_resp = ui.vertical(|ui| {
                        ui.set_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.set_min_height(66.0);

                        // Top header: Pure vector silhouette + Slot Name + Grade badge.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (icon_rect, _) =
                                ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                            let icon_color = if is_selected {
                                CYAN
                            } else if let Some(item) = equipped {
                                rarity_color(item.rarity)
                            } else {
                                INK_DIM
                            };
                            draw_slot_silhouette(ui.painter(), icon_rect, slot, icon_color);

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                let name_w = (inner_w - 26.0).max(36.0);
                                ui.set_max_width(name_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(slot.display_name())
                                            .strong()
                                            .size(11.0)
                                            .color(if is_selected { CYAN } else { INK }),
                                    )
                                    .truncate(),
                                );
                                if let Some(ev) = eval {
                                    let (lbl, fg, _) = short_grade_badge(ev.grade);
                                    ui.label(
                                        RichText::new(lbl).monospace().strong().size(9.0).color(fg),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("EMPTY").monospace().size(9.0).color(INK_DIM),
                                    );
                                }
                            });
                        });

                        if let Some(item) = equipped {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate_chars(&item.item_name, 22))
                                        .strong()
                                        .size(11.0)
                                        .color(rarity_color(item.rarity)),
                                )
                                .truncate(),
                            );
                            let metric_line = compact_item_metric_line(item);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(metric_line)
                                        .monospace()
                                        .size(9.5)
                                        .color(INK_MUTED),
                                )
                                .truncate(),
                            );
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Click + Ctrl+V").size(10.0).color(INK_MUTED),
                                )
                                .truncate(),
                            );
                            let base_hint = priority
                                .and_then(|gp| gp.recommended_base.as_deref())
                                .unwrap_or("Any upgrade base");
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate_chars(base_hint, 22))
                                        .size(9.5)
                                        .color(BRONZE),
                                )
                                .truncate(),
                            );
                        }
                    });

                    let select_resp = ui
                        .interact(
                            body_resp.response.rect,
                            ui.scope_id().with(("paper_doll_card", slot)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!(
                            "Select {} · Press Ctrl+V to paste directly",
                            slot.display_name()
                        ));
                    if select_resp.clicked() {
                        *select_slot_req = Some(slot);
                    }

                    // Compact disjoint per-slot Paste + Trade2 action buttons.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = vec2(5.0, 2.0);
                        ui.spacing_mut().interact_size = vec2(24.0, 20.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Paste").size(10.0).strong().color(INK),
                                )
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(1.0, BORDER_STRONG))
                                .corner_radius(CornerRadius::same(2)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "Paste copied PoE 2 item into {}",
                                slot.display_name()
                            ))
                            .clicked()
                        {
                            *do_paste_clipboard = Some(Some(slot));
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Trade2").size(10.0).strong().color(CYAN),
                                )
                                .fill(CYAN_SOFT)
                                .stroke(Stroke::new(1.0, CYAN))
                                .corner_radius(CornerRadius::same(2)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "Open official Trade2 search for {}",
                                slot.display_name()
                            ))
                            .clicked()
                        {
                            *do_trade_slot = Some(slot.to_gear_slot());
                        }
                    });
                });
        },
    );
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
    select_slot_req: &mut Option<EquippedSlot>,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    do_clear_slot: &mut Option<EquippedSlot>,
    do_trade_slot: &mut Option<GearSlot>,
    do_trade_unique: &mut Option<String>,
) {
    let slot = app.selected_paper_doll_slot;
    let gear_slot = slot.to_gear_slot();
    let equipped = equipped_map.get(&slot);
    let eval = gear_eval.evaluations.iter().find(|e| e.slot == slot);
    let priority = bracket
        .gear_priorities
        .iter()
        .find(|gp| gp.slot == gear_slot);

    theme::card_frame().show(ui, |ui| {
        let inner_w = (right_w - 32.0).max(180.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 8.0;

        // Inspector header: Silhouette + Slot Title + Grade & Rarity tags.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (icon_rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            let icon_color = equipped.map(|i| rarity_color(i.rarity)).unwrap_or(CYAN);
            draw_slot_silhouette(ui.painter(), icon_rect, slot, icon_color);
            ui.label(
                RichText::new(slot.display_name())
                    .strong()
                    .size(15.0)
                    .color(INK),
            );
            if let Some(ev) = eval {
                let (lbl, fg, bg) = short_grade_badge(ev.grade);
                theme::tag_badge(ui, lbl, fg, bg, fg);
            }
            if let Some(item) = equipped {
                let rc = rarity_color(item.rarity);
                theme::tag_badge(ui, rarity_label(item.rarity), rc, BG_STAGE, rc);
            }
        });

        // Primary Centerpiece CTA: Full-width Brand-Orange Find Upgrade on Trade2.
        let cta_label = format!("Find Upgrade on Trade2 — {}", slot.display_name());
        let cta_btn = egui::Button::new(
            RichText::new(cta_label)
                .strong()
                .size(13.0)
                .color(theme::BG_BASE),
        )
        .fill(BRAND)
        .stroke(Stroke::new(1.5, BRAND))
        .corner_radius(CornerRadius::same(3))
        .min_size(vec2(inner_w, 34.0));
        if ui
            .add(cta_btn)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(
                "Open pre-filtered official pathofexile.com/trade2 search in your browser (100% local URL)",
            )
            .clicked()
        {
            *do_trade_slot = Some(gear_slot);
        }

        // Live query preview underneath CTA.
        if let Some(gp) = priority {
            let plan = build_trade2_slot_search(
                gp,
                bracket,
                &app.session.local_status,
                &app.session.trade2_settings,
            );
            let mut preview_parts = vec![app.session.trade2_settings.effective_league().to_string()];
            if let Some(cat) = plan.category_option {
                preview_parts.push(cat.to_string());
            }
            if let Some(lvl) = plan.req_level_max {
                preview_parts.push(format!("Lv <= {lvl}"));
            }
            preview_parts.push(format!("{} stats", plan.mapped_stats.len()));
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
            if let Some(uniq) = &gp.leveling_unique {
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
        }

        // Slot direct Paste & Clear actions.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if theme::accent_button(
                ui,
                &format!("Paste to {}", slot.display_name()),
                CYAN,
                CYAN_SOFT,
                CYAN,
                true,
            )
            .clicked()
            {
                *do_paste_clipboard = Some(Some(slot));
            }
            if theme::accent_button(
                ui,
                "Clear Slot",
                RED,
                RED_SOFT,
                RED,
                equipped.is_some(),
            )
            .clicked()
            {
                *do_clear_slot = Some(slot);
            }
        });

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
                        ui.add(
                            egui::Label::new(RichText::new(m).size(11.0).color(BLUE))
                                .wrap(),
                        );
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
                            slot.display_name()
                        ))
                        .size(11.0)
                        .color(INK_MUTED),
                    )
                    .wrap(),
                );
            });
        }

        // Build Alignment Checklist against active bracket's ranked_stats.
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
        }

        // Compact Top Upgrades Right Now jump list (up to 3 flagged slots).
        if !gear_eval.top_upgrades.is_empty() {
            Frame::new()
                .fill(RED_SOFT)
                .stroke(Stroke::new(1.0, RED))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let list_w = (inner_w - 20.0).max(140.0);
                    ui.set_width(list_w);
                    ui.set_max_width(list_w);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        RichText::new("TOP UPGRADES RIGHT NOW")
                            .monospace()
                            .strong()
                            .size(10.0)
                            .color(RED),
                    );
                    for ev in gear_eval.top_upgrades.iter().take(3) {
                        Frame::new()
                            .fill(BG_OBSIDIAN)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                let row_w = (list_w - 16.0).max(120.0);
                                ui.set_width(row_w);
                                ui.set_max_width(row_w);
                                ui.horizontal(|ui| {
                                    let btn_w = 56.0;
                                    let label_w = (row_w - btn_w - 6.0).max(60.0);
                                    let row_resp = ui
                                        .allocate_ui_with_layout(
                                            vec2(label_w, 18.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_max_width(label_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{}: {}",
                                                            ev.slot.display_name(),
                                                            truncate_chars(&ev.item.item_name, 20)
                                                        ))
                                                        .size(11.0)
                                                        .color(INK),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                )
                                            },
                                        )
                                        .inner
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if row_resp.clicked() {
                                        *select_slot_req = Some(ev.slot);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Trade2")
                                                            .size(10.0)
                                                            .strong()
                                                            .color(CYAN),
                                                    )
                                                    .fill(CYAN_SOFT)
                                                    .stroke(Stroke::new(1.0, CYAN))
                                                    .corner_radius(CornerRadius::same(2)),
                                                )
                                                .clicked()
                                            {
                                                *do_trade_slot = Some(ev.gear_slot);
                                            }
                                        },
                                    );
                                });
                            });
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
        EquippedSlot::Weapon => {
            // Diagonal blade + crossguard + hilt.
            painter.line_segment([p(0.18, 0.84), p(0.84, 0.16)], Stroke::new(2.0, color));
            painter.line_segment([p(0.24, 0.56), p(0.48, 0.78)], stroke);
            painter.circle_filled(p(0.15, 0.87), 1.6, color);
        }
        EquippedSlot::Offhand => {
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
            let rad = (r.width().min(r.height()) * 0.28).max(3.0);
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
    }
}

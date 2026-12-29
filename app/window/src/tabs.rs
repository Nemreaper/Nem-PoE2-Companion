//! Solo-First v0.4.0 UI shell for `Nem PoE2 Companion`:
//! - `C1`: Unified Solo Top Bar (Brand mark + `v0.4.0` + `PoE 2 Live` + Build Switcher /
//!   Live Character / `+ Import` + `Pin Mini-Bar` + Settings gear icon)
//! - `C2`: 3-Tab Hero Strip (`1. Leveling Guide`, `2. Passive Tree`, `3. Gear & Trade`) +
//!   right-aligned `Campaign Bonuses X/16` pill (`C7` drawer)
//! - `C3`: Tab 1 Leveling Guide (single-row bracket strip, Skill Gems & Supports with
//!   Dex/Int/Str attribute key + count pill, clickable 9-slot plain-English gear cards
//!   jumping straight to Tab 3, top-right Next Passive Point card, Act Permanent Bonuses,
//!   and Town Vendor Search with expandable per-slot regex builder)
//! - Always-on-Top Compact Mini-Bar (`1240x46`, solo-first)
//! - Bottom-right Toast notification

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, ScrollArea,
    Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
pub use nem_poe2_core::infer_act_from_bracket;
use nem_poe2_core::{
    BONUS_CATALOG, GearSlot, GemAttribute, RegexMatchMode, ResistanceKind, SessionEvent,
    base_hint_to_tokens, bonus_by_id, evaluate_single_gem_floor, evaluate_stage_gem_lookahead,
    gem_attribute, load_embedded_tree, resolve_display_act, stat_phrase_to_token,
    unique_callout_to_token, validate_poe2_regex,
};

use crate::app::{AppTab, CompanionApp, ImportModalTab, LoadoutActionModal, now_unix_ms};
use crate::self_update::InstallCapability;
use crate::self_update_config::CURRENT_VERSION;
use crate::theme::{
    self, BG_BASE, BG_ELEVATED, BG_OBSIDIAN, BG_PLATE, BG_PLATE_HI, BG_STAGE, BG_TOPBAR, BG_VOID,
    BG_WELL, BLUE, BLUE_SOFT, BORDER, BORDER_HI, BORDER_STRONG, BORDER_V04, BRAND, BRAND_SOFT,
    BRONZE, CYAN, CYAN_SOFT, CYAN_V04, GOLD, GOLD_SOFT, GOLD_TXT, GOLD_V04, GREEN, GREEN_SOFT,
    GREEN_TXT, INK, INK_DIM, INK_MUTED, INK_SECONDARY, PURPLE, RED, RED_SOFT,
};
use crate::tree_canvas;
use crate::updater::{self, UpdateStatus};
use crate::window_mode::WindowMode;

/// Renders the full second-monitor companion window (`960x600` to `1280x820`, Click 2 Hybrid Shell).
pub fn render_full_shell(app: &mut CompanionApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    app.handle_gear_paste_event(&ctx);
    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(Color32::from_rgb(0x07, 0x0A, 0x12))
                .inner_margin(Margin::ZERO),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // 3px 5-Spectrum Obsidian Forge accent bar.
            theme::paint_spectrum_bar(ui);

            // Merged ~44px Top Bar (Brand + Build Switcher + ⋯ Menu + Import | 3-Tab Switcher | Mini-Bar + Settings).
            render_v05_merged_topbar(app, ui, &ctx);

            // Inline Option A1 Update Drawer (anchored below topbar ONLY when open).
            render_update_drawer(app, ui, &ctx);

            // Optional startup notice banner.
            if let Some(notice) = app.startup_notice.clone() {
                Frame::new()
                    .fill(GOLD_SOFT)
                    .stroke(Stroke::new(1.0, GOLD))
                    .inner_margin(Margin::symmetric(14, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(notice).size(12.0).color(GOLD));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Dismiss").clicked() {
                                        app.startup_notice = None;
                                    }
                                },
                            );
                        });
                    });
            }

            // Continuous Left Command Rail + Active Tab Workbench across Tabs 1, 2, and 3.
            let body_bg = Color32::from_rgb(0x07, 0x0A, 0x12);
            let outer_w = ui.available_width();
            let pad_x = if outer_w >= 1120.0 { 8i8 } else { 6i8 };
            let pad_y = 8i8;
            let gap = 10.0_f32;

            Frame::new()
                .fill(body_bg)
                .inner_margin(Margin::symmetric(pad_x, pad_y))
                .show(ui, |ui| {
                    let usable_w = (outer_w - (pad_x as f32) * 2.0).floor().max(300.0);
                    let usable_h = ui.available_height().max(320.0);
                    let rail_w = crate::left_rail::compute_left_rail_width(
                        usable_w,
                        app.left_rail_collapsed,
                    );
                    let right_w = (usable_w - rail_w - gap).floor().max(240.0);

                    ui.set_min_size(vec2(usable_w, usable_h));
                    ui.set_max_size(vec2(usable_w, usable_h));

                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;

                        // Persistent Left Command Rail.
                        ui.allocate_ui_with_layout(
                            vec2(rail_w, usable_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                crate::left_rail::render_left_command_rail(
                                    app, ui, rail_w, usable_h,
                                );
                            },
                        );

                        // Right Active Tab Workbench.
                        ui.allocate_ui_with_layout(
                            vec2(right_w, usable_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_size(vec2(right_w, usable_h));
                                ui.set_max_size(vec2(right_w, usable_h));
                                match app.active_tab {
                                    AppTab::PassiveTree => {
                                        tree_canvas::render_passive_tree_tab(app, ui);
                                    }
                                    AppTab::GearAndTrade => {
                                        ScrollArea::vertical()
                                            .id_salt("v04_gear_trade_scroll")
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let content_w = (right_w - 14.0).floor().max(240.0);
                                                ui.set_max_width(content_w);
                                                ui.spacing_mut().item_spacing.y = 10.0;
                                                crate::gear_doll::render_gear_and_trade_tab(
                                                    app, ui, &ctx,
                                                );
                                            });
                                    }
                                    AppTab::LevelingGuide => {
                                        ScrollArea::vertical()
                                            .id_salt("v04_guide_scroll")
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let content_w = (right_w - 14.0).floor().max(240.0);
                                                ui.set_max_width(content_w);
                                                ui.spacing_mut().item_spacing.y = 10.0;
                                                render_leveling_guide_tab(app, ui, &ctx);
                                            });
                                    }
                                }
                            },
                        );
                    });
                });
        });
}

// ============================================================================
// C1: UNIFIED SOLO TOP BAR
// ============================================================================

fn paint_hex_brand_mark(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
    let p = ui.painter();
    let s = rect.width() / 64.0;
    let pt = |x: f32, y: f32| pos2(rect.min.x + x * s, rect.min.y + y * s);

    let hex = vec![
        pt(18.0, 4.0),
        pt(46.0, 4.0),
        pt(60.0, 32.0),
        pt(46.0, 60.0),
        pt(18.0, 60.0),
        pt(4.0, 32.0),
    ];
    p.add(Shape::convex_polygon(
        hex.clone(),
        Color32::from_rgb(0x0D, 0x12, 0x1D),
        Stroke::NONE,
    ));
    p.add(Shape::closed_line(hex, Stroke::new(1.8, BRAND)));

    // Crisp N monogram inside hex.
    let left_bar = Rect::from_min_max(pt(20.0, 20.0), pt(26.5, 44.0));
    let right_bar = Rect::from_min_max(pt(37.5, 20.0), pt(44.0, 44.0));
    p.rect_filled(left_bar, 0.0, Color32::WHITE);
    p.rect_filled(right_bar, 0.0, Color32::WHITE);
    p.line_segment([pt(23.5, 21.5), pt(40.5, 42.5)], Stroke::new(2.2, BRAND));
}

fn render_gear_icon_button(ui: &mut Ui, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();

    let fill = if active {
        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 32)
    } else if hovered {
        BG_PLATE_HI
    } else {
        BG_BASE
    };
    let border = if active || hovered { BRAND } else { BORDER_HI };
    let icon_col = if active || hovered { INK } else { INK_MUTED };

    painter.rect_filled(rect, CornerRadius::same(6), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    // Crisp vector 8-tooth gear centered inside 32x32 button.
    let c = rect.center();
    let r_outer = 7.6;
    let r_ring = 5.4;
    let r_inner = 2.4;
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        let p0 = pos2(c.x + r_ring * ang.cos(), c.y + r_ring * ang.sin());
        let p1 = pos2(c.x + r_outer * ang.cos(), c.y + r_outer * ang.sin());
        painter.line_segment([p0, p1], Stroke::new(2.1, icon_col));
    }
    painter.circle_stroke(c, r_ring, Stroke::new(1.7, icon_col));
    painter.circle_stroke(c, r_inner, Stroke::new(1.5, icon_col));

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Settings")
}

fn render_v05_merged_topbar(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let busy_install = app.updater.install_in_progress();
    let total_w = ui.available_width();
    let compact = total_w < 1120.0;

    let builds: Vec<(String, String, Option<String>)> = app
        .session
        .builds
        .iter()
        .map(|b| (b.id.clone(), b.name.clone(), b.character_name.clone()))
        .collect();
    let active_build_opt = app.session.active_build().map(|b| {
        (
            b.id.clone(),
            b.name.clone(),
            b.character_name.clone().unwrap_or_default(),
        )
    });
    let active_build_name = active_build_opt
        .as_ref()
        .map(|(_, n, _)| n.clone())
        .unwrap_or_else(|| "No Builds Loaded".to_string());
    let missing_starters = app.session.missing_starter_build_count();

    let mut select_build_req: Option<String> = None;
    let mut open_import_req = false;
    let mut toggle_minibar_req = false;
    let mut toggle_settings_req = false;
    let mut open_modal_req: Option<LoadoutActionModal> = None;
    let mut duplicate_req = false;
    let mut export_json_req = false;
    let mut restore_starters_req = false;

    let pad_x = if compact { 8i8 } else { 12i8 };
    let topbar_resp = Frame::new()
        .fill(BG_TOPBAR)
        .inner_margin(Margin::symmetric(pad_x, 6))
        .show(ui, |ui| {
            let inner_w = (total_w - (pad_x as f32) * 2.0).floor().max(240.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(32.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = if compact { 5.0 } else { 8.0 };

                // LEFT: Brand Mark + Build Switcher + ⋯ Loadout Actions Menu + "+ Import".
                paint_hex_brand_mark(ui);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new("Nem ").strong().size(13.0).color(INK));
                    ui.label(RichText::new("PoE2").strong().size(13.0).color(BRAND));
                })
                .response
                .on_hover_text(format!("Nem PoE2 Companion v{CURRENT_VERSION}"));

                let combo_w = if compact { 140.0 } else { 196.0 };
                let short_build =
                    truncate_label(&active_build_name, if compact { 18 } else { 26 });
                let combo_resp = egui::ComboBox::from_id_salt("v04_topbar_build_combo")
                    .selected_text(RichText::new(&short_build).strong().size(11.5).color(INK))
                    .width(combo_w)
                    .show_ui(ui, |ui| {
                        if builds.is_empty() {
                            ui.label(
                                RichText::new("No builds — use ⋯ -> Restore Starters or + Import.")
                                    .size(11.5)
                                    .color(INK_DIM),
                            );
                        } else {
                            for (id, name, ch) in &builds {
                                let is_active = app.session.active_build_id == *id;
                                let label = match ch {
                                    Some(c) if !c.trim().is_empty() => format!("{name} ({c})"),
                                    _ => name.clone(),
                                };
                                if ui.selectable_label(is_active, label).clicked() && !is_active {
                                    select_build_req = Some(id.clone());
                                }
                            }
                        }
                    });
                if short_build != active_build_name {
                    combo_resp.response.on_hover_text(&active_build_name);
                }

                // ⋯ Loadout Actions Menu (`Rename`, `Duplicate`, `New Blank`, `Export JSON`, `Import JSON`, `Bind Character`, `Delete`, `Restore Starters`).
                ui.menu_button(
                    RichText::new("⋯").strong().size(13.0).color(INK_MUTED),
                    |ui| {
                        ui.set_min_width(172.0);
                        let has_active = active_build_opt.is_some();
                        if ui
                            .add_enabled(has_active && !busy_install, egui::Button::new("Rename"))
                            .clicked()
                        {
                            if let Some((bid, bname, _)) = &active_build_opt {
                                open_modal_req = Some(LoadoutActionModal::Rename {
                                    build_id: bid.clone(),
                                    input: bname.clone(),
                                });
                            }
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                has_active && !busy_install,
                                egui::Button::new("Duplicate"),
                            )
                            .clicked()
                        {
                            duplicate_req = true;
                            ui.close();
                        }
                        if ui
                            .add_enabled(!busy_install, egui::Button::new("New Blank"))
                            .clicked()
                        {
                            open_modal_req = Some(LoadoutActionModal::NewBlank {
                                name: "New Custom Build".to_string(),
                                class_name: "Ranger".to_string(),
                                ascendancy: String::new(),
                            });
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                has_active && !busy_install,
                                egui::Button::new("Export JSON"),
                            )
                            .clicked()
                        {
                            export_json_req = true;
                            ui.close();
                        }
                        if ui
                            .add_enabled(!busy_install, egui::Button::new("Import JSON"))
                            .clicked()
                        {
                            open_modal_req = Some(LoadoutActionModal::ImportJson {
                                text: String::new(),
                                error: None,
                            });
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                has_active && !busy_install,
                                egui::Button::new("Bind Character"),
                            )
                            .clicked()
                        {
                            if let Some((bid, _, ch)) = &active_build_opt {
                                open_modal_req = Some(LoadoutActionModal::BindCharacter {
                                    build_id: bid.clone(),
                                    input: ch.clone(),
                                });
                            }
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(has_active && !busy_install, egui::Button::new("Delete"))
                            .clicked()
                        {
                            if let Some((bid, bname, _)) = &active_build_opt {
                                open_modal_req = Some(LoadoutActionModal::ConfirmDelete {
                                    build_id: bid.clone(),
                                    build_name: bname.clone(),
                                });
                            }
                            ui.close();
                        }
                        let restore_lbl = if missing_starters > 0 {
                            format!("Restore Starters ({missing_starters})")
                        } else {
                            "Restore Starters".to_string()
                        };
                        if ui
                            .add_enabled(!busy_install, egui::Button::new(restore_lbl))
                            .clicked()
                        {
                            restore_starters_req = true;
                            ui.close();
                        }
                    },
                )
                .response
                .on_hover_text("Loadout Actions (Rename, Duplicate, New Blank, Export/Import JSON, Bind, Delete, Restore)");

                // Compact + Import button.
                let imp_btn = egui::Button::new(
                    RichText::new("+ Import")
                        .strong()
                        .size(11.0)
                        .color(INK_MUTED),
                )
                .fill(BG_BASE)
                .stroke(Stroke::new(1.0, BORDER_HI))
                .corner_radius(CornerRadius::same(5))
                .min_size(vec2(0.0, 26.0));
                if ui
                    .add_enabled(!busy_install, imp_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Import GGG .build JSON or PoB2 Share Code")
                    .clicked()
                {
                    open_import_req = true;
                }

                // Subtle 1px divider before centered 3-tab switcher.
                let (sep_r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                ui.painter().line_segment(
                    [sep_r.center_top(), sep_r.center_bottom()],
                    Stroke::new(1.0, BORDER_V04),
                );

                // CENTER: Compact 3-Tab Switcher.
                let tabs_spec: [(AppTab, &str, &str); 3] = if compact {
                    [
                        (AppTab::LevelingGuide, "1", "Guide"),
                        (AppTab::PassiveTree, "2", "Tree"),
                        (AppTab::GearAndTrade, "3", "Gear"),
                    ]
                } else {
                    [
                        (AppTab::LevelingGuide, "1", "Leveling Guide"),
                        (AppTab::PassiveTree, "2", "Passive Tree"),
                        (AppTab::GearAndTrade, "3", "Gear & Trade"),
                    ]
                };
                for (tab, num, title) in tabs_spec {
                    if render_hero_tab_button(ui, num, title, app.active_tab == tab, compact) {
                        app.active_tab = tab;
                        if tab == AppTab::PassiveTree {
                            app.tree_needs_fit = true;
                        }
                    }
                }

                // RIGHT: Optional Update Pill + Mini-Bar Toggle + Settings Gear Icon.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    if render_gear_icon_button(ui, app.settings_popover_open).clicked() {
                        toggle_settings_req = true;
                    }

                    let pin_btn = egui::Button::new(
                        RichText::new("Mini-Bar")
                            .strong()
                            .size(11.0)
                            .color(INK_MUTED),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.0, BORDER_HI))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(0.0, 28.0));
                    if ui
                        .add_enabled(!busy_install, pin_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Switch to Always-on-Top Compact Mini-Bar")
                        .clicked()
                    {
                        toggle_minibar_req = true;
                    }

                    if let Some(pill) = app.updater.pill_text() {
                        let is_err = matches!(app.updater.status, UpdateStatus::Error { .. });
                        let (fg, bg, border) = if is_err {
                            (RED, RED_SOFT, RED)
                        } else {
                            (BRAND, BRAND_SOFT, BRAND)
                        };
                        if theme::accent_button(ui, &pill, fg, bg, border, true).clicked() {
                            app.updater.drawer_open = !app.updater.drawer_open;
                        }
                    }
                });
            });
        });
    let tb_rect = topbar_resp.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(tb_rect.left(), tb_rect.bottom() - 1.0),
            pos2(tb_rect.right(), tb_rect.bottom()),
        ),
        0.0,
        BORDER_V04,
    );

    if let Some(id) = select_build_req {
        app.select_build_and_sync(id);
    }
    if open_import_req {
        app.open_import_modal(ImportModalTab::GggBuild);
    }
    if let Some(modal) = open_modal_req {
        app.loadout_action_modal = Some(modal);
        app.close_settings_popover();
        app.bonus_drawer_open = false;
    }
    if duplicate_req {
        app.duplicate_active_build();
    }
    if export_json_req {
        app.export_active_build_loadout_json(ctx, !cfg!(test));
    }
    if restore_starters_req {
        app.restore_starter_builds();
    }
    if toggle_minibar_req {
        app.toggle_window_mode(ctx);
    }
    if toggle_settings_req {
        if app.settings_popover_open {
            app.close_settings_popover();
        } else {
            app.settings_popover_open = true;
            app.bonus_drawer_open = false;
            app.offset_popover_open = false;
        }
    }
}

fn render_hero_tab_button(
    ui: &mut Ui,
    num: &str,
    label: &str,
    active: bool,
    compact: bool,
) -> bool {
    let font_sz = if compact { 11.5 } else { 12.0 };
    let pad = if compact { 7.0 } else { 10.0 };
    let text_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label.to_string(),
            FontId::proportional(font_sz),
            if active { INK } else { INK_MUTED },
        )
    });
    let total_w = pad + 17.0 + 6.0 + text_galley.size().x + pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, 28.0), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();

    let fill = if active {
        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 36)
    } else if hovered {
        Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 10)
    } else {
        Color32::TRANSPARENT
    };
    let border = if active {
        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 180)
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    if active {
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }

    let badge_rect = Rect::from_min_size(
        pos2(rect.min.x + pad, rect.center().y - 8.5),
        vec2(17.0, 17.0),
    );
    painter.rect_filled(
        badge_rect,
        CornerRadius::same(4),
        if active {
            BRAND
        } else {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 22)
        },
    );
    painter.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        num,
        FontId::monospace(10.0),
        if active { BG_TOPBAR } else { INK_MUTED },
    );

    painter.text(
        pos2(badge_rect.max.x + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(font_sz),
        if active || hovered { INK } else { INK_MUTED },
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

// ============================================================================
// OPTION A1 UPDATE DRAWER (UNCHANGED LOCKED CONTRACT)
// ============================================================================

fn render_update_drawer(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    if !app.updater.drawer_open {
        return;
    }
    let status = app.updater.status.clone();
    if matches!(
        status,
        UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate
    ) {
        return;
    }

    let (fill, border) = match &status {
        UpdateStatus::Error { .. } => (RED_SOFT, RED),
        _ => (BG_ELEVATED, BORDER_STRONG),
    };

    let capability = app.updater.capability();
    let mut start_download_info = None;
    let mut cancel_download = false;
    let mut install_now = false;
    let mut defer_install = false;
    let mut retry_check = false;
    let mut open_url = None;
    let mut dismiss = false;

    Frame::new()
        .fill(BG_VOID)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0, border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match &status {
                        UpdateStatus::Available(info) => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(updater::label_version_available(&info.version))
                                        .strong()
                                        .size(13.0)
                                        .color(INK),
                                );
                                theme::tag_badge(
                                    ui,
                                    &format!("v{CURRENT_VERSION} -> v{}", info.version),
                                    BRAND,
                                    BG_OBSIDIAN,
                                    BORDER,
                                );
                                if !info.summary.is_empty() {
                                    ui.label(
                                        RichText::new(&info.summary)
                                            .size(12.0)
                                            .color(INK_SECONDARY),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("X").clicked() {
                                            dismiss = true;
                                        }
                                        if matches!(capability, InstallCapability::Supported) {
                                            if theme::primary_button(
                                                ui,
                                                updater::BTN_DOWNLOAD_UPDATE,
                                                true,
                                            )
                                            .clicked()
                                            {
                                                start_download_info = Some(info.clone());
                                            }
                                            if ui.button(updater::BTN_DOWNLOAD_ON_GITHUB).clicked()
                                            {
                                                open_url = Some(info.release_url.clone());
                                            }
                                        } else if theme::primary_button(
                                            ui,
                                            updater::BTN_DOWNLOAD_ON_GITHUB,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            open_url = Some(info.release_url.clone());
                                        }
                                        if ui.button(updater::LINK_RELEASE_NOTES).clicked() {
                                            open_url = Some(info.release_url.clone());
                                        }
                                    },
                                );
                            });
                            if let InstallCapability::ReadOnly(reason)
                            | InstallCapability::Unsupported(reason) = &capability
                            {
                                ui.label(RichText::new(reason).size(11.5).color(GOLD));
                            }
                        }
                        UpdateStatus::Downloading { info, progress } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Downloading v{}...", info.version))
                                        .strong()
                                        .color(INK),
                                );
                                ui.label(
                                    RichText::new(progress.format_label())
                                        .monospace()
                                        .color(INK_MUTED),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button(updater::BTN_CANCEL).clicked() {
                                            cancel_download = true;
                                        }
                                    },
                                );
                            });
                            let bar = egui::ProgressBar::new(progress.fraction().unwrap_or(0.0))
                                .animate(progress.fraction().is_none())
                                .desired_height(8.0);
                            ui.add(bar);
                        }
                        UpdateStatus::Verifying { info } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(updater::STATUS_VERIFYING).strong().color(INK),
                                );
                                ui.label(
                                    RichText::new(format!("v{}", info.version))
                                        .monospace()
                                        .color(BRAND),
                                );
                            });
                        }
                        UpdateStatus::ReadyToInstall { info, .. } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Version v{} downloaded and SHA-256 verified. Close & restart to install?",
                                        info.version
                                    ))
                                    .strong()
                                    .color(INK),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let can_install = !app.updater.install_in_progress();
                                        if theme::primary_button(
                                            ui,
                                            updater::BTN_CLOSE_AND_INSTALL_NOW,
                                            can_install,
                                        )
                                        .clicked()
                                        {
                                            install_now = true;
                                        }
                                        if ui
                                            .add_enabled(
                                                can_install,
                                                egui::Button::new(updater::BTN_LATER),
                                            )
                                            .clicked()
                                        {
                                            defer_install = true;
                                        }
                                    },
                                );
                            });
                        }
                        UpdateStatus::Installing { info } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(updater::STATUS_INSTALLING)
                                        .strong()
                                        .color(BRAND),
                                );
                                ui.label(
                                    RichText::new(format!("v{}", info.version))
                                        .monospace()
                                        .color(INK_SECONDARY),
                                );
                            });
                        }
                        UpdateStatus::Error {
                            message,
                            release_url,
                            retry_info,
                            can_retry,
                            is_rollback_failure,
                        } => {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    if *is_rollback_failure {
                                        ui.label(
                                            RichText::new(
                                                "MANUAL RESTORE REQUIRED — AUTOMATIC ROLLBACK BLOCKED",
                                            )
                                            .strong()
                                            .monospace()
                                            .size(11.0)
                                            .color(GOLD),
                                        );
                                    }
                                    ui.label(RichText::new(message).strong().size(12.5).color(INK));
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("X").clicked() {
                                            dismiss = true;
                                        }
                                        let gh_label = if retry_info.is_some() || !can_retry {
                                            updater::BTN_DOWNLOAD_ON_GITHUB
                                        } else {
                                            updater::BTN_OPEN_GITHUB_RELEASE
                                        };
                                        if ui.button(gh_label).clicked() {
                                            open_url = Some(release_url.clone());
                                        }
                                        if *can_retry && ui.button(updater::BTN_RETRY).clicked() {
                                            if let Some(info) = retry_info
                                                && matches!(
                                                    capability,
                                                    InstallCapability::Supported
                                                )
                                            {
                                                start_download_info = Some(info.clone());
                                            } else {
                                                retry_check = true;
                                            }
                                        }
                                    },
                                );
                            });
                        }
                        UpdateStatus::Idle
                        | UpdateStatus::Checking { .. }
                        | UpdateStatus::UpToDate => {}
                    }
                });
        });

    if install_now {
        let _ = app.apply_update_now(ctx);
    } else if defer_install {
        app.updater.defer_install();
    } else if cancel_download {
        app.updater.cancel_download();
    } else if let Some(info) = start_download_info {
        let cfg = app.self_update_config();
        app.updater.start_download(info, cfg);
    } else if retry_check {
        app.updater.start_check(true);
    } else if let Some(url) = open_url {
        updater::open_release_url(&url);
    } else if dismiss {
        app.updater.dismiss_drawer();
    }
}

// ============================================================================
// EMPTY STATE CARD
// ============================================================================

/// Centered empty-state card rendered on Tabs 1–3 when all builds have been deleted.
pub fn render_empty_builds_card(app: &mut CompanionApp, ui: &mut Ui) {
    let busy_install = app.updater.install_in_progress();
    let mut open_import = false;
    let mut restore = false;

    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        Frame::new()
            .fill(BG_BASE)
            .stroke(Stroke::new(1.5, BORDER_HI))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(28, 24))
            .show(ui, |ui| {
                ui.set_max_width(480.0);
                ui.vertical_centered(|ui| {
                    theme::tag_badge(ui, "NO BUILDS LOADED", GOLD, GOLD_SOFT, GOLD);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Your Build Library Is Empty")
                            .strong()
                            .size(16.0)
                            .color(INK),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Import an official PoE 2 .build file or Path of Building 2 share code, or restore the 3 bundled PoE 2 1.0 starter builds at any time.",
                            )
                            .size(12.0)
                            .color(INK_MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "+ Import .build / PoB2", !busy_install)
                            .clicked()
                        {
                            open_import = true;
                        }
                        if theme::accent_button(
                            ui,
                            "Restore Starter Builds",
                            CYAN,
                            CYAN_SOFT,
                            CYAN,
                            !busy_install,
                        )
                        .clicked()
                        {
                            restore = true;
                        }
                    });
                });
            });
    });

    if open_import {
        app.open_import_modal(ImportModalTab::GggBuild);
    }
    if restore {
        app.restore_starter_builds();
    }
}

// ============================================================================
// TAB 1 — LEVELING GUIDE (CLICK 2 CUSTOM HYBRID WORKBENCH)
// Left Column (~41%): Skill & Spirit Gems with slim 1-line `Floor Now -> Next`
//   header + Unknown gem badges + Compact Vendor Regex & Coaching Notes
// Right Column (~59%): Variant C Single-Row Slot Filter Bar + Variant A
//   Obsidian Forge #1-#6 Gear Priority Ladders (clean stat wording)
// ============================================================================

fn render_leveling_guide_tab(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    // Optional Build-switch suggestion banner (only when live Client.txt detects another character).
    if let Some(sugg) = app.build_switch_suggestion.clone() {
        Frame::new()
            .fill(BLUE_SOFT)
            .stroke(Stroke::new(1.5, BLUE))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Detected {} ({} Lv {}) in Client.txt — switch to '{}'?",
                            sugg.character_name,
                            sugg.class_name,
                            sugg.level,
                            sugg.suggested_build_name
                        ))
                        .strong()
                        .color(INK),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Dismiss").clicked() {
                            app.build_switch_suggestion = None;
                        }
                        if theme::primary_button(ui, "Switch Build", true).clicked() {
                            app.select_build_and_sync(sugg.suggested_build_id.clone());
                            app.build_switch_suggestion = None;
                        }
                    });
                });
            });
    }

    // Active zone-entry permanent bonus prompt banner.
    if let Some(prompt) = app.session.active_zone_prompt.clone() {
        Frame::new()
            .fill(BRAND_SOFT)
            .stroke(Stroke::new(1.5, BRAND))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    theme::tag_badge(ui, "ZONE BONUS", BRAND, BG_WELL, BRAND);
                    ui.label(
                        RichText::new(format!(
                            "{} -> {}",
                            prompt.zone_label, prompt.reward_summary
                        ))
                        .strong()
                        .size(12.5)
                        .color(INK),
                    );
                    if prompt.requires_right_click {
                        theme::tag_badge(ui, "Right-click in game", GOLD_TXT, GOLD_SOFT, GOLD_V04);
                    }
                    let mut done = app.session.is_active_build_bonus_claimed(&prompt.bonus_id);
                    if ui.checkbox(&mut done, "Done").changed() {
                        app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
                            build_id: app.session.active_build_id.clone(),
                            bonus_id: prompt.bonus_id.clone(),
                            claimed: done,
                            now_ms: now_unix_ms(),
                        });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Dismiss").clicked() {
                            app.dispatch_session_event(SessionEvent::DismissZonePrompt);
                        }
                    });
                });
            });
    }

    let Some(active_build) = app.session.active_build().cloned() else {
        render_empty_builds_card(app, ui);
        return;
    };
    app.selected_bracket_idx = active_build.clamp_bracket_index(app.selected_bracket_idx);
    let Some(bracket) = active_build.brackets.get(app.selected_bracket_idx).cloned() else {
        return;
    };

    let graph = load_embedded_tree().ok();
    let resolved = app
        .session
        .effective_level_and_stage(&active_build.id, Some(&bracket));
    let tally = app
        .session
        .character_stat_tally(&active_build.id, graph, Some(&bracket));
    let lookahead =
        evaluate_stage_gem_lookahead(&active_build, app.selected_bracket_idx, resolved.level);
    let flex_target = tally
        .as_ref()
        .and_then(|t| t.resistance_flex().primary_target);

    let avail_w = ui.available_width().floor().max(240.0);
    let mut open_edit_stage = false;

    // 2-Column Hybrid Workbench (~41% Left Gems & Notes | ~59% Right Slot Filter & #1-#6 Gear Ladders).
    let wide = avail_w >= 760.0;
    if wide {
        let gap = 12.0;
        let left_w = ((avail_w - gap) * 0.41).floor().max(280.0);
        let right_w = (avail_w - gap - left_w).floor().max(320.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                vec2(left_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_w);
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    render_skills_card_v05(
                        ui,
                        left_w,
                        &bracket,
                        &lookahead,
                        tally.as_ref(),
                        &mut open_edit_stage,
                        None,
                    );
                    render_town_vendor_search_card(app, ui, ctx, left_w, &bracket);
                },
            );
            ui.allocate_ui_with_layout(
                vec2(right_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    ui.set_max_width(right_w);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    render_gear_priority_ladders_v05(
                        app,
                        ui,
                        right_w,
                        &bracket,
                        flex_target,
                        &mut open_edit_stage,
                    );
                },
            );
        });
    } else {
        let mut jump_to_ladders = false;
        render_skills_card_v05(
            ui,
            avail_w,
            &bracket,
            &lookahead,
            tally.as_ref(),
            &mut open_edit_stage,
            Some(&mut jump_to_ladders),
        );
        let ladder_resp = ui
            .vertical(|ui| {
                render_gear_priority_ladders_v05(
                    app,
                    ui,
                    avail_w,
                    &bracket,
                    flex_target,
                    &mut open_edit_stage,
                );
            })
            .response;
        if jump_to_ladders {
            ui.scroll_to_rect(ladder_resp.rect, Some(egui::Align::TOP));
        }
        render_town_vendor_search_card(app, ui, ctx, avail_w, &bracket);
    }

    if open_edit_stage {
        app.open_edit_stage_drawer(app.selected_bracket_idx);
    }
}

fn compact_act_label(act_hint: &str, tight: bool) -> String {
    let lower = act_hint.to_ascii_lowercase();
    if lower.contains("map") || lower.contains("endgame") || lower.contains("late") {
        return if tight { "Maps" } else { "Mapping" }.to_string();
    }
    if let Some(act) = nem_poe2_core::parse_act_from_hint(act_hint) {
        return if tight {
            format!("A{act}")
        } else {
            format!("Act {act}")
        };
    }
    truncate_label(act_hint, if tight { 6 } else { 10 })
}

fn guide_card_frame() -> Frame {
    Frame::new()
        .fill(BG_BASE)
        .stroke(Stroke::new(1.0, BORDER_V04))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 10))
}

fn format_single_gem_floor_tag(name: &str, level: u8, as_support: bool) -> (Option<String>, bool) {
    match evaluate_single_gem_floor(name, level, as_support) {
        Some((s, d, i)) => {
            let mut parts = Vec::new();
            if s > 0 {
                parts.push(format!("S:{s}"));
            }
            if d > 0 {
                parts.push(format!("D:{d}"));
            }
            if i > 0 {
                parts.push(format!("I:{i}"));
            }
            if parts.is_empty() {
                (None, false)
            } else {
                (Some(parts.join(" ")), false)
            }
        }
        None => (None, true),
    }
}

fn render_skills_card_v05(
    ui: &mut Ui,
    col_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
    lookahead: &nem_poe2_core::GemFloorLookahead,
    tally: Option<&nem_poe2_core::CharacterStatTally>,
    open_edit_stage: &mut bool,
    jump_to_ladders: Option<&mut bool>,
) {
    let act_tag = compact_act_label(&bracket.act_hint, false);
    let now = &lookahead.now;
    let eval_lv = now.evaluated_level;

    let mut floor_line = format!(
        "Floor Now: S{} D{} I{}",
        now.str_req, now.dex_req, now.int_req
    );
    if let Some(next) = &lookahead.next {
        floor_line.push_str(&format!(
            "  →  Next: S{} D{} I{}",
            next.str_req, next.dex_req, next.int_req
        ));
    }
    let has_deficit = tally.is_some_and(|t| {
        t.strength < now.str_req as i32
            || t.dexterity < now.dex_req as i32
            || t.intelligence < now.int_req as i32
    });
    let floor_tooltip = format!(
        "Gem Attribute Floor (Lv {eval_lv})\n\
         Supports (+5 each): S{} ({}r) · D{} ({}g) · I{} ({}b)\n\
         Active/Spirit max: S{} · D{} · I{}\n\
         Drivers: STR={} | DEX={} | INT={}{}{}",
        now.support_str,
        now.support_str_count,
        now.support_dex,
        now.support_dex_count,
        now.support_int,
        now.support_int_count,
        now.active_str,
        now.active_dex,
        now.active_int,
        now.str_driver.as_deref().unwrap_or("None"),
        now.dex_driver.as_deref().unwrap_or("None"),
        now.int_driver.as_deref().unwrap_or("None"),
        lookahead
            .next_stage_peak
            .as_ref()
            .map(|p| format!(
                "\nNext Stage Peak: S{} D{} I{}",
                p.str_req, p.dex_req, p.int_req
            ))
            .unwrap_or_default(),
        if now.unknown_gems.is_empty() {
            String::new()
        } else {
            format!(
                "\nUnknown gems (uncounted): {}",
                now.unknown_gems.join(", ")
            )
        }
    );

    guide_card_frame().show(ui, |ui| {
        let inner_w = (col_w - 26.0).max(180.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 5.0;

        // Card Title + Inline Edit Stage button.
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "SKILL & SPIRIT GEMS (LV {}–{} · {})",
                    bracket.min_level,
                    bracket.max_level,
                    act_tag.to_uppercase()
                ))
                .strong()
                .size(11.0)
                .color(BRAND),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let edit_btn =
                    egui::Button::new(RichText::new("Edit Stage").strong().size(10.0).color(BLUE))
                        .fill(Color32::from_rgba_unmultiplied(0x58, 0xA6, 0xFF, 22))
                        .stroke(Stroke::new(1.0, BLUE))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(vec2(64.0, 20.0));
                if ui
                    .add(edit_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    *open_edit_stage = true;
                }
                if let Some(jump_flag) = jump_to_ladders {
                    let jump_btn = egui::Button::new(
                        RichText::new("↓ Gear Ladders")
                            .strong()
                            .size(9.5)
                            .color(CYAN_V04),
                    )
                    .fill(CYAN_SOFT)
                    .stroke(Stroke::new(1.0, CYAN_V04))
                    .corner_radius(CornerRadius::same(4))
                    .min_size(vec2(0.0, 20.0));
                    if ui
                        .add(jump_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *jump_flag = true;
                    }
                }
            });
        });

        // Slim 1-line `Floor Now -> Next` header (ZERO duplicate 3-box block).
        Frame::new()
            .fill(BG_WELL)
            .stroke(Stroke::new(1.0, if has_deficit { RED } else { BORDER_V04 }))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                let fw = (inner_w - 18.0).max(150.0);
                ui.set_width(fw);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(&floor_line)
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(if has_deficit { RED } else { CYAN_V04 }),
                    )
                    .on_hover_text(&floor_tooltip);
                    if !now.unknown_gems.is_empty() {
                        theme::tag_badge(
                            ui,
                            &format!("Unknown ({})", now.unknown_gems.len()),
                            GOLD_TXT,
                            GOLD_SOFT,
                            GOLD_V04,
                        );
                    }
                });
            });

        // Active Skill Cards.
        if bracket.skill_links.is_empty() {
            ui.label(
                RichText::new(
                    "No active skills configured for this stage. Click Edit Stage to add gems.",
                )
                .size(11.0)
                .color(INK_DIM),
            );
        }
        for (idx, link) in bracket.skill_links.iter().enumerate() {
            let role_text = link
                .change_tag
                .as_deref()
                .or(link.note.as_deref())
                .map(|s| truncate_label(s, 18).to_uppercase())
                .unwrap_or_else(|| {
                    match idx {
                        0 => "PRIMARY",
                        1 => "SINGLE TARGET",
                        2 => "UTILITY",
                        _ => "SUPPORT",
                    }
                    .to_string()
                });
            let (primary_floor_tag, primary_unknown) =
                format_single_gem_floor_tag(&link.primary_gem, eval_lv, false);
            let unknown_supports: Vec<&str> = link
                .support_gems
                .iter()
                .filter(|s| evaluate_single_gem_floor(s, eval_lv, true).is_none())
                .map(String::as_str)
                .collect();

            Frame::new()
                .fill(BG_WELL)
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x1C, 0x26, 0x3B)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    let row_w = (inner_w - 18.0).max(150.0);
                    ui.set_width(row_w);
                    ui.set_max_width(row_w);
                    ui.spacing_mut().item_spacing.y = 3.0;

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (p_fg, p_bg, p_border) =
                            gem_attribute_colors(gem_attribute(&link.primary_gem), true);
                        theme::tag_badge(ui, &link.primary_gem, p_fg, p_bg, p_border);
                        if primary_unknown {
                            theme::tag_badge(ui, "Unknown", GOLD_TXT, GOLD_SOFT, GOLD_V04);
                        } else if let Some(tag) = &primary_floor_tag {
                            ui.label(RichText::new(tag).monospace().size(9.5).color(INK_MUTED));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(role_text).strong().size(9.5).color(INK_DIM));
                        });
                    });

                    if !link.support_gems.is_empty() {
                        let mut items: Vec<BadgeRowItem<'_>> =
                            Vec::with_capacity(link.support_gems.len() + 1);
                        items.push(BadgeRowItem::arrow());
                        for sup in &link.support_gems {
                            let (s_fg, s_bg, s_border) =
                                gem_attribute_colors(gem_attribute(sup), false);
                            items.push(BadgeRowItem::badge(sup, s_fg, s_bg, s_border));
                        }
                        render_wrapped_badge_rows(ui, &items, row_w);
                    }
                    if !unknown_supports.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "⚠ Unknown support: {}",
                                unknown_supports.join(", ")
                            ))
                            .size(9.5)
                            .color(GOLD_TXT),
                        );
                    }
                });
        }

        // Dedicated Spirit Gems Section.
        let has_spirit = !bracket.spirit_gem_entries.is_empty() || !bracket.spirit_gems.is_empty();
        if has_spirit {
            ui.add_space(2.0);
            ui.label(
                RichText::new("SPIRIT GEMS")
                    .strong()
                    .size(10.0)
                    .color(CYAN_V04),
            );
            if !bracket.spirit_gem_entries.is_empty() {
                for entry in &bracket.spirit_gem_entries {
                    let (sp_tag, sp_unknown) =
                        format_single_gem_floor_tag(&entry.name, eval_lv, false);
                    let name_lbl = match entry.spirit_cost {
                        Some(c) => format!("{} ({c})", entry.name),
                        None => entry.name.clone(),
                    };
                    Frame::new()
                        .fill(BG_WELL)
                        .stroke(Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 70),
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            let row_w = (inner_w - 18.0).max(150.0);
                            ui.set_width(row_w);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal(|ui| {
                                let (fg, bg, brd) =
                                    gem_attribute_colors(gem_attribute(&entry.name), true);
                                theme::tag_badge(ui, &name_lbl, fg, bg, brd);
                                if sp_unknown {
                                    theme::tag_badge(ui, "Unknown", GOLD_TXT, GOLD_SOFT, GOLD_V04);
                                } else if let Some(tag) = &sp_tag {
                                    ui.label(
                                        RichText::new(tag).monospace().size(9.5).color(INK_MUTED),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new("SPIRIT")
                                                .strong()
                                                .size(9.5)
                                                .color(CYAN_V04),
                                        );
                                    },
                                );
                            });
                            if !entry.support_gems.is_empty() {
                                let mut items: Vec<BadgeRowItem<'_>> =
                                    Vec::with_capacity(entry.support_gems.len() + 1);
                                items.push(BadgeRowItem::arrow());
                                for sup in &entry.support_gems {
                                    let (s_fg, s_bg, s_brd) =
                                        gem_attribute_colors(gem_attribute(sup), false);
                                    items.push(BadgeRowItem::badge(sup, s_fg, s_bg, s_brd));
                                }
                                render_wrapped_badge_rows(ui, &items, row_w);
                            }
                        });
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                    for sp in &bracket.spirit_gems {
                        let (fg, bg, brd) = gem_attribute_colors(gem_attribute(sp), true);
                        theme::tag_badge(ui, sp, fg, bg, brd);
                        let (sp_tag, sp_unknown) = format_single_gem_floor_tag(sp, eval_lv, false);
                        if sp_unknown {
                            theme::tag_badge(ui, "Unknown", GOLD_TXT, GOLD_SOFT, GOLD_V04);
                        } else if let Some(tag) = &sp_tag {
                            ui.label(RichText::new(tag).monospace().size(9.5).color(INK_MUTED));
                        }
                    }
                });
            }
        }
    });
}

fn is_generic_elem_resist_stat(stat: &str) -> bool {
    let lower = stat.to_ascii_lowercase();
    lower.contains("elemental resistance")
        || lower.contains("total resistance")
        || lower.contains("all elemental res")
        || (lower.contains("resistance")
            && !lower.contains("fire")
            && !lower.contains("cold")
            && !lower.contains("lightning")
            && !lower.contains("chaos"))
}

fn strip_parenthetical_base_hint(raw: &str) -> String {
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
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn slot_short_filter_name(slot: GearSlot) -> &'static str {
    match slot {
        GearSlot::Weapon => "Weapon",
        GearSlot::Offhand => "Offhand",
        GearSlot::Helmet => "Helmet",
        GearSlot::BodyArmour => "Body",
        GearSlot::Gloves => "Gloves",
        GearSlot::Boots => "Boots",
        GearSlot::Amulet => "Amulet",
        GearSlot::Rings => "Rings",
        GearSlot::Belt => "Belt",
    }
}

fn render_gear_priority_ladders_v05(
    app: &mut CompanionApp,
    ui: &mut Ui,
    col_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
    flex_target: Option<ResistanceKind>,
    open_edit_stage: &mut bool,
) {
    let mut jump_to_slot: Option<GearSlot> = None;
    let mut trade_unique_req: Option<String> = None;

    guide_card_frame().show(ui, |ui| {
        let inner_w = (col_w - 26.0).max(200.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 8.0;

        // Card Header: GEAR PRIORITY LADDERS (#1-#6) + single top Flex indicator + Edit button.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new("GEAR PRIORITY LADDERS (#1–#6)")
                    .strong()
                    .size(11.0)
                    .color(BRAND),
            );
            if let Some(target) = flex_target {
                theme::tag_badge(
                    ui,
                    &format!("Flex → {}", target.short_label()),
                    CYAN_V04,
                    CYAN_SOFT,
                    CYAN_V04,
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let edit_btn = egui::Button::new(
                    RichText::new("Edit Ladders")
                        .strong()
                        .size(10.0)
                        .color(BLUE),
                )
                .fill(Color32::from_rgba_unmultiplied(0x58, 0xA6, 0xFF, 22))
                .stroke(Stroke::new(1.0, BLUE))
                .corner_radius(CornerRadius::same(4))
                .min_size(vec2(72.0, 20.0));
                if ui
                    .add(edit_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    *open_edit_stage = true;
                }
            });
        });

        // Variant C Single-Row Selectable Slot Filter Bar (`All Slots` + 9 slots with flex dots).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            if slot_filter_pill(ui, "All Slots", app.tab1_slot_filter.is_none(), false) {
                app.tab1_slot_filter = None;
            }
            for &slot in &GearSlot::ALL {
                let has_flex = flex_target.is_some()
                    && bracket
                        .gear_priorities
                        .iter()
                        .find(|g| g.slot == slot)
                        .is_some_and(|g| {
                            g.ranked_stats
                                .iter()
                                .any(|s| is_generic_elem_resist_stat(s))
                        });
                if slot_filter_pill(
                    ui,
                    slot_short_filter_name(slot),
                    app.tab1_slot_filter == Some(slot),
                    has_flex,
                ) {
                    app.tab1_slot_filter = Some(slot);
                }
            }
        });

        if bracket.gear_priorities.is_empty() {
            ui.label(
                RichText::new("No gear priority ladders configured for this stage.")
                    .size(11.5)
                    .color(INK_DIM),
            );
            return;
        }

        let visible_slots: Vec<&nem_poe2_core::GearSlotPriority> = bracket
            .gear_priorities
            .iter()
            .filter(|gp| app.tab1_slot_filter.is_none_or(|s| s == gp.slot))
            .collect();

        let single_focus = app.tab1_slot_filter.is_some();
        let num_cols = if single_focus || inner_w < 500.0 {
            1
        } else {
            2
        };
        let gap = 8.0;
        let card_w = ((inner_w - gap * ((num_cols - 1) as f32)) / (num_cols as f32))
            .floor()
            .max(180.0);

        for chunk in visible_slots.chunks(num_cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for gp in chunk {
                    ui.allocate_ui_with_layout(
                        vec2(card_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            render_single_gear_ladder_card(
                                ui,
                                card_w,
                                gp,
                                flex_target,
                                &mut jump_to_slot,
                                &mut trade_unique_req,
                            );
                        },
                    );
                }
            });
        }
    });

    if let Some(slot) = jump_to_slot {
        app.open_slot_on_gear_and_trade(slot);
    }
    if let Some(uniq) = trade_unique_req {
        app.launch_trade2_unique_search(&uniq);
    }
}

fn slot_filter_pill(ui: &mut Ui, label: &str, active: bool, show_flex_dot: bool) -> bool {
    let text = if show_flex_dot {
        format!("{label} •")
    } else {
        label.to_string()
    };
    let btn = egui::Button::new(RichText::new(text).strong().size(10.5).color(if active {
        INK
    } else {
        INK_MUTED
    }))
    .fill(if active {
        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 40)
    } else {
        BG_WELL
    })
    .stroke(Stroke::new(1.0, if active { BRAND } else { BORDER_V04 }))
    .corner_radius(CornerRadius::same(12))
    .min_size(vec2(0.0, 22.0));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn render_single_gear_ladder_card(
    ui: &mut Ui,
    card_w: f32,
    gp: &nem_poe2_core::GearSlotPriority,
    flex_target: Option<ResistanceKind>,
    jump_to_slot: &mut Option<GearSlot>,
    trade_unique_req: &mut Option<String>,
) {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x1C, 0x26, 0x3B)))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let iw = (card_w - 22.0).max(140.0);
            ui.set_width(iw);
            ui.set_max_width(iw);
            ui.spacing_mut().item_spacing.y = 4.0;

            // Header: SLOT NAME (clickable -> Gear & Trade) + Recommended Base.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let slot_resp = ui
                    .add(
                        egui::Label::new(
                            RichText::new(gp.slot.display_name().to_uppercase())
                                .strong()
                                .size(11.0)
                                .color(INK),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("Open {} on Gear & Trade", gp.slot.display_name()));
                if slot_resp.clicked() {
                    *jump_to_slot = Some(gp.slot);
                }
                if let Some(base) = gp.recommended_base.as_deref() {
                    let clean_base = strip_parenthetical_base_hint(base);
                    if !clean_base.is_empty() {
                        ui.label(
                            RichText::new(truncate_label(&clean_base, 26))
                                .size(10.5)
                                .color(CYAN_V04),
                        )
                        .on_hover_text(base);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let jmp_btn = egui::Button::new(
                        RichText::new("Gear →").strong().size(9.5).color(CYAN_V04),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.0, BORDER_V04))
                    .corner_radius(CornerRadius::same(4))
                    .min_size(vec2(44.0, 18.0));
                    if ui
                        .add(jmp_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *jump_to_slot = Some(gp.slot);
                    }
                });
            });

            // Dedicated Base / Implicit Advice Callout.
            if let Some(advice) = gp.base_implicit_advice.as_deref()
                && !advice.trim().is_empty()
            {
                Frame::new()
                    .fill(BG_OBSIDIAN)
                    .stroke(Stroke::new(1.0, BORDER_V04))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.set_width((iw - 16.0).max(120.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Base / Implicit: {}", advice.trim()))
                                    .size(10.0)
                                    .color(INK_SECONDARY),
                            )
                            .wrap(),
                        );
                    });
            }

            // Optional Forge Orange Leveling Unique callout.
            if let Some(uniq) = gp.leveling_unique.as_deref()
                && !uniq.trim().is_empty()
            {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    theme::tag_badge(ui, "UNIQUE", BRAND, BRAND_SOFT, BRAND);
                    let u_resp = ui
                        .add(
                            egui::Label::new(
                                RichText::new(uniq.trim())
                                    .strong()
                                    .size(10.5)
                                    .color(GOLD_TXT),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Search this leveling unique on official Trade2");
                    if u_resp.clicked() {
                        *trade_unique_req = Some(uniq.trim().to_string());
                    }
                });
            }

            // Full #1-#6 Priority Ladder: #1-#3 Primary | #4-#6 Compact Secondary.
            for (rank_idx, stat) in gp.ranked_stats.iter().take(6).enumerate() {
                let is_primary = rank_idx < 3;
                let (r_col, t_col, sz) = match rank_idx {
                    0 => (BRAND, INK, 11.5),
                    1 => (CYAN_V04, INK_SECONDARY, 11.0),
                    2 => (GOLD_TXT, INK_MUTED, 11.0),
                    _ => (INK_DIM, INK_DIM, 10.0),
                };
                let display_stat = nem_poe2_core::humanize_stat_priority_label(stat);
                let flex_badge = flex_target.filter(|_| {
                    nem_poe2_core::is_generic_elemental_resistance_priority(stat)
                        || is_generic_elem_resist_stat(stat)
                });

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(
                        RichText::new(format!("#{}", rank_idx + 1))
                            .monospace()
                            .strong()
                            .size(if is_primary { 10.0 } else { 9.5 })
                            .color(r_col),
                    );
                    ui.label(RichText::new(display_stat).size(sz).color(t_col));
                    if let Some(target) = flex_badge {
                        theme::tag_badge(
                            ui,
                            &format!("Flex → {}", target.short_label()),
                            CYAN_V04,
                            CYAN_SOFT,
                            CYAN_V04,
                        );
                    }
                });
            }
        });
}

fn render_town_vendor_search_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    col_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
) {
    let (display_act, _) = resolve_display_act(&app.session.local_status, bracket);

    guide_card_frame().show(ui, |ui| {
        let inner_w = (col_w - 26.0).max(180.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 4.5;

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("TOWN VENDOR SEARCH")
                    .strong()
                    .size(11.0)
                    .color(BRAND),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if !bracket.gear_priorities.is_empty() {
                    let b_btn = egui::Button::new(
                        RichText::new(if app.show_regex_builder {
                            "Hide Builder"
                        } else {
                            "Builder"
                        })
                        .strong()
                        .size(10.0)
                        .color(if app.show_regex_builder {
                            CYAN_V04
                        } else {
                            INK_MUTED
                        }),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(
                        1.0,
                        if app.show_regex_builder {
                            CYAN_V04
                        } else {
                            BORDER_HI
                        },
                    ))
                    .corner_radius(CornerRadius::same(4))
                    .min_size(vec2(0.0, 20.0));
                    if ui
                        .add(b_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Expand clickable per-slot stash & vendor regex builder")
                        .clicked()
                    {
                        app.show_regex_builder = !app.show_regex_builder;
                    }
                }
            });
        });

        // Regex box + Copy CTA.
        Frame::new()
            .fill(BG_WELL)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0x1F, 0x2C, 0x45)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let row_w = (inner_w - 22.0).max(160.0);
                ui.set_width(row_w);
                ui.horizontal(|ui| {
                    let text_w = (row_w - 64.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        vec2(text_w, 22.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(text_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&bracket.vendor_regex)
                                        .monospace()
                                        .size(11.5)
                                        .color(GOLD_TXT),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&bracket.vendor_regex);
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let copy_btn = egui::Button::new(
                            RichText::new("Copy")
                                .strong()
                                .size(11.0)
                                .color(Color32::from_rgb(0x7D, 0xE6, 0xFC)),
                        )
                        .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
                        .stroke(Stroke::new(1.0, CYAN_V04))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(48.0, 24.0));
                        if ui
                            .add(copy_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ctx.copy_text(bracket.vendor_regex.clone());
                            app.set_toast("Copied town vendor search regex!", false);
                        }
                    });
                });
            });

        // Act Tip note.
        if !bracket.notes.trim().is_empty() {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = inner_w;
            job.append(
                &format!("Act {display_act} Tip: "),
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(11.5),
                    color: INK,
                    ..Default::default()
                },
            );
            job.append(
                bracket.notes.trim(),
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(11.5),
                    color: INK_MUTED,
                    ..Default::default()
                },
            );
            ui.label(job);
        }

        // Optional expandable interactive per-slot Upgrade Regex Builder.
        if app.show_regex_builder && !bracket.gear_priorities.is_empty() {
            ui.add_space(4.0);
            render_expandable_slot_regex_builder(app, ui, ctx, inner_w, bracket);
        }
    });
}

fn render_expandable_slot_regex_builder(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    inner_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
) {
    let selected_slot = app
        .slot_regex_builder
        .selected_slot
        .filter(|s| bracket.gear_priorities.iter().any(|gp| gp.slot == *s))
        .or_else(|| bracket.gear_priorities.first().map(|gp| gp.slot));
    let Some(slot) = selected_slot else {
        return;
    };
    let Some(gp) = bracket
        .gear_priorities
        .iter()
        .find(|g| g.slot == slot)
        .cloned()
    else {
        return;
    };

    let mut select_slot_req: Option<GearSlot> = None;
    let mut toggle_stat_idx: Option<usize> = None;
    let mut toggle_base = false;
    let mut toggle_unique = false;
    let mut set_mode: Option<RegexMatchMode> = None;
    let mut reset_clicked = false;
    let mut copy_clicked = false;
    let mut trade_slot_clicked = false;
    let mut trade_unique_clicked: Option<String> = None;

    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0, CYAN_V04))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let bw = (inner_w - 22.0).max(160.0);
            ui.set_width(bw);
            ui.set_max_width(bw);
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("UPGRADE REGEX BUILDER")
                        .strong()
                        .size(10.0)
                        .color(CYAN_V04),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let validation = validate_poe2_regex(&app.slot_regex_builder.regex_text);
                    ui.label(
                        RichText::new(format!("{} / 250", validation.char_count))
                            .monospace()
                            .size(10.0)
                            .color(if validation.exceeds_limit {
                                RED
                            } else {
                                INK_DIM
                            }),
                    );
                });
            });

            // Slot selector pills.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for g in &bracket.gear_priorities {
                    if theme::seg_button(ui, g.slot.display_name(), g.slot == slot, CYAN_V04) {
                        select_slot_req = Some(g.slot);
                    }
                }
            });

            // Stat / Base / Unique toggle pills.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for (idx, stat) in gp.ranked_stats.iter().enumerate() {
                    let active = app.slot_regex_builder.selection.is_stat_selected(idx);
                    let tok = stat_phrase_to_token(stat);
                    let lbl = format!("#{} {}", idx + 1, truncate_label(stat, 22));
                    if theme::seg_button(ui, &lbl, active, CYAN_V04) {
                        toggle_stat_idx = Some(idx);
                    }
                    let _ = tok;
                }
                if let Some(base) = &gp.recommended_base
                    && !base_hint_to_tokens(base).is_empty()
                    && theme::seg_button(
                        ui,
                        &format!("Base: {}", truncate_label(base, 18)),
                        app.slot_regex_builder.selection.include_base,
                        BRONZE,
                    )
                {
                    toggle_base = true;
                }
                if let Some(uniq) = &gp.leveling_unique
                    && unique_callout_to_token(uniq).is_some()
                    && theme::seg_button(
                        ui,
                        &format!("Unique: {}", truncate_label(uniq, 18)),
                        app.slot_regex_builder.selection.include_unique,
                        GOLD_V04,
                    )
                {
                    toggle_unique = true;
                }
            });

            // Editable regex input + validation count.
            let mut draft = app.slot_regex_builder.regex_text.clone();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .font(FontId::monospace(11.0))
                    .desired_width(bw),
            );
            if resp.changed() {
                app.set_slot_regex_manual_text(draft);
            }
            let validation = validate_poe2_regex(&app.slot_regex_builder.regex_text);
            let can_copy = !app.slot_regex_builder.regex_text.trim().is_empty()
                && !validation.exceeds_limit
                && !validation.has_unbalanced_quotes;

            if validation.exceeds_limit {
                ui.label(
                    RichText::new("Exceeds PoE 2's 250-character search limit.")
                        .size(10.5)
                        .color(RED),
                );
            } else if validation.has_unbalanced_quotes {
                ui.label(
                    RichText::new("Unbalanced quotes in regex.")
                        .size(10.5)
                        .color(RED),
                );
            }

            let copied_recently = app
                .slot_regex_builder
                .copied_until
                .is_some_and(|until| app.current_ui_time <= until);
            let copy_lbl = if copied_recently {
                "Copied!"
            } else {
                "Copy Regex"
            };

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                if theme::seg_button(
                    ui,
                    "Any (OR)",
                    app.slot_regex_builder.selection.mode == RegexMatchMode::Any,
                    CYAN_V04,
                ) {
                    set_mode = Some(RegexMatchMode::Any);
                }
                if theme::seg_button(
                    ui,
                    "All (AND)",
                    app.slot_regex_builder.selection.mode == RegexMatchMode::All,
                    BRAND,
                ) {
                    set_mode = Some(RegexMatchMode::All);
                }
                if ui.small_button("Reset to Slot").clicked() {
                    reset_clicked = true;
                }
                if theme::accent_button(ui, copy_lbl, CYAN, CYAN_SOFT, CYAN, can_copy).clicked() {
                    copy_clicked = true;
                }
                if theme::accent_button(ui, "Search Trade2", BRAND, BRAND_SOFT, BRAND, true)
                    .clicked()
                {
                    trade_slot_clicked = true;
                }
                if let Some(uniq) = &gp.leveling_unique
                    && theme::accent_button(
                        ui,
                        "Unique Trade2",
                        GOLD_V04,
                        GOLD_SOFT,
                        GOLD_V04,
                        true,
                    )
                    .clicked()
                {
                    trade_unique_clicked = Some(uniq.clone());
                }
            });
        });

    if let Some(s) = select_slot_req {
        app.select_gear_slot_for_regex(s);
    }
    if let Some(idx) = toggle_stat_idx {
        app.toggle_slot_regex_stat(idx);
    }
    if toggle_base {
        app.toggle_slot_regex_base();
    }
    if toggle_unique {
        app.toggle_slot_regex_unique();
    }
    if let Some(mode) = set_mode {
        app.set_slot_regex_mode(mode);
    }
    if reset_clicked {
        app.reset_slot_regex_builder();
    }
    if copy_clicked {
        ctx.copy_text(app.slot_regex_builder.regex_text.clone());
        app.mark_slot_regex_copied();
    }
    if trade_slot_clicked {
        app.launch_trade2_slot_search(slot);
    }
    if let Some(uniq) = trade_unique_clicked {
        app.launch_trade2_unique_search(&uniq);
    }
}

// ============================================================================
// GEM ATTRIBUTE COLORS, KEY & WRAPPED BADGE ROWS
// ============================================================================

fn gem_attribute_colors(attr: GemAttribute, is_primary: bool) -> (Color32, Color32, Color32) {
    match (attr, is_primary) {
        (GemAttribute::Dex, true) => (
            GREEN_TXT,
            Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 38),
            Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 140),
        ),
        (GemAttribute::Dex, false) => (
            GREEN_TXT,
            Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 30),
            Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 115),
        ),
        (GemAttribute::Int, true) => (
            Color32::from_rgb(0x7D, 0xD3, 0xFC),
            Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 38),
            Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 140),
        ),
        (GemAttribute::Int, false) => (
            Color32::from_rgb(0x7D, 0xD3, 0xFC),
            Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 30),
            Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 115),
        ),
        (GemAttribute::Str, true) => (
            Color32::from_rgb(0xFC, 0xA5, 0xA5),
            Color32::from_rgba_unmultiplied(0xEF, 0x44, 0x44, 38),
            Color32::from_rgba_unmultiplied(0xEF, 0x44, 0x44, 140),
        ),
        (GemAttribute::Str, false) => (
            Color32::from_rgb(0xFC, 0xA5, 0xA5),
            Color32::from_rgba_unmultiplied(0xEF, 0x44, 0x44, 30),
            Color32::from_rgba_unmultiplied(0xEF, 0x44, 0x44, 115),
        ),
        (GemAttribute::Neutral, true) => (INK, BG_PLATE, BORDER_HI),
        (GemAttribute::Neutral, false) => (INK_SECONDARY, BG_BASE, BORDER_V04),
    }
}

struct BadgeRowItem<'a> {
    text: &'a str,
    fg: Color32,
    bg: Color32,
    border: Color32,
    is_arrow: bool,
    is_primary: bool,
}

impl<'a> BadgeRowItem<'a> {
    fn badge(text: &'a str, fg: Color32, bg: Color32, border: Color32) -> Self {
        Self {
            text,
            fg,
            bg,
            border,
            is_arrow: false,
            is_primary: false,
        }
    }

    fn arrow() -> Self {
        Self {
            text: "→",
            fg: INK_DIM,
            bg: Color32::TRANSPARENT,
            border: Color32::TRANSPARENT,
            is_arrow: true,
            is_primary: false,
        }
    }
}

fn measure_gem_pill_width(ui: &Ui, text: &str) -> f32 {
    let text_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), FontId::proportional(11.5), Color32::WHITE)
            .size()
            .x
    });
    text_w + 18.0
}

fn render_wrapped_badge_rows(ui: &mut Ui, items: &[BadgeRowItem<'_>], max_row_width: f32) {
    if items.is_empty() {
        return;
    }
    let spacing = 6.0_f32;
    let widths: Vec<f32> = items
        .iter()
        .map(|item| {
            if item.is_arrow {
                16.0
            } else {
                measure_gem_pill_width(ui, item.text)
            }
        })
        .collect();

    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut cur_w = 0.0_f32;

    for idx in 0..items.len() {
        let mut needed = widths[idx];
        if items[idx].is_arrow && idx + 1 < items.len() {
            needed += spacing + widths[idx + 1];
        }
        let next_w = if current.is_empty() {
            needed
        } else {
            cur_w + spacing + needed
        };
        if !current.is_empty() && next_w > max_row_width {
            rows.push(current);
            current = vec![idx];
            cur_w = widths[idx];
        } else {
            cur_w = if current.is_empty() {
                widths[idx]
            } else {
                cur_w + spacing + widths[idx]
            };
            current.push(idx);
        }
    }
    if !current.is_empty() {
        rows.push(current);
    }

    for row in rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for idx in row {
                let item = &items[idx];
                if item.is_arrow {
                    ui.label(RichText::new(item.text).size(12.0).color(INK_DIM));
                } else {
                    Frame::new()
                        .fill(item.bg)
                        .stroke(Stroke::new(
                            if item.is_primary { 1.2 } else { 1.0 },
                            item.border,
                        ))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(RichText::new(item.text).strong().size(11.5).color(item.fg));
                        });
                }
            }
        });
    }
}

fn truncate_label(name: &str, max_chars: usize) -> String {
    let trimmed = name.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

// ============================================================================
// ALWAYS-ON-TOP COMPACT MINI-BAR (1240x46, SOLO-FIRST)
// ============================================================================

pub fn render_compact_minibar(app: &mut CompanionApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let busy_install = app.updater.install_in_progress();

    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG_TOPBAR).inner_margin(Margin::ZERO))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            theme::paint_spectrum_bar(ui);

            Frame::new()
                .fill(BG_TOPBAR)
                .stroke(Stroke::new(1.0, BRAND))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        ui.label(RichText::new("NEM-POE2").strong().size(13.5).color(BRAND));
                        theme::tag_badge(ui, "ON TOP", GREEN, GREEN_SOFT, GREEN);

                        let zone = app
                            .session
                            .local_status
                            .friendly_zone
                            .as_deref()
                            .or(app.session.local_status.zone_id.as_deref())
                            .unwrap_or("Unknown");
                        ui.label(
                            RichText::new(format!(
                                "{zone} · Lv {}",
                                app.session.local_status.level
                            ))
                            .monospace()
                            .size(11.5)
                            .color(INK),
                        );

                        if let Some(bracket) = app.session.active_bracket().cloned() {
                            if let Some(lead) = bracket.skill_links.first() {
                                let sup = lead
                                    .support_gems
                                    .iter()
                                    .take(2)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(" + ");
                                ui.separator();
                                ui.label(
                                    RichText::new(format!("{} → {sup}", lead.primary_gem))
                                        .size(11.5)
                                        .color(PURPLE),
                                );
                            }
                            if ui.small_button("Regex").clicked() {
                                ctx.copy_text(bracket.vendor_regex.clone());
                                app.set_toast("Copied vendor regex!", false);
                            }
                        }

                        let quick_bonus_id = app
                            .session
                            .active_zone_prompt
                            .as_ref()
                            .map(|p| p.bonus_id.clone())
                            .or_else(|| {
                                BONUS_CATALOG
                                    .iter()
                                    .find(|r| !app.session.is_active_build_bonus_claimed(r.id))
                                    .map(|r| r.id.to_string())
                            });

                        if let Some(bid) = quick_bonus_id
                            && let Some(row) = bonus_by_id(&bid)
                        {
                            ui.separator();
                            ui.label(
                                RichText::new(format!("{}: {}", row.label, row.reward_summary))
                                    .monospace()
                                    .size(10.5)
                                    .color(GOLD_TXT),
                            );
                            let mut done = app.session.is_active_build_bonus_claimed(row.id);
                            if ui.checkbox(&mut done, "Done").changed() {
                                app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
                                    build_id: app.session.active_build_id.clone(),
                                    bonus_id: row.id.to_string(),
                                    claimed: done,
                                    now_ms: now_unix_ms(),
                                });
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::primary_button(ui, "Expand", !busy_install).clicked() {
                                app.set_window_mode(&ctx, WindowMode::Full);
                            }
                        });
                    });
                });
        });
}

// ============================================================================
// TOAST NOTIFICATION
// ============================================================================

pub fn render_toast(app: &mut CompanionApp, ctx: &egui::Context) {
    let Some(toast) = app.toast.clone() else {
        return;
    };
    if app.current_ui_time > toast.expires_at {
        app.toast = None;
        return;
    }
    let border = if toast.is_error { RED } else { CYAN_V04 };
    let fill = if toast.is_error {
        RED_SOFT
    } else {
        Color32::from_rgb(0x18, 0x23, 0x38)
    };
    egui::Area::new(egui::Id::unique("nem_poe2_toast"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -14.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.2, border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.label(RichText::new(&toast.text).strong().size(12.0).color(INK));
                });
        });
}

#[allow(dead_code)]
fn _unused_color_guards() {
    let _ = (BG_STAGE, Pos2::ZERO);
}

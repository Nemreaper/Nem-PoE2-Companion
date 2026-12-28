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
    BONUS_CATALOG, GearSlot, GemAttribute, NodeKind, RegexMatchMode, SessionEvent,
    base_hint_to_tokens, bonus_by_id, count_bracket_gem_attributes, gem_attribute,
    load_embedded_tree, project_step_diff, resolve_display_act, stat_phrase_to_token,
    unique_callout_to_token, validate_poe2_regex,
};

use crate::app::{AppTab, CompanionApp, ImportModalTab, now_unix_ms};
use crate::self_update::InstallCapability;
use crate::self_update_config::CURRENT_VERSION;
use crate::theme::{
    self, BG_BASE, BG_ELEVATED, BG_OBSIDIAN, BG_PLATE, BG_PLATE_HI, BG_STAGE, BG_TOPBAR, BG_VOID,
    BG_WELL, BLUE, BLUE_SOFT, BORDER, BORDER_HI, BORDER_STRONG, BORDER_V04, BRAND, BRAND_SOFT,
    BRONZE, CYAN, CYAN_SOFT, CYAN_V04, GOLD, GOLD_SOFT, GOLD_TXT, GOLD_V04, GREEN, GREEN_SOFT,
    GREEN_TXT, GREEN_V04, INK, INK_DIM, INK_MUTED, INK_SECONDARY, PURPLE, RED, RED_SOFT,
};
use crate::tree_canvas;
use crate::updater::{self, UpdateStatus};
use crate::window_mode::WindowMode;

/// Renders the full second-monitor companion window (`1280x820`).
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

            // C1: Unified Solo Top Bar.
            render_solo_topbar(app, ui, &ctx);

            // Inline Option A1 Update Drawer (anchored below topbar ONLY when open).
            render_update_drawer(app, ui, &ctx);

            // C2: 3-Tab Hero Navigation Strip + Campaign Bonuses Pill.
            render_hero_tab_strip(app, ui);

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

            // Main workspace body.
            let body_bg = Color32::from_rgb(0x07, 0x0A, 0x12);
            match app.active_tab {
                AppTab::PassiveTree => {
                    Frame::new()
                        .fill(body_bg)
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            tree_canvas::render_passive_tree_tab(app, ui);
                        });
                }
                AppTab::GearAndTrade => {
                    Frame::new()
                        .fill(body_bg)
                        .inner_margin(Margin {
                            left: 16,
                            right: 16,
                            top: 10,
                            bottom: 12,
                        })
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .id_salt("v04_gear_trade_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let content_w = (ui.available_width() - 2.0).floor().max(240.0);
                                    ui.set_max_width(content_w);
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    crate::gear_doll::render_gear_and_trade_tab(app, ui, &ctx);
                                });
                        });
                }
                AppTab::LevelingGuide => {
                    Frame::new()
                        .fill(body_bg)
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .id_salt("v04_guide_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let content_w = (ui.available_width() - 2.0).floor().max(240.0);
                                    ui.set_max_width(content_w);
                                    ui.spacing_mut().item_spacing.y = 11.0;
                                    render_leveling_guide_tab(app, ui, &ctx);
                                });
                        });
                }
            }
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

fn render_solo_topbar(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let busy_install = app.updater.install_in_progress();
    let total_w = ui.available_width();
    let compact = total_w < 1120.0;

    let builds: Vec<(String, String, Option<String>)> = app
        .session
        .builds
        .iter()
        .map(|b| (b.id.clone(), b.name.clone(), b.character_name.clone()))
        .collect();
    let active_build_name = app
        .session
        .active_build()
        .map(|b| b.name.clone())
        .unwrap_or_else(|| "No Builds Loaded".to_string());
    let active_bracket = app
        .session
        .active_build()
        .and_then(|b| b.brackets.get(app.selected_bracket_idx));
    let display_act = active_bracket
        .map(|bk| resolve_display_act(&app.session.local_status, bk).0)
        .unwrap_or(1);

    let char_name = app.session.local_status.character_name.clone().or_else(|| {
        app.session
            .active_build()
            .and_then(|b| b.character_name.clone())
    });
    let zone_label = app
        .session
        .local_status
        .friendly_zone
        .clone()
        .or_else(|| app.session.local_status.zone_id.clone());
    let level = app.session.local_status.level;

    let mut select_build_req: Option<String> = None;
    let mut open_import_req = false;
    let mut toggle_minibar_req = false;
    let mut toggle_settings_req = false;

    let topbar_resp = Frame::new()
        .fill(BG_TOPBAR)
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            let inner_w = (total_w - 32.0).floor().max(240.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(34.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = if compact { 6.0 } else { 10.0 };

                // Left: Hex Brand Mark + Brand Name + v0.4.0 + PoE 2 Live pill.
                paint_hex_brand_mark(ui);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new("NEM-POE2-").strong().size(13.5).color(INK));
                    ui.label(RichText::new("COMPANION").strong().size(13.5).color(BRAND));
                });
                ui.label(
                    RichText::new(format!("v{CURRENT_VERSION}"))
                        .monospace()
                        .size(11.0)
                        .color(INK_DIM),
                );

                // PoE 2 Live pill.
                let tailer_live = app.workers.is_tailer_running();
                let (pill_bg, pill_border, dot_col, txt_col, pill_txt) = if tailer_live {
                    (
                        Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 30),
                        Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 102),
                        GREEN_V04,
                        GREEN_TXT,
                        if compact { "Live" } else { "PoE 2 Live" },
                    )
                } else {
                    (
                        Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 26),
                        Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 96),
                        GOLD_V04,
                        GOLD_TXT,
                        if compact { "Offline" } else { "Log Offline" },
                    )
                };
                Frame::new()
                    .fill(pill_bg)
                    .stroke(Stroke::new(1.0, pill_border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (dot_r, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 3.0, dot_col);
                            ui.label(RichText::new(pill_txt).strong().size(10.5).color(txt_col));
                        });
                    });

                if !compact {
                    ui.add_space(4.0);
                }

                // Center: Unified Solo Character & Build Switcher Bar.
                Frame::new()
                    .fill(BG_BASE)
                    .stroke(Stroke::new(1.0, BORDER_V04))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(if compact { 6 } else { 10 }, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = if compact { 6.0 } else { 9.0 };
                            let combo_w = if compact { 155.0 } else { 220.0 };
                            let short_build =
                                truncate_label(&active_build_name, if compact { 20 } else { 30 });
                            let combo_resp = egui::ComboBox::from_id_salt("v04_topbar_build_combo")
                                .selected_text(
                                    RichText::new(&short_build).strong().size(12.0).color(INK),
                                )
                                .width(combo_w)
                                .show_ui(ui, |ui| {
                                    if builds.is_empty() {
                                        ui.label(
                                            RichText::new(
                                                "No builds loaded — import or restore in Settings.",
                                            )
                                            .size(11.5)
                                            .color(INK_DIM),
                                        );
                                    } else {
                                        for (id, name, ch) in &builds {
                                            let is_active = app.session.active_build_id == *id;
                                            let label = match ch {
                                                Some(c) if !c.trim().is_empty() => {
                                                    format!("{name} ({c})")
                                                }
                                                _ => name.clone(),
                                            };
                                            if ui.selectable_label(is_active, label).clicked()
                                                && !is_active
                                            {
                                                select_build_req = Some(id.clone());
                                            }
                                        }
                                    }
                                });
                            if short_build != active_build_name {
                                combo_resp.response.on_hover_text(&active_build_name);
                            }

                            // Subtle 1px vertical separator.
                            let (sep_r, _) =
                                ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep_r.center_top(), sep_r.center_bottom()],
                                Stroke::new(1.0, BORDER_V04),
                            );

                            // Live Character / Level / Act / Zone readout.
                            let char_display = char_name.as_deref().unwrap_or("Solo Exile");
                            let rest_text = match zone_label.as_deref() {
                                Some(z) if !compact => {
                                    format!(
                                        "· Lv {level} · Act {display_act} ({})",
                                        truncate_label(z, 22)
                                    )
                                }
                                _ => format!("· Lv {level} · Act {display_act}"),
                            };
                            ui.label(
                                RichText::new(truncate_label(
                                    char_display,
                                    if compact { 10 } else { 16 },
                                ))
                                .strong()
                                .size(11.5)
                                .color(CYAN_V04),
                            );
                            ui.label(RichText::new(rest_text).size(11.5).color(INK_MUTED));

                            // Compact + Import button.
                            let imp_btn = egui::Button::new(
                                RichText::new("+ Import")
                                    .strong()
                                    .size(11.0)
                                    .color(INK_MUTED),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, BORDER_HI))
                            .corner_radius(CornerRadius::same(5))
                            .min_size(vec2(0.0, 22.0));
                            if ui
                                .add_enabled(!busy_install, imp_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(
                                    "Import GGG .build JSON, PoB2 Share Code, or Edit Bracket",
                                )
                                .clicked()
                            {
                                open_import_req = true;
                            }
                        });
                    });

                // Right: Optional Update Pill + Pin Mini-Bar + Settings Gear Icon.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    if render_gear_icon_button(ui, app.settings_popover_open).clicked() {
                        toggle_settings_req = true;
                    }

                    let pin_btn = egui::Button::new(
                        RichText::new(if compact { "Mini-Bar" } else { "Pin Mini-Bar" })
                            .strong()
                            .size(11.5)
                            .color(INK_MUTED),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.0, BORDER_HI))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(0.0, 30.0));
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
    if toggle_minibar_req {
        app.toggle_window_mode(ctx);
    }
    if toggle_settings_req {
        if app.settings_popover_open {
            app.close_settings_popover();
        } else {
            app.settings_popover_open = true;
            app.bonus_drawer_open = false;
        }
    }
}

// ============================================================================
// C2: 3-TAB HERO NAVIGATION STRIP + CAMPAIGN BONUSES PILL
// ============================================================================

fn render_hero_tab_strip(app: &mut CompanionApp, ui: &mut Ui) {
    let total_bonuses = BONUS_CATALOG.len();
    let done_bonuses = app.session.active_build_claimed_bonus_count();

    let tab_resp = Frame::new()
        .fill(BG_BASE)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            let inner_w = (ui.available_width()).floor().max(240.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(28.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                for (tab, num, title) in [
                    (AppTab::LevelingGuide, "1", "Leveling Guide"),
                    (AppTab::PassiveTree, "2", "Passive Tree"),
                    (AppTab::GearAndTrade, "3", "Gear & Trade"),
                ] {
                    if render_hero_tab_button(ui, num, title, app.active_tab == tab) {
                        app.active_tab = tab;
                        if tab == AppTab::PassiveTree {
                            app.tree_needs_fit = true;
                        }
                    }
                }

                // Right-aligned Campaign Bonuses X/16 gold pill -> C7 slide-over drawer.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pill_bg = if app.bonus_drawer_open {
                        Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 50)
                    } else {
                        Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 26)
                    };
                    let pill_border = Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 118);
                    let btn = egui::Button::new(
                        RichText::new(format!(
                            "★  Campaign Bonuses  {done_bonuses}/{total_bonuses}"
                        ))
                        .strong()
                        .size(11.5)
                        .color(GOLD_TXT),
                    )
                    .fill(pill_bg)
                    .stroke(Stroke::new(1.0, pill_border))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(0.0, 26.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Open Campaign Permanent Bonuses (Acts 1–6) drawer")
                        .clicked()
                    {
                        app.bonus_drawer_open = !app.bonus_drawer_open;
                        if app.bonus_drawer_open {
                            app.close_settings_popover();
                        }
                    }
                });
            });
        });
    let ts_rect = tab_resp.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(ts_rect.left(), ts_rect.bottom() - 1.0),
            pos2(ts_rect.right(), ts_rect.bottom()),
        ),
        0.0,
        BORDER_V04,
    );
}

fn render_hero_tab_button(ui: &mut Ui, num: &str, label: &str, active: bool) -> bool {
    let text_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label.to_string(),
            FontId::proportional(12.5),
            if active { INK } else { INK_MUTED },
        )
    });
    let total_w = 14.0 + 18.0 + 8.0 + text_galley.size().x + 14.0;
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

    // Numbered square badge [1]/[2]/[3].
    let badge_rect = Rect::from_min_size(
        pos2(rect.min.x + 12.0, rect.center().y - 9.0),
        vec2(18.0, 18.0),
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
        FontId::monospace(10.5),
        if active { BG_TOPBAR } else { INK_MUTED },
    );

    painter.text(
        pos2(badge_rect.max.x + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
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
// C3: TAB 1 — LEVELING GUIDE (1:1 TO V04-Tab1-Leveling-Guide-1280x820.png)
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

    // Active zone-entry permanent bonus prompt banner (dismissing persists per-build;
    // claiming Done immediately clears this banner).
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
    let live_bracket_idx = active_build
        .bracket_index_for_level(app.session.local_status.level)
        .unwrap_or(0);
    app.selected_bracket_idx = active_build.clamp_bracket_index(app.selected_bracket_idx);

    let avail_w = ui.available_width().floor().max(240.0);

    // 1. Single-Row Continuous Level Bracket Strip (exact v0.4.0 layout, zero overflow at 960 & 1280).
    if !active_build.brackets.is_empty() {
        let count = active_build.brackets.len();
        let gap = if count > 7 { 6.0 } else { 8.0 };
        let card_w = ((avail_w - gap * (count.saturating_sub(1) as f32)) / (count as f32))
            .floor()
            .max(68.0);
        let tight = card_w < 104.0;
        let mut clicked_bracket: Option<usize> = None;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, bk) in active_build.brackets.iter().enumerate() {
                let selected = idx == app.selected_bracket_idx;
                let is_live = idx == live_bracket_idx;

                let (rect, resp) = ui.allocate_exact_size(vec2(card_w, 48.0), Sense::click());
                let hovered = resp.hovered();
                let painter = ui.painter();

                let fill = if selected {
                    Color32::from_rgb(0x16, 0x13, 0x16)
                } else if hovered {
                    BG_PLATE
                } else {
                    BG_BASE
                };
                let border = if selected {
                    BRAND
                } else if hovered {
                    BORDER_HI
                } else {
                    BORDER_V04
                };
                painter.rect_filled(rect, CornerRadius::same(7), fill);
                if selected {
                    let top_glow = Rect::from_min_size(rect.min, vec2(rect.width(), 22.0));
                    painter.rect_filled(
                        top_glow,
                        CornerRadius {
                            nw: 7,
                            ne: 7,
                            sw: 0,
                            se: 0,
                        },
                        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 32),
                    );
                }
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(7),
                    Stroke::new(if selected { 1.3 } else { 1.0 }, border),
                    StrokeKind::Inside,
                );

                let pad_x = if tight { 6.0 } else { 10.0 };
                let inner = rect.shrink2(vec2(pad_x, 6.0));
                let clip_p = painter.with_clip_rect(rect.intersect(ui.clip_rect()));

                let lv_text = format!("Lv {}–{}", bk.min_level, bk.max_level);
                clip_p.text(
                    pos2(inner.left(), inner.top() + 8.0),
                    Align2::LEFT_CENTER,
                    &lv_text,
                    FontId::proportional(if tight { 10.5 } else { 12.0 }),
                    INK,
                );

                if is_live {
                    let badge_w = if tight { 26.0 } else { 30.0 };
                    let badge_r = Rect::from_min_size(
                        pos2(inner.right() - badge_w, inner.top() + 1.0),
                        vec2(badge_w, 14.0),
                    );
                    clip_p.rect_filled(
                        badge_r,
                        CornerRadius::same(3),
                        Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 52),
                    );
                    clip_p.text(
                        badge_r.center(),
                        Align2::CENTER_CENTER,
                        "LIVE",
                        FontId::monospace(8.5),
                        GREEN_TXT,
                    );
                } else {
                    let act_short = compact_act_label(&bk.act_hint, tight);
                    clip_p.text(
                        pos2(inner.right(), inner.top() + 8.0),
                        Align2::RIGHT_CENTER,
                        &act_short,
                        FontId::proportional(if tight { 9.5 } else { 10.5 }),
                        INK_MUTED,
                    );
                }

                // Bottom subtitle: lead skills summary truncated to card width.
                let sub = bracket_lead_subtitle(bk);
                let max_chars = ((inner.width() / 5.6).floor() as usize).clamp(8, 28);
                clip_p.text(
                    pos2(inner.left(), inner.bottom() - 6.0),
                    Align2::LEFT_CENTER,
                    truncate_label(&sub, max_chars),
                    FontId::proportional(if tight { 9.5 } else { 10.5 }),
                    INK_MUTED,
                );

                let tip = format!("{} ({}) — {sub}", lv_text, bk.act_hint);
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tip)
                    .clicked()
                {
                    clicked_bracket = Some(idx);
                }
            }
        });

        if let Some(idx) = clicked_bracket {
            app.select_bracket_and_sync_step(idx);
        }
    }

    let Some(bracket) = active_build.brackets.get(app.selected_bracket_idx).cloned() else {
        return;
    };

    // 2. Main 2-Column Split (1.32fr Left : 0.68fr Right at >= 1040px; stacked below 1040px).
    let wide = avail_w >= 1040.0;
    if wide {
        let gap = 14.0;
        let left_w = ((avail_w - gap) * 0.66).floor();
        let right_w = (avail_w - gap - left_w).floor().max(260.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                vec2(left_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_w);
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 11.0;
                    render_skills_card(ui, left_w, &bracket);
                    render_plain_english_gear_card(app, ui, left_w, &bracket);
                },
            );
            ui.allocate_ui_with_layout(
                vec2(right_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    ui.set_max_width(right_w);
                    ui.spacing_mut().item_spacing.y = 11.0;
                    render_next_passive_point_card(app, ui, right_w, &active_build, &bracket);
                    render_act_bonuses_card(app, ui, right_w, &bracket);
                    render_town_vendor_search_card(app, ui, ctx, right_w, &bracket);
                },
            );
        });
    } else {
        render_next_passive_point_card(app, ui, avail_w, &active_build, &bracket);
        render_skills_card(ui, avail_w, &bracket);
        render_plain_english_gear_card(app, ui, avail_w, &bracket);
        render_act_bonuses_card(app, ui, avail_w, &bracket);
        render_town_vendor_search_card(app, ui, ctx, avail_w, &bracket);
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

fn bracket_lead_subtitle(bk: &nem_poe2_core::LevelBracket) -> String {
    let mut parts: Vec<&str> = bk
        .skill_links
        .iter()
        .take(2)
        .map(|s| s.primary_gem.as_str())
        .collect();
    if parts.is_empty() {
        parts.push(bk.act_hint.as_str());
    }
    parts.join(" · ")
}

fn guide_card_frame() -> Frame {
    Frame::new()
        .fill(BG_BASE)
        .stroke(Stroke::new(1.0, BORDER_V04))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(14, 12))
}

fn render_skills_card(ui: &mut Ui, col_w: f32, bracket: &nem_poe2_core::LevelBracket) {
    let gem_counts = count_bracket_gem_attributes(bracket);
    let act_tag = compact_act_label(&bracket.act_hint, false);

    guide_card_frame().show(ui, |ui| {
        let inner_w = (col_w - 30.0).max(200.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 4.5;

        // Card Header: SKILL GEMS & SUPPORTS + Dex/Int/Str color key + count pill + Spirit.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(format!(
                    "SKILL GEMS & SUPPORTS (LV {}–{} · {})",
                    bracket.min_level,
                    bracket.max_level,
                    act_tag.to_uppercase()
                ))
                .strong()
                .size(11.0)
                .color(BRAND),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // Spirit summary in cyan.
                let spirit_names: Vec<String> = if !bracket.spirit_gem_entries.is_empty() {
                    bracket
                        .spirit_gem_entries
                        .iter()
                        .take(3)
                        .map(|e| match e.spirit_cost {
                            Some(c) => format!("{} ({c})", e.name),
                            None => e.name.clone(),
                        })
                        .collect()
                } else {
                    bracket.spirit_gems.iter().take(3).cloned().collect()
                };
                if !spirit_names.is_empty() {
                    let spirit_str = truncate_label(&spirit_names.join(" · "), 36);
                    ui.label(
                        RichText::new(spirit_str)
                            .strong()
                            .size(11.0)
                            .color(CYAN_V04),
                    );
                    ui.label(RichText::new("Spirit:").size(11.0).color(INK_MUTED));
                    ui.label(RichText::new("|").size(11.0).color(BORDER_HI));
                }

                // Attribute count pill + Dex / Int / Str color key.
                render_gem_attribute_key_and_counts(ui, gem_counts);
            });
        });

        // Sub-header row: ACTIVE SKILL -> SOCKETED SUPPORT GEMS | ROLE
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new("ACTIVE SKILL  →  SOCKETED SUPPORT GEMS")
                    .strong()
                    .size(9.5)
                    .color(INK_DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("ROLE").strong().size(9.5).color(INK_DIM));
            });
        });

        // Skill rows.
        for (idx, link) in bracket.skill_links.iter().enumerate() {
            let role_text = link
                .change_tag
                .as_deref()
                .or(link.note.as_deref())
                .map(|s| truncate_label(s, 22).to_uppercase())
                .unwrap_or_else(|| {
                    match idx {
                        0 => "PRIMARY",
                        1 => "SINGLE TARGET",
                        2 => "UTILITY",
                        _ => "SUPPORT",
                    }
                    .to_string()
                });

            Frame::new()
                .fill(BG_WELL)
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x1C, 0x26, 0x3B)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    let row_w = (inner_w - 22.0).max(160.0);
                    ui.set_width(row_w);
                    ui.set_max_width(row_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let gems_w = (row_w - 115.0).max(140.0);
                        ui.allocate_ui_with_layout(
                            vec2(gems_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                let mut items: Vec<BadgeRowItem<'_>> =
                                    Vec::with_capacity(link.support_gems.len() + 2);
                                let (p_fg, p_bg, p_border) =
                                    gem_attribute_colors(gem_attribute(&link.primary_gem), true);
                                items.push(BadgeRowItem::badge_primary(
                                    &link.primary_gem,
                                    p_fg,
                                    p_bg,
                                    p_border,
                                ));
                                if !link.support_gems.is_empty() {
                                    items.push(BadgeRowItem::arrow());
                                    for sup in &link.support_gems {
                                        let (s_fg, s_bg, s_border) =
                                            gem_attribute_colors(gem_attribute(sup), false);
                                        items.push(BadgeRowItem::badge(sup, s_fg, s_bg, s_border));
                                    }
                                }
                                render_wrapped_badge_rows(ui, &items, gems_w);
                            },
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(role_text).strong().size(10.0).color(INK_DIM));
                        });
                    });
                });
        }

        // If any Spirit gem has linked supports, render compact Spirit support rows cleanly.
        let spirit_with_supports: Vec<&nem_poe2_core::SpiritGemEntry> = bracket
            .spirit_gem_entries
            .iter()
            .filter(|e| !e.support_gems.is_empty())
            .collect();
        for entry in spirit_with_supports {
            Frame::new()
                .fill(BG_WELL)
                .stroke(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 70),
                ))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    let row_w = (inner_w - 22.0).max(160.0);
                    ui.set_width(row_w);
                    ui.set_max_width(row_w);
                    ui.horizontal(|ui| {
                        let gems_w = (row_w - 92.0).max(140.0);
                        ui.allocate_ui_with_layout(
                            vec2(gems_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                let name_lbl = match entry.spirit_cost {
                                    Some(c) => format!("{} ({c})", entry.name),
                                    None => entry.name.clone(),
                                };
                                let mut items: Vec<BadgeRowItem<'_>> =
                                    Vec::with_capacity(entry.support_gems.len() + 2);
                                let (fg, bg, brd) =
                                    gem_attribute_colors(gem_attribute(&entry.name), true);
                                items.push(BadgeRowItem::badge_primary(&name_lbl, fg, bg, brd));
                                items.push(BadgeRowItem::arrow());
                                for sup in &entry.support_gems {
                                    let (s_fg, s_bg, s_brd) =
                                        gem_attribute_colors(gem_attribute(sup), false);
                                    items.push(BadgeRowItem::badge(sup, s_fg, s_bg, s_brd));
                                }
                                render_wrapped_badge_rows(ui, &items, gems_w);
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new("SPIRIT").strong().size(10.0).color(CYAN_V04));
                        });
                    });
                });
        }
    });
}

fn render_plain_english_gear_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    col_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
) {
    let mut jump_to_slot: Option<GearSlot> = None;

    guide_card_frame().show(ui, |ui| {
        let inner_w = (col_w - 30.0).max(200.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 8.0;

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("WHAT STATS TO LOOK FOR (PLAIN ENGLISH)")
                    .strong()
                    .size(11.0)
                    .color(BRAND),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Click any slot to open it on Gear & Trade →")
                        .size(11.0)
                        .color(INK_MUTED),
                );
            });
        });

        if bracket.gear_priorities.is_empty() {
            Frame::new()
                .fill(BG_WELL)
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x1C, 0x26, 0x3B)))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width((inner_w - 24.0).max(160.0));
                    let bases = if bracket.weapon_bases.is_empty() {
                        "Any level-appropriate upgrade".to_string()
                    } else {
                        bracket.weapon_bases.join(", ")
                    };
                    let stats = if bracket.gear_stats.is_empty() {
                        "Maximum Life, Elemental Resistances, Movement Speed".to_string()
                    } else {
                        bracket.gear_stats.join(" · ")
                    };
                    ui.label(
                        RichText::new(format!("Bases: {bases}"))
                            .size(12.0)
                            .color(INK),
                    );
                    ui.label(
                        RichText::new(format!("Stats: {stats}"))
                            .size(11.5)
                            .color(INK_MUTED),
                    );
                });
            return;
        }

        let num_cols = if inner_w >= 640.0 { 3 } else { 2 };
        let gap = 8.0;
        let tile_w = ((inner_w - gap * ((num_cols - 1) as f32)) / (num_cols as f32))
            .floor()
            .max(120.0);

        for row_chunk in bracket.gear_priorities.chunks(num_cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for gp in row_chunk {
                    let (tile_rect, resp) =
                        ui.allocate_exact_size(vec2(tile_w, 100.0), Sense::click());
                    let hovered = resp.hovered();
                    let painter = ui.painter();

                    painter.rect_filled(
                        tile_rect,
                        CornerRadius::same(7),
                        if hovered {
                            Color32::from_rgb(0x10, 0x18, 0x29)
                        } else {
                            BG_WELL
                        },
                    );
                    painter.rect_stroke(
                        tile_rect,
                        CornerRadius::same(7),
                        Stroke::new(
                            1.0,
                            if hovered {
                                CYAN_V04
                            } else {
                                Color32::from_rgb(0x1C, 0x26, 0x3B)
                            },
                        ),
                        StrokeKind::Inside,
                    );

                    let clip_p = painter.with_clip_rect(tile_rect.intersect(ui.clip_rect()));
                    let inner = tile_rect.shrink2(vec2(10.0, 8.0));

                    // Tile header: SLOT NAME (left) + Recommended Base (cyan right).
                    let slot_title = gp.slot.display_name().to_uppercase();
                    clip_p.text(
                        pos2(inner.left(), inner.top() + 6.0),
                        Align2::LEFT_CENTER,
                        &slot_title,
                        FontId::proportional(11.0),
                        INK,
                    );
                    if let Some(base) = gp.recommended_base.as_deref() {
                        let base_max = ((inner.width() * 0.56 / 5.8).floor() as usize).clamp(8, 22);
                        clip_p.text(
                            pos2(inner.right(), inner.top() + 6.0),
                            Align2::RIGHT_CENTER,
                            truncate_label(base, base_max),
                            FontId::proportional(10.5),
                            CYAN_V04,
                        );
                    }

                    // Divider line under tile header.
                    let div_y = inner.top() + 17.0;
                    clip_p.line_segment(
                        [pos2(inner.left(), div_y), pos2(inner.right(), div_y)],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 16)),
                    );

                    // Top 3 ranked plain-English stats (#1 orange+white, #2 cyan, #3 dim).
                    let stat_max = (((inner.width() - 22.0) / 6.0).floor() as usize).clamp(14, 34);
                    for (rank_idx, stat) in gp.ranked_stats.iter().take(3).enumerate() {
                        let y = div_y + 13.0 + (rank_idx as f32) * 19.0;
                        let (r_col, t_col) = match rank_idx {
                            0 => (BRAND, INK),
                            1 => (CYAN_V04, INK_MUTED),
                            _ => (INK_DIM, INK_MUTED),
                        };
                        clip_p.text(
                            pos2(inner.left(), y),
                            Align2::LEFT_CENTER,
                            format!("#{}", rank_idx + 1),
                            FontId::monospace(10.0),
                            r_col,
                        );
                        let display_stat = nem_poe2_core::humanize_stat_priority_label(stat);
                        clip_p.text(
                            pos2(inner.left() + 21.0, y),
                            Align2::LEFT_CENTER,
                            truncate_label(&display_stat, stat_max),
                            FontId::proportional(11.5),
                            t_col,
                        );
                    }

                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("Open {} on Gear & Trade", gp.slot.display_name()))
                        .clicked()
                    {
                        jump_to_slot = Some(gp.slot);
                    }
                }
            });
        }
    });

    if let Some(slot) = jump_to_slot {
        app.open_slot_on_gear_and_trade(slot);
    }
}

fn render_next_passive_point_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    col_w: f32,
    active_build: &nem_poe2_core::BuildPack,
    bracket: &nem_poe2_core::LevelBracket,
) {
    let (display_act, _) = resolve_display_act(&app.session.local_status, bracket);
    let mut headline = "Review Passive Tree".to_string();
    let mut next_notable: Option<String> = None;
    let mut taken_count = 0usize;
    let mut total_count = bracket.passive_node_ids.len();
    let mut remaining_in_bracket = 0usize;

    if let Ok(graph) = load_embedded_tree() {
        let effective = app.session.effective_allocated_passives(&active_build.id);
        let step_idx = app.selected_tree_step_idx.min(
            if !active_build.tree_steps.is_empty() {
                active_build.tree_steps.len()
            } else {
                active_build.brackets.len()
            }
            .saturating_sub(1),
        );
        let diff = project_step_diff(graph, active_build, step_idx, &effective);
        total_count = diff.total_allocated_count;
        taken_count = diff
            .ordered_new_nodes
            .iter()
            .filter(|n| n.is_live_allocated)
            .count()
            + diff
                .previous_nodes
                .iter()
                .filter(|n| n.is_live_allocated)
                .count();
        remaining_in_bracket = diff
            .ordered_new_nodes
            .iter()
            .filter(|n| !n.is_live_allocated)
            .count();

        if let Some(next_node) = diff.next_frontier_nodes.first() {
            headline = if next_node.order > 0 {
                format!("Step {} · {}", next_node.order, next_node.name)
            } else {
                next_node.name.clone()
            };
        } else if let Some(first_unalloc) =
            diff.ordered_new_nodes.iter().find(|n| !n.is_live_allocated)
        {
            headline = if first_unalloc.order > 0 {
                format!("Step {} · {}", first_unalloc.order, first_unalloc.name)
            } else {
                first_unalloc.name.clone()
            };
        } else {
            headline = "Bracket Passives Complete!".to_string();
        }

        next_notable = diff
            .ordered_new_nodes
            .iter()
            .find(|n| {
                !n.is_live_allocated && matches!(n.kind, NodeKind::Notable | NodeKind::Keystone)
            })
            .map(|n| n.name.clone());
    } else if let Some(ms) = bracket.passive_priority.iter().find(|m| !m.allocated) {
        headline = ms.label.clone();
    }

    let mut open_tree_req = false;

    Frame::new()
        .fill(Color32::from_rgb(0x0C, 0x18, 0x26))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 128),
        ))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            let inner_w = (col_w - 30.0).max(200.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("NEXT PASSIVE POINT (ACT {display_act})"))
                        .strong()
                        .size(11.0)
                        .color(CYAN_V04),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{taken_count} / {total_count} Taken"))
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(GREEN_TXT),
                    );
                });
            });

            ui.label(
                RichText::new(truncate_label(&headline, 38))
                    .strong()
                    .size(14.5)
                    .color(INK),
            );

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(notable) = &next_notable {
                    ui.label(RichText::new("Heading toward").size(11.5).color(INK_MUTED));
                    ui.label(
                        RichText::new(format!("{notable} (Notable)"))
                            .strong()
                            .size(11.5)
                            .color(Color32::from_rgb(0xFD, 0xBA, 0x74)),
                    );
                    ui.label(
                        RichText::new(format!("· {remaining_in_bracket} points left in bracket"))
                            .size(11.5)
                            .color(INK_MUTED),
                    );
                } else {
                    ui.label(
                        RichText::new(format!("{remaining_in_bracket} points left in bracket"))
                            .size(11.5)
                            .color(INK_MUTED),
                    );
                }
            });

            ui.add_space(2.0);
            let btn = egui::Button::new(
                RichText::new("Open Passive Tree  →")
                    .strong()
                    .size(12.0)
                    .color(Color32::from_rgb(0x7D, 0xE6, 0xFC)),
            )
            .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
            .stroke(Stroke::new(1.0, CYAN_V04))
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(inner_w, 30.0));
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                open_tree_req = true;
            }
        });

    if open_tree_req {
        tree_canvas::jump_to_passive_tree_tab(app);
    }
}

fn render_act_bonuses_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    col_w: f32,
    bracket: &nem_poe2_core::LevelBracket,
) {
    let (display_act, act_source) = resolve_display_act(&app.session.local_status, bracket);
    let total_bonuses = BONUS_CATALOG.len();
    let done_bonuses = app.session.active_build_claimed_bonus_count();
    let mut open_drawer_req = false;
    let mut toggle_req: Option<(String, bool)> = None;

    guide_card_frame().show(ui, |ui| {
        let inner_w = (col_w - 30.0).max(200.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 4.5;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new(format!("ACT {display_act} PERMANENT BONUSES"))
                    .strong()
                    .size(11.0)
                    .color(BRAND),
            );
            let (src_lbl, src_fg, src_bg, src_brd) = match act_source {
                nem_poe2_core::ActSource::LiveZone => (
                    "Live Zone",
                    GREEN_TXT,
                    Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 28),
                    Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 100),
                ),
                nem_poe2_core::ActSource::BracketFallback => {
                    ("Guide Fallback", INK_DIM, BG_WELL, BORDER_HI)
                }
            };
            theme::tag_badge(ui, src_lbl, src_fg, src_bg, src_brd);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let all_btn = egui::Button::new(
                    RichText::new(format!("All 6 Acts ({done_bonuses}/{total_bonuses}) →"))
                        .strong()
                        .size(10.5)
                        .color(INK_MUTED),
                )
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0, BORDER_HI))
                .corner_radius(CornerRadius::same(5))
                .min_size(vec2(0.0, 22.0));
                if ui
                    .add(all_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    open_drawer_req = true;
                }
            });
        });

        for row in BONUS_CATALOG.iter().filter(|r| r.act == display_act) {
            let done = app.session.is_active_build_bonus_claimed(row.id);
            Frame::new()
                .fill(BG_WELL)
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x1C, 0x26, 0x3B)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    let row_w = (inner_w - 22.0).max(160.0);
                    ui.set_width(row_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mut checked = done;
                        if ui.checkbox(&mut checked, "").changed() {
                            toggle_req = Some((row.id.to_string(), checked));
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(
                                RichText::new(row.reward_summary)
                                    .strong()
                                    .size(12.0)
                                    .color(if done { INK_MUTED } else { INK }),
                            );
                            ui.label(RichText::new(row.label).size(10.5).color(INK_MUTED));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if row.requires_right_click {
                                Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 30))
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("Right-click in game")
                                                .strong()
                                                .size(10.0)
                                                .color(GOLD_TXT),
                                        );
                                    });
                            } else {
                                ui.label(
                                    RichText::new("Automatic")
                                        .size(10.5)
                                        .color(Color32::from_rgb(0x90, 0xA4, 0xC2)),
                                );
                            }
                        });
                    });
                });
        }
    });

    if let Some((bonus_id, claimed)) = toggle_req {
        app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
            build_id: app.session.active_build_id.clone(),
            bonus_id,
            claimed,
            now_ms: now_unix_ms(),
        });
    }
    if open_drawer_req {
        app.bonus_drawer_open = true;
        app.close_settings_popover();
    }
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
        let inner_w = (col_w - 30.0).max(200.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 4.5;

        ui.horizontal(|ui| {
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
                ui.label(
                    RichText::new("Paste into vendor search bar")
                        .size(10.5)
                        .color(INK_MUTED),
                );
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

fn render_gem_attribute_key_and_counts(ui: &mut Ui, counts: nem_poe2_core::GemAttributeCounts) {
    let mut job = egui::text::LayoutJob::default();
    let f = FontId::proportional(11.0);
    job.append(
        &format!("● Dex ({})", counts.dex_count),
        0.0,
        egui::TextFormat {
            font_id: f.clone(),
            color: GREEN_TXT,
            ..Default::default()
        },
    );
    job.append(
        " · ",
        0.0,
        egui::TextFormat {
            font_id: f.clone(),
            color: INK_DIM,
            ..Default::default()
        },
    );
    job.append(
        &format!("● Int ({})", counts.int_count),
        0.0,
        egui::TextFormat {
            font_id: f.clone(),
            color: Color32::from_rgb(0x7D, 0xD3, 0xFC),
            ..Default::default()
        },
    );
    job.append(
        " · ",
        0.0,
        egui::TextFormat {
            font_id: f.clone(),
            color: INK_DIM,
            ..Default::default()
        },
    );
    job.append(
        &format!("● Str ({})", counts.str_count),
        0.0,
        egui::TextFormat {
            font_id: f,
            color: Color32::from_rgb(0xFC, 0xA5, 0xA5),
            ..Default::default()
        },
    );
    ui.label(job);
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

    fn badge_primary(text: &'a str, fg: Color32, bg: Color32, border: Color32) -> Self {
        Self {
            text,
            fg,
            bg,
            border,
            is_arrow: false,
            is_primary: true,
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

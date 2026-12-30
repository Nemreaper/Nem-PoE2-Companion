//! Round 4 Nem-Obsidian Orange desktop shell for `Nem PoE2 Companion`:
//! - `52px` Top Header with `28×28` C2 Forged Skill Gem PNG + `16px Bold` `Nem PoE2`,
//!   recessed `#0F0F0F` Build Switcher, `⋯` Loadout Actions Menu, `+ Import`, recessed
//!   `#090909` 3-Tab pill container (`Ctrl+1..3`), and quiet `Mini-Bar` + Settings gear
//!   (ZERO 5-color rainbow bar)
//! - Tab 1 (`Leveling Guide`): 40/60 equal-height `#161616` panels with `52px` headers,
//!   3-part `GEM FLOOR (NOW -> NEXT)` strip, neutral `#282828` support chips with `6px`
//!   STR/DEX/INT dots + `2px` vertical nesting rail, pinned bottom Vendor Regex + Act Tip,
//!   squared `6px` slot filters, left-ruled `#E09548` Base/Implicit callouts, equal-brightness
//!   `14px` `#1`–`#6` Gear Priority Ladders, and pinned overflow cue footer
//! - Always-on-Top Compact Mini-Bar (`1240x46`) & Nem-Obsidian Toast notification

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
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
    self, ATTR_DEX, ATTR_INT, ATTR_STR, BG_BASE, BG_CHIP, BG_ELEVATED, BG_INPUT, BG_OBSIDIAN,
    BG_PANEL_HEADER, BG_PLATE, BG_PLATE_HI, BG_STAGE, BG_SURFACE, BG_TOPBAR, BG_VOID, BG_WELL,
    BLUE, BLUE_SOFT, BORDER, BORDER_HI, BORDER_STRONG, BORDER_SUBTLE, BRAND, BRAND_SOFT,
    BRAND_TEXT_LIGHT, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GOLD_TXT, GREEN, GREEN_SOFT,
    GREEN_TXT, INK, INK_BODY, INK_DIM, INK_MUTED, INK_ON_BRAND, INK_SECONDARY, PURPLE, RED,
    RED_SOFT, body, display, mono, monob, semi,
};
use crate::tree_canvas;
use crate::updater::{self, UpdateStatus};
use crate::window_mode::WindowMode;

/// Canonical Nem Desktop Suite top-bar height (`52px`).
pub const TOPBAR_HEIGHT: f32 = 52.0;

/// Renders the full second-monitor companion window (`960x600` to `1920x1080`).
pub fn render_full_shell(app: &mut CompanionApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    app.handle_gear_paste_event(&ctx);

    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG_BASE).inner_margin(Margin::ZERO))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // Canonical 52px Top Bar (zero 5-color rainbow bar).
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
                            ui.label(RichText::new(notice).font(body(12.0)).color(GOLD_TXT));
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

            // Flush Left Command Rail + Padded Right Active Tab Workbench on `#0D0D0D` canvas.
            let outer_w = ui.available_width().floor().max(300.0);
            let outer_h = ui.available_height().floor().max(320.0);
            let rail_w =
                crate::left_rail::compute_left_rail_width(outer_w, app.left_rail_collapsed);
            let right_outer_w = (outer_w - rail_w).floor().max(240.0);
            let pad = if outer_w >= 1120.0 { 12.0_f32 } else { 8.0_f32 };

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Persistent Left Command Rail (flush `#111111`).
                ui.allocate_ui_with_layout(
                    vec2(rail_w, outer_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        crate::left_rail::render_left_command_rail(app, ui, rail_w, outer_h);
                    },
                );

                // Right Active Tab Workbench (`#0D0D0D` canvas with 12px outer padding).
                ui.allocate_ui_with_layout(
                    vec2(right_outer_w, outer_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_size(vec2(right_outer_w, outer_h));
                        ui.set_max_size(vec2(right_outer_w, outer_h));
                        Frame::new()
                            .fill(BG_BASE)
                            .inner_margin(Margin::same(pad as i8))
                            .show(ui, |ui| {
                                let work_w = (right_outer_w - pad * 2.0).floor().max(220.0);
                                let work_h = (outer_h - pad * 2.0).floor().max(280.0);
                                ui.set_min_size(vec2(work_w, work_h));
                                ui.set_max_size(vec2(work_w, work_h));
                                ui.spacing_mut().item_spacing.y = 0.0;

                                match app.active_tab {
                                    AppTab::PassiveTree => {
                                        tree_canvas::render_passive_tree_tab(app, ui);
                                    }
                                    AppTab::GearAndTrade => {
                                        crate::gear_doll::render_gear_and_trade_tab(
                                            app, ui, &ctx, work_w, work_h,
                                        );
                                    }
                                    AppTab::LevelingGuide => {
                                        render_leveling_guide_tab(app, ui, &ctx, work_w, work_h);
                                    }
                                }
                            });
                    },
                );
            });
        });
}

// ============================================================================
// TOP HEADER (`52px` NEM DESKTOP SUITE STANDARD)
// ============================================================================

fn paint_brand_icon(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    if app.brand_icon_tex.is_none() {
        app.brand_icon_tex = theme::load_brand_icon_texture(ctx);
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
    if let Some(tex) = &app.brand_icon_tex {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter().rect_filled(rect, CornerRadius::same(6), BRAND);
    }
    resp.on_hover_text(format!("Nem PoE2 Companion v{CURRENT_VERSION}"));
}

fn render_gear_icon_button(ui: &mut Ui, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();

    let fill = if active {
        BRAND_SOFT
    } else if hovered {
        BG_ELEVATED
    } else {
        Color32::TRANSPARENT
    };
    let border = if active {
        BRAND
    } else if hovered {
        BORDER_STRONG
    } else {
        BORDER
    };
    let icon_col = if active || hovered { INK } else { INK_MUTED };

    painter.rect_filled(rect, CornerRadius::same(6), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    // Crisp vector 8-tooth gear centered inside 34x34 button.
    let c = rect.center();
    let r_outer = 8.0;
    let r_ring = 5.6;
    let r_inner = 2.5;
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        let p0 = pos2(c.x + r_ring * ang.cos(), c.y + r_ring * ang.sin());
        let p1 = pos2(c.x + r_outer * ang.cos(), c.y + r_outer * ang.sin());
        painter.line_segment([p0, p1], Stroke::new(2.0, icon_col));
    }
    painter.circle_stroke(c, r_ring, Stroke::new(1.7, icon_col));
    painter.circle_stroke(c, r_inner, Stroke::new(1.5, icon_col));

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Settings")
}

fn render_v05_merged_topbar(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let busy_install = app.updater.install_in_progress();
    let total_w = ui.available_width().floor().max(320.0);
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

    let (bar_rect, _) = ui.allocate_exact_size(vec2(total_w, TOPBAR_HEIGHT), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(bar_rect, 0.0, BG_TOPBAR);
    // Subtle top specular hairline + bottom 1px `#2D2D2D` border (filled rects so stroke caps never overshoot viewport).
    painter.rect_filled(
        Rect::from_min_max(
            pos2(bar_rect.left(), bar_rect.top()),
            pos2(bar_rect.right(), bar_rect.top() + 1.0),
        ),
        0.0,
        Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 10),
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(bar_rect.left(), bar_rect.bottom() - 1.0),
            pos2(bar_rect.right(), bar_rect.bottom()),
        ),
        0.0,
        BORDER,
    );

    let pad_x = if compact { 10.0 } else { 14.0 };
    let inner_rect = Rect::from_min_max(
        pos2(bar_rect.left() + pad_x, bar_rect.top()),
        pos2(bar_rect.right() - pad_x, bar_rect.bottom()),
    );

    ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
        ui.set_clip_rect(bar_rect.intersect(ui.clip_rect()));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = if compact { 6.0 } else { 8.0 };

            // TOP-LEFT: 28×28 C2 Forged Skill Gem PNG + 16px Bold `Nem PoE2`.
            paint_brand_icon(app, ui, ctx);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Nem ").font(display(16.0)).color(INK));
                ui.label(RichText::new("PoE2").font(display(16.0)).color(BRAND));
            })
            .response
            .on_hover_text(format!("Nem PoE2 Companion v{CURRENT_VERSION}"));

            ui.add_space(if compact { 2.0 } else { 4.0 });

            // Recessed `#0F0F0F` Build Switcher.
            let combo_w = if compact { 126.0 } else { 196.0 };
            let short_build = truncate_label(&active_build_name, if compact { 14 } else { 24 });
            let combo_resp = ui
                .scope(|ui| {
                    let v = ui.visuals_mut();
                    v.widgets.inactive.bg_fill = BG_INPUT;
                    v.widgets.inactive.weak_bg_fill = BG_INPUT;
                    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
                    egui::ComboBox::from_id_salt("v04_topbar_build_combo")
                        .selected_text(RichText::new(&short_build).font(semi(13.0)).color(INK))
                        .width(combo_w)
                        .show_ui(ui, |ui| {
                            if builds.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "No builds — use ⋯ -> Restore Starters or + Import.",
                                    )
                                    .font(body(12.0))
                                    .color(INK_DIM),
                                );
                            } else {
                                for (id, name, ch) in &builds {
                                    let is_active = app.session.active_build_id == *id;
                                    let label = match ch {
                                        Some(c) if !c.trim().is_empty() => format!("{name} ({c})"),
                                        _ => name.clone(),
                                    };
                                    if ui
                                        .selectable_label(
                                            is_active,
                                            RichText::new(label).font(semi(13.0)),
                                        )
                                        .clicked()
                                        && !is_active
                                    {
                                        select_build_req = Some(id.clone());
                                    }
                                }
                            }
                        })
                })
                .inner;
            if short_build != active_build_name {
                combo_resp.response.on_hover_text(&active_build_name);
            }

            // Quiet `⋯` Loadout Actions Menu.
            ui.scope(|ui| {
                let v = ui.visuals_mut();
                v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
                v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
                ui.menu_button(RichText::new("⋯").font(semi(14.0)).color(INK_MUTED), |ui| {
                    ui.set_min_width(178.0);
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
                        .add_enabled(has_active && !busy_install, egui::Button::new("Duplicate"))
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
                })
                .response
                .on_hover_text(
                    "Loadout Actions (Rename, Duplicate, New Blank, Export/Import JSON, Bind, Delete, Restore)",
                );
            });

            // Quiet `+ Import` button (`34px`).
            let imp_btn = egui::Button::new(
                RichText::new("+ Import")
                    .font(semi(13.0))
                    .color(INK_BODY),
            )
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0, BORDER_STRONG))
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(0.0, 32.0));
            if ui
                .add_enabled(!busy_install, imp_btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Import GGG .build JSON, PoB2 Share Code, or Maxroll URL")
                .clicked()
            {
                open_import_req = true;
            }

            ui.add_space(if compact { 2.0 } else { 6.0 });

            // CENTER-LEFT: Recessed `#090909` (`BG_WELL`) 3-Tab Pill Container.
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

            Frame::new()
                .fill(BG_WELL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (tab, num, title) in tabs_spec {
                            if render_hero_tab_button(ui, num, title, app.active_tab == tab, compact)
                            {
                                app.active_tab = tab;
                                if tab == AppTab::PassiveTree {
                                    app.tree_needs_fit = true;
                                }
                            }
                        }
                    });
                });

            // TOP-RIGHT: Quiet ghost `Mini-Bar` + Settings gear + optional Update pill.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if render_gear_icon_button(ui, app.settings_popover_open).clicked() {
                    toggle_settings_req = true;
                }

                let pin_btn = egui::Button::new(
                    RichText::new("Mini-Bar")
                        .font(semi(13.0))
                        .color(INK_MUTED),
                )
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(0.0, 34.0));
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
    let font = semi(if compact { 13.0 } else { 14.0 });
    let pad = if compact { 8.0 } else { 13.0 };
    let text_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label.to_string(),
            font.clone(),
            if active { INK } else { INK_MUTED },
        )
    });
    let total_w = pad + 20.0 + 8.0 + text_galley.size().x + pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, 32.0), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();

    let fill = if active {
        BRAND_SOFT
    } else if hovered {
        Color32::from_rgb(0x1B, 0x1B, 0x1B)
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(6), fill);

    // 2px bottom Blaze Orange active indicator bar.
    if active {
        let ind = Rect::from_min_max(
            pos2(rect.left() + 4.0, rect.bottom() - 2.0),
            pos2(rect.right() - 4.0, rect.bottom()),
        );
        painter.rect_filled(ind, 0.0, BRAND);
    }

    let badge_rect = Rect::from_min_size(
        pos2(rect.min.x + pad, rect.center().y - 10.0),
        vec2(20.0, 20.0),
    );
    painter.rect_filled(
        badge_rect,
        CornerRadius::same(4),
        if active {
            BRAND
        } else {
            Color32::from_rgb(0x25, 0x25, 0x25)
        },
    );
    painter.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        num,
        monob(12.0),
        if active { INK_ON_BRAND } else { INK_MUTED },
    );

    painter.text(
        pos2(badge_rect.max.x + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        if active || hovered {
            INK
        } else {
            Color32::from_rgb(0xB4, 0xB4, 0xB4)
        },
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

// ============================================================================
// OPTION A1 UPDATE DRAWER (UNCHANGED LOCKED CONTRACT, NEM-OBSIDIAN TOKENS)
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
        _ => (BG_PLATE, BORDER_STRONG),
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
        .fill(BG_BASE)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0, border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match &status {
                        UpdateStatus::Available(info) => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(updater::label_version_available(&info.version))
                                        .font(semi(13.0))
                                        .color(INK),
                                );
                                theme::tag_badge(
                                    ui,
                                    &format!("v{CURRENT_VERSION} -> v{}", info.version),
                                    BRAND,
                                    BG_ELEVATED,
                                    BORDER,
                                );
                                if !info.summary.is_empty() {
                                    ui.label(
                                        RichText::new(&info.summary)
                                            .font(body(12.0))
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
                                ui.label(RichText::new(reason).font(body(12.0)).color(GOLD_TXT));
                            }
                        }
                        UpdateStatus::Downloading { info, progress } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Downloading v{}...", info.version))
                                        .font(semi(13.0))
                                        .color(INK),
                                );
                                ui.label(
                                    RichText::new(progress.format_label())
                                        .font(mono(12.0))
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
                                    RichText::new(updater::STATUS_VERIFYING)
                                        .font(semi(13.0))
                                        .color(INK),
                                );
                                ui.label(
                                    RichText::new(format!("v{}", info.version))
                                        .font(mono(13.0))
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
                                    .font(semi(13.0))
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
                                        .font(semi(13.0))
                                        .color(BRAND),
                                );
                                ui.label(
                                    RichText::new(format!("v{}", info.version))
                                        .font(mono(13.0))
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
                                            .font(monob(12.0))
                                            .color(GOLD_TXT),
                                        );
                                    }
                                    ui.label(RichText::new(message).font(semi(13.0)).color(INK));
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
            .fill(BG_PLATE)
            .stroke(Stroke::new(1.0, BORDER_STRONG))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(28, 24))
            .show(ui, |ui| {
                ui.set_max_width(480.0);
                ui.vertical_centered(|ui| {
                    theme::tag_badge(ui, "NO BUILDS LOADED", GOLD_TXT, GOLD_SOFT, GOLD);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Your Build Library Is Empty")
                            .font(display(16.0))
                            .color(INK),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Import an official PoE 2 .build file or Path of Building 2 share code, or restore the 3 bundled PoE 2 1.0 starter builds at any time.",
                            )
                            .font(body(13.0))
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
                        if theme::obsidian_button(ui, "Restore Starter Builds", 30.0, !busy_install)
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
// TAB 1 — LEVELING GUIDE (ROUND 4 NEM-OBSIDIAN 40/60 EQUAL-HEIGHT PANELS)
// ============================================================================

fn render_leveling_guide_tab(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    work_w: f32,
    work_h: f32,
) {
    let mut banner_h = 0.0_f32;

    // Optional Build-switch suggestion banner (when live Client.txt detects another character).
    if let Some(sugg) = app.build_switch_suggestion.clone() {
        let r = Frame::new()
            .fill(BRAND_SOFT)
            .stroke(Stroke::new(1.0, BRONZE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width((work_w - 26.0).max(200.0));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Detected {} ({} Lv {}) in Client.txt — switch to '{}'?",
                            sugg.character_name,
                            sugg.class_name,
                            sugg.level,
                            sugg.suggested_build_name
                        ))
                        .font(semi(13.0))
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
            })
            .response;
        banner_h += r.rect.height() + 8.0;
        ui.add_space(8.0);
    }

    // Active zone-entry permanent bonus prompt banner.
    if let Some(prompt) = app.session.active_zone_prompt.clone() {
        let r = Frame::new()
            .fill(BRAND_SOFT)
            .stroke(Stroke::new(1.0, BRAND))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width((work_w - 26.0).max(200.0));
                ui.horizontal_wrapped(|ui| {
                    theme::tag_badge(ui, "ZONE BONUS", BRAND, BG_WELL, BRAND);
                    ui.label(
                        RichText::new(format!("{} → {}", prompt.zone_label, prompt.reward_summary))
                            .font(semi(13.0))
                            .color(INK),
                    );
                    if prompt.requires_right_click {
                        theme::tag_badge(ui, "Right-click in game", GOLD_TXT, GOLD_SOFT, GOLD);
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
            })
            .response;
        banner_h += r.rect.height() + 8.0;
        ui.add_space(8.0);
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

    let panel_h = (work_h - banner_h).floor().max(260.0);
    let mut open_edit_stage = false;

    // 40/60 Equal-Height Dual-Panel Split at >= 760px; clean stacked scroll below 760px (`960x600`).
    let wide = work_w >= 760.0;
    if wide {
        let gap = 12.0;
        let left_w = ((work_w - gap) * 0.40).floor().max(300.0);
        let right_w = (work_w - gap - left_w).floor().max(340.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            ui.allocate_ui_with_layout(
                vec2(left_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    render_tab1_skills_panel(
                        app,
                        ui,
                        ctx,
                        left_w,
                        panel_h,
                        &bracket,
                        &lookahead,
                        tally.as_ref(),
                        &mut open_edit_stage,
                    );
                },
            );

            ui.allocate_ui_with_layout(
                vec2(right_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    render_tab1_gear_ladders_panel(
                        app,
                        ui,
                        right_w,
                        panel_h,
                        &bracket,
                        flex_target,
                        &mut open_edit_stage,
                    );
                },
            );
        });
    } else {
        ScrollArea::vertical()
            .id_salt("v04_guide_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cw = (work_w - 16.0).floor().max(220.0);
                ui.set_max_width(cw);
                ui.spacing_mut().item_spacing.y = 10.0;
                render_tab1_skills_panel(
                    app,
                    ui,
                    ctx,
                    cw,
                    380.0,
                    &bracket,
                    &lookahead,
                    tally.as_ref(),
                    &mut open_edit_stage,
                );
                render_tab1_gear_ladders_panel(
                    app,
                    ui,
                    cw,
                    520.0,
                    &bracket,
                    flex_target,
                    &mut open_edit_stage,
                );
            });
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

/// Renders Tab 1 Left Panel: `52px` header + scrollable Gem Floor & Skill/Spirit Cards
/// + pinned bottom Town Vendor Search regex bar & Act Tip.
#[allow(clippy::too_many_arguments)]
fn render_tab1_skills_panel(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    panel_w: f32,
    panel_h: f32,
    bracket: &nem_poe2_core::LevelBracket,
    lookahead: &nem_poe2_core::GemFloorLookahead,
    tally: Option<&nem_poe2_core::CharacterStatTally>,
    open_edit_stage: &mut bool,
) {
    let act_tag = compact_act_label(&bracket.act_hint, false);
    let now = &lookahead.now;
    let eval_lv = now.evaluated_level;
    let (display_act, _) = resolve_display_act(&app.session.local_status, bracket);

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

    Frame::new()
        .fill(BG_PLATE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let inner_w = (panel_w - 2.0).max(200.0);
            let inner_h = (panel_h - 2.0).max(240.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.spacing_mut().item_spacing.y = 0.0;

            // 52px Panel Header (`#181818`, 1px bottom `#2D2D2D`).
            let (hdr_rect, _) = ui.allocate_exact_size(vec2(inner_w, 52.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                hdr_rect,
                CornerRadius {
                    nw: 9,
                    ne: 9,
                    sw: 0,
                    se: 0,
                },
                BG_PANEL_HEADER,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(hdr_rect.left(), hdr_rect.bottom() - 1.0),
                    pos2(hdr_rect.right(), hdr_rect.bottom()),
                ),
                0.0,
                BORDER,
            );
            let h_inner = hdr_rect.shrink2(vec2(14.0, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(h_inner), |ui| {
                ui.set_clip_rect(hdr_rect.intersect(ui.clip_rect()));
                ui.horizontal_centered(|ui| {
                    let title = format!(
                        "SKILL & SPIRIT GEMS (LV {}–{} · {})",
                        bracket.min_level,
                        bracket.max_level,
                        act_tag.to_uppercase()
                    );
                    theme::section_accent_title(ui, &title, 13.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::obsidian_button(ui, "Edit Stage", 28.0, true).clicked() {
                            *open_edit_stage = true;
                        }
                    });
                });
            });

            // Calculate footer budget so Vendor Regex + Act Tip stay pinned at bottom!
            let has_tip = !bracket.notes.trim().is_empty();
            let footer_h = if app.show_regex_builder {
                (if has_tip { 435.0_f32 } else { 395.0_f32 }).min((inner_h * 0.62).max(260.0))
            } else if has_tip {
                114.0
            } else {
                82.0
            };
            let body_h = (inner_h - 52.0 - footer_h).max(120.0);

            // Scrollable Middle Body.
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    let bw = (inner_w - 28.0).max(180.0);
                    let bh = (body_h - 20.0).max(100.0);
                    ui.set_min_size(vec2(bw, bh));
                    ui.set_max_size(vec2(bw, bh));

                    ScrollArea::vertical()
                        .id_salt("r4_tab1_skills_scroll")
                        .max_height(bh)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let cw = (bw - 12.0).max(170.0);
                            ui.set_width(cw);
                            ui.set_max_width(cw);
                            ui.spacing_mut().item_spacing.y = 8.0;

                            // 3-part GEM FLOOR (NOW -> NEXT) strip (`#1E1E1E`).
                            let floor_resp = Frame::new()
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(
                                    1.0,
                                    if has_deficit {
                                        Color32::from_rgba_unmultiplied(0xF8, 0x71, 0x71, 130)
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    let fw = (cw - 26.0).max(150.0);
                                    ui.set_width(fw);
                                    ui.set_max_width(fw);
                                    let single_line_floor = fw >= 340.0 && now.unknown_gems.is_empty();
                                    if single_line_floor {
                                        let next = lookahead.next.as_ref();
                                        let floor_job = build_floor_metrics_job(
                                            now.str_req,
                                            next.map(|n| n.str_req),
                                            now.dex_req,
                                            next.map(|n| n.dex_req),
                                            now.int_req,
                                            next.map(|n| n.int_req),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(
                                                RichText::new("GEM FLOOR (NOW → NEXT)")
                                                    .font(semi(12.0))
                                                    .color(BRONZE),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(floor_job);
                                                },
                                            );
                                        });
                                    } else {
                                        let next = lookahead.next.as_ref();
                                        let floor_job = build_floor_metrics_job(
                                            now.str_req,
                                            next.map(|n| n.str_req),
                                            now.dex_req,
                                            next.map(|n| n.dex_req),
                                            now.int_req,
                                            next.map(|n| n.int_req),
                                        );
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(
                                                RichText::new("GEM FLOOR (NOW → NEXT)")
                                                    .font(semi(12.0))
                                                    .color(BRONZE),
                                            );
                                            if !now.unknown_gems.is_empty() {
                                                theme::tag_badge(
                                                    ui,
                                                    &format!("Unknown ({})", now.unknown_gems.len()),
                                                    GOLD_TXT,
                                                    GOLD_SOFT,
                                                    GOLD,
                                                );
                                            }
                                        });
                                        ui.label(floor_job);
                                    }
                                })
                                .response;
                            floor_resp.on_hover_text(&floor_tooltip);

                            // Active Skill Gem Cards (`#1E1E1E` + neutral `#282828` support chips + `6px` STR/DEX/INT dots + `2px` nesting rail).
                            if bracket.skill_links.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "No active skills configured for this stage. Click Edit Stage to add gems.",
                                    )
                                    .font(body(13.0))
                                    .color(INK_MUTED),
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

                                render_gem_card_r4(
                                    ui,
                                    cw,
                                    &link.primary_gem,
                                    &link.primary_gem,
                                    primary_floor_tag.as_deref(),
                                    primary_unknown,
                                    &role_text,
                                    &link.support_gems,
                                    &unknown_supports,
                                );
                            }

                            // Spirit Gems Sub-Divider + Cards.
                            let has_spirit = !bracket.spirit_gem_entries.is_empty()
                                || !bracket.spirit_gems.is_empty();
                            if has_spirit {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("SPIRIT GEMS")
                                        .font(semi(12.0))
                                        .color(BRONZE),
                                );
                                if !bracket.spirit_gem_entries.is_empty() {
                                    for entry in &bracket.spirit_gem_entries {
                                        let (sp_tag, sp_unknown) = format_single_gem_floor_tag(
                                            &entry.name,
                                            eval_lv,
                                            false,
                                        );
                                        let name_lbl = match entry.spirit_cost {
                                            Some(c) => format!("{} ({c})", entry.name),
                                            None => entry.name.clone(),
                                        };
                                        let unk_sups: Vec<&str> = entry
                                            .support_gems
                                            .iter()
                                            .filter(|s| {
                                                evaluate_single_gem_floor(s, eval_lv, true)
                                                    .is_none()
                                            })
                                            .map(String::as_str)
                                            .collect();
                                        render_gem_card_r4(
                                            ui,
                                            cw,
                                            &entry.name,
                                            &name_lbl,
                                            sp_tag.as_deref(),
                                            sp_unknown,
                                            "SPIRIT",
                                            &entry.support_gems,
                                            &unk_sups,
                                        );
                                    }
                                } else {
                                    for sp in &bracket.spirit_gems {
                                        let (sp_tag, sp_unknown) =
                                            format_single_gem_floor_tag(sp, eval_lv, false);
                                        render_gem_card_r4(
                                            ui,
                                            cw,
                                            sp,
                                            sp,
                                            sp_tag.as_deref(),
                                            sp_unknown,
                                            "SPIRIT",
                                            &[],
                                            &[],
                                        );
                                    }
                                }
                            }
                        });
                });

            // Pinned Bottom Footer: Vendor Regex Box + Builder + Copy Regex + Act Tip (`#181818`).
            let (sep_r, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter().rect_filled(sep_r, 0.0, BORDER);
            Frame::new()
                .fill(BG_PANEL_HEADER)
                .corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 9,
                    se: 9,
                })
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    let fw = (inner_w - 28.0).max(180.0);
                    ui.set_width(fw);
                    ui.set_max_width(fw);
                    ui.spacing_mut().item_spacing.y = 5.0;

                    ui.label(
                        RichText::new("TOWN VENDOR SEARCH")
                            .font(semi(12.0))
                            .color(BRONZE),
                    );

                    // Vendor regex inset well + Builder + Solid Orange Copy Regex button.
                    Frame::new()
                        .fill(BG_INPUT)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            let rw = (fw - 22.0).max(150.0);
                            ui.set_width(rw);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let btn_reserve = if !bracket.gear_priorities.is_empty() {
                                    168.0
                                } else {
                                    96.0
                                };
                                let text_w = (rw - btn_reserve).max(72.0);
                                ui.allocate_ui_with_layout(
                                    vec2(text_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_max_width(text_w);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&bracket.vendor_regex)
                                                    .font(mono(13.0))
                                                    .color(INK),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(format!(
                                            "Town Vendor Search:\n{}",
                                            bracket.vendor_regex
                                        ));
                                    },
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if theme::primary_button(ui, "Copy Regex", true).clicked() {
                                            ctx.copy_text(bracket.vendor_regex.clone());
                                            app.set_toast("Copied town vendor search regex!", false);
                                        }
                                        if !bracket.gear_priorities.is_empty() {
                                            let b_lbl = if app.show_regex_builder {
                                                "Hide"
                                            } else {
                                                "Builder"
                                            };
                                            let b_btn = egui::Button::new(
                                                RichText::new(b_lbl).font(semi(12.0)).color(
                                                    if app.show_regex_builder {
                                                        BRAND_TEXT_LIGHT
                                                    } else {
                                                        INK_BODY
                                                    },
                                                ),
                                            )
                                            .fill(if app.show_regex_builder {
                                                BRAND_SOFT
                                            } else {
                                                BG_ELEVATED
                                            })
                                            .stroke(Stroke::new(
                                                1.0,
                                                if app.show_regex_builder {
                                                    BRAND
                                                } else {
                                                    BORDER_STRONG
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .min_size(vec2(56.0, 28.0));
                                            if ui
                                                .add(b_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(
                                                    "Expand clickable per-slot stash & vendor regex builder",
                                                )
                                                .clicked()
                                            {
                                                app.show_regex_builder = !app.show_regex_builder;
                                            }
                                        }
                                    },
                                );
                            });
                        });

                    if app.show_regex_builder && !bracket.gear_priorities.is_empty() {
                        render_expandable_slot_regex_builder(app, ui, ctx, fw, bracket);
                    }

                    if has_tip {
                        let mut job = egui::text::LayoutJob::default();
                        job.wrap.max_width = fw;
                        job.append(
                            &format!("Act {display_act} Tip: "),
                            0.0,
                            egui::TextFormat {
                                font_id: semi(13.0),
                                color: INK,
                                ..Default::default()
                            },
                        );
                        job.append(
                            bracket.notes.trim(),
                            0.0,
                            egui::TextFormat {
                                font_id: body(13.0),
                                color: INK_BODY,
                                ..Default::default()
                            },
                        );
                        ui.label(job);
                    }
                });
        });
}

fn build_floor_metrics_job(
    s_now: u16,
    s_next: Option<u16>,
    d_now: u16,
    d_next: Option<u16>,
    i_now: u16,
    i_next: Option<u16>,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let entries = [
        ("S", s_now, s_next, ATTR_STR, true),
        ("D", d_now, d_next, ATTR_DEX, true),
        ("I", i_now, i_next, ATTR_INT, false),
    ];
    for (letter, now_v, next_v, col, trailing_space) in entries {
        job.append(
            letter,
            0.0,
            egui::TextFormat {
                font_id: monob(13.0),
                color: col,
                ..Default::default()
            },
        );
        let val = match next_v {
            Some(nv) => format!(" {now_v}→{nv}"),
            None => format!(" {now_v}"),
        };
        job.append(
            &val,
            0.0,
            egui::TextFormat {
                font_id: monob(13.0),
                color: INK,
                ..Default::default()
            },
        );
        if trailing_space {
            job.append(
                "   ",
                0.0,
                egui::TextFormat {
                    font_id: monob(13.0),
                    color: INK,
                    ..Default::default()
                },
            );
        }
    }
    job
}

#[allow(clippy::too_many_arguments)]
fn render_gem_card_r4(
    ui: &mut Ui,
    card_w: f32,
    raw_gem_name: &str,
    display_name: &str,
    floor_tag: Option<&str>,
    is_unknown: bool,
    role_text: &str,
    support_gems: &[String],
    unknown_supports: &[&str],
) {
    Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            let row_w = (card_w - 24.0).max(150.0);
            ui.set_width(row_w);
            ui.set_max_width(row_w);
            ui.spacing_mut().item_spacing.y = 6.0;

            // Top row: Primary Gem pill + Attribute Req + Role (direct painter widget so horizontal_wrapped wraps cleanly!).
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(7.0, 4.0);
                let (p_fg, p_bg, p_border) =
                    gem_attribute_colors(gem_attribute(raw_gem_name), true);
                let galley =
                    ui.fonts_mut(|f| f.layout_no_wrap(display_name.to_string(), semi(14.0), p_fg));
                let pill_w = (galley.size().x + 18.0).min(row_w);
                let pill_h = (galley.size().y + 6.0).max(24.0);
                let (pill_r, _) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::hover());
                let p = ui.painter();
                p.rect_filled(pill_r, CornerRadius::same(4), p_bg);
                p.rect_stroke(
                    pill_r,
                    CornerRadius::same(4),
                    Stroke::new(1.0, p_border),
                    StrokeKind::Inside,
                );
                p.galley(
                    pos2(
                        pill_r.left() + 9.0,
                        pill_r.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    p_fg,
                );
                if is_unknown {
                    theme::tag_badge(ui, "Unknown", GOLD_TXT, GOLD_SOFT, GOLD);
                } else if let Some(tag) = floor_tag {
                    ui.label(RichText::new(tag).font(mono(12.0)).color(INK_MUTED));
                }
                ui.label(
                    RichText::new(format!("· {role_text}"))
                        .font(semi(12.0))
                        .color(INK_MUTED),
                );
            });

            // Support chips row: neutral `#282828` chips with `6px` STR/DEX/INT semantic dots + `2px` vertical nesting rail!
            // Direct `allocate_exact_size` widgets so `horizontal_wrapped` wraps across lines cleanly with zero overflow!
            if !support_gems.is_empty() {
                let sup_w = (row_w - 14.0).max(120.0);
                let sup_resp = Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin {
                        left: 14,
                        right: 0,
                        top: 1,
                        bottom: 1,
                    })
                    .show(ui, |ui| {
                        ui.set_width(sup_w);
                        ui.set_max_width(sup_w);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                            for sup in support_gems {
                                let dot_col = gem_attribute_dot_color(gem_attribute(sup));
                                let galley = ui.fonts_mut(|f| {
                                    f.layout_no_wrap(sup.clone(), semi(13.0), INK_BODY)
                                });
                                let chip_w = (9.0 + 6.0 + 6.0 + galley.size().x + 9.0).min(sup_w);
                                let chip_h = (galley.size().y + 6.0).max(24.0);
                                let (cr, _) =
                                    ui.allocate_exact_size(vec2(chip_w, chip_h), Sense::hover());
                                let p = ui.painter();
                                p.rect_filled(cr, CornerRadius::same(4), BG_CHIP);
                                p.circle_filled(
                                    pos2(cr.left() + 12.0, cr.center().y),
                                    3.0,
                                    dot_col,
                                );
                                p.galley(
                                    pos2(cr.left() + 21.0, cr.center().y - galley.size().y * 0.5),
                                    galley,
                                    INK_BODY,
                                );
                            }
                        });
                    })
                    .response;

                // 2px vertical nesting rail (`#323232`).
                let rail_x = sup_resp.rect.left() + 6.0;
                ui.painter().line_segment(
                    [
                        pos2(rail_x, sup_resp.rect.top() + 2.0),
                        pos2(rail_x, sup_resp.rect.bottom() - 2.0),
                    ],
                    Stroke::new(2.0, Color32::from_rgb(0x32, 0x32, 0x32)),
                );
            }

            if !unknown_supports.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "⚠ Unknown support: {}",
                        unknown_supports.join(", ")
                    ))
                    .font(body(12.0))
                    .color(GOLD_TXT),
                );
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

/// Renders Tab 1 Right Panel: `52px` header + squared `6px` slot filter bar
/// + scrollable equal-brightness `#1`–`#6` Gear Priority Ladders + pinned overflow cue footer.
fn render_tab1_gear_ladders_panel(
    app: &mut CompanionApp,
    ui: &mut Ui,
    panel_w: f32,
    panel_h: f32,
    bracket: &nem_poe2_core::LevelBracket,
    flex_target: Option<ResistanceKind>,
    open_edit_stage: &mut bool,
) {
    let mut jump_to_slot: Option<GearSlot> = None;
    let mut trade_unique_req: Option<String> = None;

    Frame::new()
        .fill(BG_PLATE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let inner_w = (panel_w - 2.0).max(220.0);
            let inner_h = (panel_h - 2.0).max(240.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.spacing_mut().item_spacing.y = 0.0;

            // 52px Panel Header.
            let (hdr_rect, _) = ui.allocate_exact_size(vec2(inner_w, 52.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                hdr_rect,
                CornerRadius {
                    nw: 9,
                    ne: 9,
                    sw: 0,
                    se: 0,
                },
                BG_PANEL_HEADER,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(hdr_rect.left(), hdr_rect.bottom() - 1.0),
                    pos2(hdr_rect.right(), hdr_rect.bottom()),
                ),
                0.0,
                BORDER,
            );
            let h_inner = hdr_rect.shrink2(vec2(14.0, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(h_inner), |ui| {
                ui.set_clip_rect(hdr_rect.intersect(ui.clip_rect()));
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    theme::section_accent_title(ui, "GEAR PRIORITY LADDERS (#1–#6)", 13.0);
                    if let Some(target) = flex_target {
                        Frame::new()
                            .fill(BG_ELEVATED)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(9, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "FLEX → {}",
                                        target.short_label().to_uppercase()
                                    ))
                                    .font(semi(12.0))
                                    .color(BRONZE),
                                );
                            });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::obsidian_button(ui, "Edit Ladders", 28.0, true).clicked() {
                            *open_edit_stage = true;
                        }
                    });
                });
            });

            // Squared 6px Obsidian Slot Filter Bar (`All Slots` solid `#FF6A00`).
            let filter_resp = Frame::new()
                .fill(BG_PLATE)
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.set_width((inner_w - 28.0).max(180.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                        if slot_filter_pill(ui, "All Slots", app.tab1_slot_filter.is_none(), false)
                        {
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
                })
                .response;

            let (f_div, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter().rect_filled(f_div, 0.0, BORDER);

            let visible_slots: Vec<&nem_poe2_core::GearSlotPriority> = bracket
                .gear_priorities
                .iter()
                .filter(|gp| app.tab1_slot_filter.is_none_or(|s| s == gp.slot))
                .collect();

            let footer_h = 38.0;
            let body_h = (inner_h - 52.0 - filter_resp.rect.height() - 1.0 - footer_h).max(120.0);

            // Scrollable Gear Ladders Grid.
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    let bw = (inner_w - 28.0).max(180.0);
                    let bh = (body_h - 20.0).max(100.0);
                    ui.set_min_size(vec2(bw, bh));
                    ui.set_max_size(vec2(bw, bh));

                    if visible_slots.is_empty() {
                        ui.label(
                            RichText::new("No gear priority ladders configured for this stage.")
                                .font(body(13.0))
                                .color(INK_MUTED),
                        );
                        return;
                    }

                    ScrollArea::vertical()
                        .id_salt("r4_tab1_ladders_scroll")
                        .max_height(bh)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let cw = (bw - 12.0).max(180.0);
                            ui.set_width(cw);
                            ui.set_max_width(cw);
                            ui.spacing_mut().item_spacing.y = 10.0;

                            let single_focus = app.tab1_slot_filter.is_some();
                            let num_cols = if single_focus || cw < 520.0 { 1 } else { 2 };
                            let gap = 11.0;
                            let card_w = ((cw - gap * ((num_cols - 1) as f32)) / (num_cols as f32))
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
                });

            // Pinned Bottom Overflow Cue Footer (`#181818`).
            let (sep_r, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter().rect_filled(sep_r, 0.0, BORDER);
            Frame::new()
                .fill(BG_PANEL_HEADER)
                .corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 9,
                    se: 9,
                })
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    let fw = (inner_w - 28.0).max(180.0);
                    ui.set_width(fw);
                    ui.horizontal(|ui| {
                        let total = bracket.gear_priorities.len();
                        let shown = visible_slots.len();
                        ui.label(
                            RichText::new(if app.tab1_slot_filter.is_some() {
                                format!("Filtered: {shown} of {total} gear ladders")
                            } else {
                                format!("Showing {shown} gear ladders")
                            })
                            .font(body(12.0))
                            .color(INK_MUTED),
                        );

                        if app.tab1_slot_filter.is_none() && visible_slots.len() > 6 {
                            let overflow_names: Vec<&str> = visible_slots
                                .iter()
                                .skip(6)
                                .map(|gp| slot_short_filter_name(gp.slot))
                                .collect();
                            let more_cnt = overflow_names.len();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{more_cnt} more below: {}",
                                            overflow_names.join(", ")
                                        ))
                                        .font(semi(12.0))
                                        .color(BRONZE),
                                    );
                                },
                            );
                        }
                    });
                });
        });

    if let Some(slot) = jump_to_slot {
        app.open_slot_on_gear_and_trade(slot);
    }
    if let Some(uniq) = trade_unique_req {
        app.launch_trade2_unique_search(&uniq);
    }
}

/// Squared `6px` obsidian slot filter button (`All Slots` active in solid `#FF6A00`).
fn slot_filter_pill(ui: &mut Ui, label: &str, active: bool, show_flex_dot: bool) -> bool {
    let text = if show_flex_dot && !active {
        format!("{label} •")
    } else {
        label.to_string()
    };
    let btn = egui::Button::new(RichText::new(text).font(semi(13.0)).color(if active {
        INK_ON_BRAND
    } else {
        INK_BODY
    }))
    .fill(if active { BRAND } else { BG_ELEVATED })
    .stroke(Stroke::new(1.0, if active { BRAND } else { BORDER }))
    .corner_radius(CornerRadius::same(6))
    .min_size(vec2(0.0, 28.0));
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
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            let iw = (card_w - 26.0).max(140.0);
            ui.set_width(iw);
            ui.set_max_width(iw);
            ui.spacing_mut().item_spacing.y = 5.0;

            // Header: SLOT NAME (clickable -> Gear & Trade) + optional inline Recommended Base (wide) + quiet `Gear →`.
            let clean_base = gp
                .recommended_base
                .as_deref()
                .map(strip_parenthetical_base_hint)
                .filter(|s| !s.is_empty());
            let inline_base = iw >= 340.0
                && clean_base
                    .as_deref()
                    .is_some_and(|b| b.chars().count() <= 20);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let slot_resp = ui
                    .add(
                        egui::Label::new(
                            RichText::new(gp.slot.display_name().to_uppercase())
                                .font(semi(14.0))
                                .color(INK),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("Open {} on Gear & Trade", gp.slot.display_name()));
                if slot_resp.clicked() {
                    *jump_to_slot = Some(gp.slot);
                }
                if inline_base && let Some(ref base) = clean_base {
                    ui.label(RichText::new(base).font(semi(13.0)).color(BRONZE))
                        .on_hover_text(gp.recommended_base.as_deref().unwrap_or(base));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let jmp_btn =
                        egui::Button::new(RichText::new("Gear →").font(semi(12.0)).color(INK_BODY))
                            .fill(BG_PLATE)
                            .stroke(Stroke::new(1.0, BORDER_STRONG))
                            .corner_radius(CornerRadius::same(5))
                            .min_size(vec2(56.0, 24.0));
                    if ui
                        .add(jmp_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *jump_to_slot = Some(gp.slot);
                    }
                });
            });

            if !inline_base && let Some(ref base) = clean_base {
                ui.add(egui::Label::new(RichText::new(base).font(semi(13.0)).color(BRONZE)).wrap())
                    .on_hover_text(gp.recommended_base.as_deref().unwrap_or(base));
            }

            // Hairline divider under card header.
            let (sep, _) = ui.allocate_exact_size(vec2(iw, 1.0), Sense::hover());
            ui.painter().rect_filled(sep, 0.0, BORDER);

            // Left-ruled `#E09548` Base / Implicit Advice callout.
            if let Some(advice) = gp.base_implicit_advice.as_deref()
                && !advice.trim().is_empty()
            {
                let callout_resp = Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0xE0, 0x95, 0x48, 16))
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 4,
                        sw: 0,
                        se: 4,
                    })
                    .inner_margin(Margin {
                        left: 10,
                        right: 8,
                        top: 5,
                        bottom: 5,
                    })
                    .show(ui, |ui| {
                        ui.set_width((iw - 18.0).max(120.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Base / Implicit: {}", advice.trim()))
                                    .font(body(13.0))
                                    .color(INK_SECONDARY),
                            )
                            .wrap(),
                        );
                    })
                    .response;
                let rule = Rect::from_min_max(
                    callout_resp.rect.min,
                    pos2(callout_resp.rect.left() + 2.0, callout_resp.rect.max.y),
                );
                ui.painter().rect_filled(rule, 0.0, BRONZE);
            }

            // Optional Leveling Unique callout.
            if let Some(uniq) = gp.leveling_unique.as_deref()
                && !uniq.trim().is_empty()
            {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    theme::tag_badge(ui, "UNIQUE", BRAND_TEXT_LIGHT, BRAND_SOFT, BRAND);
                    let u_resp = ui
                        .add(
                            egui::Label::new(
                                RichText::new(uniq.trim()).font(semi(13.0)).color(GOLD_TXT),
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

            // ALL `#1`–`#6` Gear Priority Ladder rows at IDENTICAL `14px SemiBold #F3F3F3` (zero dimming `#4`–`#6`!).
            for (rank_idx, stat) in gp.ranked_stats.iter().take(6).enumerate() {
                let rank_col = if rank_idx < 3 {
                    Color32::from_rgb(0xFF, 0x8A, 0x33)
                } else {
                    BRONZE
                };
                let display_stat = nem_poe2_core::humanize_stat_priority_label(stat);
                let flex_badge = flex_target.filter(|_| {
                    nem_poe2_core::is_generic_elemental_resistance_priority(stat)
                        || is_generic_elem_resist_stat(stat)
                });
                let stripe_bg = if rank_idx % 2 == 1 {
                    Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 7)
                } else {
                    Color32::TRANSPARENT
                };

                Frame::new()
                    .fill(stripe_bg)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.set_width((iw - 12.0).max(120.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            ui.label(
                                RichText::new(format!("#{}", rank_idx + 1))
                                    .font(monob(13.0))
                                    .color(rank_col),
                            );
                            ui.label(RichText::new(display_stat).font(semi(14.0)).color(INK));
                            if let Some(target) = flex_badge {
                                theme::tag_badge(
                                    ui,
                                    &format!("Flex → {}", target.short_label()),
                                    BRONZE,
                                    BG_PLATE,
                                    BORDER_STRONG,
                                );
                            }
                        });
                    });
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
        .fill(BG_INPUT)
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let bw = (inner_w - 22.0).max(160.0);
            ui.set_width(bw);
            ui.set_max_width(bw);
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("UPGRADE REGEX BUILDER")
                        .font(semi(12.0))
                        .color(BRONZE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let validation = validate_poe2_regex(&app.slot_regex_builder.regex_text);
                    ui.label(
                        RichText::new(format!("{} / 250", validation.char_count))
                            .font(mono(12.0))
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
                    if theme::seg_button(ui, g.slot.display_name(), g.slot == slot, BRAND) {
                        select_slot_req = Some(g.slot);
                    }
                }
            });

            // Stat / Base / Unique toggle pills.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for (idx, stat) in gp.ranked_stats.iter().enumerate() {
                    let active = app.slot_regex_builder.selection.is_stat_selected(idx);
                    let _ = stat_phrase_to_token(stat);
                    let lbl = format!("#{} {}", idx + 1, truncate_label(stat, 22));
                    if theme::seg_button(ui, &lbl, active, BRONZE) {
                        toggle_stat_idx = Some(idx);
                    }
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
                        GOLD,
                    )
                {
                    toggle_unique = true;
                }
            });

            // Editable regex input + validation count.
            let mut draft = app.slot_regex_builder.regex_text.clone();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .font(mono(12.0))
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
                        .font(body(12.0))
                        .color(RED),
                );
            } else if validation.has_unbalanced_quotes {
                ui.label(
                    RichText::new("Unbalanced quotes in regex.")
                        .font(body(12.0))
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
                    BRAND,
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
                if theme::primary_button(ui, copy_lbl, can_copy).clicked() {
                    copy_clicked = true;
                }
                if theme::obsidian_button(ui, "Search Trade2", 28.0, true).clicked() {
                    trade_slot_clicked = true;
                }
                if let Some(uniq) = &gp.leveling_unique
                    && theme::accent_button(ui, "Unique Trade2", GOLD_TXT, GOLD_SOFT, GOLD, true)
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
// GEM ATTRIBUTE COLORS (PROTECTED POE 2 SEMANTICS)
// ============================================================================

fn gem_attribute_dot_color(attr: GemAttribute) -> Color32 {
    match attr {
        GemAttribute::Str => ATTR_STR,
        GemAttribute::Dex => ATTR_DEX,
        GemAttribute::Int => ATTR_INT,
        GemAttribute::Neutral => INK_MUTED,
    }
}

fn gem_attribute_colors(attr: GemAttribute, is_primary: bool) -> (Color32, Color32, Color32) {
    match (attr, is_primary) {
        (GemAttribute::Dex, true) => (
            GREEN_TXT,
            Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 36),
            Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 120),
        ),
        (GemAttribute::Dex, false) => (
            GREEN_TXT,
            Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 28),
            Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 100),
        ),
        (GemAttribute::Int, true) => (
            Color32::from_rgb(0x93, 0xC5, 0xFD),
            Color32::from_rgba_unmultiplied(0x66, 0xB2, 0xFF, 36),
            Color32::from_rgba_unmultiplied(0x66, 0xB2, 0xFF, 120),
        ),
        (GemAttribute::Int, false) => (
            Color32::from_rgb(0x93, 0xC5, 0xFD),
            Color32::from_rgba_unmultiplied(0x66, 0xB2, 0xFF, 28),
            Color32::from_rgba_unmultiplied(0x66, 0xB2, 0xFF, 100),
        ),
        (GemAttribute::Str, true) => (
            Color32::from_rgb(0xFC, 0xA5, 0xA5),
            Color32::from_rgba_unmultiplied(0xF2, 0x6B, 0x6B, 36),
            Color32::from_rgba_unmultiplied(0xF2, 0x6B, 0x6B, 120),
        ),
        (GemAttribute::Str, false) => (
            Color32::from_rgb(0xFC, 0xA5, 0xA5),
            Color32::from_rgba_unmultiplied(0xF2, 0x6B, 0x6B, 28),
            Color32::from_rgba_unmultiplied(0xF2, 0x6B, 0x6B, 100),
        ),
        (GemAttribute::Neutral, true) => (
            INK,
            Color32::from_rgb(0x2A, 0x2A, 0x2A),
            Color32::from_rgb(0x46, 0x46, 0x46),
        ),
        (GemAttribute::Neutral, false) => (INK_SECONDARY, BG_CHIP, BORDER),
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
// ALWAYS-ON-TOP COMPACT MINI-BAR (1240x46, NEM-OBSIDIAN ORANGE)
// ============================================================================

pub fn render_compact_minibar(app: &mut CompanionApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let busy_install = app.updater.install_in_progress();

    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG_TOPBAR).inner_margin(Margin::ZERO))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            Frame::new()
                .fill(BG_TOPBAR)
                .stroke(Stroke::new(1.0, BRAND))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        ui.label(RichText::new("NEM POE2").font(display(14.0)).color(BRAND));
                        theme::tag_badge(ui, "ON TOP", GREEN_TXT, GREEN_SOFT, GREEN);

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
                            .font(mono(12.0))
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
                                        .font(semi(12.0))
                                        .color(BRONZE),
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
                                    .font(mono(12.0))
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
// TOAST NOTIFICATION (NEM-OBSIDIAN)
// ============================================================================

pub fn render_toast(app: &mut CompanionApp, ctx: &egui::Context) {
    let Some(toast) = app.toast.clone() else {
        return;
    };
    if app.current_ui_time > toast.expires_at {
        app.toast = None;
        return;
    }
    let border = if toast.is_error { RED } else { BRAND };
    let fill = if toast.is_error {
        RED_SOFT
    } else {
        BG_ELEVATED
    };
    egui::Area::new(egui::Id::unique("nem_poe2_toast"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -14.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.2, border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.label(RichText::new(&toast.text).font(semi(13.0)).color(INK));
                });
        });
}

#[allow(dead_code)]
fn _unused_color_guards() {
    let _ = (
        BG_OBSIDIAN,
        BG_PLATE_HI,
        BG_STAGE,
        BG_SURFACE,
        BG_VOID,
        BLUE,
        BLUE_SOFT,
        BORDER_HI,
        CYAN,
        CYAN_SOFT,
        FontId::default(),
        Pos2::ZERO,
        PURPLE,
    );
}

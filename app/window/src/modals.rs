//! Overlays, drawers, popovers, and modal windows for `Nem PoE2 Companion` (`v0.4.0`):
//! 1. `C7` Campaign Permanent Bonuses Slide-Over Drawer (replaces Tab 4)
//! 2. `C8` Quiet Settings Gear Popover (replaces Tab 6)
//! 3. Build Import & Inline Bracket Editor Modal (`GGG .build JSON`, `PoB2 Share Code`,
//!    `Edit Current Bracket`)

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Order, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, pos2, vec2,
};
use nem_poe2_core::{
    BONUS_CATALOG, BonusCatalogRow, SessionEvent, Trade2Status, VERIFIED_TRADE2_LEAGUES,
    resolve_display_act,
};

use crate::app::{CompanionApp, ImportModalTab, now_unix_ms};
use crate::self_update_config::CURRENT_VERSION;
use crate::theme::{
    self, BG_BASE, BG_ELEVATED, BG_OBSIDIAN, BG_TOPBAR, BG_WELL, BORDER, BORDER_HI, BORDER_STRONG,
    BORDER_V04, BRAND, BRAND_SOFT, BRONZE, CYAN, CYAN_SOFT, CYAN_V04, GOLD, GOLD_SOFT, GOLD_TXT,
    GOLD_V04, GREEN, GREEN_SOFT, GREEN_TXT, INK, INK_DIM, INK_MUTED, INK_SECONDARY, RED, RED_SOFT,
};
use crate::updater::{self, UpdateStatus};

// ============================================================================
// C7: CAMPAIGN PERMANENT BONUSES SLIDE-OVER DRAWER
// ============================================================================

/// Renders the `C7` Campaign Bonuses slide-over drawer matching
/// `V04-Drawer-Campaign-Bonuses-1280x820.png` (current Act first, completed
/// collapsed by default, Esc / backdrop click / Close button dismissal, zero raw IDs).
pub fn render_campaign_bonuses_drawer(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.bonus_drawer_open {
        return;
    }

    let screen = ctx.content_rect();
    let drawer_w = 540.0_f32.min((screen.width() - 32.0).max(320.0));
    let drawer_rect = Rect::from_min_max(pos2(screen.right() - drawer_w, screen.top()), screen.max);

    let mut close_req = false;
    let mut toggle_req: Option<(String, bool)> = None;

    // 1. Dimmed backdrop covering the full screen; clicking outside drawer dismisses it.
    egui::Area::new(egui::Id::unique("v04_bonus_drawer_backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(3, 5, 10, 195));
            if resp.clicked()
                && let Some(pos) = resp.interact_pointer_pos()
                && !drawer_rect.contains(pos)
            {
                close_req = true;
            }
        });

    // Determine current Act so Remaining bonuses show current Act first.
    let current_act = app
        .session
        .active_build()
        .and_then(|b| b.brackets.get(app.selected_bracket_idx))
        .map(|bk| resolve_display_act(&app.session.local_status, bk).0)
        .unwrap_or(1);

    let total_count = BONUS_CATALOG.len();
    let done_count = app.session.active_build_claimed_bonus_count();

    let mut remaining: Vec<&'static BonusCatalogRow> = BONUS_CATALOG
        .iter()
        .filter(|r| !app.session.is_active_build_bonus_claimed(r.id))
        .collect();
    // Order: current Act first, then upcoming Acts (act > current_act), then earlier missed Acts.
    remaining.sort_by_key(|r| {
        let bucket = if r.act == current_act {
            0u8
        } else if r.act > current_act {
            1u8
        } else {
            2u8
        };
        (bucket, r.act)
    });

    let completed: Vec<&'static BonusCatalogRow> = BONUS_CATALOG
        .iter()
        .filter(|r| app.session.is_active_build_bonus_claimed(r.id))
        .collect();

    // 2. Right-docked slide-over drawer panel.
    egui::Area::new(egui::Id::unique("v04_bonus_drawer_panel"))
        .order(Order::Foreground)
        .fixed_pos(drawer_rect.min)
        .show(ctx, |ui| {
            Frame::new()
                .fill(BG_BASE)
                .stroke(Stroke::new(1.0, BORDER_HI))
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    let inner_w = (drawer_w - 2.0).max(280.0);
                    let inner_h = (screen.height() - 2.0).max(240.0);
                    ui.set_min_size(vec2(inner_w, inner_h));
                    ui.set_max_size(vec2(inner_w, inner_h));
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // Drawer Header.
                    Frame::new()
                        .fill(BG_TOPBAR)
                        .stroke(Stroke::new(1.0, BORDER_V04))
                        .inner_margin(Margin::symmetric(18, 14))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 36.0).max(200.0));
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(
                                        RichText::new("Campaign Permanent Bonuses (Acts 1–6)")
                                            .strong()
                                            .size(15.5)
                                            .color(INK),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{done_count} of {total_count} completed · Current act first"
                                        ))
                                        .size(11.5)
                                        .color(INK_MUTED),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let close_btn = egui::Button::new(
                                            RichText::new("Close").strong().size(11.5).color(INK_MUTED),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::new(1.0, BORDER_HI))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(vec2(56.0, 28.0));
                                        if ui
                                            .add(close_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            close_req = true;
                                        }
                                    },
                                );
                            });
                        });

                    // Drawer Scrollable Body.
                    Frame::new()
                        .fill(BG_BASE)
                        .inner_margin(Margin::symmetric(18, 14))
                        .show(ui, |ui| {
                            let body_w = (inner_w - 36.0).max(200.0);
                            let body_h = (inner_h - 94.0).max(160.0);
                            ui.set_min_size(vec2(body_w, body_h));
                            ui.set_max_size(vec2(body_w, body_h));

                            ScrollArea::vertical()
                                .id_salt("v04_bonus_drawer_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width((body_w - 6.0).max(180.0));
                                    ui.spacing_mut().item_spacing.y = 7.0;

                                    ui.label(
                                        RichText::new(format!("REMAINING ({})", remaining.len()))
                                            .strong()
                                            .size(11.0)
                                            .color(CYAN_V04),
                                    );

                                    if remaining.is_empty() {
                                        Frame::new()
                                            .fill(GREEN_SOFT)
                                            .stroke(Stroke::new(1.0, GREEN))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(12, 10))
                                            .show(ui, |ui| {
                                                ui.set_width((body_w - 32.0).max(160.0));
                                                ui.label(
                                                    RichText::new(
                                                        "All 16 campaign permanent bonuses completed for this build!",
                                                    )
                                                    .strong()
                                                    .size(12.0)
                                                    .color(GREEN_TXT),
                                                );
                                            });
                                    } else {
                                        for row in &remaining {
                                            render_drawer_bonus_row(
                                                ui,
                                                (body_w - 10.0).max(180.0),
                                                row,
                                                false,
                                                &mut toggle_req,
                                            );
                                        }
                                    }

                                    ui.add_space(6.0);

                                    // Collapsible Completed Earlier section.
                                    let comp_acts_summary = if completed.is_empty() {
                                        "Completed Earlier (0)".to_string()
                                    } else {
                                        let min_a = completed.iter().map(|r| r.act).min().unwrap_or(1);
                                        let max_a = completed.iter().map(|r| r.act).max().unwrap_or(1);
                                        let act_span = if min_a == max_a {
                                            format!("in Act {min_a}")
                                        } else {
                                            format!("in Acts {min_a}–{max_a}")
                                        };
                                        format!(
                                            "✓ Completed Earlier ({} {act_span}) — Click to {}",
                                            completed.len(),
                                            if app.bonus_drawer_completed_expanded {
                                                "collapse"
                                            } else {
                                                "expand"
                                            }
                                        )
                                    };
                                    Frame::new()
                                        .fill(BG_WELL)
                                        .stroke(Stroke::new(1.0, BORDER_V04))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            let cw = (body_w - 34.0).max(160.0);
                                            ui.set_width(cw);
                                            let arrow = if app.bonus_drawer_completed_expanded {
                                                "▾"
                                            } else {
                                                "▸"
                                            };
                                            let hdr = ui
                                                .horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{arrow}  {comp_acts_summary}"
                                                        ))
                                                        .strong()
                                                        .size(12.0)
                                                        .color(GREEN_TXT),
                                                    );
                                                })
                                                .response
                                                .interact(Sense::click())
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if hdr.clicked() {
                                                app.bonus_drawer_completed_expanded =
                                                    !app.bonus_drawer_completed_expanded;
                                            }

                                            if app.bonus_drawer_completed_expanded {
                                                ui.add_space(6.0);
                                                if completed.is_empty() {
                                                    ui.label(
                                                        RichText::new(
                                                            "No campaign bonuses checked off yet.",
                                                        )
                                                        .size(11.5)
                                                        .color(INK_DIM),
                                                    );
                                                } else {
                                                    for row in &completed {
                                                        render_drawer_bonus_row(
                                                            ui,
                                                            cw,
                                                            row,
                                                            true,
                                                            &mut toggle_req,
                                                        );
                                                    }
                                                }
                                            }
                                        });
                                });
                        });
                });
        });

    if let Some((bonus_id, claimed)) = toggle_req {
        app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
            build_id: app.session.active_build_id.clone(),
            bonus_id,
            claimed,
            now_ms: now_unix_ms(),
        });
    }
    if close_req {
        app.bonus_drawer_open = false;
    }
}

fn render_drawer_bonus_row(
    ui: &mut egui::Ui,
    width: f32,
    row: &'static BonusCatalogRow,
    done: bool,
    toggle_req: &mut Option<(String, bool)>,
) {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x1C, 0x26, 0x3B)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            let inner_w = (width - 24.0).max(140.0);
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let mut checked = done;
                if ui.checkbox(&mut checked, "").changed() {
                    *toggle_req = Some((row.id.to_string(), checked));
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new(format!("Act {}", row.act))
                                .strong()
                                .size(12.5)
                                .color(BRAND),
                        );
                        ui.label(
                            RichText::new(row.reward_summary)
                                .strong()
                                .size(12.5)
                                .color(if done { INK_MUTED } else { INK }),
                        );
                    });
                    ui.label(RichText::new(row.label).size(11.0).color(INK_MUTED));
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if row.requires_right_click {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 30))
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Right-click in game")
                                        .strong()
                                        .size(10.5)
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

// ============================================================================
// C8: QUIET SETTINGS GEAR POPOVER
// ============================================================================

/// Renders the `C8` Quiet Settings Gear Popover anchored top-right below the
/// Settings gear button, matching `V04-Popover-Settings-1280x820.png`.
pub fn render_settings_popover(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.settings_popover_open {
        return;
    }

    let screen = ctx.content_rect();
    let pop_w = 480.0_f32.min((screen.width() - 32.0).max(320.0));
    let pop_pos = pos2(
        (screen.right() - pop_w - 16.0).max(16.0),
        screen.top() + 54.0,
    );
    let busy_install = app.updater.install_in_progress();

    let mut close_req = false;
    let mut apply_paths_req = false;
    let mut auto_detect_req = false;
    let mut check_updates_req = false;
    let mut next_trade_settings: Option<nem_poe2_core::Trade2Settings> = None;
    let mut open_edit_bracket = false;
    let mut restore_starters_req = false;
    let mut start_rename: Option<(String, String)> = None;
    let mut commit_rename = false;
    let mut cancel_rename = false;
    let mut start_delete: Option<String> = None;
    let mut confirm_delete: Option<String> = None;
    let mut cancel_delete = false;

    // Transparent outside-click catcher so clicking anywhere outside the popover dismisses it.
    let area_resp = egui::Area::new(egui::Id::unique("v04_settings_popover"))
        .order(Order::Foreground)
        .fixed_pos(pop_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(BG_BASE)
                .stroke(Stroke::new(1.0, BORDER_HI))
                .corner_radius(CornerRadius::same(10))
                .shadow(egui::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 190),
                })
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    let inner_w = (pop_w - 2.0).max(280.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // Header bar (`Settings` + `Done`).
                    Frame::new()
                        .fill(BG_TOPBAR)
                        .stroke(Stroke::new(1.0, BORDER_V04))
                        .corner_radius(CornerRadius {
                            nw: 9,
                            ne: 9,
                            sw: 0,
                            se: 0,
                        })
                        .inner_margin(Margin::symmetric(14, 11))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 28.0).max(200.0));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Settings").strong().size(14.0).color(INK));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let done_btn = egui::Button::new(
                                            RichText::new("Done")
                                                .strong()
                                                .size(11.0)
                                                .color(INK_MUTED),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::new(1.0, BORDER_HI))
                                        .corner_radius(CornerRadius::same(5))
                                        .min_size(vec2(48.0, 24.0));
                                        if ui
                                            .add(done_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            close_req = true;
                                        }
                                    },
                                );
                            });
                        });

                    // Body.
                    Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .inner_margin(Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            let body_w = (inner_w - 28.0).max(200.0);
                            ui.set_width(body_w);
                            ui.set_max_width(body_w);
                            ui.spacing_mut().item_spacing.y = 10.0;

                            // 1. PoE 2 Client.txt Path (Read-Only) with middle-ellipsis preview (`V-N1`).
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.label(
                                    RichText::new("POE 2 CLIENT.TXT PATH (READ-ONLY)")
                                        .strong()
                                        .size(10.5)
                                        .color(INK_MUTED),
                                );
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let edit_w = (body_w - 134.0).max(140.0);
                                    if app.settings_editing_client_log
                                        || app.settings_client_log_input.trim().is_empty()
                                    {
                                        let log_edit = ui.add(
                                            egui::TextEdit::singleline(
                                                &mut app.settings_client_log_input,
                                            )
                                            .id_salt("v04_settings_client_log_edit")
                                            .font(egui::FontId::monospace(11.0))
                                            .desired_width(edit_w)
                                            .hint_text("Path to Path of Exile 2\\logs\\Client.txt"),
                                        );
                                        let enter_pressed =
                                            ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        if log_edit.lost_focus() {
                                            app.settings_editing_client_log = false;
                                            app.settings_focus_client_log_once = false;
                                            if enter_pressed {
                                                apply_paths_req = true;
                                            }
                                            ui.ctx().request_repaint();
                                        } else if log_edit.gained_focus() || log_edit.has_focus() {
                                            app.settings_editing_client_log = true;
                                        }
                                        if app.settings_focus_client_log_once {
                                            log_edit.request_focus();
                                            app.settings_focus_client_log_once = false;
                                        }
                                    } else if render_middle_ellipsized_path_field(
                                        ui,
                                        edit_w,
                                        &app.settings_client_log_input,
                                        !busy_install,
                                    ) {
                                        app.settings_editing_client_log = true;
                                        app.settings_focus_client_log_once = true;
                                        ui.ctx().request_repaint();
                                    }
                                    if settings_ghost_btn(ui, "Browse", !busy_install).clicked()
                                        && let Some(file) = rfd::FileDialog::new()
                                            .set_title("Locate Path of Exile 2 logs\\Client.txt")
                                            .add_filter("Log file", &["txt"])
                                            .pick_file()
                                    {
                                        app.settings_client_log_input = file.display().to_string();
                                        app.settings_editing_client_log = false;
                                        app.settings_focus_client_log_once = false;
                                        apply_paths_req = true;
                                    }
                                    if settings_ghost_btn(ui, "Auto", !busy_install)
                                        .on_hover_text(
                                            "Auto-detect Client.txt via Steam or standalone",
                                        )
                                        .clicked()
                                    {
                                        app.settings_editing_client_log = false;
                                        app.settings_focus_client_log_once = false;
                                        auto_detect_req = true;
                                    }
                                });
                            });

                            // 2. PoE 2 Filter Folder with middle-ellipsis preview.
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.label(
                                    RichText::new("POE 2 FILTER FOLDER")
                                        .strong()
                                        .size(10.5)
                                        .color(INK_MUTED),
                                );
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let edit_w = (body_w - 72.0).max(160.0);
                                    if app.settings_editing_poe2_dir
                                        || app.settings_poe2_dir_input.trim().is_empty()
                                    {
                                        let dir_edit = ui.add(
                                            egui::TextEdit::singleline(
                                                &mut app.settings_poe2_dir_input,
                                            )
                                            .id_salt("v04_settings_poe2_dir_edit")
                                            .font(egui::FontId::monospace(11.0))
                                            .desired_width(edit_w)
                                            .hint_text("Documents\\My Games\\Path of Exile 2"),
                                        );
                                        let enter_pressed =
                                            ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        if dir_edit.lost_focus() {
                                            app.settings_editing_poe2_dir = false;
                                            app.settings_focus_poe2_dir_once = false;
                                            if enter_pressed {
                                                apply_paths_req = true;
                                            }
                                            ui.ctx().request_repaint();
                                        } else if dir_edit.gained_focus() || dir_edit.has_focus() {
                                            app.settings_editing_poe2_dir = true;
                                        }
                                        if app.settings_focus_poe2_dir_once {
                                            dir_edit.request_focus();
                                            app.settings_focus_poe2_dir_once = false;
                                        }
                                    } else if render_middle_ellipsized_path_field(
                                        ui,
                                        edit_w,
                                        &app.settings_poe2_dir_input,
                                        !busy_install,
                                    ) {
                                        app.settings_editing_poe2_dir = true;
                                        app.settings_focus_poe2_dir_once = true;
                                        ui.ctx().request_repaint();
                                    }
                                    if settings_ghost_btn(ui, "Browse", !busy_install).clicked()
                                        && let Some(dir) = rfd::FileDialog::new()
                                            .set_title(
                                                "Choose Documents\\My Games\\Path of Exile 2",
                                            )
                                            .pick_folder()
                                    {
                                        app.settings_poe2_dir_input = dir.display().to_string();
                                        app.settings_editing_poe2_dir = false;
                                        app.settings_focus_poe2_dir_once = false;
                                        apply_paths_req = true;
                                    }
                                });
                            });

                            // 3. Two-column Active Trade2 League & Seller Status.
                            let mut ts = app.session.trade2_settings.clone();
                            let mut ts_changed = false;
                            let col_w = ((body_w - 10.0) * 0.5).floor().max(120.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        RichText::new("ACTIVE TRADE2 LEAGUE")
                                            .strong()
                                            .size(10.5)
                                            .color(INK_MUTED),
                                    );
                                    egui::ComboBox::from_id_salt("v04_settings_league_combo")
                                        .selected_text(ts.effective_league())
                                        .width(col_w)
                                        .show_ui(ui, |ui| {
                                            for league in VERIFIED_TRADE2_LEAGUES {
                                                let active = ts
                                                    .effective_league()
                                                    .eq_ignore_ascii_case(league);
                                                if ui.selectable_label(active, league).clicked() {
                                                    ts.league = league.to_string();
                                                    ts_changed = true;
                                                }
                                            }
                                        });
                                });
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        RichText::new("SELLER STATUS")
                                            .strong()
                                            .size(10.5)
                                            .color(INK_MUTED),
                                    );
                                    egui::ComboBox::from_id_salt("v04_settings_status_combo")
                                        .selected_text(ts.status.display_label())
                                        .width(col_w)
                                        .show_ui(ui, |ui| {
                                            for st in Trade2Status::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut ts.status,
                                                        st,
                                                        st.display_label(),
                                                    )
                                                    .changed()
                                                {
                                                    ts_changed = true;
                                                }
                                            }
                                        });
                                });
                            });
                            if ts_changed {
                                next_trade_settings = Some(ts);
                            }

                            // 4. Quiet Build Library management row (Rename / Edit Bracket / Delete / Restore).
                            let active_build = app
                                .session
                                .active_build()
                                .map(|b| (b.id.clone(), b.name.clone()));
                            let missing_starters = app.session.missing_starter_build_count();
                            let (sep_r, _) =
                                ui.allocate_exact_size(vec2(body_w, 1.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep_r.left_center(), sep_r.right_center()],
                                Stroke::new(1.0, BORDER_V04),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("BUILD:").strong().size(10.5).color(INK_DIM),
                                );
                                if let Some((bid, bname)) = &active_build {
                                    if app.renaming_build_id.as_deref() == Some(bid.as_str()) {
                                        let r = ui.add(
                                            egui::TextEdit::singleline(&mut app.rename_build_input)
                                                .desired_width(160.0)
                                                .char_limit(48),
                                        );
                                        if r.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
                                            commit_rename = true;
                                        }
                                        if theme::accent_button(
                                            ui,
                                            "Save",
                                            GREEN,
                                            GREEN_SOFT,
                                            GREEN,
                                            !busy_install,
                                        )
                                        .clicked()
                                        {
                                            commit_rename = true;
                                        }
                                        if ui.small_button("Cancel").clicked() {
                                            cancel_rename = true;
                                        }
                                    } else if app.confirm_delete_build_id.as_deref()
                                        == Some(bid.as_str())
                                    {
                                        ui.label(
                                            RichText::new("Delete active build?")
                                                .strong()
                                                .size(11.0)
                                                .color(RED),
                                        );
                                        if theme::accent_button(
                                            ui,
                                            "Confirm",
                                            RED,
                                            RED_SOFT,
                                            RED,
                                            !busy_install,
                                        )
                                        .clicked()
                                        {
                                            confirm_delete = Some(bid.clone());
                                        }
                                        if ui.small_button("Cancel").clicked() {
                                            cancel_delete = true;
                                        }
                                    } else {
                                        if settings_ghost_btn(ui, "Rename", !busy_install).clicked()
                                        {
                                            start_rename = Some((bid.clone(), bname.clone()));
                                        }
                                        if settings_ghost_btn(ui, "Edit Bracket", !busy_install)
                                            .clicked()
                                        {
                                            open_edit_bracket = true;
                                        }
                                        if settings_ghost_btn(ui, "Delete", !busy_install).clicked()
                                        {
                                            start_delete = Some(bid.clone());
                                        }
                                    }
                                }
                                if missing_starters > 0
                                    && settings_ghost_btn(
                                        ui,
                                        &format!("Restore Starters ({missing_starters})"),
                                        !busy_install,
                                    )
                                    .clicked()
                                {
                                    restore_starters_req = true;
                                }
                            });

                            // 5. Footer divider + Option A1 Self-Updater status & Check Updates CTA.
                            let (sep2, _) =
                                ui.allocate_exact_size(vec2(body_w, 1.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep2.left_center(), sep2.right_center()],
                                Stroke::new(1.0, BORDER_V04),
                            );
                            ui.horizontal(|ui| {
                                let (status_text, status_col) = match &app.updater.status {
                                    UpdateStatus::Idle | UpdateStatus::UpToDate => {
                                        (format!("✓ Up to date (v{CURRENT_VERSION})"), GREEN_TXT)
                                    }
                                    UpdateStatus::Checking { .. } => {
                                        (updater::STATUS_CHECKING.to_string(), CYAN_V04)
                                    }
                                    UpdateStatus::Available(info) => (
                                        format!("v{} available — open Update pill", info.version),
                                        BRAND,
                                    ),
                                    UpdateStatus::Downloading { info, progress } => (
                                        format!(
                                            "Downloading v{} ({})",
                                            info.version,
                                            progress.format_label()
                                        ),
                                        CYAN_V04,
                                    ),
                                    UpdateStatus::Verifying { .. } => {
                                        (updater::STATUS_VERIFYING.to_string(), CYAN_V04)
                                    }
                                    UpdateStatus::ReadyToInstall { info, .. } => {
                                        (format!("v{} verified & ready", info.version), GREEN_TXT)
                                    }
                                    UpdateStatus::Installing { .. } => {
                                        (updater::STATUS_INSTALLING.to_string(), BRAND)
                                    }
                                    UpdateStatus::Error { .. } => {
                                        ("Update check failed — retry".to_string(), RED)
                                    }
                                };
                                ui.label(RichText::new(status_text).size(11.5).color(status_col));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let can_check = !app.updater.is_busy();
                                        let chk_btn = egui::Button::new(
                                            RichText::new("Check Updates")
                                                .strong()
                                                .size(11.5)
                                                .color(if can_check {
                                                    Color32::from_rgb(0x7D, 0xE6, 0xFC)
                                                } else {
                                                    INK_DIM
                                                }),
                                        )
                                        .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
                                        .stroke(Stroke::new(
                                            1.0,
                                            if can_check { CYAN_V04 } else { BORDER_V04 },
                                        ))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(vec2(104.0, 26.0));
                                        if ui
                                            .add_enabled(can_check, chk_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            check_updates_req = true;
                                        }
                                    },
                                );
                            });
                        });
                });
        });

    // Outside click dismisses popover (ignoring clicks inside the popover or on the top-right gear button).
    let pop_rect = area_resp.response.rect;
    let gear_zone = Rect::from_min_max(
        pos2(screen.right() - 56.0, screen.top()),
        pos2(screen.right(), screen.top() + 54.0),
    );
    if ctx.input(|i| i.pointer.any_pressed())
        && let Some(ptr) = ctx.input(|i| i.pointer.interact_pos())
        && !pop_rect.contains(ptr)
        && !gear_zone.contains(ptr)
        && !ctx.any_popup_open()
    {
        close_req = true;
    }

    if let Some(ts) = next_trade_settings {
        app.update_trade2_settings(ts);
    }
    if auto_detect_req {
        app.auto_detect_client_log();
    } else if apply_paths_req {
        app.apply_paths_from_settings();
    }
    if check_updates_req {
        app.updater.start_check(true);
    }
    if let Some((bid, bname)) = start_rename {
        app.confirm_delete_build_id = None;
        app.renaming_build_id = Some(bid);
        app.rename_build_input = bname;
    }
    if commit_rename {
        let _ = app.commit_inline_build_rename();
    }
    if cancel_rename {
        app.renaming_build_id = None;
        app.rename_build_input.clear();
    }
    if let Some(bid) = start_delete {
        app.renaming_build_id = None;
        app.confirm_delete_build_id = Some(bid);
    }
    if let Some(bid) = confirm_delete {
        app.confirm_delete_build(bid);
    }
    if cancel_delete {
        app.confirm_delete_build_id = None;
    }
    if open_edit_bracket {
        app.open_import_modal(ImportModalTab::EditBracket);
    }
    if restore_starters_req {
        app.restore_starter_builds();
    }
    if close_req {
        app.close_settings_popover();
    }
}

/// Middle-ellipsizes a filesystem path so both the leading root and the trailing
/// filename (`...\logs\Client.txt`) remain readable inside fixed-width fields (`V-N1`).
#[must_use]
pub fn middle_ellipsis_path(path: &str, max_chars: usize) -> String {
    let trimmed = path.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return trimmed.to_string();
    }
    let sep = if trimmed.contains('\\') { '\\' } else { '/' };
    let tail_budget = ((max_chars - 3) * 3) / 5;
    let tail_preferred = if let Some(last_sep) = trimmed.rfind(sep) {
        let from_last = &trimmed[last_sep..];
        let from_parent = trimmed[..last_sep]
            .rfind(sep)
            .map(|p| &trimmed[p..])
            .filter(|s| s.chars().count() <= tail_budget);
        from_parent.unwrap_or(from_last)
    } else {
        ""
    };

    let tail: String = if !tail_preferred.is_empty()
        && tail_preferred.chars().count() <= max_chars.saturating_sub(6)
    {
        tail_preferred.to_string()
    } else {
        let take_tail = tail_budget.max(10).min(chars.len());
        chars[chars.len() - take_tail..].iter().collect()
    };

    let tail_len = tail.chars().count();
    let head_len = max_chars.saturating_sub(3 + tail_len).max(3);
    let head: String = chars.iter().take(head_len).collect();
    let head_clean = head.trim_end_matches(sep);
    format!("{head_clean}...{tail}")
}

fn render_middle_ellipsized_path_field(
    ui: &mut egui::Ui,
    width: f32,
    full_path: &str,
    enabled: bool,
) -> bool {
    let max_chars = ((width - 14.0) / 6.7).floor().clamp(24.0, 96.0) as usize;
    let display = middle_ellipsis_path(full_path, max_chars);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    let hovered = enabled && resp.hovered();
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), BG_WELL);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, if hovered { CYAN_V04 } else { BORDER_HI }),
        StrokeKind::Inside,
    );
    let clip = painter.with_clip_rect(rect.shrink2(vec2(7.0, 1.0)).intersect(ui.clip_rect()));
    clip.text(
        pos2(rect.left() + 7.0, rect.center().y),
        Align2::LEFT_CENTER,
        display,
        egui::FontId::monospace(11.0),
        if enabled { INK } else { INK_DIM },
    );
    let resp = resp.on_hover_text(format!("{full_path}\nClick to edit path"));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::Text).clicked()
    } else {
        false
    }
}

fn settings_ghost_btn(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().size(11.0).color(if enabled {
        INK_MUTED
    } else {
        INK_DIM
    }))
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::new(1.0, BORDER_HI))
    .corner_radius(CornerRadius::same(5))
    .min_size(vec2(0.0, 24.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

// ============================================================================
// BUILD IMPORT & INLINE BRACKET EDITOR MODAL
// ============================================================================

/// Renders the Build Import & Editor Modal when `app.import_modal_open` is true.
pub fn render_import_modal(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.import_modal_open {
        return;
    }
    let busy_install = app.updater.install_in_progress();
    let mut open = app.import_modal_open;

    let active_has_raw_ggg = app
        .session
        .active_build()
        .is_some_and(|b| b.raw_ggg_doc.is_some());
    let bracket_label = app
        .session
        .active_build()
        .and_then(|b| b.brackets.get(app.selected_bracket_idx))
        .map(|bk| format!("Lv {}-{}", bk.min_level, bk.max_level))
        .unwrap_or_else(|| "Current".to_string());

    egui::Window::new("Build Import & Inline Bracket Editor")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([660.0, 500.0])
        .show(ctx, |ui| {
            ui.label(
                RichText::new("Zero web scraping · Official GGG .build JSON + PoB2 Share Code + inline bracket editor")
                    .size(11.5)
                    .color(INK_MUTED),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                if theme::seg_button(
                    ui,
                    "GGG .build JSON",
                    app.import_modal_tab == ImportModalTab::GggBuild,
                    BRAND,
                ) {
                    app.import_modal_tab = ImportModalTab::GggBuild;
                    app.import_modal_feedback = None;
                }
                if theme::seg_button(
                    ui,
                    "PoB2 Share Code",
                    app.import_modal_tab == ImportModalTab::Pob2,
                    CYAN,
                ) {
                    app.import_modal_tab = ImportModalTab::Pob2;
                    app.import_modal_feedback = None;
                }
                if theme::seg_button(
                    ui,
                    &format!("Edit Current Bracket ({bracket_label})"),
                    app.import_modal_tab == ImportModalTab::EditBracket,
                    GOLD,
                ) {
                    app.sync_edit_buffers_from_selected_bracket();
                    app.import_modal_tab = ImportModalTab::EditBracket;
                    app.import_modal_feedback = None;
                }
            });
            ui.add_space(10.0);

            match app.import_modal_tab {
                ImportModalTab::GggBuild => {
                    theme::plate_frame(CYAN).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("BUILDPLANNER\\*.BUILD DISCOVERY (1-CLICK IMPORT)")
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(CYAN),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Rescan").clicked() {
                                        app.rescan_build_planner_dir();
                                    }
                                },
                            );
                        });
                        if app.discovered_build_files.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "No .build files found in {}\\BuildPlanner\\. Export from Maxroll/PoE 2 Build Planner and click Rescan, or Browse below.",
                                    app.paths.poe2_user_dir.display()
                                ))
                                .size(11.0)
                                .color(INK_MUTED),
                            );
                        } else {
                            let files = app.discovered_build_files.clone();
                            let mut import_path: Option<std::path::PathBuf> = None;
                            ScrollArea::vertical()
                                .id_salt("build_planner_discovered_scroll")
                                .max_height(105.0)
                                .show(ui, |ui| {
                                    for file in &files {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&file.filename)
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(INK),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "({:.1} KiB)",
                                                    file.byte_len as f64 / 1024.0
                                                ))
                                                .monospace()
                                                .size(10.5)
                                                .color(INK_DIM),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if theme::accent_button(
                                                        ui,
                                                        "Import",
                                                        CYAN,
                                                        CYAN_SOFT,
                                                        CYAN,
                                                        !busy_install,
                                                    )
                                                    .clicked()
                                                    {
                                                        import_path = Some(file.path.clone());
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                            if let Some(p) = import_path {
                                app.import_ggg_build_from_file(&p);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Or paste/browse an official PoE 2 1.0 BuildPlanner\\*.build JSON file (<= 2 MiB):",
                        )
                        .size(11.5)
                        .color(INK_SECONDARY),
                    );
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("ggg_import_scroll")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut app.import_ggg_input)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_rows(6)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("{\"name\": \"...\", \"ascendancy\": \"...\", \"passives\": [...], \"skills\": [...]}"),
                            );
                        });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Load .build File...").clicked()
                            && let Some(path) = rfd::FileDialog::new()
                                .set_title("Open GGG BuildPlanner .build JSON")
                                .set_directory(app.paths.poe2_user_dir.join("BuildPlanner"))
                                .add_filter("GGG Build", &["build", "json"])
                                .pick_file()
                        {
                            match std::fs::read_to_string(&path) {
                                Ok(raw) => {
                                    app.import_ggg_input = raw;
                                    app.import_modal_feedback = Some((
                                        format!("Loaded {}. Click Import .build JSON.", path.display()),
                                        false,
                                    ));
                                }
                                Err(err) => {
                                    app.import_modal_feedback =
                                        Some((format!("Could not read file: {err}"), true));
                                }
                            }
                        }
                        if theme::primary_button(ui, "Import .build JSON", !busy_install).clicked()
                        {
                            app.import_ggg_build_from_text();
                        }
                        if theme::accent_button(
                            ui,
                            "Re-Export Active Pack to BuildPlanner\\",
                            CYAN,
                            CYAN_SOFT,
                            CYAN,
                            !busy_install && active_has_raw_ggg,
                        )
                        .clicked()
                        {
                            app.export_active_ggg_build();
                        }
                    });
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(if active_has_raw_ggg { GREEN_SOFT } else { GOLD_SOFT })
                        .stroke(Stroke::new(1.0, if active_has_raw_ggg { GREEN } else { GOLD }))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            let note = if active_has_raw_ggg {
                                "Active build carries an imported GGG .build source document and can be safely re-exported to BuildPlanner\\Nem-<slug>.build (with .bak backup)."
                            } else {
                                "Re-export requires a build pack originally imported from an official GGG .build JSON source. Hand-authored bundled packs disable re-export so fake numeric GGG IDs are never fabricated."
                            };
                            ui.label(
                                RichText::new(note)
                                    .size(11.5)
                                    .color(if active_has_raw_ggg { GREEN } else { GOLD }),
                            );
                        });
                }
                ImportModalTab::Pob2 => {
                    ui.label(
                        RichText::new(
                            "Paste a Path of Building Community (PoE 2) share code. Bounded zlib decompression (<= 4 MiB) + DTD-free XML parsing extracts skill links, passive milestones, and notes.",
                        )
                        .size(12.0)
                        .color(INK_SECONDARY),
                    );
                    ui.add_space(6.0);
                    ScrollArea::vertical()
                        .id_salt("pob2_import_scroll")
                        .max_height(210.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut app.import_pob2_input)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_rows(10)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("eNr... (Paste PoB2 share code here)"),
                            );
                        });
                    ui.add_space(8.0);
                    if theme::primary_button(ui, "Parse PoB2 Share Code", !busy_install).clicked() {
                        app.import_pob2_from_text();
                    }
                }
                ImportModalTab::EditBracket => {
                    ui.label(
                        RichText::new(format!("VENDOR REGEX ({bracket_label})"))
                            .monospace()
                            .size(11.0)
                            .color(BRONZE),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut app.edit_regex_buf)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("BRACKET COACHING NOTE ({bracket_label})"))
                            .monospace()
                            .size(11.0)
                            .color(BRONZE),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut app.edit_notes_buf)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(10.0);
                    if theme::primary_button(ui, "Save Bracket Changes", !busy_install).clicked() {
                        app.save_inline_bracket_edits();
                    }
                }
            }

            if let Some((msg, is_err)) = &app.import_modal_feedback {
                ui.add_space(8.0);
                Frame::new()
                    .fill(if *is_err { RED_SOFT } else { BG_OBSIDIAN })
                    .stroke(Stroke::new(1.0, if *is_err { RED } else { BRAND_SOFT }))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(msg)
                                .size(11.5)
                                .color(if *is_err { RED } else { GREEN }),
                        );
                    });
            }
        });

    app.import_modal_open = open;
}

#[allow(dead_code)]
fn _unused_imports_guard() {
    let _ = (
        BG_ELEVATED,
        BORDER,
        BORDER_STRONG,
        GOLD_V04,
        StrokeKind::Inside,
    );
}

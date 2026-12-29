//! Overlays, drawers, popovers, and modal windows for `Nem PoE2 Companion` (`v0.4.0`):
//! 1. `C7` Campaign Permanent Bonuses Slide-Over Drawer (replaces Tab 4)
//! 2. `C8` Quiet Settings Gear Popover (replaces Tab 6)
//! 3. Build Import & Inline Bracket Editor Modal (`GGG .build JSON`, `PoB2 Share Code`,
//!    `Edit Current Bracket`)

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Order, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, pos2, vec2,
};
use std::collections::BTreeMap;

use nem_poe2_core::{
    BONUS_CATALOG, BonusCatalogRow, CAMPAIGN_QUEST_CHOICES, CampaignQuestChoiceDef, GearSlot,
    GearSlotPriority, ManualStatOffset, SessionEvent, SkillLink, Trade2Currency, Trade2Status,
    VERIFIED_TRADE2_LEAGUES, evaluate_bracket_gem_floor, evaluate_single_gem_floor,
    resolve_display_act,
};

use crate::app::{CompanionApp, ImportModalTab, LoadoutActionModal, now_unix_ms};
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
    let mut quest_choice_req: Option<(String, Option<String>)> = None;

    let active_build_id = app.session.active_build_id.clone();
    let recommended_quests: BTreeMap<String, String> = app
        .session
        .active_build()
        .map(|b| b.recommended_quest_choices.clone())
        .unwrap_or_default();
    let chosen_quests: BTreeMap<String, String> = app
        .session
        .quest_choices_for(&active_build_id)
        .cloned()
        .unwrap_or_default();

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
                                                &recommended_quests,
                                                &chosen_quests,
                                                &mut toggle_req,
                                                &mut quest_choice_req,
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
                                                            &recommended_quests,
                                                            &chosen_quests,
                                                            &mut toggle_req,
                                                            &mut quest_choice_req,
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
    if let Some((choice_id, option_id)) = quest_choice_req {
        app.dispatch_session_event(SessionEvent::SetCampaignQuestChoice {
            build_id: app.session.active_build_id.clone(),
            choice_id,
            option_id,
        });
    }
    if close_req {
        app.bonus_drawer_open = false;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_drawer_bonus_row(
    ui: &mut egui::Ui,
    width: f32,
    row: &'static BonusCatalogRow,
    done: bool,
    recommended_quests: &BTreeMap<String, String>,
    chosen_quests: &BTreeMap<String, String>,
    toggle_req: &mut Option<(String, bool)>,
    quest_choice_req: &mut Option<(String, Option<String>)>,
) {
    let attached_choices: Vec<&'static CampaignQuestChoiceDef> = CAMPAIGN_QUEST_CHOICES
        .iter()
        .filter(|c| c.parent_bonus_id == row.id)
        .collect();
    let venom_needs_pick = row.id == "b10" && done && !chosen_quests.contains_key("venom_crypts");

    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(
            1.0,
            if venom_needs_pick {
                GOLD_V04
            } else {
                Color32::from_rgb(0x1C, 0x26, 0x3B)
            },
        ))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            let inner_w = (width - 24.0).max(140.0);
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let mut checked = done;
                if ui.checkbox(&mut checked, "").changed() {
                    *toggle_req = Some((row.id.to_string(), checked));
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal_wrapped(|ui| {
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
                        if venom_needs_pick {
                            theme::tag_badge(
                                ui,
                                "Claimed — pick option",
                                GOLD_TXT,
                                GOLD_SOFT,
                                GOLD_V04,
                            );
                        }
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

            // Verified Campaign Quest Choices attached to `b10` (Act 3 Venom Crypts) or `b12` (5 Act 4 choices).
            if !attached_choices.is_empty() {
                for choice in attached_choices {
                    let chosen = chosen_quests.get(choice.id).map(String::as_str);
                    let rec = recommended_quests.get(choice.id).map(String::as_str);
                    Frame::new()
                        .fill(BG_OBSIDIAN)
                        .stroke(Stroke::new(1.0, BORDER_V04))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 18.0).max(120.0));
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(choice.quest_name)
                                        .strong()
                                        .size(11.0)
                                        .color(CYAN_V04),
                                );
                                if chosen.is_some() {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Clear").clicked() {
                                                *quest_choice_req =
                                                    Some((choice.id.to_string(), None));
                                            }
                                        },
                                    );
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                for opt in choice.options {
                                    let is_selected = chosen == Some(opt.id);
                                    let is_rec = rec.is_some_and(|r| {
                                        r.eq_ignore_ascii_case(opt.id)
                                            || r.eq_ignore_ascii_case(opt.short_label)
                                            || r.eq_ignore_ascii_case(opt.label)
                                    });
                                    let btn_lbl = if is_rec {
                                        format!("★ {}", opt.short_label)
                                    } else {
                                        opt.short_label.to_string()
                                    };
                                    let btn = egui::Button::new(
                                        RichText::new(btn_lbl).strong().size(10.5).color(
                                            if is_selected {
                                                INK
                                            } else if is_rec {
                                                GOLD_TXT
                                            } else {
                                                INK_MUTED
                                            },
                                        ),
                                    )
                                    .fill(if is_selected {
                                        Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 46)
                                    } else {
                                        BG_WELL
                                    })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if is_selected {
                                            GREEN
                                        } else if is_rec {
                                            GOLD_V04
                                        } else {
                                            BORDER_V04
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(4));
                                    if ui
                                        .add(btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(opt.label)
                                        .clicked()
                                    {
                                        *quest_choice_req =
                                            Some((choice.id.to_string(), Some(opt.id.to_string())));
                                    }
                                }
                            });
                        });
                }
            }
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

                            // 3b. R10 Buyout Currency (all 12 verified currencies), Max Gold Fee (`fee.max`),
                            //     and Str/Dex/Int attribute requirement cap toggle (`req_filters.str/dex/int`).
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        RichText::new("BUYOUT CURRENCY")
                                            .strong()
                                            .size(10.5)
                                            .color(INK_MUTED),
                                    );
                                    egui::ComboBox::from_id_salt("v05_settings_currency_combo")
                                        .selected_text(ts.max_buyout_currency.display_label())
                                        .width(col_w)
                                        .show_ui(ui, |ui| {
                                            for cur in Trade2Currency::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut ts.max_buyout_currency,
                                                        cur,
                                                        cur.display_label(),
                                                    )
                                                    .changed()
                                                {
                                                    ts_changed = true;
                                                }
                                            }
                                        });
                                });
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        RichText::new("MAX GOLD FEE (INSTANT BUYOUT)")
                                            .strong()
                                            .size(10.5)
                                            .color(INK_MUTED),
                                    );
                                    let fee_resp = ui.add(
                                        egui::TextEdit::singleline(
                                            &mut app.settings_trade_max_fee_input,
                                        )
                                        .desired_width(col_w)
                                        .hint_text("e.g. 50000 (blank = no cap)"),
                                    );
                                    if fee_resp.changed() {
                                        let parsed = app
                                            .settings_trade_max_fee_input
                                            .trim()
                                            .parse::<u32>()
                                            .ok()
                                            .filter(|&v| v > 0);
                                        if ts.max_gold_fee != parsed {
                                            ts.max_gold_fee = parsed;
                                            ts_changed = true;
                                        }
                                    }
                                });
                            });
                            if ui
                                .checkbox(
                                    &mut ts.cap_req_attributes,
                                    RichText::new(
                                        "Cap Trade2 Str / Dex / Int requirements to Character Stat Tally",
                                    )
                                    .size(11.0)
                                    .color(INK_SECONDARY),
                                )
                                .changed()
                            {
                                ts_changed = true;
                            }
                            if ts_changed {
                                next_trade_settings = Some(ts);
                            }

                            // 4. Footer divider + Option A1 Self-Updater status & Check Updates CTA.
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
                    "Maxroll URL",
                    app.import_modal_tab == ImportModalTab::MaxrollUrl,
                    CYAN,
                ) {
                    app.import_modal_tab = ImportModalTab::MaxrollUrl;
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
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut app.import_pob2_load_gear,
                        RichText::new("Also load PoB2 reference gear into Paper Doll (opt-in)")
                            .size(11.5)
                            .color(INK_SECONDARY),
                    );
                    ui.add_space(6.0);
                    if theme::primary_button(ui, "Parse PoB2 Share Code", !busy_install).clicked() {
                        app.import_pob2_from_text();
                    }
                }
                ImportModalTab::MaxrollUrl => {
                    ui.label(
                        RichText::new(
                            "Paste a public Maxroll PoE 2 Planner or Build Guide URL (strictly user-initiated HTTPS fetch, zero background scraping, 5-minute local profile cache):",
                        )
                        .size(12.0)
                        .color(INK_SECONDARY),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.import_maxroll_url_input)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://maxroll.gg/poe2/planner/<id> or .../build-guides/<slug>"),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Imports click-by-click passive history, ADR-0006 hover-only +5 attribute hints, leveling skill steps, slot priorities, reference gear, and recommended Act 3–4 quest choices.",
                        )
                        .size(11.0)
                        .color(INK_MUTED),
                    );
                    ui.add_space(8.0);
                    let btn_label = if app.maxroll_importing {
                        "Importing Maxroll Build..."
                    } else {
                        "Import Maxroll URL"
                    };
                    if theme::primary_button(
                        ui,
                        btn_label,
                        !busy_install && !app.maxroll_importing,
                    )
                    .clicked()
                    {
                        app.import_maxroll_from_url(ctx);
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

// ============================================================================
// V0.5.0 LOADOUT ACTION MODAL (Rename / New Blank / Bind / Import JSON / Delete)
// ============================================================================

const POE2_CLASSES: &[&str] = &[
    "Ranger",
    "Huntress",
    "Shadow",
    "Monk",
    "Warrior",
    "Marauder",
    "Witch",
    "Sorceress",
    "Mercenary",
    "Duelist",
    "Druid",
    "Templar",
];

pub fn render_loadout_action_modal(app: &mut CompanionApp, ctx: &egui::Context) {
    let Some(mut modal) = app.loadout_action_modal.clone() else {
        return;
    };
    let mut keep_open = true;
    let mut clear_modal = false;

    let title = match &modal {
        LoadoutActionModal::Rename { .. } => "Rename Build Loadout",
        LoadoutActionModal::NewBlank { .. } => "New Blank Build Loadout",
        LoadoutActionModal::BindCharacter { .. } => "Bind PoE 2 Character",
        LoadoutActionModal::ImportJson { .. } => "Import Build Loadout JSON",
        LoadoutActionModal::ConfirmDelete { .. } => "Delete Build Loadout",
    };

    egui::Window::new(title)
        .id(egui::Id::unique("v05_loadout_action_modal"))
        .collapsible(false)
        .resizable(false)
        .default_width(440.0)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .open(&mut keep_open)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            match &mut modal {
                LoadoutActionModal::Rename { build_id, input } => {
                    ui.label(RichText::new("Build display name:").size(12.0).color(INK_MUTED));
                    let resp = ui.add(
                        egui::TextEdit::singleline(input)
                            .desired_width(380.0)
                            .char_limit(48),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if (theme::primary_button(ui, "Save Name", true).clicked() || enter)
                            && !input.trim().is_empty()
                        {
                            app.renaming_build_id = Some(build_id.clone());
                            app.rename_build_input = input.clone();
                            if app.commit_inline_build_rename() {
                                clear_modal = true;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            clear_modal = true;
                        }
                    });
                }
                LoadoutActionModal::NewBlank {
                    name,
                    class_name,
                    ascendancy,
                } => {
                    ui.label(RichText::new("Loadout name:").size(12.0).color(INK_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(name)
                            .desired_width(380.0)
                            .char_limit(48)
                            .hint_text("My League Starter"),
                    );
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Base Class:").size(12.0).color(INK_MUTED));
                        egui::ComboBox::from_id_salt("v05_new_blank_class")
                            .selected_text(class_name.as_str())
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                for &cls in POE2_CLASSES {
                                    ui.selectable_value(class_name, cls.to_string(), cls);
                                }
                            });
                    });
                    ui.label(
                        RichText::new("Ascendancy (optional):")
                            .size(12.0)
                            .color(INK_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(ascendancy)
                            .desired_width(240.0)
                            .char_limit(32)
                            .hint_text("e.g. Deadeye, Assassin, Spirit Walker"),
                    );
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Create Blank Loadout", true).clicked() {
                            let asc = if ascendancy.trim().is_empty() {
                                None
                            } else {
                                Some(ascendancy.trim().to_string())
                            };
                            app.create_blank_build(name.clone(), class_name.clone(), asc);
                            clear_modal = true;
                        }
                        if ui.button("Cancel").clicked() {
                            clear_modal = true;
                        }
                    });
                }
                LoadoutActionModal::BindCharacter { build_id, input } => {
                    ui.label(
                        RichText::new(
                            "Bind this build to a PoE 2 character name (leave empty to unbind):",
                        )
                        .size(12.0)
                        .color(INK_MUTED),
                    );
                    let resp = ui.add(
                        egui::TextEdit::singleline(input)
                            .desired_width(380.0)
                            .char_limit(40)
                            .hint_text("Exact in-game character name"),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Save Binding", true).clicked() || enter {
                            let opt = if input.trim().is_empty() {
                                None
                            } else {
                                Some(input.clone())
                            };
                            app.bind_character_to_build(build_id.clone(), opt);
                            clear_modal = true;
                        }
                        if ui.button("Unbind").clicked() {
                            app.bind_character_to_build(build_id.clone(), None);
                            clear_modal = true;
                        }
                        if ui.button("Cancel").clicked() {
                            clear_modal = true;
                        }
                    });
                }
                LoadoutActionModal::ImportJson { text, error } => {
                    ui.label(
                        RichText::new("Paste a plan-only Build Loadout JSON envelope or load a .json file (<= 2 MiB):")
                            .size(11.5)
                            .color(INK_MUTED),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Load .json File...").clicked()
                            && let Some(path) = rfd::FileDialog::new()
                                .set_title("Import Build Loadout JSON")
                                .add_filter("Build Loadout JSON", &["json"])
                                .pick_file()
                        {
                            match std::fs::read(&path) {
                                Ok(bytes) => match app.import_build_loadout_json_bytes(&bytes) {
                                    Ok(_) => clear_modal = true,
                                    Err(err) => *error = Some(err),
                                },
                                Err(err) => *error = Some(format!("Could not read file: {err}")),
                            }
                        }
                    });
                    ScrollArea::vertical()
                        .id_salt("v05_import_json_scroll")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(text)
                                    .font(egui::FontId::monospace(10.5))
                                    .desired_rows(7)
                                    .desired_width(400.0)
                                    .hint_text("{\"schema_version\": 1, \"format\": \"nem-poe2-build-loadout\", ...}"),
                            );
                        });
                    if let Some(err) = error {
                        ui.label(RichText::new(err.as_str()).size(11.5).color(RED));
                    }
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Import JSON", !text.trim().is_empty())
                            .clicked()
                        {
                            match app.import_build_loadout_json_bytes(text.as_bytes()) {
                                Ok(_) => clear_modal = true,
                                Err(err) => *error = Some(err),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            clear_modal = true;
                        }
                    });
                }
                LoadoutActionModal::ConfirmDelete {
                    build_id,
                    build_name,
                } => {
                    ui.label(
                        RichText::new(format!(
                            "Delete '{build_name}' and all its saved progress, equipped gear, offsets, and bonus tracking?"
                        ))
                        .size(12.0)
                        .color(INK),
                    );
                    ui.label(
                        RichText::new(
                            "Bundled starters can always be recovered via ⋯ -> Restore Starters.",
                        )
                        .size(11.0)
                        .color(INK_MUTED),
                    );
                    ui.horizontal(|ui| {
                        if theme::accent_button(ui, "Delete Build", RED, RED_SOFT, RED, true)
                            .clicked()
                        {
                            app.confirm_delete_build(build_id.clone());
                            clear_modal = true;
                        }
                        if ui.button("Cancel").clicked() {
                            clear_modal = true;
                        }
                    });
                }
            }
        });

    if !keep_open || clear_modal {
        app.loadout_action_modal = None;
    } else {
        app.loadout_action_modal = Some(modal);
    }
}

// ============================================================================
// V0.5.0 ADDITIVE ± OFFSET POPOVER (LEFT COMMAND RAIL)
// ============================================================================

pub fn render_offset_popover(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.offset_popover_open {
        return;
    }
    let build_id = app.session.active_build_id.clone();
    if build_id.is_empty() {
        app.offset_popover_open = false;
        return;
    }
    let mut offset: ManualStatOffset = app.session.manual_stat_offset_for(&build_id);
    let mut changed = false;
    let mut reset_req = false;
    let mut close_req = false;

    let screen = ctx.content_rect();
    let pos = pos2(
        (screen.left() + 230.0).min(screen.right() - 280.0),
        screen.top() + 120.0,
    );

    egui::Area::new(egui::Id::unique("v05_offset_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(BG_BASE)
                .stroke(Stroke::new(1.0, BORDER_HI))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(248.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Additive ± Stat Offsets")
                                .strong()
                                .size(12.5)
                                .color(INK),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Done").clicked() {
                                close_req = true;
                            }
                        });
                    });
                    ui.label(
                        RichText::new(
                            "Add jewels, temporary buffs, or missing gear deltas on top of your Character Stat Tally.",
                        )
                        .size(10.5)
                        .color(INK_MUTED),
                    );

                    for (label, val) in [
                        ("Strength", &mut offset.str_offset),
                        ("Dexterity", &mut offset.dex_offset),
                        ("Intelligence", &mut offset.int_offset),
                        ("Fire Res %", &mut offset.fire_res_offset),
                        ("Cold Res %", &mut offset.cold_res_offset),
                        ("Lightning Res %", &mut offset.lightning_res_offset),
                        ("Chaos Res %", &mut offset.chaos_res_offset),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(label).size(11.0).color(INK_SECONDARY));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add(egui::DragValue::new(val).speed(1).range(-500..=500)).changed() {
                                    changed = true;
                                }
                            });
                        });
                    }

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if theme::accent_button(
                            ui,
                            "Reset to 0",
                            GOLD_TXT,
                            GOLD_SOFT,
                            GOLD,
                            !offset.is_zero(),
                        )
                        .clicked()
                        {
                            reset_req = true;
                        }
                    });
                });
        });

    if reset_req {
        app.dispatch_session_event(SessionEvent::ResetManualStatOffset { build_id });
        app.set_toast("Reset manual stat offsets to 0.", false);
    } else if changed {
        app.dispatch_session_event(SessionEvent::SetManualStatOffset { build_id, offset });
    }
    if close_req {
        app.offset_popover_open = false;
    }
}

// ============================================================================
// V0.5.0 EDIT STAGE DRAWER (Ticket 03 foundation, expanded in Ticket 04)
// ============================================================================

pub fn render_edit_stage_drawer(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.edit_stage_drawer_open {
        return;
    }
    let Some(mut draft) = app.edit_stage_draft.clone() else {
        app.edit_stage_drawer_open = false;
        return;
    };
    let build_id = app.session.active_build_id.clone();
    let stage_idx = app.selected_bracket_idx;
    let can_merge_next = app.session.active_build().is_some_and(|b| {
        if stage_idx + 1 >= b.brackets.len() {
            return false;
        }
        let a = &b.brackets[stage_idx];
        let next = &b.brackets[stage_idx + 1];
        a.max_level.saturating_add(1) == next.min_level
            && nem_poe2_core::infer_act_from_bracket(a)
                == nem_poe2_core::infer_act_from_bracket(next)
    });

    let screen = ctx.content_rect();
    let drawer_w = 500.0_f32.min((screen.width() - 32.0).max(320.0));
    let drawer_rect = Rect::from_min_max(pos2(screen.right() - drawer_w, screen.top()), screen.max);

    let mut close_req = false;
    let mut save_req = false;
    let mut split_req: Option<u8> = None;
    let mut merge_req = false;

    egui::Area::new(egui::Id::unique("v05_edit_stage_backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(3, 5, 10, 175));
            if resp.clicked()
                && let Some(pos) = resp.interact_pointer_pos()
                && !drawer_rect.contains(pos)
            {
                close_req = true;
            }
        });

    egui::Area::new(egui::Id::unique("v05_edit_stage_panel"))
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

                    Frame::new()
                        .fill(BG_TOPBAR)
                        .stroke(Stroke::new(1.0, BORDER_V04))
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 32.0).max(200.0));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Edit Stage · {} (Lv {}-{})",
                                        draft.act_hint, draft.min_level, draft.max_level
                                    ))
                                    .strong()
                                    .size(14.5)
                                    .color(INK),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Close").clicked() {
                                            close_req = true;
                                        }
                                        if theme::primary_button(ui, "Save Stage", true).clicked() {
                                            save_req = true;
                                        }
                                    },
                                );
                            });
                        });

                    Frame::new()
                        .fill(BG_BASE)
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            let body_w = (inner_w - 32.0).max(200.0);
                            let body_h = (inner_h - 68.0).max(160.0);
                            ui.set_min_size(vec2(body_w, body_h));
                            ui.set_max_size(vec2(body_w, body_h));
                            ScrollArea::vertical()
                                .id_salt("v05_edit_stage_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width((body_w - 8.0).max(180.0));
                                    ui.spacing_mut().item_spacing.y = 8.0;

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Act / Label:")
                                                .size(11.5)
                                                .color(INK_MUTED),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(&mut draft.act_hint)
                                                .desired_width(150.0),
                                        );
                                        ui.label(RichText::new("Lv:").size(11.5).color(INK_MUTED));
                                        ui.add(
                                            egui::DragValue::new(&mut draft.min_level)
                                                .range(1..=100),
                                        );
                                        ui.label("-");
                                        ui.add(
                                            egui::DragValue::new(&mut draft.max_level)
                                                .range(1..=100),
                                        );
                                    });

                                    // Live Gem Attribute Floor preview for this draft!
                                    let preview_lv = draft.max_level.max(draft.min_level).max(1);
                                    let draft_floor =
                                        evaluate_bracket_gem_floor(&draft, preview_lv);
                                    Frame::new()
                                        .fill(BG_WELL)
                                        .stroke(Stroke::new(
                                            1.0,
                                            if draft_floor.has_unknown_gems() {
                                                GOLD_V04
                                            } else {
                                                BORDER_V04
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.set_width((body_w - 28.0).max(160.0));
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Live Gem Floor (Lv {preview_lv}): S{} D{} I{}",
                                                        draft_floor.str_req,
                                                        draft_floor.dex_req,
                                                        draft_floor.int_req
                                                    ))
                                                    .monospace()
                                                    .strong()
                                                    .size(10.5)
                                                    .color(CYAN_V04),
                                                );
                                                if !draft_floor.unknown_gems.is_empty() {
                                                    theme::tag_badge(
                                                        ui,
                                                        &format!(
                                                            "Unknown: {}",
                                                            draft_floor.unknown_gems.join(", ")
                                                        ),
                                                        GOLD_TXT,
                                                        GOLD_SOFT,
                                                        GOLD_V04,
                                                    );
                                                }
                                            });
                                        });

                                    // Active Skill Gems & Supports Editor.
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("ACTIVE SKILL GEMS & SUPPORTS")
                                                .strong()
                                                .size(10.5)
                                                .color(BRAND),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("+ Add Skill").clicked() {
                                                    draft.skill_links.push(SkillLink {
                                                        primary_gem: String::new(),
                                                        support_gems: Vec::new(),
                                                        note: None,
                                                        change_tag: None,
                                                    });
                                                }
                                            },
                                        );
                                    });
                                    let mut remove_skill_idx: Option<usize> = None;
                                    for (idx, link) in draft.skill_links.iter_mut().enumerate() {
                                        let is_primary_unknown = !link.primary_gem.trim().is_empty()
                                            && evaluate_single_gem_floor(
                                                &link.primary_gem,
                                                preview_lv,
                                                false,
                                            )
                                            .is_none();
                                        Frame::new()
                                            .fill(BG_WELL)
                                            .stroke(Stroke::new(1.0, BORDER_V04))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(8, 5))
                                            .show(ui, |ui| {
                                                ui.set_width((body_w - 28.0).max(160.0));
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Skill:")
                                                            .size(10.5)
                                                            .color(INK_MUTED),
                                                    );
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut link.primary_gem,
                                                        )
                                                        .id_salt(("v05_edit_skill_p", idx))
                                                        .desired_width(180.0),
                                                    );
                                                    if is_primary_unknown {
                                                        theme::tag_badge(
                                                            ui,
                                                            "Unknown",
                                                            GOLD_TXT,
                                                            GOLD_SOFT,
                                                            GOLD_V04,
                                                        );
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui.small_button("×").clicked() {
                                                                remove_skill_idx = Some(idx);
                                                            }
                                                        },
                                                    );
                                                });
                                                let mut sup_csv = link.support_gems.join(", ");
                                                let sup_resp = ui.add(
                                                    egui::TextEdit::singleline(&mut sup_csv)
                                                        .id_salt(("v05_edit_skill_s", idx))
                                                        .desired_width((body_w - 44.0).max(150.0))
                                                        .hint_text(
                                                            "Supports (comma-separated, e.g. Rapid Attacks I, Martial Tempo)",
                                                        ),
                                                );
                                                if sup_resp.changed() {
                                                    link.support_gems = sup_csv
                                                        .split(',')
                                                        .map(|s| s.trim().to_string())
                                                        .filter(|s| !s.is_empty())
                                                        .collect();
                                                }
                                                let unk_sups: Vec<&str> = link
                                                    .support_gems
                                                    .iter()
                                                    .filter(|s| {
                                                        evaluate_single_gem_floor(
                                                            s, preview_lv, true,
                                                        )
                                                        .is_none()
                                                    })
                                                    .map(String::as_str)
                                                    .collect();
                                                if !unk_sups.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "⚠ Unknown support: {}",
                                                            unk_sups.join(", ")
                                                        ))
                                                        .size(9.5)
                                                        .color(GOLD_TXT),
                                                    );
                                                }
                                            });
                                    }
                                    if let Some(i) = remove_skill_idx {
                                        draft.skill_links.remove(i);
                                    }

                                    // Spirit Gems Editor.
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("SPIRIT GEMS")
                                                .strong()
                                                .size(10.5)
                                                .color(CYAN_V04),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("+ Add Spirit").clicked() {
                                                    draft.spirit_gems.push(String::new());
                                                }
                                            },
                                        );
                                    });
                                    let mut remove_spirit_idx: Option<usize> = None;
                                    for (idx, sp) in draft.spirit_gems.iter_mut().enumerate() {
                                        let unk = !sp.trim().is_empty()
                                            && evaluate_single_gem_floor(sp, preview_lv, false)
                                                .is_none();
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(sp)
                                                    .id_salt(("v05_edit_spirit", idx))
                                                    .desired_width(220.0)
                                                    .hint_text("e.g. Herald of Ice"),
                                            );
                                            if unk {
                                                theme::tag_badge(
                                                    ui,
                                                    "Unknown",
                                                    GOLD_TXT,
                                                    GOLD_SOFT,
                                                    GOLD_V04,
                                                );
                                            }
                                            if ui.small_button("×").clicked() {
                                                remove_spirit_idx = Some(idx);
                                            }
                                        });
                                    }
                                    if let Some(i) = remove_spirit_idx {
                                        draft.spirit_gems.remove(i);
                                    }

                                    // Gear Priority Ladders (#1-#6) + Base/Implicit Advice Editor.
                                    ui.separator();
                                    ui.label(
                                        RichText::new("GEAR PRIORITY LADDER (#1–#6) & BASE ADVICE")
                                            .strong()
                                            .size(10.5)
                                            .color(BRAND),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                        for &slot in &GearSlot::ALL {
                                            if theme::seg_button(
                                                ui,
                                                slot.display_name(),
                                                app.edit_stage_selected_slot == slot,
                                                BRAND,
                                            ) {
                                                app.edit_stage_selected_slot = slot;
                                            }
                                        }
                                    });
                                    let sel_slot = app.edit_stage_selected_slot;
                                    if !draft.gear_priorities.iter().any(|g| g.slot == sel_slot) {
                                        draft.gear_priorities.push(GearSlotPriority {
                                            slot: sel_slot,
                                            recommended_base: None,
                                            base_implicit_advice: None,
                                            ranked_stats: Vec::new(),
                                            leveling_unique: None,
                                        });
                                    }
                                    if let Some(gp) = draft
                                        .gear_priorities
                                        .iter_mut()
                                        .find(|g| g.slot == sel_slot)
                                    {
                                        while gp.ranked_stats.len() < 6 {
                                            gp.ranked_stats.push(String::new());
                                        }
                                        let mut rec_base =
                                            gp.recommended_base.clone().unwrap_or_default();
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Base:")
                                                    .size(10.5)
                                                    .color(INK_MUTED),
                                            );
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut rec_base)
                                                        .id_salt(("v05_edit_base", sel_slot))
                                                        .desired_width(160.0),
                                                )
                                                .changed()
                                            {
                                                gp.recommended_base =
                                                    (!rec_base.trim().is_empty())
                                                        .then_some(rec_base);
                                            }
                                            let mut uniq =
                                                gp.leveling_unique.clone().unwrap_or_default();
                                            ui.label(
                                                RichText::new("Unique:")
                                                    .size(10.5)
                                                    .color(INK_MUTED),
                                            );
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut uniq)
                                                        .id_salt(("v05_edit_uniq", sel_slot))
                                                        .desired_width(120.0),
                                                )
                                                .changed()
                                            {
                                                gp.leveling_unique =
                                                    (!uniq.trim().is_empty()).then_some(uniq);
                                            }
                                        });

                                        let mut advice =
                                            gp.base_implicit_advice.clone().unwrap_or_default();
                                        ui.label(
                                            RichText::new("Base / Implicit Advice:")
                                                .size(10.5)
                                                .color(INK_MUTED),
                                        );
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut advice)
                                                    .id_salt(("v05_edit_advice", sel_slot))
                                                    .desired_width((body_w - 20.0).max(160.0)),
                                            )
                                            .changed()
                                        {
                                            gp.base_implicit_advice =
                                                (!advice.trim().is_empty()).then_some(advice);
                                        }

                                        for idx in 0..6 {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("#{}", idx + 1))
                                                        .monospace()
                                                        .strong()
                                                        .size(10.5)
                                                        .color(if idx < 3 {
                                                            BRAND
                                                        } else {
                                                            INK_DIM
                                                        }),
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut gp.ranked_stats[idx],
                                                    )
                                                    .id_salt(("v05_edit_stat", sel_slot, idx))
                                                    .desired_width((body_w - 50.0).max(150.0)),
                                                );
                                            });
                                        }
                                    }

                                    ui.separator();
                                    ui.label(
                                        RichText::new("Vendor Search Regex:")
                                            .strong()
                                            .size(11.0)
                                            .color(INK_MUTED),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut draft.vendor_regex)
                                            .font(egui::FontId::monospace(11.0))
                                            .desired_width(body_w - 16.0),
                                    );

                                    ui.label(
                                        RichText::new("Coaching Notes:")
                                            .strong()
                                            .size(11.0)
                                            .color(INK_MUTED),
                                    );
                                    ui.add(
                                        egui::TextEdit::multiline(&mut draft.notes)
                                            .desired_rows(4)
                                            .desired_width(body_w - 16.0),
                                    );

                                    ui.separator();
                                    ui.label(
                                        RichText::new("STAGE STRUCTURE (SPLIT / MERGE)")
                                            .strong()
                                            .size(10.5)
                                            .color(BRONZE),
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Split at level:")
                                                .size(11.5)
                                                .color(INK_MUTED),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut app.edit_stage_split_level_input,
                                            )
                                            .desired_width(48.0),
                                        );
                                        let parsed_split = app
                                            .edit_stage_split_level_input
                                            .trim()
                                            .parse::<u8>()
                                            .ok();
                                        let can_split = parsed_split.is_some_and(|lv| {
                                            lv > draft.min_level && lv <= draft.max_level
                                        });
                                        if theme::accent_button(
                                            ui,
                                            "Split Stage",
                                            CYAN,
                                            CYAN_SOFT,
                                            CYAN,
                                            can_split,
                                        )
                                        .clicked()
                                            && let Some(lv) = parsed_split
                                        {
                                            split_req = Some(lv);
                                        }
                                        if theme::accent_button(
                                            ui,
                                            "Merge With Next",
                                            GOLD_TXT,
                                            GOLD_SOFT,
                                            GOLD,
                                            can_merge_next,
                                        )
                                        .clicked()
                                        {
                                            merge_req = true;
                                        }
                                    });
                                });
                        });
                });
        });

    if save_req {
        draft
            .skill_links
            .retain(|l| !l.primary_gem.trim().is_empty());
        draft.spirit_gems.retain(|s| !s.trim().is_empty());
        for gp in &mut draft.gear_priorities {
            gp.ranked_stats.retain(|s| !s.trim().is_empty());
        }
        app.dispatch_session_event(SessionEvent::UpdateStage {
            build_id,
            stage_idx,
            stage: draft,
        });
        app.sync_edit_buffers_from_selected_bracket();
        app.refresh_slot_regex_builder_for_current_bracket(false);
        app.set_toast("Saved stage changes.", false);
        app.edit_stage_drawer_open = false;
        app.edit_stage_draft = None;
    } else if let Some(lv) = split_req {
        app.dispatch_session_event(SessionEvent::SplitStage {
            build_id,
            stage_idx,
            split_level: lv,
        });
        app.clamp_selected_indices();
        app.set_toast(format!("Split stage at Lv {lv}."), false);
        app.edit_stage_drawer_open = false;
        app.edit_stage_draft = None;
    } else if merge_req {
        app.dispatch_session_event(SessionEvent::MergeAdjacentStages {
            build_id,
            first_stage_idx: stage_idx,
        });
        app.clamp_selected_indices();
        app.set_toast("Merged adjacent same-Act stages.", false);
        app.edit_stage_drawer_open = false;
        app.edit_stage_draft = None;
    } else if close_req {
        app.edit_stage_drawer_open = false;
        app.edit_stage_draft = None;
    } else {
        app.edit_stage_draft = Some(draft);
    }
}

// ============================================================================
// V0.5.0 OPT-IN LOAD POB2 REFERENCE GEAR CONFIRMATION MODAL (TICKET 06)
// ============================================================================

pub fn render_pob2_gear_confirm_modal(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.pob2_gear_confirm_open {
        return;
    }
    let build_id = app.session.active_build_id.clone();
    let conflicts = app
        .session
        .pob2_reference_gear_conflicts(&build_id, app.selected_bracket_idx);
    let slot_count = app
        .session
        .pob2_reference_gear_for(&build_id, app.selected_bracket_idx)
        .map(|(_, m)| m.len())
        .unwrap_or(0);

    let mut open = true;
    let mut confirm_req = false;
    let mut cancel_req = false;

    egui::Window::new("Load PoB2 Reference Gear")
        .id(egui::Id::unique("v05_pob2_gear_confirm_modal"))
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new(format!(
                    "Load {slot_count} PoB2 reference gear slot(s) into the Paper Doll for this stage?"
                ))
                .strong()
                .size(12.5)
                .color(INK),
            );
            if !conflicts.is_empty() {
                let conflict_names: Vec<&str> =
                    conflicts.iter().map(|s| s.display_name()).collect();
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "The following live equipped slots will be overwritten: {}. Untouched slots stay preserved unless cleared below.",
                            conflict_names.join(", ")
                        ))
                        .size(11.5)
                        .color(GOLD_TXT),
                    )
                    .wrap(),
                );
            }
            ui.checkbox(
                &mut app.pob2_gear_clear_others,
                RichText::new("Clear other slots first")
                    .size(11.5)
                    .color(INK_SECONDARY),
            );
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Load PoB2 Gear", slot_count > 0).clicked() {
                    confirm_req = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel_req = true;
                }
            });
        });

    if confirm_req {
        let clear_others = app.pob2_gear_clear_others;
        let _ = app.apply_load_pob2_reference_gear(clear_others);
    } else if cancel_req || !open {
        app.pob2_gear_confirm_open = false;
    }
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

//! All UI views for `Nem PoE2 Companion`:
//! - Obsidian Forge top bar + 3px 5-spectrum bar + Option A1 Update Drawer
//! - Persistent Partner Bar
//! - Tab 1: `Leveling Guide`
//! - Tab 2: `Campaign Bonuses` (16-row catalog + exact KPI summary tiles)
//! - Tab 3: `Co-Op Loot Filter` (Co-Op/Solo, buckets, audio toggle, base picker, preview, block view)
//! - Tab 4: `Co-Op & Settings` (slot selector, AppPaths, Host-only firewall note, Option A1 updater)
//! - Always-on-Top Compact Mini-Bar (`1240x46`)

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui, vec2,
};
pub use nem_poe2_core::infer_act_from_bracket;
use nem_poe2_core::{
    ActSource, BONUS_CATALOG, EquippedSlot, EquippedSlotEvaluation, GearSlot, GemAttribute,
    PlayerSlot, RegexMatchMode, SessionEvent, SlotUpgradeGrade, Trade2Currency, Trade2Status,
    VERIFIED_TRADE2_LEAGUES, WeaponSet, base_hint_to_tokens, bonus_by_id,
    canonicalize_legacy_build_id, catalog_totals, count_bracket_gem_attributes, gem_attribute,
    resolve_display_act, sanitize_display_name, stat_phrase_to_token, unique_callout_to_token,
    validate_poe2_regex,
};
use nem_poe2_filter::{FilterMode, SoundMode};

use crate::app::{AppTab, CompanionApp, FilterTierChoice, ImportModalTab, now_unix_ms};
use crate::self_update::InstallCapability;
use crate::self_update_config::CURRENT_VERSION;
use crate::theme::{
    self, BG_BASE, BG_ELEVATED, BG_OBSIDIAN, BG_PLATE_ALT, BG_STAGE, BG_VOID, BLUE, BLUE_SOFT,
    BORDER, BORDER_STRONG, BRAND, BRAND_SOFT, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GREEN,
    GREEN_SOFT, INK, INK_DIM, INK_MUTED, INK_SECONDARY, PURPLE, PURPLE_SOFT, RED, RED_SOFT,
};
use crate::tree_canvas;
use crate::updater::{self, UpdateStatus};
use crate::window_mode::WindowMode;

/// Renders the full second-monitor companion window (`1280x820`).
pub fn render_full_shell(app: &mut CompanionApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    app.handle_gear_paste_event(&ctx);
    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG_BASE).inner_margin(Margin::ZERO))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // 3px 5-Spectrum Obsidian Forge accent bar.
            theme::paint_spectrum_bar(ui);

            // Top titlebar + live status + updater pill + LAN/Mini-Bar buttons.
            render_titlebar(app, ui, &ctx);

            // Inline Option A1 Update Drawer (anchored below titlebar when open).
            render_update_drawer(app, ui, &ctx);

            // Persistent Co-Op Partner Bar.
            render_partner_bar(app, ui);

            // Four-tab navigation strip.
            render_tab_strip(app, ui);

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

            // Main workspace body: Tab 2 (Passive Tree) owns its own full-viewport
            // canvas + scrollable rail without an outer ScrollArea fighting wheel zoom.
            if app.active_tab == AppTab::PassiveTree {
                Frame::new()
                    .fill(BG_BASE)
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        tree_canvas::render_passive_tree_tab(app, ui);
                    });
            } else if app.active_tab == AppTab::GearAndTrade {
                Frame::new()
                    .fill(BG_VOID)
                    .inner_margin(Margin {
                        left: 16,
                        right: 16,
                        top: 8,
                        bottom: 10,
                    })
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let content_w = (ui.available_width() - 2.0).floor().max(240.0);
                                ui.set_max_width(content_w);
                                ui.spacing_mut().item_spacing.y = 10.0;
                                crate::gear_doll::render_gear_and_trade_tab(app, ui, &ctx);
                            });
                    });
            } else {
                Frame::new()
                    .fill(BG_BASE)
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let content_w = (ui.available_width() - 2.0).floor().max(200.0);
                                ui.set_max_width(content_w);
                                ui.spacing_mut().item_spacing.y = 10.0;
                                match app.active_tab {
                                    AppTab::LevelingGuide => {
                                        render_leveling_guide_tab(app, ui, &ctx)
                                    }
                                    AppTab::PassiveTree => {}
                                    AppTab::GearAndTrade => {
                                        crate::gear_doll::render_gear_and_trade_tab(app, ui, &ctx)
                                    }
                                    AppTab::CampaignBonuses => render_campaign_bonuses_tab(app, ui),
                                    AppTab::CoOpLootFilter => render_loot_filter_tab(app, ui, &ctx),
                                    AppTab::CoOpSettings => render_settings_tab(app, ui, &ctx),
                                }
                            });
                    });
            }
        });
}

fn render_titlebar(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let busy_install = app.updater.install_in_progress();
    Frame::new()
        .fill(BG_OBSIDIAN)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::symmetric(16, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(RichText::new("NEM-POE2-").strong().size(17.0).color(INK));
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("COMPANION").strong().size(17.0).color(BRAND));
                ui.spacing_mut().item_spacing.x = 10.0;

                if app.workers.is_tailer_running() {
                    theme::tag_badge(ui, "CLIENT.TXT LIVE · PoE 2 1.0", GREEN, GREEN_SOFT, GREEN);
                } else {
                    theme::tag_badge(ui, "CLIENT.TXT OFFLINE", GOLD, GOLD_SOFT, GOLD);
                }
                ui.label(
                    RichText::new(format!("v{CURRENT_VERSION}"))
                        .monospace()
                        .size(11.0)
                        .color(INK_DIM),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    if theme::primary_button(ui, "Always-on-Top Mini-Bar", !busy_install).clicked()
                    {
                        app.toggle_window_mode(ctx);
                    }

                    let lan_label = match (&app.lan_ui.active_pin, app.lan_ui.hosting) {
                        (Some(pin), true) => format!("LAN PIN {pin}"),
                        _ if app.lan_ui.connected_peer.is_some() => "LAN Synced".to_string(),
                        _ => "LAN Co-Op".to_string(),
                    };
                    if theme::accent_button(ui, &lan_label, CYAN, CYAN_SOFT, CYAN, !busy_install)
                        .clicked()
                    {
                        app.lan_modal_open = true;
                    }

                    // Option A1 Update Pill when an update or error is active.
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
}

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
        .fill(BG_BASE)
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
                                        // Suppress Retry strictly when !can_retry (e.g., RollbackFailed).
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

fn render_partner_bar(app: &mut CompanionApp, ui: &mut Ui) {
    let busy_install = app.updater.install_in_progress();
    let local_slot = app.session.local_player_slot;
    let is_solo = canonicalize_legacy_build_id(&app.session.active_build_id) == "ice_shot_deadeye";
    let local_accent = if is_solo {
        BLUE
    } else if local_slot == PlayerSlot::David {
        PURPLE
    } else {
        CYAN
    };
    let local_display_name = app.session.effective_local_name().to_string();
    let partner_display_name = app.session.effective_partner_name().to_string();
    let partner_heading = if partner_display_name.eq_ignore_ascii_case("Partner") {
        partner_display_name.clone()
    } else {
        format!("{partner_display_name} (Partner)")
    };
    let local_build_name = app
        .session
        .active_build()
        .map(|b| b.name.clone())
        .unwrap_or_else(|| "No Build Selected".to_string());
    let local_char = app
        .session
        .local_status
        .character_name
        .clone()
        .unwrap_or_else(|| "Awaiting log".to_string());
    let local_zone = app
        .session
        .local_status
        .friendly_zone
        .clone()
        .or_else(|| app.session.local_status.zone_id.clone())
        .unwrap_or_else(|| "Unknown Zone".to_string());
    let local_level = app.session.local_status.level;
    let local_area_lvl = app.session.local_status.area_level;

    let remote = app.session.remote_status.clone();

    Frame::new()
        .fill(BG_PLATE_ALT)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            let total_w = ui.available_width();
            let compact = total_w < 1100.0;
            let (name_cap, build_cap, partner_cap, remote_build_cap) = if compact {
                (12usize, 16usize, 12usize, 12usize)
            } else {
                (18usize, 26usize, 18usize, 18usize)
            };
            ui.set_width(total_w);
            ui.columns(3, |cols| {
                // Left: Local Player.
                theme::plate_frame(local_accent).show(&mut cols[0], |ui| {
                    let inner_w = (ui.available_width() - 2.0).max(100.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        let short_local = truncate_build_label(&local_display_name, name_cap);
                        let name_resp =
                            ui.label(RichText::new(&short_local).strong().size(13.0).color(INK));
                        if short_local != local_display_name {
                            name_resp.on_hover_text(&local_display_name);
                        }
                        let short_build = truncate_build_label(&local_build_name, build_cap);
                        let badge_resp = ui.scope(|ui| {
                            theme::tag_badge(
                                ui,
                                &short_build,
                                local_accent,
                                if is_solo { BLUE_SOFT } else { PURPLE_SOFT },
                                local_accent,
                            );
                        });
                        if short_build != local_build_name {
                            badge_resp.response.on_hover_text(&local_build_name);
                        }
                    });
                    let area_str = local_area_lvl
                        .map(|al| format!(" · Area Lv {al}"))
                        .unwrap_or_default();
                    let detail_line =
                        format!("{local_char} · {local_zone}{area_str} · Lv {local_level}");
                    ui.add(
                        egui::Label::new(RichText::new(&detail_line).size(11.5).color(INK_MUTED))
                            .truncate(),
                    )
                    .on_hover_text(&detail_line);
                });

                // Center: LAN Bridge / PIN Control.
                cols[1].vertical_centered(|ui| {
                    let bridge_btn_label = if let Some(pin) = &app.lan_ui.active_pin
                        && app.lan_ui.hosting
                    {
                        if app.lan_ui.connected_peer.is_some() {
                            format!("LAN PIN {pin} · Peer Synced")
                        } else {
                            format!("Hosting PIN {pin} · Waiting")
                        }
                    } else if app.lan_ui.connected_peer.is_some() {
                        "LAN Joined · Synced".to_string()
                    } else {
                        "Start / Join LAN Co-Op".to_string()
                    };
                    let (fg, bg, border) = if app.lan_ui.connected_peer.is_some() {
                        (CYAN, CYAN_SOFT, CYAN)
                    } else if app.lan_ui.hosting {
                        (BRAND, BRAND_SOFT, BRAND)
                    } else {
                        (INK_MUTED, BG_OBSIDIAN, BORDER_STRONG)
                    };
                    if theme::accent_button(ui, &bridge_btn_label, fg, bg, border, !busy_install)
                        .clicked()
                    {
                        app.lan_modal_open = true;
                    }
                    let sync_text = match (&remote, app.lan_ui.connected_peer.is_some()) {
                        (Some(r), true) => {
                            let same = r.friendly_zone.is_some()
                                && r.friendly_zone == app.session.local_status.friendly_zone;
                            if same {
                                "Same Zone · LWW Synced"
                            } else {
                                "Connected · Live Sync Active"
                            }
                        }
                        (None, true) => "Peer Connected · Awaiting Status",
                        _ if app.lan_ui.hosting => "Host Listening (Private LAN)",
                        _ => "Offline / Solo Mode",
                    };
                    ui.label(
                        RichText::new(sync_text)
                            .monospace()
                            .size(10.5)
                            .color(INK_DIM),
                    );
                });

                // Right: Co-Op Partner + 1-click Push .filter.
                theme::plate_frame(CYAN).show(&mut cols[2], |ui| {
                    let inner_w = (ui.available_width() - 2.0).max(100.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        let short_partner = truncate_build_label(&partner_heading, partner_cap);
                        let p_resp =
                            ui.label(RichText::new(&short_partner).strong().size(13.0).color(INK));
                        if short_partner != partner_heading {
                            p_resp.on_hover_text(&partner_heading);
                        }
                        if let Some(r) = &remote {
                            let full_bname = r.build_name.as_deref().unwrap_or("Connected");
                            let short_bname = truncate_build_label(full_bname, remote_build_cap);
                            let b_resp = ui.scope(|ui| {
                                theme::tag_badge(ui, &short_bname, CYAN, CYAN_SOFT, CYAN);
                            });
                            if short_bname != full_bname {
                                b_resp.response.on_hover_text(full_bname);
                            }
                        } else if !compact {
                            theme::tag_badge(ui, "Not Connected", INK_DIM, BG_STAGE, BORDER);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::accent_button(
                                ui,
                                "Push .filter",
                                CYAN,
                                CYAN_SOFT,
                                CYAN,
                                !busy_install,
                            )
                            .clicked()
                            {
                                app.push_filter_to_peer();
                            }
                        });
                    });
                    let remote_line = match &remote {
                        Some(r) => {
                            let zone = r
                                .friendly_zone
                                .as_deref()
                                .or(r.zone_id.as_deref())
                                .unwrap_or("Unknown Zone");
                            format!(
                                "{} · {} · Lv {}",
                                r.character_name.as_deref().unwrap_or(&partner_display_name),
                                zone,
                                r.level
                            )
                        }
                        None => "Connect via 4-digit LAN PIN to sync live zone, bonuses & filters."
                            .to_string(),
                    };
                    ui.add(
                        egui::Label::new(RichText::new(&remote_line).size(11.5).color(INK_MUTED))
                            .truncate(),
                    )
                    .on_hover_text(&remote_line);
                });
            });
        });
}

fn partner_slot_for(local: PlayerSlot) -> PlayerSlot {
    match local {
        PlayerSlot::David => PlayerSlot::Dj,
        PlayerSlot::Dj => PlayerSlot::David,
    }
}

fn is_lan_partner_connected(app: &CompanionApp) -> bool {
    app.lan_ui.connected_peer.is_some()
}

fn render_tab_strip(app: &mut CompanionApp, ui: &mut Ui) {
    let local_done = app.session.active_build_claimed_bonus_count();
    let mode_tag = match app.filter_mode {
        FilterMode::CoOp => "CO-OP",
        FilterMode::Solo => "SOLO",
    };

    Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let compact = ui.available_width() < 1180.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let tabs = if compact {
                    [
                        (AppTab::LevelingGuide, "1. Guide".to_string()),
                        (AppTab::PassiveTree, "2. Tree".to_string()),
                        (AppTab::GearAndTrade, "3. Gear".to_string()),
                        (
                            AppTab::CampaignBonuses,
                            format!("4. Bonuses ({local_done}/16)"),
                        ),
                        (AppTab::CoOpLootFilter, format!("5. Filter [{mode_tag}]")),
                        (AppTab::CoOpSettings, "6. Settings".to_string()),
                    ]
                } else {
                    [
                        (AppTab::LevelingGuide, "1. Leveling Guide".to_string()),
                        (AppTab::PassiveTree, "2. Passive Tree".to_string()),
                        (AppTab::GearAndTrade, "3. Gear & Trade".to_string()),
                        (
                            AppTab::CampaignBonuses,
                            format!("4. Campaign Bonuses ({local_done}/16)"),
                        ),
                        (
                            AppTab::CoOpLootFilter,
                            format!("5. Co-Op Loot Filter [{mode_tag}]"),
                        ),
                        (AppTab::CoOpSettings, "6. Co-Op & Settings".to_string()),
                    ]
                };
                for (tab, label) in tabs {
                    if theme::seg_button(ui, &label, app.active_tab == tab, BRAND) {
                        app.active_tab = tab;
                        if tab == AppTab::PassiveTree {
                            app.tree_needs_fit = true;
                        }
                    }
                }
                if !compact {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Ctrl+1..6 · Obsidian Forge")
                                .monospace()
                                .size(10.5)
                                .color(INK_DIM),
                        );
                    });
                }
            });
        });
}

fn truncate_build_label(name: &str, max_chars: usize) -> String {
    let char_count = name.chars().count();
    if char_count <= max_chars {
        name.to_string()
    } else {
        let mut out: String = name.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Reusable scalable PoB-style Build Manager bar (`ComboBox`, `+ Import .build / PoB2`,
/// inline `Rename`, and inline-confirmed `Delete`) shared by Tab 1 and Tab 2 (`v0.3.0 O1`).
pub fn render_build_manager_bar(
    app: &mut CompanionApp,
    ui: &mut Ui,
    id_salt: &str,
    show_tab1_actions: bool,
) {
    let busy_install = app.updater.install_in_progress();
    let builds: Vec<(String, String, Option<String>)> = app
        .session
        .builds
        .iter()
        .map(|b| (b.id.clone(), b.name.clone(), b.character_name.clone()))
        .collect();
    let active_build = app
        .session
        .active_build()
        .map(|b| (b.id.clone(), b.name.clone()));

    let mut select_req: Option<String> = None;
    let mut commit_rename = false;
    let mut cancel_rename = false;
    let mut confirm_delete_id: Option<String> = None;
    let mut cancel_delete = false;
    let mut start_rename: Option<(String, String)> = None;
    let mut start_delete: Option<String> = None;
    let mut open_import = false;
    let mut open_edit_bracket = false;
    let mut open_tree = false;

    let combo_w = if ui.available_width() < 1040.0 {
        210.0
    } else {
        255.0
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        let selected_full = active_build
            .as_ref()
            .map(|(_, name)| name.as_str())
            .unwrap_or("No Builds Loaded");
        let selected_short = truncate_build_label(selected_full, 28);

        let combo_resp = egui::ComboBox::from_id_salt(id_salt)
            .selected_text(RichText::new(&selected_short).strong().color(INK))
            .width(combo_w)
            .show_ui(ui, |ui| {
                if builds.is_empty() {
                    ui.label(
                        RichText::new("No builds loaded — import or restore starters.")
                            .size(11.5)
                            .color(INK_DIM),
                    );
                } else {
                    for (id, name, char_name) in &builds {
                        let is_active = app.session.active_build_id == *id;
                        let item_label = match char_name {
                            Some(ch) if !ch.trim().is_empty() => format!("{name} ({ch})"),
                            _ => name.clone(),
                        };
                        if ui.selectable_label(is_active, item_label).clicked() && !is_active {
                            select_req = Some(id.clone());
                        }
                    }
                }
            });
        if selected_full.chars().count() > 28 {
            combo_resp.response.on_hover_text(selected_full);
        }

        if theme::accent_button(
            ui,
            "+ Import .build / PoB2",
            CYAN,
            CYAN_SOFT,
            CYAN,
            !busy_install,
        )
        .clicked()
        {
            open_import = true;
        }

        if let Some((active_id, active_name)) = &active_build {
            if app.renaming_build_id.as_deref() == Some(active_id.as_str()) {
                let edit_resp = ui.add(
                    egui::TextEdit::singleline(&mut app.rename_build_input)
                        .desired_width(175.0)
                        .char_limit(48)
                        .hint_text("Build name"),
                );
                if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    commit_rename = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel_rename = true;
                }
                if theme::accent_button(ui, "Save", GREEN, GREEN_SOFT, GREEN, !busy_install)
                    .clicked()
                {
                    commit_rename = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel_rename = true;
                }
            } else if app.confirm_delete_build_id.as_deref() == Some(active_id.as_str()) {
                let short = truncate_build_label(active_name, 22);
                ui.label(
                    RichText::new(format!("Delete \"{short}\"?"))
                        .strong()
                        .size(11.5)
                        .color(RED),
                );
                if theme::accent_button(ui, "Confirm", RED, RED_SOFT, RED, !busy_install).clicked()
                {
                    confirm_delete_id = Some(active_id.clone());
                }
                if ui.button("Cancel").clicked() {
                    cancel_delete = true;
                }
            } else {
                if theme::accent_button(
                    ui,
                    "Rename",
                    INK,
                    BG_OBSIDIAN,
                    BORDER_STRONG,
                    !busy_install,
                )
                .clicked()
                {
                    start_rename = Some((active_id.clone(), active_name.clone()));
                }
                if theme::accent_button(ui, "Delete", RED, RED_SOFT, RED, !busy_install).clicked() {
                    start_delete = Some(active_id.clone());
                }
            }

            if show_tab1_actions {
                if theme::accent_button(
                    ui,
                    "Edit Bracket",
                    INK,
                    BG_OBSIDIAN,
                    BORDER_STRONG,
                    !busy_install,
                )
                .clicked()
                {
                    open_edit_bracket = true;
                }
                if theme::primary_button(ui, "Open Passive Tree", true).clicked() {
                    open_tree = true;
                }
            }
        }
    });

    if let Some(id) = select_req {
        app.select_build_and_sync(id);
    }
    if open_import {
        app.open_import_modal(ImportModalTab::GggBuild);
    }
    if let Some((id, name)) = start_rename {
        app.confirm_delete_build_id = None;
        app.renaming_build_id = Some(id);
        app.rename_build_input = name;
    }
    if commit_rename {
        let _ = app.commit_inline_build_rename();
    }
    if cancel_rename {
        app.renaming_build_id = None;
        app.rename_build_input.clear();
    }
    if let Some(id) = start_delete {
        app.renaming_build_id = None;
        app.confirm_delete_build_id = Some(id);
    }
    if let Some(id) = confirm_delete_id {
        app.confirm_delete_build(id);
    }
    if cancel_delete {
        app.confirm_delete_build_id = None;
    }
    if open_edit_bracket {
        app.open_import_modal(ImportModalTab::EditBracket);
    }
    if open_tree {
        tree_canvas::jump_to_passive_tree_tab(app);
    }
}

/// Centered empty-state card rendered on Tabs 1–3 when all builds have been deleted (`v0.3.0 O1`).
pub fn render_empty_builds_card(app: &mut CompanionApp, ui: &mut Ui) {
    let busy_install = app.updater.install_in_progress();
    let mut open_import = false;
    let mut restore = false;

    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        Frame::new()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.5, BORDER_STRONG))
            .corner_radius(CornerRadius::same(6))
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
// TAB 1: LEVELING GUIDE
// ============================================================================

fn render_leveling_guide_tab(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    // Scalable PoB-style Build Manager Dropdown + Import/Rename/Delete controls.
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        render_build_manager_bar(app, ui, "guide_build_combo", true);
    });

    // Live Client.txt strip.
    Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0, GREEN))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("CLIENT.TXT")
                        .monospace()
                        .strong()
                        .size(11.0)
                        .color(GREEN),
                );
                ui.label(
                    RichText::new(&app.last_log_summary)
                        .monospace()
                        .size(11.5)
                        .color(INK_SECONDARY),
                );
            });
        });

    // Build-switch suggestion banner (from SessionEffect::SuggestBuildSwitch).
    if let Some(sugg) = app.build_switch_suggestion.clone() {
        Frame::new()
            .fill(BLUE_SOFT)
            .stroke(Stroke::new(1.5, BLUE))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(12, 9))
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

    // Active verified/friendly-name zone-entry permanent bonus prompt banner.
    if let Some(prompt) = app.session.active_zone_prompt.clone() {
        Frame::new()
            .fill(BRAND_SOFT)
            .stroke(Stroke::new(1.5, BRAND))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    theme::tag_badge(ui, "ZONE BONUS PROMPT", BRAND, BG_OBSIDIAN, BRAND);
                    ui.label(
                        RichText::new(format!(
                            "{} -> {}",
                            prompt.zone_label, prompt.reward_summary
                        ))
                        .strong()
                        .size(13.0)
                        .color(INK),
                    );
                    if prompt.requires_right_click {
                        theme::tag_badge(ui, "Right-Click Dropped Item!", GOLD, GOLD_SOFT, GOLD);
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
                    if is_lan_partner_connected(app) {
                        let remote_slot = partner_slot_for(app.session.local_player_slot);
                        if app.session.is_bonus_claimed(&prompt.bonus_id, remote_slot) {
                            theme::tag_badge(
                                ui,
                                &format!("{}: Done", app.session.effective_partner_name()),
                                CYAN,
                                CYAN_SOFT,
                                CYAN,
                            );
                        }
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

    // Dynamic Per-Act Progression Bracket Grid (9 Deadeye, 9 Assassin, 10 Spirit Walker, or any imported count).
    // Caps cards per row (<=5 at >=1040px, <=4 at <1040px) with uniform column widths so every
    // bracket card renders cleanly with zero horizontal overflow at both 960x600 and 1280x820.
    if !active_build.brackets.is_empty() {
        let count = active_build.brackets.len();
        let cols_per_row = if ui.available_width() >= 1040.0 {
            if count <= 5 {
                count
            } else if count <= 10 {
                count.div_ceil(2)
            } else {
                5
            }
        } else if count <= 4 {
            count
        } else if count <= 8 {
            count.div_ceil(2)
        } else {
            4
        };
        let indexed: Vec<(usize, &nem_poe2_core::LevelBracket)> =
            active_build.brackets.iter().enumerate().collect();
        for (row_idx, row_chunk) in indexed.chunks(cols_per_row).enumerate() {
            if row_idx > 0 {
                ui.add_space(4.0);
            }
            ui.columns(cols_per_row, |cols| {
                for (col_i, &(idx, bk)) in row_chunk.iter().enumerate() {
                    let selected = idx == app.selected_bracket_idx;
                    let is_live = idx == live_bracket_idx;
                    let border = if selected {
                        BRAND
                    } else if is_live {
                        CYAN
                    } else {
                        BORDER
                    };
                    let resp = Frame::new()
                        .fill(if selected { BG_ELEVATED } else { BG_OBSIDIAN })
                        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, border))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(&mut cols[col_i], |ui| {
                            let card_w = (ui.available_width() - 2.0).max(40.0);
                            ui.set_width(card_w);
                            ui.set_max_width(card_w);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Lv {}-{}", bk.min_level, bk.max_level))
                                        .strong()
                                        .size(12.5)
                                        .color(if selected { INK } else { INK_SECONDARY }),
                                );
                                if is_live {
                                    theme::tag_badge(ui, "LIVE", CYAN, CYAN_SOFT, CYAN);
                                }
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&bk.act_hint).size(10.5).color(BRONZE),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&bk.act_hint);
                            let lead = bk
                                .skill_links
                                .first()
                                .map(|s| s.primary_gem.as_str())
                                .unwrap_or("—");
                            ui.add(
                                egui::Label::new(RichText::new(lead).size(10.5).color(INK_MUTED))
                                    .truncate(),
                            )
                            .on_hover_text(lead);
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        app.select_bracket_and_sync_step(idx);
                    }
                }
            });
        }
    }

    let Some(bracket) = active_build.brackets.get(app.selected_bracket_idx).cloned() else {
        return;
    };

    // Responsive workspace: 2 columns at >= 1040px, single full-width column below 1040px (zero clipping at 960x600).
    let wide_layout = ui.available_width() >= 1040.0;
    if wide_layout {
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                render_skills_and_regex_column(app, ui, ctx, &active_build, &bracket);
            });
            cols[1].vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                render_passives_and_bonuses_column(app, ui, &active_build, &bracket);
            });
        });
    } else {
        render_skills_and_regex_column(app, ui, ctx, &active_build, &bracket);
        render_passives_and_bonuses_column(app, ui, &active_build, &bracket);
    }

    // Responsive 9-Slot Gear Priority Grid (3 cols >= 1040px, 2 cols < 1040px, legacy fallback when empty).
    render_gear_priority_grid(app, ui, ctx, &bracket);
}

fn render_skills_and_regex_column(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    active_build: &nem_poe2_core::BuildPack,
    bracket: &nem_poe2_core::LevelBracket,
) {
    // Skill Links & Spirit Gems (F4: Gem Attribute Colors + STR/DEX/INT Count Pill).
    let gem_counts = count_bracket_gem_attributes(bracket);
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            theme::card_heading(
                ui,
                &format!(
                    "Skill Links & Supports (Lv {}-{})",
                    bracket.min_level, bracket.max_level
                ),
            );
            render_gem_attribute_count_pill(ui, gem_counts);
            ui.label(
                RichText::new(format!("Author: {}", active_build.author))
                    .monospace()
                    .size(10.5)
                    .color(INK_DIM),
            );
        });
        ui.add_space(4.0);

        for link in &bracket.skill_links {
            theme::plate_frame(BORDER).show(ui, |ui| {
                let plate_w = (ui.available_width() - 2.0).max(80.0);
                ui.set_width(plate_w);
                ui.set_max_width(plate_w);
                let mut items: Vec<BadgeRowItem<'_>> =
                    Vec::with_capacity(link.support_gems.len() + 3);
                let (p_fg, p_bg, p_border) =
                    gem_attribute_colors(gem_attribute(&link.primary_gem), true);
                items.push(BadgeRowItem::badge_primary(
                    &link.primary_gem,
                    p_fg,
                    p_bg,
                    p_border,
                ));
                if let Some(tag) = &link.change_tag {
                    items.push(BadgeRowItem::badge(tag, BRAND, BRAND_SOFT, BRAND));
                }
                if !link.support_gems.is_empty() {
                    items.push(BadgeRowItem::arrow());
                    for sup in &link.support_gems {
                        let (s_fg, s_bg, s_border) =
                            gem_attribute_colors(gem_attribute(sup), false);
                        items.push(BadgeRowItem::badge(sup, s_fg, s_bg, s_border));
                    }
                }
                render_wrapped_badge_rows(ui, &items, plate_w);
                if let Some(note) = &link.note {
                    ui.add(
                        egui::Label::new(RichText::new(note).size(11.5).color(INK_MUTED)).wrap(),
                    );
                }
            });
        }

        ui.add_space(4.0);
        theme::plate_frame(CYAN).show(ui, |ui| {
            let plate_w = (ui.available_width() - 2.0).max(80.0);
            ui.set_width(plate_w);
            ui.set_max_width(plate_w);
            ui.label(
                RichText::new("SPIRIT GEMS & SUPPORTS")
                    .monospace()
                    .strong()
                    .size(10.5)
                    .color(CYAN),
            );
            if !bracket.spirit_gem_entries.is_empty() {
                for entry in &bracket.spirit_gem_entries {
                    let name_label = match entry.spirit_cost {
                        Some(cost) => format!("{} ({cost})", entry.name),
                        None => entry.name.clone(),
                    };
                    let mut items: Vec<BadgeRowItem<'_>> =
                        Vec::with_capacity(entry.support_gems.len() + 2);
                    let (sp_fg, sp_bg, sp_border) =
                        gem_attribute_colors(gem_attribute(&entry.name), true);
                    items.push(BadgeRowItem::badge_primary(
                        &name_label,
                        sp_fg,
                        sp_bg,
                        sp_border,
                    ));
                    if !entry.support_gems.is_empty() {
                        items.push(BadgeRowItem::arrow());
                        for sup in &entry.support_gems {
                            let (s_fg, s_bg, s_border) =
                                gem_attribute_colors(gem_attribute(sup), false);
                            items.push(BadgeRowItem::badge(sup, s_fg, s_bg, s_border));
                        }
                    }
                    render_wrapped_badge_rows(ui, &items, plate_w);
                    if let Some(note) = &entry.note {
                        ui.add(
                            egui::Label::new(RichText::new(note).size(11.0).color(INK_MUTED))
                                .wrap(),
                        );
                    }
                }
            } else if !bracket.spirit_gems.is_empty() {
                let mut items: Vec<BadgeRowItem<'_>> =
                    Vec::with_capacity(bracket.spirit_gems.len());
                for sp in &bracket.spirit_gems {
                    let (sp_fg, sp_bg, sp_border) = gem_attribute_colors(gem_attribute(sp), true);
                    items.push(BadgeRowItem::badge_primary(sp, sp_fg, sp_bg, sp_border));
                }
                render_wrapped_badge_rows(ui, &items, plate_w);
            } else {
                ui.label(
                    RichText::new("None required in this bracket")
                        .size(12.0)
                        .color(INK_MUTED),
                );
            }
        });
    });

    // Vendor Regex + Chunk Note.
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        theme::card_heading(ui, "Vendor Regex & Chunk Reminder");
        ui.add_space(4.0);

        Frame::new()
            .fill(BG_VOID)
            .stroke(Stroke::new(1.0, BORDER_STRONG))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let row_w = ui.available_width().max(120.0);
                ui.set_width(row_w);
                ui.set_max_width(row_w);
                ui.horizontal(|ui| {
                    let text_w = (row_w - 104.0).max(60.0);
                    ui.allocate_ui_with_layout(
                        vec2(text_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&bracket.vendor_regex)
                                        .monospace()
                                        .size(12.0)
                                        .color(GOLD),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary_button(ui, "Copy Regex", true).clicked() {
                            ctx.copy_text(bracket.vendor_regex.clone());
                            app.set_toast("Copied vendor regex to clipboard!", false);
                        }
                    });
                });
            });

        ui.add_space(4.0);
        theme::plate_frame(BORDER).show(ui, |ui| {
            let note_w = ui.available_width().max(80.0);
            ui.set_width(note_w);
            ui.set_max_width(note_w);
            ui.label(
                RichText::new("BRACKET NOTE")
                    .monospace()
                    .size(10.5)
                    .color(BRONZE),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(&bracket.notes)
                        .size(12.0)
                        .color(INK_SECONDARY),
                )
                .wrap(),
            );
        });
    });
}

/// Obsidian Forge gem attribute color tokens (`Str=Red`, `Dex=Green`,
/// `Int=Blue`, `Neutral=Slate`). Kept local to `tabs.rs` so `theme.rs` stays untouched.
fn gem_attribute_colors(attr: GemAttribute, is_primary: bool) -> (Color32, Color32, Color32) {
    match (attr, is_primary) {
        (GemAttribute::Str, true) => (RED, RED_SOFT, RED),
        (GemAttribute::Str, false) => (
            Color32::from_rgb(0xFF, 0x7A, 0x85),
            Color32::from_rgb(0x23, 0x11, 0x16),
            Color32::from_rgb(0xC2, 0x3A, 0x47),
        ),
        (GemAttribute::Dex, true) => (GREEN, GREEN_SOFT, GREEN),
        (GemAttribute::Dex, false) => (
            Color32::from_rgb(0x63, 0xE6, 0x97),
            Color32::from_rgb(0x0B, 0x20, 0x15),
            Color32::from_rgb(0x1E, 0xA6, 0x56),
        ),
        (GemAttribute::Int, true) => (BLUE, BLUE_SOFT, BLUE),
        (GemAttribute::Int, false) => (
            Color32::from_rgb(0x88, 0xBF, 0xFF),
            BLUE_SOFT,
            Color32::from_rgb(0x45, 0x86, 0xD6),
        ),
        (GemAttribute::Neutral, true) => (INK, BG_ELEVATED, BORDER_STRONG),
        (GemAttribute::Neutral, false) => (INK_SECONDARY, BG_OBSIDIAN, BORDER),
    }
}

fn render_gem_attribute_count_pill(ui: &mut Ui, counts: nem_poe2_core::GemAttributeCounts) {
    Frame::new()
        .fill(BG_OBSIDIAN)
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            let mut job = egui::text::LayoutJob::default();
            let mono = egui::FontId::monospace(10.5);
            job.append(
                &format!("STR {}", counts.str_count),
                0.0,
                egui::TextFormat {
                    font_id: mono.clone(),
                    color: RED,
                    ..Default::default()
                },
            );
            job.append(
                " · ",
                0.0,
                egui::TextFormat {
                    font_id: mono.clone(),
                    color: INK_DIM,
                    ..Default::default()
                },
            );
            job.append(
                &format!("DEX {}", counts.dex_count),
                0.0,
                egui::TextFormat {
                    font_id: mono.clone(),
                    color: GREEN,
                    ..Default::default()
                },
            );
            job.append(
                " · ",
                0.0,
                egui::TextFormat {
                    font_id: mono.clone(),
                    color: INK_DIM,
                    ..Default::default()
                },
            );
            job.append(
                &format!("INT {}", counts.int_count),
                0.0,
                egui::TextFormat {
                    font_id: mono,
                    color: BLUE,
                    ..Default::default()
                },
            );
            ui.label(job);
        });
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
            text: "->",
            fg: INK_DIM,
            bg: Color32::TRANSPARENT,
            border: Color32::TRANSPARENT,
            is_arrow: true,
            is_primary: false,
        }
    }
}

fn measure_tag_badge_width(ui: &Ui, text: &str) -> f32 {
    // Matches theme::tag_badge (monospace 10.5 strong + 6px*2 margin + 2px stroke + safety buffer).
    let text_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            text.to_string(),
            egui::FontId::monospace(10.5),
            Color32::WHITE,
        )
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
                ui.fonts_mut(|f| {
                    f.layout_no_wrap(
                        item.text.to_string(),
                        egui::FontId::monospace(11.0),
                        INK_DIM,
                    )
                    .size()
                    .x
                }) + 4.0
            } else {
                measure_tag_badge_width(ui, item.text)
            }
        })
        .collect();

    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut cur_w = 0.0_f32;

    for idx in 0..items.len() {
        let mut needed = widths[idx];
        // Keep "->" paired with the first support badge so it never hangs orphaned at row end.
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
                    ui.label(RichText::new(item.text).monospace().color(INK_DIM));
                } else if item.is_primary {
                    Frame::new()
                        .fill(item.bg)
                        .stroke(Stroke::new(1.5, item.border))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(item.text)
                                    .monospace()
                                    .size(10.5)
                                    .strong()
                                    .color(item.fg),
                            );
                        });
                } else {
                    theme::tag_badge(ui, item.text, item.fg, item.bg, item.border);
                }
            }
        });
    }
}

fn render_passives_and_bonuses_column(
    app: &mut CompanionApp,
    ui: &mut Ui,
    active_build: &nem_poe2_core::BuildPack,
    bracket: &nem_poe2_core::LevelBracket,
) {
    // Passive Priority Checklist + Quick Jump to Tab 2.
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::card_heading(ui, "Passive Tree Priorities");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("View on Tree ->").clicked() {
                    tree_canvas::jump_to_passive_tree_tab(app);
                }
                if !bracket.passive_node_ids.is_empty() {
                    theme::tag_badge(
                        ui,
                        &format!("{} pts", bracket.passive_node_ids.len()),
                        BRAND,
                        BRAND_SOFT,
                        BRAND,
                    );
                }
            });
        });
        ui.add_space(4.0);

        for milestone in &bracket.passive_priority {
            let mut checked = milestone.allocated;
            theme::plate_frame(if checked { GREEN } else { BORDER }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if ui.checkbox(&mut checked, &milestone.label).changed() {
                    app.dispatch_session_event(SessionEvent::TogglePassiveMilestone {
                        build_id: active_build.id.clone(),
                        bracket_index: app.selected_bracket_idx,
                        milestone_id: milestone.id.clone(),
                        allocated: checked,
                    });
                }
            });
        }
    });

    // Active-Act Permanent Bonuses quick card (live Client.txt zone prioritized over guide bracket).
    let (display_act, act_source) = resolve_display_act(&app.session.local_status, bracket);
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::card_heading(ui, &format!("Act {display_act} Permanent Bonuses"));
            match act_source {
                ActSource::LiveZone => {
                    theme::tag_badge(ui, "Live Zone", CYAN, CYAN_SOFT, CYAN);
                }
                ActSource::BracketFallback => {
                    theme::tag_badge(ui, "Guide Fallback", INK_DIM, BG_STAGE, BORDER);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Full 6-Act Table ->").clicked() {
                    app.active_tab = AppTab::CampaignBonuses;
                }
            });
        });
        ui.add_space(4.0);

        for row in BONUS_CATALOG.iter().filter(|r| r.act == display_act) {
            theme::plate_frame(BORDER).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(row.label).strong().size(12.5).color(INK));
                    if row.requires_right_click {
                        theme::tag_badge(ui, "Right-Click Item!", GOLD, GOLD_SOFT, GOLD);
                    }
                });
                ui.label(
                    RichText::new(row.reward_summary)
                        .size(11.5)
                        .color(INK_MUTED),
                );
                ui.horizontal(|ui| {
                    let mut done = app.session.is_active_build_bonus_claimed(row.id);
                    if ui.checkbox(&mut done, "Done").changed() {
                        app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
                            build_id: app.session.active_build_id.clone(),
                            bonus_id: row.id.to_string(),
                            claimed: done,
                            now_ms: now_unix_ms(),
                        });
                    }
                    if is_lan_partner_connected(app) {
                        let remote_slot = partner_slot_for(app.session.local_player_slot);
                        if app.session.is_bonus_claimed(row.id, remote_slot) {
                            theme::tag_badge(
                                ui,
                                &format!("{}: Done", app.session.effective_partner_name()),
                                CYAN,
                                CYAN_SOFT,
                                CYAN,
                            );
                        }
                    }
                });
            });
        }
    });
}

fn equipped_slots_for_gear_slot(slot: GearSlot, weapon_set: WeaponSet) -> &'static [EquippedSlot] {
    match slot {
        GearSlot::Weapon => match weapon_set {
            WeaponSet::Set1 => &[EquippedSlot::Weapon],
            WeaponSet::Set2 => &[EquippedSlot::Weapon2],
        },
        GearSlot::Offhand => match weapon_set {
            WeaponSet::Set1 => &[EquippedSlot::Offhand],
            WeaponSet::Set2 => &[EquippedSlot::Offhand2],
        },
        GearSlot::Helmet => &[EquippedSlot::Helmet],
        GearSlot::BodyArmour => &[EquippedSlot::BodyArmour],
        GearSlot::Gloves => &[EquippedSlot::Gloves],
        GearSlot::Boots => &[EquippedSlot::Boots],
        GearSlot::Amulet => &[EquippedSlot::Amulet],
        GearSlot::Rings => &[EquippedSlot::Ring1, EquippedSlot::Ring2],
        GearSlot::Belt => &[EquippedSlot::Belt],
    }
}

fn grade_colors(grade: SlotUpgradeGrade) -> (Color32, Color32, Color32) {
    match grade {
        SlotUpgradeGrade::UpgradePriority => (RED, RED_SOFT, RED),
        SlotUpgradeGrade::Ok => (GOLD, GOLD_SOFT, GOLD),
        SlotUpgradeGrade::Strong => (GREEN, GREEN_SOFT, GREEN),
    }
}

fn format_equipped_item_metrics(ev: &EquippedSlotEvaluation) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(req) = ev.item.requires_level {
        parts.push(format!("Req Lv {req}"));
    } else if let Some(ilvl) = ev.item.item_level {
        parts.push(format!("ilvl {ilvl}"));
    }
    if let Some(dps) = ev.item.total_dps.or(ev.item.physical_dps) {
        parts.push(format!("{dps} DPS"));
    } else {
        let mut defs = Vec::new();
        if let Some(ar) = ev.item.defenses.armour {
            defs.push(format!("AR {ar}"));
        }
        if let Some(ev_stat) = ev.item.defenses.evasion {
            defs.push(format!("EV {ev_stat}"));
        }
        if let Some(es) = ev.item.defenses.energy_shield {
            defs.push(format!("ES {es}"));
        }
        if let Some(sp) = ev.item.defenses.spirit {
            defs.push(format!("SP {sp}"));
        }
        if !defs.is_empty() {
            parts.push(defs.join("/"));
        }
    }
    if ev.total_ranked_stats > 0 {
        parts.push(format!(
            "{}/{} stats",
            ev.matched_stats.len(),
            ev.total_ranked_stats
        ));
    }
    parts.join(" · ")
}

fn render_gear_priority_grid(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    bracket: &nem_poe2_core::LevelBracket,
) {
    let active_weapon_set = app.active_weapon_set();
    let gear_eval = app
        .session
        .evaluate_active_equipped_gear(Some(app.selected_bracket_idx));

    let mut do_paste_clipboard: Option<Option<EquippedSlot>> = None;
    let mut do_clear_all_gear = false;
    let mut do_clear_slot: Option<EquippedSlot> = None;
    let mut do_trade_slot: Option<GearSlot> = None;
    let mut do_trade_equipped_slot: Option<EquippedSlot> = None;
    let mut do_trade_unique: Option<String> = None;
    let mut do_drawer_parse: Option<(String, Option<EquippedSlot>)> = None;
    let mut open_paper_doll = false;

    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let avail_w = (ui.available_width() - 2.0).max(200.0);
        ui.set_max_width(avail_w);
        let num_cols = if avail_w >= 1040.0 { 3 } else { 2 };

        // Header bar with Equipped Gear Paste controls.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            theme::card_heading(
                ui,
                &format!(
                    "9-Slot Gear Priorities (Lv {}-{})",
                    bracket.min_level, bracket.max_level
                ),
            );
            theme::tag_badge(ui, "Ranked #1 Highest", GOLD, GOLD_SOFT, GOLD);
            if !bracket.gear_priorities.is_empty() {
                if theme::accent_button(
                    ui,
                    "Open Gear Paper-Doll ->",
                    BRAND,
                    BRAND_SOFT,
                    BRAND,
                    true,
                )
                .clicked()
                {
                    open_paper_doll = true;
                }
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
                if gear_eval.equipped_count > 0 {
                    theme::tag_badge(
                        ui,
                        &format!("{}/15 Equipped", gear_eval.equipped_count),
                        GREEN,
                        GREEN_SOFT,
                        GREEN,
                    );
                    if theme::accent_button(ui, "Clear Gear", RED, RED_SOFT, RED, true).clicked() {
                        do_clear_all_gear = true;
                    }
                }
            }
        });
        ui.add_space(6.0);

        // Collapsible Paste Box drawer for manual / batch tooltip pasting.
        if app.gear_paste_drawer_open {
            Frame::new()
                .fill(BG_STAGE)
                .stroke(Stroke::new(1.0, CYAN))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let drawer_w = (ui.available_width() - 2.0).max(160.0);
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
                        egui::ComboBox::from_id_salt("gear_paste_target_slot_combo")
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
                                "Hover item(s) in PoE 2, press Ctrl+C (or Alt+Ctrl+C), and paste one or more tooltips here...",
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
            ui.add_space(6.0);
        }

        if bracket.gear_priorities.is_empty() {
            // Legacy fallback for older user-imported builds without structured 9-slot priorities.
            theme::plate_frame(BORDER).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("WEAPON BASES & PRIORITY STATS (LEGACY)")
                        .monospace()
                        .size(10.5)
                        .color(BRONZE),
                );
                let bases = if bracket.weapon_bases.is_empty() {
                    "Any level-appropriate upgrade".to_string()
                } else {
                    bracket.weapon_bases.join(", ")
                };
                let stats = if bracket.gear_stats.is_empty() {
                    "Life, Elemental Resistances, Movement Speed".to_string()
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

        // Top Upgrades Right Now summary strip whenever >= 1 equipped slot is UpgradePriority.
        if gear_eval.upgrade_priority_count > 0 {
            Frame::new()
                .fill(RED_SOFT)
                .stroke(Stroke::new(1.25, RED))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    let strip_w = (ui.available_width() - 2.0).max(160.0);
                    ui.set_width(strip_w);
                    ui.set_max_width(strip_w);
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("TOP UPGRADES RIGHT NOW")
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(RED),
                        );
                        theme::tag_badge(
                            ui,
                            &format!(
                                "{} Flagged · Lv {}",
                                gear_eval.upgrade_priority_count, gear_eval.evaluated_at_level
                            ),
                            GOLD,
                            GOLD_SOFT,
                            GOLD,
                        );
                        if theme::accent_button(
                            ui,
                            "Open Gear Paper-Doll ->",
                            BRAND,
                            BRAND_SOFT,
                            BRAND,
                            true,
                        )
                        .clicked()
                        {
                            open_paper_doll = true;
                        }
                    });

                    for ev in gear_eval.top_upgrades.iter().take(3) {
                        theme::plate_frame(BORDER).show(ui, |ui| {
                            let row_w = (ui.available_width() - 2.0).max(140.0);
                            ui.set_width(row_w);
                            ui.set_max_width(row_w);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                theme::tag_badge(
                                    ui,
                                    &ev.slot.display_name().to_uppercase(),
                                    RED,
                                    RED_SOFT,
                                    RED,
                                );
                                ui.label(
                                    RichText::new(truncate_pill_label(&ev.item.item_name, 28))
                                        .strong()
                                        .size(12.0)
                                        .color(INK),
                                );
                                ui.label(
                                    RichText::new(&ev.reason)
                                        .monospace()
                                        .size(11.0)
                                        .color(GOLD),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::accent_button(
                                            ui,
                                            "Search Trade2",
                                            CYAN,
                                            CYAN_SOFT,
                                            CYAN,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            do_trade_equipped_slot = Some(ev.slot);
                                        }
                                    },
                                );
                            });
                        });
                    }
                });
            ui.add_space(6.0);
        }

        // Interactive Per-Slot Stash & Vendor Upgrade Regex Builder + 1-Click Trade2 directly above the 9-slot grid.
        render_upgrade_regex_builder(app, ui, ctx, bracket);
        ui.add_space(8.0);

        let selected_slot = app.slot_regex_builder.selected_slot;
        let mut clicked_slot = None;

        for row_chunk in bracket.gear_priorities.chunks(num_cols) {
            ui.columns(num_cols, |cols| {
                for (col_idx, gp) in row_chunk.iter().enumerate() {
                    let is_selected = selected_slot == Some(gp.slot);
                    let border = if is_selected {
                        CYAN
                    } else if gp.leveling_unique.is_some() {
                        GOLD
                    } else {
                        BORDER
                    };
                    let fill = if is_selected {
                        BG_PLATE_ALT
                    } else {
                        BG_OBSIDIAN
                    };
                    let stroke_w = if is_selected { 1.5 } else { 1.0 };

                    Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(stroke_w, border))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(&mut cols[col_idx], |ui| {
                            let card_w = (ui.available_width() - 2.0).max(80.0);
                            ui.set_width(card_w);
                            ui.set_max_width(card_w);

                            // Selectable header + recommended base (unique ID, disjoint from action buttons).
                            let header_inner = ui.vertical(|ui| {
                                ui.set_width(card_w);
                                let slot_name = gp.slot.display_name();
                                let slot_w = ui.fonts_mut(|f| {
                                    f.layout_no_wrap(
                                        slot_name.to_string(),
                                        egui::FontId::proportional(12.5),
                                        INK,
                                    )
                                    .size()
                                    .x
                                });
                                let active_badge_w = if is_selected {
                                    measure_tag_badge_width(ui, "REGEX") + 6.0
                                } else {
                                    0.0
                                };

                                if let Some(uniq) = &gp.leveling_unique {
                                    let badge_w = measure_tag_badge_width(ui, uniq);
                                    if slot_w + 8.0 + badge_w + active_badge_w <= card_w {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(slot_name)
                                                    .strong()
                                                    .size(12.5)
                                                    .color(if is_selected { CYAN } else { INK }),
                                            );
                                            if is_selected {
                                                theme::tag_badge(
                                                    ui, "REGEX", CYAN, CYAN_SOFT, CYAN,
                                                );
                                            }
                                            theme::tag_badge(ui, uniq, GOLD, GOLD_SOFT, GOLD);
                                        });
                                    } else {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(slot_name)
                                                    .strong()
                                                    .size(12.5)
                                                    .color(if is_selected { CYAN } else { INK }),
                                            );
                                            if is_selected {
                                                theme::tag_badge(
                                                    ui, "REGEX", CYAN, CYAN_SOFT, CYAN,
                                                );
                                            }
                                        });
                                        theme::tag_badge(ui, uniq, GOLD, GOLD_SOFT, GOLD);
                                    }
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(slot_name)
                                                .strong()
                                                .size(12.5)
                                                .color(if is_selected { CYAN } else { INK }),
                                        );
                                        if is_selected {
                                            theme::tag_badge(ui, "REGEX", CYAN, CYAN_SOFT, CYAN);
                                        }
                                    });
                                }

                                if let Some(base) = &gp.recommended_base {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(base).size(10.5).color(BRONZE),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                            let header_resp = ui
                                .interact(
                                    header_inner.response.rect,
                                    ui.scope_id().with(("gear_slot_hdr", gp.slot)),
                                    egui::Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!(
                                    "Click to load {} into the Upgrade Regex Builder",
                                    gp.slot.display_name()
                                ));
                            if header_resp.clicked() {
                                clicked_slot = Some(gp.slot);
                            }

                            // Equipped gear summary block(s) for this slot (owns its own × clear button).
                            for &eq_slot in equipped_slots_for_gear_slot(gp.slot, active_weapon_set) {
                                if let Some(ev) =
                                    gear_eval.evaluations.iter().find(|e| e.slot == eq_slot)
                                {
                                    let (g_fg, g_bg, g_border) = grade_colors(ev.grade);
                                    ui.add_space(3.0);
                                    Frame::new()
                                        .fill(BG_STAGE)
                                        .stroke(Stroke::new(1.0, g_border))
                                        .corner_radius(CornerRadius::same(2))
                                        .inner_margin(Margin::symmetric(6, 4))
                                        .show(ui, |ui| {
                                            let eq_w = (ui.available_width() - 2.0).max(60.0);
                                            ui.set_width(eq_w);
                                            ui.set_max_width(eq_w);
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                theme::tag_badge(
                                                    ui,
                                                    ev.grade.label(),
                                                    g_fg,
                                                    g_bg,
                                                    g_border,
                                                );
                                                if gp.slot == GearSlot::Rings {
                                                    let tag = if eq_slot == EquippedSlot::Ring1 {
                                                        "R1"
                                                    } else {
                                                        "R2"
                                                    };
                                                    ui.label(
                                                        RichText::new(tag)
                                                            .monospace()
                                                            .strong()
                                                            .size(10.0)
                                                            .color(INK_DIM),
                                                    );
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if ui
                                                            .small_button("×")
                                                            .on_hover_text(format!(
                                                                "Clear {}",
                                                                eq_slot.display_name()
                                                            ))
                                                            .clicked()
                                                        {
                                                            do_clear_slot = Some(eq_slot);
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(truncate_pill_label(
                                                        &ev.item.item_name,
                                                        30,
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(INK),
                                                )
                                                .wrap(),
                                            );
                                            let metrics = format_equipped_item_metrics(ev);
                                            if !metrics.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(metrics)
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(INK_MUTED),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                            if ev.grade == SlotUpgradeGrade::UpgradePriority {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&ev.reason)
                                                            .size(10.0)
                                                            .color(GOLD),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        });
                                }
                            }

                            // Selectable ranked stats block (unique ID, disjoint from action buttons).
                            ui.add_space(2.0);
                            let stats_inner = ui.vertical(|ui| {
                                ui.set_width(card_w);
                                for (rank_idx, stat) in gp.ranked_stats.iter().enumerate() {
                                    let rank_color = match rank_idx {
                                        0 => BRAND,
                                        1 => GOLD,
                                        _ => INK_DIM,
                                    };
                                    let stat_color =
                                        if rank_idx == 0 { INK } else { INK_SECONDARY };
                                    let mut job = egui::text::LayoutJob::default();
                                    job.wrap.max_width = card_w;
                                    job.append(
                                        &format!("#{} ", rank_idx + 1),
                                        0.0,
                                        egui::TextFormat {
                                            font_id: egui::FontId::monospace(10.5),
                                            color: rank_color,
                                            ..Default::default()
                                        },
                                    );
                                    job.append(
                                        stat,
                                        0.0,
                                        egui::TextFormat {
                                            font_id: egui::FontId::proportional(11.0),
                                            color: stat_color,
                                            ..Default::default()
                                        },
                                    );
                                    ui.add(egui::Label::new(job).wrap());
                                }
                            });
                            let stats_resp = ui
                                .interact(
                                    stats_inner.response.rect,
                                    ui.scope_id().with(("gear_slot_stats", gp.slot)),
                                    egui::Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!(
                                    "Click to load {} into the Upgrade Regex Builder",
                                    gp.slot.display_name()
                                ));
                            if stats_resp.clicked() {
                                clicked_slot = Some(gp.slot);
                            }

                            // Compact per-slot action bar (strictly disjoint from card click area).
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Trade2").size(10.5).strong().color(CYAN),
                                        )
                                        .fill(CYAN_SOFT)
                                        .stroke(Stroke::new(1.0, CYAN))
                                        .corner_radius(CornerRadius::same(2)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "Open official pathofexile.com/trade2 search for {}",
                                        gp.slot.display_name()
                                    ))
                                    .clicked()
                                {
                                    do_trade_slot = Some(gp.slot);
                                }
                                if let Some(uniq) = &gp.leveling_unique
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Unique")
                                                    .size(10.5)
                                                    .strong()
                                                    .color(GOLD),
                                            )
                                            .fill(GOLD_SOFT)
                                            .stroke(Stroke::new(1.0, GOLD))
                                            .corner_radius(CornerRadius::same(2)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(format!("Search Trade2 for unique: {uniq}"))
                                        .clicked()
                                {
                                    do_trade_unique = Some(uniq.clone());
                                }
                                if gp.slot == GearSlot::Rings {
                                    if ui
                                        .small_button("Paste R1")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        do_paste_clipboard = Some(Some(EquippedSlot::Ring1));
                                    }
                                    if ui
                                        .small_button("Paste R2")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        do_paste_clipboard = Some(Some(EquippedSlot::Ring2));
                                    }
                                } else {
                                    let exact =
                                        equipped_slots_for_gear_slot(gp.slot, active_weapon_set)[0];
                                    if ui
                                        .small_button("Paste")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(format!(
                                            "Paste copied PoE 2 item into {}",
                                            exact.display_name()
                                        ))
                                        .clicked()
                                    {
                                        do_paste_clipboard = Some(Some(exact));
                                    }
                                }
                            });
                        });
                }
            });
            ui.add_space(4.0);
        }

        if let Some(slot) = clicked_slot {
            app.select_gear_slot_for_regex(slot);
        }
    });

    if let Some((raw, target)) = do_drawer_parse {
        let outcome = app.paste_equipped_gear_from_text(raw, target);
        if !outcome.equipped_slots.is_empty() {
            app.gear_paste_drawer_text.clear();
        }
    } else if let Some(target) = do_paste_clipboard {
        app.paste_equipped_gear_from_clipboard(target);
    } else if let Some(slot) = do_clear_slot {
        app.dispatch_session_event(SessionEvent::ClearEquippedSlot { slot });
        app.set_toast(
            format!("Cleared {} equipped gear.", slot.display_name()),
            false,
        );
    } else if do_clear_all_gear {
        app.dispatch_session_event(SessionEvent::ClearAllEquippedGear);
        app.set_toast("Cleared all equipped gear for this build.", false);
    } else if let Some(slot) = do_trade_equipped_slot {
        app.launch_trade2_equipped_slot_search(slot);
    } else if let Some(slot) = do_trade_slot {
        app.launch_trade2_slot_search(slot);
    } else if let Some(uniq) = do_trade_unique {
        app.launch_trade2_unique_search(&uniq);
    } else if open_paper_doll {
        app.active_tab = AppTab::GearAndTrade;
    }
}

struct RegexTogglePill {
    label: String,
    hover: String,
    active: bool,
    fg: Color32,
    bg: Color32,
    border: Color32,
    action: RegexPillAction,
}

#[derive(Clone, Copy)]
enum RegexPillAction {
    Stat(usize),
    Base,
    Unique,
}

fn truncate_pill_label(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = trimmed.chars().take(keep).collect();
    format!("{prefix}...")
}

fn measure_toggle_pill_width(ui: &Ui, text: &str) -> f32 {
    let text_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            text.to_string(),
            egui::FontId::proportional(11.5),
            Color32::WHITE,
        )
        .size()
        .x
    });
    text_w + 24.0
}

fn render_upgrade_regex_builder(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    bracket: &nem_poe2_core::LevelBracket,
) {
    // Ensure a valid slot from this bracket is always loaded.
    let active_gp = app
        .slot_regex_builder
        .selected_slot
        .and_then(|s| bracket.gear_priorities.iter().find(|gp| gp.slot == s))
        .or_else(|| bracket.gear_priorities.first())
        .cloned();

    let Some(gp) = active_gp else {
        return;
    };

    if app.slot_regex_builder.selected_slot != Some(gp.slot) {
        app.select_gear_slot_for_regex(gp.slot);
    }

    let validation = validate_poe2_regex(&app.slot_regex_builder.regex_text);
    let (count_fg, count_bg, count_border) = if validation.exceeds_limit {
        (RED, RED_SOFT, RED)
    } else if validation.has_unbalanced_quotes {
        (GOLD, GOLD_SOFT, GOLD)
    } else {
        (GREEN, GREEN_SOFT, GREEN)
    };

    let mut pending_action: Option<RegexPillAction> = None;
    let mut pending_mode: Option<RegexMatchMode> = None;
    let mut do_reset = false;
    let mut do_copy = false;
    let mut do_trade_search = false;
    let mut do_unique_search: Option<String> = None;
    let mut manual_edit: Option<String> = None;

    Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0, CYAN))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            let inner_w = (ui.available_width() - 2.0).max(160.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 6.0;

            // Header bar: title + active slot badge + mode switch + reset + live N/250 badge.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("UPGRADE REGEX BUILDER")
                        .monospace()
                        .strong()
                        .size(11.0)
                        .color(CYAN),
                );
                theme::tag_badge(
                    ui,
                    &gp.slot.display_name().to_uppercase(),
                    BRAND,
                    BRAND_SOFT,
                    BRAND,
                );
                if app.slot_regex_builder.is_manually_edited {
                    theme::tag_badge(ui, "CUSTOM EDIT", GOLD, GOLD_SOFT, GOLD);
                } else if app.slot_regex_builder.was_truncated {
                    theme::tag_badge(ui, "TRIMMED <= 250", GOLD, GOLD_SOFT, GOLD);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    theme::tag_badge(
                        ui,
                        &format!("{} / {}", validation.char_count, validation.max_chars),
                        count_fg,
                        count_bg,
                        count_border,
                    );
                    if ui
                        .small_button("Reset to Slot")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_reset = true;
                    }
                    let current_mode = app.slot_regex_builder.selection.mode;
                    if theme::seg_button(
                        ui,
                        RegexMatchMode::All.label(),
                        current_mode == RegexMatchMode::All,
                        BRAND,
                    ) {
                        pending_mode = Some(RegexMatchMode::All);
                    }
                    if theme::seg_button(
                        ui,
                        RegexMatchMode::Any.label(),
                        current_mode == RegexMatchMode::Any,
                        CYAN,
                    ) {
                        pending_mode = Some(RegexMatchMode::Any);
                    }
                });
            });

            // Clickable toggle pills for stats (#1..#N), recommended_base, and leveling_unique.
            let mut pills: Vec<RegexTogglePill> = Vec::new();
            for (idx, stat) in gp.ranked_stats.iter().enumerate() {
                let active = app.slot_regex_builder.selection.is_stat_selected(idx);
                let token_preview = stat_phrase_to_token(stat).unwrap_or_else(|| "—".to_string());
                let label = format!("#{} {}", idx + 1, truncate_pill_label(stat, 38));
                let (fg, bg, border) = if active {
                    (INK, BRAND_SOFT, BRAND)
                } else {
                    (INK_DIM, BG_OBSIDIAN, BORDER)
                };
                pills.push(RegexTogglePill {
                    label,
                    hover: format!("{stat}\nPoE 2 token: \"{token_preview}\""),
                    active,
                    fg,
                    bg,
                    border,
                    action: RegexPillAction::Stat(idx),
                });
            }
            if let Some(base) = &gp.recommended_base {
                let active = app.slot_regex_builder.selection.include_base;
                let tokens = base_hint_to_tokens(base).join("|");
                let label = format!("Base: {}", truncate_pill_label(base, 32));
                let (fg, bg, border) = if active {
                    (BRONZE, BRAND_SOFT, BRONZE)
                } else {
                    (INK_DIM, BG_OBSIDIAN, BORDER)
                };
                pills.push(RegexTogglePill {
                    label,
                    hover: format!("Recommended Base: {base}\nPoE 2 token: \"{tokens}\""),
                    active,
                    fg,
                    bg,
                    border,
                    action: RegexPillAction::Base,
                });
            }
            if let Some(uniq) = &gp.leveling_unique {
                let active = app.slot_regex_builder.selection.include_unique;
                let token_preview =
                    unique_callout_to_token(uniq).unwrap_or_else(|| "—".to_string());
                let label = format!("Unique: {}", truncate_pill_label(uniq, 28));
                let (fg, bg, border) = if active {
                    (GOLD, GOLD_SOFT, GOLD)
                } else {
                    (INK_DIM, BG_OBSIDIAN, BORDER)
                };
                pills.push(RegexTogglePill {
                    label,
                    hover: format!("Leveling Unique: {uniq}\nPoE 2 token: \"{token_preview}\""),
                    active,
                    fg,
                    bg,
                    border,
                    action: RegexPillAction::Unique,
                });
            }

            if !pills.is_empty() {
                let spacing = 6.0_f32;
                let widths: Vec<f32> = pills
                    .iter()
                    .map(|p| measure_toggle_pill_width(ui, &p.label).min(inner_w))
                    .collect();
                let mut rows: Vec<Vec<usize>> = Vec::new();
                let mut current: Vec<usize> = Vec::new();
                let mut cur_w = 0.0_f32;
                for (idx, &needed) in widths.iter().enumerate() {
                    let next_w = if current.is_empty() {
                        needed
                    } else {
                        cur_w + spacing + needed
                    };
                    if !current.is_empty() && next_w > inner_w {
                        rows.push(current);
                        current = vec![idx];
                        cur_w = needed;
                    } else {
                        cur_w = next_w;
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
                            let pill = &pills[idx];
                            let btn = egui::Button::new(
                                RichText::new(&pill.label)
                                    .size(11.5)
                                    .strong()
                                    .color(pill.fg),
                            )
                            .fill(pill.bg)
                            .stroke(Stroke::new(if pill.active { 1.25 } else { 1.0 }, pill.border))
                            .corner_radius(CornerRadius::same(3));
                            let resp = ui
                                .add(btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(&pill.hover);
                            if resp.clicked() {
                                pending_action = Some(pill.action);
                            }
                        }
                    });
                }
            }

            // Editable live PoE 2 search regex + 1-click Copy Regex + Search Trade2 + optional Unique Trade2.
            let has_unique = gp.leveling_unique.is_some();
            let buttons_budget = 104.0 + 124.0 + if has_unique { 126.0 } else { 0.0 } + 24.0;
            let inline_buttons = inner_w >= buttons_budget + 200.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let edit_w = if inline_buttons {
                    (inner_w - buttons_budget).max(160.0)
                } else {
                    inner_w
                };

                let mut regex_buf = app.slot_regex_builder.regex_text.clone();
                let edit_resp = ui.add_sized(
                    vec2(edit_w, 28.0),
                    egui::TextEdit::singleline(&mut regex_buf)
                        .font(egui::FontId::monospace(12.0))
                        .text_color(if validation.exceeds_limit { RED } else { GOLD })
                        .hint_text("Toggle pills above or type a PoE 2 stash/vendor search regex..."),
                );
                if edit_resp.changed() {
                    manual_edit = Some(regex_buf);
                }

                if inline_buttons {
                    let show_copied = app
                        .slot_regex_builder
                        .copied_until
                        .is_some_and(|until| app.current_ui_time <= until);
                    let has_text = !app.slot_regex_builder.regex_text.is_empty();
                    let clicked_copy = if show_copied {
                        theme::accent_button(ui, "Copied!", GREEN, GREEN_SOFT, GREEN, true).clicked()
                    } else {
                        theme::primary_button(ui, "Copy Regex", has_text).clicked()
                    };
                    if clicked_copy && has_text {
                        do_copy = true;
                    }
                    if theme::accent_button(ui, "Search Trade2", CYAN, CYAN_SOFT, CYAN, true)
                        .on_hover_text(
                            "Open official pathofexile.com/trade2 search in your browser (100% local URL)",
                        )
                        .clicked()
                    {
                        do_trade_search = true;
                    }
                    if let Some(uniq) = &gp.leveling_unique
                        && theme::accent_button(ui, "Unique Trade2", GOLD, GOLD_SOFT, GOLD, true)
                            .on_hover_text(format!("Search official Trade2 for {uniq}"))
                            .clicked()
                    {
                        do_unique_search = Some(uniq.clone());
                    }
                }
            });

            if !inline_buttons {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let show_copied = app
                        .slot_regex_builder
                        .copied_until
                        .is_some_and(|until| app.current_ui_time <= until);
                    let has_text = !app.slot_regex_builder.regex_text.is_empty();
                    let clicked_copy = if show_copied {
                        theme::accent_button(ui, "Copied!", GREEN, GREEN_SOFT, GREEN, true).clicked()
                    } else {
                        theme::primary_button(ui, "Copy Regex", has_text).clicked()
                    };
                    if clicked_copy && has_text {
                        do_copy = true;
                    }
                    if theme::accent_button(ui, "Search Trade2", CYAN, CYAN_SOFT, CYAN, true)
                        .clicked()
                    {
                        do_trade_search = true;
                    }
                    if let Some(uniq) = &gp.leveling_unique
                        && theme::accent_button(ui, "Unique Trade2", GOLD, GOLD_SOFT, GOLD, true)
                            .clicked()
                    {
                        do_unique_search = Some(uniq.clone());
                    }
                });
            }

            if validation.exceeds_limit {
                ui.label(
                    RichText::new(
                        "Exceeds PoE 2's 250-character search limit — shorten or untoggle a pill before pasting.",
                    )
                    .size(11.0)
                    .color(RED),
                );
            } else if validation.has_unbalanced_quotes {
                ui.label(
                    RichText::new(
                        "Unbalanced quotes (\") detected — close quotes so PoE 2 matches phrases accurately.",
                    )
                    .size(11.0)
                    .color(GOLD),
                );
            } else if app.slot_regex_builder.was_truncated
                && !app.slot_regex_builder.is_manually_edited
            {
                ui.label(
                    RichText::new(format!(
                        "Dropped {} token(s) that did not fit",
                        app.slot_regex_builder.dropped_count
                    ))
                    .size(11.0)
                    .color(GOLD),
                );
            }
        });

    if let Some(action) = pending_action {
        match action {
            RegexPillAction::Stat(idx) => app.toggle_slot_regex_stat(idx),
            RegexPillAction::Base => app.toggle_slot_regex_base(),
            RegexPillAction::Unique => app.toggle_slot_regex_unique(),
        }
    } else if let Some(mode) = pending_mode {
        app.set_slot_regex_mode(mode);
    } else if do_reset {
        app.reset_slot_regex_builder();
    } else if let Some(edited) = manual_edit {
        app.set_slot_regex_manual_text(edited);
    }

    if do_copy {
        ctx.copy_text(app.slot_regex_builder.regex_text.clone());
        app.mark_slot_regex_copied();
    } else if do_trade_search {
        app.launch_trade2_slot_search(gp.slot);
    } else if let Some(uniq) = do_unique_search {
        app.launch_trade2_unique_search(&uniq);
    }
}

// ============================================================================
// TAB 2: CAMPAIGN BONUSES (16-ROW ACTS 1-6 TABLE + EXACT KPI TILES)
// ============================================================================

fn render_campaign_bonuses_tab(app: &mut CompanionApp, ui: &mut Ui) {
    let totals = catalog_totals();
    let claimed = app.session.active_build_claimed_totals();
    let done_count = app.session.active_build_claimed_bonus_count();
    let active_build_name = app
        .session
        .active_build()
        .map(|b| b.name.clone())
        .unwrap_or_else(|| "No Build Selected".to_string());
    let partner_connected = is_lan_partner_connected(app);
    let remote_slot = partner_slot_for(app.session.local_player_slot);
    let partner_display_name = app.session.effective_partner_name().to_string();

    // Exact KPI summary tiles for the active build: 24 WS Passives, 100 Max Spirit,
    // 30% Elemental Resists, 20 Flat Max Life, 5% Max Life + completed row count.
    ui.columns(6, |cols| {
        kpi_tile(
            &mut cols[0],
            &format!(
                "{} / {}",
                claimed.weapon_set_passives, totals.weapon_set_passives
            ),
            "Weapon Set Passives",
            BRAND,
        );
        kpi_tile(
            &mut cols[1],
            &format!("+{} / +{}", claimed.max_spirit, totals.max_spirit),
            "Max Spirit",
            PURPLE,
        );
        kpi_tile(
            &mut cols[2],
            &format!(
                "+{}% / +{}%",
                claimed.total_elemental_res(),
                totals.total_elemental_res()
            ),
            "Elemental Resists",
            CYAN,
        );
        kpi_tile(
            &mut cols[3],
            &format!("+{} / +{}", claimed.flat_max_life, totals.flat_max_life),
            "Flat Max Life",
            GREEN,
        );
        kpi_tile(
            &mut cols[4],
            &format!(
                "+{}% / +{}%",
                claimed.percent_max_life, totals.percent_max_life
            ),
            "% Max Life",
            GOLD,
        );
        kpi_tile(
            &mut cols[5],
            &format!("{done_count} / 16"),
            "Build Completed",
            BLUE,
        );
    });

    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            theme::card_heading(
                ui,
                &format!("PoE 2 1.0 Campaign Bonuses — {active_build_name} ({done_count}/16)"),
            );
            ui.add_space(8.0);
            if theme::seg_button(ui, "All Acts", app.bonus_act_filter.is_none(), BRAND) {
                app.bonus_act_filter = None;
            }
            for act in 1..=6u8 {
                if theme::seg_button(
                    ui,
                    &format!("Act {act}"),
                    app.bonus_act_filter == Some(act),
                    BRAND,
                ) {
                    app.bonus_act_filter = Some(act);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::tag_badge(
                    ui,
                    "Reminder: Right-Click Dropped Books & Skulls!",
                    GOLD,
                    GOLD_SOFT,
                    GOLD,
                );
            });
        });

        ui.add_space(6.0);
        egui::Grid::new("campaign_bonuses_table")
            .num_columns(6)
            .striped(true)
            .spacing([12.0, 8.0])
            .min_col_width(60.0)
            .show(ui, |ui| {
                for hdr in [
                    "Act",
                    "Zone / Milestone",
                    "Permanent Reward",
                    "Prompt & Verification",
                    "Action Reminder",
                    "Status",
                ] {
                    ui.label(RichText::new(hdr).strong().size(11.5).color(BRONZE));
                }
                ui.end_row();

                let act_filter = app.bonus_act_filter;
                for row in BONUS_CATALOG
                    .iter()
                    .filter(|r| act_filter.is_none() || act_filter == Some(r.act))
                {
                    ui.label(
                        RichText::new(format!("Act {}", row.act))
                            .monospace()
                            .strong()
                            .color(BRONZE),
                    );
                    ui.label(RichText::new(row.label).strong().color(INK));
                    ui.label(RichText::new(row.reward_summary).color(INK_SECONDARY));

                    if row.zone_id_verified {
                        let ids = row.verified_zone_ids.join(", ");
                        theme::tag_badge(
                            ui,
                            &format!("Verified ID ({ids})"),
                            GREEN,
                            GREEN_SOFT,
                            GREEN,
                        );
                    } else if row.auto_prompt_enabled {
                        theme::tag_badge(
                            ui,
                            "Friendly-Name Prompt (ID unverified)",
                            CYAN,
                            CYAN_SOFT,
                            CYAN,
                        );
                    } else {
                        theme::tag_badge(
                            ui,
                            "Aggregate Quest (No auto-prompt)",
                            INK_DIM,
                            BG_STAGE,
                            BORDER,
                        );
                    }

                    if row.requires_right_click {
                        theme::tag_badge(ui, "Right-Click Dropped Item!", GOLD, GOLD_SOFT, GOLD);
                    } else {
                        ui.label(RichText::new("Auto / Altar").monospace().size(11.0).color(INK_DIM));
                    }

                    ui.horizontal(|ui| {
                        let mut done = app.session.is_active_build_bonus_claimed(row.id);
                        if ui.checkbox(&mut done, "Done").changed() {
                            app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
                                build_id: app.session.active_build_id.clone(),
                                bonus_id: row.id.to_string(),
                                claimed: done,
                                now_ms: now_unix_ms(),
                            });
                        }
                        if partner_connected && app.session.is_bonus_claimed(row.id, remote_slot) {
                            theme::tag_badge(
                                ui,
                                &format!("{partner_display_name}: Done"),
                                CYAN,
                                CYAN_SOFT,
                                CYAN,
                            );
                        }
                    });
                    ui.end_row();
                }
            });

        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "Note: Only Act 1 internal zone IDs (b1=G1_2, b2=G1_12, b3=G1_15) are verified from live logs. Acts 2-6 single-zone rows use friendly scene-name matching until real logs verify internal IDs; aggregate quest rows (Act N Quests, Tribal Medicine / Act 4, Ziggurat Milestones) never auto-prompt.",
            )
            .size(11.5)
            .color(INK_DIM),
        );
    });
}

fn kpi_tile(ui: &mut Ui, value: &str, label: &str, accent: Color32) {
    theme::plate_frame(BORDER).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(value).strong().size(18.0).color(accent));
        ui.label(RichText::new(label).size(10.5).color(INK_MUTED));
    });
}

// ============================================================================
// TAB 3: CO-OP LOOT FILTER
// ============================================================================

fn render_loot_filter_tab(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let busy_install = app.updater.install_in_progress();
    let live_area_level = app
        .session
        .local_status
        .area_level
        .unwrap_or(app.session.local_status.level.max(1));

    // Mode, Tier Bucket, Audio, and Write/Push controls.
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let mut changed = false;
            if theme::seg_button(
                ui,
                "Co-Op (Slot 1 Assassin + Slot 2 Spirit Walker)",
                app.filter_mode == FilterMode::CoOp,
                BRAND,
            ) {
                app.filter_mode = FilterMode::CoOp;
                changed = true;
            }
            if theme::seg_button(
                ui,
                "Solo (Ice Shot Deadeye)",
                app.filter_mode == FilterMode::Solo,
                BLUE,
            ) {
                app.filter_mode = FilterMode::Solo;
                changed = true;
            }

            ui.separator();

            for (choice, label) in [
                (FilterTierChoice::Acts1To3, "Acts 1-3"),
                (FilterTierChoice::Acts4To6, "Acts 4-6"),
                (FilterTierChoice::EarlyMaps, "Early Maps"),
                (
                    FilterTierChoice::Auto,
                    &format!("Auto (Lv {live_area_level})"),
                ),
            ] {
                if theme::seg_button(ui, label, app.filter_tier_choice == choice, CYAN) {
                    app.filter_tier_choice = choice;
                    changed = true;
                }
            }

            ui.separator();

            if theme::seg_button(
                ui,
                "Chimes Only (1-16)",
                app.filter_sound_mode == SoundMode::ChimesOnly,
                GOLD,
            ) {
                app.filter_sound_mode = SoundMode::ChimesOnly;
                changed = true;
            }
            if theme::seg_button(
                ui,
                "Chimes + Custom WAVs",
                app.filter_sound_mode == SoundMode::ChimesPlusWav,
                GOLD,
            ) {
                app.filter_sound_mode = SoundMode::ChimesPlusWav;
                changed = true;
            }

            if changed {
                app.recompile_preview_filter();
            }
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "Audio behavior: in Chimes + Custom WAVs mode, bundled PCM16 nem_*.wav alert chimes (or your custom replacements) are written alongside the .filter and synced over LAN; CustomAlertSoundOptional replaces the chime when present and falls back to PlayAlertSound when absent.",
            )
            .size(11.5)
            .color(INK_MUTED),
        );

        if app.filter_sound_mode == SoundMode::ChimesPlusWav {
            let active_attachments = app.current_filter_profile().sound_attachments;
            let mut replace_request: Option<(String, std::path::PathBuf)> = None;
            let mut reset_wavs = false;
            ui.add_space(4.0);
            theme::plate_frame(GOLD).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("ATTACHED WAV CHIMES (WRITTEN & LAN-SYNCED):")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(GOLD),
                    );
                    if !app.custom_wav_overrides.is_empty()
                        && ui.small_button("Reset Bundled WAVs").clicked()
                    {
                        reset_wavs = true;
                    }
                });
                for att in &active_attachments {
                    let is_custom = app.custom_wav_overrides.contains_key(&att.filename);
                    let size_kb = (att.bytes.len() as f64) / 1024.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} ({size_kb:.1} KiB)", att.filename))
                                .monospace()
                                .size(11.5)
                                .color(INK),
                        );
                        if is_custom {
                            theme::tag_badge(ui, "Custom", CYAN, CYAN_SOFT, CYAN);
                        } else {
                            theme::tag_badge(ui, "Bundled PCM16", GREEN, GREEN_SOFT, GREEN);
                        }
                        if ui.small_button("Replace WAV...").clicked()
                            && let Some(picked) = rfd::FileDialog::new()
                                .set_title(format!("Choose replacement WAV for {}", att.filename))
                                .add_filter("Audio", &["wav"])
                                .pick_file()
                        {
                            replace_request = Some((att.filename.clone(), picked));
                        }
                    });
                }
            });
            if reset_wavs {
                app.clear_custom_wav_overrides();
            } else if let Some((slot, path)) = replace_request {
                app.set_custom_wav_from_path(&slot, &path);
            }
        }

        ui.add_space(6.0);
        // Optional Local Base Filter Picker (explicitly supports extensionless OnlineFilters\LNvjELiB per D4!).
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Base Filter (persisted in state.json; supports extensionless OnlineFilters\\LNvjELiB):")
                    .size(11.5)
                    .color(BRONZE),
            );
            ui.add(
                egui::TextEdit::singleline(&mut app.base_filter_path_input)
                    .desired_width(340.0)
                    .hint_text("Built-in PoE 2 1.0 baseline (or path to NeverSink 1.0.0a)"),
            );
            if ui.button("Load Path").clicked() {
                let p = std::path::PathBuf::from(app.base_filter_path_input.trim());
                if !app.base_filter_path_input.trim().is_empty() {
                    app.load_custom_base_filter_from_path(p);
                }
            }
            if ui.button("Browse Base File...").clicked() {
                // Deliberately NO .filter extension filter so extensionless OnlineFilters\LNvjELiB is selectable (D4).
                if let Some(picked) = rfd::FileDialog::new()
                    .set_title("Choose NeverSink Base Filter (including extensionless OnlineFilters files)")
                    .set_directory(&app.paths.poe2_user_dir)
                    .pick_file()
                {
                    app.load_custom_base_filter_from_path(picked);
                }
            }
            if (app.base_filter_content.is_some() || app.base_filter_path.is_some())
                && ui.button("Use Built-In Baseline").clicked()
            {
                app.reset_to_builtin_base_filter();
            }
        });

        if let Some(err) = &app.base_filter_error {
            ui.add_space(4.0);
            Frame::new()
                .fill(RED_SOFT)
                .stroke(Stroke::new(1.5, RED))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("BASE FILTER WARNING: {err}")).strong().color(RED));
                });
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if theme::accent_button(
                ui,
                "Write Local .filter",
                CYAN,
                CYAN_SOFT,
                CYAN,
                !busy_install,
            )
            .clicked()
            {
                app.write_local_filter_now();
            }
            let push_label = format!(
                "1-Click Push .filter to {}",
                app.session.effective_partner_name()
            );
            if theme::primary_button(ui, &push_label, !busy_install).clicked() {
                app.push_filter_to_peer();
            }
            if ui.button("Copy Override Block").clicked() {
                let snippet = app.compiled_fence_snippet();
                ctx.copy_text(snippet);
                app.set_toast("Copied generated [[0100]] override block!", false);
            }
        });
    });

    // Safety lock + Client.txt Reload Badge + FilterSyncAck Badge + First-Use Instruction.
    Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0, GREEN))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                theme::tag_badge(ui, "NEVERSINK [[0100]] SAFE", GREEN, GREEN_SOFT, GREEN);
                ui.label(
                    RichText::new(
                        "Excludes Uniques, Vaal Uniques, 3S Bows/Crossbows, 2S Daggers/Sceptres/Foci, Quality >= 21, Corrupted/Mirrored, Unid Tier >= 2, ilvl 81+ (79+ Foci), and [0301] chancing bases.",
                    )
                    .size(11.5)
                    .color(INK_SECONDARY),
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                // Client.txt filter-reload verification badge.
                match &app.session.local_status.filter_last_reloaded {
                    Some(status) if status.succeeded => {
                        theme::tag_badge(
                            ui,
                            &format!(
                                "Client.txt Reload: {} -> Result: true",
                                status.filter_name
                            ),
                            GREEN,
                            GREEN_SOFT,
                            GREEN,
                        );
                    }
                    Some(status) => {
                        theme::tag_badge(
                            ui,
                            &format!(
                                "Client.txt Reload: {} -> Result: false",
                                status.filter_name
                            ),
                            RED,
                            RED_SOFT,
                            RED,
                        );
                    }
                    None => {
                        theme::tag_badge(
                            ui,
                            "Client.txt Reload: Awaiting manual Reload Filter",
                            GOLD,
                            GOLD_SOFT,
                            GOLD,
                        );
                    }
                }

                // FilterSyncAck badge.
                if let Some(ack) = &app.last_filter_sync_ack {
                    let short = &ack.sha256_hex[..ack.sha256_hex.len().min(10)];
                    if ack.accepted {
                        theme::tag_badge(
                            ui,
                            &format!("LAN FilterSyncAck: OK ({} · {short}...)", ack.filename),
                            CYAN,
                            CYAN_SOFT,
                            CYAN,
                        );
                    } else {
                        theme::tag_badge(
                            ui,
                            &format!(
                                "LAN FilterSyncAck: REJECTED ({})",
                                ack.message.as_deref().unwrap_or("error")
                            ),
                            RED,
                            RED_SOFT,
                            RED,
                        );
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "First-use setup: In Path of Exile 2 open Options -> Game -> Item Filter, pick Nem-CoOp-NeverSink.filter (or Nem-Solo-NeverSink.filter), and click Reload Filter after writing or receiving updates.",
                )
                .size(11.5)
                .color(GOLD),
            );
            if let Some(write_msg) = &app.last_write_status {
                ui.label(RichText::new(write_msg).monospace().size(11.0).color(INK_MUTED));
            }
        });

    // Two-column Preview + Generated Block Inspection.
    ui.columns(2, |cols| {
        // Left: Ground-loot visual preview matching Click 2 prototype.
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            theme::card_heading(ui, "Ground-Loot Beam & Label Preview");
            ui.add_space(6.0);

            Frame::new()
                .fill(BG_VOID)
                .stroke(Stroke::new(1.0, BORDER_STRONG))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(16, 16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        loot_plate(
                            ui,
                            "NEVERSINK [[1000]] UNTOUCHED",
                            "DIVINE ORB",
                            Color32::from_rgb(0x99, 0x1B, 0x1B),
                            Color32::from_rgb(0xFF, 0xF8, 0xEB),
                            Color32::from_rgb(0xC8, 0x1E, 0x1E),
                        );
                        loot_plate(
                            ui,
                            "CHASE UNIQUE PROTECTED (Rarity <= Rare)",
                            "UNIQUE DROP · NeverSink [[2900]]",
                            Color32::from_rgb(0xFF, 0xD2, 0xC4),
                            Color32::from_rgb(0x26, 0x0B, 0x06),
                            Color32::from_rgb(0xFF, 0x5A, 0x36),
                        );
                        if app.filter_mode == FilterMode::CoOp {
                            loot_plate(
                                ui,
                                "CO-OP SLOT 1 · PURPLE DIAMOND (Sockets <= 1)",
                                "IMPALING DAGGER",
                                Color32::from_rgb(0xF0, 0xD4, 0xFF),
                                Color32::from_rgb(0x19, 0x0B, 0x26),
                                PURPLE,
                            );
                            loot_plate(
                                ui,
                                "CO-OP SLOT 2 · CYAN TRIANGLE (Sockets <= 2)",
                                "BOMBARD CROSSBOW",
                                Color32::from_rgb(0xB8, 0xF6, 0xFF),
                                Color32::from_rgb(0x06, 0x1D, 0x26),
                                CYAN,
                            );
                            loot_plate(
                                ui,
                                "CO-OP SLOT 2 · CYAN TRIANGLE (Sockets <= 1, ilvl <= 78)",
                                "RATTLING SCEPTRE / FOCUS",
                                Color32::from_rgb(0xB8, 0xF6, 0xFF),
                                Color32::from_rgb(0x06, 0x1D, 0x26),
                                CYAN,
                            );
                        } else {
                            loot_plate(
                                ui,
                                "SOLO BOW · BLUE STAR (Sockets <= 2)",
                                "DUALSTRING BOW",
                                Color32::from_rgb(0xDB, 0xEA, 0xFE),
                                Color32::from_rgb(0x09, 0x18, 0x2E),
                                BLUE,
                            );
                            loot_plate(
                                ui,
                                "SOLO QUIVER · BLUE STAR (Sockets == 0)",
                                "PENETRATING QUIVER",
                                Color32::from_rgb(0xDB, 0xEA, 0xFE),
                                Color32::from_rgb(0x09, 0x18, 0x2E),
                                BLUE,
                            );
                        }
                    });
                });
        });

        // Right: Generated [[0100]] override block inspection view.
        theme::card_frame().show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                theme::card_heading(ui, "Generated [[0100]] Override Block");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(c) = &app.compiled_filter {
                        ui.label(
                            RichText::new(format!(
                                "{} · {} blocks · {}",
                                c.filename,
                                c.active_rule_count,
                                c.effective_tier.label()
                            ))
                            .monospace()
                            .size(10.5)
                            .color(CYAN),
                        );
                    }
                });
            });
            ui.add_space(4.0);
            let mut snippet = app.compiled_fence_snippet();
            ScrollArea::vertical()
                .id_salt("filter_code_scroll")
                .max_height(340.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut snippet)
                            .font(egui::TextStyle::Monospace)
                            .interactive(false)
                            .desired_width(f32::INFINITY),
                    );
                });
        });
    });
}

fn loot_plate(ui: &mut Ui, subtitle: &str, title: &str, fg: Color32, bg: Color32, border: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(2.0, border))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(14, 7))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(subtitle).monospace().size(9.5).color(border));
                ui.label(RichText::new(title).strong().size(13.5).color(fg));
            });
        });
}

// ============================================================================
// TAB 4: CO-OP & SETTINGS
// ============================================================================

fn render_settings_tab(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let busy_install = app.updater.install_in_progress();

    ui.columns(2, |cols| {
        // Left: Local Player Slot & LAN Co-Op Firewall Info.
        cols[0].vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            theme::card_frame().show(ui, |ui| {
                let card_w = (ui.available_width() - 2.0).max(200.0);
                ui.set_width(card_w);
                ui.set_max_width(card_w);
                theme::card_heading(ui, "Local Player Identity & Co-Op Names");
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::seg_button(
                        ui,
                        "Player 1 (Host Default · Slot 1)",
                        app.session.local_player_slot == PlayerSlot::David,
                        PURPLE,
                    ) {
                        app.set_local_player_slot_and_sync_lan(ctx, PlayerSlot::David);
                    }
                    if theme::seg_button(
                        ui,
                        "Partner (Joiner Default · Slot 2)",
                        app.session.local_player_slot == PlayerSlot::Dj,
                        CYAN,
                    ) {
                        app.set_local_player_slot_and_sync_lan(ctx, PlayerSlot::Dj);
                    }
                });
                ui.add_space(6.0);
                let mut commit_names = false;
                let input_w = ((card_w - 220.0) / 2.0).clamp(110.0, 180.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Your Name:").size(11.5).color(BRONZE));
                    let local_resp = ui.add(
                        egui::TextEdit::singleline(&mut app.settings_local_name_input)
                            .desired_width(input_w)
                            .char_limit(32)
                            .hint_text("Player 1"),
                    );
                    ui.label(RichText::new("Partner Name:").size(11.5).color(BRONZE));
                    let partner_resp = ui.add(
                        egui::TextEdit::singleline(&mut app.settings_partner_name_input)
                            .desired_width(input_w)
                            .char_limit(32)
                            .hint_text("Partner"),
                    );
                    let names_dirty =
                        sanitize_display_name(&app.settings_local_name_input, 32)
                            != app.session.local_player_name
                            || sanitize_display_name(&app.settings_partner_name_input, 32)
                                != app.session.partner_name;
                    if (local_resp.lost_focus() || partner_resp.lost_focus()) && names_dirty {
                        commit_names = true;
                    }
                    if theme::accent_button(
                        ui,
                        "Save Names",
                        CYAN,
                        CYAN_SOFT,
                        CYAN,
                        !busy_install,
                    )
                    .clicked()
                    {
                        commit_names = true;
                    }
                });
                if commit_names {
                    app.save_player_names_from_settings(ctx);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Persisted locally in state.json for Co-Op attribution and display labels.",
                        )
                        .size(11.5)
                        .color(INK_MUTED),
                    )
                    .wrap(),
                );
            });

            // Starter Builds Library card (O1: Restore deleted starters cleanly).
            theme::card_frame().show(ui, |ui| {
                let card_w = (ui.available_width() - 2.0).max(200.0);
                ui.set_width(card_w);
                ui.set_max_width(card_w);
                theme::card_heading(ui, "Starter Build Library");
                ui.add_space(4.0);
                let missing = app.session.missing_starter_build_count();
                ui.horizontal_wrapped(|ui| {
                    let btn_label = if missing > 0 {
                        format!("Restore Starter Builds ({missing} missing)")
                    } else {
                        "Restore Starter Builds".to_string()
                    };
                    if theme::accent_button(
                        ui,
                        &btn_label,
                        CYAN,
                        CYAN_SOFT,
                        CYAN,
                        !busy_install && missing > 0,
                    )
                    .clicked()
                    {
                        app.restore_starter_builds();
                    }
                    let status_note = if missing == 0 {
                        "All 3 starter builds loaded".to_string()
                    } else {
                        "Restores only missing starter examples without overwriting renamed or custom builds."
                            .to_string()
                    };
                    ui.add(
                        egui::Label::new(RichText::new(status_note).size(11.5).color(INK_MUTED))
                            .wrap(),
                    );
                });
            });

            theme::card_frame().show(ui, |ui| {
                let card_w = (ui.available_width() - 2.0).max(200.0);
                ui.set_width(card_w);
                ui.set_max_width(card_w);
                ui.horizontal(|ui| {
                    theme::card_heading(ui, "Zero-Config LAN Co-Op Sync");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::accent_button(
                            ui,
                            "Open 4-Digit PIN Modal",
                            CYAN,
                            CYAN_SOFT,
                            CYAN,
                            !busy_install,
                        )
                        .clicked()
                        {
                            app.lan_modal_open = true;
                        }
                    });
                });
                ui.add_space(4.0);

                theme::plate_frame(BORDER).show(ui, |ui| {
                    let plate_w = (ui.available_width() - 2.0).max(160.0);
                    ui.set_width(plate_w);
                    ui.set_max_width(plate_w);
                    if app.lan_ui.hosting {
                        let connect_addr = app.host_connect_address();
                        let pin = app
                            .lan_ui
                            .active_pin
                            .clone()
                            .unwrap_or_else(|| "----".to_string());
                        let udp_port = app
                            .lan_ui
                            .host_udp_addr
                            .map(|a| a.port())
                            .unwrap_or(nem_poe2_lan::DEFAULT_UDP_DISCOVERY_PORT);
                        let copied_active = app
                            .lan_ui
                            .host_addr_copied_until
                            .is_some_and(|until| app.current_ui_time <= until);
                        let can_copy = connect_addr.is_some();
                        ui.horizontal_wrapped(|ui| {
                            if let Some(addr) = connect_addr.as_deref() {
                                ui.label(
                                    RichText::new(format!("Host Address: {addr}"))
                                        .monospace()
                                        .strong()
                                        .size(12.0)
                                        .color(INK),
                                );
                            } else {
                                ui.label(
                                    RichText::new("LAN IP not detected, use Scan or ipconfig")
                                        .monospace()
                                        .strong()
                                        .size(11.0)
                                        .color(GOLD),
                                );
                            }
                            theme::tag_badge(ui, &format!("PIN {pin}"), CYAN, CYAN_SOFT, CYAN);
                            let copy_label = if copied_active && can_copy {
                                "Copied!"
                            } else {
                                "Copy Address"
                            };
                            let (fg, bg, border) = if copied_active && can_copy {
                                (GREEN, GREEN_SOFT, GREEN)
                            } else if can_copy {
                                (BRAND, BRAND_SOFT, BRAND)
                            } else {
                                (INK_DIM, BG_STAGE, BORDER)
                            };
                            if theme::accent_button(ui, copy_label, fg, bg, border, can_copy)
                                .clicked()
                            {
                                let _ = app.copy_host_address(ctx);
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Listening on TCP {} · Answering Joiner UDP probes on :{udp_port}",
                                    app.lan_ui
                                        .host_tcp_addr
                                        .map(|a| a.to_string())
                                        .unwrap_or_default()
                                ))
                                .monospace()
                                .size(10.5)
                                .color(INK_MUTED),
                            )
                            .wrap(),
                        );
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Host listeners stopped (0.0.0.0:47222 / UDP :47223 bound ONLY while Host Co-Op is active).",
                                )
                                .monospace()
                                .size(11.5)
                                .color(INK_SECONDARY),
                            )
                            .wrap(),
                        );
                    }
                });

                Frame::new()
                    .fill(BRAND_SOFT)
                    .stroke(Stroke::new(1.0, BRAND))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let note_w = (ui.available_width() - 2.0).max(160.0);
                        ui.set_width(note_w);
                        ui.set_max_width(note_w);
                        ui.label(
                            RichText::new("HOST-ONLY PRIVATE NETWORK FIREWALL NOTE")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(BRAND),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Windows Defender Firewall shows one Private Network Allow prompt the first time the Host toggles Host Co-Op ON (TCP 47222 + UDP 47223). The Joiner (Partner PC) uses ephemeral outbound UDP probes and pulls filters via authenticated HTTP GET — ZERO inbound firewall ports are opened on the Joiner PC.",
                                )
                                .size(11.5)
                                .color(INK_SECONDARY),
                            )
                            .wrap(),
                        );
                    });
            });

            // Official Trade2 Search settings card (v0.2.3).
            theme::card_frame().show(ui, |ui| {
                let card_w = (ui.available_width() - 2.0).max(200.0);
                ui.set_width(card_w);
                ui.set_max_width(card_w);
                theme::card_heading(ui, "Official Trade2 Search (pathofexile.com/trade2)");
                ui.add_space(4.0);

                let mut next_settings = app.session.trade2_settings.clone();
                let mut changed = false;

                ui.label(
                    RichText::new("Active PoE 2 1.0 League:")
                        .size(11.5)
                        .color(BRONZE),
                );
                ui.horizontal_wrapped(|ui| {
                    for league in VERIFIED_TRADE2_LEAGUES {
                        let active = next_settings.effective_league().eq_ignore_ascii_case(league);
                        if theme::seg_button(ui, league, active, CYAN) {
                            next_settings.league = league.to_string();
                            app.settings_trade_league_input = league.to_string();
                            changed = true;
                        }
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Custom League:").size(11.5).color(INK_MUTED));
                    let edit_w = (card_w - 190.0).max(140.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.settings_trade_league_input)
                            .desired_width(edit_w)
                            .hint_text("Conquerors of Wraeclast"),
                    );
                    if ui.button("Apply").clicked() {
                        let trimmed = app.settings_trade_league_input.trim().to_string();
                        next_settings.league = if trimmed.is_empty() {
                            nem_poe2_core::DEFAULT_TRADE2_LEAGUE.to_string()
                        } else {
                            trimmed
                        };
                        app.settings_trade_league_input = next_settings.league.clone();
                        changed = true;
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Seller Status:").size(11.5).color(BRONZE));
                    egui::ComboBox::from_id_salt("trade2_status_combo")
                        .selected_text(next_settings.status.display_label())
                        .width(210.0)
                        .show_ui(ui, |ui| {
                            for st in Trade2Status::ALL {
                                if ui
                                    .selectable_value(
                                        &mut next_settings.status,
                                        st,
                                        st.display_label(),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Max Buyout:").size(11.5).color(BRONZE));
                    let amt_resp = ui.add(
                        egui::TextEdit::singleline(&mut app.settings_trade_max_buyout_input)
                            .desired_width(72.0)
                            .hint_text("No cap"),
                    );
                    if amt_resp.changed() {
                        let trimmed = app.settings_trade_max_buyout_input.trim();
                        if trimmed.is_empty() {
                            next_settings.max_buyout_amount = None;
                            changed = true;
                        } else if let Ok(v) = trimmed.parse::<u32>() {
                            next_settings.max_buyout_amount = (v > 0).then_some(v);
                            changed = true;
                        }
                    }
                    egui::ComboBox::from_id_salt("trade2_currency_combo")
                        .selected_text(next_settings.max_buyout_currency.display_label())
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            for cur in Trade2Currency::ALL {
                                if ui
                                    .selectable_value(
                                        &mut next_settings.max_buyout_currency,
                                        cur,
                                        cur.display_label(),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                    if next_settings.max_buyout_amount.is_some() && ui.small_button("Clear").clicked()
                    {
                        next_settings.max_buyout_amount = None;
                        app.settings_trade_max_buyout_input.clear();
                        changed = true;
                    }
                });

                if ui
                    .checkbox(
                        &mut next_settings.cap_req_level,
                        "Cap max required level to live character / bracket level",
                    )
                    .changed()
                {
                    changed = true;
                }

                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "100% offline URL builder — zero background API calls. Sign in to pathofexile.com once in your default browser so 1-click searches auto-execute.",
                        )
                        .size(11.0)
                        .color(GOLD),
                    )
                    .wrap(),
                );

                if changed {
                    app.update_trade2_settings(next_settings);
                }
            });
        });

        // Right: AppPaths & Option A1 In-App Self-Updater.
        cols[1].vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            theme::card_frame().show(ui, |ui| {
                let card_w = (ui.available_width() - 2.0).max(200.0);
                ui.set_width(card_w);
                ui.set_max_width(card_w);
                theme::card_heading(ui, "Local Paths (AppPaths · Strictly Read-Only Log)");
                ui.add_space(4.0);

                ui.add(
                    egui::Label::new(
                        RichText::new("Client.txt (auto-detected via Steam libraryfolders.vdf or standalone):")
                            .size(11.5)
                            .color(BRONZE),
                    )
                    .wrap(),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut app.settings_client_log_input)
                            .desired_width((card_w - 196.0).max(120.0))
                            .hint_text("Path to Path of Exile 2\\logs\\Client.txt"),
                    );
                    if ui.button("Browse...").clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .set_title("Locate Path of Exile 2 logs\\Client.txt")
                            .add_filter("Log file", &["txt"])
                            .pick_file()
                    {
                        app.settings_client_log_input = file.display().to_string();
                    }
                    if ui.button("Auto-Detect").clicked() {
                        app.auto_detect_client_log(ctx);
                    }
                });

                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new("PoE 2 User Directory (Documents\\My Games\\Path of Exile 2\\):")
                            .size(11.5)
                            .color(BRONZE),
                    )
                    .wrap(),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut app.settings_poe2_dir_input)
                            .desired_width((card_w - 104.0).max(120.0)),
                    );
                    if ui.button("Browse...").clicked()
                        && let Some(dir) = rfd::FileDialog::new()
                            .set_title("Choose Documents\\My Games\\Path of Exile 2")
                            .pick_folder()
                    {
                        app.settings_poe2_dir_input = dir.display().to_string();
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::primary_button(ui, "Save & Apply Paths", !busy_install).clicked() {
                        app.apply_paths_from_settings(ctx);
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Data Dir: {}", app.paths.data_dir.display()))
                                .monospace()
                                .size(10.5)
                                .color(INK_DIM),
                        )
                        .truncate(),
                    )
                    .on_hover_text(app.paths.data_dir.display().to_string());
                });
            });

            // Option A1 In-App Self-Updater panel.
            theme::card_frame().show(ui, |ui| {
                let card_w = (ui.available_width() - 2.0).max(200.0);
                ui.set_width(card_w);
                ui.set_max_width(card_w);
                theme::card_heading(ui, "Option A1 In-App Self-Updater (SHA-256 Verified)");
                ui.add_space(4.0);

                let cap = app.updater.capability();
                let status_line = match &app.updater.status {
                    UpdateStatus::Idle => format!("Installed: v{CURRENT_VERSION}"),
                    UpdateStatus::Checking { .. } => updater::STATUS_CHECKING.to_string(),
                    UpdateStatus::UpToDate => updater::label_up_to_date(CURRENT_VERSION),
                    UpdateStatus::Available(info) => updater::label_version_available(&info.version),
                    UpdateStatus::Downloading { info, progress } => {
                        format!("Downloading v{} ({})", info.version, progress.format_label())
                    }
                    UpdateStatus::Verifying { .. } => updater::STATUS_VERIFYING.to_string(),
                    UpdateStatus::ReadyToInstall { info, .. } => {
                        format!("v{} verified and ready to install.", info.version)
                    }
                    UpdateStatus::Installing { .. } => updater::STATUS_INSTALLING.to_string(),
                    UpdateStatus::Error { message, .. } => format!("Error: {message}"),
                };
                ui.add(egui::Label::new(RichText::new(status_line).size(12.0).color(INK_SECONDARY)).wrap());
                match cap {
                    InstallCapability::Supported => {
                        ui.add(
                            egui::Label::new(
                                RichText::new("In-app atomic swap supported (per-user writable install dir).")
                                    .size(11.0)
                                    .color(GREEN),
                            )
                            .wrap(),
                        );
                    }
                    InstallCapability::ReadOnly(reason) | InstallCapability::Unsupported(reason) => {
                        ui.add(egui::Label::new(RichText::new(reason).size(11.0).color(GOLD)).wrap());
                    }
                }

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let can_check = !app.updater.is_busy();
                    if theme::accent_button(
                        ui,
                        updater::BTN_CHECK_FOR_UPDATES,
                        CYAN,
                        CYAN_SOFT,
                        CYAN,
                        can_check,
                    )
                    .clicked()
                    {
                        app.updater.start_check(true);
                    }
                    if app.updater.show_pill() && ui.button("Toggle Update Drawer").clicked() {
                        app.updater.drawer_open = !app.updater.drawer_open;
                    }
                    if ui.button(updater::BTN_OPEN_GITHUB_RELEASE).clicked() {
                        updater::open_release_url(updater::RELEASES_PAGE_URL);
                    }
                });
            });
        });
    });
}

// ============================================================================
// ALWAYS-ON-TOP COMPACT MINI-BAR (1240x46)
// ============================================================================

pub fn render_compact_minibar(app: &mut CompanionApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let busy_install = app.updater.install_in_progress();

    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG_OBSIDIAN).inner_margin(Margin::ZERO))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            theme::paint_spectrum_bar(ui);

            Frame::new()
                .fill(BG_OBSIDIAN)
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
                                    RichText::new(format!("{} -> {sup}", lead.primary_gem))
                                        .size(11.5)
                                        .color(PURPLE),
                                );
                            }
                            if ui.small_button("Regex").clicked() {
                                ctx.copy_text(bracket.vendor_regex.clone());
                                app.set_toast("Copied vendor regex!", false);
                            }
                        }

                        // Active zone prompt or first unclaimed bonus quick checkbox for active build.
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
                                    .color(GOLD),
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
                            if let Some(remote) = &app.session.remote_status {
                                ui.label(
                                    RichText::new(format!(
                                        "{} Lv {}",
                                        app.session.effective_partner_name(),
                                        remote.level
                                    ))
                                    .monospace()
                                    .size(11.0)
                                    .color(CYAN),
                                );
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
    let border = if toast.is_error { RED } else { CYAN };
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
                .stroke(Stroke::new(1.5, border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.label(RichText::new(&toast.text).strong().size(12.0).color(INK));
                });
        });
}

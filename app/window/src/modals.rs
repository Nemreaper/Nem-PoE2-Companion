//! Modal windows for `Nem PoE2 Companion`:
//! 1. Zero-Config LAN 4-Digit PIN Modal (`Host Co-Op` + `Join Co-Op`)
//! 2. Build Import & Bracket Editor Modal (`GGG .build JSON`, `PoB2 Share Code`,
//!    `Edit Current Bracket`)

use std::net::SocketAddr;

use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::app::{CompanionApp, ImportModalTab, LanModalTab};
use crate::theme::{
    self, BG_OBSIDIAN, BG_STAGE, BG_VOID, BORDER, BORDER_STRONG, BRAND, BRAND_SOFT, BRONZE, CYAN,
    CYAN_SOFT, GOLD, GOLD_SOFT, GREEN, GREEN_SOFT, INK, INK_DIM, INK_MUTED, INK_SECONDARY, RED,
    RED_SOFT,
};

/// Renders the LAN 4-Digit PIN Modal when `app.lan_modal_open` is true.
pub fn render_lan_modal(app: &mut CompanionApp, ctx: &egui::Context) {
    if !app.lan_modal_open {
        return;
    }
    let busy_install = app.updater.install_in_progress();
    let mut open = app.lan_modal_open;

    egui::Window::new("Zero-Config LAN Co-Op Sync (4-Digit PIN)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([620.0, 420.0])
        .show(ctx, |ui| {
            ui.label(
                RichText::new("Home Wi-Fi / LAN only · Zero cloud accounts · Constant-time Bearer 4-digit PIN auth")
                    .size(11.5)
                    .color(INK_MUTED),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                if theme::seg_button(
                    ui,
                    "Host Co-Op (Host PC)",
                    app.lan_modal_tab == LanModalTab::Host,
                    BRAND,
                ) {
                    app.lan_modal_tab = LanModalTab::Host;
                }
                if theme::seg_button(
                    ui,
                    "Join Co-Op (Partner PC)",
                    app.lan_modal_tab == LanModalTab::Join,
                    CYAN,
                ) {
                    app.lan_modal_tab = LanModalTab::Join;
                }
            });
            ui.add_space(10.0);

            match app.lan_modal_tab {
                LanModalTab::Host => render_lan_host_panel(app, ui, ctx, busy_install),
                LanModalTab::Join => render_lan_join_panel(app, ui, busy_install),
            }

            if let Some(err) = &app.lan_ui.auth_error {
                ui.add_space(6.0);
                Frame::new()
                    .fill(RED_SOFT)
                    .stroke(Stroke::new(1.0, RED))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.label(RichText::new(err).strong().color(RED));
                    });
            }
            if let Some(err) = &app.lan_ui.last_lan_error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).size(11.5).color(RED));
            }
        });

    app.lan_modal_open = open;
}

fn render_lan_host_panel(
    app: &mut CompanionApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    busy_install: bool,
) {
    theme::plate_frame(BORDER_STRONG).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            let pin_text = if app.lan_ui.hosting {
                app.lan_ui
                    .active_pin
                    .as_deref()
                    .unwrap_or("----")
                    .to_string()
            } else {
                "STOPPED".to_string()
            };
            let connect_addr = app.host_connect_address();
            let copied_active = app
                .lan_ui
                .host_addr_copied_until
                .is_some_and(|until| app.current_ui_time <= until);

            ui.columns(2, |cols| {
                cols[0].vertical_centered(|ui| {
                    ui.label(
                        RichText::new("ACTIVE 4-DIGIT SESSION PIN")
                            .monospace()
                            .size(10.5)
                            .color(INK_MUTED),
                    );
                    Frame::new()
                        .fill(BG_VOID)
                        .stroke(Stroke::new(
                            1.0,
                            if app.lan_ui.hosting { CYAN } else { BORDER },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(20, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(pin_text)
                                    .monospace()
                                    .strong()
                                    .size(26.0)
                                    .color(if app.lan_ui.hosting { CYAN } else { INK_DIM }),
                            );
                        });
                });

                cols[1].vertical_centered(|ui| {
                    ui.label(
                        RichText::new("HOST LAN ADDRESS (IP:PORT)")
                            .monospace()
                            .size(10.5)
                            .color(INK_MUTED),
                    );
                    Frame::new()
                        .fill(BG_VOID)
                        .stroke(Stroke::new(
                            1.0,
                            if connect_addr.is_some() {
                                BRAND
                            } else if app.lan_ui.hosting {
                                GOLD
                            } else {
                                BORDER
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            let (display_addr, addr_size, addr_color) =
                                if let Some(addr) = connect_addr.as_deref() {
                                    (addr, 15.0, INK)
                                } else if app.lan_ui.hosting {
                                    ("LAN IP not detected, use Scan or ipconfig", 10.5, GOLD)
                                } else {
                                    ("Start Host to detect IP:Port", 11.5, INK_DIM)
                                };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(display_addr)
                                        .monospace()
                                        .strong()
                                        .size(addr_size)
                                        .color(addr_color),
                                )
                                .wrap(),
                            );
                        });
                    if app.lan_ui.hosting {
                        ui.add_space(4.0);
                        let can_copy = connect_addr.is_some();
                        let copy_label = if copied_active && can_copy {
                            "Copied!"
                        } else {
                            "Copy Address"
                        };
                        let (fg, bg, border) = if copied_active && can_copy {
                            (GREEN, GREEN_SOFT, GREEN)
                        } else if can_copy {
                            (CYAN, CYAN_SOFT, CYAN)
                        } else {
                            (INK_DIM, BG_STAGE, BORDER)
                        };
                        if theme::accent_button(ui, copy_label, fg, bg, border, can_copy).clicked()
                        {
                            let _ = app.copy_host_address(ctx);
                        }
                    }
                });
            });

            ui.add_space(4.0);
            if let Some(tcp) = app.lan_ui.host_tcp_addr {
                let udp_port = app
                    .lan_ui
                    .host_udp_addr
                    .map(|a| a.port())
                    .unwrap_or(nem_poe2_lan::DEFAULT_UDP_DISCOVERY_PORT);
                ui.label(
                    RichText::new(format!(
                        "Listening on TCP {tcp} · Answering Joiner UDP probes on :{udp_port} (PIN never broadcast)"
                    ))
                    .monospace()
                    .size(10.5)
                    .color(INK_SECONDARY),
                );
            } else {
                ui.label(
                    RichText::new("Host sockets are closed until you start Host Co-Op.")
                        .size(11.5)
                        .color(INK_DIM),
                );
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !app.lan_ui.hosting {
                    if theme::primary_button(ui, "Start Host Co-Op", !busy_install).clicked() {
                        app.start_lan_host(false);
                    }
                } else {
                    if theme::accent_button(
                        ui,
                        "Regenerate PIN",
                        CYAN,
                        CYAN_SOFT,
                        CYAN,
                        !busy_install,
                    )
                    .clicked()
                    {
                        app.start_lan_host(true);
                    }
                    if theme::accent_button(ui, "Stop Host", RED, RED_SOFT, RED, !busy_install)
                        .clicked()
                    {
                        app.stop_lan_host();
                    }
                    if theme::primary_button(
                        ui,
                        "1-Click Push .filter to Peer",
                        !busy_install && app.lan_ui.connected_peer.is_some(),
                    )
                    .clicked()
                    {
                        app.push_filter_to_peer();
                    }
                }
            });
        });
    });

    ui.add_space(8.0);
    theme::plate_frame(BORDER).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if let Some(peer) = app.lan_ui.connected_peer {
                theme::tag_badge(ui, "CONNECTED", GREEN, GREEN_SOFT, GREEN);
                let detail = match &app.session.remote_status {
                    Some(r) => format!(
                        "{} ({peer}) · {} · Lv {}",
                        r.character_name.as_deref().unwrap_or("Partner"),
                        r.friendly_zone.as_deref().unwrap_or("Unknown Zone"),
                        r.level
                    ),
                    None => format!("Peer connected from {peer}"),
                };
                ui.label(RichText::new(detail).size(12.0).color(INK));
            } else {
                theme::tag_badge(ui, "NO PEER", INK_DIM, BG_STAGE, BORDER);
                ui.label(
                    RichText::new("Waiting for Joiner to probe LAN or enter Host IP:port + PIN.")
                        .size(12.0)
                        .color(INK_MUTED),
                );
            }
        });
    });

    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Security: 5 invalid PIN attempts per IP trigger a 30-second HTTP 429 lockout. Host listeners drop immediately on Stop Host or app exit.",
        )
        .size(11.0)
        .color(INK_DIM),
    );
}

fn render_lan_join_panel(app: &mut CompanionApp, ui: &mut egui::Ui, busy_install: bool) {
    // Joiner-probe discovered hosts.
    theme::plate_frame(CYAN).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("AUTO-DISCOVERED HOSTS (JOINER EPHEMERAL UDP PROBE)")
                    .monospace()
                    .strong()
                    .size(10.5)
                    .color(CYAN),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let scan_label = if app.lan_ui.scanning {
                    "Scanning..."
                } else {
                    "Scan LAN"
                };
                if theme::accent_button(
                    ui,
                    scan_label,
                    CYAN,
                    CYAN_SOFT,
                    CYAN,
                    !busy_install && !app.lan_ui.scanning,
                )
                .clicked()
                {
                    app.scan_lan_hosts();
                }
            });
        });

        ui.add_space(4.0);
        if app.lan_ui.discovered_hosts.is_empty() {
            ui.label(
                RichText::new("No hosts discovered yet. Click Scan LAN or use manual IP:port below (zero inbound firewall ports opened on this laptop).")
                    .size(11.5)
                    .color(INK_MUTED),
            );
        } else {
            let hosts = app.lan_ui.discovered_hosts.clone();
            for host in hosts {
                let selected = app.lan_ui.selected_host_addr == Some(host.tcp_addr);
                if theme::seg_button(
                    ui,
                    &format!("{} ({})", host.name, host.tcp_addr),
                    selected,
                    CYAN,
                ) {
                    app.lan_ui.selected_host_addr = Some(host.tcp_addr);
                    app.lan_ui.manual_addr_input = host.tcp_addr.to_string();
                }
            }
        }
    });

    ui.add_space(8.0);
    // PIN entry + Manual IP:port fallback.
    theme::plate_frame(BORDER_STRONG).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("HOST ADDRESS (DISCOVERED OR MANUAL IP:PORT FALLBACK) & 4-DIGIT PIN")
                .monospace()
                .size(10.5)
                .color(BRONZE),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Host IP:Port");
            ui.add(
                egui::TextEdit::singleline(&mut app.lan_ui.manual_addr_input)
                    .desired_width(210.0)
                    .hint_text("192.168.1.42:47222"),
            );
            ui.label("PIN");
            ui.add(
                egui::TextEdit::singleline(&mut app.lan_ui.join_pin_input)
                    .desired_width(90.0)
                    .char_limit(4)
                    .hint_text("4829"),
            );
            if app.lan_ui.connected_peer.is_some() {
                if theme::accent_button(ui, "Disconnect", RED, RED_SOFT, RED, !busy_install)
                    .clicked()
                {
                    app.disconnect_lan();
                }
            } else if app.lan_ui.joining {
                if theme::accent_button(ui, "Cancel", GOLD, GOLD_SOFT, GOLD, !busy_install)
                    .clicked()
                {
                    app.disconnect_lan();
                }
            } else if theme::primary_button(ui, "Join Host", !busy_install).clicked() {
                let target_str = app.lan_ui.manual_addr_input.trim();
                match target_str.parse::<SocketAddr>() {
                    Ok(addr) => {
                        let pin = app.lan_ui.join_pin_input.clone();
                        app.join_lan_host(addr, pin);
                    }
                    Err(_) => {
                        app.lan_ui.auth_error = Some(
                            "Enter a valid Host IP:port such as 192.168.1.42:47222.".to_string(),
                        );
                    }
                }
            }
        });

        if let Some(status) = &app.lan_ui.reconnecting_status {
            ui.add_space(6.0);
            Frame::new()
                .fill(GOLD_SOFT)
                .stroke(Stroke::new(1.0, GOLD))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(RichText::new(status).size(11.5).color(GOLD));
                });
        }
    });
}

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
                    // 1-Click BuildPlanner\*.build Folder Picker (explicit Import click, zero silent overwrite).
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
                            egui::ScrollArea::vertical()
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
                    egui::ScrollArea::vertical()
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
                    egui::ScrollArea::vertical()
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

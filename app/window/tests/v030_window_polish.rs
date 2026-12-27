use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use eframe::egui::{self, OutputCommand, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, PlayerSlot, SessionEvent, load_session};
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::{AppTab, CompanionApp, LanModalTab, format_host_connect_address};
use sha2::{Digest, Sha256};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&poe2_dir).unwrap();
    let paths = AppPaths {
        data_dir,
        poe2_user_dir: poe2_dir.clone(),
        client_log_path: None,
    };
    let ctx = egui::Context::default();
    let lan_cfg = LanConfig::loopback_for_tests("Player1-Host", poe2_dir);
    let app =
        CompanionApp::new_with_config(&ctx, None, paths, lan_cfg, Duration::from_millis(50), false);
    (ctx, app)
}

fn collect_shape_metrics(
    shape: &Shape,
    clip_rect: Rect,
    max_right: &mut f32,
    max_right_desc: &mut String,
    texts: &mut Vec<String>,
) {
    match shape {
        Shape::Vec(shapes) => {
            for s in shapes {
                collect_shape_metrics(s, clip_rect, max_right, max_right_desc, texts);
            }
        }
        Shape::Text(text) => {
            let r = text.visual_bounding_rect().intersect(clip_rect);
            if r.right().is_finite() && r.width() > 0.0 && r.right() > *max_right {
                *max_right = r.right();
                *max_right_desc = format!("Text({:?}, clipped={r:?})", text.galley.job.text);
            }
            let s = text.galley.job.text.trim();
            if !s.is_empty() {
                texts.push(s.to_string());
            }
        }
        Shape::Rect(r) if r.rect.right().is_finite() => {
            let clipped = r.rect.intersect(clip_rect);
            if clipped.right().is_finite() && clipped.width() > 0.0 && clipped.right() > *max_right
            {
                *max_right = clipped.right();
                *max_right_desc = format!("Rect(clipped={clipped:?})");
            }
        }
        _ => {}
    }
}

fn render_shell_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
) -> (f32, String, Vec<String>, Vec<OutputCommand>) {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            let ui_ctx = ui.ctx().clone();
            nem_poe2_window::tabs::render_full_shell(app, ui);
            nem_poe2_window::modals::render_lan_modal(app, &ui_ctx);
        },
    );
    let mut max_right = 0.0_f32;
    let mut max_right_desc = String::new();
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut max_right,
            &mut max_right_desc,
            &mut texts,
        );
    }
    let cmds = output.platform_output.commands.clone();
    output.textures_delta.clear();
    (max_right, max_right_desc, texts, cmds)
}

#[test]
fn editable_player_names_update_ui_headers_filter_push_and_minibar_with_zero_personal_names() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    // Default state across all 6 tabs: zero personal display strings!
    let temp_root_str = temp.path().display().to_string().to_ascii_lowercase();
    let forbidden_p1 = concat!("da", "vid");
    let forbidden_p2 = concat!("d", "j");
    for tab in [
        AppTab::LevelingGuide,
        AppTab::PassiveTree,
        AppTab::GearAndTrade,
        AppTab::CampaignBonuses,
        AppTab::CoOpLootFilter,
        AppTab::CoOpSettings,
    ] {
        app.active_tab = tab;
        let _ = render_shell_frame(&ctx, &mut app, size);
        let (_, _, texts, _) = render_shell_frame(&ctx, &mut app, size);
        for t in &texts {
            let lower = t.to_ascii_lowercase();
            // Exclude the OS TempDir path string (which may contain the host Windows username).
            if lower.contains(&temp_root_str) {
                continue;
            }
            assert!(
                !lower.contains(forbidden_p1) && !lower.contains(forbidden_p2),
                "personal name leaked in {tab:?}: '{t}'"
            );
        }
    }

    // Default header renders "Player 1" and "Partner".
    app.active_tab = AppTab::LevelingGuide;
    let (_, _, texts, _) = render_shell_frame(&ctx, &mut app, size);
    assert!(texts.iter().any(|t| t == "Player 1"));
    assert!(texts.iter().any(|t| t == "Partner"));

    // Custom names update UI header, Tab 5 push button, and default LAN hostname, and persist.
    app.settings_local_name_input = "Alex".to_string();
    app.settings_partner_name_input = "Sam".to_string();
    app.save_player_names_from_settings(&ctx);

    assert_eq!(
        CompanionApp::default_host_name_for_session(&app.session),
        "Alex"
    );

    app.active_tab = AppTab::CoOpLootFilter;
    let _ = render_shell_frame(&ctx, &mut app, size);
    let (_, _, filter_texts, _) = render_shell_frame(&ctx, &mut app, size);
    assert!(filter_texts.iter().any(|t| t == "Alex"));
    assert!(filter_texts.iter().any(|t| t == "Sam (Partner)"));
    assert!(
        filter_texts
            .iter()
            .any(|t| t == "1-Click Push .filter to Sam")
    );

    // Compact Mini-Bar uses custom partner name too.
    let mut remote = nem_poe2_core::PlayerStatus::new(PlayerSlot::Dj);
    remote.level = 27;
    app.dispatch_session_event(SessionEvent::UpdateRemoteStatus(remote));
    let mut minibar_out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1240.0, 46.0))),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_compact_minibar(&mut app, ui);
        },
    );
    let mut mb_max_r = 0.0;
    let mut mb_desc = String::new();
    let mut mb_texts = Vec::new();
    for clipped in &minibar_out.shapes {
        collect_shape_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut mb_max_r,
            &mut mb_desc,
            &mut mb_texts,
        );
    }
    minibar_out.textures_delta.clear();
    assert!(mb_texts.iter().any(|t| t == "Sam Lv 27"));

    // Persisted cleanly in state.json.
    let saved = load_session(&app.paths.data_dir)
        .expect("reload")
        .expect("session");
    assert_eq!(saved.effective_local_name(), "Alex");
    assert_eq!(saved.effective_partner_name(), "Sam");

    app.release_background_workers();
}

#[test]
fn build_dropdown_rename_delete_empty_state_and_zero_overflow_at_1280x820_and_960x600() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // 1. All 3 starter builds render with ZERO horizontal overflow at 1280x820 AND 960x600.
    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        for build_id in [
            "eclipse_blade_assassin",
            "minion_army_spirit_walker",
            "ice_shot_deadeye",
        ] {
            app.select_build_and_sync(build_id.to_string());
            for tab in [
                AppTab::LevelingGuide,
                AppTab::PassiveTree,
                AppTab::GearAndTrade,
                AppTab::CoOpSettings,
            ] {
                app.active_tab = tab;
                let _ = render_shell_frame(&ctx, &mut app, size);
                let (max_right, desc, _, _) = render_shell_frame(&ctx, &mut app, size);
                assert!(
                    max_right <= size.x + 2.0,
                    "overflow on {build_id} {tab:?} at {}x{}: max_right={max_right} ({desc})",
                    size.x,
                    size.y
                );
            }
        }
    }

    // 2. Inline rename rejects empty string and commits valid name.
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.renaming_build_id = Some("ice_shot_deadeye".to_string());
    app.rename_build_input = "   ".to_string();
    assert!(!app.commit_inline_build_rename());
    app.rename_build_input = "League Start Deadeye".to_string();
    assert!(app.commit_inline_build_rename());
    assert_eq!(
        app.session.active_build().unwrap().name,
        "League Start Deadeye"
    );
    assert!(app.session.active_build().unwrap().user_renamed);

    // 3. Delete ALL builds -> Tabs 1..6 and Compact Mini-Bar render with ZERO panics & ZERO overflow,
    //    and Tabs 1..3 show the Empty-State Card with Import + Restore Starter Builds.
    let ids: Vec<String> = app.session.builds.iter().map(|b| b.id.clone()).collect();
    for id in ids {
        app.confirm_delete_build(id);
    }
    assert!(app.session.builds.is_empty());

    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        for tab in [
            AppTab::LevelingGuide,
            AppTab::PassiveTree,
            AppTab::GearAndTrade,
            AppTab::CampaignBonuses,
            AppTab::CoOpLootFilter,
            AppTab::CoOpSettings,
        ] {
            app.active_tab = tab;
            let _ = render_shell_frame(&ctx, &mut app, size);
            let (max_right, desc, texts, _) = render_shell_frame(&ctx, &mut app, size);
            assert!(
                max_right <= size.x + 2.0,
                "empty-state overflow on {tab:?} at {}x{}: max_right={max_right} ({desc})",
                size.x,
                size.y
            );
            if matches!(
                tab,
                AppTab::LevelingGuide | AppTab::PassiveTree | AppTab::GearAndTrade
            ) {
                assert!(
                    texts.iter().any(|t| t == "Your Build Library Is Empty"),
                    "expected Empty-State Card on {tab:?}"
                );
                assert!(texts.iter().any(|t| t == "Restore Starter Builds"));
            }
        }
    }

    // Mini-Bar also renders cleanly when builds is empty.
    let mut mb_out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1240.0, 46.0))),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_compact_minibar(&mut app, ui);
        },
    );
    mb_out.textures_delta.clear();

    // 4. Restore Starter Builds recovers all 3 starter builds.
    app.restore_starter_builds();
    assert_eq!(app.session.builds.len(), 3);
    assert_eq!(app.session.active_build_id, "ice_shot_deadeye");

    app.release_background_workers();
}

#[test]
fn lan_host_ip_port_display_and_copy_address_emit_clipboard_command_and_feedback() {
    // 1. Pure address formatting tests (F5: 0.0.0.0 -> detected LAN IPv4; None/loopback -> None, NEVER 127.0.0.1).
    let wildcard: SocketAddr = "0.0.0.0:47222".parse().unwrap();
    assert_eq!(
        format_host_connect_address(wildcard, Some(Ipv4Addr::new(192, 168, 254, 36))),
        Some("192.168.254.36:47222".to_string())
    );
    assert_eq!(format_host_connect_address(wildcard, None), None);
    assert_eq!(
        format_host_connect_address(wildcard, Some(Ipv4Addr::LOCALHOST)),
        None
    );
    let loopback_bound: SocketAddr = "127.0.0.1:47222".parse().unwrap();
    assert_eq!(
        format_host_connect_address(loopback_bound, Some(Ipv4Addr::new(192, 168, 254, 36))),
        None
    );
    let specific: SocketAddr = "10.0.0.15:47999".parse().unwrap();
    assert_eq!(
        format_host_connect_address(specific, Some(Ipv4Addr::new(192, 168, 1, 2))),
        Some("10.0.0.15:47999".to_string())
    );

    // 2. Render both Tab 6 Host panel and LAN Host Modal -> verify IP:Port, PIN, Copy Address, and CopyText command.
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    app.lan_ui.hosting = true;
    app.lan_ui.host_tcp_addr = Some(wildcard);
    app.lan_ui.host_udp_addr = Some("0.0.0.0:47223".parse().unwrap());
    app.lan_ui.host_lan_ipv4 = Some(Ipv4Addr::new(192, 168, 254, 36));
    app.lan_ui.active_pin = Some("4829".to_string());
    app.current_ui_time = 10.0;

    // Tab 6 renders Host Address + Copy Address.
    app.active_tab = AppTab::CoOpSettings;
    let _ = render_shell_frame(&ctx, &mut app, size);
    let (_, _, tab6_texts, _) = render_shell_frame(&ctx, &mut app, size);
    assert!(
        tab6_texts
            .iter()
            .any(|t| t.contains("192.168.254.36:47222")),
        "Tab 6 must show detected LAN IP:Port"
    );
    assert!(tab6_texts.iter().any(|t| t == "Copy Address"));

    // LAN Host Modal renders IP:Port + PIN + Copy Address with zero personal names.
    app.lan_modal_open = true;
    app.lan_modal_tab = LanModalTab::Host;
    let _ = render_shell_frame(&ctx, &mut app, size);
    let (_, _, modal_texts, _) = render_shell_frame(&ctx, &mut app, size);
    assert!(modal_texts.iter().any(|t| t == "192.168.254.36:47222"));
    assert!(modal_texts.iter().any(|t| t == "4829"));
    assert!(modal_texts.iter().any(|t| t == "Copy Address"));
    assert!(modal_texts.iter().any(|t| t == "Host Co-Op (Host PC)"));
    assert!(modal_texts.iter().any(|t| t == "Join Co-Op (Partner PC)"));

    // Trigger copy_host_address inside a frame -> emits OutputCommand::CopyText and switches label to "Copied!".
    let mut copied_cmds: Vec<OutputCommand> = Vec::new();
    let mut copy_out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            let ui_ctx = ui.ctx().clone();
            let copied = app.copy_host_address(&ui_ctx);
            assert_eq!(copied.as_deref(), Some("192.168.254.36:47222"));
            nem_poe2_window::modals::render_lan_modal(&mut app, &ui_ctx);
        },
    );
    copied_cmds.extend(copy_out.platform_output.commands.clone());
    let mut after_texts = Vec::new();
    let mut dummy_r = 0.0;
    let mut dummy_desc = String::new();
    for clipped in &copy_out.shapes {
        collect_shape_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut dummy_r,
            &mut dummy_desc,
            &mut after_texts,
        );
    }
    copy_out.textures_delta.clear();

    assert!(
        copied_cmds.iter().any(|cmd| matches!(
            cmd,
            OutputCommand::CopyText(s) if s == "192.168.254.36:47222"
        )),
        "copy_host_address must emit OutputCommand::CopyText with exact LAN IP:Port"
    );
    assert!(
        after_texts.iter().any(|t| t == "Copied!"),
        "Copy Address button must flip to 'Copied!' feedback"
    );

    // 3. F5: When no non-loopback LAN IPv4 is detected while hosting, show fallback hint and disable Copy Address.
    app.lan_ui.host_lan_ipv4 = None;
    assert_eq!(app.host_connect_address(), None);
    assert_eq!(app.copy_host_address(&ctx), None);
    let _ = render_shell_frame(&ctx, &mut app, size);
    let (_, _, no_ip_texts, _) = render_shell_frame(&ctx, &mut app, size);
    assert!(
        no_ip_texts
            .iter()
            .any(|t| t == "LAN IP not detected, use Scan or ipconfig"),
        "must render fallback guidance when LAN IPv4 is unavailable"
    );
    assert!(
        !no_ip_texts.iter().any(|t| t.contains("127.0.0.1")),
        "must never expose 127.0.0.1 as a LAN Host address"
    );

    // 4. F6: When hosting is false or poe2_user_dir changes, host_connect_address() returns None and clears sockets.
    app.lan_ui.host_lan_ipv4 = Some(Ipv4Addr::new(192, 168, 254, 36));
    app.lan_ui.hosting = false;
    assert_eq!(app.host_connect_address(), None);

    app.lan_ui.hosting = true;
    let new_poe2 = temp.path().join("poe2_alt");
    fs::create_dir_all(&new_poe2).unwrap();
    app.settings_poe2_dir_input = new_poe2.display().to_string();
    app.apply_paths_from_settings(&ctx);
    assert!(!app.lan_ui.hosting);
    assert_eq!(app.lan_ui.host_tcp_addr, None);
    assert_eq!(app.lan_ui.host_lan_ipv4, None);
    assert_eq!(app.host_connect_address(), None);

    app.release_background_workers();
}

#[test]
fn f3_saving_your_name_updates_idle_lan_node_for_loopback_discovery_without_app_restart() {
    use nem_poe2_lan::LanCommand;

    let host_temp = tempfile::tempdir().expect("host tempdir");
    let joiner_temp = tempfile::tempdir().expect("joiner tempdir");
    let (host_ctx, mut host_app) = build_isolated_app(&host_temp);
    let (_joiner_ctx, mut joiner_app) = build_isolated_app(&joiner_temp);

    // Save a custom local player name on the idle host WITHOUT restarting CompanionApp.
    host_app.settings_local_name_input = "ForgeCommander".to_string();
    host_app.save_player_names_from_settings(&host_ctx);

    host_app.start_lan_host(true);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && host_app.lan_ui.host_udp_addr.is_none() {
        host_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    let host_udp = host_app
        .lan_ui
        .host_udp_addr
        .expect("host UDP listener bound");

    joiner_app
        .workers
        .send_lan(LanCommand::DiscoverHosts {
            target_override: Some(host_udp),
        })
        .expect("send discovery probe");

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && joiner_app.lan_ui.discovered_hosts.is_empty() {
        host_app.poll_all();
        joiner_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        joiner_app
            .lan_ui
            .discovered_hosts
            .iter()
            .any(|h| h.name == "ForgeCommander"),
        "expected loopback discovery to advertise updated host name 'ForgeCommander', got {:?}",
        joiner_app.lan_ui.discovered_hosts
    );

    host_app.release_background_workers();
    joiner_app.release_background_workers();
}

#[test]
fn r2_rename_while_hosting_takes_effect_on_next_start_host_without_app_restart() {
    use nem_poe2_lan::LanCommand;

    let host_temp = tempfile::tempdir().expect("host tempdir");
    let joiner_temp = tempfile::tempdir().expect("joiner tempdir");
    let (host_ctx, mut host_app) = build_isolated_app(&host_temp);
    let (_joiner_ctx, mut joiner_app) = build_isolated_app(&joiner_temp);

    // 1. Start hosting with initial name ("Player1-Host" -> "InitialHost").
    host_app.settings_local_name_input = "InitialHost".to_string();
    host_app.save_player_names_from_settings(&host_ctx);
    host_app.start_lan_host(true);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && host_app.lan_ui.host_udp_addr.is_none() {
        host_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(host_app.lan_ui.hosting);

    // 2. Rename Your Name WHILE actively hosting (must defer restart until stop/next start).
    host_app.settings_local_name_input = "NextHostName".to_string();
    host_app.save_player_names_from_settings(&host_ctx);
    assert!(
        host_app.lan_ui.hosting,
        "renaming while hosting must not kill the active host session"
    );
    assert!(
        host_app.workers.has_pending_lan_name_restart(),
        "deferred rename must mark pending LAN actor restart"
    );

    // 3. Stop Host -> wait for HostStopped (which flushes the deferred LAN actor respawn).
    host_app.stop_lan_host();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && host_app.lan_ui.hosting {
        host_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!host_app.lan_ui.hosting);
    assert!(
        !host_app.workers.has_pending_lan_name_restart(),
        "HostStopped must flush the pending LAN actor respawn"
    );

    // 4. Start Host again WITHOUT restarting CompanionApp -> loopback discovery must see "NextHostName"!
    host_app.start_lan_host(true);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && host_app.lan_ui.host_udp_addr.is_none() {
        host_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    let host_udp = host_app
        .lan_ui
        .host_udp_addr
        .expect("restarted host UDP listener bound");

    joiner_app.lan_ui.discovered_hosts.clear();
    joiner_app
        .workers
        .send_lan(LanCommand::DiscoverHosts {
            target_override: Some(host_udp),
        })
        .expect("send discovery probe");

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && joiner_app.lan_ui.discovered_hosts.is_empty() {
        host_app.poll_all();
        joiner_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        joiner_app
            .lan_ui
            .discovered_hosts
            .iter()
            .any(|h| h.name == "NextHostName"),
        "expected loopback discovery after Stop->Start Host to advertise 'NextHostName', got {:?}",
        joiner_app.lan_ui.discovered_hosts
    );

    host_app.release_background_workers();
    joiner_app.release_background_workers();
}

fn collect_unclipped_text_shapes(
    shape: &Shape,
    clip_rect: Rect,
    out: &mut Vec<(String, Rect, Rect)>,
) {
    match shape {
        Shape::Vec(shapes) => {
            for s in shapes {
                collect_unclipped_text_shapes(s, clip_rect, out);
            }
        }
        Shape::Text(text) => {
            let s = text.galley.job.text.trim();
            if !s.is_empty() {
                out.push((s.to_string(), text.visual_bounding_rect(), clip_rect));
            }
        }
        _ => {}
    }
}

#[test]
fn f4_partner_bar_truncates_32_char_names_and_48_char_build_without_overflow_at_960x600_and_1280x820()
 {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let full_local = "W".repeat(32);
    let full_partner = "M".repeat(32);
    let full_build = "B".repeat(48);
    let full_remote_build = "R".repeat(48);

    app.settings_local_name_input = full_local.clone();
    app.settings_partner_name_input = full_partner.clone();
    app.save_player_names_from_settings(&ctx);

    let active_id = app.session.active_build_id.clone();
    app.dispatch_session_event(SessionEvent::RenameBuildPack {
        build_id: active_id,
        new_name: full_build.clone(),
    });

    let mut remote = nem_poe2_core::PlayerStatus::new(PlayerSlot::Dj);
    remote.character_name = Some("C".repeat(32));
    remote.build_name = Some(full_remote_build.clone());
    remote.friendly_zone = Some("The Sunken Cavern of Endless Mirrors".to_string());
    remote.level = 88;
    app.dispatch_session_event(SessionEvent::UpdateRemoteStatus(remote));

    for size in [Vec2::new(960.0, 600.0), Vec2::new(1280.0, 820.0)] {
        let compact = size.x < 1100.0;
        let expected_local = format!("{}…", "W".repeat(if compact { 11 } else { 17 }));
        let expected_build = format!("{}…", "B".repeat(if compact { 15 } else { 25 }));
        let expected_partner = format!("{}…", "M".repeat(if compact { 11 } else { 17 }));
        let expected_remote_build = format!("{}…", "R".repeat(if compact { 11 } else { 17 }));

        for tab in [AppTab::LevelingGuide, AppTab::CoOpSettings] {
            app.active_tab = tab;
            let _ = render_shell_frame(&ctx, &mut app, size);
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    let ui_ctx = ui.ctx().clone();
                    nem_poe2_window::tabs::render_full_shell(&mut app, ui);
                    nem_poe2_window::modals::render_lan_modal(&mut app, &ui_ctx);
                },
            );
            let mut max_right = 0.0_f32;
            let mut desc = String::new();
            let mut all_texts = Vec::new();
            let mut text_shapes = Vec::new();
            for clipped in &output.shapes {
                collect_shape_metrics(
                    &clipped.shape,
                    clipped.clip_rect,
                    &mut max_right,
                    &mut desc,
                    &mut all_texts,
                );
                collect_unclipped_text_shapes(&clipped.shape, clipped.clip_rect, &mut text_shapes);
            }
            output.textures_delta.clear();

            assert!(
                max_right <= size.x + 1.0,
                "F4 overflow with 32-char names and 48-char build on {tab:?} at {}x{}: max_right={max_right} ({desc})",
                size.x,
                size.y
            );

            // R4 Guard-Mutation Bar: inspect partner-bar text shapes (top header region, y < 120px)
            // using UNCLIPPED galley bounds and explicit truncated-ellipsis assertions.
            let partner_bar_texts: Vec<&(String, Rect, Rect)> = text_shapes
                .iter()
                .filter(|(_, rect, _)| rect.top() < 120.0)
                .collect();

            for (label, unclipped, _clip) in &partner_bar_texts {
                assert!(
                    unclipped.right() <= size.x + 1.0,
                    "R4 unclipped partner-bar text galley overflowed viewport on {tab:?} at {}x{}: {:?} rect={unclipped:?}",
                    size.x,
                    size.y,
                    label
                );
                assert_ne!(
                    label, &full_local,
                    "R4 local player name must be truncated in partner bar"
                );
                assert_ne!(
                    label, &full_build,
                    "R4 local build name must be truncated in partner bar"
                );
                assert!(
                    !label.starts_with(&full_partner),
                    "R4 partner heading must be truncated in partner bar: {label:?}"
                );
                assert_ne!(
                    label, &full_remote_build,
                    "R4 remote build name must be truncated in partner bar"
                );
            }

            assert!(
                partner_bar_texts
                    .iter()
                    .any(|(t, _, _)| t == &expected_local),
                "R4 expected truncated local name {expected_local:?} in partner bar at {}x{}",
                size.x,
                size.y
            );
            assert!(
                partner_bar_texts
                    .iter()
                    .any(|(t, _, _)| t == &expected_build),
                "R4 expected truncated local build {expected_build:?} in partner bar at {}x{}",
                size.x,
                size.y
            );
            assert!(
                partner_bar_texts
                    .iter()
                    .any(|(t, _, _)| t == &expected_partner),
                "R4 expected truncated partner heading {expected_partner:?} in partner bar at {}x{}",
                size.x,
                size.y
            );
            assert!(
                partner_bar_texts
                    .iter()
                    .any(|(t, _, _)| t == &expected_remote_build),
                "R4 expected truncated remote build {expected_remote_build:?} in partner bar at {}x{}",
                size.x,
                size.y
            );
        }
    }

    app.release_background_workers();
}

#[test]
fn self_update_rs_sha256_is_byte_identical_lf_only() {
    let self_update_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/self_update.rs");
    let bytes = fs::read(&self_update_path).expect("read self_update.rs");
    assert!(
        !bytes.contains(&b'\r'),
        "self_update.rs must remain strictly LF-only (0 CRLF)"
    );
    let digest = Sha256::digest(&bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    assert_eq!(
        hex,
        "9a0720168213545d0c7f87aa6ed579a3cfd7b5ae8551997b689c05e48ebc7812"
    );
}

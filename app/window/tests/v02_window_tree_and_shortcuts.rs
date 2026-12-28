use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2, pos2, vec2};
use nem_poe2_core::{AppPaths, WorldRect};
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::{AppTab, CompanionApp, parse_cli_args};
use nem_poe2_window::tree_canvas::{MAX_TREE_ZOOM, MIN_TREE_ZOOM, TreeViewport};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir.clone());
    let lan_cfg = LanConfig::loopback_for_tests("TestV02", poe2_dir);
    let ctx = egui::Context::default();
    let app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir),
        paths,
        lan_cfg,
        Duration::from_millis(20),
        false,
    );
    (ctx, app)
}

#[test]
fn tree_viewport_cursor_anchored_zoom_pan_and_fit_world_rect() {
    let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(900.0, 620.0));
    let mut vp = TreeViewport {
        center: [1200.0, -800.0],
        zoom: 0.12,
    };

    // Cursor-anchored zoom invariance across zoom-in and zoom-out steps.
    let cursor = pos2(340.0, 260.0);
    let world_before = vp.screen_to_world(cursor, rect);
    vp.zoom_at(cursor, rect, 1.45);
    let screen_after = vp.world_to_screen(world_before, rect);
    assert!(
        (screen_after.x - cursor.x).abs() < 1e-3 && (screen_after.y - cursor.y).abs() < 1e-3,
        "cursor-anchored zoom-in must preserve screen anchor (got {screen_after:?} vs {cursor:?})"
    );

    vp.zoom_at(cursor, rect, 0.55);
    let screen_after_out = vp.world_to_screen(world_before, rect);
    assert!(
        (screen_after_out.x - cursor.x).abs() < 1e-3
            && (screen_after_out.y - cursor.y).abs() < 1e-3,
        "cursor-anchored zoom-out must preserve screen anchor"
    );

    // Zoom clamps cleanly within [MIN_TREE_ZOOM, MAX_TREE_ZOOM].
    vp.zoom_at(cursor, rect, 1000.0);
    assert!((vp.zoom - MAX_TREE_ZOOM).abs() < 1e-6);
    vp.zoom_at(cursor, rect, 0.0001);
    assert!((vp.zoom - MIN_TREE_ZOOM).abs() < 1e-6);

    // Pan shifts world center by -delta / zoom.
    vp.center = [0.0, 0.0];
    vp.zoom = 0.25;
    vp.pan_screen_delta(vec2(50.0, -25.0));
    assert!((vp.center[0] - (-200.0)).abs() < 1e-3);
    assert!((vp.center[1] - 100.0).abs() < 1e-3);

    // fit_world_rect centers on bounds and keeps every corner strictly inside rect with padding.
    let bounds = WorldRect {
        min_x: -1000.0,
        min_y: -500.0,
        max_x: 3000.0,
        max_y: 1500.0,
    };
    let padding = 40.0;
    vp.fit_world_rect(bounds, rect, padding);
    assert!((vp.center[0] - 1000.0).abs() < 1e-3);
    assert!((vp.center[1] - 500.0).abs() < 1e-3);
    let tl = vp.world_to_screen([bounds.min_x, bounds.min_y], rect);
    let br = vp.world_to_screen([bounds.max_x, bounds.max_y], rect);
    assert!(tl.x >= rect.min.x + padding - 1.0);
    assert!(tl.y >= rect.min.y + padding - 1.0);
    assert!(br.x <= rect.max.x - padding + 1.0);
    assert!(br.y <= rect.max.y - padding + 1.0);
}

#[test]
fn cli_flag_parser_extracts_tab_build_step_size_data_dir_and_version() {
    let parsed = parse_cli_args([
        "--data-dir",
        r"C:\Temp\poe2-qa",
        "--tab",
        "tree",
        "--build",
        "minion_army_spirit_walker",
        "--step",
        "1",
        "--size",
        "960x600",
    ]);
    assert!(!parsed.show_version);
    assert_eq!(parsed.data_dir, Some(PathBuf::from(r"C:\Temp\poe2-qa")));
    assert_eq!(parsed.initial_tab, Some(AppTab::PassiveTree));
    assert_eq!(
        parsed.initial_build_id.as_deref(),
        Some("minion_army_spirit_walker")
    );
    assert_eq!(parsed.initial_step, Some(1));
    assert_eq!(parsed.initial_size, Some([960.0, 600.0]));

    for (raw, expected) in [
        ("guide", AppTab::LevelingGuide),
        ("tree", AppTab::PassiveTree),
        ("gear", AppTab::GearAndTrade),
        ("doll", AppTab::GearAndTrade),
        ("bonuses", AppTab::CampaignBonuses),
        ("filter", AppTab::CoOpLootFilter),
        ("settings", AppTab::CoOpSettings),
    ] {
        let p = parse_cli_args(["--tab", raw]);
        assert_eq!(p.initial_tab, Some(expected));
    }

    let ver = parse_cli_args(["--version"]);
    assert!(ver.show_version);
}

#[test]
fn ctrl_1_through_5_shortcuts_switch_tabs_and_suppress_when_modal_or_text_edit_focused() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let key_cases = [
        (Key::Num2, AppTab::PassiveTree),
        (Key::Num3, AppTab::GearAndTrade),
        (Key::Num4, AppTab::CampaignBonuses),
        (Key::Num5, AppTab::CoOpLootFilter),
        (Key::Num6, AppTab::CoOpSettings),
        (Key::Num1, AppTab::LevelingGuide),
    ];

    for (key, expected_tab) in key_cases {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let switched = app.handle_tab_shortcuts(ui.ctx());
            assert!(switched, "Ctrl+{key:?} should switch tab");
        });
        out.textures_delta.clear();
        assert_eq!(app.active_tab, expected_tab);
    }

    // Suppressed when import modal or LAN modal is open.
    app.active_tab = AppTab::LevelingGuide;
    app.import_modal_open = true;
    let modal_input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
        events: vec![Event::Key {
            key: Key::Num2,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out = ctx.run_ui(modal_input, |ui| {
        assert!(!app.handle_tab_shortcuts(ui.ctx()));
    });
    out.textures_delta.clear();
    assert_eq!(app.active_tab, AppTab::LevelingGuide);
    app.import_modal_open = false;

    app.lan_modal_open = true;
    let lan_input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
        events: vec![Event::Key {
            key: Key::Num3,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out = ctx.run_ui(lan_input, |ui| {
        assert!(!app.handle_tab_shortcuts(ui.ctx()));
    });
    out.textures_delta.clear();
    assert_eq!(app.active_tab, AppTab::LevelingGuide);
    app.lan_modal_open = false;

    // Suppressed while a TextEdit has keyboard focus.
    let mut text_buf = String::from("search");
    let mut out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            ..Default::default()
        },
        |ui| {
            let resp = ui.text_edit_singleline(&mut text_buf);
            resp.request_focus();
        },
    );
    out.textures_delta.clear();
    let focused_input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
        events: vec![Event::Key {
            key: Key::Num2,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out = ctx.run_ui(focused_input, |ui| {
        let _ = ui.text_edit_singleline(&mut text_buf);
        assert!(ui.ctx().text_edit_focused());
        assert!(!app.handle_tab_shortcuts(ui.ctx()));
    });
    out.textures_delta.clear();
    assert_eq!(app.active_tab, AppTab::LevelingGuide);
}

#[test]
fn headless_tab1_and_tab2_render_cleanly_at_1280x820_and_960x600() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let cli = parse_cli_args(["--build", "minion_army_spirit_walker", "--step", "1"]);
    app.apply_startup_overrides(&cli);
    assert_eq!(app.session.active_build_id, "minion_army_spirit_walker");
    assert_eq!(app.selected_bracket_idx, 1);
    assert_eq!(app.selected_tree_step_idx, 1);

    for (tab, size) in [
        (AppTab::LevelingGuide, Vec2::new(1280.0, 820.0)),
        (AppTab::LevelingGuide, Vec2::new(960.0, 600.0)),
        (AppTab::PassiveTree, Vec2::new(1280.0, 820.0)),
        (AppTab::PassiveTree, Vec2::new(960.0, 600.0)),
    ] {
        app.active_tab = tab;
        if tab == AppTab::PassiveTree {
            app.tree_needs_fit = true;
        }
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| {
                nem_poe2_window::tabs::render_full_shell(&mut app, ui);
            },
        );
        assert!(
            !output.shapes.is_empty(),
            "headless render of {tab:?} at {size:?} must emit shapes"
        );
        output.textures_delta.clear();
    }

    // After rendering Tab 2, auto-fit has framed the active step and cached the hit index.
    assert!(!app.tree_needs_fit);
    assert!(app.cached_hit_index.is_some());
}

fn inspect_rail_shapes(
    shape: &egui::Shape,
    rail_start_x: f32,
    rail_shape_count: &mut usize,
    max_right: &mut f32,
) {
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                inspect_rail_shapes(child, rail_start_x, rail_shape_count, max_right);
            }
        }
        egui::Shape::Noop => {}
        other => {
            let rect = other.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 && rect.min.x >= rail_start_x {
                *rail_shape_count += 1;
                *max_right = max_right.max(rect.max.x);
            }
        }
    }
}

#[test]
fn f2_tab2_click_next_rail_never_overflows_window_width_at_1280x820_or_960x600() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let cli = parse_cli_args([
        "--tab",
        "tree",
        "--build",
        "minion_army_spirit_walker",
        "--step",
        "1",
    ]);
    app.apply_startup_overrides(&cli);

    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        app.active_tab = AppTab::PassiveTree;
        app.tree_needs_fit = true;

        // Run two frames so egui ScrollArea and layout sizes settle completely.
        let mut max_right = 0.0_f32;
        let mut rail_shape_count = 0usize;
        let rail_start_x = size.x * 0.72;
        for _ in 0..2 {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    nem_poe2_window::tabs::render_full_shell(&mut app, ui);
                },
            );
            max_right = 0.0;
            rail_shape_count = 0;
            for clipped in &output.shapes {
                // Skip only the left canvas clip rect (which clips zoomed-in world geometry).
                if clipped.clip_rect.max.x >= size.x * 0.85 {
                    inspect_rail_shapes(
                        &clipped.shape,
                        rail_start_x,
                        &mut rail_shape_count,
                        &mut max_right,
                    );
                }
            }
            output.textures_delta.clear();
        }
        assert!(
            rail_shape_count >= 10,
            "expected >= 10 painted shapes inside Tab 2 right rail at {:?} (got {rail_shape_count})",
            size
        );
        assert!(
            max_right <= size.x + 1.0,
            "Tab 2 Click Next rail overflowed window width {} at {:?} (max_right = {:.2}, shapes = {rail_shape_count})",
            size.x,
            size,
            max_right
        );
    }
}

#[test]
fn f4_importing_ggg_build_or_multi_spec_pob2_immediately_syncs_active_build_step_and_camera() {
    use std::io::Write;

    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    // Move app away from defaults first so we prove import resets focus & syncs step/camera.
    app.select_build_and_sync("minion_army_spirit_walker".to_string());
    app.select_tree_step_and_sync_bracket(3);
    app.tree_focus_node = Some(42);
    app.tree_needs_fit = false;

    // 1. Import a GGG .build JSON with 2 brackets.
    app.import_ggg_input = r#"{
      "name": "Sync Test Ranger",
      "ascendancy": "Ranger1",
      "passives": [
        { "id": "50459", "level_interval": [1, 20] },
        { "id": "projectiles15", "level_interval": [1, 20] },
        { "id": "attack35", "level_interval": [21, 65] }
      ],
      "skills": []
    }"#
    .to_string();
    app.import_ggg_build_from_text();

    assert_eq!(app.session.active_build_id, "ggg_Sync-Test-Ranger");
    assert_eq!(app.selected_bracket_idx, 0);
    assert_eq!(app.selected_tree_step_idx, 0);
    assert_eq!(app.tree_focus_node, None);
    assert!(
        app.tree_needs_fit,
        "GGG import must trigger camera auto-fit"
    );

    // 2. Import a multi-spec PoB2 share code with activeSpec="2".
    app.tree_focus_node = Some(99);
    app.tree_needs_fit = false;

    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="45" className="Shadow" ascendClassName="Assassin"/>
  <Tree activeSpec="2">
    <Spec title="Act 1" nodes="44683,10364,42857"/>
    <Spec title="Act 3" nodes="44683,10364,42857,7576,33866"/>
    <Spec title="Maps" nodes="44683,10364,42857,7576,33866,49220"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1">
      <Skill enabled="true"><Gem nameSpec="Shadow Strike" enabled="true"/></Skill>
    </SkillSet>
  </Skills>
</PathOfBuilding2>"#;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(xml.as_bytes()).unwrap();
    let compressed = encoder.finish().unwrap();
    let code = base64url_no_pad(&compressed);

    app.import_pob2_input = code;
    app.import_pob2_from_text();

    assert!(app.session.active_build_id.starts_with("pob2_"));
    assert_eq!(
        app.selected_tree_step_idx, 1,
        "PoB2 import must start on activeSpec (2 -> 0-based index 1)"
    );
    assert_eq!(app.selected_bracket_idx, 0);
    assert_eq!(app.tree_focus_node, None);
    assert!(
        app.tree_needs_fit,
        "PoB2 import must trigger camera auto-fit"
    );
}

fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        }
    }
    out
}

#[test]
fn f1_unread_channel_event_does_not_advance_persisted_watermark_until_poll_all_consumes() {
    use nem_poe2_core::{SessionEvent, load_embedded_tree, load_session};
    use std::io::Write;

    let temp = tempfile::tempdir().expect("tempdir");
    let data_dir = temp.path().join("data");
    let data_dir_restart_before = temp.path().join("data_restart_before");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&data_dir_restart_before).unwrap();
    fs::create_dir_all(&poe2_dir).unwrap();

    let line1 =
        "2026/12/25 23:00:01 1001 1a2b [INFO Client 1] : NemArrow (Ranger) is now level 10\n";
    fs::write(&log_path, line1).unwrap();
    let initial_len = line1.len() as u64;

    let graph = load_embedded_tree().expect("load embedded tree");
    let id_p15 = graph.node_by_string_id("projectiles15").unwrap().skill_id;

    let spawn_app = |dir: PathBuf| -> CompanionApp {
        let paths = AppPaths::with_roots(dir.clone(), Some(log_path.clone()), poe2_dir.clone());
        let lan_cfg = LanConfig::loopback_for_tests("TestF1Watermark", poe2_dir.clone());
        let ctx = egui::Context::default();
        CompanionApp::new_with_config(
            &ctx,
            Some(dir),
            paths,
            lan_cfg,
            Duration::from_millis(10),
            false,
        )
    };

    let mut app1 = spawn_app(data_dir.clone());
    assert_eq!(
        app1.session.watermark_offset_for(&log_path),
        Some(initial_len)
    );

    // Append a live passive allocation line and wait long enough for the tailer thread
    // to read it and queue it into the channel WITHOUT calling app1.poll_all() yet.
    let line2 = "2026/12/25 23:00:02 1002 1a2b [INFO Client 1] Successfully allocated passive skill id: projectiles15, name: Projectile Damage\n";
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_path).unwrap();
        f.write_all(line2.as_bytes()).unwrap();
        f.flush().unwrap();
    }
    let full_len = (line1.len() + line2.len()) as u64;
    std::thread::sleep(Duration::from_millis(80));

    // Flushing state BEFORE poll_all() MUST keep persisted watermark at initial_len!
    app1.flush_state_atomic().expect("flush before consume");
    let saved_before = load_session(&data_dir).unwrap().unwrap();
    assert_eq!(
        saved_before.watermark_offset_for(&log_path),
        Some(initial_len),
        "unread event in tailer channel must never advance persisted watermark"
    );
    assert!(
        !saved_before
            .live_allocated_passives
            .get("ice_shot_deadeye")
            .is_some_and(|s| s.contains(&id_p15))
    );

    // Prove a restart from that pre-consume state.json replays & recovers the unread event!
    fs::copy(
        data_dir.join("state.json"),
        data_dir_restart_before.join("state.json"),
    )
    .unwrap();
    {
        let mut app_restart = spawn_app(data_dir_restart_before.clone());
        assert!(
            app_restart
                .session
                .live_allocated_passives
                .get("ice_shot_deadeye")
                .is_some_and(|s| s.contains(&id_p15)),
            "restarting from pre-consume flush must recover the queued passive allocation"
        );
        assert_eq!(
            app_restart.session.watermark_offset_for(&log_path),
            Some(full_len)
        );
        app_restart.release_background_workers();
    }

    // Now consume on app1 via poll_all(): live passive applies AND watermark advances to full_len!
    app1.poll_all();
    assert!(
        app1.session
            .live_allocated_passives
            .get("ice_shot_deadeye")
            .is_some_and(|s| s.contains(&id_p15))
    );
    let saved_after = load_session(&data_dir).unwrap().unwrap();
    assert_eq!(
        saved_after.watermark_offset_for(&log_path),
        Some(full_len),
        "poll_all() consumption must advance persisted watermark to event end_offset"
    );

    // Untick id_p15, shutdown app1, and restart from data_dir: must NOT replay id_p15!
    app1.dispatch_session_event(SessionEvent::ToggleLiveAllocatedPassive {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: id_p15,
    });
    app1.release_background_workers();

    let mut app_after_untick = spawn_app(data_dir.clone());
    assert!(
        !app_after_untick
            .session
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&id_p15),
        "after consume + manual untick + restart, passive must stay unticked"
    );
    assert_eq!(
        app_after_untick.session.watermark_offset_for(&log_path),
        Some(full_len)
    );
    app_after_untick.release_background_workers();
}

#[test]
fn f7_selected_bracket_idx_clamps_across_bracket_counts_and_renders_live_21_brackets() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Start on Spirit Walker's 10-bracket build at its last bracket (index 9).
    app.select_build_and_sync("minion_army_spirit_walker".to_string());
    app.select_bracket_and_sync_step(9);
    assert_eq!(app.selected_bracket_idx, 9);
    assert_eq!(app.selected_tree_step_idx, 9);

    // Simulate out-of-bounds persisted index on Deadeye (9 brackets, max index 8).
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.selected_bracket_idx = 99;
    app.selected_tree_step_idx = 99;
    app.clamp_selected_indices();
    assert_eq!(app.selected_bracket_idx, 8);
    assert_eq!(app.selected_tree_step_idx, 8);

    // Verify rendering Deadeye Act 1 (index 1, 9 brackets) and Spirit Walker Mid CI (index 8, 10 brackets with
    // duplicate Tame Beast structured support badges) succeeds cleanly at 1280x820 and 960x600.
    for (build_id, bracket_idx, size) in [
        ("ice_shot_deadeye", 1usize, Vec2::new(1280.0, 820.0)),
        (
            "minion_army_spirit_walker",
            8usize,
            Vec2::new(1280.0, 820.0),
        ),
        ("minion_army_spirit_walker", 8usize, Vec2::new(960.0, 600.0)),
    ] {
        app.select_build_and_sync(build_id.to_string());
        app.select_bracket_and_sync_step(bracket_idx);
        app.active_tab = AppTab::LevelingGuide;
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| {
                nem_poe2_window::tabs::render_full_shell(&mut app, ui);
            },
        );
        assert!(
            !out.shapes.is_empty(),
            "Tab 1 render for {build_id}[{bracket_idx}] at {size:?} must emit shapes"
        );
        out.textures_delta.clear();
    }

    app.release_background_workers();
}

fn collect_shape_bounds_and_texts(
    shape: &egui::Shape,
    max_right: &mut f32,
    max_right_desc: &mut String,
    blue_support_max_right: &mut f32,
    texts: &mut Vec<String>,
) {
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                collect_shape_bounds_and_texts(
                    child,
                    max_right,
                    max_right_desc,
                    blue_support_max_right,
                    texts,
                );
            }
        }
        egui::Shape::Noop => {}
        egui::Shape::Text(text_shape) => {
            let rect = shape.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 && rect.max.x > *max_right {
                *max_right = rect.max.x;
                *max_right_desc = format!("Text({:?}, rect={rect:?})", text_shape.galley.text());
            }
            let s = text_shape.galley.text();
            if !s.is_empty() {
                texts.push(s.to_string());
            }
        }
        egui::Shape::Rect(rect_shape) => {
            let rect = shape.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > *max_right {
                    *max_right = rect.max.x;
                    *max_right_desc = format!("Rect(rect={rect:?}, fill={:?})", rect_shape.fill);
                }
                // Blue support badges use theme::BLUE_SOFT fill + theme::BLUE stroke.
                if rect_shape.fill == nem_poe2_window::theme::BLUE_SOFT
                    && rect_shape.stroke.color == nem_poe2_window::theme::BLUE
                {
                    *blue_support_max_right = blue_support_max_right.max(rect.max.x);
                }
            }
        }
        other => {
            let rect = other.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 && rect.max.x > *max_right {
                *max_right = rect.max.x;
                *max_right_desc = format!("Other(rect={rect:?})");
            }
        }
    }
}

#[test]
fn f2_all_21_bundled_brackets_render_within_1280x820_with_zero_overflow_or_column_overlap() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let size = Vec2::new(1280.0, 820.0);
    // At 1280px width with 16px horizontal margins and 8px column gap, left column ends at ~636px.
    let left_col_limit = 640.0_f32;

    let pack_ids = [
        "ice_shot_deadeye",
        "eclipse_blade_assassin",
        "minion_army_spirit_walker",
    ];
    let mut total_brackets_checked = 0usize;
    let mut global_max_right = 0.0_f32;
    let mut global_blue_max_right = 0.0_f32;

    for pack_id in pack_ids {
        app.select_build_and_sync(pack_id.to_string());
        let bracket_count = app
            .session
            .active_build()
            .expect("active build")
            .brackets
            .len();

        for b_idx in 0..bracket_count {
            app.select_bracket_and_sync_step(b_idx);
            app.active_tab = AppTab::LevelingGuide;

            let mut bracket_max_right = 0.0_f32;
            let mut bracket_max_desc = String::new();
            let mut bracket_blue_max_right = 0.0_f32;
            let mut texts = Vec::new();
            // Run 2 frames so egui layout settles completely.
            for _ in 0..2 {
                bracket_max_right = 0.0;
                bracket_max_desc.clear();
                bracket_blue_max_right = 0.0;
                texts.clear();
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ui| {
                        nem_poe2_window::tabs::render_full_shell(&mut app, ui);
                    },
                );
                for clipped in &output.shapes {
                    collect_shape_bounds_and_texts(
                        &clipped.shape,
                        &mut bracket_max_right,
                        &mut bracket_max_desc,
                        &mut bracket_blue_max_right,
                        &mut texts,
                    );
                }
                output.textures_delta.clear();
            }

            assert!(
                bracket_max_right <= 1280.0,
                "F2 overflow on {pack_id}[{b_idx}]: max_right = {bracket_max_right:.2} > 1280.0 ({bracket_max_desc})"
            );
            assert!(
                bracket_blue_max_right <= left_col_limit,
                "F2 support-badge right-column overlap on {pack_id}[{b_idx}]: blue badge max_right = {bracket_blue_max_right:.2} > {left_col_limit}"
            );
            global_max_right = global_max_right.max(bracket_max_right);
            global_blue_max_right = global_blue_max_right.max(bracket_blue_max_right);
            total_brackets_checked += 1;
        }
    }

    assert_eq!(total_brackets_checked, 28);
    assert!(global_max_right <= 1280.0 + 0.5);
    assert!(global_blue_max_right <= left_col_limit);
    app.release_background_workers();
}

#[test]
fn f7_tab1_renders_structured_active_and_spirit_support_badges_and_aligns_act_hint() {
    use nem_poe2_core::bundled_build_pack_by_id;
    use nem_poe2_window::tabs::infer_act_from_bracket;

    // 1. F6 / F7 / v0.3.1: infer_act_from_bracket aligns with individual single-Act hints across all bundled brackets.
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[0]), 1); // Act 1 · Start (Lv 1-5)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[1]), 1); // Act 1 (Lv 6-15)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[2]), 2); // Act 2 (Lv 16-32)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[3]), 3); // Act 3 (Lv 33-45)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[4]), 4); // Act 4 (Lv 46-53)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[5]), 5); // Act 5 (Lv 54-60)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[6]), 6); // Act 6 (Lv 61-65)
    assert_eq!(infer_act_from_bracket(&deadeye.brackets[7]), 6); // Mapping · Early Maps

    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    assert_eq!(infer_act_from_bracket(&assassin.brackets[0]), 1); // Act 1
    assert_eq!(infer_act_from_bracket(&assassin.brackets[1]), 2); // Act 2
    assert_eq!(infer_act_from_bracket(&assassin.brackets[2]), 3); // Act 3
    assert_eq!(infer_act_from_bracket(&assassin.brackets[3]), 4); // Act 4
    assert_eq!(infer_act_from_bracket(&assassin.brackets[4]), 5); // Act 5
    assert_eq!(infer_act_from_bracket(&assassin.brackets[5]), 6); // Act 6

    let huntress = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    assert_eq!(infer_act_from_bracket(&huntress.brackets[0]), 1); // Crossbow · Act 1
    assert_eq!(infer_act_from_bracket(&huntress.brackets[1]), 2); // Crossbow · Act 2
    assert_eq!(infer_act_from_bracket(&huntress.brackets[2]), 2); // Minions · Act 2 (Swap)
    assert_eq!(infer_act_from_bracket(&huntress.brackets[3]), 3); // Minions · Act 3
    assert_eq!(infer_act_from_bracket(&huntress.brackets[4]), 4); // Minions · Act 4
    assert_eq!(infer_act_from_bracket(&huntress.brackets[5]), 5); // Minions · Act 5
    assert_eq!(infer_act_from_bracket(&huntress.brackets[6]), 6); // Minions · Act 6

    // 2. F7: Headless Tab 1 render verifies structured active + Spirit support badges paint cleanly.
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("minion_army_spirit_walker".to_string());
    app.select_bracket_and_sync_step(8); // Mid CI (has active + Spirit supports + 2x Tame Beast)
    app.active_tab = AppTab::LevelingGuide;

    // Tall screen rect so the full ScrollArea renders without clipping Spirit gems below fold.
    let size = Vec2::new(1280.0, 2200.0);
    let mut texts = Vec::new();
    let mut max_right = 0.0_f32;
    let mut max_desc = String::new();
    let mut blue_max_right = 0.0_f32;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_full_shell(&mut app, ui);
        },
    );
    for clipped in &output.shapes {
        collect_shape_bounds_and_texts(
            &clipped.shape,
            &mut max_right,
            &mut max_desc,
            &mut blue_max_right,
            &mut texts,
        );
    }
    output.textures_delta.clear();

    // Active skill + support badges
    assert!(texts.iter().any(|t| t == "Pain Offering"));
    assert!(texts.iter().any(|t| t == "Sacrificial Offering"));
    // Spirit gem + structured support badges (including both duplicate Tame Beast setups!)
    let tame_beast_count = texts
        .iter()
        .filter(|t| t.as_str() == "Tame Beast (Companion)")
        .count();
    assert_eq!(
        tame_beast_count, 2,
        "Tab 1 must render both distinct Tame Beast (Companion) Spirit setups"
    );
    assert!(texts.iter().any(|t| t == "Tangmazu's Thurible"));
    assert!(texts.iter().any(|t| t == "Minion Splash II"));
    assert!(texts.iter().any(|t| t == "Hulking Minions"));
    assert!(
        max_right <= 1280.0,
        "Tab 1 max_right = {max_right:.2} > 1280.0 ({max_desc})"
    );
    assert!(blue_max_right <= 640.0);

    app.release_background_workers();
}

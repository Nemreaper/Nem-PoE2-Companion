use std::fs;
use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Vec2};
use nem_poe2_core::{AppPaths, BonusSyncDelta, LogEvent, PlayerSlot, PlayerStatus, SessionEvent};
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::{AppTab, CompanionApp};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir.clone());
    let lan_cfg = LanConfig::loopback_for_tests("TestV024", poe2_dir);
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

fn collect_shape_metrics(
    shape: &egui::Shape,
    max_right: &mut f32,
    max_right_desc: &mut String,
    blue_support_max_right: &mut f32,
    texts: &mut Vec<String>,
) {
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                collect_shape_metrics(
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
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > *max_right {
                    *max_right = rect.max.x;
                    *max_right_desc =
                        format!("Text({:?}, rect={rect:?})", text_shape.galley.text());
                }
                let s = text_shape.galley.text();
                if !s.is_empty() {
                    texts.push(s.to_string());
                }
            }
        }
        egui::Shape::Rect(rect_shape) => {
            let rect = shape.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > *max_right {
                    *max_right = rect.max.x;
                    *max_right_desc = format!("Rect(rect={rect:?}, fill={:?})", rect_shape.fill);
                }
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

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
) -> (f32, String, f32, Vec<String>) {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_full_shell(app, ui);
        },
    );
    let mut max_right = 0.0_f32;
    let mut max_right_desc = String::new();
    let mut blue_max_right = 0.0_f32;
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_metrics(
            &clipped.shape,
            &mut max_right,
            &mut max_right_desc,
            &mut blue_max_right,
            &mut texts,
        );
    }
    output.textures_delta.clear();
    (max_right, max_right_desc, blue_max_right, texts)
}

#[test]
fn tab1_and_tab3_render_single_done_checkbox_per_build_counter_and_optional_partner_badge() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    // Select david_deadeye, check b1 (Act 1 Clearfell), verify 1/16 counter and single Done checkbox.
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 5_000,
    });

    // Tab 1: verify header shows (1/16) and bonus rows show "Done" (no legacy dual-slot columns).
    app.active_tab = AppTab::LevelingGuide;
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, tab1_texts) = render_frame(&ctx, &mut app, size);
    assert!(
        tab1_texts
            .iter()
            .any(|t| t.contains("4. Campaign Bonuses (1/16)")),
        "expected Tab 4 header counter (1/16) on david_deadeye"
    );
    assert!(
        tab1_texts.iter().any(|t| t == "Done"),
        "expected single Done checkbox label on Tab 1 Act Permanent Bonuses"
    );
    assert!(
        !tab1_texts.iter().any(|t| t == "Partner: Done"),
        "partner badge must not render when no LAN partner is connected"
    );

    // Switch to david_assassin -> Tab 3 header MUST drop immediately to (0/16).
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.active_tab = AppTab::CampaignBonuses;
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, tab3_texts) = render_frame(&ctx, &mut app, size);
    assert!(
        tab3_texts
            .iter()
            .any(|t| t.contains("4. Campaign Bonuses (0/16)")),
        "expected Tab 4 header counter (0/16) on david_assassin"
    );
    assert!(
        !tab3_texts
            .iter()
            .any(|t| t.contains(concat!("Da", "vid / D", "J (CRDT LWW)"))),
        "legacy dual-slot column header must be removed from Tab 3"
    );
    assert!(
        tab3_texts.iter().any(|t| t == "Done"),
        "expected single Done checkbox label on Tab 3"
    );

    // Remote status alone (without active connected_peer) must NOT render partner badge (F1).
    let mut partner_status = PlayerStatus::new(PlayerSlot::Dj);
    partner_status.character_name = Some("SpiritHero".to_string());
    partner_status.level = 12;
    app.dispatch_session_event(SessionEvent::UpdateRemoteStatus(partner_status));
    app.dispatch_session_event(SessionEvent::ApplyRemoteBonusDelta(BonusSyncDelta {
        bonus_id: "b1".to_string(),
        player_slot: PlayerSlot::Dj,
        claimed: true,
        updated_at_ms: 9_000,
        seq: 1,
        writer_id: "dj".to_string(),
    }));
    app.lan_ui.connected_peer = None;
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, tab3_disconnected_texts) = render_frame(&ctx, &mut app, size);
    assert!(
        !tab3_disconnected_texts.iter().any(|t| t == "Partner: Done"),
        "partner badge must NOT render when connected_peer is None even if remote_status is populated"
    );

    // Connect a live LAN peer -> subtle read-only "Partner: Done" badge appears.
    app.lan_ui.connected_peer = Some("127.0.0.1:41234".parse().expect("valid loopback addr"));
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, tab3_partner_texts) = render_frame(&ctx, &mut app, size);
    assert!(
        tab3_partner_texts.iter().any(|t| t == "Partner: Done"),
        "expected subtle read-only 'Partner: Done' badge when connected_peer is Some"
    );

    // Disconnect LAN peer while remote_status remains populated -> badge disappears immediately (F1).
    app.lan_ui.connected_peer = None;
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, tab3_after_disconnect_texts) = render_frame(&ctx, &mut app, size);
    assert!(
        !tab3_after_disconnect_texts
            .iter()
            .any(|t| t == "Partner: Done"),
        "partner badge must disappear immediately when connected_peer becomes None"
    );

    // Also verify F3 live UI transition: entering Act 2 shows Live Zone, entering Map falls back to Guide Fallback.
    app.active_tab = AppTab::LevelingGuide;
    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 22,
        zone_id: "G2_5".to_string(),
        seed: 1,
    }));
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, live_texts) = render_frame(&ctx, &mut app, size);
    assert!(live_texts.iter().any(|t| t == "Live Zone"));

    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 75,
        zone_id: "Map_Rustbowl".to_string(),
        seed: 2,
    }));
    let _ = render_frame(&ctx, &mut app, size);
    let (_, _, _, map_texts) = render_frame(&ctx, &mut app, size);
    assert!(map_texts.iter().any(|t| t == "Guide Fallback"));
    assert!(!map_texts.iter().any(|t| t == "Live Zone"));

    app.release_background_workers();
}

#[test]
fn headless_1280x820_zero_overflow_across_all_21_bundled_brackets() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    let build_ids: Vec<String> = app.session.builds.iter().map(|b| b.id.clone()).collect();
    let mut total_brackets = 0usize;

    for build_id in build_ids {
        app.select_build_and_sync(build_id.clone());
        let bracket_count = app
            .session
            .active_build()
            .expect("active build")
            .brackets
            .len();

        // Verify Tab 3 Campaign Bonuses zero overflow for each build.
        app.active_tab = AppTab::CampaignBonuses;
        let _ = render_frame(&ctx, &mut app, size);
        let (tab3_max_r, tab3_desc, _, _) = render_frame(&ctx, &mut app, size);
        assert!(
            tab3_max_r <= 1280.0,
            "Tab 3 overflow on build={build_id}: max_right={tab3_max_r} ({tab3_desc})"
        );

        // Verify Tab 1 zero overflow + left-column support badges <= 640.0 across every bracket.
        app.active_tab = AppTab::LevelingGuide;
        for b_idx in 0..bracket_count {
            app.select_bracket_and_sync_step(b_idx);
            let _ = render_frame(&ctx, &mut app, size);
            let (max_r, desc, blue_max_r, _) = render_frame(&ctx, &mut app, size);
            assert!(
                max_r <= 1280.0,
                "Tab 1 overflow on build={build_id} bracket={b_idx}: max_right={max_r} ({desc})"
            );
            assert!(
                blue_max_r <= 640.0,
                "Left-column support badge overflow on build={build_id} bracket={b_idx}: blue_max_right={blue_max_r}"
            );
            total_brackets += 1;
        }
    }

    assert_eq!(total_brackets, 28, "expected all 28/28 bundled brackets");
    app.release_background_workers();
}

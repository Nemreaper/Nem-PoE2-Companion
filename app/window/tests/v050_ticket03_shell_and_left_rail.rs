//! Ticket 03 window tests:
//! - Merged ~44px top bar + `⋯` Loadout Actions Menu + Settings cleanup (zero build CRUD in Settings)
//! - Persistent Left Command Rail (`220px` at `1280x820`, `204px` collapsible to `36px` at `960x600`)
//!   continuously across Tabs 1, 2, and 3
//! - Story 16 `"Resume Live (Lv X)"` chip & stage synchronization across tabs
//! - `Edit Stage` drawer opens cleanly from Left Command Rail

use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, LogEvent, SessionEvent};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::left_rail::{
    LEFT_RAIL_WIDTH_COLLAPSED, LEFT_RAIL_WIDTH_COMPACT, LEFT_RAIL_WIDTH_WIDE,
    compute_left_rail_width,
};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let ctx = egui::Context::default();
    let paths = AppPaths {
        data_dir: temp.path().join("data"),
        poe2_user_dir: temp.path().join("poe2"),
        client_log_path: None,
    };
    let app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_secs(60), false);
    (ctx, app)
}

fn collect_texts_and_max_right(
    shape: &Shape,
    clip: Rect,
    texts: &mut Vec<(String, Rect)>,
    max_right: &mut f32,
) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                collect_texts_and_max_right(s, clip, texts, max_right);
            }
        }
        Shape::Text(t) => {
            let r = t.visual_bounding_rect().intersect(clip);
            if r.is_positive() {
                texts.push((t.galley.text().to_string(), r));
                *max_right = max_right.max(r.right());
            }
        }
        _ => {
            let r = shape.visual_bounding_rect().intersect(clip);
            if r.is_positive() {
                *max_right = max_right.max(r.right());
            }
        }
    }
}

fn render_full(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
) -> (f32, Vec<(String, Rect)>) {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(app, ui);
        nem_poe2_window::modals::render_campaign_bonuses_drawer(app, ui.ctx());
        nem_poe2_window::modals::render_settings_popover(app, ui.ctx());
        nem_poe2_window::modals::render_loadout_action_modal(app, ui.ctx());
        nem_poe2_window::modals::render_offset_popover(app, ui.ctx());
        nem_poe2_window::modals::render_edit_stage_drawer(app, ui.ctx());
    });
    let mut texts = Vec::new();
    let mut max_right = 0.0_f32;
    for clipped in &output.shapes {
        collect_texts_and_max_right(
            &clipped.shape,
            clipped.clip_rect,
            &mut texts,
            &mut max_right,
        );
    }
    output.textures_delta.clear();
    (max_right, texts)
}

#[test]
fn left_rail_width_contract_and_persistent_render_across_tabs_1_2_3() {
    assert_eq!(compute_left_rail_width(1264.0, false), LEFT_RAIL_WIDTH_WIDE);
    assert_eq!(
        compute_left_rail_width(948.0, false),
        LEFT_RAIL_WIDTH_COMPACT
    );
    assert_eq!(
        compute_left_rail_width(948.0, true),
        LEFT_RAIL_WIDTH_COLLAPSED
    );

    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(0);

    for tab in [
        AppTab::LevelingGuide,
        AppTab::PassiveTree,
        AppTab::GearAndTrade,
    ] {
        app.active_tab = tab;
        for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
            let _ = render_full(&ctx, &mut app, size);
            let (_, texts) = render_full(&ctx, &mut app, size);
            assert!(
                texts.iter().any(|(t, _)| t.contains("NET RESISTS")),
                "Left Command Rail must persist NET RESISTS on {tab:?} at {size:?}"
            );
            assert!(
                texts.iter().any(|(t, _)| t.contains("Penalty:")),
                "Left Command Rail must display explicit ResistancePenaltyStage label on {tab:?}"
            );
            assert!(
                texts.iter().any(|(t, _)| t.contains("PROGRESSION STAGES")),
                "Left Command Rail must render scrollable PROGRESSION STAGES on {tab:?}"
            );
            assert!(
                texts.iter().any(|(t, _)| t.contains("Bonuses")),
                "Left Command Rail must pin Permanent Bonuses trigger on {tab:?}"
            );
            assert!(
                texts.iter().any(|(t, _)| t == "⋯"),
                "Merged top bar must show ⋯ Loadout Actions Menu on {tab:?}"
            );
        }
    }

    // Collapsed 36px icon rail at 960x600 renders cleanly.
    app.left_rail_collapsed = true;
    app.active_tab = AppTab::LevelingGuide;
    let (_, texts_col) = render_full(&ctx, &mut app, Vec2::new(960.0, 600.0));
    assert!(texts_col.iter().any(|(t, _)| t == "»"));

    app.release_background_workers();
}

#[test]
fn settings_popover_removes_build_management_and_story16_resume_live_chip_renders() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());

    // 1. Settings popover must NOT contain build-management controls (`BUILD:`, `Edit Bracket`, `Restore Starters`).
    app.settings_popover_open = true;
    let _ = render_full(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    let (_, texts) = render_full(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t.contains("POE 2 CLIENT.TXT PATH")),
        "Settings must keep Client.txt path"
    );
    assert!(
        !texts
            .iter()
            .any(|(t, _)| t == "BUILD:" || t == "Edit Bracket"),
        "Build management must be removed from Settings popover in v0.5.0"
    );
    app.close_settings_popover();

    // 2. Story 16: Live LevelUp to Lv 20, then manually select Act 4 -> "Resume Live (Lv 20)" renders!
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RailRanger".into(),
        class_name: "Ranger".into(),
        level: 20,
    }));
    app.select_stage_manual(5);
    assert_eq!(app.selected_bracket_idx, 5);
    assert_eq!(app.selected_tree_step_idx, 5);

    let _ = render_full(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    let (_, texts_live) = render_full(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        texts_live
            .iter()
            .any(|(t, _)| t.contains("Resume Live (Lv 20)")),
        "Left Command Rail must surface clickable Resume Live (Lv 20) chip under manual override"
    );

    // 3. Edit Stage drawer opens cleanly and renders stage controls.
    app.open_edit_stage_drawer(5);
    let _ = render_full(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    let (_, texts_edit) = render_full(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        texts_edit.iter().any(|(t, _)| t.contains("Edit Stage")),
        "Edit Stage drawer must render cleanly"
    );

    app.release_background_workers();
}

use std::fs;
use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::AppPaths;
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::{AppTab, CompanionApp};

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

fn collect_metrics(
    shape: &Shape,
    clip_rect: Rect,
    max_right: &mut f32,
    max_right_desc: &mut String,
    texts: &mut Vec<String>,
    skip_wide_canvas_limit: Option<f32>,
) {
    match shape {
        Shape::Vec(shapes) => {
            for s in shapes {
                collect_metrics(
                    s,
                    clip_rect,
                    max_right,
                    max_right_desc,
                    texts,
                    skip_wide_canvas_limit,
                );
            }
        }
        Shape::Text(text) => {
            let r = text.visual_bounding_rect().intersect(clip_rect);
            if let Some(lim) = skip_wide_canvas_limit
                && r.width() > lim
            {
                return;
            }
            if r.right().is_finite() && r.width() > 0.0 && r.right() > *max_right {
                *max_right = r.right();
                *max_right_desc = format!("Text({:?}, rect={r:?})", text.galley.job.text);
            }
            let s = text.galley.job.text.trim();
            if !s.is_empty() {
                texts.push(s.to_string());
            }
        }
        Shape::Rect(r) if r.rect.right().is_finite() => {
            let clipped = r.rect.intersect(clip_rect);
            if let Some(lim) = skip_wide_canvas_limit
                && clipped.width() > lim
            {
                return;
            }
            if clipped.right().is_finite() && clipped.width() > 0.0 && clipped.right() > *max_right
            {
                *max_right = clipped.right();
                *max_right_desc = format!("Rect(clipped={clipped:?})");
            }
        }
        _ => {}
    }
}

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    skip_wide_canvas_limit: Option<f32>,
) -> (f32, String, Vec<String>) {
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
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut max_right,
            &mut max_right_desc,
            &mut texts,
            skip_wide_canvas_limit,
        );
    }
    output.textures_delta.clear();
    (max_right, max_right_desc, texts)
}

#[test]
fn v031_all_28_starter_brackets_render_per_act_grid_and_tree_slider_with_zero_overflow_at_960x600_and_1280x820()
 {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let pack_ids = [
        "ice_shot_deadeye",
        "eclipse_blade_assassin",
        "minion_army_spirit_walker",
    ];
    let banned_merged = ["Acts 3-6", "Acts 3-5", "Acts 3-4", "Acts 5-6"];

    let mut total_brackets = 0usize;

    for pack_id in pack_ids {
        app.select_build_and_sync(pack_id.to_string());
        let bracket_count = app.session.active_build().unwrap().brackets.len();

        // Confirm Tab 1 displays individual Act 1..6 + Mapping cards and zero merged labels.
        app.active_tab = AppTab::LevelingGuide;
        app.select_bracket_and_sync_step(0);
        let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0), None);
        let (_, _, tab1_texts) = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0), None);
        for act_n in 1..=6 {
            let needle = format!("Act {act_n}");
            assert!(
                tab1_texts.iter().any(|t| t.contains(&needle)),
                "{pack_id} Tab 1 must render individual {needle} card"
            );
        }
        assert!(
            tab1_texts.iter().any(|t| t.contains("Mapping")),
            "{pack_id} Tab 1 must render 'Mapping' card"
        );
        for banned in banned_merged {
            assert!(
                !tab1_texts.iter().any(|t| t.contains(banned)),
                "{pack_id} Tab 1 rendered forbidden merged label {banned:?}"
            );
        }

        for b_idx in 0..bracket_count {
            app.select_bracket_and_sync_step(b_idx);

            for size in [Vec2::new(960.0, 600.0), Vec2::new(1280.0, 820.0)] {
                // Tab 1: Leveling Guide bracket grid + skills + bonuses
                app.active_tab = AppTab::LevelingGuide;
                let _ = render_frame(&ctx, &mut app, size, None);
                let (max_r, desc, _) = render_frame(&ctx, &mut app, size, None);
                assert!(
                    max_r <= size.x + 1.0,
                    "v0.3.1 Tab 1 overflow on {pack_id}[{b_idx}] at {}x{}: max_right={max_r:.2} ({desc})",
                    size.x,
                    size.y
                );

                // Tab 2: Passive Tree bottom step slider + right rail
                app.active_tab = AppTab::PassiveTree;
                app.tree_needs_fit = true;
                let _ = render_frame(&ctx, &mut app, size, Some(size.x * 0.85));
                let (max_r, desc, tree_texts) =
                    render_frame(&ctx, &mut app, size, Some(size.x * 0.85));
                assert!(
                    max_r <= size.x + 1.0,
                    "v0.3.1 Tab 2 overflow on {pack_id}[{b_idx}] at {}x{}: max_right={max_r:.2} ({desc})",
                    size.x,
                    size.y
                );
                for banned in banned_merged {
                    assert!(
                        !tree_texts.iter().any(|t| t.contains(banned)),
                        "{pack_id}[{b_idx}] Tab 2 rendered forbidden merged label {banned:?}"
                    );
                }
            }
            total_brackets += 1;
        }
    }

    assert_eq!(total_brackets, 28);

    // F6: Pin rendered Act-specific skills & gear priorities on Tab 1 (tall viewport so gear
    // priorities below the fold are verified in real rendered UI text shapes too).
    let tall = Vec2::new(1280.0, 2600.0);
    for (pack_id, bracket_idx, expected_texts) in [
        (
            "ice_shot_deadeye",
            3usize, // Act 3 (Lv 33-45)
            &[
                "Lv 33-45",
                "Ice Shot",
                "Wind Dancer",
                "Mirage Deadeye",
                "Snakewood Shortbow (Dex Base)",
            ][..],
        ),
        (
            "ice_shot_deadeye",
            5usize, // Act 5 (Lv 54-60)
            &["Lv 54-60", "Tornado Shot", "Projected Mirage"][..],
        ),
        (
            "eclipse_blade_assassin",
            4usize, // Act 5 (Lv 54-60)
            &["Lv 54-60", "Nightmare", "Eclipse", "Grim Bargain"][..],
        ),
        (
            "minion_army_spirit_walker",
            2usize, // Act 2 Swap (Lv 22-32)
            &[
                "Lv 22-32",
                "Pain Offering",
                "Wild Protector",
                "Enfolding Dawn",
            ][..],
        ),
        (
            "minion_army_spirit_walker",
            5usize, // Act 5 (Lv 54-60)
            &["Lv 54-60", "Sniper's Mark", "Skeletal Cleric"][..],
        ),
    ] {
        app.select_build_and_sync(pack_id.to_string());
        app.select_bracket_and_sync_step(bracket_idx);
        app.active_tab = AppTab::LevelingGuide;
        let _ = render_frame(&ctx, &mut app, tall, None);
        let (max_r, desc, texts) = render_frame(&ctx, &mut app, tall, None);
        assert!(
            max_r <= tall.x + 1.0,
            "F6 tall Tab 1 overflow on {pack_id}[{bracket_idx}]: {max_r} ({desc})"
        );
        for needle in expected_texts {
            assert!(
                texts.iter().any(|t| t.contains(needle)),
                "F6 expected {needle:?} rendered on Tab 1 for {pack_id}[{bracket_idx}]"
            );
        }
    }

    app.release_background_workers();
}

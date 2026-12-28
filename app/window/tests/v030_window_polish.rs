use std::fs;
use std::path::Path;
use std::time::Duration;

use eframe::egui::{self, OutputCommand, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::AppPaths;
use nem_poe2_window::app::{AppTab, CompanionApp};
use sha2::{Digest, Sha256};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&poe2_dir).unwrap();
    let paths = AppPaths {
        data_dir,
        poe2_user_dir: poe2_dir,
        client_log_path: None,
    };
    let ctx = egui::Context::default();
    let app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_millis(50), false);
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
            nem_poe2_window::modals::render_campaign_bonuses_drawer(app, &ui_ctx);
            nem_poe2_window::modals::render_settings_popover(app, &ui_ctx);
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
fn solo_first_ui_renders_zero_personal_names_across_all_tabs_drawer_and_settings() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    let temp_root_str = temp.path().display().to_string().to_ascii_lowercase();
    let forbidden_p1 = concat!("da", "vid");
    let forbidden_p2 = concat!("d", "j");

    for tab in [
        AppTab::LevelingGuide,
        AppTab::PassiveTree,
        AppTab::GearAndTrade,
    ] {
        app.active_tab = tab;
        let _ = render_shell_frame(&ctx, &mut app, size);
        let (_, _, texts, _) = render_shell_frame(&ctx, &mut app, size);
        for t in &texts {
            let lower = t.to_ascii_lowercase();
            if lower.contains(&temp_root_str) {
                continue;
            }
            assert!(
                !lower.contains(forbidden_p1) && !lower.contains(forbidden_p2),
                "personal name leaked in {tab:?}: '{t}'"
            );
        }
    }

    app.bonus_drawer_open = true;
    let (_, _, drawer_texts, _) = render_shell_frame(&ctx, &mut app, size);
    for t in &drawer_texts {
        let lower = t.to_ascii_lowercase();
        if lower.contains(&temp_root_str) {
            continue;
        }
        assert!(!lower.contains(forbidden_p1) && !lower.contains(forbidden_p2));
    }
    app.bonus_drawer_open = false;

    app.settings_popover_open = true;
    let (_, _, settings_texts, _) = render_shell_frame(&ctx, &mut app, size);
    for t in &settings_texts {
        let lower = t.to_ascii_lowercase();
        if lower.contains(&temp_root_str) {
            continue;
        }
        assert!(!lower.contains(forbidden_p1) && !lower.contains(forbidden_p2));
    }
    app.settings_popover_open = false;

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

    // 3. Delete ALL builds -> Tabs 1..3, Drawer, Settings & Compact Mini-Bar render cleanly!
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
            assert!(
                texts.iter().any(|t| t == "Your Build Library Is Empty"),
                "expected Empty-State Card on {tab:?}"
            );
            assert!(texts.iter().any(|t| t == "Restore Starter Builds"));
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

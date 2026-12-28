use std::fs;
use std::time::Duration;

use eframe::egui::{
    self, Event, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect, Vec2, pos2,
};
use nem_poe2_core::{
    AppPaths, GearSlot, POE2_REGEX_MAX_CHARS, RegexMatchMode, validate_poe2_regex,
};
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
    let lan_cfg = LanConfig::loopback_for_tests("TestV022", poe2_dir);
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
    clip_rect: Rect,
    max_right: &mut f32,
    max_right_desc: &mut String,
    blue_support_max_right: &mut f32,
    text_rects: &mut Vec<(String, Rect)>,
) {
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                collect_shape_metrics(
                    child,
                    clip_rect,
                    max_right,
                    max_right_desc,
                    blue_support_max_right,
                    text_rects,
                );
            }
        }
        egui::Shape::Noop => {}
        egui::Shape::Text(text_shape) => {
            let rect = shape.visual_bounding_rect().intersect(clip_rect);
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > *max_right {
                    *max_right = rect.max.x;
                    *max_right_desc =
                        format!("Text({:?}, rect={rect:?})", text_shape.galley.text());
                }
                let s = text_shape.galley.text();
                if !s.is_empty() {
                    text_rects.push((s.to_string(), rect));
                }
            }
        }
        egui::Shape::Rect(rect_shape) => {
            let rect = shape.visual_bounding_rect().intersect(clip_rect);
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
            let rect = other.visual_bounding_rect().intersect(clip_rect);
            if rect.is_finite() && rect.width() > 0.0 && rect.max.x > *max_right {
                *max_right = rect.max.x;
                *max_right_desc = format!("Other(rect={rect:?})");
            }
        }
    }
}

fn render_frame_and_collect(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
) -> (f32, String, f32, Vec<(String, Rect)>, Vec<OutputCommand>) {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_full_shell(app, ui);
        },
    );
    let mut max_right = 0.0_f32;
    let mut max_right_desc = String::new();
    let mut blue_max_right = 0.0_f32;
    let mut text_rects = Vec::new();
    for clipped in &output.shapes {
        collect_shape_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut max_right,
            &mut max_right_desc,
            &mut blue_max_right,
            &mut text_rects,
        );
    }
    let commands = output.platform_output.commands.clone();
    output.textures_delta.clear();
    (
        max_right,
        max_right_desc,
        blue_max_right,
        text_rects,
        commands,
    )
}

fn click_at(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    pos: Pos2,
) -> Vec<OutputCommand> {
    let (_, _, _, _, mut cmds) = render_frame_and_collect(
        ctx,
        app,
        size,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let (_, _, _, _, release_cmds) = render_frame_and_collect(
        ctx,
        app,
        size,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    cmds.extend(release_cmds);
    cmds
}

#[test]
fn headless_slot_click_pill_toggle_mode_switch_manual_edit_and_reset_flow() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Load Deadeye Act 1 (has Boots with Movement Speed, Life, etc.).
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(0);
    app.active_tab = AppTab::LevelingGuide;

    // Tall virtual viewport so the Upgrade Regex Builder & all 9 slot cards are laid out unclipped.
    let size = Vec2::new(1280.0, 2600.0);
    // Warm up layout across 2 frames.
    let _ = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);

    // Verify existing bracket-level Vendor Regex card AND new Upgrade Regex Builder both render.
    assert!(
        text_rects
            .iter()
            .any(|(t, _)| t == "VENDOR REGEX & CHUNK REMINDER"),
        "existing bracket-level Vendor Regex card must remain intact"
    );
    assert!(
        text_rects.iter().any(|(t, _)| t == "UPGRADE REGEX BUILDER"),
        "new Upgrade Regex Builder must render on Tab 1"
    );

    // 1. Click the "Boots" gear slot card in the 9-slot grid.
    let boots_rect = text_rects
        .iter()
        .find(|(t, _)| t == "Boots")
        .map(|(_, r)| *r)
        .expect("Boots slot card label must be visible");
    click_at(
        &ctx,
        &mut app,
        size,
        pos2(boots_rect.center().x, boots_rect.center().y),
    );
    assert_eq!(app.slot_regex_builder.selected_slot, Some(GearSlot::Boots));
    assert_eq!(app.slot_regex_builder.selection.mode, RegexMatchMode::Any);
    let boots_any_regex = app.slot_regex_builder.regex_text.clone();
    assert!(
        boots_any_regex.contains("movement speed"),
        "Boots regex should include movement speed, got: {boots_any_regex}"
    );
    let v = validate_poe2_regex(&boots_any_regex);
    assert!(!v.exceeds_limit && !v.has_unbalanced_quotes);

    // 2. Click a stat pill (#1 ...) inside the Upgrade Regex Builder to toggle it off.
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let stat1_pill_rect = text_rects
        .iter()
        .find(|(t, _)| t.starts_with("#1 ") && t.to_ascii_lowercase().contains("movement"))
        .map(|(_, r)| *r)
        .expect("expected #1 Movement Speed toggle pill");
    click_at(&ctx, &mut app, size, stat1_pill_rect.center());
    assert!(!app.slot_regex_builder.selection.is_stat_selected(0));
    assert_ne!(
        app.slot_regex_builder.regex_text, boots_any_regex,
        "toggling #1 stat pill must update generated regex"
    );
    assert!(
        !app.slot_regex_builder.regex_text.contains("movement speed"),
        "untoggled movement speed should be removed from regex: {}",
        app.slot_regex_builder.regex_text
    );

    // Toggle #1 back on and switch to All (AND) mode via UI button click.
    click_at(&ctx, &mut app, size, stat1_pill_rect.center());
    assert!(app.slot_regex_builder.selection.is_stat_selected(0));

    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let all_btn_rect = text_rects
        .iter()
        .find(|(t, _)| t == "All (AND)")
        .map(|(_, r)| *r)
        .expect("expected All (AND) toggle button");
    click_at(&ctx, &mut app, size, all_btn_rect.center());
    assert_eq!(app.slot_regex_builder.selection.mode, RegexMatchMode::All);
    let boots_all_regex = app.slot_regex_builder.regex_text.clone();
    assert_ne!(
        boots_all_regex, boots_any_regex,
        "switching Any (OR) -> All (AND) must update regex"
    );

    // 3. Manual edits persist across renders until reset / toggle / mode / slot switch.
    app.set_slot_regex_manual_text("\"my custom manual filter\"".to_string());
    assert!(app.slot_regex_builder.is_manually_edited);
    let _ = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    assert_eq!(
        app.slot_regex_builder.regex_text, "\"my custom manual filter\"",
        "manual edit must persist across frames"
    );

    // 4. Clicking Reset to Slot restores generated defaults (Any (OR) + top stats).
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let reset_rect = text_rects
        .iter()
        .find(|(t, _)| t == "Reset to Slot")
        .map(|(_, r)| *r)
        .expect("expected Reset to Slot button");
    click_at(&ctx, &mut app, size, reset_rect.center());
    assert!(!app.slot_regex_builder.is_manually_edited);
    assert_eq!(app.slot_regex_builder.selection.mode, RegexMatchMode::Any);
    assert_eq!(app.slot_regex_builder.regex_text, boots_any_regex);

    // 5. Switching builds/brackets refreshes builder cleanly so stale edits never leak.
    app.set_slot_regex_manual_text("stale_deadeye_custom_regex".to_string());
    app.select_build_and_sync("minion_army_spirit_walker".to_string());
    assert!(!app.slot_regex_builder.is_manually_edited);
    assert_ne!(
        app.slot_regex_builder.regex_text,
        "stale_deadeye_custom_regex"
    );
    assert!(app.slot_regex_builder.regex_text.chars().count() <= POE2_REGEX_MAX_CHARS);

    app.release_background_workers();
}

#[test]
fn all_21_bundled_brackets_with_active_upgrade_regex_builder_have_zero_overflow_at_1280x820() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let left_col_limit = 640.0_f32;
    let pack_ids = [
        "ice_shot_deadeye",
        "eclipse_blade_assassin",
        "minion_army_spirit_walker",
    ];
    let slots_to_exercise = [GearSlot::Weapon, GearSlot::Boots, GearSlot::Rings];
    let mut total_brackets = 0usize;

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

            // Exercise a populated slot (rotating Weapon / Boots / Rings across brackets,
            // toggling Base + Unique on when present so pills are maximally populated!).
            let slot = slots_to_exercise[b_idx % slots_to_exercise.len()];
            app.select_gear_slot_for_regex(slot);
            app.toggle_slot_regex_base();
            app.toggle_slot_regex_unique();

            // Check both standard 1280x820 viewport AND unclipped 1280x2800 full Tab 1 render
            // so the Upgrade Regex Builder and all 9 gear slot cards are strictly verified <= 1280.0.
            for size in [Vec2::new(1280.0, 820.0), Vec2::new(1280.0, 2800.0)] {
                let _ = render_frame_and_collect(&ctx, &mut app, size, vec![]);
                let (max_right, max_desc, blue_max_right, _, _) =
                    render_frame_and_collect(&ctx, &mut app, size, vec![]);
                assert!(
                    max_right <= 1280.0,
                    "overflow on {pack_id}[{b_idx}] slot={slot:?} at {size:?}: max_right={max_right:.2} ({max_desc})"
                );
                assert!(
                    blue_max_right <= left_col_limit,
                    "support badge overlap on {pack_id}[{b_idx}] at {size:?}: blue_max_right={blue_max_right:.2} > {left_col_limit}"
                );
            }
            total_brackets += 1;
        }
    }

    assert_eq!(total_brackets, 28);
    app.release_background_workers();
}

#[test]
fn f1_window_imports_and_renders_non_ascii_and_en_dash_ggg_build_without_panicking() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.import_ggg_input = r#"{
      "name": "Unicode UTF-8 Test Build",
      "ascendancy": "Ranger1",
      "passives": [
        { "id": "50459", "level_interval": [1, 100] }
      ],
      "skills": [],
      "inventory_slots": [
        {
          "inventory_id": "Weapon1",
          "base_type": "Jeunesse éternelle / 최대 활 (Dex Base)",
          "unique_name": "Étoile – 暁",
          "level_interval": [1, 100],
          "additional_text": "1. 최대 생명력 (local)\n2. Скорость передвижения (local)\n3. 移動速度增加\n4. Jeunesse éternelle\n5. Life – as much as possible"
        },
        {
          "inventory_id": "Boots1",
          "base_type": "최대 장화 (Int Base)",
          "level_interval": [1, 100],
          "additional_text": "1. –30% Movement Speed\n2. Life – as much as possible"
        }
      ]
    }"#
    .to_string();
    app.import_ggg_build_from_text();
    assert_eq!(app.session.active_build_id, "ggg_Unicode-UTF-8-Test-Build");
    assert!(!app.slot_regex_builder.regex_text.is_empty());

    app.active_tab = AppTab::LevelingGuide;
    let size = Vec2::new(1280.0, 2600.0);
    for slot in [GearSlot::Weapon, GearSlot::Boots] {
        app.select_gear_slot_for_regex(slot);
        app.toggle_slot_regex_base();
        app.toggle_slot_regex_unique();
        let (max_right, max_desc, _, text_rects, _) =
            render_frame_and_collect(&ctx, &mut app, size, vec![]);
        assert!(
            max_right <= 1280.0,
            "UTF-8 build overflow on {slot:?}: max_right={max_right:.2} ({max_desc})"
        );
        assert!(text_rects.iter().any(|(t, _)| t == "UPGRADE REGEX BUILDER"));
        let v = validate_poe2_regex(&app.slot_regex_builder.regex_text);
        assert!(!v.exceeds_limit && !v.has_unbalanced_quotes);
    }

    app.release_background_workers();
}

#[test]
fn f3_window_clipboard_copy_typed_edits_base_unique_pills_bracket_switch_and_over_limit_warning() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Spirit Walker Mid CI (bracket 8) Weapon has both Base ("Runemastered Ironhead Spear") and Unique ("Tyranny's Grip").
    app.select_build_and_sync("minion_army_spirit_walker".to_string());
    app.select_bracket_and_sync_step(8);
    app.select_gear_slot_for_regex(GearSlot::Weapon);
    app.active_tab = AppTab::LevelingGuide;

    let size = Vec2::new(1280.0, 2800.0);
    let _ = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);

    // 1. Toggle Base pill via UI click and verify regex updates cleanly.
    let regex_before_base = app.slot_regex_builder.regex_text.clone();
    let base_pill_rect = text_rects
        .iter()
        .find(|(t, _)| t.starts_with("Base: "))
        .map(|(_, r)| *r)
        .expect("expected Base pill in Upgrade Regex Builder");
    click_at(&ctx, &mut app, size, base_pill_rect.center());
    assert!(app.slot_regex_builder.selection.include_base);
    assert_ne!(app.slot_regex_builder.regex_text, regex_before_base);
    assert!(
        app.slot_regex_builder.regex_text.contains("ironhead spear"),
        "toggling Base pill should include spear base: {}",
        app.slot_regex_builder.regex_text
    );

    // 2. Toggle Unique pill via UI click and verify regex updates cleanly.
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let regex_before_unique = app.slot_regex_builder.regex_text.clone();
    let unique_pill_rect = text_rects
        .iter()
        .find(|(t, _)| t.starts_with("Unique: "))
        .map(|(_, r)| *r)
        .expect("expected Unique pill in Upgrade Regex Builder");
    click_at(&ctx, &mut app, size, unique_pill_rect.center());
    assert!(app.slot_regex_builder.selection.include_unique);
    assert_ne!(app.slot_regex_builder.regex_text, regex_before_unique);
    assert!(
        app.slot_regex_builder.regex_text.contains("tyranny's grip"),
        "toggling Unique pill should include unique callout: {}",
        app.slot_regex_builder.regex_text
    );

    // 3. Click Upgrade Regex Builder's Copy Regex button (lowest Y "Copy Regex" button on Tab 1),
    //    verify clipboard command emits exact regex AND "Copied!" feedback becomes visible.
    let expected_copied = app.slot_regex_builder.regex_text.clone();
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let builder_copy_rect = text_rects
        .iter()
        .filter(|(t, _)| t == "Copy Regex")
        .max_by(|a, b| a.1.center().y.total_cmp(&b.1.center().y))
        .map(|(_, r)| *r)
        .expect("expected Copy Regex button inside Upgrade Regex Builder");
    let cmds = click_at(&ctx, &mut app, size, builder_copy_rect.center());
    let copied_text = cmds.iter().find_map(|cmd| match cmd {
        OutputCommand::CopyText(s) => Some(s.clone()),
        _ => None,
    });
    assert_eq!(
        copied_text.as_deref(),
        Some(expected_copied.as_str()),
        "clicking Copy Regex must emit OutputCommand::CopyText with exact active regex"
    );
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    assert!(
        text_rects.iter().any(|(t, _)| t == "Copied!"),
        "clicking Copy Regex must display Copied! confirmation button"
    );

    // 4. Type directly into the live TextEdit and verify typed manual edit persists across frames.
    let edit_rect = text_rects
        .iter()
        .find(|(t, _)| t == &expected_copied)
        .map(|(_, r)| *r)
        .expect("expected active regex text inside editable TextEdit");
    click_at(&ctx, &mut app, size, edit_rect.center());
    let _ = render_frame_and_collect(
        &ctx,
        &mut app,
        size,
        vec![Event::Text("|custom_typed".to_string())],
    );
    assert!(
        app.slot_regex_builder.is_manually_edited,
        "typing into TextEdit must mark regex as manually edited"
    );
    assert!(
        app.slot_regex_builder.regex_text.contains("|custom_typed"),
        "typed text must be reflected in regex_text: {}",
        app.slot_regex_builder.regex_text
    );
    let typed_snapshot = app.slot_regex_builder.regex_text.clone();
    // Render two more idle frames — typed edit MUST persist!
    let _ = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    let _ = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    assert_eq!(
        app.slot_regex_builder.regex_text, typed_snapshot,
        "typed manual edit must persist across subsequent frames"
    );

    // 5. Over-limit (> 250 chars) manual edit surfaces visible warning and N / 250 badge.
    let over_limit = "a".repeat(255);
    app.set_slot_regex_manual_text(over_limit);
    let (_, _, _, text_rects, _) = render_frame_and_collect(&ctx, &mut app, size, vec![]);
    assert!(
        text_rects.iter().any(|(t, _)| t == "255 / 250"),
        "expected visible 255 / 250 counter badge on over-limit regex"
    );
    assert!(
        text_rects
            .iter()
            .any(|(t, _)| t.contains("Exceeds PoE 2's 250-character search limit")),
        "expected visible over-limit warning label when > 250 chars"
    );

    // 6. Switching brackets refreshes the Upgrade Regex Builder cleanly with zero stale state.
    app.select_bracket_and_sync_step(0);
    assert!(!app.slot_regex_builder.is_manually_edited);
    assert!(!app.slot_regex_builder.selection.include_base);
    assert!(!app.slot_regex_builder.selection.include_unique);
    assert!(
        app.slot_regex_builder.regex_text.chars().count() <= POE2_REGEX_MAX_CHARS,
        "bracket switch must clear over-limit manual text and rebuild cleanly"
    );
    assert!(
        !app.slot_regex_builder.regex_text.contains("tyranny's grip"),
        "stale unique from bracket 6 must not leak into bracket 0"
    );

    app.release_background_workers();
}

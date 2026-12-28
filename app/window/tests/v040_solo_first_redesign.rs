use std::fs;
use std::time::Duration;

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{
    AppPaths, DeployedFilterInfo, EquippedSlot, GearSlot, LogEvent, NeverSinkStrictness,
    SessionEvent,
};
use nem_poe2_window::app::{AppTab, CompanionApp};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir);
    let ctx = egui::Context::default();
    let app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir),
        paths,
        Duration::from_millis(20),
        false,
    );
    (ctx, app)
}

fn collect_metrics(
    shape: &Shape,
    clip_rect: Rect,
    max_right: &mut f32,
    max_right_desc: &mut String,
    text_rects: &mut Vec<(String, Rect)>,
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
                    text_rects,
                    skip_wide_canvas_limit,
                );
            }
        }
        Shape::Noop => {}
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
                text_rects.push((s.to_string(), r));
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
        other => {
            let clipped = other.visual_bounding_rect().intersect(clip_rect);
            if let Some(lim) = skip_wide_canvas_limit
                && clipped.width() > lim
            {
                return;
            }
            if clipped.right().is_finite() && clipped.width() > 0.0 && clipped.right() > *max_right
            {
                *max_right = clipped.right();
                *max_right_desc = format!("Shape(clipped={clipped:?})");
            }
        }
    }
}

fn render_all(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
    skip_wide_canvas_limit: Option<f32>,
) -> (f32, String, Vec<(String, Rect)>) {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ui| {
            let ui_ctx = ui.ctx().clone();
            app.handle_tab_shortcuts(&ui_ctx);
            nem_poe2_window::tabs::render_full_shell(app, ui);
            nem_poe2_window::modals::render_campaign_bonuses_drawer(app, &ui_ctx);
            nem_poe2_window::modals::render_settings_popover(app, &ui_ctx);
            nem_poe2_window::modals::render_import_modal(app, &ui_ctx);
        },
    );
    let mut max_right = 0.0_f32;
    let mut max_right_desc = String::new();
    let mut text_rects = Vec::new();
    for clipped in &output.shapes {
        collect_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut max_right,
            &mut max_right_desc,
            &mut text_rects,
            skip_wide_canvas_limit,
        );
    }
    output.textures_delta.clear();
    (max_right, max_right_desc, text_rects)
}

fn click_at(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2, pos: Pos2) {
    let _ = render_all(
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
        None,
    );
    let _ = render_all(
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
        None,
    );
}

#[test]
fn c1_c2_c3_solo_shell_zero_coop_strings_and_gear_card_clicks_jump_to_tab3_slot() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3); // Act 3
    app.active_tab = AppTab::LevelingGuide;

    let size = Vec2::new(1280.0, 1200.0);
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    let (max_r, desc, texts) = render_all(&ctx, &mut app, size, vec![], None);
    assert!(max_r <= 1280.0, "Tab 1 overflow: {max_r} ({desc})");

    // C1 & C2: 3 hero tabs + Campaign Bonuses pill + Pin Mini-Bar + ZERO Co-Op / LAN / Partner strings!
    assert!(texts.iter().any(|(t, _)| t == "Leveling Guide"));
    assert!(texts.iter().any(|(t, _)| t == "Passive Tree"));
    assert!(texts.iter().any(|(t, _)| t == "Gear & Trade"));
    assert!(texts.iter().any(|(t, _)| t.contains("Campaign Bonuses")));
    assert!(texts.iter().any(|(t, _)| t == "Pin Mini-Bar"));
    for banned in [
        "LAN Co-Op",
        "Start / Join",
        "Push .filter",
        "Partner Name",
        "Your Name",
        "Co-Op Loot Filter",
        "Co-Op & Settings",
    ] {
        assert!(
            !texts.iter().any(|(t, _)| t.contains(banned)),
            "v0.4.0 solo-first shell must not render removed Co-Op string {banned:?}"
        );
    }

    // C3: Next Passive Point card + Act Permanent Bonuses + Town Vendor Search render cleanly.
    assert!(texts.iter().any(|(t, _)| t.contains("NEXT PASSIVE POINT")));
    assert!(texts.iter().any(|(t, _)| t == "TOWN VENDOR SEARCH"));

    // V-F1: Tab 1 gear stat cards render natural plain English with ZERO raw trade placeholders!
    for (label, _) in &texts {
        assert!(
            !label.contains("#%") && !label.contains("Adds # to #") && !label.contains("(local)"),
            "V-F1: Tab 1 must not render raw trade stat placeholder: {label:?}"
        );
    }
    assert!(
        texts.iter().any(
            |(t, _)| t.contains("Increased Physical Damage") || t.contains("Added Cold Damage")
        ),
        "V-F1: expected humanized plain-English weapon stat label on Tab 1"
    );

    // C3: Clicking the "BOOTS" gear card on Tab 1 jumps straight to Tab 3 with Boots selected!
    let boots_rect = texts
        .iter()
        .find(|(t, _)| t == "BOOTS")
        .map(|(_, r)| *r)
        .expect("BOOTS plain-English gear card must render on Tab 1");
    click_at(&ctx, &mut app, size, boots_rect.center());
    assert_eq!(app.active_tab, AppTab::GearAndTrade);
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Boots);
    assert_eq!(app.slot_regex_builder.selected_slot, Some(GearSlot::Boots));

    app.release_background_workers();
}

#[test]
fn c4_tab2_passive_tree_has_clean_3_state_legend_and_no_duplicate_build_chrome() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.active_tab = AppTab::PassiveTree;
    app.tree_needs_fit = true;

    let size = Vec2::new(1280.0, 820.0);
    let _ = render_all(&ctx, &mut app, size, vec![], Some(size.x * 0.85));
    let (max_r, desc, texts) = render_all(&ctx, &mut app, size, vec![], Some(size.x * 0.85));
    assert!(max_r <= 1280.0, "Tab 2 overflow: {max_r} ({desc})");

    assert!(texts.iter().any(|(t, _)| t == "Taken"));
    assert!(texts.iter().any(|(t, _)| t == "Click Next"));
    assert!(texts.iter().any(|(t, _)| t == "This Bracket"));
    assert!(
        !texts.iter().any(|(t, _)| t == "Build:"),
        "duplicate Build: toolbar label must be removed from Tab 2"
    );

    app.release_background_workers();
}

#[test]
fn c5_c6_tab3_plain_english_telemetry_next_open_slot_and_neversink_quick_deploy_bar() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3);
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    // Equip a matching bow + record a NeverSink deployment + simulate live [Item Filter] reload!
    let _ = app.paste_equipped_gear_from_text(
        "Item Class: Bows\nRarity: Rare\nFrost String\nDualstring Bow\n--------\nPhysical Damage: 60-120 (augmented)\nElemental Damage: 24-48 (augmented)\nAttacks per Second: 1.50\n--------\nRequires: Level 36\n--------\nItem Level: 38\n--------\n95% increased Physical Damage\nAdds 12 to 24 Physical Damage\nAdds 24 to 48 Cold Damage\n+2 to Level of all Projectile Skills\n+20% increased Attack Speed\n+24% increased Critical Hit Chance\n".to_string(),
        Some(EquippedSlot::Weapon),
    );
    let deployed_info = DeployedFilterInfo {
        strictness: NeverSinkStrictness::SemiStrict,
        tag: "1.0.3a".to_string(),
        filter_version: "1.0.3a".to_string(),
        filename: NeverSinkStrictness::SemiStrict.filename().to_string(),
        sha256_hex: "0".repeat(64),
        deployed_at_ms: 1000,
        from_offline_cache: false,
    };
    app.dispatch_session_event(SessionEvent::RecordNeverSinkDeployed(deployed_info));

    // F8: Before a new [Item Filter] Client.txt reload event arrives, UI shows Deployed (not Reloaded)!
    let size = Vec2::new(1280.0, 960.0);
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    let (_, _, pre_reload_texts) = render_all(&ctx, &mut app, size, vec![], None);
    assert!(
        pre_reload_texts
            .iter()
            .any(|(t, _)| t.contains("Deployed (Semi-Strict v1.0.3a)")),
        "F8: expected 'Deployed (Semi-Strict v1.0.3a)' before subsequent [Item Filter] reload"
    );
    assert!(
        !pre_reload_texts
            .iter()
            .any(|(t, _)| t.contains("Reloaded (Semi-Strict v1.0.3a)")),
        "F8: must not show Reloaded before a post-deploy [Item Filter] log event"
    );

    app.dispatch_session_event(SessionEvent::Log(LogEvent::FilterReloaded {
        filter_name: NeverSinkStrictness::SemiStrict.filename().to_string(),
        succeeded: true,
        is_online: false,
    }));

    let _ = render_all(&ctx, &mut app, size, vec![], None);
    let (max_r, desc, texts) = render_all(&ctx, &mut app, size, vec![], None);
    assert!(max_r <= 1280.0, "Tab 3 overflow: {max_r} ({desc})");

    // V-F1: Tab 3 BUILD STAT PRIORITIES renders plain English with ZERO raw trade placeholders!
    for (label, _) in &texts {
        assert!(
            !label.contains("#%") && !label.contains("Adds # to #") && !label.contains("(local)"),
            "V-F1: Tab 3 must not render raw trade stat placeholder: {label:?}"
        );
    }

    // C5 plain-English telemetry & inspector labels.
    assert!(texts.iter().any(|(t, _)| t.contains("LIGHTNING")));
    assert!(texts.iter().any(|(t, _)| t.contains("WEAPON DPS")));
    assert!(texts.iter().any(|(t, _)| t.contains("YOUR GEAR")));
    assert!(
        !texts.iter().any(|(t, _)| t == "WPN DPS" || t == "LIGHT"),
        "raw abbreviations WPN DPS / LIGHT must be replaced with plain English"
    );
    assert!(texts.iter().any(|(t, _)| t.contains("Next open slot")));

    // C6 NeverSink Quick-Deploy Bar: 5 strictness tiers, Deploy Filter CTA, MIT credit & FilterBlade, live reload confirmation!
    assert!(texts.iter().any(|(t, _)| t.contains("NEVERSINK")));
    for tier in NeverSinkStrictness::ALL {
        assert!(
            texts.iter().any(|(t, _)| t == tier.display_name()),
            "missing strictness pill {}",
            tier.display_name()
        );
    }
    assert!(texts.iter().any(|(t, _)| t == "Deploy Filter"));
    assert!(texts.iter().any(|(t, _)| t.contains("NeverSink")));
    assert!(texts.iter().any(|(t, _)| t == "FilterBlade.xyz"));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t.contains("Reloaded (Semi-Strict v1.0.3a)")),
        "expected live [Item Filter] reload confirmation in NeverSink bar"
    );

    app.release_background_workers();
}

#[test]
fn c7_campaign_bonuses_drawer_and_c8_settings_popover_render_cleanly_and_dismiss_on_esc() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3); // Act 3
    app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 100,
    });

    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        // C7: Open Campaign Bonuses Drawer.
        app.bonus_drawer_open = true;
        let _ = render_all(&ctx, &mut app, size, vec![], None);
        let (max_r, desc, texts) = render_all(&ctx, &mut app, size, vec![], None);
        assert!(
            max_r <= size.x + 1.0,
            "C7 drawer overflow at {size:?}: {max_r} ({desc})"
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.contains("Campaign Permanent Bonuses"))
        );
        assert!(
            !texts
                .iter()
                .any(|(t, _)| t == "b1" || t == "b2" || t == "b8"),
            "C7 drawer must never show raw debug bonus IDs"
        );

        // Esc dismisses C7 drawer cleanly.
        let _ = render_all(
            &ctx,
            &mut app,
            size,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            None,
        );
        assert!(
            !app.bonus_drawer_open,
            "Esc must dismiss Campaign Bonuses drawer"
        );

        // C8: Open Settings Popover with a long Client.txt path and verify V-N1 middle-ellipsis!
        app.settings_client_log_input =
            r"D:\SteamLibrary\steamapps\common\Path of Exile 2\logs\Client.txt".to_string();
        app.settings_editing_client_log = false;
        app.settings_popover_open = true;
        let _ = render_all(&ctx, &mut app, size, vec![], None);
        let (max_r, desc, texts) = render_all(&ctx, &mut app, size, vec![], None);
        assert!(
            max_r <= size.x + 1.0,
            "C8 settings popover overflow at {size:?}: {max_r} ({desc})"
        );
        assert!(texts.iter().any(|(t, _)| t == "Settings"));
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.to_ascii_uppercase().contains("CLIENT.TXT"))
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.contains("...") && t.ends_with("Client.txt")),
            "V-N1: long Client.txt path must middle-ellipse keeping ...Client.txt visible"
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.to_ascii_uppercase().contains("FILTER FOLDER"))
        );
        assert!(texts.iter().any(|(t, _)| t.contains("Check Updates")));

        // Esc dismisses C8 popover cleanly.
        let _ = render_all(
            &ctx,
            &mut app,
            size,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            None,
        );
        assert!(
            !app.settings_popover_open,
            "Esc must dismiss Settings popover"
        );
    }

    app.release_background_workers();
}

#[test]
fn n1_settings_path_fields_support_click_type_enter_empty_input_and_clean_exit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    // Prepare real target paths inside the isolated tempdir so apply_paths_from_settings succeeds.
    let typed_log_path = temp.path().join("custom_logs").join("Client.txt");
    fs::create_dir_all(typed_log_path.parent().unwrap()).unwrap();
    fs::write(&typed_log_path, "").unwrap();
    let typed_log_str = typed_log_path.display().to_string();

    let typed_filter_dir = temp.path().join("custom_filters");
    fs::create_dir_all(&typed_filter_dir).unwrap();
    let typed_filter_str = typed_filter_dir.display().to_string();

    // --- Part 1: Client.txt field — click read-only middle-ellipsized well, replace text across frames, press Enter ---
    app.settings_client_log_input =
        r"D:\SteamLibrary\steamapps\common\Path of Exile 2\logs\Client.txt".to_string();
    app.settings_poe2_dir_input = r"C:\Users\Exile\Documents\My Games\Path of Exile 2".to_string();
    app.settings_popover_open = true;

    let _ = render_all(&ctx, &mut app, size, vec![], None);
    let (_, _, texts) = render_all(&ctx, &mut app, size, vec![], None);
    let client_well_rect = texts
        .iter()
        .find(|(t, _)| t.contains("...") && t.ends_with("Client.txt"))
        .map(|(_, r)| *r)
        .expect("middle-ellipsized Client.txt path well must render");

    // Click the read-only well -> enters edit mode with one-shot focus.
    click_at(&ctx, &mut app, size, client_well_rect.center());
    assert!(app.settings_editing_client_log);

    // Next frame consumes the one-shot focus flag and focuses the TextEdit.
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    assert!(
        !app.settings_focus_client_log_once,
        "N1: one-shot focus flag must clear immediately after request_focus"
    );
    assert!(app.settings_editing_client_log);

    // Select-all and type the new Client.txt path in two multi-character chunks across frames.
    let split_log = typed_log_str.len() / 2;
    let _ = render_all(
        &ctx,
        &mut app,
        size,
        vec![
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            },
            Event::Text(typed_log_str[..split_log].to_string()),
        ],
        None,
    );
    assert!(
        app.settings_editing_client_log,
        "N1: typing first chunk into Client.txt must stay in edit mode"
    );
    let _ = render_all(
        &ctx,
        &mut app,
        size,
        vec![Event::Text(typed_log_str[split_log..].to_string())],
        None,
    );
    assert!(app.settings_editing_client_log);
    assert_eq!(app.settings_client_log_input, typed_log_str);

    // Press Enter -> applies Client.txt path to app.paths and exits edit mode cleanly!
    let _ = render_all(
        &ctx,
        &mut app,
        size,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        None,
    );
    assert!(
        !app.settings_editing_client_log,
        "N1: Enter must exit Client.txt edit mode"
    );
    assert_eq!(
        app.paths.client_log_path.as_deref(),
        Some(typed_log_path.as_path()),
        "N1: Enter must apply typed Client.txt path to session paths"
    );

    // Next frame returns to middle-ellipsized read-only display.
    let (_, _, post_log_texts) = render_all(&ctx, &mut app, size, vec![], None);
    assert!(
        post_log_texts
            .iter()
            .any(|(t, _)| t.ends_with("Client.txt")),
        "N1: Client.txt display must remain visible after exiting edit mode"
    );

    // --- Part 2: Filter Folder field — empty input focus + 1st char stays in edit mode + Enter applies ---
    app.settings_poe2_dir_input.clear();
    app.settings_editing_poe2_dir = false;
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    let (_, _, empty_dir_texts) = render_all(&ctx, &mut app, size, vec![], None);
    let dir_hint_rect = empty_dir_texts
        .iter()
        .find(|(t, _)| t.contains("Path of Exile 2"))
        .map(|(_, r)| *r)
        .expect("empty Filter Folder TextEdit hint must render");

    // Click empty Filter Folder TextEdit to focus it, then type char #1 separately.
    click_at(&ctx, &mut app, size, dir_hint_rect.center());
    assert!(
        app.settings_editing_poe2_dir,
        "N1: focusing an empty Filter Folder TextEdit must enter edit mode"
    );

    let mut chars = typed_filter_str.chars();
    let first_ch = chars.next().unwrap().to_string();
    let rest_str: String = chars.collect();

    // Typing character #1 into a previously empty field MUST NOT drop out of edit mode!
    let _ = render_all(&ctx, &mut app, size, vec![Event::Text(first_ch)], None);
    assert!(
        app.settings_editing_poe2_dir,
        "N1: typing character #1 into an empty Filter Folder field must NOT exit edit mode"
    );

    // Type remaining characters across a subsequent frame.
    let _ = render_all(&ctx, &mut app, size, vec![Event::Text(rest_str)], None);
    assert!(app.settings_editing_poe2_dir);
    assert_eq!(app.settings_poe2_dir_input, typed_filter_str);

    // Press Enter -> applies Filter Folder path and exits edit mode!
    let _ = render_all(
        &ctx,
        &mut app,
        size,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        None,
    );
    assert!(
        !app.settings_editing_poe2_dir,
        "N1: Enter must exit Filter Folder edit mode"
    );
    assert_eq!(
        app.paths.poe2_user_dir, typed_filter_dir,
        "N1: Enter must apply typed Filter Folder path to app.paths"
    );

    // --- Part 3: Click-away inside popover exits edit mode without trapping focus ---
    let (_, _, after_dir_texts) = render_all(&ctx, &mut app, size, vec![], None);
    let client_well_2 = after_dir_texts
        .iter()
        .find(|(t, _)| t.ends_with("Client.txt"))
        .map(|(_, r)| *r)
        .expect("Client.txt well must render after edit");
    click_at(&ctx, &mut app, size, client_well_2.center());
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    assert!(app.settings_editing_client_log);

    // Click on the "Settings" header text inside the popover -> blurs TextEdit and exits edit mode cleanly!
    let (_, _, editing_texts) = render_all(&ctx, &mut app, size, vec![], None);
    let settings_hdr = editing_texts
        .iter()
        .find(|(t, _)| t == "Settings")
        .map(|(_, r)| *r)
        .expect("Settings header must render");
    click_at(&ctx, &mut app, size, settings_hdr.center());
    assert!(
        app.settings_popover_open,
        "N1: clicking inside Settings popover header ({settings_hdr:?}) must keep popover open"
    );
    assert!(
        !app.settings_editing_client_log,
        "N1: clicking away inside popover must exit edit mode without trapping focus"
    );
    assert!(!app.settings_focus_client_log_once);

    // --- Part 4: Esc while editing closes popover and clears ALL editing + focus flags ---
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    click_at(&ctx, &mut app, size, client_well_2.center());
    assert!(
        app.settings_editing_client_log,
        "N1: clicking Client.txt well ({client_well_2:?}) must re-enter edit mode (popover_open={})",
        app.settings_popover_open
    );
    let _ = render_all(&ctx, &mut app, size, vec![], None);
    assert!(app.settings_editing_client_log);
    let _ = render_all(
        &ctx,
        &mut app,
        size,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        None,
    );
    assert!(!app.settings_popover_open);
    assert!(!app.settings_editing_client_log);
    assert!(!app.settings_editing_poe2_dir);
    assert!(!app.settings_focus_client_log_once);
    assert!(!app.settings_focus_poe2_dir_once);

    app.release_background_workers();
}

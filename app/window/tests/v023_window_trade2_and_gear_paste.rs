use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use nem_poe2_core::{
    AppPaths, EquippedSlot, GearSlot, SessionEvent, TRADE2_SEARCH_URL_PREFIX, Trade2Settings,
    build_trade2_slot_search, build_trade2_unique_search, bundled_build_pack_by_id,
};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::updater::validate_trade2_url;

static LAUNCHED_URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static MOCK_CLIPBOARD: OnceLock<Mutex<String>> = OnceLock::new();
static SEAM_TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn record_trade_url(url: &str) -> Result<(), String> {
    let valid = validate_trade2_url(url)?;
    LAUNCHED_URLS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .push(valid);
    Ok(())
}

fn read_mock_clipboard() -> Result<String, String> {
    Ok(MOCK_CLIPBOARD
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap()
        .clone())
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir);
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir),
        paths,
        Duration::from_millis(20),
        false,
    );
    app.trade_url_launcher = record_trade_url;
    app.clipboard_reader = read_mock_clipboard;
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

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
) -> (f32, String, f32, Vec<(String, Rect)>) {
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
    output.textures_delta.clear();
    (max_right, max_right_desc, blue_max_right, text_rects)
}

fn click_at(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2, pos: Pos2) {
    let _ = render_frame(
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
    let _ = render_frame(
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
}

const SAMPLE_STALE_BOW: &str = "Item Class: Bows\nRarity: Rare\nRusty Twig\nShortbow\n--------\nPhysical Damage: 10-18\nAttacks per Second: 1.20\n--------\nRequires: Level 5\n--------\nItem Level: 6\n--------\n+12 to Accuracy Rating\n";

const SAMPLE_STRONG_BOOTS: &str = "Item Class: Boots\nRarity: Rare\nWind Striders\nRawhide Boots\n--------\nEvasion Rating: 112\n--------\nRequires: Level 24\n--------\nItem Level: 28\n--------\n25% increased Movement Speed\n+65 to maximum Life\n+32% to Fire Resistance\n+28% to Cold Resistance\n";

#[test]
fn trade2_url_validator_enforces_strict_prefix_and_rejects_hostile_urls() {
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    let status = nem_poe2_core::PlayerStatus::new();
    let settings = Trade2Settings::default();
    let slot_plan = build_trade2_slot_search(
        &deadeye.brackets[0].gear_priorities[0],
        &deadeye.brackets[0],
        &status,
        &settings,
    );
    assert!(validate_trade2_url(&slot_plan.url).is_ok());

    let uniq_plan = build_trade2_unique_search("Enfolding Dawn", &settings);
    assert!(validate_trade2_url(&uniq_plan.url).is_ok());

    let rejected = [
        "",
        "http://www.pathofexile.com/trade2/search/poe2/Standard",
        "https://pathofexile.com/trade2/search/poe2/Standard",
        "https://evil.example/trade2/search/poe2/Standard",
        "https://127.0.0.1/trade2/search/poe2/Standard",
        "https://user:pass@www.pathofexile.com/trade2/search/poe2/Standard",
        "https://www.pathofexile.com:8443/trade2/search/poe2/Standard",
        "https://www.pathofexile.com/login?redir=/trade2/search/poe2/Standard",
        "https://www.pathofexile.com/trade/search/Standard",
        "https://www.pathofexile.com/trade2/search/poe2/Standard with space",
        "https://www.pathofexile.com/trade2/search/poe2/Standard\nEvil",
        "javascript:alert(1)",
    ];
    for bad in rejected {
        assert!(
            validate_trade2_url(bad).is_err(),
            "expected rejection for: {bad:?}"
        );
    }

    let too_long = format!("{TRADE2_SEARCH_URL_PREFIX}Standard?q={}", "a".repeat(4100));
    assert!(validate_trade2_url(&too_long).is_err());
}

#[test]
fn headless_trade2_buttons_do_not_double_trigger_slot_selection_and_emit_exact_urls() {
    let _guard = SEAM_TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    LAUNCHED_URLS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clear();

    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Spirit Walker Mid CI (bracket 8) Weapon has leveling_unique = "Tyranny's Grip".
    app.select_build_and_sync("minion_army_spirit_walker".to_string());
    app.select_bracket_and_sync_step(8);
    app.select_gear_slot_for_regex(GearSlot::Weapon);
    app.active_tab = AppTab::LevelingGuide;
    app.show_regex_builder = true;

    let size = Vec2::new(1280.0, 2800.0);
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let (_, _, _, text_rects) = render_frame(&ctx, &mut app, size, vec![]);

    // 1. Click "Search Trade2" in Upgrade Regex Builder.
    let search_rect = text_rects
        .iter()
        .find(|(t, _)| t == "Search Trade2")
        .map(|(_, r)| *r)
        .expect("Search Trade2 button must render");
    click_at(&ctx, &mut app, size, search_rect.center());

    // 2. Click "Unique Trade2" in Upgrade Regex Builder.
    let (_, _, _, text_rects) = render_frame(&ctx, &mut app, size, vec![]);
    let unique_rect = text_rects
        .iter()
        .find(|(t, _)| t == "Unique Trade2")
        .map(|(_, r)| *r)
        .expect("Unique Trade2 button must render");
    click_at(&ctx, &mut app, size, unique_rect.center());

    let urls = LAUNCHED_URLS.get().unwrap().lock().unwrap().clone();
    assert_eq!(urls.len(), 2, "expected 2 Trade2 launches, got {urls:?}");
    assert!(urls[0].contains("weapon.spear"));
    assert!(urls[1].contains("Tyranny"));

    app.release_background_workers();
}

#[test]
fn headless_event_paste_guards_live_zone_badge_and_tab5_trade2_settings() {
    let _guard = SEAM_TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *MOCK_CLIPBOARD
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap() = SAMPLE_STALE_BOW.to_string();

    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(2); // david_deadeye_b3 (Lv 15-30, Acts 2-3)
    app.active_tab = AppTab::LevelingGuide;

    let size = Vec2::new(1280.0, 2600.0);

    // 1. Offline -> Guide Fallback + Act 2 Permanent Bonuses.
    let (_, _, _, text_rects) = render_frame(&ctx, &mut app, size, vec![]);
    assert!(
        text_rects
            .iter()
            .any(|(t, _)| t == "ACT 2 PERMANENT BONUSES")
    );
    assert!(text_rects.iter().any(|(t, _)| t == "Guide Fallback"));

    // 2. Live Zone G2_2 -> Live Zone badge + Act 2 Permanent Bonuses.
    app.session.local_status.zone_id = Some("G2_2".to_string());
    app.session.local_status.level = 24;
    let (_, _, _, text_rects) = render_frame(&ctx, &mut app, size, vec![]);
    assert!(
        text_rects
            .iter()
            .any(|(t, _)| t == "ACT 2 PERMANENT BONUSES")
    );
    assert!(text_rects.iter().any(|(t, _)| t == "Live Zone"));

    // 3. Non-item Event::Paste is ignored; modal open blocks Event::Paste.
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste("not a poe item".into())],
    );
    assert!(app.session.active_equipped_gear().is_none());

    app.import_modal_open = true;
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(SAMPLE_STALE_BOW.into())],
    );
    assert!(app.session.active_equipped_gear().is_none());
    app.import_modal_open = false;

    // 4. Valid Event::Paste on Tab 1 equips stale bow and surfaces Upgrade Priority on Tab 3!
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(SAMPLE_STALE_BOW.into())],
    );
    let eq = app.session.active_equipped_gear().expect("bow equipped");
    assert_eq!(eq[&EquippedSlot::Weapon].item_name, "Rusty Twig");

    // 5. Settings popover renders Trade2 League / Seller Status cleanly with zero overflow at 1280x820.
    app.settings_popover_open = true;
    let mut warm = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            ..Default::default()
        },
        |ui| {
            let ui_ctx = ui.ctx().clone();
            nem_poe2_window::tabs::render_full_shell(&mut app, ui);
            nem_poe2_window::modals::render_settings_popover(&mut app, &ui_ctx);
        },
    );
    warm.textures_delta.clear();
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            ..Default::default()
        },
        |ui| {
            let ui_ctx = ui.ctx().clone();
            nem_poe2_window::tabs::render_full_shell(&mut app, ui);
            nem_poe2_window::modals::render_settings_popover(&mut app, &ui_ctx);
        },
    );
    let mut max_right = 0.0_f32;
    let mut max_desc = String::new();
    let mut dummy_blue = 0.0_f32;
    let mut pop_texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut max_right,
            &mut max_desc,
            &mut dummy_blue,
            &mut pop_texts,
        );
    }
    output.textures_delta.clear();
    assert!(
        max_right <= 1280.0,
        "Settings popover overflow: max_right={max_right:.2} ({max_desc})"
    );
    assert!(
        pop_texts
            .iter()
            .any(|(t, _)| t.to_ascii_uppercase().contains("TRADE2")),
        "expected Trade2 Search settings inside Settings popover"
    );

    app.release_background_workers();
}

#[test]
fn all_21_bundled_brackets_with_top_upgrades_trade2_and_live_act_have_zero_overflow_at_1280x820() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let left_col_limit = 640.0_f32;
    let pack_ids = [
        "ice_shot_deadeye",
        "eclipse_blade_assassin",
        "minion_army_spirit_walker",
    ];
    let mut total_brackets = 0usize;

    for pack_id in pack_ids {
        app.select_build_and_sync(pack_id.to_string());
        app.session.local_status.character_name = Some("NemTester".to_string());
        app.session.local_status.level = 28;
        app.session.local_status.zone_id = Some("G2_2".to_string());
        // Equip a stale bow (triggers Top Upgrades Right Now) + strong boots + ring1/ring2.
        app.dispatch_session_event(SessionEvent::PasteEquippedGear {
            raw_text: format!(
                "{SAMPLE_STALE_BOW}\n\n{SAMPLE_STRONG_BOOTS}\n\n\
                 Item Class: Rings\nRarity: Rare\nStorm Coil\nRuby Ring\n--------\nRequires: Level 8\n--------\n+12 to maximum Life\n\n\
                 Item Class: Rings\nRarity: Rare\nFrost Band\nSapphire Ring\n--------\nRequires: Level 24\n--------\n+55 to maximum Life\n+28% to Fire Resistance\n+24% to Cold Resistance\n"
            ),
            target_slot: None,
            now_ms: 1000,
        });

        let bracket_count = app
            .session
            .active_build()
            .expect("active build")
            .brackets
            .len();

        for b_idx in 0..bracket_count {
            app.select_bracket_and_sync_step(b_idx);
            app.active_tab = AppTab::LevelingGuide;

            // Pick a slot with a leveling unique when available so Unique Trade2 is exercised too!
            let preferred_slot = app
                .session
                .active_build()
                .and_then(|b| b.brackets.get(b_idx))
                .and_then(|bk| {
                    bk.gear_priorities
                        .iter()
                        .find(|gp| gp.leveling_unique.is_some())
                        .map(|gp| gp.slot)
                })
                .unwrap_or(GearSlot::Weapon);
            app.select_gear_slot_for_regex(preferred_slot);

            for size in [Vec2::new(1280.0, 820.0), Vec2::new(1280.0, 3200.0)] {
                let _ = render_frame(&ctx, &mut app, size, vec![]);
                let (max_right, max_desc, blue_max_right, _) =
                    render_frame(&ctx, &mut app, size, vec![]);
                assert!(
                    max_right <= 1280.0,
                    "v0.2.3 overflow on {pack_id}[{b_idx}] slot={preferred_slot:?} at {size:?}: max_right={max_right:.2} ({max_desc})"
                );
                assert!(
                    blue_max_right <= left_col_limit,
                    "v0.2.3 support badge overlap on {pack_id}[{b_idx}] at {size:?}: blue_max_right={blue_max_right:.2} > {left_col_limit}"
                );
            }
            total_brackets += 1;
        }
    }

    assert_eq!(total_brackets, 28);
    app.release_background_workers();
}

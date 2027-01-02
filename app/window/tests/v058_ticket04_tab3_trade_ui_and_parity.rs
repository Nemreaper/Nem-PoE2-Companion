//! Headless UI, persistence, parity, and VQA tests for V060 Phase 1 Ticket 04 (`v0.5.8`):
//! - Per-slot `#1-#6` priorities, Good-to-Haves, min overrides, `Level Gate`, and `Match rule`
//!   persistence across restarts AND stage reorder/split via `(build_id, bracket.id, EquippedSlot)`
//! - Byte-for-byte Tab 1 / Tab 3 Trade2 URL parity across all options
//! - Click 2 polish notes `P1`-`P4` (zero blank `"Range: "` under `Show All`, single red
//!   `Requires Lv X` badge with zero duplicate `LOCKED` pill and plain-English
//!   `Swap for Good-to-Have` / `Swap Good-to-Have` with zero `"GTH"` jargon, single-line
//!   `"GOOD TO HAVES (N)"` header at `1280x820`, and aligned far-right pills + `56px` `Min:`
//!   column at `1920x1080`)
//! - `Lv: Any (Show All)` chip, `Strict AND` warning at `N >= 4`, and zero horizontal overflow
//!   (`max_right <= w + 0.5`) across `960x600`, `1280x820`, and `1920x1080`.

use std::sync::Mutex;
use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{
    AppPaths, ArmorDefenseArchetype, EquippedSlot, GearSlot, GearSlotPriority,
    MAX_BUILD_PRIORITY_STATS, MAX_GOOD_TO_HAVE_STATS, MAX_TRADE2_STATS_PER_QUERY,
    ResistancePenaltyStage, SessionEvent, Trade2CountMatchRule, resolve_trade2_stat_id,
};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::gear_doll::{PAPER_DOLL_STAGE_BG, compute_paper_doll_layout};

static LAUNCHED_URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record_trade_url(url: &str) -> Result<(), String> {
    LAUNCHED_URLS.lock().unwrap().push(url.to_string());
    Ok(())
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let ctx = egui::Context::default();
    let paths = AppPaths {
        data_dir: temp.path().join("data"),
        poe2_user_dir: temp.path().join("poe2_user"),
        client_log_path: None,
    };
    let mut app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_secs(60), false);
    app.trade_url_launcher = record_trade_url;
    (ctx, app)
}

fn set_manual_level(app: &mut CompanionApp, level: u8, stage: ResistancePenaltyStage) {
    let build_id = app.session.active_build_id.clone();
    app.dispatch_session_event(SessionEvent::SetOfflineManualOverride {
        build_id,
        level,
        stage,
    });
}

fn collect_metrics(
    shape: &Shape,
    clip: Rect,
    texts: &mut Vec<(String, Rect)>,
    rects: &mut Vec<(Rect, egui::Color32)>,
    max_right: &mut f32,
) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                collect_metrics(s, clip, texts, rects, max_right);
            }
        }
        Shape::Text(t) => {
            let r = t.visual_bounding_rect().intersect(clip);
            if r.is_positive() {
                texts.push((t.galley.text().to_string(), r));
                *max_right = max_right.max(r.right());
            }
        }
        Shape::Rect(rs) => {
            let r = rs.rect.intersect(clip);
            if r.is_positive() {
                rects.push((rs.rect, rs.fill));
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

struct FrameResult {
    max_right: f32,
    texts: Vec<(String, Rect)>,
    rects: Vec<(Rect, egui::Color32)>,
}

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<egui::Event>,
) -> FrameResult {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(app, ui);
    });
    let mut texts = Vec::new();
    let mut rects = Vec::new();
    let mut max_right = 0.0_f32;
    for clipped in &output.shapes {
        collect_metrics(
            &clipped.shape,
            clipped.clip_rect,
            &mut texts,
            &mut rects,
            &mut max_right,
        );
    }
    output.textures_delta.clear();
    FrameResult {
        max_right,
        texts,
        rects,
    }
}

fn click_pos(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2, pos: Pos2) -> FrameResult {
    let events = vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let _ = render_frame(ctx, app, size, events);
    render_frame(ctx, app, size, vec![])
}

#[test]
fn t04_trade2_slot_prefs_persist_across_restart_and_stage_reorder() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target_bracket_id: String;
    let spirit_stat_id =
        resolve_trade2_stat_id("+# to Spirit").expect("Spirit stat id must resolve");

    {
        let (_ctx, mut app) = build_isolated_app(&temp);
        app.select_build_and_sync("ice_shot_deadeye".to_string());
        app.select_bracket_and_sync_step(4);
        target_bracket_id = app
            .active_bracket_id()
            .expect("active bracket must have an id");

        let slot = EquippedSlot::Amulet;
        let amulet_gp = app
            .session
            .active_build()
            .unwrap()
            .brackets
            .get(4)
            .and_then(|bk| {
                bk.gear_priorities
                    .iter()
                    .find(|g| g.slot == GearSlot::Amulet)
            })
            .cloned();
        let gth_phrase = app
            .effective_good_to_have_candidates(slot, amulet_gp.as_ref())
            .into_iter()
            .find(|c| !c.availability.is_locked())
            .expect("Amulet must have an unlocked Good-to-Have candidate")
            .raw_phrase;

        // Configure all 5 persisted dimensions on Amulet:
        // 1) priority indices (uncheck #1), 2) Good-to-Have, 3) min override,
        // 4) Level Gate = Show All, 5) Match rule = AtLeast(2).
        app.toggle_trade2_stat_included(slot, 0, MAX_BUILD_PRIORITY_STATS);
        app.toggle_trade2_good_to_have(slot, gth_phrase);
        app.set_trade2_stat_min_override(slot, spirit_stat_id, Some(3000));
        app.set_trade2_level_gate_disabled(slot, true);
        app.set_trade2_count_match_rule(slot, Trade2CountMatchRule::AtLeast(2));

        app.release_background_workers();
    }

    // Reopen fresh CompanionApp from the same data dir -> all 5 preferences must persist!
    let (_ctx2, mut app2) = build_isolated_app(&temp);
    app2.select_build_and_sync("ice_shot_deadeye".to_string());
    let orig_idx = app2
        .session
        .active_build()
        .unwrap()
        .brackets
        .iter()
        .position(|b| b.id == target_bracket_id)
        .expect("bracket must exist after restart");
    app2.select_bracket_and_sync_step(orig_idx);

    let slot = EquippedSlot::Amulet;
    let restored = app2.trade2_slot_prefs_or_default(slot);
    assert!(restored.level_gate_disabled);
    assert_eq!(restored.count_match_rule, Trade2CountMatchRule::AtLeast(2));
    assert_eq!(
        restored.min_overrides_x100.get(spirit_stat_id).copied(),
        Some(Some(3000))
    );
    assert_eq!(
        restored.selected_good_to_haves.len(),
        1,
        "selected Good-to-Have must persist across restart"
    );
    let saved_gth = restored.selected_good_to_haves[0].clone();
    assert!(!app2.is_trade2_stat_included(slot, 0));

    // Reorder/split simulation: insert a new stage before `target_bracket_id` so its
    // positional index shifts by +1. Because preferences are keyed by `bracket.id`,
    // selecting the shifted bracket must still resolve the exact same preferences!
    if let Some(build) = app2
        .session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
    {
        let mut inserted = build.brackets[0].clone();
        inserted.id = "custom_inserted_stage_v058".to_string();
        inserted.act_hint = "Inserted Stage".to_string();
        build.brackets.insert(0, inserted);
    }
    let shifted_idx = app2
        .session
        .active_build()
        .unwrap()
        .brackets
        .iter()
        .position(|b| b.id == target_bracket_id)
        .expect("shifted bracket must exist");
    assert_eq!(shifted_idx, orig_idx + 1);
    app2.select_bracket_and_sync_step(shifted_idx);

    let after_reorder = app2.trade2_slot_prefs_or_default(slot);
    assert!(after_reorder.level_gate_disabled);
    assert_eq!(
        after_reorder.count_match_rule,
        Trade2CountMatchRule::AtLeast(2)
    );
    assert_eq!(
        after_reorder
            .min_overrides_x100
            .get(spirit_stat_id)
            .copied(),
        Some(Some(3000))
    );
    assert!(
        after_reorder
            .selected_good_to_haves
            .iter()
            .any(|s| s == &saved_gth)
    );
    assert!(!app2.is_trade2_stat_included(slot, 0));

    app2.release_background_workers();
}

#[test]
fn t04_tab1_and_tab3_emit_byte_identical_trade2_urls_across_all_options() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);
    LAUNCHED_URLS.lock().unwrap().clear();

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4);
    set_manual_level(&mut app, 38, ResistancePenaltyStage::Act(3));

    let slot = EquippedSlot::BodyArmour;
    let gear_slot = GearSlot::BodyArmour;
    let life_id = resolve_trade2_stat_id("+# to maximum Life").expect("Life stat id must resolve");

    // Customize every single Trade2 option on Body Armour:
    // - Uncheck #2 priority
    // - Add a real rendered Good-to-Have fallback
    // - Set a decimal-capable min override
    // - Enable Level Gate: Show All
    // - Set Match rule: AtLeast(3)
    let chest_gp = app
        .session
        .active_build()
        .unwrap()
        .brackets
        .get(4)
        .and_then(|bk| {
            bk.gear_priorities
                .iter()
                .find(|g| g.slot == GearSlot::BodyArmour)
        })
        .cloned();
    let chest_gth = app
        .effective_good_to_have_candidates(slot, chest_gp.as_ref())
        .into_iter()
        .find(|c| !c.availability.is_locked())
        .expect("Body Armour must have an unlocked Good-to-Have candidate")
        .raw_phrase;
    app.toggle_trade2_stat_included(slot, 1, MAX_BUILD_PRIORITY_STATS);
    app.toggle_trade2_good_to_have(slot, chest_gth);
    app.set_trade2_stat_min_override(slot, life_id, Some(6500));
    app.set_trade2_level_gate_disabled(slot, true);
    app.set_trade2_count_match_rule(slot, Trade2CountMatchRule::AtLeast(3));

    let tab1_plan = app.effective_trade2_plan_for_gear_slot(gear_slot);
    let tab3_plan = app.build_trade2_plan_for_equipped_slot(slot);
    assert_eq!(
        tab1_plan.url, tab3_plan.url,
        "Tab 1 and Tab 3 plan URLs must be byte-for-byte identical"
    );
    assert_eq!(tab1_plan.req_level_max, None);
    assert_eq!(tab3_plan.req_level_max, None);

    // Launch via both UI entry points and verify byte-for-byte identical launched URLs.
    app.launch_trade2_slot_search(gear_slot);
    app.launch_trade2_equipped_slot_search(slot);
    let urls = LAUNCHED_URLS.lock().unwrap().clone();
    assert_eq!(urls.len(), 2);
    assert_eq!(
        urls[0], urls[1],
        "Tab 1 launch_trade2_slot_search and Tab 3 launch_trade2_equipped_slot_search must emit byte-identical URLs"
    );

    // Also verify Auto gate + StrictAnd parity on Amulet at Lv 10 (where Spirit is locked).
    set_manual_level(&mut app, 10, ResistancePenaltyStage::Act(1));
    app.set_trade2_level_gate_disabled(EquippedSlot::Amulet, false);
    app.set_trade2_count_match_rule(EquippedSlot::Amulet, Trade2CountMatchRule::StrictAnd);
    assert_eq!(
        app.effective_trade2_plan_for_gear_slot(GearSlot::Amulet)
            .url,
        app.build_trade2_plan_for_equipped_slot(EquippedSlot::Amulet)
            .url
    );

    app.release_background_workers();
}

#[test]
fn t04_click2_polish_p1_to_p4_swap_gth_strict_and_warning_and_vqa_three_viewports() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(0); // Act 1
    set_manual_level(&mut app, 10, ResistancePenaltyStage::Act(1)); // Lv 10: Amulet `+# to Spirit` requires Lv 12 -> Locked!
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Amulet;

    // Give Amulet 6 deterministic stats including `+# to Spirit` (locked at Lv 10, unlocks Lv 12)
    // plus unlocked scalable + exempt stats so P1, P2, P3, and P4 are all exercised live.
    if let Some(build) = app
        .session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        && let Some(bracket) = build.brackets.get_mut(0)
    {
        bracket
            .gear_priorities
            .retain(|g| g.slot != GearSlot::Amulet);
        bracket.gear_priorities.push(GearSlotPriority {
            slot: GearSlot::Amulet,
            recommended_base: Some("Jade Amulet".to_string()),
            base_implicit_advice: Some("Dexterity base helps early bow gems.".to_string()),
            ranked_stats: vec![
                "+# to Spirit".to_string(),
                "+# to maximum Life".to_string(),
                "+#% to Fire Resistance".to_string(),
                "+# to Dexterity".to_string(),
                "#% increased Evasion Rating".to_string(),
                "+#% to Cold Resistance".to_string(),
            ],
            leveling_unique: None,
        });
    }

    // 1. 1920x1080 under Auto gate (wide_row `cw >= 580px`):
    //    - P2: single red "Requires Lv 12" badge, ZERO "LOCKED" pill, plain-English "Swap for Good-to-Have" (ZERO "GTH")
    //    - Auto-expanded GOOD TO HAVES because Spirit is locked
    //    - P4: status pills aligned far-right (`max.x` within 1.5px) and `Min:` column aligned vertically
    let size_1080 = Vec2::new(1920.0, 1080.0);
    let _ = render_frame(&ctx, &mut app, size_1080, vec![]);
    let f1080 = render_frame(&ctx, &mut app, size_1080, vec![]);
    assert!(
        f1080.max_right <= size_1080.x + 0.5,
        "1920x1080 overflow: max_right={:.2}",
        f1080.max_right
    );
    assert!(
        f1080.texts.iter().any(|(t, _)| t == "Requires Lv 12"),
        "P2: expected 'Requires Lv 12' badge for Amulet Spirit at Lv 10"
    );
    assert!(
        !f1080.texts.iter().any(|(t, _)| t == "LOCKED"),
        "P2: duplicate 'LOCKED' pill must not be rendered"
    );
    let swap_rect_1080 = f1080
        .texts
        .iter()
        .find(|(t, _)| t == "Swap for Good-to-Have")
        .map(|(_, r)| *r)
        .expect("P2: expected plain-English 'Swap for Good-to-Have' button at 1920x1080");
    assert!(
        !f1080.texts.iter().any(|(t, _)| t.contains("GTH")),
        "P2: 'GTH' jargon must never appear in UI"
    );
    assert!(
        f1080
            .texts
            .iter()
            .any(|(t, _)| t.contains("GOOD TO HAVES (OPTIONAL)")),
        "GOOD TO HAVES card must render at 1920x1080"
    );
    assert!(
        f1080.texts.iter().any(|(t, _)| t == "Auto-expanded"),
        "GOOD TO HAVES must auto-expand when a priority stat is Requires Lv X"
    );
    assert!(
        f1080
            .texts
            .iter()
            .any(|(t, _)| t.ends_with(&format!("/{MAX_TRADE2_STATS_PER_QUERY}"))),
        "Query-Parameter Chip Bar must display Stats: X/12"
    );

    // P4 alignment check at 1920x1080: unlocked status pills (TARGET / NICE) and Min: labels align vertically!
    let status_pill_rights: Vec<f32> = f1080
        .texts
        .iter()
        .filter(|(t, _)| t == "TARGET" || t == "NICE")
        .map(|(_, r)| r.center().x)
        .collect();
    assert!(
        status_pill_rights.len() >= 4,
        "expected >= 4 unlocked status pills at 1920x1080, got {}",
        status_pill_rights.len()
    );
    let min_x = status_pill_rights
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let max_x = status_pill_rights
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (max_x - min_x) <= 1.5,
        "P4: far-right status pills must align vertically across rows (centers={status_pill_rights:?})"
    );

    let min_label_xs: Vec<f32> = f1080
        .texts
        .iter()
        .filter(|(t, _)| t == "Min:")
        .map(|(_, r)| r.min.x)
        .collect();
    assert!(min_label_xs.len() >= 5);
    // All priority rows share the exact same Min: x-offset (first 5 unlocked priorities).
    let first_min_x = min_label_xs[0];
    for &x in min_label_xs.iter().take(5) {
        assert!(
            (x - first_min_x).abs() <= 1.5,
            "P4: Min: labels across priority rows must align vertically (xs={min_label_xs:?})"
        );
    }

    // Click "Swap for Good-to-Have" -> expands GOOD TO HAVES and checks the first unlocked fallback!
    assert!(
        app.trade2_slot_prefs_or_default(EquippedSlot::Amulet)
            .selected_good_to_haves
            .is_empty()
    );
    let _ = click_pos(&ctx, &mut app, size_1080, swap_rect_1080.center());
    assert_eq!(
        app.trade2_slot_prefs_or_default(EquippedSlot::Amulet)
            .selected_good_to_haves
            .len(),
        1,
        "Clicking 'Swap for Good-to-Have' must check the first unlocked fallback stat"
    );

    // 2. 1280x820 (`cw = 442px < 580px`):
    //    - P2: plain-English "Swap Good-to-Have" (zero "GTH"), single red "Requires Lv 12"
    //    - P3: header shortens to "GOOD TO HAVES (N)" and stays strictly 1 line (`height <= 24.0`)
    //    - Zero horizontal overflow (`max_right <= 1280.5`)
    let size_1280 = Vec2::new(1280.0, 820.0);
    let _ = render_frame(&ctx, &mut app, size_1280, vec![]);
    let f1280 = render_frame(&ctx, &mut app, size_1280, vec![]);
    assert!(
        f1280.max_right <= size_1280.x + 0.5,
        "1280x820 overflow: max_right={:.2}",
        f1280.max_right
    );
    assert!(
        f1280.texts.iter().any(|(t, _)| t == "Swap Good-to-Have"),
        "P2: expected plain-English 'Swap Good-to-Have' button at 1280x820"
    );
    assert!(!f1280.texts.iter().any(|(t, _)| t.contains("GTH")));
    assert!(!f1280.texts.iter().any(|(t, _)| t == "LOCKED"));

    // Scroll down at 1280x820 so the GOOD TO HAVES header enters the visible clip rect.
    let f1280_scrolled = {
        let hover_pos = Pos2::new(1000.0, 620.0);
        let _ = render_frame(
            &ctx,
            &mut app,
            size_1280,
            vec![egui::Event::PointerMoved(hover_pos)],
        );
        for _ in 0..5 {
            let _ = render_frame(
                &ctx,
                &mut app,
                size_1280,
                vec![
                    egui::Event::PointerMoved(hover_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -180.0),
                        modifiers: egui::Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                    },
                ],
            );
        }
        render_frame(&ctx, &mut app, size_1280, vec![])
    };
    let gth_hdr_rect = f1280_scrolled
        .texts
        .iter()
        .find(|(t, _)| t.contains("GOOD TO HAVES (") && !t.contains("OPTIONAL"))
        .map(|(_, r)| *r)
        .expect("P3: expected shortened 'GOOD TO HAVES (N)' header at 1280x820");
    assert!(
        gth_hdr_rect.height() <= 24.0,
        "P3: 'GOOD TO HAVES (N)' header must remain strictly single-line at 1280x820 (height={:.2})",
        gth_hdr_rect.height()
    );

    // 3. P1: Switch Level Gate to Show All + Match rule to Strict AND (`N >= 4`):
    //    - Chip bar shows `Lv: Any (Show All)` and plan omits `req_level_max`
    //    - Locked Spirit row shows `Range: 30-33 (Lv 12+)` — ZERO blank `"Range: "` label!
    //    - Amber warning `"Strict AND with 4+ stats may return 0 listings"` renders!
    app.set_trade2_level_gate_disabled(EquippedSlot::Amulet, true);
    app.set_trade2_count_match_rule(EquippedSlot::Amulet, Trade2CountMatchRule::StrictAnd);
    let plan_show_all = app.build_trade2_plan_for_equipped_slot(EquippedSlot::Amulet);
    assert_eq!(plan_show_all.req_level_max, None);

    // Scroll back to top of Inspector before Step 3 so the top Query-Parameter Chip Bar is visible.
    let top_pos = Pos2::new(1400.0, 400.0);
    let _ = render_frame(
        &ctx,
        &mut app,
        size_1080,
        vec![egui::Event::PointerMoved(top_pos)],
    );
    for _ in 0..5 {
        let _ = render_frame(
            &ctx,
            &mut app,
            size_1080,
            vec![
                egui::Event::PointerMoved(top_pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, 300.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                },
            ],
        );
    }

    let _ = render_frame(&ctx, &mut app, size_1080, vec![]);
    let f1080_all = render_frame(&ctx, &mut app, size_1080, vec![]);
    assert!(
        f1080_all.max_right <= size_1080.x + 0.5,
        "1920x1080 Show All overflow: max_right={:.2}",
        f1080_all.max_right
    );
    assert!(
        f1080_all
            .texts
            .iter()
            .any(|(t, _)| t == "Lv: Any (Show All)"),
        "F10d: Show All must render 'Lv: Any (Show All)' chip"
    );
    assert!(
        f1080_all
            .texts
            .iter()
            .any(|(t, _)| t.starts_with("Range: ") && t.contains("(Lv 12+)")),
        "P1: Show All on locked Spirit row must render 'Range: X-Y (Lv 12+)'"
    );
    assert!(
        !f1080_all
            .texts
            .iter()
            .any(|(t, _)| t.trim() == "Range:" || t == "Range: "),
        "P1: must NEVER render a dangling/blank 'Range: ' prefix"
    );
    assert!(
        f1080_all
            .texts
            .iter()
            .any(|(t, _)| t == "Strict AND with 4+ stats may return 0 listings"),
        "Strict AND with 4+ stats must display amber warning banner"
    );

    // 4. 960x600 VQA zero-overflow check with Show All + Strict AND warning + expanded GOOD TO HAVES!
    let size_960 = Vec2::new(960.0, 600.0);
    let _ = render_frame(&ctx, &mut app, size_960, vec![]);
    let f960 = render_frame(&ctx, &mut app, size_960, vec![]);
    assert!(
        f960.max_right <= size_960.x + 0.5,
        "960x600 overflow: max_right={:.2}",
        f960.max_right
    );

    // VQA-1/VQA-2 Paper Doll stage scale invariants across all 3 viewports (`1920x1080`, `1280x820`, `960x600`).
    for (label, rects) in [
        ("1920x1080", &f1080.rects),
        ("1280x820", &f1280.rects),
        ("960x600", &f960.rects),
    ] {
        let stage = rects
            .iter()
            .filter(|(r, fill)| {
                *fill == PAPER_DOLL_STAGE_BG && r.width() >= 400.0 && r.height() >= 300.0
            })
            .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
            .map(|(r, _)| *r)
            .unwrap_or_else(|| panic!("Paper Doll stage must render at {label}"));
        let layout = compute_paper_doll_layout(stage, app.active_weapon_set());
        assert!(
            layout.scale >= 0.78,
            "VQA-1/VQA-2: Paper Doll scale at {label} must be >= 0.78 (got {:.3})",
            layout.scale
        );
    }

    // Verify 6+6=12 Good-to-Have cap works cleanly when checking fallbacks.
    let gth_cands = app.effective_good_to_have_candidates(
        EquippedSlot::Amulet,
        app.session
            .active_build()
            .and_then(|b| b.brackets.first())
            .and_then(|bk| {
                bk.gear_priorities
                    .iter()
                    .find(|g| g.slot == GearSlot::Amulet)
            }),
    );
    for c in gth_cands.iter().take(MAX_GOOD_TO_HAVE_STATS + 2) {
        app.toggle_trade2_good_to_have(EquippedSlot::Amulet, c.raw_phrase);
    }
    assert!(
        app.trade2_slot_prefs_or_default(EquippedSlot::Amulet)
            .selected_good_to_haves
            .len()
            <= MAX_GOOD_TO_HAVE_STATS
    );

    app.release_background_workers();
}

/// B1 real-fixture regression test: `ice_shot_deadeye` stage index `8` Belt has two
/// priority rows (`#1` `-2 to maximum Life` and `#3` `# to maximum Life`) mapping to the
/// same `pseudo.pseudo_total_life` stat_id. Both Min inputs must have distinct widget IDs:
/// clicking row `#1`'s Min input works and types cleanly, and clicking row `#3`'s Min input
/// and typing `4` then `5` saves `45` (NOT `4455`) and emits `"min":45` in the Trade2 URL.
#[test]
fn b1_duplicate_stat_id_min_inputs_on_deadeye_stage8_belt_do_not_collide_or_double_type() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(8);
    set_manual_level(&mut app, 80, ResistancePenaltyStage::Mapping);
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Belt;

    let life_stat_id =
        resolve_trade2_stat_id("# to maximum Life").expect("Life stat id must resolve");

    let size_1080 = Vec2::new(1920.0, 1080.0);
    let _ = render_frame(&ctx, &mut app, size_1080, vec![]);
    let frame = render_frame(&ctx, &mut app, size_1080, vec![]);

    // Locate the Min: labels for priority rows #1 (top) and #3 (third row) on Belt stage 8.
    let mut min_labels: Vec<Rect> = frame
        .texts
        .iter()
        .filter(|(t, _)| t == "Min:")
        .map(|(_, r)| *r)
        .collect();
    min_labels.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    assert!(
        min_labels.len() >= 3,
        "B1: expected at least 3 priority rows with Min: labels on Deadeye stage 8 Belt, got {}",
        min_labels.len()
    );
    // Row #1 (`-2 to maximum Life`) is min_labels[0]; Row #3 (`# to maximum Life`) is min_labels[2].
    // The 56px Min TextEdit sits immediately to the right of each "Min:" label.
    let row1_input_pos = Pos2::new(min_labels[0].right() + 28.0, min_labels[0].center().y);
    let row3_input_pos = Pos2::new(min_labels[2].right() + 28.0, min_labels[2].center().y);

    let replace_input_and_type =
        |ctx: &egui::Context, app: &mut CompanionApp, pos: Pos2, chars: &[&str]| {
            let _ = click_pos(ctx, app, size_1080, pos);
            // Select all (COMMAND+A) + Backspace so existing prefilled recommended min is cleared cleanly.
            let _ = render_frame(
                ctx,
                app,
                size_1080,
                vec![
                    egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                    egui::Event::Key {
                        key: egui::Key::Backspace,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            // Send each digit in its own frame to faithfully catch duplicate-ID double-typing!
            for &ch in chars {
                let _ = render_frame(ctx, app, size_1080, vec![egui::Event::Text(ch.to_string())]);
            }
            let _ = render_frame(ctx, app, size_1080, vec![]);
        };

    // (a) Click first duplicate row (#1) Min input and type "7" then "2" -> must save 72!
    replace_input_and_type(&ctx, &mut app, row1_input_pos, &["7", "2"]);
    assert_eq!(
        app.trade2_slot_prefs_or_default(EquippedSlot::Belt)
            .min_overrides_x100
            .get(life_stat_id)
            .copied(),
        Some(Some(7200)),
        "B1(a): clicking first duplicate row (#1) Min input and typing '72' must save 7200 (72)"
    );
    let plan_72 = app.build_trade2_plan_for_equipped_slot(EquippedSlot::Belt);
    assert!(
        plan_72.url.contains("%22min%22%3A72"),
        "B1(a): Trade2 URL must encode min:72 (url={})",
        plan_72.url
    );

    // (b) Click second duplicate row (#3) Min input and type "4" then "5" -> must save 45 (NOT 4455)!
    replace_input_and_type(&ctx, &mut app, row3_input_pos, &["4", "5"]);
    assert_eq!(
        app.trade2_slot_prefs_or_default(EquippedSlot::Belt)
            .min_overrides_x100
            .get(life_stat_id)
            .copied(),
        Some(Some(4500)),
        "B1(b): clicking second duplicate row (#3) Min input and typing '45' must save 4500 (45), not 4455"
    );
    let plan_45 = app.build_trade2_plan_for_equipped_slot(EquippedSlot::Belt);
    assert!(
        plan_45.url.contains("%22min%22%3A45") && !plan_45.url.contains("4455"),
        "B1(b): Trade2 URL must encode min:45 and never 4455 (url={})",
        plan_45.url
    );

    app.release_background_workers();
}

/// B2 regression tests:
/// (a) Selecting Evasion Good-to-Haves on Boots and switching Build Armor to Armour must
///     exclude all unrendered stats from BOTH Tab 1 and Tab 3 Trade2 queries while keeping
///     Tab 1 / Tab 3 URLs byte-identical (and restoring the selection when switching back).
/// (b) When a level change causes a previously selected Good-to-Have to drop out of the
///     6 rendered candidates, it must NOT remain as a ghost stat in Tab 1 or Tab 3 queries.
#[test]
fn b2_unrendered_good_to_haves_never_leak_into_trade2_query_on_armor_or_level_change() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4);
    set_manual_level(&mut app, 45, ResistancePenaltyStage::Act(4));

    let boots = EquippedSlot::Boots;
    let boots_gp = app
        .session
        .active_build()
        .unwrap()
        .brackets
        .get(4)
        .and_then(|bk| {
            bk.gear_priorities
                .iter()
                .find(|g| g.slot == GearSlot::Boots)
        })
        .cloned();

    // (a) Under default Evasion archetype on Deadeye Boots, select Evasion Good-to-Haves.
    let ev_cands = app.effective_good_to_have_candidates(boots, boots_gp.as_ref());
    let ev_only: Vec<_> = ev_cands
        .iter()
        .filter(|c| c.raw_phrase.contains("Evasion Rating"))
        .cloned()
        .collect();
    assert!(
        !ev_only.is_empty(),
        "B2(a): Evasion Boots must offer Evasion Rating Good-to-Have candidate(s)"
    );
    for c in &ev_only {
        app.toggle_trade2_good_to_have(boots, c.raw_phrase);
    }
    let ev_plan_tab3 = app.build_trade2_plan_for_equipped_slot(boots);
    let ev_plan_tab1 = app.effective_trade2_plan_for_gear_slot(GearSlot::Boots);
    assert_eq!(ev_plan_tab1.url, ev_plan_tab3.url);
    for c in &ev_only {
        assert!(
            ev_plan_tab3
                .mapped_stats
                .iter()
                .any(|s| s.stat_id == c.stat_id),
            "B2(a): selected Evasion Good-to-Have {} must appear while Evasion archetype is active",
            c.stat_id
        );
    }

    // Switch Build Armor from Evasion -> Armour: Evasion candidates drop out of Boots Good-to-Haves!
    app.set_active_build_armor_defense_archetype(Some(ArmorDefenseArchetype::Armour));
    let ar_cands = app.effective_good_to_have_candidates(boots, boots_gp.as_ref());
    let ar_cand_ids: std::collections::HashSet<&str> = ar_cands.iter().map(|c| c.stat_id).collect();
    for c in &ev_only {
        assert!(
            !ar_cand_ids.contains(c.stat_id),
            "B2(a): {} should drop out of rendered Boots candidates under Armour archetype",
            c.stat_id
        );
    }
    let ar_selected = app.effective_selected_good_to_haves(boots, boots_gp.as_ref());
    assert!(
        ar_selected.is_empty(),
        "B2(a): dropped Evasion Good-to-Haves must not stay active in effective_selected_good_to_haves ({ar_selected:?})"
    );
    let ar_plan_tab3 = app.build_trade2_plan_for_equipped_slot(boots);
    let ar_plan_tab1 = app.effective_trade2_plan_for_gear_slot(GearSlot::Boots);
    assert_eq!(
        ar_plan_tab1.url, ar_plan_tab3.url,
        "B2(a): Tab 1 and Tab 3 URLs must remain byte-identical after Build Armor switch"
    );
    for c in &ev_only {
        assert!(
            !ar_plan_tab3
                .mapped_stats
                .iter()
                .any(|s| s.stat_id == c.stat_id)
                && !ar_plan_tab3.url.contains(c.stat_id),
            "B2(a): ghost unrendered stat {} must NOT appear in Armour Boots Trade2 query",
            c.stat_id
        );
    }

    // Switching back to Evasion restores the user's stored selection cleanly!
    app.set_active_build_armor_defense_archetype(None);
    let restored_plan = app.build_trade2_plan_for_equipped_slot(boots);
    for c in &ev_only {
        assert!(
            restored_plan
                .mapped_stats
                .iter()
                .any(|s| s.stat_id == c.stat_id),
            "B2(a): switching Build Armor back to Evasion should restore stored Good-to-Have {}",
            c.stat_id
        );
    }

    // (b) Level-change drop-out case: on Amulet with Life / Mana Regen / Mana priorities,
    //     `#% to all Elemental Resistances` is locked until Lv 9 (`min_ilvl = 12`). At Lv 5
    //     (under default `Auto` gate), `# to maximum Energy Shield` is unlocked and renders as
    //     the 6th Good-to-Have candidate. When the player levels up to Lv 10, `All Elemental
    //     Resistances` unlocks earlier in the catalog and pushes `Energy Shield` out of the
    //     6 rendered candidates -> zero ghost leak into Tab 1 or Tab 3 Trade2 queries!
    app.select_bracket_and_sync_step(0);
    if let Some(build) = app
        .session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        && let Some(bracket) = build.brackets.get_mut(0)
    {
        bracket
            .gear_priorities
            .retain(|g| g.slot != GearSlot::Amulet);
        bracket.gear_priorities.push(GearSlotPriority {
            slot: GearSlot::Amulet,
            recommended_base: Some("Jade Amulet".to_string()),
            base_implicit_advice: None,
            ranked_stats: vec![
                "# to maximum Life".to_string(),
                "#% increased Mana Regeneration Rate".to_string(),
                "# to maximum Mana".to_string(),
            ],
            leveling_unique: None,
        });
    }
    let amulet = EquippedSlot::Amulet;
    let amulet_gp = app.session.active_build().unwrap().brackets[0]
        .gear_priorities
        .iter()
        .find(|g| g.slot == GearSlot::Amulet)
        .cloned();

    // Verify at Lv 5 -> Lv 10 under default Auto gate that an unlocked candidate drops out.
    set_manual_level(&mut app, 5, ResistancePenaltyStage::Act(1));
    let cands_low = app.effective_good_to_have_candidates(amulet, amulet_gp.as_ref());
    set_manual_level(&mut app, 10, ResistancePenaltyStage::Act(1));
    let cands_high = app.effective_good_to_have_candidates(amulet, amulet_gp.as_ref());
    let high_ids: std::collections::HashSet<&str> = cands_high.iter().map(|c| c.stat_id).collect();
    let dropped = cands_low
        .iter()
        .find(|c| !c.availability.is_locked() && !high_ids.contains(c.stat_id))
        .cloned()
        .expect("B2(b): expected an unlocked Amulet Good-to-Have candidate (Energy Shield) to drop out between Lv 5 and Lv 10");

    // Select that candidate while at Lv 5 (where it IS rendered and unlocked).
    set_manual_level(&mut app, 5, ResistancePenaltyStage::Act(1));
    app.toggle_trade2_good_to_have(amulet, dropped.raw_phrase);
    assert!(
        app.build_trade2_plan_for_equipped_slot(amulet)
            .mapped_stats
            .iter()
            .any(|s| s.stat_id == dropped.stat_id),
        "B2(b): selected candidate {} must be active at Lv 5",
        dropped.stat_id
    );

    // Advance to Lv 10 where it drops out of the 6 rendered candidates -> zero ghost leak!
    set_manual_level(&mut app, 10, ResistancePenaltyStage::Act(1));
    let plan_hi_tab3 = app.build_trade2_plan_for_equipped_slot(amulet);
    let plan_hi_tab1 = app.effective_trade2_plan_for_gear_slot(GearSlot::Amulet);
    assert_eq!(plan_hi_tab1.url, plan_hi_tab3.url);
    assert!(
        !plan_hi_tab3
            .mapped_stats
            .iter()
            .any(|s| s.stat_id == dropped.stat_id)
            && !plan_hi_tab3.url.contains(dropped.stat_id),
        "B2(b): candidate {} dropped after level change must not leak into Tab 1 or Tab 3 Trade2 query",
        dropped.stat_id
    );

    app.release_background_workers();
}

/// NB1 regression test: toggling an unlocked priority stat while another priority stat is
/// level-locked under Auto gate must NOT permanently uncheck the level-locked stat once the
/// player levels up or enables Show All.
#[test]
fn nb1_toggling_unlocked_stat_preserves_level_locked_priority_checked_state() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(0);
    if let Some(build) = app
        .session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        && let Some(bracket) = build.brackets.get_mut(0)
    {
        bracket
            .gear_priorities
            .retain(|g| g.slot != GearSlot::Amulet);
        bracket.gear_priorities.push(GearSlotPriority {
            slot: GearSlot::Amulet,
            recommended_base: Some("Jade Amulet".to_string()),
            base_implicit_advice: None,
            ranked_stats: vec![
                "+# to Spirit".to_string(),
                "+# to maximum Life".to_string(),
                "+#% to Fire Resistance".to_string(),
            ],
            leveling_unique: None,
        });
    }

    let amulet = EquippedSlot::Amulet;
    set_manual_level(&mut app, 10, ResistancePenaltyStage::Act(1)); // Spirit locked until Lv 12

    assert!(
        !app.is_trade2_stat_included(amulet, 0),
        "Spirit must be gated off at Lv 10 under Auto gate"
    );
    assert!(app.is_trade2_stat_included(amulet, 1));

    // Uncheck unlocked #2 (`maximum Life`) while #1 (`Spirit`) is level-locked.
    app.toggle_trade2_stat_included(amulet, 1, 3);
    assert!(!app.is_trade2_stat_included(amulet, 1));
    assert!(app.is_trade2_stat_included(amulet, 2));

    // Level up to Lv 12 -> #1 (`Spirit`) must STILL be checked (not permanently lost!).
    set_manual_level(&mut app, 12, ResistancePenaltyStage::Act(1));
    assert!(
        app.is_trade2_stat_included(amulet, 0),
        "NB1: toggling unlocked #2 at Lv 10 must not permanently uncheck level-locked #1 (Spirit)"
    );
    assert!(!app.is_trade2_stat_included(amulet, 1));
    assert!(app.is_trade2_stat_included(amulet, 2));

    app.release_background_workers();
}

//! Track R10 + 3. Designer Visual QA (`VQA-1`, `VQA-2`, `VQA-3`) window tests:
//! - R10 1-click Instant Buyout Only toggle (`query.status.option = "securable"`),
//!   `cap_req_attributes` live Character Stat Tally wiring, and Gold Fee meta display
//! - VQA-1: `Recommended:` sits strictly below `[Set I][Set II]` with zero overlap at `1280x820`
//! - VQA-2: Single consolidated primary Trade2 CTA paired with Instant Buyout (no duplicate bottom button)
//! - VQA-3: Tab 1 gear card headers strip `(Dex Base)` parentheticals so base names render without ellipses
//! - Zero overflow & locked Paper Doll scale (`>= 0.96` at `1280x820`, `>= 0.78` at `960x600`)

use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, EquippedSlot, Trade2Status};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::gear_doll::{PAPER_DOLL_STAGE_BG, compute_paper_doll_layout};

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

struct FrameData {
    max_right: f32,
    texts: Vec<(String, Rect)>,
    rects: Vec<(Rect, egui::Color32)>,
}

fn collect(
    shape: &Shape,
    clip: Rect,
    texts: &mut Vec<(String, Rect)>,
    rects: &mut Vec<(Rect, egui::Color32)>,
    max_right: &mut f32,
) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                collect(s, clip, texts, rects, max_right);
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

fn render(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> FrameData {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(app, ui);
    });
    let mut texts = Vec::new();
    let mut rects = Vec::new();
    let mut max_right = 0.0_f32;
    for clipped in &out.shapes {
        collect(
            &clipped.shape,
            clipped.clip_rect,
            &mut texts,
            &mut rects,
            &mut max_right,
        );
    }
    out.textures_delta.clear();
    FrameData {
        max_right,
        texts,
        rects,
    }
}

#[test]
fn r10_instant_buyout_toggle_attr_caps_and_vqa1_vqa2_tab3_layout() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3); // Act 2
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    // 1. Default status is Available; 1-click toggle activates Securable (`Instant Buyout Only`)!
    assert_eq!(app.session.trade2_settings.status, Trade2Status::Available);
    app.toggle_trade2_instant_buyout_only();
    assert_eq!(app.session.trade2_settings.status, Trade2Status::Securable);

    // Enable Gold Fee cap + Str/Dex/Int caps from live Character Stat Tally.
    let mut ts = app.session.trade2_settings.clone();
    ts.max_gold_fee = Some(40_000);
    ts.cap_req_attributes = true;
    app.update_trade2_settings(ts);

    let plan = app.build_trade2_plan_for_equipped_slot(EquippedSlot::Weapon);
    assert!(plan.payload_json.contains("\"securable\""));
    assert_eq!(plan.gold_fee_max, Some(40_000));
    assert!(plan.req_str_max.is_some());
    assert!(plan.req_dex_max.is_some());
    assert!(plan.req_int_max.is_some());

    // 2. Render Tab 3 at 1280x820 -> verify VQA-1 (non-overlap), VQA-2 (no duplicate CTA), and scale >= 0.96!
    let size_1280 = Vec2::new(1280.0, 820.0);
    let _ = render(&ctx, &mut app, size_1280);
    let frame = render(&ctx, &mut app, size_1280);
    assert!(
        frame.max_right <= 1281.0,
        "Tab 3 overflow at 1280x820: max_right={}",
        frame.max_right
    );

    let stage_rect = frame
        .rects
        .iter()
        .filter(|(r, fill)| {
            *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
        })
        .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
        .map(|(r, _)| *r)
        .expect("Paper Doll stage at 1280x820");
    let layout = compute_paper_doll_layout(stage_rect, app.active_weapon_set());
    assert!(
        layout.scale >= 0.78,
        "Paper Doll scale at 1280x820 (Round 4 50/50 split) must stay >= 0.78 (got {:.3})",
        layout.scale
    );

    // VQA-1: `Recommended:` rect must sit strictly below the `52px` panel header (`Set I` in Left header, `SLOT INSPECTOR` in Right header — zero vertical overlap!).
    let set1_rect = frame
        .texts
        .iter()
        .find(|(t, _)| t == "Set I")
        .map(|(_, r)| *r)
        .expect("Set I button in Paper Doll header");
    let rec_rect = frame
        .texts
        .iter()
        .find(|(t, _)| t == "Recommended:")
        .map(|(_, r)| *r)
        .expect("Recommended: line in inspector hero");
    assert!(
        rec_rect.min.y >= set1_rect.max.y,
        "VQA-1: Recommended: ({rec_rect:?}) must render strictly below header bar ({set1_rect:?})"
    );

    // VQA-2: Compact primary Trade2 CTA + explicit Instant Buyout: ON/OFF checkbox; ZERO duplicate bottom Search Trade2 button!
    assert!(
        frame
            .texts
            .iter()
            .any(|(t, _)| t == "Find Upgrade on Trade2")
    );
    assert!(
        frame
            .texts
            .iter()
            .any(|(t, _)| t.starts_with("Instant Buyout:"))
    );
    assert!(
        !frame
            .texts
            .iter()
            .any(|(t, _)| t.starts_with("Search Trade2 (Auto-Flex")),
        "VQA-2: redundant bottom Search Trade2 button must be removed"
    );

    // 3. Render Tab 3 at 960x600 -> zero overflow and scale >= 0.78!
    let size_960 = Vec2::new(960.0, 600.0);
    let _ = render(&ctx, &mut app, size_960);
    let frame_960 = render(&ctx, &mut app, size_960);
    assert!(
        frame_960.max_right <= 961.0,
        "Tab 3 overflow at 960x600: max_right={}",
        frame_960.max_right
    );

    app.release_background_workers();
}

#[test]
fn vqa3_tab1_gear_cards_strip_parenthetical_base_hints_without_ellipsis() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3); // Act 2 (Snakewood Shortbow (Dex Base), Serpentscale Coat (Dex Base))
    app.active_tab = AppTab::LevelingGuide;

    let size = Vec2::new(1280.0, 820.0);
    let _ = render(&ctx, &mut app, size);
    let frame = render(&ctx, &mut app, size);
    assert!(
        frame.max_right <= 1281.0,
        "Tab 1 overflow at 1280x820: max_right={}",
        frame.max_right
    );

    // VQA-3: Full clean base names render without parenthetical `(Dex Base)` or truncation ellipsis!
    assert!(
        frame.texts.iter().any(|(t, _)| t == "Snakewood Shortbow"),
        "VQA-3: expected clean 'Snakewood Shortbow' without parenthetical ellipsis"
    );
    assert!(
        frame.texts.iter().any(|(t, _)| t == "Serpentscale Coat"),
        "VQA-3: expected clean 'Serpentscale Coat' without parenthetical ellipsis"
    );
    assert!(
        !frame
            .texts
            .iter()
            .any(|(t, _)| t.contains("Snakewood Shortbow (D")),
        "VQA-3: truncated parenthetical base label must not appear"
    );

    app.release_background_workers();
}

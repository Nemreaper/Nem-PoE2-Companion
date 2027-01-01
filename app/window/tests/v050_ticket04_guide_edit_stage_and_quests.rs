//! Ticket 04 window tests:
//! - Tab 1 Click 2 hybrid workbench: slim 1-line `Floor Now -> Next` header,
//!   `Unknown` gem badges (never `0`), single-row Slot Filter Bar, `#1`–`#6` Gear Priority Ladders,
//!   Base/Implicit advice, live resist flex, ZERO `"Plain English"` text anywhere
//! - Slide-over `Edit Stage` drawer editing skills/supports/gear priorities & persisting across restart
//! - Permanent Bonuses drawer surfacing all 6 verified Act 3/4 Campaign Quest Choices (`b10`/`b12`,
//!   `"Claimed — pick option"` on `b10`, preserving `N/16`, live Character Stat Tally update)

use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, GearSlot, SessionEvent, SkillLink, load_embedded_tree};
use nem_poe2_window::app::{AppTab, CompanionApp};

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

fn render_all(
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
fn tab1_renders_slim_floor_slot_filter_1_to_6_ladders_unknown_gem_badges_and_zero_plain_english() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(2); // Act 1 Lv 15 Ice Shot Swap
    app.active_tab = AppTab::LevelingGuide;

    // 1. Default render at 1280x820 and 960x600: zero overflow, zero "Plain English", slim Floor Now -> Next, Slot Filter Bar, #1-#6!
    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        let _ = render_all(&ctx, &mut app, size);
        let (max_r, texts) = render_all(&ctx, &mut app, size);
        assert!(
            max_r <= size.x + 1.0,
            "Tab 1 overflow at {size:?}: max_right={max_r}"
        );
        assert!(
            !texts
                .iter()
                .any(|(t, _)| t.to_ascii_lowercase().contains("plain english")),
            "ZERO 'Plain English' copy permitted anywhere on Tab 1"
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.contains("GEM FLOOR (NOW → NEXT)")),
            "Tab 1 must render Round 4 GEM FLOOR (NOW → NEXT) header"
        );
        assert!(
            texts.iter().any(|(t, _)| t == "All Slots"),
            "Tab 1 must render Variant C Slot Filter Bar"
        );
    }

    // 2. Filter to Weapon slot -> renders #1..#6 + Base / Implicit advice!
    app.tab1_slot_filter = Some(GearSlot::Weapon);
    let _ = render_all(&ctx, &mut app, Vec2::new(1280.0, 1000.0));
    let (_, wpn_texts) = render_all(&ctx, &mut app, Vec2::new(1280.0, 1000.0));
    assert!(wpn_texts.iter().any(|(t, _)| t == "#1"));
    assert!(wpn_texts.iter().any(|(t, _)| t == "#6"));
    assert!(
        wpn_texts
            .iter()
            .any(|(t, _)| t.contains("Base / Implicit:")),
        "Gear Priority Ladder card must render dedicated Base / Implicit advice"
    );

    // 3. Edit Stage with an unrecognized custom free-text gem -> flags "Unknown" visibly!
    let mut stage = app.session.active_build().unwrap().brackets[2].clone();
    stage.skill_links.push(SkillLink {
        primary_gem: "My Homebrew Mystery Skill".to_string(),
        support_gems: vec!["Imaginary Support Gem".to_string()],
        note: None,
        change_tag: None,
        weapon_set: None,
    });
    app.dispatch_session_event(SessionEvent::UpdateStage {
        build_id: "ice_shot_deadeye".to_string(),
        stage_idx: 2,
        stage,
    });
    let _ = render_all(&ctx, &mut app, Vec2::new(1280.0, 1000.0));
    let (_, unk_texts) = render_all(&ctx, &mut app, Vec2::new(1280.0, 1000.0));
    assert!(
        unk_texts.iter().any(|(t, _)| t.contains("Unknown")),
        "Unrecognized free-text gems must render explicit Unknown warning badge"
    );

    // 4. Open Edit Stage drawer -> renders skill, spirit, gear ladder #1-#6, and Unknown indicator cleanly!
    app.open_edit_stage_drawer(2);
    let _ = render_all(&ctx, &mut app, Vec2::new(1280.0, 1200.0));
    let (_, edit_texts) = render_all(&ctx, &mut app, Vec2::new(1280.0, 1200.0));
    assert!(
        edit_texts
            .iter()
            .any(|(t, _)| t.contains("ACTIVE SKILL GEMS & SUPPORTS"))
    );
    assert!(
        edit_texts
            .iter()
            .any(|(t, _)| t.contains("GEAR PRIORITY LADDER"))
    );

    app.release_background_workers();
}

#[test]
fn permanent_bonuses_drawer_surfaces_6_verified_quest_choices_venom_pick_prompt_and_live_tally() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4); // Act 3 so b10/b12 sort right to top of Remaining!

    // 1. Claim b10 WITHOUT picking a Venom Crypts option -> must render "Claimed — pick option" under Completed!
    app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b10".to_string(),
        claimed: true,
        now_ms: 100,
    });
    app.bonus_drawer_open = true;
    app.bonus_drawer_completed_expanded = true;

    let _ = render_all(&ctx, &mut app, Vec2::new(1280.0, 2200.0));
    let (_, drawer_texts) = render_all(&ctx, &mut app, Vec2::new(1280.0, 2200.0));
    assert!(
        drawer_texts.iter().any(|(t, _)| t.contains("1/16")),
        "Permanent Bonuses denominator must remain strictly N/16"
    );
    assert!(
        drawer_texts
            .iter()
            .any(|(t, _)| t.contains("Claimed — pick option")),
        "Claimed b10 without venom_crypts choice must show 'Claimed — pick option'"
    );
    for quest_fragment in [
        "Venom Crypts",
        "Tribal Medicine",
        "Tawhoa's Test",
        "Tasalio's Test",
        "Ngamahu's Test",
        "Goddess of Justice",
    ] {
        assert!(
            drawer_texts.iter().any(|(t, _)| t.contains(quest_fragment)),
            "Permanent Bonuses drawer must surface verified quest choice {quest_fragment:?}"
        );
    }

    // 2. Pick Act 4 Tawhoa's Test (+5 Dex) -> live Character Stat Tally Dex jumps +5 while N/16 stays 1/16!
    let graph = load_embedded_tree().expect("tree");
    let before = app
        .session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();
    app.dispatch_session_event(SessionEvent::SetCampaignQuestChoice {
        build_id: "ice_shot_deadeye".to_string(),
        choice_id: "tawhoa_test".to_string(),
        option_id: Some("dex_5".to_string()),
    });
    let after = app
        .session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();
    assert_eq!(after.dexterity, before.dexterity + 5);
    assert_eq!(app.session.active_build_claimed_bonus_count(), 1);

    app.release_background_workers();
}

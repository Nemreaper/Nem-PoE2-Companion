//! Window-level UI regression tests for full character-switch & build-switch
//! isolation across Left Command Rail, Tab 1 Leveling Guide, Tab 2 Passive Tree,
//! Tab 3 Gear & Trade, and Campaign Permanent Bonuses drawer.

use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{
    AppPaths, AttributeChoice, EquippedSlot, GearSlot, LogEvent, ManualStatOffset,
    ResistancePenaltyStage, SessionEvent, load_embedded_tree,
};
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

fn collect_texts(shape: &Shape, clip: Rect, texts: &mut Vec<String>) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                collect_texts(s, clip, texts);
            }
        }
        Shape::Text(t) => {
            let r = t.visual_bounding_rect().intersect(clip);
            if r.is_positive() {
                texts.push(t.galley.text().to_string());
            }
        }
        _ => {}
    }
}

fn render_all_texts(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> Vec<String> {
    let mut texts = Vec::new();
    for pass in 0..2 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            nem_poe2_window::tabs::render_full_shell(app, ui);
            nem_poe2_window::modals::render_campaign_bonuses_drawer(app, ui.ctx());
            nem_poe2_window::modals::render_offset_popover(app, ui.ctx());
            nem_poe2_window::modals::render_edit_stage_drawer(app, ui.ctx());
        });
        if pass == 1 {
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, clipped.clip_rect, &mut texts);
            }
        }
        output.textures_delta.clear();
    }
    texts
}

#[test]
fn build_switch_isolates_rail_act_penalty_bonuses_drawer_tree_and_transient_ui_state() {
    let temp = tempfile::TempDir::new().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let graph = load_embedded_tree().expect("embedded tree");
    let shadow_attr = graph.node_by_string_id("attributes28").unwrap().skill_id;

    // 1. Set up Lv 47 Deadeye in Act 3 (`G3_1` Sandswept Marsh, -20% penalty, 6 bonuses, 1 quest).
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHigh".to_string(),
        class_name: "Deadeye".to_string(),
        level: 47,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 44,
        zone_id: "G3_town".to_string(),
        seed: 1,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Ziggurat Encampment".to_string(),
    }));
    for bid in ["b1", "b2", "b3", "b5", "b8", "b9"] {
        app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
            build_id: "ice_shot_deadeye".to_string(),
            bonus_id: bid.to_string(),
            claimed: true,
            now_ms: 100,
        });
    }
    app.dispatch_session_event(SessionEvent::SetCampaignQuestChoice {
        build_id: "ice_shot_deadeye".to_string(),
        choice_id: "venom_crypts".to_string(),
        option_id: Some("mana_regen".to_string()),
    });
    app.dispatch_session_event(SessionEvent::SetManualStatOffset {
        build_id: "ice_shot_deadeye".to_string(),
        offset: ManualStatOffset {
            fire_res_offset: 15,
            ..Default::default()
        },
    });

    // Open transient UI state on Deadeye that must NEVER leak when switching builds!
    app.open_edit_stage_drawer(app.selected_bracket_idx);
    app.offset_popover_open = true;
    app.tab1_slot_filter = Some(GearSlot::Weapon);
    app.tree_search = "Acrobatics".to_string();
    app.tree_sync_count_input = "45".to_string();
    app.gear_paste_drawer_open = true;
    app.gear_paste_drawer_text = "Item Class: Bows".to_string();
    app.gear_paste_target_slot = Some(EquippedSlot::Weapon);
    app.batch_paste.enable(None, 5000);
    assert!(app.edit_stage_drawer_open);
    assert!(app.edit_stage_draft.is_some());
    assert!(app.batch_paste.is_enabled());

    // Render Deadeye with Bonuses drawer open -> must show Act 3, Penalty -20%, ACT 3 · CURRENT, 7/16 · Q 1/6.
    app.bonus_drawer_open = true;
    app.edit_stage_drawer_open = false;
    let deadeye_texts = render_all_texts(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        deadeye_texts.iter().any(|t| t.contains("Penalty: -20%")),
        "Deadeye in Act 3 must show Penalty: -20%, got: {deadeye_texts:?}"
    );
    assert!(
        deadeye_texts.iter().any(|t| t.contains("ACT 3 · CURRENT")),
        "Deadeye Campaign Bonuses drawer must highlight ACT 3 · CURRENT"
    );
    assert!(
        deadeye_texts
            .iter()
            .any(|t| t.contains("Bonuses 7/16 · Q 1/6")),
        "Deadeye must show Bonuses 7/16 · Q 1/6"
    );

    // Re-dirty transient fields right before switching.
    app.open_edit_stage_drawer(app.selected_bracket_idx);
    app.offset_popover_open = true;
    app.tab1_slot_filter = Some(GearSlot::Boots);
    app.tree_search = "Tailwind".to_string();
    app.tree_sync_count_input = "47".to_string();
    app.batch_paste.enable(None, 6000);

    // 2. Log out to Character Select, log into Lv 13 ShadowLow in Act 1, switch build!
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LoginScreenConnected));
    app.select_build_and_sync("eclipse_blade_assassin".to_string());

    // Verify ALL transient per-build UI state was scrubbed on build switch!
    assert!(!app.edit_stage_drawer_open);
    assert!(app.edit_stage_draft.is_none());
    assert!(!app.offset_popover_open);
    assert_eq!(app.tab1_slot_filter, None);
    assert!(app.tree_search.is_empty());
    assert!(app.tree_sync_count_input.is_empty());
    assert!(!app.gear_paste_drawer_open);
    assert!(app.gear_paste_drawer_text.is_empty());
    assert_eq!(app.gear_paste_target_slot, None);
    assert!(!app.batch_paste.is_enabled());
    assert!(app.build_switch_suggestion.is_none());

    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowLow".to_string(),
        class_name: "Shadow".to_string(),
        level: 13,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 15,
        zone_id: "G1_town".to_string(),
        seed: 1,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell Encampment".to_string(),
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "attributes28".to_string(),
        name: "Attribute".to_string(),
    }));
    app.dispatch_session_event(SessionEvent::SetSelectableAttributePick {
        build_id: "eclipse_blade_assassin".to_string(),
        skill_id: shadow_attr,
        choice: Some(AttributeChoice::Dex),
    });
    app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
        build_id: "eclipse_blade_assassin".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 200,
    });

    // Render Assassin Tab 1 + Bonuses drawer -> MUST show Act 1, Penalty: 0%, ACT 1 · CURRENT, Bonuses 1/16 · Q 0/6!
    app.active_tab = AppTab::LevelingGuide;
    app.bonus_drawer_open = true;
    let assn_texts = render_all_texts(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        assn_texts.iter().any(|t| t.contains("ShadowLow")),
        "Assassin rail must show ShadowLow"
    );
    assert!(
        assn_texts.iter().any(|t| t.contains("Penalty: 0%")),
        "Assassin in Act 1 must show Penalty: 0%, NOT Deadeye's -20%"
    );
    assert!(
        !assn_texts.iter().any(|t| t.contains("Penalty: -20%")),
        "Deadeye's -20% penalty must never appear on Act 1 Assassin"
    );
    assert!(
        assn_texts.iter().any(|t| t.contains("ACT 1 · CURRENT")),
        "Assassin Campaign Bonuses drawer must highlight ACT 1 · CURRENT"
    );
    assert!(
        !assn_texts.iter().any(|t| t.contains("ACT 3 · CURRENT")),
        "Deadeye's ACT 3 · CURRENT must not appear on Act 1 Assassin"
    );
    assert!(
        assn_texts
            .iter()
            .any(|t| t.contains("Bonuses 1/16 · Q 0/6")),
        "Assassin must show Bonuses 1/16 · Q 0/6"
    );

    // Render Assassin Tab 2 Passive Tree -> MUST show 1/18 pts (ONLY ShadowLow's 1 allocated passive)!
    app.bonus_drawer_open = false;
    app.active_tab = AppTab::PassiveTree;
    let tree_texts = render_all_texts(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        tree_texts.iter().any(|t| t.contains("1/18 pts")),
        "Assassin Passive Tree must show 1/18 pts, got: {tree_texts:?}"
    );
    assert!(
        !tree_texts.iter().any(|t| t == "Reset Manual"),
        "Assassin has zero manual overrides so Reset Manual must not appear"
    );

    // Verify OfflineManualOverride on Act dropdown also updates Bonuses drawer immediately!
    app.dispatch_session_event(SessionEvent::SetOfflineManualOverride {
        build_id: "eclipse_blade_assassin".to_string(),
        level: 20,
        stage: ResistancePenaltyStage::Act(2),
    });
    app.bonus_drawer_open = true;
    let override_texts = render_all_texts(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        override_texts.iter().any(|t| t.contains("Penalty: -10%")),
        "Offline Act 2 override must update Penalty to -10%"
    );
    assert!(
        override_texts.iter().any(|t| t.contains("ACT 2 · CURRENT")),
        "Offline Act 2 override must update Bonuses drawer to ACT 2 · CURRENT"
    );

    // 3. Switch back to Deadeye -> Deadeye's Act 3 / -20% / 7/16 · Q 1/6 returns with zero leak!
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.bonus_drawer_open = true;
    let deadeye_again = render_all_texts(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(deadeye_again.iter().any(|t| t.contains("RangerHigh")));
    assert!(deadeye_again.iter().any(|t| t.contains("Penalty: -20%")));
    assert!(deadeye_again.iter().any(|t| t.contains("ACT 3 · CURRENT")));
    assert!(
        deadeye_again
            .iter()
            .any(|t| t.contains("Bonuses 7/16 · Q 1/6"))
    );

    app.release_background_workers();
}

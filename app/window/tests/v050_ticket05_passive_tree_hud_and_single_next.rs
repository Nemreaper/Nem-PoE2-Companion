//! Ticket 05 window tests:
//! - Clean full-area Passive Tree canvas (v0.4.0 right rail & bottom step slider removed)
//! - Strictly ONE `NEXT` badge driven by `diff.primary_next_node`
//! - Selectable `+5 Attribute` pick/unpick (`S / D / I / ?`), hover-hint non-counting (`ADR-0006`),
//!   collapsible floating `+5 Attribute HUD`, collapsible `Stage Notables` overlay, and
//!   Left Command Rail `N unpicked +5` jump-to-node

use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, AttributeChoice, SessionEvent, load_embedded_tree};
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
fn tab2_clean_canvas_single_next_badge_and_collapsible_overlays() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3); // Act 2
    app.active_tab = AppTab::PassiveTree;

    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        app.tree_needs_fit = true;
        let _ = render_all(&ctx, &mut app, size);
        let (max_r, texts) = render_all(&ctx, &mut app, size);
        assert!(
            max_r <= size.x + 1.0,
            "Tab 2 overflow at {size:?}: max_right={max_r}"
        );

        // Old right-hand side panel and bottom sliding progression bar must be GONE!
        assert!(
            !texts.iter().any(|(t, _)| t.starts_with("CLICK NEXT (+")),
            "v0.4.0 right-hand Click Next side panel must be removed from Tab 2"
        );
        assert!(
            !texts.iter().any(|(t, _)| t == "< Prev" || t == "Next >"),
            "v0.4.0 bottom step slider must be removed from Tab 2"
        );

        // Strictly ONE `NEXT` badge on Tab 2!
        let next_count = texts.iter().filter(|(t, _)| t == "NEXT").count();
        assert_eq!(
            next_count, 1,
            "Tab 2 must display strictly ONE NEXT badge (found {next_count} at {size:?})"
        );

        // Collapsible +5 Attribute HUD renders when expanded, hides when collapsed.
        assert!(texts.iter().any(|(t, _)| t.contains("+5 ATTRIBUTES")));
    }

    // Fold +5 HUD and open Stage Notables -> verifies clean collapsible overlays!
    app.tree_attr_hud_expanded = false;
    app.tree_notables_hud_open = true;
    let _ = render_all(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    let (_, texts_folded) = render_all(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        !texts_folded
            .iter()
            .any(|(t, _)| t.contains("+5 ATTRIBUTES")),
        "Collapsed +5 HUD must fold cleanly out of upper-right canvas"
    );
    assert!(
        texts_folded.iter().any(|(t, _)| t == "STAGE NOTABLES"),
        "Expanded Stage Notables overlay must render cleanly"
    );

    app.release_background_workers();
}

#[test]
fn selectable_attribute_pick_unpick_hover_hint_non_counting_and_jump_target() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let graph = load_embedded_tree().expect("embedded tree");

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    let deadeye = app.session.active_build().unwrap().clone();
    // Pick a real selectable +5 Attribute node in Deadeye's Act 2 path!
    let attr_skill_id = deadeye.brackets[3]
        .passive_node_ids
        .iter()
        .copied()
        .find(|&sid| {
            graph
                .index_by_skill_id(sid)
                .is_some_and(|idx| graph.nodes[idx].is_attribute)
        })
        .expect("Deadeye Act 2 must include at least one selectable +5 Attribute node");
    let attr_node_idx = graph.index_by_skill_id(attr_skill_id).unwrap();

    // Attach a guide recommendation hint (Dex) — ADR-0006 forbids auto-counting it!
    app.session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap()
        .recommended_attribute_hints
        .insert(attr_skill_id, AttributeChoice::Dex);

    let baseline = app
        .session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();

    // Allocate the attribute node (without picking S/D/I) -> unpicked `?`, 0 counted!
    app.dispatch_session_event(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: attr_skill_id,
        taken: true,
    });
    let unpicked_tally = app
        .session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();
    assert_eq!(unpicked_tally.unpicked_attribute_nodes, 1);
    assert_eq!(
        unpicked_tally.dexterity, baseline.dexterity,
        "ADR-0006: guide hint must NEVER auto-count before player picks S/D/I"
    );

    // Clicking Left Rail `1 unpicked +5` pill from Tab 1 jumps to Tab 2 centered on this exact node!
    app.active_tab = AppTab::LevelingGuide;
    app.jump_to_first_unpicked_attribute_node();
    assert_eq!(app.active_tab, AppTab::PassiveTree);
    assert_eq!(app.tree_selected_node, Some(attr_node_idx));
    assert_eq!(app.pending_tree_focus_node, Some(attr_node_idx));

    let _ = render_all(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    let n = &graph.nodes[attr_node_idx];
    assert!(
        (app.tree_viewport.center[0] - n.x).abs() < 1.0
            && (app.tree_viewport.center[1] - n.y).abs() < 1.0,
        "Tab 2 camera must center directly on the first unpicked allocated attribute node"
    );

    // Pick Dex (+5) -> Dexterity increases by 5 and unpicked drops to 0!
    app.dispatch_session_event(SessionEvent::SetSelectableAttributePick {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: attr_skill_id,
        choice: Some(AttributeChoice::Dex),
    });
    let picked_tally = app
        .session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();
    assert_eq!(picked_tally.unpicked_attribute_nodes, 0);
    assert_eq!(picked_tally.dexterity, baseline.dexterity + 5);

    // Unpick (`?`) -> returns cleanly to baseline and 1 unpicked!
    app.dispatch_session_event(SessionEvent::SetSelectableAttributePick {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: attr_skill_id,
        choice: None,
    });
    let repicked_tally = app
        .session
        .active_character_stat_tally(Some(graph), None)
        .unwrap();
    assert_eq!(repicked_tally.unpicked_attribute_nodes, 1);
    assert_eq!(repicked_tally.dexterity, baseline.dexterity);

    app.release_background_workers();
}

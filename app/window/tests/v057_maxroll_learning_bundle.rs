//! Headless UI verification tests for `v0.5.7` Maxroll Learning Bundle:
//! - M1: Inline collapsible "Combos & Rotation" strip on Tab 1 Left Panel
//! - M2-M7: Right-docked `440px` "Guide Notes" slide-over drawer (triggers,
//!   mutual exclusion with Campaign Bonuses drawer, Escape/close dismiss,
//!   Skills & Mechanics, Gear & Act Progression with current Act highlight,
//!   collapsible FAQs accordion, Ascendancy, Passives, collapsible Overview &
//!   Pros/Cons, and validated `Open on Maxroll ↗` link)
//! - M9: Secondary "Author Filter ↗" chip in Tab 3 NeverSink footer

use std::sync::Mutex;
use std::time::Duration;

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, parse_maxroll_planner_json_with_warnings};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::modals::{
    render_campaign_bonuses_drawer, render_edit_stage_drawer, render_guide_notes_drawer,
};
use nem_poe2_window::tabs::render_full_shell;

static LAUNCHED_URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LAUNCH_TEST_GUARD: Mutex<()> = Mutex::new(());

fn capture_external_url(url: &str) -> Result<(), String> {
    LAUNCHED_URLS.lock().unwrap().push(url.to_string());
    Ok(())
}

fn take_launched_urls() -> Vec<String> {
    std::mem::take(&mut *LAUNCHED_URLS.lock().unwrap())
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let ctx = egui::Context::default();
    let paths = AppPaths {
        data_dir: temp.path().join("data"),
        poe2_user_dir: temp.path().join("poe2"),
        client_log_path: None,
    };
    let mut app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_secs(60), false);
    app.external_url_launcher = capture_external_url;
    (ctx, app)
}

fn collect_text_boxes(shape: &Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Text(ts) => {
            let rect = Rect::from_min_size(ts.pos, ts.galley.size());
            out.push((ts.galley.text().to_string(), rect));
        }
        Shape::Vec(list) => {
            for s in list {
                collect_text_boxes(s, out);
            }
        }
        _ => {}
    }
}

fn run_frame_with_input(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
) -> Vec<(String, Rect)> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let c = ui.ctx().clone();
        app.handle_tab_shortcuts(&c);
        render_full_shell(app, ui);
        render_campaign_bonuses_drawer(app, &c);
        render_guide_notes_drawer(app, &c);
        render_edit_stage_drawer(app, &c);
    });
    out.textures_delta.clear();
    let mut boxes = Vec::new();
    for clipped in &out.shapes {
        collect_text_boxes(&clipped.shape, &mut boxes);
    }
    boxes
}

fn click_at(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    pos: Pos2,
) -> Vec<(String, Rect)> {
    let _ = run_frame_with_input(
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
    let _ = run_frame_with_input(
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
    run_frame_with_input(ctx, app, size, vec![])
}

fn build_rich_maxroll_env(with_rotations: bool, with_filter: bool) -> serde_json::Value {
    let rotations = if with_rotations {
        serde_json::json!([
            {
                "name": "Clear",
                "groups": [
                    { "gems": [{ "id": "Metadata/Items/Gems/SkillGemLightningSpear" }], "text": "" },
                    { "gems": [{ "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" }], "text": "" }
                ]
            },
            {
                "name": "Single Target",
                "groups": [
                    { "gems": [{ "id": "Metadata/Items/Gems/SkillGemStormLance" }], "text": "Apply Shock" },
                    {
                        "gems": [
                            { "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" },
                            { "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" },
                            { "id": "Metadata/Items/Gems/SkillGemExplosiveSpear" }
                        ],
                        "text": ""
                    }
                ]
            }
        ])
    } else {
        serde_json::json!([])
    };

    let loot_links = if with_filter {
        serde_json::json!([
            { "name": "Leveling Filter", "link": "poe-item-filter/Qm23zWsZ" }
        ])
    } else {
        serde_json::json!([])
    };

    let mut skills_children = vec![serde_json::json!({
        "type": "paragraph",
        "children": [{ "type": "text", "text": "Keep Herald of Thunder active at all times." }]
    })];
    if with_rotations {
        skills_children.push(serde_json::json!({
            "type": "rotation-container",
            "children": [
                { "type": "rotation-title", "children": [{ "type": "text", "text": "Boss Opener" }] },
                {
                    "type": "rotation",
                    "data": {
                        "opener": [{ "entity": { "name": "Sniper's Mark" }, "hint": "Pre-cast" }],
                        "loop": [{ "entity": { "name": "Explosive Spear" } }]
                    }
                }
            ]
        }));
    }

    let data = serde_json::json!({
        "activeProfile": 0,
        "globalNotes": {
            "summary": {
                "root": {
                    "children": [
                        { "type": "paragraph", "children": [{ "type": "text", "text": "Fast hybrid spear league starter." }] }
                    ]
                }
            },
            "intro": {
                "root": {
                    "children": [
                        { "type": "paragraph", "children": [{ "type": "text", "text": "Throws lightning spears across the screen." }] },
                        {
                            "type": "pros-cons-container",
                            "children": [
                                {
                                    "type": "pros-cons-column",
                                    "prosConsType": "pros",
                                    "children": [
                                        { "type": "listitem", "children": [{ "type": "text", "text": "Blazing clear speed" }] }
                                    ]
                                },
                                {
                                    "type": "pros-cons-column",
                                    "prosConsType": "cons",
                                    "children": [
                                        { "type": "listitem", "children": [{ "type": "text", "text": "Needs accuracy rolls" }] }
                                    ]
                                }
                            ]
                        }
                    ]
                }
            }
        },
        "noteLists": {
            "faqs": [
                {
                    "title": "Why am I running out of Mana?",
                    "text": { "root": { "children": [{ "type": "paragraph", "children": [{ "type": "text", "text": "Socket Mana Leech or roll Mana on Kill on rings." }] }] } }
                },
                {
                    "title": "When should I swap to Crit?",
                    "text": { "root": { "children": [{ "type": "paragraph", "children": [{ "type": "text", "text": "Wait until Act 5 after allocating Critical Strike." }] }] } }
                }
            ]
        },
        "lootfilterLinks": loot_links,
        "items": {},
        "profiles": [{
            "name": "Campaign",
            "buildMetadata": { "minLevel": 16 },
            "widgetNotes": {
                "skills": {
                    "root": {
                        "children": skills_children
                    }
                },
                "skillPriority": {
                    "root": {
                        "children": [
                            { "type": "paragraph", "children": [{ "type": "text", "text": "Prioritize Lightning Spear gem levels first." }] }
                        ]
                    }
                },
                "equipment": {
                    "root": {
                        "children": [
                            { "type": "heading", "children": [{ "type": "text", "text": "Act 1" }] },
                            { "type": "checklist-item", "children": [{ "type": "text", "text": "Grab Movement Speed boots from Renly." }] },
                            { "type": "heading", "children": [{ "type": "text", "text": "Act 2" }] },
                            { "type": "checklist-item", "children": [{ "type": "text", "text": "Upgrade to a Winged Spear with flat lightning." }] }
                        ]
                    }
                },
                "ascendancy": {
                    "root": {
                        "children": [
                            { "type": "paragraph", "children": [{ "type": "text", "text": "Act 2: Predatory Instinct, then Critical Strike." }] }
                        ]
                    }
                },
                "passives": {
                    "root": {
                        "children": [
                            { "type": "paragraph", "children": [{ "type": "text", "text": "Anoint Stormcharged on your endgame amulet." }] }
                        ]
                    }
                }
            },
            "skillRotations": rotations,
            "passives": { "active": 0, "variants": [] },
            "skills": {
                "step": 0,
                "steps": [{
                    "name": "Act 2",
                    "buildMetadata": { "minLevel": 16 },
                    "skills": [{
                        "gems": [
                            { "id": "Metadata/Items/Gems/SkillGemLightningSpear" },
                            { "id": "Metadata/Items/Gems/SupportGemMartialTempo" }
                        ]
                    }]
                }]
            },
            "equipment": { "active": 0, "variants": [] }
        }]
    });

    serde_json::json!({
        "id": "v057_learning",
        "name": "Lightning Spear Amazon",
        "author": "Crouching_Tuna",
        "class": "Huntress1",
        "data": serde_json::to_string(&data).unwrap()
    })
}

#[test]
fn m1_combos_rotation_strip_hidden_when_empty_collapsed_by_default_and_expands_on_click() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    // 1. Build WITHOUT rotations -> strip must be hidden completely.
    let no_rot_env = build_rich_maxroll_env(false, false);
    let parsed_no_rot =
        parse_maxroll_planner_json_with_warnings(&no_rot_env.to_string(), None, None).unwrap();
    let (no_rot_id, _) = app
        .session
        .register_imported_build(parsed_no_rot.pack, false);
    app.select_build_and_sync(no_rot_id);
    app.active_tab = AppTab::LevelingGuide;

    let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let boxes_empty = run_frame_with_input(&ctx, &mut app, size, vec![]);
    assert!(
        !boxes_empty
            .iter()
            .any(|(t, _)| t.contains("COMBOS & ROTATION")),
        "M1: Combos & Rotation strip must be hidden when bracket has no rotation data"
    );

    // 2. Build WITH rotations -> expanded by default (`V060`), collapses on click and persists per build.
    let rot_env = build_rich_maxroll_env(true, false);
    let parsed_rot =
        parse_maxroll_planner_json_with_warnings(&rot_env.to_string(), None, None).unwrap();
    let (rot_id, _) = app.session.register_imported_build(parsed_rot.pack, false);
    app.select_build_and_sync(rot_id.clone());
    assert!(
        app.rotations_strip_expanded,
        "M1 (V060): Combos & Rotation strip must default to expanded when rotations exist"
    );

    let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let boxes_expanded = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let chip_rect = boxes_expanded
        .iter()
        .find(|(t, _)| t.contains("COMBOS & ROTATION"))
        .map(|(_, r)| *r)
        .expect("M1: expanded Combos & Rotation header must render when rotations exist");
    assert!(
        boxes_expanded
            .iter()
            .any(|(t, _)| t.contains("Storm Lance (Apply Shock) -> Explosive Spear x3")),
        "M1: expanded strip must immediately show Single Target chain with x3 and hint, got: {:?}",
        boxes_expanded.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
    assert!(
        boxes_expanded
            .iter()
            .any(|(t, _)| t.contains("Boss Opener (Opener)")),
        "M1: expanded strip must include Lexical rotation-container canonical Opener entry"
    );

    // Click to collapse inline and verify collapse persists in session.
    let boxes_collapsed = click_at(&ctx, &mut app, size, chip_rect.center());
    assert!(!app.rotations_strip_expanded);
    assert!(app.session.is_rotations_strip_collapsed(&rot_id));
    assert!(
        !boxes_collapsed
            .iter()
            .any(|(t, _)| t.contains("Storm Lance (Apply Shock)")),
        "M1: rotation details must stay hidden after user collapses strip"
    );

    // Click again to re-expand inline.
    let boxes_reexpanded = click_at(&ctx, &mut app, size, chip_rect.center());
    assert!(app.rotations_strip_expanded);
    assert!(!app.session.is_rotations_strip_collapsed(&rot_id));
    assert!(
        boxes_reexpanded
            .iter()
            .any(|(t, _)| t.contains("Storm Lance (Apply Shock) -> Explosive Spear x3"))
    );
}

#[test]
fn m2_to_m7_guide_notes_drawer_triggers_mutual_exclusion_escape_and_sections() {
    let _guard = LAUNCH_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    let env = build_rich_maxroll_env(true, true);
    let mut parsed = parse_maxroll_planner_json_with_warnings(
        &env.to_string(),
        Some("https://maxroll.gg/poe2/build-guides/lightning-spear-amazon"),
        None,
    )
    .unwrap();
    parsed.pack.author = "Crouching_Tuna".to_string();
    let (build_id, _) = app.session.register_imported_build(parsed.pack, false);
    app.select_build_and_sync(build_id);
    app.active_tab = AppTab::LevelingGuide;

    // Warm up layout.
    let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let tab1_boxes = run_frame_with_input(&ctx, &mut app, size, vec![]);

    // Mutual exclusion: open Bonuses drawer first, then click Tab 1 header "Guide" button.
    app.bonus_drawer_open = true;
    let guide_btn_rect = tab1_boxes
        .iter()
        .find(|(t, _)| t.trim() == "Guide")
        .map(|(_, r)| *r)
        .expect("Tab 1 header must render quiet Guide button when build has guide notes");

    // Directly test clicking "Guide" when Bonuses is closed, and verify mutual exclusion via open_guide_drawer.
    app.bonus_drawer_open = false;
    let drawer_boxes = click_at(&ctx, &mut app, size, guide_btn_rect.center());
    assert!(
        app.guide_drawer_open,
        "Clicking Guide button must open Guide Notes drawer"
    );
    assert!(!app.bonus_drawer_open);

    // Verify mutual exclusion directly.
    app.bonus_drawer_open = true;
    app.open_guide_drawer();
    assert!(app.guide_drawer_open);
    assert!(
        !app.bonus_drawer_open,
        "Opening Guide Notes drawer must close Campaign Permanent Bonuses drawer"
    );

    // Verify drawer header + M2-M7 sections.
    let all_texts: Vec<&str> = drawer_boxes.iter().map(|(t, _)| t.as_str()).collect();
    assert!(all_texts.iter().any(|t| t.contains("Guide Notes")));
    assert!(all_texts.iter().any(|t| t.contains("by Crouching_Tuna")));
    assert!(all_texts.iter().any(|t| t.contains("Open on Maxroll")));
    // M2 Skills & Mechanics + skillPriority + B2 rotation Opener/Loop.
    assert!(all_texts.iter().any(|t| t.contains("SKILLS & MECHANICS")));
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("Keep Herald of Thunder"))
    );
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("Opener: Sniper's Mark (Pre-cast)"))
    );
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("Skill Cutting Priority"))
    );
    // M3 Gear & Act Progression with active Act 2 highlight.
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("GEAR & ACT PROGRESSION"))
    );
    assert!(
        all_texts.iter().any(|t| t.contains("ACT 2 · CURRENT")),
        "M3: must highlight active Act 2 block in Gear & Act Progression"
    );
    // M4 FAQs accordion (collapsed by default).
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("FAQS & TROUBLESHOOTING"))
    );
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("Why am I running out of Mana?"))
    );
    assert!(
        !all_texts.iter().any(|t| t.contains("Socket Mana Leech")),
        "M4: FAQ answer must be collapsed until clicked"
    );

    // Click the FAQ question to expand it.
    let faq_rect = drawer_boxes
        .iter()
        .find(|(t, _)| t.contains("Why am I running out of Mana?"))
        .map(|(_, r)| *r)
        .unwrap();
    let faq_expanded_boxes = click_at(&ctx, &mut app, size, faq_rect.center());
    assert!(
        faq_expanded_boxes
            .iter()
            .any(|(t, _)| t.contains("Socket Mana Leech")),
        "M4: clicking FAQ row must expand its answer"
    );

    // Click "Open on Maxroll ↗" link -> validates and invokes launcher.
    let _ = take_launched_urls();
    let maxroll_link_rect = faq_expanded_boxes
        .iter()
        .find(|(t, _)| t.contains("Open on Maxroll"))
        .map(|(_, r)| *r)
        .expect("Open on Maxroll link must be visible for validated source_url");
    let _ = click_at(&ctx, &mut app, size, maxroll_link_rect.center());
    assert_eq!(
        take_launched_urls(),
        vec!["https://maxroll.gg/poe2/build-guides/lightning-spear-amazon".to_string()]
    );

    // Expand M7 Overview & Pros/Cons and check M5 Ascendancy + M6 Passives (tall viewport to inspect full scroll content).
    let tall = Vec2::new(1280.0, 2200.0);
    let tall_boxes = run_frame_with_input(&ctx, &mut app, tall, vec![]);
    assert!(
        tall_boxes
            .iter()
            .any(|(t, _)| t.contains("ASCENDANCY ORDER & RESPEC NOTES"))
    );
    assert!(
        tall_boxes
            .iter()
            .any(|(t, _)| t.contains("Predatory Instinct"))
    );
    assert!(
        tall_boxes
            .iter()
            .any(|(t, _)| t.contains("PASSIVE & ANOINT NOTES"))
    );
    assert!(
        tall_boxes
            .iter()
            .any(|(t, _)| t.contains("Anoint Stormcharged"))
    );
    assert!(
        tall_boxes
            .iter()
            .any(|(t, _)| t.contains("OVERVIEW & PROS/CONS"))
    );
    assert!(
        !tall_boxes
            .iter()
            .any(|(t, _)| t.contains("Blazing clear speed")),
        "M7: Overview & Pros/Cons must be collapsed by default"
    );
    let overview_rect = tall_boxes
        .iter()
        .find(|(t, _)| t.contains("OVERVIEW & PROS/CONS"))
        .map(|(_, r)| *r)
        .unwrap();
    let overview_expanded = click_at(&ctx, &mut app, tall, overview_rect.center());
    assert!(
        overview_expanded
            .iter()
            .any(|(t, _)| t.contains("Blazing clear speed"))
    );
    assert!(
        overview_expanded
            .iter()
            .any(|(t, _)| t.contains("Needs accuracy rolls"))
    );

    // Escape key dismisses the Guide Notes drawer.
    let _ = run_frame_with_input(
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
    );
    assert!(
        !app.guide_drawer_open,
        "Escape key must dismiss Guide Notes drawer"
    );

    // Clicking the Act N Tip footer at the bottom of Tab 1 re-opens the Guide Notes drawer.
    let refreshed_tab1 = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let tip_rect = refreshed_tab1
        .iter()
        .find(|(t, _)| t.contains("Act 2 Tip:"))
        .map(|(_, r)| *r)
        .expect("Act 2 Tip footer must be visible on Tab 1");
    let _ = click_at(&ctx, &mut app, size, tip_rect.center());
    assert!(
        app.guide_drawer_open,
        "Clicking Act N Tip footer must open Guide Notes drawer"
    );
}

#[test]
fn m9_author_filter_chip_visibility_and_validated_launch_in_tab3() {
    let _guard = LAUNCH_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    // 1. Build WITHOUT loot_filter_links -> chip hidden.
    let env_no_filter = build_rich_maxroll_env(false, false);
    let parsed_no_filter =
        parse_maxroll_planner_json_with_warnings(&env_no_filter.to_string(), None, None).unwrap();
    let (id1, _) = app
        .session
        .register_imported_build(parsed_no_filter.pack, false);
    app.select_build_and_sync(id1);
    app.active_tab = AppTab::GearAndTrade;

    let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let tab3_no_filter = run_frame_with_input(&ctx, &mut app, size, vec![]);
    assert!(
        !tab3_no_filter
            .iter()
            .any(|(t, _)| t.contains("Author Filter")),
        "M9: Author Filter chip must be hidden when loot_filter_links is empty"
    );

    // 2. Build with ONLY unsafe loot_filter_links -> chip still hidden.
    if let Some(b) = app.session.active_build_mut() {
        b.loot_filter_links = vec![
            "Bad: javascript:alert(1)".to_string(),
            "Insecure: http://www.pathofexile.com/item-filter/Qm23zWsZ".to_string(),
        ];
    }
    let tab3_unsafe = run_frame_with_input(&ctx, &mut app, size, vec![]);
    assert!(
        !tab3_unsafe.iter().any(|(t, _)| t.contains("Author Filter")),
        "M9: Author Filter chip must stay hidden when loot_filter_links contains only unsafe URLs"
    );

    // 3. Build WITH validated GGG loot filter link -> chip visible & opens validated URL on click.
    let env_with_filter = build_rich_maxroll_env(false, true);
    let parsed_with_filter =
        parse_maxroll_planner_json_with_warnings(&env_with_filter.to_string(), None, None).unwrap();
    let (id2, _) = app
        .session
        .register_imported_build(parsed_with_filter.pack, false);
    app.select_build_and_sync(id2);
    app.active_tab = AppTab::GearAndTrade;

    let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let tab3_with_filter = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let chip_rect = tab3_with_filter
        .iter()
        .find(|(t, _)| t.contains("Author Filter"))
        .map(|(_, r)| *r)
        .expect("M9: Author Filter chip must render when a validated GGG URL is present");

    let _ = take_launched_urls();
    let _ = click_at(&ctx, &mut app, size, chip_rect.center());
    assert_eq!(
        take_launched_urls(),
        vec!["https://www.pathofexile.com/item-filter/Qm23zWsZ".to_string()]
    );
}

#[test]
fn bl1_open_validated_external_url_handles_non_ascii_utf8_without_panicking() {
    for bad in [
        "abcdefgé",
        "éééééééé",
        "日本語フィルター",
        "https://www.pathofexile.com/item-filter/%2e%2e/logout",
        "https://www.pathofexile.com/logout",
        "javascript:alert(1)",
    ] {
        assert!(
            nem_poe2_window::updater::open_validated_external_url(bad).is_err(),
            "BL1/BL3: open_validated_external_url must reject {bad:?} without panicking"
        );
    }
}

#[test]
fn ad1_switching_builds_resets_guide_drawer_and_rotation_strip_state() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    let env_a = build_rich_maxroll_env(true, true);
    let parsed_a =
        parse_maxroll_planner_json_with_warnings(&env_a.to_string(), None, None).unwrap();
    let (id_a, _) = app.session.register_imported_build(parsed_a.pack, false);

    let mut env_b = build_rich_maxroll_env(true, false);
    env_b["id"] = serde_json::json!("v057_learning_b");
    env_b["name"] = serde_json::json!("Second Build");
    let parsed_b =
        parse_maxroll_planner_json_with_warnings(&env_b.to_string(), None, None).unwrap();
    let (id_b, _) = app.session.register_imported_build(parsed_b.pack, false);

    app.select_build_and_sync(id_a.clone());
    app.guide_drawer_open = true;
    app.guide_drawer_overview_expanded = true;
    app.guide_drawer_open_faqs.insert(0);
    app.guide_drawer_open_faqs.insert(1);
    app.rotations_strip_expanded = true;

    // Switching to fresh build B (which has rotations and no persisted collapse) -> expanded == true!
    app.select_build_and_sync(id_b.clone());

    assert!(
        !app.guide_drawer_open,
        "AD1: guide_drawer_open must reset on build switch"
    );
    assert!(
        !app.guide_drawer_overview_expanded,
        "AD1: guide_drawer_overview_expanded must reset on build switch"
    );
    assert!(
        app.guide_drawer_open_faqs.is_empty(),
        "AD1: guide_drawer_open_faqs must clear on build switch"
    );
    assert!(
        app.rotations_strip_expanded,
        "AD1 (V060 R2): fresh build B with rotations must default to rotations_strip_expanded == true"
    );

    // Explicitly collapse build B, switch away to A, then switch back to B -> stays collapsed (`false`)!
    app.toggle_rotations_strip_expanded();
    assert!(!app.rotations_strip_expanded);
    app.select_build_and_sync(id_a);
    assert!(app.rotations_strip_expanded);
    app.select_build_and_sync(id_b);
    assert!(
        !app.rotations_strip_expanded,
        "AD1 (V060 R2): explicitly collapsed build B must remain collapsed when switching back"
    );
}

#[test]
fn v058_ticket03_bundled_starters_rotations_guide_button_and_edit_stage_save() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 820.0);

    // 1. All 3 bundled starters render expanded COMBOS & ROTATION immediately on Tab 1.
    for starter_id in [
        "eclipse_blade_assassin",
        "ice_shot_deadeye",
        "minion_army_spirit_walker",
    ] {
        app.select_build_and_sync(starter_id.to_string());
        app.active_tab = AppTab::LevelingGuide;
        assert!(
            app.rotations_strip_expanded,
            "bundled starter {starter_id} must start with rotations strip expanded"
        );
        let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
        let boxes = run_frame_with_input(&ctx, &mut app, size, vec![]);
        assert!(
            boxes.iter().any(|(t, _)| t.contains("COMBOS & ROTATION")),
            "bundled starter {starter_id} must render COMBOS & ROTATION on Tab 1"
        );
    }

    // 2. Rotations-only build shows Guide Notes button (`build_has_guide_notes == true`) and non-blank drawer.
    let (blank_id, _) =
        app.session
            .create_blank_loadout("Rotations Only", "Ranger", Some("Deadeye"), None);
    app.select_build_and_sync(blank_id.clone());
    assert!(!nem_poe2_window::modals::build_has_guide_notes(
        app.session.active_build().unwrap(),
        &app.session.active_build().unwrap().brackets[0]
    ));

    // Open Edit Stage, populate rotations, click Save Stage -> immediately updates Tab 1 and Guide button!
    app.open_edit_stage_drawer(0);
    app.edit_stage_draft
        .as_mut()
        .unwrap()
        .stage_sections
        .insert(
            "rotations".to_string(),
            "Clear: Ice Shot -> Escape Shot\nBoss: Freezing Mark -> Snipe".to_string(),
        );
    let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let drawer_boxes = run_frame_with_input(&ctx, &mut app, size, vec![]);
    let save_rect = drawer_boxes
        .iter()
        .find(|(t, _)| t == "Save Stage")
        .map(|(_, r)| *r)
        .expect("Edit Stage must show Save Stage button");
    let after_save = click_at(&ctx, &mut app, size, save_rect.center());
    assert!(!app.edit_stage_drawer_open);
    let saved_build = app.session.active_build().unwrap();
    assert!(nem_poe2_window::modals::build_has_guide_notes(
        saved_build,
        &saved_build.brackets[0]
    ));
    assert!(app.rotations_strip_expanded);
    assert!(
        after_save
            .iter()
            .any(|(t, _)| t.contains("Ice Shot -> Escape Shot"))
    );
}

#[test]
fn ad2_tab1_header_guide_button_does_not_overlap_title_at_1024_and_1180() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let env = build_rich_maxroll_env(true, true);
    let parsed = parse_maxroll_planner_json_with_warnings(
        &env.to_string(),
        Some("https://maxroll.gg/poe2/build-guides/lightning-spear-amazon"),
        None,
    )
    .unwrap();
    let (build_id, _) = app.session.register_imported_build(parsed.pack, false);
    app.select_build_and_sync(build_id);
    app.active_tab = AppTab::LevelingGuide;

    for (w, h) in [(1024.0_f32, 768.0_f32), (1180.0_f32, 820.0_f32)] {
        let size = Vec2::new(w, h);
        let _ = run_frame_with_input(&ctx, &mut app, size, vec![]);
        let boxes = run_frame_with_input(&ctx, &mut app, size, vec![]);

        let edit_rect = boxes
            .iter()
            .find(|(t, _)| t.trim() == "Edit Stage")
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("AD2 ({w}x{h}): Tab 1 Edit Stage button must render"));
        let title_rect = boxes
            .iter()
            .find(|(t, r)| {
                (t.contains("SKILL & SPIRIT") || t.contains("SKILL &"))
                    && (r.center().y - edit_rect.center().y).abs() < 20.0
            })
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("AD2 ({w}x{h}): Tab 1 header title must render"));
        let guide_rect = boxes
            .iter()
            .find(|(t, r)| {
                t.trim() == "Guide" && (r.center().y - edit_rect.center().y).abs() < 20.0
            })
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("AD2 ({w}x{h}): Tab 1 Guide button must render"));

        assert!(
            title_rect.right() <= guide_rect.left(),
            "AD2 ({w}x{h}): header title ({title_rect:?}) must not overlap Guide button ({guide_rect:?})"
        );
        assert!(
            guide_rect.right() <= edit_rect.left(),
            "AD2 ({w}x{h}): Guide button ({guide_rect:?}) must not overlap Edit Stage button ({edit_rect:?})"
        );
    }
}

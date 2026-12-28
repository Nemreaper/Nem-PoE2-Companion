use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui::{self, Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use nem_poe2_core::{
    AppPaths, EquippedSlot, LogEvent, SessionEvent, count_bracket_gem_attributes,
    load_embedded_tree, ordered_cumulative_step_nodes, project_step_diff,
};
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::{AppTab, CompanionApp, parse_cli_args};
use nem_poe2_window::updater::validate_trade2_url;

static LAUNCHED_URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static SEAM_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn record_trade_url(url: &str) -> Result<(), String> {
    let valid = validate_trade2_url(url)?;
    LAUNCHED_URLS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .push(valid);
    Ok(())
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir.clone());
    let lan_cfg = LanConfig::loopback_for_tests("TestV025", poe2_dir);
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir),
        paths,
        lan_cfg,
        Duration::from_millis(20),
        false,
    );
    app.trade_url_launcher = record_trade_url;
    (ctx, app)
}

struct PaintedFrameMetrics {
    max_right: f32,
    max_right_desc: String,
    text_rects: Vec<(String, Rect)>,
    rect_shapes: Vec<(Rect, Color32, Color32, f32)>,
    circle_shapes: Vec<(Pos2, f32, Color32, f32)>,
}

fn collect_metrics(
    shape: &egui::Shape,
    out: &mut PaintedFrameMetrics,
    skip_canvas_clip: Option<f32>,
    clip_rect: Rect,
) {
    if let Some(limit_x) = skip_canvas_clip
        && clip_rect.max.x < limit_x
    {
        return;
    }
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                collect_metrics(child, out, skip_canvas_clip, clip_rect);
            }
        }
        egui::Shape::Noop => {}
        egui::Shape::Text(text_shape) => {
            let rect = shape.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > out.max_right {
                    out.max_right = rect.max.x;
                    out.max_right_desc =
                        format!("Text({:?}, rect={rect:?})", text_shape.galley.text());
                }
                let s = text_shape.galley.text();
                if !s.is_empty() {
                    out.text_rects.push((s.to_string(), rect));
                }
            }
        }
        egui::Shape::Rect(rect_shape) => {
            let rect = shape.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > out.max_right {
                    out.max_right = rect.max.x;
                    out.max_right_desc = format!("Rect(rect={rect:?})");
                }
                out.rect_shapes.push((
                    rect_shape.rect,
                    rect_shape.fill,
                    rect_shape.stroke.color,
                    rect_shape.stroke.width,
                ));
            }
        }
        egui::Shape::Circle(circle_shape) => {
            let rect = shape.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 {
                if rect.max.x > out.max_right {
                    out.max_right = rect.max.x;
                    out.max_right_desc = format!("Circle(rect={rect:?})");
                }
                out.circle_shapes.push((
                    circle_shape.center,
                    circle_shape.radius,
                    circle_shape.stroke.color,
                    circle_shape.stroke.width,
                ));
            }
        }
        other => {
            let rect = other.visual_bounding_rect();
            if rect.is_finite() && rect.width() > 0.0 && rect.max.x > out.max_right {
                out.max_right = rect.max.x;
                out.max_right_desc = format!("Shape(rect={rect:?})");
            }
        }
    }
}

fn render_frame_detailed(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
    skip_canvas_clip: Option<f32>,
) -> PaintedFrameMetrics {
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
    let mut metrics = PaintedFrameMetrics {
        max_right: 0.0,
        max_right_desc: String::new(),
        text_rects: Vec::new(),
        rect_shapes: Vec::new(),
        circle_shapes: Vec::new(),
    };
    for clipped in &output.shapes {
        collect_metrics(
            &clipped.shape,
            &mut metrics,
            skip_canvas_clip,
            clipped.clip_rect,
        );
    }
    output.textures_delta.clear();
    metrics
}

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
    skip_canvas_clip: Option<f32>,
) -> (f32, String, Vec<(String, Rect)>) {
    let metrics = render_frame_detailed(ctx, app, size, events, skip_canvas_clip);
    (
        metrics.max_right,
        metrics.max_right_desc,
        metrics.text_rects,
    )
}

fn click_button_at(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    pos: Pos2,
    button: PointerButton,
) {
    let _ = render_frame(
        ctx,
        app,
        size,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        None,
    );
    let _ = render_frame(
        ctx,
        app,
        size,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
        None,
    );
}

fn click_at(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2, pos: Pos2) {
    click_button_at(ctx, app, size, pos, PointerButton::Primary);
}

const REAL_RING_CLIPBOARD: &str = "Item Class: Rings\nRarity: Rare\nStorm Coil\nRuby Ring\n--------\nRequires: Level 22\n--------\nItem Level: 26\n--------\n+24% to Fire Resistance (implicit)\n+48 to maximum Life\n+22% to Cold Resistance\n+14 to Dexterity\n";

const REAL_BOOTS_CLIPBOARD: &str = "Item Class: Boots\nRarity: Rare\nGale Treads\nRawhide Boots\n--------\nEvasion Rating: 120\n--------\nRequires: Level 24\n--------\nItem Level: 27\n--------\n25% increased Movement Speed\n+58 to maximum Life\n+26% to Lightning Resistance\n+12 to Strength\n";

const REAL_BOW_CLIPBOARD: &str = "Item Class: Bows\nRarity: Rare\nViper Wing\nDualstring Bow\n--------\nPhysical Damage: 42-88 (augmented)\nAttacks per Second: 1.40\n--------\nRequires: Level 10\n--------\nItem Level: 12\n--------\n+15 to Dexterity\n";

const REAL_ARMOUR_CLIPBOARD: &str = "Item Class: Body Armours\nRarity: Unique\nEnfolding Dawn\nPilgrim Vestments\n--------\nEnergy Shield: 82\nSpirit: 100\n--------\nRequires: Level 1\n--------\n+100 to Spirit\n+12% to all Elemental Resistances\n";

#[test]
fn f1_passive_tree_selected_node_mark_path_sync_count_reset_manual_and_next_badge() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_tree_step_and_sync_bracket(2); // Lv 15-30
    app.active_tab = AppTab::PassiveTree;
    app.tree_needs_fit = true;

    // Seed one real Client.txt passive allocation so Reset Manual proves it restores Client.txt history.
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "NemDeadeye".to_string(),
        class_name: "Ranger".to_string(),
        level: 20,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::PassiveAllocatedByStringId {
        string_id: "projectiles15".to_string(),
        name: "Projectile Damage".to_string(),
    }));

    let graph = load_embedded_tree().expect("load tree");
    let deadeye = app.session.active_build().unwrap().clone();
    let eff0 = app.session.effective_allocated_passives("ice_shot_deadeye");
    assert_eq!(eff0.len(), 1);
    let diff = project_step_diff(graph, &deadeye, 2, &eff0);

    // Select a deep unallocated guide node so Selected Node Panel shows Mark Path Taken (+N).
    let deep = diff
        .ordered_new_nodes
        .iter()
        .find(|n| !n.is_live_allocated && n.order >= 6)
        .expect("deep unallocated guide node");
    app.tree_selected_node = Some(deep.node_idx);

    let size = Vec2::new(1280.0, 820.0);
    let _ = render_frame(&ctx, &mut app, size, vec![], None);
    let (_, _, texts) = render_frame(&ctx, &mut app, size, vec![], None);

    assert!(
        texts.iter().any(|(t, _)| t == "NEXT"),
        "expected NEXT frontier badge on Passive Tree canvas/rail"
    );
    let mark_path_rect = texts
        .iter()
        .find(|(t, _)| t.starts_with("Mark Path Taken (+"))
        .map(|(_, r)| *r)
        .expect("expected Mark Path Taken (+N) button in Selected Node Panel");

    // 1. Click Mark Path Taken (+N) -> marks entire connected path taken!
    click_at(&ctx, &mut app, size, mark_path_rect.center());
    let eff_after_path = app.session.effective_allocated_passives("ice_shot_deadeye");
    assert!(
        eff_after_path.contains(&deep.skill_id),
        "target node must be marked taken after clicking Mark Path Taken"
    );
    assert!(eff_after_path.len() > 1);

    // 2. Sync Count via Sync button on right rail -> aligns first 12 cumulative nodes!
    app.tree_sync_count_input = "12".to_string();
    let (_, _, texts) = render_frame(&ctx, &mut app, size, vec![], None);
    let sync_btn_rect = texts
        .iter()
        .find(|(t, _)| t == "Sync")
        .map(|(_, r)| *r)
        .expect("expected Sync button on Passive Tree rail");
    click_at(&ctx, &mut app, size, sync_btn_rect.center());

    let ordered = ordered_cumulative_step_nodes(graph, &deadeye, 2);
    let eff_synced = app.session.effective_allocated_passives("ice_shot_deadeye");
    for &sid in &ordered[..12] {
        assert!(eff_synced.contains(&sid));
    }

    // 3. Click Reset Manual -> clears manual overrides and restores the 1 real Client.txt passive!
    let (_, _, texts) = render_frame(&ctx, &mut app, size, vec![], None);
    let reset_btn_rect = texts
        .iter()
        .find(|(t, _)| t == "Reset Manual")
        .map(|(_, r)| *r)
        .expect("expected Reset Manual button on Passive Tree rail");
    click_at(&ctx, &mut app, size, reset_btn_rect.center());

    assert!(!app.session.has_manual_passive_overrides("ice_shot_deadeye"));
    assert_eq!(
        app.session.effective_allocated_passives("ice_shot_deadeye"),
        eff0
    );

    // 4. F2 + F4: Focus an unallocated frontier node inside the canvas, assert Cyan double-ring
    //    painted directly at its screen coordinates, verify real left-click updates
    //    `app.tree_selected_node`, and verify right-click on empty space clears `tree_context_menu_node`!
    let diff_now = project_step_diff(graph, &deadeye, 2, &eff0);
    let frontier = diff_now
        .next_frontier_nodes
        .first()
        .expect("frontier node must exist")
        .clone();
    let f_node = &graph.nodes[frontier.node_idx];
    app.tree_viewport
        .focus_world_point([f_node.x, f_node.y], 0.22);
    app.tree_needs_fit = false;
    app.tree_selected_node = None;
    app.tree_context_menu_node = None;

    let detailed = render_frame_detailed(&ctx, &mut app, size, vec![], None);
    // Locate the canvas rect (largest BG_VOID filled rectangle on Tab 2).
    let canvas_rect = detailed
        .rect_shapes
        .iter()
        .filter(|(r, fill, _, _)| {
            *fill == nem_poe2_window::theme::BG_VOID && r.width() > 400.0 && r.height() > 250.0
        })
        .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
        .map(|(r, _, _, _)| *r)
        .expect("passive tree canvas BG_VOID rect must be painted");

    let frontier_screen_pos = app
        .tree_viewport
        .world_to_screen([f_node.x, f_node.y], canvas_rect);
    let expected_outer_cyan = Color32::from_rgba_unmultiplied(0x00, 0xE5, 0xFF, 165);
    let has_inner_cyan_ring = detailed.circle_shapes.iter().any(|(c, _, color, width)| {
        c.distance(frontier_screen_pos) <= 2.0
            && *color == nem_poe2_window::theme::CYAN
            && (*width - 2.0).abs() < 0.2
    });
    let has_outer_cyan_ring = detailed.circle_shapes.iter().any(|(c, _, color, width)| {
        c.distance(frontier_screen_pos) <= 2.0
            && *color == expected_outer_cyan
            && (*width - 1.2).abs() < 0.2
    });
    assert!(
        has_inner_cyan_ring && has_outer_cyan_ring,
        "expected Cyan double-ring frontier highlight painted at frontier node screen_pos={frontier_screen_pos:?}"
    );

    // Real canvas left-click selects the clicked frontier node!
    assert_eq!(app.tree_selected_node, None);
    click_at(&ctx, &mut app, size, frontier_screen_pos);
    assert_eq!(
        app.tree_selected_node,
        Some(frontier.node_idx),
        "real canvas left-click must select the clicked passive node"
    );

    // F4: Right-click on the frontier node sets tree_context_menu_node; right-click on empty canvas clears it!
    click_button_at(
        &ctx,
        &mut app,
        size,
        frontier_screen_pos,
        PointerButton::Secondary,
    );
    assert_eq!(app.tree_context_menu_node, Some(frontier.node_idx));

    // Find a screen point inside canvas_rect that has zero nodes within hit-test radius.
    let hit_index = app.cached_hit_index.as_ref().expect("cached hit index");
    let max_world_radius = (26.0 / app.tree_viewport.zoom).clamp(70.0, 420.0);
    let mut empty_pos = None;
    for gx in 1..20 {
        for gy in 1..12 {
            let candidate = Pos2::new(
                canvas_rect.min.x + canvas_rect.width() * (gx as f32 / 20.0),
                canvas_rect.min.y + canvas_rect.height() * (gy as f32 / 12.0),
            );
            let world = app.tree_viewport.screen_to_world(candidate, canvas_rect);
            if hit_index.hit_test(graph, world, max_world_radius).is_none() {
                empty_pos = Some(candidate);
                break;
            }
        }
        if empty_pos.is_some() {
            break;
        }
    }
    let empty_pos = empty_pos.expect("must find empty point on passive tree canvas");
    click_button_at(&ctx, &mut app, size, empty_pos, PointerButton::Secondary);
    assert_eq!(
        app.tree_context_menu_node, None,
        "right-clicking empty canvas space must clear tree_context_menu_node"
    );

    app.release_background_workers();
}

#[test]
fn f2_paper_doll_slot_direct_paste_cross_slot_routing_batch_paste_and_trade2_cta() {
    let _guard = SEAM_LOCK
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

    // Verify CLI --tab gear / doll opens AppTab::GearAndTrade.
    let cli = parse_cli_args([
        "--tab",
        "gear",
        "--build",
        "ice_shot_deadeye",
        "--step",
        "2",
    ]);
    app.apply_startup_overrides(&cli);
    assert_eq!(app.active_tab, AppTab::GearAndTrade);
    assert_eq!(
        parse_cli_args(["--tab", "doll"]).initial_tab,
        Some(AppTab::GearAndTrade)
    );

    app.session.local_status.character_name = Some("NemDeadeye".to_string());
    app.session.local_status.level = 28;

    let size = Vec2::new(1280.0, 920.0);

    // 1. Slot-direct paste: select Ring2 and Event::Paste a single Ring -> equips directly into Ring2!
    app.selected_paper_doll_slot = EquippedSlot::Ring2;
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(REAL_RING_CLIPBOARD.to_string())],
        None,
    );
    let eq = app.session.active_equipped_gear().expect("ring equipped");
    assert!(
        eq.contains_key(&EquippedSlot::Ring2) && !eq.contains_key(&EquippedSlot::Ring1),
        "pasting a ring while Ring2 is selected must write directly to Ring2"
    );

    // 2. Cross-slot paste: select Weapon and Event::Paste Boots -> auto-routes to Boots & moves selection!
    app.selected_paper_doll_slot = EquippedSlot::Weapon;
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(REAL_BOOTS_CLIPBOARD.to_string())],
        None,
    );
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Boots);
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Boots].item_name,
        "Gale Treads"
    );

    // 3. Batch paste of 2 items -> equips both Weapon & BodyArmour and updates totals + UNCAPPED RES!
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(format!(
            "{REAL_BOW_CLIPBOARD}\n\n{REAL_ARMOUR_CLIPBOARD}"
        ))],
        None,
    );
    let eq = app.session.active_equipped_gear().unwrap();
    assert_eq!(eq.len(), 4);
    assert_eq!(eq[&EquippedSlot::Weapon].item_name, "Viper Wing");
    assert_eq!(eq[&EquippedSlot::BodyArmour].item_name, "Enfolding Dawn");

    // 4. Select Main Hand (Set I) and click prominent Brand-Orange "Find Upgrade on Trade2 — Main Hand (I)"!
    app.selected_paper_doll_slot = EquippedSlot::Weapon;
    let _ = render_frame(&ctx, &mut app, size, vec![], None);
    let (max_right, max_desc, texts) = render_frame(&ctx, &mut app, size, vec![], None);
    assert!(
        max_right <= 1280.0,
        "Tab 3 Paper-Doll overflowed 1280px: {max_right} ({max_desc})"
    );
    assert!(
        texts.iter().any(|(t, _)| t == "UNCAPPED RES"),
        "expected UNCAPPED RES warning pill when elemental res < 75%"
    );
    let cta_rect = texts
        .iter()
        .find(|(t, _)| t == "Find Upgrade on Trade2 — Main Hand (I)")
        .map(|(_, r)| *r)
        .expect("expected prominent Find Upgrade on Trade2 — Main Hand (I) CTA");
    click_at(&ctx, &mut app, size, cta_rect.center());

    let urls = LAUNCHED_URLS.get().unwrap().lock().unwrap().clone();
    assert_eq!(urls.len(), 1, "expected 1 Trade2 URL launch, got {urls:?}");
    assert!(urls[0].starts_with("https://www.pathofexile.com/trade2/search/poe2/"));
    assert!(urls[0].contains("weapon.bow"));

    app.release_background_workers();
}

#[test]
fn f4_tab1_gem_attribute_colors_and_str_dex_int_header_pill() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(2); // Lv 15-30
    app.active_tab = AppTab::LevelingGuide;

    let bracket = app.session.active_build().unwrap().brackets[2].clone();
    let expected = count_bracket_gem_attributes(&bracket);
    let expected_pill = format!(
        "STR {} · DEX {} · INT {}",
        expected.str_count, expected.dex_count, expected.int_count
    );

    let size = Vec2::new(1280.0, 1200.0);
    let _ = render_frame_detailed(&ctx, &mut app, size, vec![], None);
    let detailed = render_frame_detailed(&ctx, &mut app, size, vec![], None);
    assert!(
        detailed.max_right <= 1280.0,
        "Tab 1 F4 gem colors overflowed 1280px: {} ({})",
        detailed.max_right,
        detailed.max_right_desc
    );
    assert!(
        detailed
            .text_rects
            .iter()
            .any(|(t, _)| t.contains(&expected_pill)),
        "expected STR/DEX/INT header count pill '{expected_pill}' in Tab 1 texts"
    );

    // F2: Assert actual painted fill + stroke RGB colors on real Str (Red), Dex (Green),
    // and Int (Blue) gem badges in Tab 1 FullOutput shapes!
    let find_badge_colors = |gem_label: &str| -> (Color32, Color32) {
        let text_rect = detailed
            .text_rects
            .iter()
            .find(|(t, _)| t == gem_label)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("expected gem text '{gem_label}' on Tab 1"));
        detailed
            .rect_shapes
            .iter()
            .filter(|(r, _, stroke, sw)| {
                *sw > 0.0
                    && *stroke != Color32::TRANSPARENT
                    && r.contains_rect(text_rect.shrink(1.0))
                    && r.height() <= 30.0
                    && r.width() <= text_rect.width() + 36.0
            })
            .min_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
            .map(|(_, fill, stroke, _)| (*fill, *stroke))
            .unwrap_or_else(|| panic!("expected painted badge Rect enclosing '{gem_label}'"))
    };

    let (str_fill, str_stroke) = find_badge_colors("Elemental Armament I");
    assert!(
        str_stroke.r() > str_stroke.g() && str_stroke.r() > str_stroke.b(),
        "Str gem 'Elemental Armament I' must paint Red stroke (got {str_stroke:?})"
    );
    assert!(
        str_fill.r() > str_fill.g() && str_fill.r() > str_fill.b(),
        "Str gem 'Elemental Armament I' must paint Red tint fill (got {str_fill:?})"
    );

    let (dex_fill, dex_stroke) = find_badge_colors("Rapid Attacks I");
    assert!(
        dex_stroke.g() > dex_stroke.r() && dex_stroke.g() > dex_stroke.b(),
        "Dex gem 'Rapid Attacks I' must paint Green stroke (got {dex_stroke:?})"
    );
    assert!(
        dex_fill.g() > dex_fill.r() && dex_fill.g() > dex_fill.b(),
        "Dex gem 'Rapid Attacks I' must paint Green tint fill (got {dex_fill:?})"
    );

    let (int_fill, int_stroke) = find_badge_colors("Cold Attunement");
    assert_eq!(
        int_fill,
        nem_poe2_window::theme::BLUE_SOFT,
        "Int gem 'Cold Attunement' must paint exact Obsidian Forge Int blue fill"
    );
    assert_eq!(
        int_stroke,
        Color32::from_rgb(0x45, 0x86, 0xD6),
        "Int gem 'Cold Attunement' must paint exact Obsidian Forge Int blue stroke"
    );
    assert_ne!(int_fill, nem_poe2_window::theme::BG_OBSIDIAN);
    assert_ne!(int_stroke, nem_poe2_window::theme::BORDER);
    assert!(int_stroke.b() > int_stroke.r() && int_stroke.b() > int_stroke.g());

    assert_ne!((str_fill, str_stroke), (dex_fill, dex_stroke));
    assert_ne!((str_fill, str_stroke), (int_fill, int_stroke));
    assert_ne!((dex_fill, dex_stroke), (int_fill, int_stroke));

    app.release_background_workers();
}

#[test]
fn all_21_bundled_brackets_zero_overflow_at_960x600_and_1280x820_across_tabs_1_2_and_3() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let pack_ids = [
        "ice_shot_deadeye",
        "eclipse_blade_assassin",
        "minion_army_spirit_walker",
    ];
    let mut total_brackets = 0usize;

    for pack_id in pack_ids {
        app.select_build_and_sync(pack_id.to_string());
        app.session.local_status.character_name = Some("NemLayoutQA".to_string());
        app.session.local_status.level = 28;
        app.dispatch_session_event(SessionEvent::PasteEquippedGear {
            raw_text: format!(
                "{REAL_BOW_CLIPBOARD}\n\n{REAL_ARMOUR_CLIPBOARD}\n\n{REAL_BOOTS_CLIPBOARD}\n\n{REAL_RING_CLIPBOARD}"
            ),
            target_slot: None,
            now_ms: 5_000,
        });

        let bracket_count = app.session.active_build().unwrap().brackets.len();
        for b_idx in 0..bracket_count {
            app.select_bracket_and_sync_step(b_idx);

            for size in [Vec2::new(960.0, 600.0), Vec2::new(1280.0, 820.0)] {
                // Tab 1: Leveling Guide (with F4 gem colors & STR/DEX/INT pill + Open Gear Paper-Doll)
                app.active_tab = AppTab::LevelingGuide;
                let _ = render_frame(&ctx, &mut app, size, vec![], None);
                let (max_r, desc, _) = render_frame(&ctx, &mut app, size, vec![], None);
                assert!(
                    max_r <= size.x + 1.0,
                    "Tab 1 overflow on {pack_id}[{b_idx}] at {size:?}: max_right={max_r:.2} ({desc})"
                );

                // Tab 2: Passive Tree (right rail + top bar + bottom slider; skip zoomed canvas world clip)
                app.active_tab = AppTab::PassiveTree;
                app.tree_needs_fit = true;
                let _ = render_frame(&ctx, &mut app, size, vec![], Some(size.x * 0.85));
                let (max_r, desc, _) =
                    render_frame(&ctx, &mut app, size, vec![], Some(size.x * 0.85));
                assert!(
                    max_r <= size.x + 1.0,
                    "Tab 2 rail overflow on {pack_id}[{b_idx}] at {size:?}: max_right={max_r:.2} ({desc})"
                );

                // Tab 3: Gear & Trade Paper-Doll
                app.active_tab = AppTab::GearAndTrade;
                let _ = render_frame(&ctx, &mut app, size, vec![], None);
                let (max_r, desc, _) = render_frame(&ctx, &mut app, size, vec![], None);
                assert!(
                    max_r <= size.x + 1.0,
                    "Tab 3 Paper-Doll overflow on {pack_id}[{b_idx}] at {size:?}: max_right={max_r:.2} ({desc})"
                );
            }
            total_brackets += 1;
        }
    }

    assert_eq!(total_brackets, 28);
    app.release_background_workers();
}

use std::fs;
use std::time::Duration;

use eframe::egui::{self, Event, Pos2, RawInput, Rect, Vec2, pos2};
use nem_poe2_core::{
    AppPaths, EquippedSlot, GearSlot, GearSlotPriority, LogEvent, SessionEvent, WeaponSet,
    bundled_build_pack_by_id, parse_poe2_clipboard_items,
};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::gear_doll::{
    PAPER_DOLL_CANVAS_HEIGHT, PAPER_DOLL_CANVAS_WIDTH, PAPER_DOLL_STAGE_BG,
    compute_paper_doll_layout, mod_matches_any_priority,
};
use nem_poe2_window::paper_doll_icons::{
    PaperDollIconCache, PaperDollIconKey, decode_png_to_color_image, resolve_icon_from_item_class,
    resolve_icon_from_keywords, resolve_slot_icon_key, slot_icon_uv,
};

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
    app.active_tab = AppTab::GearAndTrade;
    (ctx, app)
}

struct FrameMetrics {
    max_right: f32,
    max_right_desc: String,
    text_rects: Vec<(String, Rect)>,
    rect_shapes: Vec<(Rect, egui::Color32)>,
}

fn collect_shapes(shape: &egui::Shape, out: &mut FrameMetrics) {
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                collect_shapes(child, out);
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
                out.rect_shapes.push((rect_shape.rect, rect_shape.fill));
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

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
) -> FrameMetrics {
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
    let mut metrics = FrameMetrics {
        max_right: 0.0,
        max_right_desc: String::new(),
        text_rects: Vec::new(),
        rect_shapes: Vec::new(),
    };
    for clipped in &output.shapes {
        collect_shapes(&clipped.shape, &mut metrics);
    }
    output.textures_delta.clear();
    metrics
}

#[test]
fn v033_all_64_embedded_icons_decode_to_non_empty_rgba_textures() {
    assert_eq!(PaperDollIconKey::ALL.len(), 32);
    let ctx = egui::Context::default();
    let mut cache = PaperDollIconCache::default();
    let mut decoded_count = 0usize;

    for key in PaperDollIconKey::ALL {
        for equipped in [true, false] {
            let bytes = key.png_bytes(equipped);
            assert!(
                bytes.len() > 100,
                "embedded PNG {} should be non-empty",
                key.asset_filename(equipped)
            );
            let img = decode_png_to_color_image(bytes).unwrap_or_else(|e| {
                panic!("failed decoding {}: {e}", key.asset_filename(equipped))
            });
            let dims = img.resolution();
            assert!(
                dims[0] > 0 && dims[1] > 0,
                "invalid image size for {}: {:?}",
                key.asset_filename(equipped),
                dims
            );
            let tex = cache
                .get_or_load(&ctx, key, equipped)
                .unwrap_or_else(|| panic!("failed uploading {}", key.asset_filename(equipped)));
            let sz = tex.resolution_vec2();
            assert!(sz.x > 0.0 && sz.y > 0.0);
            decoded_count += 1;
        }
    }
    assert_eq!(decoded_count, 64, "must decode all 64 embedded PNG icons");
}

#[test]
fn v033_dynamic_per_act_weapon_icon_swap_tier1_override_and_dual_wield_uv_flip() {
    let sw = bundled_build_pack_by_id("minion_army_spirit_walker").unwrap();
    let assassin = bundled_build_pack_by_id("eclipse_blade_assassin").unwrap();
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();

    // 1. Spirit Walker Tier 2 Act-change swap:
    //    Act 1 (Crossbow + Sceptre) -> Act 3 (Sceptre + Shield) -> Early Maps (Spear + Sceptre) -> Late (Mace + Sceptre).
    assert_eq!(
        resolve_slot_icon_key(EquippedSlot::Weapon, None, Some(&sw.brackets[0]), Some(&sw)),
        PaperDollIconKey::WeaponCrossbow
    );
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Offhand,
            None,
            Some(&sw.brackets[0]),
            Some(&sw)
        ),
        PaperDollIconKey::WeaponSceptre
    );
    assert_eq!(
        resolve_slot_icon_key(EquippedSlot::Weapon, None, Some(&sw.brackets[3]), Some(&sw)),
        PaperDollIconKey::WeaponSceptre
    );
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Offhand,
            None,
            Some(&sw.brackets[3]),
            Some(&sw)
        ),
        PaperDollIconKey::OffHandShield
    );
    assert_eq!(
        resolve_slot_icon_key(EquippedSlot::Weapon, None, Some(&sw.brackets[7]), Some(&sw)),
        PaperDollIconKey::WeaponSpear
    );
    assert_eq!(
        resolve_slot_icon_key(EquippedSlot::Weapon, None, Some(&sw.brackets[9]), Some(&sw)),
        PaperDollIconKey::WeaponMace
    );

    // 2. Deadeye Set I Bow vs Set II Bow-Set2 + Quiver (no horizontal flip on Quiver).
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Weapon,
            None,
            Some(&deadeye.brackets[3]),
            Some(&deadeye)
        ),
        PaperDollIconKey::WeaponBow
    );
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Weapon2,
            None,
            Some(&deadeye.brackets[3]),
            Some(&deadeye)
        ),
        PaperDollIconKey::WeaponBowSet2
    );
    let quiver_key = resolve_slot_icon_key(
        EquippedSlot::Offhand,
        None,
        Some(&deadeye.brackets[3]),
        Some(&deadeye),
    );
    assert_eq!(quiver_key, PaperDollIconKey::OffHandQuiver);
    assert_eq!(
        slot_icon_uv(EquippedSlot::Offhand, quiver_key),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        "OffHand Quiver must NOT horizontally flip"
    );

    // 3. Assassin Dual Daggers: both Main Hand and Off Hand resolve WeaponDagger, and Off Hand flips horizontally!
    let assn_mh = resolve_slot_icon_key(
        EquippedSlot::Weapon,
        None,
        Some(&assassin.brackets[2]),
        Some(&assassin),
    );
    let assn_oh = resolve_slot_icon_key(
        EquippedSlot::Offhand,
        None,
        Some(&assassin.brackets[2]),
        Some(&assassin),
    );
    assert_eq!(assn_mh, PaperDollIconKey::WeaponDagger);
    assert_eq!(assn_oh, PaperDollIconKey::WeaponDagger);
    assert_eq!(
        slot_icon_uv(EquippedSlot::Weapon, assn_mh),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
    );
    assert_eq!(
        slot_icon_uv(EquippedSlot::Offhand, assn_oh),
        Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0)),
        "Dual-wield Off Hand weapon MUST flip horizontally!"
    );

    // 4. Tier 1 Equipped Item Wins with strict Item Class precedence (e.g. Two Hand Maces -> Maul, NOT Mace).
    let maul_item = parse_poe2_clipboard_items(
        "Item Class: Two Hand Maces\nRarity: Rare\nDoom Crusher\nOak Greathammer\n--------\nRequires: Level 32\n",
    )
    .items
    .remove(0)
    .into_equipped(EquippedSlot::Weapon, 1);
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Weapon,
            Some(&maul_item),
            Some(&deadeye.brackets[3]),
            Some(&deadeye)
        ),
        PaperDollIconKey::WeaponMaul
    );

    let focus_item = parse_poe2_clipboard_items(
        "Item Class: Foci\nRarity: Rare\nAether Ward\nCrystal Focus\n--------\nRequires: Level 32\n",
    )
    .items
    .remove(0)
    .into_equipped(EquippedSlot::Offhand, 2);
    let focus_key = resolve_slot_icon_key(
        EquippedSlot::Offhand,
        Some(&focus_item),
        Some(&assassin.brackets[2]),
        Some(&assassin),
    );
    assert_eq!(focus_key, PaperDollIconKey::OffHandFocus);
    assert_eq!(
        slot_icon_uv(EquippedSlot::Offhand, focus_key),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
    );
}

#[test]
fn v033_headless_paper_doll_exact_symmetry_zero_in_slot_buttons_and_zero_overflow() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.session.local_status.character_name = Some("RangerSym".to_string());
    app.session.local_status.level = 38;
    app.select_bracket_and_sync_step(3);

    for size in [Vec2::new(1280.0, 820.0), Vec2::new(960.0, 600.0)] {
        let _ = render_frame(&ctx, &mut app, size, vec![]);
        let frame = render_frame(&ctx, &mut app, size, vec![]);

        // Strict zero horizontal overflow.
        assert!(
            frame.max_right <= size.x + 1.0,
            "overflow at {size:?}: max_right={:.2} ({})",
            frame.max_right,
            frame.max_right_desc
        );

        let stage_rect = frame
            .rect_shapes
            .iter()
            .filter(|(r, fill)| {
                *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
            })
            .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
            .map(|(r, _)| *r)
            .unwrap_or_else(|| panic!("stage rect missing at {size:?}"));

        let layout = compute_paper_doll_layout(stage_rect, WeaponSet::Set1);
        let c = layout.canvas_rect;
        if size.x >= 1280.0 {
            // Round 4 equal-height ~50/50 split yields scale >= 0.78 at 1280x820 and >= 1.0 at 1920x1080.
            assert!(
                layout.scale >= 0.78,
                "expected responsive >= 0.78 scale at 1280x820 (Round 4 50/50 split), got {}",
                layout.scale
            );
            assert!((c.width() - PAPER_DOLL_CANVAS_WIDTH * layout.scale).abs() < 0.5);
            assert!((c.height() - PAPER_DOLL_CANVAS_HEIGHT * layout.scale).abs() < 0.5);
        }

        // Verify exact mirror symmetry around center axis CX!
        let mh = layout.rect_of(EquippedSlot::Weapon).unwrap();
        let oh = layout.rect_of(EquippedSlot::Offhand).unwrap();
        let helm = layout.rect_of(EquippedSlot::Helmet).unwrap();
        let body = layout.rect_of(EquippedSlot::BodyArmour).unwrap();
        let lring = layout.rect_of(EquippedSlot::Ring1).unwrap();
        let rring = layout.rect_of(EquippedSlot::Ring2).unwrap();
        let gloves = layout.rect_of(EquippedSlot::Gloves).unwrap();
        let belt = layout.rect_of(EquippedSlot::Belt).unwrap();
        let boots = layout.rect_of(EquippedSlot::Boots).unwrap();
        let life = layout.rect_of(EquippedSlot::LifeFlask).unwrap();
        let mana = layout.rect_of(EquippedSlot::ManaFlask).unwrap();
        let c2 = layout.rect_of(EquippedSlot::Charm2).unwrap();

        let eps = 0.75_f32;
        assert!(((mh.min.x - c.min.x) - (c.max.x - oh.max.x)).abs() < eps);
        assert!(((gloves.min.x - c.min.x) - (c.max.x - boots.max.x)).abs() < eps);
        assert!(((life.min.x - c.min.x) - (c.max.x - mana.max.x)).abs() < eps);
        assert!(((body.min.x - lring.max.x) - (rring.min.x - body.max.x)).abs() < eps);
        assert!((helm.center().x - c.center().x).abs() < eps);
        assert!((body.center().x - c.center().x).abs() < eps);
        assert!((belt.center().x - c.center().x).abs() < eps);
        assert!((layout.charm_strip_rect.center().x - c.center().x).abs() < eps);
        assert!((c2.center().x - c.center().x).abs() < eps);

        // ZERO miniature Paste or Trade2 buttons inside any of the 15 slot tiles!
        for (slot, rect) in &layout.slot_rects {
            let texts_inside: Vec<&str> = frame
                .text_rects
                .iter()
                .filter(|(_, r)| rect.contains(r.center()))
                .map(|(t, _)| t.as_str())
                .collect();
            assert!(
                !texts_inside.iter().any(|t| *t == "Trade2" || *t == "Paste"),
                "slot {slot:?} must contain zero in-slot buttons at {size:?}, found {texts_inside:?}"
            );
        }
    }

    app.release_background_workers();
}

#[test]
fn v033_app_build_switch_immediately_refreshes_level_act_bracket_step_and_persists_across_restart()
{
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Build A: Deadeye at Lv 42, Act 3 (bracket 4, step 4).
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerAlpha".to_string(),
        class_name: "Deadeye".to_string(),
        level: 42,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 38,
        zone_id: "G3_1".to_string(),
        seed: 7,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Sandswept Marsh".to_string(),
    }));
    assert_eq!(app.session.local_status.level, 42);
    assert_eq!(app.selected_bracket_idx, 4);
    assert_eq!(app.selected_tree_step_idx, 4);

    // Build B: Assassin at Lv 12, Act 1 (bracket 0, step 0).
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    assert_eq!(app.session.local_status.level, 1);
    assert_eq!(app.selected_bracket_idx, 0);
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowBeta".to_string(),
        class_name: "Assassin".to_string(),
        level: 12,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 12,
        zone_id: "G1_1".to_string(),
        seed: 8,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Clearfell".to_string(),
    }));
    assert_eq!(app.session.local_status.level, 12);
    assert_eq!(app.selected_bracket_idx, 0);

    // Switch back to Deadeye -> MUST immediately restore Lv 42, Act 3, bracket 4, step 4 & telemetry text!
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    assert_eq!(app.session.local_status.level, 42);
    assert_eq!(app.selected_bracket_idx, 4);
    assert_eq!(app.selected_tree_step_idx, 4);

    let frame = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0), vec![]);
    assert!(
        frame.text_rects.iter().any(|(t, _)| t.contains("Act 3"))
            && frame.text_rects.iter().any(|(t, _)| t.contains("Lv 42")),
        "Left Command Rail must immediately display Act 3 and Lv 42 on switching back to Deadeye"
    );

    // Restart app -> Build A & Build B progress remain intact!
    app.flush_state_atomic().expect("flush");
    app.release_background_workers();

    let (_ctx2, mut app2) = build_isolated_app(&temp);
    assert_eq!(app2.session.active_build_id, "ice_shot_deadeye");
    assert_eq!(app2.session.local_status.level, 42);
    assert_eq!(app2.selected_bracket_idx, 4);

    app2.select_build_and_sync("eclipse_blade_assassin".to_string());
    assert_eq!(app2.session.local_status.level, 12);
    assert_eq!(app2.selected_bracket_idx, 0);
    app2.release_background_workers();
}

#[test]
fn f9a_saved_manual_bracket_and_tree_step_differing_from_level_default_survives_build_switch() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    // Deadeye is Lv 10 (level-default Act 1 bracket 1), but user manually selects Act 4 (bracket 4, step 4).
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerManual".to_string(),
        class_name: "Deadeye".to_string(),
        level: 10,
    }));
    app.select_bracket_and_sync_step(4);
    assert_eq!(app.selected_bracket_idx, 4);
    assert_eq!(app.selected_tree_step_idx, 4);

    // Switch to Assassin (Lv 12, Act 1 bracket 0, step 0).
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "ShadowManual".to_string(),
        class_name: "Assassin".to_string(),
        level: 12,
    }));
    assert_eq!(app.selected_bracket_idx, 0);
    assert_eq!(app.selected_tree_step_idx, 0);

    // Switch back to Deadeye -> MUST restore manual bracket 4 & step 4, NOT snap back to Lv 10 default bracket 1!
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    assert_eq!(app.session.local_status.level, 10);
    assert_eq!(
        app.selected_bracket_idx, 4,
        "F9a: manual active_bracket_id must survive A -> B -> A switch"
    );
    assert_eq!(
        app.selected_tree_step_idx, 4,
        "F9a: manual selected_tree_step_idx must survive A -> B -> A switch"
    );

    // Persists across restart as well.
    app.flush_state_atomic().expect("flush");
    app.release_background_workers();

    let (_ctx2, mut app2) = build_isolated_app(&temp);
    assert_eq!(app2.session.active_build_id, "ice_shot_deadeye");
    assert_eq!(app2.selected_bracket_idx, 4);
    assert_eq!(app2.selected_tree_step_idx, 4);
    app2.release_background_workers();
}

#[test]
fn f9b_item_class_takes_strict_precedence_over_misleading_base_keywords_and_f7_talismans() {
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();

    // F9b: Two Hand Maces with misleading base keywords ("Iron Sword" / "Oak Hammer") MUST resolve to WeaponMaul!
    let misleading_maul = parse_poe2_clipboard_items(
        "Item Class: Two Hand Maces\nRarity: Rare\nIron Crusher\nOak Sword Hammer\n--------\nRequires: Level 32\n",
    )
    .items
    .remove(0)
    .into_equipped(EquippedSlot::Weapon, 1);
    let key_maul = resolve_slot_icon_key(
        EquippedSlot::Weapon,
        Some(&misleading_maul),
        Some(&deadeye.brackets[3]),
        Some(&deadeye),
    );
    assert_eq!(key_maul, PaperDollIconKey::WeaponMaul);
    assert_eq!(key_maul.asset_filename(true), "Weapon-Maul.png");

    // One Hand Swords with misleading "Longbow" keyword in base MUST resolve to WeaponSword!
    let misleading_sword = parse_poe2_clipboard_items(
        "Item Class: One Hand Swords\nRarity: Rare\nBowbreaker\nWar Longbow Blade\n--------\nRequires: Level 30\n",
    )
    .items
    .remove(0)
    .into_equipped(EquippedSlot::Weapon, 2);
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Weapon,
            Some(&misleading_sword),
            Some(&deadeye.brackets[3]),
            Some(&deadeye),
        ),
        PaperDollIconKey::WeaponSword
    );

    // F7: Talismans / Talisman map cleanly to WeaponClaw (zero unexpected fallback).
    assert_eq!(
        resolve_icon_from_item_class("Talismans", "Oak Talisman", false),
        Some(PaperDollIconKey::WeaponClaw)
    );
    assert_eq!(
        resolve_icon_from_item_class("Talisman", "Feral Talisman", false),
        Some(PaperDollIconKey::WeaponClaw)
    );
    assert_eq!(
        resolve_icon_from_keywords("Feral Oak Talisman", false),
        Some(PaperDollIconKey::WeaponClaw)
    );
    let talisman_item = parse_poe2_clipboard_items(
        "Item Class: Talismans\nRarity: Rare\nBeast Fang\nFeral Talisman\n--------\nRequires: Level 24\n",
    )
    .items
    .remove(0)
    .into_equipped(EquippedSlot::Weapon, 3);
    assert_eq!(
        resolve_slot_icon_key(
            EquippedSlot::Weapon,
            Some(&talisman_item),
            Some(&deadeye.brackets[3]),
            Some(&deadeye),
        ),
        PaperDollIconKey::WeaponClaw
    );
}

#[test]
fn f9c_rendered_dual_wield_offhand_mesh_has_mirrored_uv_in_actual_egui_paint_output() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.select_bracket_and_sync_step(2);
    let _ = app.paste_equipped_gear_from_text(
        "Item Class: Daggers\nRarity: Rare\nNight Fang\nMail Breaker\n--------\nRequires: Level 34\n\nItem Class: Daggers\nRarity: Rare\nEclipse Kris\nPhantom Kris\n--------\nRequires: Level 34\n"
            .to_string(),
        None,
    );

    let size = Vec2::new(1280.0, 820.0);
    // Warm up frame so textures upload, then inspect actual painted Mesh shapes!
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_full_shell(&mut app, ui);
        },
    );

    fn collect_meshes<'a>(
        shape: &'a egui::Shape,
        out_meshes: &mut Vec<(Rect, &'a egui::Mesh)>,
        out_rects: &mut Vec<(Rect, egui::Color32)>,
    ) {
        match shape {
            egui::Shape::Vec(children) => {
                for c in children {
                    collect_meshes(c, out_meshes, out_rects);
                }
            }
            egui::Shape::Mesh(mesh) => {
                let r = shape.visual_bounding_rect();
                if r.is_finite() && r.width() > 0.0 && mesh.texture_id != egui::TextureId::default()
                {
                    out_meshes.push((r, mesh.as_ref()));
                }
            }
            egui::Shape::Rect(rs) => {
                out_rects.push((rs.rect, rs.fill));
            }
            _ => {}
        }
    }

    let mut meshes = Vec::new();
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        collect_meshes(&clipped.shape, &mut meshes, &mut rects);
    }

    let stage_rect = rects
        .iter()
        .filter(|(r, fill)| {
            *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
        })
        .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
        .map(|(r, _)| *r)
        .expect("stage rect");
    let layout = compute_paper_doll_layout(stage_rect, WeaponSet::Set1);
    let mh_rect = layout.rect_of(EquippedSlot::Weapon).unwrap();
    let oh_rect = layout.rect_of(EquippedSlot::Offhand).unwrap();

    // Check actual vertex UV direction on Main Hand mesh (u: 0.0 -> 1.0) vs Off Hand mesh (u: 1.0 -> 0.0)!
    let mh_mesh = meshes
        .iter()
        .find(|(r, _)| mh_rect.contains(r.center()))
        .map(|(_, m)| *m)
        .expect("expected painted textured icon mesh inside Main Hand slot");
    let mh_left_u = mh_mesh
        .vertices
        .iter()
        .min_by(|a, b| a.pos.x.total_cmp(&b.pos.x))
        .unwrap()
        .uv
        .x;
    let mh_right_u = mh_mesh
        .vertices
        .iter()
        .max_by(|a, b| a.pos.x.total_cmp(&b.pos.x))
        .unwrap()
        .uv
        .x;
    assert!(
        mh_left_u < 0.01 && mh_right_u > 0.99,
        "Main Hand icon mesh must be unmirrored (u: 0.0 -> 1.0), got {mh_left_u} -> {mh_right_u}"
    );

    let oh_mesh = meshes
        .iter()
        .find(|(r, _)| oh_rect.contains(r.center()))
        .map(|(_, m)| *m)
        .expect("expected painted textured icon mesh inside Off Hand slot");
    let oh_left_u = oh_mesh
        .vertices
        .iter()
        .min_by(|a, b| a.pos.x.total_cmp(&b.pos.x))
        .unwrap()
        .uv
        .x;
    let oh_right_u = oh_mesh
        .vertices
        .iter()
        .max_by(|a, b| a.pos.x.total_cmp(&b.pos.x))
        .unwrap()
        .uv
        .x;
    assert!(
        oh_left_u > 0.99 && oh_right_u < 0.01,
        "F9c: Dual-wield Off Hand icon mesh MUST have horizontally mirrored UV (u: 1.0 -> 0.0), got {oh_left_u} -> {oh_right_u}"
    );

    app.release_background_workers();
}

#[test]
fn f6_element_specific_priority_checkmarks_and_f8_long_item_name_zero_overflow_at_960x600() {
    // F6: Element-specific damage and resistance matching.
    let cold_weapon_prio = GearSlotPriority {
        slot: GearSlot::Weapon,
        recommended_base: Some("Dualstring Bow".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "Adds # to # Cold Damage (local)".to_string(),
            "#% to Cold Resistance".to_string(),
        ],
        leveling_unique: None,
    };
    assert!(mod_matches_any_priority(
        "Adds 24 to 48 Cold Damage",
        Some(&cold_weapon_prio)
    ));
    assert!(
        !mod_matches_any_priority("Adds 24 to 48 Fire Damage", Some(&cold_weapon_prio)),
        "F6: Cold Damage priority must NOT match Fire Damage"
    );
    assert!(
        !mod_matches_any_priority("Adds 24 to 48 Lightning Damage", Some(&cold_weapon_prio)),
        "F6: Cold Damage priority must NOT match Lightning Damage"
    );
    assert!(mod_matches_any_priority(
        "+28% to Cold Resistance",
        Some(&cold_weapon_prio)
    ));
    assert!(mod_matches_any_priority(
        "+12% to all Elemental Resistances",
        Some(&cold_weapon_prio)
    ));
    assert!(
        !mod_matches_any_priority("+28% to Fire Resistance", Some(&cold_weapon_prio)),
        "F6: Cold Resistance priority must NOT match Fire Resistance"
    );
    assert!(
        !mod_matches_any_priority("+28% to Chaos Resistance", Some(&cold_weapon_prio)),
        "F6: Cold Resistance priority must NOT match Chaos Resistance"
    );

    // F8: >34-char item name truncates cleanly with zero horizontal overflow at 960x600 and 1280x820.
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    let long_name = "Apocalypse Doombreaker of the Shattered Horizon";
    assert!(long_name.chars().count() > 34);
    let _ = app.paste_equipped_gear_from_text(
        format!(
            "Item Class: Bows\nRarity: Rare\n{long_name}\nDualstring Bow of Eternal Frost\n--------\nRequires: Level 36\n--------\nItem Level: 40\n--------\nAdds 24 to 48 Cold Damage\n"
        ),
        None,
    );
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    for size in [Vec2::new(960.0, 600.0), Vec2::new(1280.0, 820.0)] {
        let _ = render_frame(&ctx, &mut app, size, vec![]);
        let frame = render_frame(&ctx, &mut app, size, vec![]);
        assert!(
            frame.max_right <= size.x + 1.0,
            "F8: >34-char item name overflowed {size:?}: max_right={:.2} ({})",
            frame.max_right,
            frame.max_right_desc
        );
        assert!(
            frame.text_rects.iter().any(|(t, _)| {
                t.starts_with("Apocalypse Doom") && t.ends_with('…') && t.chars().count() <= 34
            }),
            "F8: expected ellipsis-truncated item name (<=34 chars) at {size:?}"
        );
    }

    app.release_background_workers();
}

//! Headless UI & controller verification tests for `Nem-PoE2-Companion` `v0.5.6` —
//! Per-Build Armor Defense Archetype Filter:
//! 1. Tab 3 `Build Armor:` override (including `Any`) and `Reset` back to class default (`Auto`).
//! 2. `Defense: <short_label>` chip rendered in Tab 3 Query-Parameter Chip Bar on core armour
//!    slots (`Helmet`, `BodyArmour`, `Gloves`, `Boots`) and hidden on Offhand/Weapon/Jewelry or `Any`.
//! 3. Tab 1 (`launch_trade2_slot_search`) and Tab 3 (`build_trade2_plan_for_equipped_slot`)
//!    produce identical `equipment_filters` payloads for the active build.
//! 4. New Blank Build Loadout modal renders `Armor Defense:` ComboBox tracking `Base Class:`
//!    smart default until overridden and persists the chosen override on creation.
//! 5. Zero horizontal overflow and preserved `VQA-1`/`VQA-2` invariants across
//!    `960x600`, `1280x820`, and `1920x1080`.

use std::sync::Mutex;
use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{AppPaths, ArmorDefenseArchetype, EquippedSlot, GearSlot};
use nem_poe2_window::app::{AppTab, CompanionApp, LoadoutActionModal};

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
}

fn collect(shape: &Shape, clip: Rect, texts: &mut Vec<(String, Rect)>, max_right: &mut f32) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                collect(s, clip, texts, max_right);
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

fn render(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> FrameData {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(app, ui);
        nem_poe2_window::modals::render_loadout_action_modal(app, ui.ctx());
    });
    let mut texts = Vec::new();
    let mut max_right = 0.0_f32;
    for clipped in &out.shapes {
        collect(
            &clipped.shape,
            clipped.clip_rect,
            &mut texts,
            &mut max_right,
        );
    }
    out.textures_delta.clear();
    FrameData { max_right, texts }
}

#[test]
fn tab3_defense_chip_build_armor_override_reset_and_slot_scoping() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Assassin defaults to Evasion + Energy Shield (`EV + ES`).
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Helmet;

    let size = Vec2::new(1280.0, 820.0);
    let _ = render(&ctx, &mut app, size);
    let frame = render(&ctx, &mut app, size);

    assert!(
        frame.texts.iter().any(|(t, _)| t == "Defense:"),
        "Helmet must render Defense: chip when archetype is EV + ES"
    );
    assert!(
        frame.texts.iter().any(|(t, _)| t == "EV + ES"),
        "Helmet Defense: chip must display EV + ES"
    );
    assert!(
        frame.texts.iter().any(|(t, _)| t == "Build Armor:"),
        "Tab 3 must render Build Armor: selector row"
    );
    assert!(
        frame.texts.iter().any(|(t, _)| t == "Auto"),
        "Unset override must show Auto badge"
    );
    assert!(
        !frame.texts.iter().any(|(t, _)| t == "Reset"),
        "Unset override must not show Reset button"
    );

    // Override to Armour + Evasion -> Reset button appears, Defense chip updates to AR + EV.
    app.set_active_build_armor_defense_archetype(Some(ArmorDefenseArchetype::ArmourEvasion));
    let _ = render(&ctx, &mut app, size);
    let frame_override = render(&ctx, &mut app, size);
    assert!(frame_override.texts.iter().any(|(t, _)| t == "AR + EV"));
    assert!(frame_override.texts.iter().any(|(t, _)| t == "Reset"));

    // Override to Any -> Defense: chip disappears while Reset remains visible.
    app.set_active_build_armor_defense_archetype(Some(ArmorDefenseArchetype::Any));
    let _ = render(&ctx, &mut app, size);
    let frame_any = render(&ctx, &mut app, size);
    assert!(
        !frame_any.texts.iter().any(|(t, _)| t == "Defense:"),
        "Any archetype must hide Defense: chip"
    );
    assert!(frame_any.texts.iter().any(|(t, _)| t == "Reset"));

    // Reset back to class default -> Auto returns, Defense: EV + ES returns.
    app.set_active_build_armor_defense_archetype(None);
    let _ = render(&ctx, &mut app, size);
    let frame_reset = render(&ctx, &mut app, size);
    assert!(frame_reset.texts.iter().any(|(t, _)| t == "Auto"));
    assert!(frame_reset.texts.iter().any(|(t, _)| t == "EV + ES"));

    // Non-core-armour slots (Offhand, Weapon, Ring1) hide Defense: chip.
    for non_armour in [
        EquippedSlot::Offhand,
        EquippedSlot::Weapon,
        EquippedSlot::Ring1,
    ] {
        app.selected_paper_doll_slot = non_armour;
        let _ = render(&ctx, &mut app, size);
        let f = render(&ctx, &mut app, size);
        assert!(
            !f.texts.iter().any(|(t, _)| t == "Defense:"),
            "slot {non_armour:?} must hide Defense: chip"
        );
    }
    app.release_background_workers();
}

#[test]
fn tab1_and_tab3_trade2_searches_emit_identical_equipment_filters() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.set_active_build_armor_defense_archetype(Some(ArmorDefenseArchetype::ArmourEnergyShield));

    static CAPTURED_URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    fn capture_url(url: &str) -> Result<(), String> {
        CAPTURED_URLS.lock().unwrap().push(url.to_string());
        Ok(())
    }
    CAPTURED_URLS.lock().unwrap().clear();
    app.trade_url_launcher = capture_url;

    app.launch_trade2_slot_search(GearSlot::BodyArmour);
    let tab1_url = CAPTURED_URLS
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("Tab 1 launched URL");
    let tab3_plan = app.build_trade2_plan_for_equipped_slot(EquippedSlot::BodyArmour);

    assert_eq!(tab1_url, tab3_plan.url);
    assert_eq!(
        tab3_plan.armor_defense,
        Some(ArmorDefenseArchetype::ArmourEnergyShield)
    );
    assert!(tab3_plan.payload_json.contains("\"equipment_filters\""));
    assert!(
        tab3_plan
            .payload_json
            .contains(r#"{"ar":{"min":1},"ev":{"max":0},"es":{"min":1}}"#)
    );
    app.release_background_workers();
}

#[test]
fn new_blank_build_modal_renders_armor_defense_and_persists_override() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.loadout_action_modal = Some(LoadoutActionModal::NewBlank {
        name: "My Hybrid Build".to_string(),
        class_name: "Ranger".to_string(),
        ascendancy: String::new(),
        armor_defense_archetype: None,
    });

    let size = Vec2::new(1280.0, 820.0);
    let _ = render(&ctx, &mut app, size);
    let frame = render(&ctx, &mut app, size);

    assert!(
        frame.texts.iter().any(|(t, _)| t == "Armor Defense:"),
        "New Blank Build Loadout modal must render Armor Defense: label"
    );
    assert!(
        frame
            .texts
            .iter()
            .any(|(t, _)| t.contains("Evasion (DEX) (Default)")),
        "New Blank Build Loadout modal must track Ranger class default"
    );

    // Create blank build with explicit override and verify persistence.
    app.create_blank_build(
        "My Hybrid Build".to_string(),
        "Ranger".to_string(),
        None,
        Some(ArmorDefenseArchetype::EvasionEnergyShield),
    );
    let active = app.session.active_build().expect("created build");
    assert_eq!(
        active.armor_defense_archetype,
        Some(ArmorDefenseArchetype::EvasionEnergyShield)
    );
    app.release_background_workers();
}

#[test]
fn tab3_zero_horizontal_overflow_and_vqa_invariants_across_three_viewports() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::BodyArmour;

    for (w, h) in [(960.0_f32, 600.0_f32), (1280.0, 820.0), (1920.0, 1080.0)] {
        let size = Vec2::new(w, h);
        let _ = render(&ctx, &mut app, size);
        let frame = render(&ctx, &mut app, size);
        assert!(
            frame.max_right <= w + 1.0,
            "Tab 3 horizontal overflow at {w}x{h}: max_right={}",
            frame.max_right
        );

        if w >= 1280.0 {
            // VQA-1: `Recommended:` strictly below `Set I` header button.
            let set1_rect = frame
                .texts
                .iter()
                .find(|(t, _)| t == "Set I")
                .map(|(_, r)| *r)
                .expect("Set I header button");
            let rec_rect = frame
                .texts
                .iter()
                .find(|(t, _)| t == "Recommended:")
                .map(|(_, r)| *r)
                .expect("Recommended: label");
            assert!(
                rec_rect.min.y >= set1_rect.max.y,
                "VQA-1 violated at {w}x{h}: rec={rec_rect:?}, set1={set1_rect:?}"
            );

            // VQA-2: Single primary CTA + Instant Buyout toggle + Build Armor selector visible.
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
            assert!(frame.texts.iter().any(|(t, _)| t == "Build Armor:"));
        }
    }
    app.release_background_workers();
}

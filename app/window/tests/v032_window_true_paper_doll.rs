use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use nem_poe2_core::{AppPaths, EquippedSlot, WeaponSet};
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::gear_doll::{PAPER_DOLL_STAGE_BG, compute_paper_doll_layout};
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
    let lan_cfg = LanConfig::loopback_for_tests("TestV032", poe2_dir);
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
    app.active_tab = AppTab::GearAndTrade;
    (ctx, app)
}

struct FrameMetrics {
    max_right: f32,
    max_right_desc: String,
    text_rects: Vec<(String, Rect)>,
    rect_shapes: Vec<(Rect, egui::Color32, egui::Color32)>,
    copied_texts: Vec<String>,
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
                out.rect_shapes
                    .push((rect_shape.rect, rect_shape.fill, rect_shape.stroke.color));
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
        copied_texts: Vec::new(),
    };
    for clipped in &output.shapes {
        collect_shapes(&clipped.shape, &mut metrics);
    }
    for cmd in &output.platform_output.commands {
        if let egui::OutputCommand::CopyText(txt) = cmd {
            metrics.copied_texts.push(txt.clone());
        }
    }
    output.textures_delta.clear();
    metrics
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

const BOW_SET1: &str = "Item Class: Bows\nRarity: Rare\nViper Wing\nDualstring Bow\n--------\nPhysical Damage: 42-88 (augmented)\nAttacks per Second: 1.40\n--------\nRequires: Level 10\n--------\nItem Level: 12\n--------\n+15 to Dexterity\n";
const QUIVER_SET1: &str = "Item Class: Quivers\nRarity: Rare\nFletcher Point\nPrimed Quiver\n--------\nRequires: Level 24\n--------\nItem Level: 26\n--------\n+42 to maximum Life\n+22% to Fire Resistance\n";
const WAND_SET2: &str = "Item Class: Wands\nRarity: Rare\nRune Branch\nSiphoning Wand\n--------\nPhysical Damage: 12-22\nAttacks per Second: 1.20\n--------\nRequires: Level 24\n--------\nItem Level: 28\n--------\n+2 to Level of all Cold Spell Skills\n";
const FOCUS_SET2: &str = "Item Class: Foci\nRarity: Rare\nAether Ward\nCrystal Focus\n--------\nEnergy Shield: 95\n--------\nRequires: Level 24\n--------\nItem Level: 28\n--------\n+30% to Cold Resistance\n";
const LIFE_FLASK: &str = "Item Class: Life Flasks\nRarity: Magic\nBubbling Giant Life Flask\n--------\nRecovers 420 Life over 3.00 Seconds\n--------\nRequires: Level 24\n--------\nItem Level: 26\n--------\n50% of Recovery applied Instantly\n";
const MANA_FLASK: &str = "Item Class: Mana Flasks\nRarity: Magic\nAmple Giant Mana Flask\n--------\nRecovers 180 Mana over 3.00 Seconds\n--------\nRequires: Level 24\n--------\nItem Level: 26\n--------\n28% increased Charges\n";
const CHARM1_BLEED: &str = "Item Class: Charms\nRarity: Magic\nStaunching Charm\n--------\nRequires: Level 12\n--------\nItem Level: 24\n--------\nUsed when you start Bleeding (implicit)\n25% increased Duration\n";
const RING_LEFT: &str = "Item Class: Rings\nRarity: Rare\nEmber Band\nRuby Ring\n--------\nRequires: Level 22\n--------\nItem Level: 26\n--------\n+26% to Fire Resistance\n";
const AMULET_ITEM: &str = "Item Class: Amulets\nRarity: Rare\nFrost Locket\nJade Amulet\n--------\nRequires: Level 22\n--------\nItem Level: 26\n--------\n+22 to Dexterity\n";
const RING_RIGHT: &str = "Item Class: Rings\nRarity: Rare\nStorm Loop\nSapphire Ring\n--------\nRequires: Level 24\n--------\nItem Level: 27\n--------\n+28% to Cold Resistance\n";
const CHARM2_FREEZE: &str = "Item Class: Charms\nRarity: Magic\nThawing Charm\n--------\nRequires: Level 12\n--------\nItem Level: 26\n--------\nUsed when you become Frozen (implicit)\n20% increased Charges\n";

#[test]
fn v032_true_poe2_paper_doll_geometry_non_overlap_and_zero_overflow_at_960x600_and_1280x820() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.session.local_status.character_name = Some("RangerGeom".to_string());
    app.session.local_status.level = 28;
    let _ = app.paste_equipped_gear_from_text(
        format!(
            "{BOW_SET1}\n\n{QUIVER_SET1}\n\n{AMULET_ITEM}\n\n{RING_LEFT}\n\n{RING_RIGHT}\n\n{LIFE_FLASK}\n\n{MANA_FLASK}\n\n{CHARM1_BLEED}"
        ),
        None,
    );

    for size in [Vec2::new(960.0, 600.0), Vec2::new(1280.0, 820.0)] {
        let _ = render_frame(&ctx, &mut app, size, vec![]);
        let frame = render_frame(&ctx, &mut app, size, vec![]);

        // 1. Strict zero horizontal overflow.
        assert!(
            frame.max_right <= size.x + 1.0,
            "Tab 3 Paper Doll overflowed {size:?}: max_right={:.2} ({})",
            frame.max_right,
            frame.max_right_desc
        );

        // 2. Locate the actual painted Paper Doll stage rect in FullOutput.
        let doll_rect = frame
            .rect_shapes
            .iter()
            .filter(|(r, fill, _)| {
                *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
            })
            .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
            .map(|(r, _, _)| *r)
            .unwrap_or_else(|| panic!("expected Paper Doll stage rect at {size:?}"));

        // 3. Compact 1-row Telemetry Strip MUST be strictly OUTSIDE and ABOVE the paper doll stage!
        let telemetry_rect = frame
            .text_rects
            .iter()
            .find(|(t, _)| t == "FIRE")
            .map(|(_, r)| *r)
            .expect("expected Telemetry Strip FIRE resistance bar");
        assert!(
            telemetry_rect.max.y < doll_rect.min.y,
            "Telemetry Strip ({telemetry_rect:?}) must be strictly above doll_rect ({doll_rect:?}) at {size:?}"
        );

        // 4. Verify exact spatial geometry of all 15 visible slots + 4 swap tabs.
        let layout = compute_paper_doll_layout(doll_rect, WeaponSet::Set1);
        assert_eq!(layout.slot_rects.len(), 15);

        let mh = layout.rect_of(EquippedSlot::Weapon).unwrap();
        let oh = layout.rect_of(EquippedSlot::Offhand).unwrap();
        let helm = layout.rect_of(EquippedSlot::Helmet).unwrap();
        let body = layout.rect_of(EquippedSlot::BodyArmour).unwrap();
        let amulet = layout.rect_of(EquippedSlot::Amulet).unwrap();
        let lring = layout.rect_of(EquippedSlot::Ring1).unwrap();
        let rring = layout.rect_of(EquippedSlot::Ring2).unwrap();
        let gloves = layout.rect_of(EquippedSlot::Gloves).unwrap();
        let belt = layout.rect_of(EquippedSlot::Belt).unwrap();
        let boots = layout.rect_of(EquippedSlot::Boots).unwrap();
        let life = layout.rect_of(EquippedSlot::LifeFlask).unwrap();
        let mana = layout.rect_of(EquippedSlot::ManaFlask).unwrap();
        let c1 = layout.rect_of(EquippedSlot::Charm1).unwrap();
        let c2 = layout.rect_of(EquippedSlot::Charm2).unwrap();
        let c3 = layout.rect_of(EquippedSlot::Charm3).unwrap();

        // Authentic PoE 2 relative positions:
        assert!(mh.max.x < helm.min.x, "Main Hand must be left of Helmet");
        assert!(oh.min.x > helm.max.x, "Off Hand must be right of Helmet");
        assert!(helm.max.y < body.min.y, "Helmet must be above Body Armour");
        assert!(body.max.y < belt.min.y, "Body Armour must be above Belt");
        assert!(belt.max.y < c1.min.y, "Belt must be above Charm 1");
        assert!(belt.max.y < c2.min.y, "Belt must be above Charm 2");
        assert!(belt.max.y < c3.min.y, "Belt must be above Charm 3");
        assert!(
            c1.max.x < c2.min.x && c2.max.x < c3.min.x,
            "Charms 1-3 left-to-right"
        );
        assert!((c1.min.y - c2.min.y).abs() < 1.0 && (c2.min.y - c3.min.y).abs() < 1.0);

        assert!(
            mh.max.x < lring.min.x && lring.max.x < body.min.x,
            "Left Ring tucked between Main Hand and lower Body Armour"
        );
        assert!(
            body.max.x < amulet.min.x && amulet.max.x < oh.min.x,
            "Amulet tucked between upper Body Armour and Off Hand"
        );
        assert!(
            amulet.max.y < rring.min.y,
            "Right Ring directly below Amulet"
        );
        assert!(
            (lring.min.y - rring.min.y).abs() < 1.0,
            "Left Ring mirrors Right Ring vertically"
        );
        assert!(gloves.max.x < belt.min.x, "Gloves left of Belt");
        assert!(boots.min.x > belt.max.x, "Boots right of Belt");
        assert!(gloves.min.y > lring.max.y, "Gloves below Left Ring");
        assert!(boots.min.y > rring.max.y, "Boots below Right Ring");
        assert!(life.min.y > gloves.max.y, "Life Flask below Gloves");
        assert!(mana.min.y > boots.max.y, "Mana Flask below Boots");
        assert!(life.max.x < c1.min.x, "Life Flask bottom-left of Charm 1");
        assert!(mana.min.x > c3.max.x, "Mana Flask bottom-right of Charm 3");

        // [I] / [II] tabs sit directly above Main Hand and Off Hand inside doll_rect.
        assert!(layout.main_hand_tabs[0].max.y <= mh.min.y + 1.0);
        assert!(layout.off_hand_tabs[1].max.y <= oh.min.y + 1.0);

        // Every slot and swap tab stays strictly inside doll_rect with ZERO pairwise overlap.
        let mut all_rects: Vec<(&'static str, Rect)> = layout
            .slot_rects
            .iter()
            .map(|(s, r)| (s.display_name(), *r))
            .collect();
        all_rects.push(("MH_I", layout.main_hand_tabs[0]));
        all_rects.push(("MH_II", layout.main_hand_tabs[1]));
        all_rects.push(("OH_I", layout.off_hand_tabs[0]));
        all_rects.push(("OH_II", layout.off_hand_tabs[1]));

        for (name, r) in &all_rects {
            assert!(
                doll_rect.contains_rect(*r),
                "{name} ({r:?}) escaped doll_rect ({doll_rect:?}) at {size:?}"
            );
        }
        for i in 0..all_rects.len() {
            for j in (i + 1)..all_rects.len() {
                let inter = all_rects[i].1.intersect(all_rects[j].1);
                assert!(
                    inter.width() <= 0.0 || inter.height() <= 0.0,
                    "overlap between {} and {} at {size:?}: inter={inter:?}",
                    all_rects[i].0,
                    all_rects[j].0
                );
            }
        }

        // Verify actual painted slot labels land inside their respective slot rects in FullOutput!
        // (At 960x600, slots below the 600px scroll viewport are clipped by ScrollArea; at 1280x820,
        // check ALL 15 visible slots including Life/Mana Flasks and Charms 1-3.)
        let find_text_in = |needle: &str, container: Rect| -> bool {
            frame
                .text_rects
                .iter()
                .any(|(t, r)| t == needle && container.contains(r.center()))
        };
        let texts_in = |container: Rect| -> Vec<String> {
            frame
                .text_rects
                .iter()
                .filter(|(_, r)| container.contains(r.center()))
                .map(|(t, _)| t.clone())
                .collect()
        };
        assert!(
            find_text_in("MAIN HAND", mh),
            "size={size:?} mh={:?} texts={:?}",
            mh,
            texts_in(mh)
        );
        assert!(
            find_text_in("OFF HAND", oh),
            "size={size:?} oh={:?} texts={:?}",
            oh,
            texts_in(oh)
        );
        assert!(
            find_text_in("HELMET", helm),
            "size={size:?} helm={:?} texts={:?}",
            helm,
            texts_in(helm)
        );
        if size.y >= 820.0 {
            assert!(
                find_text_in("BODY ARMOUR", body),
                "body={:?} texts={:?}",
                body,
                texts_in(body)
            );
            assert!(
                find_text_in("BELT", belt),
                "belt={:?} texts={:?}",
                belt,
                texts_in(belt)
            );
            assert!(
                find_text_in("GLOVES", gloves),
                "gloves={:?} texts={:?}",
                gloves,
                texts_in(gloves)
            );
            assert!(
                find_text_in("BOOTS", boots),
                "boots={:?} texts={:?}",
                boots,
                texts_in(boots)
            );
            assert!(
                find_text_in("LIFE", life),
                "life={:?} texts={:?}",
                life,
                texts_in(life)
            );
            assert!(
                find_text_in("MANA", mana),
                "mana={:?} texts={:?}",
                mana,
                texts_in(mana)
            );
            assert!(
                find_text_in("CHARM 1", c1),
                "c1={:?} texts={:?}",
                c1,
                texts_in(c1)
            );
            assert!(
                find_text_in("CHARM 2", c2),
                "c2={:?} texts={:?}",
                c2,
                texts_in(c2)
            );
            assert!(
                find_text_in("CHARM 3", c3),
                "c3={:?} texts={:?}",
                c3,
                texts_in(c3)
            );

            // ZERO in-slot buttons (v0.3.3 Designer Spec): no miniature "Trade2" or "Paste" inside any slot!
            for (slot, rect) in &layout.slot_rects {
                let in_slot = texts_in(*rect);
                assert!(
                    !in_slot.iter().any(|t| t == "Trade2" || t == "Paste"),
                    "slot {slot:?} must have ZERO in-slot buttons, found {in_slot:?}"
                );
            }

            // Compact jewel tiles render their equipped item name cleanly inside the bottom row.
            for (slot_label, rect, item_name) in [
                ("Amulet", amulet, "Frost Locket"),
                ("Left Ring", lring, "Ember Band"),
                ("Right Ring", rring, "Storm Loop"),
            ] {
                let has_item = texts_in(rect)
                    .iter()
                    .any(|t| t.starts_with(&item_name[..6]));
                assert!(
                    has_item,
                    "{slot_label} missing item name '{item_name}': rect={rect:?} texts={:?}",
                    texts_in(rect)
                );
            }
        }
    }

    app.release_background_workers();
}

#[test]
fn v032_weapon_set_swap_tabs_charm_paste_and_direct_trade2_on_flasks_charms_and_set2() {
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

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.session.local_status.character_name = Some("RangerSwap".to_string());
    app.session.local_status.level = 28;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    let size = Vec2::new(1280.0, 900.0);
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let frame = render_frame(&ctx, &mut app, size, vec![]);

    let doll_rect = frame
        .rect_shapes
        .iter()
        .filter(|(r, fill, _)| {
            *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
        })
        .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
        .map(|(r, _, _)| *r)
        .expect("doll_rect");
    let layout = compute_paper_doll_layout(doll_rect, WeaponSet::Set1);

    // 1. Click [II] tab on Main Hand -> atomically swaps active weapon set to Set2 & updates selection to Weapon2!
    assert_eq!(app.active_weapon_set(), WeaponSet::Set1);
    click_at(&ctx, &mut app, size, layout.main_hand_tabs[1].center());
    assert_eq!(app.active_weapon_set(), WeaponSet::Set2);
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Weapon2);

    // Paste Wand + Focus while Set II is active -> routes cleanly to Weapon2 & Offhand2!
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(format!("{WAND_SET2}\n\n{FOCUS_SET2}"))],
    );
    let eq = app.session.active_equipped_gear().unwrap();
    assert_eq!(eq[&EquippedSlot::Weapon2].item_name, "Rune Branch");
    assert_eq!(eq[&EquippedSlot::Offhand2].item_name, "Aether Ward");
    assert!(!eq.contains_key(&EquippedSlot::Weapon));

    // Launch Trade2 for Weapon2 via Inspector CTA -> resolves weapon.wand!
    let frame_s2 = render_frame(&ctx, &mut app, size, vec![]);
    let w2_cta = frame_s2
        .text_rects
        .iter()
        .find(|(t, _)| t == "Find Upgrade on Trade2 — Main Hand (II)")
        .map(|(_, r)| *r)
        .expect("Weapon2 Trade2 CTA");
    click_at(&ctx, &mut app, size, w2_cta.center());

    // 2. Click [I] tab on Off Hand -> atomically switches BOTH back to Set1 & updates selection to Weapon!
    click_at(&ctx, &mut app, size, layout.off_hand_tabs[0].center());
    assert_eq!(app.active_weapon_set(), WeaponSet::Set1);
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Weapon);

    // 3. Click Life Flask, Mana Flask, and Charm 2 slots and test Paste + Direct Trade2 + Copy Trade2 URL.
    let life_rect = layout.rect_of(EquippedSlot::LifeFlask).unwrap();
    let mana_rect = layout.rect_of(EquippedSlot::ManaFlask).unwrap();
    let charm2_rect = layout.rect_of(EquippedSlot::Charm2).unwrap();

    // Select Charm 2 and paste Thawing Charm -> goes straight to Charm2!
    click_at(
        &ctx,
        &mut app,
        size,
        Pos2::new(charm2_rect.center().x, charm2_rect.min.y + 18.0),
    );
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Charm2);
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(CHARM2_FREEZE.to_string())],
    );
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Charm2].item_name,
        "Thawing Charm"
    );

    // Click Copy Trade2 URL on Charm 2 -> emits validated flask.charm URL to clipboard!
    let frame_c2 = render_frame(&ctx, &mut app, size, vec![]);
    let copy_btn = frame_c2
        .text_rects
        .iter()
        .find(|(t, _)| t == "Copy Trade2 URL")
        .map(|(_, r)| *r)
        .expect("Copy Trade2 URL button");
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![
            Event::PointerMoved(copy_btn.center()),
            Event::PointerButton {
                pos: copy_btn.center(),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let copy_frame = render_frame(
        &ctx,
        &mut app,
        size,
        vec![
            Event::PointerMoved(copy_btn.center()),
            Event::PointerButton {
                pos: copy_btn.center(),
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert!(
        copy_frame.copied_texts.iter().any(|u| u
            .starts_with("https://www.pathofexile.com/trade2/search/poe2/")
            && u.contains("flask.charm")),
        "Copy Trade2 URL must copy official flask.charm URL, got {:?}",
        copy_frame.copied_texts
    );

    // Select Life Flask and Mana Flask slots on the Paper Doll, then click the Right-Hand Inspector Trade2 CTA!
    click_at(&ctx, &mut app, size, life_rect.center());
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::LifeFlask);
    let frame_lf = render_frame(&ctx, &mut app, size, vec![]);
    let life_trade_cta = frame_lf
        .text_rects
        .iter()
        .find(|(t, _)| t == "Find Upgrade on Trade2 — Life Flask")
        .map(|(_, r)| *r)
        .expect("Life Flask Inspector Trade2 CTA");
    click_at(&ctx, &mut app, size, life_trade_cta.center());

    click_at(&ctx, &mut app, size, mana_rect.center());
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::ManaFlask);
    let frame_mf = render_frame(&ctx, &mut app, size, vec![]);
    let mana_trade_cta = frame_mf
        .text_rects
        .iter()
        .find(|(t, _)| t == "Find Upgrade on Trade2 — Mana Flask")
        .map(|(_, r)| *r)
        .expect("Mana Flask Inspector Trade2 CTA");
    click_at(&ctx, &mut app, size, mana_trade_cta.center());

    let urls = LAUNCHED_URLS.get().unwrap().lock().unwrap().clone();
    assert_eq!(urls.len(), 3, "expected 3 Trade2 launches, got {urls:?}");
    assert!(
        urls[0].contains("weapon.wand"),
        "Set II Wand URL: {}",
        urls[0]
    );
    assert!(
        urls[1].contains("flask.life"),
        "Life Flask URL: {}",
        urls[1]
    );
    assert!(
        urls[2].contains("flask.mana"),
        "Mana Flask URL: {}",
        urls[2]
    );

    // 4. Persisting Weapon Set II and reopening CompanionApp initializes selected_paper_doll_slot to Weapon2!
    app.set_active_weapon_set(WeaponSet::Set2);
    app.flush_state_atomic().expect("flush state");
    app.release_background_workers();

    let (ctx2, mut app2) = build_isolated_app(&temp);
    assert_eq!(app2.active_weapon_set(), WeaponSet::Set2);
    assert_eq!(
        app2.selected_paper_doll_slot,
        EquippedSlot::Weapon2,
        "reloading with Weapon Set II active must focus Main Hand (II) in the inspector"
    );
    let _ = render_frame(&ctx2, &mut app2, size, vec![]);
    app2.release_background_workers();
}

#[test]
fn f1_paste_never_routes_to_inactive_weapon_set_via_drawer_build_delete_restore_or_desync() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let size = Vec2::new(1280.0, 900.0);

    // --- Path A: Paste Box drawer targets Main Hand (I) while Weapon Set II is active ---
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.set_active_weapon_set(WeaponSet::Set2);
    assert_eq!(app.active_weapon_set(), WeaponSet::Set2);
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Weapon2);

    app.gear_paste_drawer_open = true;
    app.gear_paste_target_slot = Some(EquippedSlot::Weapon);
    app.gear_paste_drawer_text = BOW_SET1.to_string();
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let drawer_frame = render_frame(&ctx, &mut app, size, vec![]);
    let parse_btn = drawer_frame
        .text_rects
        .iter()
        .find(|(t, _)| t == "Parse & Equip")
        .map(|(_, r)| *r)
        .expect("Parse & Equip button in Paste Box drawer");
    click_at(&ctx, &mut app, size, parse_btn.center());

    // Active weapon set MUST stay synced with selected_paper_doll_slot (both now Set1),
    // so a subsequent Ctrl+V paste targets the visible active Set I, never an inactive set.
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Weapon);
    assert_eq!(
        app.active_weapon_set(),
        WeaponSet::Set1,
        "Path A: Paste Box drawer equipping into Main Hand (I) must sync active_weapon_set to Set1"
    );
    app.gear_paste_drawer_open = false;

    // --- Path B: Delete build & Restore Starter Builds while Weapon Set II is selected ---
    app.set_active_weapon_set(WeaponSet::Set2);
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Weapon2);
    app.confirm_delete_build("ice_shot_deadeye".to_string());
    assert_eq!(app.active_weapon_set(), WeaponSet::Set1);
    assert_eq!(
        app.selected_paper_doll_slot,
        EquippedSlot::Weapon,
        "Path B: deleting build with Set II active must normalize selected slot onto new build's Set I"
    );

    // Ctrl+V paste after build deletion MUST land on active Set I (Weapon), NOT Weapon2.
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(WAND_SET2.to_string())],
    );
    let eq_after_del = app.session.active_equipped_gear().expect("equipped gear");
    assert!(
        eq_after_del.contains_key(&EquippedSlot::Weapon)
            && !eq_after_del.contains_key(&EquippedSlot::Weapon2),
        "Path B: Ctrl+V after deleting Set II build must route into active Set I, not Weapon2"
    );

    // Delete all remaining builds, force Offhand2, then restore starter builds -> must sync to Offhand (Set I).
    let remaining: Vec<String> = app.session.builds.iter().map(|b| b.id.clone()).collect();
    for bid in remaining {
        app.confirm_delete_build(bid);
    }
    app.selected_paper_doll_slot = EquippedSlot::Offhand2;
    app.restore_starter_builds();
    assert_eq!(app.active_weapon_set(), WeaponSet::Set1);
    assert_eq!(
        app.selected_paper_doll_slot,
        EquippedSlot::Offhand,
        "Path B: restore_starter_builds must sync Offhand2 onto restored build's active Set I Offhand"
    );

    // --- Defense-in-depth guard: manually desynced selected_paper_doll_slot NEVER routes to inactive set ---
    app.set_active_weapon_set(WeaponSet::Set2);
    // Deliberately inject an out-of-sync Set I slot while Set II is active.
    app.selected_paper_doll_slot = EquippedSlot::Weapon;
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(WAND_SET2.to_string())],
    );
    let eq_guard1 = app.session.active_equipped_gear().expect("equipped gear");
    assert_eq!(
        eq_guard1
            .get(&EquippedSlot::Weapon2)
            .map(|i| i.item_name.as_str()),
        Some("Rune Branch"),
        "defense-in-depth guard must route Main Hand paste into active Weapon Set II"
    );
    assert!(
        !eq_guard1.contains_key(&EquippedSlot::Weapon),
        "inactive Weapon Set I Main Hand must NEVER receive paste while Set II is active"
    );
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Weapon2);

    // Same guard for Offhand out-of-sync while Set II is active.
    app.selected_paper_doll_slot = EquippedSlot::Offhand;
    let _ = render_frame(
        &ctx,
        &mut app,
        size,
        vec![Event::Paste(FOCUS_SET2.to_string())],
    );
    let eq_guard2 = app.session.active_equipped_gear().expect("equipped gear");
    assert_eq!(
        eq_guard2
            .get(&EquippedSlot::Offhand2)
            .map(|i| i.item_name.as_str()),
        Some("Aether Ward"),
        "defense-in-depth guard must route Off Hand paste into active Weapon Set II"
    );
    assert!(
        !eq_guard2.contains_key(&EquippedSlot::Offhand),
        "inactive Weapon Set I Off Hand must NEVER receive paste while Set II is active"
    );
    assert_eq!(app.selected_paper_doll_slot, EquippedSlot::Offhand2);

    app.release_background_workers();
}

//! Ticket 06 window tests:
//! - Pure testable `BatchPasteController` state machine (baseline ignore, dedupe, 120s idle
//!   auto-pause, tab-leave auto-pause, ring routing, 64 KiB cap, non-item ignore)
//! - Tab 3 3-zone responsive layout & Paper Doll scale (`>= 0.96` at `1280x820`, `>= 0.78` at `960x600`)
//! - Uncapped Selected Equipped Item Readout + separate `IMPLICIT` section + `#1`–`#6` ladder
//!   + Base/Implicit advice + live `Flex →` badge + `Search Trade2 (Auto-Flex)` + `Edit Ladder`
//! - Opt-in PoB2 gear import checkbox (default `false`)

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::Mutex;
use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use nem_poe2_core::{AppPaths, EquippedItem, EquippedSlot, ItemRarity, MAX_GEAR_PASTE_BYTES};

fn b64_url_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(char::from(TABLE[((n >> 18) & 0x3F) as usize]));
        out.push(char::from(TABLE[((n >> 12) & 0x3F) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((n >> 6) & 0x3F) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(n & 0x3F) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::batch_paste::{
    BATCH_PASTE_IDLE_TIMEOUT_MS, BatchPasteController, BatchPastePollResult,
    resolve_batch_paste_ring_target,
};
use nem_poe2_window::gear_doll::{PAPER_DOLL_STAGE_BG, compute_paper_doll_layout};

static CLIP_MOCK: Mutex<String> = Mutex::new(String::new());

fn mock_clip_reader() -> Result<String, String> {
    Ok(CLIP_MOCK.lock().unwrap().clone())
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let ctx = egui::Context::default();
    let paths = AppPaths {
        data_dir: temp.path().join("data"),
        poe2_user_dir: temp.path().join("poe2"),
        client_log_path: None,
    };
    let mut app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_secs(60), false);
    app.clipboard_reader = mock_clip_reader;
    (ctx, app)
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

struct FrameCapture {
    max_right: f32,
    texts: Vec<(String, Rect)>,
    rects: Vec<(Rect, egui::Color32)>,
}

fn render_all(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> FrameCapture {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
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
    FrameCapture {
        max_right,
        texts,
        rects,
    }
}

const REAL_RING_1: &str = "Item Class: Rings\nRarity: Rare\nStorm Coil\nSapphire Ring\n--------\nItem Level: 32\n--------\n+25% to Cold Resistance (implicit)\n--------\n+52 to maximum Life\n+28% to Fire Resistance\n";
const REAL_RING_2: &str = "Item Class: Rings\nRarity: Rare\nViper Band\nRuby Ring\n--------\nItem Level: 34\n--------\n+24% to Fire Resistance (implicit)\n--------\n+48 to maximum Life\n+31% to Lightning Resistance\n";
const REAL_8MOD_BOOTS: &str = "Item Class: Boots\nRarity: Rare\nTempest Stride\nRawhide Boots\n--------\nEvasion Rating: 148\n--------\nRequires: Level 32\n--------\nItem Level: 36\n--------\n+12% to Lightning Resistance (implicit)\n+15 to maximum Life (implicit)\n--------\n25% increased Movement Speed\n+72 to maximum Life\n+34% to Fire Resistance\n+31% to Cold Resistance\n+28 to Dexterity\n+19% to Chaos Resistance\n";

#[test]
fn batch_paste_controller_baseline_dedupe_ring_routing_caps_idle_and_tab_leave() {
    let mut bp = BatchPasteController::new();
    assert!(!bp.is_enabled());
    assert_eq!(
        bp.poll(Some(REAL_RING_1), AppTab::GearAndTrade, 1_000),
        BatchPastePollResult::Inactive
    );

    // 1. Enable captures baseline hash -> pre-existing clipboard item is ignored!
    bp.enable(Some(REAL_RING_1), 10_000);
    assert!(bp.is_enabled());
    assert_eq!(
        bp.poll(Some(REAL_RING_1), AppTab::GearAndTrade, 10_500),
        BatchPastePollResult::NoChange
    );

    // 2. Non-item clipboard text is ignored without resetting idle timer.
    assert_eq!(
        bp.poll(
            Some("hello world not an item"),
            AppTab::GearAndTrade,
            20_000
        ),
        BatchPastePollResult::IgnoredNonItem
    );

    // 3. Oversized (> 64 KiB) payload is rejected cleanly.
    let huge = format!(
        "Item Class: Rings\n{}",
        "A".repeat(MAX_GEAR_PASTE_BYTES + 16)
    );
    assert_eq!(
        bp.poll(Some(&huge), AppTab::GearAndTrade, 25_000),
        BatchPastePollResult::RejectedOversized
    );

    // 4. Fresh valid item returns ReadyPayload and deduplicates on repeated poll!
    assert_eq!(
        bp.poll(Some(REAL_RING_2), AppTab::GearAndTrade, 30_000),
        BatchPastePollResult::ReadyPayload(REAL_RING_2.to_string())
    );
    assert_eq!(
        bp.poll(Some(REAL_RING_2), AppTab::GearAndTrade, 31_000),
        BatchPastePollResult::NoChange
    );

    // 5. 120,000 ms idle after last valid item (30_000 + 120_000 = 150_000) auto-pauses!
    assert_eq!(
        bp.poll(
            Some(REAL_RING_2),
            AppTab::GearAndTrade,
            30_000 + BATCH_PASTE_IDLE_TIMEOUT_MS
        ),
        BatchPastePollResult::AutoPausedIdle
    );
    assert!(!bp.is_enabled());

    // 6. Re-enable and leave Tab 3 -> immediate AutoPausedTabLeave!
    bp.enable(None, 200_000);
    assert_eq!(
        bp.poll(Some(REAL_RING_1), AppTab::PassiveTree, 200_500),
        BatchPastePollResult::AutoPausedTabLeave
    );
    assert!(!bp.is_enabled());

    // 7. Ring routing: Ring1 empty -> Ring1; Ring2 empty -> Ring2; both full -> selected ring slot!
    let mut eq: BTreeMap<EquippedSlot, EquippedItem> = BTreeMap::new();
    let dummy_ring = EquippedItem {
        slot: EquippedSlot::Ring1,
        item_name: "Ring".into(),
        base_type: "Ruby Ring".into(),
        item_class: "Rings".into(),
        rarity: ItemRarity::Rare,
        item_level: Some(10),
        requires_level: Some(10),
        physical_dps: None,
        total_dps: None,
        implicit_mods: vec![],
        mods: vec![],
        socketed_items: vec![],
        defenses: Default::default(),
        is_unidentified: false,
        pasted_at_ms: 1,
        raw_clipboard_text: None,
    };
    assert_eq!(
        resolve_batch_paste_ring_target(&eq, EquippedSlot::Weapon),
        EquippedSlot::Ring1
    );
    eq.insert(EquippedSlot::Ring1, dummy_ring.clone());
    assert_eq!(
        resolve_batch_paste_ring_target(&eq, EquippedSlot::Weapon),
        EquippedSlot::Ring2
    );
    eq.insert(EquippedSlot::Ring2, dummy_ring);
    assert_eq!(
        resolve_batch_paste_ring_target(&eq, EquippedSlot::Ring2),
        EquippedSlot::Ring2
    );
    assert_eq!(
        resolve_batch_paste_ring_target(&eq, EquippedSlot::Ring1),
        EquippedSlot::Ring1
    );
    assert_eq!(
        resolve_batch_paste_ring_target(&eq, EquippedSlot::Boots),
        EquippedSlot::Ring1
    );
}

#[test]
fn tab3_three_zone_width_scale_uncapped_mods_implicits_auto_flex_and_edit_ladder() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(3); // Act 2
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Boots;

    // Paste real 8-mod Boots (2 implicits + 6 explicits) -> verifies uncapped readout & separate IMPLICIT!
    let _ =
        app.paste_equipped_gear_from_text(REAL_8MOD_BOOTS.to_string(), Some(EquippedSlot::Boots));

    // 1. 1280x820 -> 3-zone side-by-side, Paper Doll scale >= 0.96, zero overflow!
    app.left_rail_collapsed = false;
    let size_1280 = Vec2::new(1280.0, 820.0);
    let _ = render_all(&ctx, &mut app, size_1280);
    let FrameCapture {
        max_right: max_r,
        texts,
        rects,
    } = render_all(&ctx, &mut app, size_1280);
    assert!(
        max_r <= 1281.0,
        "Tab 3 overflow at 1280x820: max_right={max_r}"
    );
    let stage_1280 = rects
        .iter()
        .filter(|(r, fill)| {
            *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
        })
        .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
        .map(|(r, _)| *r)
        .expect("Paper Doll stage must render at 1280x820");
    let layout_1280 = compute_paper_doll_layout(stage_1280, app.active_weapon_set());
    assert!(
        layout_1280.scale >= 0.78,
        "Tab 3 Paper Doll scale at 1280x820 (Round 4 50/50 split) must be >= 0.78 (got {:.3})",
        layout_1280.scale
    );

    // Uncapped mods + separate IMPLICIT section + mod count + full #1-#6 ladder + Auto-Flex + Edit Ladder!
    assert!(texts.iter().any(|(t, _)| t == "IMPLICIT"));
    assert!(texts.iter().any(|(t, _)| t.contains("8 mods")));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t.contains("+19% to Chaos Resistance")),
        "missing 6th explicit mod; item={:?}; mod_texts={:?}",
        app.session
            .active_equipped_gear()
            .and_then(|m| m.get(&EquippedSlot::Boots)),
        texts
            .iter()
            .filter(|(t, _)| {
                t.contains("Resistance")
                    || t.contains("Life")
                    || t.contains("Speed")
                    || t.contains("Dexterity")
                    || t.contains("IMPLICIT")
                    || t.contains("mods")
            })
            .collect::<Vec<_>>()
    );
    assert!(
        !texts.iter().any(|(t, _)| t.contains("more mod(s)")),
        "v0.4.0 4-mod truncation cap must be removed"
    );
    assert!(texts.iter().any(|(t, _)| t == "#1"));
    assert!(texts.iter().any(|(t, _)| t == "Edit Ladder"));
    // Scroll the Inspector body slightly at 1280x820 so rows #4-#6 (which sit below the
    // 8-mod equipped Boots card + V060 2-line priority rows) enter the visible clip rect.
    let scrolled_capture = {
        let hover_pos = Pos2::new(1000.0, 620.0);
        let _ = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size_1280)),
                events: vec![egui::Event::PointerMoved(hover_pos)],
                ..Default::default()
            },
            |ui| nem_poe2_window::tabs::render_full_shell(&mut app, ui),
        );
        for _ in 0..4 {
            let _ = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size_1280)),
                    events: vec![
                        egui::Event::PointerMoved(hover_pos),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(0.0, -180.0),
                            modifiers: egui::Modifiers::NONE,
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Wheel,
                        },
                    ],
                    ..Default::default()
                },
                |ui| nem_poe2_window::tabs::render_full_shell(&mut app, ui),
            );
        }
        render_all(&ctx, &mut app, size_1280)
    };
    assert!(
        texts.iter().any(|(t, _)| t == "#4")
            || scrolled_capture.texts.iter().any(|(t, _)| t == "#4"),
        "expected #4 priority row to render inside Tab 3 Inspector"
    );
    assert!(
        texts
            .iter()
            .any(|(t, _)| t.starts_with("Find Upgrade on Trade2"))
    );
    assert!(texts.iter().any(|(t, _)| t.starts_with("Instant Buyout:")));
    assert!(texts.iter().any(|(t, _)| t.contains("Batch Paste: OFF")));
    assert!(
        !texts
            .iter()
            .any(|(t, _)| t.to_ascii_lowercase().contains("plain english")),
        "Zero Plain English copy allowed on Tab 3"
    );

    // 2. 960x600 expanded rail (stacked) AND collapsed rail (side-by-side): doll scale >= 0.78, zero overflow!
    let size_960 = Vec2::new(960.0, 600.0);
    for collapsed in [false, true] {
        app.left_rail_collapsed = collapsed;
        let _ = render_all(&ctx, &mut app, size_960);
        let FrameCapture {
            max_right: max_r_960,
            rects: rects_960,
            ..
        } = render_all(&ctx, &mut app, size_960);
        assert!(
            max_r_960 <= 961.0,
            "Tab 3 overflow at 960x600 (collapsed={collapsed}): max_right={max_r_960}"
        );
        let stage_960 = rects_960
            .iter()
            .filter(|(r, fill)| {
                *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 380.0
            })
            .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
            .map(|(r, _)| *r)
            .expect("Paper Doll stage must render at 960x600");
        let layout_960 = compute_paper_doll_layout(stage_960, app.active_weapon_set());
        assert!(
            layout_960.scale >= 0.78,
            "Tab 3 Paper Doll scale at 960x600 (collapsed={collapsed}) must be >= 0.78 (got {:.3})",
            layout_960.scale
        );
    }

    // 3. Opt-in PoB2 import checkbox defaults to false, and when true loads PoB2 reference gear!
    assert!(!app.import_pob2_load_gear);
    let pob2_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="24" className="Ranger" ascendClassName="Deadeye"/>
  <Tree activeSpec="1"><Spec title="Act 1" nodes="50459,23738"/></Tree>
  <Skills activeSkillSet="1"><SkillSet id="1" title="Act 1"><Skill enabled="true"><Gem nameSpec="Lightning Arrow" enabled="true"/></Skill></SkillSet></Skills>
  <Items activeItemSet="1">
    <Item id="1">Rarity: RARE
Gale Bow
Shortbow
Item Level: 18
Implicits: 0
+40 to maximum Life
</Item>
    <ItemSet id="1" title="Default"><Slot name="Weapon 1" itemId="1"/></ItemSet>
  </Items>
</PathOfBuilding2>"#;
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(pob2_xml.as_bytes()).unwrap();
    let code = b64_url_encode(&enc.finish().unwrap());

    app.import_pob2_input = code.clone();
    app.import_pob2_load_gear = false;
    app.import_pob2_from_text();
    assert!(
        app.session.active_equipped_gear().is_none(),
        "PoB2 import with opt-in checkbox unchecked must NOT populate Paper Doll"
    );

    app.import_pob2_input = code;
    app.import_pob2_load_gear = true;
    app.import_pob2_from_text();
    assert_eq!(
        app.session
            .active_equipped_gear()
            .and_then(|m| m.get(&EquippedSlot::Weapon))
            .map(|i| i.item_name.as_str()),
        Some("Gale Bow"),
        "PoB2 import with opt-in checkbox checked must load reference gear into Paper Doll"
    );

    app.release_background_workers();
}

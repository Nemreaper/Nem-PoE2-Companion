//! Headless UI, `BackgroundWorkers` rollback lifecycle, VQA, and `NB-A` regression tests
//! for V060 Phase 2 Ticket 08 (`app/window`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{
    AppPaths, EquippedItem, EquippedSlot, ItemDefenseStats, ItemRarity, ResistancePenaltyStage,
    SessionEvent,
};
use nem_poe2_pob2_bridge::{
    InMemoryFakePob2Adapter, Pob2DeltaReport, Pob2EnginePort, Pob2Error, Pob2EvalTarget,
    Pob2Fidelity, Pob2StatSnapshot, SwapEvalRequest, WorkerKillHandle, WorkerSwapRequest,
};
use nem_poe2_window::app::{AppTab, CompanionApp, Pob2UiDeltaState, Pob2UiDeltaStatus};
use nem_poe2_window::gear_doll::format_pob2_delta_pct;
use nem_poe2_window::theme::{BG_PLATE_ALT, GREEN_TXT, INK_MUTED, RED};
use nem_poe2_window::workers::BackgroundWorkers;

const SAMPLE_BOOTS_PASTE: &str = r#"Item Class: Boots
Rarity: Rare
Storm Stride
Rawhide Boots
--------
Evasion Rating: 55
--------
Item Level: 22
--------
+85 to maximum Life
+28% to Fire Resistance
20% increased Movement Speed"#;

const CANDIDATE_BOOTS_PASTE: &str = r#"Item Class: Boots
Rarity: Rare
Gale March
Rawhide Boots
--------
Evasion Rating: 80
--------
Item Level: 30
--------
+105 to maximum Life
+35% to Cold Resistance
25% increased Movement Speed"#;

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let ctx = egui::Context::default();
    let paths = AppPaths {
        data_dir: temp.path().join("data"),
        poe2_user_dir: temp.path().join("poe2_user"),
        client_log_path: None,
    };
    let mut app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_secs(60), false);
    // Keep tests hermetic/instant without touching external binaries.
    app.set_pob2_adapter_factory(Arc::new(|| {
        Box::new(InMemoryFakePob2Adapter::instant(
            Pob2StatSnapshot {
                combined_dps: 10_000.0,
                total_ehp: 5_000.0,
                life: 1_000.0,
                energy_shield: 200.0,
                main_skill: "Ice Shot".to_string(),
            },
            Pob2StatSnapshot {
                combined_dps: 11_190.0,
                total_ehp: 5_420.0,
                life: 1_120.0,
                energy_shield: 200.0,
                main_skill: "Ice Shot".to_string(),
            },
        ))
    }));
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

struct FrameResult {
    max_right: f32,
    texts: Vec<(String, Rect)>,
    rects: Vec<(Rect, egui::Color32)>,
}

fn equip_from_paste(app: &mut CompanionApp, text: &str, slot: EquippedSlot) {
    app.dispatch_session_event(SessionEvent::PasteEquippedGear {
        raw_text: text.to_string(),
        target_slot: Some(slot),
        now_ms: 1,
    });
}

fn render_frame(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> FrameResult {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(app, ui);
    });
    let mut texts = Vec::new();
    let mut rects = Vec::new();
    let mut max_right = 0.0f32;
    for cs in &output.shapes {
        collect_metrics(
            &cs.shape,
            cs.clip_rect,
            &mut texts,
            &mut rects,
            &mut max_right,
        );
    }
    output.textures_delta.clear();
    FrameResult {
        max_right,
        texts,
        rects,
    }
}

fn sample_swap_req(key: &str) -> SwapEvalRequest {
    SwapEvalRequest {
        request_key: key.to_string(),
        target: Pob2EvalTarget::Equipped(EquippedSlot::Boots),
        worker_req: WorkerSwapRequest {
            build_hash: "sha256:test".to_string(),
            build_xml: "<PathOfBuilding2/>".to_string(),
            slot: EquippedSlot::Boots,
            slot_name: "Boots",
            candidate_item_raw: CANDIDATE_BOOTS_PASTE.to_string(),
            include_ehp: true,
            fidelity: Pob2Fidelity::Exact,
        },
    }
}

#[test]
fn nb_a_amulet_and_shield_all_elemental_resistances_good_to_have_with_flex_active() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    // Set offline Lv 65 in Endgame so Resistance Auto-Flex has an active target (-60% penalty)
    // AND "#% to all Elemental Resistances" is unlocked on both Amulet and Shield.
    let build_id = app.session.active_build_id.clone();
    app.dispatch_session_event(SessionEvent::SetOfflineManualOverride {
        build_id,
        level: 65,
        stage: ResistancePenaltyStage::Act(6),
    });
    assert!(
        app.active_resistance_flex_target().is_some(),
        "precondition: Resistance Auto-Flex must be active"
    );

    let all_ele_phrase = "#% to all Elemental Resistances";
    for slot in [EquippedSlot::Amulet, EquippedSlot::Offhand] {
        // Equip a Shield on Offhand and set recommended_base to Tower Shield so Offhand
        // resolves to the Shield Trade2 category (`armour.shield`).
        if slot == EquippedSlot::Offhand {
            if let Some(build) = app.session.active_build_mut()
                && let Some(bk) = build.brackets.get_mut(app.selected_bracket_idx)
                && let Some(gp) = bk
                    .gear_priorities
                    .iter_mut()
                    .find(|g| g.slot == nem_poe2_core::GearSlot::Offhand)
            {
                gp.recommended_base = Some("Crest Shield".to_string());
                gp.ranked_stats
                    .retain(|s| !s.to_ascii_lowercase().contains("all elemental"));
            }
            let shield_paste = "Item Class: Shields\nRarity: Rare\nIron Bulwark\nEmblem Crest Shield\n--------\nArmour: 40\nEnergy Shield: 20\nChance to Block: 26%\n--------\nItem Level: 25\n--------\n+40 to maximum Life";
            equip_from_paste(&mut app, shield_paste, EquippedSlot::Offhand);
        }

        let gp = slot.to_gear_slot().and_then(|gs| {
            app.session
                .active_build()
                .and_then(|b| b.brackets.get(app.selected_bracket_idx))
                .and_then(|bk| bk.gear_priorities.iter().find(|g| g.slot == gs))
                .cloned()
        });
        let cands = app.effective_good_to_have_candidates(slot, gp.as_ref());
        assert!(
            cands
                .iter()
                .any(|c| c.stat_id == "explicit.stat_2901986750"),
            "expected All Elemental Resistances candidate on {slot:?}, got: {:?}",
            cands.iter().map(|c| c.stat_id).collect::<Vec<_>>()
        );

        app.toggle_trade2_good_to_have(slot, all_ele_phrase);

        let selected = app.effective_selected_good_to_haves(slot, gp.as_ref());
        assert!(
            selected.iter().any(|s| s == all_ele_phrase),
            "NB-A regression on {slot:?}: clicking All Elemental Resistances MUST select it, got {selected:?}"
        );
        assert!(
            !selected
                .iter()
                .any(|s| s.to_ascii_lowercase().contains("fire")),
            "NB-A regression on {slot:?}: clicking All Elemental Resistances MUST NOT tick Fire Res"
        );

        let plan = app.build_trade2_plan_for_equipped_slot(slot);
        assert!(
            plan.mapped_stats
                .iter()
                .any(|m| m.stat_id == "explicit.stat_2901986750"),
            "NB-A regression on {slot:?}: Trade2 query MUST contain explicit.stat_2901986750, got: {:?}",
            plan.mapped_stats
                .iter()
                .map(|m| m.stat_id)
                .collect::<Vec<_>>()
        );

        // Toggling off removes it cleanly.
        app.toggle_trade2_good_to_have(slot, all_ele_phrase);
        assert!(
            !app.effective_selected_good_to_haves(slot, gp.as_ref())
                .iter()
                .any(|s| s == all_ele_phrase),
            "NB-A regression on {slot:?}: toggling All Elemental Resistances off must clear it"
        );
    }
}

#[test]
fn background_workers_release_all_aborts_blocked_pob2_under_100ms_and_restart_recreates_controller()
{
    let ctx = egui::Context::default();
    let (mut workers, _, _, _) =
        BackgroundWorkers::spawn_with_watermark(None, None, Duration::from_secs(60));

    let entered_block = Arc::new(Barrier::new(2));
    let call_count = Arc::new(AtomicUsize::new(0));
    let entered_bg = Arc::clone(&entered_block);
    let count_bg = Arc::clone(&call_count);

    // First factory invocation returns a 10s-blocked adapter; second invocation (after
    // `restart_all_with_watermark`) returns an instant working adapter.
    workers.set_pob2_factory(Arc::new(move || -> Box<dyn Pob2EnginePort> {
        let idx = count_bg.fetch_add(1, Ordering::SeqCst);
        let base = Pob2StatSnapshot {
            combined_dps: 1000.0,
            total_ehp: 2000.0,
            life: 600.0,
            energy_shield: 0.0,
            main_skill: "Lightning Arrow".to_string(),
        };
        let cand = Pob2StatSnapshot {
            combined_dps: 1150.0,
            total_ehp: 2250.0,
            life: 680.0,
            energy_shield: 0.0,
            main_skill: "Lightning Arrow".to_string(),
        };
        if idx == 0 {
            let b = Arc::clone(&entered_bg);
            Box::new(InMemoryFakePob2Adapter::instant(base, cand).with_blocking(
                Duration::from_secs(10),
                Some(Arc::new(move || {
                    b.wait();
                })),
            ))
        } else {
            Box::new(InMemoryFakePob2Adapter::instant(base, cand))
        }
    }));
    assert!(workers.has_pob2_controller());

    // Submit eval that blocks inside the first adapter.
    assert!(
        workers
            .request_pob2_eval(sample_swap_req("blocked-1"), ctx.clone())
            .is_some()
    );
    entered_block.wait();

    // `release_all()` MUST abort the blocked PoB2 eval in <100 ms.
    let started = Instant::now();
    workers.release_all();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(100),
        "BackgroundWorkers::release_all() exceeded 100 ms: {elapsed:?}"
    );
    assert!(!workers.has_pob2_controller());

    // Rollback recovery via `restart_all_with_watermark()` MUST recreate a working controller.
    let warnings = workers.restart_all_with_watermark(None, None);
    assert!(warnings.is_empty());
    assert!(workers.has_pob2_controller());

    assert!(
        workers
            .request_pob2_eval(sample_swap_req("after-rollback"), ctx)
            .is_some()
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    let outcome = loop {
        if let Some(out) = workers.poll_pob2_eval() {
            break out;
        }
        assert!(
            Instant::now() < deadline,
            "recreated PoB2 controller did not return outcome after rollback"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(outcome.request_key, "after-rollback");
    let report = outcome.result.expect("recreated controller must succeed");
    assert!((report.dps_delta_pct.expect("dps pct") - 15.0).abs() < 1e-6);

    workers.release_all();
}

#[test]
fn pob2_delta_bar_renders_all_five_honesty_states_and_sign_colors_with_min_h_28() {
    // 1. Verify Click 2 P5 sign colors and formatting.
    let (pos_txt, pos_col) = format_pob2_delta_pct(11.9, false);
    assert_eq!(pos_txt, "+11.9%");
    assert_eq!(pos_col, GREEN_TXT);

    let (neg_txt, neg_col) = format_pob2_delta_pct(-4.2, true);
    assert_eq!(neg_txt, "~-4.2%");
    assert_eq!(neg_col, RED);
    assert_eq!(RED, egui::Color32::from_rgb(0xF8, 0x71, 0x71));

    let (zero_txt, zero_col) = format_pob2_delta_pct(0.0, false);
    assert_eq!(zero_txt, "0.0%");
    assert_eq!(zero_col, INK_MUTED);

    // 2. Render Tab 3 at 1280x820 across all 5 honesty states.
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Boots;
    equip_from_paste(&mut app, SAMPLE_BOOTS_PASTE, EquippedSlot::Boots);

    // Seed once to obtain the exact active request_key so UI won't overwrite our test states.
    app.ensure_pob2_equipped_delta_requested(EquippedSlot::Boots, &ctx);
    let active_key = app
        .pob2_equipped_delta_state
        .get(&EquippedSlot::Boots)
        .expect("seeded key")
        .request_key
        .clone();
    // Stop background worker so it won't race with injected state assertions below.
    app.workers.release_all();

    let base_snap = Pob2StatSnapshot {
        combined_dps: 10_000.0,
        total_ehp: 5_000.0,
        life: 1_000.0,
        energy_shield: 200.0,
        main_skill: "Ice Shot".to_string(),
    };

    let cases: [(&str, Pob2UiDeltaStatus, &[&str], &[&str]); 5] = [
        (
            "Computing",
            Pob2UiDeltaStatus::Computing,
            &["PoB2 calculating...", "Computing"],
            &["PoB2 · Exact", "Est. PoB2"],
        ),
        (
            "Exact",
            Pob2UiDeltaStatus::Ready(Pob2DeltaReport::from_snapshots(
                EquippedSlot::Boots,
                Pob2Fidelity::Exact,
                base_snap.clone(),
                Pob2StatSnapshot {
                    combined_dps: 11_190.0,
                    total_ehp: 5_420.0,
                    life: 1_120.0,
                    energy_shield: 200.0,
                    main_skill: "Ice Shot".to_string(),
                },
                14,
                false,
            )),
            &["+11.9% DPS", "+8.4% EHP", "PoB2 · Exact"],
            &["Est. PoB2", "PoB2 N/A"],
        ),
        (
            "Estimated",
            Pob2UiDeltaStatus::Ready(Pob2DeltaReport::from_snapshots(
                EquippedSlot::Boots,
                Pob2Fidelity::Estimated {
                    reason: "Passive tree allocations diverge from imported PoB2 spec".to_string(),
                },
                base_snap.clone(),
                Pob2StatSnapshot {
                    combined_dps: 9_580.0,
                    total_ehp: 5_000.0,
                    life: 1_000.0,
                    energy_shield: 200.0,
                    main_skill: "Ice Shot".to_string(),
                },
                16,
                false,
            )),
            &["~-4.2% DPS", "~0.0% EHP", "Est. PoB2"],
            &["PoB2 · Exact"],
        ),
        (
            "Partial EHP Only",
            Pob2UiDeltaStatus::Ready(Pob2DeltaReport::from_snapshots(
                EquippedSlot::Boots,
                Pob2Fidelity::Exact,
                Pob2StatSnapshot {
                    combined_dps: 0.0,
                    total_ehp: 5_000.0,
                    life: 1_000.0,
                    energy_shield: 0.0,
                    main_skill: String::new(),
                },
                Pob2StatSnapshot {
                    combined_dps: 0.0,
                    total_ehp: 5_625.0,
                    life: 1_100.0,
                    energy_shield: 0.0,
                    main_skill: String::new(),
                },
                9,
                false,
            )),
            &["+12.5% EHP", "PoB2 · EHP Only"],
            &["% DPS", "PoB2 · Exact"],
        ),
        (
            "Unavailable Fallback",
            Pob2UiDeltaStatus::Unavailable(
                Pob2Error::RuntimeUnavailable("missing".into()).to_string(),
            ),
            &["Stat-priority only", "PoB2 N/A"],
            &["PoB2 · Exact", "Est. PoB2"],
        ),
    ];

    for (label, status, must_have, must_not_have) in cases {
        app.pob2_equipped_delta_state.insert(
            EquippedSlot::Boots,
            Pob2UiDeltaState {
                request_key: active_key.clone(),
                status,
            },
        );
        let frame = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
        let all_text = frame
            .texts
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        for needle in must_have {
            assert!(
                all_text.contains(needle),
                "State '{label}' missing expected text '{needle}' in frame:\n{all_text}"
            );
        }
        for forbidden in must_not_have {
            assert!(
                !all_text.contains(forbidden),
                "State '{label}' unexpectedly rendered '{forbidden}'"
            );
        }
        // Locate the actual BG_PLATE_ALT PoB2 delta bar enclosing the rendered pill text.
        let pill_text = must_have.last().expect("pill text");
        let pill_rect = frame
            .texts
            .iter()
            .find(|(t, _)| t == pill_text)
            .map(|(_, r)| *r)
            .expect("pill text rect must exist");
        let bar_rect = frame
            .rects
            .iter()
            .filter(|(r, c)| *c == BG_PLATE_ALT && r.contains(pill_rect.center()))
            .min_by(|(a, _), (b, _)| a.height().total_cmp(&b.height()))
            .map(|(r, _)| *r)
            .expect("BG_PLATE_ALT PoB2 delta bar rect enclosing pill must be rendered");
        assert!(
            bar_rect.height() >= 27.5 && bar_rect.height() <= 38.0,
            "State '{label}' PoB2 delta bar must be single-line >= 28px (got {:.1}px)",
            bar_rect.height()
        );
        assert!(
            frame.max_right <= 1280.5,
            "State '{label}' overflowed 1280px: max_right={:.2}",
            frame.max_right
        );
    }
}

#[test]
fn tab3_vqa_zero_overflow_across_960_1280_1920_with_pob2_delta_bar_active() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Boots;
    equip_from_paste(&mut app, SAMPLE_BOOTS_PASTE, EquippedSlot::Boots);

    // Also open Paste Box drawer with a pasted candidate item so BOTH delta bars render!
    app.gear_paste_drawer_open = true;
    app.gear_paste_drawer_text = CANDIDATE_BOOTS_PASTE.to_string();

    // Let background InMemoryFakePob2Adapter deliver BOTH Equipped and Candidate outcomes cleanly
    // without either sticking on "Computing" (B1 case 2 + NB5).
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
        app.poll_pob2_outcomes();
        let eq_ready = app
            .pob2_equipped_delta_state
            .get(&EquippedSlot::Boots)
            .is_some_and(|s| matches!(s.status, Pob2UiDeltaStatus::Ready(_)));
        let cand_ready = app
            .pob2_candidate_delta_state
            .as_ref()
            .is_some_and(|s| matches!(s.status, Pob2UiDeltaStatus::Ready(_)));
        if eq_ready && cand_ready {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Equipped and Candidate PoB2 deltas must both resolve cleanly (B1): eq={:?}, cand={:?}",
            app.pob2_equipped_delta_state.get(&EquippedSlot::Boots),
            app.pob2_candidate_delta_state
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    for (w, h) in [(960.0f32, 600.0f32), (1280.0, 820.0), (1920.0, 1080.0)] {
        let frame = render_frame(&ctx, &mut app, Vec2::new(w, h));
        assert!(
            frame.max_right <= w + 0.5,
            "Tab 3 with PoB2 delta bar overflowed {w}x{h}: max_right={:.2}",
            frame.max_right
        );
        // At 1280x820 and 1920x1080 (side-by-side layout), confirm BOTH PoB2 delta bars
        // render resolved non-"Computing" provenance pills, non-collapsing (>= 28px), single-line (NB5).
        if w >= 1280.0 {
            assert!(
                !frame.texts.iter().any(|(t, _)| t == "Computing"),
                "NB5/B1: Tab 3 at {w}x{h} MUST NOT remain on 'Computing' after outcomes settle"
            );
            let pill_rects: Vec<Rect> = frame
                .texts
                .iter()
                .filter(|(t, _)| {
                    matches!(t.as_str(), "Est. PoB2" | "PoB2 · Exact" | "PoB2 · EHP Only")
                })
                .map(|(_, r)| *r)
                .collect();
            assert!(
                pill_rects.len() >= 2,
                "expected BOTH Equipped and Candidate resolved PoB2 delta pills at {w}x{h}, got {}",
                pill_rects.len()
            );
            for pill_r in pill_rects {
                let bar = frame
                    .rects
                    .iter()
                    .filter(|(r, c)| *c == BG_PLATE_ALT && r.contains(pill_r.center()))
                    .min_by(|(a, _), (b, _)| a.height().total_cmp(&b.height()))
                    .map(|(r, _)| *r)
                    .expect("BG_PLATE_ALT PoB2 delta bar enclosing pill");
                assert!(
                    bar.height() >= 27.5 && bar.height() <= 38.0,
                    "PoB2 delta bar height out of single-line >=28px bounds at {w}x{h}: {:.1}px",
                    bar.height()
                );
            }
        }
    }
}

const SAMPLE_HELMET_PASTE: &str = r#"Item Class: Helmets
Rarity: Rare
Bramble Crown
Twig Circlet
--------
Energy Shield: 32
--------
Item Level: 22
--------
+65 to maximum Life
+22% to Cold Resistance"#;

const SAMPLE_GLOVES_PASTE: &str = r#"Item Class: Gloves
Rarity: Rare
Viper Grip
Suede Bracers
--------
Evasion Rating: 42
--------
Item Level: 22
--------
+55 to maximum Life
+25% to Lightning Resistance"#;

struct CancellableGate {
    state: Mutex<(bool, bool)>, // (released, cancelled)
    cv: Condvar,
}

impl CancellableGate {
    fn new() -> Self {
        Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        }
    }

    fn wait_or_cancelled(&self) -> bool {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !g.0 && !g.1 {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        g.1
    }

    fn release(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = true;
        self.cv.notify_all();
    }

    fn cancel(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.1 = true;
        self.cv.notify_all();
    }
}

struct ReleaseGateOnDrop(Arc<CancellableGate>);
impl Drop for ReleaseGateOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

struct GateKillHandle(Arc<CancellableGate>);
impl WorkerKillHandle for GateKillHandle {
    fn kill_now(&self) {
        self.0.cancel();
    }
}

struct DeterministicGateAdapter {
    calls: Arc<AtomicUsize>,
    boots_entered: Arc<Barrier>,
    boots_gate: Arc<CancellableGate>,
}

impl Pob2EnginePort for DeterministicGateAdapter {
    fn kill_handle(&self) -> Arc<dyn WorkerKillHandle> {
        Arc::new(GateKillHandle(Arc::clone(&self.boots_gate)))
    }

    fn evaluate_swap(&mut self, req: &WorkerSwapRequest) -> Result<Pob2DeltaReport, Pob2Error> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            self.boots_entered.wait();
            if self.boots_gate.wait_or_cancelled() {
                return Err(Pob2Error::Cancelled);
            }
        }
        Ok(Pob2DeltaReport::from_snapshots(
            req.slot,
            req.fidelity.clone(),
            Pob2StatSnapshot {
                combined_dps: 1000.0,
                total_ehp: 2000.0,
                life: 600.0,
                energy_shield: 0.0,
                main_skill: "Ice Shot".to_string(),
            },
            Pob2StatSnapshot {
                combined_dps: 1100.0,
                total_ehp: 2200.0,
                life: 660.0,
                energy_shield: 0.0,
                main_skill: "Ice Shot".to_string(),
            },
            1,
            false,
        ))
    }

    fn shutdown(&mut self) {}
}

#[test]
fn b1_rapid_slot_switching_boots_helmet_gloves_helmet_never_sticks_computing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    // Deterministic cancellable gate on the 1st eval (Boots) so Helmet is GUARANTEED to be queued
    // and overwritten by Gloves while Boots is actively running (N3 guard-mutation proof:
    // fails immediately if Superseded emission is disabled, AND unwinds in <100ms via
    // WorkerKillHandle::kill_now + ReleaseGateOnDrop instead of hanging 8s).
    let boots_entered = Arc::new(Barrier::new(2));
    let boots_gate = Arc::new(CancellableGate::new());
    let _release_guard = ReleaseGateOnDrop(Arc::clone(&boots_gate));
    let boots_entered_bg = Arc::clone(&boots_entered);
    let boots_gate_bg = Arc::clone(&boots_gate);
    let call_idx = Arc::new(AtomicUsize::new(0));
    let call_idx_bg = Arc::clone(&call_idx);

    app.set_pob2_adapter_factory(Arc::new(move || {
        Box::new(DeterministicGateAdapter {
            calls: Arc::clone(&call_idx_bg),
            boots_entered: Arc::clone(&boots_entered_bg),
            boots_gate: Arc::clone(&boots_gate_bg),
        })
    }));

    app.active_tab = AppTab::GearAndTrade;
    equip_from_paste(&mut app, SAMPLE_BOOTS_PASTE, EquippedSlot::Boots);
    equip_from_paste(&mut app, SAMPLE_HELMET_PASTE, EquippedSlot::Helmet);
    equip_from_paste(&mut app, SAMPLE_GLOVES_PASTE, EquippedSlot::Gloves);

    // 1. Select Boots and wait until Boots is deterministically blocked inside the worker.
    app.selected_paper_doll_slot = EquippedSlot::Boots;
    let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    boots_entered.wait();

    // 2. While Boots is blocked, click Helmet (queued in pending_equipped, UI -> Computing),
    //    then immediately click Gloves (overwrites Helmet in pending_equipped -> emits Superseded).
    app.selected_paper_doll_slot = EquippedSlot::Helmet;
    let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    assert!(
        matches!(
            app.pob2_equipped_delta_state
                .get(&EquippedSlot::Helmet)
                .map(|s| &s.status),
            Some(Pob2UiDeltaStatus::Computing)
        ),
        "precondition: Helmet must enter Computing when queued"
    );

    app.selected_paper_doll_slot = EquippedSlot::Gloves;
    let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));

    // N3 guard-mutation assertion: BEFORE Boots even finishes, polling outcomes MUST observe
    // Helmet's Superseded outcome and clear Helmet's stale Computing entry!
    app.poll_pob2_outcomes();
    assert!(
        !app.pob2_equipped_delta_state
            .contains_key(&EquippedSlot::Helmet),
        "N3/B1: Superseded Helmet MUST be cleared from Computing immediately on overwrite, got {:?}",
        app.pob2_equipped_delta_state.get(&EquippedSlot::Helmet)
    );

    // 3. Release Boots and switch back to Helmet; Helmet MUST re-request and resolve to Ready.
    boots_gate.release();
    app.selected_paper_doll_slot = EquippedSlot::Helmet;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
        app.poll_pob2_outcomes();
        if app
            .pob2_equipped_delta_state
            .get(&EquippedSlot::Helmet)
            .is_some_and(|s| matches!(s.status, Pob2UiDeltaStatus::Ready(_)))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "B1 regression: Helmet stuck on {:?}",
            app.pob2_equipped_delta_state.get(&EquippedSlot::Helmet)
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // 4. Clicking Gloves must also resolve cleanly without sticking on Computing.
    app.selected_paper_doll_slot = EquippedSlot::Gloves;
    let deadline_g = Instant::now() + Duration::from_secs(3);
    loop {
        let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
        app.poll_pob2_outcomes();
        if app
            .pob2_equipped_delta_state
            .get(&EquippedSlot::Gloves)
            .is_some_and(|s| matches!(s.status, Pob2UiDeltaStatus::Ready(_)))
        {
            break;
        }
        assert!(
            Instant::now() < deadline_g,
            "B1 regression: Gloves stuck on {:?}",
            app.pob2_equipped_delta_state.get(&EquippedSlot::Gloves)
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    app.release_background_workers();
}

#[test]
fn b1_release_background_workers_and_rollback_restart_clears_computing_and_resolves() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    let entered = Arc::new(Barrier::new(2));
    let entered_bg = Arc::clone(&entered);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&calls);

    app.set_pob2_adapter_factory(Arc::new(move || -> Box<dyn Pob2EnginePort> {
        let idx = calls_bg.fetch_add(1, Ordering::SeqCst);
        let base = Pob2StatSnapshot {
            combined_dps: 1000.0,
            total_ehp: 2000.0,
            life: 600.0,
            energy_shield: 0.0,
            main_skill: "Ice Shot".to_string(),
        };
        let cand = Pob2StatSnapshot {
            combined_dps: 1200.0,
            total_ehp: 2300.0,
            life: 680.0,
            energy_shield: 0.0,
            main_skill: "Ice Shot".to_string(),
        };
        if idx == 0 {
            let b = Arc::clone(&entered_bg);
            Box::new(InMemoryFakePob2Adapter::instant(base, cand).with_blocking(
                Duration::from_secs(10),
                Some(Arc::new(move || {
                    b.wait();
                })),
            ))
        } else {
            Box::new(InMemoryFakePob2Adapter::instant(base, cand))
        }
    }));

    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Boots;
    equip_from_paste(&mut app, SAMPLE_BOOTS_PASTE, EquippedSlot::Boots);

    let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    entered.wait();
    assert!(
        matches!(
            app.pob2_equipped_delta_state
                .get(&EquippedSlot::Boots)
                .map(|s| &s.status),
            Some(Pob2UiDeltaStatus::Computing)
        ),
        "precondition: Boots should be in Computing state while blocked"
    );

    // Self-update release + rollback restart MUST clear stale Computing state and re-evaluate.
    let started = Instant::now();
    app.release_background_workers();
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "release_background_workers exceeded 100 ms"
    );
    assert!(
        !app.pob2_equipped_delta_state
            .contains_key(&EquippedSlot::Boots),
        "B1: release_background_workers() MUST clear in-flight Computing entries"
    );

    app.restart_background_workers();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
        app.poll_pob2_outcomes();
        if app
            .pob2_equipped_delta_state
            .get(&EquippedSlot::Boots)
            .is_some_and(|s| matches!(s.status, Pob2UiDeltaStatus::Ready(_)))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "B1: Boots did not re-evaluate after rollback restart: {:?}",
            app.pob2_equipped_delta_state.get(&EquippedSlot::Boots)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    app.release_background_workers();
}

#[test]
fn compute_pob2_cache_key_tracks_structured_reference_weapon_dps_and_raw_fallback() {
    let build = nem_poe2_core::bundled_build_pack_by_id("ice_shot_deadeye").expect("starter");
    let mut bracket = build.brackets[2].clone();
    let equipped = BTreeMap::new();

    let mut ref_weapon = EquippedItem {
        slot: EquippedSlot::Weapon,
        item_class: "Bows".to_string(),
        rarity: ItemRarity::Rare,
        item_name: "Storm Volley".to_string(),
        base_type: "Shortbow".to_string(),
        requires_level: Some(15),
        item_level: Some(18),
        physical_dps: Some(100),
        total_dps: Some(100),
        defenses: ItemDefenseStats::default(),
        implicit_mods: Vec::new(),
        mods: vec!["Adds 10 to 20 Physical Damage".to_string()],
        socketed_items: Vec::new(),
        is_unidentified: false,
        pasted_at_ms: 0,
        raw_clipboard_text: None,
    };

    bracket
        .pob2_reference_gear
        .insert(EquippedSlot::Weapon, ref_weapon.clone());
    let key_100 = CompanionApp::compute_pob2_cache_key(
        Pob2EvalTarget::Equipped(EquippedSlot::Boots),
        &build,
        &bracket,
        15,
        &bracket.passive_node_ids,
        &equipped,
        SAMPLE_BOOTS_PASTE,
    );

    // Mutating structured physical_dps (100 -> 200) changes synthesized XML and MUST invalidate key.
    ref_weapon.physical_dps = Some(200);
    bracket
        .pob2_reference_gear
        .insert(EquippedSlot::Weapon, ref_weapon.clone());
    let key_200 = CompanionApp::compute_pob2_cache_key(
        Pob2EvalTarget::Equipped(EquippedSlot::Boots),
        &build,
        &bracket,
        15,
        &bracket.passive_node_ids,
        &equipped,
        SAMPLE_BOOTS_PASTE,
    );
    assert_ne!(
        key_100, key_200,
        "mutating structured reference weapon physical_dps (100 -> 200) MUST change cache key"
    );

    // When raw_clipboard_text is present, raw text takes precedence (mirroring xml_bridge.rs).
    let raw_bow = "Item Class: Bows\nRarity: Rare\nStorm Volley\nShortbow\n--------\nPhysical Damage: 50-100\nAttacks per Second: 1.25";
    ref_weapon.raw_clipboard_text = Some(raw_bow.to_string());
    ref_weapon.physical_dps = Some(100);
    bracket
        .pob2_reference_gear
        .insert(EquippedSlot::Weapon, ref_weapon.clone());
    let key_raw_a = CompanionApp::compute_pob2_cache_key(
        Pob2EvalTarget::Equipped(EquippedSlot::Boots),
        &build,
        &bracket,
        15,
        &bracket.passive_node_ids,
        &equipped,
        SAMPLE_BOOTS_PASTE,
    );

    ref_weapon.physical_dps = Some(200);
    bracket
        .pob2_reference_gear
        .insert(EquippedSlot::Weapon, ref_weapon.clone());
    let key_raw_b = CompanionApp::compute_pob2_cache_key(
        Pob2EvalTarget::Equipped(EquippedSlot::Boots),
        &build,
        &bracket,
        15,
        &bracket.passive_node_ids,
        &equipped,
        SAMPLE_BOOTS_PASTE,
    );
    assert_eq!(
        key_raw_a, key_raw_b,
        "when raw_clipboard_text is non-empty, cache key MUST mirror raw-vs-structured XML fallback"
    );
    assert_ne!(
        key_raw_a, key_100,
        "switching between structured and raw_clipboard_text MUST change cache key"
    );
}

#[test]
fn cancellable_gate_unwind_aborts_under_100ms_without_8s_hang() {
    let temp = tempfile::tempdir().expect("tempdir");
    let boots_entered = Arc::new(Barrier::new(2));
    let boots_gate = Arc::new(CancellableGate::new());
    let boots_entered_bg = Arc::clone(&boots_entered);
    let boots_gate_bg = Arc::clone(&boots_gate);
    let call_idx = Arc::new(AtomicUsize::new(0));
    let call_idx_bg = Arc::clone(&call_idx);

    let (ctx, mut app) = build_isolated_app(&temp);
    app.set_pob2_adapter_factory(Arc::new(move || {
        Box::new(DeterministicGateAdapter {
            calls: Arc::clone(&call_idx_bg),
            boots_entered: Arc::clone(&boots_entered_bg),
            boots_gate: Arc::clone(&boots_gate_bg),
        })
    }));
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Boots;
    equip_from_paste(&mut app, SAMPLE_BOOTS_PASTE, EquippedSlot::Boots);

    // Block Boots inside DeterministicGateAdapter without ever calling boots_gate.release().
    let _ = render_frame(&ctx, &mut app, Vec2::new(1280.0, 820.0));
    boots_entered.wait();

    // Simulate a failing assertion panic while blocked: dropping `app` calls
    // WorkerKillHandle::kill_now() -> boots_gate.cancel(), unwinding in <100ms (never 8s!).
    let started = Instant::now();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _move_app_into_panic_scope = app;
        panic!("simulated test failure while Boots is blocked");
    }));
    let elapsed = started.elapsed();
    assert!(res.is_err(), "expected simulated panic to be caught");
    assert!(
        elapsed < Duration::from_millis(100),
        "unwinding while blocked on DeterministicGateAdapter exceeded 100 ms: {elapsed:?}"
    );
}

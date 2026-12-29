//! Visual Equipped Gear True PoE 2 Paper-Doll & Direct Trade2 Centerpiece (`Tab 3: 3. Gear & Trade`).
//!
//! 1:1 `egui` implementation of `3. Designer`'s `v0.3.3` Paper Doll Geometry & Token Spec:
//! - Compact 1-row Telemetry Strip (`54px` tall): Character + Spec Pill, 4 mini Resistance bars,
//!   `EQUIPPED / LIFE / WPN DPS` chips, and `Paste Item (Ctrl+V)` cyan CTA.
//! - Left Pane (`656px` at `1280px`): Deterministic `620 × 516` mirror-symmetric coordinate canvas
//!   with responsive scale `s = (avail_w / 620.0).min(avail_h / 516.0).clamp(0.78, 1.15)`, synced
//!   notched `[I]`/`[II]` Weapon Set swap tabs, 64 embedded dark-fantasy transparent RGBA PNG icons
//!   (2-tier dynamic build/Act weapon swap + dual-wield Off Hand horizontal flip), and ZERO in-slot buttons.
//! - Right Pane: Full-height Slot Inspector & Trade2 with icon hero, prominent `#FF6A00` Trade2 CTA,
//!   secondary actions (`Paste to <Slot>`, `Copy Trade2 URL`, `Clear Slot`), Trade Query Meta Strip,
//!   Equipped Item Card with green `✓` priority matches, and Build Stat Priorities card.

use std::collections::BTreeMap;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, Ui, pos2, vec2,
};
use nem_poe2_core::{
    EquippedGearTotals, EquippedItem, EquippedSlot, EquippedSlotEvaluation, GearEvaluationSummary,
    GearSlotPriority, ItemRarity, LevelBracket, NeverSinkStrictness, ResistanceKind, SessionEvent,
    SlotUpgradeGrade, Trade2Status, WeaponSet, aggregate_equipped_totals_for_weapon_set,
    is_generic_elemental_resistance_priority, normalize_stat_phrase, resolve_trade2_stat_id,
};

use crate::app::{CompanionApp, now_unix_ms};
use crate::paper_doll_icons::{
    PaperDollIconKey, fit_aspect_rect, resolve_slot_icon_key, slot_icon_uv,
};
use crate::theme::{self, GOLD, GOLD_SOFT, GREEN, GREEN_SOFT, RED, RED_SOFT};

// ---------------------------------------------------------------------------
// Exact `egui-Paper-Doll-Geometry-Spec.md` v0.3.3 Visual Tokens
// ---------------------------------------------------------------------------

const PANEL_BG: Color32 = Color32::from_rgb(0x0B, 0x10, 0x1A);
const PANEL_HEADER_BG: Color32 = Color32::from_rgb(0x0D, 0x13, 0x20);
pub const PAPER_DOLL_STAGE_BG: Color32 = Color32::from_rgb(0x08, 0x0C, 0x14);
const PANEL_BORDER: Color32 = Color32::from_rgb(0x23, 0x30, 0x4A);
const PANEL_BORDER_HI: Color32 = Color32::from_rgb(0x34, 0x47, 0x6B);
const PLATE_BG: Color32 = Color32::from_rgb(0x11, 0x18, 0x27);
const WELL_BG: Color32 = Color32::from_rgb(0x09, 0x0D, 0x15);
const WELL_HOVER: Color32 = Color32::from_rgb(0x14, 0x1E, 0x30);
const EMPTY_BORDER: Color32 = Color32::from_rgb(0x1A, 0x23, 0x36);
const HOVER_BORDER: Color32 = Color32::from_rgb(0x3E, 0x54, 0x7A);
const CHARM_FRAME_BG: Color32 = Color32::from_rgb(0x0A, 0x0F, 0x1A);
const CHARM_FRAME_BORDER: Color32 = Color32::from_rgb(0x2A, 0x38, 0x54);
const META_WELL_BORDER: Color32 = Color32::from_rgb(0x1B, 0x24, 0x36);

const TXT_PRIMARY: Color32 = Color32::from_rgb(0xED, 0xF2, 0xFA);
const TXT_MUTED: Color32 = Color32::from_rgb(0x8F, 0xA1, 0xBE);
const TXT_DIM: Color32 = Color32::from_rgb(0x5A, 0x6B, 0x86);
const TXT_EMPTY: Color32 = Color32::from_rgb(0x3D, 0x4D, 0x68);
const TXT_MOD: Color32 = Color32::from_rgb(0xB8, 0xC9, 0xE8);

const ACCENT_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x6A, 0x00);
const ACCENT_ORANGE_DARK_TXT: Color32 = Color32::from_rgb(0x08, 0x0C, 0x14);
const ACCENT_CYAN: Color32 = Color32::from_rgb(0x1C, 0xC8, 0xEE);
const ACCENT_CYAN_TXT: Color32 = Color32::from_rgb(0x7D, 0xE6, 0xFC);
const ACCENT_GREEN_TXT: Color32 = Color32::from_rgb(0x86, 0xEF, 0xAC);

const RARITY_RARE: Color32 = Color32::from_rgb(0xE6, 0xC1, 0x67);
const RARITY_RARE_NAME: Color32 = Color32::from_rgb(0xF7, 0xDF, 0xA0);
const RARITY_UNIQUE: Color32 = Color32::from_rgb(0xD9, 0x77, 0x36);
const RARITY_UNIQUE_NAME: Color32 = Color32::from_rgb(0xFD, 0xBA, 0x74);
const RARITY_MAGIC: Color32 = Color32::from_rgb(0x7A, 0xA2, 0xF7);
const RARITY_MAGIC_NAME: Color32 = Color32::from_rgb(0xBF, 0xDB, 0xFE);

/// Canonical unscaled Paper Doll canvas width (`egui-Paper-Doll-Geometry-Spec.md` Section 2).
pub const PAPER_DOLL_CANVAS_WIDTH: f32 = 620.0;
/// Canonical unscaled Paper Doll canvas height (`egui-Paper-Doll-Geometry-Spec.md` Section 2).
pub const PAPER_DOLL_CANVAS_HEIGHT: f32 = 516.0;
/// Minimum responsive scale factor for narrow windows (`960x600`).
pub const PAPER_DOLL_MIN_SCALE: f32 = 0.78;
/// Maximum responsive scale factor for wide windows.
pub const PAPER_DOLL_MAX_SCALE: f32 = 1.15;

/// Computes the exact responsive scale factor `s` from Section 2 of the spec.
pub fn compute_paper_doll_scale(avail_w: f32, avail_h: f32) -> f32 {
    (avail_w / PAPER_DOLL_CANVAS_WIDTH)
        .min(avail_h / PAPER_DOLL_CANVAS_HEIGHT)
        .clamp(PAPER_DOLL_MIN_SCALE, PAPER_DOLL_MAX_SCALE)
}

/// Exact deterministic geometry of the `v0.3.3` Designer Paper Doll inside `stage_rect`.
#[derive(Debug, Clone)]
pub struct PaperDollLayout {
    pub stage_rect: Rect,
    pub canvas_rect: Rect,
    pub scale: f32,
    pub main_hand_tabs: [Rect; 2],
    pub off_hand_tabs: [Rect; 2],
    pub charm_strip_rect: Rect,
    pub slot_rects: BTreeMap<EquippedSlot, Rect>,
}

impl PaperDollLayout {
    /// Returns the exact bounding rect of `slot` in this layout, if currently visible.
    pub fn rect_of(&self, slot: EquippedSlot) -> Option<Rect> {
        self.slot_rects.get(&slot).copied()
    }
}

/// Computes the 100% mirror-symmetric `620 × 516` coordinate canvas centered inside
/// `stage_rect` from exact Section 2 `(x, y, w, h)` offsets multiplied by `scale`.
pub fn compute_paper_doll_layout(stage_rect: Rect, weapon_set: WeaponSet) -> PaperDollLayout {
    let pad_x = ((stage_rect.width() - PAPER_DOLL_CANVAS_WIDTH).max(0.0) * 0.5).min(17.0);
    let pad_y = ((stage_rect.height() - PAPER_DOLL_CANVAS_HEIGHT).max(0.0) * 0.5).min(12.0);
    let avail_w = (stage_rect.width() - 2.0 * pad_x).max(0.0);
    let avail_h = (stage_rect.height() - 2.0 * pad_y).max(0.0);
    let scale = compute_paper_doll_scale(avail_w, avail_h);
    let canvas_w = PAPER_DOLL_CANVAS_WIDTH * scale;
    let canvas_h = PAPER_DOLL_CANVAS_HEIGHT * scale;
    let canvas_rect = Rect::from_center_size(stage_rect.center(), vec2(canvas_w, canvas_h));
    let origin = canvas_rect.min;

    let rect_at = |x: f32, y: f32, w: f32, h: f32| -> Rect {
        Rect::from_min_size(
            origin + vec2(x * scale, y * scale),
            vec2(w * scale, h * scale),
        )
    };

    // Exact symmetric coordinates from Section 2 (Center Axis CX = 310.0):
    let main_hand_tabs = [
        rect_at(34.0, 4.0, 44.0, 22.0),
        rect_at(82.0, 4.0, 44.0, 22.0),
    ];
    let off_hand_tabs = [
        rect_at(494.0, 4.0, 44.0, 22.0),
        rect_at(542.0, 4.0, 44.0, 22.0),
    ];

    let charm_strip_rect = rect_at(204.0, 418.0, 212.0, 76.0);

    let mut slot_rects = BTreeMap::new();
    slot_rects.insert(
        weapon_set.main_hand_slot(),
        rect_at(12.0, 26.0, 136.0, 272.0),
    );
    slot_rects.insert(
        weapon_set.off_hand_slot(),
        rect_at(472.0, 26.0, 136.0, 272.0),
    );
    slot_rects.insert(EquippedSlot::Helmet, rect_at(248.0, 26.0, 124.0, 104.0));
    slot_rects.insert(
        EquippedSlot::BodyArmour,
        rect_at(248.0, 140.0, 124.0, 158.0),
    );
    slot_rects.insert(EquippedSlot::Amulet, rect_at(382.0, 140.0, 78.0, 74.0));
    slot_rects.insert(EquippedSlot::Ring1, rect_at(160.0, 224.0, 78.0, 74.0));
    slot_rects.insert(EquippedSlot::Ring2, rect_at(382.0, 224.0, 78.0, 74.0));
    slot_rects.insert(EquippedSlot::Gloves, rect_at(122.0, 308.0, 116.0, 88.0));
    slot_rects.insert(EquippedSlot::Belt, rect_at(248.0, 308.0, 124.0, 58.0));
    slot_rects.insert(EquippedSlot::Boots, rect_at(382.0, 308.0, 116.0, 88.0));
    slot_rects.insert(EquippedSlot::LifeFlask, rect_at(122.0, 406.0, 72.0, 98.0));
    slot_rects.insert(EquippedSlot::Charm1, rect_at(209.0, 423.0, 64.0, 66.0));
    slot_rects.insert(EquippedSlot::Charm2, rect_at(278.0, 423.0, 64.0, 66.0));
    slot_rects.insert(EquippedSlot::Charm3, rect_at(347.0, 423.0, 64.0, 66.0));
    slot_rects.insert(EquippedSlot::ManaFlask, rect_at(426.0, 406.0, 72.0, 98.0));

    PaperDollLayout {
        stage_rect,
        canvas_rect,
        scale,
        main_hand_tabs,
        off_hand_tabs,
        charm_strip_rect,
        slot_rects,
    }
}

/// Renders **`3. Gear & Trade`** (`AppTab::GearAndTrade`) with 1:1 fidelity to
/// `egui-Paper-Doll-Geometry-Spec.md` and `PoE2-Paper-Doll-Mixed-1280x820.png`.
pub fn render_gear_and_trade_tab(app: &mut CompanionApp, ui: &mut Ui, ctx: &egui::Context) {
    let Some(active_build) = app.session.active_build().cloned() else {
        crate::tabs::render_empty_builds_card(app, ui);
        return;
    };
    app.selected_bracket_idx = active_build.clamp_bracket_index(app.selected_bracket_idx);
    let Some(bracket) = active_build.brackets.get(app.selected_bracket_idx).cloned() else {
        ui.label("No level bracket available for this build.");
        return;
    };

    let active_weapon_set = app.active_weapon_set();
    let equipped_map: BTreeMap<EquippedSlot, EquippedItem> = app
        .session
        .active_equipped_gear()
        .cloned()
        .unwrap_or_default();
    let totals = aggregate_equipped_totals_for_weapon_set(&equipped_map, active_weapon_set);
    let gear_eval = app
        .session
        .evaluate_active_equipped_gear(Some(app.selected_bracket_idx));

    // Pre-resolve icon keys & upload TextureHandles for all 15 visible slots + inspector hero.
    let visible_slots = EquippedSlot::visible_for_weapon_set(active_weapon_set);
    let mut slot_icons: BTreeMap<EquippedSlot, (PaperDollIconKey, Option<TextureHandle>)> =
        BTreeMap::new();
    for slot in visible_slots {
        let eq = equipped_map.get(&slot);
        let key = resolve_slot_icon_key(slot, eq, Some(&bracket), Some(&active_build));
        let handle = app
            .paper_doll_icons
            .get_or_load(ctx, key, eq.is_some())
            .cloned();
        slot_icons.insert(slot, (key, handle));
    }
    let selected_slot = app.selected_paper_doll_slot;
    let selected_eq = equipped_map.get(&selected_slot);
    let selected_icon_key = resolve_slot_icon_key(
        selected_slot,
        selected_eq,
        Some(&bracket),
        Some(&active_build),
    );
    let selected_icon_handle = app
        .paper_doll_icons
        .get_or_load(ctx, selected_icon_key, selected_eq.is_some())
        .cloned();

    let mut do_paste_clipboard: Option<Option<EquippedSlot>> = None;
    let mut do_drawer_parse: Option<(String, Option<EquippedSlot>)> = None;
    let mut do_clear_all = false;
    let mut do_clear_slot: Option<EquippedSlot> = None;
    let mut do_trade_slot: Option<EquippedSlot> = None;
    let mut do_copy_trade_url: Option<EquippedSlot> = None;
    let mut do_trade_unique: Option<String> = None;
    let mut select_slot_req: Option<EquippedSlot> = None;
    let mut switch_weapon_set_req: Option<WeaponSet> = None;
    let mut select_ns_strictness_req: Option<NeverSinkStrictness> = None;
    let mut deploy_neversink_req = false;
    let mut toggle_batch_paste_req = false;
    let mut load_pob2_gear_req = false;
    let mut open_edit_ladder_req = false;
    let mut toggle_instant_buyout_req = false;

    let flex_target = app.active_resistance_flex_target();
    let has_pob2_gear = app
        .session
        .pob2_reference_gear_for(&active_build.id, app.selected_bracket_idx)
        .is_some();
    let batch_paste_on = app.batch_paste.is_enabled();
    let batch_paste_remaining_s =
        (app.batch_paste.remaining_idle_ms(now_unix_ms()) / 1000).min(120);

    let raw_avail_w = ui.available_width().floor();
    let avail_w = raw_avail_w.max(240.0);
    ui.set_max_width(avail_w);

    // -----------------------------------------------------------------------
    // 1. RESPONSIVE 3-ZONE PAPER DOLL + RIGHT INSPECTOR (`03-Design.md` width math):
    //    Stats & resistances live in the persistent Left Command Rail.
    //    - Side-by-side at >= 860px (1280x820: 636px doll [scale 1.00 >= 0.96] + 10px + right;
    //      960x600 collapsed rail: 500px doll [scale >= 0.78] + 10px + 378px right)
    //    - Stacked cleanly below 860px (960x600 expanded rail: 720px unclipped doll above inspector)
    // -----------------------------------------------------------------------
    let side_by_side = avail_w >= 860.0;
    let split_gap = 10.0_f32;
    let left_w = if side_by_side {
        if avail_w >= 1000.0 {
            636.0_f32.min((avail_w - split_gap - 340.0).max(496.0))
        } else {
            500.0_f32.min((avail_w - split_gap - 340.0).max(494.0))
        }
    } else {
        avail_w
    };
    let right_w = if side_by_side {
        (avail_w - split_gap - left_w).floor().max(280.0)
    } else {
        avail_w
    };

    let stage_w = (left_w - 2.0).max(458.0);
    let min_scale_for_w =
        ((stage_w - 8.0) / PAPER_DOLL_CANVAS_WIDTH).clamp(PAPER_DOLL_MIN_SCALE, 1.0);
    let desired_stage_h = (PAPER_DOLL_CANVAS_HEIGHT * min_scale_for_w + 16.0).ceil();
    let avail_workspace_h = (ui.available_height() - 4.0).max(0.0);
    let stage_h = if side_by_side {
        (avail_workspace_h - 42.0).max(desired_stage_h).min(560.0)
    } else {
        desired_stage_h
    };
    let panel_min_h = 40.0 + stage_h + 2.0;

    let render_doll_pane = |ui: &mut Ui,
                            pane_w: f32,
                            switch_ws: &mut Option<WeaponSet>,
                            select_slot: &mut Option<EquippedSlot>,
                            do_paste: &mut Option<Option<EquippedSlot>>,
                            toggle_batch: &mut bool,
                            load_pob2: &mut bool| {
        ui.set_width(pane_w);
        ui.set_max_width(pane_w);
        Frame::new()
            .fill(PANEL_BG)
            .stroke(Stroke::new(1.0, PANEL_BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                let inner_w = (pane_w - 2.0).max(200.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.y = 0.0;

                render_doll_panel_header(
                    ui,
                    inner_w,
                    active_weapon_set,
                    batch_paste_on,
                    batch_paste_remaining_s,
                    has_pob2_gear,
                    do_paste,
                    toggle_batch,
                    load_pob2,
                );

                let (stage_rect, _) =
                    ui.allocate_exact_size(vec2(inner_w, stage_h), Sense::hover());
                let layout = compute_paper_doll_layout(stage_rect, active_weapon_set);

                paint_doll_stage_backdrop(ui.painter(), stage_rect, &layout);

                render_weapon_set_tabs(
                    ui,
                    "mh_swap",
                    layout.main_hand_tabs,
                    layout.scale,
                    active_weapon_set,
                    equipped_map.contains_key(&EquippedSlot::Weapon),
                    equipped_map.contains_key(&EquippedSlot::Weapon2),
                    switch_ws,
                );
                render_weapon_set_tabs(
                    ui,
                    "oh_swap",
                    layout.off_hand_tabs,
                    layout.scale,
                    active_weapon_set,
                    equipped_map.contains_key(&EquippedSlot::Offhand),
                    equipped_map.contains_key(&EquippedSlot::Offhand2),
                    switch_ws,
                );

                for (&slot, &slot_rect) in &layout.slot_rects {
                    let (icon_key, tex_opt) = slot_icons
                        .get(&slot)
                        .cloned()
                        .unwrap_or((PaperDollIconKey::SlotHelmet, None));
                    render_designer_doll_slot(
                        ui,
                        slot_rect,
                        layout.scale,
                        slot,
                        selected_slot == slot,
                        equipped_map.get(&slot),
                        gear_eval.evaluations.iter().find(|e| e.slot == slot),
                        icon_key,
                        tex_opt.as_ref(),
                        select_slot,
                    );
                }
            });
    };

    if side_by_side {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = split_gap;

            ui.allocate_ui_with_layout(
                vec2(left_w, panel_min_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    render_doll_pane(
                        ui,
                        left_w,
                        &mut switch_weapon_set_req,
                        &mut select_slot_req,
                        &mut do_paste_clipboard,
                        &mut toggle_batch_paste_req,
                        &mut load_pob2_gear_req,
                    );
                },
            );

            ui.allocate_ui_with_layout(
                vec2(right_w, panel_min_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    ui.set_max_width(right_w);
                    render_selected_slot_inspector(
                        app,
                        ui,
                        right_w,
                        panel_min_h,
                        &bracket,
                        &equipped_map,
                        &totals,
                        &gear_eval,
                        active_weapon_set,
                        flex_target,
                        selected_icon_key,
                        selected_icon_handle.as_ref(),
                        &mut switch_weapon_set_req,
                        &mut select_slot_req,
                        &mut do_paste_clipboard,
                        &mut do_drawer_parse,
                        &mut do_clear_slot,
                        &mut do_clear_all,
                        &mut do_trade_slot,
                        &mut do_copy_trade_url,
                        &mut do_trade_unique,
                        &mut select_ns_strictness_req,
                        &mut deploy_neversink_req,
                        &mut open_edit_ladder_req,
                        &mut toggle_instant_buyout_req,
                    );
                },
            );
        });
    } else {
        render_doll_pane(
            ui,
            left_w,
            &mut switch_weapon_set_req,
            &mut select_slot_req,
            &mut do_paste_clipboard,
            &mut toggle_batch_paste_req,
            &mut load_pob2_gear_req,
        );
        ui.add_space(10.0);
        render_selected_slot_inspector(
            app,
            ui,
            right_w,
            360.0,
            &bracket,
            &equipped_map,
            &totals,
            &gear_eval,
            active_weapon_set,
            flex_target,
            selected_icon_key,
            selected_icon_handle.as_ref(),
            &mut switch_weapon_set_req,
            &mut select_slot_req,
            &mut do_paste_clipboard,
            &mut do_drawer_parse,
            &mut do_clear_slot,
            &mut do_clear_all,
            &mut do_trade_slot,
            &mut do_copy_trade_url,
            &mut do_trade_unique,
            &mut select_ns_strictness_req,
            &mut deploy_neversink_req,
            &mut open_edit_ladder_req,
            &mut toggle_instant_buyout_req,
        );
    }

    // Apply deferred actions cleanly outside borrow scopes.
    if let Some(ws) = switch_weapon_set_req {
        app.set_active_weapon_set(ws);
    }
    if let Some(slot) = select_slot_req {
        if let Some(ws) = slot.weapon_set()
            && ws != app.active_weapon_set()
        {
            app.set_active_weapon_set(ws);
        }
        app.selected_paper_doll_slot = slot;
    }
    if let Some((raw, target)) = do_drawer_parse {
        app.sync_selected_paper_doll_slot_to_active_weapon_set();
        let outcome = app.paste_equipped_gear_from_text_with_selected(
            raw,
            target,
            Some(app.selected_paper_doll_slot),
        );
        if !outcome.equipped_slots.is_empty() {
            app.gear_paste_drawer_text.clear();
            if outcome.equipped_slots.len() == 1 {
                let equipped_slot = outcome.equipped_slots[0].0;
                if let Some(ws) = equipped_slot.weapon_set()
                    && ws != app.active_weapon_set()
                {
                    app.set_active_weapon_set(ws);
                }
                app.selected_paper_doll_slot = equipped_slot;
            }
        }
    } else if let Some(target) = do_paste_clipboard {
        if let Some(slot) = target {
            if let Some(ws) = slot.weapon_set()
                && ws != app.active_weapon_set()
            {
                app.set_active_weapon_set(ws);
            }
            app.selected_paper_doll_slot = slot;
            app.paste_equipped_gear_from_clipboard(Some(slot));
        } else {
            match (app.clipboard_reader)() {
                Ok(text) => {
                    let _ = app.paste_equipped_gear_smart_on_paper_doll(text);
                }
                Err(err) => {
                    app.last_gear_paste_feedback = Some((err.clone(), true));
                    app.set_toast(err, true);
                }
            }
        }
    } else if let Some(slot) = do_clear_slot {
        app.dispatch_session_event(SessionEvent::ClearEquippedSlot { slot });
        app.set_toast(format!("Cleared {} slot.", slot.display_name()), false);
    } else if do_clear_all {
        app.dispatch_session_event(SessionEvent::ClearAllEquippedGear);
        app.set_toast("Cleared all equipped gear for this build.", false);
    } else if let Some(slot) = do_trade_slot {
        app.launch_trade2_equipped_slot_search(slot);
    } else if let Some(slot) = do_copy_trade_url {
        let _ = app.copy_trade2_url_for_equipped_slot(ctx, slot);
    } else if let Some(uniq) = do_trade_unique {
        app.launch_trade2_unique_search(&uniq);
    }
    if let Some(strictness) = select_ns_strictness_req {
        app.select_neversink_strictness(strictness);
    }
    if deploy_neversink_req {
        app.deploy_neversink_filter_now(ctx);
    }
    if toggle_batch_paste_req {
        app.toggle_batch_paste(now_unix_ms());
    }
    if load_pob2_gear_req {
        app.request_load_pob2_reference_gear();
    }
    if open_edit_ladder_req {
        app.open_edit_stage_drawer(app.selected_bracket_idx);
    }
    if toggle_instant_buyout_req {
        app.toggle_trade2_instant_buyout_only();
    }
}

// ---------------------------------------------------------------------------
// 2. Left Pane: Paper Doll Header, Stage Backdrop, Weapon Tabs & 15 Icon Slots
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_doll_panel_header(
    ui: &mut Ui,
    width: f32,
    active_weapon_set: WeaponSet,
    batch_paste_on: bool,
    batch_paste_remaining_s: u64,
    has_pob2_gear: bool,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    toggle_batch_paste_req: &mut bool,
    load_pob2_gear_req: &mut bool,
) {
    let (header_rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        header_rect,
        CornerRadius {
            nw: 9,
            ne: 9,
            sw: 0,
            se: 0,
        },
        PANEL_HEADER_BG,
    );
    painter.line_segment(
        [header_rect.left_bottom(), header_rect.right_bottom()],
        Stroke::new(1.0, PANEL_BORDER),
    );

    let compact = width < 560.0;
    let inner = header_rect.shrink2(vec2(10.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_width(inner.width());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new("YOUR GEAR")
                    .strong()
                    .size(11.0)
                    .color(ACCENT_ORANGE),
            );
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 36))
                .stroke(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 115),
                ))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("Set {}", active_weapon_set.label()))
                            .monospace()
                            .size(10.5)
                            .color(RARITY_UNIQUE_NAME),
                    );
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;

                // Paste (Ctrl+V) cyan CTA.
                let paste_lbl = if compact {
                    "Paste"
                } else {
                    "Paste (Ctrl+V)"
                };
                let paste_btn = egui::Button::new(
                    RichText::new(paste_lbl)
                        .strong()
                        .size(10.5)
                        .color(ACCENT_CYAN_TXT),
                )
                .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
                .stroke(Stroke::new(1.0, ACCENT_CYAN))
                .corner_radius(CornerRadius::same(5))
                .min_size(vec2(0.0, 24.0));
                if ui
                    .add(paste_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(
                        "Read PoE 2 Ctrl+C / Alt+Ctrl+C item tooltip(s) from clipboard (100% local)",
                    )
                    .clicked()
                {
                    *do_paste_clipboard = Some(None);
                }

                // Auto-pausing Batch Paste ON/OFF toggle.
                let batch_lbl = if batch_paste_on {
                    if compact {
                        "Batch: ON"
                    } else {
                        "Batch Paste: ON"
                    }
                } else if compact {
                    "Batch: OFF"
                } else {
                    "Batch Paste: OFF"
                };
                let batch_btn = egui::Button::new(
                    RichText::new(batch_lbl)
                        .strong()
                        .size(10.5)
                        .color(if batch_paste_on {
                            ACCENT_GREEN_TXT
                        } else {
                            TXT_MUTED
                        }),
                )
                .fill(if batch_paste_on { GREEN_SOFT } else { WELL_BG })
                .stroke(Stroke::new(
                    1.0,
                    if batch_paste_on { GREEN } else { PANEL_BORDER },
                ))
                .corner_radius(CornerRadius::same(5))
                .min_size(vec2(0.0, 24.0));
                let batch_tip = if batch_paste_on {
                    format!(
                        "Batch Paste ON ({batch_paste_remaining_s}s idle timeout) — press Ctrl+C on items in PoE 2; auto-pauses on leaving Gear & Trade or after 2 min idle"
                    )
                } else {
                    "Toggle Batch Paste Mode ON to equip each item you Ctrl+C in PoE 2 automatically (ignores current clipboard, auto-pauses on tab leave or 2 min idle)".to_string()
                };
                if ui
                    .add(batch_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(batch_tip)
                    .clicked()
                {
                    *toggle_batch_paste_req = true;
                }

                // Opt-in Load PoB2 Gear button (visible whenever active build carries PoB2 reference gear).
                if has_pob2_gear {
                    let pob_lbl = if compact {
                        "PoB2 Gear"
                    } else {
                        "Load PoB2 Gear"
                    };
                    let pob_btn = egui::Button::new(
                        RichText::new(pob_lbl)
                            .strong()
                            .size(10.5)
                            .color(GOLD),
                    )
                    .fill(GOLD_SOFT)
                    .stroke(Stroke::new(1.0, GOLD))
                    .corner_radius(CornerRadius::same(5))
                    .min_size(vec2(0.0, 24.0));
                    if ui
                        .add(pob_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(
                            "Load this stage's PoB2 reference gear into supplied slots (confirms before overwriting live gear)",
                        )
                        .clicked()
                    {
                        *load_pob2_gear_req = true;
                    }
                }
            });
        });
    });
}

fn paint_doll_stage_backdrop(painter: &egui::Painter, stage_rect: Rect, layout: &PaperDollLayout) {
    painter.rect_filled(
        stage_rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 9,
            se: 9,
        },
        PAPER_DOLL_STAGE_BG,
    );

    // Subtle ambient forge spine glow behind Helmet / Body Armour / Belt column.
    let s = layout.scale;
    let spine_center = layout.canvas_rect.min + vec2(310.0 * s, 196.0 * s);
    painter.circle_filled(
        spine_center,
        155.0 * s,
        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 7),
    );
    painter.circle_filled(
        layout.canvas_rect.min + vec2(310.0 * s, 215.0 * s),
        220.0 * s,
        Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 6),
    );

    // Framed 3-Charm horizontal strip bezel (204, 418, 212, 76, radius 8px).
    let charm_r = (8.0 * s).round().clamp(4.0, 10.0) as u8;
    painter.rect_filled(
        layout.charm_strip_rect,
        CornerRadius::same(charm_r),
        CHARM_FRAME_BG,
    );
    painter.rect_stroke(
        layout.charm_strip_rect,
        CornerRadius::same(charm_r),
        Stroke::new(1.0, CHARM_FRAME_BORDER),
        StrokeKind::Inside,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_weapon_set_tabs(
    ui: &mut Ui,
    id_prefix: &str,
    tab_rects: [Rect; 2],
    scale: f32,
    active_set: WeaponSet,
    set1_equipped: bool,
    set2_equipped: bool,
    switch_req: &mut Option<WeaponSet>,
) {
    let top_r = (5.0 * scale).round().clamp(3.0, 6.0) as u8;
    let tab_rounding = CornerRadius {
        nw: top_r,
        ne: top_r,
        sw: 0,
        se: 0,
    };

    for (ws, rect, has_item) in [
        (WeaponSet::Set1, tab_rects[0], set1_equipped),
        (WeaponSet::Set2, tab_rects[1], set2_equipped),
    ] {
        let resp = ui
            .interact(rect, ui.scope_id().with((id_prefix, ws)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "Switch both Main Hand & Off Hand to Weapon Set {}",
                ws.label()
            ));

        let is_active = ws == active_set;
        let fill = if is_active {
            Color32::from_rgb(0x1B, 0x24, 0x38)
        } else if resp.hovered() {
            WELL_HOVER
        } else {
            Color32::from_rgb(0x0D, 0x12, 0x1E)
        };
        let stroke_col = if is_active {
            ACCENT_ORANGE
        } else if resp.hovered() {
            HOVER_BORDER
        } else {
            PANEL_BORDER
        };
        let text_col = if is_active {
            Color32::from_rgb(0xFF, 0xB3, 0x7A)
        } else if resp.hovered() {
            TXT_PRIMARY
        } else if has_item {
            TXT_MUTED
        } else {
            TXT_DIM
        };

        let painter = ui.painter();
        painter.rect_filled(rect, tab_rounding, fill);
        painter.rect_stroke(
            rect,
            tab_rounding,
            Stroke::new(1.0, stroke_col),
            StrokeKind::Inside,
        );

        let label = if has_item && !is_active {
            format!("{}·", ws.label())
        } else {
            ws.label().to_string()
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace((11.0 * scale).clamp(9.0, 12.5)),
            text_col,
        );

        if resp.clicked() {
            *switch_req = Some(ws);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_designer_doll_slot(
    ui: &mut Ui,
    slot_rect: Rect,
    scale: f32,
    slot: EquippedSlot,
    is_selected: bool,
    equipped: Option<&EquippedItem>,
    eval: Option<&EquippedSlotEvaluation>,
    icon_key: PaperDollIconKey,
    icon_tex: Option<&TextureHandle>,
    select_slot_req: &mut Option<EquippedSlot>,
) {
    let hover_detail = if let Some(item) = equipped {
        let eval_note = eval.map(|e| format!(" · {}", e.reason)).unwrap_or_default();
        format!(
            "{} — {} ({}){eval_note}\nClick to inspect · Ctrl+V to replace",
            slot.display_name(),
            item.item_name,
            item.base_type
        )
    } else {
        format!(
            "{} (Empty)\nClick to inspect & launch Trade2 · Ctrl+V to paste",
            slot.display_name()
        )
    };

    let resp = ui
        .interact(
            slot_rect,
            ui.scope_id().with(("paper_doll_slot", slot)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hover_detail);
    if resp.clicked() {
        *select_slot_req = Some(slot);
    }

    let hovered = resp.hovered();
    let rounding = CornerRadius::same((7.0 * scale).round().clamp(4.0, 9.0) as u8);
    let painter = ui.painter();

    // Section 3 Color Tokens (Empty / Hover / Rare / Unique / Magic / Selected).
    let (base_fill, top_tint, default_border, lbl_color, dot_color, name_color) =
        if let Some(item) = equipped {
            match item.rarity {
                ItemRarity::Rare => (
                    PANEL_BG,
                    Some(Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 26)),
                    Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 128),
                    Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 224),
                    RARITY_RARE,
                    RARITY_RARE_NAME,
                ),
                ItemRarity::Unique => (
                    PANEL_BG,
                    Some(Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 36)),
                    Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 158),
                    Color32::from_rgba_unmultiplied(0xF2, 0x96, 0x58, 240),
                    RARITY_UNIQUE,
                    RARITY_UNIQUE_NAME,
                ),
                ItemRarity::Magic => (
                    PANEL_BG,
                    Some(Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 31)),
                    Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 133),
                    Color32::from_rgba_unmultiplied(0x93, 0xB4, 0xFA, 235),
                    RARITY_MAGIC,
                    RARITY_MAGIC_NAME,
                ),
                ItemRarity::Normal => (
                    PANEL_BG,
                    Some(Color32::from_rgba_unmultiplied(0x94, 0xA3, 0xB8, 20)),
                    Color32::from_rgb(0x47, 0x55, 0x69),
                    TXT_MUTED,
                    TXT_MUTED,
                    TXT_PRIMARY,
                ),
            }
        } else {
            (
                WELL_BG,
                None,
                EMPTY_BORDER,
                TXT_DIM,
                Color32::from_rgb(0x26, 0x32, 0x4A),
                TXT_EMPTY,
            )
        };

    // Subtle outer Cyan glow on selected slot (`rgba(28,200,238,0.20)`).
    if is_selected {
        painter.rect_stroke(
            slot_rect.expand(2.0),
            CornerRadius::same(((7.0 * scale) + 2.0).round().clamp(5.0, 11.0) as u8),
            Stroke::new(3.0, Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 52)),
            StrokeKind::Outside,
        );
    }

    let fill = if hovered && equipped.is_none() {
        WELL_HOVER
    } else {
        base_fill
    };
    painter.rect_filled(slot_rect, rounding, fill);

    if let Some(tint) = top_tint {
        let tint_h = (slot_rect.height() * 0.68).max(20.0);
        let tint_rect = Rect::from_min_size(slot_rect.min, vec2(slot_rect.width(), tint_h));
        painter.rect_filled(tint_rect, rounding, tint);
    }

    let stroke_color = if is_selected {
        ACCENT_CYAN
    } else if hovered {
        HOVER_BORDER
    } else {
        default_border
    };
    painter.rect_stroke(
        slot_rect,
        rounding,
        Stroke::new(1.5, stroke_color),
        StrokeKind::Inside,
    );

    // Internal 3-row stack (Section 3: Top label+dot, Center PNG icon, Bottom item name — ZERO buttons).
    let (pad_x, pad_y) = match slot {
        EquippedSlot::Belt => (5.0 * scale, 3.0 * scale),
        EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => {
            (4.0 * scale, 3.0 * scale)
        }
        EquippedSlot::Amulet
        | EquippedSlot::Ring1
        | EquippedSlot::Ring2
        | EquippedSlot::Gloves
        | EquippedSlot::Boots => (6.0 * scale, 4.0 * scale),
        _ => (8.0 * scale, 6.0 * scale),
    };
    let inner = slot_rect.shrink2(vec2(pad_x, pad_y));
    let clip_painter = painter.with_clip_rect(slot_rect.intersect(ui.clip_rect()));

    // Row 1: Uppercase slot label + 6px status dot on right.
    let is_charm = slot.is_charm();
    let lbl_font_size = (if is_charm { 8.0 } else { 9.0 } * scale).clamp(7.0, 10.5);
    let top_row_h = (lbl_font_size + 3.0).ceil();
    let label_col = if is_selected { ACCENT_CYAN } else { lbl_color };
    clip_painter.text(
        pos2(inner.left(), inner.top() + top_row_h * 0.5),
        Align2::LEFT_CENTER,
        doll_tile_label(slot),
        FontId::proportional(lbl_font_size),
        label_col,
    );

    let dot_radius = (3.0 * scale).clamp(2.2, 3.5);
    let dot_center = pos2(inner.right() - dot_radius, inner.top() + top_row_h * 0.5);
    if equipped.is_some() {
        clip_painter.circle_filled(
            dot_center,
            dot_radius + 1.8,
            Color32::from_rgba_unmultiplied(dot_color.r(), dot_color.g(), dot_color.b(), 64),
        );
    }
    clip_painter.circle_filled(dot_center, dot_radius, dot_color);

    // Row 3 (bottom): Centered item name or muted "Empty".
    let name_font_size = if is_charm {
        (9.0 * scale).clamp(7.5, 10.0)
    } else if equipped.is_some() {
        (10.5 * scale).clamp(8.5, 11.5)
    } else {
        (9.5 * scale).clamp(8.0, 10.5)
    };
    let foot_h = (name_font_size + 3.0).ceil();
    let foot_y = inner.bottom() - foot_h * 0.5;
    let max_chars = ((inner.width() / (name_font_size * 0.56)).floor() as usize).clamp(6, 22);
    let foot_text = if let Some(item) = equipped {
        truncate_chars(&item.item_name, max_chars)
    } else {
        "Empty".to_string()
    };
    clip_painter.text(
        pos2(inner.center().x, foot_y),
        Align2::CENTER_CENTER,
        foot_text,
        FontId::proportional(name_font_size),
        name_color,
    );

    // Row 2 (center): Crisp embedded dark-fantasy PNG icon preserving aspect ratio.
    let icon_pad_y = if slot == EquippedSlot::Belt || is_charm {
        1.0 * scale
    } else {
        3.0 * scale
    };
    let icon_bounds = Rect::from_min_max(
        pos2(inner.left(), inner.top() + top_row_h + icon_pad_y),
        pos2(
            inner.right(),
            (inner.bottom() - foot_h - icon_pad_y).max(inner.top() + top_row_h + 6.0),
        ),
    );
    if let Some(tex) = icon_tex {
        let mut draw_rect = fit_aspect_rect(icon_bounds, tex.resolution_vec2());
        if slot == EquippedSlot::Belt {
            draw_rect = Rect::from_center_size(draw_rect.center(), draw_rect.size() * 1.06);
        }
        let uv = slot_icon_uv(slot, icon_key);
        if equipped.is_some() {
            // Subtle 2px drop shadow on equipped dark-fantasy icons (Section 5).
            let shadow_rect = draw_rect.translate(vec2(0.0, 2.0 * scale));
            clip_painter.image(
                tex.id(),
                shadow_rect,
                uv,
                Color32::from_rgba_unmultiplied(0, 0, 0, 165),
            );
        }
        clip_painter.image(tex.id(), draw_rect, uv, Color32::WHITE);
    }
}

fn doll_tile_label(slot: EquippedSlot) -> &'static str {
    match slot {
        EquippedSlot::Weapon | EquippedSlot::Weapon2 => "MAIN HAND",
        EquippedSlot::Offhand | EquippedSlot::Offhand2 => "OFF HAND",
        EquippedSlot::Helmet => "HELMET",
        EquippedSlot::BodyArmour => "BODY ARMOUR",
        EquippedSlot::Amulet => "AMULET",
        EquippedSlot::Ring1 => "RING L",
        EquippedSlot::Ring2 => "RING R",
        EquippedSlot::Gloves => "GLOVES",
        EquippedSlot::Belt => "BELT",
        EquippedSlot::Boots => "BOOTS",
        EquippedSlot::LifeFlask => "LIFE",
        EquippedSlot::ManaFlask => "MANA",
        EquippedSlot::Charm1 => "CHARM 1",
        EquippedSlot::Charm2 => "CHARM 2",
        EquippedSlot::Charm3 => "CHARM 3",
    }
}

// ---------------------------------------------------------------------------
// 3. Right Pane: Full-Height Slot Inspector & Trade2 (Section 4 of Spec)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_selected_slot_inspector(
    app: &mut CompanionApp,
    ui: &mut Ui,
    right_w: f32,
    panel_min_h: f32,
    bracket: &LevelBracket,
    equipped_map: &BTreeMap<EquippedSlot, EquippedItem>,
    totals: &EquippedGearTotals,
    gear_eval: &GearEvaluationSummary,
    active_weapon_set: WeaponSet,
    flex_target: Option<ResistanceKind>,
    icon_key: PaperDollIconKey,
    icon_tex: Option<&TextureHandle>,
    switch_weapon_set_req: &mut Option<WeaponSet>,
    select_slot_req: &mut Option<EquippedSlot>,
    do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    do_drawer_parse: &mut Option<(String, Option<EquippedSlot>)>,
    do_clear_slot: &mut Option<EquippedSlot>,
    do_clear_all: &mut bool,
    do_trade_slot: &mut Option<EquippedSlot>,
    do_copy_trade_url: &mut Option<EquippedSlot>,
    do_trade_unique: &mut Option<String>,
    select_ns_strictness_req: &mut Option<NeverSinkStrictness>,
    deploy_neversink_req: &mut bool,
    open_edit_ladder_req: &mut bool,
    toggle_instant_buyout_req: &mut bool,
) {
    let slot = app.selected_paper_doll_slot;
    let equipped = equipped_map.get(&slot);
    let eval = gear_eval.evaluations.iter().find(|e| e.slot == slot);
    let priority = slot
        .to_gear_slot()
        .and_then(|gs| bracket.gear_priorities.iter().find(|gp| gp.slot == gs));

    let uncapped_res = totals.equipped_count > 0
        && (totals.fire_res < 75 || totals.cold_res < 75 || totals.lightning_res < 75);

    Frame::new()
        .fill(PANEL_BG)
        .stroke(Stroke::new(1.0, PANEL_BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let panel_w = (right_w - 2.0).max(240.0);
            ui.set_width(panel_w);
            ui.set_max_width(panel_w);
            ui.set_min_height((panel_min_h - 2.0).max(400.0));
            ui.spacing_mut().item_spacing.y = 0.0;

            // 40px Inspector Header Bar with compact Paste Box / Clear Gear / UNCAPPED RES utilities.
            let (header_rect, _) = ui.allocate_exact_size(vec2(panel_w, 40.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                header_rect,
                CornerRadius {
                    nw: 9,
                    ne: 9,
                    sw: 0,
                    se: 0,
                },
                PANEL_HEADER_BG,
            );
            painter.line_segment(
                [header_rect.left_bottom(), header_rect.right_bottom()],
                Stroke::new(1.0, PANEL_BORDER),
            );
            let h_inner = header_rect.shrink2(vec2(12.0, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(h_inner), |ui| {
                ui.set_clip_rect(header_rect.intersect(ui.clip_rect()));
                ui.set_width(h_inner.width());
                ui.horizontal_centered(|ui| {
                    let hdr_title = if panel_w >= 430.0 {
                        "SLOT INSPECTOR & TRADE2"
                    } else {
                        "INSPECTOR & TRADE2"
                    };
                    ui.label(
                        RichText::new(hdr_title)
                            .strong()
                            .size(11.5)
                            .color(ACCENT_CYAN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if panel_w >= 480.0 {
                            ui.label(
                                RichText::new("100% Local · Trade2")
                                    .monospace()
                                    .size(10.5)
                                    .color(TXT_DIM),
                            );
                        }
                        if !equipped_map.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Clear Gear").size(10.5).color(TXT_MUTED),
                                    )
                                    .fill(WELL_BG)
                                    .stroke(Stroke::new(1.0, PANEL_BORDER))
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            *do_clear_all = true;
                        }
                        let drawer_open = app.gear_paste_drawer_open;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Paste Box...").size(10.5).color(if drawer_open {
                                        ACCENT_CYAN_TXT
                                    } else {
                                        TXT_MUTED
                                    }),
                                )
                                .fill(if drawer_open {
                                    Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36)
                                } else {
                                    WELL_BG
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if drawer_open { ACCENT_CYAN } else { PANEL_BORDER },
                                ))
                                .corner_radius(CornerRadius::same(4)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            app.gear_paste_drawer_open = !app.gear_paste_drawer_open;
                        }
                        if uncapped_res {
                            theme::tag_badge(ui, "UNCAPPED RES", RED, RED_SOFT, RED);
                        }
                    });
                });
            });

            // Inspector Body (compact vertical rhythm so Hero + Item + Priorities + Next Slot + NeverSink all fit above fold at 1280x820).
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::symmetric(14, 7))
                .show(ui, |ui| {
                    let body_w = (panel_w - 28.0).max(200.0);
                    ui.set_width(body_w);
                    ui.set_max_width(body_w);
                    ui.spacing_mut().item_spacing.y = 6.0;

                    // 1. Slot Hero: 48x48 icon box + 17px Bold title + ✓ N/M Matched pill + Recommended.
                    let rec_base_text = priority
                        .and_then(|gp| gp.recommended_base.as_deref())
                        .or_else(|| equipped.map(|i| i.base_type.as_str()))
                        .unwrap_or(match slot {
                            EquippedSlot::LifeFlask => "Level-appropriate Life Flask",
                            EquippedSlot::ManaFlask => "Level-appropriate Mana Flask",
                            EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => {
                                "Thawing / Staunching / Stone Charm"
                            }
                            _ => "Best available leveling base",
                        });
                    let total_prios = priority
                        .map(|gp| gp.ranked_stats.iter().take(3).count())
                        .unwrap_or(0);
                    let matched_prios = priority
                        .map(|gp| {
                            gp.ranked_stats
                                .iter()
                                .take(3)
                                .filter(|s| {
                                    eval.is_some_and(|e| e.matched_stats.iter().any(|m| m == *s))
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    let all_matched =
                        equipped.is_some() && total_prios > 0 && matched_prios == total_prios;
                    let next_open_slot = EquippedSlot::visible_for_weapon_set(active_weapon_set)
                        .into_iter()
                        .find(|s| *s != slot && !equipped_map.contains_key(s));

                    // 1. Slot Hero (`VQA-1`): Top row holds Icon + Slot Title + [Set I][Set II];
                    //    `Recommended: ...` sits on its own full-width line below so long base names never collide.
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;

                            let box_sz = 34.0;
                            let (icon_box, _) =
                                ui.allocate_exact_size(vec2(box_sz, box_sz), Sense::hover());
                            let p = ui.painter();
                            p.rect_filled(icon_box, CornerRadius::same(7), CHARM_FRAME_BG);
                            p.rect_stroke(
                                icon_box,
                                CornerRadius::same(7),
                                Stroke::new(1.0, Color32::from_rgb(0x3D, 0x53, 0x7B)),
                                StrokeKind::Inside,
                            );
                            if let Some(tex) = icon_tex {
                                let fit =
                                    fit_aspect_rect(icon_box.shrink(4.0), tex.resolution_vec2());
                                let uv = slot_icon_uv(slot, icon_key);
                                p.image(tex.id(), fit, uv, Color32::WHITE);
                            }

                            ui.label(
                                RichText::new(slot.display_name())
                                    .strong()
                                    .size(15.0)
                                    .color(TXT_PRIMARY),
                            );
                            if all_matched {
                                status_pill(
                                    ui,
                                    &format!("✓ {matched_prios}/{total_prios} Matched"),
                                    ACCENT_GREEN_TXT,
                                    Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 36),
                                    Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 108),
                                );
                            }

                            if slot.weapon_set().is_some() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if inspector_seg_btn(
                                            ui,
                                            "Set II",
                                            active_weapon_set == WeaponSet::Set2,
                                        ) {
                                            *switch_weapon_set_req = Some(WeaponSet::Set2);
                                        }
                                        if inspector_seg_btn(
                                            ui,
                                            "Set I",
                                            active_weapon_set == WeaponSet::Set1,
                                        ) {
                                            *switch_weapon_set_req = Some(WeaponSet::Set1);
                                        }
                                    },
                                );
                            }
                        });

                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(RichText::new("Recommended:").size(11.0).color(TXT_MUTED));
                            ui.label(
                                RichText::new(rec_base_text)
                                    .strong()
                                    .size(11.0)
                                    .color(TXT_PRIMARY),
                            );
                        });
                    });

                    // 2. Consolidated Primary Trade2 CTA (`VQA-2` + `R10` Instant Buyout Only toggle):
                    //    Pairs Auto-Flex Trade2 search cleanly with 1-click Instant Buyout (`status: "securable"`).
                    let instant_buyout_on =
                        app.session.trade2_settings.status == Trade2Status::Securable;
                    let buyout_toggle_w = 100.0_f32;
                    let cta_gap = 6.0_f32;
                    let primary_cta_w = (body_w - buyout_toggle_w - cta_gap).max(160.0);
                    let cta_label = format!("Find Upgrade on Trade2 — {}", slot.display_name());
                    let flex_hover_note = flex_target
                        .map(|t| format!(" (Auto-Flex -> {})", t.short_label()))
                        .unwrap_or_default();
                    let cta_clicked = ui
                        .horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = cta_gap;
                            let cta_btn = if all_matched {
                                egui::Button::new(
                                    RichText::new(&cta_label)
                                        .strong()
                                        .size(11.0)
                                        .color(TXT_PRIMARY),
                                )
                                .fill(PLATE_BG)
                                .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(vec2(primary_cta_w, 29.0))
                            } else {
                                egui::Button::new(
                                    RichText::new(&cta_label)
                                        .strong()
                                        .size(11.0)
                                        .color(ACCENT_ORANGE_DARK_TXT),
                                )
                                .fill(ACCENT_ORANGE)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(6))
                                .min_size(vec2(primary_cta_w, 29.0))
                            };
                            let clicked = ui
                                .add(cta_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!(
                                    "Open pre-filtered official pathofexile.com/trade2 search{flex_hover_note} (top 5 mapped stats, 100% local URL)"
                                ))
                                .clicked();

                            let buyout_btn = egui::Button::new(
                                RichText::new("Instant Buyout")
                                    .strong()
                                    .size(10.0)
                                    .color(if instant_buyout_on {
                                        ACCENT_GREEN_TXT
                                    } else {
                                        TXT_MUTED
                                    }),
                            )
                            .fill(if instant_buyout_on { GREEN_SOFT } else { WELL_BG })
                            .stroke(Stroke::new(
                                1.0,
                                if instant_buyout_on {
                                    GREEN
                                } else {
                                    PANEL_BORDER_HI
                                },
                            ))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(vec2(buyout_toggle_w, 29.0));
                            if ui
                                .add(buyout_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(if instant_buyout_on {
                                    "Instant Buyout Only ON (query.status = securable). Click to include In Person listings."
                                } else {
                                    "Click to filter Trade2 searches strictly to Instant Buyout Only (query.status = securable)."
                                })
                                .clicked()
                            {
                                *toggle_instant_buyout_req = true;
                            }
                            clicked
                        })
                        .inner;
                    if cta_clicked {
                        *do_trade_slot = Some(slot);
                    }

                    // 3. Secondary Action Row: Paste to <Slot> (cyan) | Copy Trade2 URL | Clear Slot (ghost).
                    let recently_copied = app
                        .trade2_url_copied_until
                        .is_some_and(|until| app.current_ui_time <= until);
                    let narrow_insp = body_w < 380.0;
                    let row_gap = if narrow_insp { 6.0_f32 } else { 8.0_f32 };
                    let w1 = ((body_w - row_gap * 2.0) * 0.40).floor();
                    let w2 = ((body_w - row_gap * 2.0) * 0.34).floor();
                    let w3 = (body_w - row_gap * 2.0 - w1 - w2).floor().max(56.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = row_gap;
                        if narrow_insp {
                            ui.spacing_mut().button_padding = vec2(4.0, 4.0);
                        }
                        let paste_lbl = if narrow_insp {
                            format!("Paste {}", slot.short_label())
                        } else {
                            format!("Paste to {}", slot.short_label())
                        };
                        // V-N2: Neutralize Paste to <Slot> when the selected slot is already fully matched.
                        let paste_slot_btn = if all_matched {
                            egui::Button::new(
                                RichText::new(paste_lbl)
                                    .strong()
                                    .size(if narrow_insp { 10.5 } else { 12.0 })
                                    .color(TXT_PRIMARY),
                            )
                            .fill(PLATE_BG)
                            .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                            .corner_radius(CornerRadius::same(5))
                            .min_size(vec2(w1, 26.0))
                        } else {
                            egui::Button::new(
                                RichText::new(paste_lbl)
                                    .strong()
                                    .size(if narrow_insp { 10.5 } else { 12.0 })
                                    .color(ACCENT_CYAN_TXT),
                            )
                            .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
                            .stroke(Stroke::new(1.0, ACCENT_CYAN))
                            .corner_radius(CornerRadius::same(5))
                            .min_size(vec2(w1, 26.0))
                        };
                        if ui
                            .add(paste_slot_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            *do_paste_clipboard = Some(Some(slot));
                        }

                        let copy_lbl = if recently_copied {
                            "Copied!"
                        } else if narrow_insp {
                            "Copy URL"
                        } else {
                            "Copy Trade2 URL"
                        };
                        let copy_btn = egui::Button::new(
                            RichText::new(copy_lbl)
                                .strong()
                                .size(if narrow_insp { 10.5 } else { 12.0 })
                                .color(if recently_copied {
                                    ACCENT_GREEN_TXT
                                } else {
                                    TXT_PRIMARY
                                }),
                        )
                        .fill(if recently_copied { GREEN_SOFT } else { PLATE_BG })
                        .stroke(Stroke::new(
                            1.0,
                            if recently_copied {
                                GREEN
                            } else {
                                PANEL_BORDER_HI
                            },
                        ))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(w2, 26.0));
                        if ui
                            .add(copy_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Copy official pathofexile.com/trade2 URL to clipboard")
                            .clicked()
                        {
                            *do_copy_trade_url = Some(slot);
                        }

                        let clear_enabled = equipped.is_some();
                        let clear_btn = egui::Button::new(
                            RichText::new(if narrow_insp { "Clear" } else { "Clear Slot" })
                                .strong()
                                .size(if narrow_insp { 10.5 } else { 12.0 })
                                .color(if clear_enabled { TXT_MUTED } else { TXT_EMPTY }),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, PANEL_BORDER))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(w3, 26.0));
                        let clear_resp = ui.add_enabled(clear_enabled, clear_btn);
                        if clear_enabled
                            && clear_resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            *do_clear_slot = Some(slot);
                        }
                    });

                    // 4. Trade Query Meta Strip (#090D15 well, 11px mono #5A6B86).
                    let plan = app.build_trade2_plan_for_equipped_slot(slot);
                    let mut meta_parts = vec![format!(
                        "League: {}",
                        app.session.trade2_settings.effective_league()
                    )];
                    if let Some(cat) = plan.category_option {
                        meta_parts.push(cat.to_string());
                    }
                    if let Some(lvl) = plan.req_level_max {
                        meta_parts.push(format!("Lv <= {lvl}"));
                    }
                    if app.session.trade2_settings.status == Trade2Status::Securable {
                        meta_parts.push("Instant Buyout".to_string());
                    }
                    if let Some(fee) = plan.gold_fee_max {
                        meta_parts.push(format!("Fee <= {fee}"));
                    }
                    if !plan.mapped_stats.is_empty() {
                        meta_parts.push(format!("{} stats", plan.mapped_stats.len()));
                    } else {
                        meta_parts.push("category filter".to_string());
                    }
                    Frame::new()
                        .fill(WELL_BG)
                        .stroke(Stroke::new(1.0, META_WELL_BORDER))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.set_width((body_w - 22.0).max(120.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(meta_parts.join(" · "))
                                        .monospace()
                                        .size(11.0)
                                        .color(TXT_DIM),
                                )
                                .truncate(),
                            );
                        });

                    // Collapsible manual/batch Paste Box Drawer (hidden by default to match mockup 1:1).
                    if app.gear_paste_drawer_open {
                        render_inline_paste_box_drawer(app, ui, body_w, do_drawer_parse);
                    }

                    // Optional Gold Unique CTA when active bracket lists a leveling unique.
                    if let Some(uniq) = priority.and_then(|gp| gp.leveling_unique.as_ref()) {
                        let uniq_btn = egui::Button::new(
                            RichText::new(format!("Search Unique: {uniq}"))
                                .strong()
                                .size(11.5)
                                .color(GOLD),
                        )
                        .fill(GOLD_SOFT)
                        .stroke(Stroke::new(1.0, GOLD))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(body_w, 28.0));
                        if ui
                            .add(uniq_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            *do_trade_unique = Some(uniq.clone());
                        }
                    }

                    // 5. Equipped Item Card OR Empty Paste Guide Card.
                    if let Some(item) = equipped {
                        render_equipped_item_card(ui, body_w, item, eval, priority);
                    } else {
                        Frame::new()
                            .fill(WELL_BG)
                            .stroke(Stroke::new(1.0, Color32::from_rgb(0x2B, 0x39, 0x54)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(14, 14))
                            .show(ui, |ui| {
                                ui.set_width((body_w - 30.0).max(140.0));
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        RichText::new(format!(
                                            "No {} pasted yet",
                                            slot.display_name()
                                        ))
                                        .strong()
                                        .size(13.0)
                                        .color(TXT_PRIMARY),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "Hover your {} in PoE 2, press Ctrl+C, then press Ctrl+V anywhere in this window.",
                                                slot.short_label()
                                            ))
                                            .size(11.5)
                                            .color(TXT_MUTED),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                    }

                    // 6. Stacked #1-#6 Gear Priority Ladder Card (or Flask/Charm Tips).
                    if let Some(gp) = priority {
                        render_build_priorities_card(
                            ui,
                            body_w,
                            gp,
                            equipped.is_some(),
                            eval,
                            flex_target,
                            do_trade_unique,
                            open_edit_ladder_req,
                        );
                    } else if slot.is_flask_or_charm() {
                        render_flask_charm_tips_card(ui, body_w, slot);
                    }

                    // 6b. Next Open Slot Quick-Jump Cue when current slot is fully matched (`C5`).
                    if all_matched && let Some(next_slot) = next_open_slot {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 26))
                            .stroke(Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 118),
                            ))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_width((body_w - 26.0).max(160.0));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} is set! Next open slot: {}",
                                            slot.display_name(),
                                            next_slot.display_name()
                                        ))
                                        .strong()
                                        .size(11.5)
                                        .color(RARITY_UNIQUE_NAME),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let jump_btn = egui::Button::new(
                                                RichText::new(format!(
                                                    "Go to {} →",
                                                    next_slot.display_name()
                                                ))
                                                .strong()
                                                .size(11.0)
                                                .color(ACCENT_ORANGE_DARK_TXT),
                                            )
                                            .fill(ACCENT_ORANGE)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(5))
                                            .min_size(vec2(0.0, 24.0));
                                            if ui
                                                .add(jump_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                *select_slot_req = Some(next_slot);
                                            }
                                        },
                                    );
                                });
                            });
                    }

                    // 7. Compact Top Upgrades quick-jump strip (only when stale slots exist and Next Open Slot cue is not already shown).
                    if !all_matched && !gear_eval.top_upgrades.is_empty() {
                        Frame::new()
                            .fill(WELL_BG)
                            .stroke(Stroke::new(1.0, RED))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width((body_w - 22.0).max(140.0));
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(
                                        RichText::new("TOP UPGRADES:")
                                            .monospace()
                                            .strong()
                                            .size(10.0)
                                            .color(RED),
                                    );
                                    for ev in gear_eval.top_upgrades.iter().take(3) {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(format!(
                                                        "{} ({})",
                                                        ev.slot.short_label(),
                                                        truncate_chars(&ev.item.item_name, 14)
                                                    ))
                                                    .size(10.5)
                                                    .strong()
                                                    .color(TXT_PRIMARY),
                                                )
                                                .fill(RED_SOFT)
                                                .stroke(Stroke::new(1.0, RED))
                                                .corner_radius(CornerRadius::same(4)),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(&ev.reason)
                                            .clicked()
                                        {
                                            *select_slot_req = Some(ev.slot);
                                        }
                                    }
                                });
                            });
                    }

                    // 8. C6: Compact NeverSink Loot Filter Quick-Deploy Bar (pinned at bottom).
                    render_neversink_quick_deploy_bar(
                        app,
                        ui,
                        body_w,
                        select_ns_strictness_req,
                        deploy_neversink_req,
                    );
                });
        });
}

fn render_neversink_quick_deploy_bar(
    app: &CompanionApp,
    ui: &mut Ui,
    body_w: f32,
    select_strictness_req: &mut Option<NeverSinkStrictness>,
    deploy_req: &mut bool,
) {
    let selected = app.session.neversink_strictness;
    let busy = app.neversink_deploying || app.updater.install_in_progress();
    let reloaded_in_game = app.is_deployed_neversink_reloaded();

    let (status_text, status_col) = if app.neversink_deploying {
        ("Deploying...".to_string(), ACCENT_CYAN_TXT)
    } else if let Some(dep) = &app.session.neversink_deployed {
        if reloaded_in_game {
            (
                format!(
                    "● Reloaded ({} v{})",
                    dep.strictness.display_name(),
                    dep.filter_version
                ),
                ACCENT_GREEN_TXT,
            )
        } else {
            (
                format!(
                    "● Deployed ({} v{})",
                    dep.strictness.display_name(),
                    dep.filter_version
                ),
                ACCENT_CYAN_TXT,
            )
        }
    } else {
        (format!("● Ready ({})", selected.display_name()), TXT_MUTED)
    };

    Frame::new()
        .fill(Color32::from_rgb(0x0D, 0x16, 0x24))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 98),
        ))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let cw = (body_w - 22.0).max(160.0);
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 4.0;

            // Row 1 (1-Row Quick-Deploy Bar): Label + 5 Strictness Pills + Deploy Filter button.
            if cw >= 510.0 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new("NEVERSINK")
                            .strong()
                            .size(10.0)
                            .color(ACCENT_CYAN),
                    );
                    ui.add_space(2.0);
                    for tier in NeverSinkStrictness::ALL {
                        let active = tier == selected;
                        let pill = egui::Button::new(
                            RichText::new(tier.display_name())
                                .strong()
                                .size(10.0)
                                .color(if active {
                                    Color32::from_rgb(0xA5, 0xF3, 0xFC)
                                } else {
                                    TXT_MUTED
                                }),
                        )
                        .fill(if active {
                            Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 46)
                        } else {
                            WELL_BG
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if active { ACCENT_CYAN } else { PANEL_BORDER },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(vec2(0.0, 22.0));
                        if ui
                            .add_enabled(!busy, pill)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "Official NeverSink preset: {}",
                                tier.filename()
                            ))
                            .clicked()
                        {
                            *select_strictness_req = Some(tier);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_label = if app.neversink_deploying {
                            "Deploying..."
                        } else {
                            "Deploy Filter"
                        };
                        let deploy_btn = egui::Button::new(
                            RichText::new(btn_label)
                                .strong()
                                .size(10.5)
                                .color(if busy { TXT_DIM } else { ACCENT_CYAN_TXT }),
                        )
                        .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
                        .stroke(Stroke::new(
                            1.0,
                            if busy { PANEL_BORDER } else { ACCENT_CYAN },
                        ))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(82.0, 22.0));
                        if ui
                            .add_enabled(!busy, deploy_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(
                                "Download & atomically deploy the official NeverSink PoE 2 preset into your PoE 2 Filter Folder (user-initiated, MIT)",
                            )
                            .clicked()
                        {
                            *deploy_req = true;
                        }
                    });
                });
            } else {
                // Compact stacked fallback below 510px inspector width (e.g. 960x600).
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("NEVERSINK LOOT FILTER")
                            .strong()
                            .size(10.0)
                            .color(ACCENT_CYAN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_label = if app.neversink_deploying {
                            "Deploying..."
                        } else {
                            "Deploy Filter"
                        };
                        let deploy_btn = egui::Button::new(
                            RichText::new(btn_label)
                                .strong()
                                .size(10.5)
                                .color(if busy { TXT_DIM } else { ACCENT_CYAN_TXT }),
                        )
                        .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36))
                        .stroke(Stroke::new(
                            1.0,
                            if busy { PANEL_BORDER } else { ACCENT_CYAN },
                        ))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(82.0, 22.0));
                        if ui
                            .add_enabled(!busy, deploy_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            *deploy_req = true;
                        }
                    });
                });
                let pill_gap = 4.0;
                let pill_w = ((cw - pill_gap * 4.0) / 5.0).floor().max(44.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = pill_gap;
                    for tier in NeverSinkStrictness::ALL {
                        let active = tier == selected;
                        let pill = egui::Button::new(
                            RichText::new(tier.display_name())
                                .strong()
                                .size(9.5)
                                .color(if active {
                                    Color32::from_rgb(0xA5, 0xF3, 0xFC)
                                } else {
                                    TXT_MUTED
                                }),
                        )
                        .fill(if active {
                            Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 46)
                        } else {
                            WELL_BG
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if active { ACCENT_CYAN } else { PANEL_BORDER },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(vec2(pill_w, 22.0));
                        if ui
                            .add_enabled(!busy, pill)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            *select_strictness_req = Some(tier);
                        }
                    }
                });
            }

            // Row 2: Live status + NeverSink MIT Attribution & clickable official links (plus optional error).
            if let Some(err) = &app.neversink_last_error {
                ui.add(egui::Label::new(RichText::new(err).size(10.0).color(RED)).wrap());
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(truncate_chars(&status_text, 38))
                        .size(10.0)
                        .color(status_col),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new("FilterBlade.xyz")
                                    .size(10.0)
                                    .color(ACCENT_CYAN_TXT)
                                    .underline(),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(nem_poe2_core::FILTERBLADE_POE2_URL)
                        .clicked()
                    {
                        crate::updater::open_filterblade_url();
                    }
                    ui.label(RichText::new("·").size(10.0).color(TXT_DIM));
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new("NeverSink (MIT)")
                                    .size(10.0)
                                    .color(ACCENT_CYAN_TXT)
                                    .underline(),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(nem_poe2_core::NEVERSINK_REPO_URL)
                        .clicked()
                    {
                        crate::updater::open_neversink_repo_url();
                    }
                    ui.label(
                        RichText::new("Official preset:")
                            .size(10.0)
                            .color(TXT_DIM),
                    );
                });
            });
        });
}

fn inspector_seg_btn(ui: &mut Ui, label: &str, active: bool) -> bool {
    let btn = egui::Button::new(RichText::new(label).strong().size(11.0).color(if active {
        Color32::from_rgb(0xA5, 0xF3, 0xFC)
    } else {
        TXT_MUTED
    }))
    .fill(if active {
        Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 40)
    } else {
        WELL_BG
    })
    .stroke(Stroke::new(
        1.0,
        if active { ACCENT_CYAN } else { PANEL_BORDER },
    ))
    .corner_radius(CornerRadius::same(4));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn render_inline_paste_box_drawer(
    app: &mut CompanionApp,
    ui: &mut Ui,
    body_w: f32,
    do_drawer_parse: &mut Option<(String, Option<EquippedSlot>)>,
) {
    Frame::new()
        .fill(WELL_BG)
        .stroke(Stroke::new(1.0, ACCENT_CYAN))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let drawer_w = (body_w - 22.0).max(160.0);
            ui.set_width(drawer_w);
            ui.set_max_width(drawer_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("PASTE BOX (SINGLE OR BATCH)")
                        .monospace()
                        .strong()
                        .size(10.5)
                        .color(ACCENT_CYAN),
                );
                let target_label = app
                    .gear_paste_target_slot
                    .map(|s| s.display_name())
                    .unwrap_or("Auto Slot");
                egui::ComboBox::from_id_salt("doll_paste_target_slot_combo")
                    .selected_text(target_label)
                    .width(135.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut app.gear_paste_target_slot, None, "Auto Slot");
                        for slot in EquippedSlot::ALL {
                            ui.selectable_value(
                                &mut app.gear_paste_target_slot,
                                Some(slot),
                                slot.display_name(),
                            );
                        }
                    });
                if ui.small_button("Close").clicked() {
                    app.gear_paste_drawer_open = false;
                }
            });
            ui.add(
                egui::TextEdit::multiline(&mut app.gear_paste_drawer_text)
                    .desired_rows(3)
                    .desired_width(drawer_w)
                    .font(FontId::monospace(11.0))
                    .hint_text("Hover item(s) in PoE 2, press Ctrl+C, and paste here..."),
            );
            ui.horizontal_wrapped(|ui| {
                let has_text = !app.gear_paste_drawer_text.trim().is_empty();
                if theme::primary_button(ui, "Parse & Equip", has_text).clicked() && has_text {
                    *do_drawer_parse = Some((
                        app.gear_paste_drawer_text.clone(),
                        app.gear_paste_target_slot,
                    ));
                }
                if ui.button("Clear Box").clicked() {
                    app.gear_paste_drawer_text.clear();
                }
                if let Some((fb, is_err)) = &app.last_gear_paste_feedback {
                    ui.label(
                        RichText::new(fb)
                            .size(11.0)
                            .color(if *is_err { RED } else { GREEN }),
                    );
                }
            });
        });
}

fn render_equipped_item_card(
    ui: &mut Ui,
    body_w: f32,
    item: &EquippedItem,
    eval: Option<&EquippedSlotEvaluation>,
    priority: Option<&GearSlotPriority>,
) {
    let (card_border, head_bg, title_col) = match item.rarity {
        ItemRarity::Rare => (
            Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 133),
            Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 30),
            RARITY_RARE_NAME,
        ),
        ItemRarity::Unique => (
            Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 165),
            Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 40),
            RARITY_UNIQUE_NAME,
        ),
        ItemRarity::Magic => (
            Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 140),
            Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 36),
            RARITY_MAGIC_NAME,
        ),
        ItemRarity::Normal => (
            PANEL_BORDER_HI,
            Color32::from_rgba_unmultiplied(0x94, 0xA3, 0xB8, 22),
            TXT_PRIMARY,
        ),
    };

    Frame::new()
        .fill(WELL_BG)
        .stroke(Stroke::new(1.0, card_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let cw = (body_w - 2.0).max(160.0);
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 0.0;

            // Rarity-tinted item header strip.
            Frame::new()
                .fill(head_bg)
                .corner_radius(CornerRadius {
                    nw: 7,
                    ne: 7,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::symmetric(11, 5))
                .show(ui, |ui| {
                    ui.set_width((cw - 22.0).max(120.0));
                    let name_max_chars = if cw < 420.0 { 22 } else { 34 };
                    let base_max_chars = if cw < 420.0 { 26 } else { 38 };
                    let display_name = truncate_chars(&item.item_name, name_max_chars);
                    let display_base = truncate_chars(&item.base_type, base_max_chars);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let name_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&display_name)
                                        .strong()
                                        .size(14.0)
                                        .color(title_col),
                                )
                                .truncate(),
                            );
                            if display_name != item.item_name {
                                name_resp.on_hover_text(&item.item_name);
                            }
                            let base_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&display_base).size(11.5).color(TXT_MUTED),
                                )
                                .truncate(),
                            );
                            if display_base != item.base_type {
                                base_resp.on_hover_text(&item.base_type);
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let total_mods = item.implicit_mods.len() + item.mods.len();
                            let lvl_part = item
                                .item_level
                                .map(|lv| format!("iLvl {lv} · "))
                                .or_else(|| item.requires_level.map(|lv| format!("Req Lv {lv} · ")))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!(
                                    "{lvl_part}{total_mods} mods · {}",
                                    rarity_label(item.rarity)
                                ))
                                .monospace()
                                .size(10.5)
                                .color(title_col),
                            );
                        });
                    });
                });

            // Uncapped mod readout: separate IMPLICIT section + scrollable full explicit list (`v0.5.0`).
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::symmetric(11, 6))
                .show(ui, |ui| {
                    ui.set_width((cw - 22.0).max(120.0));
                    ui.spacing_mut().item_spacing.y = 3.0;

                    if item.implicit_mods.is_empty() && item.mods.is_empty() {
                        ui.label(
                            RichText::new(format!("{} ({})", item.base_type, item.item_class))
                                .size(11.0)
                                .color(TXT_MUTED),
                        );
                    } else {
                        ScrollArea::vertical()
                            .id_salt(("v05_equipped_item_mods", &item.item_name, item.item_level))
                            .max_height(230.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width((cw - 28.0).max(116.0));
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.spacing_mut().interact_size.y = 14.0;

                                if !item.implicit_mods.is_empty() {
                                    ui.label(
                                        RichText::new("IMPLICIT")
                                            .monospace()
                                            .strong()
                                            .size(9.5)
                                            .color(GOLD),
                                    );
                                    for imp in &item.implicit_mods {
                                        let is_hit = mod_matches_any_priority(imp, priority);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            ui.label(
                                                RichText::new(if is_hit { "✓" } else { "◆" })
                                                    .strong()
                                                    .size(10.5)
                                                    .color(if is_hit {
                                                        ACCENT_GREEN_TXT
                                                    } else {
                                                        GOLD
                                                    }),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(imp).size(11.0).color(
                                                        if is_hit {
                                                            ACCENT_GREEN_TXT
                                                        } else {
                                                            RARITY_RARE_NAME
                                                        },
                                                    ),
                                                )
                                                .wrap(),
                                            );
                                        });
                                    }
                                    if !item.mods.is_empty() {
                                        ui.add_space(2.0);
                                        let (sep_rect, _) = ui.allocate_exact_size(
                                            vec2((cw - 32.0).max(100.0), 1.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            sep_rect,
                                            0.0,
                                            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 18),
                                        );
                                        ui.add_space(2.0);
                                    }
                                }

                                for m in &item.mods {
                                    let is_hit = mod_matches_any_priority(m, priority);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(
                                            RichText::new(if is_hit { "✓" } else { "·" })
                                                .strong()
                                                .size(11.0)
                                                .color(if is_hit {
                                                    ACCENT_GREEN_TXT
                                                } else {
                                                    TXT_DIM
                                                }),
                                        );
                                        ui.add(
                                            egui::Label::new(RichText::new(m).size(11.0).color(
                                                if is_hit { ACCENT_GREEN_TXT } else { TXT_MOD },
                                            ))
                                            .wrap(),
                                        );
                                    });
                                }
                            });
                    }

                    if let Some(ev) = eval
                        && ev.grade == SlotUpgradeGrade::UpgradePriority
                    {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("Upgrade note: {}", ev.reason))
                                .size(10.5)
                                .color(RED),
                        );
                    }
                });
        });
}

/// Returns `true` when `mod_line` matches any ranked priority stat in `priority`
/// with strict element-specific checks for resistances and elemental damage (`v0.3.3 F6`).
pub fn mod_matches_any_priority(mod_line: &str, priority: Option<&GearSlotPriority>) -> bool {
    let Some(gp) = priority else {
        return false;
    };
    let (mod_norm, _) = normalize_stat_phrase(mod_line);
    let mod_stat_id = resolve_trade2_stat_id(mod_line);
    let mod_lower = mod_line.to_ascii_lowercase();

    for stat in &gp.ranked_stats {
        if let (Some(a), Some(b)) = (mod_stat_id, resolve_trade2_stat_id(stat))
            && a == b
        {
            return true;
        }
        let stat_lower = stat.to_ascii_lowercase();
        let (stat_norm, _) = normalize_stat_phrase(stat);

        // Element-specific resistance matching (`F6`):
        // Specific element priority only matches that element or "all elemental resistances";
        // generic elemental resistance never matches chaos; generic total resistance matches all.
        if stat_lower.contains("resistance") {
            if !mod_lower.contains("resistance") {
                continue;
            }
            let mod_all_ele = mod_lower.contains("all elemental");
            let stat_fire = stat_lower.contains("fire");
            let stat_cold = stat_lower.contains("cold");
            let stat_light = stat_lower.contains("lightning");
            let stat_chaos = stat_lower.contains("chaos");
            if stat_fire || stat_cold || stat_light || stat_chaos {
                let matched_ele = (stat_fire && (mod_lower.contains("fire") || mod_all_ele))
                    || (stat_cold && (mod_lower.contains("cold") || mod_all_ele))
                    || (stat_light && (mod_lower.contains("lightning") || mod_all_ele))
                    || (stat_chaos && mod_lower.contains("chaos"));
                if matched_ele {
                    return true;
                }
                continue;
            }
            if stat_lower.contains("elemental") {
                if mod_all_ele
                    || mod_lower.contains("fire")
                    || mod_lower.contains("cold")
                    || mod_lower.contains("lightning")
                {
                    return true;
                }
                continue;
            }
            return true;
        }

        // Element-specific damage matching (`F6`): Cold Damage priority never matches Fire/Lightning.
        let stat_has_damage = stat_lower.contains("damage");
        if stat_has_damage {
            let stat_phys = stat_lower.contains("physical");
            let stat_cold = stat_lower.contains("cold");
            let stat_fire = stat_lower.contains("fire");
            let stat_light = stat_lower.contains("lightning");
            let stat_chaos = stat_lower.contains("chaos");
            if stat_phys || stat_cold || stat_fire || stat_light || stat_chaos {
                if !mod_lower.contains("damage") {
                    continue;
                }
                let matched_dmg = (stat_phys && mod_lower.contains("physical"))
                    || (stat_cold && mod_lower.contains("cold"))
                    || (stat_fire && mod_lower.contains("fire"))
                    || (stat_light && mod_lower.contains("lightning"))
                    || (stat_chaos && mod_lower.contains("chaos"));
                if matched_dmg {
                    return true;
                }
                continue;
            }
        }

        if !stat_norm.is_empty() && (mod_norm.contains(&stat_norm) || stat_norm.contains(&mod_norm))
        {
            return true;
        }
        if (stat_lower.contains("maximum life") && mod_lower.contains("maximum life"))
            || (stat_lower.contains("movement speed") && mod_lower.contains("movement speed"))
            || (stat_lower.contains("attack speed") && mod_lower.contains("attack speed"))
            || (stat_lower.contains("critical") && mod_lower.contains("critical"))
            || (stat_lower.contains("projectile") && mod_lower.contains("projectile"))
            || (stat_lower.contains("minion") && mod_lower.contains("minion"))
            || (stat_lower.contains("melee") && mod_lower.contains("melee"))
            || (stat_lower.contains("spirit") && mod_lower.contains("spirit"))
        {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn render_build_priorities_card(
    ui: &mut Ui,
    body_w: f32,
    gp: &GearSlotPriority,
    has_equipped_item: bool,
    eval: Option<&EquippedSlotEvaluation>,
    flex_target: Option<ResistanceKind>,
    do_trade_unique: &mut Option<String>,
    open_edit_ladder_req: &mut bool,
) {
    let has_flex_stat = gp
        .ranked_stats
        .iter()
        .any(|s| is_generic_elemental_resistance_priority(s));

    Frame::new()
        .fill(PLATE_BG)
        .stroke(Stroke::new(1.0, PANEL_BORDER))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(12, 7))
        .show(ui, |ui| {
            let cw = (body_w - 26.0).max(140.0);
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 3.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("BUILD STAT PRIORITIES (#1–#6)")
                        .strong()
                        .size(10.5)
                        .color(ACCENT_ORANGE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Edit Ladder")
                                    .strong()
                                    .size(10.0)
                                    .color(TXT_PRIMARY),
                            )
                            .fill(WELL_BG)
                            .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                            .corner_radius(CornerRadius::same(4)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(
                            "Open Edit Stage drawer to edit this slot's #1-#6 priority ladder",
                        )
                        .clicked()
                    {
                        *open_edit_ladder_req = true;
                    }
                    if let Some(target) = flex_target
                        && has_flex_stat
                    {
                        status_pill(
                            ui,
                            &format!("Flex → {}", target.short_label()),
                            ACCENT_CYAN_TXT,
                            Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 32),
                            ACCENT_CYAN,
                        );
                    }
                });
            });

            if let Some(advice) = gp.base_implicit_advice.as_deref()
                && !advice.trim().is_empty()
            {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Base / Implicit: {}", advice.trim()))
                            .size(10.5)
                            .color(ACCENT_CYAN_TXT),
                    )
                    .wrap(),
                );
            } else if let Some(base) = gp.recommended_base.as_deref()
                && !base.trim().is_empty()
            {
                ui.label(
                    RichText::new(format!("Base: {}", truncate_chars(base, 36)))
                        .size(10.5)
                        .color(ACCENT_CYAN_TXT),
                );
            }

            if let Some(uniq) = gp.leveling_unique.as_deref()
                && !uniq.trim().is_empty()
            {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Unique tip: {}", uniq.trim()))
                            .size(10.5)
                            .color(GOLD),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("Trade Unique")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            *do_trade_unique = Some(uniq.to_string());
                        }
                    });
                });
            }

            for (idx, stat) in gp.ranked_stats.iter().take(6).enumerate() {
                let (sep_rect, _) = ui.allocate_exact_size(vec2(cw, 1.0), Sense::hover());
                ui.painter().rect_filled(
                    sep_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 14),
                );
                let is_primary = idx < 3;
                let rank_color = match idx {
                    0 => ACCENT_ORANGE,
                    1 => ACCENT_CYAN,
                    2 => TXT_MUTED,
                    _ => TXT_DIM,
                };
                let matched = eval.is_some_and(|e| e.matched_stats.iter().any(|m| m == stat));

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(format!("#{}", idx + 1))
                            .monospace()
                            .strong()
                            .size(if is_primary { 11.0 } else { 10.0 })
                            .color(rank_color),
                    );
                    let display_stat = nem_poe2_core::humanize_stat_priority_label(stat);
                    let flex_suffix = if let Some(target) = flex_target
                        && is_generic_elemental_resistance_priority(stat)
                    {
                        format!(" (→ {})", target.short_label())
                    } else {
                        String::new()
                    };
                    let row_text = format!("{display_stat}{flex_suffix}");
                    ui.add(
                        egui::Label::new(
                            RichText::new(truncate_chars(&row_text, 36))
                                .size(if is_primary { 11.5 } else { 10.5 })
                                .color(if is_primary { TXT_PRIMARY } else { TXT_MUTED }),
                        )
                        .truncate(),
                    )
                    .on_hover_text(stat);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if has_equipped_item {
                            if matched {
                                status_pill(
                                    ui,
                                    "MATCHED",
                                    ACCENT_GREEN_TXT,
                                    Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 38),
                                    Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 115),
                                );
                            } else if is_primary {
                                status_pill(
                                    ui,
                                    "UPGRADE TARGET",
                                    RARITY_UNIQUE_NAME,
                                    Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 30),
                                    Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 102),
                                );
                            } else {
                                ui.label(
                                    RichText::new("BONUS").monospace().size(9.5).color(TXT_DIM),
                                );
                            }
                        } else {
                            ui.label(
                                RichText::new(if is_primary { "TARGET" } else { "NICE" })
                                    .monospace()
                                    .size(9.5)
                                    .color(TXT_DIM),
                            );
                        }
                    });
                });
            }
        });
}

fn status_pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32, border: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).strong().size(9.5).color(fg));
        });
}

fn render_flask_charm_tips_card(ui: &mut Ui, body_w: f32, slot: EquippedSlot) {
    let (title, tips) = match slot {
        EquippedSlot::LifeFlask => (
            "LIFE FLASK PRIORITIES",
            [
                "Keep base tier current with your character level (Lesser -> Ultimate).",
                "Look for % of Recovery applied Instantly and Charges gained per Second.",
                "Click Find Upgrade on Trade2 above to browse flask.life listings.",
            ],
        ),
        EquippedSlot::ManaFlask => (
            "MANA FLASK PRIORITIES",
            [
                "Upgrade tier when skills outpace regen or boss fights drain mana.",
                "Look for increased Amount Recovered, increased Charges, or Charges/sec.",
                "Click Find Upgrade on Trade2 above to browse flask.mana listings.",
            ],
        ),
        _ => (
            "POE 2 CHARM PRIORITIES",
            [
                "Charms trigger automatically on Freeze, Stun, Bleed, or Elemental hits.",
                "Belt implicit grants 1–3 active Charm slots; prioritize Freeze/Stun first.",
                "Click Find Upgrade on Trade2 above to browse flask.charm listings.",
            ],
        ),
    };

    Frame::new()
        .fill(PLATE_BG)
        .stroke(Stroke::new(1.0, PANEL_BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            let cw = (body_w - 30.0).max(140.0);
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.label(
                RichText::new(title)
                    .strong()
                    .size(11.0)
                    .color(ACCENT_ORANGE),
            );
            for (idx, tip) in tips.iter().enumerate() {
                let rank_col = match idx {
                    0 => ACCENT_ORANGE,
                    1 => ACCENT_CYAN,
                    _ => TXT_MUTED,
                };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("#{}", idx + 1))
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(rank_col),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(*tip).size(11.5).color(TXT_PRIMARY)).wrap(),
                    );
                });
            }
        });
}

fn rarity_label(rarity: ItemRarity) -> &'static str {
    match rarity {
        ItemRarity::Normal => "NORMAL",
        ItemRarity::Magic => "MAGIC",
        ItemRarity::Rare => "RARE",
        ItemRarity::Unique => "UNIQUE",
    }
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let prefix: String = trimmed.chars().take(keep).collect();
    format!("{prefix}…")
}

/// Kept public for API compatibility with existing callers/tests.
pub fn draw_slot_silhouette(
    _painter: &egui::Painter,
    _rect: Rect,
    _slot: EquippedSlot,
    _color: Color32,
) {
    // v0.3.3 renders all 64 embedded dark-fantasy PNG icons via `PaperDollIconCache`.
}

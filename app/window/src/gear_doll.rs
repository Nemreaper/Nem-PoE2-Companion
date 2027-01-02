//! Visual Equipped Gear True PoE 2 Paper-Doll & Direct Trade2 Centerpiece
//! (`Tab 3: 3. Gear & Trade` — Round 4 Nem-Obsidian Orange redesign):
//! - Equal-height ~50/50 split with pixel-aligned `52px` headers and pinned bottom
//!   footers (`Gear Readiness Strip` on left; `NeverSink Filter` bar pinned outside
//!   scroll body on right so it never clips at `1280×820`)
//! - Neutralized warm-obsidian gunmetal empty Paper Doll icons (zero blue tint),
//!   Helmet & Body Armour locked on the center axis (`CX = 310.0`), Blaze Orange
//!   selected slot highlight (`#FF6A00`)
//! - Compact solid orange `Find Upgrade on Trade2` CTA paired beside an explicit
//!   `16×16` checked `Instant Buyout: ON/OFF` toggle + compact `Copy URL` & `Clear`
//! - Single wrapping dynamic Trade2 query-parameter chip bar directly below CTA
//! - Uniform `#1`–`#6` Build Stat Priorities (all 6 identical brightness/size) with
//!   interactive `USE` checkboxes, `YOURS` column, and `TARGET`/`NICE` tags
//! - Preserves `Clear Gear` confirmation modal trigger & `Undo Clear` header button (`51b7717f`)

use std::collections::BTreeMap;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, Ui, pos2, vec2,
};
use nem_poe2_core::{
    AffixAvailability, ArmorDefenseArchetype, EquippedGearTotals, EquippedItem, EquippedSlot,
    EquippedSlotEvaluation, GearEvaluationSummary, GearSlotPriority, GoodToHaveCandidate,
    ItemRarity, LevelBracket, LevelBracketTier, MAX_BUILD_PRIORITY_STATS, MAX_GOOD_TO_HAVE_STATS,
    MAX_TRADE2_STATS_PER_QUERY, NeverSinkStrictness, ResistanceKind, SlotUpgradeGrade,
    Trade2CountMatchRule, Trade2SlotUserPrefs, Trade2Status, WeaponSet,
    aggregate_equipped_totals_for_weapon_set, default_armor_defense_archetype_for_build,
    effective_armor_defense_archetype, evaluate_affix, format_affix_range, format_scaled_roll,
    is_generic_elemental_resistance_priority, is_min_prefill_exempt, normalize_stat_phrase,
    parse_scaled_roll_input, resolve_auto_count_min, resolve_trade2_stat_id,
};

use crate::app::{CompanionApp, Pob2UiDeltaStatus, now_unix_ms};
use crate::paper_doll_icons::{
    PaperDollIconKey, fit_aspect_rect, resolve_slot_icon_key, slot_icon_uv,
};
use crate::theme::{
    self, BG_ELEVATED, BG_INPUT, BG_PANEL_HEADER, BG_PLATE, BG_PLATE_ALT, BG_SURFACE, BG_VOID,
    BORDER, BORDER_STRONG, BORDER_SUBTLE, BRAND, BRAND_BORDER, BRAND_SOFT, BRAND_TEXT_LIGHT,
    BRONZE, GOLD, GOLD_SOFT, GOLD_TXT, GREEN, GREEN_SOFT, GREEN_TXT, INK, INK_BODY, INK_DIM,
    INK_MUTED, INK_ON_BRAND, INK_SECONDARY, RED, RED_SOFT, body, display, mono, monob, semi,
};

// ---------------------------------------------------------------------------
// Round 4 Pure Nem-Obsidian Paper Doll Tokens (Zero Navy Blue)
// ---------------------------------------------------------------------------

const PANEL_BG: Color32 = BG_PLATE; // #161616
const PANEL_HEADER_BG: Color32 = BG_PANEL_HEADER; // #181818
pub const PAPER_DOLL_STAGE_BG: Color32 = Color32::from_rgb(0x11, 0x11, 0x11); // #111111
const PANEL_BORDER: Color32 = BORDER; // #2D2D2D
const PANEL_BORDER_HI: Color32 = BORDER_STRONG; // #424242
const SLOT_EMPTY_BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
const SLOT_HOVER_BG: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x1B);
const SLOT_HOVER_BORDER: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
const CHARM_FRAME_BG: Color32 = BG_INPUT; // #0F0F0F

// Protected PoE 2 Item Rarity Semantic Colors (Never Muted).
const RARITY_RARE: Color32 = Color32::from_rgb(0xE6, 0xC1, 0x67);
const RARITY_RARE_NAME: Color32 = Color32::from_rgb(0xF7, 0xDF, 0xA0);
const RARITY_UNIQUE: Color32 = Color32::from_rgb(0xD9, 0x77, 0x36);
const RARITY_UNIQUE_NAME: Color32 = Color32::from_rgb(0xFD, 0xBA, 0x74);
const RARITY_MAGIC: Color32 = Color32::from_rgb(0x7A, 0xA2, 0xF7);
const RARITY_MAGIC_NAME: Color32 = Color32::from_rgb(0xBF, 0xDB, 0xFE);

/// Canonical unscaled Paper Doll canvas width (`Center Axis CX = 310.0`).
pub const PAPER_DOLL_CANVAS_WIDTH: f32 = 620.0;
/// Canonical unscaled Paper Doll canvas height.
pub const PAPER_DOLL_CANVAS_HEIGHT: f32 = 516.0;
/// Minimum responsive scale factor for narrow windows (`960x600`).
pub const PAPER_DOLL_MIN_SCALE: f32 = 0.78;
/// Maximum responsive scale factor for generous `1920x1080` presence.
pub const PAPER_DOLL_MAX_SCALE: f32 = 1.28;

/// Computes the exact responsive scale factor `s`.
pub fn compute_paper_doll_scale(avail_w: f32, avail_h: f32) -> f32 {
    (avail_w / PAPER_DOLL_CANVAS_WIDTH)
        .min(avail_h / PAPER_DOLL_CANVAS_HEIGHT)
        .clamp(PAPER_DOLL_MIN_SCALE, PAPER_DOLL_MAX_SCALE)
}

/// Exact deterministic geometry of the Paper Doll inside `stage_rect`.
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
/// `stage_rect` (Helmet, Body Armour, Belt, and Charm 2 strictly share `CX = 310.0`).
pub fn compute_paper_doll_layout(stage_rect: Rect, weapon_set: WeaponSet) -> PaperDollLayout {
    let pad_x = ((stage_rect.width() - PAPER_DOLL_CANVAS_WIDTH).max(0.0) * 0.5).min(16.0);
    let pad_y = ((stage_rect.height() - PAPER_DOLL_CANVAS_HEIGHT).max(0.0) * 0.5).min(14.0);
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

    // Exact symmetric coordinates around Center Axis CX = 310.0:
    let main_hand_tabs = [
        rect_at(34.0, 4.0, 44.0, 22.0),
        rect_at(82.0, 4.0, 44.0, 22.0),
    ];
    let off_hand_tabs = [
        rect_at(494.0, 4.0, 44.0, 22.0),
        rect_at(542.0, 4.0, 44.0, 22.0),
    ];

    let charm_strip_rect = rect_at(186.0, 418.0, 248.0, 76.0);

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
    slot_rects.insert(EquippedSlot::LifeFlask, rect_at(104.0, 406.0, 72.0, 98.0));
    slot_rects.insert(EquippedSlot::Charm1, rect_at(192.0, 423.0, 76.0, 66.0));
    slot_rects.insert(EquippedSlot::Charm2, rect_at(272.0, 423.0, 76.0, 66.0));
    slot_rects.insert(EquippedSlot::Charm3, rect_at(352.0, 423.0, 76.0, 66.0));
    slot_rects.insert(EquippedSlot::ManaFlask, rect_at(444.0, 406.0, 72.0, 98.0));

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

/// Renders **`3. Gear & Trade`** (`AppTab::GearAndTrade`) with equal-height ~50/50
/// split, pixel-aligned `52px` headers, and pinned bottom footers.
pub fn render_gear_and_trade_tab(
    app: &mut CompanionApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    work_w: f32,
    work_h: f32,
) {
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
    let mut do_undo_clear = false;
    let mut do_clear_slot: Option<EquippedSlot> = None;
    let mut do_trade_slot: Option<EquippedSlot> = None;
    let mut do_copy_trade_url: Option<EquippedSlot> = None;
    let mut do_trade_unique: Option<String> = None;
    let mut select_slot_req: Option<EquippedSlot> = None;
    let mut switch_weapon_set_req: Option<WeaponSet> = None;
    let mut select_ns_strictness_req: Option<NeverSinkStrictness> = None;
    let mut deploy_neversink_req = false;
    let mut open_author_filter_url: Option<String> = None;
    let mut toggle_batch_paste_req = false;
    let mut load_pob2_gear_req = false;
    let mut open_edit_ladder_req = false;
    let mut toggle_instant_buyout_req = false;
    let mut toggle_stat_use_req: Option<(EquippedSlot, usize, usize)> = None;
    let mut set_armor_defense_req: Option<Option<ArmorDefenseArchetype>> = None;
    let mut v060_actions = Trade2V060Actions::default();

    let flex_target = app.active_resistance_flex_target();
    let has_pob2_gear = app
        .session
        .pob2_reference_gear_for(&active_build.id, app.selected_bracket_idx)
        .is_some();
    let batch_paste_on = app.batch_paste.is_enabled();
    let batch_paste_remaining_s =
        (app.batch_paste.remaining_idle_ms(now_unix_ms()) / 1000).min(120);

    let avail_w = work_w.floor().max(240.0);
    let avail_h = work_h.floor().max(320.0);
    let side_by_side = avail_w >= 840.0;
    let split_gap = 12.0_f32;
    let left_w = if side_by_side {
        ((avail_w - split_gap) * 0.50).floor().max(460.0)
    } else {
        (avail_w - 22.0).floor().max(240.0)
    };
    let right_w = if side_by_side {
        (avail_w - split_gap - left_w).floor().max(360.0)
    } else {
        left_w
    };

    let footer_h = if right_w >= 640.0 { 62.0 } else { 66.0 };
    let header_h = 52.0;

    let render_doll_pane = |ui: &mut Ui,
                            pane_w: f32,
                            pane_h: f32,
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
                let inner_h = (pane_h - 2.0).max(360.0);
                ui.set_min_size(vec2(inner_w, inner_h));
                ui.set_max_size(vec2(inner_w, inner_h));
                ui.spacing_mut().item_spacing.y = 0.0;

                // 52px Left Panel Header (`YOUR GEAR` | `[Set I | Set II]` + `Batch Paste` + optional `PoB2 Gear`).
                render_doll_panel_header(
                    ui,
                    inner_w,
                    header_h,
                    active_weapon_set,
                    batch_paste_on,
                    batch_paste_remaining_s,
                    has_pob2_gear,
                    switch_ws,
                    do_paste,
                    toggle_batch,
                    load_pob2,
                );

                // Center Paper Doll Stage (`PAPER_DOLL_STAGE_BG = #111111`).
                // Matches Right Pane exact vertical sum: header_h + 1px + stage_h + 1px + footer_h == inner_h.
                let stage_h = (inner_h - header_h - 1.0 - 1.0 - footer_h).max(320.0);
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

                // Pinned Bottom Gear Readiness Strip (`#181818`, pixel-aligned with Right NeverSink footer!).
                let (f_div, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
                ui.painter().rect_filled(f_div, 0.0, PANEL_BORDER);
                let (foot_rect, _) =
                    ui.allocate_exact_size(vec2(inner_w, footer_h), Sense::hover());
                ui.painter().rect_filled(
                    foot_rect,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 9,
                        se: 9,
                    },
                    PANEL_HEADER_BG,
                );
                let f_inner = foot_rect.shrink2(vec2(14.0, 0.0));
                let charm_count = [
                    EquippedSlot::Charm1,
                    EquippedSlot::Charm2,
                    EquippedSlot::Charm3,
                ]
                .iter()
                .filter(|s| equipped_map.contains_key(s))
                .count();
                let non_charm_eq = totals.equipped_count.saturating_sub(charm_count);
                ui.scope_builder(egui::UiBuilder::new().max_rect(f_inner), |ui| {
                    ui.set_clip_rect(foot_rect.intersect(ui.clip_rect()));
                    ui.set_min_size(f_inner.size());
                    ui.set_max_size(f_inner.size());
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Equipped {non_charm_eq}/12 · Set {} · {charm_count}/3 Charms",
                                active_weapon_set.label()
                            ))
                            .font(mono(12.0))
                            .color(INK_MUTED),
                        );
                        if inner_w >= 540.0 {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("PoE 2: Ctrl+C → Ctrl+V")
                                            .font(mono(12.0))
                                            .color(INK_DIM),
                                    );
                                },
                            );
                        }
                    });
                });
            });
    };

    if side_by_side {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = split_gap;

            ui.allocate_ui_with_layout(
                vec2(left_w, avail_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    render_doll_pane(
                        ui,
                        left_w,
                        avail_h,
                        &mut switch_weapon_set_req,
                        &mut select_slot_req,
                        &mut do_paste_clipboard,
                        &mut toggle_batch_paste_req,
                        &mut load_pob2_gear_req,
                    );
                },
            );

            ui.allocate_ui_with_layout(
                vec2(right_w, avail_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    ui.set_max_width(right_w);
                    render_selected_slot_inspector(
                        app,
                        ui,
                        right_w,
                        avail_h,
                        header_h,
                        footer_h,
                        &bracket,
                        &equipped_map,
                        &totals,
                        &gear_eval,
                        active_weapon_set,
                        flex_target,
                        selected_icon_key,
                        selected_icon_handle.as_ref(),
                        &mut select_slot_req,
                        &mut do_drawer_parse,
                        &mut do_clear_slot,
                        &mut do_clear_all,
                        &mut do_undo_clear,
                        &mut do_trade_slot,
                        &mut do_copy_trade_url,
                        &mut do_trade_unique,
                        &mut select_ns_strictness_req,
                        &mut deploy_neversink_req,
                        &mut open_author_filter_url,
                        &mut open_edit_ladder_req,
                        &mut toggle_instant_buyout_req,
                        &mut toggle_stat_use_req,
                        &mut set_armor_defense_req,
                        &mut v060_actions,
                    );
                },
            );
        });
    } else {
        ScrollArea::vertical()
            .id_salt("v04_gear_trade_scroll")
            .max_width((avail_w - 4.0).max(200.0))
            .auto_shrink([true, false])
            .show(ui, |ui| {
                ui.set_width(left_w);
                ui.set_max_width(left_w);
                ui.spacing_mut().item_spacing.y = 10.0;
                let stacked_doll_h = 540.0_f32;
                render_doll_pane(
                    ui,
                    left_w,
                    stacked_doll_h,
                    &mut switch_weapon_set_req,
                    &mut select_slot_req,
                    &mut do_paste_clipboard,
                    &mut toggle_batch_paste_req,
                    &mut load_pob2_gear_req,
                );
                render_selected_slot_inspector(
                    app,
                    ui,
                    right_w,
                    580.0,
                    header_h,
                    footer_h,
                    &bracket,
                    &equipped_map,
                    &totals,
                    &gear_eval,
                    active_weapon_set,
                    flex_target,
                    selected_icon_key,
                    selected_icon_handle.as_ref(),
                    &mut select_slot_req,
                    &mut do_drawer_parse,
                    &mut do_clear_slot,
                    &mut do_clear_all,
                    &mut do_undo_clear,
                    &mut do_trade_slot,
                    &mut do_copy_trade_url,
                    &mut do_trade_unique,
                    &mut select_ns_strictness_req,
                    &mut deploy_neversink_req,
                    &mut open_author_filter_url,
                    &mut open_edit_ladder_req,
                    &mut toggle_instant_buyout_req,
                    &mut toggle_stat_use_req,
                    &mut set_armor_defense_req,
                    &mut v060_actions,
                );
            });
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
    if let Some((slot, rank_idx, total)) = toggle_stat_use_req {
        app.toggle_trade2_stat_included(slot, rank_idx, total);
    }
    if let Some((slot, disabled)) = v060_actions.set_level_gate {
        app.set_trade2_level_gate_disabled(slot, disabled);
    }
    if let Some((slot, rule)) = v060_actions.set_match_rule {
        app.set_trade2_count_match_rule(slot, rule);
    }
    if let Some((slot, phrase)) = v060_actions.toggle_gth_phrase {
        app.toggle_trade2_good_to_have(slot, &phrase);
    }
    if let Some(slot) = v060_actions.swap_gth_slot {
        app.swap_locked_priority_for_good_to_have(slot);
    }
    if let Some((slot, currently_expanded)) = v060_actions.toggle_gth_expand {
        app.toggle_trade2_gth_expanded(slot, currently_expanded);
    }
    for (slot, stat_id, val) in v060_actions.min_overrides {
        app.set_trade2_stat_min_override(slot, &stat_id, val);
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
        let _ = app.clear_equipped_slot_with_undo(slot);
    } else if do_clear_all {
        let _ = app.request_clear_all_equipped_gear();
    } else if do_undo_clear {
        let _ = app.undo_last_gear_clear();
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
    if let Some(url) = open_author_filter_url {
        app.open_external_url(&url);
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
    if let Some(arch) = set_armor_defense_req {
        app.set_active_build_armor_defense_archetype(arch);
    }
}

// ---------------------------------------------------------------------------
// 2. Left Pane: `52px` Paper Doll Header, Stage Backdrop, Weapon Tabs & 15 Slots
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_doll_panel_header(
    ui: &mut Ui,
    width: f32,
    header_h: f32,
    active_weapon_set: WeaponSet,
    batch_paste_on: bool,
    batch_paste_remaining_s: u64,
    has_pob2_gear: bool,
    switch_weapon_set_req: &mut Option<WeaponSet>,
    _do_paste_clipboard: &mut Option<Option<EquippedSlot>>,
    toggle_batch_paste_req: &mut bool,
    load_pob2_gear_req: &mut bool,
) {
    let (header_rect, _) = ui.allocate_exact_size(vec2(width, header_h), Sense::hover());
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

    let compact = width < 540.0;
    let inner = header_rect.shrink2(vec2(14.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(header_rect.intersect(ui.clip_rect()));
        ui.set_min_size(inner.size());
        ui.set_max_size(inner.size());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            theme::section_accent_title(ui, "YOUR GEAR", 13.0);

            // Recessed `#090909` `[Set I | Set II]` segmented switch (`#FF6A00` active!) directly beside YOUR GEAR.
            Frame::new()
                .fill(BG_VOID)
                .stroke(Stroke::new(1.0, PANEL_BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (ws, lbl) in [(WeaponSet::Set1, "Set I"), (WeaponSet::Set2, "Set II")]
                        {
                            let on = ws == active_weapon_set;
                            let b = egui::Button::new(
                                RichText::new(lbl).font(semi(12.0)).color(if on {
                                    INK_ON_BRAND
                                } else {
                                    INK_MUTED
                                }),
                            )
                            .fill(if on { BRAND } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(4))
                            .min_size(vec2(44.0, 26.0));
                            if ui
                                .add(b)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                *switch_weapon_set_req = Some(ws);
                            }
                        }
                    });
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // Auto-pausing Batch Paste ON/OFF toggle.
                let batch_lbl = if batch_paste_on {
                    "Batch Paste: ON"
                } else {
                    "Batch Paste: OFF"
                };
                let batch_btn = egui::Button::new(
                    RichText::new(batch_lbl).font(semi(12.0)).color(
                        if batch_paste_on {
                            GREEN_TXT
                        } else {
                            INK_BODY
                        },
                    ),
                )
                .fill(if batch_paste_on {
                    GREEN_SOFT
                } else {
                    BG_ELEVATED
                })
                .stroke(Stroke::new(
                    1.0,
                    if batch_paste_on {
                        GREEN
                    } else {
                        PANEL_BORDER_HI
                    },
                ))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(0.0, 30.0));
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
                    let pob_lbl = if compact { "PoB2" } else { "Load PoB2 Gear" };
                    let pob_btn =
                        egui::Button::new(RichText::new(pob_lbl).font(semi(12.0)).color(GOLD_TXT))
                            .fill(GOLD_SOFT)
                            .stroke(Stroke::new(1.0, GOLD))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(vec2(0.0, 30.0));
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

    // Dedicated sibling 1px bottom divider strictly below the full 52px header bar.
    let (h_div, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(h_div, 0.0, PANEL_BORDER);
}

fn paint_doll_stage_backdrop(painter: &egui::Painter, stage_rect: Rect, layout: &PaperDollLayout) {
    painter.rect_filled(stage_rect, 0.0, PAPER_DOLL_STAGE_BG);

    // Subtle warm obsidian forge vignette behind Helmet / Body Armour / Belt column (zero blue!).
    let s = layout.scale;
    let spine_center = layout.canvas_rect.min + vec2(310.0 * s, 210.0 * s);
    painter.circle_filled(
        spine_center,
        190.0 * s,
        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 6),
    );

    // Framed 3-Charm horizontal strip bezel (`#0F0F0F` well, `#2D2D2D` border).
    let charm_r = (8.0 * s).round().clamp(5.0, 10.0) as u8;
    painter.rect_filled(
        layout.charm_strip_rect,
        CornerRadius::same(charm_r),
        CHARM_FRAME_BG,
    );
    painter.rect_stroke(
        layout.charm_strip_rect,
        CornerRadius::same(charm_r),
        Stroke::new(1.0, PANEL_BORDER),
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
            BRAND_SOFT
        } else if resp.hovered() {
            SLOT_HOVER_BG
        } else {
            BG_INPUT
        };
        let stroke_col = if is_active {
            BRAND
        } else if resp.hovered() {
            SLOT_HOVER_BORDER
        } else {
            PANEL_BORDER
        };
        let text_col = if is_active {
            BRAND_TEXT_LIGHT
        } else if resp.hovered() {
            INK
        } else if has_item {
            INK_MUTED
        } else {
            INK_DIM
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
            monob((12.0 * scale).clamp(12.0, 12.5)),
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
        let sockets_note = if item.socketed_items.is_empty() {
            String::new()
        } else {
            format!("\nSocketed: {}", item.socketed_items.join(", "))
        };
        format!(
            "{} — {} ({}){eval_note}{sockets_note}\nClick to inspect · Ctrl+V to replace",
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
    let rounding = CornerRadius::same((8.0 * scale).round().clamp(5.0, 9.0) as u8);
    let painter = ui.painter();

    // Protected PoE 2 rarity colors on neutral obsidian base; empty uses `#121212` / `#2D2D2D`.
    let (base_fill, top_tint, default_border, lbl_color, name_color) = if let Some(item) = equipped
    {
        match item.rarity {
            ItemRarity::Rare => (
                PANEL_BG,
                Some(Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 26)),
                Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 132),
                Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 224),
                RARITY_RARE_NAME,
            ),
            ItemRarity::Unique => (
                PANEL_BG,
                Some(Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 34)),
                Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 158),
                Color32::from_rgba_unmultiplied(0xF2, 0x96, 0x58, 240),
                RARITY_UNIQUE_NAME,
            ),
            ItemRarity::Magic => (
                PANEL_BG,
                Some(Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 30)),
                Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 136),
                Color32::from_rgba_unmultiplied(0x93, 0xB4, 0xFA, 235),
                RARITY_MAGIC_NAME,
            ),
            ItemRarity::Normal => (
                PANEL_BG,
                Some(Color32::from_rgba_unmultiplied(0xC8, 0xC8, 0xC8, 16)),
                PANEL_BORDER_HI,
                INK_MUTED,
                INK,
            ),
        }
    } else {
        (
            SLOT_EMPTY_BG,
            None,
            PANEL_BORDER,
            Color32::from_rgb(0xB8, 0xB8, 0xB8),
            INK_DIM,
        )
    };

    // Subtle Blaze Orange outer aura on selected slot (`#FF6A00`).
    if is_selected {
        painter.rect_stroke(
            slot_rect.expand(2.0),
            CornerRadius::same(((8.0 * scale) + 2.0).round().clamp(6.0, 11.0) as u8),
            Stroke::new(3.0, Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 48)),
            StrokeKind::Outside,
        );
    }

    let fill = if is_selected && equipped.is_none() {
        Color32::from_rgb(0x20, 0x16, 0x10)
    } else if hovered && equipped.is_none() {
        SLOT_HOVER_BG
    } else {
        base_fill
    };
    painter.rect_filled(slot_rect, rounding, fill);

    if let Some(tint) = top_tint {
        let tint_h = (slot_rect.height() * 0.68).max(20.0);
        let tint_rect = Rect::from_min_size(slot_rect.min, vec2(slot_rect.width(), tint_h));
        painter.rect_filled(tint_rect, rounding, tint);
    }

    let (stroke_w, stroke_color) = if is_selected {
        (2.0, BRAND)
    } else if hovered {
        (1.2, SLOT_HOVER_BORDER)
    } else {
        (1.0, default_border)
    };
    painter.rect_stroke(
        slot_rect,
        rounding,
        Stroke::new(stroke_w, stroke_color),
        StrokeKind::Inside,
    );

    let (pad_x, pad_y) = match slot {
        EquippedSlot::Belt => (5.0 * scale, 3.0 * scale),
        EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => {
            (2.0 * scale, 3.0 * scale)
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

    // Row 1: Uppercase slot label (top-left, or centered on narrow Charm tiles; hard >= 12px floor).
    let is_charm = slot.is_charm();
    let lbl_font_size = (12.0 * scale).clamp(12.0, 12.5);
    let top_row_h = (lbl_font_size + 2.0).ceil();
    let label_col = if is_selected {
        Color32::from_rgb(0xFF, 0xB4, 0x70)
    } else {
        lbl_color
    };
    let (lbl_pos, lbl_align) = if is_charm {
        (
            pos2(inner.center().x, inner.top() + top_row_h * 0.5),
            Align2::CENTER_CENTER,
        )
    } else {
        (
            pos2(inner.left(), inner.top() + top_row_h * 0.5),
            Align2::LEFT_CENTER,
        )
    };
    clip_painter.text(
        lbl_pos,
        lbl_align,
        doll_tile_label(slot),
        FontId::new(lbl_font_size, egui::FontFamily::Name("semi".into())),
        label_col,
    );

    // Row 3 (bottom): Centered item name or muted "Empty" (hard >= 12px floor),
    // truncated against measured egui galley width so it never clips outside `inner`.
    let name_font_size = if equipped.is_some() && !is_charm {
        (12.0 * scale).clamp(12.0, 12.5)
    } else {
        12.0
    };
    let foot_h = (name_font_size + 2.0).ceil();
    let foot_y = inner.bottom() - foot_h * 0.5;
    let foot_font = FontId::new(name_font_size, egui::FontFamily::Name("semi".into()));
    let raw_foot_text = if let Some(item) = equipped {
        item.item_name.as_str()
    } else {
        "Empty"
    };
    let foot_max_w = (slot_rect.width() - 6.0).max(1.0);
    let foot_galley = layout_truncated_single_line(
        &clip_painter,
        raw_foot_text,
        foot_font,
        name_color,
        foot_max_w,
    );
    let foot_pos = Align2::CENTER_CENTER
        .anchor_size(pos2(inner.center().x, foot_y), foot_galley.size())
        .min;
    clip_painter.galley(foot_pos, foot_galley, name_color);

    // Row 2 (center): Crisp embedded dark-fantasy PNG icon (neutralized warm gunmetal when empty).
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

fn layout_truncated_single_line(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= max_width {
        return full;
    }

    let char_ends: Vec<usize> = text.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
    let mut lo = 0usize;
    let mut hi = char_ends.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let prefix = if mid == 0 {
            ""
        } else {
            text[..char_ends[mid - 1]].trim_end()
        };
        let candidate = format!("{prefix}…");
        let w = painter
            .layout_no_wrap(candidate, font.clone(), color)
            .size()
            .x;
        if w <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }

    let truncated = if lo == 0 {
        "…".to_string()
    } else {
        format!("{}…", text[..char_ends[lo - 1]].trim_end())
    };
    let galley = painter.layout_no_wrap(truncated, font.clone(), color);
    if galley.size().x <= max_width {
        galley
    } else {
        painter.layout_no_wrap(String::new(), font, color)
    }
}

fn doll_tile_label(slot: EquippedSlot) -> &'static str {
    match slot {
        EquippedSlot::Weapon | EquippedSlot::Weapon2 => "MAIN HAND",
        EquippedSlot::Offhand | EquippedSlot::Offhand2 => "OFF HAND",
        EquippedSlot::Helmet => "HELMET",
        EquippedSlot::BodyArmour => "BODY ARMOUR",
        EquippedSlot::Amulet => "AMULET",
        EquippedSlot::Ring1 => "RING 1",
        EquippedSlot::Ring2 => "RING 2",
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

#[derive(Default)]
struct Trade2V060Actions {
    set_level_gate: Option<(EquippedSlot, bool)>,
    set_match_rule: Option<(EquippedSlot, Trade2CountMatchRule)>,
    toggle_gth_phrase: Option<(EquippedSlot, String)>,
    swap_gth_slot: Option<EquippedSlot>,
    toggle_gth_expand: Option<(EquippedSlot, bool)>,
    min_overrides: Vec<(EquippedSlot, String, Option<i32>)>,
}

// ---------------------------------------------------------------------------
// 3. Right Pane: Equal-Height Slot Inspector & Trade2 + Pinned NeverSink Footer
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_selected_slot_inspector(
    app: &mut CompanionApp,
    ui: &mut Ui,
    right_w: f32,
    pane_h: f32,
    header_h: f32,
    footer_h: f32,
    bracket: &LevelBracket,
    equipped_map: &BTreeMap<EquippedSlot, EquippedItem>,
    totals: &EquippedGearTotals,
    gear_eval: &GearEvaluationSummary,
    active_weapon_set: WeaponSet,
    flex_target: Option<ResistanceKind>,
    _icon_key: PaperDollIconKey,
    _icon_tex: Option<&TextureHandle>,
    select_slot_req: &mut Option<EquippedSlot>,
    do_drawer_parse: &mut Option<(String, Option<EquippedSlot>)>,
    do_clear_slot: &mut Option<EquippedSlot>,
    do_clear_all: &mut bool,
    do_undo_clear: &mut bool,
    do_trade_slot: &mut Option<EquippedSlot>,
    do_copy_trade_url: &mut Option<EquippedSlot>,
    do_trade_unique: &mut Option<String>,
    select_ns_strictness_req: &mut Option<NeverSinkStrictness>,
    deploy_neversink_req: &mut bool,
    open_author_filter_url: &mut Option<String>,
    open_edit_ladder_req: &mut bool,
    toggle_instant_buyout_req: &mut bool,
    toggle_stat_use_req: &mut Option<(EquippedSlot, usize, usize)>,
    set_armor_defense_req: &mut Option<Option<ArmorDefenseArchetype>>,
    v060_actions: &mut Trade2V060Actions,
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
            let inner_h = (pane_h - 2.0).max(360.0);
            ui.set_min_size(vec2(panel_w, inner_h));
            ui.set_max_size(vec2(panel_w, inner_h));
            ui.spacing_mut().item_spacing.y = 0.0;

            let compact_insp = panel_w < 560.0;

            // 52px Pixel-Aligned Inspector Header Bar (preserving Clear Gear & Undo Clear!).
            // Enforces full `header_h` min/max inside scope_builder + sibling 1px divider so
            // header never collapses or overlaps "Main Hand (I)" when empty at 1280x820!
            let (header_rect, _) = ui.allocate_exact_size(vec2(panel_w, header_h), Sense::hover());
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
            let h_inner = header_rect.shrink2(vec2(14.0, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(h_inner), |ui| {
                ui.set_clip_rect(header_rect.intersect(ui.clip_rect()));
                ui.set_min_size(h_inner.size());
                ui.set_max_size(h_inner.size());
                ui.horizontal_centered(|ui| {
                    let hdr_title = if panel_w >= 430.0 {
                        "SLOT INSPECTOR & TRADE2"
                    } else {
                        "INSPECTOR & TRADE2"
                    };
                    theme::section_accent_title(ui, hdr_title, 13.0);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if panel_w >= 540.0 && equipped_map.is_empty() && !app.has_gear_clear_undo_for_active_build() {
                            ui.label(
                                RichText::new("100% Local · Trade2")
                                    .font(mono(12.0))
                                    .color(INK_MUTED),
                            );
                        }
                        // Preserved from commit 51b7717f: 1-click Undo Clear!
                        if app.has_gear_clear_undo_for_active_build()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Undo Clear")
                                            .font(semi(12.0))
                                            .color(BRAND_TEXT_LIGHT),
                                    )
                                    .fill(BRAND_SOFT)
                                    .stroke(Stroke::new(1.0, BRAND))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(vec2(0.0, 28.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Restore recently cleared equipped gear")
                                .clicked()
                        {
                            *do_undo_clear = true;
                        }
                        // Preserved from commit 51b7717f: Clear Gear -> opens confirmation modal!
                        if !equipped_map.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Clear Gear")
                                            .font(semi(12.0))
                                            .color(INK_BODY),
                                    )
                                    .fill(BG_ELEVATED)
                                    .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(vec2(0.0, 28.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(
                                    "Clear all equipped gear for this build (asks for confirmation)",
                                )
                                .clicked()
                        {
                            *do_clear_all = true;
                        }
                        if uncapped_res {
                            theme::tag_badge(ui, "UNCAPPED RES", RED, RED_SOFT, RED);
                        }
                    });
                });
            });

            // Dedicated sibling 1px bottom divider strictly below the full 52px header bar.
            let (hdr_div, _) = ui.allocate_exact_size(vec2(panel_w, 1.0), Sense::hover());
            ui.painter().rect_filled(hdr_div, 0.0, PANEL_BORDER);

            // Scrollable Middle Body (exact flex height matching left Paper Doll stage_h!).
            let scroll_outer_h = (inner_h - header_h - 1.0 - 1.0 - footer_h).max(200.0);
            let pad_x = if compact_insp { 12i8 } else { 14i8 };
            let pad_y = if compact_insp { 6i8 } else { 12i8 };

            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::symmetric(pad_x, pad_y))
                .show(ui, |ui| {
                    let body_outer_w = (panel_w - (pad_x as f32) * 2.0).max(200.0);
                    let body_outer_h = (scroll_outer_h - (pad_y as f32) * 2.0).max(160.0);
                    ui.set_min_size(vec2(body_outer_w, body_outer_h));
                    ui.set_max_size(vec2(body_outer_w, body_outer_h));

                    ScrollArea::vertical()
                        .id_salt("r4_tab3_inspector_body_scroll")
                        .max_height(body_outer_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let body_w = (body_outer_w - 12.0).max(190.0);
                            ui.set_width(body_w);
                            ui.set_max_width(body_w);
                            ui.spacing_mut().item_spacing.y = if compact_insp { 4.0 } else { 10.0 };
                            if compact_insp {
                                ui.spacing_mut().interact_size.y = 18.0;
                            }

                            let rec_base_text = priority
                                .and_then(|gp| gp.recommended_base.as_deref())
                                .or_else(|| equipped.map(|i| i.base_type.as_str()))
                                .unwrap_or(match slot {
                                    EquippedSlot::LifeFlask => "Level-appropriate Life Flask",
                                    EquippedSlot::ManaFlask => "Level-appropriate Mana Flask",
                                    EquippedSlot::Charm1
                                    | EquippedSlot::Charm2
                                    | EquippedSlot::Charm3 => "Thawing / Staunching / Stone Charm",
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
                                            eval.is_some_and(|e| {
                                                e.matched_stats.iter().any(|m| m == *s)
                                            })
                                        })
                                        .count()
                                })
                                .unwrap_or(0);
                            let all_matched = equipped.is_some()
                                && total_prios > 0
                                && matched_prios == total_prios;
                            let next_open_slot =
                                EquippedSlot::visible_for_weapon_set(active_weapon_set)
                                    .into_iter()
                                    .find(|s| *s != slot && !equipped_map.contains_key(s));

                            // 1. Hero Title + Flex/Matched Tag on Row 1; wrapping Recommended Base on Row 2 (zero horizontal overflow!).
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(slot.display_name())
                                        .font(display(if compact_insp { 17.0 } else { 20.0 }))
                                        .color(INK),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if all_matched {
                                            status_pill(
                                                ui,
                                                &format!("✓ {matched_prios}/{total_prios} Matched"),
                                                GREEN_TXT,
                                                GREEN_SOFT,
                                                GREEN,
                                            );
                                        } else if let Some(target) = flex_target {
                                            Frame::new()
                                                .fill(BG_ELEVATED)
                                                .stroke(Stroke::NONE)
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(9, 4))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "Flex → {}",
                                                            target.short_label()
                                                        ))
                                                        .font(semi(12.0))
                                                        .color(BRONZE),
                                                    );
                                                });
                                        }
                                    },
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(
                                    RichText::new("Recommended:")
                                        .font(body(13.0))
                                        .color(INK_BODY),
                                );
                                ui.label(
                                    RichText::new(rec_base_text)
                                        .font(semi(13.0))
                                        .color(BRONZE),
                                );
                            });

                            let (hero_div, _) =
                                ui.allocate_exact_size(vec2(body_w, 1.0), Sense::hover());
                            ui.painter().rect_filled(hero_div, 0.0, PANEL_BORDER);

                            // 2. Compact Orange Trade2 CTA + Explicit `16×16` Checked `Instant Buyout: ON/OFF` + Compact Copy & Clear!
                            let instant_buyout_on =
                                app.session.trade2_settings.status == Trade2Status::Securable;
                            let cta_h = if compact_insp { 30.0 } else { 38.0 };
                            let recently_copied = app
                                .trade2_url_copied_until
                                .is_some_and(|until| app.current_ui_time <= until);
                            let flex_hover_note = flex_target
                                .map(|t| format!(" (Auto-Flex → {})", t.short_label()))
                                .unwrap_or_default();

                            let render_cta_controls = |ui: &mut Ui,
                                                       do_trade: &mut Option<EquippedSlot>,
                                                       toggle_bo: &mut bool,
                                                       do_copy: &mut Option<EquippedSlot>,
                                                       do_clear: &mut Option<EquippedSlot>,
                                                       use_rtl: bool| {
                                // Compact solid orange `Find Upgrade on Trade2` button (NOT stretched full-width!).
                                let cta_btn = egui::Button::new(
                                    RichText::new("Find Upgrade on Trade2")
                                        .font(semi(if compact_insp { 12.0 } else { 14.0 }))
                                        .color(INK_ON_BRAND),
                                )
                                .fill(BRAND)
                                .stroke(Stroke::new(1.0, Color32::from_rgb(0xFF, 0x85, 0x33)))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(vec2(if compact_insp { 146.0 } else { 196.0 }, cta_h));
                                if ui
                                    .add(cta_btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "Open pre-filtered official pathofexile.com/trade2 search for {}{flex_hover_note}",
                                        slot.display_name()
                                    ))
                                    .clicked()
                                {
                                    *do_trade = Some(slot);
                                }

                                // Explicit `16×16` Checked `Instant Buyout: ON/OFF` toggle directly beside CTA!
                                let buyout_lbl = if instant_buyout_on {
                                    "Instant Buyout: ON"
                                } else {
                                    "Instant Buyout: OFF"
                                };
                                let bo_galley = ui.fonts_mut(|f| {
                                    f.layout_no_wrap(
                                        buyout_lbl.to_string(),
                                        semi(if compact_insp { 12.0 } else { 13.0 }),
                                        INK,
                                    )
                                });
                                let bo_pad = if compact_insp { 6.0 } else { 11.0 };
                                let bo_w = bo_pad + 16.0 + 6.0 + bo_galley.size().x + bo_pad;
                                let (bo_rect, bo_resp) =
                                    ui.allocate_exact_size(vec2(bo_w, cta_h), Sense::click());
                                let bp = ui.painter();
                                bp.rect_filled(
                                    bo_rect,
                                    CornerRadius::same(6),
                                    if instant_buyout_on {
                                        BRAND_SOFT
                                    } else if bo_resp.hovered() {
                                        BG_SURFACE
                                    } else {
                                        BG_ELEVATED
                                    },
                                );
                                bp.rect_stroke(
                                    bo_rect,
                                    CornerRadius::same(6),
                                    Stroke::new(
                                        1.0,
                                        if instant_buyout_on {
                                            BRAND_BORDER
                                        } else {
                                            PANEL_BORDER_HI
                                        },
                                    ),
                                    StrokeKind::Inside,
                                );
                                let chk_rect = Rect::from_min_size(
                                    pos2(bo_rect.left() + bo_pad, bo_rect.center().y - 8.0),
                                    vec2(16.0, 16.0),
                                );
                                theme::paint_obsidian_checkbox(
                                    bp,
                                    chk_rect,
                                    instant_buyout_on,
                                    bo_resp.hovered(),
                                );
                                bp.galley(
                                    pos2(
                                        chk_rect.right() + 6.0,
                                        bo_rect.center().y - bo_galley.size().y * 0.5,
                                    ),
                                    bo_galley,
                                    INK,
                                );
                                if bo_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(if instant_buyout_on {
                                        "Instant Buyout Only ON (query.status = securable). Click to include In Person listings."
                                    } else {
                                        "Click to filter Trade2 searches strictly to Instant Buyout Only (query.status = securable)."
                                    })
                                    .clicked()
                                {
                                    *toggle_bo = true;
                                }

                                let clear_enabled = equipped.is_some();
                                let copy_lbl = if recently_copied { "Copied" } else { "Copy URL" };
                                let copy_w = if compact_insp { 58.0 } else { 68.0 };
                                let clear_w = if compact_insp { 40.0 } else { 50.0 };
                                let render_copy = |ui: &mut Ui, do_copy: &mut Option<EquippedSlot>| {
                                    let copy_btn = egui::Button::new(
                                        RichText::new(copy_lbl).font(semi(12.0)).color(
                                            if recently_copied { GREEN_TXT } else { INK_BODY },
                                        ),
                                    )
                                    .fill(if recently_copied {
                                        GREEN_SOFT
                                    } else {
                                        BG_ELEVATED
                                    })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if recently_copied {
                                            GREEN
                                        } else {
                                            PANEL_BORDER_HI
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(vec2(copy_w, cta_h));
                                    if ui
                                        .add(copy_btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(
                                            "Copy official pathofexile.com/trade2 URL to clipboard",
                                        )
                                        .clicked()
                                    {
                                        *do_copy = Some(slot);
                                    }
                                };
                                let render_clear =
                                    |ui: &mut Ui, do_clear: &mut Option<EquippedSlot>| {
                                        let clear_btn = egui::Button::new(
                                            RichText::new("Clear").font(semi(12.0)).color(
                                                if clear_enabled { INK_BODY } else { INK_DIM },
                                            ),
                                        )
                                        .fill(BG_ELEVATED)
                                        .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(vec2(clear_w, cta_h));
                                        let cr = ui.add_enabled(clear_enabled, clear_btn);
                                        if clear_enabled
                                            && cr
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(
                                                    "Clear this slot (supports Undo Clear)",
                                                )
                                                .clicked()
                                        {
                                            *do_clear = Some(slot);
                                        }
                                    };

                                if use_rtl {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            render_clear(ui, do_clear);
                                            render_copy(ui, do_copy);
                                        },
                                    );
                                } else {
                                    render_copy(ui, do_copy);
                                    render_clear(ui, do_clear);
                                }
                            };

                            if body_w >= 440.0 {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    render_cta_controls(
                                        ui,
                                        do_trade_slot,
                                        toggle_instant_buyout_req,
                                        do_copy_trade_url,
                                        do_clear_slot,
                                        true,
                                    );
                                });
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                                    render_cta_controls(
                                        ui,
                                        do_trade_slot,
                                        toggle_instant_buyout_req,
                                        do_copy_trade_url,
                                        do_clear_slot,
                                        false,
                                    );
                                });
                            }

                            // 3. Single Wrapping Dynamic Trade2 Query-Parameter Chip Bar (6+6=12 pool!).
                            let plan = app.build_trade2_plan_for_equipped_slot(slot);
                            let prefs = app.trade2_slot_prefs_or_default(slot);
                            let checked_total = plan.mapped_stats.len();
                            let clvl = plan.affix_eval_level;
                            let tier_label = LevelBracketTier::from_level(clvl).display_label();

                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                                query_param_chip(
                                    ui,
                                    None,
                                    app.session.trade2_settings.effective_league(),
                                );
                                if let Some(cat) = plan.category_option {
                                    query_param_chip(ui, Some("Cat:"), cat);
                                }
                                if let Some(defense) = plan.armor_defense {
                                    query_param_chip(ui, Some("Defense:"), defense.short_label());
                                }
                                if let Some(base) =
                                    priority.and_then(|gp| gp.recommended_base.as_deref())
                                {
                                    let clean_base =
                                        base.split('(').next().unwrap_or(base).trim();
                                    if !clean_base.is_empty() {
                                        query_param_chip(ui, Some("Base:"), clean_base);
                                    }
                                }
                                if prefs.level_gate_disabled {
                                    query_param_chip(ui, None, "Lv: Any (Show All)");
                                } else if let Some(lvl) = plan.req_level_max {
                                    query_param_chip(ui, None, &format!("Lv ≤ {lvl}"));
                                }
                                query_param_chip(ui, Some("Tier:"), tier_label);
                                if let Some(fee) = plan.gold_fee_max {
                                    query_param_chip(ui, Some("Fee:"), &format!("≤ {fee}"));
                                }
                                query_param_chip(
                                    ui,
                                    Some("Stats:"),
                                    &format!("{checked_total}/{MAX_TRADE2_STATS_PER_QUERY}"),
                                );
                            });

                            // 3b. Consolidated Query Controls Strip (`Build Armor` + `Match rule` + `Level Gate`).
                            Frame::new()
                                .fill(Color32::from_rgb(0x14, 0x14, 0x14))
                                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    let ctrl_w = (body_w - 18.0).max(160.0);
                                    ui.set_width(ctrl_w);
                                    ui.set_max_width(ctrl_w);
                                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);

                                    let auto_k =
                                        resolve_auto_count_min(checked_total, clvl).unwrap_or(1);
                                    let current_rule = prefs.count_match_rule;

                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(5.0, 4.0);

                                        if let Some(pack) = app.session.active_build() {
                                            let class_default =
                                                default_armor_defense_archetype_for_build(pack);
                                            let effective = effective_armor_defense_archetype(pack);
                                            let is_overridden =
                                                pack.armor_defense_archetype.is_some();
                                            let combo_w = (ctrl_w - 160.0).clamp(130.0, 185.0);
                                            ui.label(
                                                RichText::new("Build Armor:")
                                                    .font(semi(12.0))
                                                    .color(INK_MUTED),
                                            );
                                            let selected_label = if effective == class_default {
                                                format!("{} (Default)", effective.display_label())
                                            } else {
                                                effective.display_label().to_string()
                                            };
                                            let mut chosen = effective;
                                            egui::ComboBox::from_id_salt(
                                                "v056_build_armor_archetype_combo",
                                            )
                                            .selected_text(
                                                RichText::new(selected_label)
                                                    .font(body(12.0))
                                                    .color(INK),
                                            )
                                            .width(combo_w)
                                            .show_ui(ui, |ui| {
                                                for &arch in &ArmorDefenseArchetype::ALL {
                                                    let lbl = if arch == class_default {
                                                        format!(
                                                            "{} (Default)",
                                                            arch.display_label()
                                                        )
                                                    } else {
                                                        arch.display_label().to_string()
                                                    };
                                                    ui.selectable_value(&mut chosen, arch, lbl);
                                                }
                                            });
                                            if chosen != effective {
                                                *set_armor_defense_req = Some(Some(chosen));
                                            }
                                            if is_overridden {
                                                let reset_btn = egui::Button::new(
                                                    RichText::new("Reset")
                                                        .font(semi(12.0))
                                                        .color(INK_BODY),
                                                )
                                                .fill(BG_ELEVATED)
                                                .stroke(Stroke::new(1.0, BORDER_STRONG))
                                                .corner_radius(CornerRadius::same(4))
                                                .min_size(vec2(0.0, 22.0));
                                                if ui
                                                    .add(reset_btn)
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .on_hover_text(format!(
                                                        "Restore class default ({})",
                                                        class_default.display_label()
                                                    ))
                                                    .clicked()
                                                {
                                                    *set_armor_defense_req = Some(None);
                                                }
                                            } else {
                                                let auto_galley = ui.fonts_mut(|f| {
                                                    f.layout_no_wrap(
                                                        "Auto".to_string(),
                                                        semi(12.0),
                                                        INK_MUTED,
                                                    )
                                                });
                                                let (ar, _) = ui.allocate_exact_size(
                                                    vec2(auto_galley.size().x + 12.0, 22.0),
                                                    Sense::hover(),
                                                );
                                                ui.painter().rect_filled(
                                                    ar,
                                                    CornerRadius::same(4),
                                                    BG_ELEVATED,
                                                );
                                                ui.painter().rect_stroke(
                                                    ar,
                                                    CornerRadius::same(4),
                                                    Stroke::new(1.0, BORDER),
                                                    StrokeKind::Inside,
                                                );
                                                ui.painter().galley(
                                                    pos2(
                                                        ar.left() + 6.0,
                                                        ar.center().y - auto_galley.size().y * 0.5,
                                                    ),
                                                    auto_galley,
                                                    INK_MUTED,
                                                );
                                            }
                                        }

                                        // Match rule ComboBox (`Auto (At least K)`, `At least 1..N`, `Strict AND`).
                                        let rule_label = match current_rule {
                                            Trade2CountMatchRule::Auto => {
                                                format!("Auto (At least {auto_k})")
                                            }
                                            Trade2CountMatchRule::AtLeast(k) => {
                                                let clamped = (k as usize)
                                                    .clamp(1, checked_total.max(1));
                                                format!("At least {clamped}")
                                            }
                                            Trade2CountMatchRule::StrictAnd => {
                                                "Strict AND".to_string()
                                            }
                                        };
                                        ui.label(
                                            RichText::new("Match rule:")
                                                .font(semi(12.0))
                                                .color(INK_MUTED),
                                        );
                                        let mut chosen_rule = current_rule;
                                        egui::ComboBox::from_id_salt("v058_trade2_match_rule_combo")
                                            .selected_text(
                                                RichText::new(rule_label)
                                                    .font(body(12.0))
                                                    .color(INK),
                                            )
                                            .width(126.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut chosen_rule,
                                                    Trade2CountMatchRule::Auto,
                                                    format!("Auto (At least {auto_k})"),
                                                );
                                                let max_k = checked_total
                                                    .clamp(1, MAX_TRADE2_STATS_PER_QUERY)
                                                    as u8;
                                                for k in 1..=max_k {
                                                    ui.selectable_value(
                                                        &mut chosen_rule,
                                                        Trade2CountMatchRule::AtLeast(k),
                                                        format!("At least {k}"),
                                                    );
                                                }
                                                ui.selectable_value(
                                                    &mut chosen_rule,
                                                    Trade2CountMatchRule::StrictAnd,
                                                    "Strict AND (All)",
                                                );
                                            });
                                        if chosen_rule != current_rule {
                                            v060_actions.set_match_rule = Some((slot, chosen_rule));
                                        }

                                        // Level Gate segmented toggle (`Auto | Show All`) — direct buttons so `horizontal_wrapped` wraps cleanly without Frame overflow.
                                        ui.label(
                                            RichText::new("Level Gate:")
                                                .font(semi(12.0))
                                                .color(INK_MUTED),
                                        );
                                        let gate_auto_on = !prefs.level_gate_disabled;
                                        let auto_btn = egui::Button::new(
                                            RichText::new("Auto")
                                                .font(semi(12.0))
                                                .color(if gate_auto_on {
                                                    BRONZE
                                                } else {
                                                    INK_MUTED
                                                }),
                                        )
                                        .fill(if gate_auto_on { BRAND_SOFT } else { BG_VOID })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if gate_auto_on { BRAND_BORDER } else { BORDER },
                                        ))
                                        .corner_radius(CornerRadius {
                                            nw: 4,
                                            sw: 4,
                                            ne: 0,
                                            se: 0,
                                        })
                                        .min_size(vec2(0.0, 22.0));
                                        if ui
                                            .add(auto_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(
                                                "Filter Trade2 by equippable level and hide unrollable affixes",
                                            )
                                            .clicked()
                                            && !gate_auto_on
                                        {
                                            v060_actions.set_level_gate = Some((slot, false));
                                        }

                                        let all_btn = egui::Button::new(
                                            RichText::new("Show All")
                                                .font(semi(12.0))
                                                .color(if !gate_auto_on {
                                                    BRONZE
                                                } else {
                                                    INK_MUTED
                                                }),
                                        )
                                        .fill(if !gate_auto_on { BRAND_SOFT } else { BG_VOID })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if !gate_auto_on { BRAND_BORDER } else { BORDER },
                                        ))
                                        .corner_radius(CornerRadius {
                                            nw: 0,
                                            sw: 0,
                                            ne: 4,
                                            se: 4,
                                        })
                                        .min_size(vec2(0.0, 22.0));
                                        if ui
                                            .add(all_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(
                                                "Pre-shop future upgrades (omits level cap and unlocks all affixes)",
                                            )
                                            .clicked()
                                            && gate_auto_on
                                        {
                                            v060_actions.set_level_gate = Some((slot, true));
                                        }
                                    });

                                    if current_rule == Trade2CountMatchRule::StrictAnd
                                        && checked_total >= 4
                                    {
                                        Frame::new()
                                            .fill(GOLD_SOFT)
                                            .stroke(Stroke::new(
                                                1.0,
                                                Color32::from_rgb(0x59, 0x46, 0x18),
                                            ))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(
                                                            "Strict AND with 4+ stats may return 0 listings",
                                                        )
                                                        .font(semi(12.0))
                                                        .color(GOLD_TXT),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    }
                                });

                            // Optional Gold Unique CTA when active bracket lists a leveling unique.
                            if let Some(uniq) = priority.and_then(|gp| gp.leveling_unique.as_ref()) {
                                let uniq_btn = egui::Button::new(
                                    RichText::new(format!("Search Unique: {uniq}"))
                                        .font(semi(12.5))
                                        .color(GOLD_TXT),
                                )
                                .fill(GOLD_SOFT)
                                .stroke(Stroke::new(1.0, GOLD))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(vec2(body_w, 30.0));
                                if ui
                                    .add(uniq_btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    *do_trade_unique = Some(uniq.clone());
                                }
                            }

                            // 4. Equipped Item Card OR Empty Paste Strip (`Paste Box...` button inline!).
                            //    Also render compact Next Open Slot quick-jump cue right above when fully matched!
                            if all_matched && let Some(next_slot) = next_open_slot {
                                Frame::new()
                                    .fill(BRAND_SOFT)
                                    .stroke(Stroke::new(1.0, BRAND_BORDER))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(
                                        10,
                                        if compact_insp { 3 } else { 6 },
                                    ))
                                    .show(ui, |ui| {
                                        ui.set_width((body_w - 22.0).max(160.0));
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} is set! Next open slot: {}",
                                                    slot.display_name(),
                                                    next_slot.display_name()
                                                ))
                                                .font(semi(12.0))
                                                .color(BRAND_TEXT_LIGHT),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let go_btn = egui::Button::new(
                                                        RichText::new(format!(
                                                            "Go to {} →",
                                                            next_slot.display_name()
                                                        ))
                                                        .font(semi(12.0))
                                                        .color(INK_ON_BRAND),
                                                    )
                                                    .fill(BRAND)
                                                    .stroke(Stroke::new(1.0, BRAND))
                                                    .corner_radius(CornerRadius::same(5))
                                                    .min_size(vec2(
                                                        0.0,
                                                        if compact_insp { 22.0 } else { 28.0 },
                                                    ));
                                                    if ui
                                                        .add(go_btn)
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        *select_slot_req = Some(next_slot);
                                                    }
                                                },
                                            );
                                        });
                                    });
                            }

                            if let Some(item) = equipped {
                                render_equipped_item_card(
                                    app,
                                    ui,
                                    body_w,
                                    item,
                                    eval,
                                    priority,
                                );
                            } else {
                                Frame::new()
                                    .fill(BG_INPUT)
                                    .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(
                                        12,
                                        if compact_insp { 8 } else { 11 },
                                    ))
                                    .show(ui, |ui| {
                                        let ew = (body_w - 26.0).max(160.0);
                                        ui.set_width(ew);
                                        ui.set_max_width(ew);
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "No {} pasted yet",
                                                    slot.display_name()
                                                ))
                                                .font(semi(14.0))
                                                .color(INK),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let pb_open = app.gear_paste_drawer_open;
                                                    let pb = egui::Button::new(
                                                        RichText::new("Paste Box...")
                                                            .font(semi(12.5))
                                                            .color(if pb_open {
                                                                BRAND_TEXT_LIGHT
                                                            } else {
                                                                BRONZE
                                                            }),
                                                    )
                                                    .fill(if pb_open {
                                                        BRAND_SOFT
                                                    } else {
                                                        BG_ELEVATED
                                                    })
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if pb_open {
                                                            BRAND
                                                        } else {
                                                            BRAND_BORDER
                                                        },
                                                    ))
                                                    .corner_radius(CornerRadius::same(6))
                                                    .min_size(vec2(92.0, 28.0));
                                                    if ui
                                                        .add(pb)
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        app.gear_paste_drawer_open =
                                                            !app.gear_paste_drawer_open;
                                                    }
                                                },
                                            );
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "Press Ctrl+V anywhere to import hovered PoE 2 gear.",
                                                )
                                                .font(body(13.0))
                                                .color(INK_MUTED),
                                            )
                                            .wrap(),
                                        );
                                    });
                            }

                            // Collapsible manual/batch Paste Box Drawer (hidden by default).
                            if app.gear_paste_drawer_open {
                                render_inline_paste_box_drawer(app, ui, body_w, do_drawer_parse);
                            }

                            // 5. Uniform `#1`–`#6` Build Stat Priorities Card + Collapsible `GOOD TO HAVES (OPTIONAL)` Card (`V060`).
                            let mut any_priority_locked = false;
                            if let Some(gp) = priority {
                                any_priority_locked = render_build_priorities_card(
                                    app,
                                    ui,
                                    body_w,
                                    compact_insp,
                                    slot,
                                    gp,
                                    equipped.is_some(),
                                    eval,
                                    flex_target,
                                    plan.category_option,
                                    clvl,
                                    &prefs,
                                    do_trade_unique,
                                    open_edit_ladder_req,
                                    toggle_stat_use_req,
                                    v060_actions,
                                );
                            } else if slot.is_flask_or_charm() {
                                render_flask_charm_tips_card(ui, body_w, slot);
                            }

                            let gth_candidates =
                                app.effective_good_to_have_candidates(slot, priority);
                            if !gth_candidates.is_empty() {
                                render_good_to_haves_card(
                                    app,
                                    ui,
                                    body_w,
                                    compact_insp,
                                    slot,
                                    priority,
                                    &gth_candidates,
                                    any_priority_locked,
                                    plan.category_option,
                                    clvl,
                                    &prefs,
                                    v060_actions,
                                );
                            }

                            // 6. Compact Top Upgrades quick-jump strip when stale slots exist.
                            if !all_matched && !gear_eval.top_upgrades.is_empty() {
                                Frame::new()
                                    .fill(BG_INPUT)
                                    .stroke(Stroke::new(1.0, RED))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.set_width((body_w - 22.0).max(140.0));
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(
                                                RichText::new("TOP UPGRADES:")
                                                    .font(monob(12.0))
                                                    .color(RED),
                                            );
                                            for ev in gear_eval.top_upgrades.iter().take(3) {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(format!(
                                                                "{} ({})",
                                                                ev.slot.short_label(),
                                                                truncate_chars(
                                                                    &ev.item.item_name,
                                                                    14
                                                                )
                                                            ))
                                                            .font(semi(12.0))
                                                            .color(INK),
                                                        )
                                                        .fill(RED_SOFT)
                                                        .stroke(Stroke::new(1.0, RED))
                                                        .corner_radius(CornerRadius::same(4)),
                                                    )
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    )
                                                    .on_hover_text(&ev.reason)
                                                    .clicked()
                                                {
                                                    *select_slot_req = Some(ev.slot);
                                                }
                                            }
                                        });
                                    });
                            }
                        });
                });

            // Pinned Bottom NeverSink Filter Footer (OUTSIDE scroll body — NEVER clips at `1280×820`!).
            let (ns_div, _) = ui.allocate_exact_size(vec2(panel_w, 1.0), Sense::hover());
            ui.painter().rect_filled(ns_div, 0.0, PANEL_BORDER);
            render_neversink_pinned_footer(
                app,
                ui,
                panel_w,
                footer_h,
                select_ns_strictness_req,
                deploy_neversink_req,
                open_author_filter_url,
            );
        });
}

/// Direct `allocate_exact_size` chip so `ui.horizontal_wrapped` wraps across lines cleanly!
fn query_param_chip(ui: &mut Ui, key: Option<&str>, val: &str) {
    let key_galley =
        key.map(|k| ui.fonts_mut(|f| f.layout_no_wrap(k.to_string(), mono(12.0), INK_BODY)));
    let val_col = if key.is_some() { BRONZE } else { INK_BODY };
    let val_galley = ui.fonts_mut(|f| f.layout_no_wrap(val.to_string(), monob(12.0), val_col));
    let key_w = key_galley.as_ref().map(|g| g.size().x + 4.0).unwrap_or(0.0);
    let chip_w = 8.0 + key_w + val_galley.size().x + 8.0;
    let chip_h = (val_galley.size().y + 6.0).max(22.0);
    let (rect, _) = ui.allocate_exact_size(vec2(chip_w, chip_h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), BG_ELEVATED);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, PANEL_BORDER),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 8.0;
    if let Some(kg) = key_galley {
        let kh = kg.size().y;
        let kw = kg.size().x;
        p.galley(pos2(x, rect.center().y - kh * 0.5), kg, INK_BODY);
        x += kw + 4.0;
    }
    let vh = val_galley.size().y;
    p.galley(pos2(x, rect.center().y - vh * 0.5), val_galley, val_col);
}

fn render_neversink_pinned_footer(
    app: &CompanionApp,
    ui: &mut Ui,
    panel_w: f32,
    footer_h: f32,
    select_strictness_req: &mut Option<NeverSinkStrictness>,
    deploy_req: &mut bool,
    open_author_filter_url: &mut Option<String>,
) {
    let selected = app.session.neversink_strictness;
    let busy = app.neversink_deploying || app.updater.install_in_progress();
    let reloaded_in_game = app.is_deployed_neversink_reloaded();
    let author_filter = app.session.active_build().and_then(|b| {
        b.loot_filter_links
            .iter()
            .find_map(|entry| nem_poe2_core::extract_validated_loot_filter_link(entry))
    });

    let (status_text, status_col) = if app.neversink_deploying {
        ("Deploying...".to_string(), BRONZE)
    } else if let Some(dep) = &app.session.neversink_deployed {
        if reloaded_in_game {
            (
                format!(
                    "● Reloaded ({} v{})",
                    dep.strictness.display_name(),
                    dep.filter_version
                ),
                GREEN_TXT,
            )
        } else {
            (
                format!(
                    "● Deployed ({} v{})",
                    dep.strictness.display_name(),
                    dep.filter_version
                ),
                BRONZE,
            )
        }
    } else {
        (format!("● Ready ({})", selected.display_name()), INK_MUTED)
    };

    let (foot_rect, _) = ui.allocate_exact_size(vec2(panel_w, footer_h), Sense::hover());
    ui.painter().rect_filled(
        foot_rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 9,
            se: 9,
        },
        PANEL_HEADER_BG,
    );

    let f_inner = foot_rect.shrink2(vec2(12.0, 5.0));
    let single_row_pills = f_inner.width() >= 610.0;

    ui.scope_builder(egui::UiBuilder::new().max_rect(f_inner), |ui| {
        ui.set_clip_rect(foot_rect.intersect(ui.clip_rect()));
        ui.set_min_size(f_inner.size());
        ui.set_max_size(f_inner.size());
        ui.spacing_mut().item_spacing.y = 3.0;

        if single_row_pills {
            // 1080p wide: `| NEVERSINK [Regular][Semi-Strict][Strict][Very Strict][Uber Strict]   [Deploy Filter]`
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                theme::section_accent_title(ui, "NEVERSINK", 12.0);
                ui.add_space(2.0);
                for tier in NeverSinkStrictness::ALL {
                    let active = tier == selected;
                    let pill = egui::Button::new(
                        RichText::new(tier.display_name())
                            .font(semi(12.0))
                            .color(if active { INK } else { INK_MUTED }),
                    )
                    .fill(if active { BRAND_SOFT } else { BG_INPUT })
                    .stroke(Stroke::new(1.0, if active { BRAND } else { PANEL_BORDER }))
                    .corner_radius(CornerRadius::same(4))
                    .min_size(vec2(0.0, 24.0));
                    if ui
                        .add_enabled(!busy, pill)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("Official NeverSink preset: {}", tier.filename()))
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
                            .font(semi(12.0))
                            .color(if busy { INK_DIM } else { INK }),
                    )
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(
                        1.0,
                        if busy { PANEL_BORDER } else { PANEL_BORDER_HI },
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(92.0, 26.0));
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
            // 1280x820 compact: Row 1 has NEVERSINK + status + Deploy Filter; Row 2 has all 5 full-name pills + NeverSink/FilterBlade attribution!
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                theme::section_accent_title(ui, "NEVERSINK", 12.0);
                let status_shown = app
                    .neversink_last_error
                    .as_deref()
                    .map(|e| truncate_chars(e, 40))
                    .unwrap_or_else(|| truncate_chars(&status_text, 44));
                let s_col = if app.neversink_last_error.is_some() {
                    RED
                } else {
                    status_col
                };
                ui.label(RichText::new(status_shown).font(body(12.0)).color(s_col));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let btn_label = if app.neversink_deploying {
                        "Deploying..."
                    } else {
                        "Deploy Filter"
                    };
                    let deploy_btn = egui::Button::new(
                        RichText::new(btn_label)
                            .font(semi(12.0))
                            .color(if busy { INK_DIM } else { INK }),
                    )
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(
                        1.0,
                        if busy { PANEL_BORDER } else { PANEL_BORDER_HI },
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(88.0, 24.0));
                    if ui
                        .add_enabled(!busy, deploy_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *deploy_req = true;
                    }
                    if let Some((ref label, ref url)) = author_filter {
                        render_author_filter_chip(ui, label, url, open_author_filter_url);
                    }
                });
            });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = vec2(6.0, 2.0);
                for tier in NeverSinkStrictness::ALL {
                    let active = tier == selected;
                    let pill = egui::Button::new(
                        RichText::new(tier.display_name())
                            .font(semi(12.0))
                            .color(if active { INK } else { INK_MUTED }),
                    )
                    .fill(if active { BRAND_SOFT } else { BG_INPUT })
                    .stroke(Stroke::new(1.0, if active { BRAND } else { PANEL_BORDER }))
                    .corner_radius(CornerRadius::same(4))
                    .min_size(vec2(0.0, 22.0));
                    if ui
                        .add_enabled(!busy, pill)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *select_strictness_req = Some(tier);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new("FilterBlade.xyz")
                                    .font(body(12.0))
                                    .color(BRONZE)
                                    .underline(),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        crate::updater::open_filterblade_url();
                    }
                    ui.label(RichText::new("·").font(body(12.0)).color(INK_DIM));
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new("NeverSink")
                                    .font(body(12.0))
                                    .color(BRONZE)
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
                });
            });
        }

        // Row 2 on wide: Live status + NeverSink (MIT) · FilterBlade.xyz attribution links.
        if single_row_pills {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let status_shown = app
                    .neversink_last_error
                    .as_deref()
                    .map(|e| truncate_chars(e, 38))
                    .unwrap_or_else(|| truncate_chars(&status_text, 38));
                let s_col = if app.neversink_last_error.is_some() {
                    RED
                } else {
                    status_col
                };
                ui.label(RichText::new(status_shown).font(body(12.0)).color(s_col));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new("FilterBlade.xyz")
                                    .font(body(12.0))
                                    .color(BRONZE)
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
                    ui.label(RichText::new("·").font(body(12.0)).color(INK_DIM));
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new("NeverSink (MIT)")
                                    .font(body(12.0))
                                    .color(BRONZE)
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
                    if let Some((ref label, ref url)) = author_filter {
                        ui.add_space(4.0);
                        render_author_filter_chip(ui, label, url, open_author_filter_url);
                    }
                });
            });
        }
    });
}

/// M9: Compact secondary "Author Filter ↗" chip rendered in the Tab 3 NeverSink
/// footer only when the active build has a validated `https://` loot filter link.
fn render_author_filter_chip(
    ui: &mut Ui,
    label: &str,
    url: &str,
    open_author_filter_url: &mut Option<String>,
) {
    let chip = egui::Button::new(
        RichText::new("Author Filter ↗")
            .font(semi(12.0))
            .color(BRONZE),
    )
    .fill(BG_INPUT)
    .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
    .corner_radius(CornerRadius::same(4))
    .min_size(vec2(0.0, 22.0));
    if ui
        .add(chip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{label}\n{url}"))
        .clicked()
    {
        *open_author_filter_url = Some(url.to_string());
    }
}

fn render_inline_paste_box_drawer(
    app: &mut CompanionApp,
    ui: &mut Ui,
    body_w: f32,
    do_drawer_parse: &mut Option<(String, Option<EquippedSlot>)>,
) {
    Frame::new()
        .fill(BG_INPUT)
        .stroke(Stroke::new(1.0, BRAND_BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let drawer_w = (body_w - 22.0).max(160.0);
            ui.set_width(drawer_w);
            ui.set_max_width(drawer_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("PASTE BOX (SINGLE OR BATCH)")
                        .font(semi(12.0))
                        .color(BRONZE),
                );
                let target_label = app
                    .gear_paste_target_slot
                    .map(|s| s.display_name())
                    .unwrap_or("Auto Slot");
                egui::ComboBox::from_id_salt("doll_paste_target_slot_combo")
                    .selected_text(RichText::new(target_label).font(semi(12.0)))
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
                    .font(mono(12.0))
                    .hint_text("Hover item(s) in PoE 2, press Ctrl+C, and paste here..."),
            );
            // Live PoB2 candidate comparison delta bar inside the paste drawer (`V060`, Click 2 P5).
            let candidate_text = app.gear_paste_drawer_text.clone();
            if !candidate_text.trim().is_empty() {
                let parsed = nem_poe2_core::parse_poe2_clipboard_items(&candidate_text);
                if let Some(first_item) = parsed.items.first() {
                    let equipped_map = app
                        .session
                        .active_equipped_gear()
                        .cloned()
                        .unwrap_or_default();
                    let active_bracket = app
                        .session
                        .active_build()
                        .and_then(|b| b.brackets.get(app.selected_bracket_idx));
                    let target_slot = nem_poe2_core::resolve_target_slot_in_set(
                        first_item,
                        app.gear_paste_target_slot,
                        app.session.active_weapon_set(),
                        Some(app.selected_paper_doll_slot),
                        &equipped_map,
                        active_bracket,
                    )
                    .ok();
                    if let Some(slot) = target_slot {
                        let raw_for_pob = first_item
                            .raw_clipboard_text
                            .as_deref()
                            .unwrap_or(candidate_text.as_str());
                        app.ensure_pob2_candidate_delta_requested(slot, raw_for_pob, ui.ctx());
                        if let Some(state) = app.pob2_candidate_delta_state.clone() {
                            render_pob2_delta_bar(ui, drawer_w, &state.status);
                        }
                    }
                }
            } else {
                app.pob2_candidate_delta_state = None;
            }
            ui.horizontal_wrapped(|ui| {
                let has_text = !app.gear_paste_drawer_text.trim().is_empty();
                if theme::primary_button(ui, "Parse & Equip", has_text).clicked() && has_text {
                    *do_drawer_parse = Some((
                        app.gear_paste_drawer_text.clone(),
                        app.gear_paste_target_slot,
                    ));
                }
                if theme::obsidian_button(ui, "Clear Box", 28.0, true).clicked() {
                    app.gear_paste_drawer_text.clear();
                }
                if let Some((fb, is_err)) = &app.last_gear_paste_feedback {
                    ui.label(RichText::new(fb).font(body(12.0)).color(if *is_err {
                        RED
                    } else {
                        GREEN_TXT
                    }));
                }
            });
        });
}

fn render_equipped_item_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    body_w: f32,
    item: &EquippedItem,
    eval: Option<&EquippedSlotEvaluation>,
    priority: Option<&GearSlotPriority>,
) {
    let (card_border, head_bg, title_col) = match item.rarity {
        ItemRarity::Rare => (
            Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 136),
            Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 28),
            RARITY_RARE_NAME,
        ),
        ItemRarity::Unique => (
            Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 165),
            Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x36, 36),
            RARITY_UNIQUE_NAME,
        ),
        ItemRarity::Magic => (
            Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 140),
            Color32::from_rgba_unmultiplied(0x7A, 0xA2, 0xF7, 32),
            RARITY_MAGIC_NAME,
        ),
        ItemRarity::Normal => (
            PANEL_BORDER_HI,
            Color32::from_rgba_unmultiplied(0xC8, 0xC8, 0xC8, 18),
            INK,
        ),
    };

    Frame::new()
        .fill(BG_INPUT)
        .stroke(Stroke::new(1.0, card_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let cw = (body_w - 2.0).max(160.0);
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 0.0;

            Frame::new()
                .fill(head_bg)
                .corner_radius(CornerRadius {
                    nw: 7,
                    ne: 7,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::symmetric(12, 4))
                .show(ui, |ui| {
                    let hw = (cw - 24.0).max(120.0);
                    ui.set_width(hw);
                    ui.set_max_width(hw);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.spacing_mut().interact_size.y = 18.0;
                    let name_max_chars = if hw < 420.0 { 24 } else { 36 };
                    let base_max_chars = if hw < 420.0 { 24 } else { 36 };
                    let display_name = truncate_chars(&item.item_name, name_max_chars);
                    let display_base = truncate_chars(&item.base_type, base_max_chars);
                    ui.horizontal(|ui| {
                        let name_resp = ui.add(
                            egui::Label::new(
                                RichText::new(&display_name)
                                    .font(semi(14.0))
                                    .color(title_col),
                            )
                            .truncate(),
                        );
                        if display_name != item.item_name {
                            name_resp.on_hover_text(&item.item_name);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Paste Box...")
                                            .font(semi(12.0))
                                            .color(INK_BODY),
                                    )
                                    .fill(BG_ELEVATED)
                                    .stroke(Stroke::new(1.0, PANEL_BORDER_HI))
                                    .corner_radius(CornerRadius::same(5)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                app.gear_paste_drawer_open = !app.gear_paste_drawer_open;
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        let base_resp = ui.add(
                            egui::Label::new(
                                RichText::new(&display_base)
                                    .font(body(12.0))
                                    .color(INK_MUTED),
                            )
                            .truncate(),
                        );
                        if display_base != item.base_type {
                            base_resp.on_hover_text(&item.base_type);
                        }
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
                                .font(mono(12.0))
                                .color(title_col),
                            );
                        });
                    });
                });

            // Compact PoB2 Upgrade Delta Bar directly below the rarity header (`V060`, Click 2 P5).
            app.ensure_pob2_equipped_delta_requested(item.slot, ui.ctx());
            if let Some(pob2_state) = app.pob2_equipped_delta_state.get(&item.slot).cloned() {
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin {
                        left: 8,
                        right: 8,
                        top: 6,
                        bottom: 2,
                    })
                    .show(ui, |ui| {
                        let bar_w = (cw - 16.0).max(140.0);
                        render_pob2_delta_bar(ui, bar_w, &pob2_state.status);
                    });
            }

            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::symmetric(12, 5))
                .show(ui, |ui| {
                    ui.set_width((cw - 24.0).max(120.0));
                    ui.spacing_mut().item_spacing.y = 2.0;

                    if !item.socketed_items.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "SOCKETED: {}",
                                    item.socketed_items.join(" · ")
                                ))
                                .font(semi(12.0))
                                .color(BRONZE),
                            )
                            .wrap(),
                        );
                    }

                    if item.implicit_mods.is_empty() && item.mods.is_empty() {
                        ui.label(
                            RichText::new(format!("{} ({})", item.base_type, item.item_class))
                                .font(body(12.0))
                                .color(INK_MUTED),
                        );
                    } else {
                        ScrollArea::vertical()
                            .id_salt(("v05_equipped_item_mods", &item.item_name, item.item_level))
                            .max_height(260.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width((cw - 28.0).max(116.0));
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.spacing_mut().interact_size.y = 14.0;

                                if !item.implicit_mods.is_empty() {
                                    ui.label(
                                        RichText::new("IMPLICIT").font(monob(12.0)).color(GOLD),
                                    );
                                    for imp in &item.implicit_mods {
                                        let is_hit = mod_matches_any_priority(imp, priority);
                                        let prefix = if is_hit { "✓ " } else { "◆ " };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("{prefix}{imp}"))
                                                    .font(body(12.5))
                                                    .color(if is_hit {
                                                        GREEN_TXT
                                                    } else {
                                                        RARITY_RARE_NAME
                                                    }),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    if !item.mods.is_empty() {
                                        ui.add_space(2.0);
                                        let (sep_rect, _) = ui.allocate_exact_size(
                                            vec2((cw - 32.0).max(100.0), 1.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().rect_filled(sep_rect, 0.0, BORDER_SUBTLE);
                                        ui.add_space(2.0);
                                    }
                                }

                                for m in &item.mods {
                                    let is_hit = mod_matches_any_priority(m, priority);
                                    let prefix = if is_hit { "✓ " } else { "· " };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{prefix}{m}"))
                                                .font(body(12.5))
                                                .color(if is_hit { GREEN_TXT } else { INK_BODY }),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                    }

                    if let Some(ev) = eval
                        && ev.grade == SlotUpgradeGrade::UpgradePriority
                    {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("Upgrade note: {}", ev.reason))
                                .font(body(12.0))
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

/// Fixed width for the inline `Min:` input / `Any` pill so all 6 rows align vertically (`Click 2 P4`).
const MIN_CTRL_W: f32 = 56.0;
/// Fixed width for far-right status pills (`MATCHED` / `TARGET` / `NICE` / `BONUS`) so `Min:` aligns across all rows (`Click 2 P4`).
const STATUS_PILL_W: f32 = 68.0;
/// Fixed width for the `YOURS` (`✓` / `—`) indicator column (`Click 2 P4`).
const YOURS_COL_W: f32 = 16.0;

fn format_range_readout(
    stat_id: &str,
    avail: &AffixAvailability,
    level_gate_disabled: bool,
) -> (Option<String>, Option<String>) {
    match avail {
        AffixAvailability::Available {
            available_min_x100,
            available_max_x100,
            next_tier_min_x100,
            next_tier_max_x100,
            next_tier_req_lvl,
            ..
        } => {
            let range_str = format!(
                "Range: {}",
                format_affix_range(stat_id, *available_min_x100, *available_max_x100)
            );
            let next_tip = match (next_tier_min_x100, next_tier_max_x100, next_tier_req_lvl) {
                (Some(nmin), Some(nmax), Some(nlvl)) => Some(format!(
                    "Next tier unlocks at Lv {nlvl}: {}",
                    format_affix_range(stat_id, *nmin, *nmax)
                )),
                _ => None,
            };
            (Some(range_str), next_tip)
        }
        AffixAvailability::Locked {
            min_req_lvl,
            first_tier_min_x100,
            first_tier_max_x100,
            ..
        } => {
            // Click 2 P1: NEVER emit a dangling/blank "Range: " under Show All!
            if level_gate_disabled {
                let first_range =
                    format_affix_range(stat_id, *first_tier_min_x100, *first_tier_max_x100);
                (
                    Some(format!("Range: {first_range} (Lv {min_req_lvl}+)")),
                    Some(format!("First tier unlocks at Lv {min_req_lvl}")),
                )
            } else {
                (None, None)
            }
        }
        AffixAvailability::Unknown => (None, None),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_inline_min_control(
    app: &mut CompanionApp,
    ui: &mut Ui,
    slot: EquippedSlot,
    row_scope: (u8, usize),
    stat_id: Option<&'static str>,
    avail: &AffixAvailability,
    prefs: &Trade2SlotUserPrefs,
    v060_actions: &mut Trade2V060Actions,
) {
    let Some(id) = stat_id else {
        render_fixed_any_pill(ui, "Unmapped Trade2 stat");
        return;
    };

    let explicit_override = prefs.min_overrides_x100.get(id).copied();
    let default_rec = avail.recommended_min_x100();

    let is_exempt = is_min_prefill_exempt(id)
        || matches!(
            avail,
            AffixAvailability::Available {
                unlocked_tier_count,
                ..
            } if *unlocked_tier_count <= 1
        )
        || matches!(
            avail,
            AffixAvailability::Locked { .. } | AffixAvailability::Unknown
        );

    if is_exempt && explicit_override.is_none() {
        let tip = if is_min_prefill_exempt(id) {
            "Resistances and flat added damage default to Any (no forced minimum)"
        } else if let AffixAvailability::Locked { min_req_lvl, .. } = avail {
            return render_fixed_any_pill(
                ui,
                &format!("Unlocks at Lv {min_req_lvl}; defaults to Any under Show All"),
            );
        } else {
            "Only 1 tier available at this level; defaults to Any"
        };
        render_fixed_any_pill(ui, tip);
        return;
    }

    let effective_min = match explicit_override {
        Some(ov) => ov,
        None => default_rec,
    };

    let (section_id, row_idx) = row_scope;
    let build_id = app.session.active_build_id.clone();
    let bracket_id = app.active_bracket_id().unwrap_or_default();
    let buf_key = (
        build_id,
        bracket_id,
        slot,
        section_id,
        row_idx,
        id.to_string(),
    );
    let expected_text = effective_min.map(format_scaled_roll).unwrap_or_default();

    let buf = app
        .trade2_min_edit_buffers
        .entry(buf_key)
        .or_insert_with(|| expected_text.clone());

    let edit_id = ui
        .scope_id()
        .with(("v058_min_input", slot, section_id, row_idx, id));
    let has_focus = ui.memory(|m| m.has_focus(edit_id));
    if !has_focus && *buf != expected_text {
        *buf = expected_text;
    }

    let resp = ui.add_sized(
        vec2(MIN_CTRL_W, 22.0),
        egui::TextEdit::singleline(buf)
            .id(edit_id)
            .hint_text("Any")
            .font(mono(12.0))
            .margin(Margin::symmetric(4, 2))
            .align(egui::Align2::CENTER_CENTER),
    );
    if resp.changed() {
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            v060_actions
                .min_overrides
                .push((slot, id.to_string(), None));
        } else if let Some(parsed) = parse_scaled_roll_input(trimmed) {
            v060_actions
                .min_overrides
                .push((slot, id.to_string(), Some(parsed)));
        }
    }
    resp.on_hover_text("Minimum roll value sent to Trade2 (clear to leave as Any)");
}

fn render_fixed_any_pill(ui: &mut Ui, tooltip: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(MIN_CTRL_W, 22.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(4), BG_SURFACE);
    p.rect_stroke(
        r,
        CornerRadius::same(4),
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        "Any",
        mono(12.0),
        INK_MUTED,
    );
    resp.on_hover_text(tooltip);
}

fn render_requires_lv_badge(ui: &mut Ui, min_req_lvl: u8) {
    Frame::new()
        .fill(RED_SOFT)
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x63, 0x28, 0x2D)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("Requires Lv {min_req_lvl}"))
                    .font(monob(12.0))
                    .color(RED),
            );
        });
}

/// Uniform `#1`–`#6` Build Stat Priorities card (`V060` with Click 2 `P1`–`P4` polish):
/// - Wide (`cw >= 580px`): single-line row (`min_h = 38px`) with far-right anchored status pills & fixed `56px` Min column.
/// - Compact (`cw < 580px`, `1280×820` `cw = 442px`): clean 2-line row with zero horizontal overflow.
///
/// Returns `true` if any priority stat in `#1`–`#6` is currently level-locked under `Auto` gate.
#[allow(clippy::too_many_arguments)]
fn render_build_priorities_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    body_w: f32,
    compact: bool,
    slot: EquippedSlot,
    gp: &GearSlotPriority,
    has_equipped_item: bool,
    eval: Option<&EquippedSlotEvaluation>,
    flex_target: Option<ResistanceKind>,
    category_slug: Option<&'static str>,
    clvl: u8,
    prefs: &Trade2SlotUserPrefs,
    do_trade_unique: &mut Option<String>,
    open_edit_ladder_req: &mut bool,
    toggle_stat_use_req: &mut Option<(EquippedSlot, usize, usize)>,
    v060_actions: &mut Trade2V060Actions,
) -> bool {
    let total_stats = gp.ranked_stats.len().min(MAX_BUILD_PRIORITY_STATS);
    let mut any_locked_gated = false;

    Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, if compact { 8 } else { 10 }))
        .show(ui, |ui| {
            let cw = (body_w - 26.0).max(160.0);
            let wide_row = cw >= 580.0;
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = if wide_row { 5.0 } else { 4.0 };

            // Card header: `| BUILD STAT PRIORITIES (#1–#6)` + `Edit Ladder`.
            ui.horizontal(|ui| {
                theme::section_accent_title(ui, "BUILD STAT PRIORITIES (#1–#6)", 12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::obsidian_button(
                        ui,
                        "Edit Ladder",
                        if compact { 22.0 } else { 26.0 },
                        true,
                    )
                    .on_hover_text(
                        "Open Edit Stage drawer to edit this slot's #1-#6 priority ladder",
                    )
                    .clicked()
                    {
                        *open_edit_ladder_req = true;
                    }
                });
            });

            // Left-ruled `#E09548` Base / Implicit callout.
            if let Some(advice) = gp.base_implicit_advice.as_deref()
                && !advice.trim().is_empty()
            {
                let callout_resp = Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0xE0, 0x95, 0x48, 16))
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 4,
                        sw: 0,
                        se: 4,
                    })
                    .inner_margin(Margin {
                        left: 10,
                        right: 8,
                        top: if compact { 3 } else { 5 },
                        bottom: if compact { 3 } else { 5 },
                    })
                    .show(ui, |ui| {
                        ui.set_width((cw - 18.0).max(140.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Base / Implicit: {}", advice.trim()))
                                    .font(body(12.5))
                                    .color(INK_SECONDARY),
                            )
                            .wrap(),
                        );
                    })
                    .response;
                let rule = Rect::from_min_max(
                    callout_resp.rect.min,
                    pos2(callout_resp.rect.left() + 2.0, callout_resp.rect.max.y),
                );
                ui.painter().rect_filled(rule, 0.0, BRONZE);
            }

            if let Some(uniq) = gp.leveling_unique.as_deref()
                && !uniq.trim().is_empty()
            {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Unique tip: {}", uniq.trim()))
                            .font(semi(12.5))
                            .color(GOLD_TXT),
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

            // Column headers.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new("USE").font(semi(12.0)).color(INK_MUTED));
                ui.label(
                    RichText::new("PRIORITY STAT")
                        .font(semi(12.0))
                        .color(INK_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.label(RichText::new("TIER").font(semi(12.0)).color(INK_MUTED));
                    ui.label(RichText::new("YOURS").font(semi(12.0)).color(INK_MUTED));
                });
            });

            let (hdr_sep, _) = ui.allocate_exact_size(vec2(cw, 1.0), Sense::hover());
            ui.painter().rect_filled(hdr_sep, 0.0, PANEL_BORDER);

            let equipped_item = app
                .session
                .active_equipped_gear()
                .and_then(|m| m.get(&slot))
                .cloned();
            let slot_uses_priority =
                nem_poe2_core::trade2_slot_uses_priority_stats(slot, gp, equipped_item.as_ref());
            let checked_set = app.effective_trade2_stat_indices(slot, gp);

            for (idx, stat) in gp
                .ranked_stats
                .iter()
                .take(MAX_BUILD_PRIORITY_STATS)
                .enumerate()
            {
                let is_primary = idx < 3;
                let rank_color = if is_primary {
                    Color32::from_rgb(0xFF, 0x8A, 0x33)
                } else {
                    BRONZE
                };
                let matched = eval.is_some_and(|e| e.matched_stats.iter().any(|m| m == stat));
                let is_checked = checked_set.contains(&idx);
                let stat_id = app.trade2_stat_id_for_priority_stat(stat);
                let avail = stat_id
                    .and_then(|id| category_slug.map(|cat| evaluate_affix(id, cat, clvl)))
                    .unwrap_or(AffixAvailability::Unknown);
                let locked_req_lvl = match avail {
                    AffixAvailability::Locked { min_req_lvl, .. } => Some(min_req_lvl),
                    _ => None,
                };
                let is_locked_gated = !prefs.level_gate_disabled && locked_req_lvl.is_some();
                if is_locked_gated {
                    any_locked_gated = true;
                }

                let disabled_reason: Option<String> = if !slot_uses_priority {
                    Some(
                        "Weapon Set II holds a different item category than Set I — Set I priority stats are omitted from Trade2".to_string(),
                    )
                } else if is_locked_gated {
                    Some(format!(
                        "Cannot roll on an equippable item until Lv {} (switch Level Gate to Show All to pre-shop)",
                        locked_req_lvl.unwrap_or(1)
                    ))
                } else if !is_checked && stat_id.is_none() {
                    Some("This priority note has no direct PoE 2 Trade2 stat filter".to_string())
                } else {
                    None
                };

                let display_stat = nem_poe2_core::humanize_stat_priority_label(stat);
                let flex_suffix = if let Some(target) = flex_target
                    && is_generic_elemental_resistance_priority(stat)
                {
                    format!(" (→ {})", target.short_label())
                } else {
                    String::new()
                };
                let row_text = format!("{display_stat}{flex_suffix}");
                let (range_text, next_tip) = stat_id
                    .map(|id| format_range_readout(id, &avail, prefs.level_gate_disabled))
                    .unwrap_or((None, None));

                let row_stroke = if is_locked_gated {
                    Stroke::new(1.0, Color32::from_rgb(0x36, 0x2A, 0x1B))
                } else {
                    Stroke::new(1.0, BORDER_SUBTLE)
                };

                Frame::new()
                    .fill(Color32::from_rgb(0x15, 0x15, 0x15))
                    .stroke(row_stroke)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, if wide_row { 5 } else { 3 }))
                    .show(ui, |ui| {
                        let rw = (cw - 18.0).max(140.0);
                        ui.set_min_size(vec2(rw, if wide_row { 28.0 } else { 40.0 }));
                        ui.set_max_width(rw);

                        if wide_row {
                            // Wide 1-line row (`cw >= 580px`): far-right status pill + fixed 56px Min column (`Click 2 P4`).
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 7.0;
                                render_priority_checkbox(
                                    ui,
                                    is_checked,
                                    disabled_reason.as_deref(),
                                    slot,
                                    idx,
                                    total_stats,
                                    toggle_stat_use_req,
                                );
                                ui.label(
                                    RichText::new(format!("#{}", idx + 1))
                                        .font(monob(12.5))
                                        .color(rank_color),
                                );
                                let max_chars = if cw >= 700.0 {
                                    26
                                } else if cw >= 620.0 {
                                    20
                                } else {
                                    16
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_chars(&row_text, max_chars))
                                            .font(semi(13.0))
                                            .color(if is_locked_gated {
                                                INK_SECONDARY
                                            } else {
                                                INK
                                            }),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(stat);

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if let Some(req_lv) =
                                            locked_req_lvl.filter(|_| is_locked_gated)
                                        {
                                            // Click 2 P2: single red Requires Lv X badge (no duplicate LOCKED pill)
                                            // + plain-English "Swap for Good-to-Have" button.
                                            render_requires_lv_badge(ui, req_lv);
                                            let swap_btn = egui::Button::new(
                                                RichText::new("Swap for Good-to-Have")
                                                    .font(semi(12.0))
                                                    .color(BRAND_TEXT_LIGHT),
                                            )
                                            .fill(BRAND_SOFT)
                                            .stroke(Stroke::new(1.0, BRAND_BORDER))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(vec2(0.0, 22.0));
                                            if ui
                                                .add(swap_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(
                                                    "Expand Good-to-Haves and check the first unlocked fallback stat",
                                                )
                                                .clicked()
                                            {
                                                v060_actions.swap_gth_slot = Some(slot);
                                            }
                                        } else {
                                            render_status_and_yours_rtl(
                                                ui,
                                                has_equipped_item,
                                                matched,
                                                is_primary,
                                            );
                                            render_inline_min_control(
                                                app,
                                                ui,
                                                slot,
                                                (0, idx),
                                                stat_id,
                                                &avail,
                                                prefs,
                                                v060_actions,
                                            );
                                            ui.label(
                                                RichText::new("Min:")
                                                    .font(mono(12.0))
                                                    .color(INK_MUTED),
                                            );
                                            if let Some(rtxt) = &range_text {
                                                let lbl = ui.label(
                                                    RichText::new(rtxt)
                                                        .font(mono(12.0))
                                                        .color(INK_SECONDARY),
                                                );
                                                if let Some(tip) = &next_tip {
                                                    lbl.on_hover_text(tip);
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        } else {
                            // Compact 2-line row (`cw < 580px`, `1280×820` `cw = 442px`): zero horizontal overflow!
                            ui.spacing_mut().item_spacing.y = 4.0;
                            // Line 1: checkbox + #N + stat name ... right-aligned YOURS + status pill / Requires Lv X.
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                render_priority_checkbox(
                                    ui,
                                    is_checked,
                                    disabled_reason.as_deref(),
                                    slot,
                                    idx,
                                    total_stats,
                                    toggle_stat_use_req,
                                );
                                ui.label(
                                    RichText::new(format!("#{}", idx + 1))
                                        .font(monob(12.0))
                                        .color(rank_color),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_chars(&row_text, 24))
                                            .font(semi(13.0))
                                            .color(if is_locked_gated {
                                                INK_SECONDARY
                                            } else {
                                                INK
                                            }),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(stat);

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if let Some(req_lv) =
                                            locked_req_lvl.filter(|_| is_locked_gated)
                                        {
                                            render_requires_lv_badge(ui, req_lv);
                                        } else {
                                            render_status_and_yours_rtl(
                                                ui,
                                                has_equipped_item,
                                                matched,
                                                is_primary,
                                            );
                                        }
                                    },
                                );
                            });

                            // Line 2 (indented 24px): Range + Min control OR plain-English "Swap Good-to-Have" button.
                            ui.horizontal(|ui| {
                                ui.add_space(24.0);
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if is_locked_gated {
                                    // Click 2 P2: plain-English "Swap Good-to-Have" (no "GTH" jargon).
                                    let swap_btn = egui::Button::new(
                                        RichText::new("Swap Good-to-Have")
                                            .font(semi(12.0))
                                            .color(BRAND_TEXT_LIGHT),
                                    )
                                    .fill(BRAND_SOFT)
                                    .stroke(Stroke::new(1.0, BRAND_BORDER))
                                    .corner_radius(CornerRadius::same(4))
                                    .min_size(vec2(0.0, 22.0));
                                    if ui
                                        .add(swap_btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(
                                            "Expand Good-to-Haves and check the first unlocked fallback stat",
                                        )
                                        .clicked()
                                    {
                                        v060_actions.swap_gth_slot = Some(slot);
                                    }
                                } else {
                                    if let Some(rtxt) = &range_text {
                                        let lbl = ui.label(
                                            RichText::new(rtxt)
                                                .font(mono(12.0))
                                                .color(INK_SECONDARY),
                                        );
                                        if let Some(tip) = &next_tip {
                                            lbl.on_hover_text(tip);
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            render_inline_min_control(
                                                app,
                                                ui,
                                                slot,
                                                (0, idx),
                                                stat_id,
                                                &avail,
                                                prefs,
                                                v060_actions,
                                            );
                                            ui.label(
                                                RichText::new("Min:")
                                                    .font(mono(12.0))
                                                    .color(INK_MUTED),
                                            );
                                        },
                                    );
                                }
                            });
                        }
                    });
            }
        });

    any_locked_gated
}

#[allow(clippy::too_many_arguments)]
fn render_priority_checkbox(
    ui: &mut Ui,
    is_checked: bool,
    disabled_reason: Option<&str>,
    slot: EquippedSlot,
    idx: usize,
    total_stats: usize,
    toggle_stat_use_req: &mut Option<(EquippedSlot, usize, usize)>,
) {
    let sense = if disabled_reason.is_some() {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (chk_r, chk_resp) = ui.allocate_exact_size(vec2(16.0, 16.0), sense);
    if let Some(reason) = disabled_reason {
        let p = ui.painter();
        p.rect_filled(chk_r, CornerRadius::same(4), BG_INPUT);
        p.rect_stroke(
            chk_r,
            CornerRadius::same(4),
            Stroke::new(1.0, BORDER_SUBTLE),
            StrokeKind::Inside,
        );
        chk_resp.on_hover_text(reason);
    } else {
        theme::paint_obsidian_checkbox(ui.painter(), chk_r, is_checked, chk_resp.hovered());
        if chk_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Include this priority stat in Trade2 search (up to 6 build priorities)")
            .clicked()
        {
            *toggle_stat_use_req = Some((slot, idx, total_stats));
        }
    }
}

fn render_status_and_yours_rtl(
    ui: &mut Ui,
    has_equipped_item: bool,
    matched: bool,
    is_primary: bool,
) {
    if has_equipped_item && matched {
        tier_pill(ui, "MATCHED", GREEN_TXT, GREEN_SOFT);
    } else if is_primary {
        tier_pill(
            ui,
            "TARGET",
            Color32::from_rgb(0xFF, 0xB7, 0x77),
            BRAND_SOFT,
        );
    } else {
        tier_pill(ui, "NICE", INK_BODY, BG_SURFACE);
    }

    let yours_txt = if has_equipped_item && matched {
        "✓"
    } else {
        "—"
    };
    ui.add_sized(
        vec2(YOURS_COL_W, 18.0),
        egui::Label::new(RichText::new(yours_txt).font(monob(12.5)).color(
            if has_equipped_item && matched {
                GREEN_TXT
            } else {
                INK_DIM
            },
        )),
    );
}

/// Collapsible `GOOD TO HAVES (OPTIONAL)` fallback card (`V060`, Click 2 `P3` single-line header guard).
#[allow(clippy::too_many_arguments)]
fn render_good_to_haves_card(
    app: &mut CompanionApp,
    ui: &mut Ui,
    body_w: f32,
    compact: bool,
    slot: EquippedSlot,
    priority: Option<&GearSlotPriority>,
    candidates: &[GoodToHaveCandidate],
    any_priority_locked: bool,
    category_slug: Option<&'static str>,
    clvl: u8,
    prefs: &Trade2SlotUserPrefs,
    v060_actions: &mut Trade2V060Actions,
) {
    let active_gth = app.effective_selected_good_to_haves(slot, priority);
    // NB-A: Resolve Good-to-Have IDs directly without Resistance Auto-Flex rewriting.
    let selected_ids: std::collections::HashSet<&'static str> = active_gth
        .iter()
        .filter_map(|s| resolve_trade2_stat_id(s))
        .collect();
    let selected_count = selected_ids.len().min(MAX_GOOD_TO_HAVE_STATS);
    let expanded = app.is_trade2_gth_expanded(slot, any_priority_locked, selected_count > 0);

    Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, if compact { 8 } else { 10 }))
        .show(ui, |ui| {
            let cw = (body_w - 26.0).max(160.0);
            let wide_row = cw >= 580.0;
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 5.0;

            let chevron = if expanded { "▾" } else { "▸" };
            // Click 2 P3: shorten header at cw < 580px (1280x820) so it stays strictly 1 line!
            let left_title = if wide_row {
                format!("{chevron} GOOD TO HAVES (OPTIONAL) ({})", candidates.len())
            } else {
                format!("{chevron} GOOD TO HAVES ({})", candidates.len())
            };
            let right_hint = if any_priority_locked && expanded {
                "Auto-expanded".to_string()
            } else if selected_count > 0 {
                format!("{selected_count} selected")
            } else if wide_row {
                "Optional fallback stats".to_string()
            } else if expanded {
                "Hide".to_string()
            } else {
                "Show".to_string()
            };

            let hdr_resp = ui
                .horizontal(|ui| {
                    theme::section_accent_title(ui, &left_title, 12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(right_hint).font(body(12.0)).color(
                            if any_priority_locked && expanded {
                                BRONZE
                            } else {
                                INK_MUTED
                            },
                        ));
                    });
                })
                .response;

            let click_rect = hdr_resp.rect.union(Rect::from_min_size(
                hdr_resp.rect.min,
                vec2(cw, hdr_resp.rect.height()),
            ));
            let hdr_click = ui.interact(
                click_rect,
                ui.scope_id().with(("v058_gth_header_toggle", slot)),
                Sense::click(),
            );
            if hdr_click
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Toggle optional Good-to-Have fallback stats (up to 6)")
                .clicked()
            {
                v060_actions.toggle_gth_expand = Some((slot, expanded));
            }

            if !expanded {
                return;
            }

            let (sep, _) = ui.allocate_exact_size(vec2(cw, 1.0), Sense::hover());
            ui.painter().rect_filled(sep, 0.0, PANEL_BORDER);

            for (gth_idx, cand) in candidates.iter().enumerate() {
                let is_checked = selected_ids.contains(cand.stat_id);
                let avail = category_slug
                    .map(|cat| evaluate_affix(cand.stat_id, cat, clvl))
                    .unwrap_or_else(|| cand.availability.clone());
                let locked_req_lvl = match avail {
                    AffixAvailability::Locked { min_req_lvl, .. } => Some(min_req_lvl),
                    _ => None,
                };
                let is_locked_gated = !prefs.level_gate_disabled && locked_req_lvl.is_some();
                let at_gth_cap = selected_count >= MAX_GOOD_TO_HAVE_STATS;
                let disabled_reason: Option<String> = if is_locked_gated {
                    Some(format!(
                        "Cannot roll until Lv {} (switch Level Gate to Show All to pre-shop)",
                        locked_req_lvl.unwrap_or(1)
                    ))
                } else if !is_checked && at_gth_cap {
                    Some("Up to 6 Good-to-Have stats can be included per search".to_string())
                } else {
                    None
                };

                let label = nem_poe2_core::humanize_stat_priority_label(cand.raw_phrase);
                let (range_text, next_tip) =
                    format_range_readout(cand.stat_id, &avail, prefs.level_gate_disabled);

                Frame::new()
                    .fill(Color32::from_rgb(0x15, 0x15, 0x15))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, if wide_row { 5 } else { 4 }))
                    .show(ui, |ui| {
                        let rw = (cw - 18.0).max(140.0);
                        ui.set_min_size(vec2(rw, if wide_row { 28.0 } else { 40.0 }));
                        ui.set_max_width(rw);

                        if wide_row {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 7.0;
                                render_gth_checkbox(
                                    ui,
                                    is_checked,
                                    disabled_reason.as_deref(),
                                    slot,
                                    cand.raw_phrase,
                                    v060_actions,
                                );
                                let max_chars = if cw >= 700.0 { 28 } else { 22 };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_chars(&label, max_chars))
                                            .font(semi(13.0))
                                            .color(if is_locked_gated {
                                                INK_SECONDARY
                                            } else {
                                                INK_BODY
                                            }),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(cand.raw_phrase);

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if let Some(req_lv) =
                                            locked_req_lvl.filter(|_| is_locked_gated)
                                        {
                                            render_requires_lv_badge(ui, req_lv);
                                        } else {
                                            tier_pill(ui, "BONUS", INK_BODY, BG_SURFACE);
                                            render_inline_min_control(
                                                app,
                                                ui,
                                                slot,
                                                (1, gth_idx),
                                                Some(cand.stat_id),
                                                &avail,
                                                prefs,
                                                v060_actions,
                                            );
                                            ui.label(
                                                RichText::new("Min:")
                                                    .font(mono(12.0))
                                                    .color(INK_MUTED),
                                            );
                                            if let Some(rtxt) = &range_text {
                                                let lbl = ui.label(
                                                    RichText::new(rtxt)
                                                        .font(mono(12.0))
                                                        .color(INK_SECONDARY),
                                                );
                                                if let Some(tip) = &next_tip {
                                                    lbl.on_hover_text(tip);
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        } else {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                render_gth_checkbox(
                                    ui,
                                    is_checked,
                                    disabled_reason.as_deref(),
                                    slot,
                                    cand.raw_phrase,
                                    v060_actions,
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_chars(&label, 24))
                                            .font(semi(13.0))
                                            .color(if is_locked_gated {
                                                INK_SECONDARY
                                            } else {
                                                INK_BODY
                                            }),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(cand.raw_phrase);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if let Some(req_lv) =
                                            locked_req_lvl.filter(|_| is_locked_gated)
                                        {
                                            render_requires_lv_badge(ui, req_lv);
                                        } else {
                                            tier_pill(ui, "BONUS", INK_BODY, BG_SURFACE);
                                        }
                                    },
                                );
                            });
                            if !is_locked_gated {
                                ui.horizontal(|ui| {
                                    ui.add_space(24.0);
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if let Some(rtxt) = &range_text {
                                        let lbl = ui.label(
                                            RichText::new(rtxt)
                                                .font(mono(12.0))
                                                .color(INK_SECONDARY),
                                        );
                                        if let Some(tip) = &next_tip {
                                            lbl.on_hover_text(tip);
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            render_inline_min_control(
                                                app,
                                                ui,
                                                slot,
                                                (1, gth_idx),
                                                Some(cand.stat_id),
                                                &avail,
                                                prefs,
                                                v060_actions,
                                            );
                                            ui.label(
                                                RichText::new("Min:")
                                                    .font(mono(12.0))
                                                    .color(INK_MUTED),
                                            );
                                        },
                                    );
                                });
                            }
                        }
                    });
            }
        });
}

fn render_gth_checkbox(
    ui: &mut Ui,
    is_checked: bool,
    disabled_reason: Option<&str>,
    slot: EquippedSlot,
    raw_phrase: &'static str,
    v060_actions: &mut Trade2V060Actions,
) {
    let sense = if disabled_reason.is_some() {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (chk_r, chk_resp) = ui.allocate_exact_size(vec2(16.0, 16.0), sense);
    if let Some(reason) = disabled_reason {
        let p = ui.painter();
        p.rect_filled(chk_r, CornerRadius::same(4), BG_INPUT);
        p.rect_stroke(
            chk_r,
            CornerRadius::same(4),
            Stroke::new(1.0, BORDER_SUBTLE),
            StrokeKind::Inside,
        );
        chk_resp.on_hover_text(reason);
    } else {
        theme::paint_obsidian_checkbox(ui.painter(), chk_r, is_checked, chk_resp.hovered());
        if chk_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Include this Good-to-Have fallback stat in Trade2 search (up to 6)")
            .clicked()
        {
            v060_actions.toggle_gth_phrase = Some((slot, raw_phrase.to_string()));
        }
    }
}

fn tier_pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(STATUS_PILL_W, 20.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(4), bg);
    ui.painter()
        .text(r.center(), Align2::CENTER_CENTER, label, monob(12.0), fg);
}

fn status_pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32, border: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(label).font(semi(12.0)).color(fg));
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
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            let cw = (body_w - 30.0).max(140.0);
            ui.set_width(cw);
            ui.set_max_width(cw);
            ui.spacing_mut().item_spacing.y = 6.0;
            theme::section_accent_title(ui, title, 12.0);
            for (idx, tip) in tips.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("#{}", idx + 1))
                            .font(monob(12.5))
                            .color(if idx == 0 { BRAND } else { BRONZE }),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(*tip).font(body(13.0)).color(INK)).wrap(),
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
}

/// Formats one signed percentage delta (`+11.9%`, `-4.2%`, `0.0%`) alongside its
/// Click 2 `P5` sign color (green positive, `#F87171` negative, `INK_MUTED` neutral `0.0%`).
pub fn format_pob2_delta_pct(delta_pct: f64, estimated_prefix: bool) -> (String, Color32) {
    let prefix = if estimated_prefix { "~" } else { "" };
    if !delta_pct.is_finite() || delta_pct.abs() < 0.05 {
        (format!("{prefix}0.0%"), INK_MUTED)
    } else if delta_pct > 0.0 {
        (format!("{prefix}+{delta_pct:.1}%"), GREEN_TXT)
    } else {
        (format!("{prefix}{delta_pct:.1}%"), RED)
    }
}

/// Renders the compact non-collapsing (`min_h = 28px`, single-line at `1280x820`) Tab 3
/// PoB2 Upgrade Delta Bar with all 5 honesty states (`03-Design.md` §3.2 #4 & Click 2 `P5`).
pub fn render_pob2_delta_bar(ui: &mut Ui, bar_w: f32, status: &Pob2UiDeltaStatus) {
    let (pill_label, pill_fg, pill_bg, tooltip_text) = match status {
        Pob2UiDeltaStatus::Computing => (
            "Computing",
            INK_MUTED,
            BG_ELEVATED,
            "Running Path of Building 2 calculation off the UI thread...".to_string(),
        ),
        Pob2UiDeltaStatus::Unavailable(reason) => (
            "PoB2 N/A",
            INK_MUTED,
            BG_ELEVATED,
            format!("PoB2 unavailable ({reason}). Showing stat-priority scoring."),
        ),
        Pob2UiDeltaStatus::Ready(report) => {
            let main_skill_line = if report.base.main_skill.is_empty() {
                String::new()
            } else {
                format!("Main skill: {}\n", report.base.main_skill)
            };
            let stats_line = format!(
                "{main_skill_line}DPS: {:.1} -> {:.1}\nEHP: {:.0} -> {:.0}\nLife: {:.0} -> {:.0} · ES: {:.0} -> {:.0}",
                report.base.combined_dps,
                report.candidate.combined_dps,
                report.base.total_ehp,
                report.candidate.total_ehp,
                report.base.life,
                report.candidate.life,
                report.base.energy_shield,
                report.candidate.energy_shield,
            );
            if report.is_partial_ehp_only {
                let reason_extra = report
                    .fidelity
                    .estimated_reason()
                    .map(|r| format!("\n{r}"))
                    .unwrap_or_default();
                (
                    "PoB2 · EHP Only",
                    GOLD_TXT,
                    GOLD_SOFT,
                    format!("DPS unavailable for current skill setup{reason_extra}\n{stats_line}"),
                )
            } else if let Some(reason) = report.fidelity.estimated_reason() {
                (
                    "Est. PoB2",
                    GOLD_TXT,
                    GOLD_SOFT,
                    format!("{reason}\n{stats_line}"),
                )
            } else {
                (
                    "PoB2 · Exact",
                    GREEN_TXT,
                    GREEN_SOFT,
                    format!("Exact PoB2 calculation (native 1.0 spec & config)\n{stats_line}"),
                )
            }
        }
    };

    let inner_w = (bar_w - 18.0).max(120.0);
    let resp = Frame::new()
        .fill(BG_PLATE_ALT)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(22.0);
            ui.horizontal(|ui| {
                ui.set_min_height(22.0);
                ui.spacing_mut().item_spacing.x = 5.0;

                match status {
                    Pob2UiDeltaStatus::Computing => {
                        ui.label(
                            RichText::new("PoB2 calculating...")
                                .font(body(12.0))
                                .color(INK_MUTED),
                        );
                    }
                    Pob2UiDeltaStatus::Unavailable(_) => {
                        ui.label(
                            RichText::new("Stat-priority only")
                                .font(body(12.0))
                                .color(INK_MUTED),
                        );
                    }
                    Pob2UiDeltaStatus::Ready(report) => {
                        let est = !report.fidelity.is_exact();
                        if let Some(dps_pct) = report.dps_delta_pct {
                            let (dps_txt, dps_col) = format_pob2_delta_pct(dps_pct, est);
                            ui.label(
                                RichText::new(format!("{dps_txt} DPS"))
                                    .font(monob(12.0))
                                    .color(dps_col),
                            );
                            if report.ehp_delta_pct.is_some() {
                                ui.label(RichText::new("·").font(body(12.0)).color(INK_DIM));
                            }
                        }
                        if let Some(ehp_pct) = report.ehp_delta_pct {
                            let (ehp_txt, ehp_col) = format_pob2_delta_pct(ehp_pct, est);
                            ui.label(
                                RichText::new(format!("{ehp_txt} EHP"))
                                    .font(monob(12.0))
                                    .color(ehp_col),
                            );
                        } else if report.dps_delta_pct.is_none() {
                            ui.label(RichText::new("No delta").font(body(12.0)).color(INK_MUTED));
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    Frame::new()
                        .fill(pill_bg)
                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.label(RichText::new(pill_label).font(semi(12.0)).color(pill_fg));
                        });
                });
            });
        })
        .response;
    resp.on_hover_text(tooltip_text);
}

#[allow(dead_code)]
fn _unused_gear_tokens() {
    let _ = (RARITY_RARE, RARITY_UNIQUE, RARITY_MAGIC);
}

//! Persistent Left Command Rail (Round 4 Nem-Obsidian Orange) rendered
//! continuously across Tabs 1, 2, and 3:
//! - Flush `#111111` rail with clean `#222222` horizontal dividers (zero nested border soup)
//! - Single-line `Lv X` stepper + `Act N` dropdown (never wraps at 1280)
//! - Preserved Story 16 `"Resume Live (Lv X)"` button + distinct `LIVE` badge
//! - Neutral `#0F0F0F` 2x2 Net Resists with `3px` element-colored left accent bars
//! - `6px` STR / DEX / INT attribute bars with `#1C1C1C` track + clickable unpicked `+5` pill
//! - Full-row clickable `PROGRESSION STAGES` (excluding only inline `Edit` button) with `3px`
//!   `#FF6A00` left accent bar on selected stage
//! - Pinned bottom `★ Bonuses X/16 · Q Y/6` trigger

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use nem_poe2_core::{
    BONUS_CATALOG, CAMPAIGN_QUEST_CHOICES, LevelBracket, ResistancePenaltyStage, SessionEvent,
    aggregate_equipped_totals_for_weapon_set, evaluate_stage_gem_lookahead, infer_act_from_bracket,
    load_embedded_tree, primary_skill_of_stage,
};

use crate::app::CompanionApp;
use crate::theme::{
    self, ATTR_DEX, ATTR_INT, ATTR_STR, BG_ELEVATED, BG_INPUT, BG_PLATE_ALT, BG_SURFACE, BG_TOPBAR,
    BORDER, BORDER_STRONG, BORDER_SUBTLE, BRAND, BRAND_SOFT, BRONZE, GOLD, GOLD_SOFT, GOLD_TXT,
    GREEN, GREEN_SOFT, GREEN_TXT, INK, INK_BODY, INK_DIM, INK_MUTED, RED, RES_CHAOS, RES_COLD,
    RES_FIRE, RES_LIGHT, body, display, mono, monob, semi,
};

pub const LEFT_RAIL_WIDTH_ULTRA: f32 = 248.0;
pub const LEFT_RAIL_WIDTH_WIDE: f32 = 232.0;
pub const LEFT_RAIL_WIDTH_COMPACT: f32 = 204.0;
pub const LEFT_RAIL_WIDTH_COLLAPSED: f32 = 36.0;

fn render_live_stage_badge(ui: &mut Ui) {
    Frame::new()
        .fill(GREEN_SOFT)
        .stroke(Stroke::new(1.0, GREEN))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(4, 0))
        .show(ui, |ui| {
            ui.label(RichText::new("LIVE").font(monob(12.0)).color(GREEN_TXT));
        });
}

/// Computes the responsive Left Command Rail width for `usable_width`:
/// - `248px` at `>= 1440px` (`1920x1080`)
/// - `232px` at `1120..1440px` (`1280x820`)
/// - `204px` at `< 1120px` (`960x600`)
/// - `36px` when collapsed to icon rail
pub fn compute_left_rail_width(usable_width: f32, collapsed: bool) -> f32 {
    if collapsed {
        LEFT_RAIL_WIDTH_COLLAPSED
    } else if usable_width >= 1440.0 {
        LEFT_RAIL_WIDTH_ULTRA
    } else if usable_width >= 1120.0 {
        LEFT_RAIL_WIDTH_WIDE
    } else {
        LEFT_RAIL_WIDTH_COMPACT
    }
}

/// Renders the persistent Left Command Rail inside `(rail_w, rail_h)`.
pub fn render_left_command_rail(app: &mut CompanionApp, ui: &mut Ui, rail_w: f32, rail_h: f32) {
    if app.left_rail_collapsed {
        render_collapsed_icon_rail(app, ui, rail_w, rail_h);
        return;
    }

    let Some(active_build) = app.session.active_build().cloned() else {
        Frame::new()
            .fill(BG_TOPBAR)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_size(vec2((rail_w - 24.0).max(80.0), (rail_h - 24.0).max(80.0)));
                ui.set_max_size(vec2((rail_w - 24.0).max(80.0), (rail_h - 24.0).max(80.0)));
                ui.label(
                    RichText::new("No build active")
                        .font(semi(13.0))
                        .color(INK_MUTED),
                );
                ui.label(
                    RichText::new("Use + Import or ⋯ -> Restore Starters.")
                        .font(body(12.0))
                        .color(INK_DIM),
                );
            });
        return;
    };

    app.selected_bracket_idx = active_build.clamp_bracket_index(app.selected_bracket_idx);
    let selected_bracket = active_build.brackets.get(app.selected_bracket_idx).cloned();
    let graph = load_embedded_tree().ok();
    let resolved = app
        .session
        .effective_level_and_stage(&active_build.id, selected_bracket.as_ref());
    let tally =
        app.session
            .character_stat_tally(&active_build.id, graph, selected_bracket.as_ref());

    let lookahead =
        evaluate_stage_gem_lookahead(&active_build, app.selected_bracket_idx, resolved.level);
    let now_floor = &lookahead.now;

    let equipped_totals = app
        .session
        .active_equipped_gear()
        .map(|m| aggregate_equipped_totals_for_weapon_set(m, app.active_weapon_set()))
        .unwrap_or_default();
    let offset = app.session.manual_stat_offset_for(&active_build.id);
    let has_offset = !offset.is_zero();
    let live_resume_lvl = app.session.live_resume_level(&active_build.id);
    let live_stage_idx = app.session.live_stage_index_for_build(&active_build.id);
    let done_bonuses = app.session.active_build_claimed_bonus_count();
    let total_bonuses = BONUS_CATALOG.len();
    let picked_quests = app
        .session
        .quest_choices_for(&active_build.id)
        .map(|m| m.len())
        .unwrap_or(0);
    let total_quests = CAMPAIGN_QUEST_CHOICES.len();

    let mut set_offline_override: Option<(u8, ResistancePenaltyStage)> = None;
    let mut resume_live_req = false;
    let mut select_stage_req: Option<usize> = None;
    let mut open_edit_stage_req: Option<usize> = None;
    let mut jump_unpicked_req = false;
    let mut toggle_bonuses_req = false;
    let mut toggle_offset_req = false;
    let mut collapse_req = false;

    let compact = rail_w <= 236.0;
    let short_h = rail_h <= 840.0;
    let pad_x = if compact { 10i8 } else { 12i8 };
    let sec_pad_y = if short_h {
        5i8
    } else if compact {
        8i8
    } else {
        11i8
    };

    let outer = Frame::new()
        .fill(BG_TOPBAR)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let inner_w = (rail_w - 1.0).max(160.0);
            let inner_h = rail_h.max(200.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.spacing_mut().item_spacing.y = 0.0;

            let content_w = (inner_w - (pad_x as f32) * 2.0).max(140.0);

            // -----------------------------------------------------------------
            // TOP BLOCK: CHARACTER, LEVEL STEPPER, RESISTS, ATTRIBUTES
            // -----------------------------------------------------------------
            let top_resp = ui
                .vertical(|ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // Section 1: Character Name + Single-Line Level/Act Stepper + Resume Live.
                    Frame::new()
                        .fill(BG_TOPBAR)
                        .inner_margin(Margin::symmetric(pad_x, sec_pad_y))
                        .show(ui, |ui| {
                            ui.set_width(content_w);
                            ui.set_max_width(content_w);
                            ui.spacing_mut().item_spacing.y = if short_h {
                                4.0
                            } else if compact {
                                6.0
                            } else {
                                8.0
                            };

                            // Header row: orange live dot + 16px bold char name + collapse button.
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 7.0;
                                let is_live = app.workers.is_tailer_running()
                                    && resolved.source
                                        == nem_poe2_core::LevelPrecedenceSource::Live;
                                let dot_col = if is_live { BRAND } else { BRONZE };
                                let (dot_r, _) =
                                    ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                if is_live {
                                    ui.painter().circle_filled(
                                        dot_r.center(),
                                        6.0,
                                        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 56),
                                    );
                                }
                                ui.painter().circle_filled(dot_r.center(), 4.0, dot_col);

                                let title = active_build
                                    .character_name
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .or(active_build.ascendancy.as_deref())
                                    .or_else(|| {
                                        active_build
                                            .accepted_class_names
                                            .first()
                                            .map(String::as_str)
                                    })
                                    .unwrap_or("Exile");
                                ui.label(
                                    RichText::new(truncate_str(title, 15))
                                        .font(display(16.0))
                                        .color(INK),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let col_btn = egui::Button::new(
                                            RichText::new("«")
                                                .font(semi(13.0))
                                                .color(INK_MUTED),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(CornerRadius::same(5))
                                        .min_size(vec2(24.0, 22.0));
                                        if ui
                                            .add(col_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text("Collapse Left Command Rail")
                                            .clicked()
                                        {
                                            collapse_req = true;
                                        }
                                    },
                                );
                            });

                            // Single-line `[- | Lv 34 | +]` stepper + `Act 3` dropdown (zero wrap!).
                            let tight_rail = rail_w <= 210.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = if tight_rail { 4.0 } else { 6.0 };
                                let cur_lv = resolved.level;
                                let cur_stage = resolved.stage;

                                let stepper_resp = Frame::new()
                                    .fill(BG_INPUT)
                                    .stroke(Stroke::new(1.0, BORDER_STRONG))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(if tight_rail { 1 } else { 2 }, 1))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.x = 1.0;
                                        ui.horizontal(|ui| {
                                            if mini_step_btn(ui, "−", tight_rail).clicked()
                                                && cur_lv > 1
                                            {
                                                set_offline_override = Some((cur_lv - 1, cur_stage));
                                            }
                                            let lv_txt = if tight_rail {
                                                format!("Lv{cur_lv}")
                                            } else {
                                                format!(" Lv {cur_lv} ")
                                            };
                                            ui.label(
                                                RichText::new(lv_txt)
                                                    .font(monob(if tight_rail { 12.0 } else { 13.0 }))
                                                    .color(INK),
                                            );
                                            if mini_step_btn(ui, "+", tight_rail).clicked()
                                                && cur_lv < 100
                                            {
                                                set_offline_override = Some((cur_lv + 1, cur_stage));
                                            }
                                        });
                                    })
                                    .response;

                                let gap_x = if tight_rail { 4.0 } else { 6.0 };
                                let used_w = stepper_resp.rect.width() + gap_x;
                                let stage_combo_w = (content_w - used_w - 2.0).max(56.0);
                                egui::ComboBox::from_id_salt("v05_rail_act_stage_combo")
                                    .selected_text(
                                        RichText::new(short_stage_label(cur_stage))
                                            .font(semi(if tight_rail { 12.0 } else { 13.0 }))
                                            .color(INK),
                                    )
                                    .width(stage_combo_w)
                                    .show_ui(ui, |ui| {
                                        for stage in [
                                            ResistancePenaltyStage::Act(1),
                                            ResistancePenaltyStage::Act(2),
                                            ResistancePenaltyStage::Act(3),
                                            ResistancePenaltyStage::Act(4),
                                            ResistancePenaltyStage::Act(5),
                                            ResistancePenaltyStage::Act(6),
                                            ResistancePenaltyStage::Mapping,
                                        ] {
                                            if ui
                                                .selectable_label(
                                                    stage == cur_stage,
                                                    RichText::new(short_stage_label(stage))
                                                        .font(semi(13.0)),
                                                )
                                                .clicked()
                                                && stage != cur_stage
                                            {
                                                set_offline_override = Some((cur_lv, stage));
                                            }
                                        }
                                    });
                            });

                            // Story 16: Preserved clickable "Resume Live (Lv X)" button.
                            if let Some(live_lv) = live_resume_lvl {
                                let resume_btn = egui::Button::new(
                                    RichText::new(format!("↻ Resume Live (Lv {live_lv})"))
                                        .font(semi(12.0))
                                        .color(BRONZE),
                                )
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(1.0, BORDER_STRONG))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(vec2(content_w, if short_h { 24.0 } else { 28.0 }));
                                if ui
                                    .add(resume_btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(
                                        "Resume live Client.txt auto-advance for your character's level",
                                    )
                                    .clicked()
                                {
                                    resume_live_req = true;
                                }
                            }
                        });

                    paint_rail_divider(ui, inner_w);

                    // Section 2: NET RESISTS (2x2 neutral cells with 3px element-colored left bars).
                    if let Some(t) = &tally {
                        let pen = t.elemental_penalty;
                        Frame::new()
                            .fill(BG_TOPBAR)
                            .inner_margin(Margin::symmetric(pad_x, sec_pad_y))
                            .show(ui, |ui| {
                                ui.set_width(content_w);
                                ui.set_max_width(content_w);
                                ui.spacing_mut().item_spacing.y = if short_h { 4.0 } else { 6.0 };

                                ui.horizontal(|ui| {
                                    theme::section_accent_title(ui, "NET RESISTS", 12.0);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("Penalty: {pen}%"))
                                                    .font(mono(12.0))
                                                    .color(INK_MUTED),
                                            );
                                        },
                                    );
                                });

                                let cell_w = ((content_w - 6.0) * 0.5).floor().max(72.0);
                                let resist_pad_y = if short_h { 3i8 } else { 5i8 };
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    render_resist_cell(
                                        ui,
                                        cell_w,
                                        "Fire",
                                        t.fire_res,
                                        RES_FIRE,
                                        true,
                                        resist_pad_y,
                                    );
                                    render_resist_cell(
                                        ui,
                                        cell_w,
                                        "Cold",
                                        t.cold_res,
                                        RES_COLD,
                                        true,
                                        resist_pad_y,
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    render_resist_cell(
                                        ui,
                                        cell_w,
                                        "Light",
                                        t.lightning_res,
                                        RES_LIGHT,
                                        true,
                                        resist_pad_y,
                                    );
                                    render_resist_cell(
                                        ui,
                                        cell_w,
                                        "Chaos",
                                        t.chaos_res,
                                        RES_CHAOS,
                                        false,
                                        resist_pad_y,
                                    );
                                });
                            });

                        paint_rail_divider(ui, inner_w);

                        // Section 3: ATTRIBUTES (`STR/DEX/INT` 6px bars + unpicked `+5` pill).
                        Frame::new()
                            .fill(BG_TOPBAR)
                            .inner_margin(Margin::symmetric(pad_x, sec_pad_y))
                            .show(ui, |ui| {
                                ui.set_width(content_w);
                                ui.set_max_width(content_w);
                                ui.spacing_mut().item_spacing.y = if short_h {
                                    4.0
                                } else if compact {
                                    5.0
                                } else {
                                    7.0
                                };

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    theme::section_accent_title(ui, "ATTRIBUTES", 12.0);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let off_col =
                                                if has_offset || app.offset_popover_open {
                                                    BRAND
                                                } else {
                                                    INK_MUTED
                                                };
                                            let off_btn = egui::Button::new(
                                                RichText::new(if has_offset {
                                                    "Edit*"
                                                } else {
                                                    "Edit"
                                                })
                                                .font(semi(12.0))
                                                .color(off_col),
                                            )
                                            .fill(if has_offset || app.offset_popover_open {
                                                BRAND_SOFT
                                            } else {
                                                Color32::TRANSPARENT
                                            })
                                            .stroke(Stroke::new(
                                                1.0,
                                                if has_offset || app.offset_popover_open {
                                                    BRAND
                                                } else {
                                                    Color32::TRANSPARENT
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(vec2(32.0, 20.0));
                                            if ui
                                                .add(off_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(
                                                    "Edit additive ± stat/resistance offsets (with 1-click Reset)",
                                                )
                                                .clicked()
                                            {
                                                toggle_offset_req = true;
                                            }
                                            let gear_lbl = if rail_w <= 210.0 {
                                                format!("{}/15 ·", equipped_totals.equipped_count)
                                            } else {
                                                format!(
                                                    "Gear {}/15 ·",
                                                    equipped_totals.equipped_count
                                                )
                                            };
                                            ui.label(
                                                RichText::new(gear_lbl)
                                                    .font(mono(12.0))
                                                    .color(INK_MUTED),
                                            );
                                        },
                                    );
                                });

                                let next_req = lookahead.next.as_ref();
                                let peak_req = lookahead.next_stage_peak.as_ref();
                                let hover_breakdown = format!(
                                    "6-Source Character Stat Tally (Lv {})\n\
                                     Base: S{} D{} I{}\n\
                                     Passives (fixed): S{} D{} I{}\n\
                                     Passives (+5 picks): S{} D{} I{}\n\
                                     Gear: S{} D{} I{}\n\
                                     Bonuses & Quests: S{} D{} I{}\n\
                                     Offsets: S{:+}, D{:+}, I{:+}\n\
                                     Now Floor: S{} D{} I{}{}{}",
                                    resolved.level,
                                    t.base_attrs.0,
                                    t.base_attrs.1,
                                    t.base_attrs.2,
                                    t.passive_fixed_attrs.0,
                                    t.passive_fixed_attrs.1,
                                    t.passive_fixed_attrs.2,
                                    t.passive_picked_attrs.0,
                                    t.passive_picked_attrs.1,
                                    t.passive_picked_attrs.2,
                                    t.gear_attrs.0,
                                    t.gear_attrs.1,
                                    t.gear_attrs.2,
                                    t.bonus_attrs.0,
                                    t.bonus_attrs.1,
                                    t.bonus_attrs.2,
                                    t.manual_offset.str_offset,
                                    t.manual_offset.dex_offset,
                                    t.manual_offset.int_offset,
                                    now_floor.str_req,
                                    now_floor.dex_req,
                                    now_floor.int_req,
                                    next_req
                                        .map(|n| format!(
                                            "\nNext Stage Entry: S{} D{} I{}",
                                            n.str_req, n.dex_req, n.int_req
                                        ))
                                        .unwrap_or_default(),
                                    peak_req
                                        .map(|p| format!(
                                            "\nNext Stage Peak: S{} D{} I{}",
                                            p.str_req, p.dex_req, p.int_req
                                        ))
                                        .unwrap_or_default(),
                                );

                                render_attr_floor_bar(
                                    ui,
                                    content_w,
                                    "STR",
                                    t.strength,
                                    now_floor.str_req,
                                    next_req.map(|n| n.str_req),
                                    ATTR_STR,
                                    &hover_breakdown,
                                );
                                render_attr_floor_bar(
                                    ui,
                                    content_w,
                                    "DEX",
                                    t.dexterity,
                                    now_floor.dex_req,
                                    next_req.map(|n| n.dex_req),
                                    ATTR_DEX,
                                    &hover_breakdown,
                                );
                                render_attr_floor_bar(
                                    ui,
                                    content_w,
                                    "INT",
                                    t.intelligence,
                                    now_floor.int_req,
                                    next_req.map(|n| n.int_req),
                                    ATTR_INT,
                                    &hover_breakdown,
                                );

                                if t.unpicked_attribute_nodes > 0 {
                                    ui.add_space(2.0);
                                    let pill_btn = egui::Button::new(
                                        RichText::new(format!(
                                            "? {} unpicked +5  ›",
                                            t.unpicked_attribute_nodes
                                        ))
                                        .font(semi(12.0))
                                        .color(GOLD_TXT),
                                    )
                                    .fill(GOLD_SOFT)
                                    .stroke(Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(0xF0, 0xC4, 0x51, 118),
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(vec2(content_w, if short_h { 24.0 } else { 28.0 }));
                                    if ui
                                        .add(pill_btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(
                                            "Jump to Tab 2 Passive Tree centered on the first unpicked +5 Attribute node",
                                        )
                                        .clicked()
                                    {
                                        jump_unpicked_req = true;
                                    }
                                }
                            });

                        paint_rail_divider(ui, inner_w);
                    }
                })
                .response;

            // -----------------------------------------------------------------
            // MIDDLE BLOCK: SCROLLABLE PROGRESSION STAGES (`6 acts + Maps`)
            // -----------------------------------------------------------------
            let top_h = top_resp.rect.height();
            let bottom_block_h = if short_h { 46.0 } else { 54.0 };
            let middle_h = (inner_h - top_h - bottom_block_h - 1.0).max(76.0);
            let mid_pad_y = if short_h { 5i8 } else { 8i8 };

            Frame::new()
                .fill(BG_TOPBAR)
                .inner_margin(Margin::symmetric(pad_x, mid_pad_y))
                .show(ui, |ui| {
                    let mid_inner_h = (middle_h - (mid_pad_y as f32) * 2.0).max(60.0);
                    ui.set_min_size(vec2(content_w, mid_inner_h));
                    ui.set_max_size(vec2(content_w, mid_inner_h));

                    let groups = group_stages_by_act(&active_build.brackets);
                    let act_count = groups.iter().filter(|g| g.label.starts_with("Act")).count();
                    let has_maps = groups.iter().any(|g| g.label == "Maps");
                    let stage_meta = if has_maps && act_count > 0 {
                        format!("{act_count}A + Maps")
                    } else {
                        format!("{} stages", active_build.brackets.len())
                    };

                    ui.horizontal(|ui| {
                        theme::section_accent_title(ui, "PROGRESSION STAGES", 12.0);
                        if !compact {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(stage_meta)
                                            .font(mono(12.0))
                                            .color(INK_MUTED),
                                    );
                                },
                            );
                        }
                    });
                    ui.add_space(if short_h { 4.0 } else { 6.0 });

                    let scroll_h = (mid_inner_h - if short_h { 20.0 } else { 24.0 }).max(40.0);
                    ScrollArea::vertical()
                        .id_salt("v05_left_rail_acts_scroll")
                        .max_width(content_w)
                        .max_height(scroll_h)
                        .auto_shrink([true, false])
                        .show(ui, |ui| {
                            let row_w = (content_w - 10.0).max(120.0);
                            ui.set_width(row_w);
                            ui.set_max_width(row_w);
                            ui.spacing_mut().item_spacing.y = if short_h { 2.0 } else { 3.0 };

                            for group in groups {
                                let group_active =
                                    group.stage_indices.contains(&app.selected_bracket_idx);
                                let group_is_live = live_stage_idx
                                    .is_some_and(|li| group.stage_indices.contains(&li));
                                let first_idx = group.stage_indices[0];
                                let last_idx = *group.stage_indices.last().unwrap_or(&first_idx);
                                let lo_lv = active_build.brackets[first_idx].min_level;
                                let hi_lv = active_build.brackets[last_idx].max_level;
                                let has_sub_bursts = group.stage_indices.len() > 1;

                                // Parent Act Row: clean obsidian list row with 3px orange left bar when selected
                                // and preserved distinct LIVE highlight/badge (strictly zero blue/cyan)!
                                let row_bg = if group_active {
                                    BRAND_SOFT
                                } else if group_is_live {
                                    BG_ELEVATED
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let row_rounding = if group_active {
                                    CornerRadius {
                                        nw: 0,
                                        ne: 6,
                                        sw: 0,
                                        se: 6,
                                    }
                                } else {
                                    CornerRadius::same(6)
                                };

                                let mut edit_rect: Option<Rect> = None;
                                let group_frame_resp = Frame::new()
                                    .fill(row_bg)
                                    .stroke(if group_is_live && !group_active {
                                        Stroke::new(
                                            1.0,
                                            Color32::from_rgba_unmultiplied(0x4A, 0xDE, 0x80, 128),
                                        )
                                    } else {
                                        Stroke::NONE
                                    })
                                    .corner_radius(row_rounding)
                                    .inner_margin(Margin::symmetric(
                                        8,
                                        if short_h {
                                            3
                                        } else if compact {
                                            4
                                        } else {
                                            6
                                        },
                                    ))
                                    .show(ui, |ui| {
                                        let rw = (row_w - 16.0).max(100.0);
                                        ui.set_width(rw);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            let arrow = if has_sub_bursts {
                                                if group_active { "▾" } else { "▸" }
                                            } else {
                                                "▸"
                                            };
                                            ui.label(
                                                RichText::new(format!("{arrow} {}", group.label))
                                                    .font(semi(if compact { 12.0 } else { 13.0 }))
                                                    .color(if group_active {
                                                        INK
                                                    } else if group_is_live {
                                                        GREEN_TXT
                                                    } else {
                                                        INK_BODY
                                                    }),
                                            );
                                            if group_is_live {
                                                render_live_stage_badge(ui);
                                            }

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 5.0;
                                                    if group_active && !has_sub_bursts {
                                                        let er = mini_edit_btn(ui);
                                                        edit_rect = Some(er.rect);
                                                        if er.clicked() {
                                                            open_edit_stage_req =
                                                                Some(app.selected_bracket_idx);
                                                        }
                                                    }
                                                    let lv_range_lbl =
                                                        if rail_w <= 210.0 && group_is_live {
                                                            format!("{lo_lv}-{hi_lv}")
                                                        } else {
                                                            format!("Lv {lo_lv}-{hi_lv}")
                                                        };
                                                    ui.label(
                                                        RichText::new(lv_range_lbl)
                                                            .font(mono(12.0))
                                                            .color(if group_active {
                                                                Color32::from_rgb(0xFF, 0xC2, 0x8C)
                                                            } else if group_is_live {
                                                                GREEN_TXT
                                                            } else {
                                                                INK_MUTED
                                                            }),
                                                    );
                                                },
                                            );
                                        });
                                    })
                                    .response;

                                if group_active {
                                    let bar = Rect::from_min_max(
                                        group_frame_resp.rect.min,
                                        pos2(
                                            group_frame_resp.rect.left() + 3.0,
                                            group_frame_resp.rect.max.y,
                                        ),
                                    );
                                    ui.painter().rect_filled(bar, 0.0, BRAND);
                                }

                                let group_click_rect = match edit_rect {
                                    Some(er) => Rect::from_min_max(
                                        group_frame_resp.rect.min,
                                        pos2(
                                            (er.left() - 2.0).max(group_frame_resp.rect.left()),
                                            group_frame_resp.rect.max.y,
                                        ),
                                    ),
                                    None => group_frame_resp.rect,
                                };
                                let group_click = ui
                                    .interact(
                                        group_click_rect,
                                        ui.scope_id().with(("v05_stage_group_row", first_idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if group_click.hovered() && !group_active {
                                    ui.painter().rect_stroke(
                                        group_frame_resp.rect,
                                        CornerRadius::same(6),
                                        Stroke::new(1.0, BORDER_STRONG),
                                        StrokeKind::Inside,
                                    );
                                }
                                if group_click.clicked() {
                                    select_stage_req = Some(first_idx);
                                }

                                // Indented Skill-Swap Sub-Bursts for active multi-stage Act!
                                if has_sub_bursts && group_active {
                                    for &stage_idx in &group.stage_indices {
                                        let bk = &active_build.brackets[stage_idx];
                                        let is_sel = stage_idx == app.selected_bracket_idx;
                                        let is_live_sub = live_stage_idx == Some(stage_idx);
                                        let primary = primary_skill_of_stage(bk)
                                            .unwrap_or("Stage")
                                            .to_string();
                                        let lv_span = if bk.min_level == bk.max_level {
                                            format!("Lv {}", bk.min_level)
                                        } else {
                                            format!("Lv {}-{}", bk.min_level, bk.max_level)
                                        };

                                        ui.horizontal(|ui| {
                                            ui.add_space(10.0);
                                            let sub_w = (row_w - 12.0).max(100.0);
                                            let mut sub_edit_rect: Option<Rect> = None;
                                            let sub_frame_resp = Frame::new()
                                                .fill(if is_sel {
                                                    BRAND_SOFT
                                                } else if is_live_sub {
                                                    BG_ELEVATED
                                                } else {
                                                    BG_PLATE_ALT
                                                })
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    if is_sel {
                                                        BRAND
                                                    } else if is_live_sub {
                                                        GREEN
                                                    } else {
                                                        BORDER_SUBTLE
                                                    },
                                                ))
                                                .corner_radius(CornerRadius::same(5))
                                                .inner_margin(Margin::symmetric(
                                                    6,
                                                    if short_h { 2 } else { 4 },
                                                ))
                                                .show(ui, |ui| {
                                                    let sw = (sub_w - 14.0).max(90.0);
                                                    ui.set_width(sw);
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        let sub_txt = format!(
                                                            "{lv_span} · {}",
                                                            truncate_str(
                                                                &primary,
                                                                if is_live_sub { 8 } else { 11 }
                                                            )
                                                        );
                                                        ui.label(
                                                            RichText::new(sub_txt)
                                                                .font(semi(12.0))
                                                                .color(if is_sel {
                                                                    INK
                                                                } else if is_live_sub {
                                                                    GREEN_TXT
                                                                } else {
                                                                    INK_MUTED
                                                                }),
                                                        );
                                                        if is_live_sub {
                                                            render_live_stage_badge(ui);
                                                        }

                                                        if is_sel {
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    let er = mini_edit_btn(ui);
                                                                    sub_edit_rect = Some(er.rect);
                                                                    if er.clicked() {
                                                                        open_edit_stage_req =
                                                                            Some(stage_idx);
                                                                    }
                                                                },
                                                            );
                                                        }
                                                    });
                                                })
                                                .response;

                                            let sub_click_rect = match sub_edit_rect {
                                                Some(er) => Rect::from_min_max(
                                                    sub_frame_resp.rect.min,
                                                    pos2(
                                                        (er.left() - 2.0)
                                                            .max(sub_frame_resp.rect.left()),
                                                        sub_frame_resp.rect.max.y,
                                                    ),
                                                ),
                                                None => sub_frame_resp.rect,
                                            };
                                            let sub_click = ui
                                                .interact(
                                                    sub_click_rect,
                                                    ui.scope_id()
                                                        .with(("v05_stage_sub_row", stage_idx)),
                                                    Sense::click(),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(format!("{lv_span} ({primary})"));
                                            if sub_click.clicked() {
                                                select_stage_req = Some(stage_idx);
                                            }
                                        });
                                    }
                                }
                            }
                        });
                });

            // 1px border above pinned bottom footer.
            let (d2, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter().rect_filled(d2, 0.0, BORDER);

            // -----------------------------------------------------------------
            // BOTTOM BLOCK: PINNED PERMANENT BONUSES QUICK TRIGGER
            // -----------------------------------------------------------------
            Frame::new()
                .fill(BG_TOPBAR)
                .inner_margin(Margin::symmetric(pad_x, if short_h { 6 } else { 9 }))
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    let pill_bg = if app.bonus_drawer_open {
                        BRAND_SOFT
                    } else {
                        BG_ELEVATED
                    };
                    let pill_border = if app.bonus_drawer_open {
                        BRAND
                    } else {
                        BORDER_STRONG
                    };
                    let label = if rail_w <= 210.0 {
                        format!(
                            "★ Bonuses {done_bonuses}/{total_bonuses} · Q {picked_quests}/{total_quests} ›"
                        )
                    } else {
                        format!(
                            "★ Bonuses {done_bonuses}/{total_bonuses} · Q {picked_quests}/{total_quests}   ›"
                        )
                    };
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .font(semi(if rail_w <= 210.0 { 12.0 } else { 12.5 }))
                            .color(Color32::from_rgb(0xF3, 0xC2, 0x7A)),
                    )
                    .fill(pill_bg)
                    .stroke(Stroke::new(1.0, pill_border))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(content_w, if short_h { 32.0 } else { 36.0 }));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(
                            "Open Permanent Bonuses (N/16) & Act 3/4 Campaign Quest Choices drawer",
                        )
                        .clicked()
                    {
                        toggle_bonuses_req = true;
                    }
                });
        });

    // Clean 1px right border separating the rail from the main canvas.
    let rr = outer.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(rr.right() - 1.0, rr.top()),
            pos2(rr.right(), rr.bottom()),
        ),
        0.0,
        BORDER,
    );

    if collapse_req {
        app.left_rail_collapsed = true;
    }
    if let Some((lv, stage)) = set_offline_override {
        let bid = active_build.id.clone();
        app.dispatch_session_event(SessionEvent::SetOfflineManualOverride {
            build_id: bid,
            level: lv,
            stage,
        });
    }
    if resume_live_req {
        app.resume_live_stage();
    }
    if let Some(idx) = select_stage_req {
        app.select_stage_manual(idx);
    }
    if let Some(idx) = open_edit_stage_req {
        app.open_edit_stage_drawer(idx);
    }
    if jump_unpicked_req {
        app.jump_to_first_unpicked_attribute_node();
    }
    if toggle_offset_req {
        app.offset_popover_open = !app.offset_popover_open;
    }
    if toggle_bonuses_req {
        app.bonus_drawer_open = !app.bonus_drawer_open;
        if app.bonus_drawer_open {
            app.guide_drawer_open = false;
            app.close_settings_popover();
        }
    }
}

fn paint_rail_divider(ui: &mut Ui, width: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, BORDER_SUBTLE);
}

fn render_collapsed_icon_rail(app: &mut CompanionApp, ui: &mut Ui, rail_w: f32, rail_h: f32) {
    let mut expand_req = false;
    let mut toggle_bonuses_req = false;
    let done_bonuses = app.session.active_build_claimed_bonus_count();
    let lv = app
        .session
        .active_build()
        .map(|b| {
            let bk = b.brackets.get(app.selected_bracket_idx);
            app.session.effective_level_and_stage(&b.id, bk).level
        })
        .unwrap_or(1);

    let resp = Frame::new()
        .fill(BG_TOPBAR)
        .inner_margin(Margin::symmetric(4, 8))
        .show(ui, |ui| {
            let inner_w = (rail_w - 9.0).max(24.0);
            let inner_h = (rail_h - 16.0).max(160.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let exp_btn = egui::Button::new(RichText::new("»").font(semi(14.0)).color(BRAND))
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(1.0, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(5))
                    .min_size(vec2(26.0, 26.0));
                if ui
                    .add(exp_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Expand Left Command Rail")
                    .clicked()
                {
                    expand_req = true;
                }

                ui.label(
                    RichText::new(format!("L{lv}"))
                        .font(monob(12.0))
                        .color(BRONZE),
                );

                let bonus_btn =
                    egui::Button::new(RichText::new("★").font(semi(13.0)).color(GOLD_TXT))
                        .fill(GOLD_SOFT)
                        .stroke(Stroke::new(1.0, GOLD))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(vec2(26.0, 26.0));
                if ui
                    .add(bonus_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("Permanent Bonuses ({done_bonuses}/16)"))
                    .clicked()
                {
                    toggle_bonuses_req = true;
                }
            });
        })
        .response;
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(resp.rect.right() - 1.0, resp.rect.top()),
            pos2(resp.rect.right(), resp.rect.bottom()),
        ),
        0.0,
        BORDER,
    );

    if expand_req {
        app.left_rail_collapsed = false;
    }
    if toggle_bonuses_req {
        app.bonus_drawer_open = !app.bonus_drawer_open;
        if app.bonus_drawer_open {
            app.guide_drawer_open = false;
            app.close_settings_popover();
        }
    }
}

struct ActGroup {
    label: String,
    stage_indices: Vec<usize>,
}

fn group_stages_by_act(brackets: &[LevelBracket]) -> Vec<ActGroup> {
    let mut groups: Vec<ActGroup> = Vec::new();
    for (idx, bk) in brackets.iter().enumerate() {
        let lower = bk.act_hint.to_ascii_lowercase();
        let label = if bk.min_level >= 66 || lower.contains("map") || lower.contains("endgame") {
            "Maps".to_string()
        } else {
            format!("Act {}", infer_act_from_bracket(bk))
        };
        if let Some(last) = groups.last_mut()
            && last.label == label
        {
            last.stage_indices.push(idx);
        } else {
            groups.push(ActGroup {
                label,
                stage_indices: vec![idx],
            });
        }
    }
    groups
}

/// Renders a neutral `#0F0F0F` Net Resist cell with a `3px` element-colored left
/// accent bar and semantic value color (`#F87171` negative, `#DCDCDC` zero/uncapped,
/// `#4ADE80` capped).
#[allow(clippy::too_many_arguments)]
fn render_resist_cell(
    ui: &mut Ui,
    width: f32,
    label: &str,
    value: i32,
    accent: Color32,
    check_cap: bool,
    pad_y: i8,
) {
    let val_col = if check_cap && value >= 75 {
        GREEN
    } else if value < 0 {
        RED
    } else {
        INK_BODY
    };
    let tight = width < 94.0;
    let margin_l = if tight { 7i8 } else { 9i8 };
    let margin_r = if tight { 5i8 } else { 7i8 };
    let resp = Frame::new()
        .fill(BG_INPUT)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin {
            left: margin_l,
            right: margin_r,
            top: pad_y,
            bottom: pad_y,
        })
        .show(ui, |ui| {
            let iw = (width - (margin_l as f32 + margin_r as f32 + 2.0)).max(52.0);
            ui.set_width(iw);
            ui.set_max_width(iw);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = if tight { 2.0 } else { 4.0 };
                ui.label(
                    RichText::new(label)
                        .font(semi(if tight { 12.0 } else { 12.5 }))
                        .color(accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{value}%"))
                            .font(monob(if tight { 12.0 } else { 13.0 }))
                            .color(val_col),
                    );
                });
            });
        })
        .response;

    // 3px element-colored left accent stripe.
    let bar = Rect::from_min_max(
        pos2(resp.rect.left() + 0.5, resp.rect.top() + 2.0),
        pos2(resp.rect.left() + 3.5, resp.rect.bottom() - 2.0),
    );
    ui.painter().rect_filled(bar, CornerRadius::same(2), accent);
}

#[allow(clippy::too_many_arguments)]
fn render_attr_floor_bar(
    ui: &mut Ui,
    width: f32,
    label: &str,
    current: i32,
    now_req: u16,
    next_req: Option<u16>,
    bar_color: Color32,
    tooltip: &str,
) {
    let now_i = now_req as i32;
    let deficit = (now_i - current).max(0);
    let next_hint = next_req
        .filter(|&n| n > now_req)
        .map(|n| format!(" → {n}"))
        .unwrap_or_default();

    let resp = ui
        .vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(RichText::new(label).font(monob(12.5)).color(bar_color));
                ui.label(
                    RichText::new(format!("{current} / {now_req}{next_hint}"))
                        .font(monob(12.5))
                        .color(if deficit > 0 { INK } else { INK_BODY }),
                );
                if deficit > 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(0xF2, 0x6B, 0x6B, 42))
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("-{deficit}"))
                                        .font(monob(12.0))
                                        .color(Color32::from_rgb(0xFC, 0xA5, 0xA5)),
                                );
                            });
                    });
                }
            });

            // 6px progress bar track (`#1C1C1C` with `#2A2A2A` border).
            let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                rect,
                CornerRadius::same(3),
                Color32::from_rgb(0x1C, 0x1C, 0x1C),
            );
            let frac = if now_req == 0 {
                1.0
            } else {
                (current.max(0) as f32 / now_req as f32).clamp(0.0, 1.0)
            };
            if frac > 0.0 {
                let fill_rect =
                    Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height()));
                painter.rect_filled(fill_rect, CornerRadius::same(3), bar_color);
            }
            painter.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2A, 0x2A)),
                StrokeKind::Inside,
            );
        })
        .response;
    resp.on_hover_text(tooltip);
}

fn mini_step_btn(ui: &mut Ui, text: &str, tight: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(text).font(semi(13.0)).color(INK_BODY))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(4))
        .min_size(vec2(if tight { 16.0 } else { 22.0 }, 22.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn mini_edit_btn(ui: &mut Ui) -> egui::Response {
    let btn = egui::Button::new(RichText::new("Edit").font(semi(12.0)).color(INK))
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(CornerRadius::same(4))
        .min_size(vec2(34.0, 20.0));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Edit this Progression Stage")
}

fn short_stage_label(stage: ResistancePenaltyStage) -> &'static str {
    match stage {
        ResistancePenaltyStage::Act(1) => "Act 1",
        ResistancePenaltyStage::Act(2) => "Act 2",
        ResistancePenaltyStage::Act(3) => "Act 3",
        ResistancePenaltyStage::Act(4) => "Act 4",
        ResistancePenaltyStage::Act(5) => "Act 5",
        ResistancePenaltyStage::Act(6) => "Act 6",
        ResistancePenaltyStage::Act(_) => "Act 1",
        ResistancePenaltyStage::Mapping => "Maps",
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[allow(dead_code)]
fn _unused_helpers() {
    let _ = (Align2::CENTER_CENTER, BG_SURFACE, pos2(0.0, 0.0));
}

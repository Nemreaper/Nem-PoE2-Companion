//! Persistent Left Command Rail (`v0.5.0` Click 2 Global Shell) rendered
//! continuously across Tabs 1, 2, and 3:
//! - Top Block: Character Summary (Offline Manual Level & Act/Maps selector,
//!   Story 16 `"Resume Live (Lv X)"` chip, 2×2 Net Resists + explicit
//!   `ResistancePenaltyStage` penalty label, Equipped/Life summary + additive
//!   `± Offset` popover trigger, color-coded `STR / DEX / INT` live bars vs Now
//!   and Next Gem Attribute Floor with `-N` deficits & hover breakdown, and
//!   clickable `N unpicked +5` pill)
//! - Middle Block: Vertically scrollable `Act 1–6` + `Maps` progression accordion
//!   expanding active-Act skill-swap sub-bursts with inline `Edit` trigger
//! - Bottom Block: Pinned Permanent Bonuses (`N/16`) quick trigger

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, pos2, vec2,
};
use nem_poe2_core::{
    BONUS_CATALOG, CAMPAIGN_QUEST_CHOICES, LevelBracket, ResistancePenaltyStage, SessionEvent,
    aggregate_equipped_totals_for_weapon_set, evaluate_stage_gem_lookahead, infer_act_from_bracket,
    load_embedded_tree, primary_skill_of_stage,
};

use crate::app::CompanionApp;
use crate::theme::{
    BG_BASE, BG_ELEVATED, BG_OBSIDIAN, BG_PLATE_HI, BG_TOPBAR, BG_WELL, BLUE, BORDER_HI,
    BORDER_V04, BRAND, CYAN_V04, GOLD_TXT, GOLD_V04, GREEN_TXT, GREEN_V04, INK, INK_DIM, INK_MUTED,
    RED,
};

pub const LEFT_RAIL_WIDTH_WIDE: f32 = 220.0;
pub const LEFT_RAIL_WIDTH_COMPACT: f32 = 204.0;
pub const LEFT_RAIL_WIDTH_COLLAPSED: f32 = 36.0;

const RES_FIRE: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
const RES_COLD: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA);
const RES_LIGHT: Color32 = Color32::from_rgb(0xFA, 0xCC, 0x15);
const RES_CHAOS: Color32 = Color32::from_rgb(0xC0, 0x84, 0xFC);

const ATTR_STR_COL: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
const ATTR_DEX_COL: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
const ATTR_INT_COL: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA);

/// Computes the locked responsive Left Command Rail width for `usable_width`.
/// - `220px` at `>= 1120px` (`1280x820`)
/// - `204px` at `< 1120px` (`960x600`)
/// - `36px` when collapsed to icon rail
pub fn compute_left_rail_width(usable_width: f32, collapsed: bool) -> f32 {
    if collapsed {
        LEFT_RAIL_WIDTH_COLLAPSED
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
            .fill(BG_BASE)
            .stroke(Stroke::new(1.0, BORDER_V04))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_size(vec2((rail_w - 22.0).max(80.0), (rail_h - 22.0).max(80.0)));
                ui.set_max_size(vec2((rail_w - 22.0).max(80.0), (rail_h - 22.0).max(80.0)));
                ui.label(
                    RichText::new("No build active")
                        .strong()
                        .size(12.0)
                        .color(INK_MUTED),
                );
                ui.label(
                    RichText::new("Use + Import or ⋯ -> Restore Starters.")
                        .size(11.0)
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

    Frame::new()
        .fill(BG_BASE)
        .stroke(Stroke::new(1.0, BORDER_V04))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let inner_w = (rail_w - 2.0).max(160.0);
            let inner_h = (rail_h - 2.0).max(200.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.spacing_mut().item_spacing.y = 0.0;

            let pad_x = 8.0;
            let content_w = (inner_w - pad_x * 2.0).max(140.0);

            // -----------------------------------------------------------------
            // TOP BLOCK: CHARACTER SUMMARY CARD
            // -----------------------------------------------------------------
            let top_resp = Frame::new()
                .fill(BG_TOPBAR)
                .inner_margin(Margin::symmetric(pad_x as i8, 7))
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    ui.set_max_width(content_w);
                    ui.spacing_mut().item_spacing.y = 5.0;

                    // Header: live/offline dot + class/char + collapse button.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let is_live = app.workers.is_tailer_running()
                            && resolved.source == nem_poe2_core::LevelPrecedenceSource::Live;
                        let dot_col = if is_live { GREEN_V04 } else { GOLD_V04 };
                        let (dot_r, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.0, dot_col);

                        let title = active_build
                            .character_name
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .or(active_build.ascendancy.as_deref())
                            .or_else(|| {
                                active_build.accepted_class_names.first().map(String::as_str)
                            })
                            .unwrap_or("Exile");
                        ui.label(
                            RichText::new(truncate_str(title, 17))
                                .strong()
                                .size(11.5)
                                .color(INK),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let col_btn = egui::Button::new(
                                RichText::new("«").strong().size(11.0).color(INK_MUTED),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, BORDER_V04))
                            .corner_radius(CornerRadius::same(4))
                            .min_size(vec2(20.0, 18.0));
                            if ui
                                .add(col_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Collapse Left Command Rail")
                                .clicked()
                            {
                                collapse_req = true;
                            }
                        });
                    });

                    // Offline Manual Level & Act/Mapping Selector.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let cur_lv = resolved.level;
                        let cur_stage = resolved.stage;

                        if mini_step_btn(ui, "-").clicked() && cur_lv > 1 {
                            set_offline_override = Some((cur_lv - 1, cur_stage));
                        }
                        Frame::new()
                            .fill(BG_WELL)
                            .stroke(Stroke::new(1.0, BORDER_V04))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(4, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Lv {cur_lv}"))
                                        .monospace()
                                        .strong()
                                        .size(10.0)
                                        .color(INK),
                                );
                            });
                        if mini_step_btn(ui, "+").clicked() && cur_lv < 100 {
                            set_offline_override = Some((cur_lv + 1, cur_stage));
                        }

                        let stage_combo_w = (content_w - 114.0).max(56.0);
                        egui::ComboBox::from_id_salt("v05_rail_act_stage_combo")
                            .selected_text(
                                RichText::new(short_stage_label(cur_stage))
                                    .size(10.0)
                                    .color(CYAN_V04),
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
                                            short_stage_label(stage),
                                        )
                                        .clicked()
                                        && stage != cur_stage
                                    {
                                        set_offline_override = Some((cur_lv, stage));
                                    }
                                }
                            });
                    });

                    // Story 16: Clickable "Resume Live (Lv X)" chip when manual stage override active.
                    if let Some(live_lv) = live_resume_lvl {
                        let resume_btn = egui::Button::new(
                            RichText::new(format!("↻ Resume Live (Lv {live_lv})"))
                                .strong()
                                .size(10.5)
                                .color(Color32::from_rgb(0x7D, 0xE6, 0xFC)),
                        )
                        .fill(Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 32))
                        .stroke(Stroke::new(1.0, CYAN_V04))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(vec2(content_w, 20.0));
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

                    // 2x2 Net Resists Grid + Explicit Resistance Penalty Label.
                    if let Some(t) = &tally {
                        let pen = t.elemental_penalty;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("NET RESISTS")
                                    .strong()
                                    .size(9.5)
                                    .color(INK_DIM),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("Penalty: {pen}%"))
                                            .monospace()
                                            .size(9.5)
                                            .color(if pen == 0 { INK_DIM } else { GOLD_TXT }),
                                    );
                                },
                            );
                        });

                        let cell_w = ((content_w - 4.0) * 0.5).floor().max(64.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            render_resist_cell(ui, cell_w, "Fire", t.fire_res, RES_FIRE, true);
                            render_resist_cell(ui, cell_w, "Cold", t.cold_res, RES_COLD, true);
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            render_resist_cell(
                                ui,
                                cell_w,
                                "Light",
                                t.lightning_res,
                                RES_LIGHT,
                                true,
                            );
                            render_resist_cell(ui, cell_w, "Chaos", t.chaos_res, RES_CHAOS, false);
                        });

                        // Compact Equipped Summary + ± Offset Popover Trigger.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let eq_count = equipped_totals.equipped_count;
                            let life_txt = if equipped_totals.max_life > 0 {
                                format!("Eq {eq_count}/15 · +{} Life", equipped_totals.max_life)
                            } else {
                                format!("Eq {eq_count}/15")
                            };
                            ui.label(RichText::new(life_txt).size(10.0).color(INK_MUTED));

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let off_col = if has_offset || app.offset_popover_open {
                                        BRAND
                                    } else {
                                        INK_MUTED
                                    };
                                    let off_bg = if has_offset || app.offset_popover_open {
                                        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 32)
                                    } else {
                                        BG_WELL
                                    };
                                    let off_btn = egui::Button::new(
                                        RichText::new(if has_offset {
                                            "± Offset*"
                                        } else {
                                            "± Offset"
                                        })
                                        .strong()
                                        .size(10.0)
                                        .color(off_col),
                                    )
                                    .fill(off_bg)
                                    .stroke(Stroke::new(
                                        1.0,
                                        if has_offset || app.offset_popover_open {
                                            BRAND
                                        } else {
                                            BORDER_V04
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(4))
                                    .min_size(vec2(52.0, 18.0));
                                    if ui
                                        .add(off_btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(
                                            "Edit additive stat/resistance offsets (with 1-click Reset)",
                                        )
                                        .clicked()
                                    {
                                        toggle_offset_req = true;
                                    }
                                },
                            );
                        });

                        // Color-coded STR / DEX / INT Live Progress Bars vs Now & Next Gem Floor.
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
                            ATTR_STR_COL,
                            &hover_breakdown,
                        );
                        render_attr_floor_bar(
                            ui,
                            content_w,
                            "DEX",
                            t.dexterity,
                            now_floor.dex_req,
                            next_req.map(|n| n.dex_req),
                            ATTR_DEX_COL,
                            &hover_breakdown,
                        );
                        render_attr_floor_bar(
                            ui,
                            content_w,
                            "INT",
                            t.intelligence,
                            now_floor.int_req,
                            next_req.map(|n| n.int_req),
                            ATTR_INT_COL,
                            &hover_breakdown,
                        );

                        // Clickable "N unpicked +5" pill -> jump straight to Tab 2 first unpicked node.
                        if t.unpicked_attribute_nodes > 0 {
                            let pill_btn = egui::Button::new(
                                RichText::new(format!(
                                    "?  {} unpicked +5  ->",
                                    t.unpicked_attribute_nodes
                                ))
                                .strong()
                                .size(10.5)
                                .color(GOLD_TXT),
                            )
                            .fill(Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 28))
                            .stroke(Stroke::new(1.0, GOLD_V04))
                            .corner_radius(CornerRadius::same(4))
                            .min_size(vec2(content_w, 20.0));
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
                    }
                });

            // Divider below top block.
            let top_h = top_resp.response.rect.height();
            let (d1, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter()
                .line_segment([d1.left_center(), d1.right_center()], Stroke::new(1.0, BORDER_V04));

            // -----------------------------------------------------------------
            // MIDDLE BLOCK: SCROLLABLE ACT 1-6 + MAPS PROGRESSION ACCORDION
            // -----------------------------------------------------------------
            let bottom_block_h = 44.0;
            let middle_h = (inner_h - top_h - bottom_block_h - 2.0).max(72.0);
            Frame::new()
                .fill(BG_BASE)
                .inner_margin(Margin::symmetric(pad_x as i8, 6))
                .show(ui, |ui| {
                    let mid_inner_h = (middle_h - 12.0).max(60.0);
                    ui.set_min_size(vec2(content_w, mid_inner_h));
                    ui.set_max_size(vec2(content_w, mid_inner_h));

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("PROGRESSION STAGES")
                                .strong()
                                .size(9.5)
                                .color(INK_DIM),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} stages", active_build.brackets.len()))
                                    .monospace()
                                    .size(9.5)
                                    .color(INK_DIM),
                            );
                        });
                    });
                    ui.add_space(3.0);

                    let scroll_h = (mid_inner_h - 18.0).max(40.0);
                    ScrollArea::vertical()
                        .id_salt("v05_left_rail_acts_scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let row_w = (content_w - 12.0).max(116.0);
                            ui.set_width(row_w);
                            ui.set_max_width(row_w);
                            ui.spacing_mut().item_spacing.y = 3.0;

                            let groups = group_stages_by_act(&active_build.brackets);
                            for group in groups {
                                let group_active =
                                    group.stage_indices.contains(&app.selected_bracket_idx);
                                let first_idx = group.stage_indices[0];
                                let last_idx = *group.stage_indices.last().unwrap_or(&first_idx);
                                let lo_lv = active_build.brackets[first_idx].min_level;
                                let hi_lv = active_build.brackets[last_idx].max_level;
                                let has_sub_bursts = group.stage_indices.len() > 1;

                                // Parent Act Row.
                                let row_bg = if group_active && !has_sub_bursts {
                                    Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 34)
                                } else if group_active {
                                    BG_ELEVATED
                                } else {
                                    BG_WELL
                                };
                                let row_border = if group_active { BRAND } else { BORDER_V04 };

                                Frame::new()
                                    .fill(row_bg)
                                    .stroke(Stroke::new(1.0, row_border))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(7, 4))
                                    .show(ui, |ui| {
                                        let rw = (row_w - 16.0).max(100.0);
                                        ui.set_width(rw);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let arrow = if has_sub_bursts {
                                                if group_active { "▾" } else { "▸" }
                                            } else {
                                                "•"
                                            };
                                            let lbl_resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{arrow} {}",
                                                            group.label
                                                        ))
                                                        .strong()
                                                        .size(11.0)
                                                        .color(if group_active {
                                                            INK
                                                        } else {
                                                            INK_MUTED
                                                        }),
                                                    )
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if lbl_resp.clicked() {
                                                select_stage_req = Some(first_idx);
                                            }

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    if group_active
                                                        && !has_sub_bursts
                                                        && mini_edit_btn(ui).clicked()
                                                    {
                                                        open_edit_stage_req =
                                                            Some(app.selected_bracket_idx);
                                                    }
                                                    let lv_resp = ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(format!(
                                                                    "Lv {lo_lv}-{hi_lv}"
                                                                ))
                                                                .monospace()
                                                                .size(9.5)
                                                                .color(if group_active {
                                                                    GOLD_TXT
                                                                } else {
                                                                    INK_DIM
                                                                }),
                                                            )
                                                            .sense(Sense::click()),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    if lv_resp.clicked() {
                                                        select_stage_req = Some(first_idx);
                                                    }
                                                },
                                            );
                                        });
                                    });

                                // Indented Skill-Swap Sub-Bursts for active multi-stage Act!
                                if has_sub_bursts && group_active {
                                    for &stage_idx in &group.stage_indices {
                                        let bk = &active_build.brackets[stage_idx];
                                        let is_sel = stage_idx == app.selected_bracket_idx;
                                        let primary = primary_skill_of_stage(bk)
                                            .unwrap_or("Stage")
                                            .to_string();
                                        let lv_span = if bk.min_level == bk.max_level {
                                            format!("Lv {}", bk.min_level)
                                        } else {
                                            format!("Lv {}-{}", bk.min_level, bk.max_level)
                                        };

                                        ui.horizontal(|ui| {
                                            ui.add_space(8.0);
                                            let sub_w = (row_w - 10.0).max(100.0);
                                            Frame::new()
                                                .fill(if is_sel {
                                                    Color32::from_rgba_unmultiplied(
                                                        0xFF, 0x6A, 0x00, 38,
                                                    )
                                                } else {
                                                    BG_OBSIDIAN
                                                })
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    if is_sel { BRAND } else { BORDER_V04 },
                                                ))
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(6, 3))
                                                .show(ui, |ui| {
                                                    let sw = (sub_w - 14.0).max(90.0);
                                                    ui.set_width(sw);
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        let sub_txt = format!(
                                                            "{lv_span} · {}",
                                                            truncate_str(&primary, 13)
                                                        );
                                                        let r = ui
                                                            .add(
                                                                egui::Label::new(
                                                                    RichText::new(sub_txt)
                                                                        .size(10.0)
                                                                        .strong()
                                                                        .color(if is_sel {
                                                                            INK
                                                                        } else {
                                                                            INK_MUTED
                                                                        }),
                                                                )
                                                                .sense(Sense::click()),
                                                            )
                                                            .on_hover_cursor(
                                                                egui::CursorIcon::PointingHand,
                                                            )
                                                            .on_hover_text(format!(
                                                                "{lv_span} ({primary})"
                                                            ));
                                                        if r.clicked() {
                                                            select_stage_req = Some(stage_idx);
                                                        }

                                                        if is_sel {
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if mini_edit_btn(ui).clicked() {
                                                                        open_edit_stage_req =
                                                                            Some(stage_idx);
                                                                    }
                                                                },
                                                            );
                                                        }
                                                    });
                                                });
                                        });
                                    }
                                }
                            }
                        });
                });

            // Divider above pinned bottom block.
            let (d2, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter()
                .line_segment([d2.left_center(), d2.right_center()], Stroke::new(1.0, BORDER_V04));

            // -----------------------------------------------------------------
            // BOTTOM BLOCK: PINNED PERMANENT BONUSES QUICK TRIGGER
            // -----------------------------------------------------------------
            Frame::new()
                .fill(BG_TOPBAR)
                .inner_margin(Margin::symmetric(pad_x as i8, 7))
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    let pill_bg = if app.bonus_drawer_open {
                        Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 50)
                    } else {
                        Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 24)
                    };
                    let pill_border = Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 118);
                    let label = format!(
                        "★ Bonuses {done_bonuses}/{total_bonuses} · Q {picked_quests}/{total_quests}"
                    );
                    let btn = egui::Button::new(
                        RichText::new(label).strong().size(10.5).color(GOLD_TXT),
                    )
                    .fill(pill_bg)
                    .stroke(Stroke::new(1.0, pill_border))
                    .corner_radius(CornerRadius::same(5))
                    .min_size(vec2(content_w, 28.0));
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
            app.close_settings_popover();
        }
    }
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

    Frame::new()
        .fill(BG_BASE)
        .stroke(Stroke::new(1.0, BORDER_V04))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(4, 6))
        .show(ui, |ui| {
            let inner_w = (rail_w - 10.0).max(24.0);
            let inner_h = (rail_h - 14.0).max(160.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let exp_btn =
                    egui::Button::new(RichText::new("»").strong().size(12.0).color(BRAND))
                        .fill(BG_WELL)
                        .stroke(Stroke::new(1.0, BORDER_HI))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(vec2(24.0, 24.0));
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
                        .monospace()
                        .strong()
                        .size(10.0)
                        .color(CYAN_V04),
                );

                let bonus_btn =
                    egui::Button::new(RichText::new("★").strong().size(12.0).color(GOLD_TXT))
                        .fill(Color32::from_rgba_unmultiplied(0xE6, 0xC1, 0x67, 24))
                        .stroke(Stroke::new(1.0, GOLD_V04))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(vec2(24.0, 24.0));
                if ui
                    .add(bonus_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("Permanent Bonuses ({done_bonuses}/16)"))
                    .clicked()
                {
                    toggle_bonuses_req = true;
                }
            });
        });

    if expand_req {
        app.left_rail_collapsed = false;
    }
    if toggle_bonuses_req {
        app.bonus_drawer_open = !app.bonus_drawer_open;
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

fn render_resist_cell(
    ui: &mut Ui,
    width: f32,
    label: &str,
    value: i32,
    accent: Color32,
    check_cap: bool,
) {
    let val_col = if check_cap && value >= 75 {
        GREEN_TXT
    } else if value < 0 {
        RED
    } else {
        INK
    };
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0, BORDER_V04))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 3))
        .show(ui, |ui| {
            let iw = (width - 12.0).max(48.0);
            ui.set_width(iw);
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).strong().size(10.0).color(accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{value}%"))
                            .monospace()
                            .strong()
                            .size(10.0)
                            .color(val_col),
                    );
                });
            });
        });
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
        .map(|n| format!(" -> {n}"))
        .unwrap_or_default();

    let resp = ui
        .vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(label).strong().size(10.0).color(bar_color));
                ui.label(
                    RichText::new(format!("{current}/{now_req}{next_hint}"))
                        .monospace()
                        .size(10.0)
                        .color(if deficit > 0 { INK } else { INK_MUTED }),
                );
                if deficit > 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(0xFF, 0x47, 0x57, 36))
                            .stroke(Stroke::new(1.0, RED))
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(Margin::symmetric(4, 0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("-{deficit}"))
                                        .monospace()
                                        .strong()
                                        .size(9.5)
                                        .color(RED),
                                );
                            });
                    });
                }
            });

            // Compact 5px progress bar track.
            let (rect, _) = ui.allocate_exact_size(vec2(width, 5.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(2), BG_WELL);
            let frac = if now_req == 0 {
                1.0
            } else {
                (current.max(0) as f32 / now_req as f32).clamp(0.0, 1.0)
            };
            if frac > 0.0 {
                let fill_rect =
                    Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height()));
                painter.rect_filled(fill_rect, CornerRadius::same(2), bar_color);
            }
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0, BORDER_V04),
                StrokeKind::Inside,
            );
        })
        .response;
    resp.on_hover_text(tooltip);
}

fn mini_step_btn(ui: &mut Ui, text: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(text).strong().size(10.5).color(INK_MUTED))
        .fill(BG_PLATE_HI)
        .stroke(Stroke::new(1.0, BORDER_V04))
        .corner_radius(CornerRadius::same(3))
        .min_size(vec2(18.0, 18.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn mini_edit_btn(ui: &mut Ui) -> egui::Response {
    let btn = egui::Button::new(RichText::new("Edit").strong().size(9.5).color(BLUE))
        .fill(Color32::from_rgba_unmultiplied(0x58, 0xA6, 0xFF, 24))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(0x58, 0xA6, 0xFF, 96),
        ))
        .corner_radius(CornerRadius::same(3))
        .min_size(vec2(28.0, 16.0));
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
fn _unused_pos2_anchor() {
    let _ = (
        Align2::CENTER_CENTER,
        FontId::proportional(10.0),
        pos2(0.0, 0.0),
    );
}

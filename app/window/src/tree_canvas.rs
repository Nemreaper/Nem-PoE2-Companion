//! Offline PoE 2 `1.0` interactive Passive Tree canvas (`Tab 2: 2. Passive Tree`, `v0.5.0`).
//!
//! Preserves live v0.4.0's high-fidelity graphical node/edge artwork, curved orbit arcs,
//! cursor-anchored zoom/pan, and Obsidian Forge glow accents while removing the old
//! right-hand side panel and bottom sliding progression bar (stage switching lives
//! strictly in the persistent Left Command Rail):
//! - Strictly ONE `NEXT` callout badge driven by `diff.primary_next_node`
//! - Selectable `+5 Attribute` UX (`ADR-0006`): unpicked `?` default, quiet hover-only
//!   guide color hints (never auto-counted), 1-click `S / D / I / ?` selection on canvas
//!   and inside the collapsible top-right floating `+5 Attribute HUD`
//! - Compact collapsible `Stage Notables` overlay

use std::collections::{BTreeMap, BTreeSet, HashSet};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, PopupAnchor, Pos2, Rect, RichText,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, Tooltip, Ui, Vec2, pos2, vec2,
};
use nem_poe2_core::{
    AttributeChoice, EdgeGeometry, EdgeVisualState, NodeKind, NodeVisualState, PassiveTreeGraph,
    SessionEvent, TreeHitIndex, TreeStepDiff, WorldRect, load_embedded_tree,
    ordered_cumulative_step_nodes, project_step_diff, search_nodes,
    shortest_connected_path_to_node,
};

use crate::app::{AppTab, CompanionApp};
use crate::theme::{
    self, BG_BASE, BG_ELEVATED, BG_OBSIDIAN, BG_STAGE, BG_VOID, BORDER, BORDER_STRONG, BRAND,
    BRAND_SOFT, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GOLD_TXT, GREEN, GREEN_SOFT, INK,
    INK_DIM, INK_MUTED, INK_SECONDARY, PURPLE, PURPLE_SOFT, RED, RED_SOFT,
};

pub const MIN_TREE_ZOOM: f32 = 0.015;
pub const MAX_TREE_ZOOM: f32 = 0.85;
pub const DEFAULT_TREE_ZOOM: f32 = 0.11;

const ATTR_STR_COL: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
const ATTR_DEX_COL: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
const ATTR_INT_COL: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA);

/// Pure camera / pan-zoom state for the interactive Passive Tree canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeViewport {
    /// World coordinates currently centered in the canvas rectangle.
    pub center: [f32; 2],
    /// Pixels per PoE 2 world unit.
    pub zoom: f32,
}

impl Default for TreeViewport {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            zoom: DEFAULT_TREE_ZOOM,
        }
    }
}

impl TreeViewport {
    /// Projects a world-space point into canvas screen-space coordinates.
    pub fn world_to_screen(&self, world: [f32; 2], rect: Rect) -> Pos2 {
        let rc = rect.center();
        pos2(
            rc.x + (world[0] - self.center[0]) * self.zoom,
            rc.y + (world[1] - self.center[1]) * self.zoom,
        )
    }

    /// Unprojects a screen-space point inside `rect` back to PoE 2 world coordinates.
    pub fn screen_to_world(&self, screen: Pos2, rect: Rect) -> [f32; 2] {
        let rc = rect.center();
        let inv_zoom = 1.0 / self.zoom.max(MIN_TREE_ZOOM);
        [
            self.center[0] + (screen.x - rc.x) * inv_zoom,
            self.center[1] + (screen.y - rc.y) * inv_zoom,
        ]
    }

    /// Cursor-anchored zoom so the world point underneath `cursor` stays pinned
    /// to `cursor` across zoom changes.
    pub fn zoom_at(&mut self, cursor: Pos2, rect: Rect, zoom_factor: f32) {
        if !zoom_factor.is_finite() || zoom_factor <= 0.0 {
            return;
        }
        let world_before = self.screen_to_world(cursor, rect);
        self.zoom = (self.zoom * zoom_factor).clamp(MIN_TREE_ZOOM, MAX_TREE_ZOOM);
        let rc = rect.center();
        self.center = [
            world_before[0] - (cursor.x - rc.x) / self.zoom,
            world_before[1] - (cursor.y - rc.y) / self.zoom,
        ];
    }

    /// Pans the camera by a screen-space drag delta.
    pub fn pan_screen_delta(&mut self, delta: Vec2) {
        let inv_zoom = 1.0 / self.zoom.max(MIN_TREE_ZOOM);
        self.center[0] -= delta.x * inv_zoom;
        self.center[1] -= delta.y * inv_zoom;
    }

    /// Fits `bounds` inside `rect` with `padding_px` margin on all four sides.
    pub fn fit_world_rect(&mut self, bounds: WorldRect, rect: Rect, padding_px: f32) {
        let avail_w = (rect.width() - padding_px * 2.0).max(40.0);
        let avail_h = (rect.height() - padding_px * 2.0).max(40.0);
        let world_w = bounds.width().max(500.0);
        let world_h = bounds.height().max(500.0);
        self.center = bounds.center();
        self.zoom = (avail_w / world_w)
            .min(avail_h / world_h)
            .clamp(MIN_TREE_ZOOM, MAX_TREE_ZOOM);
    }

    /// Centers the camera directly on one world point, zooming in to at least `min_zoom`.
    pub fn focus_world_point(&mut self, world: [f32; 2], min_zoom: f32) {
        self.center = world;
        self.zoom = self.zoom.max(min_zoom).clamp(MIN_TREE_ZOOM, MAX_TREE_ZOOM);
    }

    /// Returns the world-space rectangle currently visible inside `rect`.
    pub fn visible_world_rect(&self, rect: Rect) -> WorldRect {
        let tl = self.screen_to_world(rect.min, rect);
        let br = self.screen_to_world(rect.max, rect);
        WorldRect {
            min_x: tl[0].min(br[0]),
            min_y: tl[1].min(br[1]),
            max_x: tl[0].max(br[0]),
            max_y: tl[1].max(br[1]),
        }
    }
}

/// Renders **`2. Passive Tree`** (`AppTab::PassiveTree`) with unobstructed full-area canvas,
/// single-`NEXT` priority badge, collapsible floating `+5 Attribute HUD`, and `Stage Notables`.
pub fn render_passive_tree_tab(app: &mut CompanionApp, ui: &mut Ui) {
    let graph = match load_embedded_tree() {
        Ok(g) => g,
        Err(err) => {
            theme::card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Could not load embedded PoE 2 1.0 tree graph: {err}"
                    ))
                    .strong()
                    .color(RED),
                );
            });
            return;
        }
    };

    if app.cached_hit_index.is_none() {
        app.cached_hit_index = Some(TreeHitIndex::build(graph));
    }

    let Some(active_build) = app.session.active_build().cloned() else {
        crate::tabs::render_empty_builds_card(app, ui);
        return;
    };

    let effective_set: BTreeSet<u32> = app.session.effective_allocated_passives(&active_build.id);
    let has_manual_overrides = app.session.has_manual_passive_overrides(&active_build.id);
    let attr_picks: BTreeMap<u32, AttributeChoice> = app
        .session
        .selectable_attribute_picks_for(&active_build.id)
        .cloned()
        .unwrap_or_default();

    let step_count = if !active_build.tree_steps.is_empty() {
        active_build.tree_steps.len()
    } else {
        active_build.brackets.len()
    };
    if step_count > 0 && app.selected_tree_step_idx >= step_count {
        app.selected_tree_step_idx = step_count - 1;
    }

    let diff = project_step_diff(
        graph,
        &active_build,
        app.selected_tree_step_idx,
        &effective_set,
    );

    // Collect allocated selectable +5 Attribute nodes (unpicked `?` first).
    let allocated_attr_nodes = collect_allocated_attribute_nodes(
        graph,
        &active_build,
        app.selected_bracket_idx,
        &effective_set,
        &attr_picks,
    );
    let unpicked_attr_count = allocated_attr_nodes
        .iter()
        .filter(|&&(_, sid)| !attr_picks.contains_key(&sid))
        .count();

    // Collect Stage Notables / Keystones in active stage for collapsible overlay.
    let stage_notables: Vec<(usize, String, bool)> = diff
        .ordered_new_nodes
        .iter()
        .chain(diff.previous_nodes.iter())
        .filter(|n| matches!(n.kind, NodeKind::Notable | NodeKind::Keystone))
        .map(|n| (n.node_idx, n.name.clone(), n.is_live_allocated))
        .collect();

    let search_matches: Vec<usize> = if app.tree_search.trim().is_empty() {
        Vec::new()
    } else {
        search_nodes(graph, &app.tree_search, 12)
    };
    let search_match_set: HashSet<usize> = search_matches.iter().copied().collect();

    let mut camera_action: Option<CameraPreset> = None;
    let mut set_manual_passive: Option<(u32, bool)> = None;
    let mut mark_path_skill_ids: Option<Vec<u32>> = None;
    let mut sync_count_request: Option<usize> = None;
    let mut reset_manual_request = false;
    let mut set_attr_pick: Option<(u32, Option<AttributeChoice>)> = None;

    let taken_total = diff
        .ordered_new_nodes
        .iter()
        .filter(|n| n.is_live_allocated)
        .count()
        + diff
            .previous_nodes
            .iter()
            .filter(|n| n.is_live_allocated)
            .count();

    // 1. Compact Top Toolbar (Camera Presets + Active Stage Badge + Sync/Reset + Search).
    let bracket_pill_text = {
        let bk = active_build
            .brackets
            .get(app.selected_bracket_idx)
            .or_else(|| active_build.brackets.first());
        if let Some(bk) = bk {
            let act_num = nem_poe2_core::infer_act_from_bracket(bk);
            let act_lbl = if bk.act_hint.to_ascii_lowercase().contains("map")
                || bk.act_hint.to_ascii_lowercase().contains("endgame")
            {
                "Maps".to_string()
            } else {
                format!("Act {act_num}")
            };
            format!(
                "{act_lbl} · Lv {}–{} · {taken_total}/{} pts",
                bk.min_level, bk.max_level, diff.total_allocated_count
            )
        } else {
            format!(
                "{} · {taken_total}/{} pts",
                diff.step_label, diff.total_allocated_count
            )
        }
    };

    let avail_w = ui.available_width().floor().max(260.0);
    let compact_bar = avail_w < 920.0;

    Frame::new()
        .fill(Color32::from_rgb(0x0D, 0x13, 0x20))
        .stroke(Stroke::new(1.0, theme::BORDER_V04))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let inner_w = (avail_w - 22.0).max(200.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);

                if theme::accent_button(
                    ui,
                    if compact_bar { "Fit" } else { "Fit Step" },
                    Color32::from_rgb(0x7D, 0xE6, 0xFC),
                    Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36),
                    theme::CYAN_V04,
                    true,
                )
                .clicked()
                {
                    camera_action = Some(CameraPreset::ActiveStep);
                }
                if tree_ghost_btn(ui, if compact_bar { "Start" } else { "Class Start" }).clicked() {
                    camera_action = Some(CameraPreset::ClassStart);
                }
                if diff.ascendancy_bounds.is_some()
                    && tree_ghost_btn(ui, if compact_bar { "Asc" } else { "Ascendancy" }).clicked()
                {
                    camera_action = Some(CameraPreset::Ascendancy);
                }
                if tree_ghost_btn(ui, if compact_bar { "Full" } else { "Full Tree" }).clicked() {
                    camera_action = Some(CameraPreset::FullTree);
                }

                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 34))
                    .stroke(Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 102),
                    ))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&bracket_pill_text)
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(Color32::from_rgb(0xFD, 0xBA, 0x74)),
                        );
                    });

                // Compact inline Sync Count & Reset Manual (replaces right-rail controls cleanly).
                ui.add(
                    egui::TextEdit::singleline(&mut app.tree_sync_count_input)
                        .desired_width(34.0)
                        .font(FontId::monospace(10.5))
                        .hint_text(format!("{taken_total}")),
                );
                let parsed_sync = app.tree_sync_count_input.trim().parse::<usize>().ok();
                if ui
                    .add_enabled(parsed_sync.is_some(), egui::Button::new("Sync").small())
                    .on_hover_text("Mark the first N connected passives in this stage as taken")
                    .clicked()
                    && let Some(cnt) = parsed_sync
                {
                    sync_count_request = Some(cnt);
                }
                if has_manual_overrides
                    && ui
                        .small_button("Reset Manual")
                        .on_hover_text(
                            "Clear manual passive overrides and restore Client.txt history",
                        )
                        .clicked()
                {
                    reset_manual_request = true;
                }

                // Right-aligned Search + Collapsible HUD Toggles (`Stage Notables` & `+5 Attrs`).
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;

                    let attr_hud_lbl = if unpicked_attr_count > 0 {
                        format!(
                            "{} +5 ({unpicked_attr_count}?)",
                            if app.tree_attr_hud_expanded {
                                "−"
                            } else {
                                "+"
                            }
                        )
                    } else {
                        format!(
                            "{} +5",
                            if app.tree_attr_hud_expanded {
                                "−"
                            } else {
                                "+"
                            }
                        )
                    };
                    if theme::seg_button(
                        ui,
                        &attr_hud_lbl,
                        app.tree_attr_hud_expanded,
                        if unpicked_attr_count > 0 { GOLD } else { CYAN },
                    ) {
                        app.tree_attr_hud_expanded = !app.tree_attr_hud_expanded;
                    }

                    let notables_lbl = format!("Notables ({})", stage_notables.len());
                    if theme::seg_button(ui, &notables_lbl, app.tree_notables_hud_open, BRAND) {
                        app.tree_notables_hud_open = !app.tree_notables_hud_open;
                    }

                    if !app.tree_search.is_empty() && ui.small_button("×").clicked() {
                        app.tree_search.clear();
                        app.tree_focus_node = None;
                    }
                    let search_w = if compact_bar { 105.0 } else { 155.0 };
                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut app.tree_search)
                            .desired_width(search_w)
                            .hint_text("Search notable..."),
                    );
                    if search_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && let Some(&first_idx) = search_matches.first()
                    {
                        let n = &graph.nodes[first_idx];
                        app.tree_viewport.focus_world_point([n.x, n.y], 0.18);
                        app.tree_focus_node = Some(first_idx);
                        app.tree_needs_fit = false;
                    }
                });
            });
        });

    ui.add_space(6.0);

    // 2. Full-Width & Full-Height Unobstructed Graphical Passive Tree Canvas!
    let canvas_size = vec2(avail_w, ui.available_height().max(260.0));
    let (canvas_rect, canvas_resp) = ui.allocate_exact_size(canvas_size, Sense::click_and_drag());

    // Handle jump-to-first-unpicked request from Left Command Rail (`N unpicked +5` pill).
    if let Some(target_idx) = app.pending_tree_focus_node.take()
        && target_idx < graph.nodes.len()
    {
        let n = &graph.nodes[target_idx];
        app.tree_viewport.focus_world_point([n.x, n.y], 0.22);
        app.tree_selected_node = Some(target_idx);
        app.tree_focus_node = Some(target_idx);
        app.tree_needs_fit = false;
    } else if let Some(preset) = camera_action {
        app.tree_needs_fit = false;
        match preset {
            CameraPreset::ActiveStep => {
                app.tree_viewport.fit_world_rect(
                    active_step_fit_bounds(graph, &diff),
                    canvas_rect,
                    44.0,
                );
            }
            CameraPreset::ClassStart => {
                app.tree_viewport
                    .fit_world_rect(diff.class_start_bounds, canvas_rect, 40.0);
            }
            CameraPreset::Ascendancy => {
                if let Some(ab) = diff.ascendancy_bounds {
                    app.tree_viewport.fit_world_rect(ab, canvas_rect, 44.0);
                }
            }
            CameraPreset::FullTree => {
                app.tree_viewport
                    .fit_world_rect(diff.full_tree_bounds, canvas_rect, 24.0);
            }
        }
    } else if app.tree_needs_fit {
        app.tree_needs_fit = false;
        app.tree_viewport
            .fit_world_rect(active_step_fit_bounds(graph, &diff), canvas_rect, 44.0);
    }

    // Cursor-anchored scroll-wheel zoom when hovered (suppressed when pointer is over an overlay HUD).
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    let top_right_hud_zone = if app.tree_attr_hud_expanded || app.tree_notables_hud_open {
        Rect::from_min_max(
            pos2(canvas_rect.right() - 252.0, canvas_rect.top()),
            pos2(canvas_rect.right(), canvas_rect.top() + 340.0),
        )
    } else {
        Rect::NOTHING
    };
    let pointer_in_overlay = pointer_pos.is_some_and(|p| top_right_hud_zone.contains(p));

    if canvas_resp.hovered() && !pointer_in_overlay {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            let cursor = pointer_pos.unwrap_or_else(|| canvas_rect.center());
            let factor = (1.0 + scroll_y * 0.0022).clamp(0.75, 1.35);
            app.tree_viewport.zoom_at(cursor, canvas_rect, factor);
        }
    }

    if canvas_resp.dragged() && !pointer_in_overlay {
        app.tree_viewport.pan_screen_delta(canvas_resp.drag_delta());
    }

    let hovered_node_idx = if canvas_resp.hovered() && !pointer_in_overlay {
        pointer_pos.and_then(|ptr| {
            let world = app.tree_viewport.screen_to_world(ptr, canvas_rect);
            let max_world_radius = (26.0 / app.tree_viewport.zoom).clamp(70.0, 420.0);
            app.cached_hit_index
                .as_ref()
                .and_then(|idx| idx.hit_test(graph, world, max_world_radius))
        })
    } else {
        None
    };

    if canvas_resp.clicked() && !pointer_in_overlay {
        if let Some(idx) = hovered_node_idx {
            app.tree_selected_node = Some(idx);
            app.tree_focus_node = Some(idx);
        } else {
            app.tree_selected_node = None;
        }
    }

    if canvas_resp.secondary_clicked() && !pointer_in_overlay {
        app.tree_context_menu_node = hovered_node_idx;
        if let Some(idx) = hovered_node_idx {
            app.tree_selected_node = Some(idx);
            app.tree_focus_node = Some(idx);
        }
    }

    canvas_resp.context_menu(|ui| {
        if let Some(idx) = app.tree_context_menu_node {
            let node = &graph.nodes[idx];
            let (eff_name, _) =
                graph.effective_node(idx, &diff.base_class, diff.ascendancy.as_deref());
            let is_taken = diff.is_live_allocated[idx];
            ui.label(RichText::new(eff_name).strong().color(INK));
            ui.separator();
            if ui
                .button(if is_taken {
                    "Unmark Taken"
                } else {
                    "Mark Taken"
                })
                .clicked()
            {
                set_manual_passive = Some((node.skill_id, !is_taken));
                ui.close();
            }
            if !is_taken
                && node.kind != NodeKind::Start
                && !matches!(
                    diff.node_states[idx],
                    NodeVisualState::Unallocated | NodeVisualState::RemovedThisStep
                )
            {
                let path = shortest_connected_path_to_node(
                    graph,
                    &active_build,
                    app.selected_tree_step_idx,
                    &effective_set,
                    node.skill_id,
                );
                if !path.is_empty()
                    && ui
                        .button(format!("Mark Path Taken up to Here (+{})", path.len()))
                        .clicked()
                {
                    mark_path_skill_ids = Some(path);
                    ui.close();
                }
            }
            if node.is_attribute && is_taken {
                ui.separator();
                ui.label(
                    RichText::new("Pick +5 Attribute:")
                        .size(11.0)
                        .color(INK_MUTED),
                );
                ui.horizontal(|ui| {
                    for (lbl, choice) in [
                        ("S", Some(AttributeChoice::Str)),
                        ("D", Some(AttributeChoice::Dex)),
                        ("I", Some(AttributeChoice::Int)),
                        ("?", None),
                    ] {
                        if ui.small_button(lbl).clicked() {
                            set_attr_pick = Some((node.skill_id, choice));
                            ui.close();
                        }
                    }
                });
            }
        } else {
            ui.label(
                RichText::new("Right-click a passive node for path actions")
                    .size(11.5)
                    .color(INK_MUTED),
            );
        }
    });

    // Paint preserved live v0.4.0 graphical Passive Tree + single-NEXT + attribute pick badges!
    paint_passive_tree_canvas(
        ui,
        canvas_rect,
        graph,
        &diff,
        &attr_picks,
        &app.tree_viewport,
        hovered_node_idx,
        app.tree_focus_node,
        app.tree_selected_node,
        &search_match_set,
    );

    if let Some(idx) = hovered_node_idx {
        render_node_hover_tooltip(
            ui,
            graph,
            &diff,
            idx,
            &attr_picks,
            &active_build.recommended_attribute_hints,
        );
    }

    // 3. Top-Right Collapsible Floating `+5 Attribute HUD` & `Stage Notables` Overlay.
    if app.tree_attr_hud_expanded || app.tree_notables_hud_open {
        let overlay_w = 240.0_f32.min((canvas_rect.width() - 24.0).max(180.0));
        let overlay_rect = Rect::from_min_max(
            pos2(
                canvas_rect.right() - overlay_w - 10.0,
                canvas_rect.top() + 10.0,
            ),
            pos2(
                canvas_rect.right() - 10.0,
                (canvas_rect.bottom() - 52.0).max(canvas_rect.top() + 80.0),
            ),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(overlay_rect), |ui| {
            ui.set_clip_rect(overlay_rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 6.0;

            if app.tree_attr_hud_expanded {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x0B, 0x10, 0x1A, 238))
                    .stroke(Stroke::new(1.0, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(9, 7))
                    .show(ui, |ui| {
                        let hw = (overlay_w - 20.0).max(150.0);
                        ui.set_width(hw);
                        ui.set_max_width(hw);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "+5 ATTRIBUTES ({unpicked_attr_count} unpicked)"
                                ))
                                .strong()
                                .size(10.0)
                                .color(if unpicked_attr_count > 0 { GOLD_TXT } else { CYAN }),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("−").clicked() {
                                        app.tree_attr_hud_expanded = false;
                                    }
                                },
                            );
                        });

                        if allocated_attr_nodes.is_empty() {
                            ui.label(
                                RichText::new("No allocated +5 Attribute nodes yet.")
                                    .size(10.5)
                                    .color(INK_DIM),
                            );
                        } else {
                            ScrollArea::vertical()
                                .id_salt("v05_tree_attr_hud_scroll")
                                .max_height(148.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_width((hw - 6.0).max(140.0));
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    for (row_i, &(node_idx, skill_id)) in
                                        allocated_attr_nodes.iter().enumerate()
                                    {
                                        let cur_pick = attr_picks.get(&skill_id).copied();
                                        let hint =
                                            active_build.recommended_attribute_hints.get(&skill_id).copied();
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            let lbl = format!("#{} Attr", row_i + 1);
                                            let tip = match hint {
                                                Some(h) => format!(
                                                    "Node #{skill_id} · Guide hint: {h:?} (not counted until picked)"
                                                ),
                                                None => format!("Node #{skill_id} · Click to focus"),
                                            };
                                            if ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(lbl)
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(if cur_pick.is_none() {
                                                                GOLD_TXT
                                                            } else {
                                                                INK_MUTED
                                                            }),
                                                    )
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(tip)
                                                .clicked()
                                            {
                                                let n = &graph.nodes[node_idx];
                                                app.tree_viewport
                                                    .focus_world_point([n.x, n.y], 0.22);
                                                app.tree_selected_node = Some(node_idx);
                                                app.tree_focus_node = Some(node_idx);
                                                app.tree_needs_fit = false;
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 2.0;
                                                    for (btn_lbl, choice, col) in [
                                                        ("?", None, GOLD_TXT),
                                                        ("I", Some(AttributeChoice::Int), ATTR_INT_COL),
                                                        ("D", Some(AttributeChoice::Dex), ATTR_DEX_COL),
                                                        ("S", Some(AttributeChoice::Str), ATTR_STR_COL),
                                                    ] {
                                                        let active = cur_pick == choice;
                                                        if attr_pick_btn(ui, btn_lbl, active, col)
                                                            .clicked()
                                                        {
                                                            set_attr_pick = Some((skill_id, choice));
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                        }
                    });
            }

            if app.tree_notables_hud_open {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x0B, 0x10, 0x1A, 238))
                    .stroke(Stroke::new(1.0, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(9, 7))
                    .show(ui, |ui| {
                        let hw = (overlay_w - 20.0).max(150.0);
                        ui.set_width(hw);
                        ui.set_max_width(hw);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("STAGE NOTABLES")
                                    .strong()
                                    .size(10.0)
                                    .color(BRAND),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("×").clicked() {
                                        app.tree_notables_hud_open = false;
                                    }
                                },
                            );
                        });
                        ScrollArea::vertical()
                            .id_salt("v05_tree_notables_scroll")
                            .max_height(130.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width((hw - 6.0).max(140.0));
                                for (node_idx, name, taken) in &stage_notables {
                                    let r = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "{} {}",
                                                    if *taken { "✓" } else { "•" },
                                                    name
                                                ))
                                                .size(10.5)
                                                .color(if *taken { GREEN } else { INK_SECONDARY }),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if r.clicked() {
                                        let n = &graph.nodes[*node_idx];
                                        app.tree_viewport.focus_world_point([n.x, n.y], 0.22);
                                        app.tree_selected_node = Some(*node_idx);
                                        app.tree_focus_node = Some(*node_idx);
                                        app.tree_needs_fit = false;
                                    }
                                }
                            });
                    });
            }
        });
    }

    // 4. Compact Bottom-Right Selected Node Action Pill (1-click S/D/I/? + Mark Taken + Mark Path Taken).
    if let Some(sel_idx) = app.tree_selected_node
        && sel_idx < graph.nodes.len()
    {
        let node = &graph.nodes[sel_idx];
        let (eff_name, _) =
            graph.effective_node(sel_idx, &diff.base_class, diff.ascendancy.as_deref());
        let is_taken = diff.is_live_allocated[sel_idx];
        let is_guide_node = !matches!(
            diff.node_states[sel_idx],
            NodeVisualState::Unallocated | NodeVisualState::RemovedThisStep
        ) && node.kind != NodeKind::Start;
        let path_ids = if !is_taken && is_guide_node {
            shortest_connected_path_to_node(
                graph,
                &active_build,
                app.selected_tree_step_idx,
                &effective_set,
                node.skill_id,
            )
        } else {
            Vec::new()
        };

        let bar_w = 430.0_f32.min((canvas_rect.width() - 280.0).max(220.0));
        let bar_rect = Rect::from_min_max(
            pos2(
                canvas_rect.right() - bar_w - 10.0,
                canvas_rect.bottom() - 44.0,
            ),
            pos2(canvas_rect.right() - 10.0, canvas_rect.bottom() - 10.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(0x0B, 0x10, 0x1A, 240))
                .stroke(Stroke::new(1.0, CYAN))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_width((bar_w - 18.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(eff_name).strong().size(11.0).color(INK),
                            )
                            .truncate(),
                        );
                        if node.is_attribute && is_taken {
                            let cur_pick = attr_picks.get(&node.skill_id).copied();
                            for (lbl, choice, col) in [
                                ("S", Some(AttributeChoice::Str), ATTR_STR_COL),
                                ("D", Some(AttributeChoice::Dex), ATTR_DEX_COL),
                                ("I", Some(AttributeChoice::Int), ATTR_INT_COL),
                                ("?", None, GOLD_TXT),
                            ] {
                                if attr_pick_btn(ui, lbl, cur_pick == choice, col).clicked() {
                                    set_attr_pick = Some((node.skill_id, choice));
                                }
                            }
                        }
                        if ui
                            .small_button(if is_taken { "Unmark" } else { "Mark Taken" })
                            .clicked()
                        {
                            set_manual_passive = Some((node.skill_id, !is_taken));
                        }
                        if !path_ids.is_empty()
                            && ui
                                .small_button(format!("Mark Path Taken (+{})", path_ids.len()))
                                .clicked()
                        {
                            mark_path_skill_ids = Some(path_ids);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                app.tree_selected_node = None;
                            }
                        });
                    });
                });
        });
    }

    // Apply deferred reducer events cleanly.
    if let Some((skill_id, choice)) = set_attr_pick {
        app.dispatch_session_event(SessionEvent::SetSelectableAttributePick {
            build_id: active_build.id.clone(),
            skill_id,
            choice,
        });
    } else if let Some((skill_id, taken)) = set_manual_passive {
        app.dispatch_session_event(SessionEvent::SetManualPassiveTaken {
            build_id: active_build.id.clone(),
            skill_id,
            taken,
        });
    } else if let Some(skill_ids) = mark_path_skill_ids {
        let count = skill_ids.len();
        app.dispatch_session_event(SessionEvent::MarkPassivePathTaken {
            build_id: active_build.id.clone(),
            skill_ids,
        });
        app.set_toast(format!("Marked {count} connected passive(s) taken."), false);
    } else if let Some(count) = sync_count_request {
        let ordered_step_ids =
            ordered_cumulative_step_nodes(graph, &active_build, app.selected_tree_step_idx);
        let clamped = count.min(ordered_step_ids.len());
        app.dispatch_session_event(SessionEvent::SyncPassivesFromCount {
            build_id: active_build.id.clone(),
            ordered_step_ids,
            count: clamped,
        });
        app.set_toast(format!("Synced passive tree to {clamped} taken."), false);
    } else if reset_manual_request {
        app.dispatch_session_event(SessionEvent::ResetManualPassives {
            build_id: active_build.id.clone(),
        });
        app.set_toast(
            "Reset manual passive overrides (restored Client.txt history).",
            false,
        );
    }
}

fn collect_allocated_attribute_nodes(
    graph: &PassiveTreeGraph,
    pack: &nem_poe2_core::BuildPack,
    stage_idx: usize,
    effective_set: &BTreeSet<u32>,
    picks: &BTreeMap<u32, AttributeChoice>,
) -> Vec<(usize, u32)> {
    let mut ordered = Vec::new();
    let mut seen = HashSet::new();
    if let Some(bk) = pack
        .brackets
        .get(stage_idx)
        .or_else(|| pack.brackets.last())
    {
        for &sid in &bk.passive_node_ids {
            if effective_set.contains(&sid)
                && seen.insert(sid)
                && let Some(idx) = graph.index_by_skill_id(sid)
                && graph.nodes[idx].is_attribute
            {
                ordered.push((idx, sid));
            }
        }
    }
    for &sid in effective_set {
        if seen.insert(sid)
            && let Some(idx) = graph.index_by_skill_id(sid)
            && graph.nodes[idx].is_attribute
        {
            ordered.push((idx, sid));
        }
    }
    // Sort unpicked `?` nodes first while preserving order within each group.
    ordered.sort_by_key(|&(_, sid)| picks.contains_key(&sid));
    ordered
}

fn attr_pick_btn(ui: &mut Ui, label: &str, active: bool, col: Color32) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .monospace()
            .strong()
            .size(10.0)
            .color(if active { BG_BASE } else { col }),
    )
    .fill(if active { col } else { BG_OBSIDIAN })
    .stroke(Stroke::new(1.0, if active { col } else { BORDER }))
    .corner_radius(CornerRadius::same(3))
    .min_size(vec2(18.0, 18.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Debug, Clone, Copy)]
enum CameraPreset {
    ActiveStep,
    ClassStart,
    Ascendancy,
    FullTree,
}

fn active_step_fit_bounds(graph: &PassiveTreeGraph, diff: &TreeStepDiff) -> WorldRect {
    let mut b = diff.active_step_bounds;
    if let Some(p_idx) = diff.primary_next_node
        && p_idx < graph.nodes.len()
        && graph.nodes[p_idx].ascendancy.is_none()
    {
        let n = &graph.nodes[p_idx];
        b.min_x = b.min_x.min(n.x - 350.0);
        b.max_x = b.max_x.max(n.x + 350.0);
        b.min_y = b.min_y.min(n.y - 350.0);
        b.max_y = b.max_y.max(n.y + 350.0);
    }
    b
}

#[allow(clippy::too_many_arguments)]
fn paint_passive_tree_canvas(
    ui: &mut Ui,
    rect: Rect,
    graph: &PassiveTreeGraph,
    diff: &TreeStepDiff,
    attr_picks: &BTreeMap<u32, AttributeChoice>,
    viewport: &TreeViewport,
    hovered_idx: Option<usize>,
    focus_idx: Option<usize>,
    selected_idx: Option<usize>,
    search_matches: &HashSet<usize>,
) {
    let painter = ui.painter_at(rect);

    // Obsidian void background + frame border.
    painter.rect_filled(rect, CornerRadius::same(4), BG_VOID);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, BORDER_STRONG),
        StrokeKind::Inside,
    );

    let vis = viewport.visible_world_rect(rect).expand(600.0);

    // Subtle world-space background reference grid so pan/zoom feels grounded.
    let grid_step = 2000.0_f32;
    let start_x = (vis.min_x / grid_step).floor() * grid_step;
    let start_y = (vis.min_y / grid_step).floor() * grid_step;
    let grid_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x2A, 0x39, 0x54, 42));
    let mut gx = start_x;
    while gx <= vis.max_x {
        let p0 = viewport.world_to_screen([gx, vis.min_y], rect);
        let p1 = viewport.world_to_screen([gx, vis.max_y], rect);
        painter.line_segment([p0, p1], grid_stroke);
        gx += grid_step;
    }
    let mut gy = start_y;
    while gy <= vis.max_y {
        let p0 = viewport.world_to_screen([vis.min_x, gy], rect);
        let p1 = viewport.world_to_screen([vis.max_x, gy], rect);
        painter.line_segment([p0, p1], grid_stroke);
        gy += grid_step;
    }

    // 1. EDGES PASS — strictly skip all 30 is_cross_ascendancy edges!
    let edge_layers = [
        (EdgeVisualState::Unallocated, Stroke::new(1.1, BORDER)),
        (EdgeVisualState::Previous, Stroke::new(2.6, GOLD)),
        (EdgeVisualState::NewThisStep, Stroke::new(3.6, BRAND)),
    ];

    for (target_state, stroke) in edge_layers {
        for (e_idx, edge) in graph.edges.iter().enumerate() {
            if edge.is_cross_ascendancy || diff.edge_states[e_idx] != target_state {
                continue;
            }
            let na = &graph.nodes[edge.a];
            let nb = &graph.nodes[edge.b];
            let edge_min_x = na.x.min(nb.x);
            let edge_max_x = na.x.max(nb.x);
            let edge_min_y = na.y.min(nb.y);
            let edge_max_y = na.y.max(nb.y);
            if edge_max_x < vis.min_x
                || edge_min_x > vis.max_x
                || edge_max_y < vis.min_y
                || edge_min_y > vis.max_y
            {
                continue;
            }

            match edge.geometry {
                EdgeGeometry::Straight => {
                    let p1 = viewport.world_to_screen([na.x, na.y], rect);
                    let p2 = viewport.world_to_screen([nb.x, nb.y], rect);
                    painter.line_segment([p1, p2], stroke);
                }
                EdgeGeometry::Arc {
                    center,
                    radius,
                    start_angle,
                    sweep_angle,
                } => {
                    let segs = ((sweep_angle.abs() * radius * viewport.zoom / 14.0).ceil()
                        as usize)
                        .clamp(8, 16);
                    let mut pts = Vec::with_capacity(segs + 1);
                    for s in 0..=segs {
                        let t = s as f32 / segs as f32;
                        let ang = start_angle + sweep_angle * t;
                        let wx = center[0] + radius * ang.cos();
                        let wy = center[1] + radius * ang.sin();
                        pts.push(viewport.world_to_screen([wx, wy], rect));
                    }
                    painter.add(Shape::line(pts, stroke));
                }
            }
        }
    }

    // 2. NODES PASS — layer Unallocated, then Removed, then Previous, then NewThisStep.
    let mut unalloc_indices = Vec::new();
    let mut removed_indices = Vec::new();
    let mut prev_indices = Vec::new();
    let mut new_indices = Vec::new();
    let mut label_candidates: Vec<(usize, NodeVisualState)> = Vec::new();

    for (idx, node) in graph.nodes.iter().enumerate() {
        if !vis.contains(node.x, node.y) {
            continue;
        }
        let state = diff.node_states[idx];
        match state {
            NodeVisualState::Unallocated => unalloc_indices.push(idx),
            NodeVisualState::RemovedThisStep => removed_indices.push(idx),
            NodeVisualState::PreviousStep => prev_indices.push(idx),
            NodeVisualState::NewThisStep { .. } => new_indices.push(idx),
        }
    }

    for bucket in [
        &unalloc_indices,
        &removed_indices,
        &prev_indices,
        &new_indices,
    ] {
        for &idx in bucket {
            let node = &graph.nodes[idx];
            let state = diff.node_states[idx];
            let is_live = diff.is_live_allocated[idx];
            let is_primary_next = diff.primary_next_node == Some(idx);
            let is_frontier = diff.is_next_frontier[idx];
            let is_hovered = hovered_idx == Some(idx);
            let is_selected = selected_idx == Some(idx);
            let is_focused = focus_idx == Some(idx) || search_matches.contains(&idx);
            let center = viewport.world_to_screen([node.x, node.y], rect);
            let mut radius = node_screen_radius(node.kind, viewport.zoom);
            if matches!(state, NodeVisualState::NewThisStep { .. }) {
                radius = radius.max(7.0);
            }

            let (fill, stroke) = match state {
                NodeVisualState::Unallocated => (BG_ELEVATED, Stroke::new(1.2, BORDER_STRONG)),
                NodeVisualState::PreviousStep => (GOLD_SOFT, Stroke::new(2.2, GOLD)),
                NodeVisualState::NewThisStep { .. } => (BRAND, Stroke::new(2.2, INK)),
                NodeVisualState::RemovedThisStep => (RED_SOFT, Stroke::new(2.4, RED)),
            };

            if is_live {
                painter.circle_stroke(center, radius + 4.5, Stroke::new(2.6, GREEN));
            }
            if is_primary_next || is_frontier {
                painter.circle_stroke(center, radius + 5.5, Stroke::new(2.0, CYAN));
                if is_primary_next {
                    painter.circle_stroke(
                        center,
                        radius + 8.0,
                        Stroke::new(1.2, Color32::from_rgba_unmultiplied(0x00, 0xE5, 0xFF, 165)),
                    );
                }
            }
            if is_selected {
                painter.circle_stroke(
                    center,
                    radius + if is_frontier { 10.5 } else { 6.5 },
                    Stroke::new(2.2, INK),
                );
            } else if is_focused || is_hovered {
                painter.circle_stroke(
                    center,
                    radius + if is_live || is_frontier { 9.5 } else { 5.0 },
                    Stroke::new(2.2, CYAN),
                );
            }

            match node.kind {
                NodeKind::Keystone => {
                    let poly = octagon_points(center, radius * 1.15);
                    painter.add(Shape::convex_polygon(poly.clone(), fill, stroke));
                    painter.add(Shape::closed_line(poly, stroke));
                }
                NodeKind::Jewel => {
                    let jewel_rect = Rect::from_center_size(center, Vec2::splat(radius * 1.8));
                    painter.rect_filled(jewel_rect, CornerRadius::same(2), fill);
                    painter.rect_stroke(
                        jewel_rect,
                        CornerRadius::same(2),
                        stroke,
                        StrokeKind::Outside,
                    );
                }
                NodeKind::Notable => {
                    painter.circle_filled(center, radius, fill);
                    painter.circle_stroke(center, radius, stroke);
                    if !matches!(state, NodeVisualState::Unallocated) {
                        painter.circle_stroke(
                            center,
                            (radius - 3.0).max(2.0),
                            Stroke::new(1.0, BG_VOID),
                        );
                    }
                }
                NodeKind::Start | NodeKind::Small | NodeKind::Ascendancy => {
                    painter.circle_filled(center, radius, fill);
                    painter.circle_stroke(center, radius, stroke);
                }
            }

            // Selectable +5 Attribute badge (`S`/`D`/`I`/`?`) on live-allocated attribute nodes (`ADR-0006`).
            if node.is_attribute && is_live {
                let (glyph, col) = match attr_picks.get(&node.skill_id) {
                    Some(AttributeChoice::Str) => ("S", ATTR_STR_COL),
                    Some(AttributeChoice::Dex) => ("D", ATTR_DEX_COL),
                    Some(AttributeChoice::Int) => ("I", ATTR_INT_COL),
                    None => ("?", GOLD_TXT),
                };
                let font_size = if radius >= 8.5 { 10.0 } else { 8.5 };
                painter.circle_filled(center, (radius - 1.0).max(4.5), BG_VOID);
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    glyph,
                    FontId::monospace(font_size),
                    col,
                );
            } else if let NodeVisualState::NewThisStep { order } = state {
                let font_size = if radius >= 9.0 { 10.0 } else { 8.5 };
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    order.to_string(),
                    FontId::monospace(font_size),
                    BG_VOID,
                );
            }

            let show_label = is_focused
                || (!matches!(state, NodeVisualState::Unallocated)
                    && matches!(node.kind, NodeKind::Keystone | NodeKind::Notable)
                    && viewport.zoom >= 0.055);
            if show_label {
                label_candidates.push((idx, state));
            }
        }
    }

    // 3. ADAPTIVE LABELS PASS.
    for &(idx, state) in &label_candidates {
        let node = &graph.nodes[idx];
        let (eff_name, _) = graph.effective_node(idx, &diff.base_class, diff.ascendancy.as_deref());
        if eff_name.is_empty() {
            continue;
        }
        let center = viewport.world_to_screen([node.x, node.y], rect);
        let radius = node_screen_radius(node.kind, viewport.zoom);
        let label_pos = pos2(center.x, center.y - radius - 10.0);
        let fg = match state {
            NodeVisualState::NewThisStep { .. } => BRAND,
            NodeVisualState::PreviousStep => GOLD,
            NodeVisualState::RemovedThisStep => RED,
            NodeVisualState::Unallocated => CYAN,
        };
        let galley = painter.layout_no_wrap(eff_name.to_string(), FontId::proportional(10.5), fg);
        let pill = Rect::from_center_size(label_pos, galley.size() + vec2(8.0, 4.0));
        if rect.intersects(pill) {
            painter.rect_filled(
                pill,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(0x0B, 0x10, 0x1A, 228),
            );
            painter.rect_stroke(
                pill,
                CornerRadius::same(3),
                Stroke::new(1.0, fg),
                StrokeKind::Inside,
            );
            painter.galley(pill.min + vec2(4.0, 2.0), galley, fg);
        }
    }

    // 3b. STRICTLY ONE `NEXT` badge driven solely by `diff.primary_next_node` (`03-Design.md`).
    if let Some(primary_idx) = diff.primary_next_node {
        let node = &graph.nodes[primary_idx];
        if vis.contains(node.x, node.y) {
            let center = viewport.world_to_screen([node.x, node.y], rect);
            let radius = node_screen_radius(node.kind, viewport.zoom).max(7.0);
            let has_label_above = label_candidates.iter().any(|(i, _)| *i == primary_idx);
            let y_offset = if has_label_above {
                radius + 28.0
            } else {
                radius + 16.0
            };
            let badge_center = pos2(center.x, center.y - y_offset);
            let next_galley =
                painter.layout_no_wrap("NEXT".to_string(), FontId::monospace(9.5), CYAN);
            let badge_rect =
                Rect::from_center_size(badge_center, next_galley.size() + vec2(8.0, 3.0));
            if rect.intersects(badge_rect) {
                painter.rect_filled(badge_rect, CornerRadius::same(2), CYAN_SOFT);
                painter.rect_stroke(
                    badge_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.25, CYAN),
                    StrokeKind::Inside,
                );
                painter.galley(badge_rect.min + vec2(4.0, 1.5), next_galley, CYAN);
            }
        }
    }

    // 4. Clean 3-State Bottom-Left Legend Pill (`Taken` / `Click Next` / `This Bracket`).
    let legend_w = 248.0_f32;
    let legend_h = 28.0_f32;
    let legend_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.bottom() - legend_h - 12.0),
        vec2(legend_w, legend_h),
    );
    painter.rect_filled(
        legend_rect,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(0x08, 0x0C, 0x14, 235),
    );
    painter.rect_stroke(
        legend_rect,
        CornerRadius::same(6),
        Stroke::new(1.0, theme::BORDER_V04),
        StrokeKind::Inside,
    );
    let cy = legend_rect.center().y;
    let mut cx = legend_rect.left() + 16.0;
    for (fill_col, ring_col, label, advance) in [
        (Color32::TRANSPARENT, theme::GREEN_V04, "Taken", 66.0_f32),
        (
            Color32::from_rgb(0x0B, 0x22, 0x30),
            theme::CYAN_V04,
            "Click Next",
            84.0_f32,
        ),
        (
            Color32::from_rgb(0x2A, 0x14, 0x05),
            BRAND,
            "This Bracket",
            80.0_f32,
        ),
    ] {
        let dot_c = pos2(cx, cy);
        if fill_col != Color32::TRANSPARENT {
            painter.circle_filled(dot_c, 4.5, fill_col);
        }
        painter.circle_stroke(dot_c, 4.5, Stroke::new(1.8, ring_col));
        painter.text(
            pos2(cx + 10.0, cy),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.0),
            INK_MUTED,
        );
        cx += advance;
    }
}

fn tree_ghost_btn(ui: &mut Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().size(11.0).color(INK_MUTED))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, theme::BORDER_HI))
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 24.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn node_screen_radius(kind: NodeKind, zoom: f32) -> f32 {
    let base_world = match kind {
        NodeKind::Keystone => 115.0,
        NodeKind::Notable => 86.0,
        NodeKind::Start => 95.0,
        NodeKind::Jewel => 78.0,
        NodeKind::Ascendancy => 64.0,
        NodeKind::Small => 54.0,
    };
    let (min_px, max_px) = match kind {
        NodeKind::Keystone => (8.0, 22.0),
        NodeKind::Notable => (6.5, 17.0),
        NodeKind::Start => (7.0, 18.0),
        NodeKind::Jewel => (6.0, 15.0),
        NodeKind::Ascendancy => (4.5, 13.0),
        NodeKind::Small => (3.5, 11.5),
    };
    (base_world * zoom).clamp(min_px, max_px)
}

fn octagon_points(center: Pos2, radius: f32) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(8);
    for i in 0..8 {
        let angle = std::f32::consts::FRAC_PI_8 + (i as f32) * std::f32::consts::FRAC_PI_4;
        pts.push(pos2(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
    pts
}

fn render_node_hover_tooltip(
    ui: &Ui,
    graph: &PassiveTreeGraph,
    diff: &TreeStepDiff,
    node_idx: usize,
    attr_picks: &BTreeMap<u32, AttributeChoice>,
    attr_hints: &BTreeMap<u32, AttributeChoice>,
) {
    let node = &graph.nodes[node_idx];
    let (eff_name, eff_stats) =
        graph.effective_node(node_idx, &diff.base_class, diff.ascendancy.as_deref());
    let state = diff.node_states[node_idx];
    let is_live = diff.is_live_allocated[node_idx];
    let weapon_set = diff.node_weapon_sets[node_idx];

    Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        egui::Id::unique("passive_tree_node_tooltip"),
        PopupAnchor::Pointer,
    )
    .gap(14.0)
    .show(|ui| {
        ui.set_max_width(340.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(eff_name).strong().size(13.5).color(INK));
            theme::tag_badge(
                ui,
                node.kind.display_name(),
                BRONZE,
                BG_OBSIDIAN,
                BORDER_STRONG,
            );
            if let Some(ws) = weapon_set {
                theme::tag_badge(ui, &format!("WS{ws}"), PURPLE, PURPLE_SOFT, PURPLE);
            }
        });

        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            match state {
                NodeVisualState::NewThisStep { order } => {
                    theme::tag_badge(
                        ui,
                        &format!("NEW THIS STAGE #{order}"),
                        BRAND,
                        BRAND_SOFT,
                        BRAND,
                    );
                }
                NodeVisualState::PreviousStep => {
                    theme::tag_badge(ui, "PREVIOUSLY ALLOCATED", GOLD, GOLD_SOFT, GOLD);
                }
                NodeVisualState::RemovedThisStep => {
                    theme::tag_badge(ui, "RESPEC REMOVED", RED, RED_SOFT, RED);
                }
                NodeVisualState::Unallocated => {
                    theme::tag_badge(ui, "UNALLOCATED", INK_DIM, BG_STAGE, BORDER);
                }
            }
            if is_live {
                theme::tag_badge(ui, "TAKEN", GREEN, GREEN_SOFT, GREEN);
            }
            if diff.primary_next_node == Some(node_idx) {
                theme::tag_badge(ui, "NEXT", CYAN, CYAN_SOFT, CYAN);
            }
            if let Some(asc) = &node.ascendancy {
                theme::tag_badge(ui, asc, CYAN, CYAN_SOFT, CYAN);
            }
        });

        if !eff_stats.is_empty() {
            ui.add_space(4.0);
            for line in eff_stats {
                ui.label(RichText::new(line).size(11.5).color(INK_SECONDARY));
            }
        } else if node.is_attribute {
            ui.add_space(4.0);
            ui.label(
                RichText::new("+5 to any Attribute (Str / Dex / Int)")
                    .size(11.5)
                    .color(INK_SECONDARY),
            );
        }

        // ADR-0006: explicit pick status + quiet hover-only guide color hint (never auto-counted).
        if node.is_attribute {
            let pick_str = match attr_picks.get(&node.skill_id) {
                Some(AttributeChoice::Str) => "Picked: +5 Strength",
                Some(AttributeChoice::Dex) => "Picked: +5 Dexterity",
                Some(AttributeChoice::Int) => "Picked: +5 Intelligence",
                None => "Unpicked (?) — 0 counted until chosen",
            };
            ui.label(RichText::new(pick_str).strong().size(11.0).color(
                if attr_picks.contains_key(&node.skill_id) {
                    GREEN
                } else {
                    GOLD_TXT
                },
            ));
            if let Some(hint) = attr_hints.get(&node.skill_id) {
                let hint_name = match hint {
                    AttributeChoice::Str => "Strength",
                    AttributeChoice::Dex => "Dexterity",
                    AttributeChoice::Int => "Intelligence",
                };
                ui.label(
                    RichText::new(format!(
                        "Guide hint: {hint_name} (not counted until picked)"
                    ))
                    .size(10.5)
                    .color(INK_MUTED),
                );
            }
        }

        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "ID {} ({}) · Click to select · Right-click for path actions",
                node.skill_id, node.string_id
            ))
            .monospace()
            .size(10.0)
            .color(INK_DIM),
        );
    });
}

/// Helper for switching to Tab 2 (`2. Passive Tree`).
pub fn jump_to_passive_tree_tab(app: &mut CompanionApp) {
    app.active_tab = AppTab::PassiveTree;
    app.tree_needs_fit = true;
}

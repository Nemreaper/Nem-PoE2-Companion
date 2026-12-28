//! Offline PoE 2 `1.0` interactive Passive Tree canvas (`Tab 2: 2. Passive Tree`).
//!
//! Renders the embedded vector tree graph (`5,023` nodes, `5,720` undirected edges,
//! skipping the `30` cross-ascendancy jumps) via frustum-culled `egui::Painter`
//! calls with exact PoB2 curved orbit arcs, Obsidian Forge Clarity colors,
//! `effective_node` override labels, hover tooltips, bottom step slider, search,
//! and right-hand `"Click Next"` rail.

use std::collections::{BTreeSet, HashSet};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, PopupAnchor, Pos2, Rect, RichText,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, Tooltip, Ui, Vec2, pos2, vec2,
};
use nem_poe2_core::{
    EdgeGeometry, EdgeVisualState, NodeKind, NodeVisualState, PassiveTreeGraph, SessionEvent,
    StepNodeSummary, TreeHitIndex, TreeStepDiff, WorldRect, load_embedded_tree,
    ordered_cumulative_step_nodes, project_step_diff, search_nodes,
    shortest_connected_path_to_node,
};

use crate::app::{AppTab, CompanionApp};
use crate::theme::{
    self, BG_ELEVATED, BG_OBSIDIAN, BG_STAGE, BG_SURFACE, BG_VOID, BORDER, BORDER_STRONG, BRAND,
    BRAND_SOFT, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GREEN, GREEN_SOFT, INK, INK_DIM,
    INK_MUTED, INK_SECONDARY, PURPLE, PURPLE_SOFT, RED, RED_SOFT,
};

pub const MIN_TREE_ZOOM: f32 = 0.015;
pub const MAX_TREE_ZOOM: f32 = 0.85;
pub const DEFAULT_TREE_ZOOM: f32 = 0.11;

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

/// Renders **`2. Passive Tree`** (`AppTab::PassiveTree`).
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

    // Search matches for cyan ring highlight & Enter jump-to-node.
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
    let mut select_step_request: Option<usize> = None;

    // 1. Clean Solo Camera Preset + Active Bracket Pill + Search Bar (C4: build switcher lives in C1 topbar).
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
                "{act_lbl} · Lv {}–{} (+{} New)",
                bk.min_level, bk.max_level, diff.new_count
            )
        } else {
            format!("{} (+{} New)", diff.step_label, diff.new_count)
        }
    };

    Frame::new()
        .fill(Color32::from_rgb(0x0D, 0x13, 0x20))
        .stroke(Stroke::new(1.0, theme::BORDER_V04))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                if theme::accent_button(
                    ui,
                    "Fit Active Step",
                    Color32::from_rgb(0x7D, 0xE6, 0xFC),
                    Color32::from_rgba_unmultiplied(0x1C, 0xC8, 0xEE, 36),
                    theme::CYAN_V04,
                    true,
                )
                .clicked()
                {
                    camera_action = Some(CameraPreset::ActiveStep);
                }
                if tree_ghost_btn(ui, "Class Start").clicked() {
                    camera_action = Some(CameraPreset::ClassStart);
                }
                if diff.ascendancy_bounds.is_some() && tree_ghost_btn(ui, "Ascendancy").clicked() {
                    camera_action = Some(CameraPreset::Ascendancy);
                }
                if tree_ghost_btn(ui, "Full Tree").clicked() {
                    camera_action = Some(CameraPreset::FullTree);
                }

                ui.add_space(4.0);
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 36))
                    .stroke(Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 102),
                    ))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&bracket_pill_text)
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(Color32::from_rgb(0xFD, 0xBA, 0x74)),
                        );
                    });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if !app.tree_search.is_empty() && ui.small_button("Clear").clicked() {
                        app.tree_search.clear();
                        app.tree_focus_node = None;
                    }
                    let search_width = if ui.available_width() > 210.0 {
                        190.0
                    } else {
                        130.0
                    };
                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut app.tree_search)
                            .desired_width(search_width)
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

    // 2. Main Split Body: Left Interactive Canvas + Bottom Slider | Right "Click Next" Rail.
    let total_avail = ui.available_size();
    let rail_width = if total_avail.x >= 1120.0 {
        285.0
    } else {
        235.0
    };
    let gap = 8.0;
    let left_width = (total_avail.x - rail_width - gap - 6.0).floor().max(300.0);
    let body_height = total_avail.y.max(300.0);
    let slider_bar_height = 42.0;
    let canvas_height = (body_height - slider_bar_height - 6.0).max(220.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        // LEFT: Interactive Canvas + Bottom Step Slider.
        ui.allocate_ui_with_layout(
            vec2(left_width, body_height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let (canvas_rect, canvas_resp) = ui
                    .allocate_exact_size(vec2(left_width, canvas_height), Sense::click_and_drag());

                // Apply auto-fit or camera button preset.
                if let Some(preset) = camera_action {
                    app.tree_needs_fit = false;
                    match preset {
                        CameraPreset::ActiveStep => {
                            app.tree_viewport.fit_world_rect(
                                diff.active_step_bounds,
                                canvas_rect,
                                44.0,
                            );
                        }
                        CameraPreset::ClassStart => {
                            app.tree_viewport.fit_world_rect(
                                diff.class_start_bounds,
                                canvas_rect,
                                40.0,
                            );
                        }
                        CameraPreset::Ascendancy => {
                            if let Some(ab) = diff.ascendancy_bounds {
                                app.tree_viewport.fit_world_rect(ab, canvas_rect, 44.0);
                            }
                        }
                        CameraPreset::FullTree => {
                            app.tree_viewport.fit_world_rect(
                                diff.full_tree_bounds,
                                canvas_rect,
                                24.0,
                            );
                        }
                    }
                } else if app.tree_needs_fit {
                    app.tree_needs_fit = false;
                    app.tree_viewport
                        .fit_world_rect(diff.active_step_bounds, canvas_rect, 44.0);
                }

                // Cursor-anchored scroll-wheel zoom ONLY when canvas is hovered (egui 0.38.1 smooth_scroll_delta.y).
                if canvas_resp.hovered() {
                    let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll_y.abs() > 0.1 {
                        let cursor = ui
                            .input(|i| i.pointer.hover_pos())
                            .unwrap_or_else(|| canvas_rect.center());
                        let factor = (1.0 + scroll_y * 0.0022).clamp(0.75, 1.35);
                        app.tree_viewport.zoom_at(cursor, canvas_rect, factor);
                    }
                }

                // Click-drag pan.
                if canvas_resp.dragged() {
                    app.tree_viewport.pan_screen_delta(canvas_resp.drag_delta());
                }

                // Spatial O(1) hover hit-test.
                let hovered_node_idx = if canvas_resp.hovered() {
                    ui.input(|i| i.pointer.hover_pos()).and_then(|ptr| {
                        let world = app.tree_viewport.screen_to_world(ptr, canvas_rect);
                        let max_world_radius = (26.0 / app.tree_viewport.zoom).clamp(70.0, 420.0);
                        app.cached_hit_index
                            .as_ref()
                            .and_then(|idx| idx.hit_test(graph, world, max_world_radius))
                    })
                } else {
                    None
                };

                // Left-clicking a hovered node selects it in the Selected Node Panel
                // (never silently toggles on blind click).
                if canvas_resp.clicked()
                    && let Some(idx) = hovered_node_idx
                {
                    app.tree_selected_node = Some(idx);
                    app.tree_focus_node = Some(idx);
                }

                // Right-clicking captures the hovered node for the context menu
                // and clears the context-menu target when right-clicking empty space (`F4`).
                if canvas_resp.secondary_clicked() {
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
                    } else {
                        ui.label(
                            RichText::new("Right-click a passive node for path actions")
                                .size(11.5)
                                .color(INK_MUTED),
                        );
                    }
                });

                paint_passive_tree_canvas(
                    ui,
                    canvas_rect,
                    graph,
                    &diff,
                    &app.tree_viewport,
                    hovered_node_idx,
                    app.tree_focus_node,
                    app.tree_selected_node,
                    &search_match_set,
                );

                // Hover tooltip via verified egui 0.38.1 Tooltip::always_open(..., PopupAnchor::Pointer).gap(14.0).
                if let Some(idx) = hovered_node_idx {
                    render_node_hover_tooltip(ui, graph, &diff, idx);
                }

                ui.add_space(6.0);

                // Bottom Step Slider Bar.
                render_bottom_step_slider(
                    ui,
                    left_width,
                    slider_bar_height,
                    app.selected_tree_step_idx,
                    step_count,
                    &diff,
                    &mut select_step_request,
                );
            },
        );

        // RIGHT: "Click Next" + "Previously Allocated" Clarity Rail.
        ui.allocate_ui_with_layout(
            vec2(rail_width, body_height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                Frame::new()
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let inner_rail_w = (rail_width - 24.0).max(150.0);
                        ui.set_min_size(vec2(inner_rail_w, body_height - 18.0));
                        ui.set_max_size(vec2(inner_rail_w, body_height - 18.0));
                        ui.vertical(|ui| {
                            render_click_next_rail(
                                ui,
                                inner_rail_w,
                                graph,
                                &active_build,
                                app.selected_tree_step_idx,
                                &diff,
                                &effective_set,
                                has_manual_overrides,
                                &mut app.tree_viewport,
                                &mut app.tree_focus_node,
                                &mut app.tree_selected_node,
                                &mut app.tree_sync_count_input,
                                &mut app.tree_needs_fit,
                                &mut set_manual_passive,
                                &mut mark_path_skill_ids,
                                &mut sync_count_request,
                                &mut reset_manual_request,
                            );
                        });
                    });
            },
        );
    });

    if let Some((skill_id, taken)) = set_manual_passive {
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
    if let Some(next_step) = select_step_request {
        app.select_tree_step_and_sync_bracket(next_step);
    }
}

#[derive(Debug, Clone, Copy)]
enum CameraPreset {
    ActiveStep,
    ClassStart,
    Ascendancy,
    FullTree,
}

#[allow(clippy::too_many_arguments)]
fn paint_passive_tree_canvas(
    ui: &mut Ui,
    rect: Rect,
    graph: &PassiveTreeGraph,
    diff: &TreeStepDiff,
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
    // Layer order: Unallocated -> Previous (gold) -> NewThisStep (orange).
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

            // Live allocated emerald halo ring renders behind/around node.
            if is_live {
                painter.circle_stroke(center, radius + 4.5, Stroke::new(2.6, GREEN));
            }
            // Bright Cyan double outer highlight ring for immediate Next Up frontier nodes.
            if is_frontier {
                painter.circle_stroke(center, radius + 5.5, Stroke::new(2.0, CYAN));
                painter.circle_stroke(
                    center,
                    radius + 8.0,
                    Stroke::new(1.2, Color32::from_rgba_unmultiplied(0x00, 0xE5, 0xFF, 165)),
                );
            }
            // Selected / search / hover reticle.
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

            // Distinct vector silhouettes per NodeKind.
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

            // BFS order badge inside NEW THIS CHUNK nodes.
            if let NodeVisualState::NewThisStep { order } = state {
                let font_size = if radius >= 9.0 { 10.0 } else { 8.5 };
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    order.to_string(),
                    FontId::monospace(font_size),
                    BG_VOID,
                );
            }

            // Adaptive Label LOD: label allocated/new Keystones & Notables (plus focused/hovered).
            let show_label = is_focused
                || (!matches!(state, NodeVisualState::Unallocated)
                    && matches!(node.kind, NodeKind::Keystone | NodeKind::Notable)
                    && viewport.zoom >= 0.055);
            if show_label {
                label_candidates.push((idx, state));
            }
        }
    }

    // 3. ADAPTIVE LABELS PASS (effective_node with base class per D5).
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

    // 3b. Crisp NEXT badge above the #1 frontier node.
    if let Some(top_frontier) = diff.next_frontier_nodes.first() {
        let node = &graph.nodes[top_frontier.node_idx];
        if vis.contains(node.x, node.y) {
            let center = viewport.world_to_screen([node.x, node.y], rect);
            let radius = node_screen_radius(node.kind, viewport.zoom).max(7.0);
            let has_label_above = label_candidates
                .iter()
                .any(|(i, _)| *i == top_frontier.node_idx);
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

    // 4. Clean 3-State Bottom-Left Legend Pill (C4: Taken / Click Next / This Bracket).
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
    let btn = egui::Button::new(RichText::new(label).strong().size(11.5).color(INK_MUTED))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, theme::BORDER_HI))
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 26.0));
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
                        &format!("NEW THIS CHUNK #{order}"),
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
            if diff.is_next_frontier[node_idx] {
                theme::tag_badge(ui, "NEXT UP", CYAN, CYAN_SOFT, CYAN);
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

fn render_bottom_step_slider(
    ui: &mut Ui,
    width: f32,
    height: f32,
    current_step: usize,
    step_count: usize,
    diff: &TreeStepDiff,
    select_step_request: &mut Option<usize>,
) {
    Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let slider_inner_w = (width - 24.0).max(160.0);
            ui.set_min_size(vec2(slider_inner_w, height - 14.0));
            ui.set_max_width(slider_inner_w);
            ui.horizontal(|ui| {
                let can_prev = current_step > 0;
                let can_next = step_count > 0 && current_step + 1 < step_count;
                if ui
                    .add_enabled(can_prev, egui::Button::new("< Prev"))
                    .clicked()
                {
                    *select_step_request = Some(current_step - 1);
                }

                if step_count > 1 {
                    let mut slider_val = current_step;
                    let slider_w = if width >= 760.0 { 150.0 } else { 96.0 };
                    ui.spacing_mut().slider_width = slider_w;
                    let prev_fill = ui.visuals().widgets.inactive.bg_fill;
                    ui.visuals_mut().widgets.inactive.bg_fill = BG_VOID;
                    let resp = ui.add(
                        egui::Slider::new(&mut slider_val, 0..=(step_count - 1))
                            .show_value(false)
                            .step_by(1.0),
                    );
                    ui.visuals_mut().widgets.inactive.bg_fill = prev_fill;
                    if resp.changed() {
                        *select_step_request = Some(slider_val);
                    }
                }

                if ui
                    .add_enabled(can_next, egui::Button::new("Next >"))
                    .clicked()
                {
                    *select_step_request = Some(current_step + 1);
                }

                let pts_badge_text = format!(
                    "+{} NEW · {} TOTAL PTS",
                    diff.new_count, diff.total_allocated_count
                );
                let respec_badge_text =
                    (diff.removed_count > 0).then(|| format!("-{} RESPEC", diff.removed_count));
                let badge_reserve = if respec_badge_text.is_some() {
                    275.0
                } else {
                    185.0
                };
                let label_w = (ui.available_width() - badge_reserve).max(72.0);
                ui.allocate_ui_with_layout(
                    vec2(label_w, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(label_w);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&diff.step_label)
                                    .strong()
                                    .size(12.0)
                                    .color(INK),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&diff.step_label);
                    },
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::tag_badge(ui, &pts_badge_text, BRAND, BRAND_SOFT, BRAND);
                    if let Some(respec_txt) = &respec_badge_text {
                        theme::tag_badge(ui, respec_txt, RED, RED_SOFT, RED);
                    }
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_click_next_rail(
    ui: &mut Ui,
    inner_rail_w: f32,
    graph: &PassiveTreeGraph,
    active_build: &nem_poe2_core::BuildPack,
    step_idx: usize,
    diff: &TreeStepDiff,
    effective_set: &BTreeSet<u32>,
    has_manual_overrides: bool,
    viewport: &mut TreeViewport,
    focus_node: &mut Option<usize>,
    selected_node: &mut Option<usize>,
    sync_count_input: &mut String,
    needs_fit: &mut bool,
    set_manual_passive: &mut Option<(u32, bool)>,
    mark_path_skill_ids: &mut Option<Vec<u32>>,
    sync_count_request: &mut Option<usize>,
    reset_manual_request: &mut bool,
) {
    let taken_in_new = diff
        .ordered_new_nodes
        .iter()
        .filter(|n| n.is_live_allocated)
        .count();
    let taken_in_prev = diff
        .previous_nodes
        .iter()
        .filter(|n| n.is_live_allocated)
        .count();
    let total_taken = taken_in_new + taken_in_prev;

    ui.set_max_width(inner_rail_w);
    ui.allocate_ui_with_layout(
        vec2(inner_rail_w, 22.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            theme::card_heading(ui, &format!("Click Next (+{})", diff.new_count));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::tag_badge(
                    ui,
                    &format!("{total_taken}/{} taken", diff.total_allocated_count),
                    GREEN,
                    GREEN_SOFT,
                    GREEN,
                );
            });
        },
    );
    ui.allocate_ui_with_layout(
        vec2(inner_rail_w, 16.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(
                RichText::new(format!(
                    "{taken_in_new}/{} in step · {} Next Up",
                    diff.new_count,
                    diff.next_frontier_nodes.len()
                ))
                .monospace()
                .size(10.0)
                .color(INK_DIM),
            );
        },
    );
    ui.add_space(4.0);

    // Quick 1-click Next Up frontier jump button so the #1 next passive is always
    // one click away even when earlier steps have unallocated nodes below the fold.
    if let Some(top_next) = diff.next_frontier_nodes.first() {
        let next_btn_w = (inner_rail_w - 2.0).max(140.0);
        let resp = Frame::new()
            .fill(CYAN_SOFT)
            .stroke(Stroke::new(1.0, CYAN))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(6, 4))
            .show(ui, |ui| {
                let inner_w = (next_btn_w - 14.0).max(110.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(
                        RichText::new("NEXT")
                            .monospace()
                            .strong()
                            .size(9.5)
                            .color(CYAN),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(&top_next.name).strong().size(11.0).color(INK),
                        )
                        .truncate(),
                    );
                });
            })
            .response
            .interact(Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Jump camera to the #1 Next Up frontier passive");
        if resp.clicked() {
            let n = &graph.nodes[top_next.node_idx];
            viewport.focus_world_point([n.x, n.y], 0.22);
            *focus_node = Some(top_next.node_idx);
            *selected_node = Some(top_next.node_idx);
            *needs_fit = false;
        }
        ui.add_space(4.0);
    }

    // Sync Count + Reset Manual rail controls (strictly bounded within inner_rail_w).
    Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            let sync_inner_w = (inner_rail_w - 16.0).max(130.0);
            ui.set_width(sync_inner_w);
            ui.set_max_width(sync_inner_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = vec2(5.0, 2.0);
                ui.spacing_mut().interact_size = vec2(24.0, 20.0);
                ui.label(
                    RichText::new("Sync:")
                        .monospace()
                        .size(10.0)
                        .color(INK_MUTED),
                );
                let edit_resp = ui.add(
                    egui::TextEdit::singleline(sync_count_input)
                        .desired_width(34.0)
                        .font(FontId::monospace(10.5))
                        .hint_text(format!("{total_taken}")),
                );
                let parsed_count = sync_count_input.trim().parse::<usize>().ok();
                let sync_clicked = ui
                    .add_enabled(parsed_count.is_some(), egui::Button::new("Sync").small())
                    .on_hover_text("Mark the first N connected passives in this step as taken")
                    .clicked();
                let enter_pressed =
                    edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (sync_clicked || enter_pressed)
                    && let Some(cnt) = parsed_count
                {
                    *sync_count_request = Some(cnt);
                }
                let reset_label = if sync_inner_w >= 210.0 {
                    "Reset Manual"
                } else {
                    "Reset"
                };
                if ui
                    .add_enabled(has_manual_overrides, egui::Button::new(reset_label).small())
                    .on_hover_text("Clear manual passive overrides and restore Client.txt history")
                    .clicked()
                {
                    *reset_manual_request = true;
                }
            });
        });
    ui.add_space(4.0);

    // Selected Node Panel (1-click Toggle Taken + Mark Path Taken up to Here).
    if let Some(sel_idx) = *selected_node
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
                active_build,
                step_idx,
                effective_set,
                node.skill_id,
            )
        } else {
            Vec::new()
        };

        Frame::new()
            .fill(BG_OBSIDIAN)
            .stroke(Stroke::new(1.25, CYAN))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(6, 5))
            .show(ui, |ui| {
                let sel_w = (inner_rail_w - 16.0).max(130.0);
                ui.set_width(sel_w);
                ui.set_max_width(sel_w);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    let close_w = 20.0;
                    let title_w = (sel_w - close_w - 4.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        vec2(title_w, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(title_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(eff_name).strong().size(11.5).color(INK),
                                )
                                .truncate(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            *selected_node = None;
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    theme::tag_badge(
                        ui,
                        node.kind.display_name(),
                        BRONZE,
                        BG_STAGE,
                        BORDER_STRONG,
                    );
                    if is_taken {
                        theme::tag_badge(ui, "TAKEN", GREEN, GREEN_SOFT, GREEN);
                    } else if diff.is_next_frontier[sel_idx] {
                        theme::tag_badge(ui, "NEXT UP", CYAN, CYAN_SOFT, CYAN);
                    } else {
                        theme::tag_badge(ui, "UNALLOCATED", INK_DIM, BG_STAGE, BORDER);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui
                        .small_button(if is_taken {
                            "Unmark Taken"
                        } else {
                            "Toggle Taken"
                        })
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *set_manual_passive = Some((node.skill_id, !is_taken));
                    }
                    if !path_ids.is_empty() {
                        let path_btn_label = format!("Mark Path Taken (+{})", path_ids.len());
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(path_btn_label)
                                        .size(10.5)
                                        .strong()
                                        .color(CYAN),
                                )
                                .fill(CYAN_SOFT)
                                .stroke(Stroke::new(1.0, CYAN))
                                .corner_radius(CornerRadius::same(2)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(
                                "Mark the shortest connected path up to this node as taken",
                            )
                            .clicked()
                        {
                            *mark_path_skill_ids = Some(path_ids);
                        }
                    }
                });
            });
        ui.add_space(4.0);
    }

    // Compute and cap row width ONCE before the loop, reserving vertical scrollbar
    // width (14px) and row Frame horizontal padding (12px) so zero rows or labels
    // ever overflow the rail's right edge at either 1280x820 or 960x600.
    let row_outer_w = (inner_rail_w - 14.0).max(140.0);
    let row_inner_w = (row_outer_w - 12.0).max(120.0);

    ScrollArea::vertical()
        .id_salt("passive_tree_click_next_scroll")
        .max_width(inner_rail_w)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(row_outer_w);
            ui.spacing_mut().item_spacing.y = 4.0;

            if diff.ordered_new_nodes.is_empty() {
                theme::plate_frame(BORDER).show(ui, |ui| {
                    ui.set_width(row_inner_w);
                    ui.set_max_width(row_inner_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new("No new passives added in this step.")
                                .size(11.5)
                                .color(INK_MUTED),
                        )
                        .wrap(),
                    );
                });
            } else {
                for item in &diff.ordered_new_nodes {
                    render_rail_node_row(
                        ui,
                        row_inner_w,
                        graph,
                        item,
                        true,
                        diff.is_next_frontier[item.node_idx],
                        viewport,
                        focus_node,
                        selected_node,
                        needs_fit,
                        set_manual_passive,
                    );
                }
            }

            if !diff.removed_nodes.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("RESPEC REMOVED ({})", diff.removed_nodes.len()))
                        .monospace()
                        .strong()
                        .size(10.5)
                        .color(RED),
                );
                for item in &diff.removed_nodes {
                    let node = &graph.nodes[item.node_idx];
                    let badge_w = 54.0_f32;
                    let gap = 4.0_f32;
                    let name_w = (row_inner_w - badge_w - gap).max(48.0);
                    let resp = Frame::new()
                        .fill(RED_SOFT)
                        .stroke(Stroke::new(1.0, RED))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::symmetric(6, 4))
                        .show(ui, |ui| {
                            ui.set_width(row_inner_w);
                            ui.set_max_width(row_inner_w);
                            ui.allocate_ui_with_layout(
                                vec2(row_inner_w, 18.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    ui.allocate_ui_with_layout(
                                        vec2(name_w, 18.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_max_width(name_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&item.name).size(11.5).color(INK),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        vec2(badge_w, 18.0),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.set_max_width(badge_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(item.kind.display_name())
                                                        .monospace()
                                                        .size(9.5)
                                                        .color(RED),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                },
                            );
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        viewport.focus_world_point([node.x, node.y], 0.22);
                        *focus_node = Some(item.node_idx);
                        *selected_node = Some(item.node_idx);
                        *needs_fit = false;
                    }
                }
            }

            if !diff.previous_nodes.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "PREVIOUSLY ALLOCATED ({})",
                        diff.previous_nodes.len()
                    ))
                    .monospace()
                    .strong()
                    .size(10.5)
                    .color(GOLD),
                );
                for item in &diff.previous_nodes {
                    render_rail_node_row(
                        ui,
                        row_inner_w,
                        graph,
                        item,
                        false,
                        diff.is_next_frontier[item.node_idx],
                        viewport,
                        focus_node,
                        selected_node,
                        needs_fit,
                        set_manual_passive,
                    );
                }
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn render_rail_node_row(
    ui: &mut Ui,
    row_inner_w: f32,
    graph: &PassiveTreeGraph,
    item: &StepNodeSummary,
    is_new: bool,
    is_next_frontier: bool,
    viewport: &mut TreeViewport,
    focus_node: &mut Option<usize>,
    selected_node: &mut Option<usize>,
    needs_fit: &mut bool,
    set_manual_passive: &mut Option<(u32, bool)>,
) {
    let is_focused = *focus_node == Some(item.node_idx) || *selected_node == Some(item.node_idx);
    let border = if is_focused {
        CYAN
    } else if item.is_live_allocated {
        GREEN
    } else if is_next_frontier {
        CYAN
    } else if is_new {
        BRAND
    } else {
        BORDER
    };
    let bg = if is_focused { BG_SURFACE } else { BG_OBSIDIAN };

    let has_kind_badge = matches!(item.kind, NodeKind::Keystone | NodeKind::Notable);
    let has_ws_badge = item.weapon_set.is_some();
    let next_badge_w = if is_next_frontier { 30.0_f32 } else { 0.0_f32 };
    let kind_ws_w = match (has_kind_badge, has_ws_badge) {
        (true, true) => 76.0_f32,
        (true, false) => 48.0_f32,
        (false, true) => 26.0_f32,
        (false, false) => 0.0_f32,
    };
    let badge_w = next_badge_w + kind_ws_w;
    let checkbox_w = 18.0_f32;
    let order_w = if is_new { 24.0_f32 } else { 0.0_f32 };
    let gap = 4.0_f32;
    let slot_count = 2 + usize::from(is_new) + usize::from(badge_w > 0.0);
    let total_gaps = gap * (slot_count - 1) as f32;
    let name_w = (row_inner_w - checkbox_w - order_w - badge_w - total_gaps).max(36.0);

    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(row_inner_w);
            ui.set_max_width(row_inner_w);
            ui.allocate_ui_with_layout(
                vec2(row_inner_w, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.spacing_mut().interact_size = vec2(16.0, 16.0);
                    ui.spacing_mut().icon_width = 14.0;

                    ui.allocate_ui_with_layout(
                        vec2(checkbox_w, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let mut live = item.is_live_allocated;
                            if ui.checkbox(&mut live, "").changed() {
                                *set_manual_passive = Some((item.skill_id, live));
                            }
                        },
                    );

                    if is_new {
                        ui.allocate_ui_with_layout(
                            vec2(order_w, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_max_width(order_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("#{}", item.order))
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(BRAND),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    }

                    let name_color = match item.kind {
                        NodeKind::Keystone | NodeKind::Notable => INK,
                        _ => INK_SECONDARY,
                    };
                    let name_resp = ui
                        .allocate_ui_with_layout(
                            vec2(name_w, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_max_width(name_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&item.name).size(11.5).color(name_color),
                                    )
                                    .truncate()
                                    .sense(Sense::click()),
                                )
                            },
                        )
                        .inner
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if name_resp.clicked() {
                        let n = &graph.nodes[item.node_idx];
                        viewport.focus_world_point([n.x, n.y], 0.22);
                        *focus_node = Some(item.node_idx);
                        *selected_node = Some(item.node_idx);
                        *needs_fit = false;
                    }

                    if badge_w > 0.0 {
                        ui.allocate_ui_with_layout(
                            vec2(badge_w, 18.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.set_max_width(badge_w);
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if is_next_frontier {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("NEXT")
                                                .monospace()
                                                .strong()
                                                .size(9.5)
                                                .color(CYAN),
                                        )
                                        .truncate(),
                                    );
                                }
                                if has_kind_badge {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(item.kind.display_name())
                                                .monospace()
                                                .size(9.5)
                                                .color(if is_new { GOLD } else { INK_DIM }),
                                        )
                                        .truncate(),
                                    );
                                }
                                if let Some(ws) = item.weapon_set {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("WS{ws}"))
                                                .monospace()
                                                .size(9.5)
                                                .color(PURPLE),
                                        )
                                        .truncate(),
                                    );
                                }
                            },
                        );
                    }
                },
            );
        });
}

/// Helper for switching to Tab 2 from Tab 1 (`Open Passive Tree` button).
pub fn jump_to_passive_tree_tab(app: &mut CompanionApp) {
    app.active_tab = AppTab::PassiveTree;
    app.tree_needs_fit = true;
}

//! Offline PoE 2 `1.0` interactive Passive Tree canvas (`Tab 2: 2. Passive Tree`,
//! Round 4 Nem-Obsidian Orange redesign):
//! - Grouped `48px` toolbar (`Fit Step | Class Start | Ascendancy | Full Tree`
//!   segmented bar | `Act N · Lv X–Y · A/B pts` + progress bar | `Sync`, `Reset Manual`,
//!   search, `Notables`, `Hide/Show +5 picks`)
//! - Pure neutral obsidian tree field (`#090909` canvas, `#242424`/`#3A3A3A` unallocated
//!   edges/nodes, ZERO navy blue)
//! - Solid green taken edges vs dashed `#FF6A00` planned bracket edges vs solid `4px`
//!   orange NEXT segment
//! - Collision-free Notable/Keystone callouts with `>= 10px` clearance + leader lines
//! - Recessed circular obsidian Ascendancy medallion (`r` scaled cleanly)
//! - Strictly ONE `NEXT` orange badge (`diff.primary_next_node`)
//! - Bottom-right `- | 100% | +` interactive zoom pill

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
    self, ATTR_DEX, ATTR_INT, ATTR_STR, BG_ELEVATED, BG_INPUT, BG_OBSIDIAN, BG_PLATE, BG_STAGE,
    BG_SURFACE, BG_VOID, BG_WELL, BORDER, BORDER_STRONG, BORDER_SUBTLE, BRAND, BRAND_BORDER,
    BRAND_SOFT, BRAND_TEXT_LIGHT, BRONZE, CYAN, CYAN_SOFT, GOLD, GOLD_SOFT, GOLD_TXT, GREEN,
    GREEN_SOFT, INK, INK_BODY, INK_DIM, INK_MUTED, INK_ON_BRAND, INK_SECONDARY, PURPLE,
    PURPLE_SOFT, RED, RED_SOFT, body, mono, monob, semi,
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

/// Renders **`2. Passive Tree`** (`AppTab::PassiveTree`) in Round 4 Nem-Obsidian Orange.
pub fn render_passive_tree_tab(app: &mut CompanionApp, ui: &mut Ui) {
    let graph = match load_embedded_tree() {
        Ok(g) => g,
        Err(err) => {
            theme::card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Could not load embedded PoE 2 1.0 tree graph: {err}"
                    ))
                    .font(semi(14.0))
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
    let prog_frac = if diff.total_allocated_count == 0 {
        0.0
    } else {
        (taken_total as f32 / diff.total_allocated_count as f32).clamp(0.0, 1.0)
    };

    let avail_w = ui.available_width().floor().max(260.0);
    let avail_h = ui.available_height().floor().max(280.0);
    let compact_bar = avail_w < 1080.0;

    // Outer Obsidian Panel Frame (`#161616` chrome border wrapping toolbar + `#090909` BG_VOID canvas).
    Frame::new()
        .fill(BG_PLATE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let inner_w = (avail_w - 2.0).max(240.0);
            let inner_h = (avail_h - 2.0).max(260.0);
            ui.set_min_size(vec2(inner_w, inner_h));
            ui.set_max_size(vec2(inner_w, inner_h));
            ui.spacing_mut().item_spacing.y = 0.0;

            // 1. Grouped `48px` Obsidian Top Toolbar (`#161616`, `1px` bottom `#2D2D2D`).
            let toolbar_resp = Frame::new()
                .fill(BG_PLATE)
                .corner_radius(CornerRadius {
                    nw: 9,
                    ne: 9,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    let tw = (inner_w - 24.0).max(200.0);
                    ui.set_width(tw);
                    ui.set_max_width(tw);
                    ui.set_min_height(32.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 5.0);

                        // Grouped Segmented Camera Bar (`Fit Step | Class Start | Ascendancy | Full Tree`).
                        Frame::new()
                            .fill(BG_VOID)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    if tree_seg_btn(
                                        ui,
                                        if compact_bar { "Fit" } else { "Fit Step" },
                                        app.tree_active_preset == 0,
                                    ) {
                                        app.tree_active_preset = 0;
                                        camera_action = Some(CameraPreset::ActiveStep);
                                    }
                                    if tree_seg_btn(
                                        ui,
                                        if compact_bar { "Start" } else { "Class Start" },
                                        app.tree_active_preset == 1,
                                    ) {
                                        app.tree_active_preset = 1;
                                        camera_action = Some(CameraPreset::ClassStart);
                                    }
                                    if diff.ascendancy_bounds.is_some()
                                        && tree_seg_btn(
                                            ui,
                                            if compact_bar { "Asc" } else { "Ascendancy" },
                                            app.tree_active_preset == 2,
                                        )
                                    {
                                        app.tree_active_preset = 2;
                                        camera_action = Some(CameraPreset::Ascendancy);
                                    }
                                    if tree_seg_btn(
                                        ui,
                                        if compact_bar { "Full" } else { "Full Tree" },
                                        app.tree_active_preset == 3,
                                    ) {
                                        app.tree_active_preset = 3;
                                        camera_action = Some(CameraPreset::FullTree);
                                    }
                                });
                            });

                        // 1px vertical toolbar divider.
                        let (div1, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
                        ui.painter().line_segment(
                            [div1.center_top(), div1.center_bottom()],
                            Stroke::new(1.0, BORDER),
                        );

                        // Stage progress readout + inline orange progress bar.
                        ui.label(RichText::new(&bracket_pill_text).font(monob(13.0)).color(INK));
                        if !compact_bar {
                            let (prog_r, _) =
                                ui.allocate_exact_size(vec2(92.0, 5.0), Sense::hover());
                            ui.painter()
                                .rect_filled(prog_r, CornerRadius::same(3), BG_VOID);
                            if prog_frac > 0.0 {
                                let fill_r = Rect::from_min_size(
                                    prog_r.min,
                                    vec2(prog_r.width() * prog_frac, prog_r.height()),
                                );
                                ui.painter()
                                    .rect_filled(fill_r, CornerRadius::same(3), BRAND);
                            }
                        }

                        // 1px divider before Sync / Reset Manual.
                        let (div2, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
                        ui.painter().line_segment(
                            [div2.center_top(), div2.center_bottom()],
                            Stroke::new(1.0, BORDER),
                        );

                        ui.add(
                            egui::TextEdit::singleline(&mut app.tree_sync_count_input)
                                .desired_width(38.0)
                                .font(mono(12.0))
                                .hint_text(format!("{taken_total}")),
                        );
                        let parsed_sync = app.tree_sync_count_input.trim().parse::<usize>().ok();
                        if theme::obsidian_button(ui, "Sync", 28.0, parsed_sync.is_some())
                            .on_hover_text(
                                "Mark the first N connected passives in this stage as taken",
                            )
                            .clicked()
                            && let Some(cnt) = parsed_sync
                        {
                            sync_count_request = Some(cnt);
                        }
                        if has_manual_overrides
                            && theme::obsidian_button(ui, "Reset Manual", 28.0, true)
                                .on_hover_text(
                                    "Clear manual passive overrides and restore Client.txt history",
                                )
                                .clicked()
                        {
                            reset_manual_request = true;
                        }

                        // Search + Notables + Hide/Show +5 picks (N).
                        let search_w = if compact_bar { 108.0 } else { 176.0 };
                        let search_resp = ui.add(
                            egui::TextEdit::singleline(&mut app.tree_search)
                                .font(body(13.0))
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
                        if !app.tree_search.is_empty() && ui.small_button("×").clicked() {
                            app.tree_search.clear();
                            app.tree_focus_node = None;
                        }

                        let notables_lbl = format!("Notables ({})", stage_notables.len());
                        let not_btn = egui::Button::new(
                            RichText::new(&notables_lbl).font(semi(12.0)).color(
                                if app.tree_notables_hud_open {
                                    BRAND_TEXT_LIGHT
                                } else {
                                    INK_BODY
                                },
                            ),
                        )
                        .fill(if app.tree_notables_hud_open {
                            BRAND_SOFT
                        } else {
                            BG_ELEVATED
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if app.tree_notables_hud_open {
                                BRAND_BORDER
                            } else {
                                BORDER_STRONG
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(0.0, 28.0));
                        if ui
                            .add(not_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            app.tree_notables_hud_open = !app.tree_notables_hud_open;
                        }

                        let attr_hud_lbl = if compact_bar {
                            if unpicked_attr_count > 0 {
                                format!(
                                    "{} +5 ({unpicked_attr_count})",
                                    if app.tree_attr_hud_expanded {
                                        "Hide"
                                    } else {
                                        "Show"
                                    }
                                )
                            } else {
                                format!(
                                    "{} +5",
                                    if app.tree_attr_hud_expanded {
                                        "Hide"
                                    } else {
                                        "Show"
                                    }
                                )
                            }
                        } else if unpicked_attr_count > 0 {
                            format!(
                                "{} +5 picks ({unpicked_attr_count})",
                                if app.tree_attr_hud_expanded {
                                    "Hide"
                                } else {
                                    "Show"
                                }
                            )
                        } else {
                            format!(
                                "{} +5 picks",
                                if app.tree_attr_hud_expanded {
                                    "Hide"
                                } else {
                                    "Show"
                                }
                            )
                        };
                        let attr_btn = egui::Button::new(
                            RichText::new(&attr_hud_lbl).font(semi(12.0)).color(
                                if app.tree_attr_hud_expanded {
                                    BRAND_TEXT_LIGHT
                                } else {
                                    INK_BODY
                                },
                            ),
                        )
                        .fill(if app.tree_attr_hud_expanded {
                            BRAND_SOFT
                        } else {
                            BG_ELEVATED
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if app.tree_attr_hud_expanded {
                                BRAND_BORDER
                            } else {
                                BORDER_STRONG
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(0.0, 28.0));
                        if ui
                            .add(attr_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            app.tree_attr_hud_expanded = !app.tree_attr_hud_expanded;
                        }
                    });
                })
                .response;

            let (tb_div, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
            ui.painter().line_segment(
                [tb_div.left_center(), tb_div.right_center()],
                Stroke::new(1.0, BORDER),
            );

            // 2. Full-Area Interactive Passive Tree Canvas (`#090909` pure obsidian void).
            let canvas_h = (inner_h - toolbar_resp.rect.height() - 1.0).max(200.0);
            let canvas_size = vec2(inner_w, canvas_h);
            let (canvas_rect, canvas_resp) =
                ui.allocate_exact_size(canvas_size, Sense::click_and_drag());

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
                            48.0,
                        );
                    }
                    CameraPreset::ClassStart => {
                        app.tree_viewport
                            .fit_world_rect(diff.class_start_bounds, canvas_rect, 44.0);
                    }
                    CameraPreset::Ascendancy => {
                        if let Some(ab) = diff.ascendancy_bounds {
                            app.tree_viewport.fit_world_rect(ab, canvas_rect, 48.0);
                        }
                    }
                    CameraPreset::FullTree => {
                        app.tree_viewport
                            .fit_world_rect(diff.full_tree_bounds, canvas_rect, 28.0);
                    }
                }
            } else if app.tree_needs_fit {
                app.tree_needs_fit = false;
                app.tree_viewport
                    .fit_world_rect(active_step_fit_bounds(graph, &diff), canvas_rect, 48.0);
            }

            let pointer_pos = ui.input(|i| i.pointer.hover_pos());
            let top_right_hud_zone = if app.tree_attr_hud_expanded || app.tree_notables_hud_open {
                Rect::from_min_max(
                    pos2(canvas_rect.right() - 274.0, canvas_rect.top()),
                    pos2(canvas_rect.right(), canvas_rect.top() + 360.0),
                )
            } else {
                Rect::NOTHING
            };
            let zoom_pill_rect = Rect::from_min_max(
                pos2(canvas_rect.right() - 124.0, canvas_rect.bottom() - 44.0),
                pos2(canvas_rect.right() - 12.0, canvas_rect.bottom() - 12.0),
            );
            let pointer_in_overlay = pointer_pos
                .is_some_and(|p| top_right_hud_zone.contains(p) || zoom_pill_rect.contains(p));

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
                    ui.label(RichText::new(eff_name).font(semi(13.0)).color(INK));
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
                                .font(body(12.0))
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
                            .font(body(12.0))
                            .color(INK_MUTED),
                    );
                }
            });

            // Paint Pure Obsidian Passive Tree + Dashed Orange Planned / Solid Green Taken / Solid 4px NEXT + Collision-Free Callouts!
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
                let empty_jewels = BTreeMap::new();
                let step_jewels = active_build
                    .tree_steps
                    .get(app.selected_tree_step_idx)
                    .map(|s| &s.socketed_jewels)
                    .unwrap_or(&empty_jewels);
                render_node_hover_tooltip(
                    ui,
                    graph,
                    &diff,
                    idx,
                    &attr_picks,
                    &active_build.recommended_attribute_hints,
                    step_jewels,
                );
            }

            // 3. Top-Right Collapsible Floating `+5 ATTRIBUTES` & `STAGE NOTABLES` Overlays.
            if app.tree_attr_hud_expanded || app.tree_notables_hud_open {
                let overlay_w = 262.0_f32.min((canvas_rect.width() - 28.0).max(200.0));
                let overlay_rect = Rect::from_min_max(
                    pos2(
                        canvas_rect.right() - overlay_w - 12.0,
                        canvas_rect.top() + 12.0,
                    ),
                    pos2(
                        canvas_rect.right() - 12.0,
                        (canvas_rect.bottom() - 56.0).max(canvas_rect.top() + 90.0),
                    ),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(overlay_rect), |ui| {
                    ui.set_clip_rect(overlay_rect.intersect(ui.clip_rect()));
                    ui.spacing_mut().item_spacing.y = 8.0;

                    if app.tree_attr_hud_expanded {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 245))
                            .stroke(Stroke::new(1.0, BORDER_STRONG))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                let hw = (overlay_w - 26.0).max(160.0);
                                ui.set_width(hw);
                                ui.set_max_width(hw);
                                ui.spacing_mut().item_spacing.y = 6.0;
                                ui.horizontal(|ui| {
                                    theme::section_accent_title(ui, "+5 ATTRIBUTES", 12.0);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{unpicked_attr_count} unpicked"
                                                ))
                                                .font(mono(12.0))
                                                .color(if unpicked_attr_count > 0 {
                                                    GOLD_TXT
                                                } else {
                                                    INK_MUTED
                                                }),
                                            );
                                        },
                                    );
                                });

                                if allocated_attr_nodes.is_empty() {
                                    ui.label(
                                        RichText::new("No allocated +5 Attribute nodes yet.")
                                            .font(body(12.0))
                                            .color(INK_MUTED),
                                    );
                                } else {
                                    ScrollArea::vertical()
                                        .id_salt("v05_tree_attr_hud_scroll")
                                        .max_height(168.0)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.set_width((hw - 6.0).max(150.0));
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            for (row_i, &(node_idx, skill_id)) in
                                                allocated_attr_nodes.iter().enumerate()
                                            {
                                                let cur_pick = attr_picks.get(&skill_id).copied();
                                                let hint = active_build
                                                    .recommended_attribute_hints
                                                    .get(&skill_id)
                                                    .copied();
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    let lbl = format!("#{} Attr", row_i + 1);
                                                    let tip = match hint {
                                                        Some(h) => format!(
                                                            "Node #{skill_id} · Guide hint: {h:?} (not counted until picked)"
                                                        ),
                                                        None => format!(
                                                            "Node #{skill_id} · Click to focus"
                                                        ),
                                                    };
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(lbl)
                                                                    .font(semi(13.0))
                                                                    .color(if cur_pick.is_none() {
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
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.spacing_mut().item_spacing.x = 4.0;
                                                            for (btn_lbl, choice, col) in [
                                                                ("?", None, GOLD_TXT),
                                                                (
                                                                    "I",
                                                                    Some(AttributeChoice::Int),
                                                                    ATTR_INT,
                                                                ),
                                                                (
                                                                    "D",
                                                                    Some(AttributeChoice::Dex),
                                                                    ATTR_DEX,
                                                                ),
                                                                (
                                                                    "S",
                                                                    Some(AttributeChoice::Str),
                                                                    ATTR_STR,
                                                                ),
                                                            ] {
                                                                let active = cur_pick == choice;
                                                                if attr_pick_btn(
                                                                    ui, btn_lbl, active, col,
                                                                )
                                                                .clicked()
                                                                {
                                                                    set_attr_pick =
                                                                        Some((skill_id, choice));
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
                            .fill(Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 245))
                            .stroke(Stroke::new(1.0, BORDER_STRONG))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                let hw = (overlay_w - 26.0).max(160.0);
                                ui.set_width(hw);
                                ui.set_max_width(hw);
                                ui.spacing_mut().item_spacing.y = 5.0;
                                ui.horizontal(|ui| {
                                    theme::section_accent_title(ui, "STAGE NOTABLES", 12.0);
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
                                    .max_height(150.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.set_width((hw - 6.0).max(150.0));
                                        for (node_idx, name, taken) in &stage_notables {
                                            let r = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{} {}",
                                                            if *taken { "✓" } else { "•" },
                                                            name
                                                        ))
                                                        .font(semi(12.5))
                                                        .color(if *taken {
                                                            GREEN
                                                        } else {
                                                            INK_BODY
                                                        }),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if r.clicked() {
                                                let n = &graph.nodes[*node_idx];
                                                app.tree_viewport
                                                    .focus_world_point([n.x, n.y], 0.22);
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

            // 4. Bottom-Right Interactive `- | 100% | +` Zoom Pill (`#161616` / `#424242`).
            ui.scope_builder(egui::UiBuilder::new().max_rect(zoom_pill_rect), |ui| {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 244))
                    .stroke(Stroke::new(1.0, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(5, 3))
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let zm = egui::Button::new(
                                RichText::new("−").font(monob(12.0)).color(INK_BODY),
                            )
                            .fill(BG_ELEVATED)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(CornerRadius::same(4))
                            .min_size(vec2(24.0, 24.0));
                            if ui
                                .add(zm)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                app.tree_viewport
                                    .zoom_at(canvas_rect.center(), canvas_rect, 0.82);
                            }

                            let pct = ((app.tree_viewport.zoom / DEFAULT_TREE_ZOOM) * 100.0)
                                .round()
                                .clamp(10.0, 999.0) as u32;
                            ui.label(
                                RichText::new(format!("{pct}%"))
                                    .font(monob(12.0))
                                    .color(INK_BODY),
                            );

                            let zp = egui::Button::new(
                                RichText::new("+").font(monob(12.0)).color(INK_BODY),
                            )
                            .fill(BG_ELEVATED)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(CornerRadius::same(4))
                            .min_size(vec2(24.0, 24.0));
                            if ui
                                .add(zp)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                app.tree_viewport
                                    .zoom_at(canvas_rect.center(), canvas_rect, 1.22);
                            }
                        });
                    });
            });

            // 5. Compact Selected Node Action Pill (docked cleanly to the left of Zoom Pill).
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

                let bar_w = 430.0_f32.min((canvas_rect.width() - 400.0).max(220.0));
                let bar_right = (zoom_pill_rect.left() - 10.0).max(canvas_rect.left() + bar_w + 10.0);
                let bar_rect = Rect::from_min_max(
                    pos2(bar_right - bar_w, canvas_rect.bottom() - 46.0),
                    pos2(bar_right, canvas_rect.bottom() - 10.0),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 245))
                        .stroke(Stroke::new(1.0, BRAND))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width((bar_w - 22.0).max(160.0));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(eff_name).font(semi(12.5)).color(INK),
                                    )
                                    .truncate(),
                                );
                                if node.is_attribute && is_taken {
                                    let cur_pick = attr_picks.get(&node.skill_id).copied();
                                    for (lbl, choice, col) in [
                                        ("S", Some(AttributeChoice::Str), ATTR_STR),
                                        ("D", Some(AttributeChoice::Dex), ATTR_DEX),
                                        ("I", Some(AttributeChoice::Int), ATTR_INT),
                                        ("?", None, GOLD_TXT),
                                    ] {
                                        if attr_pick_btn(ui, lbl, cur_pick == choice, col).clicked()
                                        {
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
                                        .small_button(format!(
                                            "Mark Path Taken (+{})",
                                            path_ids.len()
                                        ))
                                        .clicked()
                                {
                                    mark_path_skill_ids = Some(path_ids);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("×").clicked() {
                                            app.tree_selected_node = None;
                                        }
                                    },
                                );
                            });
                        });
                });
            }
        });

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

fn tree_seg_btn(ui: &mut Ui, label: &str, active: bool) -> bool {
    let btn = egui::Button::new(RichText::new(label).font(semi(13.0)).color(if active {
        INK_ON_BRAND
    } else {
        INK_MUTED
    }))
    .fill(if active { BRAND } else { Color32::TRANSPARENT })
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(4))
    .min_size(vec2(0.0, 28.0));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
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
    ordered.sort_by_key(|&(_, sid)| picks.contains_key(&sid));
    ordered
}

fn attr_pick_btn(ui: &mut Ui, label: &str, active: bool, col: Color32) -> egui::Response {
    let is_q = label == "?";
    let btn = egui::Button::new(RichText::new(label).font(monob(12.0)).color(if active {
        if is_q { GOLD_TXT } else { INK_ON_BRAND }
    } else {
        INK_BODY
    }))
    .fill(if active {
        if is_q { GOLD_SOFT } else { col }
    } else {
        BG_ELEVATED
    })
    .stroke(Stroke::new(
        1.0,
        if active {
            if is_q { GOLD } else { col }
        } else {
            BORDER_STRONG
        },
    ))
    .corner_radius(CornerRadius::same(4))
    .min_size(vec2(26.0, 26.0));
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

/// Paints a dashed polyline along `pts` (`dash_len` painted, `gap_len` skipped).
/// Returns `true` when axis-aligned rectangle `rect` intersects a circle `(center, radius)`.
pub fn rect_intersects_circle(rect: Rect, center: Pos2, radius: f32) -> bool {
    let closest = pos2(
        center.x.clamp(rect.left(), rect.right()),
        center.y.clamp(rect.top(), rect.bottom()),
    );
    closest.distance_sq(center) < radius * radius
}

/// Deterministic collision-free callout placement avoiding BOTH previously placed
/// callout pills AND visible node circles (click-order / planned / taken nodes first,
/// background nodes second).
#[allow(clippy::too_many_arguments)]
pub fn place_callout_pill_avoiding_obstacles(
    center: Pos2,
    node_radius: f32,
    pill_sz: Vec2,
    left_extra: f32,
    pad_clearance: f32,
    canvas_rect: Rect,
    placed_pills: &[Rect],
    active_nodes: &[(Pos2, f32)],
    bg_nodes: &[(Pos2, f32)],
) -> Rect {
    let base_gap = node_radius + 16.0;
    let half_w = pill_sz.x * 0.5;
    let half_h = pill_sz.y * 0.5;
    let mut best_tier2: Option<(usize, f32, Rect)> = None;
    let mut best_fallback: Option<(usize, f32, Rect)> = None;

    // 9 concentric rings x 16 compass directions (cardinals + 22.5°/45°/67.5° offsets)
    // so dense late-game clusters (e.g. Assassin stages 5–8) find obstacle-free pills cleanly.
    const RING_SCALES: [f32; 9] = [1.0, 1.55, 2.25, 3.1, 4.2, 5.5, 7.0, 8.8, 11.0];
    const DIRS: [(f32, f32); 16] = [
        (0.0, -1.0),
        (1.0, 0.0),
        (0.0, 1.0),
        (-1.0, 0.0),
        (0.85, -0.85),
        (-0.85, -0.85),
        (0.85, 0.85),
        (-0.85, 0.85),
        (1.15, -0.48),
        (-1.15, -0.48),
        (1.15, 0.48),
        (-1.15, 0.48),
        (0.45, -1.15),
        (-0.45, -1.15),
        (0.45, 1.15),
        (-0.45, 1.15),
    ];
    for scale in RING_SCALES {
        let gx = base_gap * scale + half_w + 8.0;
        let gy = base_gap * scale + half_h + 4.0;

        for (dx, dy) in DIRS {
            let off = vec2(gx * dx, gy * dy);
            let cand = Rect::from_center_size(center + off, pill_sz);
            let footprint =
                Rect::from_min_max(pos2(cand.left() - left_extra, cand.top()), cand.max);
            let in_bounds = canvas_rect.shrink(4.0).contains_rect(footprint);
            let padded = footprint.expand(pad_clearance * 0.5);
            let hits_pill = placed_pills
                .iter()
                .any(|p| p.expand(pad_clearance * 0.5).intersects(padded));
            let active_hits = active_nodes
                .iter()
                .filter(|&&(nc, nr)| rect_intersects_circle(footprint.expand(2.0), nc, nr))
                .count();
            let bg_hits = bg_nodes
                .iter()
                .filter(|&&(nc, nr)| rect_intersects_circle(footprint, nc, nr))
                .count();

            if in_bounds && !hits_pill && active_hits == 0 {
                if bg_hits == 0 {
                    return cand;
                }
                let dist = off.length_sq();
                if best_tier2
                    .as_ref()
                    .is_none_or(|(b_bg, b_dist, _)| (bg_hits, dist) < (*b_bg, *b_dist))
                {
                    best_tier2 = Some((bg_hits, dist, cand));
                }
            } else if in_bounds && !hits_pill {
                let dist = off.length_sq();
                if best_fallback
                    .as_ref()
                    .is_none_or(|(b_act, b_dist, _)| (active_hits, dist) < (*b_act, *b_dist))
                {
                    best_fallback = Some((active_hits, dist, cand));
                }
            }
        }
        if let Some((_, _, rect)) = best_tier2 {
            return rect;
        }
    }

    if let Some((_, _, rect)) = best_fallback {
        return rect;
    }

    Rect::from_center_size(center + vec2(0.0, -(base_gap + half_h)), pill_sz)
}

fn paint_dashed_polyline(
    painter: &egui::Painter,
    pts: &[Pos2],
    stroke: Stroke,
    dash_len: f32,
    gap_len: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let period = (dash_len + gap_len).max(2.0);
    let mut dist = 0.0_f32;
    for pair in pts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let seg_vec = b - a;
        let seg_len = seg_vec.length();
        if seg_len < 0.5 {
            continue;
        }
        let dir = seg_vec / seg_len;
        let mut cursor = 0.0_f32;
        while cursor < seg_len {
            let phase = (dist + cursor) % period;
            if phase < dash_len {
                let take = (dash_len - phase).min(seg_len - cursor);
                let p0 = a + dir * cursor;
                let p1 = a + dir * (cursor + take);
                painter.line_segment([p0, p1], stroke);
                cursor += take;
            } else {
                let skip = (period - phase).min(seg_len - cursor);
                cursor += skip;
            }
        }
        dist += seg_len;
    }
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

    // Pure neutral obsidian void canvas (`#090909` — ZERO navy blue!).
    painter.rect_filled(
        rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 9,
            se: 9,
        },
        BG_VOID,
    );

    let vis = viewport.visible_world_rect(rect).expand(600.0);

    // Subtle strictly achromatic world-space reference grid (`#1D1D1D`).
    let grid_step = 2000.0_f32;
    let start_x = (vis.min_x / grid_step).floor() * grid_step;
    let start_y = (vis.min_y / grid_step).floor() * grid_step;
    let grid_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x2A, 0x2A, 0x2A, 48));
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

    // Recessed circular obsidian Ascendancy medallion when ascendancy nodes are in view!
    if let (Some(ab), Some(asc_name)) = (diff.ascendancy_bounds, diff.ascendancy.as_deref()) {
        let c_world = ab.center();
        let c_screen = viewport.world_to_screen(c_world, rect);
        let r_screen =
            ((ab.width().max(ab.height()) * 0.52) * viewport.zoom + 24.0).clamp(56.0, 148.0);
        let med_rect = Rect::from_center_size(c_screen, Vec2::splat(r_screen * 2.0));
        if rect.intersects(med_rect) {
            painter.circle_filled(c_screen, r_screen, Color32::from_rgb(0x12, 0x12, 0x12));
            painter.circle_stroke(c_screen, r_screen, Stroke::new(1.2, BORDER));
            painter.text(
                pos2(c_screen.x, c_screen.y - r_screen - 14.0),
                Align2::CENTER_CENTER,
                format!("ASCENDANCY · {}", asc_name.to_uppercase()),
                semi(12.0),
                INK_MUTED,
            );
        }
    }

    // 1. EDGES PASS — strictly skip all 30 is_cross_ascendancy edges!
    // Layer order: Unallocated neutral (#242424) -> Planned dashed orange (#FF6A00)
    //           -> Taken solid green (#4ADE80) -> Solid 4px NEXT orange segment!
    let unalloc_edge_stroke = Stroke::new(1.2, Color32::from_rgb(0x28, 0x28, 0x28));
    let planned_edge_stroke = Stroke::new(2.6, BRAND);
    let taken_edge_stroke = Stroke::new(2.8, GREEN);
    let next_edge_glow = Stroke::new(7.0, Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 65));
    let next_edge_stroke = Stroke::new(4.0, BRAND);

    let edge_points = |edge: &nem_poe2_core::TreeEdge| -> Vec<Pos2> {
        let na = &graph.nodes[edge.a];
        let nb = &graph.nodes[edge.b];
        match edge.geometry {
            EdgeGeometry::Straight => vec![
                viewport.world_to_screen([na.x, na.y], rect),
                viewport.world_to_screen([nb.x, nb.y], rect),
            ],
            EdgeGeometry::Arc {
                center,
                radius,
                start_angle,
                sweep_angle,
            } => {
                let segs = ((sweep_angle.abs() * radius * viewport.zoom / 14.0).ceil() as usize)
                    .clamp(8, 16);
                let mut pts = Vec::with_capacity(segs + 1);
                for s in 0..=segs {
                    let t = s as f32 / segs as f32;
                    let ang = start_angle + sweep_angle * t;
                    let wx = center[0] + radius * ang.cos();
                    let wy = center[1] + radius * ang.sin();
                    pts.push(viewport.world_to_screen([wx, wy], rect));
                }
                pts
            }
        }
    };

    let mut planned_edges: Vec<usize> = Vec::new();
    let mut taken_edges: Vec<usize> = Vec::new();
    let mut next_edges: Vec<usize> = Vec::new();

    for (e_idx, edge) in graph.edges.iter().enumerate() {
        if edge.is_cross_ascendancy {
            continue;
        }
        let na = &graph.nodes[edge.a];
        let nb = &graph.nodes[edge.b];
        if na.x.max(nb.x) < vis.min_x
            || na.x.min(nb.x) > vis.max_x
            || na.y.max(nb.y) < vis.min_y
            || na.y.min(nb.y) > vis.max_y
        {
            continue;
        }
        let state = diff.edge_states[e_idx];
        if state == EdgeVisualState::Unallocated {
            let pts = edge_points(edge);
            if pts.len() == 2 {
                painter.line_segment([pts[0], pts[1]], unalloc_edge_stroke);
            } else {
                painter.add(Shape::line(pts, unalloc_edge_stroke));
            }
            continue;
        }
        let a_taken = diff.is_live_allocated[edge.a];
        let b_taken = diff.is_live_allocated[edge.b];
        let touches_next = diff
            .primary_next_node
            .is_some_and(|p| (edge.a == p && b_taken) || (edge.b == p && a_taken));
        if touches_next {
            next_edges.push(e_idx);
        } else if a_taken && b_taken {
            taken_edges.push(e_idx);
        } else {
            planned_edges.push(e_idx);
        }
    }

    for e_idx in planned_edges {
        let pts = edge_points(&graph.edges[e_idx]);
        paint_dashed_polyline(&painter, &pts, planned_edge_stroke, 8.0, 5.0);
    }
    for e_idx in taken_edges {
        let pts = edge_points(&graph.edges[e_idx]);
        if pts.len() == 2 {
            painter.line_segment([pts[0], pts[1]], taken_edge_stroke);
        } else {
            painter.add(Shape::line(pts, taken_edge_stroke));
        }
    }
    for e_idx in next_edges {
        let pts = edge_points(&graph.edges[e_idx]);
        if pts.len() == 2 {
            painter.line_segment([pts[0], pts[1]], next_edge_glow);
            painter.line_segment([pts[0], pts[1]], next_edge_stroke);
        } else {
            painter.add(Shape::line(pts.clone(), next_edge_glow));
            painter.add(Shape::line(pts, next_edge_stroke));
        }
    }

    // 2. NODES PASS — neutral unallocated -> removed -> previous -> new_this_step.
    let mut unalloc_indices = Vec::new();
    let mut removed_indices = Vec::new();
    let mut prev_indices = Vec::new();
    let mut new_indices = Vec::new();
    let mut label_candidates: Vec<(usize, NodeVisualState)> = Vec::new();
    let mut active_node_obstacles: Vec<(Pos2, f32)> = Vec::new();
    let mut bg_node_obstacles: Vec<(Pos2, f32)> = Vec::new();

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
                NodeVisualState::Unallocated => (
                    Color32::from_rgb(0x1C, 0x1C, 0x1C),
                    Stroke::new(1.2, Color32::from_rgb(0x3A, 0x3A, 0x3A)),
                ),
                NodeVisualState::PreviousStep => {
                    if is_live {
                        (GREEN_SOFT, Stroke::new(2.2, GREEN))
                    } else {
                        (BRAND_SOFT, Stroke::new(2.2, BRONZE))
                    }
                }
                NodeVisualState::NewThisStep { .. } => {
                    if is_live {
                        (GREEN_SOFT, Stroke::new(2.4, GREEN))
                    } else {
                        (BRAND_SOFT, Stroke::new(2.4, BRAND))
                    }
                }
                NodeVisualState::RemovedThisStep => (RED_SOFT, Stroke::new(2.4, RED)),
            };

            if is_live {
                painter.circle_stroke(center, radius + 4.0, Stroke::new(2.4, GREEN));
            }
            if is_primary_next || is_frontier {
                painter.circle_stroke(center, radius + 5.5, Stroke::new(2.2, BRAND));
                if is_primary_next {
                    painter.circle_stroke(
                        center,
                        radius + 9.0,
                        Stroke::new(1.5, Color32::from_rgba_unmultiplied(0xFF, 0x6A, 0x00, 150)),
                    );
                }
            }
            if is_selected {
                painter.circle_stroke(
                    center,
                    radius + if is_frontier { 11.5 } else { 6.5 },
                    Stroke::new(2.2, INK),
                );
            } else if is_focused || is_hovered {
                painter.circle_stroke(
                    center,
                    radius + if is_live || is_frontier { 10.5 } else { 5.0 },
                    Stroke::new(2.0, BRONZE),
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
                            (radius - 3.5).max(2.5),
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
                    Some(AttributeChoice::Str) => ("S", ATTR_STR),
                    Some(AttributeChoice::Dex) => ("D", ATTR_DEX),
                    Some(AttributeChoice::Int) => ("I", ATTR_INT),
                    None => ("?", GOLD_TXT),
                };
                painter.circle_filled(center, (radius - 1.0).max(5.0), BG_VOID);
                painter.text(center, Align2::CENTER_CENTER, glyph, monob(12.0), col);
            } else if let NodeVisualState::NewThisStep { order } = state
                && !is_live
                && radius >= 8.5
            {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    order.to_string(),
                    monob(12.0),
                    BRAND_TEXT_LIGHT,
                );
            }

            if rect.expand(24.0).contains(center) {
                if matches!(state, NodeVisualState::Unallocated) {
                    bg_node_obstacles.push((center, radius + 2.0));
                } else {
                    let clearance = if is_primary_next { 10.0 } else { 6.0 };
                    active_node_obstacles.push((center, radius + clearance));
                }
            }

            let show_label = is_focused
                || is_primary_next
                || (!matches!(state, NodeVisualState::Unallocated)
                    && matches!(node.kind, NodeKind::Keystone | NodeKind::Notable)
                    && viewport.zoom >= 0.055);
            if show_label {
                label_candidates.push((idx, state));
            }
        }
    }

    // 3. COLLISION-FREE CALLOUTS WITH `>= 10px` CLEARANCE + LEADER LINES.
    let mut placed_pills: Vec<Rect> = Vec::new();
    let pad_clearance = 10.0_f32;
    let mut primary_next_pill: Option<Rect> = None;

    for &(idx, state) in &label_candidates {
        let node = &graph.nodes[idx];
        let (eff_name, _) = graph.effective_node(idx, &diff.base_class, diff.ascendancy.as_deref());
        if eff_name.is_empty() {
            continue;
        }
        let is_live = diff.is_live_allocated[idx];
        let is_primary_next = diff.primary_next_node == Some(idx);
        let center = viewport.world_to_screen([node.x, node.y], rect);
        let radius = node_screen_radius(node.kind, viewport.zoom).max(7.0);
        let border_col = if is_primary_next {
            BRAND
        } else if is_live {
            GREEN
        } else {
            match state {
                NodeVisualState::NewThisStep { .. } => BRAND,
                NodeVisualState::PreviousStep => BRONZE,
                NodeVisualState::RemovedThisStep => RED,
                NodeVisualState::Unallocated => BORDER_STRONG,
            }
        };

        let galley = painter.layout_no_wrap(eff_name.to_string(), semi(12.5), INK);
        let pill_sz = galley.size() + vec2(14.0, 8.0);
        // Reserve left room for the orange `NEXT` badge on the single primary next node so it stays obstacle-free too!
        let left_extra = if is_primary_next { 48.0 } else { 0.0 };
        let chosen_pill = place_callout_pill_avoiding_obstacles(
            center,
            radius,
            pill_sz,
            left_extra,
            pad_clearance,
            rect,
            &placed_pills,
            &active_node_obstacles,
            &bg_node_obstacles,
        );

        if rect.intersects(chosen_pill) {
            // Leader line connecting pill border cleanly to node outer edge.
            let dir = chosen_pill.center() - center;
            let len = dir.length();
            if len > radius + 6.0 {
                let unit = dir / len;
                let p_from = center + unit * (radius + 4.0);
                let p_to = pos2(
                    chosen_pill
                        .center()
                        .x
                        .clamp(chosen_pill.left(), chosen_pill.right()),
                    chosen_pill
                        .center()
                        .y
                        .clamp(chosen_pill.top(), chosen_pill.bottom()),
                );
                let _ = p_to;
                painter.line_segment(
                    [p_from, chosen_pill.center()],
                    Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(
                            border_col.r(),
                            border_col.g(),
                            border_col.b(),
                            140,
                        ),
                    ),
                );
            }

            painter.rect_filled(
                chosen_pill,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 240),
            );
            painter.rect_stroke(
                chosen_pill,
                CornerRadius::same(5),
                Stroke::new(1.2, border_col),
                StrokeKind::Inside,
            );
            painter.galley(chosen_pill.min + vec2(7.0, 4.0), galley, INK);
            let placed_footprint = Rect::from_min_max(
                pos2(chosen_pill.left() - left_extra, chosen_pill.top()),
                chosen_pill.max,
            );
            placed_pills.push(placed_footprint);
            if is_primary_next {
                primary_next_pill = Some(chosen_pill);
            }
        }
    }

    // 3b. STRICTLY ONE `NEXT` orange badge (`#FF6A00` fill, `#0B0B0B` bold text) driven solely by `diff.primary_next_node`.
    if let Some(primary_idx) = diff.primary_next_node {
        let node = &graph.nodes[primary_idx];
        if vis.contains(node.x, node.y) {
            let center = viewport.world_to_screen([node.x, node.y], rect);
            let radius = node_screen_radius(node.kind, viewport.zoom).max(7.0);
            let next_galley = painter.layout_no_wrap("NEXT".to_string(), monob(12.0), INK_ON_BRAND);
            let badge_sz = next_galley.size() + vec2(10.0, 6.0);
            let badge_rect = if let Some(np) = primary_next_pill {
                let left_cand = Rect::from_min_size(
                    pos2(
                        np.left() - badge_sz.x - 4.0,
                        np.center().y - badge_sz.y * 0.5,
                    ),
                    badge_sz,
                );
                if rect.contains_rect(left_cand) {
                    left_cand
                } else {
                    Rect::from_center_size(
                        pos2(np.center().x, np.top() - badge_sz.y * 0.5 - 4.0),
                        badge_sz,
                    )
                }
            } else {
                Rect::from_center_size(pos2(center.x, center.y - radius - 20.0), badge_sz)
            };
            if rect.intersects(badge_rect) {
                painter.rect_filled(badge_rect, CornerRadius::same(4), BRAND);
                painter.galley(badge_rect.min + vec2(5.0, 3.0), next_galley, INK_ON_BRAND);
            }
        }
    }

    // 4. Clean 3-State Bottom-Left Legend Pill (`Taken` / `Click Next` / `This Bracket`).
    let legend_w = 278.0_f32;
    let legend_h = 32.0_f32;
    let legend_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.bottom() - legend_h - 12.0),
        vec2(legend_w, legend_h),
    );
    painter.rect_filled(
        legend_rect,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 242),
    );
    painter.rect_stroke(
        legend_rect,
        CornerRadius::same(6),
        Stroke::new(1.0, BORDER_STRONG),
        StrokeKind::Inside,
    );
    let cy = legend_rect.center().y;
    let mut cx = legend_rect.left() + 16.0;
    for (fill_col, ring_col, label, advance) in [
        (GREEN_SOFT, GREEN, "Taken", 72.0_f32),
        (BRAND, BRAND, "Click Next", 96.0_f32),
        (BRAND_SOFT, BRAND, "This Bracket", 96.0_f32),
    ] {
        let dot_c = pos2(cx, cy);
        painter.circle_filled(dot_c, 4.5, fill_col);
        painter.circle_stroke(dot_c, 4.5, Stroke::new(1.8, ring_col));
        painter.text(
            pos2(cx + 10.0, cy),
            Align2::LEFT_CENTER,
            label,
            semi(12.5),
            INK_BODY,
        );
        cx += advance;
    }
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
    socketed_jewels: &BTreeMap<u32, nem_poe2_core::PassiveJewel>,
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
            ui.label(RichText::new(eff_name).font(semi(14.0)).color(INK));
            theme::tag_badge(
                ui,
                node.kind.display_name(),
                BRONZE,
                BG_ELEVATED,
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
                        BRAND_TEXT_LIGHT,
                        BRAND_SOFT,
                        BRAND,
                    );
                }
                NodeVisualState::PreviousStep => {
                    theme::tag_badge(ui, "PREVIOUSLY ALLOCATED", GOLD_TXT, GOLD_SOFT, GOLD);
                }
                NodeVisualState::RemovedThisStep => {
                    theme::tag_badge(ui, "RESPEC REMOVED", RED, RED_SOFT, RED);
                }
                NodeVisualState::Unallocated => {
                    theme::tag_badge(ui, "UNALLOCATED", INK_MUTED, BG_ELEVATED, BORDER);
                }
            }
            if is_live {
                theme::tag_badge(ui, "TAKEN", GREEN, GREEN_SOFT, GREEN);
            }
            if diff.primary_next_node == Some(node_idx) {
                theme::tag_badge(ui, "NEXT", INK_ON_BRAND, BRAND, BRAND);
            }
            if let Some(asc) = &node.ascendancy {
                theme::tag_badge(ui, asc, BRONZE, BG_ELEVATED, BORDER_STRONG);
            }
        });

        if !eff_stats.is_empty() {
            ui.add_space(4.0);
            for line in eff_stats {
                ui.label(RichText::new(line).font(body(12.5)).color(INK_BODY));
            }
        } else if node.is_attribute {
            ui.add_space(4.0);
            ui.label(
                RichText::new("+5 to any Attribute (Str / Dex / Int)")
                    .font(body(12.5))
                    .color(INK_BODY),
            );
        }

        if node.is_attribute {
            let pick_str = match attr_picks.get(&node.skill_id) {
                Some(AttributeChoice::Str) => "Picked: +5 Strength",
                Some(AttributeChoice::Dex) => "Picked: +5 Dexterity",
                Some(AttributeChoice::Int) => "Picked: +5 Intelligence",
                None => "Unpicked (?) — 0 counted until chosen",
            };
            ui.label(RichText::new(pick_str).font(semi(12.0)).color(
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
                    .font(body(12.0))
                    .color(INK_MUTED),
                );
            }
        }

        if let Some(jewel) = socketed_jewels.get(&node.skill_id) {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("SOCKETED JEWEL · {}", jewel.name))
                    .font(semi(12.5))
                    .color(GOLD_TXT),
            );
            if !jewel.base_type.is_empty() && !jewel.base_type.eq_ignore_ascii_case(&jewel.name) {
                ui.label(
                    RichText::new(&jewel.base_type)
                        .font(body(12.0))
                        .color(INK_MUTED),
                );
            }
            for imp in &jewel.implicit_mods {
                ui.label(
                    RichText::new(format!("◆ {imp}"))
                        .font(body(12.0))
                        .color(GOLD),
                );
            }
            for m in &jewel.mods {
                ui.label(
                    RichText::new(format!("· {m}"))
                        .font(body(12.0))
                        .color(INK_BODY),
                );
            }
        }

        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "ID {} ({}) · Click to select · Right-click for path actions",
                node.skill_id, node.string_id
            ))
            .font(mono(12.0))
            .color(INK_DIM),
        );
    });
}

/// Helper for switching to Tab 2 (`2. Passive Tree`).
pub fn jump_to_passive_tree_tab(app: &mut CompanionApp) {
    app.active_tab = AppTab::PassiveTree;
    app.tree_needs_fit = true;
}

#[allow(dead_code)]
fn _unused_tree_tokens() {
    let _ = (
        BG_INPUT,
        BG_OBSIDIAN,
        BG_STAGE,
        BG_SURFACE,
        BG_WELL,
        BORDER_SUBTLE,
        CYAN,
        CYAN_SOFT,
        FontId::default(),
        INK_SECONDARY,
    );
}

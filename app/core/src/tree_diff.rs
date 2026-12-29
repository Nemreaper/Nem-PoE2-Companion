use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::model::BuildPack;
use crate::tree_graph::{NodeKind, PassiveTreeGraph};

/// Uniform 2D spatial grid cell size in PoE 2 world units.
pub const HIT_INDEX_CELL_SIZE: f32 = 500.0;

/// Axis-aligned bounding box in PoE 2 passive tree world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldRect {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl WorldRect {
    pub fn from_point(x: f32, y: f32) -> Self {
        Self {
            min_x: x,
            min_y: y,
            max_x: x,
            max_y: y,
        }
    }

    pub fn from_points(points: impl IntoIterator<Item = [f32; 2]>) -> Option<Self> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let mut rect = Self::from_point(first[0], first[1]);
        for [x, y] in iter {
            rect.include_point(x, y);
        }
        Some(rect)
    }

    pub fn include_point(&mut self, x: f32, y: f32) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
    }

    pub fn width(&self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }

    pub fn center(&self) -> [f32; 2] {
        [
            (self.min_x + self.max_x) * 0.5,
            (self.min_y + self.max_y) * 0.5,
        ]
    }

    pub fn expand(&self, margin: f32) -> Self {
        Self {
            min_x: self.min_x - margin,
            min_y: self.min_y - margin,
            max_x: self.max_x + margin,
            max_y: self.max_y + margin,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }
}

/// Visual allocation state of a node for the currently selected step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeVisualState {
    Unallocated,
    PreviousStep,
    NewThisStep { order: u16 },
    RemovedThisStep,
}

/// Visual allocation state of a tree edge for the currently selected step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeVisualState {
    Unallocated,
    Previous,
    NewThisStep,
}

/// Summary row for the `"Click Next"` or `"Previously Allocated"` UI rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepNodeSummary {
    pub node_idx: usize,
    pub skill_id: u32,
    pub name: String,
    pub kind: NodeKind,
    pub order: u16,
    pub is_live_allocated: bool,
    pub weapon_set: Option<u8>,
}

/// Pure headless projection of one cumulative passive tree step (`V2-F6`).
#[derive(Debug, Clone, PartialEq)]
pub struct TreeStepDiff {
    pub step_index: usize,
    pub step_count: usize,
    pub step_label: String,
    pub base_class: String,
    pub ascendancy: Option<String>,
    pub node_states: Vec<NodeVisualState>,
    /// Orthogonal live `Client.txt` / manual allocation halo per `node_idx`.
    pub is_live_allocated: Vec<bool>,
    /// True iff `idx` is an unallocated guide node adjacent to an effective taken
    /// node or class/ascendancy start (`v0.2.5` Next Up frontier highlight).
    pub is_next_frontier: Vec<bool>,
    /// Optional weapon-set tag (`Some(1)` or `Some(2)`) per `node_idx`.
    pub node_weapon_sets: Vec<Option<u8>>,
    pub edge_states: Vec<EdgeVisualState>,
    /// Branch-first DFS ordered nodes newly allocated in this step (`order = 1..=new_count`).
    pub ordered_new_nodes: Vec<StepNodeSummary>,
    /// All immediate unallocated frontier nodes ordered by branch-first step order.
    pub next_frontier_nodes: Vec<StepNodeSummary>,
    /// Single highest-priority unallocated passive node (`next_frontier_nodes.first()`),
    /// governing the sole `NEXT` callout badge on Tab 2 (`v0.5.0`, `A2`).
    pub primary_next_node: Option<usize>,
    /// Previously allocated nodes kept in this step.
    pub previous_nodes: Vec<StepNodeSummary>,
    /// Nodes present in the previous step that were respecced out of this step.
    pub removed_nodes: Vec<StepNodeSummary>,
    pub active_step_bounds: WorldRect,
    pub class_start_bounds: WorldRect,
    pub ascendancy_bounds: Option<WorldRect>,
    pub full_tree_bounds: WorldRect,
    pub new_count: usize,
    pub removed_count: usize,
    pub total_allocated_count: usize,
}

struct SnapshotView<'a> {
    label: String,
    nodes: &'a [u32],
    weapon_set_nodes: Option<&'a BTreeMap<u8, Vec<u32>>>,
}

/// Determines the base class name (for `class_starts` and `effective_node`)
/// from a [`BuildPack`].
pub fn pack_base_class(graph: &PassiveTreeGraph, pack: &BuildPack) -> String {
    for candidate in &pack.accepted_class_names {
        if graph.class_start_id(candidate).is_some() {
            return candidate.clone();
        }
    }
    if let Some(asc) = &pack.ascendancy
        && let Some(entry) = graph
            .ascendancy_internal_ids
            .iter()
            .find(|e| e.ascendancy_name.eq_ignore_ascii_case(asc))
    {
        return entry.base_class.clone();
    }
    for candidate in &pack.accepted_class_names {
        if let Some(entry) = graph
            .ascendancy_internal_ids
            .iter()
            .find(|e| e.ascendancy_name.eq_ignore_ascii_case(candidate))
        {
            return entry.base_class.clone();
        }
    }
    "Ranger".to_string()
}

/// Determines the ascendancy name for a [`BuildPack`] if any.
pub fn pack_ascendancy(graph: &PassiveTreeGraph, pack: &BuildPack) -> Option<String> {
    if let Some(asc) = &pack.ascendancy
        && graph.ascendancy_start_id(asc).is_some()
    {
        return Some(asc.clone());
    }
    for candidate in &pack.accepted_class_names {
        if graph.ascendancy_start_id(candidate).is_some() {
            return Some(candidate.clone());
        }
    }
    None
}

/// Projects cumulative snapshot step `step_idx` of `pack` onto `graph` (`V2-F6`).
///
/// Uses `pack.tree_steps` when non-empty; otherwise projects 1:1 from
/// `pack.brackets[*].passive_node_ids`.
///
/// Exact set algebra against `previous = step[step_idx - 1]` (or empty at `step_idx == 0`):
/// - `previous_kept = current ∩ previous` -> `NodeVisualState::PreviousStep`
/// - `new = current \ previous` -> `NodeVisualState::NewThisStep { order }` (BFS-ordered)
/// - `removed = previous \ current` -> `NodeVisualState::RemovedThisStep`
pub fn project_step_diff(
    graph: &PassiveTreeGraph,
    pack: &BuildPack,
    step_idx: usize,
    live_allocated: &BTreeSet<u32>,
) -> TreeStepDiff {
    let snapshots: Vec<SnapshotView<'_>> = if !pack.tree_steps.is_empty() {
        pack.tree_steps
            .iter()
            .map(|s| SnapshotView {
                label: s.label.clone(),
                nodes: &s.nodes,
                weapon_set_nodes: Some(&s.weapon_set_nodes),
            })
            .collect()
    } else {
        pack.brackets
            .iter()
            .map(|b| SnapshotView {
                label: format!("Lv {}-{} · {}", b.min_level, b.max_level, b.act_hint),
                nodes: &b.passive_node_ids,
                weapon_set_nodes: None,
            })
            .collect()
    };

    let step_count = snapshots.len();
    let clamped_idx = if step_count == 0 {
        0
    } else {
        step_idx.min(step_count - 1)
    };

    let base_class = pack_base_class(graph, pack);
    let ascendancy = pack_ascendancy(graph, pack);

    let full_tree_bounds = WorldRect::from_points(graph.nodes.iter().map(|n| [n.x, n.y]))
        .unwrap_or_else(|| WorldRect::from_point(0.0, 0.0));

    let class_start_idx = graph
        .class_start_id(&base_class)
        .and_then(|id| graph.index_by_skill_id(id));
    let asc_start_idx = ascendancy
        .as_deref()
        .and_then(|asc| graph.ascendancy_start_id(asc))
        .and_then(|id| graph.index_by_skill_id(id));

    let class_start_bounds = class_start_idx
        .map(|idx| {
            let n = &graph.nodes[idx];
            WorldRect::from_point(n.x, n.y).expand(1600.0)
        })
        .unwrap_or(full_tree_bounds);

    let ascendancy_bounds = ascendancy.as_deref().and_then(|asc| {
        let target_asc = if asc.eq_ignore_ascii_case("Abyssal Lich") {
            "Lich"
        } else {
            asc
        };
        WorldRect::from_points(
            graph
                .nodes
                .iter()
                .filter(|n| {
                    n.ascendancy
                        .as_deref()
                        .is_some_and(|a| a.eq_ignore_ascii_case(target_asc))
                })
                .map(|n| [n.x, n.y]),
        )
        .map(|r| r.expand(300.0))
    });

    let mut current_set: HashSet<usize> = HashSet::new();
    let mut previous_set: HashSet<usize> = HashSet::new();
    let mut node_weapon_sets: Vec<Option<u8>> = vec![None; graph.nodes.len()];
    let mut step_label = String::new();

    if let Some(curr) = snapshots.get(clamped_idx) {
        step_label = curr.label.clone();
        for &sid in curr.nodes {
            if let Some(idx) = graph.index_by_skill_id(sid) {
                current_set.insert(idx);
            }
        }
        if let Some(ws_map) = curr.weapon_set_nodes {
            for (&ws, ids) in ws_map {
                for &sid in ids {
                    if let Some(idx) = graph.index_by_skill_id(sid) {
                        node_weapon_sets[idx] = Some(ws);
                        current_set.insert(idx);
                    }
                }
            }
        }
    }

    if clamped_idx > 0
        && let Some(prev) = snapshots.get(clamped_idx - 1)
    {
        for &sid in prev.nodes {
            if let Some(idx) = graph.index_by_skill_id(sid) {
                previous_set.insert(idx);
            }
        }
        if let Some(ws_map) = prev.weapon_set_nodes {
            for ids in ws_map.values() {
                for &sid in ids {
                    if let Some(idx) = graph.index_by_skill_id(sid) {
                        previous_set.insert(idx);
                    }
                }
            }
        }
    }

    let previous_kept: HashSet<usize> = current_set.intersection(&previous_set).copied().collect();
    // F6: Exclude free NodeKind::Start nodes from clickable "new" / "removed" sets
    // and point totals while keeping them in `current_set` for graph connectivity
    // and golden anchor rendering.
    let new_set: HashSet<usize> = current_set
        .difference(&previous_set)
        .copied()
        .filter(|&idx| graph.nodes[idx].kind != NodeKind::Start)
        .collect();
    let removed_set: HashSet<usize> = previous_set
        .difference(&current_set)
        .copied()
        .filter(|&idx| graph.nodes[idx].kind != NodeKind::Start)
        .collect();

    // Orthogonal live_allocated flags mapped onto dense node indices.
    let mut is_live_allocated = vec![false; graph.nodes.len()];
    for &sid in live_allocated {
        if let Some(idx) = graph.index_by_skill_id(sid) {
            is_live_allocated[idx] = true;
        }
    }

    // Branch-first DFS badge ordering over `new_set` starting from
    // `previous_kept ∪ {class_start_idx, ascendancy_start_idx}` (main tree first,
    // then ascendancy, tie-break by skill_id asc).
    let ordered_new_indices = branch_first_order_new_nodes(
        graph,
        &current_set,
        &previous_kept,
        &new_set,
        class_start_idx,
        asc_start_idx,
    );

    let mut node_states = vec![NodeVisualState::Unallocated; graph.nodes.len()];
    for &idx in &previous_kept {
        node_states[idx] = NodeVisualState::PreviousStep;
    }
    for &idx in &current_set {
        if graph.nodes[idx].kind == NodeKind::Start {
            node_states[idx] = NodeVisualState::PreviousStep;
        }
    }
    // Anchor free class/ascendancy Start nodes as PreviousStep whenever this step
    // allocates main-tree or ascendancy nodes so connector edges out of Start glow
    // even when snapshot arrays omit the free Start node ID (matching GGG .build files).
    if let Some(cs) = class_start_idx
        && current_set
            .iter()
            .any(|&idx| graph.nodes[idx].ascendancy.is_none())
    {
        node_states[cs] = NodeVisualState::PreviousStep;
    }
    if let Some(asc_idx) = asc_start_idx
        && current_set
            .iter()
            .any(|&idx| graph.nodes[idx].ascendancy.is_some())
    {
        node_states[asc_idx] = NodeVisualState::PreviousStep;
    }
    for &idx in &removed_set {
        node_states[idx] = NodeVisualState::RemovedThisStep;
    }

    let mut ordered_new_nodes = Vec::with_capacity(ordered_new_indices.len());
    for (seq, &idx) in ordered_new_indices.iter().enumerate() {
        let order = (seq + 1).min(u16::MAX as usize) as u16;
        node_states[idx] = NodeVisualState::NewThisStep { order };
        let (eff_name, _) = graph.effective_node(idx, &base_class, ascendancy.as_deref());
        ordered_new_nodes.push(StepNodeSummary {
            node_idx: idx,
            skill_id: graph.nodes[idx].skill_id,
            name: eff_name.to_string(),
            kind: graph.nodes[idx].kind,
            order,
            is_live_allocated: is_live_allocated[idx],
            weapon_set: node_weapon_sets[idx],
        });
    }

    let mut prev_sorted: Vec<usize> = previous_kept
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].kind != NodeKind::Start)
        .collect();
    prev_sorted.sort_by_key(|&idx| graph.nodes[idx].skill_id);
    let previous_nodes: Vec<StepNodeSummary> = prev_sorted
        .into_iter()
        .map(|idx| {
            let (eff_name, _) = graph.effective_node(idx, &base_class, ascendancy.as_deref());
            StepNodeSummary {
                node_idx: idx,
                skill_id: graph.nodes[idx].skill_id,
                name: eff_name.to_string(),
                kind: graph.nodes[idx].kind,
                order: 0,
                is_live_allocated: is_live_allocated[idx],
                weapon_set: node_weapon_sets[idx],
            }
        })
        .collect();

    let mut removed_sorted: Vec<usize> = removed_set.iter().copied().collect();
    removed_sorted.sort_by_key(|&idx| graph.nodes[idx].skill_id);
    let removed_nodes: Vec<StepNodeSummary> = removed_sorted
        .into_iter()
        .map(|idx| {
            let (eff_name, _) = graph.effective_node(idx, &base_class, ascendancy.as_deref());
            StepNodeSummary {
                node_idx: idx,
                skill_id: graph.nodes[idx].skill_id,
                name: eff_name.to_string(),
                kind: graph.nodes[idx].kind,
                order: 0,
                is_live_allocated: is_live_allocated[idx],
                weapon_set: node_weapon_sets[idx],
            }
        })
        .collect();

    let mut edge_states = Vec::with_capacity(graph.edges.len());
    for edge in &graph.edges {
        if edge.is_cross_ascendancy {
            edge_states.push(EdgeVisualState::Unallocated);
            continue;
        }
        let state = match (node_states[edge.a], node_states[edge.b]) {
            (NodeVisualState::NewThisStep { .. }, NodeVisualState::NewThisStep { .. })
            | (NodeVisualState::NewThisStep { .. }, NodeVisualState::PreviousStep)
            | (NodeVisualState::PreviousStep, NodeVisualState::NewThisStep { .. }) => {
                EdgeVisualState::NewThisStep
            }
            (NodeVisualState::PreviousStep, NodeVisualState::PreviousStep) => {
                EdgeVisualState::Previous
            }
            _ => EdgeVisualState::Unallocated,
        };
        edge_states.push(state);
    }

    // Active step framing bounds: include main-tree new nodes (and immediate
    // allocated parent anchors so the path context is visible). If the step has
    // only ascendancy new nodes, frame those; if no new nodes, frame all current
    // main-tree nodes, falling back to class_start_bounds.
    let active_step_bounds =
        compute_active_step_bounds(graph, &new_set, &current_set, class_start_bounds);

    let total_allocated_count = current_set
        .iter()
        .filter(|&&idx| graph.nodes[idx].kind != NodeKind::Start)
        .count();

    // Compute "Next Up" frontier: unallocated guide nodes directly adjacent to
    // `(effective_taken ∩ current_set) ∪ {class_start_idx, asc_start_idx}` over
    // same-ascendancy non-cross-ascendancy edges.
    let mut frontier_seeds: HashSet<usize> = current_set
        .iter()
        .copied()
        .filter(|&idx| is_live_allocated[idx] || graph.nodes[idx].kind == NodeKind::Start)
        .collect();
    if let Some(cs) = class_start_idx {
        frontier_seeds.insert(cs);
    }
    if let Some(asc_idx) = asc_start_idx {
        frontier_seeds.insert(asc_idx);
    }

    let mut is_next_frontier = vec![false; graph.nodes.len()];
    for &idx in &current_set {
        if graph.nodes[idx].kind == NodeKind::Start || is_live_allocated[idx] {
            continue;
        }
        let idx_asc = graph.nodes[idx].ascendancy.as_deref();
        let touches_seed = graph.adjacency[idx].iter().any(|&nb| {
            frontier_seeds.contains(&nb) && graph.nodes[nb].ascendancy.as_deref() == idx_asc
        });
        if touches_seed {
            is_next_frontier[idx] = true;
        }
    }

    // Order `next_frontier_nodes` main-tree first, then ascendancy (matching
    // `branch_first_order_new_nodes` so unallocated main-tree nodes always take
    // `primary_next_node` priority over off-screen ascendancy clusters):
    // 1. main-tree `ordered_new_nodes` frontier
    // 2. main-tree `previous_nodes` frontier (cumulative branch-first order)
    // 3. ascendancy `ordered_new_nodes` frontier
    // 4. ascendancy `previous_nodes` frontier (cumulative branch-first order)
    let mut next_frontier_nodes: Vec<StepNodeSummary> = Vec::new();
    let mut seen_frontier: HashSet<usize> = HashSet::new();

    for item in &ordered_new_nodes {
        if graph.nodes[item.node_idx].ascendancy.is_none()
            && is_next_frontier[item.node_idx]
            && seen_frontier.insert(item.node_idx)
        {
            next_frontier_nodes.push(item.clone());
        }
    }

    let has_prev_frontier = previous_nodes
        .iter()
        .any(|p| is_next_frontier[p.node_idx] && !seen_frontier.contains(&p.node_idx));
    let cumulative_prev_order: Vec<usize> = if has_prev_frontier {
        let cumulative_target: HashSet<usize> = current_set
            .iter()
            .copied()
            .filter(|&idx| graph.nodes[idx].kind != NodeKind::Start)
            .collect();
        branch_first_order_new_nodes(
            graph,
            &current_set,
            &HashSet::new(),
            &cumulative_target,
            class_start_idx,
            asc_start_idx,
        )
    } else {
        Vec::new()
    };
    let prev_by_idx: HashMap<usize, &StepNodeSummary> =
        previous_nodes.iter().map(|p| (p.node_idx, p)).collect();

    for &idx in &cumulative_prev_order {
        if graph.nodes[idx].ascendancy.is_none()
            && is_next_frontier[idx]
            && seen_frontier.insert(idx)
            && let Some(summary) = prev_by_idx.get(&idx)
        {
            next_frontier_nodes.push((*summary).clone());
        }
    }

    for item in &ordered_new_nodes {
        if graph.nodes[item.node_idx].ascendancy.is_some()
            && is_next_frontier[item.node_idx]
            && seen_frontier.insert(item.node_idx)
        {
            next_frontier_nodes.push(item.clone());
        }
    }

    for &idx in &cumulative_prev_order {
        if graph.nodes[idx].ascendancy.is_some()
            && is_next_frontier[idx]
            && seen_frontier.insert(idx)
            && let Some(summary) = prev_by_idx.get(&idx)
        {
            next_frontier_nodes.push((*summary).clone());
        }
    }

    let primary_next_node = next_frontier_nodes.first().map(|s| s.node_idx);

    TreeStepDiff {
        step_index: clamped_idx,
        step_count,
        step_label,
        base_class,
        ascendancy,
        node_states,
        is_live_allocated,
        is_next_frontier,
        node_weapon_sets,
        edge_states,
        new_count: ordered_new_nodes.len(),
        removed_count: removed_nodes.len(),
        total_allocated_count,
        ordered_new_nodes,
        next_frontier_nodes,
        primary_next_node,
        previous_nodes,
        removed_nodes,
        active_step_bounds,
        class_start_bounds,
        ascendancy_bounds,
        full_tree_bounds,
    }
}

fn collect_step_current_set(
    graph: &PassiveTreeGraph,
    pack: &BuildPack,
    step_idx: usize,
) -> (HashSet<usize>, Option<usize>, Option<usize>) {
    let base_class = pack_base_class(graph, pack);
    let ascendancy = pack_ascendancy(graph, pack);
    let class_start_idx = graph
        .class_start_id(&base_class)
        .and_then(|id| graph.index_by_skill_id(id));
    let asc_start_idx = ascendancy
        .as_deref()
        .and_then(|asc| graph.ascendancy_start_id(asc))
        .and_then(|id| graph.index_by_skill_id(id));

    let mut current_set: HashSet<usize> = HashSet::new();
    if !pack.tree_steps.is_empty() {
        let clamped = step_idx.min(pack.tree_steps.len() - 1);
        let step = &pack.tree_steps[clamped];
        for &sid in &step.nodes {
            if let Some(idx) = graph.index_by_skill_id(sid) {
                current_set.insert(idx);
            }
        }
        for ids in step.weapon_set_nodes.values() {
            for &sid in ids {
                if let Some(idx) = graph.index_by_skill_id(sid) {
                    current_set.insert(idx);
                }
            }
        }
    } else if !pack.brackets.is_empty() {
        let clamped = step_idx.min(pack.brackets.len() - 1);
        for &sid in &pack.brackets[clamped].passive_node_ids {
            if let Some(idx) = graph.index_by_skill_id(sid) {
                current_set.insert(idx);
            }
        }
    }

    (current_set, class_start_idx, asc_start_idx)
}

/// Deterministic connected branch-first DFS ordering over `new_set` (`v0.2.5 F1`).
///
/// Walks main-tree nodes first (`ascendancy.is_none()`), then ascendancy nodes
/// (`ascendancy.is_some()`), strictly respecting same-ascendancy edges (never
/// traversing cross-ascendancy edges). Uses a deterministic BFS spanning-forest
/// pre-pass from `anchors` to score local cluster size and notable proximity,
/// then walks neighbor-to-neighbor via explicit DFS backtracking only at leaves.
pub fn branch_first_order_new_nodes(
    graph: &PassiveTreeGraph,
    current_set: &HashSet<usize>,
    previous_kept: &HashSet<usize>,
    new_set: &HashSet<usize>,
    class_start_idx: Option<usize>,
    asc_start_idx: Option<usize>,
) -> Vec<usize> {
    if new_set.is_empty() {
        return Vec::new();
    }

    let mut all_anchors: HashSet<usize> = previous_kept.clone();
    for &idx in current_set {
        if graph.nodes[idx].kind == NodeKind::Start {
            all_anchors.insert(idx);
        }
    }
    if let Some(cs) = class_start_idx {
        all_anchors.insert(cs);
    }
    if let Some(asc) = asc_start_idx {
        all_anchors.insert(asc);
    }

    let main_new: HashSet<usize> = new_set
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].ascendancy.is_none())
        .collect();
    let main_anchors: HashSet<usize> = all_anchors
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].ascendancy.is_none())
        .collect();

    let asc_new: HashSet<usize> = new_set
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].ascendancy.is_some())
        .collect();
    let asc_anchors: HashSet<usize> = all_anchors
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].ascendancy.is_some())
        .collect();

    let mut ordered = Vec::with_capacity(new_set.len());
    ordered.extend(branch_first_walk_partition(graph, &main_anchors, &main_new));
    ordered.extend(branch_first_walk_partition(graph, &asc_anchors, &asc_new));
    ordered
}

fn branch_first_walk_partition(
    graph: &PassiveTreeGraph,
    anchors: &HashSet<usize>,
    target_new: &HashSet<usize>,
) -> Vec<usize> {
    if target_new.is_empty() {
        return Vec::new();
    }

    // 1. Deterministic BFS spanning-forest pre-pass from `anchors` (sorted by skill_id asc).
    let mut anchor_list: Vec<usize> = anchors.iter().copied().collect();
    anchor_list.sort_by_key(|&idx| graph.nodes[idx].skill_id);

    let mut bfs_visited: HashSet<usize> = anchors.clone();
    let mut queue: VecDeque<usize> = anchor_list.into_iter().collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut bfs_order: Vec<usize> = Vec::with_capacity(target_new.len());

    while let Some(u) = queue.pop_front() {
        let u_asc = graph.nodes[u].ascendancy.as_deref();
        let mut nbs: Vec<usize> = graph.adjacency[u]
            .iter()
            .copied()
            .filter(|&v| {
                target_new.contains(&v)
                    && !bfs_visited.contains(&v)
                    && graph.nodes[v].ascendancy.as_deref() == u_asc
            })
            .collect();
        nbs.sort_by_key(|&idx| graph.nodes[idx].skill_id);
        for v in nbs {
            if bfs_visited.insert(v) {
                children.entry(u).or_default().push(v);
                bfs_order.push(v);
                queue.push_back(v);
            }
        }
    }

    // Compute `bfs_subtree_size[v]` and `min_notable_depth[v]` bottom-up.
    let mut bfs_subtree_size: HashMap<usize, usize> = HashMap::with_capacity(bfs_order.len());
    let mut min_notable_depth: HashMap<usize, u16> = HashMap::with_capacity(bfs_order.len());
    for &v in bfs_order.iter().rev() {
        let mut size = 1usize;
        let mut best_depth =
            if matches!(graph.nodes[v].kind, NodeKind::Notable | NodeKind::Keystone) {
                0u16
            } else {
                u16::MAX
            };
        if let Some(ch) = children.get(&v) {
            for &c in ch {
                size += bfs_subtree_size.get(&c).copied().unwrap_or(1);
                let cd = min_notable_depth.get(&c).copied().unwrap_or(u16::MAX);
                if cd != u16::MAX {
                    best_depth = best_depth.min(cd.saturating_add(1));
                }
            }
        }
        bfs_subtree_size.insert(v, size);
        min_notable_depth.insert(v, best_depth);
    }

    // 2. Graph-level branch-first DFS walk.
    let mut visited: HashSet<usize> = HashSet::with_capacity(target_new.len());
    let mut ordered: Vec<usize> = Vec::with_capacity(target_new.len());

    // Precompute candidate roots directly adjacent to `anchors` over same-ascendancy edges.
    let mut root_candidates: Vec<usize> = target_new
        .iter()
        .copied()
        .filter(|&v| {
            let v_asc = graph.nodes[v].ascendancy.as_deref();
            graph.adjacency[v]
                .iter()
                .any(|&nb| anchors.contains(&nb) && graph.nodes[nb].ascendancy.as_deref() == v_asc)
        })
        .collect();
    root_candidates.sort_by_key(|&v| {
        (
            min_notable_depth.get(&v).copied().unwrap_or(u16::MAX),
            bfs_subtree_size.get(&v).copied().unwrap_or(1),
            graph.nodes[v].skill_id,
        )
    });

    for root in root_candidates {
        if !visited.insert(root) {
            continue;
        }
        ordered.push(root);
        let mut stack = vec![root];

        while let Some(&u) = stack.last() {
            let u_asc = graph.nodes[u].ascendancy.as_deref();
            let next_neighbor = graph.adjacency[u]
                .iter()
                .copied()
                .filter(|&v| {
                    target_new.contains(&v)
                        && !visited.contains(&v)
                        && graph.nodes[v].ascendancy.as_deref() == u_asc
                })
                .min_by_key(|&v| {
                    let sub_size = bfs_subtree_size.get(&v).copied().unwrap_or(1);
                    let dead_end_small = sub_size == 1
                        && !matches!(graph.nodes[v].kind, NodeKind::Notable | NodeKind::Keystone);
                    let notable_d = min_notable_depth.get(&v).copied().unwrap_or(u16::MAX);
                    (dead_end_small, notable_d, sub_size, graph.nodes[v].skill_id)
                });

            if let Some(v) = next_neighbor {
                visited.insert(v);
                ordered.push(v);
                stack.push(v);
            } else {
                stack.pop();
            }
        }
    }

    // Append any disconnected nodes (possible on user-imported packs) in ascending skill_id order.
    if ordered.len() < target_new.len() {
        let mut remaining: Vec<usize> = target_new
            .iter()
            .copied()
            .filter(|idx| !visited.contains(idx))
            .collect();
        remaining.sort_by_key(|&idx| graph.nodes[idx].skill_id);
        ordered.extend(remaining);
    }

    ordered
}

/// Returns the full cumulative step nodes ordered from point 1 via branch-first
/// DFS starting from `{class_start_idx, asc_start_idx}` (excluding free `Start`
/// nodes), used by `Sync Count` (`v0.2.5 F1`).
pub fn ordered_cumulative_step_nodes(
    graph: &PassiveTreeGraph,
    pack: &BuildPack,
    step_idx: usize,
) -> Vec<u32> {
    let (current_set, class_start_idx, asc_start_idx) =
        collect_step_current_set(graph, pack, step_idx);
    let target_set: HashSet<usize> = current_set
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].kind != NodeKind::Start)
        .collect();
    if target_set.is_empty() {
        return Vec::new();
    }
    branch_first_order_new_nodes(
        graph,
        &current_set,
        &HashSet::new(),
        &target_set,
        class_start_idx,
        asc_start_idx,
    )
    .into_iter()
    .map(|idx| graph.nodes[idx].skill_id)
    .collect()
}

/// Computes the shortest connected path inside `step_idx` from the current taken
/// frontier `(effective_taken ∩ current_set) ∪ {class_start_idx, asc_start_idx}`
/// to `target_skill_id` (`v0.2.5 F1`, 1-click "Mark Path Taken up to Here").
///
/// Excludes `NodeKind::Start` and already-taken nodes. Returns empty if already
/// taken or absent from `current_set`; if disconnected inside an imported pack,
/// returns `vec![target_skill_id]`.
pub fn shortest_connected_path_to_node(
    graph: &PassiveTreeGraph,
    pack: &BuildPack,
    step_idx: usize,
    effective_taken: &BTreeSet<u32>,
    target_skill_id: u32,
) -> Vec<u32> {
    let (current_set, class_start_idx, asc_start_idx) =
        collect_step_current_set(graph, pack, step_idx);
    let Some(target_idx) = graph.index_by_skill_id(target_skill_id) else {
        return Vec::new();
    };
    if !current_set.contains(&target_idx)
        || graph.nodes[target_idx].kind == NodeKind::Start
        || effective_taken.contains(&graph.nodes[target_idx].skill_id)
    {
        return Vec::new();
    }

    let mut seed_set: HashSet<usize> = current_set
        .iter()
        .copied()
        .filter(|&idx| {
            graph.nodes[idx].kind == NodeKind::Start
                || effective_taken.contains(&graph.nodes[idx].skill_id)
        })
        .collect();
    if let Some(cs) = class_start_idx {
        seed_set.insert(cs);
    }
    if let Some(asc) = asc_start_idx {
        seed_set.insert(asc);
    }

    let mut seeds: Vec<usize> = seed_set.iter().copied().collect();
    seeds.sort_by_key(|&idx| graph.nodes[idx].skill_id);

    let mut visited: HashSet<usize> = seed_set.clone();
    let mut parent: HashMap<usize, usize> = HashMap::new();
    let mut queue: VecDeque<usize> = seeds.into_iter().collect();
    let mut found = false;

    while let Some(u) = queue.pop_front() {
        let u_asc = graph.nodes[u].ascendancy.as_deref();
        let mut nbs: Vec<usize> = graph.adjacency[u]
            .iter()
            .copied()
            .filter(|&v| {
                current_set.contains(&v)
                    && !visited.contains(&v)
                    && graph.nodes[v].ascendancy.as_deref() == u_asc
            })
            .collect();
        nbs.sort_by_key(|&idx| graph.nodes[idx].skill_id);

        for v in nbs {
            if visited.insert(v) {
                parent.insert(v, u);
                if v == target_idx {
                    found = true;
                    break;
                }
                queue.push_back(v);
            }
        }
        if found {
            break;
        }
    }

    if !found {
        return vec![graph.nodes[target_idx].skill_id];
    }

    let mut rev_path: Vec<u32> = Vec::new();
    let mut cur = target_idx;
    while !seed_set.contains(&cur) {
        if graph.nodes[cur].kind != NodeKind::Start {
            rev_path.push(graph.nodes[cur].skill_id);
        }
        let Some(&p) = parent.get(&cur) else {
            break;
        };
        cur = p;
    }
    rev_path.reverse();
    rev_path
}

fn compute_active_step_bounds(
    graph: &PassiveTreeGraph,
    new_set: &HashSet<usize>,
    current_set: &HashSet<usize>,
    fallback: WorldRect,
) -> WorldRect {
    // Prefer framing main-tree new nodes (plus their immediate allocated main-tree
    // parent anchors) so adding 2 ascendancy nodes far off in a corner doesn't
    // zoom the camera out to 16,000 units across empty space.
    let mut focus_indices: Vec<usize> = new_set
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].ascendancy.is_none())
        .collect();

    if focus_indices.is_empty() {
        focus_indices = new_set.iter().copied().collect();
    }

    if !focus_indices.is_empty() {
        let mut points: Vec<[f32; 2]> = Vec::with_capacity(focus_indices.len() * 2);
        for &idx in &focus_indices {
            let n = &graph.nodes[idx];
            points.push([n.x, n.y]);
            for &nb in &graph.adjacency[idx] {
                if current_set.contains(&nb) && graph.nodes[nb].ascendancy == n.ascendancy {
                    let pn = &graph.nodes[nb];
                    points.push([pn.x, pn.y]);
                }
            }
        }
        if let Some(rect) = WorldRect::from_points(points) {
            return rect.expand(350.0);
        }
    }

    let main_current: Vec<[f32; 2]> = current_set
        .iter()
        .copied()
        .filter(|&idx| graph.nodes[idx].ascendancy.is_none())
        .map(|idx| [graph.nodes[idx].x, graph.nodes[idx].y])
        .collect();
    if let Some(rect) = WorldRect::from_points(main_current) {
        return rect.expand(350.0);
    }

    fallback
}

/// Uniform 2D grid hash (`CELL_SIZE = 500.0`) providing $O(1)$ hover hit-testing
/// over all `5,023` PoE 2 `1.0` passive nodes.
#[derive(Debug, Clone)]
pub struct TreeHitIndex {
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl TreeHitIndex {
    pub fn build(graph: &PassiveTreeGraph) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::with_capacity(1024);
        for (idx, node) in graph.nodes.iter().enumerate() {
            let key = cell_coords(node.x, node.y);
            cells.entry(key).or_default().push(idx);
        }
        Self { cells }
    }

    /// Finds the nearest passive node to `world_pos` within `max_world_radius`
    /// by inspecting the `3×3` neighbor cells (or wider span if `max_world_radius > CELL_SIZE`).
    pub fn hit_test(
        &self,
        graph: &PassiveTreeGraph,
        world_pos: [f32; 2],
        max_world_radius: f32,
    ) -> Option<usize> {
        if max_world_radius <= 0.0 || !world_pos[0].is_finite() || !world_pos[1].is_finite() {
            return None;
        }
        let (cx, cy) = cell_coords(world_pos[0], world_pos[1]);
        let span = (max_world_radius / HIT_INDEX_CELL_SIZE).ceil().max(1.0) as i32;
        let max_dist_sq = max_world_radius * max_world_radius;

        let mut best: Option<(usize, f32)> = None;
        for gx in (cx - span)..=(cx + span) {
            for gy in (cy - span)..=(cy + span) {
                let Some(bucket) = self.cells.get(&(gx, gy)) else {
                    continue;
                };
                for &idx in bucket {
                    let n = &graph.nodes[idx];
                    let dx = n.x - world_pos[0];
                    let dy = n.y - world_pos[1];
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq <= max_dist_sq {
                        let is_better = match best {
                            None => true,
                            Some((best_idx, best_d2)) => {
                                dist_sq < best_d2 || (dist_sq == best_d2 && idx < best_idx)
                            }
                        };
                        if is_better {
                            best = Some((idx, dist_sq));
                        }
                    }
                }
            }
        }
        best.map(|(idx, _)| idx)
    }
}

fn cell_coords(x: f32, y: f32) -> (i32, i32) {
    (
        (x / HIT_INDEX_CELL_SIZE).floor() as i32,
        (y / HIT_INDEX_CELL_SIZE).floor() as i32,
    )
}

/// Searches passive tree nodes by name, `string_id`, stat text, or `isSwitchable`
/// override text, ranking Keystones > Notables > Ascendancy > Jewel > Small > Start.
pub fn search_nodes(graph: &PassiveTreeGraph, query: &str, limit: usize) -> Vec<usize> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut matches: Vec<(u8, u8, u32, usize)> = Vec::new();
    for (idx, node) in graph.nodes.iter().enumerate() {
        let name_lower = node.name.to_ascii_lowercase();
        let match_rank = if name_lower == needle {
            Some(0u8)
        } else if name_lower.starts_with(&needle) {
            Some(1u8)
        } else if name_lower.contains(&needle)
            || node.overrides.iter().any(|ov| {
                ov.name
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
            })
        {
            Some(2u8)
        } else if node.string_id.to_ascii_lowercase().contains(&needle) {
            Some(3u8)
        } else if node
            .stats
            .iter()
            .any(|s| s.to_ascii_lowercase().contains(&needle))
            || node.overrides.iter().any(|ov| {
                ov.stats.as_deref().is_some_and(|stats| {
                    stats
                        .iter()
                        .any(|s| s.to_ascii_lowercase().contains(&needle))
                })
            })
        {
            Some(4u8)
        } else {
            None
        };

        if let Some(m_rank) = match_rank {
            let kind_rank = match node.kind {
                NodeKind::Keystone => 0u8,
                NodeKind::Notable => 1u8,
                NodeKind::Ascendancy => 2u8,
                NodeKind::Jewel => 3u8,
                NodeKind::Small => 4u8,
                NodeKind::Start => 5u8,
            };
            matches.push((kind_rank, m_rank, node.skill_id, idx));
        }
    }

    matches.sort_unstable();
    matches
        .into_iter()
        .take(limit)
        .map(|(_, _, _, idx)| idx)
        .collect()
}

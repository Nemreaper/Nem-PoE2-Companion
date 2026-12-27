use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use serde::Deserialize;
use thiserror::Error;

const EMBEDDED_TREE_1_0_GZ: &[u8] = include_bytes!("../data/tree_1_0.json.gz");

/// Semantic kind of a passive tree node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKind {
    Start,
    Small,
    Notable,
    Keystone,
    Jewel,
    Ascendancy,
}

impl NodeKind {
    /// Human-readable kind badge for tooltips and rails.
    pub fn display_name(self) -> &'static str {
        match self {
            NodeKind::Start => "Start",
            NodeKind::Small => "Small",
            NodeKind::Notable => "Notable",
            NodeKind::Keystone => "Keystone",
            NodeKind::Jewel => "Jewel",
            NodeKind::Ascendancy => "Ascendancy",
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            0 => NodeKind::Start,
            2 => NodeKind::Notable,
            3 => NodeKind::Keystone,
            4 => NodeKind::Jewel,
            5 => NodeKind::Ascendancy,
            _ => NodeKind::Small,
        }
    }
}

/// Per-class or per-ascendancy override on an `isSwitchable` node (`V2-F7`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchableOverride {
    /// Base class or ascendancy key (e.g. `"Shadow"`, `"Huntress"`, `"Abyssal Lich"`).
    pub key: String,
    pub alt_skill_id: Option<u32>,
    pub name: Option<String>,
    pub stats: Option<Vec<String>>,
}

/// Positioned PoE 2 `1.0` passive tree node.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeNode {
    pub skill_id: u32,
    pub string_id: String,
    pub name: String,
    pub kind: NodeKind,
    pub x: f32,
    pub y: f32,
    /// Strictly 1-based upstream group index (`groups[group_id - 1]`).
    pub group_id: u32,
    pub orbit: u8,
    pub ascendancy: Option<String>,
    pub stats: Vec<String>,
    pub is_attribute: bool,
    pub overrides: Vec<SwitchableOverride>,
}

/// Precomputed edge curve geometry matching PoB2 `PassiveTree.lua:657-740`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgeGeometry {
    Straight,
    Arc {
        center: [f32; 2],
        radius: f32,
        /// Start angle in radians (`atan2(y - cy, x - cx)`).
        start_angle: f32,
        /// Signed angular sweep in radians (`|sweep_angle| <= PI`).
        sweep_angle: f32,
    },
}

/// Unique undirected edge connecting `nodes[a]` and `nodes[b]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeEdge {
    pub a: usize,
    pub b: usize,
    pub orbit: i32,
    pub is_cross_ascendancy: bool,
    pub geometry: EdgeGeometry,
}

/// Canonical PoE 2 `1.0` ascendancy mapping derived from `tree.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AscendancyInternalEntry {
    pub internal_id: String,
    pub base_class: String,
    pub ascendancy_name: String,
}

#[derive(Debug, Error, Clone)]
pub enum TreeGraphError {
    #[error("failed to decode embedded passive tree JSON: {0}")]
    Decode(String),
    #[error("embedded passive tree graph failed integrity check: {0}")]
    Integrity(String),
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TreeConnectivityError {
    #[error("unknown base class '{0}' (no class start node in tree graph)")]
    UnknownClass(String),
    #[error("unknown ascendancy '{0}' (no ascendancy start node in tree graph)")]
    UnknownAscendancy(String),
    #[error("unknown passive skill_id {0} in PoE 2 1.0 tree graph")]
    UnknownNodeId(u32),
    #[error("passive node {skill_id} belongs to ascendancy '{found}', expected '{expected:?}'")]
    WrongAscendancy {
        skill_id: u32,
        found: String,
        expected: Option<String>,
    },
    #[error(
        "passive node {skill_id} ('{name}') is not connected to the previously allocated {subtree} prefix"
    )]
    DisconnectedNode {
        skill_id: u32,
        name: String,
        subtree: &'static str,
    },
}

/// In-memory PoE 2 `1.0` passive tree graph loaded lazily via `OnceLock`.
#[derive(Debug)]
pub struct PassiveTreeGraph {
    pub tree_version: String,
    pub upstream_commit: String,
    pub upstream_sha256: String,
    pub orbit_radii: Vec<f32>,
    /// 0-indexed group centers; lookup for 1-based `group_id` is `groups[group_id - 1]`.
    pub groups: Vec<[f32; 2]>,
    pub nodes: Vec<TreeNode>,
    pub edges: Vec<TreeEdge>,
    /// Strictly undirected adjacency list (`adjacency[a]` contains `b` iff `adjacency[b]` contains `a`).
    pub adjacency: Vec<Vec<usize>>,
    /// Maps base class name (canonical casing) -> class start `skill_id`.
    pub class_starts: HashMap<String, u32>,
    /// Maps ascendancy name (canonical casing) -> ascendancy start `skill_id`.
    pub ascendancy_starts: HashMap<String, u32>,
    /// Exact 27 ascendancy internal IDs from `classes[].ascendancies[].internalId`.
    pub ascendancy_internal_ids: Vec<AscendancyInternalEntry>,
    /// Maps primary `skill_id` AND every `isSwitchable` `alt_skill_id` -> `node_idx`.
    pub by_skill_id: HashMap<u32, usize>,
    /// Maps exact `string_id` -> `node_idx`.
    pub by_string_id: HashMap<String, usize>,
    /// Maps lowercased `string_id` -> `node_idx`.
    by_string_id_lower: HashMap<String, usize>,
    /// Maps lowercased node name -> `node_idx` ONLY when the name is globally unique (`V2-N6`).
    by_unique_name_lower: HashMap<String, usize>,
}

#[derive(Deserialize)]
struct CompactTreePayload {
    schema: u32,
    tree_version: String,
    upstream_commit: String,
    upstream_sha256: String,
    orbit_radii: Vec<i32>,
    groups: Vec<[i32; 2]>,
    class_starts: HashMap<String, u32>,
    ascendancy_starts: HashMap<String, u32>,
    ascendancy_internal_ids: Vec<[String; 3]>,
    ascendancy_names: Vec<String>,
    nodes: Vec<CompactNodeRow>,
    edges: Vec<[i64; 4]>,
    switchable_overrides: Vec<CompactSwitchableRow>,
}

#[derive(Deserialize)]
struct CompactNodeRow(
    u32,           // skill_id
    String,        // string_id
    String,        // name
    u8,            // kind_code
    i32,           // x
    i32,           // y
    u32,           // group_id (1-based)
    u8,            // orbit
    Option<usize>, // ascendancy_names index
    Vec<String>,   // stats
    u8,            // is_attribute
);

#[derive(Deserialize)]
struct CompactSwitchableRow(
    usize,               // node_idx
    String,              // key (base class or ascendancy)
    Option<u32>,         // alt_skill_id
    Option<String>,      // name
    Option<Vec<String>>, // stats
);

/// Returns the lazily decoded static PoE 2 `1.0` passive tree graph.
pub fn load_embedded_tree() -> Result<&'static PassiveTreeGraph, TreeGraphError> {
    static GRAPH: OnceLock<Result<PassiveTreeGraph, TreeGraphError>> = OnceLock::new();
    match GRAPH.get_or_init(|| PassiveTreeGraph::from_gzip_bytes(EMBEDDED_TREE_1_0_GZ)) {
        Ok(graph) => Ok(graph),
        Err(err) => Err(err.clone()),
    }
}

/// Warms the embedded PoE 2 `1.0` passive tree graph on a background thread so
/// opening Tab 2 never stalls the UI thread.
pub fn warm_embedded_tree_async() {
    static WARMED: OnceLock<()> = OnceLock::new();
    WARMED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("nem-tree-warmup".to_string())
            .spawn(|| {
                let _ = load_embedded_tree();
            });
    });
}

impl PassiveTreeGraph {
    /// Decodes a gzipped compact tree graph payload produced by `Scripts/Build-Tree-Graph.py`.
    pub fn from_gzip_bytes(bytes: &[u8]) -> Result<Self, TreeGraphError> {
        let decoder = GzDecoder::new(bytes);
        let payload: CompactTreePayload =
            serde_json::from_reader(decoder).map_err(|e| TreeGraphError::Decode(e.to_string()))?;
        if payload.schema != 1 {
            return Err(TreeGraphError::Integrity(format!(
                "unsupported tree asset schema {}",
                payload.schema
            )));
        }

        let orbit_radii: Vec<f32> = payload.orbit_radii.iter().map(|&r| r as f32).collect();
        let groups: Vec<[f32; 2]> = payload
            .groups
            .iter()
            .map(|&[gx, gy]| [gx as f32, gy as f32])
            .collect();

        let mut nodes = Vec::with_capacity(payload.nodes.len());
        let mut by_skill_id = HashMap::with_capacity(payload.nodes.len() + 256);
        let mut by_string_id = HashMap::with_capacity(payload.nodes.len());
        let mut by_string_id_lower = HashMap::with_capacity(payload.nodes.len());
        let mut name_counts: HashMap<String, Option<usize>> =
            HashMap::with_capacity(payload.nodes.len());

        for (idx, row) in payload.nodes.into_iter().enumerate() {
            let ascendancy = match row.8 {
                Some(asc_idx) => Some(payload.ascendancy_names.get(asc_idx).cloned().ok_or_else(
                    || {
                        TreeGraphError::Integrity(format!(
                            "invalid ascendancy index {asc_idx} on node {}",
                            row.0
                        ))
                    },
                )?),
                None => None,
            };

            by_skill_id.insert(row.0, idx);
            if !row.1.is_empty() {
                by_string_id_lower.insert(row.1.to_ascii_lowercase(), idx);
                by_string_id.insert(row.1.clone(), idx);
            }
            let lower_name = row.2.trim().to_ascii_lowercase();
            if !lower_name.is_empty() {
                name_counts
                    .entry(lower_name)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(idx));
            }

            nodes.push(TreeNode {
                skill_id: row.0,
                string_id: row.1,
                name: row.2,
                kind: NodeKind::from_code(row.3),
                x: row.4 as f32,
                y: row.5 as f32,
                group_id: row.6,
                orbit: row.7,
                ascendancy,
                stats: row.9,
                is_attribute: row.10 != 0,
                overrides: Vec::new(),
            });
        }

        // Attach isSwitchable overrides and index alt_skill_id -> idx (V2-F7).
        for sw in payload.switchable_overrides {
            let Some(node) = nodes.get_mut(sw.0) else {
                return Err(TreeGraphError::Integrity(format!(
                    "switchable override references out-of-range node index {}",
                    sw.0
                )));
            };
            if let Some(alt_id) = sw.2 {
                by_skill_id.entry(alt_id).or_insert(sw.0);
            }
            if let Some(override_name) = &sw.3 {
                let lower = override_name.trim().to_ascii_lowercase();
                if !lower.is_empty() {
                    name_counts
                        .entry(lower)
                        .and_modify(|slot| {
                            if *slot != Some(sw.0) {
                                *slot = None;
                            }
                        })
                        .or_insert(Some(sw.0));
                }
            }
            node.overrides.push(SwitchableOverride {
                key: sw.1,
                alt_skill_id: sw.2,
                name: sw.3,
                stats: sw.4,
            });
        }

        let by_unique_name_lower: HashMap<String, usize> = name_counts
            .into_iter()
            .filter_map(|(k, v)| v.map(|idx| (k, idx)))
            .collect();

        let mut edges = Vec::with_capacity(payload.edges.len());
        let mut adjacency = vec![Vec::new(); nodes.len()];
        for [a_raw, b_raw, orbit_raw, cross_raw] in payload.edges {
            let a = a_raw as usize;
            let b = b_raw as usize;
            if a >= nodes.len() || b >= nodes.len() || a == b {
                return Err(TreeGraphError::Integrity(format!(
                    "invalid edge endpoints ({a}, {b})"
                )));
            }
            let orbit = orbit_raw as i32;
            let is_cross_ascendancy = cross_raw != 0;
            let geometry =
                compute_edge_geometry(&nodes[a], &nodes[b], orbit, &orbit_radii, &groups);
            edges.push(TreeEdge {
                a,
                b,
                orbit,
                is_cross_ascendancy,
                geometry,
            });
            adjacency[a].push(b);
            adjacency[b].push(a);
        }

        let ascendancy_internal_ids = payload
            .ascendancy_internal_ids
            .into_iter()
            .map(
                |[internal_id, base_class, ascendancy_name]| AscendancyInternalEntry {
                    internal_id,
                    base_class,
                    ascendancy_name,
                },
            )
            .collect();

        Ok(Self {
            tree_version: payload.tree_version,
            upstream_commit: payload.upstream_commit,
            upstream_sha256: payload.upstream_sha256,
            orbit_radii,
            groups,
            nodes,
            edges,
            adjacency,
            class_starts: payload.class_starts,
            ascendancy_starts: payload.ascendancy_starts,
            ascendancy_internal_ids,
            by_skill_id,
            by_string_id,
            by_string_id_lower,
            by_unique_name_lower,
        })
    }

    /// Looks up a node index by primary `skill_id` or `isSwitchable` `alt_skill_id`.
    pub fn index_by_skill_id(&self, skill_id: u32) -> Option<usize> {
        self.by_skill_id.get(&skill_id).copied()
    }

    /// Looks up a node by primary `skill_id` or `isSwitchable` `alt_skill_id`.
    pub fn node_by_skill_id(&self, skill_id: u32) -> Option<&TreeNode> {
        self.index_by_skill_id(skill_id).map(|idx| &self.nodes[idx])
    }

    /// Looks up a node by `string_id` (exact match first, then ASCII case-insensitive).
    pub fn node_by_string_id(&self, string_id: &str) -> Option<&TreeNode> {
        let trimmed = string_id.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.by_string_id
            .get(trimmed)
            .or_else(|| self.by_string_id_lower.get(&trimmed.to_ascii_lowercase()))
            .map(|&idx| &self.nodes[idx])
    }

    /// Unified node resolution seam (`V2-N6`):
    /// 1. `skill_id` (including `alt_skill_id`)
    /// 2. `string_id`
    /// 3. **Unique-only** case-insensitive `name_fallback` (returns `None` when
    ///    multiple nodes share the name, preventing false matches on e.g. `"Evasion"`).
    pub fn resolve_node(
        &self,
        skill_id: Option<u32>,
        string_id: Option<&str>,
        name_fallback: Option<&str>,
    ) -> Option<&TreeNode> {
        if let Some(id) = skill_id
            && let Some(node) = self.node_by_skill_id(id)
        {
            return Some(node);
        }
        if let Some(sid) = string_id
            && let Some(node) = self.node_by_string_id(sid)
        {
            return Some(node);
        }
        if let Some(name) = name_fallback {
            let key = name.trim().to_ascii_lowercase();
            if !key.is_empty()
                && let Some(&idx) = self.by_unique_name_lower.get(&key)
            {
                return Some(&self.nodes[idx]);
            }
        }
        None
    }

    /// Resolves `isSwitchable` per-class / per-ascendancy display name and stats (`V2-F7`).
    ///
    /// Pass the **base class name** (e.g. `"Shadow"`, `"Huntress"`, `"Duelist"`) as
    /// `class_name` and optional ascendancy (e.g. `Some("Abyssal Lich")`) as `ascendancy`.
    pub fn effective_node<'a>(
        &'a self,
        idx: usize,
        class_name: &str,
        ascendancy: Option<&str>,
    ) -> (&'a str, &'a [String]) {
        let node = &self.nodes[idx];
        if node.overrides.is_empty() {
            return (node.name.as_str(), node.stats.as_slice());
        }
        let matched = ascendancy
            .and_then(|asc| {
                let needle = asc.trim();
                node.overrides
                    .iter()
                    .find(|ov| ov.key.eq_ignore_ascii_case(needle))
            })
            .or_else(|| {
                let needle = class_name.trim();
                node.overrides
                    .iter()
                    .find(|ov| ov.key.eq_ignore_ascii_case(needle))
            });

        if let Some(ov) = matched {
            let name = ov.name.as_deref().unwrap_or(node.name.as_str());
            let stats = ov.stats.as_deref().unwrap_or(node.stats.as_slice());
            (name, stats)
        } else {
            (node.name.as_str(), node.stats.as_slice())
        }
    }

    /// Looks up the class start `skill_id` (case-insensitive).
    pub fn class_start_id(&self, class_name: &str) -> Option<u32> {
        let needle = class_name.trim();
        self.class_starts.get(needle).copied().or_else(|| {
            self.class_starts
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(needle))
                .map(|(_, &v)| v)
        })
    }

    /// Looks up the ascendancy start `skill_id` (case-insensitive).
    pub fn ascendancy_start_id(&self, ascendancy: &str) -> Option<u32> {
        let needle = ascendancy.trim();
        self.ascendancy_starts.get(needle).copied().or_else(|| {
            self.ascendancy_starts
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(needle))
                .map(|(_, &v)| v)
        })
    }

    /// Validates that an ordered cumulative passive path for a bundled preset
    /// resolves every ID and connects strictly prefix-by-prefix to `class_starts[class_name]`
    /// via main-tree edges only, and (when ascendancy nodes are present) to
    /// `ascendancy_starts[asc]` via matching-ascendancy edges only (`V2-F6`).
    pub fn validate_connected_path(
        &self,
        class_name: &str,
        ascendancy: Option<&str>,
        ordered_ids: &[u32],
    ) -> Result<(), TreeConnectivityError> {
        let class_start_id = self
            .class_start_id(class_name)
            .ok_or_else(|| TreeConnectivityError::UnknownClass(class_name.to_string()))?;
        let class_start_idx = self
            .index_by_skill_id(class_start_id)
            .ok_or(TreeConnectivityError::UnknownNodeId(class_start_id))?;

        let asc_start_idx = match ascendancy {
            Some(asc) if !asc.trim().is_empty() => {
                let asc_id = self
                    .ascendancy_start_id(asc)
                    .ok_or_else(|| TreeConnectivityError::UnknownAscendancy(asc.to_string()))?;
                let idx = self
                    .index_by_skill_id(asc_id)
                    .ok_or(TreeConnectivityError::UnknownNodeId(asc_id))?;
                Some((asc.trim(), idx))
            }
            _ => None,
        };

        let mut seen_main: HashSet<usize> = HashSet::with_capacity(ordered_ids.len() + 1);
        seen_main.insert(class_start_idx);

        let mut seen_asc: HashSet<usize> = HashSet::new();
        if let Some((_, asc_idx)) = asc_start_idx {
            seen_asc.insert(asc_idx);
        }

        for &skill_id in ordered_ids {
            let idx = self
                .index_by_skill_id(skill_id)
                .ok_or(TreeConnectivityError::UnknownNodeId(skill_id))?;
            let node = &self.nodes[idx];

            match &node.ascendancy {
                None => {
                    if idx != class_start_idx {
                        let connected = self.adjacency[idx].iter().any(|&nb| {
                            self.nodes[nb].ascendancy.is_none() && seen_main.contains(&nb)
                        });
                        if !connected {
                            return Err(TreeConnectivityError::DisconnectedNode {
                                skill_id,
                                name: node.name.clone(),
                                subtree: "main-tree",
                            });
                        }
                    }
                    seen_main.insert(idx);
                }
                Some(node_asc) => {
                    let Some((expected_asc, expected_start_idx)) = asc_start_idx else {
                        return Err(TreeConnectivityError::WrongAscendancy {
                            skill_id,
                            found: node_asc.clone(),
                            expected: None,
                        });
                    };
                    // Abyssal Lich overrides Lich's ascendancy nodes in-place.
                    let asc_matches = node_asc.eq_ignore_ascii_case(expected_asc)
                        || (expected_asc.eq_ignore_ascii_case("Abyssal Lich")
                            && node_asc.eq_ignore_ascii_case("Lich"));
                    if !asc_matches {
                        return Err(TreeConnectivityError::WrongAscendancy {
                            skill_id,
                            found: node_asc.clone(),
                            expected: Some(expected_asc.to_string()),
                        });
                    }
                    if idx != expected_start_idx {
                        let connected = self.adjacency[idx].iter().any(|&nb| {
                            self.nodes[nb].ascendancy.as_deref() == Some(node_asc.as_str())
                                && seen_asc.contains(&nb)
                        });
                        if !connected {
                            return Err(TreeConnectivityError::DisconnectedNode {
                                skill_id,
                                name: node.name.clone(),
                                subtree: "ascendancy",
                            });
                        }
                    }
                    seen_asc.insert(idx);
                }
            }
        }

        Ok(())
    }
}

/// Computes exact PoB2 connector geometry (`PassiveTree.lua:657-740`).
fn compute_edge_geometry(
    n1: &TreeNode,
    n2: &TreeNode,
    edge_orbit: i32,
    orbit_radii: &[f32],
    groups: &[[f32; 2]],
) -> EdgeGeometry {
    // 1. Explicit forced-straight sentinel (`i32::MAX` = 2147483647).
    if edge_orbit == i32::MAX {
        return EdgeGeometry::Straight;
    }

    // 2. Signed non-zero chord orbit (`PassiveTree.lua:657-705`).
    if edge_orbit != 0 {
        let abs_orbit = edge_orbit.unsigned_abs() as usize;
        if let Some(&r) = orbit_radii.get(abs_orbit)
            && r > 0.0
        {
            let dx = n2.x - n1.x;
            let dy = n2.y - n1.y;
            let dist = dx.hypot(dy);
            if dist > 1e-4 && dist < 2.0 * r {
                let half_chord_sq = (dist * dist) * 0.25;
                let perp_mag = (r * r - half_chord_sq).max(0.0).sqrt();
                let sign = if edge_orbit > 0 { 1.0 } else { -1.0 };
                let perp = perp_mag * sign;
                let cx = n1.x + dx * 0.5 + perp * (dy / dist);
                let cy = n1.y + dy * 0.5 - perp * (dx / dist);
                return shortest_arc([cx, cy], r, [n1.x, n1.y], [n2.x, n2.y]);
            }
        }
        return EdgeGeometry::Straight;
    }

    // 3. Same-group, same non-zero orbit arc around `groups[group_id - 1]` (`PassiveTree.lua:708-740`).
    if n1.group_id == n2.group_id
        && n1.orbit == n2.orbit
        && n1.orbit > 0
        && let Some(&r) = orbit_radii.get(n1.orbit as usize)
        && r > 0.0
        && let Some(group_idx) = n1.group_id.checked_sub(1).map(|v| v as usize)
        && let Some(&center) = groups.get(group_idx)
    {
        return shortest_arc(center, r, [n1.x, n1.y], [n2.x, n2.y]);
    }

    EdgeGeometry::Straight
}

/// Computes the shorter circular arc (`|sweep_angle| <= PI`) between `p1` and `p2`
/// around `center` with radius `radius`.
fn shortest_arc(center: [f32; 2], radius: f32, p1: [f32; 2], p2: [f32; 2]) -> EdgeGeometry {
    let a1 = (p1[1] - center[1]).atan2(p1[0] - center[0]);
    let a2 = (p2[1] - center[1]).atan2(p2[0] - center[0]);
    let mut sweep = a2 - a1;
    while sweep > PI {
        sweep -= TAU;
    }
    while sweep < -PI {
        sweep += TAU;
    }
    if sweep.abs() < 1e-4 {
        return EdgeGeometry::Straight;
    }
    EdgeGeometry::Arc {
        center,
        radius,
        start_angle: a1,
        sweep_angle: sweep,
    }
}

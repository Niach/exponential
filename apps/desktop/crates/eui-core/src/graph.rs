//! #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md §2): the
//! Graph layout, the TS reference's `src/graph.ts`; both replay
//! `fixtures/graph.json`. [`graph_layout`]: nodes (each with its `wave` and
//! `lane`) and edges → node boxes and cubic edges on the app's wave grid
//! (the issue blocks graph); nothing here decides an order.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::json::number;

/// style.json `graph` (px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphGeometry {
    pub node_width: f64,
    pub compact_node_width: f64,
    pub node_height: f64,
    pub wave_gap: f64,
    pub lane_gap: f64,
    pub inset: f64,
    pub edge_width: f64,
    pub ring_width: f64,
}

pub const GRAPH: GraphGeometry = GraphGeometry { node_width: 176.0, compact_node_width: 112.0, node_height: 28.0, wave_gap: 24.0, lane_gap: 12.0, inset: 4.0, edge_width: 1.25, ring_width: 1.0 };

/// The edge tones (a `tone` value; anything else = `neutral`).
pub const GRAPH_TONES: [&str; 6] = ["neutral", "primary", "success", "warning", "danger", "info"];

#[derive(Debug, Clone, PartialEq)]
pub struct GraphNode {
    pub id: String,
    pub title: String,
    pub identifier: Option<String>,
    pub icon: Option<String>,
    pub icon_color: Option<String>,
    /// `primary` | `destructive`.
    pub ring: Option<&'static str>,
    pub wave: f64,
    pub lane: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl GraphNode {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "title": self.title, "identifier": self.identifier, "icon": self.icon, "iconColor": self.icon_color, "ring": self.ring,
            "wave": number(self.wave), "lane": number(self.lane),
            "x": number(self.x), "y": number(self.y), "width": number(self.width), "height": number(self.height),
        })
    }

    /// The node's accessible name: `identifier title`, the title alone
    /// without an identifier.
    pub fn label(&self) -> String {
        match &self.identifier {
            Some(i) => format!("{i} {}", self.title),
            None => self.title.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub tone: &'static str,
    pub dashed: bool,
    pub start: [f64; 2],
    pub c1: [f64; 2],
    pub c2: [f64; 2],
    pub end: [f64; 2],
}

impl GraphEdge {
    pub fn to_json(&self) -> Value {
        let p = |v: [f64; 2]| json!([number(v[0]), number(v[1])]);
        json!({"from": self.from, "to": self.to, "tone": self.tone, "dashed": self.dashed, "start": p(self.start), "c1": p(self.c1), "c2": p(self.c2), "end": p(self.end)})
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphLayout {
    /// `vertical` | `horizontal`.
    pub orientation: &'static str,
    pub width: f64,
    pub height: f64,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

impl GraphLayout {
    pub fn to_json(&self) -> Value {
        json!({
            "orientation": self.orientation, "width": number(self.width), "height": number(self.height),
            "nodes": self.nodes.iter().map(GraphNode::to_json).collect::<Vec<_>>(),
            "edges": self.edges.iter().map(GraphEdge::to_json).collect::<Vec<_>>(),
        })
    }
}

fn non_empty(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// A wave or lane: a finite number floored, below 0 = 0; anything else = 0.
fn slot(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|f| f.is_finite()).map_or(0.0, |f| f.floor().max(0.0) + 0.0),
        _ => 0.0,
    }
}

/// `horizontal` stays; anything else = `vertical`.
pub fn graph_orientation_of(value: Option<&Value>) -> &'static str {
    if value.and_then(Value::as_str) == Some("horizontal") {
        "horizontal"
    } else {
        "vertical"
    }
}

/// Nodes and edges → boxes and cubics (contract §2): dropped nodes without
/// a non-empty string id or with a repeated one, edges naming an unknown
/// node, self edges and repeated (from, to); input order. `vertical`: waves
/// are rows, lanes columns; `horizontal` transposes; `compact` narrows the
/// nodes. The box = the grid + `inset`; no nodes = 0 × 0.
pub fn graph_layout(nodes: Option<&Value>, edges: Option<&Value>, orientation: Option<&Value>, compact: bool, g: &GraphGeometry) -> GraphLayout {
    let orientation = graph_orientation_of(orientation);
    let vertical = orientation == "vertical";
    let w = if compact { g.compact_node_width } else { g.node_width };
    let h = g.node_height;
    let mut out: Vec<GraphNode> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in nodes.and_then(Value::as_array).into_iter().flatten() {
        let Some(n) = raw.as_object() else { continue };
        let Some(id) = non_empty(n.get("id")) else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let wave = slot(n.get("wave"));
        let lane = slot(n.get("lane"));
        let (col, row) = if vertical { (lane, wave) } else { (wave, lane) };
        let (col_gap, row_gap) = if vertical { (g.lane_gap, g.wave_gap) } else { (g.wave_gap, g.lane_gap) };
        let ring = match n.get("ring").and_then(Value::as_str) {
            Some("primary") => Some("primary"),
            Some("destructive") => Some("destructive"),
            _ => None,
        };
        out.push(GraphNode {
            id: id.to_string(),
            title: non_empty(n.get("title")).unwrap_or(id).to_string(),
            identifier: non_empty(n.get("identifier")).map(str::to_string),
            icon: non_empty(n.get("icon")).map(str::to_string),
            icon_color: non_empty(n.get("iconColor")).map(str::to_string),
            ring,
            wave,
            lane,
            x: g.inset + col * (w + col_gap),
            y: g.inset + row * (h + row_gap),
            width: w,
            height: h,
        });
    }
    let mut width: f64 = 0.0;
    let mut height: f64 = 0.0;
    for n in &out {
        width = width.max(n.x + n.width + g.inset);
        height = height.max(n.y + n.height + g.inset);
    }
    let by_id: HashMap<&str, &GraphNode> = out.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut pairs: HashSet<(String, String)> = HashSet::new();
    let mut out_edges: Vec<GraphEdge> = Vec::new();
    for raw in edges.and_then(Value::as_array).into_iter().flatten() {
        let Some(e) = raw.as_object() else { continue };
        let (Some(from), Some(to)) = (non_empty(e.get("from")), non_empty(e.get("to"))) else { continue };
        if from == to {
            continue;
        }
        let (Some(a), Some(b)) = (by_id.get(from), by_id.get(to)) else { continue };
        if !pairs.insert((from.to_string(), to.to_string())) {
            continue;
        }
        let tone = e.get("tone").and_then(Value::as_str).and_then(|t| GRAPH_TONES.iter().find(|v| **v == t).copied()).unwrap_or("neutral");
        let (start, end, c1, c2);
        if vertical {
            start = [a.x + a.width / 2.0, a.y + a.height];
            end = [b.x + b.width / 2.0, b.y];
            let dy = end[1] - start[1];
            let bend = if dy > 0.0 { dy / 2.0 } else { (g.wave_gap / 2.0).max(dy.abs() / 2.0) };
            c1 = [start[0], start[1] + bend];
            c2 = [end[0], end[1] - bend];
        } else {
            start = [a.x + a.width, a.y + a.height / 2.0];
            end = [b.x, b.y + b.height / 2.0];
            let dx = end[0] - start[0];
            let bend = if dx > 0.0 { dx / 2.0 } else { (g.wave_gap / 2.0).max(dx.abs() / 2.0) };
            c1 = [start[0] + bend, start[1]];
            c2 = [end[0] - bend, end[1]];
        }
        out_edges.push(GraphEdge { from: from.to_string(), to: to.to_string(), tone, dashed: e.get("dashed") == Some(&Value::Bool(true)), start, c1, c2, end });
    }
    GraphLayout { orientation, width, height, nodes: out, edges: out_edges }
}

//! #EDE-358: `fixtures/diff.json` + `fixtures/graph.json` (the TS
//! reference's `src/diff.ts` + `src/graph.ts`): the Diff model, its note,
//! path halves and count labels; the Graph layout in all three modes.

use eui_core::diff_view::{diff_count_labels, diff_model, diff_note, diff_path_parts, diff_status_letter, DiffGeometry, DIFF_VIEW};
use eui_core::graph::{graph_layout, GraphGeometry, GRAPH};
use serde_json::{json, Value};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures");

fn fixture(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{FIXTURES}/{name}")).expect("fixture")).expect("json")
}

#[test]
fn diff_model_note_path_labels_like_the_reference() {
    let f = fixture("diff.json");
    let g = &f["geometry"];
    let n = |k: &str| g[k].as_f64().unwrap();
    assert_eq!(DiffGeometry { header_height: n("headerHeight"), line_height: n("lineHeight"), gutter_width: n("gutterWidth"), sign_width: n("signWidth"), padding_x: n("paddingX") }, DIFF_VIEW);
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() > 10);
    for c in cases {
        let name = &c["name"];
        let model = diff_model(c.get("patch"));
        assert_eq!(model.to_json(), c["model"], "{name} model");
        assert_eq!(diff_note(&model, c.get("status")), c["note"].as_str().unwrap(), "{name} note");
        let (dir, base) = diff_path_parts(c.get("pathInput"));
        assert_eq!(json!({"dir": dir, "base": base}), c["path"], "{name} path");
        let (additions, deletions) = diff_count_labels(&model);
        assert_eq!(json!({"additions": additions, "deletions": deletions}), c["labels"], "{name} labels");
    }
}

#[test]
fn diff_status_letters() {
    let letters: Vec<&str> = ["added", "removed", "modified", "renamed", "copied", "junk"].iter().map(|s| diff_status_letter(s)).collect();
    assert_eq!(letters, ["A", "D", "M", "R", "C", "M"]);
}

#[test]
fn graph_layout_like_the_reference() {
    let f = fixture("graph.json");
    let g = &f["geometry"];
    let n = |k: &str| g[k].as_f64().unwrap();
    let geometry = GraphGeometry { node_width: n("nodeWidth"), compact_node_width: n("compactNodeWidth"), node_height: n("nodeHeight"), wave_gap: n("waveGap"), lane_gap: n("laneGap"), inset: n("inset"), edge_width: n("edgeWidth"), ring_width: n("ringWidth") };
    assert_eq!(geometry, GRAPH);
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() > 5);
    for c in cases {
        let name = &c["name"];
        let (nodes, edges) = (c.get("nodes"), c.get("edges"));
        assert_eq!(graph_layout(nodes, edges, Some(&json!("vertical")), false, &GRAPH).to_json(), c["vertical"], "{name} vertical");
        assert_eq!(graph_layout(nodes, edges, Some(&json!("horizontal")), false, &GRAPH).to_json(), c["horizontal"], "{name} horizontal");
        assert_eq!(graph_layout(nodes, edges, None, true, &GRAPH).to_json(), c["compact"], "{name} compact");
    }
}

#[test]
fn style_json_carries_the_same_geometry() {
    let style: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/catalog/style.json")).unwrap()).unwrap();
    let d = &style["diff"];
    assert_eq!(d["headerHeight"].as_f64(), Some(DIFF_VIEW.header_height));
    assert_eq!(d["lineHeight"].as_f64(), Some(DIFF_VIEW.line_height));
    assert_eq!(d["gutterWidth"].as_f64(), Some(DIFF_VIEW.gutter_width));
    assert_eq!(d["signWidth"].as_f64(), Some(DIFF_VIEW.sign_width));
    assert_eq!(d["paddingX"].as_f64(), Some(DIFF_VIEW.padding_x));
    let g = &style["graph"];
    assert_eq!(g["nodeWidth"].as_f64(), Some(GRAPH.node_width));
    assert_eq!(g["compactNodeWidth"].as_f64(), Some(GRAPH.compact_node_width));
    assert_eq!(g["nodeHeight"].as_f64(), Some(GRAPH.node_height));
    assert_eq!(g["waveGap"].as_f64(), Some(GRAPH.wave_gap));
    assert_eq!(g["laneGap"].as_f64(), Some(GRAPH.lane_gap));
    assert_eq!(g["inset"].as_f64(), Some(GRAPH.inset));
    assert_eq!(g["edgeWidth"].as_f64(), Some(GRAPH.edge_width));
    assert_eq!(g["ringWidth"].as_f64(), Some(GRAPH.ring_width));
}

//! #EXP-2457: a data write inside ONE row of a List (a sidebar's hover, one
//! session's row) rebuilds that row alone; the List keeps every other row
//! as it is. A host re-sending its whole document counts as written only
//! where it differs. The result is exactly what a fresh surface with the
//! same data lays out.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{PlacedNode, Surface, SurfaceOptions};
use eui_core::themes::builtin_theme;
use eui_core::types::NestedNode;
use serde_json::{json, Value};

/// A sidebar-like document: a List over `/doc/tree` (key `id`), each row
/// a Box of kind-dependent Rows with a hover-dependent trailing part, and
/// a title outside the List.
fn tree(height: Option<f64>) -> NestedNode {
    let mut list = json!({"id": "list", "component": "List", "props": {"gap": "none"}, "template": {"component": "node", "path": "/doc/tree", "key": "id"}});
    if let Some(h) = height {
        list["style"] = json!({"height": h});
    }
    serde_json::from_value(json!({
        "id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"},
        "children": [
            {"id": "title", "component": "Text", "props": {"text": {"@path": "/doc/title"}}},
            list,
            {"id": "node", "component": "Box", "style": {"display": "flex", "flexDirection": "column"}, "children": [
                {"id": "team_row", "component": "Row", "visible": {"@call": "eq", "args": {"a": {"@path": "kind"}, "b": "team"}}, "props": {"title": {"@path": "title"}, "density": "compact", "pressable": true}, "slots": {"trailing": {
                    "id": "team_trailing", "component": "Stack", "props": {"direction": "horizontal", "gap": "xs"}, "visible": {"@path": "hover"}, "children": [
                        {"id": "team_add", "component": "Button", "props": {"icon": "ui-add", "variant": "ghost", "size": "icon"}},
                        {"id": "team_more", "component": "Button", "props": {"icon": "ui-more", "variant": "ghost", "size": "icon"}}
                    ]}}},
                {"id": "session_row", "component": "Row", "visible": {"@call": "eq", "args": {"a": {"@path": "kind"}, "b": "session"}}, "props": {"title": {"@path": "title"}, "meta": {"@path": "meta"}, "density": "compact", "pressable": true}, "slots": {"trailing": {
                    "id": "session_badge", "component": "Badge", "props": {"text": {"@path": "meta"}, "variant": "secondary"}, "visible": {"@call": "not", "args": {"value": {"@path": "hover"}}}}}}
            ]}
        ]
    }))
    .expect("tree")
}

fn rows(n: usize) -> Vec<Value> {
    (0..n).map(|i| json!({"id": format!("r{i}"), "kind": if i % 10 == 0 { "team" } else { "session" }, "title": format!("Row {i}"), "meta": format!("{i}m"), "hover": false})).collect()
}

fn doc(n: usize) -> Value {
    json!({"title": "Sidebar", "tree": rows(n)})
}

fn surface(height: Option<f64>, data: &Value) -> Surface {
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.set_theme(builtin_theme("exponential"));
    assert!(s.set_nested(tree(height)).issues.is_empty());
    s.set_data("/doc", Some(data.clone())).unwrap();
    s.set_viewport(320.0, 800.0, None);
    s
}

fn fixed() -> FixedMeasure {
    FixedMeasure { sizes: Default::default(), wrap: true }
}

/// Everything a painter reads, keyed by node id.
fn snapshot(s: &mut Surface, frames_too: bool) -> HashMap<String, (Value, Option<(i32, i32, i32, i32)>, String)> {
    let mut m = fixed();
    let out = s.layout(&mut m);
    let nodes: Vec<PlacedNode> = s.nodes();
    let by_index: HashMap<u32, &PlacedNode> = nodes.iter().map(|n| (n.index, n)).collect();
    let frames: HashMap<u32, (i32, i32, i32, i32)> = out.frames.iter().map(|f| (f.index, ((f.x * 100.0) as i32, (f.y * 100.0) as i32, (f.w * 100.0) as i32, (f.h * 100.0) as i32))).collect();
    nodes
        .iter()
        .filter(|n| !n.removed)
        .map(|n| {
            let mut v = serde_json::to_value(n).unwrap();
            let o = v.as_object_mut().unwrap();
            o.remove("index");
            o.insert("parent".into(), json!(n.parent.map(|p| by_index[&p].id.clone())));
            o.insert("children".into(), json!(n.children.iter().map(|c| by_index[c].id.clone()).collect::<Vec<_>>()));
            (n.id.clone(), (v, frames.get(&n.index).copied().filter(|_| frames_too), format!("{:?}", s.visual(n.index))))
        })
        .collect()
}

/// A windowed List's spacers follow the rows measured so far: a fresh
/// surface has measured others, so only the nodes compare there.
fn assert_same(live: &mut Surface, fresh: &mut Surface, what: &str) {
    let frames_too = !what.starts_with("Some(");
    let (x, y) = (snapshot(live, frames_too), snapshot(fresh, frames_too));
    let mut only_live: Vec<&String> = x.keys().filter(|k| !y.contains_key(*k)).collect();
    let mut only_fresh: Vec<&String> = y.keys().filter(|k| !x.contains_key(*k)).collect();
    only_live.sort();
    only_fresh.sort();
    assert_eq!(x.len(), y.len(), "{what}: node count (only live {only_live:?}, only fresh {only_fresh:?})");
    for (id, v) in &y {
        assert_eq!(x.get(id), Some(v), "{what}: node {id}");
    }
}

/// The nodes one row builds (its Box, its Row and that Row's parts).
fn row_nodes(s: &mut Surface, row: &str) -> usize {
    s.nodes().iter().filter(|n| !n.removed && n.id.ends_with(&format!(".{row}")) || n.id.contains(&format!(".{row}."))).count()
}

/// A hover moving from row 3 to row 4, written as the WHOLE document (the
/// desktop sidebar's push): only rows 3 and 4 build.
#[test]
fn a_hover_written_as_the_whole_document_rebuilds_two_rows() {
    for height in [None, Some(400.0)] {
        let mut data = doc(if height.is_some() { 400 } else { 30 });
        data["tree"][3]["hover"] = json!(true);
        let mut live = surface(height, &data);
        let mut m = fixed();
        let first = live.layout(&mut m);
        let per_row = row_nodes(&mut live, "r3").max(row_nodes(&mut live, "r4"));
        data["tree"][3]["hover"] = json!(false);
        data["tree"][4]["hover"] = json!(true);
        live.set_data("/doc", Some(data.clone())).unwrap();
        let out = live.layout(&mut m);
        assert!(out.rebuilt);
        // The two rows, the List itself and its spacers: never the others.
        assert!(out.built_nodes as usize <= 2 * per_row + 4, "{height:?}: built {} nodes (a row is {per_row}, the first build {})", out.built_nodes, first.built_nodes);
        let mut fresh = surface(height, &data);
        assert_same(&mut live, &mut fresh, &format!("{height:?}: after the hover moved"));
    }
}

/// One session row's own write rebuilds that row; its siblings keep their
/// slots.
#[test]
fn a_one_row_write_rebuilds_one_row() {
    let mut data = doc(30);
    let mut live = surface(None, &data);
    let mut m = fixed();
    live.layout(&mut m);
    let sibling = live.index_of("session_row.r6").unwrap();
    let per_row = row_nodes(&mut live, "r5");
    live.set_data("/doc/tree/5/title", Some(json!("Row five, renamed"))).unwrap();
    let out = live.layout(&mut m);
    assert!(out.built_nodes as usize <= per_row + 1, "built {} nodes (a row is {per_row})", out.built_nodes);
    assert_eq!(live.index_of("session_row.r6"), Some(sibling), "a sibling keeps its slot");
    data["tree"][5]["title"] = json!("Row five, renamed");
    let mut fresh = surface(None, &data);
    assert_same(&mut live, &mut fresh, "after renaming row 5");
}

/// Writes that move the List's own shape (a key, an added or removed row,
/// the whole array, a row's kind) and writes outside it lay out like a
/// fresh surface.
#[test]
fn shape_writes_lay_out_like_a_fresh_surface() {
    for height in [None, Some(400.0)] {
        let n = if height.is_some() { 300 } else { 30 };
        let mut model = json!({"doc": doc(n)});
        let mut live = surface(height, &model["doc"]);
        let mut m = fixed();
        live.layout(&mut m);
        let writes: Vec<(&str, Option<Value>)> = vec![
            ("/doc/tree/2/kind", Some(json!("team"))),
            ("/doc/tree/2/id", Some(json!("renamed"))),
            ("/doc/tree/7", Some(json!({"id": "x7", "kind": "session", "title": "Swapped", "meta": "1h", "hover": true}))),
            ("/doc/tree/0", None),
            ("/doc/tree/-", Some(json!({"id": "last", "kind": "team", "title": "Appended", "meta": "", "hover": false}))),
            ("/doc/title", Some(json!("Renamed"))),
            ("/doc/tree/9/hover", Some(json!(true))),
            ("/doc/tree/9/extra", Some(json!({"a": 1}))),
        ];
        for (path, value) in writes {
            live.set_data(path, value.clone()).unwrap();
            eui_core::data::set_pointer(&mut model, path, value).unwrap();
            let mut fresh = surface(height, &model["doc"]);
            assert_same(&mut live, &mut fresh, &format!("{height:?}: after writing {path}"));
        }
        // The whole document again with the rows reordered and one changed.
        let mut data = model["doc"].clone();
        let mut tree = data["tree"].as_array().unwrap().clone();
        tree.swap(1, 4);
        tree[6]["meta"] = json!("now");
        data["tree"] = Value::Array(tree);
        live.set_data("/doc", Some(data.clone())).unwrap();
        let mut fresh = surface(height, &data);
        assert_same(&mut live, &mut fresh, &format!("{height:?}: after reordering"));
    }
}

/// A hover written in the same frame as a scroll that moves the window:
/// the rows that stay are kept, the written one is rebuilt.
#[test]
fn a_hover_with_a_scroll_lays_out_like_a_fresh_surface() {
    let mut data = doc(400);
    let mut live = surface(Some(400.0), &data);
    let mut m = fixed();
    for _ in 0..3 {
        live.layout(&mut m);
    }
    let start = live.layout(&mut m).lists[0].start as usize;
    let row = start + 6;
    data["tree"][row]["hover"] = json!(true);
    live.set_data("/doc", Some(data.clone())).unwrap();
    live.scroll("list", 80.0);
    for _ in 0..2 {
        live.layout(&mut m);
    }
    let mut fresh = surface(Some(400.0), &data);
    let mut fm = fixed();
    fresh.layout(&mut fm);
    fresh.scroll("list", 80.0);
    for _ in 0..3 {
        fresh.layout(&mut fm);
    }
    assert_same(&mut live, &mut fresh, "Some(400): after a hover with a scroll");
}

/// The timings behind #EXP-2457 at the sidebar's size (820 rows, windowed):
/// a hover moving (the whole document re-sent), one row's write, a wheel
/// tick's window move. `cargo test -p eui-core --release --test
/// list_row_units -- --ignored --nocapture`.
#[test]
#[ignore = "a release bench: run with --ignored --nocapture"]
fn list_row_units_bench() {
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let p50 = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        format!("p50 {:.3} ms · max {:.3} ms", v[v.len() / 2], v[v.len() - 1])
    };
    let mut data = doc(820);
    let mut s = surface(Some(700.0), &data);
    let mut m = fixed();
    for _ in 0..3 {
        s.layout(&mut m);
    }
    let start = s.layout(&mut m).lists[0].start as usize;
    let (mut hover, mut writes, mut built) = (Vec::new(), Vec::new(), 0);
    for k in 0..60 {
        let row = start + k % 12;
        let prev = if row == start { start + 11 } else { row - 1 };
        data["tree"][prev]["hover"] = json!(false);
        data["tree"][row]["hover"] = json!(true);
        let sent = data.clone();
        let t = Instant::now();
        s.set_data("/doc", Some(sent)).unwrap();
        writes.push(ms(t));
        let t = Instant::now();
        built += s.layout(&mut m).built_nodes;
        hover.push(ms(t));
    }
    println!("[rows] hover (whole document re-sent): write {} · layout {} · {} nodes built per hover", p50(writes), p50(hover), built / 60);
    let (mut write, mut built) = (Vec::new(), 0);
    for k in 0..60 {
        let t = Instant::now();
        s.set_data(&format!("/doc/tree/{}/meta", start + k % 12), Some(json!(format!("{k}s")))).unwrap();
        built += s.layout(&mut m).built_nodes;
        write.push(ms(t));
    }
    println!("[rows] one row's write: {} · {} nodes built per write", p50(write), built / 60);
    let (mut wheel, mut built, mut moved) = (Vec::new(), 0, 0);
    for k in 0..60 {
        let y = if k < 40 { k as f32 * 40.0 } else { (80 - k) as f32 * 40.0 };
        let t = Instant::now();
        s.scroll("list", y);
        let out = s.layout(&mut m);
        built += out.built_nodes;
        moved += out.rebuilt as u32;
        wheel.push(ms(t));
    }
    println!("[rows] wheel tick (40 px): {} · {moved} window moves, {} nodes built per tick", p50(wheel), built / 60);
}

/// #PERF-31: one session's update moves its row to the top of the band
/// (the rail's Active rows): every row under it shifts, hundreds of
/// pointers change in ONE write, read against every row's readers in one
/// pass. Nothing outside the List builds again, and the result is what a
/// fresh surface lays out.
#[test]
fn a_row_moved_to_the_top_rewrites_the_shifted_rows_in_one_pass() {
    for height in [None, Some(400.0)] {
        // Unwindowed: every row on screen (the frames compare too).
        let mut data = doc(if height.is_some() { 400 } else { 20 });
        let mut live = surface(height, &data);
        let mut m = fixed();
        live.layout(&mut m);
        let title = live.index_of("title");
        let tree = data["tree"].as_array_mut().unwrap();
        let moved = tree.remove(if height.is_some() { 37 } else { 15 });
        tree.insert(1, moved);
        data["tree"][1]["meta"] = json!("now");
        live.set_data("/doc", Some(data.clone())).unwrap();
        let out = live.layout(&mut m);
        assert!(out.rebuilt);
        assert_eq!(live.index_of("title"), title, "{height:?}: the title outside the List keeps its slot");
        let mut fresh = surface(height, &data);
        assert_same(&mut live, &mut fresh, &format!("{height:?}: after the row moved"));
    }
}

/// #EXP-2681: the pointer going back and forth between two rows rebuilds
/// them from their kept instances: each row's two shapes (hovered or not)
/// are instanced once, then reused; the rows the hover never touched keep
/// theirs too. The result stays a fresh surface's.
#[test]
fn a_hover_going_back_and_forth_reuses_each_rows_two_shapes() {
    for height in [None, Some(400.0)] {
        let mut data = doc(if height.is_some() { 400 } else { 30 });
        let mut live = surface(height, &data);
        let mut m = fixed();
        live.layout(&mut m);
        let mut hover = |live: &mut Surface, data: &mut Value, row: Option<usize>| {
            for (i, r) in data["tree"].as_array_mut().unwrap().iter_mut().enumerate() {
                r["hover"] = json!(Some(i) == row);
            }
            live.set_data("/doc", Some(data.clone())).unwrap();
            live.layout(&mut fixed());
        };
        // Each shape of rows 3 and 4 once: 3 on, 4 on (3 off from its kept
        // first shape), none.
        hover(&mut live, &mut data, Some(3));
        hover(&mut live, &mut data, Some(4));
        hover(&mut live, &mut data, None);
        let warm = live.instanced_items();
        for _ in 0..3 {
            hover(&mut live, &mut data, Some(3));
            hover(&mut live, &mut data, Some(4));
            hover(&mut live, &mut data, None);
        }
        assert_eq!(live.instanced_items(), warm, "{height:?}: a hover back and forth instances nothing anew");
        hover(&mut live, &mut data, Some(4));
        let mut fresh = surface(height, &data);
        assert_same(&mut live, &mut fresh, &format!("{height:?}: after the hover went back and forth"));
    }
}

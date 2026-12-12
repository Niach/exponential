//! #EXP-2202: `fixtures/row-meta.json` replayed against the core: a Row's
//! `meta` (and its `identifier`) keeps its NATURAL width; the title and
//! subtitle take the ellipsis instead (catalog/macros.json Row `meta`:
//! `flexShrink: 0`). A one-line Text leaf clips on x (min-width auto = 0,
//! `surface/restyle.rs`), so without it the meta shrinks with the body.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Frame, Surface, SurfaceOptions};
use eui_core::theme::Mode;
use eui_core::themes::builtin_theme;
use eui_core::types::NestedNode;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures");

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

/// Every id's frame with `tree` laid out at `width` (exponential, dark).
fn frames(tree: &Value, width: f32, ids: &[String], name: &str) -> HashMap<String, Frame> {
    let tree: NestedNode = serde_json::from_value(tree.clone()).unwrap();
    let mut s = Surface::new("t", SurfaceOptions { theme: builtin_theme("exponential"), mode: Mode::Dark, ..SurfaceOptions::default() });
    let out = s.set_nested(tree);
    assert!(out.issues.is_empty(), "{name}: {:?}", out.issues);
    s.set_viewport(width, 900.0, None);
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    s.layout(&mut m);
    s.layout(&mut m);
    ids.iter()
        .map(|id| {
            let i = s.index_of(id).unwrap_or_else(|| panic!("{name}: no node {id}"));
            (id.clone(), s.last_frame(i).unwrap_or_else(|| panic!("{name}: {id} not placed at {width}")))
        })
        .collect()
}

#[test]
fn every_row_meta_case_replays() {
    let f: Value = serde_json::from_str(&std::fs::read_to_string(format!("{FIXTURES}/row-meta.json")).unwrap()).unwrap();
    let wide = f["wide"].as_f64().unwrap() as f32;
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 3);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let width = c["width"].as_f64().unwrap() as f32;
        let row = c["row"].as_str().unwrap().to_string();
        let natural = strings(&c["natural"]);
        // #EXP-2622: `sameEnd` pairs end at the same inline position.
        let same_end: Vec<Vec<String>> = c.get("sameEnd").and_then(Value::as_array).map(|pairs| pairs.iter().map(strings).collect()).unwrap_or_default();
        let mut ids = natural.clone();
        ids.push(row.clone());
        ids.extend(same_end.iter().flatten().cloned());
        let narrow = frames(&c["tree"], width, &ids, name);
        let roomy = frames(&c["tree"], wide, &ids, name);
        let r = narrow[&row];
        assert!(r.w <= width + 0.5, "{name}: the row fits {width}: {r:?}");
        for id in &natural {
            let (n, w) = (narrow[id], roomy[id]);
            assert!(w.w > 0.0, "{name}: {id} has a width at {wide}");
            assert!((n.w - w.w).abs() <= 0.5, "{name}: {id} keeps its natural width: {} at {width}, {} at {wide}", n.w, w.w);
            assert!(n.x + n.w <= r.x + r.w + 0.5, "{name}: {id} ends inside the row at {width}: {n:?} in {r:?}");
        }
        for pair in &same_end {
            let (a, b) = (narrow[&pair[0]], narrow[&pair[1]]);
            assert!((a.x + a.w - (b.x + b.w)).abs() <= 0.5, "{name}: {} ends where {} does at {width}: {a:?} vs {b:?}", pair[0], pair[1]);
        }
    }
}

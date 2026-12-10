//! #EXP-2685: `fixtures/row-reveal.json` replayed against the core: what a
//! Row's `revealTrailing` hides is `display: none` in the visuals gpui and
//! the natives (through the FFI) paint.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::themes::builtin_theme;
use eui_core::types::NestedNode;
use indexmap::IndexMap;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures");

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

/// Painted: neither the node nor an ancestor is `display: none`.
fn painted(s: &mut Surface, id: &str) -> bool {
    let nodes = s.nodes();
    let parent: HashMap<u32, Option<u32>> = nodes.iter().map(|n| (n.index, n.parent)).collect();
    let mut cur = s.index_of(id);
    while let Some(i) = cur {
        if s.visual(i).is_some_and(|v| v.display_none) {
            return false;
        }
        cur = parent.get(&i).copied().flatten();
    }
    true
}

#[test]
fn every_row_reveal_case_replays() {
    let f: Value = serde_json::from_str(&std::fs::read_to_string(format!("{FIXTURES}/row-reveal.json")).unwrap()).unwrap();
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 7);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let tree: NestedNode = serde_json::from_value(c["tree"].clone()).unwrap();
        let mut s = Surface::new("t", SurfaceOptions::default());
        s.set_theme(builtin_theme("exponential"));
        assert!(s.set_nested(tree).issues.is_empty(), "{name}");
        s.set_viewport(480.0, 900.0, None);
        let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
        s.layout(&mut m);
        let built = s.layout(&mut m).built_nodes;
        assert_eq!(built, 0);
        for step in c["steps"].as_array().unwrap() {
            if let Some(forced) = step.get("forced") {
                let map: IndexMap<String, Vec<String>> = forced.as_object().unwrap().iter().map(|(k, v)| (k.clone(), strings(v))).collect();
                s.set_forced_states(&map);
            }
            if let Some(host) = step.get("host") {
                s.set_states(host["id"].as_str().unwrap(), strings(&host["states"]));
            }
            let out = s.layout(&mut m);
            assert_eq!(out.built_nodes, 0, "{name}: a reveal builds nothing");
        }
        let e = &c["expect"];
        for id in strings(&e["shown"]) {
            assert!(s.index_of(&id).is_some(), "{name}: no node {id}");
            assert!(painted(&mut s, &id), "{name}: {id} shown");
        }
        for id in strings(&e["hidden"]) {
            assert!(s.index_of(&id).is_some(), "{name}: no node {id}");
            assert!(!painted(&mut s, &id), "{name}: {id} hidden");
        }
    }
}

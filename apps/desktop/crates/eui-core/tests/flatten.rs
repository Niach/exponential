//! #VAPP-308, round 9 §5.1: `fixtures/flatten.json` (twin of
//! packages/exponential-ui/src/flatten.test.ts). A nested node's mixins sit at
//! node level; the flat entry carries them on its own `@` keys, so reducing the
//! nested tree and the flat list gives the same root and the same issues. A
//! bare `props.checks` stays bare and is refused.

use eui_core::reducer::{reduce_nested, reduce_surface, ReduceOptions};
use eui_core::types::{FlatComponent, NestedNode, ReduceIssue};
use eui_core::CORE_CATALOG_ID;
use serde_json::Value;

#[test]
fn flatten_fixture_replays() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures/flatten.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let options = ReduceOptions { expand: false, ..ReduceOptions::new(CORE_CATALOG_ID) };
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let tree: NestedNode = serde_json::from_value(case["tree"].clone()).unwrap();
        let flat: Vec<FlatComponent> = serde_json::from_value(case["components"].clone()).unwrap();
        let want: Vec<ReduceIssue> = serde_json::from_value(case["issues"].clone()).unwrap();
        let nested = reduce_nested(&tree, &options);
        let flat = reduce_surface(&flat, &options);
        assert_eq!(nested.issues, want, "{name}: nested issues");
        assert_eq!(flat.issues, want, "{name}: flat issues");
        assert_eq!(flat.root, nested.root, "{name}: same root");
    }
}

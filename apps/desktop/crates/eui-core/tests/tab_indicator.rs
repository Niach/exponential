//! #EXP-2696: `fixtures/tab-indicator.json` replayed against the core's pure
//! indicator rules (the TS twin is packages/exponential-ui/src/tab-indicator.test.ts).

use eui_core::tab_indicator::{draws_indicator, indicator_at, indicator_header_part, IndicatorBox};
use serde_json::Value;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures/tab-indicator.json");

fn fixture() -> Value {
    serde_json::from_str(&std::fs::read_to_string(FIXTURE).expect("fixture")).expect("json")
}

fn bx(v: &Value) -> Option<IndicatorBox> {
    let n = |k: &str| v[k].as_f64().unwrap();
    v.is_object().then(|| IndicatorBox { x: n("x"), y: n("y"), w: n("w"), h: n("h") })
}

#[test]
fn draws_replays() {
    let f = fixture();
    for c in f["draws"].as_array().unwrap() {
        let props = c["props"].as_object().unwrap().clone();
        let component = c["component"].as_str().unwrap();
        assert_eq!(draws_indicator(component, &props), c["draws"].as_bool().unwrap(), "{c}");
        assert_eq!(indicator_header_part(component, props.get("variant").and_then(Value::as_str)), c["header"].as_str().unwrap(), "{c}");
    }
}

#[test]
fn slide_replays() {
    let f = fixture();
    for c in f["slide"].as_array().unwrap() {
        let e: Vec<f64> = c["easing"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let got = indicator_at(bx(&c["from"]), bx(&c["to"]).unwrap(), c["elapsedMs"].as_f64().unwrap(), c["durationMs"].as_f64().unwrap(), [e[0], e[1], e[2], e[3]], c["reduced"].as_bool().unwrap());
        let want = bx(&c["box"]).unwrap();
        for (k, a, b) in [("x", got.x, want.x), ("y", got.y, want.y), ("w", got.w, want.w), ("h", got.h, want.h)] {
            assert!((a - b).abs() < 1e-3, "{} {k}: {a} vs {b}", c["name"]);
        }
    }
}

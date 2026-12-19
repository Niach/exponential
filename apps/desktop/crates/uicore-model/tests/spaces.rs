//! #EXP-2024: `packages/uicore/fixtures/spaces.json` replayed in Rust (the
//! TypeScript reference, `packages/uicore/src/spaces.ts`, replays the same).

use serde_json::{json, Value};
use uicore_model::spaces::{space_full, space_grid, space_rows, space_tiles, space_window, Display, SpaceBox, SpaceInput, SpaceSession, TrayInput};

const FIXTURE: &str = include_str!("../../../../../packages/uicore/fixtures/spaces.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("spaces.json")
}

#[test]
fn every_rows_case_replays() {
    let f = fixture();
    let cases = f["rows"].as_array().expect("rows cases");
    assert!(cases.len() >= 8, "{} rows cases", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap_or("?");
        let spaces: Vec<SpaceInput> = serde_json::from_value(case["spaces"].clone()).unwrap_or_else(|e| panic!("{name}: spaces: {e}"));
        let sessions: Vec<SpaceSession> = serde_json::from_value(case["sessions"].clone()).unwrap_or_else(|e| panic!("{name}: sessions: {e}"));
        assert_eq!(json!(space_rows(&spaces, &sessions)), case["expected"], "{name}");
    }
}

fn cases(f: &Value, key: &str, least: usize) -> Vec<Value> {
    let cases = f[key].as_array().unwrap_or_else(|| panic!("{key} cases")).clone();
    assert!(cases.len() >= least, "{} {key} cases", cases.len());
    cases
}

/// #EDE-369: the size the Agent spaces window opens at.
#[test]
fn every_window_case_replays() {
    for case in cases(&fixture(), "window", 2) {
        let name = case["name"].as_str().unwrap_or("?");
        let display: Display = serde_json::from_value(case["display"].clone()).unwrap_or_else(|e| panic!("{name}: display: {e}"));
        assert_eq!(json!(space_window(display)), case["expected"], "{name}");
    }
}

/// #EDE-369: the grid's columns, tiles and picture rects.
#[test]
fn every_grid_case_replays() {
    for case in cases(&fixture(), "grid", 12) {
        let name = case["name"].as_str().unwrap_or("?");
        let content: SpaceBox = serde_json::from_value(case["box"].clone()).unwrap_or_else(|e| panic!("{name}: box: {e}"));
        let count = case["count"].as_u64().unwrap_or(0) as usize;
        assert_eq!(json!(space_grid(count, content)), case["expected"], "{name}");
    }
}

/// #EDE-369: every space's tile.
#[test]
fn every_tiles_case_replays() {
    for case in cases(&fixture(), "tiles", 2) {
        let name = case["name"].as_str().unwrap_or("?");
        let input: TrayInput = serde_json::from_value(case["input"].clone()).unwrap_or_else(|e| panic!("{name}: input: {e}"));
        assert_eq!(json!(space_tiles(&input)), case["expected"], "{name}");
    }
}

/// #EDE-369: one space full screen, i of n.
#[test]
fn every_full_case_replays() {
    for case in cases(&fixture(), "full", 6) {
        let name = case["name"].as_str().unwrap_or("?");
        let ids: Vec<String> = serde_json::from_value(case["ids"].clone()).unwrap_or_else(|e| panic!("{name}: ids: {e}"));
        let content: SpaceBox = serde_json::from_value(case["box"].clone()).unwrap_or_else(|e| panic!("{name}: box: {e}"));
        assert_eq!(json!(space_full(&ids, case["current"].as_str().unwrap_or_default(), content)), case["expected"], "{name}");
    }
}

#[test]
fn every_tray_case_replays() {
    let f = fixture();
    let cases = f["tray"].as_array().expect("tray cases");
    assert!(cases.len() >= 10, "{} tray cases", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap_or("?");
        let input: uicore_model::spaces::TrayInput = serde_json::from_value(case["input"].clone()).unwrap_or_else(|e| panic!("{name}: input: {e}"));
        assert_eq!(json!(uicore_model::spaces::cu_tray(&input)), case["expected"], "{name}");
    }
}

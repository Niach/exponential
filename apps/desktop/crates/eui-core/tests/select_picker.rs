//! #EXP-2625: the core replays `fixtures/select-picker.json` (presets, the
//! search threshold, the avatar column, the phone sheet).

use eui_core::conditions::{FormFactor, DEFAULT_FORM_FACTOR_BREAKPOINT};
use eui_core::overlay::menu_presents_as_sheet;
use eui_core::select_picker::{avatars, preset_press, preset_states, shows_search, trigger_text, PickerOption, SelectPreset, SELECT_SEARCH_AFTER};
use serde_json::Value;

const FIXTURE: &str = include_str!("../../../../../packages/exponential-ui/fixtures/select-picker.json");

fn options(v: &Value) -> Vec<PickerOption> {
    v.as_array()
        .expect("options")
        .iter()
        .map(|o| PickerOption {
            value: o["value"].as_str().expect("value").to_string(),
            label: o["label"].as_str().map(str::to_string),
            selected_label: o["selectedLabel"].as_str().map(str::to_string),
            disabled: o["disabled"].as_bool().unwrap_or(false),
            image: o.get("image").and_then(Value::as_str).map(str::to_string),
        })
        .collect()
}

fn presets(v: &Value) -> Vec<SelectPreset> {
    v.as_array()
        .expect("presets")
        .iter()
        .map(|p| SelectPreset {
            label: p["label"].as_str().unwrap_or_default().to_string(),
            values: p.get("values").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()),
            disabled: p["disabled"].as_bool().unwrap_or(false),
        })
        .collect()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().expect("strings").iter().filter_map(Value::as_str).map(str::to_string).collect()
}

#[test]
fn the_select_picker_cases_replay() {
    let fx: Value = serde_json::from_str(FIXTURE).expect("json");
    assert_eq!(SELECT_SEARCH_AFTER as u64, fx["searchAfter"].as_u64().unwrap());
    for c in fx["presetCases"].as_array().unwrap() {
        let got = preset_states(&presets(&c["presets"]), &options(&c["options"]), &strings(&c["value"]));
        let want: Vec<(bool, bool)> = c["expected"].as_array().unwrap().iter().map(|e| (e["checked"].as_bool().unwrap(), e["disabled"].as_bool().unwrap())).collect();
        assert_eq!(got, want, "{}", c["name"]);
    }
    for c in fx["pressCases"].as_array().unwrap() {
        let p = presets(&c["presets"]);
        let got = preset_press(&p[c["preset"].as_u64().unwrap() as usize], &options(&c["options"]));
        let want = (!c["expected"].is_null()).then(|| strings(&c["expected"]));
        assert_eq!(got, want, "{}", c["name"]);
    }
    for c in fx["searchCases"].as_array().unwrap() {
        assert_eq!(shows_search(c["searchable"].as_bool().unwrap(), c["count"].as_u64().unwrap() as usize), c["expected"].as_bool().unwrap(), "{}", c["name"]);
    }
    for c in fx["avatarCases"].as_array().unwrap() {
        let got = avatars(&options(&c["options"]));
        let want: Vec<Option<(Option<String>, String)>> = c["expected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["avatar"].as_bool().unwrap().then(|| (e["src"].as_str().map(str::to_string), e["initials"].as_str().unwrap().to_string())))
            .collect();
        assert_eq!(got, want, "{}", c["name"]);
    }
    for c in fx["triggerCases"].as_array().unwrap() {
        let got = trigger_text(&presets(&c["presets"]), &options(&c["options"]), &strings(&c["value"]), c["countLabel"].as_str());
        assert_eq!(got.as_deref(), c["expected"].as_str(), "{}", c["name"]);
    }
    for c in fx["sheetCases"].as_array().unwrap() {
        let ff = match c["formFactor"].as_str() {
            Some("phone") => Some(FormFactor::Phone),
            Some("wide") => Some(FormFactor::Wide),
            _ => None,
        };
        let got = menu_presents_as_sheet(c["width"].as_f64().unwrap() as f32, DEFAULT_FORM_FACTOR_BREAKPOINT, ff, c["hover"].as_bool().unwrap(), c["hosted"].as_bool().unwrap(), false);
        assert_eq!(got, c["expected"].as_bool().unwrap(), "{}", c["name"]);
    }
}

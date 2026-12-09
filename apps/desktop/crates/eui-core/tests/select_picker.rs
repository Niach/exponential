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

mod surface {
    //! The painted picker: presets over the options, the hairline, the
    //! avatar column, a preset press, the search past 8, the phone sheet.
    use std::collections::HashMap;

    use eui_core::measure::FixedMeasure;
    use eui_core::surface::{Surface, SurfaceOptions, SurfaceSettings};
    use eui_core::theme::Mode;
    use eui_core::themes::builtin_theme;
    use eui_core::types::NestedNode;
    use serde_json::{json, Value};

    fn fixed() -> FixedMeasure {
        FixedMeasure { sizes: HashMap::new(), wrap: true }
    }

    fn teams(n: usize) -> Vec<Value> {
        let mut out = vec![json!({"label": "Exponential", "value": "t1", "image": "https://example.com/e.png", "section": "Teams"}), json!({"label": "Acme", "value": "t2", "image": "", "section": "Teams"})];
        for i in 3..=n {
            out.push(json!({"label": format!("Team {i}"), "value": format!("t{i}"), "image": "", "section": "Teams"}));
        }
        out
    }

    fn open(options: Vec<Value>, value: &str, phone: bool) -> Surface {
        let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [
            {"id": "sel", "component": "Select", "props": {"label": "Teams", "name": "teams", "triggerVariant": "pill", "multiple": true, "value": value,
                "presets": [{"label": "All teams"}, {"label": "Only Exponential", "values": ["t1"]}], "options": options}},
        ]}))
        .expect("tree");
        let mut s = Surface::new("t", SurfaceOptions { theme: Some(builtin_theme("exponential").expect("theme")), mode: Mode::Dark, ..SurfaceOptions::default() });
        assert!(s.set_nested(tree).issues.is_empty());
        if phone {
            s.set_settings(SurfaceSettings { hover: false, ..SurfaceSettings::default() });
            s.set_viewport(440.0, 956.0, None);
        } else {
            s.set_viewport(760.0, 900.0, None);
        }
        s.layout(&mut fixed());
        let t = s.index_of("sel.trigger").expect("the trigger");
        s.event(t, "press", None);
        s.layout(&mut fixed());
        s
    }

    #[test]
    fn presets_lead_the_list_then_the_hairline_then_the_options_with_avatars() {
        let mut s = open(teams(3), "t1,t2,t3", false);
        let list = s.index_of("sel.list").expect("the list");
        let ids: Vec<String> = s.nodes().into_iter().filter(|n| n.parent == Some(list)).map(|n| n.id).collect();
        assert_eq!(ids, ["sel.item.preset0", "sel.item.preset1", "sel.separator", "sel.sectionHeading.0", "sel.item.0", "sel.item.1", "sel.item.2"]);
        let all = s.nodes().into_iter().find(|n| n.id == "sel.item.preset0").unwrap();
        assert_eq!(all.props.get("selected"), Some(&json!(true)), "All reads checked");
        assert!(s.index_of("sel.itemAvatar.0").is_some() && s.index_of("sel.itemAvatar.1").is_some(), "every row an avatar");
        assert!(s.index_of("sel.search").is_none(), "three options: no field");
        let trigger_text = s.nodes().into_iter().filter(|n| n.id.starts_with("sel.") && !n.id.starts_with("sel.item")).any(|n| n.props.get("text") == Some(&json!("All teams")));
        assert!(trigger_text, "the trigger reads the checked preset");
    }

    #[test]
    fn past_one_pick_the_trigger_reads_the_count() {
        let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "children": [
            {"id": "sel", "component": "Select", "props": {"label": "Teams", "name": "teams", "multiple": true, "countLabel": "{count} teams", "value": "t1,t3", "options": teams(3)}}]})).expect("tree");
        let mut s = Surface::new("t", SurfaceOptions::default());
        assert!(s.set_nested(tree).issues.is_empty());
        s.set_viewport(760.0, 900.0, None);
        s.layout(&mut fixed());
        assert!(s.nodes().into_iter().any(|n| n.props.get("text") == Some(&json!("2 teams"))), "2 teams");
    }

    #[test]
    fn a_preset_press_sets_its_set_and_stays_open() {
        let mut s = open(teams(3), "t1,t2,t3", false);
        let only = s.index_of("sel.item.preset1").expect("Only");
        s.event(only, "press", None);
        s.layout(&mut fixed());
        assert!(s.index_of("sel.list").is_some(), "still open");
        let mut selected = |id: &str| s.nodes().into_iter().find(|n| n.id == id).and_then(|n| n.props.get("selected").cloned());
        assert_eq!(selected("sel.item.preset1"), Some(json!(true)), "Only now reads checked");
        assert_eq!(selected("sel.item.preset0"), Some(json!(false)), "All no longer");
        assert_eq!(selected("sel.item.1"), Some(json!(false)), "Acme unticked");
    }

    #[test]
    fn nine_options_show_the_search_field() {
        let s = open(teams(9), "t1", false);
        assert!(s.index_of("sel.search").is_some());
    }

    #[test]
    fn on_a_touch_phone_it_is_the_bottom_sheet_with_done() {
        let s = open(teams(3), "t1", true);
        assert!(s.index_of("sel.handle").is_some(), "the Drawer handle");
        assert!(s.index_of("sel.done").is_some(), "Done on a multiple");
    }
}

mod trigger {
    use std::collections::HashMap;

    use eui_core::measure::FixedMeasure;
    use eui_core::surface::{Surface, SurfaceOptions};
    use eui_core::types::NestedNode;
    use serde_json::json;

    /// #EXP-2625: `selectedLabel` names the chosen option; a bound `open`
    /// opens the popup from the host.
    #[test]
    fn selected_label_and_a_bound_open() {
        let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "children": [
            {"id": "sel", "component": "Select", "props": {"label": "Board", "name": "b", "value": "b1", "open": {"@path": "/open"},
                "options": [{"label": "Web", "value": "b1", "selectedLabel": "Acme › Web", "section": "Acme"}, {"label": "iOS", "value": "b2", "section": "Globex"}]}}]})).expect("tree");
        let mut s = Surface::new("t", SurfaceOptions::default());
        assert!(s.set_nested(tree).issues.is_empty());
        s.set_viewport(760.0, 900.0, None);
        let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
        s.layout(&mut m);
        assert!(s.nodes().into_iter().any(|n| n.props.get("text") == Some(&json!("Acme › Web"))), "the trigger");
        assert!(s.index_of("sel.list").is_none(), "closed");
        s.set_data("/open", Some(json!(true))).expect("data");
        s.layout(&mut m);
        assert!(s.index_of("sel.list").is_some(), "the host opened it");
    }
}

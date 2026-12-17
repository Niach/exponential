//! Every screen opens on its sample data, and a picture of each
//! (`ARC_TRAY_SHOTS=<dir>`; needs a GPU or lavapipe, so it is not the default).

use serde_json::{json, Value};

fn samples() -> serde_json::Map<String, Value> {
    serde_json::from_str(include_str!("../ui/samples.json")).unwrap()
}

fn bundle(sample: &Value) -> Value {
    let mut data = sample["data"].clone();
    arc_tray::fill(&mut data);
    json!({"schema": 1, "package": arc_tray::package(), "templateId": sample["template"], "data": data, "width": sample["width"], "height": sample["height"]})
}

#[test]
fn every_template_has_a_sample_and_valid_components() {
    let package = arc_tray::package();
    let mut router = eui_core::host::router::HostRouter::default();
    let issues = router.install_package(&package);
    assert!(issues.is_empty(), "{issues:?}");
    let shown: std::collections::BTreeSet<_> = samples().values().map(|sample| sample["template"].as_str().unwrap().to_string()).collect();
    let templates: std::collections::BTreeSet<_> = package["templates"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(shown, templates);
}

#[test]
fn every_picture_is_there() {
    let text = format!("{}{}", include_str!("../ui/package.json"), include_str!("../ui/samples.json"));
    for name in text.split("asset:").skip(1).map(|rest| rest.split('"').next().unwrap()) {
        assert!(arc_tray::assets::picture(name).is_some(), "ui/{name}.svg");
    }
}

/// The words a newcomer never needs.
#[test]
fn no_technical_words() {
    let text = format!("{}{}", include_str!("../ui/package.json"), include_str!("../ui/samples.json")).to_lowercase();
    for word in ["pairing", "paired", "certificate", "encrypt", "token", "daemon", "backend", "eldest"] {
        assert!(!text.contains(word), "{word}");
    }
}

#[test]
fn the_popup_is_as_tall_as_its_rows() {
    let samples = samples();
    let height = |name: &str| arc_tray::popup_height(&samples[name]["data"]);
    assert_eq!(height("tray"), 465.0);
    assert!(height("tray-none") < height("tray") && height("tray") < height("tray-need"));
}

#[test]
fn pictures() {
    let Some(dir) = std::env::var_os("ARC_TRAY_SHOTS").map(std::path::PathBuf::from) else { return };
    for (name, mut sample) in samples() {
        if sample["template"] == "tray" {
            sample["height"] = arc_tray::popup_height(&sample["data"]).into();
        }
        let picture = eui_shot::render(&eui_shot::parse_bundle(&bundle(&sample)).unwrap()).unwrap();
        std::fs::write(dir.join(format!("{name}.png")), eui_shot::png(&picture).unwrap()).unwrap();
    }
}

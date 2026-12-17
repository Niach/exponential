//! Every screen of the runner's tray package opens on its sample data, and a
//! picture of each (`ARC_TRAY_SHOTS=<dir>`; needs a GPU or lavapipe, so it is
//! not the default). `ARC_TRAY_SAMPLES` = the file exp-cli's tests wrote there
//! (`commands::tray::ui`, same variable).

#[test]
fn pictures() {
    let (Some(dir), Some(samples)) = (std::env::var_os("ARC_TRAY_SHOTS"), std::env::var_os("ARC_TRAY_SAMPLES")) else { return };
    let bundles: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&std::fs::read(samples).unwrap()).unwrap();
    for (name, bundle) in bundles {
        let picture = eui_shot::render(&eui_shot::parse_bundle(&bundle).unwrap()).unwrap();
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), eui_shot::png(&picture).unwrap()).unwrap();
    }
}

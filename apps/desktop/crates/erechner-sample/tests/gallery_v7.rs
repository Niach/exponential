//! #VAPP-328: every signed format 7 sample converted from a format 6 file
//! (`samples/apps/v7/<id>` beside `samples/apps/<id>.app.json`: the gallery
//! templates, photobook; not erechner's compiled desktop samples) loads in
//! a native app host: `host::view` (what eengine-ffi's `expressHostView`
//! answers) projects it, and the projected package passes the eUI host's
//! package check with the app extension (`HostRouter::install_package`'s
//! `validate_package_with`), the check that otherwise shows "This app needs
//! an update". The web twin: apps/web/src/lib/apps/express-migrate/gallery-v7.test.ts.

use eui_core::extension::parse_extension;
use eui_core::host::package::{available_extensions, supported_catalog_ids, validate_package_with};
use serde_json::Value;

#[test]
fn every_signed_v7_sample_passes_the_native_package_check() {
    let ext_json = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/ui/exponential-ui/extension.json")).unwrap();
    let ext = parse_extension(&ext_json).unwrap();
    let ids = supported_catalog_ids(&[ext.id.clone()]);
    let extensions = available_extensions(&[ext]);
    let mut dirs: Vec<_> = std::fs::read_dir(erechner_sample::v7_dir()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.join("package.json").exists() && p.parent().unwrap().join(format!("../{}.app.json", p.file_name().unwrap().to_string_lossy())).exists()).collect();
    dirs.sort();
    assert!(dirs.len() >= 4, "the v7 samples: {dirs:?}");
    let mut problems = Vec::new();
    for dir in dirs {
        let env: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap()).unwrap();
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let view = eengine_express::host::view(&env);
        let Some(pkg) = view.get("view") else {
            problems.push(format!("{name}: the view is refused: {view}"));
            continue;
        };
        for i in validate_package_with(pkg, &ids, Some(&extensions)) {
            problems.push(format!("{name}: {} {}", i.path, i.message));
        }
    }
    assert!(problems.is_empty(), "v7 samples a native host refuses:\n{}", problems.join("\n"));
}

//! #EXP-2364: exponential-cloud-host is a server daemon. It takes no path
//! dependency on our crates (it runs on a box with no desktop), and no crate
//! of the workspace depends on it.

use std::path::Path;

#[test]
fn no_path_dependencies_and_no_dependents() {
    let own = include_str!("../Cargo.toml");
    assert!(!own.contains("path = \"../"), "cloud-host stays standalone");
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for entry in std::fs::read_dir(crates).unwrap() {
        let manifest = entry.unwrap().path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else { continue };
        if manifest.parent().unwrap().ends_with("cloud-host") {
            continue;
        }
        assert!(
            !text.contains("cloud-host") && !text.contains("cloud_host"),
            "{} depends on cloud-host: the host daemon is never an app-crate dependency",
            manifest.display()
        );
    }
}

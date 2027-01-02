//! #AOS-5: our own crates' names (both workspaces' lock files: a package
//! without a `source`), so a panic in a library is named after the code of
//! ours that called it ([`panics`]).

use std::path::Path;

fn main() {
    let here = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let mut names = std::collections::BTreeSet::new();
    for lock in ["../../Cargo.lock", "../../../ede/Cargo.lock"] {
        let path = Path::new(&here).join(lock);
        if let Ok(text) = std::fs::read_to_string(&path) {
            println!("cargo:rerun-if-changed={}", path.display());
            for package in text.split("[[package]]").skip(1).filter(|package| !package.contains("\nsource = ")) {
                if let Some(name) = package.lines().find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"')) {
                    names.insert(name.replace('-', "_"));
                }
            }
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("own_crates.rs");
    std::fs::write(out, format!("&{:?}", names.into_iter().collect::<Vec<_>>())).unwrap();
}

//! #EDE-365: eDE has a primary selection (select = copy, middle-click =
//! paste), and the person's X11 apps read it freely. The sealed surfaces
//! (`exponential-sealed`: the lock, the polkit, consent, secret and share
//! prompts) must never put prompt text into it nor paste from it: a text
//! selection is made without asking, so a selected password would reach
//! every app. Today nothing they are drawn with touches PRIMARY; this test
//! fails the day a gpui-component, eui or prompt change starts to (Zed's
//! editor, gpui-component's ancestor, writes PRIMARY on every selection),
//! so that change is a decision, not an accident.

use std::path::{Path, PathBuf};

/// The calls that read or write the primary selection through gpui.
const PRIMARY_CALLS: [&str; 2] = ["write_to_primary", "read_from_primary"];

/// The sources the sealed binary is drawn with: its own code, the eui
/// crates and the vendored gpui-component (its text inputs).
fn sealed_sources() -> Vec<PathBuf> {
    let shell = Path::new(env!("CARGO_MANIFEST_DIR"));
    let desktop = shell.join("../..");
    vec![
        shell.join("src/bin/ede-sealed"),
        shell.join("src/sealed.rs"),
        desktop.join("crates/eui-gpui/src"),
        desktop.join("crates/eui-core/src"),
        desktop.join("vendor/gpui-component/src"),
        // gpui itself, as vendored (its platform trait declares the two
        // calls: those declarations are not uses, see [`declaration`]).
        desktop.join("vendor/gpui-pre-apple/vendor/gpui/src"),
    ]
}

/// `platform.rs`'s trait declaring the calls (`fn read_from_primary(&self)
/// -> …;`), not a use of them.
fn declaration(file: &Path, line: &str) -> bool {
    file.file_name().is_some_and(|n| n == "platform.rs") && PRIMARY_CALLS.iter().any(|call| line.trim_start().starts_with(&format!("fn {call}(")) && line.trim_end().ends_with(';'))
}

fn rust_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        if path.extension().is_some_and(|e| e == "rs") {
            out.push(path.to_path_buf());
        }
        return;
    }
    let entries = std::fs::read_dir(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for entry in entries {
        rust_files(&entry.unwrap().path(), out);
    }
}

#[test]
fn the_sealed_surfaces_never_touch_the_primary_selection() {
    let mut files = Vec::new();
    for source in sealed_sources() {
        assert!(source.exists(), "{} moved: point this test at where the sealed surfaces' code is now", source.display());
        rust_files(&source, &mut files);
    }
    assert!(files.len() > 20, "too few sources found ({}): the paths are wrong", files.len());
    let mut hits = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        for (n, line) in text.lines().enumerate() {
            if PRIMARY_CALLS.iter().any(|call| line.contains(call)) && !declaration(file, line) {
                hits.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(hits.is_empty(), "the sealed surfaces' code touches the primary selection (#EDE-365: prompt text must never reach PRIMARY):\n{}", hits.join("\n"));
}

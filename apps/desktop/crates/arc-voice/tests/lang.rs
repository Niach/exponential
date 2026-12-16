//! `fixtures/voice/lang.json`: the detector on what people say to the ARC.

use arc_voice::{detect, Lang};

#[test]
fn fixture_cases() {
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../arc/fixtures/voice/lang.json")).unwrap();
    let spec: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let mut wrong = Vec::new();
    for case in spec["cases"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        let want = case["lang"].as_str().and_then(Lang::parse);
        let got = detect(text);
        if got.lang != want {
            wrong.push(format!("{text:?}: want {want:?}, got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn fast() {
    let text = "Mach bitte einen neuen Build vom Main Branch und zeig mir dann die offenen Aufgaben.";
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(detect(std::hint::black_box(text)));
    }
    // 1000 turns well under a second even in a debug build.
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
}

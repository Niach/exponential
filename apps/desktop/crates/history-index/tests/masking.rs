//! Masking proof over the real secret shapes (fake values): every planted
//! secret, in every place a text comes from, never survives the masker or
//! the projection.

mod common;

use common::{markdown_doc, planted, transcripts, Planted};
use history_index::{Agent, Masker, Pointer, Projector, Row};

fn assert_masked(context: &str, out: &str, secrets: &[Planted]) {
    for s in secrets {
        assert!(!out.contains(s.needle), "{context}: `{}` survived masking", s.name);
    }
}

#[test]
fn every_shape_alone_in_prose() {
    let masker = Masker::default();
    let secrets = planted();
    for s in &secrets {
        for text in [
            s.text.clone(),
            format!("use {} now", s.text),
            format!("`{}`", s.text),
            format!("| key | {} |", s.text),
            format!("```\n{}\n```", s.text),
            format!("export {}", s.text),
            format!("\x1b[31m{}\x1b[0m", s.text),
            format!("\x1b[1;32m{} ok", s.text),
        ] {
            let out = masker.mask(&text);
            assert!(!out.contains(s.needle), "`{}` survived in {text:?} -> {out:?}", s.name);
        }
    }
}

#[test]
fn every_shape_json_escaped_once_and_twice() {
    let masker = Masker::default();
    let secrets = planted();
    for s in &secrets {
        let once = serde_json::to_string(&serde_json::json!({"command": format!("line one\n{}\nline three \x1b[31m{}\x1b[0m", s.text, s.text)})).unwrap();
        let twice = serde_json::to_string(&serde_json::json!({"arguments": once})).unwrap();
        for (label, text) in [("once", &once), ("twice", &twice)] {
            let out = masker.mask(text);
            assert!(!out.contains(s.needle), "`{}` survived JSON-escaped {label}: {out:?}", s.name);
        }
    }
}

#[test]
fn claude_md_and_memory_md_shaped_docs() {
    let masker = Masker::default();
    let secrets = planted();
    let doc = markdown_doc(&secrets);
    assert_masked("markdown doc", &masker.mask(&doc), &secrets);
    let escaped = serde_json::to_string(&doc).unwrap();
    assert_masked("markdown doc, JSON-escaped", &masker.mask(&escaped), &secrets);
    // Ordinary prose around the secrets stays readable.
    let out = masker.mask(&doc);
    assert!(out.contains("Read this before you start"), "{out}");
    assert!(out.contains("| What | Value |"));
}

fn texts_of(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .flat_map(|row| match row {
            Row::Turn { text, .. } => vec![text.clone()],
            Row::Call { call_id, name, input, .. } => vec![call_id.clone(), name.clone(), input.clone()],
            Row::Result { call_id, text, .. } => vec![call_id.clone(), text.clone().unwrap_or_default()],
        })
        .collect()
}

#[test]
fn prose_tool_inputs_and_tool_results_through_the_projection() {
    let masker = Masker::default();
    let secrets = planted();
    let (claude, codex, journal) = transcripts(&secrets);
    for (agent, file) in [(Agent::Claude, claude), (Agent::Codex, codex), (Agent::Journal, journal)] {
        let mut projector = Projector::new(agent);
        let mut rows = Vec::new();
        let mut start = 0u64;
        for (i, line) in file.lines().enumerate() {
            let pointer = Pointer { line: i as u64, start, len: line.len() as u64 };
            rows.extend(projector.line(&masker, pointer, line.as_bytes()));
            start += line.len() as u64 + 1;
        }
        // Every secret made rows of every kind.
        let calls = rows.iter().filter(|r| matches!(r, Row::Call { .. })).count();
        let results = rows.iter().filter(|r| matches!(r, Row::Result { text: Some(_), .. })).count();
        assert!(calls >= secrets.len() && results >= secrets.len(), "{agent:?}: {calls} calls, {results} results");
        for text in texts_of(&rows) {
            assert_masked(&format!("{agent:?} row"), &text, &secrets);
        }
        let meta = serde_json::to_string(&projector.meta).unwrap();
        assert_masked(&format!("{agent:?} meta"), &meta, &secrets);
    }
}

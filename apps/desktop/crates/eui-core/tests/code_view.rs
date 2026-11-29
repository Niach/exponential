//! #EXP-2224: the code view's low-level additions: `fixtures/code-language.json`
//! (a path → the CodeBlock language) and `fixtures/search-match.json`
//! (SearchList's fuzzy match) replayed against the TS reference, plus the
//! layout tree: CodeBlock `header: false` and the language from `title`, the
//! blame gutter (avatar, message, age; compact below `sm`), Table
//! `header: false`, SearchList's marked labels.

use std::collections::HashMap;

use eui_core::code::{code_block_language, code_language_for_path};
use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::text_highlight::fuzzy_ranges;
use eui_core::types::NestedNode;
use serde_json::{json, Value};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures");

fn fixture(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{FIXTURES}/{name}")).expect("fixture")).expect("json")
}

fn surface(tree: Value, width: f32) -> Surface {
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "children": [tree]})).expect("tree");
    let mut s = Surface::new("t", SurfaceOptions::default());
    s.set_theme(eui_core::themes::builtin_theme("neutral"));
    s.set_nested(tree);
    s.set_viewport(width, 0.0, None);
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    s.layout(&mut m);
    s
}

fn ids(s: &mut Surface, prefix: &str) -> Vec<String> {
    s.nodes().into_iter().filter(|n| n.id.starts_with(prefix)).map(|n| n.id).collect()
}

fn node(s: &mut Surface, id: &str) -> eui_core::surface::PlacedNode {
    s.nodes().into_iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no {id}"))
}

fn width(s: &mut Surface, id: &str) -> f32 {
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    let out = s.layout(&mut m);
    let i = s.index_of(id).unwrap_or_else(|| panic!("no {id}"));
    out.frames.iter().find(|f| f.index == i).map(|f| f.w).unwrap_or(0.0)
}

#[test]
fn the_language_from_a_path_replays_the_fixture() {
    for c in fixture("code-language.json")["cases"].as_array().unwrap() {
        let path = c["path"].as_str().unwrap();
        assert_eq!(code_language_for_path(path), c["expected"].as_str().unwrap(), "{path}");
    }
    assert_eq!(code_block_language(Some("rust"), Some("main.go")), "rust");
    assert_eq!(code_block_language(None, Some("main.go")), "go");
    assert_eq!(code_block_language(None, None), "plain");
}

#[test]
fn the_fuzzy_match_replays_the_fixture() {
    for c in fixture("search-match.json")["cases"].as_array().unwrap() {
        let (text, query) = (c["text"].as_str().unwrap(), c["query"].as_str().unwrap());
        let marks = fuzzy_ranges(text, query).map(|r| r.into_iter().map(|r| text[r].to_string()).collect::<Vec<_>>());
        let expected: Option<Vec<String>> = serde_json::from_value(c["marks"].clone()).unwrap();
        assert_eq!(marks, expected, "{}", c["name"]);
    }
}

#[test]
fn code_block_header_false_drops_the_header_and_title_names_the_language() {
    let mut s = surface(json!({"id": "code", "component": "CodeBlock", "props": {"code": "package main", "title": "cmd/main.go"}}), 800.0);
    assert!(ids(&mut s, "code.").contains(&"code.header".to_string()));
    assert_eq!(node(&mut s, "code.code.0").props["language"], json!("go"));
    assert_eq!(node(&mut s, "code.code.0").props["tokens"][0]["kind"], json!("keyword"));
    let mut s = surface(json!({"id": "code", "component": "CodeBlock", "props": {"code": "package main", "title": "cmd/main.go", "header": false}}), 800.0);
    let all = ids(&mut s, "code.");
    assert!(!all.iter().any(|i| i.starts_with("code.header") || i.starts_with("code.copy") || i.starts_with("code.title")), "{all:?}");
    // An explicit language wins over the title.
    let mut s = surface(json!({"id": "code", "component": "CodeBlock", "props": {"code": "x", "title": "a.go", "language": "rust"}}), 800.0);
    assert_eq!(node(&mut s, "code.code.0").props["language"], json!("rust"));
}

fn blame_block(width_px: f32) -> Surface {
    let blame = json!([
        {"start": 1, "author": "Maya Lopez", "age": "3w", "message": "Pack index v2", "commit": "9f1c2ab", "seed": "u-maya"},
        {"start": 3, "author": "Alex Chen", "age": "2h"}
    ]);
    surface(json!({"id": "code", "component": "CodeBlock", "props": {"code": "a\nb\nc", "language": "ts", "gutter": "blame", "blame": blame, "lineNumbers": true}}), width_px)
}

#[test]
fn blame_shows_avatar_message_and_age_and_is_compact_below_sm() {
    let mut s = blame_block(800.0);
    let avatar = node(&mut s, "code.blameAvatar.0");
    assert_eq!(avatar.component, "Avatar");
    assert_eq!(avatar.props["name"], json!("Maya Lopez"));
    assert_eq!(avatar.props["seed"], json!("u-maya"));
    assert_eq!(node(&mut s, "code.blameAuthor.0").props["text"], json!("Pack index v2"));
    assert_eq!(node(&mut s, "code.blameAuthor.0").props["commit"], json!("9f1c2ab"));
    // No message: the author.
    assert_eq!(node(&mut s, "code.blameAuthor.2").props["text"], json!("Alex Chen"));
    assert_eq!(node(&mut s, "code.blameAge.0").props["text"], json!("3w"));
    assert_eq!(width(&mut s, "code.blame.0"), 320.0);
    assert_eq!(width(&mut s, "code.blameAvatar.0"), 20.0);
    // Phone width: avatar + age, the compact column.
    let mut s = blame_block(360.0);
    let all = ids(&mut s, "code.blame");
    assert!(all.contains(&"code.blameAvatar.0".to_string()) && all.contains(&"code.blameAge.0".to_string()), "{all:?}");
    assert!(!all.iter().any(|i| i.starts_with("code.blameAuthor")), "{all:?}");
    assert_eq!(width(&mut s, "code.blame.0"), 72.0);
    assert_eq!(node(&mut s, "code.blame.0").props["compact"], json!(true));
}

#[test]
fn table_header_false_drops_the_header_row() {
    let table = |header: bool| {
        json!({"id": "t", "component": "Table", "props": {"header": header, "columns": [{"key": "name", "label": "Name"}], "rows": [{"id": "a", "name": "src"}]}})
    };
    let mut s = surface(table(true), 800.0);
    assert!(ids(&mut s, "t.").iter().any(|i| i.starts_with("t.header")));
    let mut s = surface(table(false), 800.0);
    let all = ids(&mut s, "t.");
    assert!(!all.iter().any(|i| i.starts_with("t.header")), "{all:?}");
    assert!(all.iter().any(|i| i.starts_with("t.cell")), "{all:?}");
}

#[test]
fn search_list_filters_fuzzily_and_marks_the_label() {
    let items = json!([{"label": "src/pack/reader.ts", "value": "a"}, {"label": "docs/intro.md", "value": "b"}, {"label": "src/mirror/ref.ts", "value": "c"}]);
    let mut s = surface(json!({"id": "s", "component": "SearchList", "props": {"items": items, "query": "spr"}}), 800.0);
    let all = ids(&mut s, "s.label");
    assert_eq!(all, vec!["s.label.0".to_string()], "only the fuzzy match stays");
    let runs = node(&mut s, "s.label.0").props["runs"].clone();
    assert_eq!(runs, json!([{"text": "s", "mark": "highlight"}, {"text": "rc/"}, {"text": "p", "mark": "highlight"}, {"text": "ack/"}, {"text": "r", "mark": "highlight"}, {"text": "eader.ts"}]));
    // No query: every row, no runs.
    let mut s = surface(json!({"id": "s", "component": "SearchList", "props": {"items": items}}), 800.0);
    assert_eq!(ids(&mut s, "s.label").len(), 3);
    assert!(node(&mut s, "s.label.0").props.get("runs").is_none());
}

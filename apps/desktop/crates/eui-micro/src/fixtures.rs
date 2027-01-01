//! The fixtures' replay (#CHRM-4): the micro specimens and the wire vector
//! cases of packages/exponential-ui/fixtures, shared by the generator and
//! the tests.

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::assets::Assets;
use crate::{cbor, wire, MicroSurface, Picture, ScreenSpec};

/// The repository root (from this crate's manifest dir).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..").canonicalize().expect("repo root")
}

pub fn specimens(root: &Path) -> Vec<Value> {
    let raw: Value = serde_json::from_str(&fs::read_to_string(root.join("packages/exponential-ui/fixtures/micro-specimens.json")).expect("micro-specimens.json")).expect("json");
    raw["specimens"].as_array().cloned().unwrap_or_default()
}

/// The screens the fixtures cover: each with what its file names end in.
pub fn screens() -> [(ScreenSpec, &'static str); 2] {
    [(ScreenSpec::DEFAULT, ""), (ScreenSpec::new(368, 448, false).expect("screen"), "-368x448")]
}

/// A default screen showing `node` (a NestedNode).
pub fn screen(assets: &'static Assets, node: &Value) -> MicroSurface {
    screen_at(assets, ScreenSpec::DEFAULT, node)
}

pub fn screen_at(assets: &'static Assets, spec: ScreenSpec, node: &Value) -> MicroSurface {
    let mut s = MicroSurface::new(assets);
    s.set_screen(spec);
    let tree: eui_core::types::NestedNode = serde_json::from_value(node.clone()).expect("node");
    let outcome = s.surface_mut().set_nested(tree);
    assert!(outcome.issues.is_empty(), "issues: {:?}", outcome.issues);
    s
}

/// `node` with `props` merged into the props of the nodes they name.
pub fn with_props(node: &Value, props: &Map<String, Value>) -> Value {
    let mut node = node.clone();
    fn walk(n: &mut Value, props: &Map<String, Value>) {
        if let Some(id) = n.get("id").and_then(Value::as_str).map(str::to_string) {
            if let (Some(p), Some(Value::Object(own))) = (props.get(&id).and_then(Value::as_object), n.get_mut("props")) {
                for (k, v) in p {
                    own.insert(k.clone(), v.clone());
                }
            }
        }
        if let Some(Value::Array(children)) = n.get_mut("children") {
            for c in children {
                walk(c, props);
            }
        }
    }
    walk(&mut node, props);
    node
}

/// `node` with the `on` of the nodes named in `on` replaced (`null` = none).
pub fn with_on(node: &Value, on: &Map<String, Value>) -> Value {
    let mut node = node.clone();
    if let Some(next) = node.get("id").and_then(Value::as_str).and_then(|id| on.get(id)) {
        match next {
            Value::Null => node.as_object_mut().and_then(|n| n.remove("on")),
            next => node.as_object_mut().and_then(|n| n.insert("on".into(), next.clone())),
        };
    }
    if let Some(Value::Array(children)) = node.get_mut("children") {
        for c in children {
            *c = with_on(c, on);
        }
    }
    node
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn diagnostic(v: &cbor::Value) -> Value {
    match v {
        cbor::Value::Int(i) => json!(i),
        cbor::Value::Text(s) => json!(s),
        cbor::Value::Array(a) => Value::Array(a.iter().map(diagnostic).collect()),
    }
}

/// What `pictures` (`[{src, w, h, pic?, failed?}]`; neither = pending) says
/// became of the pictures.
pub fn set_pictures(s: &mut MicroSurface, pictures: &Value) {
    let edge = |p: &Value, k: &str| p[k].as_i64().expect("an edge") as i32;
    for p in pictures.as_array().into_iter().flatten() {
        let state = match p["pic"].as_u64() {
            Some(pic) => Picture::Ready(u32::try_from(pic).expect("a u32")),
            None if p["failed"] == true => Picture::Failed,
            None => Picture::Pending,
        };
        s.set_picture(p["src"].as_str().expect("src"), edge(p, "w"), edge(p, "h"), state);
    }
}

/// A specimen on `spec`; one with `pictures: true` on a screen that paints
/// them, with those of the keyframes file (`pictures`) ready.
pub fn specimen_at(assets: &'static Assets, spec: ScreenSpec, specimen: &Value, keyframes: &Value) -> MicroSurface {
    let mut s = screen_at(assets, spec, &specimen["node"]);
    if specimen["pictures"] == true {
        s.set_pictures(true);
        set_pictures(&mut s, &keyframes["pictures"][specimen["id"].as_str().expect("id")]);
    }
    s
}

/// The files of those pictures, by id.
#[cfg(feature = "raster")]
pub fn picture_files(root: &Path, specimen: &Value, keyframes: &Value) -> Vec<(u32, image::RgbImage)> {
    let pictures = keyframes["pictures"][specimen["id"].as_str().expect("id")].as_array().cloned().unwrap_or_default();
    let read = |p: &Value| image::open(root.join("packages/exponential-ui").join(p["file"].as_str().expect("file"))).expect("a picture").to_rgb8();
    pictures.iter().map(|p| (p["pic"].as_u64().expect("pic") as u32, read(p))).collect()
}

/// Replay one vector case: per step its messages (hex) and, decoded, the
/// patches' rectangles.
pub fn run_case(root: &Path, assets: &'static Assets, spec: ScreenSpec, case: &Value) -> Vec<Value> {
    let node = match case.get("specimen").and_then(Value::as_str) {
        Some(id) => specimens(root).into_iter().find(|s| s["id"] == id).map(|s| s["node"].clone()).unwrap_or_else(|| panic!("no specimen {id}")),
        None => case["node"].clone(),
    };
    let mut s = screen_at(assets, spec, &node);
    if let Some(limit) = case.get("limit").and_then(Value::as_u64) {
        s.set_max_message(limit as usize);
    }
    s.set_input(case.get("input").and_then(Value::as_u64).and_then(|id| NonZeroU32::new(id as u32)));
    let pictures = case.get("pictures").and_then(Value::as_bool) == Some(true);
    s.set_pictures(pictures);
    let mut out = Vec::new();
    for step in case["steps"].as_array().into_iter().flatten() {
        let part = |k: &str| step.get(k).and_then(Value::as_object).cloned();
        if part("props").is_some() || part("on").is_some() {
            let next = with_on(&with_props(&node, &part("props").unwrap_or_default()), &part("on").unwrap_or_default());
            let tree: eui_core::types::NestedNode = serde_json::from_value(next).expect("node");
            s.surface_mut().set_nested(tree);
        }
        if step.get("reset").and_then(Value::as_bool) == Some(true) {
            s.reset();
        }
        set_pictures(&mut s, &step["pictures"]);
        let t = step.get("tMs").and_then(Value::as_f64).unwrap_or(0.0);
        let messages = s.frame(t);
        let mut entry = Map::new();
        for k in ["tMs", "props", "on", "reset", "pictures"] {
            if let Some(v) = step.get(k) {
                entry.insert(k.into(), v.clone());
            }
        }
        if pictures {
            entry.insert("wanted".into(), Value::Array(s.wanted().iter().map(|w| json!({"src": w.src, "w": w.w, "h": w.h, "r": w.r})).collect()));
        }
        entry.insert("bytes".into(), json!(messages.iter().map(Vec::len).collect::<Vec<_>>()));
        entry.insert("patches".into(), json!(messages.iter().flat_map(|m| wire::decode(m).expect("decodes").patches.into_iter().map(|p| [p.rect.x, p.rect.y, p.rect.w, p.rect.h])).collect::<Vec<_>>()));
        if case.get("decoded").and_then(Value::as_bool) == Some(true) {
            entry.insert("decoded".into(), Value::Array(messages.iter().map(|m| diagnostic(&cbor::decode(m).expect("cbor").0)).collect()));
        }
        entry.insert("messages".into(), json!(messages.iter().map(|m| hex(m)).collect::<Vec<_>>()));
        out.push(Value::Object(entry));
    }
    out
}


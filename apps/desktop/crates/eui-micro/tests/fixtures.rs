//! #CHRM-4: the micro fixtures replay: every specimen reduces on core-micro,
//! the wire vectors are byte-exact, the committed pack is the one they name,
//! a diff paints what a keyframe paints, the goldens hold.

use std::fs;

use eui_micro::assets::Assets;
use eui_micro::display::{DisplayList, Rect};
use eui_micro::{fixtures, wire};
use serde_json::Value;

fn vectors() -> Value {
    let root = fixtures::repo_root();
    serde_json::from_str(&fs::read_to_string(root.join("packages/exponential-ui/fixtures/micro-display.json")).expect("micro-display.json")).expect("json")
}

#[test]
fn the_embedded_pack_is_the_one_the_manifest_and_the_vectors_name() {
    let assets = Assets::embedded();
    let root = fixtures::repo_root();
    let manifest: Value = serde_json::from_str(&fs::read_to_string(root.join("packages/exponential-ui/micro/assets.json")).expect("assets.json")).expect("json");
    let id = format!("0x{:08x}", assets.id);
    assert_eq!(manifest["assetId"], id);
    assert_eq!(vectors()["assetId"], id, "fixtures/micro-display.json was laid out against another pack: run `eui-micro vectors`");
    assert_eq!(assets.fonts.len(), eui_micro::assets::FONTS.len());
    assert_eq!(assets.icon_sizes, eui_micro::assets::ICON_SIZES);
    for f in &assets.fonts {
        for c in ['A', 'g', 'ß', 'Ü', '…', '?'] {
            assert!(f.glyph(c).is_some(), "{} px lacks {c}", f.size_px);
        }
    }
    for name in ["mic", "ui-check", "circle-check", "coding-running"] {
        assert!(assets.icon_id(name).is_some(), "no icon for {name}");
    }
}

#[test]
fn every_micro_specimen_reduces_on_core_micro() {
    let root = fixtures::repo_root();
    let specimens = fixtures::specimens(&root);
    assert!(specimens.len() >= 13);
    let micro: Vec<&str> = eui_core::generated::catalog::MICRO_COMPONENTS.to_vec();
    for spec in specimens {
        // `screen` asserts no reduce issue.
        let mut s = fixtures::screen(Assets::embedded(), &spec["node"]);
        assert!(!s.frame(0.0).is_empty(), "{}: nothing painted", spec["id"]);
        let mut stack = vec![spec["node"].clone()];
        while let Some(n) = stack.pop() {
            let c = n["component"].as_str().unwrap_or("");
            assert!(micro.contains(&c), "{}: {c} is not a core-micro component", spec["id"]);
            stack.extend(n["children"].as_array().cloned().unwrap_or_default());
        }
    }
}

/// #EXP-2764: the ARC's screen is round: every op of every specimen (and
/// of a bare agent surface, `micro-tasks`) is fully inside the circle.
#[test]
fn every_op_lands_inside_the_round_screen() {
    let root = fixtures::repo_root();
    let specimens = fixtures::specimens(&root);
    assert!(specimens.iter().any(|s| s["id"] == "micro-tasks"));
    for spec in specimens {
        let id = spec["id"].as_str().unwrap();
        let mut s = fixtures::screen(Assets::embedded(), &spec["node"]);
        let list = s.display_list(0.0);
        for item in &list.items {
            assert!(eui_micro::display::inside_circle(&item.bounds), "{id}: {:?} ({:?}) is outside the circle", item.op, item.bounds);
        }
    }
}

/// #EXP-2764: a bare Stack (no padding, no alignment) of a Heading, an
/// Icon and a Text: each lands, horizontally centred.
#[test]
fn a_bare_stack_is_inset_and_centred_with_its_icon() {
    use eui_micro::display::{Op, SCREEN};
    let node = serde_json::json!({"id": "s", "component": "Stack", "children": [
        {"id": "h", "component": "Heading", "props": {"text": "Tasks"}},
        {"id": "i", "component": "Icon", "props": {"name": "check"}},
        {"id": "t", "component": "Text", "props": {"text": "All clear, no tasks"}}]});
    let mut s = fixtures::screen(Assets::embedded(), &node);
    let list = s.display_list(0.0);
    let ops: Vec<&Op> = list.items.iter().map(|i| &i.op).collect();
    assert_eq!(ops.len(), 3, "{ops:?}");
    assert!(matches!(ops[1], Op::Icon { .. }), "{ops:?}");
    for item in &list.items {
        let mid = item.bounds.x + item.bounds.w / 2;
        assert!((mid - SCREEN / 2).abs() <= 3, "{:?} is not centred", item.op);
        assert!(eui_micro::display::inside_circle(&item.bounds));
    }
    let top = list.items[0].bounds.y;
    let bottom = list.items[2].bounds.bottom();
    assert!(((top + bottom) / 2 - SCREEN / 2).abs() <= 12, "the column is not vertically centred: {top}..{bottom}");
}

#[test]
fn a_component_outside_the_profile_is_refused() {
    let node = serde_json::json!({"id": "root", "component": "Stack", "children": [{"id": "t", "component": "Table", "props": {}}]});
    let mut s = eui_micro::MicroSurface::new(Assets::embedded());
    let tree: eui_core::types::NestedNode = serde_json::from_value(node).expect("node");
    let outcome = s.surface_mut().set_nested(tree);
    assert!(outcome.issues.iter().any(|i| i.id == "t"), "{:?}", outcome.issues);
}

#[test]
fn the_wire_vectors_replay_byte_exact() {
    let root = fixtures::repo_root();
    let doc = vectors();
    for case in doc["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().unwrap_or("?");
        let got = fixtures::run_case(&root, Assets::embedded(), case);
        let want = case["steps"].as_array().expect("steps");
        assert_eq!(got.len(), want.len(), "{name}");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert_eq!(g["messages"], w["messages"], "{name} step {i}: run `eui-micro vectors` if the change is intended");
            assert_eq!(g["patches"], w["patches"], "{name} step {i}");
            for hex in g["messages"].as_array().into_iter().flatten() {
                let bytes: Vec<u8> = (0..hex.as_str().unwrap().len()).step_by(2).map(|k| u8::from_str_radix(&hex.as_str().unwrap()[k..k + 2], 16).unwrap()).collect();
                let limit = case.get("limit").and_then(Value::as_u64).unwrap_or(wire::MAX_MESSAGE as u64) as usize;
                assert!(bytes.len() <= limit, "{name}: a {} B message over {limit}", bytes.len());
                let m = wire::decode(&bytes).expect("decodes");
                assert_eq!(wire::encode(&m), bytes, "{name}: decode ∘ encode");
            }
        }
    }
}

#[test]
fn the_vectors_cover_a_keyframe_a_diff_no_change_animation_reset_and_parts() {
    let doc = vectors();
    let cases = doc["cases"].as_array().expect("cases");
    let steps: Vec<&Value> = cases.iter().flat_map(|c| c["steps"].as_array().unwrap().iter()).collect();
    assert!(steps.iter().any(|s| s["messages"].as_array().is_some_and(|m| m.is_empty())), "a no-change step");
    let parts = cases.iter().find(|c| c.get("limit").is_some()).expect("a chunking case");
    assert!(parts["steps"][0]["messages"].as_array().unwrap().len() > 1, "the chunking case splits");
    let reset = cases.iter().find(|c| c["steps"].as_array().unwrap().iter().any(|s| s.get("reset").is_some())).expect("a reset case");
    assert_eq!(reset["steps"][1]["patches"], serde_json::json!([[0, 0, 466, 466]]));
}

#[test]
fn the_keyframes_fixture_is_each_specimens_keyframe() {
    let root = fixtures::repo_root();
    let doc: Value = serde_json::from_str(&fs::read_to_string(root.join("packages/exponential-ui/fixtures/micro-keyframes.json")).expect("micro-keyframes.json")).expect("json");
    assert_eq!(doc["assetId"], format!("0x{:08x}", Assets::embedded().id));
    let specimens = fixtures::specimens(&root);
    assert_eq!(doc["keyframes"].as_object().map(|k| k.len()), Some(specimens.len()));
    for spec in specimens {
        let id = spec["id"].as_str().unwrap();
        let mut s = fixtures::screen(Assets::embedded(), &spec["node"]);
        let got: Vec<String> = s.frame(0.0).iter().map(|m| fixtures::hex(m)).collect();
        assert_eq!(doc["keyframes"][id], serde_json::json!(got), "{id}: run `eui-micro goldens`");
    }
}

/// The firmware includes eui_micro.h: it must compile as C (skipped
/// without a C compiler).
#[test]
fn the_c_header_compiles() {
    let root = fixtures::repo_root();
    let header = root.join("packages/exponential-ui/micro/eui_micro.h");
    let dir = std::env::temp_dir().join(format!("eui-micro-h-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let probe = dir.join("probe.c");
    fs::write(&probe, format!("#include \"{}\"\nint main(void) {{ return EUI_OP_TEXT + EUI_FONT_14_400 + (int)EUI_COLOR_ALPHA(EUI_DARK_BACKGROUND) + EUI_MICRO_MAX_MESSAGE; }}\n", header.display())).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    match std::process::Command::new(&cc).args(["-std=c99", "-Wall", "-Werror", "-fsyntax-only"]).arg(&probe).output() {
        Ok(out) => assert!(out.status.success(), "eui_micro.h does not compile:\n{}", String::from_utf8_lossy(&out.stderr)),
        Err(e) => eprintln!("no C compiler ({cc}: {e}): skipped"),
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dirty_rects_merge_and_cap() {
    let r = wire::merge(vec![Rect::new(0, 0, 10, 10), Rect::new(12, 0, 10, 10), Rect::new(200, 200, 10, 10)]);
    assert_eq!(r, vec![Rect::new(0, 0, 22, 10), Rect::new(200, 200, 10, 10)]);
    let many: Vec<Rect> = (0..20).map(|i| Rect::new(i * 23, (i * 37) % 400, 5, 5)).collect();
    assert!(wire::merge(many).len() <= wire::MAX_RECTS);
    assert!(wire::dirty(&DisplayList::default(), &DisplayList::default()).is_empty());
}

#[test]
fn colours_pack_rgb565_and_alpha() {
    use eui_micro::display::{alpha, color, parse_color, rgba};
    assert_eq!(color(255, 255, 255, 255), 0xffff);
    assert_eq!(parse_color("#ffffff1a"), Some((255 - 0x1a) << 16 | 0xffff));
    assert_eq!(rgba(0xf800), [255, 0, 0, 255]);
    assert_eq!(alpha(parse_color("#00000080").unwrap()), 0x80);
}

#[cfg(feature = "raster")]
mod raster {
    use super::*;
    use eui_micro::raster::Screen;

    fn paint(screen: &mut Screen, messages: &[Vec<u8>]) {
        for m in messages {
            screen.apply(Assets::embedded(), &wire::decode(m).expect("decodes"));
        }
    }

    /// Every multi-step case: keyframe + diffs paint the same pixels as a
    /// fresh keyframe of the last state.
    #[test]
    fn a_diff_paints_what_a_keyframe_paints() {
        let root = fixtures::repo_root();
        for case in vectors()["cases"].as_array().expect("cases") {
            let steps = fixtures::run_case(&root, Assets::embedded(), case);
            if steps.len() < 2 {
                continue;
            }
            let mut screen = Screen::default();
            for s in &steps {
                let msgs: Vec<Vec<u8>> = s["messages"].as_array().unwrap().iter().map(|h| (0..h.as_str().unwrap().len()).step_by(2).map(|k| u8::from_str_radix(&h.as_str().unwrap()[k..k + 2], 16).unwrap()).collect()).collect();
                paint(&mut screen, &msgs);
            }
            let mut last = case.clone();
            let final_step = case["steps"].as_array().unwrap().last().unwrap().clone();
            let mut keyed = final_step.clone();
            keyed.as_object_mut().unwrap().remove("reset");
            last["steps"] = serde_json::json!([keyed]);
            let fresh = fixtures::run_case(&root, Assets::embedded(), &last);
            let mut want = Screen::default();
            let msgs: Vec<Vec<u8>> = fresh[0]["messages"].as_array().unwrap().iter().map(|h| (0..h.as_str().unwrap().len()).step_by(2).map(|k| u8::from_str_radix(&h.as_str().unwrap()[k..k + 2], 16).unwrap()).collect()).collect();
            paint(&mut want, &msgs);
            assert!(screen.pixmap.data() == want.pixmap.data(), "{}: diffs drift from a keyframe", case["name"]);
        }
    }

    #[test]
    fn the_goldens_hold() {
        let root = fixtures::repo_root();
        for spec in fixtures::specimens(&root) {
            let id = spec["id"].as_str().unwrap();
            let mut s = fixtures::screen(Assets::embedded(), &spec["node"]);
            let mut screen = Screen::default();
            paint(&mut screen, &s.frame(0.0));
            let got = screen.golden();
            let want = image::open(root.join(format!("packages/exponential-ui/micro/goldens/{id}.png"))).expect("golden").to_rgba8();
            assert_eq!(got.dimensions(), want.dimensions());
            let off = got.pixels().zip(want.pixels()).filter(|(a, b)| a.0.iter().zip(b.0.iter()).any(|(x, y)| x.abs_diff(*y) > 8)).count();
            assert!(off * 1000 <= (got.width() * got.height()) as usize, "{id}: {off} pixels off: run `eui-micro goldens` if the change is intended");
        }
    }
}

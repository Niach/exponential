//! #CHRM-4: the micro fixtures replay: every specimen reduces on core-micro,
//! the wire vectors are byte-exact, the committed pack is the one they name,
//! a diff paints what a keyframe paints, the goldens hold.

use std::fs;

use eui_micro::assets::Assets;
use eui_micro::display::{DisplayList, Op, Rect};
use eui_micro::{fixtures, wire, ScreenSpec};
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let root = fixtures::repo_root();
    serde_json::from_str(&fs::read_to_string(root.join(format!("packages/exponential-ui/fixtures/{name}.json"))).expect(name)).expect("json")
}

fn vectors() -> Value {
    fixture("micro-display")
}

/// Every screen with its vectors.
fn all_vectors() -> Vec<(ScreenSpec, Value)> {
    fixtures::screens().into_iter().map(|(spec, suffix)| (spec, fixture(&format!("micro-display{suffix}")))).collect()
}

fn unhex(hex: &Value) -> Vec<u8> {
    let hex = hex.as_str().expect("hex");
    (0..hex.len()).step_by(2).map(|k| u8::from_str_radix(&hex[k..k + 2], 16).expect("hex")).collect()
}

#[test]
fn the_embedded_pack_is_the_one_the_manifest_and_the_vectors_name() {
    let assets = Assets::embedded();
    let root = fixtures::repo_root();
    let manifest: Value = serde_json::from_str(&fs::read_to_string(root.join("packages/exponential-ui/micro/assets.json")).expect("assets.json")).expect("json");
    let id = format!("0x{:08x}", assets.id);
    assert_eq!(manifest["assetId"], id);
    let named = format!("0x{:08x}", eui_micro::assets::WIRE_ID);
    for (_, doc) in all_vectors() {
        assert_eq!(doc["assetId"], named, "fixtures/micro-display*.json was laid out against another pack: run `eui-micro vectors`");
    }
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

/// #ARC-3 amendments 22: ARCs in the field know an icon by its number and
/// take frames made with another pack, so nothing that shipped may change.
/// After baking new icons add a line; never edit one.
#[test]
fn what_shipped_in_a_pack_never_changes() {
    use eui_micro::assets::{FIRST_ICONS, NEUTRAL, STAND_INS};
    let assets = Assets::embedded();
    for (icons, last, fingerprint) in [(FIRST_ICONS, "zap", 0x9d03_a145)] {
        assert_eq!(assets.glyphs[icons as usize - 1], last);
        assert_eq!(assets.fingerprint(icons), fingerprint, "the first {icons} icons or the fonts changed: 0x{:08x}", assets.fingerprint(icons));
    }
    let first = &assets.glyphs[..FIRST_ICONS as usize];
    assert_eq!(assets.glyphs.len(), assets.icons.len());
    for (new, old) in STAND_INS.iter().copied().chain([(NEUTRAL, NEUTRAL)]) {
        assert!(assets.glyphs.iter().any(|g| g == new), "no icon {new}");
        assert!(first.iter().any(|g| g == old), "the stand-in {old} is not in the first pack");
    }
}

#[test]
fn a_screen_without_a_newer_icon_gets_its_stand_in() {
    use eui_micro::assets::{FIRST_ICONS, WIRE_ID};
    let assets = Assets::embedded();
    let node = serde_json::json!({"id": "i", "component": "Icon", "props": {"name": "cloud-rain"}});
    let icon = |icons: Option<u16>| {
        let mut s = fixtures::screen(assets, &node);
        if let Some(n) = icons {
            s.set_icons(n);
        }
        for m in s.frame(0.0) {
            assert_eq!(wire::decode(&m).unwrap().assets, WIRE_ID);
        }
        s.display_list(0.0).items.iter().find_map(|i| if let Op::Icon { icon, .. } = &i.op { Some(*icon) } else { None }).expect("an icon")
    };
    assert_eq!(Some(icon(None)), assets.icon_id("droplet"));
    assert_eq!(Some(icon(Some(assets.icons.len() as u16))), assets.icon_id("cloud-rain"));
    // Every name an agent may write draws something on the first ARCs.
    for name in assets.names.keys() {
        assert!(assets.icon_for(name, FIRST_ICONS).is_some_and(|i| i < FIRST_ICONS), "{name}");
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

/// #EXP-2764: every op of every specimen (and of a bare agent surface,
/// `micro-tasks`) is fully visible: inside a round screen's circle, on a
/// rectangular one.
#[test]
fn every_op_lands_on_the_visible_screen() {
    let root = fixtures::repo_root();
    let specimens = fixtures::specimens(&root);
    assert!(specimens.iter().any(|s| s["id"] == "micro-tasks"));
    for (screen, suffix) in fixtures::screens() {
        for spec in &specimens {
            let id = spec["id"].as_str().unwrap();
            let mut s = fixtures::specimen_at(Assets::embedded(), screen, spec, &fixture(&format!("micro-keyframes{suffix}")));
            let list = s.display_list(0.0);
            for item in &list.items {
                // The unclipped bounds: `item.bounds` never leaves the canvas.
                assert!(eui_micro::render::on_screen(Assets::embedded(), screen, &item.op), "{id}: {:?} is cut off on {screen:?}", item.op);
            }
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
        assert!(ScreenSpec::DEFAULT.shows(&item.bounds));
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
    for (screen, doc) in all_vectors() {
        for case in doc["cases"].as_array().expect("cases") {
            let name = case["name"].as_str().unwrap_or("?");
            let got = fixtures::run_case(&root, Assets::embedded(), screen, case);
            let want = case["steps"].as_array().expect("steps");
            assert_eq!(got.len(), want.len(), "{name}");
            for (i, (g, w)) in got.iter().zip(want).enumerate() {
                assert_eq!(g["messages"], w["messages"], "{name} step {i}: run `eui-micro vectors` if the change is intended");
                assert_eq!(g["patches"], w["patches"], "{name} step {i}");
                for hex in g["messages"].as_array().into_iter().flatten() {
                    let bytes = unhex(hex);
                    let limit = case.get("limit").and_then(Value::as_u64).unwrap_or(wire::MAX_MESSAGE as u64) as usize;
                    assert!(bytes.len() <= limit, "{name}: a {} B message over {limit}", bytes.len());
                    let m = wire::decode(&bytes).expect("decodes");
                    assert_eq!(wire::encode(&m), bytes, "{name}: decode ∘ encode");
                }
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
    let specimens = fixtures::specimens(&fixtures::repo_root());
    for (screen, suffix) in fixtures::screens() {
        let doc = fixture(&format!("micro-keyframes{suffix}"));
        assert_eq!(doc["assetId"], format!("0x{:08x}", eui_micro::assets::WIRE_ID));
        assert_eq!(doc["keyframes"].as_object().map(|k| k.len()), Some(specimens.len()));
        for spec in &specimens {
            let id = spec["id"].as_str().unwrap();
            let mut s = fixtures::specimen_at(Assets::embedded(), screen, spec, &doc);
            let got: Vec<String> = s.frame(0.0).iter().map(|m| fixtures::hex(m)).collect();
            assert_eq!(doc["keyframes"][id], serde_json::json!(got), "{id}{suffix}: run `eui-micro goldens`");
        }
    }
}

/// #ARC-43: what a screen may be, and the space it leaves the content.
#[test]
fn a_screen_is_checked_and_knows_its_safe_area() {
    for (w, h, round) in [(127, 448, false), (368, 1025, false), (0, 0, true), (368, 448, true), (u32::MAX, 466, false)] {
        assert!(ScreenSpec::new(w, h, round).is_err(), "{w} × {h}, round {round}");
    }
    for (w, h, round) in [(128, 1024, false), (1024, 128, false), (128, 128, true), (1024, 1024, true)] {
        assert!(ScreenSpec::new(w, h, round).is_ok(), "{w} × {h}, round {round}");
    }
    assert_eq!(ScreenSpec::new(466, 466, true), Ok(ScreenSpec::default()));
    assert_eq!(ScreenSpec::default().safe_inset(), 34.5);
    assert_eq!(ScreenSpec::default().logical(), (233.0, 233.0));
    let rect = ScreenSpec::new(368, 448, false).unwrap();
    assert_eq!(rect.safe_inset(), eui_micro::display::RECT_INSET);
    assert_eq!(rect.logical(), (184.0, 224.0));
    // A square without a circle is another screen than the round one.
    assert_ne!(ScreenSpec::new(466, 466, false), Ok(ScreenSpec::default()));
}

/// Screens besides the two with goldens: the limits, odd edges, landscape.
fn many_screens() -> Vec<ScreenSpec> {
    [(466, 466, true), (368, 448, false), (448, 368, false), (466, 466, false), (128, 128, true), (241, 241, true), (1024, 1024, true), (129, 1023, false), (1024, 128, false)]
        .into_iter()
        .map(|(w, h, round)| ScreenSpec::new(w, h, round).unwrap())
        .collect()
}

/// #ARC-43: a receiver reads the sender's size from a keyframe, so its
/// patches cover every pixel of w × h exactly once and nothing else, also
/// split over several messages; no hit rectangle leaves it either.
#[test]
fn a_keyframes_patches_tile_exactly_the_screen() {
    let specimens = fixtures::specimens(&fixtures::repo_root());
    for screen in many_screens() {
        let (w, h) = (screen.width(), screen.height());
        let mut split = 0;
        for spec in &specimens {
            for limit in [wire::MAX_MESSAGE, 200, 100] {
                let mut s = fixtures::screen_at(Assets::embedded(), screen, &spec["node"]);
                s.set_max_message(limit);
                s.set_input(std::num::NonZeroU32::new(1));
                let messages: Vec<_> = s.frame(0.0).iter().map(|m| wire::decode(m).expect("decodes")).collect();
                split += (messages.iter().filter(|m| !m.patches.is_empty()).count() > 1) as u32;
                let mut hits = vec![0u8; (w * h) as usize];
                for p in messages.iter().flat_map(|m| &m.patches) {
                    assert_eq!(p.rect.intersect(&screen.rect()), p.rect, "a patch leaves {screen:?}");
                    for y in p.rect.y..p.rect.bottom() {
                        for x in p.rect.x..p.rect.right() {
                            hits[(y * w + x) as usize] += 1;
                        }
                    }
                }
                assert!(hits.iter().all(|n| *n == 1), "{}: {screen:?} at {limit} B is not tiled", spec["id"]);
                for e in messages.iter().filter_map(|m| m.input.as_ref()).flat_map(|t| &t.elements) {
                    assert_eq!(e.rect.intersect(&screen.rect()), e.rect, "a hit rectangle leaves {screen:?}");
                }
            }
        }
        assert!(split > 0, "no keyframe was split on {screen:?}");
    }
}

/// #ARC-43: another size keeps the data, the state and the frame counter
/// and sends a keyframe; the same size again is nothing.
#[test]
fn another_screen_keeps_the_surface_and_sends_a_keyframe() {
    let rect = ScreenSpec::new(368, 448, false).unwrap();
    let node = serde_json::json!({"id": "root", "component": "Stack", "children": [{"id": "t", "component": "Text", "props": {"text": {"@path": "/title"}}}]});
    let mut s = fixtures::screen(Assets::embedded(), &node);
    s.surface_mut().set_data("/title", Some(serde_json::json!("Kept"))).expect("data");
    let decode = |m: Vec<Vec<u8>>| m.iter().map(|m| wire::decode(m).expect("decodes")).collect::<Vec<_>>();
    let first = s.frame(0.0);
    assert_eq!(decode(first.clone())[0].patches[0].rect, Rect::new(0, 0, 466, 466));
    s.set_screen(ScreenSpec::default());
    assert!(s.frame(0.0).is_empty(), "the same screen again changed something");

    s.set_screen(rect);
    assert_eq!(s.screen(), rect);
    let next = decode(s.frame(0.0));
    assert_eq!(next.len(), 1);
    assert!(next[0].key);
    assert_eq!(next[0].frame, 2);
    assert_eq!(next[0].patches[0].rect, rect.rect());
    assert!(next[0].patches[0].ops.iter().any(|op| matches!(op, wire::WireOp::Draw(eui_micro::display::Op::Text { text, .. }) if text == "Kept")));
    s.set_screen(rect);
    assert!(s.frame(0.0).is_empty());

    // Back again: the first frame's content, two frames later.
    s.set_screen(ScreenSpec::default());
    let back = decode(s.frame(0.0));
    assert_eq!(back[0].frame, 3);
    assert_eq!(back[0].patches, decode(first)[0].patches);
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
        for (screen_spec, doc) in all_vectors() {
            for case in doc["cases"].as_array().expect("cases") {
                let steps = fixtures::run_case(&root, Assets::embedded(), screen_spec, case);
                if steps.len() < 2 {
                    continue;
                }
                let mut screen = Screen::new(screen_spec);
                for s in &steps {
                    let msgs: Vec<Vec<u8>> = s["messages"].as_array().unwrap().iter().map(unhex).collect();
                    paint(&mut screen, &msgs);
                }
                let mut last = case.clone();
                let final_step = case["steps"].as_array().unwrap().last().unwrap().clone();
                let mut keyed = final_step.clone();
                keyed.as_object_mut().unwrap().remove("reset");
                last["steps"] = serde_json::json!([keyed]);
                let fresh = fixtures::run_case(&root, Assets::embedded(), screen_spec, &last);
                let mut want = Screen::new(screen_spec);
                let msgs: Vec<Vec<u8>> = fresh[0]["messages"].as_array().unwrap().iter().map(unhex).collect();
                paint(&mut want, &msgs);
                assert!(screen.pixmap.data() == want.pixmap.data(), "{}: diffs drift from a keyframe", case["name"]);
            }
        }
    }

    #[test]
    fn the_goldens_hold() {
        let root = fixtures::repo_root();
        for (screen_spec, suffix) in fixtures::screens() {
            let keyframes = fixture(&format!("micro-keyframes{suffix}"));
            for spec in fixtures::specimens(&root) {
                let id = spec["id"].as_str().unwrap();
                let mut s = fixtures::specimen_at(Assets::embedded(), screen_spec, &spec, &keyframes);
                let mut screen = Screen::new(screen_spec);
                for (pic, picture) in fixtures::picture_files(&root, &spec, &keyframes) {
                    screen.set_picture(pic, picture);
                }
                paint(&mut screen, &s.frame(0.0));
                let got = screen.golden();
                let want = image::open(root.join(format!("packages/exponential-ui/micro/goldens{suffix}/{id}.png"))).expect("golden").to_rgba8();
                assert_eq!(got.dimensions(), want.dimensions());
                let off = got.pixels().zip(want.pixels()).filter(|(a, b)| a.0.iter().zip(b.0.iter()).any(|(x, y)| x.abs_diff(*y) > 8)).count();
                assert!(off * 1000 <= (got.width() * got.height()) as usize, "{id}{suffix}: {off} pixels off: run `eui-micro goldens` if the change is intended");
            }
        }
    }

    /// #ARC-43: on a larger framebuffer, a smaller screen's frame leaves
    /// everything outside its own w × h untouched.
    #[test]
    fn nothing_is_painted_outside_the_canvas() {
        let root = fixtures::repo_root();
        let wide = ScreenSpec::new(1024, 1024, false).unwrap();
        let blank = Screen::new(wide);
        for spec in many_screens() {
            for specimen in fixtures::specimens(&root) {
                let mut s = fixtures::screen_at(Assets::embedded(), spec, &specimen["node"]);
                let mut screen = Screen::new(wide);
                paint(&mut screen, &s.frame(0.0));
                let outside = screen.pixmap.pixels().iter().zip(blank.pixmap.pixels()).enumerate().filter(|(i, _)| *i as i32 % 1024 >= spec.width() || *i as i32 / 1024 >= spec.height());
                assert_eq!(outside.filter(|(_, (a, b))| a != b).count(), 0, "{}: {spec:?}", specimen["id"]);
            }
        }
    }
}

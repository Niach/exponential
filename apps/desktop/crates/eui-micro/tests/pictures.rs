//! #ARC-134: pictures: what a surface wants, what is painted until one is
//! ready, when it is, and when it won't come.

use eui_micro::assets::Assets;
use eui_micro::display::{Op, Rect};
use eui_micro::{fixtures, wire, MicroSurface, Picture, ScreenSpec, Tap, Wanted};
use serde_json::{json, Value};

const CAT: &str = "https://example.com/cat.png";

fn image(id: &str, src: &str, edge: u32) -> Value {
    json!({"id": id, "component": "Image", "props": {"src": src, "alt": "A cat"}, "style": {"width": edge, "height": edge, "flexShrink": 0}})
}

fn screen(node: &Value) -> MicroSurface {
    let mut s = fixtures::screen(Assets::embedded(), node);
    s.set_pictures(true);
    s
}

fn ops(s: &mut MicroSurface) -> Vec<Op> {
    s.display_list(0.0).items.into_iter().map(|i| i.op).collect()
}

fn texts(ops: &[Op]) -> Vec<&str> {
    ops.iter().filter_map(|o| if let Op::Text { text, .. } = o { Some(text.as_str()) } else { None }).collect()
}

#[test]
fn a_screen_that_paints_no_pictures_shows_the_description() {
    let mut s = fixtures::screen(Assets::embedded(), &image("i", CAT, 164));
    s.set_picture(CAT, 328, 328, Picture::Ready(7));
    let ops = ops(&mut s);
    assert_eq!(texts(&ops), ["A cat"]);
    assert_eq!(ops.len(), 1, "{ops:?}");
    assert!(s.wanted().is_empty());
}

#[test]
fn a_picture_is_wanted_then_painted_with_a_diff() {
    let mut s = screen(&image("i", CAT, 164));
    let first = s.frame(0.0);
    assert!(first.iter().all(|m| wire::decode(m).unwrap().key));
    assert_eq!(s.wanted(), [Wanted { src: CAT.into(), w: 328, h: 328, r: 0 }]);
    let quiet = ops(&mut s);
    assert!(matches!(quiet[..], [Op::Fill { rect: Rect { w: 328, h: 328, .. }, .. }]), "{quiet:?}");
    assert!(s.frame(0.0).is_empty(), "nothing changed yet");
    assert!(!s.animates());

    s.set_picture(CAT, 328, 328, Picture::Ready(0xefbe_adde));
    let diff = s.frame(0.0);
    let m = wire::decode(&diff[0]).unwrap();
    assert!(!m.key && diff.len() == 1);
    assert_eq!(m.patches[0].rect, Rect::new(69, 69, 328, 328));
    assert!(matches!(m.patches[0].ops.last(), Some(wire::WireOp::Draw(Op::Image { pic: 0xefbe_adde, r: 0, .. }))));
    assert_eq!(wire::encode(&m), diff[0]);

    s.set_picture(CAT, 328, 328, Picture::Failed);
    assert_eq!(texts(&ops(&mut s)), ["A cat"]);
    assert_eq!(s.wanted().len(), 1, "a failed one is still the surface's");
}

/// The two shapes the guide names: a square in the safe area, and a circle
/// that is the whole screen.
#[test]
fn a_picture_can_cover_the_round_screen() {
    let node = json!({"id": "i", "component": "Image", "props": {"src": CAT, "alt": "A cat on the roof", "aspectRatio": 1}});
    let mut s = screen(&node);
    s.set_picture(CAT, 466, 466, Picture::Ready(1));
    let full = ops(&mut s);
    assert_eq!(full.last(), Some(&Op::Image { rect: Rect::new(0, 0, 466, 466), r: 233, pic: 1 }));
    for op in &full {
        assert!(eui_micro::render::on_screen(Assets::embedded(), ScreenSpec::DEFAULT, op), "{op:?}");
    }
    // Its description stays inside the circle.
    s.set_picture(CAT, 466, 466, Picture::Failed);
    let words = ops(&mut s);
    assert_eq!(texts(&words).join(" "), "A cat on the roof");
    for op in &words {
        assert!(eui_micro::render::on_screen(Assets::embedded(), ScreenSpec::DEFAULT, op), "{op:?}");
    }
    // Square corners there are cut off.
    assert!(!ScreenSpec::DEFAULT.shows_rounded(&Rect::new(0, 0, 466, 466), 100));
}

#[test]
fn at_most_four_pictures_and_one_screenful() {
    let row = |n: usize, edge: u32| {
        let children: Vec<Value> = (0..n).map(|i| image(&format!("i{i}"), &format!("{CAT}?{i}"), edge)).collect();
        json!({"id": "root", "component": "Stack", "props": {"direction": "horizontal"}, "children": children})
    };
    let mut s = screen(&row(5, 20));
    let five = ops(&mut s);
    assert_eq!(s.wanted().len(), 4);
    assert_eq!(five.iter().filter(|o| matches!(o, Op::Fill { .. })).count(), 4);
    // Together a little more than the screen has.
    let wide = |id: &str, height: u32| {
        let src = format!("{CAT}?{id}");
        json!({"id": id, "component": "Image", "props": {"src": src, "alt": "A cat"}, "style": {"width": 233, "height": height, "flexShrink": 0}})
    };
    let mut s = screen(&json!({"id": "root", "component": "Stack", "children": [wide("a", 100), wide("b", 135)]}));
    let two = ops(&mut s);
    assert_eq!(s.wanted().len(), 1);
    assert_eq!(texts(&two), ["A cat"]);
    // An oversized one is none.
    let mut s = screen(&image("a", CAT, 234));
    ops(&mut s);
    assert!(s.wanted().is_empty());
}

#[test]
fn the_same_picture_twice_is_wanted_once_per_size() {
    let node = json!({"id": "root", "component": "Stack", "children": [image("a", CAT, 40), image("b", CAT, 40), image("c", CAT, 20)]});
    let mut s = screen(&node);
    ops(&mut s);
    assert_eq!(s.wanted().iter().map(|w| w.w).collect::<Vec<_>>(), [80, 40]);
    s.set_picture(CAT, 80, 80, Picture::Ready(9));
    assert_eq!(ops(&mut s).iter().filter(|o| matches!(o, Op::Image { pic: 9, .. })).count(), 2);
}

#[test]
fn without_a_source_or_with_a_tiny_place_it_is_text_or_nothing() {
    let mut s = screen(&json!({"id": "i", "component": "Image", "props": {"alt": "No source"}, "style": {"width": 100, "height": 60}}));
    assert_eq!(texts(&ops(&mut s)), ["No source"]);
    assert!(s.wanted().is_empty());
    s = screen(&json!({"id": "root", "component": "Stack", "children": [image("i", CAT, 4)]}));
    s.set_picture(CAT, 8, 8, Picture::Failed);
    assert_eq!(ops(&mut s), [], "{:?}", s.wanted());
    // A long one keeps to its box and ends with an ellipsis.
    let long = "A very long description of a picture that does not fit ".repeat(8);
    let mut s = fixtures::screen(Assets::embedded(), &json!({"id": "i", "component": "Image", "props": {"src": CAT, "alt": long}, "style": {"width": 120, "height": 80}}));
    let list = s.display_list(0.0);
    let own = Rect::new(113, 153, 240, 160);
    assert!(list.items.iter().all(|i| i.bounds.inflate(-3).intersect(&own) == i.bounds.inflate(-3)), "{list:?}");
    assert!(matches!(&list.items.last().unwrap().op, Op::Text { text, .. } if text.ends_with('…')));
}

/// A picture that arrives in a button makes no tap on it stale.
#[test]
fn a_picture_that_arrives_makes_no_tap_stale() {
    let mut row = json!({"id": "r", "component": "Stack", "children": [image("i", CAT, 60)]});
    row["on"] = json!({"press": {"event": {"name": "reply", "context": {"text": "Cat"}}}});
    let mut s = screen(&json!({"id": "root", "component": "Stack", "children": [row]}));
    s.set_input(std::num::NonZeroU32::new(5));
    let first = wire::decode(&s.frame(0.0)[0]).unwrap();
    assert_eq!(first.input.expect("a table").elements.len(), 1);
    s.set_picture(CAT, 120, 120, Picture::Ready(3));
    let next = s.frame(0.0);
    assert!(wire::decode(&next[0]).unwrap().input.is_none(), "the table didn't change");
    assert!(matches!(s.tap(5, first.frame, 0), Tap::Fired(_)));
}

#[test]
fn a_bad_image_op_is_refused() {
    let list = |w: i32, h: i32| {
        let item = eui_micro::display::Item { op: Op::Image { rect: Rect::new(-4, 0, w, h), r: 0, pic: u32::MAX }, clip: None, bounds: Rect::new(0, 0, 9, 9) };
        let list = eui_micro::display::DisplayList { items: vec![item], ..Default::default() };
        let m = wire::messages(&list, &[ScreenSpec::DEFAULT.rect()], true, 1, 1, wire::MAX_MESSAGE, None);
        (wire::decode(&wire::encode(&m[0])), m)
    };
    let (got, m) = list(466, 1);
    assert_eq!(got.unwrap(), m[0]);
    for (w, h) in [(467, 1), (1, 467), (0, 5), (5, -1)] {
        assert!(list(w, h).0.is_err(), "{w} × {h}");
    }
}

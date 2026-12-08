//! #EXP-2629: the vendored `gpui-pre-wgpu` redraws only the rectangles whose
//! primitives changed, each batch once per rectangle. The rectangles must
//! never overlap: an overlap draws its translucent primitives twice (a
//! skeleton's pulsing dots came out brighter than a full redraw on the GPU
//! rig, `EXP_REDRAW_CHECK=1`). They must also cover every change, and stay
//! few.

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use gpui_wgpu::damage_rects_for_tests as damage;

type Rect = (u32, u32, u32, u32);

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

fn covers(rects: &[Rect], r: &Rect) -> bool {
    // Every pixel of `r` lies in one of `rects` (cheap: corners and centre
    // are enough for axis-aligned unions of whole rectangles; checked per
    // pixel on the small cases).
    (r.0..r.0 + r.2).all(|x| (r.1..r.1 + r.3).all(|y| rects.iter().any(|q| x >= q.0 && x < q.0 + q.2 && y >= q.1 && y < q.1 + q.3)))
}

fn check(changed: &[Rect], w: i32, h: i32) {
    let rects = damage(changed, w, h).expect("a change redraws something");
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!overlap(a, b), "{a:?} and {b:?} overlap (from {changed:?})");
        }
    }
    for r in changed {
        assert!(covers(&rects, r), "{r:?} is not redrawn by {rects:?}");
    }
    assert!(rects.len() <= 6, "{} rectangles", rects.len());
}

#[test]
fn nothing_changed_redraws_nothing() {
    assert_eq!(damage(&[], 400, 300), None);
}

#[test]
fn far_apart_changes_stay_apart() {
    let rects = damage(&[(10, 10, 16, 16), (300, 200, 16, 16)], 400, 300).unwrap();
    assert_eq!(rects.len(), 2);
    check(&[(10, 10, 16, 16), (300, 200, 16, 16)], 400, 300);
}

/// The rig's case: a column of skeleton rows (two dots and two bars each)
/// pulsing, more rectangles than the cap: the cheapest merges grew over
/// rectangles kept apart before.
#[test]
fn merged_rectangles_never_overlap() {
    let mut changed = vec![];
    for row in 0..5u32 {
        let y = 40 + row * 40;
        changed.extend([(10, y, 10, 10), (30, y, 56, 8), (106, y, 10, 10), (126, y, 288, 8)]);
    }
    check(&changed, 500, 300);
}

#[test]
fn many_scattered_changes_stay_disjoint() {
    // A fixed pseudo-random walk (no rand dependency).
    let mut seed = 0x2629_u64;
    let mut next = |m: u32| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) as u32) % m
    };
    for _ in 0..300 {
        let n = 1 + next(40);
        let changed: Vec<Rect> = (0..n).map(|_| (next(380), next(280), 1 + next(30), 1 + next(30))).map(|(x, y, w, h)| (x, y, w.min(400 - x), h.min(300 - y))).collect();
        check(&changed, 400, 300);
    }
}

/// A scrolled list: hundreds of row-sized changes in one column. They
/// redraw as the column (one rectangle), not the whole window.
#[test]
fn a_scrolled_list_redraws_its_column() {
    let changed: Vec<Rect> = (0..300u32).flat_map(|row| [(20, 10 + row * 3, 120, 2), (150, 10 + row * 3, 30, 2)]).collect();
    let rects = damage(&changed, 1600, 1000).unwrap();
    assert_eq!(rects, vec![(20, 10, 160, 899)]);
    check(&changed, 1600, 1000);
}

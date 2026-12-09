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

mod load_switch {
    use gpui_wgpu::LoadSwitch;
    use std::time::{Duration, Instant};

    /// Feeds `series` (load per sample, `every` apart); the modes after each.
    fn run(series: &[f32], every: Duration) -> (Vec<bool>, u64) {
        let start = Instant::now();
        let mut switch = LoadSwitch::new(start);
        let modes = series.iter().enumerate().map(|(i, &load)| switch.update(start + every * i as u32, load)).collect();
        (modes, switch.switches())
    }

    const TICK: Duration = Duration::from_millis(250);

    fn seconds(load: f32, secs: f32) -> Vec<f32> {
        vec![load; (secs / 0.25) as usize]
    }

    #[test]
    fn an_idle_machine_keeps_partial_redraw() {
        let (modes, switches) = run(&seconds(0.3, 60.0), TICK);
        assert!(modes.iter().all(|full| !full));
        assert_eq!(switches, 0);
    }

    #[test]
    fn a_short_spike_changes_nothing() {
        let series = [seconds(0.2, 5.0), seconds(1.0, 0.5), seconds(0.2, 5.0)].concat();
        assert_eq!(run(&series, TICK).1, 0);
    }

    #[test]
    fn sustained_load_turns_whole_frames_on_within_a_second_and_off_after() {
        let series = [seconds(0.2, 5.0), seconds(0.95, 10.0), seconds(0.2, 12.0)].concat();
        let (modes, switches) = run(&series, TICK);
        let on = modes.iter().position(|full| *full).expect("whole frames under load");
        assert!(on >= 20 && on <= 20 + 4, "on at sample {on} (load from 20)");
        let off = modes[on..].iter().position(|full| !full).map(|k| k + on).expect("partial again");
        // Load ends at sample 60; leaving needs 8 s of quiet (32 samples).
        assert!(off >= 60 + 32 && off <= 60 + 36, "off at sample {off}");
        assert_eq!(switches, 2);
    }

    /// Hogs on and off every 2 s for a minute: one switch to whole frames,
    /// none back (each quiet gap is shorter than the leave delay).
    #[test]
    fn a_fluctuating_load_does_not_flap() {
        let series: Vec<f32> = (0..15).flat_map(|_| [seconds(1.0, 2.0), seconds(0.2, 2.0)].concat()).collect();
        let (_, switches) = run(&series, TICK);
        assert!(switches <= 1, "{switches} switches in a minute");
    }

    /// Hogs on and off every 6 s: still one switch (each quiet gap is
    /// shorter than the leave delay).
    #[test]
    fn six_second_swings_do_not_flap() {
        let series: Vec<f32> = (0..5).flat_map(|_| [seconds(1.0, 6.0), seconds(0.2, 6.0)].concat()).collect();
        assert!(run(&series, TICK).1 <= 1);
    }

    /// Hogs on and off every 15 s: modes follow, never faster than the
    /// minimum dwell.
    #[test]
    fn slow_swings_switch_at_most_once_per_dwell() {
        let series: Vec<f32> = (0..4).flat_map(|_| [seconds(1.0, 15.0), seconds(0.2, 15.0)].concat()).collect();
        let (modes, switches) = run(&series, TICK);
        assert!(switches >= 2, "follows the load: {switches}");
        let minute = 60.0 / 0.25;
        assert!(switches as f32 <= modes.len() as f32 / minute * 12.0, "{switches} switches");
        let mut last = None;
        for (i, w) in modes.windows(2).enumerate() {
            if w[0] != w[1] {
                if let Some(prev) = last {
                    assert!((i - prev) as f32 * 0.25 >= LoadSwitch::MIN_DWELL.as_secs_f32(), "switch {prev} → {i}");
                }
                last = Some(i);
            }
        }
    }

    #[test]
    fn cpu_lists_parse() {
        assert_eq!(gpui_wgpu::parse_cpu_list("0-3,8,10-11\n"), vec![0, 1, 2, 3, 8, 10, 11]);
        assert_eq!(gpui_wgpu::parse_cpu_list(""), Vec::<usize>::new());
    }
}

/// #EXP-2555: under CPU load a window redraws whole frames (an integrated
/// GPU stays clocked), except the frame answering a pointer move, a click or
/// a key; a wheel or scroll frame stays whole (partial slowed it, 6 → 12 ms).
#[test]
fn under_load_only_discrete_input_frames_stay_partial() {
    use gpui_wgpu::{whole_frame, FrameInput};
    for input in [FrameInput::None, FrameInput::Discrete, FrameInput::Scroll] {
        assert!(!whole_frame(false, input), "{input:?} idle: partial");
    }
    assert!(whole_frame(true, FrameInput::None), "an animation frame under load: whole");
    assert!(whole_frame(true, FrameInput::Scroll), "a wheel frame under load: whole");
    assert!(!whole_frame(true, FrameInput::Discrete), "a hover/click/key frame under load: partial");
}

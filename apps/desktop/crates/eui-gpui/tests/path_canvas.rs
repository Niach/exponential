//! #EXP-2555: the vendored `gpui-pre-wgpu` rasterizes a path batch into a
//! canvas the size of what the batch shows, not into a frame-sized 4x MSAA
//! texture: upstream cleared and resolved the whole frame's worth per batch
//! (two batches = ~1.4 ms of GPU on the Intel rig, on every frame, a hover's
//! included). The canvas must hold every pixel of the batch the frame
//! redraws (or the frame loses icon pixels) and nothing the frame keeps.

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use gpui_wgpu::path_canvas_for_tests as canvas;

#[test]
fn a_full_frame_rasterizes_the_paths_bounds_in_whole_pixels() {
    assert_eq!(
        canvas(&[(10.5, 20.25, 16.0, 16.0), (300.0, 40.0, 24.0, 8.5)], None, 1600, 1000),
        Some((10, 20, 314, 29))
    );
}

#[test]
fn the_canvas_stays_inside_the_target() {
    assert_eq!(canvas(&[(-8.0, 990.0, 32.0, 32.0)], None, 1600, 1000), Some((0, 990, 24, 10)));
}

#[test]
fn a_batch_outside_the_redrawn_rectangles_is_skipped() {
    // The rail's icons while a row of the list changes.
    let rail = [(12.0, 100.0, 16.0, 16.0), (12.0, 140.0, 16.0, 16.0)];
    assert_eq!(canvas(&rail, Some(&[(400, 300, 900, 32)]), 1600, 1000), None);
}

#[test]
fn a_hover_rasterizes_only_the_hovered_icon() {
    // Icons down the whole window; the hover redraws one row.
    let icons: Vec<_> = (0..30).map(|i| (420.0, 20.0 + 32.0 * i as f32, 16.0, 16.0)).collect();
    let got = canvas(&icons, Some(&[(400, 308, 900, 32)]), 1600, 1000).expect("the row's icon shows");
    assert_eq!(got, (420, 308, 16, 16));
    assert!(got.2 * got.3 * 100 < 1600 * 1000, "{got:?} is not a sliver of the frame");
}

#[test]
fn the_canvas_covers_every_redrawn_pixel_of_the_batch() {
    let paths = [(30.0, 30.0, 100.0, 100.0), (500.0, 400.0, 40.0, 40.0), (900.0, 10.0, 10.0, 10.0)];
    let redrawn = [(0, 0, 60, 60), (510, 380, 200, 30), (700, 700, 50, 50)];
    let (cx, cy, cw, ch) = canvas(&paths, Some(&redrawn), 1600, 1000).expect("two paths show");
    for &(px, py, pw, ph) in &paths {
        for &(rx, ry, rw, rh) in &redrawn {
            let (x0, y0) = (px.max(rx as f32), py.max(ry as f32));
            let (x1, y1) = ((px + pw).min((rx + rw) as f32), (py + ph).min((ry + rh) as f32));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            assert!(
                cx as f32 <= x0 && cy as f32 <= y0 && x1 <= (cx + cw) as f32 && y1 <= (cy + ch) as f32,
                "{:?} is outside the canvas {:?}",
                (x0, y0, x1, y1),
                (cx, cy, cw, ch)
            );
        }
    }
    // Nothing of the third path or the third rectangle widens it.
    assert_eq!((cx, cy, cw, ch), (30, 30, 510, 380));
}

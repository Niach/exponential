//! #EXP-1629: the settings SHELL in every state: the detail column (the
//! header over a pane, wide and narrow, a skeleton). #EXP-2549: the nav is
//! the Settings dialog's now.
use super::*;
use gpui::App;
use crate::settings::shell::{pane_of, DetailShell, PaneBuild};

fn frames(window: gpui::AnyWindowHandle, cx: &mut gpui::HeadlessAppContext) {
    for _ in 0..6 {
        draw(window, cx);
        cx.run_until_parked();
    }
    std::thread::sleep(std::time::Duration::from_millis(600));
    for _ in 0..3 {
        draw(window, cx);
        cx.run_until_parked();
    }
}

/// Save `window`'s frame as `name` (and diff it against
/// `EXP_SETTINGS_BEFORE`'s).
fn save(name: &str, window: gpui::AnyWindowHandle, cx: &mut gpui::HeadlessAppContext) {
    let Some(dir) = std::env::var_os("EXP_SETTINGS_SHOTS") else { return };
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join(format!("{name}.png"))).expect("the PNG");
    if let Some(before) = std::env::var_os("EXP_SETTINGS_BEFORE") {
        let before = image::open(std::path::Path::new(&before).join(format!("{name}.png"))).expect("the earlier picture").to_rgba8();
        let after = image::RgbaImage::from_raw(shot.width(), shot.height(), shot.as_raw().to_vec()).expect("the frame's pixels");
        assert_eq!(before.dimensions(), after.dimensions());
        let mut diff = after.clone();
        let (mut count, mut bounds, mut worst) = (0u32, (u32::MAX, u32::MAX, 0u32, 0u32), 0u8);
        for (x, y, pixel) in diff.enumerate_pixels_mut() {
            let a = before.get_pixel(x, y);
            if a == pixel {
                pixel.0 = [pixel.0[0] / 3, pixel.0[1] / 3, pixel.0[2] / 3, 255];
                continue;
            }
            worst = worst.max((0..3).map(|c| a.0[c].abs_diff(pixel.0[c])).max().unwrap_or(0));
            count += 1;
            bounds = (bounds.0.min(x), bounds.1.min(y), bounds.2.max(x), bounds.3.max(y));
            pixel.0 = [255, 0, 0, 255];
        }
        eprintln!("{name}: {count} pixels differ (worst level {worst}), within {bounds:?}");
        diff.save(std::path::Path::new(&dir).join(format!("{name}.diff.png"))).expect("the diff");
    }
}

fn app_cx() -> gpui::HeadlessAppContext {
    let mut cx = headless();
    cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
    });
    cx
}

// ---------------------------------------------------------------------------
// The detail column
// ---------------------------------------------------------------------------

struct DetailFrame {
    shell: DetailShell,
    pane: PaneBuild,
}

impl Render for DetailFrame {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DetailFrame").entered();
        let column = self.shell.render("settings-detail-shot".into(), Default::default(), self.pane.clone(), window, cx);
        div().size_full().bg(cx.theme().background).child(column)
    }
}

/// The column at `width` × 800 showing the pane `build` makes.
fn shoot_detail(name: &str, width: f32, build: impl FnOnce(&mut Window, &mut App) -> PaneBuild + 'static) {
    if std::env::var_os("EXP_SETTINGS_SHOTS").is_none() {
        return;
    }
    let mut cx = app_cx();
    let handle = cx
        .open_window(size(px(width), px(800.)), |window: &mut Window, cx| {
            let pane = build(window, cx);
            let shell = DetailShell::new(window, cx);
            let view = cx.new(|_| DetailFrame { shell, pane });
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    frames(window, &mut cx);
    save(name, window, &mut cx);
    std::mem::forget(cx);
}

fn sessions(window: &mut Window, cx: &mut App) -> PaneBuild {
    let pane = cx.new(|cx| SessionsPane::for_shots(window, cx));
    pane.update(cx, |pane, cx| pane.show(Some(30), cx));
    pane_of(&pane)
}

#[test]
#[ignore]
fn settings_shell_detail_sessions() {
    shoot_detail("shell-detail-sessions", 1100., sessions);
}

#[test]
#[ignore]
fn settings_shell_detail_narrow() {
    shoot_detail("shell-detail-narrow", 640., sessions);
}

#[test]
#[ignore]
fn settings_shell_detail_about() {
    shoot_detail("shell-detail-about", 1100., |window, cx| pane_of(&cx.new(|cx| AboutPane::for_shots(window, cx))));
}

#[test]
#[ignore]
fn settings_shell_detail_skeleton() {
    shoot_detail("shell-detail-skeleton", 1100., |_, _| std::rc::Rc::new(|_, cx| crate::settings::settings_skeleton("shot-skeleton", cx)));
}

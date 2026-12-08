//! #EXP-2624: the Settings DIALOG itself (the genUI panel frame over the
//! scrim) at a window size, judged by its frame: it grows with the window
//! (`eui_core::surface::panel_frame`). `EXP_SETTINGS_WINDOW=<w>x<h>` (window
//! points, default 1440x960) names the window.
use super::*;
use gpui::AppContext as _;
use serde_json::json;

struct Backdrop {
    dialog: gpui::Entity<crate::settings::dialog::SettingsDialog>,
}

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().relative().bg(cx.theme().background).child(div().absolute().inset_0().child(self.dialog.clone()))
    }
}

fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &gpui::Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut gpui::App) {
    collection.update(cx, |c, cx| {
        for row in rows.as_array().expect("rows") {
            let row: T = serde_json::from_value(row.clone()).expect("a store row");
            c.seed(row.key(), row);
        }
        cx.notify();
    });
}

#[test]
#[ignore]
fn settings_dialog_frame() {
    let Some(dir) = std::env::var_os("EXP_SETTINGS_SHOTS") else { return };
    let window_size = std::env::var("EXP_SETTINGS_WINDOW").unwrap_or_else(|_| "1440x960".into());
    let (w, h) = window_size.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))).expect("EXP_SETTINGS_WINDOW = <w>x<h>");
    let mut cx = headless();
    cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Exponential", "slug": "exponential"}, {"id": "t2", "name": "Acme", "slug": "acme"}]), cx);
    });
    let handle = cx
        .open_window(size(px(w), px(h)), |window: &mut Window, cx| {
            let dialog = cx.new(|cx| crate::settings::dialog::SettingsDialog::new(window, cx));
            let view = cx.new(|_| Backdrop { dialog });
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    cx.update_window(window, |_, window, cx| crate::navigation::open_settings(window, cx, None)).expect("open");
    for _ in 0..8 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    std::thread::sleep(std::time::Duration::from_millis(600));
    for _ in 0..3 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join(format!("dialog-frame-{window_size}.png"))).expect("the PNG");
    std::mem::forget(cx);
}

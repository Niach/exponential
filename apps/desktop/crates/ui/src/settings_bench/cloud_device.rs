//! #EXP-2369: the cloud device drawn HEADLESS — the `cloud-device` specimen
//! (create, progress and queued cards, the device page top and the limit
//! state) and the device page top alone. `EXP_SETTINGS_SHOTS=<dir> cargo
//! test -p ui --release -- --ignored settings_cloud_device --nocapture`.
use super::*;

use domain::cloud_device::CLOUD_DEVICE;

struct Specimen;

impl Render for Specimen {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().bg(cx.theme().background).p(px(24.)).child(crate::specimens::entries::cloud_device::render(window, cx))
    }
}

struct Page;

impl Render for Page {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let view = CLOUD_DEVICE.specimen.page.clone().expect("the page specimen");
        div()
            .size_full()
            .bg(cx.theme().background)
            .p(px(24.))
            .child(crate::controls::web_rem(crate::specimens::entries::cloud_device::page("page", &view, true, cx)))
    }
}

pub(super) fn shoot<V: Render + 'static>(name: &str, size_px: (f32, f32), build: impl FnOnce() -> V + 'static) {
    let Some(dir) = std::env::var_os("EXP_SETTINGS_SHOTS") else { return };
    let mut cx = headless();
    cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
    });
    let handle = cx
        .open_window(size(px(size_px.0), px(size_px.1)), |window: &mut Window, cx| {
            let view = cx.new(|_| build());
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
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
    shot.save(std::path::Path::new(&dir).join(format!("{name}.png"))).expect("the PNG");
    std::mem::forget(cx);
}

#[test]
#[ignore]
fn settings_cloud_device() {
    shoot("cloud-device", (1180., 1640.), || Specimen);
    shoot("cloud-device-page", (700., 560.), || Page);
}

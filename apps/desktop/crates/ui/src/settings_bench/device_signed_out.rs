//! #EXP-2873: the `device-signed-out` specimen drawn HEADLESS.
//! `EXP_SETTINGS_SHOTS=<dir> cargo test -p ui --release -- --ignored
//! settings_device_signed_out --nocapture`.
use super::*;

struct Specimen;

impl Render for Specimen {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().bg(cx.theme().background).p(px(24.)).child(crate::specimens::entries::device_signed_out::render(window, cx))
    }
}

#[test]
#[ignore]
fn settings_device_signed_out() {
    super::cloud_device::shoot("device-signed-out", (816., 760.), || Specimen);
}

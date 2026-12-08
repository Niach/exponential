//! #EXP-2248: `device-models` — a device's MODELS BLOCK over
//! device-models.json `cases`: This device › Models of the IDE's own voice
//! device (every voice model in use, the reveal beside the storage meter),
//! then another
//! device's section mid-download (speech downloading, speech to text
//! waiting). The REAL section ([`crate::device_models::ModelsSection`]),
//! writes kept local.

use gpui::{div, px, App, Div, ParentElement as _, SharedString, Styled as _, Window};

pub(crate) const ID: &str = "device-models";
pub(crate) const OWNER: &str = "EXP-2248";

const CASES: [&str; 2] = [
    "the IDE's own voice device: every voice model in use, reveal only",
    "first download: speech downloading, speech to text waiting",
];

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let mut column = div().w_full().max_w(px(640.)).flex().flex_col().gap_6();
    for (index, case) in CASES.iter().enumerate() {
        let key = format!("specimen-device-models-{index}");
        let section = window.use_keyed_state(SharedString::from(key.clone()), cx, |window, cx| {
            let mut section = crate::device_models::ModelsSection::new(&key, window, cx);
            if let Some(source) = crate::device_models::specimen_source(case) {
                section.set_source(source, cx);
            }
            section
        });
        column = column.child(section);
    }
    column
}

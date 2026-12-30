//! #EXP-2248: `device-models` — a device's MODELS BLOCK over
//! device-models.json `cases`: This device › Models of the IDE's own voice
//! device (every voice model in use, the reveal beside the storage meter),
//! then another
//! device's section mid-download (speech downloading, speech to text
//! waiting). The REAL section ([`crate::device_models::ModelsSection`]),
//! writes kept local. #EXP-2302: the owner's private UI generation models
//! pulled from their other devices (peer rows, the UI runtime), and the
//! genUI picker listing them (genui-model.json). #AOS-4: first the base
//! models a person can download.

use gpui::{div, px, App, Div, ParentElement as _, SharedString, Styled as _, Window};

pub(crate) const ID: &str = "device-models";
pub(crate) const OWNER: &str = "EXP-2248";

const CASES: [&str; 4] = [
    "#AOS-4: the plain base models on the device itself: one downloads, the other waits for its Download",
    "private UI models on the owner's other devices: peer rows, Download from an online source",
    "the UI runtime downloading next to an imported model, on the device itself",
    "first download: speech downloading, speech to text waiting",
];

/// genui-model.json: the picker listing the peer models.
const GENUI_CASE: &str = "the owner's other devices' private models: listed, Download in Models until pulled";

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
    let genui = window.use_keyed_state(SharedString::from("specimen-device-models-genui"), cx, |window, cx| {
        let on_action: std::rc::Rc<dyn Fn(eui_gpui::host::ActionEvent, &mut App)> = std::rc::Rc::new(|_, _| {});
        crate::ci_run::mount("specimen-device-models-genui", on_action, window, cx)
    });
    let genui = genui.read(cx).clone();
    if let Some(case) = domain::genui_model::GENUI_MODEL["cases"].as_array().and_then(|cases| cases.iter().find(|c| c["name"].as_str() == Some(GENUI_CASE))) {
        if let Ok(ctx) = serde_json::from_value::<domain::genui_model::Context>(case["ctx"].clone()) {
            let tree = crate::device_settings::genui_tree(&domain::genui_model::genui_model_view(&ctx));
            let mut last = serde_json::Value::Null;
            crate::ci_run::show(&genui, &mut last, tree, cx);
        }
    }
    column.child(genui)
}

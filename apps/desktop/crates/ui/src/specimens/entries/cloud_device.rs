//! #EXP-2369: `cloud-device` — the cloud device's pieces, web's
//! `?dev=cloud-device` in the same order, each the REAL component fed by
//! the seam with the fixture's `specimen` views: (a) the create card, (b)
//! the progress card, (c) the queued card, then #EXP-2372's cloning
//! progress and first-prompt cards, (d) the device page top (header,
//! the gear menu's rows, Usage), (e) the limit state (Suspended, the Alert,
//! Usage).

use gpui::prelude::FluentBuilder as _;
use gpui::{div, px, App, Div, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme as _};

use domain::cloud_device::CLOUD_DEVICE;
use domain::rows::DeviceRow;

use crate::cloud_device::{CloudCard, CloudDeviceView};

pub(crate) const ID: &str = "cloud-device";
pub(crate) const OWNER: &str = "EXP-2369";

/// The cards' column (the Add device dialog's width).
const CARDS_W: f32 = 460.;
/// The page column.
const PAGE_W: f32 = 600.;
/// The specimen device's version (sample data, as the web specimen's).
const VERSION: &str = "0.14.22";

fn caption(text: &str, cx: &App) -> Div {
    div().px_1().pb_1().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(text.to_string()))
}

fn card(key: &str, view: Option<CloudDeviceView>, window: &mut Window, cx: &mut App) -> gpui::Entity<CloudCard> {
    let id = format!("specimen-cloud-{key}");
    window.use_keyed_state(SharedString::from(id.clone()), cx, move |_, _| CloudCard::specimen(&id, view))
}

/// #EXP-2372: the `firstPrompt` card (remote = `specimen.starterRemote`).
fn first_prompt_card(view: Option<CloudDeviceView>, window: &mut Window, cx: &mut App) -> gpui::Entity<CloudCard> {
    let id = "specimen-cloud-first-prompt".to_string();
    window.use_keyed_state(SharedString::from(id.clone()), cx, move |_, _| CloudCard::specimen_first_prompt(&id, view))
}

/// The cloud device's synced row as the specimen shows it.
fn row() -> DeviceRow {
    serde_json::from_value(serde_json::json!({
        "id": "specimen-cloud",
        "kind": "cloud",
        "label": CLOUD_DEVICE.copy.title,
        "version": VERSION,
    }))
    .expect("a device row")
}

/// The device page's top for `view`: the header, then `menu` (the gear
/// menu's rows) and the page's cloud block.
pub(crate) fn page(key: &str, view: &CloudDeviceView, menu: bool, cx: &mut App) -> Div {
    let row = row();
    let header = crate::device_page::render_header(Some(&row), CLOUD_DEVICE.copy.title.clone().into(), false, true, Some(view), cx);
    v_flex()
        .w(px(PAGE_W))
        .gap_4()
        .child(header)
        .when(menu, |this| this.child(h_flex().w_full().justify_end().child(crate::cloud_device::menu_rows(view, cx))))
        .child(crate::cloud_device::page_sections(&format!("specimen-cloud-{key}"), view, None, cx))
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let sp = &CLOUD_DEVICE.specimen;
    let cards = v_flex()
        .w(px(CARDS_W))
        .gap_2()
        .child(caption("create", cx))
        .child(card("create", sp.create.clone(), window, cx))
        .child(caption("progress", cx))
        .child(card("progress", sp.progress.clone(), window, cx))
        .child(caption("queued", cx))
        .child(card("queued", sp.queued.clone(), window, cx))
        .child(caption("cloning", cx))
        .child(card("cloning", sp.cloning.clone(), window, cx))
        .child(caption("firstPrompt", cx))
        .child(first_prompt_card(sp.first_prompt.clone(), window, cx));
    let mut pages = v_flex().w(px(PAGE_W)).gap_2();
    if let Some(view) = sp.page.as_ref() {
        pages = pages.child(caption("page", cx)).child(page("page", view, true, cx));
    }
    if let Some(view) = sp.limit.as_ref() {
        pages = pages.child(div().h(px(16.))).child(caption("limit", cx)).child(page("limit", view, false, cx));
    }
    h_flex().items_start().gap_8().child(cards).child(crate::controls::web_rem(pages))
}

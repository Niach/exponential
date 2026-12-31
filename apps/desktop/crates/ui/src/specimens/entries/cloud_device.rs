//! #EXP-2369: `cloud-device` — the cloud device's pieces, web's
//! `?dev=cloud-device` in the same order, each the REAL component fed by
//! the seam with the fixture's `specimen` views: (a) the create card, (b)
//! the progress card, (c) the queued card, then #EXP-2372's cloning
//! progress and first-prompt cards, (d) the device page top (header,
//! the gear menu's rows, Usage), (e) the limit state (Suspended, the Alert,
//! Usage), (f) the same Alert at a session (the dock's limit slot over the
//! composer, `sessionAlert`) and (g) the Suspended device as a Devices card
//! (`devicePresence`: its state badge, never Offline, not dimmed).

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

/// #EXP-2502: the cloud section has no frame of its own; here each sits in
/// the card that hosts it (the team-setup step card, the Add device dialog).
fn host(card: gpui::Entity<CloudCard>) -> Div {
    crate::surface::glass_card().p_4().child(card)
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

/// (f) the dock's limit Alert for a session on the `limit` device (inert:
/// no session behind it, no account to switch).
fn session_alert(view: &CloudDeviceView, cx: &App) -> Option<gpui::AnyElement> {
    let state = domain::cloud_device::session_alert(Some((view.tier.as_str(), view.active_seconds, view.period_end.as_str())), false);
    debug_assert!(state.send_disabled);
    let alert = view.limit_alert()?;
    let actions = alert.actions.into_iter().map(|action| (action.key, action.label)).collect();
    Some(crate::weekly_usage::dock_limit_alert(crate::cloud_device::LIMIT_TEST_ID, alert.title, None, actions, None, cx))
}

/// (g) the `limit` device as the Devices page draws it.
fn list_card(view: &CloudDeviceView, cx: &App) -> gpui::AnyElement {
    let row = row();
    let presence = domain::cloud_device::device_presence(false, Some((view.state.as_str(), view.queued)));
    let device = crate::machines::DeviceCard {
        row_id: row.id.clone(),
        device_id: row.id.clone(),
        label: CLOUD_DEVICE.copy.title.clone().into(),
        server: true,
        icon: Some(crate::cloud_device::kind_glyph_name().to_string()),
        online: presence.online,
        signed_out: false,
        cloud_badge: presence.badge,
        own: false,
        mine: true,
        owner_tooltip: None,
        shared_team_ids: Vec::new(),
        shared: false,
        sandbox: None,
        saturated: None,
        is_default: false,
        version: Some(VERSION.into()),
        update_requested: false,
        update_blocked: false,
        last_seen_at: None,
        agents: vec!["claude".into()],
        unauthed_agents: Vec::new(),
        logins: Vec::new(),
        accounts_reported: true,
    };
    crate::machines::device_card(
        crate::machines::DeviceCardProps {
            index: 0,
            device,
            latest: None,
            login_flags: Vec::new(),
            update_line: None,
            no_account: false,
            inert: true,
            open_login: None,
            on_toggle_login: None,
            accounts_expanded: false,
            on_expand_accounts: None,
            on_drop_share: None,
        },
        cx,
    )
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let sp = &CLOUD_DEVICE.specimen;
    let cards = v_flex()
        .w(px(CARDS_W))
        .gap_2()
        .child(caption("create", cx))
        .child(host(card("create", sp.create.clone(), window, cx)))
        .child(caption("progress", cx))
        .child(host(card("progress", sp.progress.clone(), window, cx)))
        .child(caption("queued", cx))
        .child(host(card("queued", sp.queued.clone(), window, cx)))
        .child(caption("cloning", cx))
        .child(host(card("cloning", sp.cloning.clone(), window, cx)))
        .child(caption("firstPrompt", cx))
        .child(host(first_prompt_card(sp.first_prompt.clone(), window, cx)));
    let mut pages = v_flex().w(px(PAGE_W)).gap_2();
    if let Some(view) = sp.page.as_ref() {
        pages = pages.child(caption("page", cx)).child(page("page", view, true, cx));
    }
    if let Some(view) = sp.limit.as_ref() {
        pages = pages.child(div().h(px(16.))).child(caption("limit", cx)).child(page("limit", view, false, cx));
        if let Some(alert) = session_alert(view, cx) {
            pages = pages.child(div().h(px(16.))).child(caption("session", cx)).child(alert);
        }
        pages = pages.child(div().h(px(16.))).child(caption("list", cx)).child(div().w(px(CARDS_W)).child(list_card(view, cx)));
    }
    h_flex().items_start().gap_8().child(cards).child(crate::controls::web_rem(pages))
}

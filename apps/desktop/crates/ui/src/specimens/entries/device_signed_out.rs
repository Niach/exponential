//! #EXP-2873: `device-signed-out` (devices-list.json `signedOut`), web's
//! `?dev=device-signed-out` in the same order: the device page's top for a
//! server, a desktop app and a cloud device, then the own and a teammate's
//! device card.

use gpui::{div, px, App, Div, ParentElement as _, Styled as _, Window};
use gpui_component::{h_flex, v_flex};

use domain::cloud_device::CLOUD_DEVICE;
use domain::rows::DeviceRow;

use crate::cloud_device::CloudDeviceView;

pub(crate) const ID: &str = "device-signed-out";
pub(crate) const OWNER: &str = "EXP-2873";

/// The page column.
const PAGE_W: f32 = 768.;
const ORIGIN: &str = "https://app.exponential.at";
const ME: &str = "me";

fn row(id: &str, user: &str, label: &str, kind: &str) -> DeviceRow {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "user_id": user,
        "device_id": id,
        "label": label,
        "kind": kind,
        "version": "0.14.226",
        "agents": ["claude"],
        "agent_accounts": {"claude": {"signedIn": true, "checkedAt": "", "profiles": [
            {"id": "a", "signedIn": true, "checkedAt": "", "active": true, "email": "anna@example.com", "health": "ok"}
        ]}},
        "last_seen_at": "2026-12-29T11:00:00Z",
        "signed_out": true,
    }))
    .expect("a device row")
}

fn page(row: &DeviceRow, cloud: Option<&CloudDeviceView>, window: &mut Window, cx: &mut App) -> Div {
    let title = row.label.clone().unwrap_or_default().into();
    let header = crate::device_page::render_header(Some(row), title, false, true, cloud, cx);
    let alert = crate::device_signed_out::alert(&format!("specimen-{}", row.id), row, cloud, ORIGIN, window, cx);
    v_flex().w_full().min_w_0().gap_4().child(header).child(alert)
}

fn card(index: usize, row: &DeviceRow, cx: &App) -> gpui::AnyElement {
    let logins = crate::usage_bar::agent_profile_usage_rows(std::slice::from_ref(row), ME, |_| false);
    let open_login = logins.first().map(|login| login.key.clone());
    let device = crate::machines::DeviceCard {
        row_id: row.id.clone(),
        device_id: row.id.clone(),
        label: row.label.clone().unwrap_or_default().into(),
        server: row.is_server(),
        icon: None,
        online: false,
        signed_out: row.is_signed_out(),
        cloud_badge: None,
        own: false,
        mine: row.user_id.as_deref() == Some(ME),
        owner_tooltip: None,
        shared_team_ids: Vec::new(),
        shared: false,
        sandbox: None,
        saturated: None,
        is_default: false,
        version: row.version.clone(),
        update_requested: false,
        update_blocked: false,
        last_seen_at: row.last_seen_at.clone(),
        agents: row.agent_ids(),
        unauthed_agents: Vec::new(),
        logins,
        accounts_reported: true,
    };
    crate::machines::device_card(
        crate::machines::DeviceCardProps {
            index,
            login_flags: vec![None; device.logins.len()],
            device,
            latest: None,
            update_line: None,
            no_account: false,
            inert: true,
            open_login,
            on_toggle_login: None,
            accounts_expanded: false,
            on_expand_accounts: None,
            on_drop_share: None,
        },
        cx,
    )
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let server = row("specimen-server", ME, "Build server", "server");
    let laptop = row("specimen-laptop", ME, "Laptop", "desktop");
    let cloud = row("specimen-cloud", ME, "Cloud device", "server");
    let team = row("specimen-team", "other", "Team server", "server");
    let column = v_flex()
        .w(px(PAGE_W))
        .gap_10()
        .child(page(&server, None, window, cx))
        .child(page(&laptop, None, window, cx))
        .child(page(&cloud, CLOUD_DEVICE.specimen.page.as_ref(), window, cx))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap_3()
                .child(div().flex_1().min_w_0().child(card(0, &server, cx)))
                .child(div().flex_1().min_w_0().child(card(1, &team, cx))),
        );
    div().child(crate::controls::web_rem(column))
}

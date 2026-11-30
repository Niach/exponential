//! #EXP-2231: `device-sandbox` — the sandbox for shared team devices, web's
//! `?dev=device-sandbox` state for state: the REAL Sandbox group
//! ([`crate::device_sandbox::SandboxSection`], writes kept local) as the
//! owner sees it on, with a refused host, unavailable and off; a team
//! owner's on switch; a member's view; THE three tags; a sandboxed
//! session's header chip. Captions = the fixture's case names.

use gpui::{div, px, App, Div, Entity, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme as _};

use domain::device_sandbox::{sandbox_badge, DEVICE_SANDBOX_FIXTURE};

use crate::device_sandbox::{sandbox_tag, session_chip, SandboxInput, SandboxSection};

pub(crate) const ID: &str = "device-sandbox";
pub(crate) const OWNER: &str = "EXP-2231";

/// One column's width (web's `max-w-5xl` grid of two).
const WIDTH: f32 = 470.;

const HOSTS: [&str; 2] = ["registry.lan:5000", "192.168.1.20:5432"];

fn name(cases: &str, pick: impl Fn(&serde_json::Value) -> bool) -> String {
    DEVICE_SANDBOX_FIXTURE[cases]
        .as_array()
        .and_then(|cases| cases.iter().find(|case| pick(case)))
        .and_then(|case| case["name"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn badge_case(ix: usize) -> String {
    DEVICE_SANDBOX_FIXTURE["badgeCases"][ix]["name"].as_str().unwrap_or_default().to_string()
}

fn caption(text: String, cx: &App) -> Div {
    div().px_1().pb_1().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(text))
}

/// One state of the group, kept across frames under `key`.
#[allow(clippy::too_many_arguments)]
fn group(key: &str, checked: bool, owner: bool, team_owner: bool, available: bool, hosts: &[&str], refused: bool, window: &mut Window, cx: &mut App) -> Entity<SandboxSection> {
    let input = SandboxInput {
        device_id: "specimen".into(),
        row_id: None,
        checked,
        badge: sandbox_badge(true, checked, available),
        hosts: hosts.iter().map(|host| host.to_string()).collect(),
        owner,
        team_owner,
        specimen: true,
        refused,
    };
    let section = window.use_keyed_state(SharedString::from(format!("specimen-sandbox-{key}")), cx, |window, cx| {
        SandboxSection::new(&format!("specimen-sandbox-{key}"), window, cx)
    });
    section.update(cx, |section, cx| section.set_input(input, cx));
    section
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let left = v_flex()
        .w(px(WIDTH))
        .gap_2()
        .child(caption(badge_case(1), cx))
        .child(group("on", true, true, false, true, &HOSTS, false, window, cx))
        .child(caption(name("hostCases", |case| case["expected"] == false), cx))
        .child(group("refused", true, true, false, true, &[], true, window, cx))
        .child(caption(badge_case(3), cx))
        .child(group("unavailable", true, true, false, false, &[], false, window, cx));
    let tags = h_flex()
        .flex_wrap()
        .gap_2()
        .px_4()
        .py_3()
        .children((1..4).filter_map(|ix| {
            let case = &DEVICE_SANDBOX_FIXTURE["badgeCases"][ix];
            sandbox_badge(case["shared"] == true, case["sandbox"] == true, case["available"] == true).map(|badge| sandbox_tag(badge, cx))
        }));
    let header = h_flex()
        .min_w_0()
        .items_center()
        .gap_2()
        .px_4()
        .py_3()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_lg()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child("Sort today's widget reports"),
        )
        .child(session_chip("Acme build server", false, cx));
    let right = v_flex()
        .w(px(WIDTH))
        .gap_2()
        .child(caption(badge_case(2), cx))
        .child(group("off", false, true, false, true, &[], false, window, cx))
        .child(caption(name("toggleCases", |case| case["caller"] == "teamOwner" && case["expected"] == true), cx))
        .child(group("team-owner", false, false, true, true, &[], false, window, cx))
        .child(caption(name("toggleCases", |case| case["caller"] == "member"), cx))
        .child(group("member", true, false, false, true, &[], false, window, cx))
        .child(caption((1..4).map(badge_case).collect::<Vec<_>>().join(" · "), cx))
        .child(crate::surface::glass_group_rows(vec![tags]))
        .child(caption(name("sandboxedCases", |_| true), cx))
        .child(crate::surface::glass_group_rows(vec![header]));
    h_flex().items_start().gap_6().child(left).child(right)
}

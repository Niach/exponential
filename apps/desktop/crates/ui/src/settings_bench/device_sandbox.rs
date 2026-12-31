//! #EXP-2231: the sandbox for shared team devices drawn HEADLESS — the
//! `device-sandbox` specimen (the Sandbox group's states, THE tags, the
//! session chip) and THE tag on shared Devices cards, the desktop's pictures
//! of the web draft. `EXP_SETTINGS_SHOTS=<dir> cargo test -p ui --release
//! -- --ignored settings_device_sandbox --nocapture`.
use super::*;

use domain::device_sandbox::SandboxBadge;

use crate::machines::{device_card, DeviceCard, DeviceCardProps};

struct Specimen;

impl Render for Specimen {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().bg(cx.theme().background).p(px(24.)).child(crate::specimens::entries::device_sandbox::render(window, cx))
    }
}

fn card(index: usize, label: &str, mine: bool, shared: bool, sandbox: Option<SandboxBadge>) -> DeviceCard {
    DeviceCard {
        row_id: format!("row-{index}"),
        device_id: format!("dev-{index}"),
        label: label.to_string().into(),
        server: true,
        icon: Some("server".into()),
        online: true,
        signed_out: false,
        cloud_badge: None,
        own: false,
        mine,
        owner_tooltip: None,
        shared_team_ids: Vec::new(),
        shared,
        sandbox,
        saturated: None,
        is_default: false,
        version: Some("0.14.171".into()),
        update_requested: false,
        update_blocked: false,
        last_seen_at: None,
        agents: vec!["claude".into()],
        unauthed_agents: Vec::new(),
        logins: Vec::new(),
        accounts_reported: true,
    }
}

struct Cards;

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let cards = [
            card(0, "mint", true, true, Some(SandboxBadge::Sandboxed)),
            card(1, "studio", true, true, Some(SandboxBadge::FullAccess)),
            card(2, "unraid", false, false, Some(SandboxBadge::Unavailable)),
            card(3, "homelab", true, false, None),
        ];
        let column = gpui_component::v_flex().w(px(460.)).gap_2().children(cards.into_iter().enumerate().map(|(index, device)| {
            device_card(
                DeviceCardProps {
                    index,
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
        }));
        let narrow = gpui_component::h_flex()
            .items_center()
            .gap_2()
            .child(div().text_lg().text_color(cx.theme().foreground).child("Sort today's widget reports"))
            .child(crate::device_sandbox::session_chip("Acme build server", true, cx));
        let _ = window;
        div().size_full().bg(cx.theme().background).p(px(24.)).child(gpui_component::v_flex().gap_6().child(column).child(narrow))
    }
}

fn shoot<V: Render + 'static>(name: &str, size_px: (f32, f32), build: impl FnOnce() -> V + 'static) {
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
fn settings_device_sandbox() {
    shoot("device-sandbox", (1040., 820.), || Specimen);
    shoot("device-sandbox-cards", (520., 560.), || Cards);
}

//! #EXP-2873 (devices-list.json `signedOut`): the alert that leads the page
//! of the viewer's own signed-out device.

use gpui::prelude::FluentBuilder as _;
use gpui::{div, px, App, ClipboardItem, Div, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon};

use domain::rows::DeviceRow;

use crate::cloud_device::CloudDeviceView;
use crate::icons::registry;

/// `cloud` = the view of a cloud device; `origin` = this account's server.
pub(crate) fn alert(id: &str, row: &DeviceRow, cloud: Option<&CloudDeviceView>, origin: &str, window: &mut Window, cx: &mut App) -> Div {
    let kind = if cloud.is_some() { "cloud" } else { row.kind.as_deref().unwrap_or("desktop") };
    let alert = domain::devices_list::signed_out_alert(kind, origin);
    let command = alert.command.map(|command| command_line(id, command, window, cx));
    let yellow = theme::tokens::YELLOW.to_hsla();
    crate::controls::alert(crate::controls::AlertVariant::Default, Some(Icon::new(registry::UI_WARNING).text_color(yellow)), cx)
        .border_color(yellow.opacity(0.6))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(crate::controls::alert_title(alert.title))
                .child(div().min_w_0().child(alert.body))
                .children(command)
                .when_some(cloud, |this, view| {
                    this.child(h_flex().pt_1().child(crate::cloud_device::reset_button(&format!("{id}-reset"), view)))
                }),
        )
}

/// The command as a plain mono line, its copy control trailing (the Add
/// device block's).
fn command_line(id: &str, command: String, window: &mut Window, cx: &mut App) -> Div {
    let copied = window.use_keyed_state(SharedString::from(format!("{id}-copied")), cx, |_, _| false);
    let glyph = if *copied.read(cx) { registry::UI_CHECK } else { registry::UI_COPY };
    let text = command.clone();
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(44.))
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .font_family(theme::terminal::FONT_FAMILY)
                .text_color(cx.theme().foreground)
                .child(SharedString::from(command)),
        )
        .child(
            crate::controls::ghost_icon_button(SharedString::from(format!("{id}-copy")), Icon::new(glyph), cx)
                .tooltip(crate::device_setup::copy::COPY_COMMAND)
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    copied.update(cx, |copied, cx| {
                        *copied = true;
                        cx.notify();
                    });
                    let copied = copied.downgrade();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(crate::device_setup::COPIED_FLASH).await;
                        let _ = copied.update(cx, |copied, cx| {
                            *copied = false;
                            cx.notify();
                        });
                    })
                    .detach();
                }),
        )
}

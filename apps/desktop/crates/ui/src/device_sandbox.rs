//! #EXP-2231 (`fixtures/device-sandbox.json`, UI ×4; web
//! `components/devices/device-sandbox.tsx`): the sandbox for shared team
//! devices on the desktop. THE badge on every card / row of a shared device
//! (the catalog outline Badge: the shield when sandboxed, `ui-warning`
//! else), the Sandbox group of a server's Device settings (the
//! toggle, the allowed hosts while on, the off confirm), the first-share
//! confirm, a team owner's on switch and the session header's chip. Every
//! string is the fixture's.

use std::rc::Rc;

use eui_gpui::host::ActionEvent;
use gpui::{div, prelude::*, px, AnyElement, App, Context, Div, SharedString, WeakEntity, Window};
use gpui_component::{h_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use serde_json::{json, Value};

use domain::device_sandbox::{self as model, SandboxBadge, DEVICE_SANDBOX};
use domain::rows::DeviceRow;

use crate::icons::ExpIcon;
use crate::native_dialog::{self, AlertSpec};
use crate::surface;

/// The ids the tests and captures address.
pub(crate) const TOGGLE_ID: &str = "device-settings-sandbox";
pub(crate) const HOSTS_ID: &str = "device-sandbox-hosts";
pub(crate) const HOSTS_EVENT: &str = "sandbox-hosts";
const HOSTS_PATH: &str = "/hosts";

/// THE card tag frame (web `DEVICE_TAG_CLASS`: the card's `Shared` tag):
/// hairline, small radius, 20 high, xs text, 6 horizontal padding, 4 gap,
/// muted. The sandbox badge is [`catalog_badge`].
pub(crate) fn tag_frame(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .h_5()
        .px_1p5()
        .whitespace_nowrap()
        .rounded(px(theme::tokens::radius::SM))
        .border_1()
        .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
        .text_xs()
        .text_color(cx.theme().muted_foreground)
}

/// #EXP-2426 (device-sandbox.json THE BADGE, team-setup.json's devices
/// step, #EXP-2349): THE catalog Badge, `variant: outline`, an icon before
/// the text, painted from the genUI `Badge` macro + recipe of the built-in
/// exponential theme in the app's mode (web `sandboxBadgeNode`): 20 high,
/// a full radius, the hairline `border` stroke, caption text; one line that
/// never shrinks. No tone or colour of its own.
pub(crate) fn catalog_badge(text: impl Into<SharedString>, icon: ExpIcon, cx: &App) -> Div {
    catalog_badge_variant(text, icon, "outline", cx)
}

/// [`catalog_badge`] in another catalog `variant` (#EXP-2582: the
/// Saturated badge is `destructive`).
pub(crate) fn catalog_badge_variant(text: impl Into<SharedString>, icon: ExpIcon, variant: &str, cx: &App) -> Div {
    use eui_gpui::paint::{color::color_of, parts::part_visual};
    let mode = if cx.theme().is_dark() { eui_core::theme::Mode::Dark } else { eui_core::theme::Mode::Light };
    let theme = eui_core::themes::builtin_theme("exponential");
    let props = serde_json::Map::from_iter([("variant".to_string(), json!(variant))]);
    let part = |name: &str| part_visual(theme.as_deref(), mode, "Badge", name, &props, &[]);
    let (root, label, glyph) = (part("root"), part("label"), part("icon"));
    let token = |group: &str, name: &str, fallback: f32| {
        theme
            .as_deref()
            .and_then(|t| match group {
                "control" => t.tokens.control.get(name),
                "spacing" => t.tokens.spacing.get(name),
                "size" => t.tokens.r#type.size.get(name),
                _ => t.tokens.r#type.line_height.get(name),
            })
            .map(|v| *v as f32)
            .unwrap_or(fallback)
    };
    let foreground = cx.theme().foreground;
    let mut badge = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(token("spacing", "xxs", 2.)))
        .h(px(token("control", "badge", 20.)))
        .px(px(token("spacing", "sm", 8.)))
        .whitespace_nowrap()
        .rounded_full()
        .border(px(root.border_width.unwrap_or(1.)))
        .border_color(color_of(root.border_color.as_deref()).unwrap_or(cx.theme().border));
    if let Some(bg) = color_of(root.background_color.as_deref()) {
        badge = badge.bg(bg);
    }
    badge
        .child(Icon::from(icon).with_size(px(token("control", "iconSm", 16.))).flex_shrink_0().text_color(color_of(glyph.color.as_deref()).unwrap_or(foreground)))
        .child(
            div()
                .text_size(px(token("size", "xs", 12.)))
                .line_height(px(token("lineHeight", "xs", 16.)))
                .font_weight(gpui::FontWeight(label.font_weight.map(f32::from).unwrap_or(500.)))
                .text_color(color_of(label.color.as_deref()).unwrap_or(foreground))
                .child(text.into()),
        )
}

/// THE badge (`badgeCases`): [`catalog_badge`] with the `shield-check`
/// icon when sandboxed, the `ui-warning` concept for full access and
/// unavailable.
pub(crate) fn sandbox_tag(badge: SandboxBadge, cx: &App) -> Div {
    let icon = if badge.warning() { crate::icons::registry::UI_WARNING } else { ExpIcon::ShieldCheck };
    catalog_badge(badge.label(), icon, cx)
}

/// The viewer's user id (empty = signed out).
fn me(cx: &App) -> String {
    crate::queries::active_account(cx).map(|account| account.user_id).unwrap_or_default()
}

/// THE badge of a synced row as the signed-in viewer sees it.
pub(crate) fn row_badge(row: &DeviceRow, cx: &App) -> Option<SandboxBadge> {
    model::device_badge(row, &me(cx))
}

/// THE badge of the machine `device_id` (the steer id; the viewer's own row
/// of it first, else any synced one); `None` = unshared or not synced.
pub(crate) fn device_id_badge(device_id: &str, cx: &App) -> Option<SandboxBadge> {
    let store = sync::Store::try_global(cx)?;
    let me = me(cx);
    let devices = store.collections().devices.read(cx);
    let rows: Vec<&DeviceRow> = devices.iter().filter(|row| row.device_id.as_deref() == Some(device_id) && !row.is_space()).collect();
    let row = rows.iter().find(|row| row.user_id.as_deref() == Some(me.as_str())).or_else(|| rows.first())?;
    model::device_badge(row, &me)
}

/// THE session's chip: THE outline Badge (the shield, then
/// `copy.sessionChip`); `narrow` (a short header) = the shield alone, the
/// text its hover hint, so the title keeps its room.
pub(crate) fn session_chip(device: &str, narrow: bool, cx: &App) -> AnyElement {
    let text = SharedString::from(model::session_chip(device));
    let hint = text.clone();
    let tooltip = move |window: &mut Window, cx: &mut App| gpui_component::tooltip::Tooltip::new(hint.clone()).build(window, cx);
    if narrow {
        let shield = Icon::from(ExpIcon::ShieldCheck).xsmall().flex_shrink_0().text_color(cx.theme().muted_foreground);
        return div().id("session-sandbox-chip").flex_shrink_0().flex().items_center().tooltip(tooltip).child(shield).into_any_element();
    }
    catalog_badge(text, ExpIcon::ShieldCheck, cx).id("session-sandbox-chip").tooltip(tooltip).into_any_element()
}

/// The chip of a session row (`sessions.sandboxed`), its device's label;
/// `None` = not sandboxed.
pub(crate) fn row_session_chip(row: Option<&domain::rows::SessionRow>, narrow: bool, cx: &App) -> Option<AnyElement> {
    let row = row.filter(|row| row.sandboxed)?;
    let device = row
        .device_id
        .as_deref()
        .and_then(|id| crate::entity_preview::find_device(id, cx))
        .and_then(|device| device.label)
        .unwrap_or_default();
    Some(session_chip(&device, narrow, cx))
}

/// A header is short below this width (web's `md`): the chip shrinks to its shield.
pub(crate) const NARROW_HEADER_PX: f32 = 768.;

/// Whether `window`'s header is short.
pub(crate) fn narrow(window: &Window) -> bool {
    window.viewport_size().width < px(NARROW_HEADER_PX)
}

/// The first-share confirm (`copy.share*`, {team}).
pub(crate) fn share_alert(team: &str, on_share: impl Fn(&mut App) + 'static) -> AlertSpec {
    let copy = &DEVICE_SANDBOX.copy;
    AlertSpec::new(copy.toggle.clone(), copy.share_body.clone(), copy.share_confirm.clone())
        .question(model::share_title(team))
        .on_ok(move |_, cx| {
            on_share(cx);
            true
        })
}

/// Turning it off: THE destructive confirm (`copy.off*`).
pub(crate) fn off_alert(on_off: impl Fn(&mut App) + 'static) -> AlertSpec {
    let copy = &DEVICE_SANDBOX.copy;
    AlertSpec::new(copy.toggle.clone(), copy.off_body.clone(), copy.off_confirm.clone())
        .question(copy.off_title.clone())
        .ok_variant(gpui_component::button::ButtonVariant::Danger)
        .on_ok(move |_, cx| {
            on_off(cx);
            true
        })
}

/// `devices.setSandbox` off the foreground; a refusal is the `Couldn't
/// update the sandbox` toast. `done` runs once it landed or failed.
pub(crate) fn set_sandbox(device_id: String, sandbox: bool, row_id: Option<String>, done: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        done(cx);
        return;
    };
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { api::devices::set_sandbox(&trpc, &device_id, sandbox, row_id.as_deref()) })
            .await;
        let _ = cx.update(|cx| {
            if let Err(err) = result {
                crate::action_error::failed_action_err("update", "the sandbox", &err, cx);
            }
            done(cx);
        });
    })
    .detach();
}

/// The hosts field's document: THE ChipInput (`copy.hosts`), then the
/// inline refusal (`copy.hostInvalid`) under it, like the runner's labels.
pub(crate) fn hosts_tree(disabled: bool, refused: bool) -> Value {
    let copy = &DEVICE_SANDBOX.copy;
    let mut children = vec![json!({
        "id": HOSTS_ID,
        "component": "ChipInput",
        "props": {
            "label": copy.hosts,
            "name": HOSTS_ID,
            "values": {"@path": HOSTS_PATH},
            "placeholder": copy.hosts_placeholder,
            "max": DEVICE_SANDBOX.max_hosts,
            "disabled": disabled,
        },
        "on": {"change": {"event": {"name": HOSTS_EVENT}}},
    })];
    if refused {
        children.push(json!({
            "id": "device-sandbox-hosts-error",
            "component": "Text",
            "props": {"text": copy.host_invalid, "variant": "caption", "tone": "danger"},
        }));
    }
    json!({
        "id": "device-sandbox-hosts-field",
        "component": "Stack",
        "props": {"direction": "vertical", "gap": "xs", "align": "stretch"},
        "children": children,
    })
}

/// What the Sandbox group shows.
#[derive(Clone, PartialEq)]
pub(crate) struct SandboxInput {
    /// The steer id (`devices.device_id`) the writes name.
    pub device_id: String,
    /// A team owner's write names the ROW (several accounts may share one
    /// machine id); the owner's own needs none.
    pub row_id: Option<String>,
    pub checked: bool,
    pub badge: Option<SandboxBadge>,
    pub hosts: Vec<String>,
    /// The device's owner: turns it off and edits the hosts.
    pub owner: bool,
    /// An owner of a team it is shared with: turns it on only.
    pub team_owner: bool,
    /// A specimen: writes stay local.
    pub specimen: bool,
    /// The specimen's refused state (the field keeps its own after that).
    pub refused: bool,
}

/// The Sandbox group of a device (Device settings under Sharing; a team
/// owner's device page while it is off).
pub(crate) struct SandboxSection {
    input: Option<SandboxInput>,
    /// The switch as last written here, until the row echoes it.
    pending: Option<bool>,
    busy: bool,
    refused: bool,
    hosts: crate::ci_run::Part,
    last_hosts: Value,
}

/// #EDE-359: the Sandbox group as a page's document draws it: the switch
/// row, then (owner, on) the allowed hosts' own document.
pub(crate) struct SandboxDoc {
    pub label: String,
    pub checked: bool,
    pub disabled: bool,
    /// The badge's words when the sandbox can't run here.
    pub unavailable: Option<String>,
    pub hosts: Option<(Value, serde_json::Map<String, Value>)>,
}

impl SandboxSection {
    pub(crate) fn new(surface_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hosts = crate::ci_run::Part::mounted(surface_id, Self::actions(cx), window, cx);
        Self { input: None, pending: None, busy: false, refused: false, hosts, last_hosts: Value::Null }
    }

    /// #EDE-359: kept for a page's document (no view of its own).
    pub(crate) fn headless(cx: &mut Context<Self>) -> Self {
        let hosts = crate::ci_run::Part::headless(Self::actions(cx));
        Self { input: None, pending: None, busy: false, refused: false, hosts, last_hosts: Value::Null }
    }

    fn actions(cx: &mut Context<Self>) -> Rc<dyn Fn(ActionEvent, &mut App)> {
        let weak = cx.entity().downgrade();
        Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_hosts(event, cx));
        })
    }

    /// The hosts field's actions (a page routes them here).
    pub(crate) fn hosts_part(&self) -> &crate::ci_run::Part {
        &self.hosts
    }

    /// The group as a page's document draws it (`None` = no device yet).
    pub(crate) fn doc(&mut self, cx: &mut Context<Self>) -> Option<SandboxDoc> {
        let input = self.input.clone()?;
        let checked = self.switch_on();
        let may_toggle = input.owner || (input.team_owner && !checked);
        let hosts = (checked && input.owner).then(|| {
            self.sync_hosts(&input, cx);
            (self.hosts.tree().clone(), self.hosts.data().clone())
        });
        Some(SandboxDoc {
            label: DEVICE_SANDBOX.copy.toggle.clone(),
            checked,
            disabled: !may_toggle || self.busy,
            unavailable: input.badge.filter(|badge| *badge == SandboxBadge::Unavailable).map(|badge| badge.label().to_string()),
            hosts,
        })
    }

    fn sync_hosts(&mut self, input: &SandboxInput, cx: &mut App) {
        self.hosts.show(hosts_tree(self.busy, self.refused), cx);
        let data = json!(input.hosts);
        if data != self.last_hosts {
            self.last_hosts = data.clone();
            self.hosts.set_data(HOSTS_PATH, data, cx);
        }
    }

    /// The switch moved on a page (a headless one asks on the page).
    pub(crate) fn switched(&mut self, next: bool, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if next {
            self.write(true, cx);
            return;
        }
        let view = cx.entity().downgrade();
        native_dialog::confirm(window, cx, off_alert(|_| {}), move |cx| {
            let _ = view.update(cx, |this, cx| this.write(false, cx));
        });
    }

    /// The device to show (every render of the host).
    pub(crate) fn set_input(&mut self, input: SandboxInput, cx: &mut Context<Self>) {
        if self.input.as_ref() == Some(&input) {
            return;
        }
        if self.pending == Some(input.checked) {
            self.pending = None;
        }
        if self.input.is_none() {
            self.refused = input.refused;
        }
        self.input = Some(input);
        cx.notify();
    }

    fn switch_on(&self) -> bool {
        self.pending.or_else(|| self.input.as_ref().map(|input| input.checked)).unwrap_or(false)
    }

    fn write(&mut self, sandbox: bool, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else { return };
        if self.busy {
            return;
        }
        self.pending = Some(sandbox);
        cx.notify();
        if input.specimen {
            return;
        }
        self.busy = true;
        let view: WeakEntity<Self> = cx.entity().downgrade();
        let row_id = input.team_owner.then_some(input.row_id).flatten();
        set_sandbox(
            input.device_id,
            sandbox,
            row_id,
            move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.busy = false;
                    cx.notify();
                });
            },
            cx,
        );
    }

    /// The switch moved: on at once, off behind THE destructive confirm.
    fn toggle(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.switched(next, Some(window), cx);
    }

    fn on_hosts(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else { return };
        if event.name != HOSTS_EVENT || !input.owner {
            return;
        }
        let Some(values) = event.context["values"].as_array() else { return };
        let entries: Vec<String> = values.iter().map(|value| value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string())).collect();
        let (hosts, refused) = model::sandbox_hosts_from(&entries);
        self.refused = refused;
        // The stored list goes back into the field: a refused entry leaves it.
        self.hosts.set_data(HOSTS_PATH, json!(hosts), cx);
        cx.notify();
        if hosts == input.hosts || input.specimen {
            return;
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else { return };
        let device_id = input.device_id.clone();
        cx.spawn(async move |_, cx| {
            let result = cx.background_executor().spawn(async move { api::devices::set_sandbox_hosts(&trpc, &device_id, &hosts) }).await;
            if let Err(err) = result {
                let _ = cx.update(|cx| crate::action_error::failed_action_err("save", "the allowed hosts", &err, cx));
            }
        })
        .detach();
    }
}

impl Render for SandboxSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "SandboxSection").entered();
        let Some(input) = self.input.clone() else { return div().id("device-sandbox") };
        let checked = self.switch_on();
        let may_toggle = input.owner || (input.team_owner && !checked);
        let switch = crate::controls::web_switch(TOGGLE_ID)
            .checked(checked)
            .disabled(!may_toggle || self.busy)
            .on_click(cx.listener(|this, next: &bool, window, cx| this.toggle(*next, window, cx)))
            .into_any_element();
        // The switch says on or off; the badge speaks only when the
        // sandbox cannot run here.
        let unavailable = input.badge.filter(|badge| *badge == SandboxBadge::Unavailable);
        let toggle = surface::glass_row_shell()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(cx.theme().foreground).child(DEVICE_SANDBOX.copy.toggle.clone()))
                    .children(unavailable.map(|badge| sandbox_tag(badge, cx))),
            )
            .child(switch);
        // #EXP-2549: in the Settings search only what matches shows (the
        // hosts document counts its own field).
        let mut rows = Vec::new();
        if crate::settings::filter::row(&DEVICE_SANDBOX.copy.toggle, None) {
            rows.push(toggle);
        }
        if checked && input.owner && crate::settings::filter::matches(&DEVICE_SANDBOX.copy.hosts) {
            self.sync_hosts(&input, cx);
            rows.push(div().w_full().min_w_0().px_4().py_3().children(self.hosts.view()));
        }
        div().id("device-sandbox").w_full().min_w_0().child(surface::glass_group_rows(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_field_refuses_inline() {
        let copy = &DEVICE_SANDBOX.copy;
        let quiet = hosts_tree(false, false);
        assert_eq!(quiet["children"].as_array().unwrap().len(), 1);
        let field = &quiet["children"][0];
        assert_eq!(field["component"], "ChipInput");
        assert_eq!(field["props"]["label"], copy.hosts.as_str());
        assert_eq!(field["props"]["placeholder"], copy.hosts_placeholder.as_str());
        assert_eq!(field["props"]["max"], DEVICE_SANDBOX.max_hosts);
        let refused = hosts_tree(true, true);
        assert_eq!(refused["children"][0]["props"]["disabled"], true);
        assert_eq!(refused["children"][1]["props"]["text"], copy.host_invalid.as_str());
        assert_eq!(refused["children"][1]["props"]["tone"], "danger");
    }

    #[test]
    fn the_confirms_say_the_fixture() {
        let copy = &DEVICE_SANDBOX.copy;
        let off = off_alert(|_| {});
        assert_eq!(off.words(), (Some(copy.off_title.clone()), copy.off_body.clone(), vec!["Cancel".to_string(), copy.off_confirm.clone()]));
        assert_eq!(off.ok_variant_of(), gpui_component::button::ButtonVariant::Danger);
        assert_eq!(off.enter_answer(), native_dialog::AlertEnter::Cancel);
        let share = share_alert("Acme", |_| {});
        assert_eq!(share.words(), (Some("Share with Acme?".to_string()), copy.share_body.clone(), vec!["Cancel".to_string(), copy.share_confirm.clone()]));
        assert_eq!(share.ok_variant_of(), gpui_component::button::ButtonVariant::Primary);
    }
}

//! #EXP-2668 (`composer-context-row.json`, `domain::composer_context_row`):
//! the composer's CONTEXT ROW under the card. Team scope on the LEFT (THE
//! scope pill, subtle), device · account on the RIGHT. Every value is THE
//! genUI Select ([`crate::select_host`]) with the `subtle` trigger; a value
//! the composer cannot change is the same Select `readOnly`. No new
//! mechanism: each pick lands on what the "+" rows used to call (the launch
//! device / account picks, the session device move and account switch, an
//! app editor's held picks).

use std::rc::Rc;

use domain::composer_context_row::COMPOSER_CONTEXT_ROW;
use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, Window};
use gpui_component::h_flex;
use serde_json::{json, Value};

/// A pick: the option's value.
pub(crate) type OnContextPick = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// One option of a context value's Select.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ContextOption {
    pub value: String,
    pub label: String,
    pub icon: Option<String>,
    /// The second line (a device's refusal or state line).
    pub description: Option<String>,
    /// The muted end text (a login's health, a sandbox badge).
    pub hint: Option<String>,
    pub disabled: bool,
}

/// Which value of the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContextSlot {
    Start,
    Device,
    Account,
    /// #EXP-2696 (new-composer.json `bottomRow`): the model value.
    Model,
    /// #EXP-2696: a device tab's repository value.
    Repository,
    /// #EXP-2772: a session's design system (read-only, leads the row).
    Design,
}

impl ContextSlot {
    fn test_id(self) -> &'static str {
        let ids = &COMPOSER_CONTEXT_ROW.test_ids;
        match self {
            Self::Start => &ids.start,
            Self::Device => &ids.device,
            Self::Account => &ids.account,
            Self::Model => "new-composer-model",
            Self::Repository => "new-composer-repository",
            Self::Design => &ids.design,
        }
    }

    fn title(self) -> &'static str {
        let copy = &COMPOSER_CONTEXT_ROW.copy;
        match self {
            Self::Start => &copy.team_title,
            Self::Device => &copy.device_title,
            Self::Account => &copy.account_title,
            Self::Model => crate::chat_screen::MENU_MODEL,
            Self::Repository => crate::chat_screen::MENU_REPOSITORY,
            Self::Design => &copy.design_title,
        }
    }
}

/// One value: THE Select, subtle.
#[derive(Clone)]
pub(crate) struct ContextSelect {
    /// Namespaces the kept Select (several composers at once).
    pub key: SharedString,
    pub slot: ContextSlot,
    pub options: Vec<ContextOption>,
    pub value: Option<String>,
    pub placeholder: String,
    pub disabled: bool,
    /// `None` = readOnly (shows the value, never opens).
    pub on_pick: Option<OnContextPick>,
    /// #EXP-2782: an account pick or switch: THE account picker's rows
    /// ([`AccountRow`]), never a plain Select of emails.
    pub accounts: Option<Rc<Vec<AccountRow>>>,
}

impl ContextSelect {
    /// A read-only value: `label` (`None` = the placeholder) and its glyph.
    pub(crate) fn read(key: impl Into<SharedString>, slot: ContextSlot, label: Option<String>, icon: Option<String>, placeholder: String) -> Self {
        let options: Vec<ContextOption> = label
            .into_iter()
            .map(|label| ContextOption { value: "read".to_string(), label, icon: icon.clone(), ..Default::default() })
            .collect();
        let value = options.first().map(|option| option.value.clone());
        Self { key: key.into(), slot, options, value, placeholder, disabled: false, on_pick: None, accounts: None }
    }

    /// #EXP-2782: an account PICK or SWITCH: THE account picker (EXP-872)
    /// over `rows`, opening from the row's quiet trigger ([`AccountPick`]).
    pub(crate) fn account_pick(
        key: impl Into<SharedString>,
        rows: Vec<AccountRow>,
        value: Option<String>,
        placeholder: String,
        disabled: bool,
        on_pick: OnContextPick,
    ) -> Self {
        let options = rows
            .iter()
            .map(|row| ContextOption {
                value: row.value.clone(),
                label: row.email.clone(),
                icon: Some(agent_mark(row.agent).to_string()),
                hint: row.hint.map(str::to_string),
                disabled: row.disabled,
                ..Default::default()
            })
            .collect();
        Self { key: key.into(), slot: ContextSlot::Account, options, value, placeholder, disabled, on_pick: Some(on_pick), accounts: Some(Rc::new(rows)) }
    }

    /// The genUI Select's props (select-picker.json (12) subtle, (13)
    /// readOnly; the right half's popup aligns `end`). Pure.
    pub(crate) fn props(&self) -> Value {
        let options: Vec<Value> = self
            .options
            .iter()
            .map(|option| {
                let mut o = json!({"label": option.label, "value": option.value});
                if let Some(icon) = option.icon.as_deref().filter(|icon| !icon.is_empty()) {
                    o["icon"] = json!(icon);
                }
                if let Some(description) = option.description.as_deref().filter(|d| !d.is_empty()) {
                    o["description"] = json!(description);
                }
                if let Some(hint) = option.hint.as_deref().filter(|h| !h.is_empty()) {
                    o["hint"] = json!(hint);
                }
                if option.disabled {
                    o["disabled"] = json!(true);
                }
                o
            })
            .collect();
        let title = self.slot.title();
        let mut props = json!({
            "triggerVariant": "subtle",
            "name": self.slot.test_id(),
            "label": title,
            "title": title,
            "placeholder": self.placeholder,
            "value": self.value.clone().unwrap_or_default(),
            "options": options,
        });
        if self.slot != ContextSlot::Start {
            props["align"] = json!("end");
        }
        if self.on_pick.is_none() {
            props["readOnly"] = json!(true);
        }
        if self.disabled {
            props["disabled"] = json!(true);
        }
        props
    }

    pub(crate) fn render(self) -> AnyElement {
        self.render_mounted(None)
    }

    fn render_mounted(self, mount: Option<crate::select_host::Hosted>) -> AnyElement {
        // #EXP-2782: an account pick is THE account picker, not the Select.
        if let (Some(rows), Some(on_pick), None, false) = (self.accounts.clone(), self.on_pick.clone(), mount.as_ref(), self.disabled) {
            return AccountPick {
                id: SharedString::from(format!("{}-{}", self.key, self.slot.test_id())),
                label: self.shown_label(),
                agent: self.value.as_deref().and_then(|value| rows.iter().find(|row| row.value == value)).map(|row| row.agent),
                value: self.value,
                rows,
                on_pick,
            }
            .into_any_element();
        }
        // DEV-ONLY (`EXP_DEV_COMPOSER_MODEL_OPEN=1`): the New composer's
        // Model pick opens once, for the `new-composer-model` capture.
        let dev_model = self.slot == ContextSlot::Model
            && self.key.as_ref() == "new-composer"
            && mount.is_none()
            && self.on_pick.is_some()
            && !self.disabled
            && crate::screens::dev_composer_model_open();
        let host = self.select_host(mount);
        if !dev_model {
            return host.render();
        }
        crate::picker::deferred(move |window, cx| {
            use gpui_component::ElementExt as _;
            let bounds = window.use_keyed_state(SharedString::from(format!("{}-bounds", host.key)), cx, |_, _| gpui::Bounds::<gpui::Pixels>::default());
            let open = crate::screens::take_dev_composer_model(*bounds.read(cx), window, cx);
            gpui::div()
                .flex()
                .min_w_0()
                .on_prepaint(move |painted, _, cx| {
                    if *bounds.read(cx) != painted {
                        bounds.update(cx, |bounds, _| *bounds = painted);
                    }
                })
                .child(crate::select_host::SelectHost { open, ..host }.build(window, cx))
                .into_any_element()
        })
        .into_any_element()
    }

    /// THE Select over this value (`mount` = a host's trigger, if any).
    fn select_host(self, mount: Option<crate::select_host::Hosted>) -> crate::select_host::SelectHost {
        let props = self.props();
        let on_pick = self.on_pick.clone();
        let on_change: crate::select_host::OnSelectChange = Rc::new(move |value, window, cx| {
            if let Some(on_pick) = &on_pick {
                if !value.is_empty() {
                    on_pick(value, window, cx);
                }
            }
        });
        crate::select_host::SelectHost {
            key: SharedString::from(format!("{}-{}", self.key, self.slot.test_id())),
            element_id: SharedString::from(format!("{}-{}", self.key, self.slot.test_id())),
            props,
            mount,
            style: None,
            open: false,
            open_on_mount: false,
            on_change,
        }
    }
}

/// #EXP-2772 (composer-context-row.json `design`): a session's design
/// system as THE Select read-only: its name led by the concept
/// `settings-design-systems`, named `<designTitle>: <name> v<version>`.
pub(crate) fn design_select(key: impl Into<SharedString>, design: &api::session_device::SessionDesignSystem) -> ContextSelect {
    let option = ContextOption {
        value: design.id.clone(),
        label: design.name.clone(),
        icon: Some("settings-design-systems".to_string()),
        ..Default::default()
    };
    ContextSelect {
        key: key.into(),
        slot: ContextSlot::Design,
        options: vec![option],
        value: Some(design.id.clone()),
        placeholder: design.name.clone(),
        disabled: false,
        on_pick: None,
        accounts: None,
    }
}

impl ContextSelect {
    /// What the trigger reads: the chosen option's label, else the
    /// placeholder.
    pub(crate) fn shown_label(&self) -> String {
        self.value
            .as_deref()
            .and_then(|value| self.options.iter().find(|option| option.value == value))
            .map_or_else(|| self.placeholder.clone(), |option| option.label.clone())
    }

    /// The trigger's glyph shows.
    fn shows_icon(&self) -> bool {
        self.value
            .as_deref()
            .and_then(|value| self.options.iter().find(|option| option.value == value))
            .is_some_and(|option| option.icon.as_deref().is_some_and(|icon| !icon.is_empty()))
    }
}

/// A value's label caps at this width (it ellipsizes past it).
const INLINE_LABEL_MAX_W: f32 = 180.;

/// #EXP-2696 (new-composer.json): how wide `selects` stand side by side on
/// ONE line (the reply composer's inline values): each its label (13 px,
/// capped), its glyph, its chevron when it opens, the trigger's padding.
pub(crate) fn inline_width(selects: &[&ContextSelect], window: &Window) -> f32 {
    let font = window.text_style().font();
    let widths: f32 = selects
        .iter()
        .map(|select| {
            let label = select.shown_label();
            let run = gpui::TextRun { len: label.len(), font: font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
            let text = window.text_system().shape_line(SharedString::from(label), gpui::px(13.), &[run], None);
            let mut width = f32::from(text.width).min(INLINE_LABEL_MAX_W).ceil() + 12.;
            if select.shows_icon() {
                width += 18.;
            }
            if select.on_pick.is_some() {
                width += 18.;
            }
            width
        })
        .sum();
    widths + 4. * selects.len().saturating_sub(1) as f32
}

/// #EXP-2696: `selects` on one line, left-aligned (the reply composer's
/// row under its box, plan v4); a narrow row clips the last.
pub(crate) fn inline_values(selects: Vec<ContextSelect>) -> AnyElement {
    h_flex()
        .min_w_0()
        .items_center()
        .gap_1()
        .overflow_hidden()
        .children(selects.into_iter().map(ContextSelect::render))
        .into_any_element()
}

/// The row: `start` on the left, `device` then `account` end-aligned on
/// the right; one line, nothing wraps (a value truncates).
pub(crate) fn context_row(key: &str, start: Option<AnyElement>, device: Option<AnyElement>, account: Option<AnyElement>) -> AnyElement {
    let ids = &COMPOSER_CONTEXT_ROW.test_ids;
    h_flex()
        .id(SharedString::from(format!("{key}-{}", ids.row)))
        .w_full()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap_2()
        .child(h_flex().min_w_0().flex_shrink(1.).children(start))
        .child(
            h_flex()
                .min_w_0()
                .flex_shrink(1.)
                .justify_end()
                .gap_1()
                .overflow_hidden()
                .children(device)
                .children(account),
        )
        .into_any_element()
}

/// THE device picker's options over the launch candidates
/// (`(id, label, sandbox badge, state line)`).
pub(crate) fn launch_device_options(
    devices: &[(String, String, Option<domain::device_sandbox::SandboxBadge>, Option<String>)],
    cx: &App,
) -> Vec<ContextOption> {
    devices
        .iter()
        .map(|(id, label, badge, line)| ContextOption {
            value: id.clone(),
            label: label.clone(),
            icon: Some(crate::launch_options::device_glyph_name(id, cx).to_string()),
            description: line.clone(),
            hint: badge.map(|badge| badge.label().to_string()),
            disabled: false,
        })
        .collect()
}

/// #EXP-2746 (phone-runner.json): a phone's Model options: every
/// `localModel` by its label, the ones the phone does not hold disabled.
pub(crate) fn local_model_options(models: &[domain::phone_runner::LocalModelChoice]) -> Vec<ContextOption> {
    models.iter().map(|model| ContextOption { value: model.id.clone(), label: model.label.clone(), disabled: model.disabled, ..Default::default() }).collect()
}

/// An agent's brand mark (the account rows' glyph).
pub(crate) fn agent_mark(agent: coding::CodingAgent) -> &'static str {
    match agent {
        coding::CodingAgent::Claude => "brand-claude",
        coding::CodingAgent::Codex => "brand-codex",
    }
}

/// The launch picks' value: the picked key when it names an option, else
/// the first (the picker's own default row).
pub(crate) fn account_value(accounts: &[coding::AccountOption], picked: &str) -> Option<String> {
    accounts
        .iter()
        .find(|option| option.account_option_key() == picked)
        .or_else(|| accounts.first())
        .map(coding::AccountOption::account_option_key)
}

/// #EXP-2782: one login of THE account picker in the composer: the row the
/// "+" Account › submenu drew before #EXP-2668
/// ([`crate::controls::pointer_account_item`]): brand mark, email, health
/// hint, and on hover the EXP-992 usage card (5h, week, model).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AccountRow {
    pub value: String,
    pub email: String,
    pub agent: coding::CodingAgent,
    pub hint: Option<&'static str>,
    pub limits: Option<coding::AccountLimits>,
    pub disabled: bool,
}

/// #EXP-2782: THE account picker's rows over the launch options (keyed by
/// `account_option_key`), each carrying its limits.
pub(crate) fn account_rows(accounts: &[coding::AccountOption]) -> Vec<AccountRow> {
    accounts
        .iter()
        .map(|option| AccountRow {
            value: option.account_option_key(),
            email: option.email.clone(),
            agent: option.agent,
            hint: option.health.badge_label(),
            limits: option.limits.clone(),
            disabled: false,
        })
        .collect()
}

/// #EXP-2782: an account pick in the row: the quiet trigger (the subtle
/// Select's look: brand mark, email, chevron) opening THE account picker's
/// rows in THE IDE menu, above the composer.
#[derive(IntoElement)]
struct AccountPick {
    id: SharedString,
    label: String,
    agent: Option<coding::CodingAgent>,
    value: Option<String>,
    rows: Rc<Vec<AccountRow>>,
    on_pick: OnContextPick,
}

impl RenderOnce for AccountPick {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_component::ElementExt as _;
        use std::hash::{Hash as _, Hasher as _};
        let bounds = window.use_keyed_state(SharedString::from(format!("{}-bounds", self.id)), cx, |_, _| gpui::Bounds::<gpui::Pixels>::default());
        // #EXP-2782 (DEV-ONLY, `EXP_DEV_COMPOSER_ACCOUNT_OPEN=1`): opens once.
        let dev_open = crate::screens::take_dev_composer_account(*bounds.read(cx), window, cx);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}{:?}", self.rows, self.value).hash(&mut hasher);
        let content_key = hasher.finish();
        let (id, rows, picked, on_pick) = (self.id.clone(), self.rows.clone(), self.value.clone(), self.on_pick.clone());
        let trigger = AccountTrigger { label: SharedString::from(self.label), agent: self.agent, selected: false };
        let menu = crate::controls::PointerMenu::new(SharedString::from(format!("{}-menu", self.id)), trigger, move |mut menu, _, _| {
            for row in rows.iter() {
                let agent = row.agent;
                let value = row.value.clone();
                let on_pick = on_pick.clone();
                menu = menu.item(
                    crate::controls::pointer_account_item(
                        format!("{id}-{}", row.value),
                        move || crate::coding_selects::agent_mark(agent),
                        row.email.clone(),
                        row.hint,
                        picked.as_deref() == Some(row.value.as_str()),
                        row.limits.clone(),
                        move |window, cx| on_pick(value.clone(), window, cx),
                    )
                    .disabled(row.disabled),
                );
            }
            menu
        })
        .anchor(gpui::Anchor::BottomLeft)
        .live(content_key)
        .dev_open(dev_open)
        .dev_steps(0);
        gpui::div()
            .id(self.id)
            .min_w_0()
            .on_prepaint(move |painted, _, cx| {
                if *bounds.read(cx) != painted {
                    bounds.update(cx, |bounds, _| *bounds = painted);
                }
            })
            .child(menu)
    }
}

/// #EXP-2782: the account pick's trigger, the subtle Select's (select-picker
/// .json (12)): muted, the foreground on hover and while open.
#[derive(IntoElement)]
struct AccountTrigger {
    label: SharedString,
    agent: Option<coding::CodingAgent>,
    selected: bool,
}

impl gpui_component::Selectable for AccountTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for AccountTrigger {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::{px, Styled as _};
        use gpui_component::ActiveTheme as _;
        let (muted, ink) = (cx.theme().muted_foreground, cx.theme().foreground);
        h_flex()
            .id("context-account-trigger")
            .min_w_0()
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .rounded_md()
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(if self.selected { ink } else { muted })
            .hover(move |style| style.text_color(ink))
            .children(self.agent.map(|agent| crate::coding_selects::agent_mark(agent).size(px(14.)).flex_shrink_0()))
            .child(gpui::div().min_w_0().max_w(px(INLINE_LABEL_MAX_W)).truncate().child(self.label))
            .child(gpui_component::Icon::new(crate::icons::registry::UI_CHEVRON_DOWN).size(px(14.)).flex_shrink_0())
    }
}

/// The login placeholder of a value with nothing to show: the CLI's name.
pub(crate) fn login_placeholder(cli: Option<&str>) -> String {
    cli.and_then(coding::CodingAgent::parse).unwrap_or(coding::CodingAgent::Claude).label().to_string()
}

/// An agent's own device and login, read-only (its definition's): the
/// device's name and glyph, the login's caption.
pub(crate) fn agent_runner(agent: &domain::rows::AgentDefRow, cx: &App) -> (Option<String>, Option<String>, Option<String>) {
    let Some(device_id) = agent.device_id.as_deref().filter(|id| !id.is_empty()) else {
        return (None, None, None);
    };
    let device = crate::settings::agent_detail::agent_devices(agent.team_id.as_deref(), cx)
        .into_iter()
        .find(|device| device.device_id == device_id)
        .or_else(|| crate::settings::agent_detail::agent_devices(None, cx).into_iter().find(|device| device.device_id == device_id));
    let label = device.as_ref().map(|device| device.label.clone()).or_else(|| {
        sync::Store::try_global(cx).and_then(|store| {
            store.collections().devices.read(cx).iter().find(|row| row.device_id.as_deref() == Some(device_id)).and_then(|row| row.label.clone())
        })
    });
    let login = device.as_ref().and_then(|device| {
        let options = crate::settings::agent_detail::account_options(device);
        crate::settings::agent_detail::current_account(&options, agent.account.as_deref(), agent.cli.as_deref()).map(|option| option.email.clone())
    });
    let icon = label.as_ref().map(|_| crate::launch_options::device_glyph_name(device_id, cx).to_string());
    (label, icon, login)
}

/// The agent's team, read-only (`team-read`).
pub(crate) fn team_read(key: &str, team_id: Option<&str>, cx: &App) -> ContextSelect {
    let name = team_id.and_then(|team_id| {
        sync::Store::try_global(cx).and_then(|store| store.collections().teams.read(cx).get(team_id).map(|team| team.name.clone()))
    });
    ContextSelect::read(SharedString::from(key.to_string()), ContextSlot::Start, name, None, COMPOSER_CONTEXT_ROW.copy.team_title.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// select-picker.json (12)/(13): subtle always, readOnly without a pick,
    /// the right half's popup at `end`, the copy from the fixture.
    #[test]
    fn a_value_is_the_subtle_select() {
        let read = ContextSelect::read("t", ContextSlot::Device, None, None, COMPOSER_CONTEXT_ROW.copy.no_device.clone());
        let props = read.props();
        assert_eq!(props["triggerVariant"], "subtle");
        assert_eq!(props["readOnly"], true);
        assert_eq!(props["align"], "end");
        assert_eq!(props["placeholder"], "No device");
        assert_eq!(props["title"], "Device");
        assert_eq!(props["options"], json!([]));
        let read = ContextSelect::read("t", ContextSlot::Account, Some("me@acme.dev".into()), Some("brand-claude".into()), "Claude Code".into());
        let props = read.props();
        assert_eq!(props["options"][0]["label"], "me@acme.dev");
        assert_eq!(props["value"], props["options"][0]["value"]);
        let pick = ContextSelect {
            on_pick: Some(Rc::new(|_, _, _| {})),
            options: vec![ContextOption { value: "d1".into(), label: "Mac".into(), disabled: true, description: Some("This device is offline.".into()), ..Default::default() }],
            value: Some("d1".into()),
            ..ContextSelect::read("t", ContextSlot::Start, None, None, "Team".into())
        };
        let props = pick.props();
        assert!(props.get("readOnly").is_none());
        assert!(props.get("align").is_none(), "the left half opens at start");
        assert_eq!(props["options"][0]["disabled"], true);
        assert_eq!(props["options"][0]["description"], "This device is offline.");
        assert_eq!(props["name"], "composer-context-start");
    }

    /// #EXP-2746: a phone's Model options keep every `localModel`, the
    /// one the phone does not hold disabled.
    #[test]
    fn a_phone_model_not_on_the_phone_is_disabled() {
        let report = domain::device_models::DeviceModels::parse(Some(&json!({ "items": [
            { "id": "llm.qwen3.5-0.8b", "state": "installed", "active": true },
        ] })));
        let options = local_model_options(&domain::phone_runner::local_model_choices(report.as_ref()));
        let rows: Vec<(&str, &str, bool)> = options.iter().map(|o| (o.value.as_str(), o.label.as_str(), o.disabled)).collect();
        assert_eq!(rows, [("qwen3.5-2b", "Qwen 3.5 2B", true), ("qwen3.5-0.8b", "Qwen 3.5 0.8B", false)]);
    }

    /// #EXP-2782: an account pick carries THE account picker's rows, each
    /// login with its limits, never just the emails.
    #[test]
    fn an_account_pick_is_the_account_pickers_rows() {
        let limits = coding::AccountLimits { five_hour: Some(0.73), week: 0.24, model: None };
        let option = coding::AccountOption {
            id: "work".into(),
            agent: coding::CodingAgent::Claude,
            email: "me@acme.dev".into(),
            is_last_used: true,
            health: coding::Health::Ok,
            limits: Some(limits.clone()),
        };
        let rows = account_rows(std::slice::from_ref(&option));
        assert_eq!(rows[0].value, "claude:work");
        assert_eq!(rows[0].limits, Some(limits));
        let pick = ContextSelect::account_pick("t", rows.clone(), Some("claude:work".into()), "Account".into(), false, Rc::new(|_, _, _| {}));
        assert_eq!(pick.accounts.as_deref(), Some(&rows));
        assert_eq!(pick.props()["options"][0]["icon"], "brand-claude");
        assert_eq!(pick.shown_label(), "me@acme.dev");
    }

    #[test]
    fn a_login_placeholder_is_the_clis_name() {
        assert_eq!(login_placeholder(Some("codex")), "Codex");
        assert_eq!(login_placeholder(None), "Claude Code");
    }
}

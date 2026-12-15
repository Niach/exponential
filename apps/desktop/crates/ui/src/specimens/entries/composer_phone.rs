//! #EXP-2746: `composer-phone` — the launch composer with a PHONE picked
//! (phone-runner.json, composer-context-row.json `local`): THE context row
//! ([`crate::composer_context_row::context_row`]) with the phone as the
//! device and NO account value, the Model value over the phone's models
//! (no effort, no repository), then THE
//! [`crate::chat_screen::plus_menu`] over the phone's state (Model only
//! among the runner rows: no Repository, Effort, MCP servers, Skills or
//! Computer use) beside its Model menu's rows (every `localModel` by its
//! label, the one the phone does not hold disabled, the active one
//! checked). Drawn open in place, headless-capturable.

use std::rc::Rc;

use gpui::{div, px, App, Context, Div, Entity, IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window};
use gpui_component::menu::PopupMenu;
use gpui_component::ActiveTheme as _;

use crate::action_run::ActionRepoRow;
use crate::chat_screen::{plus_menu, ChatScreenView, RunnerMenu};
use crate::composer_context_row::{self as row, ContextSelect, ContextSlot};
use crate::launch_options::{ComposerMenu, LocalRunner};

pub(crate) const ID: &str = "composer-phone";
pub(crate) const OWNER: &str = "EXP-2746";

/// The picked phone's device id.
const PHONE: &str = "dev-phone";

/// The phone's models report: the small model installed and active, the
/// larger one not downloaded.
fn phone_models() -> Option<domain::device_models::DeviceModels> {
    domain::device_models::DeviceModels::parse(Some(&serde_json::json!({ "items": [
        { "id": "llm.qwen3.5-2b", "state": "absent" },
        { "id": "llm.qwen3.5-0.8b", "state": "installed", "active": true },
    ] })))
}

/// THE runner state the launch composer hands the menu with the phone
/// picked (the team has repositories: the row still stays hidden).
pub(crate) fn runner() -> RunnerMenu {
    let local = LocalRunner::of(phone_models().as_ref());
    let repo = |id: &str, name: &str| ActionRepoRow { id: id.into(), full_name: name.into() };
    RunnerMenu {
        devices: vec![
            ("dev-mac".into(), "MacBook Pro — This device".into(), None, None),
            ("dev-phone".into(), "Pixel 9".into(), None, None),
        ],
        device_picked: Some(PHONE.into()),
        local_models: local.models,
        model_picked: local.seed,
        repos: vec![repo("r-1", "acme/web"), repo("r-2", "acme/api")],
        ..RunnerMenu::default()
    }
}

struct PhoneMenus {
    menus: Vec<(&'static str, Entity<PopupMenu>)>,
}

impl PhoneMenus {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let plus = PopupMenu::build(window, cx, |menu, window, cx| {
            let view: WeakEntity<ChatScreenView> = WeakEntity::new_invalid();
            plus_menu(menu, &view, Some(&ComposerMenu::local()), &runner(), true, None, window, cx)
        });
        let models = PopupMenu::build(window, cx, |menu, _, _| {
            runner().model_items(menu.min_w(px(220.)), Rc::new(|_, _, _| {}))
        });
        Self { menus: vec![("+ · a phone picked", plus), ("Model › on the phone", models)] }
    }
}

/// THE context row as the launch composer draws it with the phone picked:
/// the device Select (the phone, its glyph) and no account value
/// (composer-context-row.json `local`), then the phone's Model value.
fn phone_row(cx: &App) -> gpui::AnyElement {
    use domain::composer_context_row::{context_row, ContextRowInput, COMPOSER_CONTEXT_ROW};
    let runner = runner();
    let values = context_row(&ContextRowInput { local: true, ..Default::default() });
    debug_assert!(values.account.is_none());
    let key = "sg-composer-phone";
    // No synced rows here: the phone's glyph is its kind's (`kindIcons`).
    let options = row::launch_device_options(&runner.devices, cx)
        .into_iter()
        .map(|mut option| {
            if option.value == PHONE {
                option.icon = Some(domain::cloud_device::kind_icon(domain::phone_runner::PHONE_KIND).to_string());
            }
            option
        })
        .collect();
    let device = ContextSelect {
        key: key.into(),
        slot: ContextSlot::Device,
        accounts: None,
        options,
        value: runner.device_picked.clone(),
        placeholder: COMPOSER_CONTEXT_ROW.copy.choose_device.clone(),
        disabled: false,
        on_pick: Some(Rc::new(|_, _, _| {})),
    };
    let model = ContextSelect {
        key: key.into(),
        slot: ContextSlot::Model,
        accounts: None,
        options: row::local_model_options(&runner.local_models),
        value: Some(runner.model_picked.clone()),
        placeholder: crate::chat_screen::MENU_MODEL.to_string(),
        disabled: false,
        on_pick: Some(Rc::new(|_, _, _| {})),
    };
    let account = values.account.map(|_| ContextSelect::read(key, ContextSlot::Account, None, None, String::new()).render());
    div()
        .w(px(560.))
        .flex()
        .flex_col()
        .gap_2()
        .child(row::context_row(key, None, Some(device.render()), account))
        .child(crate::new_composer::bottom_row(key, "device:dev-phone", vec![model.render()]))
        .into_any_element()
}

impl Render for PhoneMenus {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "PhoneMenus").entered();
        let muted = cx.theme().muted_foreground;
        let caption = |text: &'static str| div().text_xs().text_color(muted).child(text);
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(div().flex().flex_col().gap_2().child(caption("Context row · a phone picked")).child(phone_row(cx)))
            .child(div().flex().flex_wrap().items_start().gap_8().children(self.menus.iter().map(|(text, menu)| {
                div().flex().flex_col().gap_2().child(caption(text)).child(crate::controls::with_pointer_layer(menu.clone()))
            })))
    }
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let demo = window.use_keyed_state("sg-composer-phone", cx, PhoneMenus::new);
    div().child(demo)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The specimen is the composer's real phone state.
    #[test]
    fn the_specimen_is_a_phone_pick() {
        let runner = runner();
        assert_eq!(runner.model_picked, "qwen3.5-0.8b");
        let disabled: Vec<bool> = runner.local_models.iter().map(|model| model.disabled).collect();
        assert_eq!(disabled, [true, false]);
        assert_eq!(runner.device_picked.as_deref(), Some(PHONE));
    }

    /// The row the specimen draws: the phone picked = no account value.
    #[test]
    fn the_specimen_row_has_no_account() {
        use domain::composer_context_row::{context_row, ContextDevice, ContextRowInput};
        let values = context_row(&ContextRowInput { local: true, multi_team: true, ..Default::default() });
        assert_eq!(values.device, ContextDevice::Pick);
        assert_eq!(values.account, None);
    }
}

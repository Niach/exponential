//! #EDE-359: the app's settings pages as eDE's System Settings draws them
//! (`settings:<page>` keys of [`crate::ede_docs`]). Each page is the pane
//! the app's Settings dialog shows, run HEADLESS: the same document, the
//! same projection, the same handlers and writes; the shell mounts the
//! document in its Settings window and hands its events back here.
//!
//! Pages: `agents` (the Agents index: lead Assistant, rotation accounts, the
//! team's agents, Events), `agent:<id>` (an agent's page: identity, Runs on,
//! model, voice, instructions, Delete; its confirms are the shell's; no
//! trigger list, whose editors are the app's dialogs), `this-device` / `ci-runner`
//! (#AOS-1: the Coding CLIs and Computer use are the daemon's, `runner::pages`)
//! (This Device's General and CI runner: the IDE's device page). A row's
//! press opens another page (`go`).
//!
//! The team: the team pages (`agents`) are the eDE Settings team's
//! ([`settings_nav`]): the document carries `teams` (`[{label, value}]`, the
//! person's teams) and `team`; the shell's header Select fires the
//! `ede-team` action with `{value}`.

use std::rc::Rc;

use eui_gpui::{binding::{Binding, BindingHost}, host::HostPlugin};
use gpui::{AnyEntity, App, AppContext as _, Entity, Global, Subscription};
use serde_json::{json, Map, Value};
use sync::Store;

#[cfg(target_os = "linux")]
use crate::ede_docs::{Changed, DocPage};
use crate::navigation::Navigation;

/// A page a settings pane asks to open next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GoTo {
    NewAgent,
    Agent(String),
    /// Account › Change email's steps.
    ChangeEmail,
    /// "Confirm it's you" ([`super::step_up_dialog`]).
    StepUp,
    /// The page this one was opened from.
    Back,
}

impl GoTo {
    /// Its `settings:` page.
    pub(crate) fn page(&self) -> String {
        match self {
            GoTo::NewAgent => "new-agent".into(),
            GoTo::Agent(id) => format!("agent:{id}"),
            GoTo::ChangeEmail => "change-email".into(),
            GoTo::StepUp => "step-up".into(),
            GoTo::Back => BACK.into(),
        }
    }
}

/// The page `go` asks for to return to the previous one (the shell's
/// Back), as `settings:back`.
pub(crate) const BACK: &str = "back";

/// How a pane opens another page: the app's window navigates, eDE's
/// Settings window is told (`go`).
pub(crate) type Go = Rc<dyn Fn(GoTo, &mut App)>;

/// The headless Navigation the eDE Settings pages share (its settings team).
struct EdeNav(Entity<Navigation>);

impl Global for EdeNav {}

pub(crate) fn settings_nav(cx: &mut App) -> Entity<Navigation> {
    if let Some(nav) = cx.try_global::<EdeNav>() {
        return nav.0.clone();
    }
    let nav = cx.new(|_| Navigation::headless_settings());
    cx.set_global(EdeNav(nav.clone()));
    nav
}

/// #AOS-1: what the bus answers for `key` when [`open`] has no page: This
/// Device and CI Runner with no `devices` row for this machine (yet, or it
/// is the daemon's under another account) read `{noDevice: true}` (the
/// holder answers only signed in: "not connected to your account yet"; the
/// watch reopens them once the row lands), anything else `null` (the
/// daemon's own pages included: never served here).
pub(crate) fn unopened(key: &str) -> Value {
    match key {
        "settings:this-device" | "settings:ci-runner" => serde_json::json!({"noDevice": true}),
        _ => Value::Null,
    }
}

#[cfg(target_os = "linux")]
/// The page `page` (a `settings:` key's rest), headless.
pub(crate) fn open(page: &str, go: crate::ede_docs::Go, changed: Changed, cx: &mut App) -> Option<Box<dyn DocPage>> {
    let go: Go = Rc::new(move |to: GoTo, cx: &mut App| go(format!("settings:{}", to.page()), cx));
    match page {
        "agents" => {
            let nav = settings_nav(cx);
            let pane = cx.new(|cx| super::agents_index::AgentsIndexPane::build(nav.clone(), go, cx));
            Some(Box::new(index_page(&pane, nav, changed, cx)))
        }
        "account" => {
            let nav = settings_nav(cx);
            let pane = cx.new(|cx| super::account::AccountPane::headless(nav, go, cx));
            cx.set_global(EdeAccount(pane.downgrade()));
            Some(Box::new(account_page(&pane, changed, cx)))
        }
        "change-email" => {
            let current = crate::queries::active_account(cx)?.email;
            let section = cx.try_global::<EdeAccount>().and_then(|account| account.0.upgrade()).map(|pane| pane.read(cx).sign_in()).unwrap_or_else(gpui::WeakEntity::new_invalid);
            let pane = cx.new(|cx| super::change_email_dialog::ChangeEmailDialogView::headless(current, section, go, cx));
            Some(Box::new(change_email_page(&pane, changed, cx)))
        }
        "step-up" => {
            let pane = super::step_up_dialog::headless(Rc::new(move |cx| go(GoTo::Back, cx)), cx)?;
            Some(Box::new(step_up_page(&pane, changed, cx)))
        }
        "voice" => {
            let pane = at_ede_rem(cx, |cx| cx.new(super::voice_prefs::VoicePrefsPane::headless));
            Some(Box::new(voice_page(&pane, changed, cx)))
        }
        // #AOS-1: `coding-clis` and `computer-use` are the daemon's pages
        // (`runner::pages`, `api::bus::DAEMON_PAGES`), never served here.
        "this-device" | "ci-runner" => {
            watch_this_device(cx);
            let row_id = crate::device_page::this_device_row_id(cx)?;
            let part = match page {
                "ci-runner" => crate::device_settings::DevicePart::Runner,
                _ => crate::device_settings::DevicePart::General,
            };
            let back: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| go(GoTo::Back, cx));
            let view = cx.new(|cx| crate::device_settings::DeviceSettingsView::headless(row_id, part, back, cx));
            Some(Box::new(DevicePage::new(view, changed, cx)))
        }
        _ => {
            let agent_id = page.strip_prefix("agent:").filter(|id| !id.is_empty())?.to_string();
            crate::session_data::agent_def(&agent_id, cx)?;
            let nav = settings_nav(cx);
            let pane = at_ede_rem(cx, |cx| cx.new(|cx| super::agent_detail::AgentDetailPane::headless(agent_id, nav, cx)));
            Some(Box::new(agent_page(&pane, changed, cx)))
        }
    }
}

#[cfg(target_os = "linux")]
/// The Agents index page over its headless pane.
pub(crate) fn index_page(pane: &Entity<super::agents_index::AgentsIndexPane>, nav: Entity<Navigation>, changed: Changed, cx: &mut App) -> PaneDoc {
    let binding = pane.read(cx).binding().clone();
    let host: Rc<dyn HostPlugin> = Rc::new(BindingHost::new(&binding, Rc::new(super::doc::ide_plugin())));
    let root = without(&at_ede_rem(cx, |cx| super::agents_index::AgentsIndexPane::document(cx)), INDEX_PRUNED);
    let root: Root = Rc::new(move |_| root.clone());
    PaneDoc::new(super::agents_index::SURFACE_ID, root, pane, &binding, host, Some(nav), |pane, cx| pane.update(cx, |pane, cx| pane.sync(cx)), changed, cx)
}

#[cfg(target_os = "linux")]
/// The Account page shown last (Change email refetches its sign-in bands).
struct EdeAccount(gpui::WeakEntity<super::account::AccountPane>);

#[cfg(target_os = "linux")]
impl Global for EdeAccount {}

#[cfg(target_os = "linux")]
/// The Account page over its headless pane.
pub(crate) fn account_page(pane: &Entity<super::account::AccountPane>, changed: Changed, cx: &mut App) -> PaneDoc {
    let binding = pane.read(cx).binding().clone();
    let host: Rc<dyn HostPlugin> = Rc::new(BindingHost::new(&binding, pane.read(cx).plugin()));
    let root = at_ede_rem(cx, |cx| super::account::AccountPane::document(cx));
    let root: Root = Rc::new(move |_| root.clone());
    PaneDoc::new(super::account::SURFACE_ID, root, pane, &binding, host, None, |pane, cx| pane.update(cx, |pane, cx| pane.sync(cx)), changed, cx)
}

#[cfg(target_os = "linux")]
/// Change email's steps over their headless view.
pub(crate) fn change_email_page(pane: &Entity<super::change_email_dialog::ChangeEmailDialogView>, changed: Changed, cx: &mut App) -> PaneDoc {
    let binding = pane.read(cx).binding().clone();
    let host: Rc<dyn HostPlugin> = Rc::new(BindingHost::new(&binding, Rc::new(super::doc::ide_plugin())));
    let root = at_ede_rem(cx, |cx| super::change_email_dialog::ChangeEmailDialogView::document(cx));
    let root: Root = Rc::new(move |_| root.clone());
    PaneDoc::new(super::change_email_dialog::SURFACE_ID, root, pane, &binding, host, None, |pane, cx| pane.update(cx, |pane, cx| pane.sync(cx)), changed, cx)
}

#[cfg(target_os = "linux")]
/// "Confirm it's you" over its headless view.
pub(crate) fn step_up_page(pane: &Entity<super::step_up_dialog::StepUpView>, changed: Changed, cx: &mut App) -> PaneDoc {
    let binding = pane.read(cx).binding().clone();
    let host: Rc<dyn HostPlugin> = Rc::new(BindingHost::new(&binding, Rc::new(super::doc::ide_plugin())));
    let root = at_ede_rem(cx, |cx| super::step_up_dialog::StepUpView::document(cx));
    let root: Root = Rc::new(move |_| root.clone());
    PaneDoc::new(super::step_up_dialog::SURFACE_ID, root, pane, &binding, host, None, |pane, cx| pane.update(cx, |pane, cx| pane.sync(cx)), changed, cx)
}

#[cfg(target_os = "linux")]
/// The Voice page over its headless pane.
pub(crate) fn voice_page(pane: &Entity<super::voice_prefs::VoicePrefsPane>, changed: Changed, cx: &mut App) -> PaneDoc {
    let binding = pane.read(cx).binding().clone();
    let host: Rc<dyn HostPlugin> = Rc::new(BindingHost::new(&binding, Rc::new(super::doc::ide_plugin())));
    let root: Root = {
        let pane = pane.downgrade();
        Rc::new(move |cx: &App| pane.upgrade().map(|pane| pane.read(cx).root().clone()).unwrap_or(Value::Null))
    };
    PaneDoc::new(super::voice_prefs::SURFACE_ID, root, pane, &binding, host, None, |pane, cx| at_ede_rem(cx, |cx| pane.update(cx, |pane, cx| pane.sync(cx))), changed, cx)
}

#[cfg(target_os = "linux")]
/// An agent's page over its headless pane.
pub(crate) fn agent_page(pane: &Entity<super::agent_detail::AgentDetailPane>, changed: Changed, cx: &mut App) -> PaneDoc {
    let binding = pane.read(cx).binding().clone();
    let plugin = pane.update(cx, |pane, cx| pane.plugin(cx));
    let host: Rc<dyn HostPlugin> = Rc::new(BindingHost::new(&binding, plugin));
    let root: Root = {
        let pane = pane.downgrade();
        Rc::new(move |cx: &App| pane.upgrade().map(|pane| without(pane.read(cx).root(), AGENT_PAGE_PRUNED)).unwrap_or(Value::Null))
    };
    PaneDoc::new(super::agent_detail::SURFACE_ID, root, pane, &binding, host, None, |pane, cx| {
        // Its document is rebuilt here (the agent's role, its voice).
        at_ede_rem(cx, |cx| {
            pane.update(cx, |pane, cx| {
                pane.sync(cx);
            })
        })
    }, changed, cx)
}

#[cfg(target_os = "linux")]
/// The device pages' row as last read, and the watch on `devices`.
struct ThisDeviceWatch {
    row_id: Option<String>,
    _subscription: Subscription,
}

#[cfg(target_os = "linux")]
impl Global for ThisDeviceWatch {}

#[cfg(target_os = "linux")]
/// #EDE-359: This Device and CI Runner are built on this machine's
/// `devices` row: once it lands, goes (removed) or is another row
/// (registered again, another account), the pages are built again
/// (`null` while there is none).
fn watch_this_device(cx: &mut App) {
    if cx.has_global::<ThisDeviceWatch>() {
        return;
    }
    let Some(store) = Store::try_global(cx) else { return };
    let devices = store.collections().devices.clone();
    let row_id = crate::device_page::this_device_row_id(cx);
    let subscription = cx.observe(&devices, |_, cx| {
        let now = crate::device_page::this_device_row_id(cx);
        if cx.try_global::<ThisDeviceWatch>().is_none_or(|watch| watch.row_id == now) {
            return;
        }
        cx.global_mut::<ThisDeviceWatch>().row_id = now;
        for key in ["settings:this-device", "settings:ci-runner"] {
            crate::ede_docs::reopen(key, cx);
        }
    });
    cx.set_global(ThisDeviceWatch { row_id, _subscription: subscription });
}

#[cfg(target_os = "linux")]
/// #EDE-359: This Device's General and CI runner tabs over the IDE's own
/// device page, headless ([`crate::device_settings`]).
struct DevicePage {
    view: Entity<crate::device_settings::DeviceSettingsView>,
    _subscriptions: Vec<Subscription>,
}

#[cfg(target_os = "linux")]
impl DevicePage {
    fn new(view: Entity<crate::device_settings::DeviceSettingsView>, changed: Changed, cx: &mut App) -> Self {
        // The page notifies itself on every change (a row delta, a write
        // landing, the lanes' tick): build the document again.
        let subscription = cx.observe(&view, move |view, cx| {
            view.update(cx, |view, cx| view.sync(cx));
            changed(cx);
        });
        Self { view, _subscriptions: vec![subscription] }
    }
}

#[cfg(target_os = "linux")]
impl DocPage for DevicePage {
    fn doc(&self, cx: &mut App) -> Value {
        self.view.read(cx).document()
    }

    fn event(&self, event: api::bus::DocEvent, cx: &mut App) -> Result<(), String> {
        crate::device_settings::headless_event(&self.view, event, cx);
        Ok(())
    }
}

/// gpui's default rem, eDE's Settings window's: its pages' literal sizes
/// match its rows' (the IDE draws at the theme's 14px).
const EDE_REM: f32 = 16.;

/// `f` with the documents it builds at [`EDE_REM`].
pub(crate) fn at_ede_rem<R>(cx: &mut App, f: impl FnOnce(&mut App) -> R) -> R {
    let outer = cx.try_global::<super::doc::InkRem>().map(|rem| rem.0);
    cx.set_global(super::doc::InkRem(EDE_REM));
    let out = f(cx);
    match outer {
        Some(rem) => cx.set_global(super::doc::InkRem(rem)),
        None => {
            cx.remove_global::<super::doc::InkRem>();
        }
    }
    out
}

#[cfg(target_os = "linux")]
/// What eDE's Agents index leaves out: New agent (its page is the app's
/// own still).
const INDEX_PRUNED: &[&str] = &["new"];

#[cfg(target_os = "linux")]
/// What eDE's agent page leaves out of the app's: the trigger list (its
/// editors are the app's dialogs).
const AGENT_PAGE_PRUNED: &[&str] = &["triggers_section"];

#[cfg(target_os = "linux")]
/// The page's document now (a page may rebuild it).
type Root = Rc<dyn Fn(&App) -> Value>;

#[cfg(target_os = "linux")]
/// `tree` without the nodes `ids` names.
pub(crate) fn without(tree: &Value, ids: &[&str]) -> Value {
    let mut tree = tree.clone();
    fn prune(node: &mut Value, ids: &[&str]) {
        if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
            children.retain(|child| !child["id"].as_str().is_some_and(|id| ids.contains(&id)));
            children.iter_mut().for_each(|child| prune(child, ids));
        }
        if let Some(slots) = node.get_mut("slots").and_then(Value::as_object_mut) {
            slots.values_mut().for_each(|child| prune(child, ids));
        }
    }
    prune(&mut tree, ids);
    tree
}

#[cfg(target_os = "linux")]
/// One settings pane, headless: its document, its binding's projection
/// and the plugin its window would route the surface's events through.
pub(crate) struct PaneDoc {
    surface_id: &'static str,
    root: Root,
    /// The pane's data model as last projected.
    data: Rc<dyn Fn(&mut App) -> Value>,
    host: Rc<dyn HostPlugin>,
    /// A team page's Navigation (its settings team).
    nav: Option<Entity<Navigation>>,
    _pane: AnyEntity,
    _subscriptions: Vec<Subscription>,
}

#[cfg(target_os = "linux")]
impl PaneDoc {
    #[allow(clippy::too_many_arguments)]
    fn new<P: 'static, S: 'static>(
        surface_id: &'static str,
        root: Root,
        pane: &Entity<P>,
        binding: &Entity<Binding<S>>,
        host: Rc<dyn HostPlugin>,
        nav: Option<Entity<Navigation>>,
        sync: fn(&Entity<P>, &mut App),
        changed: Changed,
        cx: &mut App,
    ) -> Self {
        // The pane's own observers notify it (its window re-rendered on
        // that): project again; the binding notifies a new projection.
        let mut subscriptions = Vec::new();
        {
            let changed = changed.clone();
            subscriptions.push(cx.observe(pane, move |pane, cx| {
                sync(&pane, cx);
                changed(cx);
            }));
        }
        {
            let changed = changed.clone();
            subscriptions.push(cx.observe(binding, move |_, cx| changed(cx)));
        }
        if let Some(nav) = &nav {
            let changed = changed.clone();
            subscriptions.push(cx.observe(nav, move |_, cx| changed(cx)));
        }
        if let Some(teams) = Store::try_global(cx).map(|store| store.collections().teams.clone()) {
            let changed = changed.clone();
            subscriptions.push(cx.observe(&teams, move |_, cx| changed(cx)));
        }
        sync(pane, cx);
        let (pane_for_data, binding_for_data) = (pane.clone(), binding.clone());
        let data: Rc<dyn Fn(&mut App) -> Value> = Rc::new(move |cx: &mut App| {
            sync(&pane_for_data, cx);
            binding_for_data.read(cx).shown().cloned().unwrap_or(Value::Null)
        });
        Self { surface_id, root, data, host, nav, _pane: pane.clone().into_any(), _subscriptions: subscriptions }
    }
}

#[cfg(target_os = "linux")]
/// `{a: {b: value}}` for the data-model path `/a/b`.
pub(crate) fn data_at(path: &str, value: Value) -> Value {
    let mut out = value;
    for part in path.trim_start_matches('/').split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().into_iter().rev() {
        let mut map = Map::new();
        map.insert(part.to_string(), out);
        out = Value::Object(map);
    }
    out
}

#[cfg(target_os = "linux")]
/// The person's teams as Select options (by name) and the settings team.
fn teams(nav: &Entity<Navigation>, cx: &App) -> (Vec<Value>, Option<String>) {
    let Some(store) = Store::try_global(cx) else { return (Vec::new(), None) };
    let options = store.collections().teams_sorted(cx).iter().map(|team| json!({"label": team.name, "value": team.id})).collect();
    (options, crate::navigation::settings_team_id(nav, cx))
}

#[cfg(target_os = "linux")]
impl DocPage for PaneDoc {
    fn doc(&self, cx: &mut App) -> Value {
        let data = (self.data)(cx);
        let mut doc = json!({"surfaceId": self.surface_id, "root": (self.root)(cx), "data": data_at("/pane", data)});
        if let Some(nav) = &self.nav {
            let (options, team) = teams(nav, cx);
            doc["teams"] = json!(options);
            doc["team"] = json!(team.unwrap_or_default());
        }
        doc
    }

    fn event(&self, event: api::bus::DocEvent, cx: &mut App) -> Result<(), String> {
        if let api::bus::DocEvent::Action { name, payload, .. } = &event {
            if name == "ede-team" {
                let nav = self.nav.as_ref().ok_or("not a team page")?;
                let team = payload.as_ref().and_then(|p| p.get("value")).and_then(Value::as_str).ok_or("no team")?.to_string();
                nav.update(cx, |nav, cx| {
                    nav.settings_team = Some(team);
                    cx.notify();
                });
                return Ok(());
            }
        }
        match crate::ede_docs::action_event(self.surface_id, event) {
            Ok(action) => self.host.on_action(&action, cx),
            Err(input) => self.host.on_input(&input, cx),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #AOS-1: the holder never serves the daemon's pages (`null`); a
    /// device page with no row says so, never the Connect state.
    #[test]
    fn the_holder_answers_null_for_the_daemons_pages() {
        for key in api::bus::DAEMON_PAGES {
            assert_eq!(unopened(key), Value::Null, "{key}");
        }
        assert_eq!(unopened("settings:this-device"), json!({"noDevice": true}));
        assert_eq!(unopened("settings:agent:nobody"), Value::Null);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn data_lands_at_its_path() {
        assert_eq!(data_at("/pane", json!({"a": 1})), json!({"pane": {"a": 1}}));
        assert_eq!(data_at("/a/b", json!(2)), json!({"a": {"b": 2}}));
        assert_eq!(GoTo::Agent("x".into()).page(), "agent:x");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_pruned_nodes_go() {
        let tree = json!({"id": "root", "component": "Box", "children": [{"id": "a", "component": "Text"}, {"id": "triggers_section", "component": "Box"}, {"id": "b", "component": "Box", "children": [{"id": "triggers_section", "component": "Box"}]}]});
        assert_eq!(without(&tree, AGENT_PAGE_PRUNED), json!({"id": "root", "component": "Box", "children": [{"id": "a", "component": "Text"}, {"id": "b", "component": "Box", "children": []}]}));
    }
}

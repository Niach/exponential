//! #EDE-359: eDE's demo Settings pages (`ede-shell/src/demo/holder-docs.json`),
//! the documents the headless panes publish in the bench's states. The
//! shell's `EDE_SHELL_DEMO` goldens draw them; regenerate with
//! `cargo test -p ui ede_demo_docs -- --ignored`.

use super::*;
use crate::ede_docs::DocPage;
use crate::settings::{agent_detail::AgentDetailPane, agents::AgentsPane, agents_index::AgentsIndexPane, ede};
use serde_json::{Map, Value};

fn docs() -> Value {
    let mut cx = headless();
    let docs = cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        let changed: crate::ede_docs::Changed = std::rc::Rc::new(|_| {});
        let mut docs = Map::new();

        let nav = ede::settings_nav(cx);
        let go: ede::Go = std::rc::Rc::new(|_, _| {});
        let index = cx.new(|cx| AgentsIndexPane::build(nav.clone(), go, cx));
        index.update(cx, |pane, cx| pane.show(super::agents_index::base(), cx));
        docs.insert("settings:agents".into(), ede::index_page(&index, nav, changed.clone(), cx).doc(cx));

        let clis = cx.new(AgentsPane::build);
        clis.update(cx, |pane, cx| pane.show(super::agents::agents_shot(), cx));
        docs.insert("settings:coding-clis".into(), ede::clis_page(&clis, changed.clone(), cx).doc(cx));

        let nav = ede::settings_nav(cx);
        let account = cx.new(|cx| crate::settings::account::AccountPane::headless(nav, std::rc::Rc::new(|_, _| {}), cx));
        account.update(cx, |pane, cx| pane.show(super::account::account_shot(), super::account::sign_in_shot(Some(super::account::many_ways_in())), cx));
        docs.insert("settings:account".into(), ede::account_page(&account, changed.clone(), cx).doc(cx));

        let voice = ede::at_ede_rem(cx, |cx| cx.new(crate::settings::voice_prefs::VoicePrefsPane::headless));
        voice.update(cx, |pane, cx| pane.show(crate::settings::voice_prefs::VoiceShot { settings: super::voice::voice_settings("ctrl+shift+space"), capture: None }, cx));
        docs.insert("settings:voice".into(), ede::voice_page(&voice, changed.clone(), cx).doc(cx));

        super::agent_detail::seed(super::agent_detail::agent("a1", "agent", "mint", super::agent_detail::triggers()), cx);
        let nav = ede::settings_nav(cx);
        let page = ede::at_ede_rem(cx, |cx| cx.new(|cx| AgentDetailPane::headless("a1".into(), nav, cx)));
        page.update(cx, |pane, cx| pane.show(true, Some(Ok(super::agent_detail::INSTRUCTIONS.into())), cx));
        docs.insert("settings:agent:a1".into(), ede::agent_page(&page, changed, cx).doc(cx));

        super::device::seeded(super::device::desktop_row(), cx);
        for (key, part) in [("settings:this-device", crate::device_settings::DevicePart::General), ("settings:ci-runner", crate::device_settings::DevicePart::Runner), ("settings:computer-use", crate::device_settings::DevicePart::ComputerUse)] {
            let view = cx.new(|cx| crate::device_settings::DeviceSettingsView::headless("row-1".into(), part, std::rc::Rc::new(|_| {}), cx));
            docs.insert(key.into(), view.read(cx).document());
        }
        Value::Object(docs)
    });
    std::mem::forget(cx);
    docs
}

/// Writes the demo pages (an `#[ignore]`d generator; the shell's test
/// checks the keys).
#[test]
#[ignore]
fn ede_demo_docs() {
    let docs = docs();
    for key in ["settings:agents", "settings:coding-clis", "settings:agent:a1", "settings:account", "settings:voice", "settings:this-device", "settings:ci-runner", "settings:computer-use"] {
        let doc = &docs[key];
        assert!(doc["root"].is_object() && doc["data"]["pane"].is_object(), "{key} has a document and its data: {doc}");
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ede-shell/src/demo/holder-docs.json");
    std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&docs).expect("json"))).expect("the demo pages");
}

/// A row's press on the shell's Agents page opens that agent's page.
#[test]
fn an_agent_row_opens_its_page() {
    let mut cx = headless();
    let went = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let page = cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        let went = went.clone();
        let go: crate::ede_docs::Go = std::rc::Rc::new(move |key, _| went.borrow_mut().push(key));
        crate::settings::ede::open("agents", go, std::rc::Rc::new(|_| {}), cx).expect("the Agents page")
    });
    let press = api::bus::DocEvent::Action { name: "open".into(), event: "press".into(), component_id: "agent_row".into(), context: serde_json::json!({"key": "a1"}), payload: None };
    cx.update(|cx| page.event(press, cx)).expect("handled");
    cx.run_until_parked();
    assert_eq!(*went.borrow(), vec!["settings:agent:a1".to_string()]);
    std::mem::forget((page, cx));
}

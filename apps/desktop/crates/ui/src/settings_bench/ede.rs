//! #EDE-359: eDE's demo Settings pages (`ede-shell/src/demo/holder-docs.json`),
//! the documents the headless panes publish in the bench's states. The
//! shell's `EDE_SHELL_DEMO` goldens draw them; regenerate with
//! `cargo test -p ui ede_demo_docs -- --ignored`. #EDE-361 adds the New
//! composer (`new`).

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

        // #EDE-361: the New composer on its Issue tab, as the app's
        // `new-composer-issue` shot shows it.
        composer_seed(cx);
        docs.insert("new".into(), crate::ede_composer::demo_doc("u1", "issue", "", COMPOSER_TEXT, cx));
        Value::Object(docs)
    });
    std::mem::forget(cx);
    docs
}

/// The composer golden's text (the app's `new-composer-issue` shot's).
const COMPOSER_TEXT: &str = "Profiled on a mid-range device, most of the time goes to the font load before the first frame.";

/// #EDE-361: two teams, Acme's Mobile App board, its people and labels, the
/// viewer's Assistant and Acme's agents.
fn composer_seed(cx: &mut gpui::App) {
    fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &gpui::Entity<sync::Collection<T>>, rows: Value, cx: &mut gpui::App) {
        collection.update(cx, |c, cx| {
            for row in rows.as_array().expect("rows") {
                let row: T = serde_json::from_value(row.clone()).expect("a store row");
                c.seed(row.key(), row);
            }
            cx.notify();
        });
    }
    let c = sync::Store::global(cx).collections().clone();
    seed(&c.teams, serde_json::json!([{"id": "acme", "name": "Acme"}, {"id": "side", "name": "Side project"}]), cx);
    seed(&c.boards, serde_json::json!([{"id": "mobile", "team_id": "acme", "name": "Mobile App", "prefix": "APP", "repository_id": "r1", "sort_order": 1}, {"id": "ideas", "team_id": "side", "name": "Ideas", "prefix": "IDEA", "sort_order": 1}]), cx);
    seed(&c.users, serde_json::json!([{"id": "u1", "name": "Alex", "email": "alex@example.com"}, {"id": "u2", "name": "Sam", "email": "sam@example.com"}]), cx);
    seed(&c.team_members, serde_json::json!([{"id": "m1", "team_id": "acme", "user_id": "u1"}, {"id": "m2", "team_id": "acme", "user_id": "u2"}, {"id": "m3", "team_id": "side", "user_id": "u1"}]), cx);
    seed(&c.labels, serde_json::json!([{"id": "l1", "team_id": "acme", "name": "Bug", "color": "#ef4444"}, {"id": "l2", "team_id": "acme", "name": "Performance", "color": "#3b82f6"}]), cx);
    seed(&c.agents, serde_json::json!([
        {"id": "assistant", "name": "Assistant", "role": "assistant", "owner_id": "u1", "sort_order": 0},
        {"id": "crm", "team_id": "acme", "name": "CRM", "role": "agent", "icon": "briefcase", "color": "#6366f1", "sort_order": 1},
        {"id": "invoices", "team_id": "acme", "name": "Invoices", "role": "agent", "icon": "file-text", "color": "#14b8a6", "sort_order": 2},
        {"id": "leave", "team_id": "acme", "name": "Leave planner", "role": "agent", "icon": "calendar", "color": "#0ea5e9", "sort_order": 3},
    ]), cx);
}

/// Writes the demo pages (an `#[ignore]`d generator; the shell's test
/// checks the keys).
#[test]
#[ignore]
fn ede_demo_docs() {
    let docs = docs();
    for key in ["settings:agents", "settings:coding-clis", "settings:agent:a1", "settings:account", "settings:voice"] {
        let doc = &docs[key];
        assert!(doc["root"].is_object() && doc["data"]["pane"].is_object(), "{key} has a document and its data: {doc}");
    }
    assert!(docs["new"]["root"].is_object() && docs["new"]["data"]["draft"].is_object(), "the composer has a document and its draft");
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

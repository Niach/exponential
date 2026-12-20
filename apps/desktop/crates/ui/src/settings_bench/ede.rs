//! #EDE-359: eDE's demo Settings pages (`ede-shell/src/demo/holder-docs.json`),
//! the documents the headless panes publish in the bench's states. The
//! shell's `EDE_SHELL_DEMO` goldens draw them; regenerate with
//! `cargo test -p ui ede_demo_docs -- --ignored`. #EDE-361 adds the New
//! composer (`new`), #EDE-363 an issue and a board (`issue:APP-5`,
//! `board:mobile`), #EDE-362 the Chats list (`chats`) and Needs you
//! (`needs-you`).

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
        // #EDE-361: the New composer on its Issue tab, as the app's
        // `new-composer-issue` shot shows it.
        composer_seed(cx);
        docs.insert("new".into(), crate::ede_composer::demo_doc("u1", "issue", "", COMPOSER_TEXT, cx));
        // #EDE-363: Acme's Mobile App board and its issue APP-5, as the
        // app's `board` and `issue-detail` shots show them.
        issue_seed(cx);
        docs.insert("issue:APP-5".into(), crate::ede_issue::demo_doc("APP-5", cx));
        docs.insert("board:mobile".into(), crate::ede_board::demo_doc("mobile", cx));
        // #EDE-362: the Chats list and Needs you, built from the catalogue.
        docs.insert(crate::ede_chats::PAGE.into(), crate::ede_chats::demo_doc());
        docs.insert(crate::ede_needs_you::PAGE.into(), crate::ede_needs_you::demo_doc());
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

/// #EDE-363: the Mobile App board's issues (the app's `board` shot), APP-5's
/// description, sub-issue, comments, session and pull request.
fn issue_seed(cx: &mut gpui::App) {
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
    let issue = |n: u32, title: &str, status: &str, priority: &str, assignee: Option<&str>| {
        serde_json::json!({"id": format!("i{n}"), "board_id": "mobile", "number": n, "identifier": format!("APP-{n}"), "title": title, "status": status, "priority": priority, "assignee_id": assignee, "created_at": "2026-12-12T09:00:00Z", "updated_at": "2026-12-16T09:00:00Z"})
    };
    let mut five = issue(5, "Reduce cold start below 800 ms", "in_progress", "urgent", Some("u2"));
    five["description"] = serde_json::json!(ISSUE_DESCRIPTION);
    seed(&c.issues, serde_json::json!([
        issue(6, "Push notification deep links open the wrong tab", "backlog", "urgent", Some("u1")),
        issue(7, "Add drag-and-drop reordering on the board", "backlog", "high", Some("u2")),
        issue(9, "Offline queue for issue edits", "backlog", "medium", None),
        five,
        issue(3, "Dark mode contrast pass across settings", "in_progress", "high", Some("u1")),
        issue(14, "Group board issues by assignee", "in_review", "medium", Some("u1")),
        issue(16, "Fix flaky scroll restore on the issue list", "done", "high", Some("u2")),
        issue(21, "Defer shape subscribe until after first frame", "done", "medium", Some("u2")),
    ]), cx);
    seed(&c.issue_labels, serde_json::json!([{"id": "il1", "issue_id": "i5", "label_id": "l2"}, {"id": "il2", "issue_id": "i6", "label_id": "l1"}, {"id": "il3", "issue_id": "i16", "label_id": "l1"}]), cx);
    seed(&c.issue_relations, serde_json::json!([{"id": "r1", "issue_id": "i5", "related_issue_id": "i21", "type": "parent"}, {"id": "r2", "issue_id": "i5", "related_issue_id": "i9", "type": "blocks"}]), cx);
    seed(&c.sessions, serde_json::json!([{"id": "s1", "team_id": "acme", "root_id": "s1", "title": "Profile the cold start", "status": "active", "busy": true, "shared": true, "created_at": "2026-12-17T09:00:00Z", "updated_at": "2026-12-17T12:00:00Z"}]), cx);
    seed(&c.session_issues, serde_json::json!([{"id": "si1", "session_id": "s1", "issue_id": "i5"}]), cx);
    seed(&c.pull_requests, serde_json::json!([{"id": "p1", "team_id": "acme", "number": 482, "title": "Defer the shape subscribe until after first frame", "state": "open", "head": "exp/app-5", "base": "master", "checks_state": "success", "created_at": "2026-12-17T12:00:00Z"}]), cx);
    seed(&c.pull_request_issues, serde_json::json!([{"id": "pi1", "pull_request_id": "p1", "issue_id": "i5"}]), cx);
    seed(&c.comments, serde_json::json!([
        {"id": "c1", "issue_id": "i5", "author_id": "u1", "audience": "team", "body": "Profiled on a mid-range device: the shape subscribe alone is **410 ms**. Deferring it until after first frame gets us to ~750 ms cold.", "created_at": "2026-12-17T10:00:00Z"},
        {"id": "c2", "issue_id": "i5", "author_id": "u2", "parent_id": "c1", "audience": "team", "body": "Nice find. I'll take the board snapshot cache.", "created_at": "2026-12-17T11:00:00Z"},
    ]), cx);
}

/// APP-5's description (the app's `issue-detail` shot's).
const ISSUE_DESCRIPTION: &str = "Startup profiling shows most of the time goes into the sync bootstrap, not rendering.\n\n- [x] Profile app launch end-to-end\n- [x] Defer shape subscribe until after first frame\n- [ ] Lazy-load the markdown editor\n- [ ] Cache the last board snapshot for instant paint\n\nTarget is `<800ms` cold on a mid-range device.";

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
    assert!(docs["new"]["root"].is_object() && docs["new"]["data"]["draft"].is_object(), "the composer has a document and its draft");
    assert!(docs["issue:APP-5"]["root"].is_object() && docs["issue:APP-5"]["data"]["title"] == "Reduce cold start below 800 ms", "the issue has a document and its title");
    assert!(docs["board:mobile"]["root"].is_object(), "the board has a document");
    assert!(docs["chats"]["root"].is_object() && docs["needs-you"]["root"].is_object(), "the Chats list and Needs you have their documents");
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

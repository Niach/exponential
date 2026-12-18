//! #EXP-2763 (composer-context-row.json, composer-menu.json `teamsPick`):
//! an EXISTING chat's composer has no team pick: no scope pill under the
//! box, no team chips, and a send never carries `scopeTeamIds` (the teams
//! the chat was started with ride on unchanged).

use gpui::{Entity, VisualTestContext};
use serde_json::json;
use sync::Store;

use super::{ComposerEvent, SteerSessionView};

const SESSION: &str = "c81d4e2e-bcf2-11e6-869b-7df92533d2db";

fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut gpui::App) {
    collection.update(cx, |c, cx| {
        for row in rows.as_array().unwrap() {
            let row: T = serde_json::from_value(row.clone()).unwrap();
            c.seed(row.key(), row);
        }
        cx.notify();
    });
}

struct Harness<'a> {
    steer: Entity<SteerSessionView>,
    cx: &'a mut VisualTestContext,
    _dir: tempfile::TempDir,
}

/// The viewer (`u1`, teams One / Three / Two) on the session `row` (merged
/// over a plain root they started in team One).
fn harness(row: serde_json::Value, cx: &mut gpui::TestAppContext) -> Harness<'_> {
    let dir = crate::test_home::tempdir().unwrap();
    std::fs::write(
        dir.path().join("accounts.json"),
        // A closed port: a send fails at once and never leaves the machine.
        json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:9", "userId": "u1", "email": "me@example.test", "name": "Me"}]}).to_string(),
    )
    .unwrap();
    let db = dir.path().join("local.sqlite");
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    let data = dir.path().to_path_buf();
    let mut session = json!({
        "id": SESSION, "team_id": "t1", "root_id": SESSION, "user_id": "u1", "status": "idle", "shared": false, "device_id": "d1",
        "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T09:00:00.000Z",
    });
    session.as_object_mut().unwrap().extend(row.as_object().unwrap().clone());
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        crate::init(cx);
        cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data });
        cx.set_global(crate::session_outbox::SessionOutbox::in_memory_for_test());
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        Store::global(cx).clone().connect_local("acc", &db, rx, cx).unwrap();
        let c = Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "One", "slug": "one"}, {"id": "t2", "name": "Two", "slug": "two"}, {"id": "t3", "name": "Three", "slug": "three"}]), cx);
        seed(&c.agents, json!([{"id": "as1", "team_id": "t1", "name": "Assistant", "role": "assistant", "owner_id": "u1"}]), cx);
        seed(&c.sessions, json!([session]), cx);
    });
    cx.run_until_parked();
    let (screen, vcx) = cx.add_window_view(|window, cx| crate::session_screen::SessionScreenView::new(SESSION.to_string(), window, cx));
    vcx.run_until_parked();
    let steer = screen.read_with(vcx, |screen, _| screen.inner().clone());
    Harness { steer, cx: vcx, _dir: dir }
}

impl Harness<'_> {
    /// The composer strip's chips (#EXP-2321: never a team's).
    fn chips(&mut self) -> Vec<String> {
        let steer = self.steer.clone();
        let files = self.cx.update(|window, cx| steer.update(cx, |steer, cx| steer.composer_frame(window, cx).files));
        files["items"].as_array().unwrap().iter().map(|item| item["key"].as_str().unwrap().to_string()).collect()
    }

    /// The row's team value and the frame's scope pill (#EXP-2763: neither).
    fn scope(&mut self) -> (bool, Option<String>) {
        let steer = self.steer.clone();
        self.cx.update(|window, cx| steer.update(cx, |steer, cx| (steer.context_values(cx).0, steer.composer_frame(window, cx).scope)))
    }

    fn event(&mut self, event: ComposerEvent) {
        let steer = self.steer.clone();
        self.cx.update(|window, cx| steer.update(cx, |steer, cx| steer.on_composer_event(event, window, cx)));
        self.cx.run_until_parked();
    }

    /// Sends `text`; the `scopeTeamIds` key it went out with.
    fn send(&mut self, text: &str) -> Option<serde_json::Value> {
        self.event(ComposerEvent::Send(text.into()));
        let input = self.cx.update(|_, cx| crate::session_outbox::sent_input_for_test(SESSION, text, cx)).expect("the send went to the outbox");
        assert_eq!(input.session_id.as_deref(), Some(SESSION));
        serde_json::to_value(input).unwrap().as_object().unwrap().get("scopeTeamIds").cloned()
    }
}

#[gpui::test]
fn a_plain_roots_composer_has_no_team_pick(cx: &mut gpui::TestAppContext) {
    for row in [json!({}), json!({"scope_team_ids": ["t2"]})] {
        let mut cx = cx.clone();
        let mut h = harness(row.clone(), &mut cx);
        assert_eq!(h.chips(), Vec::<String>::new(), "{row}");
        assert_eq!(h.scope(), (false, None), "{row}: no team value, no scope pill");
        assert_eq!(h.send("hello"), None, "{row}: the stored pick is never sent again");
    }
}

/// Another member's plain root, a team agent's and an app's editor carry no pick.
#[gpui::test]
fn no_teams_pick_off_a_plain_own_root(cx: &mut gpui::TestAppContext) {
    for row in [
        json!({"user_id": "u2", "shared": true}),
        json!({"agent_id": "agent1"}),
        json!({"app_id": "app1"}),
    ] {
        let mut cx = cx.clone();
        let mut h = harness(row.clone(), &mut cx);
        assert_eq!(h.chips(), Vec::<String>::new(), "{row}");
        assert_eq!(h.scope(), (false, None), "{row}");
        assert_eq!(h.send("hello"), None, "{row}");
    }
}

/// #EXP-2782: the viewer's own Assistant conversation has no team scope: no
/// pill, and its turns never carry `scopeTeamIds` (a stored pick included).
#[gpui::test]
fn the_assistants_composer_has_no_team_scope(cx: &mut gpui::TestAppContext) {
    for row in [json!({"agent_id": "as1"}), json!({"agent_id": "as1", "scope_team_ids": ["t2"]})] {
        let mut cx = cx.clone();
        let mut h = harness(row.clone(), &mut cx);
        assert_eq!(h.scope(), (false, None), "{row}");
        assert_eq!(h.send("hello"), None, "{row}");
    }
}

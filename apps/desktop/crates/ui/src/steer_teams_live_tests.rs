//! #EXP-2122 (composer-menu.json `teams`, `teamsPick.plainCases`): the live
//! session composer of a PLAIN own root (no agent, no app) shows the scope
//! pill, a toggle rides the next send, an untouched send leaves
//! `scopeTeamIds` out. #EXP-2321: no team chips; the shortcuts set a whole
//! pick, its own team is locked.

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
    let dir = tempfile::tempdir().unwrap();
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

    /// A shortcut chip pressed (`None` = All teams).
    fn shortcut(&mut self, team_ids: Option<Vec<String>>) {
        let pill = self.steer.update(self.cx, |steer, cx| steer.scope_pill(cx)).expect("the pill");
        let pick = pill.multi_pick.expect("the multi arm");
        self.cx.update(|window, cx| (pick.on_set)(team_ids, window, cx));
        self.cx.run_until_parked();
    }

    /// The scope pill's checked teams (`None` = no pill).
    fn row(&mut self) -> Option<Vec<String>> {
        self.steer.update(self.cx, |steer, cx| steer.scope_pill(cx)).map(|pill| pill.value.team_ids.unwrap_or_default())
    }

    /// What the pill reads (#EXP-2696: the one-line reply puts it left of
    /// the text, the frame's leading scope).
    fn label(&mut self) -> Option<String> {
        let steer = self.steer.clone();
        self.cx.update(|window, cx| {
            steer.update(cx, |steer, cx| {
                let label = steer.scope_pill(cx).map(|pill| pill.label(cx));
                let start = steer.context_values(cx).0;
                assert_eq!(steer.composer_frame(window, cx).scope, if start { label.clone() } else { None }, "the pill sits left of the text");
                label
            })
        })
    }

    /// A row of the pill's popup, pressed.
    fn toggle(&mut self, team: &str) {
        let pill = self.steer.update(self.cx, |steer, cx| steer.scope_pill(cx)).expect("the pill");
        self.cx.update(|window, cx| (pill.on_pick)(team.into(), window, cx));
        self.cx.run_until_parked();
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
fn a_plain_roots_composer_carries_its_teams_pick(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), cx);
    // Untouched: the pill names its own team (#EXP-2625: the checked
    // `Only <team>` preset), and no key on a send.
    assert_eq!(h.chips(), Vec::<String>::new());
    assert_eq!(h.label().as_deref(), Some("Only One"));
    assert_eq!(h.row(), Some(vec!["t1".to_string()]));
    assert_eq!(h.send("untouched"), None);

    // A toggle: the pill names both (no chips), and the next send names the OTHER team.
    h.toggle("t2");
    assert_eq!(h.label().as_deref(), Some("2 teams"));
    assert_eq!(h.chips(), Vec::<String>::new(), "#EXP-2321: no team chips");
    assert_eq!(h.send("toggled"), Some(json!(["t2"])));

    // Toggled back: what is stored again, so the key goes out no more.
    h.toggle("t2");
    assert_eq!(h.row(), Some(vec!["t1".to_string()]));
    assert_eq!(h.send("back"), None);

    // Its own team is locked, whatever is taken off.
    h.toggle("t3");
    h.toggle("t1");
    assert!(h.row().unwrap().contains(&"t1".to_string()));

    // The shortcuts: All teams, then Only this team (its own).
    h.shortcut(None);
    assert_eq!(h.label().as_deref(), Some("All teams"));
    h.shortcut(Some(vec!["t1".to_string()]));
    assert_eq!(h.row(), Some(vec!["t1".to_string()]));
    let pill = h.steer.update(h.cx, |steer, cx| steer.scope_pill(cx)).expect("the pill");
    let pick = pill.multi_pick.expect("the multi arm");
    assert_eq!((pick.current.as_deref(), pick.locked.as_deref()), (Some("t1"), Some("t1")));
}

#[gpui::test]
fn a_plain_roots_stored_pick_shows_and_clears(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({"scope_team_ids": ["t2"]}), cx);
    let mut row = h.row().unwrap();
    row.sort();
    assert_eq!(row, ["t1", "t2"]);
    assert_eq!(h.send("stored"), None, "the stored pick is never sent again");
    h.toggle("t2");
    assert_eq!(h.row(), Some(vec!["t1".to_string()]));
    assert_eq!(h.send("cleared"), Some(serde_json::Value::Null), "its own team only");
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
        assert_eq!(h.row(), None, "{row}");
        assert_eq!(h.send("hello"), None, "{row}");
    }
}

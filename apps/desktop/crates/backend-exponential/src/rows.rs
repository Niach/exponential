//! The synced shapes as the runner core's work (#EXP-2750: moved here from
//! the daemon and `coding::pickup`): whole-table and narrowed reads of the
//! daemon's store, the session rows a pass plans over (as
//! [`WorkItem`]s), the messages it reads (keyed by session), the server's
//! move records, and the side tables a launch reads (sandbox rows, a
//! root's issues).

use std::collections::HashSet;

use domain::rows::{MessageRow, SessionRow};
use runner_core::backend::{MoveRecord, WorkSnapshot};
use runner_core::work::{WorkItem, WorkMessage};

/// The session pickup's work off `store`: every synced session row (as a
/// [`WorkItem`]), the messages of the sessions a pass may act on (those
/// naming `device_id` and not ended, and `held`: the ones whose engine
/// runs here) with the eNet arrivals ahead of their synced copy merged in,
/// the server's move records once `events` synced, and whether the
/// `sessions` shape is caught up.
pub fn snapshot(
    store: &sync::store::ShapeStore,
    device_id: &str,
    held: impl IntoIterator<Item = String>,
    events_synced: bool,
) -> WorkSnapshot {
    let items = runner_core::work::items(&read_shape_rows::<SessionRow>(store, "sessions"));
    let mut messages = read_keyed_messages(store, &pickup_session_ids(&items, device_id, held));
    // EXP-1458: agent-to-agent messages that came over eNet ahead of their
    // synced copy (deduped by id against it).
    coding::direct_inbox::merge(&mut messages);
    WorkSnapshot {
        items,
        messages: runner_core::work::messages(&messages),
        moves: if events_synced { read_move_records(store) } else { Vec::new() },
        complete: sessions_complete(store),
    }
}

/// One synced session as the runner core's work.
pub fn session_item(store: &sync::store::ShapeStore, session_id: &str) -> Option<WorkItem> {
    session_row(store, session_id).map(WorkItem::from)
}

/// The messages of `session_ids` as the runner core's work.
pub fn work_messages(store: &sync::store::ShapeStore, session_ids: &[String]) -> Vec<WorkMessage> {
    runner_core::work::messages(&read_keyed_messages(store, session_ids))
}

/// EXP-1542: the server-emitted event recording a move (`session.moved`,
/// payload `{sessionId, continuationId, fromDeviceId, toDeviceId}`) and its
/// source's hand-off (`session.handed_off`, payload `{moveId, outcome}`).
pub const SESSION_MOVED_EVENT: &str = "session.moved";
pub const SESSION_HANDED_OFF_EVENT: &str = "session.handed_off";

/// EXP-1542: the moves in the synced `events` (SERVER-emitted only: an
/// agent's `events_emit` of the same name is no record).
pub fn move_records(events: &[domain::rows::EventRow]) -> Vec<MoveRecord> {
    let by_server = |event: &&domain::rows::EventRow| event.emitted_by.as_deref() == Some("server");
    let field = |event: &domain::rows::EventRow, key: &str| {
        event
            .payload
            .as_ref()
            .and_then(|payload| payload.get(key))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let handed: HashSet<String> = events
        .iter()
        .filter(by_server)
        .filter(|event| event.name.as_deref() == Some(SESSION_HANDED_OFF_EVENT))
        .filter_map(|event| field(event, "moveId"))
        .collect();
    let mut moves: Vec<MoveRecord> = events
        .iter()
        .filter(by_server)
        .filter(|event| event.name.as_deref() == Some(SESSION_MOVED_EVENT))
        .filter_map(|event| {
            Some(MoveRecord {
                id: event.id.clone(),
                session_id: field(event, "sessionId")?,
                from_device_id: field(event, "fromDeviceId")?,
                handed_off: handed.contains(&event.id),
            })
        })
        .collect();
    moves.sort_by(|a, b| a.id.cmp(&b.id));
    moves
}

/// #EXP-2231: the rows `coding::session_sandbox::decide` reads for `row`:
/// this device's (`devices`, by its `device_id`) and the tree's root's owner.
pub fn sandbox_rows(store: &sync::store::ShapeStore, this_device: &str, row: &WorkItem) -> coding::session_sandbox::Rows {
    let device = read_shape_rows_where::<domain::rows::DeviceRow>(store, "devices", "device_id", &[this_device]).into_iter().next();
    let root = row.root_id_or_self();
    let root_user_id = if root == row.id { row.user_id.clone() } else { session_row(store, root).and_then(|root| root.user_id) };
    coding::session_sandbox::Rows { device, root_user_id }
}

/// One synced `sessions` row, point-read by primary key (§5.8).
pub fn session_row(store: &sync::store::ShapeStore, session_id: &str) -> Option<SessionRow> {
    let spec = sync::shapes::shape_by_name("sessions")?;
    let row = store
        .read_by_key(spec, &sync::protocol::RowKey::Single(session_id.to_string()))
        .ok()??;
    serde_json::from_value(serde_json::Value::Object(row)).ok()
}

/// A root's linked issue identifiers in link order (`session_issues` ⋈
/// `issues`) — the branch name and the run's label. Issues not synced here
/// are skipped.
pub fn root_issue_identifiers(store: &sync::store::ShapeStore, root_id: &str) -> Vec<String> {
    let links = read_shape_rows::<domain::rows::SessionIssueRow>(store, "session_issues");
    ordered_issue_ids(links, root_id)
        .into_iter()
        .filter_map(|issue_id| issue_field(store, &issue_id, "identifier"))
        .collect()
}

/// A root's linked issue ids in `sort_order`, ties by
/// row id (pure, unit-tested).
pub fn ordered_issue_ids(
    links: Vec<domain::rows::SessionIssueRow>,
    root_id: &str,
) -> Vec<String> {
    let order = |link: &domain::rows::SessionIssueRow| link.sort_order.unwrap_or(0.0);
    let mut links: Vec<_> = links
        .into_iter()
        .filter(|link| link.session_id == root_id)
        .collect();
    links.sort_by(|a, b| order(a).total_cmp(&order(b)).then_with(|| a.id.cmp(&b.id)));
    links.into_iter().map(|link| link.issue_id).collect()
}

/// Hydrate a whole shape table into row structs (§5.5 tolerant decode — an
/// undecodable row is dropped, never fatal). A shape the sync crate has no
/// spec for reads empty.
pub fn read_shape_rows<T: serde::de::DeserializeOwned>(
    store: &sync::store::ShapeStore,
    shape: &str,
) -> Vec<T> {
    let Some(spec) = sync::shapes::shape_by_name(shape) else {
        return Vec::new();
    };
    match store.read_all(spec) {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|row| serde_json::from_value(serde_json::Value::Object(row)).ok())
            .collect(),
        Err(err) => {
            log::debug!("sync: reading the {shape} table failed: {err}");
            Vec::new()
        }
    }
}

/// #EXP-1730: the synced messages of `session_ids`, keyed by their own
/// `session_id` (`domain::message_session::key_messages_by_session`).
/// #EXP-1821: never the whole table: hydrating every message the team ever
/// wrote on each pass held the daemon near 1 GB at idle.
pub fn read_keyed_messages(store: &sync::store::ShapeStore, session_ids: &[String]) -> Vec<MessageRow> {
    let ids: Vec<&str> = session_ids.iter().map(String::as_str).collect();
    let messages = read_shape_rows_where::<MessageRow>(store, "messages", "session_id", &ids);
    domain::message_session::key_messages_by_session(&messages)
}

/// #EXP-1821: [`read_shape_rows`] narrowed to the rows whose `column` is one
/// of `values` (`ShapeStore::read_where_in`).
pub fn read_shape_rows_where<T: serde::de::DeserializeOwned>(
    store: &sync::store::ShapeStore,
    shape: &str,
    column: &str,
    values: &[&str],
) -> Vec<T> {
    let Some(spec) = sync::shapes::shape_by_name(shape) else {
        return Vec::new();
    };
    match store.read_where_in(spec, column, values) {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|row| serde_json::from_value(serde_json::Value::Object(row)).ok())
            .collect(),
        Err(err) => {
            log::debug!("sync: reading the {shape} table failed: {err}");
            Vec::new()
        }
    }
}

/// #EXP-1821: the server's move records (`coding::pickup::move_records`)
/// from the only two event names they read, not the whole team stream.
/// #FEED-359: the `sessions` shape is caught up (live, no refetch in
/// flight): only then is a row missing from it gone (`PickupInput::sessions_complete`).
pub fn sessions_complete(store: &sync::store::ShapeStore) -> bool {
    matches!(store.shape_state("sessions"), Ok(Some(state)) if state.is_live && !state.needs_refetch)
}

pub fn read_move_records(store: &sync::store::ShapeStore) -> Vec<MoveRecord> {
    move_records(&read_shape_rows_where::<domain::rows::EventRow>(
        store,
        "events",
        "name",
        &[SESSION_MOVED_EVENT, SESSION_HANDED_OFF_EVENT],
    ))
}

/// #EXP-1821: the sessions a pickup pass reads messages for. `plan` and the
/// re-claim only ever act on a row naming this device that is not ended
/// (launch, resume, revive, continue, re-claim) or on a session whose
/// engine runs here (`held`: deliveries, answers, revokes, the kill's
/// hand-off), so every other session's messages change nothing.
pub fn pickup_session_ids(
    rows: &[WorkItem],
    device_id: &str,
    held: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .iter()
        .filter(|row| row.on_device(device_id) && !row.status_is(domain::contract::SESSION_STATUS_ENDED))
        .map(|row| row.id.clone())
        .chain(held)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// One column of one issue, point-read by primary key (§5.8).
pub fn issue_field(store: &sync::store::ShapeStore, issue_id: &str, column: &str) -> Option<String> {
    let spec = sync::shapes::shape_by_name("issues")?;
    let row = store
        .read_by_key(spec, &sync::protocol::RowKey::Single(issue_id.to_string()))
        .ok()??;
    row.get(column)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "dev-1";

    /// EXP-1542: the records come off the synced events, SERVER-emitted
    /// only (an agent's `events_emit` of the same name is none), a
    /// `session.handed_off` naming the move marks it done.
    #[test]
    fn move_records_read_the_servers_events_only() {
        let event = |id: &str, name: &str, by: &str, payload: serde_json::Value| domain::rows::EventRow {
            id: id.to_string(),
            team_id: Some("team-1".to_string()),
            name: Some(name.to_string()),
            payload: Some(payload),
            emitted_by: Some(by.to_string()),
            session_id: None,
            user_id: None,
            created_at: None,
        };
        let moved = |id: &str, by: &str| {
            event(id, SESSION_MOVED_EVENT, by, serde_json::json!({"sessionId": "s1", "continuationId": "s2", "fromDeviceId": DEV, "toDeviceId": "dev-b"}))
        };
        let events = vec![
            moved("e1", "server"),
            moved("e2", "session"),
            moved("e3", "server"),
            event("e4", SESSION_HANDED_OFF_EVENT, "server", serde_json::json!({"moveId": "e1", "outcome": "pushed"})),
            event("e5", SESSION_HANDED_OFF_EVENT, "session", serde_json::json!({"moveId": "e3", "outcome": "pushed"})),
            event("e6", SESSION_MOVED_EVENT, "server", serde_json::json!({"sessionId": "s1"})),
        ];
        let records = move_records(&events);
        assert_eq!(
            records,
            vec![
                MoveRecord { id: "e1".to_string(), session_id: "s1".to_string(), from_device_id: DEV.to_string(), handed_off: true },
                MoveRecord { id: "e3".to_string(), session_id: "s1".to_string(), from_device_id: DEV.to_string(), handed_off: false },
            ]
        );
    }

    /// The branch and label follow the chat's link order — `sort_order`
    /// as a number, never as text; other roots' links never leak in.
    #[test]
    fn a_roots_issues_come_in_link_order() {
        let link = |id: &str, session: &str, issue: &str, order: serde_json::Value| {
            serde_json::from_value::<domain::rows::SessionIssueRow>(serde_json::json!({
                "id": id, "session_id": session, "issue_id": issue, "sort_order": order,
            }))
            .expect("link decodes")
        };
        let links = vec![
            link("l1", "root", "i-ten", serde_json::json!("10")),
            link("l2", "root", "i-two", serde_json::json!("2")),
            link("l3", "other", "i-x", serde_json::json!("1")),
            link("l4", "root", "i-three", serde_json::json!(3.0)),
        ];
        assert_eq!(ordered_issue_ids(links, "root"), vec!["i-two", "i-three", "i-ten"]);
    }

    /// #EXP-1821: a pass reads the messages of this device's live rows and
    /// of the engines it holds, never the whole team's.
    #[test]
    fn a_pass_reads_only_its_own_sessions_messages() {
        let row = |id: &str, device: &str, status: &str| -> WorkItem {
            WorkItem { id: id.to_string(), device_id: Some(device.to_string()), status: Some(status.to_string()), ..WorkItem::default() }
        };
        let rows = vec![
            row("queued-here", "d1", "queued"),
            row("idle-here", "d1", "idle"),
            row("ended-here", "d1", "ended"),
            row("elsewhere", "d2", "running"),
            row("moved-away", "d2", "running"),
        ];
        assert_eq!(
            pickup_session_ids(&rows, "d1", ["moved-away".to_string(), "idle-here".to_string()]),
            ["idle-here", "moved-away", "queued-here"]
        );
    }

    /// #EXP-2231: `decide`, the label and the allowed hosts from the rows the
    /// daemon's own pipeline stored (Electric's text values).
    #[test]
    fn the_sandbox_reads_the_daemons_synced_device_row() {
        use sync::protocol::{RowKey, ShapeMessage};
        let dir = std::env::temp_dir().join(format!("exp-sandbox-rows-{}", std::process::id()));
        let store = sync::store::ShapeStore::open(&dir.join("sync-cli.sqlite")).unwrap();
        let insert = |value: serde_json::Value| ShapeMessage::Insert {
            key: RowKey::Single(value["id"].as_str().unwrap().to_string()),
            value: value.as_object().unwrap().clone(),
        };
        let put = |shape: &str, rows: Vec<serde_json::Value>| {
            let spec = sync::shapes::shape_by_name(shape).unwrap();
            store.apply_batch(spec, &rows.into_iter().map(insert).collect::<Vec<_>>(), None).unwrap();
        };
        put(
            "devices",
            vec![
                serde_json::json!({"id": "row-1", "device_id": "dev-1", "user_id": "owner", "label": "mint", "sandbox": "true", "sandbox_hosts": "{10.0.0.5:5432,127.0.0.1:22}", "shared_team_ids": "{t1}"}),
                serde_json::json!({"id": "row-2", "device_id": "dev-2", "user_id": "owner", "label": "other", "sandbox": "false"}),
            ],
        );
        put(
            "sessions",
            vec![
                serde_json::json!({"id": "root-mira", "user_id": "mira", "team_id": "t1"}),
                serde_json::json!({"id": "root-owner", "user_id": "owner", "team_id": "t1"}),
            ],
        );
        let child = |root: &str| -> WorkItem { serde_json::from_value::<SessionRow>(serde_json::json!({"id": format!("c-{root}"), "root_id": root, "parent_id": root, "user_id": "owner", "team_id": "t1"})).unwrap().into() };
        let rows = sandbox_rows(&store, "dev-1", &child("root-mira"));
        let device = rows.device.as_ref().expect("this device's row");
        assert_eq!(device.label.as_deref(), Some("mint"));
        assert_eq!(rows.root_user_id.as_deref(), Some("mira"));
        assert!(coding::session_sandbox::decide(&child("root-mira"), &rows), "a teammate's tree is sandboxed");
        assert!(!coding::session_sandbox::decide(&child("root-owner"), &sandbox_rows(&store, "dev-1", &child("root-owner"))), "the owner's own is not");
        assert!(!coding::session_sandbox::decide(&child("root-mira"), &sandbox_rows(&store, "dev-2", &child("root-mira"))), "a device with the sandbox off");
        // The owner's allowed hosts reach the launcher (loopback never).
        let hosts = coding::session_sandbox::resolve_hosts(&device.sandbox_hosts);
        assert_eq!(hosts, vec![("10.0.0.5".to_string(), "10.0.0.5:5432".parse().unwrap())]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

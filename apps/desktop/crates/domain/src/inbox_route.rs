//! #EXP-1456: where an inbox row (and its toast) opens ×4. An issue row opens
//! its issue; an issue-less row naming a session opens that session (an
//! agent's question or plan, a mention, a wall); [`session_target`] is the
//! session entity ref's rule; #EXP-1534: an `agent_signed_out` row opens its
//! device's settings; #VAPP-356: an app's own notification opens the app on
//! its screen. Byte-locked by
//! `packages/domain-contract/fixtures/inbox-route.json`; mirrors TS
//! `src/inbox-route.ts`, iOS `InboxRoute.swift`, Android `InboxRoute.kt`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::contract::{
    NOTIFICATION_TYPE_AGENT_MESSAGE, NOTIFICATION_TYPE_AGENT_SIGNED_OUT, NOTIFICATION_TYPE_SESSION_BLOCKED,
};

use crate::needs_you::{NeedsYouKind, NeedsYouRow};

/// #EXP-2974 NEEDS YOU FIRST: the fixture's `needsYou`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxNeedsYouSpec {
    pub max: usize,
    pub copy: InboxNeedsYouCopy,
    pub test_ids: InboxNeedsYouTestIds,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxNeedsYouCopy {
    pub title: String,
    pub view_all: String,
    pub updates: String,
    pub plan: String,
    pub question: String,
    pub separator: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxNeedsYouTestIds {
    pub section: String,
    pub row: String,
    pub view_all: String,
    pub updates: String,
}

pub static INBOX_NEEDS_YOU: LazyLock<InboxNeedsYouSpec> = LazyLock::new(|| {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        needs_you: InboxNeedsYouSpec,
    }
    let json = include_str!("../../../../../packages/domain-contract/fixtures/inbox-route.json");
    serde_json::from_str::<Fixture>(json).expect("inbox-route.json parses").needs_you
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxNeedsYouRow {
    pub message_id: String,
    pub icon: String,
    pub label: String,
    pub title: String,
    pub age: String,
}

/// `count` = every listed waiting row, `rows` = the newest of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InboxNeedsYou {
    pub count: usize,
    pub rows: Vec<InboxNeedsYouRow>,
}

/// The waiting questions and plans over the notifications of team `team_id`'s
/// inbox (`None` = every team), `None` = none. `rows` = THE needs-you fold's,
/// newest first, each with its team (`None` = the Assistant's, listed in
/// every team).
pub fn inbox_needs_you(rows: &[(&NeedsYouRow, Option<&str>)], team_id: Option<&str>) -> Option<InboxNeedsYou> {
    let spec = &*INBOX_NEEDS_YOU;
    let listed: Vec<&NeedsYouRow> =
        rows.iter().filter(|(_, team)| team_id.is_none() || team.is_none() || *team == team_id).map(|(row, _)| *row).collect();
    if listed.is_empty() {
        return None;
    }
    let icons = &crate::dock::DOCK.icons;
    Some(InboxNeedsYou {
        count: listed.len(),
        rows: listed
            .iter()
            .take(spec.max)
            .map(|row| {
                let (icon, kind) = match row.kind {
                    NeedsYouKind::Plan => (&icons.plan, &spec.copy.plan),
                    NeedsYouKind::Question => (&icons.question, &spec.copy.question),
                };
                let chat = row.chat.trim();
                InboxNeedsYouRow {
                    message_id: row.message_id.clone(),
                    icon: icon.clone(),
                    label: if chat.is_empty() { kind.clone() } else { format!("{kind}{}{chat}", spec.copy.separator) },
                    title: row.title.clone(),
                    age: row.age.clone(),
                }
            })
            .collect(),
    })
}

/// Which face an issue row opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueFace {
    /// EXP-933: an agent's message about an issue opens its Results face.
    Results,
}

/// Where an inbox row opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InboxRowTarget {
    Issue { issue_id: String, face: Option<IssueFace> },
    Session { session_id: String },
    /// #EXP-1534: the Devices page with this device's settings open.
    Device { device_id: String },
    /// #VAPP-356: the app on `screen` (`None` = its home) with `params`.
    App {
        app_id: String,
        screen: Option<String>,
        params: BTreeMap<String, String>,
    },
    /// Nowhere: the tap only marks the row read.
    None,
}

/// #VAPP-356: the app an app's own notification is from (the row's `app_id`,
/// `app_screen`, `app_params`).
#[derive(Clone, Copy, Debug, Default)]
pub struct RowApp<'a> {
    pub app_id: Option<&'a str>,
    pub screen: Option<&'a str>,
    pub params: Option<&'a serde_json::Value>,
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|id| !id.is_empty())
}

/// The row's target, read off its `type`, `issue_id`, `session_id`,
/// `device_id` and `app`.
pub fn inbox_row_target(
    kind: Option<&str>,
    issue_id: Option<&str>,
    session_id: Option<&str>,
    device_id: Option<&str>,
    app: RowApp<'_>,
) -> InboxRowTarget {
    let agent_message = kind == Some(NOTIFICATION_TYPE_AGENT_MESSAGE);
    if let Some(issue_id) = non_empty(issue_id) {
        return InboxRowTarget::Issue {
            issue_id: issue_id.to_string(),
            face: agent_message.then_some(IssueFace::Results),
        };
    }
    let session_row = agent_message || kind == Some(NOTIFICATION_TYPE_SESSION_BLOCKED);
    match non_empty(session_id) {
        Some(session_id) if session_row => InboxRowTarget::Session {
            session_id: session_id.to_string(),
        },
        _ => match non_empty(device_id) {
            Some(device_id) if kind == Some(NOTIFICATION_TYPE_AGENT_SIGNED_OUT) => InboxRowTarget::Device {
                device_id: device_id.to_string(),
            },
            _ => match non_empty(app.app_id) {
                Some(app_id) if agent_message => InboxRowTarget::App {
                    app_id: app_id.to_string(),
                    screen: non_empty(app.screen).map(str::to_string),
                    params: text_params(app.params),
                },
                _ => InboxRowTarget::None,
            },
        },
    }
}

/// A screen's params: the object's text values.
fn text_params(params: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    params
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
        .collect()
}

/// #EXP-1987 (`listCases`, TS `inboxRowListed`): whether team `team_id`'s
/// inbox (`None` = every team) lists a row, its badge and Mark all read
/// alike. `row_team_id` = the row's own team, else its issue's board's team
/// (`None` = unknown: an issue the client has not synced); `team_ids` = the
/// synced teams rows (never a personal team). `agent_signed_out` and a
/// session row of a team the viewer does not sync (the Assistant's chat in
/// their personal team) list in every team.
pub fn inbox_row_listed(
    kind: Option<&str>,
    row_team_id: Option<&str>,
    issue_id: Option<&str>,
    team_id: Option<&str>,
    team_ids: &[&str],
) -> bool {
    if non_empty(issue_id).is_some() {
        return row_team_id.is_some() && team_id.is_none_or(|team| row_team_id == Some(team));
    }
    if kind == Some(NOTIFICATION_TYPE_AGENT_SIGNED_OUT) {
        return true;
    }
    if kind != Some(NOTIFICATION_TYPE_AGENT_MESSAGE) && kind != Some(NOTIFICATION_TYPE_SESSION_BLOCKED) {
        return false;
    }
    let Some(team_id) = team_id else {
        return true;
    };
    match row_team_id {
        None => true,
        Some(row_team) => row_team == team_id || !team_ids.contains(&row_team),
    }
}

/// Where a session opens (the S-3 inter-session rule, web `lib/session-back.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionTarget {
    /// The viewer's OWN agent conversation root: the agent's page (its channel).
    Agent { agent_id: String },
    /// A chat root (`session_id` None) or a chat's child, inside the chat.
    Chat { chat_id: String, session_id: Option<String> },
    /// Anything else under an agent (a teammate's conversation, a child of a
    /// conversation): the session on its own screen.
    Session { session_id: String },
}

/// The session's target for `viewer_id`. `agent_id` and `user_id` are the
/// ROOT's (a child carries no agent: it resolves through its root); a NULL
/// `root_id` = the row is its own root. #EXP-1990: `group_chat` = the root
/// is its agent's group chat (`agents.group_chat_id`): every member's chat
/// with it.
pub fn session_target(
    id: &str,
    root_id: Option<&str>,
    agent_id: Option<&str>,
    user_id: Option<&str>,
    viewer_id: Option<&str>,
    group_chat: bool,
) -> SessionTarget {
    let root_id = non_empty(root_id).unwrap_or(id);
    let is_root = root_id == id;
    if let Some(agent_id) = non_empty(agent_id) {
        let own = (user_id.is_some() && user_id == viewer_id) || group_chat;
        return if is_root && own {
            SessionTarget::Agent {
                agent_id: agent_id.to_string(),
            }
        } else {
            SessionTarget::Session {
                session_id: id.to_string(),
            }
        };
    }
    SessionTarget::Chat {
        chat_id: root_id.to_string(),
        session_id: (!is_root).then(|| id.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const FIXTURE: &str =
        include_str!("../../../../../packages/domain-contract/fixtures/inbox-route.json");

    fn expected_row(value: &Value) -> InboxRowTarget {
        let s = |key: &str| value[key].as_str().unwrap().to_string();
        match value["kind"].as_str().unwrap() {
            "issue" => InboxRowTarget::Issue {
                issue_id: s("issueId"),
                face: match value["face"].as_str() {
                    Some("results") => Some(IssueFace::Results),
                    None => None,
                    Some(other) => panic!("unknown face {other}"),
                },
            },
            "session" => InboxRowTarget::Session { session_id: s("sessionId") },
            "device" => InboxRowTarget::Device { device_id: s("deviceId") },
            "app" => InboxRowTarget::App {
                app_id: s("appId"),
                screen: value["screen"].as_str().map(str::to_string),
                params: text_params(Some(&value["params"])),
            },
            "none" => InboxRowTarget::None,
            other => panic!("unknown kind {other}"),
        }
    }

    fn expected_session(value: &Value) -> SessionTarget {
        let s = |key: &str| value[key].as_str().unwrap().to_string();
        match value["kind"].as_str().unwrap() {
            "agent" => SessionTarget::Agent { agent_id: s("agentId") },
            "chat" => SessionTarget::Chat {
                chat_id: s("chatId"),
                session_id: value["sessionId"].as_str().map(str::to_string),
            },
            "session" => SessionTarget::Session { session_id: s("sessionId") },
            other => panic!("unknown kind {other}"),
        }
    }

    #[test]
    fn every_row_case_matches() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let row = &case["row"];
            let got = inbox_row_target(
                row["type"].as_str(),
                row["issueId"].as_str(),
                row["sessionId"].as_str(),
                row["deviceId"].as_str(),
                RowApp {
                    app_id: row["appId"].as_str(),
                    screen: row["appScreen"].as_str(),
                    params: Some(&row["appParams"]),
                },
            );
            assert_eq!(got, expected_row(&case["expected"]), "{}", case["name"]);
        }
    }

    #[test]
    fn every_list_case_matches() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let cases = fixture["listCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let row = &case["row"];
            let team_ids: Vec<&str> = case["teamIds"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
            let got = inbox_row_listed(
                row["type"].as_str(),
                row["teamId"].as_str(),
                row["issueId"].as_str(),
                case["teamId"].as_str(),
                &team_ids,
            );
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn every_needs_you_case_matches() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let cases = fixture["needsYouCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let rows: Vec<(NeedsYouRow, Option<&str>)> = case["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    let s = |key: &str| row[key].as_str().unwrap().to_string();
                    let plan = row["kind"] == "plan";
                    let row_of = NeedsYouRow {
                        message_id: s("messageId"),
                        session_id: "s".into(),
                        root_id: "s".into(),
                        kind: if plan { NeedsYouKind::Plan } else { NeedsYouKind::Question },
                        opens: if plan { crate::needs_you::NeedsYouOpens::Plan } else { crate::needs_you::NeedsYouOpens::Card },
                        title: s("title"),
                        chat: s("chat"),
                        meta: String::new(),
                        age: s("age"),
                        created_at: String::new(),
                    };
                    (row_of, row["teamId"].as_str())
                })
                .collect();
            let lent: Vec<(&NeedsYouRow, Option<&str>)> = rows.iter().map(|(row, team)| (row, *team)).collect();
            let got = inbox_needs_you(&lent, case["teamId"].as_str());
            assert_eq!(serde_json::to_value(got).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn every_session_case_matches() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let cases = fixture["sessionCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let session = &case["session"];
            let got = session_target(
                session["id"].as_str().unwrap(),
                session["rootId"].as_str(),
                session["agentId"].as_str(),
                session["userId"].as_str(),
                case["viewerId"].as_str(),
                session["groupChat"].as_bool() == Some(true),
            );
            assert_eq!(got, expected_session(&case["expected"]), "{}", case["name"]);
        }
    }
}

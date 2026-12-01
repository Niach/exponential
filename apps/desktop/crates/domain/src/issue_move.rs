//! #EXP-2270 (issue-move.json OLD LINKS + PEOPLE): what an issue's
//! `board_moved` events still answer after the move. TS reference
//! `packages/domain-contract/src/issue-move.ts`.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::rows::IssueEvent;

const BOARD_MOVED: &str = "board_moved";

fn text<'a>(event: &'a IssueEvent, key: &str) -> Option<&'a str> {
    event.payload.as_ref()?.get(key)?.as_str()
}

fn same_text(event: &IssueEvent, key: &str, wanted: &str) -> bool {
    text(event, key).is_some_and(|value| value.to_lowercase() == wanted.to_lowercase())
}

/// The issue an old link still names. `team_id` = the id of the link's team,
/// `None` when it is not synced. `events` = those of the issues synced here.
pub fn moved_issue_id<'a>(
    team_slug: &str,
    team_id: Option<&str>,
    identifier: &str,
    events: impl IntoIterator<Item = &'a IssueEvent>,
) -> Option<String> {
    events
        .into_iter()
        .filter(|event| event.kind.as_deref() == Some(BOARD_MOVED))
        .filter(|event| same_text(event, "fromIdentifier", identifier))
        .filter(|event| match team_id {
            Some(team_id) => text(event, "fromTeamId").or(event.team_id.as_deref()) == Some(team_id),
            None => same_text(event, "fromTeamSlug", team_slug),
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
        .map(|event| event.issue_id.clone())
}

/// The names an issue's moves snapshot for people who don't sync here.
pub fn moved_people<'a>(events: impl IntoIterator<Item = &'a IssueEvent>) -> BTreeMap<String, String> {
    let mut moves: Vec<&IssueEvent> =
        events.into_iter().filter(|event| event.kind.as_deref() == Some(BOARD_MOVED)).collect();
    moves.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    let mut names = BTreeMap::new();
    for event in moves {
        let Some(Value::Object(people)) = event.payload.as_ref().and_then(|payload| payload.get("people")) else {
            continue;
        };
        for (user_id, name) in people {
            if let Some(name) = name.as_str().filter(|name| !name.trim().is_empty()) {
                names.insert(user_id.clone(), name.to_string());
            }
        }
    }
    names
}

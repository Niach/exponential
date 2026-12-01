//! #EXP-2270: replays `links` and `people` of `issue-move.json`.

use domain::issue_move::{moved_issue_id, moved_people};
use domain::rows::IssueEvent;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/issue-move.json")).unwrap()
}

fn event(index: usize, row: &Value) -> IssueEvent {
    serde_json::from_value(json!({
        "id": format!("e{index}"),
        "issue_id": row["issueId"].as_str().unwrap_or("i1"),
        "team_id": row["teamId"],
        "type": row["type"].as_str().unwrap_or("board_moved"),
        "payload": row["payload"],
        "created_at": row["createdAt"],
    }))
    .unwrap()
}

fn events(rows: &Value) -> Vec<IssueEvent> {
    rows.as_array().unwrap().iter().enumerate().map(|(index, row)| event(index, row)).collect()
}

#[test]
fn link_cases() {
    for case in fixture()["links"].as_array().unwrap() {
        let events = events(&case["moves"]);
        let id = moved_issue_id(
            case["teamSlug"].as_str().unwrap(),
            case["teamId"].as_str(),
            case["identifier"].as_str().unwrap(),
            &events,
        );
        assert_eq!(json!(id), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn people_cases() {
    for case in fixture()["people"].as_array().unwrap() {
        assert_eq!(json!(moved_people(&events(&case["events"]))), case["expected"], "{}", case["name"]);
    }
}

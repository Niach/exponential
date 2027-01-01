//! #EXP-2974 THE ISSUE SIGNAL (`packages/domain-contract/src/issue-signal.ts`'s
//! twin): one map per issue list, a waiting decision of the viewer's else
//! failing checks on the current pull request.
//! Byte-locked by `fixtures/issue-signal.json` (its `$comment` is the spec); pure.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::needs_you::NeedsYouKind;
use crate::session_tree::iso_ms;

const ISSUE_SIGNAL_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/issue-signal.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IssueSignalCopy {
    pub question: String,
    pub plan: String,
    pub checks: String,
    pub separator: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IssueSignalTestIds {
    pub pill: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueSignalLayout {
    /// A narrower row draws no pill.
    pub min_row_width: f32,
}

/// `fixtures/issue-signal.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueSignalSpec {
    pub copy: IssueSignalCopy,
    pub test_ids: IssueSignalTestIds,
    pub layout: IssueSignalLayout,
}

pub static ISSUE_SIGNAL: LazyLock<IssueSignalSpec> =
    LazyLock::new(|| serde_json::from_str(ISSUE_SIGNAL_JSON).expect("issue-signal.json parses"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSignalKind {
    Question,
    Plan,
    Checks,
}

impl From<NeedsYouKind> for IssueSignalKind {
    fn from(kind: NeedsYouKind) -> Self {
        match kind {
            NeedsYouKind::Plan => Self::Plan,
            NeedsYouKind::Question => Self::Question,
        }
    }
}

impl IssueSignalKind {
    pub fn label(self) -> &'static str {
        let copy = &ISSUE_SIGNAL.copy;
        match self {
            Self::Question => &copy.question,
            Self::Plan => &copy.plan,
            Self::Checks => &copy.checks,
        }
    }

    /// `tones`: failing checks are danger, a decision attention.
    pub fn is_danger(self) -> bool {
        self == Self::Checks
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum IssueSignalTarget {
    Card { message_id: String },
    Pull { pull_request_id: String },
    /// The link is ambiguous: the issue itself.
    Issue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueSignal {
    pub kind: IssueSignalKind,
    pub target: IssueSignalTarget,
}

/// One row of THE needs-you fold; `conversation` = its chat's root is an
/// agent's conversation, which sits in no issue.
#[derive(Debug, Clone, Copy)]
pub struct IssueSignalWaiting<'a> {
    pub message_id: &'a str,
    pub kind: NeedsYouKind,
    pub session_id: &'a str,
    pub root_id: &'a str,
    pub conversation: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct IssueSignalPull<'a> {
    pub id: &'a str,
    pub number: i64,
    pub state: &'a str,
    pub checks_state: &'a str,
    pub created_at: &'a str,
}

/// `waiting` newest first; `links` = (session, issue), `pull_issues` =
/// (pull request, issue).
pub fn issue_signals<'a>(
    waiting: &[IssueSignalWaiting<'a>],
    links: impl IntoIterator<Item = (&'a str, &'a str)>,
    pulls: impl IntoIterator<Item = IssueSignalPull<'a>>,
    pull_issues: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> HashMap<String, IssueSignal> {
    let mut issues_of: HashMap<&str, HashSet<&str>> = HashMap::new();
    if !waiting.is_empty() {
        for (session, issue) in links {
            issues_of.entry(session).or_default().insert(issue);
        }
    }
    let mut out: HashMap<String, IssueSignal> = HashMap::new();
    for row in waiting {
        // An agent's conversation lends no issue, to its own ask or a child's.
        let root = if row.conversation { None } else { issues_of.get(row.root_id) };
        let own = if row.session_id == row.root_id { None } else { issues_of.get(row.session_id) };
        let Some(issues) = own.or(root) else { continue };
        for issue in issues {
            out.entry(issue.to_string())
                .and_modify(|newer| newer.target = IssueSignalTarget::Issue)
                .or_insert_with(|| IssueSignal {
                    kind: row.kind.into(),
                    target: if issues.len() > 1 {
                        IssueSignalTarget::Issue
                    } else {
                        IssueSignalTarget::Card { message_id: row.message_id.to_string() }
                    },
                });
        }
    }
    let live: HashMap<&str, IssueSignalPull> =
        pulls.into_iter().filter(|pr| matches!(pr.state, "open" | "draft")).map(|pr| (pr.id, pr)).collect();
    let mut current: HashMap<&str, ((i64, i64), IssueSignalPull)> = HashMap::new();
    for (pull, issue) in pull_issues {
        let Some(pr) = live.get(pull) else { continue };
        let age = (iso_ms(pr.created_at).unwrap_or(0), pr.number);
        if current.get(issue).is_none_or(|(held, _)| age > *held) {
            current.insert(issue, (age, *pr));
        }
    }
    for (issue, (_, pr)) in current {
        if pr.checks_state == "failure" && !out.contains_key(issue) {
            out.insert(
                issue.to_string(),
                IssueSignal {
                    kind: IssueSignalKind::Checks,
                    target: IssueSignalTarget::Pull { pull_request_id: pr.id.to_string() },
                },
            );
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueChatAsk {
    pub kind: NeedsYouKind,
    pub label: String,
    pub message_id: String,
}

/// The issue page's Chats chip while a decision waits in the chat's tree (the
/// newest one), `None` = the ordinary chip.
pub fn issue_chat_ask<'a>(
    waiting: impl IntoIterator<Item = (&'a str, NeedsYouKind, &'a str)>,
    root_id: &str,
    title: &str,
) -> Option<IssueChatAsk> {
    let (message_id, kind, _) = waiting.into_iter().find(|(_, _, root)| *root == root_id)?;
    Some(IssueChatAsk {
        kind,
        label: format!("{}{}{title}", IssueSignalKind::from(kind).label(), ISSUE_SIGNAL.copy.separator),
        message_id: message_id.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn text<'a>(row: &'a Value, key: &str) -> &'a str {
        row[key].as_str().unwrap()
    }

    fn kind(row: &Value) -> NeedsYouKind {
        match text(row, "kind") {
            "plan" => NeedsYouKind::Plan,
            _ => NeedsYouKind::Question,
        }
    }

    fn list<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
        value[key].as_array().unwrap()
    }

    #[test]
    fn replays_the_fixture() {
        let fixture: Value = serde_json::from_str(ISSUE_SIGNAL_JSON).unwrap();
        for case in list(&fixture, "cases") {
            let input = &case["input"];
            let waiting: Vec<IssueSignalWaiting> = list(input, "waiting")
                .iter()
                .map(|row| IssueSignalWaiting {
                    message_id: text(row, "messageId"),
                    kind: kind(row),
                    session_id: text(row, "sessionId"),
                    root_id: text(row, "rootId"),
                    conversation: row["conversation"].as_bool().unwrap(),
                })
                .collect();
            let got = issue_signals(
                &waiting,
                list(input, "links").iter().map(|row| (text(row, "sessionId"), text(row, "issueId"))),
                list(input, "pullRequests").iter().map(|row| IssueSignalPull {
                    id: text(row, "id"),
                    number: row["number"].as_i64().unwrap(),
                    state: text(row, "state"),
                    checks_state: text(row, "checksState"),
                    created_at: text(row, "createdAt"),
                }),
                list(input, "pullRequestIssues").iter().map(|row| (text(row, "pullRequestId"), text(row, "issueId"))),
            );
            assert_eq!(json!(got), case["expected"], "{}", case["name"]);
        }
        for case in list(&fixture, "chatCases") {
            let rows = list(case, "waiting").iter().map(|row| (text(row, "messageId"), kind(row), text(row, "rootId")));
            let got = issue_chat_ask(rows, text(case, "rootId"), text(case, "title"));
            assert_eq!(json!(got), case["expected"], "{}", case["name"]);
        }
        assert_eq!(fixture["tones"], json!({"question": "attention", "plan": "attention", "checks": "danger"}));
    }
}

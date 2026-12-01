//! #EXP-2278 (`packages/domain-contract/fixtures/issue-ref-menu.json`, whose
//! `$comment` is the spec): THE `#` issue reference menu over EVERY member
//! team. The caller ranks the whole pool with THE issue-search engine
//! ([`crate::issue_search`], no limit); [`arrange_issue_ref_menu`] orders the
//! ranked rows (exact identifier hits, then the home team, then the other
//! teams), drops teams the viewer is not in, cuts at `limit` and badges every
//! row that is not the home team's with its team's name. Mirrors the TS
//! reference `src/issue-ref-menu.ts` (`arrangeIssueRefMenu`).

use std::collections::{HashMap, HashSet};

/// One ranked row: what the arrangement reads of it.
pub trait IssueRefMenuRow {
    fn identifier(&self) -> &str;
    fn team_id(&self) -> &str;
}

/// One team of the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRefMenuTeam<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

/// One arranged entry: the row plus its team name when it is not the home
/// team's (`None` otherwise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRefMenuEntry<T> {
    pub row: T,
    pub badge: Option<String>,
}

/// The query's tokens as the engine normalizes them (issue-search.json):
/// trimmed, one leading `#` dropped, lowercased, whitespace-split, each token
/// shorn of one leading `#`, empties dropped.
pub fn issue_ref_menu_tokens(query: &str) -> Vec<String> {
    let mut q = query.trim();
    if let Some(rest) = q.strip_prefix('#') {
        q = rest.trim();
    }
    q.to_lowercase()
        .split_whitespace()
        .map(|token| token.strip_prefix('#').unwrap_or(token).to_string())
        .filter(|token| !token.is_empty())
        .collect()
}

/// Order, filter, cut and badge the engine-ranked rows (see the module doc).
/// `team_id` = the home team; `None` = every row badged.
pub fn arrange_issue_ref_menu<T: IssueRefMenuRow>(
    ranked: impl IntoIterator<Item = T>,
    query: &str,
    team_id: Option<&str>,
    teams: &[IssueRefMenuTeam<'_>],
    limit: usize,
) -> Vec<IssueRefMenuEntry<T>> {
    let names: HashMap<&str, &str> = teams.iter().map(|team| (team.id, team.name)).collect();
    let tokens: HashSet<String> = issue_ref_menu_tokens(query).into_iter().collect();
    let mut exact = Vec::new();
    let mut own = Vec::new();
    let mut others = Vec::new();
    for row in ranked {
        if !names.contains_key(row.team_id()) {
            continue;
        }
        if tokens.contains(&row.identifier().to_lowercase()) {
            exact.push(row);
        } else if team_id.is_some_and(|home| row.team_id() == home) {
            own.push(row);
        } else {
            others.push(row);
        }
    }
    exact
        .into_iter()
        .chain(own)
        .chain(others)
        .take(limit)
        .map(|row| {
            let badge = if team_id.is_some_and(|home| row.team_id() == home) {
                None
            } else {
                names.get(row.team_id()).map(|name| name.to_string())
            };
            IssueRefMenuEntry { row, badge }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    const FIXTURE: &str =
        include_str!("../../../../../packages/domain-contract/fixtures/issue-ref-menu.json");

    #[derive(Deserialize, Clone, Debug)]
    #[serde(rename_all = "camelCase")]
    struct Row {
        id: String,
        identifier: String,
        team_id: String,
    }

    impl IssueRefMenuRow for Row {
        fn identifier(&self) -> &str {
            &self.identifier
        }
        fn team_id(&self) -> &str {
            &self.team_id
        }
    }

    #[derive(Deserialize)]
    struct Team {
        id: String,
        name: String,
    }

    #[derive(Deserialize)]
    struct Expected {
        id: String,
        badge: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        name: String,
        query: String,
        team_id: Option<String>,
        limit: usize,
        ranked: Vec<Row>,
        expected: Vec<Expected>,
    }

    #[derive(Deserialize)]
    struct Fixture {
        teams: Vec<Team>,
        cases: Vec<Case>,
    }

    #[test]
    fn issue_ref_menu_contract_fixture() {
        let fixture: Fixture =
            serde_json::from_str(FIXTURE).expect("the issue-ref-menu fixture parses");
        let teams: Vec<IssueRefMenuTeam<'_>> = fixture
            .teams
            .iter()
            .map(|team| IssueRefMenuTeam { id: &team.id, name: &team.name })
            .collect();
        assert!(!fixture.cases.is_empty());
        for case in &fixture.cases {
            let got = arrange_issue_ref_menu(
                case.ranked.iter().cloned(),
                &case.query,
                case.team_id.as_deref(),
                &teams,
                case.limit,
            );
            let got: Vec<(String, Option<String>)> =
                got.into_iter().map(|entry| (entry.row.id, entry.badge)).collect();
            let want: Vec<(String, Option<String>)> =
                case.expected.iter().map(|e| (e.id.clone(), e.badge.clone())).collect();
            assert_eq!(got, want, "case `{}`", case.name);
        }
    }

    #[test]
    fn issue_ref_menu_tokens_normalize_like_the_engine() {
        assert_eq!(issue_ref_menu_tokens("  #er-1 "), vec!["er-1"]);
        assert_eq!(issue_ref_menu_tokens("fix #OPS-1"), vec!["fix", "ops-1"]);
        assert!(issue_ref_menu_tokens(" # ").is_empty());
    }
}

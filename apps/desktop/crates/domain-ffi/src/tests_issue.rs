//! #EXP-2562: the issue index through its exports: issue-search.json's
//! rank cases replay through the held pool, patches keep the stateless
//! answer, a stale removal fails whole.

use crate::issue_index::*;
use crate::DcError;

#[derive(serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    identifier: String,
    title: String,
    description: Option<String>,
    created_at: Option<String>,
    updated_at: Option<String>,
    status: Option<String>,
    creator_name: Option<String>,
    creator_email: Option<String>,
    creator_agent_name: Option<String>,
    status_name: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    rows: Vec<Row>,
    query: String,
    exclude: Option<Vec<String>>,
    limit: Option<i32>,
    server_hits: Option<serde_json::Value>,
    now: Option<String>,
    expected: Vec<String>,
}

fn dc(tag: usize, r: &Row) -> DcSearchIssue {
    DcSearchIssue {
        tag: tag as i32,
        id: r.id.clone(),
        identifier: r.identifier.clone(),
        title: r.title.clone(),
        description: r.description.clone(),
        created_at: r.created_at.clone(),
        updated_at: r.updated_at.clone(),
        status: r.status.clone(),
        status_name: r.status_name.clone(),
        creator_name: r.creator_name.clone(),
        creator_email: r.creator_email.clone(),
        creator_agent_name: r.creator_agent_name.clone(),
    }
}

fn query(q: &str, limit: i32, exclude: Vec<String>, now_ms: i64) -> DcIssueRankQuery {
    DcIssueRankQuery { query: q.to_string(), limit, exclude, now_ms }
}

#[test]
fn issue_search_fixture_ranks_through_the_index() {
    let cases: Vec<Case> = serde_json::from_str(include_str!(
        "../../../../../packages/domain-contract/fixtures/issue-search.json"
    ))
    .unwrap();
    let mut ran = 0;
    for case in cases.iter().filter(|c| c.server_hits.is_none()) {
        let h = issue_index_new().unwrap();
        let rows: Vec<DcSearchIssue> = case.rows.iter().enumerate().map(|(i, r)| dc(i, r)).collect();
        assert_eq!(issue_index_apply(h, DcSearchIssuesPatch { reset: true, rows, removed: vec![] }).unwrap(), case.rows.len() as i64);
        let now = case.now.as_deref().map(super::tests::iso_ms_pub).unwrap_or(1_793_000_000_000);
        let tags = issue_index_rank(h, query(&case.query, case.limit.unwrap_or(30), case.exclude.clone().unwrap_or_default(), now)).unwrap();
        let ids: Vec<&str> = tags.iter().map(|&t| case.rows[t as usize].id.as_str()).collect();
        assert_eq!(ids, case.expected, "case: {}", case.name);
        assert!(issue_index_drop(h).unwrap());
        ran += 1;
    }
    assert!(ran > 10);
}

#[test]
fn patches_keep_the_one_shot_answer_and_stale_fails_whole() {
    let row = |i: usize, title: &str| Row {
        id: format!("i{i}"),
        identifier: format!("EXP-{i}"),
        title: title.to_string(),
        description: Some(format!("cart body {i}")),
        created_at: Some(format!("2026-11-{:02}T10:00:00Z", i % 28 + 1)),
        updated_at: None,
        status: (i % 3 == 0).then(|| "done".to_string()),
        creator_name: None,
        creator_email: None,
        creator_agent_name: None,
        status_name: None,
    };
    let mut rows: Vec<Row> = (0..60).map(|i| row(i, if i % 2 == 0 { "Cart page" } else { "Theme" })).collect();
    let h = issue_index_new().unwrap();
    issue_index_apply(h, DcSearchIssuesPatch { reset: true, rows: rows.iter().enumerate().map(|(i, r)| dc(i, r)).collect(), removed: vec![] }).unwrap();
    // A change in place, a removal (swap) and an insert.
    rows[5] = row(5, "Cart thumbnails");
    let gone = rows[10].id.clone();
    rows.push(row(99, "Cart again"));
    let patch = DcSearchIssuesPatch { reset: false, rows: vec![dc(5, &rows[5]), dc(60, &rows[60])], removed: vec![gone.clone()] };
    assert_eq!(issue_index_apply(h, patch).unwrap(), 60);
    let fresh = issue_index_new().unwrap();
    let live: Vec<(usize, &Row)> = rows.iter().enumerate().filter(|(_, r)| r.id != gone).collect();
    issue_index_apply(fresh, DcSearchIssuesPatch { reset: true, rows: live.iter().map(|(i, r)| dc(*i, r)).collect(), removed: vec![] }).unwrap();
    for q in ["cart", "cart th", "", "exp-1", "body 5", "is:done"] {
        assert_eq!(
            issue_index_rank(h, query(q, 0, vec!["i2".into()], 0)).unwrap(),
            issue_index_rank(fresh, query(q, 0, vec!["i2".into()], 0)).unwrap(),
            "{q}"
        );
    }
    let stale = DcSearchIssuesPatch { reset: false, rows: vec![dc(1, &row(1, "Changed"))], removed: vec!["nope".into()] };
    assert!(matches!(issue_index_apply(h, stale), Err(DcError::Stale { .. })));
    // Nothing applied: i1 still ranks under its old title.
    assert_eq!(issue_index_rank(h, query("changed", 0, vec![], 0)).unwrap(), Vec::<i32>::new());
    issue_index_drop(h).unwrap();
    issue_index_drop(fresh).unwrap();
    assert!(matches!(issue_index_rank(h, query("", 0, vec![], 0)), Err(DcError::Stale { .. })));
}

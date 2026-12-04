use super::*;
use serde_json::json;

/// Two rows, looked up namespace-free like Exponential's host does.
struct Rows;
impl HostTools for Rows {
    fn row(&self, title: &str) -> Option<&'static str> {
        let bare = title.rsplit("__").next().unwrap_or(title).trim_start_matches("exponential_");
        ["issues_create", "issues_get"].into_iter().find(|row| *row == bare)
    }
}

// #VAPP-293: a noun's writes moved to its `_write` twin; the row is still
// the noun's, so every client's lookup stays `issues_create`.
#[test]
fn a_write_twin_composes_the_nouns_row() {
    let op = |op: &str| json!({ "op": op });
    assert_eq!(
        exp_tool_title(&Rows, "mcp__exponential__exponential_issues_write", Some(&op("create"))),
        "mcp__exponential__exponential_issues_create"
    );
    assert_eq!(
        exp_tool_title(&Rows, "mcp__exponential__exponential_issues", Some(&op("get"))),
        "mcp__exponential__exponential_issues_get"
    );
    // An op with no row keeps the title as it came.
    assert_eq!(
        exp_tool_title(&Rows, "mcp__exponential__exponential_issues_write", Some(&op("explode"))),
        "mcp__exponential__exponential_issues_write"
    );
}

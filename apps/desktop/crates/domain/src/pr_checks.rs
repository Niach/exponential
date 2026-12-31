//! #EXP-1611 — CI on the chat's PR, the UI ×4 (`packages/domain-contract/
//! fixtures/pr-checks.json` CHECKS LIST, TS reference
//! `packages/domain-contract/src/pr-checks.ts`): the `…` menu's Checks
//! submenu ([`checks_summary`] for its entry, [`checks_list`] for its rows;
//! the header pill = merge-train.json `statusPill`). Pure: the IDE feeds it
//! the synced `pull_request_checks` rows.

use crate::contract;
use crate::rows::PullRequestCheckRow;

/// `copy.checks`: the `…` menu entry's label.
pub const CHECKS_LABEL: &str = "Checks";
/// `copy.summary.*`: the entry's value per aggregate.
/// #EXP-2973: exactly one failing check, by name.
pub const SUMMARY_FAILED: &str = "{name} failed";
pub const SUMMARY_FAILING: &str = "{count} failing";
pub const SUMMARY_RUNNING: &str = "{count} running";
pub const SUMMARY_PASSED: &str = "{count} passed";
/// `copy.first` / `copy.firstBy` (#EXP-2994): its checks go first, and who
/// chose it.
pub const FIRST: &str = "First";
pub const FIRST_BY: &str = "First · {name}";
/// `testIds`.
pub const TEST_ID_CHECKS_MENU: &str = "pr-checks-menu";
pub const TEST_ID_CHECK_ROW: &str = "pr-check-row";
pub const TEST_ID_CHECKS_FIRST: &str = "pr-checks-first";

/// #EXP-2994 (pr-checks.json FIRST): a pull request's checks go first; `by` =
/// who chose it (a name for the texts, a user id on the CI page's input).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct ChecksFirst {
    #[serde(default)]
    pub by: Option<String>,
}

/// `First · Ann`, the name when known: the Checks submenu's leading line, the
/// run page's chip, a waiting run's list meta.
pub fn checks_first_text(by: Option<&str>) -> String {
    match by {
        Some(name) => FIRST_BY.replace("{name}", name),
        None => FIRST.to_string(),
    }
}

/// One check row's glyph (icons.json concepts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckGlyph {
    // Declaration order IS the list order (failed, running, queued, passed,
    // skipped).
    Failed,
    Running,
    Queued,
    Passed,
    Skipped,
}

impl CheckGlyph {
    /// The icons.json concept id.
    pub fn concept(self) -> &'static str {
        match self {
            Self::Failed => "ci-failed",
            Self::Running => "ci-running",
            Self::Queued => "ci-queued",
            Self::Passed => "ci-passed",
            Self::Skipped => "ci-skipped",
        }
    }
}

/// A glyph's tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckTone {
    Muted,
    Green,
    Red,
}

impl CheckTone {
    pub fn id(self) -> &'static str {
        match self {
            Self::Muted => "muted",
            Self::Green => "green",
            Self::Red => "red",
        }
    }
}

/// A completed check whose conclusion is red (contract
/// `prChecks.failingConclusions`).
pub fn is_failing(status: &str, conclusion: Option<&str>) -> bool {
    status == contract::PR_CHECK_STATUS_COMPLETED
        && conclusion.is_some_and(|c| contract::PR_CHECKS_FAILING_CONCLUSIONS.contains(&c))
}

fn row_failing(row: &PullRequestCheckRow) -> bool {
    is_failing(&row.status, row.conclusion.as_deref())
}

/// #FEED-315: not settled = not completed, or `cancelled` (a push or a
/// person stopped it; its re-run decides, never red).
pub fn is_pending(status: &str, conclusion: Option<&str>) -> bool {
    status != contract::PR_CHECK_STATUS_COMPLETED || conclusion == Some(contract::PR_CHECK_CONCLUSION_CANCELLED)
}

fn row_pending(row: &PullRequestCheckRow) -> bool {
    is_pending(&row.status, row.conclusion.as_deref())
}

/// The aggregate (contract `prChecksState`): none · failure (wins) ·
/// pending (or cancelled) · success.
pub fn aggregate_state(rows: &[PullRequestCheckRow]) -> &'static str {
    if rows.is_empty() {
        contract::PR_CHECKS_STATE_NONE
    } else if rows.iter().any(row_failing) {
        contract::PR_CHECKS_STATE_FAILURE
    } else if rows.iter().any(row_pending) {
        contract::PR_CHECKS_STATE_PENDING
    } else {
        contract::PR_CHECKS_STATE_SUCCESS
    }
}

/// `formatDuration`: `42s` · `3m 5s` · `1h 2m` (floored; negative = 0s).
pub fn format_check_duration(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m {}s", seconds % 60);
    }
    format!("{}h {}m", minutes / 60, minutes % 60)
}

fn ms_of(value: Option<&str>) -> Option<i64> {
    value.filter(|v| !v.is_empty()).and_then(crate::instant::parse_instant)
}

/// `checkDuration`: completed = completed - started, in_progress = now -
/// started, else none (queued, or no start). `now_ms` = UTC milliseconds.
pub fn check_duration(row: &PullRequestCheckRow, now_ms: i64) -> Option<String> {
    check_duration_of(&row.status, row.started_at.as_deref(), row.completed_at.as_deref(), now_ms)
}

/// [`check_duration`] over the bare fields (#EXP-1804: a CI job's row).
pub fn check_duration_of(status: &str, started_at: Option<&str>, completed_at: Option<&str>, now_ms: i64) -> Option<String> {
    let started = ms_of(started_at)?;
    match status {
        contract::PR_CHECK_STATUS_COMPLETED => ms_of(completed_at).map(|completed| format_check_duration(completed - started)),
        contract::PR_CHECK_STATUS_IN_PROGRESS => Some(format_check_duration(now_ms - started)),
        _ => None,
    }
}

/// `checkGlyph`.
pub fn check_glyph(status: &str, conclusion: Option<&str>) -> (CheckGlyph, CheckTone) {
    if status == contract::PR_CHECK_STATUS_QUEUED {
        (CheckGlyph::Queued, CheckTone::Muted)
    } else if status != contract::PR_CHECK_STATUS_COMPLETED {
        (CheckGlyph::Running, CheckTone::Muted)
    } else if is_failing(status, conclusion) {
        (CheckGlyph::Failed, CheckTone::Red)
    } else if conclusion == Some(contract::PR_CHECK_CONCLUSION_SUCCESS) {
        (CheckGlyph::Passed, CheckTone::Green)
    } else {
        (CheckGlyph::Skipped, CheckTone::Muted)
    }
}

/// One row of the Checks submenu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckListRow {
    pub name: String,
    pub glyph: CheckGlyph,
    pub tone: CheckTone,
    pub duration: Option<String>,
    /// `details_url` (the logs); none = the row is disabled.
    pub url: Option<String>,
}

/// `checksList`: failed, running, queued, passed, skipped; ties by name
/// (code-point order, Rust's byte order on UTF-8).
pub fn checks_list(rows: &[PullRequestCheckRow], now_ms: i64) -> Vec<CheckListRow> {
    let mut list: Vec<CheckListRow> = rows
        .iter()
        .map(|row| {
            let (glyph, tone) = check_glyph(&row.status, row.conclusion.as_deref());
            CheckListRow {
                name: row.name.clone(),
                glyph,
                tone,
                duration: check_duration(row, now_ms),
                url: row.details_url.clone().filter(|url| !url.is_empty()),
            }
        })
        .collect();
    list.sort_by(|a, b| a.glyph.cmp(&b.glyph).then_with(|| a.name.cmp(&b.name)));
    list
}

/// The Checks entry's glyph, tone and value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecksSummary {
    pub glyph: CheckGlyph,
    pub tone: CheckTone,
    pub value: String,
}

/// `checksSummary`: none = no rows (no entry).
pub fn checks_summary(rows: &[PullRequestCheckRow]) -> Option<ChecksSummary> {
    let fill = |template: &str, count: usize| template.replace("{count}", &count.to_string());
    match aggregate_state(rows) {
        contract::PR_CHECKS_STATE_FAILURE => {
            // #EXP-2973: the ONE failing check by name, several as a count.
            let failing: Vec<_> = rows.iter().filter(|row| row_failing(row)).collect();
            Some(ChecksSummary {
                glyph: CheckGlyph::Failed,
                tone: CheckTone::Red,
                value: match failing.as_slice() {
                    [one] => SUMMARY_FAILED.replace("{name}", &one.name),
                    many => fill(SUMMARY_FAILING, many.len()),
                },
            })
        }
        contract::PR_CHECKS_STATE_PENDING => Some(ChecksSummary {
            glyph: CheckGlyph::Running,
            tone: CheckTone::Muted,
            value: fill(
                SUMMARY_RUNNING,
                rows.iter().filter(|row| row_pending(row)).count(),
            ),
        }),
        contract::PR_CHECKS_STATE_SUCCESS => Some(ChecksSummary {
            glyph: CheckGlyph::Passed,
            tone: CheckTone::Green,
            value: fill(SUMMARY_PASSED, rows.len()),
        }),
        _ => None,
    }
}

/// The fixture's camelCase checks (`specimen.checks`, the cases' `checks`)
/// as synced rows: the styleguide specimens ×4 draw from them.
pub fn fixture_checks(checks: &serde_json::Value) -> Vec<PullRequestCheckRow> {
    checks
        .as_array()
        .map(|checks| {
            checks
                .iter()
                .map(|check| {
                    let text = |key: &str| check[key].as_str().map(str::to_string);
                    let name = text("name").unwrap_or_default();
                    PullRequestCheckRow {
                        id: name.clone(),
                        team_id: None,
                        pull_request_id: String::new(),
                        head_sha: None,
                        name,
                        status: text("status").unwrap_or_default(),
                        conclusion: text("conclusion"),
                        required: check["required"].as_bool().unwrap_or(false),
                        started_at: text("startedAt"),
                        completed_at: text("completedAt"),
                        details_url: text("detailsUrl"),
                        created_at: None,
                        updated_at: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

// ── #EXP-2512 HELD: a queued job a runner declined (pr-checks.json `held*`) ──

/// `copy.held.runner` / `copy.held.anyRunner`.
pub const HELD_RUNNER: &str = "Waiting for {runner}'s runner ({why})";
pub const HELD_ANY_RUNNER: &str = "Waiting for a paused runner ({why})";
/// `copy.held.offline` (#EXP-2942): no runner is online or switched on.
pub const HELD_OFFLINE: &str = "Waiting for a CI runner";
/// The reason kind of [`HELD_OFFLINE`].
pub const HELD_REASON_OFFLINE: &str = "offline";
/// `copy.held.owner` (#EXP-2866): only a team owner's runner may take it.
pub const HELD_OWNER: &str = "Waiting for an owner's computer";
/// The reason kind of [`HELD_OWNER`].
pub const HELD_REASON_OWNER: &str = "owner";

/// `copy.held.why`: the reason kind's words (unknown = `other`).
pub fn held_why(reason: &str) -> &'static str {
    match reason {
        "game" => "paused: game",
        "fullscreen" => "paused: full screen",
        "update" => "paused: update",
        _ => "paused",
    }
}

/// Why a queued job waits: the declining runner's label (none = unknown) and
/// the reason kind (game | fullscreen | update | offline | owner | other).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiHeld {
    pub runner: Option<String>,
    pub reason: String,
}

/// `ciHeldText`: `Waiting for mint's runner (paused: game)`.
pub fn ci_held_text(held: &CiHeld) -> String {
    if held.reason == HELD_REASON_OFFLINE {
        return HELD_OFFLINE.to_string();
    }
    if held.reason == HELD_REASON_OWNER {
        return HELD_OWNER.to_string();
    }
    let why = held_why(&held.reason);
    match held.runner.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(runner) => HELD_RUNNER.replace("{runner}", runner).replace("{why}", why),
        None => HELD_ANY_RUNNER.replace("{why}", why),
    }
}

/// A synced `ci_runs` row as [`pr_held`] reads it.
pub struct HeldRun<'a> {
    pub id: &'a str,
    pub pull_request_id: Option<&'a str>,
    pub merge_train_id: Option<&'a str>,
    pub state: &'a str,
}

/// A synced `ci_jobs` row as [`pr_held`] reads it.
pub struct HeldJob<'a> {
    pub run_id: &'a str,
    pub status: &'a str,
    pub position: i64,
    pub held_by: Option<&'a str>,
    pub held_reason: Option<&'a str>,
}

/// `prHeld`: the PR's held wait. Merge state `testing` = the jobs of its
/// train's runs, `checks` = the jobs of its own pending runs, else none; the
/// first queued job (run order, then position) carrying a held reason.
pub fn pr_held(state: &str, pull_request_id: &str, merge_train_id: Option<&str>, runs: &[HeldRun<'_>], jobs: &[HeldJob<'_>]) -> Option<CiHeld> {
    let mine: Vec<&HeldRun<'_>> = match state {
        "testing" => runs.iter().filter(|run| merge_train_id.is_some() && run.merge_train_id == merge_train_id).collect(),
        "checks" => runs.iter().filter(|run| run.pull_request_id == Some(pull_request_id) && run.state == "pending").collect(),
        _ => Vec::new(),
    };
    for run in mine {
        let held = jobs
            .iter()
            .filter(|job| job.run_id == run.id && job.status == "queued" && job.held_reason.is_some_and(|r| !r.is_empty()))
            .min_by_key(|job| job.position);
        if let Some(job) = held {
            let reason = job.held_reason.unwrap_or_default();
            let reason = if matches!(reason, "game" | "fullscreen" | "update" | HELD_REASON_OFFLINE | HELD_REASON_OWNER) { reason } else { "other" };
            return Some(CiHeld { runner: job.held_by.map(str::to_string), reason: reason.to_string() });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/pr-checks.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).expect("pr-checks.json parses")
    }

    fn rows(checks: &Value) -> Vec<PullRequestCheckRow> {
        fixture_checks(checks)
    }

    fn now(case: &Value) -> i64 {
        crate::instant::parse_instant(case["now"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn the_copy_and_test_ids_are_the_fixtures() {
        let fixture = fixture();
        assert_eq!(fixture["copy"]["checks"], CHECKS_LABEL);
        assert_eq!(fixture["copy"]["summary"]["failed"], SUMMARY_FAILED);
        assert_eq!(fixture["copy"]["summary"]["failing"], SUMMARY_FAILING);
        assert_eq!(fixture["copy"]["summary"]["running"], SUMMARY_RUNNING);
        assert_eq!(fixture["copy"]["summary"]["passed"], SUMMARY_PASSED);
        assert_eq!(fixture["testIds"]["checksMenu"], TEST_ID_CHECKS_MENU);
        assert_eq!(fixture["testIds"]["checkRow"], TEST_ID_CHECK_ROW);
        assert_eq!(fixture["testIds"]["first"], TEST_ID_CHECKS_FIRST);
        assert_eq!(fixture["copy"]["first"], FIRST);
        assert_eq!(fixture["copy"]["firstBy"], FIRST_BY);
        assert_eq!(fixture["copy"]["held"]["runner"], HELD_RUNNER);
        assert_eq!(fixture["copy"]["held"]["anyRunner"], HELD_ANY_RUNNER);
        assert_eq!(fixture["copy"]["held"]["offline"], HELD_OFFLINE);
        assert_eq!(fixture["copy"]["held"]["owner"], HELD_OWNER);
        for (reason, words) in fixture["copy"]["held"]["why"].as_object().unwrap() {
            assert_eq!(held_why(reason), words.as_str().unwrap(), "{reason}");
        }
    }

    fn held_of(value: &Value) -> Option<CiHeld> {
        value.as_object().map(|held| CiHeld {
            runner: held["runner"].as_str().map(str::to_string),
            reason: held["reason"].as_str().unwrap().to_string(),
        })
    }

    #[test]
    fn held_text_matches_the_fixture() {
        for case in fixture()["ciHeldText"].as_array().unwrap() {
            assert_eq!(ci_held_text(&held_of(&case["held"]).unwrap()), case["expected"].as_str().unwrap());
        }
    }

    #[test]
    fn pr_held_matches_the_fixture() {
        for case in fixture()["prHeld"].as_array().unwrap() {
            let runs: Vec<HeldRun<'_>> = case["runs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|run| HeldRun {
                    id: run["id"].as_str().unwrap(),
                    pull_request_id: run["pullRequestId"].as_str(),
                    merge_train_id: run["mergeTrainId"].as_str(),
                    state: run["state"].as_str().unwrap(),
                })
                .collect();
            let jobs: Vec<HeldJob<'_>> = case["jobs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|job| HeldJob {
                    run_id: job["runId"].as_str().unwrap(),
                    status: job["status"].as_str().unwrap(),
                    position: job["position"].as_i64().unwrap_or(0),
                    held_by: job["heldBy"].as_str(),
                    held_reason: job["heldReason"].as_str(),
                })
                .collect();
            let input = &case["input"];
            let got = pr_held(
                input["state"].as_str().unwrap(),
                input["pullRequestId"].as_str().unwrap(),
                input["mergeTrainId"].as_str(),
                &runs,
                &jobs,
            );
            assert_eq!(got, held_of(&case["expected"]), "{}", case["name"]);
        }
    }

    #[test]
    fn format_duration_matches_the_fixture() {
        for case in fixture()["formatDuration"].as_array().unwrap() {
            let ms = case["ms"].as_i64().unwrap();
            assert_eq!(format_check_duration(ms), case["expected"].as_str().unwrap(), "{ms}");
        }
    }

    #[test]
    fn checks_list_matches_the_fixture() {
        let cases = fixture()["checksList"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let list = checks_list(&rows(&case["checks"]), now(&case));
            let got: Vec<Value> = list
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "name": row.name,
                        "glyph": row.glyph.concept(),
                        "tone": row.tone.id(),
                        "duration": row.duration,
                        "url": row.url,
                    })
                })
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_specimen_is_the_first_checks_list_case() {
        let fixture = fixture();
        assert_eq!(fixture["specimen"]["checks"], fixture["checksList"][0]["checks"]);
        assert_eq!(fixture["specimen"]["now"], fixture["checksList"][0]["now"]);
    }

    #[test]
    fn checks_summary_matches_the_fixture() {
        for case in fixture()["checksSummary"].as_array().unwrap() {
            let got = checks_summary(&rows(&case["checks"])).map(|summary| {
                serde_json::json!({
                    "glyph": summary.glyph.concept(),
                    "tone": summary.tone.id(),
                    "value": summary.value,
                })
            });
            assert_eq!(got.unwrap_or(Value::Null), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_aggregate_matches_the_fixture() {
        let fixture = fixture();
        let Some(cases) = fixture["aggregate"].as_array() else {
            return;
        };
        for case in cases {
            let Some(checks) = case.get("checks") else {
                continue;
            };
            assert_eq!(
                aggregate_state(&rows(checks)),
                case["expected"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }
}

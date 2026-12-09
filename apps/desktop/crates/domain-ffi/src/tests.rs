//! The binding layer's own proof: the fixtures replay THROUGH the exports
//! (records in, records out), so a conversion that drops or swaps a field
//! fails here before any platform sees it; and `exports.json` lists exactly
//! the crate's exports (the platforms' smoke suites read it).

use serde_json::{json, Value};

use crate::ci_page::*;
use crate::ci_run::*;
use crate::code_view::*;
use crate::diff::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/domain-contract/fixtures/");

fn fixture(name: &str) -> Value {
    let path = format!("{FIXTURES}{name}");
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))).expect("fixture parses")
}

fn s(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

pub(crate) fn iso_ms_pub(iso: &str) -> i64 {
    iso_ms(iso)
}

fn iso_ms(iso: &str) -> i64 {
    domain::instant::parse_instant(iso).expect("an instant")
}

// ── exports.json ─────────────────────────────────────────────────────────

/// Every `#[uniffi::export] pub fn` of the crate, and every method of an
/// exported object's `impl` as `Object.method`, sorted.
fn exported_functions() -> Vec<String> {
    let sources = [
        include_str!("agent_settings.rs"),
        include_str!("ci_page.rs"),
        include_str!("ci_run.rs"),
        include_str!("code_view.rs"),
        include_str!("diff.rs"),
        include_str!("dock.rs"),
        include_str!("issue_index.rs"),
        include_str!("prompts.rs"),
        include_str!("session_index.rs"),
    ];
    let mut names = Vec::new();
    for source in sources {
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            if line.trim() != "#[uniffi::export]" {
                continue;
            }
            let next = lines.next().unwrap_or_default().trim();
            if let Some(object) = next.strip_prefix("impl ").and_then(|rest| rest.strip_suffix(" {")) {
                for line in lines.by_ref() {
                    if line == "}" {
                        break;
                    }
                    if let Some(method) = line.trim().strip_prefix("pub fn ").and_then(|rest| rest.split('(').next()) {
                        names.push(format!("{object}.{method}"));
                    }
                }
                continue;
            }
            let name = next.strip_prefix("pub fn ").and_then(|rest| rest.split('(').next()).expect("an export is a pub fn or an impl");
            names.push(name.to_string());
        }
    }
    names.sort();
    names
}

#[test]
fn exports_json_lists_every_export() {
    let listed: Vec<String> = serde_json::from_str::<Value>(include_str!("../exports.json")).expect("exports.json parses")["functions"]
        .as_array()
        .expect("functions")
        .iter()
        .map(|name| name.as_str().expect("a name").to_string())
        .collect();
    let exported = exported_functions();
    assert!(exported.len() > 80, "the scan found the exports: {exported:?}");
    assert_eq!(
        listed, exported,
        "exports.json is stale: write the sorted `#[uniffi::export]` names of src/*.rs into it (the platforms' smoke suites read it)"
    );
}

/// #EXP-2500: the fast transport (`gen-fast.ts`) dispatches every top-level
/// export: regenerate it with the bindings (`generate-bindings.sh`).
#[test]
fn fast_transport_dispatches_every_export() {
    let mut fast: Vec<String> = crate::fast_gen::EXPORTS.iter().map(|name| name.to_string()).collect();
    fast.sort();
    let top_level: Vec<String> = exported_functions().into_iter().filter(|name| !name.contains('.')).collect();
    assert_eq!(fast, top_level, "src/fast_gen.rs is stale: run generate-bindings.sh (it runs gen-fast.ts)");
}

/// A frame through [`crate::fast::call`]: arguments in UniFFI's encoding, the
/// answer back the same way; an answer past the buffer waits for `take`.
#[test]
fn fast_transport_round_trips_a_frame() {
    fn frame(id: &str, args: &[&[u8]], cap: usize) -> (i32, Vec<u8>) {
        let id = crate::fast_gen::EXPORTS.iter().position(|name| *name == id).expect("an export") as i32;
        let mut buf: Vec<u8> = args.concat();
        let len = buf.len() as i32;
        buf.resize(cap.max(buf.len()), 0);
        let n = unsafe { crate::fast::call(id, buf.as_mut_ptr() as i64, len, cap as i32) };
        (n, buf)
    }
    fn string(s: &str) -> Vec<u8> {
        [&(s.len() as i32).to_be_bytes()[..], s.as_bytes()].concat()
    }
    // agent_model_value(model: Option<String> = None, cli: Option<String> = Some("codex")) -> String
    let opt_none: Vec<u8> = [&1i32.to_be_bytes()[..], &[0u8]].concat();
    let codex = string("codex");
    let opt_codex: Vec<u8> = [&((codex.len() + 1) as i32).to_be_bytes()[..], &[1u8], &codex[..]].concat();
    let (n, out) = frame("agent_model_value", &[&opt_none, &opt_codex], 256);
    assert!(n > 5, "answered: {n}");
    assert_eq!(out[0], 0, "status ok");
    let len = i32::from_be_bytes(out[1..5].try_into().unwrap()) as usize;
    let direct = crate::agent_settings::agent_model_value(None, Some("codex".into())).expect("answers");
    assert_eq!(std::str::from_utf8(&out[5..5 + len]).unwrap(), direct);
    // Too small a buffer (the spec is kilobytes): minus the length, then take.
    let (n, _) = frame("agent_settings_spec", &[], 16);
    assert!(n < -1000, "did not fit: {n}");
    let mut big = vec![0u8; (-n) as usize];
    assert_eq!(unsafe { crate::fast::take(big.as_mut_ptr() as i64, -n) }, -n);
    assert_eq!(big[0], 0, "status ok");
    // A short frame is an unexpected error (status 2), never a crash.
    let (_, out) = frame("agent_model_value", &[&opt_none], 256);
    assert_eq!(out[0], 2);
}

// ── panics and bad JSON ──────────────────────────────────────────────────

#[test]
fn a_panic_comes_back_as_an_error() {
    let result: crate::DcResult<()> = crate::guard(|| panic!("boom"));
    assert_eq!(result, Err(crate::DcError::Panic { reason: "boom".into() }));
}

#[test]
fn malformed_json_is_an_error_not_a_panic() {
    assert!(matches!(code_commit_author("{".into()), Err(crate::DcError::Json { .. })));
    assert!(matches!(runner_settings(Some("[".into())), Err(crate::DcError::Json { .. })));
    assert!(matches!(code_commit_days("{}".into(), 0), Err(crate::DcError::Json { .. })));
}

// ── diff ─────────────────────────────────────────────────────────────────

fn status_of(value: &Value) -> DcDiffStatus {
    match value.as_str() {
        Some("added") => DcDiffStatus::Added,
        Some("removed") => DcDiffStatus::Removed,
        Some("renamed") => DcDiffStatus::Renamed,
        Some("copied") => DcDiffStatus::Copied,
        _ => DcDiffStatus::Modified,
    }
}

#[test]
fn diff_cases_replay_through_the_binding() {
    let cases = fixture("diff/cases.json");
    let cases = cases.as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = text(&case["name"]);
        let parsed = if case["form"] == "pullFile" && case["pullFile"].is_object() {
            let file = &case["pullFile"];
            let file = diff_from_pull_file(
                text(&file["filename"]),
                s(&file["previous_filename"]),
                text(&file["status"]),
                file["additions"].as_i64().unwrap(),
                file["deletions"].as_i64().unwrap(),
                s(&file["patch"]),
            )
            .unwrap();
            DcDiffParsed { files: vec![file], truncated_lines: None }
        } else if case["form"] == "hunks" && case["path"].is_string() {
            let file = diff_parse_patch(text(&case["path"]), status_of(&case["status"]), s(&case["input"])).unwrap();
            DcDiffParsed { files: vec![file], truncated_lines: None }
        } else {
            diff_parse(text(&case["input"])).unwrap()
        };
        assert_eq!(diff_render(parsed.clone()).unwrap(), strings(&case["expected"]), "{name}");
        if case["expectedMerged"].is_array() {
            let merged = DcDiffParsed { files: diff_merge_files_by_path(parsed.files.clone()).unwrap(), truncated_lines: parsed.truncated_lines };
            assert_eq!(diff_render(merged).unwrap(), strings(&case["expectedMerged"]), "{name} merged");
        }
        let totals = diff_totals(parsed.files.clone()).unwrap();
        assert_eq!(diff_summary_label(totals.files, totals.additions, totals.deletions).unwrap(), text(&case["summary"]), "{name} summary");
        // The FIRST file's run (as the domain's own replay).
        let mut unchanged = Vec::new();
        for file in parsed.files.iter().take(1) {
            if let Some(first) = file.hunks.first() {
                unchanged.push(diff_unchanged_before(first.clone()).unwrap());
            }
            for pair in file.hunks.windows(2) {
                unchanged.push(diff_unchanged_between(pair[0].clone(), pair[1].clone()).unwrap());
            }
        }
        let want: Vec<i32> = case["unchanged"].as_array().unwrap().iter().map(|n| n.as_i64().unwrap() as i32).collect();
        assert_eq!(unchanged, want, "{name} unchanged");
    }
}

#[test]
fn diff_summaries_and_labels_replay_through_the_binding() {
    for case in fixture("diff/summary.json").as_array().unwrap() {
        let got = diff_summary_label(case["files"].as_i64().unwrap(), case["additions"].as_i64().unwrap() as i32, case["deletions"].as_i64().unwrap() as i32);
        assert_eq!(got.unwrap(), text(&case["expected"]));
    }
    assert_eq!(diff_additions_label(12).unwrap(), "+12");
    assert_eq!(diff_deletions_label(3).unwrap(), "\u{2212}3");
    assert_eq!(diff_unchanged_label(1).unwrap(), "1 unchanged line");
    assert_eq!(diff_line_max().unwrap(), i32::MAX);
}

#[test]
fn diff_tree_cases_replay_through_the_binding() {
    for case in fixture("diff/tree.json").as_array().unwrap() {
        let files: Vec<DcDiffFile> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| DcDiffFile {
                path: text(&file["path"]),
                previous_path: None,
                status: DcDiffStatus::Modified,
                additions: file["additions"].as_i64().unwrap() as i32,
                deletions: file["deletions"].as_i64().unwrap() as i32,
                binary: false,
                hunks: Vec::new(),
            })
            .collect();
        let tree = diff_file_tree(files, text(&case["query"])).unwrap();
        assert_eq!(diff_render_tree(tree).unwrap(), strings(&case["expected"]), "{}", case["name"]);
    }
}

// ── code view ────────────────────────────────────────────────────────────

/// JSON numbers compare as f64 (the reference is JS).
fn normalized(value: &Value) -> Value {
    match value {
        Value::Number(number) => json!(number.as_f64().unwrap_or_default()),
        Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), normalized(value))).collect()),
        other => other.clone(),
    }
}

fn code_world(code: &Value, name: &Value) -> Value {
    let mut world = code["world"].clone();
    match name.as_str() {
        Some("empty") => {
            world["refs"] = json!({"defaultBranch": null, "refs": [], "branchCount": 0, "tagCount": 0});
            world["commitCount"] = Value::Null;
            world["folders"] = json!({});
            world["lastCommits"] = json!({});
            world["blobs"] = json!({});
            world["blame"] = json!({});
            world["files"] = json!({"commit": "", "paths": [], "truncated": false});
            world["log"] = json!({"commits": [], "next": null});
        }
        Some("github") => {
            world["repo"] = json!({"fullName": "acme/engine", "cloneUrl": "https://github.com/acme/engine.git"});
            world["commitCount"] = Value::Null;
        }
        _ => {}
    }
    world
}

/// A present, non-null entry as JSON text.
fn json_at(map: &Value, key: &str) -> Option<String> {
    map.get(key).filter(|v| !v.is_null()).map(Value::to_string)
}

fn route_of(route: &Value) -> DcCodeRoute {
    DcCodeRoute {
        kind: match route["kind"].as_str() {
            Some("blob") => DcCodeRouteKind::Blob,
            Some("blame") => DcCodeRouteKind::Blame,
            Some("find") => DcCodeRouteKind::Find,
            _ => DcCodeRouteKind::Tree,
        },
        ref_name: text(&route["ref"]),
        path: text(&route["path"]),
        selection: s(&route["selection"]),
        plain: route["plain"].as_bool() == Some(true),
    }
}

fn repo_of(world: &Value) -> DcCodeRepo {
    DcCodeRepo { full_name: text(&world["repo"]["fullName"]), clone_url: text(&world["repo"]["cloneUrl"]) }
}

fn ref_matches(case: &Value) -> Option<Vec<String>> {
    case["refMatches"].as_array().map(|items| items.iter().map(Value::to_string).collect())
}

#[test]
fn code_view_cases_replay_through_the_binding() {
    let code = fixture("code-view.json");
    let cases = code["cases"].as_array().unwrap();
    assert!(cases.len() >= 30);
    for case in cases {
        let world = code_world(&code, &case["world"]);
        let route = route_of(&case["route"]);
        let pending = strings(&case["pending"]);
        let file = matches!(route.kind, DcCodeRouteKind::Blob | DcCodeRouteKind::Blame);
        let folder = if route.kind == DcCodeRouteKind::Tree { world["folders"].get(&route.path).filter(|v| !v.is_null()).cloned() } else { None };
        let readme = folder.as_ref().and_then(|folder| {
            folder["entries"]
                .as_array()
                .and_then(|entries| entries.iter().find(|entry| entry["kind"] == "file" && text(&entry["name"]).to_lowercase() == "readme.md"))
                .and_then(|entry| json_at(&world["blobs"], entry["path"].as_str().unwrap_or_default()))
        });
        let parent = code_parent_path(route.path.clone()).unwrap();
        let mut input = DcCodeViewInput {
            repo: repo_of(&world),
            phone: case["phone"].as_bool() == Some(true),
            now: text(&world["now"]),
            refs_json: json_at(&world, "refs"),
            ref_matches_json: ref_matches(case),
            last_commits_json: match route.kind {
                DcCodeRouteKind::Tree => json_at(&world["lastCommits"], &route.path),
                _ if file => json_at(&world["lastCommits"], &parent),
                _ => None,
            },
            readme_json: readme,
            blob_json: if file { json_at(&world["blobs"], &route.path) } else { None },
            blame_json: if route.kind == DcCodeRouteKind::Blame { json_at(&world["blame"], &route.path) } else { None },
            files_json: json_at(&world, "files"),
            folder_json: folder.as_ref().map(Value::to_string),
            expanded: strings(&case["expanded"]),
            query: text(&case["query"]),
            commit_count: world["commitCount"].as_i64(),
            route,
            pending: pending.clone(),
        };
        for key in &pending {
            match key.as_str() {
                "refs" => input.refs_json = None,
                "folder" => input.folder_json = None,
                "lastCommits" => input.last_commits_json = None,
                "readme" => input.readme_json = None,
                "blob" => input.blob_json = None,
                "blame" => input.blame_json = None,
                "files" => input.files_json = None,
                other => panic!("unknown pending {other}"),
            }
        }
        let screen = code_view_screen(input).unwrap();
        let got = json!({"title": screen.title, "tabs": screen.tabs, "tree": serde_json::from_str::<Value>(&screen.tree_json).unwrap()});
        assert_eq!(normalized(&got), normalized(&case["screen"]), "{}", case["name"]);
    }
}

#[test]
fn code_view_commits_cases_replay_through_the_binding() {
    let code = fixture("code-view.json");
    for case in code["commitsCases"].as_array().unwrap() {
        let world = code_world(&code, &case["world"]);
        let pending = strings(&case["pending"]);
        let log = if pending.iter().any(|p| p == "log") {
            None
        } else if case["lastPage"].as_bool() == Some(true) {
            let mut log = world["log"].clone();
            log["next"] = Value::Null;
            Some(log.to_string())
        } else {
            Some(world["log"].to_string())
        };
        let tree = code_commits_tree(DcCodeCommitsInput {
            repo: repo_of(&world),
            ref_name: text(&case["ref"]),
            path: text(&case["path"]),
            phone: case["phone"].as_bool() == Some(true),
            utc_offset_minutes: case["utcOffsetMinutes"].as_i64().unwrap_or(60),
            refs_json: json_at(&world, "refs"),
            ref_matches_json: ref_matches(case),
            log_json: log,
            loading_more: false,
            pending,
        })
        .unwrap();
        assert_eq!(normalized(&serde_json::from_str(&tree).unwrap()), normalized(&case["tree"]), "{}", case["name"]);
    }
}

#[test]
fn code_view_pure_rules_replay_through_the_binding() {
    let code = fixture("code-view.json");
    for case in code["splitCases"].as_array().unwrap() {
        let split = code_parse_splat(text(&case["splat"]), strings(&case["refs"])).unwrap();
        assert_eq!(json!({"ref": split.ref_name, "path": split.path}), case["expected"], "{}", case["splat"]);
    }
    for case in code["candidateCases"].as_array().unwrap() {
        assert_eq!(code_splat_candidates(text(&case["splat"])).unwrap(), strings(&case["expected"]), "{}", case["splat"]);
    }
    for case in code["rankCases"].as_array().unwrap() {
        let paths = strings(case.get("paths").unwrap_or(&code["world"]["files"]["paths"]));
        assert_eq!(code_rank_goto_paths(paths, text(&case["query"])).unwrap(), strings(&case["expected"]), "{}", case["query"]);
    }
    for case in code["locCases"].as_array().unwrap() {
        assert_eq!(code_loc(text(&case["text"])).unwrap(), case["expected"].as_i64().unwrap());
    }
    for case in code["ageCases"].as_array().unwrap() {
        assert_eq!(code_short_age(text(&case["at"]), text(&case["now"])).unwrap(), text(&case["expected"]));
    }
}

// ── ci run ───────────────────────────────────────────────────────────────

fn ci_job(job: &Value, index: usize) -> DcCiJob {
    DcCiJob {
        id: s(&job["id"]).unwrap_or_else(|| format!("job-{index}")),
        check: text(&job["check"]),
        position: job["position"].as_i64().unwrap_or(index as i64),
        status: text(&job["status"]),
        conclusion: s(&job["conclusion"]),
        reason: s(&job["reason"]),
        runner_label: s(&job["runnerLabel"]),
        started_at: s(&job["startedAt"]),
        completed_at: s(&job["completedAt"]),
    }
}

fn ci_jobs(jobs: &Value) -> Vec<DcCiJob> {
    jobs.as_array().map(|jobs| jobs.iter().enumerate().map(|(i, job)| ci_job(job, i)).collect()).unwrap_or_default()
}

fn ci_run_of(run: &Value) -> DcCiRun {
    DcCiRun {
        id: text(&run["id"]),
        number: run["number"].as_i64().unwrap_or_default(),
        name: text(&run["name"]),
        state: text(&run["state"]),
        error: s(&run["error"]),
        sha: text(&run["sha"]),
        started_at: s(&run["startedAt"]),
        completed_at: s(&run["completedAt"]),
        ref_name: s(&run["ref"]),
        provider: s(&run["provider"]),
        external_url: s(&run["externalUrl"]),
        external_access: s(&run["externalAccess"]),
        title: s(&run["title"]),
        created_at: s(&run["createdAt"]),
    }
}

fn status_id(status: DcCiRunStatus) -> &'static str {
    match status {
        DcCiRunStatus::Queued => "queued",
        DcCiRunStatus::Running => "running",
        DcCiRunStatus::Passed => "passed",
        DcCiRunStatus::Failed => "failed",
        DcCiRunStatus::Cancelled => "cancelled",
    }
}

fn tone_id(tone: DcCiTone) -> &'static str {
    match tone {
        DcCiTone::Neutral => "neutral",
        DcCiTone::Info => "info",
        DcCiTone::Success => "success",
        DcCiTone::Danger => "danger",
    }
}

fn glyph_id(glyph: DcCheckGlyph) -> &'static str {
    match glyph {
        DcCheckGlyph::Failed => "ci-failed",
        DcCheckGlyph::Running => "ci-running",
        DcCheckGlyph::Queued => "ci-queued",
        DcCheckGlyph::Passed => "ci-passed",
        DcCheckGlyph::Skipped => "ci-skipped",
    }
}

fn check_tone_id(tone: DcCheckTone) -> &'static str {
    match tone {
        DcCheckTone::Muted => "muted",
        DcCheckTone::Green => "green",
        DcCheckTone::Red => "red",
    }
}

fn job_row_json(row: &DcCiJobListRow) -> Value {
    json!({
        "id": row.id, "title": row.title, "subtitle": row.subtitle, "glyph": glyph_id(row.glyph), "tone": check_tone_id(row.tone),
        "duration": row.duration, "status": status_id(row.status), "statusTone": tone_id(row.status_tone),
    })
}

#[test]
fn ci_run_cases_replay_through_the_binding() {
    let f = fixture("ci-run.json");
    for case in f["jobRows"].as_array().unwrap() {
        let rows = ci_run_job_rows(ci_jobs(&case["jobs"]), iso_ms(case["now"].as_str().unwrap())).unwrap();
        let got: Vec<Value> = rows.iter().map(job_row_json).collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in f["runStatus"].as_array().unwrap() {
        let status = ci_run_status(text(&case["state"]), ci_jobs(&case["jobs"])).unwrap();
        let tone = ci_run_status_tone(status).unwrap();
        assert_eq!(json!({"status": status_id(status), "tone": tone_id(tone)}), case["expected"], "{}", case["name"]);
    }
    for case in f["jobsCaption"].as_array().unwrap() {
        assert_eq!(ci_run_jobs_caption(ci_jobs(&case["jobs"])).unwrap(), text(&case["expected"]), "{}", case["name"]);
    }
    for case in f["jobSummary"].as_array().unwrap() {
        let summary = ci_run_job_summary(ci_job(&case["job"], 0), iso_ms(case["now"].as_str().unwrap())).unwrap();
        assert_eq!(summary, text(&case["expected"]), "{}", case["name"]);
    }
    for case in f["chips"].as_array().unwrap() {
        let pr = case["pullRequest"].as_object().map(|pr| DcCiPullRequest { number: pr["number"].as_i64().unwrap(), base: text(&pr["base"]) });
        let chips =
            ci_run_chips(ci_run_of(&case["run"]), ci_jobs(&case["jobs"]), pr, s(&case["author"]), iso_ms(case["now"].as_str().unwrap())).unwrap();
        let got: Vec<Value> = chips.iter().map(|c| json!({"id": c.id, "label": c.label, "icon": c.icon, "dot": c.dot})).collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in f["actions"].as_array().unwrap() {
        let actions = ci_run_actions(ci_run_of(case)).unwrap();
        let primary = actions.primary.map(|p| match p {
            DcCiPrimary::RerunFailed => "rerunFailed",
            DcCiPrimary::RerunAll => "rerunAll",
            DcCiPrimary::Cancel => "cancel",
        });
        assert_eq!(json!({"primary": primary, "fix": actions.fix, "menu": actions.menu}), case["expected"], "{}", case["name"]);
    }
    for case in f["fixPrompt"].as_array().unwrap() {
        let input = &case["input"];
        let prompt = ci_run_fix_prompt(ci_run_of(&input["run"]), text(&input["repository"]), s(&input["job"]), s(&input["log"])).unwrap();
        assert_eq!(prompt, text(&case["expected"]), "{}", case["name"]);
    }
    for case in f["steps"].as_array().unwrap() {
        let steps = ci_run_steps_of(Some(case["steps"].to_string())).unwrap();
        let items = ci_run_steps(steps, iso_ms(case["now"].as_str().unwrap())).unwrap();
        let got: Vec<Value> = items
            .iter()
            .map(|item| {
                let status = match item.status {
                    DcCiTraceStatus::Pending => "pending",
                    DcCiTraceStatus::Running => "running",
                    DcCiTraceStatus::Done => "done",
                    DcCiTraceStatus::Skipped => "skipped",
                    DcCiTraceStatus::Error => "error",
                };
                json!({"title": item.title, "status": status, "description": item.description})
            })
            .collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    let limits = ci_run_limits().unwrap();
    assert_eq!(limits.live_tail_ms, f["liveTailMs"].as_i64().unwrap());
    assert_eq!(limits.log_max_lines_wide, f["logMaxLines"]["wide"].as_i64().unwrap());
    assert_eq!(limits.log_max_lines_phone, f["logMaxLines"]["phone"].as_i64().unwrap());
    assert_eq!(limits.fix_log_lines, f["fixLogLines"].as_i64().unwrap());
    assert_eq!(limits.job_filter_above, f["jobFilterAbove"].as_i64().unwrap());
}

#[test]
fn runner_settings_replay_through_the_binding() {
    let f = fixture("runner-settings.json");
    let defaults = runner_settings(None).unwrap();
    assert_eq!(defaults.enabled, f["defaults"]["enabled"].as_bool().unwrap());
    assert_eq!(defaults.slots as i64, f["defaults"]["slots"].as_i64().unwrap());
    let timeouts: Vec<Value> = runner_timeout_options().unwrap().into_iter().map(|o| json!({"value": o.value, "label": o.label})).collect();
    assert_eq!(Value::Array(timeouts), f["timeoutOptions"]);
    let memory: Vec<Value> = runner_memory_options().unwrap().into_iter().map(|o| json!({"value": o.value, "label": o.label})).collect();
    assert_eq!(Value::Array(memory), f["memoryOptions"]);
    assert_eq!(runner_onboarding_label().unwrap(), text(&f["onboarding"]["label"]));
}

// ── ci page ──────────────────────────────────────────────────────────────

fn page_input(value: &Value) -> DcCiPageInput {
    serde_json::from_value::<domain::ci_page::CiPageInput>(value.clone()).expect("the input hydrates").into()
}

fn filter_of(value: &Value) -> DcCiRunFilter {
    let domain::ci_page::CiRunFilter { status, repository_id, source } = serde_json::from_value(value.clone()).unwrap_or_default();
    DcCiRunFilter {
        status: Some(match status {
            domain::ci_page::CiFilter::All => DcCiFilter::All,
            domain::ci_page::CiFilter::Running => DcCiFilter::Running,
            domain::ci_page::CiFilter::Failed => DcCiFilter::Failed,
            domain::ci_page::CiFilter::Mine => DcCiFilter::Mine,
        }),
        repository_id,
        source: source.map(Into::into),
    }
}

fn kinds_of(value: &Value) -> Option<Vec<DcCiRunKind>> {
    value.as_array().map(|kinds| {
        kinds.iter().map(|kind| domain::ci_page::CiRunKind::parse(kind.as_str().unwrap()).expect("a kind").into()).collect()
    })
}

#[test]
fn ci_page_fixture_replays_through_the_binding() {
    let f = fixture("ci-page.json");
    let scenario = ci_page_scenario().unwrap();
    // The scenario round-trips (every record field survives both ways).
    assert_eq!(scenario, page_input(&f["scenario"]));
    let chip = ci_page_runner_chip(scenario.clone()).unwrap().unwrap();
    assert_eq!(json!({"label": chip.label, "online": chip.online}), f["runnerChip"]);
    let options: Vec<Value> = ci_page_repo_options(scenario.clone()).unwrap().into_iter().map(|o| json!({"label": o.label, "value": o.value})).collect();
    assert_eq!(Value::Array(options), f["repoOptions"]);
    let counts = ci_page_tab_counts(scenario.clone()).unwrap();
    assert_eq!(json!({"overview": counts.overview, "train": counts.train, "runners": counts.runners}), f["tabCounts"]);
    let runners: Vec<Value> = ci_page_runner_rows(scenario.clone())
        .unwrap()
        .into_iter()
        .map(|r| json!({"id": r.id, "title": r.title, "subtitle": r.subtitle, "online": r.online, "busy": r.busy, "queue": r.queue, "offlineSince": r.offline_since}))
        .collect();
    assert_eq!(Value::Array(runners), f["runners"]);
    for (repo, want) in f["typicalTrainMs"].as_object().unwrap() {
        assert_eq!(ci_page_typical_train_ms(scenario.clone(), repo.clone()).unwrap(), want.as_i64(), "{repo}");
    }
    for case in f["dayTitleCases"].as_array().unwrap() {
        let title = ci_page_day_title(text(&case["day"]), text(&case["now"]), case["utcOffsetMinutes"].as_i64().unwrap()).unwrap();
        assert_eq!(title, text(&case["expected"]));
    }
    for case in f["etaCases"].as_array().unwrap() {
        let eta = ci_page_train_eta(case["typicalMs"].as_i64(), case["elapsedMs"].as_i64().unwrap()).unwrap();
        assert_eq!(eta.map(|e| json!({"eta": e.eta, "progress": e.progress})).unwrap_or(Value::Null), case["expected"]);
    }
    for case in f["kindCases"].as_array().unwrap() {
        let run: domain::ci_page::CiPageRun = serde_json::from_value(json!({"id": "r", "repositoryId": "", "number": 1, "name": "ci", "state": "pending"}))
            .map(|mut run: domain::ci_page::CiPageRun| {
                let partial = &case["run"];
                run.trigger = text(&partial["trigger"]);
                run.merge_train_id = s(&partial["mergeTrainId"]);
                run.r#ref = s(&partial["ref"]);
                run.pull_request_id = s(&partial["pullRequestId"]);
                run.repository_id = text(&partial["repositoryId"]);
                run
            })
            .unwrap();
        let repos = page_input(&json!({"repos": case["repos"]})).repos;
        let kind = ci_page_run_kind(run.into(), repos).unwrap();
        assert_eq!(domain::ci_page::CiRunKind::from(kind).id(), text(&case["expected"]), "{}", case["name"]);
    }
}

/// The complex views: the binding's answer = the domain's own for the same
/// input (which the domain suite replays against the fixture), after the
/// input went Dc → domain → Dc → domain.
#[test]
fn ci_page_views_match_the_domain_through_the_binding() {
    use domain::ci_page as d;
    let f = fixture("ci-page.json");
    let scenario: d::CiPageInput = serde_json::from_value(f["scenario"].clone()).unwrap();
    let dc = DcCiPageInput::from(scenario.clone());
    for case in f["runGroupsCases"].as_array().unwrap() {
        let filter = filter_of(&case["filter"]);
        let kinds = kinds_of(&case["kinds"]);
        let domain_kinds: Option<Vec<d::CiRunKind>> = kinds.clone().map(|k| k.into_iter().map(Into::into).collect());
        let want: Vec<DcCiRunGroup> = d::ci_run_groups(&scenario, &filter.clone().into(), domain_kinds.as_deref()).into_iter().map(Into::into).collect();
        assert_eq!(ci_page_run_groups(dc.clone(), filter.clone(), kinds.clone()).unwrap(), want, "{}", case["name"]);
        let list: Vec<DcCiRunListRow> = d::ci_run_list(&scenario, &filter.clone().into(), domain_kinds.as_deref()).into_iter().map(Into::into).collect();
        assert_eq!(ci_page_run_list(dc.clone(), filter, kinds).unwrap(), list, "{}", case["name"]);
    }
    for case in f["runningCases"].as_array().unwrap() {
        let repo = s(&case["repositoryId"]);
        let want: Vec<DcCiLiveRow> = d::ci_running_now(&scenario, repo.as_deref()).into_iter().map(Into::into).collect();
        assert!(!want.is_empty() || case["expected"].as_array().unwrap().is_empty());
        assert_eq!(ci_page_running_now(dc.clone(), repo).unwrap(), want, "{}", case["name"]);
    }
    for case in f["runContextCases"].as_array().unwrap() {
        let run = scenario.runs.iter().find(|run| run.id == text(&case["run"])).unwrap().clone();
        let want: DcCiRunContext = d::ci_run_context(&run, &scenario).into();
        assert_eq!(ci_page_run_context(run.clone().into(), dc.clone()).unwrap(), want, "{}", case["run"]);
        let row: DcCiRunListRow = d::ci_run_row(&run, &scenario).into();
        assert_eq!(ci_page_run_row(run.into(), dc.clone()).unwrap(), row);
    }
    for (key, run) in [("needsCases", "needs"), ("queueCases", "queue"), ("badgeCases", "badge")] {
        for case in f[key].as_array().unwrap() {
            // A queue case's `input` overrides the scenario's keys.
            let input = if run == "queue" {
                let mut world = f["scenario"].clone();
                if let Some(over) = case["input"].as_object() {
                    for (key, value) in over {
                        world[key] = value.clone();
                    }
                }
                world
            } else {
                case["input"].clone()
            };
            let input: d::CiPageInput = serde_json::from_value(input).unwrap();
            let dc = DcCiPageInput::from(input.clone());
            match run {
                "needs" => {
                    let want: Vec<DcCiNeedsRow> = d::ci_needs_you(&input).into_iter().map(Into::into).collect();
                    assert_eq!(ci_page_needs_you(dc).unwrap(), want, "{}", case["name"]);
                }
                "queue" => {
                    let want: Vec<DcCiQueueRepo> = d::ci_queue(&input).into_iter().map(Into::into).collect();
                    assert_eq!(ci_page_queue(dc).unwrap(), want, "{}", case["name"]);
                }
                _ => {
                    let badge = ci_page_badge(dc).unwrap();
                    assert_eq!(badge.count as usize, d::ci_badge(&input).count, "{}", case["name"]);
                    assert_eq!(badge.tone, "attention");
                }
            }
        }
    }
}

/// #EXP-2452: a tab's snapshot = the per-section exports over the same input.
#[test]
fn ci_page_snapshot_is_the_sections_in_one_call() {
    let input = ci_page_scenario().unwrap();
    let filter = DcCiRunFilter { status: Some(DcCiFilter::Failed), repository_id: None, source: None };
    let kinds = Some(vec![DcCiRunKind::PullRequest]);
    let overview = ci_page_snapshot(input.clone(), DcCiTab::Overview, filter.clone(), kinds.clone(), Some("repo-engine".into())).unwrap();
    assert_eq!(overview.tab_counts, ci_page_tab_counts(input.clone()).unwrap());
    assert_eq!(overview.repo_options, ci_page_repo_options(input.clone()).unwrap());
    assert_eq!(overview.runner_chip, ci_page_runner_chip(input.clone()).unwrap());
    assert_eq!(overview.run_groups, ci_page_run_groups(input.clone(), filter.clone(), kinds.clone()).unwrap());
    assert_eq!(overview.needs_you, ci_page_needs_you(input.clone()).unwrap());
    assert_eq!(overview.running_now, ci_page_running_now(input.clone(), Some("repo-engine".into())).unwrap());
    assert!(overview.queue.is_empty() && overview.runner_rows.is_empty());
    let train = ci_page_snapshot(input.clone(), DcCiTab::Train, filter.clone(), None, None).unwrap();
    assert_eq!(train.queue, ci_page_queue(input.clone()).unwrap());
    assert!(train.needs_you.is_empty() && train.run_groups.is_empty() && train.runner_rows.is_empty());
    let runners = ci_page_snapshot(input.clone(), DcCiTab::Runners, filter, None, None).unwrap();
    assert_eq!(runners.runner_rows, ci_page_runner_rows(input).unwrap());
    assert!(runners.queue.is_empty() && runners.repo_options.is_empty());
}

/// #EXP-2452: the index answers what the one-shot snapshot answers over the
/// same rows: after every table was sent whole, after a row changed in place,
/// after a run arrived and one left (edits), after a reorder (an order), and a
/// stale patch fails whole, applying nothing.
#[test]
fn ci_page_index_is_the_snapshot_over_the_rows_it_holds() {
    fn order<T>(rows: &[T], id: impl Fn(&T) -> &String) -> Option<Vec<String>> {
        Some(rows.iter().map(|row| id(row).clone()).collect())
    }
    let input = ci_page_scenario().unwrap();
    let whole = |i: &DcCiPageInput| DcCiPagePatch {
        viewer_id: Some(i.viewer_id.clone()),
        runs: Some(DcCiRunsPatch { order: order(&i.runs, |r| &r.id), rows: i.runs.clone(), ..Default::default() }),
        jobs: Some(DcCiJobsPatch { order: order(&i.jobs, |r| &r.id), rows: i.jobs.clone(), ..Default::default() }),
        repos: Some(DcCiReposPatch { order: order(&i.repos, |r| &r.id), rows: i.repos.clone(), ..Default::default() }),
        pull_requests: Some(DcCiPullRequestsPatch { order: order(&i.pull_requests, |r| &r.id), rows: i.pull_requests.clone(), ..Default::default() }),
        sessions: Some(DcCiSessionsPatch { order: order(&i.sessions, |r| &r.id), rows: i.sessions.clone(), ..Default::default() }),
        runners: Some(DcCiRunnersPatch { order: order(&i.runners, |r| &r.id), rows: i.runners.clone(), ..Default::default() }),
        users: Some(DcCiUsersPatch { order: order(&i.users, |r| &r.id), rows: i.users.clone(), ..Default::default() }),
        trains: Some(DcCiTrainsPatch { order: order(&i.trains, |r| &r.id), rows: i.trains.clone(), ..Default::default() }),
        train_events: Some(DcCiTrainEventsPatch { order: order(&i.train_events, |r| &r.id), rows: i.train_events.clone(), ..Default::default() }),
    };
    let query = |i: &DcCiPageInput, tab, filter: &DcCiRunFilter, repository_id: Option<&str>| DcCiPageQuery {
        tab,
        filter: filter.clone(),
        kinds: None,
        repository_id: repository_id.map(Into::into),
        now: i.now.clone(),
        utc_offset_minutes: i.utc_offset_minutes,
    };
    let any = DcCiRunFilter { status: None, repository_id: None, source: None };
    let same = |index: &DcCiPageIndex, i: &DcCiPageInput, patch: DcCiPagePatch| {
        let mut patch = Some(patch);
        for tab in [DcCiTab::Overview, DcCiTab::Train, DcCiTab::Runners] {
            let got = index.snapshot(query(i, tab, &any, None), patch.take().unwrap_or_default()).unwrap();
            assert_eq!(got, ci_page_snapshot(i.clone(), tab, any.clone(), None, None).unwrap(), "{tab:?}");
        }
    };
    let index = DcCiPageIndex::new();
    same(&index, &input, whole(&input));

    // One job flips in place, the clock ticks.
    let mut next = input.clone();
    next.jobs[0].status = "completed".into();
    next.jobs[0].conclusion = Some("failure".into());
    next.now = "2026-11-27T10:31:00.000Z".into();
    let flip = DcCiJobsPatch { rows: vec![next.jobs[0].clone()], at: vec![-1], ..Default::default() };
    let failed = DcCiRunFilter { status: Some(DcCiFilter::Failed), repository_id: None, source: None };
    assert_eq!(
        index.snapshot(query(&next, DcCiTab::Overview, &failed, Some("repo-engine")), DcCiPagePatch { jobs: Some(flip), ..Default::default() }).unwrap(),
        ci_page_snapshot(next.clone(), DcCiTab::Overview, failed, None, Some("repo-engine".into())).unwrap()
    );

    // A run arrives first and one in the middle, the last leaves, one changes: edits.
    let mut first = next.runs[1].clone();
    first.id = "r-new".into();
    first.number = 999;
    let mut middle = first.clone();
    middle.id = "r-mid".into();
    let gone = next.runs.pop().unwrap().id;
    next.runs[2].state = "failure".into();
    let changed = next.runs[2].clone();
    next.runs.insert(0, first.clone());
    next.runs.insert(4, middle.clone());
    let edits = DcCiRunsPatch { order: None, removed: vec![gone], rows: vec![first, changed, middle], at: vec![0, -1, 4] };
    same(&index, &next, DcCiPagePatch { runs: Some(edits), ..Default::default() });

    // A reorder: the order crosses, no rows.
    next.runs.swap(1, 2);
    same(&index, &next, DcCiPagePatch { runs: Some(DcCiRunsPatch { order: order(&next.runs, |r| &r.id), ..Default::default() }), ..Default::default() });

    // Stale: nothing applies, not even the valid jobs patch beside it.
    let mut jobs = next.clone();
    jobs.jobs[0].status = "queued".into();
    let valid_jobs = Some(DcCiJobsPatch { rows: vec![jobs.jobs[0].clone()], at: vec![-1], ..Default::default() });
    let stale = [
        DcCiRunsPatch { rows: vec![DcCiPageRun { id: "nope".into(), ..Default::default() }], at: vec![-1], ..Default::default() },
        DcCiRunsPatch { removed: vec!["nope".into()], ..Default::default() },
        DcCiRunsPatch { rows: vec![next.runs[0].clone()], at: vec![0], ..Default::default() },
        DcCiRunsPatch { rows: vec![DcCiPageRun { id: "far".into(), ..Default::default() }], at: vec![999], ..Default::default() },
        DcCiRunsPatch { order: Some(vec![next.runs[0].id.clone(), next.runs[0].id.clone()]), ..Default::default() },
    ];
    for runs in stale {
        let patch = DcCiPagePatch { viewer_id: Some("u-other".into()), runs: Some(runs.clone()), jobs: valid_jobs.clone(), ..Default::default() };
        assert!(matches!(index.snapshot(query(&next, DcCiTab::Overview, &any, None), patch), Err(crate::DcError::Stale { .. })), "{runs:?}");
    }
    same(&index, &next, DcCiPagePatch::default());
}

// #EXP-2453: `diff_parse_compact` = `diff_parse` + the labels, byte for byte.
#[test]
fn diff_parse_compact_matches_parse_and_labels() {
    struct R<'a>(&'a [u8], usize);
    impl R<'_> {
        fn take(&mut self, n: usize) -> &[u8] {
            self.1 += n;
            &self.0[self.1 - n..self.1]
        }
        fn u8(&mut self) -> u8 {
            self.take(1)[0]
        }
        fn u32(&mut self) -> u32 {
            u32::from_le_bytes(self.take(4).try_into().unwrap())
        }
        fn i32(&mut self) -> Option<i32> {
            Some(i32::from_le_bytes(self.take(4).try_into().unwrap())).filter(|n| *n >= 0)
        }
        fn str(&mut self) -> String {
            let n = self.u32() as usize;
            String::from_utf8(self.take(n).to_vec()).unwrap()
        }
    }
    let statuses = [DcDiffStatus::Added, DcDiffStatus::Removed, DcDiffStatus::Modified, DcDiffStatus::Renamed, DcDiffStatus::Copied];
    let kinds = [DcDiffLineKind::Add, DcDiffLineKind::Del, DcDiffLineKind::Context, DcDiffLineKind::Meta];
    let cases = fixture("diff/cases.json");
    let mut inputs: Vec<String> = cases.as_array().unwrap().iter().filter_map(|c| c["input"].as_str().map(String::from)).collect();
    inputs.push(String::new());
    for input in inputs {
        let parsed = diff_parse(input.clone()).unwrap();
        let bytes = diff_parse_compact(input.clone()).unwrap();
        let mut r = R(&bytes, 0);
        assert_eq!(r.i32(), parsed.truncated_lines, "{input}");
        let files = r.u32() as usize;
        assert_eq!(files, parsed.files.len(), "{input}");
        for file in &parsed.files {
            assert_eq!(r.str(), file.path);
            let previous = if r.u8() == 1 { Some(r.str()) } else { None };
            assert_eq!(previous, file.previous_path);
            assert_eq!(statuses[r.u8() as usize], file.status);
            assert_eq!(r.u32() as i32, file.additions);
            assert_eq!(r.u32() as i32, file.deletions);
            assert_eq!(r.u8() == 1, file.binary);
            assert_eq!(r.str(), diff_additions_label(file.additions).unwrap());
            assert_eq!(r.str(), diff_deletions_label(file.deletions).unwrap());
            assert_eq!(r.u32() as usize, file.hunks.len());
            for (index, hunk) in file.hunks.iter().enumerate() {
                assert_eq!(
                    [r.u32() as i32, r.u32() as i32, r.u32() as i32, r.u32() as i32],
                    [hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines]
                );
                assert_eq!(r.str(), hunk.header);
                let gap = match index {
                    0 => diff_unchanged_before(hunk.clone()).unwrap(),
                    _ => diff_unchanged_between(file.hunks[index - 1].clone(), hunk.clone()).unwrap(),
                };
                assert_eq!(r.u32() as i32, gap);
                let label = r.str();
                assert_eq!(label, if gap > 0 { diff_unchanged_label(gap).unwrap() } else { String::new() });
                assert_eq!(r.u32() as usize, hunk.lines.len());
                for line in &hunk.lines {
                    assert_eq!(kinds[r.u8() as usize], line.kind);
                    assert_eq!(r.i32(), line.old_no);
                    assert_eq!(r.i32(), line.new_no);
                    assert_eq!(r.str(), line.text);
                }
            }
        }
        assert_eq!(r.1, bytes.len(), "{input}: trailing bytes");
    }
}

// #EXP-2453: `ci_run_page` = the run page's single reads, bundled.
#[test]
fn ci_run_page_bundles_the_single_reads() {
    let job = |id: &str, status: &str, conclusion: Option<&str>| DcCiJob {
        id: id.into(),
        check: format!("check {id}"),
        position: 0,
        status: status.into(),
        conclusion: conclusion.map(Into::into),
        reason: None,
        runner_label: Some("mint".into()),
        started_at: Some("2026-11-13T10:00:00.000Z".into()),
        completed_at: (status == "completed").then(|| "2026-11-13T10:08:25.000Z".into()),
    };
    let jobs = vec![job("a", "completed", Some("success")), job("b", "completed", Some("failure")), job("c", "in_progress", None)];
    let run = DcCiRun {
        id: "r1".into(),
        number: 7,
        name: "ci".into(),
        state: "failure".into(),
        error: None,
        sha: "0123456789abcdef".into(),
        started_at: Some("2026-11-13T10:00:00.000Z".into()),
        completed_at: None,
        ref_name: Some("main".into()),
        provider: None,
        external_url: None,
        external_access: None,
        title: None,
        created_at: None,
    };
    let steps = vec![DcCiStep { name: "build".into(), status: "completed".into(), conclusion: Some("failure".into()), started_at: Some(0), completed_at: Some(5_000) }];
    let now = 1_794_564_600_000;
    let log = Some("##[error]boom\n".to_string());
    for selected in [None, Some("a".to_string()), Some("b".to_string()), Some("gone".to_string())] {
        let page = ci_run_page(run.clone(), jobs.clone(), None, Some("Ann".into()), now, selected.clone(), steps.clone(), log.clone()).unwrap();
        let shown = selected.clone().or(ci_run_default_job(jobs.clone(), None).unwrap());
        assert_eq!(page.selected, shown);
        assert_eq!(page.chips, ci_run_chips(run.clone(), jobs.clone(), None, Some("Ann".into()), now).unwrap());
        assert_eq!(page.actions, ci_run_actions(run.clone()).unwrap());
        assert_eq!(page.job_rows, ci_run_job_rows(jobs.clone(), now).unwrap());
        assert_eq!(page.jobs_caption, ci_run_jobs_caption(jobs.clone()).unwrap());
        let statuses: Vec<_> = jobs.iter().map(|j| ci_run_job_status(j.status.clone(), j.conclusion.clone()).unwrap()).collect();
        assert_eq!(page.job_statuses, statuses);
        let at = shown.as_deref().and_then(|id| jobs.iter().position(|j| j.id == id));
        assert_eq!(page.selected_summary, at.map(|i| ci_run_job_summary(jobs[i].clone(), now).unwrap()));
        assert_eq!(page.selected_steps, ci_run_steps(steps.clone(), now).unwrap());
        assert_eq!(page.log_view, ci_run_log_view(log.clone().unwrap()).unwrap());
        let failed = at.filter(|i| statuses[*i] == DcCiRunStatus::Failed);
        assert_eq!(
            page.failure_summary,
            ci_run_failure_summary(failed.map(|i| jobs[i].check.clone()), failed.and(log.clone())).unwrap(),
            "{selected:?}"
        );
    }
}

// #EXP-2453: `diff_file_tree_compact` = `diff_file_tree`, node for node.
#[test]
fn diff_file_tree_compact_matches_the_tree() {
    fn read(bytes: &[u8], at: &mut usize) -> Vec<DcDiffTreeNode> {
        let u32_ = |at: &mut usize| {
            *at += 4;
            u32::from_le_bytes(bytes[*at - 4..*at].try_into().unwrap())
        };
        let count = u32_(at);
        (0..count)
            .map(|_| {
                *at += 1;
                let kind = if bytes[*at - 1] == 0 { DcDiffTreeKind::Dir } else { DcDiffTreeKind::File };
                let text = |at: &mut usize| {
                    let n = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap()) as usize;
                    *at += 4 + n;
                    String::from_utf8(bytes[*at - n..*at].to_vec()).unwrap()
                };
                let path = text(at);
                let name = text(at);
                let additions = u32_(at) as i32;
                let deletions = u32_(at) as i32;
                let files = u32_(at) as i64;
                let index = u32_(at) as i32;
                let children = read(bytes, at);
                DcDiffTreeNode { kind, path, name, additions, deletions, files, index: (index >= 0).then_some(index as i64), children }
            })
            .collect()
    }
    let cases = fixture("diff/tree.json");
    for case in cases.as_array().unwrap() {
        let files: Vec<DcDiffFile> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| DcDiffFile {
                path: text(&f["path"]),
                previous_path: None,
                status: DcDiffStatus::Modified,
                additions: f["additions"].as_i64().unwrap_or(0) as i32,
                deletions: f["deletions"].as_i64().unwrap_or(0) as i32,
                binary: false,
                hunks: Vec::new(),
            })
            .collect();
        for query in ["", "MOD", "  a  "].map(String::from) {
        let mut input = (files.len() as u32).to_le_bytes().to_vec();
        for f in &files {
            input.extend_from_slice(&(f.path.len() as u32).to_le_bytes());
            input.extend_from_slice(f.path.as_bytes());
            input.extend_from_slice(&(f.additions as u32).to_le_bytes());
            input.extend_from_slice(&(f.deletions as u32).to_le_bytes());
        }
        let bytes = diff_file_tree_compact(input, query.clone()).unwrap();
        let mut at = 0;
        assert_eq!(read(&bytes, &mut at), diff_file_tree(files.clone(), query).unwrap(), "{}", case["name"]);
        assert_eq!(at, bytes.len());
        }
    }
    assert!(diff_file_tree_compact(vec![1, 0, 0, 0], String::new()).is_err());
}

/// #EXP-2665: the runs list, its pickers, the running-jobs badge, the
/// JobGraph and the LogView's sections replay THROUGH the exports.
#[test]
fn ci_runs_and_the_run_page_replay_through_the_exports() {
    use crate::DcOption;
    use domain::ci_page as d;
    let f = fixture("ci-page.json");
    let case_input = |case: &Value| -> d::CiPageInput {
        let mut world = f["scenario"].clone();
        if let Some(over) = case["input"].as_object() {
            for (key, value) in over {
                world[key] = value.clone();
            }
        }
        serde_json::from_value(world).unwrap()
    };
    let event = |value: &Value| -> Option<DcCiRunKind> {
        match value.as_str() {
            Some("pull_request") => Some(DcCiRunKind::PullRequest),
            Some("train") => Some(DcCiRunKind::Train),
            Some("release") => Some(DcCiRunKind::Release),
            Some("branch") => Some(DcCiRunKind::Branch),
            _ => None,
        }
    };
    let status = |value: &Value| match value.as_str() {
        Some("running") => DcCiRunsStatus::Running,
        Some("queued") => DcCiRunsStatus::Queued,
        Some("passed") => DcCiRunsStatus::Passed,
        Some("failed") => DcCiRunsStatus::Failed,
        Some("cancelled") => DcCiRunsStatus::Cancelled,
        _ => DcCiRunsStatus::All,
    };
    for case in f["runsCases"].as_array().unwrap() {
        let input = case_input(case);
        let filter = DcCiRunsFilter {
            status: status(&case["filter"]["status"]),
            repository_id: s(&case["filter"]["repositoryId"]),
            branch: s(&case["filter"]["branch"]),
            event: event(&case["filter"]["event"]),
        };
        let got = ci_page_runs(input.clone().into(), filter.clone()).unwrap();
        let ids: Vec<String> = got.iter().map(|row| row.row.id.clone()).collect();
        let want: Vec<String> = case["expected"].as_array().unwrap().iter().map(|row| text(&row["id"])).collect();
        assert_eq!(ids, want, "{}", case["name"]);
        for (row, expected) in got.iter().zip(case["expected"].as_array().unwrap()) {
            assert_eq!((row.detail.as_str(), row.phone_detail.as_str(), row.meta.as_str()), (
                expected["detail"].as_str().unwrap(),
                expected["phoneDetail"].as_str().unwrap(),
                expected["meta"].as_str().unwrap(),
            ));
        }
        let snapshot = ci_page_runs_snapshot(input.clone().into(), filter.clone(), None).unwrap();
        assert_eq!(snapshot.rows, got);
        let index = DcCiPageIndex::new();
        let query = DcCiRunsQuery { filter, repository_id: None, now: input.now.clone() };
        let patch = DcCiPagePatch {
            runs: Some(DcCiRunsPatch { order: None, removed: Vec::new(), rows: input.runs.iter().cloned().map(Into::into).collect(), at: (0..input.runs.len() as i64).collect() }),
            jobs: Some(DcCiJobsPatch { order: None, removed: Vec::new(), rows: input.jobs.iter().cloned().map(Into::into).collect(), at: (0..input.jobs.len() as i64).collect() }),
            repos: Some(DcCiReposPatch { order: None, removed: Vec::new(), rows: input.repos.iter().cloned().map(Into::into).collect(), at: (0..input.repos.len() as i64).collect() }),
            pull_requests: Some(DcCiPullRequestsPatch {
                order: None,
                removed: Vec::new(),
                rows: input.pull_requests.iter().cloned().map(Into::into).collect(),
                at: (0..input.pull_requests.len() as i64).collect(),
            }),
            trains: Some(DcCiTrainsPatch { order: None, removed: Vec::new(), rows: input.trains.iter().cloned().map(Into::into).collect(), at: (0..input.trains.len() as i64).collect() }),
            users: Some(DcCiUsersPatch { order: None, removed: Vec::new(), rows: input.users.iter().cloned().map(Into::into).collect(), at: (0..input.users.len() as i64).collect() }),
            ..Default::default()
        };
        assert_eq!(index.runs(query, patch).unwrap(), snapshot, "{}", case["name"]);
    }
    for case in f["branchCases"].as_array().unwrap() {
        let input: DcCiPageInput = case_input(case).into();
        let options = |items: Vec<DcOption>| -> Value { json!(items.iter().map(|o| json!({"label": o.label, "value": o.value})).collect::<Vec<_>>()) };
        assert_eq!(options(ci_page_runs_branch_options(input.clone(), s(&case["repositoryId"])).unwrap()), case["expected"], "{}", case["name"]);
        assert_eq!(options(ci_page_runs_repo_options(input).unwrap()), case["repoOptions"], "{}", case["name"]);
    }
    for case in f["runningJobsCases"].as_array().unwrap() {
        let runs: Vec<d::CiPageRun> = serde_json::from_value(case["input"]["runs"].clone()).unwrap();
        let jobs: Vec<d::CiPageJob> = serde_json::from_value(case["input"]["jobs"].clone()).unwrap();
        let badge = ci_page_running_jobs(runs.into_iter().map(Into::into).collect(), jobs.into_iter().map(Into::into).collect()).unwrap();
        assert_eq!(json!({"count": badge.count, "tone": badge.tone}), case["expected"], "{}", case["name"]);
    }
    let r = fixture("ci-run.json");
    for case in r["jobGraphCases"].as_array().unwrap() {
        let jobs: Vec<DcCiGraphJobInput> = case["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, job)| DcCiGraphJobInput { job: ci_job(job, index), key: s(&job["key"]), needs: strings(&job["needs"]) })
            .collect();
        let got = ci_run_job_graph(jobs, iso_ms(case["now"].as_str().unwrap())).unwrap();
        let got: Vec<Value> = got
            .iter()
            .map(|job| {
                let mut value = json!({"id": job.id, "name": job.name, "status": job.status, "needs": job.needs});
                if let Some(duration) = &job.duration {
                    value["duration"] = json!(duration);
                }
                value
            })
            .collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in r["logSectionsCases"].as_array().unwrap() {
        let steps = ci_run_steps_of(Some(case["steps"].to_string())).unwrap();
        let got = ci_run_log_sections(text(&case["log"]), steps, case["jobRunning"].as_bool().unwrap(), iso_ms(case["now"].as_str().unwrap())).unwrap();
        let got: Vec<Value> = got.iter().map(|section| json!({"status": section.status, "duration": section.duration})).collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        assert_eq!(ci_run_log_lines(text(&case["log"])).unwrap().len(), domain::ci_run::ci_log_lines(case["log"].as_str().unwrap()).len());
    }
}

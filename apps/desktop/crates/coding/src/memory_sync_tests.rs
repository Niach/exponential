use super::*;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/agent-memory.json")).unwrap()
}

fn cases(name: &str) -> Vec<Value> {
    fixture()[name].as_array().unwrap().clone()
}

fn memory(value: &Value) -> MemoryFile {
    serde_json::from_value(value.clone()).unwrap()
}

fn spell(text: &Value) -> String {
    match text {
        Value::String(text) => text.clone(),
        spelled => {
            let times = spelled["times"].as_u64().unwrap() as usize;
            format!("{}{}", spelled["prefix"].as_str().unwrap(), spelled["repeat"].as_str().unwrap().repeat(times))
        }
    }
}

fn parsed(result: Result<MemoryFile, Refusal>) -> Value {
    match result {
        Ok(memory) => serde_json::json!({ "ok": true, "memory": memory }),
        Err(reason) => serde_json::json!({ "ok": false, "reason": reason }),
    }
}

fn texts(value: &Value) -> BTreeMap<String, String> {
    value.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
}

#[test]
fn the_limits_are_the_fixtures() {
    let limits = &fixture()["limits"];
    assert_eq!(limits["namePattern"], "^[a-z0-9][a-z0-9-]*$");
    assert_eq!(limits["nameMax"], NAME_MAX);
    assert_eq!(limits["descriptionMax"], DESCRIPTION_MAX);
    assert_eq!(limits["bodyMaxBytes"], BODY_MAX_BYTES);
    assert_eq!(limits["indexMaxLines"], INDEX_MAX_LINES);
    assert_eq!(limits["upsertMaxWrites"], UPSERT_MAX_WRITES);
    let contract: Value =
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/contract.json")).unwrap();
    assert_eq!(contract["agentMemoryType"]["values"], serde_json::json!(TYPES));
}

#[test]
fn render_cases() {
    for case in cases("renderCases") {
        let m = memory(&case["memory"]);
        let text = render_file(&m);
        assert_eq!(text, case["expected"].as_str().unwrap(), "{}", case["name"]);
        assert_eq!(
            parsed(parse_file(&format!("{}.md", m.name), &text)),
            serde_json::json!({ "ok": true, "memory": case["roundTrip"] }),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn parse_cases() {
    for case in cases("parseCases") {
        let result = parse_file(case["file"].as_str().unwrap(), &spell(&case["text"]));
        assert_eq!(parsed(result), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn index_cases() {
    for case in cases("indexCases") {
        let memories: Vec<MemoryFile> = case["memories"].as_array().unwrap().iter().map(memory).collect();
        assert_eq!(render_index(&memories), case["expected"].as_str().unwrap(), "{}", case["name"]);
    }
}

#[test]
fn diff_cases() {
    for case in cases("diffCases") {
        let written = texts(&case["written"]).into_iter().map(|(f, t)| (f, digest(&t))).collect();
        let diff = diff_dir(&written, &texts(&case["dir"]));
        let expected = &case["expected"];
        assert_eq!(serde_json::to_value(&diff.writes).unwrap(), expected["writes"], "{}", case["name"]);
        assert_eq!(serde_json::json!(diff.archives), expected["archives"], "{}", case["name"]);
        let refused: Vec<Value> =
            diff.refused.iter().map(|(file, reason)| serde_json::json!({ "file": file, "reason": reason })).collect();
        assert_eq!(Value::Array(refused), expected["refused"], "{}", case["name"]);
    }
}

// ── the dir on disk ─────────────────────────────────────────────────────

fn temp_dir(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("exp-memory-sync-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root.join("memory")
}

fn m(name: &str, body: &str) -> MemoryFile {
    MemoryFile { name: name.into(), description: format!("About {name}"), kind: "project".into(), body: body.into() }
}

fn manifest_of(dir: &Path) -> Manifest {
    load_manifest(dir).unwrap()
}

#[test]
fn a_launch_writes_the_files_and_renders_the_index_from_them() {
    let dir = temp_dir("launch");
    let index = write_launch(&dir, &[m("ci", "CI rules"), m("stack", "Node 24")]).unwrap();
    assert_eq!(index, "- [ci](ci.md) — About ci\n- [stack](stack.md) — About stack\n");
    assert_eq!(fs::read_to_string(dir.join(INDEX_FILE)).unwrap(), index);
    assert_eq!(fs::read_to_string(dir.join("ci.md")).unwrap(), render_file(&m("ci", "CI rules")));
    assert_eq!(manifest_of(&dir).written.keys().cloned().collect::<Vec<_>>(), ["ci.md", "stack.md"]);
}

#[test]
fn a_launch_keeps_local_edits_pending_deletions_and_files_it_never_wrote() {
    let dir = temp_dir("keep");
    write_launch(&dir, &[m("edited", "v1"), m("deleted", "v1"), m("dropped", "v1")]).unwrap();
    fs::write(dir.join("edited.md"), render_file(&m("edited", "local edit"))).unwrap();
    fs::remove_file(dir.join("deleted.md")).unwrap();
    fs::write(dir.join("mine.md"), render_file(&m("mine", "device only"))).unwrap();
    let index = write_launch(&dir, &[m("edited", "v2"), m("deleted", "v2"), m("mine", "server copy")]).unwrap();
    assert_eq!(fs::read_to_string(dir.join("edited.md")).unwrap(), render_file(&m("edited", "local edit")));
    assert!(!dir.join("deleted.md").exists(), "a pending deletion stays deleted");
    assert!(!dir.join("dropped.md").exists(), "a file it wrote that no longer comes is removed");
    assert_eq!(fs::read_to_string(dir.join("mine.md")).unwrap(), render_file(&m("mine", "device only")));
    let manifest = manifest_of(&dir);
    assert_eq!(manifest.written.keys().cloned().collect::<Vec<_>>(), ["deleted.md", "edited.md"]);
    assert_eq!(index, "- [edited](edited.md) — About edited\n- [mine](mine.md) — About mine\n");
}

#[test]
fn a_dir_it_never_took_over_is_not_synced_and_old_files_wait_for_the_import() {
    let dir = temp_dir("takeover");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("old.md"), render_file(&m("old", "before"))).unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    fs::File::options().write(true).open(dir.join("old.md")).unwrap().set_modified(old).unwrap();
    let manifest = Manifest { since: now_secs(), ..Manifest::default() };
    save_manifest(&dir, &manifest).unwrap();
    fs::write(dir.join("new.md"), render_file(&m("new", "during the run"))).unwrap();
    let held: BTreeMap<String, String> = candidates(&dir, &manifest).into_iter().map(|(f, e)| (f, e.text)).collect();
    assert_eq!(held.keys().cloned().collect::<Vec<_>>(), ["new.md"]);
    assert_eq!(diff_dir(&manifest.written, &held).writes, vec![m("new", "during the run")]);
}

#[test]
fn a_sync_sends_the_changes_and_records_what_the_server_took() {
    let dir = temp_dir("sync");
    write_launch(&dir, &[m("ci", "v1"), m("gone", "v1"), m("same", "v1")]).unwrap();
    fs::write(dir.join("ci.md"), render_file(&m("ci", "v2"))).unwrap();
    fs::remove_file(dir.join("gone.md")).unwrap();
    let mine = MemoryFile { kind: "user".into(), ..m("about-me", "the host's own") };
    fs::write(dir.join("about-me.md"), render_file(&mine)).unwrap();
    let (base, requests) = crate::test_support::canned_server_recording(vec![
        (200, r#"{"result":{"data":{"results":[{"name":"about-me","outcome":"refused"},{"name":"ci","outcome":"updated"}]}}}"#.into()),
        (200, r#"{"result":{"data":{"results":[{"name":"gone","outcome":"archived"}]}}}"#.into()),
    ]);
    let trpc = api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("tok".into())));
    assert_eq!(sync_dir(&trpc, "s-1", &dir).unwrap(), 3);
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].contains(r#""name":"about-me""#) && requests[0].contains(r#""body":"v2""#), "{}", requests[0]);
    assert!(requests[1].contains(r#""archives":[{"name":"gone""#), "{}", requests[1]);
    let written = manifest_of(&dir).written;
    assert_eq!(written.keys().cloned().collect::<Vec<_>>(), ["ci.md", "same.md"], "refused and archived are not synced files");
    assert_eq!(written["ci.md"], digest(&render_file(&m("ci", "v2"))));
    assert!(manifest_of(&dir).refused.contains_key("about-me.md"));
    // Nothing changed since (the refused file included): no call at all.
    assert_eq!(sync_dir(&trpc, "s-1", &dir).unwrap(), 0);
}

#[test]
fn the_first_sync_imports_the_existing_store_once_and_the_teams_copy_wins() {
    let dir = temp_dir("import");
    fs::create_dir_all(&dir).unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    let age = |file: &str| fs::File::options().write(true).open(dir.join(file)).unwrap().set_modified(old).unwrap();
    // Claude's own format, extra keys and all.
    fs::write(dir.join("stack.md"), "---\nname: stack\ndescription: Device notes\nmetadata:\n  node_type: memory\n  type: reference\n---\n\nDevice copy\n").unwrap();
    fs::write(dir.join("fresh.md"), render_file(&m("fresh", "only here"))).unwrap();
    fs::write(dir.join("loose.md"), "no frontmatter\n").unwrap();
    fs::write(dir.join(INDEX_FILE), "- [stack](stack.md) — Device notes\n").unwrap();
    for file in ["stack.md", "fresh.md", "loose.md"] {
        age(file);
    }
    // The launch brings the team's `stack`: the device's differs, so it stays.
    write_launch(&dir, &[m("stack", "Team copy")]).unwrap();
    assert!(fs::read_to_string(dir.join("stack.md")).unwrap().contains("Device copy"));
    let (base, requests) = crate::test_support::canned_server_recording(vec![(
        200,
        r#"{"result":{"data":{"results":[{"name":"fresh","outcome":"created"},{"name":"stack","outcome":"skipped"}]}}}"#.into(),
    )]);
    let trpc = api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("tok".into())));
    assert_eq!(sync_dir(&trpc, "s-1", &dir).unwrap(), 2);
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "one import call, no sync call");
    assert!(requests[0].contains(r#""mode":"import""#), "{}", requests[0]);
    assert!(requests[0].contains(r#""body":"Device copy""#) && requests[0].contains(r#""type":"reference""#), "{}", requests[0]);
    assert!(!requests[0].contains("loose"), "not a memory, not imported");
    let manifest = manifest_of(&dir);
    assert!(manifest.imported);
    assert_eq!(manifest.written.keys().cloned().collect::<Vec<_>>(), ["fresh.md", "stack.md"]);
    // Once: the next sync sends nothing.
    assert_eq!(sync_dir(&trpc, "s-1", &dir).unwrap(), 0);
    // The next launch puts the team's copy in place of the skipped file.
    write_launch(&dir, &[m("stack", "Team copy"), m("fresh", "only here")]).unwrap();
    assert_eq!(fs::read_to_string(dir.join("stack.md")).unwrap(), render_file(&m("stack", "Team copy")));
    assert!(dir.join("loose.md").exists(), "a file that is not a memory is never touched");
}

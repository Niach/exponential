use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("runner-core-{tag}-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn unique() -> u64 {
    use std::sync::atomic::AtomicU64;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::SeqCst)
}

fn entry(id: &str) -> Entry {
    Entry {
        id: id.to_string(),
        kind: "exponential".to_string(),
        config: serde_json::json!({ "accountId": format!("host--{id}") }),
        agents: AgentPolicy::default(),
        added_at: None,
        root: false,
        adopted: false,
    }
}

fn scope(id: &str, primary: bool) -> Scope {
    Scope {
        id: id.to_string(),
        kind: "exponential".to_string(),
        primary,
        agents: AgentPolicy::default(),
        dir: PathBuf::from("/x"),
        machine_dir: PathBuf::from("/"),
    }
}

#[test]
fn ids_are_path_segments_and_key_prefixes() {
    for good in ["work", "a", "exp-2", "0x"] {
        assert!(valid_id(good), "{good}");
    }
    for bad in ["", "-a", "A", "a_b", "a:b", "a~b", "a/b", &"x".repeat(33)] {
        assert!(!valid_id(bad), "{bad}");
    }
}

#[test]
fn free_id_slugs_and_dedupes() {
    assert_eq!(free_id("Danny@Work.at", &[]), "danny-work-at");
    assert_eq!(free_id("work", &["work"]), "work-2");
    assert_eq!(free_id("work", &["work", "work-2"]), "work-3");
    assert_eq!(free_id("!!!", &[]), "backend");
    assert!(valid_id(&free_id(&"long-name-".repeat(10), &[])));
}

#[test]
fn registry_round_trips_and_keeps_the_primary_first() {
    let dir = TempDir::new("registry");
    assert_eq!(Registry::load(&dir.0).unwrap(), None);
    let mut registry = Registry::default();
    registry.add(Entry { root: true, ..entry("home") }).unwrap();
    registry.add(entry("work")).unwrap();
    assert!(registry.add(Entry { root: true, ..entry("other") }).is_err());
    assert!(registry.add(entry("work")).is_err());
    assert!(registry.add(entry("Bad")).is_err());
    registry.save(&dir.0).unwrap();
    let loaded = Registry::load(&dir.0).unwrap().unwrap();
    assert_eq!(loaded, registry);
    assert!(loaded.is_primary("home"));
    assert!(!loaded.is_primary("work"));
    // An open policy and no stamp stay out of the file.
    let text = std::fs::read_to_string(registry_path(&dir.0)).unwrap();
    assert!(!text.contains("agents"), "{text}");
    assert_eq!(Registry::data_dir_of(loaded.get("home").unwrap(), &dir.0), dir.0);
    assert_eq!(Registry::data_dir_of(loaded.get("work").unwrap(), &dir.0), dir.0.join("backends").join("work"));
    // The root never moves: without it no backend is primary.
    let mut registry = loaded;
    assert_eq!(registry.remove("home").map(|entry| entry.id), Some("home".to_string()));
    assert!(!registry.is_primary("work"));
    assert_eq!(registry.primary(), None);
}

#[test]
fn a_misread_registry_is_an_error_not_an_empty_set() {
    let dir = TempDir::new("misread");
    std::fs::write(registry_path(&dir.0), "{not json").unwrap();
    assert!(Registry::load(&dir.0).is_err());
}

#[test]
fn agent_policy_restricts_only_the_named_clis() {
    let mut policy = AgentPolicy::default();
    assert!(policy.allows("claude", "anything", None));
    policy.parse_spec("claude=work, me@x.at").unwrap();
    policy.parse_spec("claude=work").unwrap();
    assert_eq!(policy.restricted("claude"), Some(&["work".to_string(), "me@x.at".to_string()][..]));
    assert!(policy.allows("claude", "work", None));
    assert!(policy.allows("claude", "p2", Some("ME@x.at")));
    assert!(!policy.allows("claude", "private", Some("me@home.at")));
    assert!(policy.allows("codex", "private", None));
    assert_eq!(policy.summary(), "claude=work,me@x.at");
    assert!(policy.parse_spec("claude").is_err());
    let mut none = AgentPolicy::default();
    none.parse_spec("codex=").unwrap();
    assert!(!none.allows("codex", "any", None));
    assert_eq!(none.summary(), "codex=none");
}

#[test]
fn session_keys_namespace_every_backend_but_the_primary() {
    let id = "0b8e7c1a-0000-4000-8000-000000000001";
    assert_eq!(local_key_in(None, id), id);
    assert_eq!(local_key_in(Some(&scope("home", true)), id), id);
    let work = scope("work", false);
    assert_eq!(local_key_in(Some(&work), id), format!("work:{id}"));
    assert_eq!(split_scoped(&format!("work:{id}")), (Some("work"), id));
    assert_eq!(split_scoped(&format!("work~{id}")), (Some("work"), id));
    // Old (bare) ids read as the primary's.
    assert_eq!(split_scoped(id), (None, id));
    assert_eq!(file_key("work:abc"), "work~abc");
    assert_eq!(read_file_keys_in(None, id), vec![id.to_string()]);
    assert_eq!(read_file_keys_in(Some(&scope("home", true)), id), vec![id.to_string(), format!("home~{id}")]);
    assert_eq!(read_file_keys_in(Some(&work), id), vec![format!("work~{id}"), id.to_string()]);
    assert_eq!(file_key(id), id);
}

#[test]
fn seeding_copies_once_and_keeps_the_machines_file() {
    let dir = TempDir::new("adopt");
    let backend = backend_dir(&dir.0, "home");
    std::fs::write(dir.0.join("cli-device-id"), "dev-1").unwrap();
    assert_eq!(seed_files(&dir.0, &backend, &["cli-device-id", "missing"]), vec!["cli-device-id"]);
    assert_eq!(std::fs::read_to_string(backend.join("cli-device-id")).unwrap(), "dev-1");
    assert!(dir.0.join("cli-device-id").exists());
    // The backend's own copy wins from here on.
    std::fs::write(backend.join("cli-device-id"), "dev-2").unwrap();
    assert!(seed_files(&dir.0, &backend, &["cli-device-id"]).is_empty());
    assert_eq!(std::fs::read_to_string(backend.join("cli-device-id")).unwrap(), "dev-2");
}

#[test]
fn a_worker_stops_on_request_and_scopes_its_backend() {
    let worker = Worker::new(entry("work"), WorkerMode::Managed, PathBuf::from("/data"), None);
    assert_eq!(worker.dir, PathBuf::from("/data/backends/work"));
    assert_eq!(worker.pidfile(), PathBuf::from("/data/backends/work/worker.pid"));
    assert!(!worker.stop_requested());
    worker.clone().request_stop();
    assert!(worker.stop_requested());
    let scope = worker.scope();
    assert_eq!((scope.id.as_str(), scope.primary), ("work", false));
    assert_eq!(scope.machine_dir, PathBuf::from("/data"));
    // The root backend's data stays at the top; managed, its pid is its own.
    let root = Worker::new(Entry { root: true, ..entry("home") }, WorkerMode::Managed, PathBuf::from("/data"), None);
    assert_eq!(root.dir, PathBuf::from("/data"));
    assert_eq!(root.pidfile(), PathBuf::from("/data/backends/home/worker.pid"));
    assert!(root.scope().primary);
    let sole = Worker::new(Entry { root: true, ..entry("home") }, WorkerMode::Sole, PathBuf::from("/data"), None);
    assert_eq!(sole.pidfile(), PathBuf::from("/data/cli-daemon.pid"));
}

/// An implicit kind for [`an_implicit_kinds_id_is_reserved`].
struct Always;

impl Kind for Always {
    fn name(&self) -> &'static str {
        "local"
    }
    fn usage(&self) -> &'static str {
        ""
    }
    fn configure(&self, _: &Path, _: &[String]) -> Result<serde_json::Value, String> {
        Err(String::new())
    }
    fn suggest_id(&self, _: &serde_json::Value) -> String {
        "local".to_string()
    }
    fn implicit(&self) -> bool {
        true
    }
    fn describe(&self, _: &Entry) -> String {
        String::new()
    }
    fn run(&self, _: Worker) -> Result<u8, String> {
        Ok(EXIT_OK)
    }
}

/// #AOS-1: an entry of another kind under an implicit kind's id never
/// hides that kind.
#[test]
fn an_implicit_kinds_id_is_reserved() {
    let kinds = Kinds::new(vec![Arc::new(Always)]);
    let mut registry = Registry::default();
    registry.add(entry("local")).unwrap();
    registry.add(entry("home")).unwrap();
    let hosted = kinds.hosted(&registry);
    assert_eq!(hosted.ids(), vec!["home", "local"]);
    assert_eq!(hosted.get("local").map(|e| e.kind.as_str()), Some("local"));
}

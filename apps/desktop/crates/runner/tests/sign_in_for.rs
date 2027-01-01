//! Signing Claude or Codex in for somebody connected to this machine itself
//! ([`runner::agent_login_host::sign_in_for`]), with played agents. Its own
//! `main`, for the spawn policy's sake: on macOS a sign-in starts only from a
//! binary that answers for it (`coding/tests/disclaim_hosts.rs`).

#[cfg(unix)]
fn main() {
    coding::run_env::install();
    let checks: [(&str, fn()); 3] = [
        ("a_login_is_stored_only_while_they_may", checks::a_login_is_stored_only_while_they_may),
        ("a_stopped_sign_in_and_a_refused_code_store_nothing", checks::a_stopped_sign_in_and_a_refused_code_store_nothing),
        ("two_sign_ins_at_once_store_one_account_once", checks::two_sign_ins_at_once_store_one_account_once),
    ];
    let args: Vec<String> = std::env::args().skip(1).collect();
    let given = |name: &str| args.iter().any(|arg| arg == name);
    // As cargo-nextest asks: which tests there are, then each by its name.
    if given("--list") {
        if !given("--ignored") {
            checks.iter().for_each(|(name, _)| println!("{name}: test"));
        }
        return;
    }
    let all = !checks.iter().any(|(name, _)| given(name));
    for (name, check) in checks {
        if all || given(name) {
            check();
            println!("test {name} ... ok");
        }
    }
}

#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
mod checks {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use coding::agent_login::LoginProgress;
    use coding::{CodingAgent, Settings};
    use runner::agent_login_host::{sign_in_for, Asker, End};

    /// Somebody at this machine itself, played.
    struct Here {
        pages: flume::Sender<(Option<String>, Option<String>)>,
        may: AtomicBool,
    }

    impl Asker for Here {
        fn page(&self, progress: &LoginProgress) {
            self.pages.send((progress.url.clone(), progress.code.clone())).unwrap();
        }
        fn code(&self, _id: &str, _ok: bool, _message: &str) {}
        fn may(&self) -> bool {
            self.may.load(Ordering::SeqCst)
        }
        fn ends_on_refusal(&self) -> bool {
            true
        }
        fn keeps_time(&self) -> bool {
            true
        }
    }

    /// A machine whose Claude and Codex are `script`.
    fn machine(name: &str, script: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-sign-in-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("agent");
        std::fs::write(&program, format!("#!/bin/sh\n{script}")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = program.to_string_lossy().into_owned();
        let settings = Settings { claude_path: path.clone(), codex_path: path, ..Settings::default() };
        settings.save(&Settings::default_path(&dir)).unwrap();
        dir
    }

    /// Codex's: its code is typed on the page; `go` in the data dir = done there.
    const CODEX: &str = r#"
echo "  Open this URL in your browser:"
echo "  https://auth.openai.com/codex/device"
echo "  and enter the code: WDJB-MJHT"
here=$(dirname "$0")
while [ ! -f "$here/go" ]; do sleep 0.05; done
echo '{"tokens":{"id_token":"e30.eyJlbWFpbCI6InBlcnNvbkBleGFtcGxlLmNvbSJ9.x"}}' > "$CODEX_HOME/auth.json"
"#;

    fn logins(dir: &std::path::Path, agent: CodingAgent) -> usize {
        coding::agent_profiles::list(dir, agent).len()
    }

    /// Nothing of a sign-in stays behind.
    fn left_over(dir: &std::path::Path) -> bool {
        let agents = std::fs::read_dir(dir.join("agents")).into_iter().flatten().flatten();
        agents.flat_map(|agent| std::fs::read_dir(agent.path()).into_iter().flatten().flatten()).any(|entry| entry.file_name().to_string_lossy().starts_with(".login-"))
    }

    pub fn a_login_is_stored_only_while_they_may() {
        for may in [true, false] {
            let dir = machine(&format!("codex-{may}"), CODEX);
            let (pages, page) = flume::unbounded();
            let asker = Arc::new(Here { pages, may: AtomicBool::new(true) });
            let (_codes, code_rx) = flume::unbounded();
            let (asks, at) = (asker.clone(), dir.clone());
            let run = std::thread::spawn(move || sign_in_for(&*asks, &at, CodingAgent::Codex, None, &code_rx, Arc::default()));
            let (url, code) = page.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_eq!(url.as_deref(), Some("https://auth.openai.com/codex/device"));
            assert_eq!(code.as_deref(), Some("WDJB-MJHT"));
            asker.may.store(may, Ordering::SeqCst);
            std::fs::write(dir.join("go"), "").unwrap();
            assert_eq!(run.join().unwrap(), if may { Ok(()) } else { Err(End::Cancelled) });
            assert_eq!(logins(&dir, CodingAgent::Codex), usize::from(may));
            assert!(!left_over(&dir));
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    pub fn a_stopped_sign_in_and_a_refused_code_store_nothing() {
        let dir = machine("stopped", CODEX);
        let (pages, page) = flume::unbounded();
        let (_codes, code_rx) = flume::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, at) = (stop.clone(), dir.clone());
        let run = std::thread::spawn(move || {
            let asker = Here { pages, may: AtomicBool::new(true) };
            sign_in_for(&asker, &at, CodingAgent::Codex, None, &code_rx, stopped)
        });
        page.recv_timeout(Duration::from_secs(20)).unwrap();
        stop.store(true, Ordering::SeqCst);
        assert_eq!(run.join().unwrap(), Err(End::Cancelled));
        assert!(logins(&dir, CodingAgent::Codex) == 0 && !left_over(&dir));
        std::fs::remove_dir_all(dir).unwrap();

        // Claude's leaves with an error, or stays on one.
        let said = "  OAuth error: Request failed with status code 400\n\n  Press Enter to retry.\n";
        for after in ["exit 1", &format!("printf '{said}'; sleep 60")] {
            let script = format!("echo 'https://claude.ai/oauth/authorize?code=true&state=xyz'\nread code\n[ \"$code\" = abc#xyz ] || sleep 60\n{after}\n");
            let dir = machine("refused", &script);
            let (pages, page) = flume::unbounded();
            let (codes, code_rx) = flume::unbounded();
            let at = dir.clone();
            let run = std::thread::spawn(move || {
                let asker = Here { pages, may: AtomicBool::new(true) };
                sign_in_for(&asker, &at, CodingAgent::Claude, None, &code_rx, Arc::default())
            });
            let (url, code) = page.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(url.unwrap().starts_with("https://claude.ai/") && code.is_none());
            codes.send("abc#xyz".to_string()).unwrap();
            assert_eq!(run.join().unwrap(), Err(End::Refused), "{after}");
            assert!(logins(&dir, CodingAgent::Claude) == 0 && !left_over(&dir));
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    /// Both ways at once: two sign-ins of one account end up as one login.
    pub fn two_sign_ins_at_once_store_one_account_once() {
        let dir = machine("twice", CODEX);
        let runs: Vec<_> = (0..2)
            .map(|_| {
                let (pages, page) = flume::unbounded();
                let at = dir.clone();
                let run = std::thread::spawn(move || {
                    let asker = Here { pages, may: AtomicBool::new(true) };
                    let (_codes, code_rx) = flume::unbounded();
                    sign_in_for(&asker, &at, CodingAgent::Codex, None, &code_rx, Arc::default())
                });
                (run, page)
            })
            .collect();
        for (_, page) in &runs {
            page.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        std::fs::write(dir.join("go"), "").unwrap();
        for (run, _page) in runs {
            assert_eq!(run.join().unwrap(), Ok(()));
        }
        assert!(logins(&dir, CodingAgent::Codex) == 1 && !left_over(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

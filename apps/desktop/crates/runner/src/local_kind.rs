//! #AOS-1: the `local` backend kind ([`runner_core::backends::Kind`]): this
//! computer's own agents with no login and no registry entry. Every machine
//! hosts it ([`Kind::implicit`]), beside an Exponential account or an ARC or
//! alone, so the daemon works fully without an Exponential account.
//!
//! What its worker does, all on the MACHINE's data dir:
//! - mints the machine's device id and key before anything else
//!   (`cli-device-id`, `cli-device-key`, #EXP-2809): an Exponential account
//!   connected later is the root backend on the same dir, so it registers
//!   the same computer;
//! - links the agent CLIs' own logins on this computer in place
//!   (`AccountStore::link_found`, never a copy, #EXP-1532) and
//!   keeps their usage read (the same pass and cache as the Exponential
//!   worker's, whose cross-process floor keeps the two from double-reading);
//! - runs the Local desktops' sessions (`elocal::runs::LocalRuns`) on the
//!   machine's account store, so a session queued from the desktop, eDE or
//!   `exponential local` runs with no app open (the app that holds a
//!   desktop's `runs.lock` runs it instead; either takes over from the other).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use elocal::runs::{HostTools, LocalRuns, Runner};
use eagent::accounts::AccountStore;
use runner_core::backends::{Entry, Kind, Kinds, Worker, WorkerMode, EXIT_OK, EXIT_RESTART};

/// The kind's name (and its implicit entry's id).
pub const KIND: &str = "local";
/// How often the logins are looked for again and the desktops re-read.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How often the logins' usage is read (the pass keeps its own schedule).
const USAGE_EVERY: Duration = Duration::from_secs(5 * 60);

/// The runners a desktop's sessions get (the person's CLIs on the account
/// store; tests hand in doubles).
pub type Runners = Arc<dyn Fn(&AccountStore) -> Vec<Arc<dyn Runner>> + Send + Sync>;

/// What the host does to the person's CLIs besides running them: links
/// their own logins into the store, and reads the logins' usage (the doctor
/// and the usage pass spawn the CLIs). Tests hand in their own, so nothing
/// reaches this computer's real `~/.claude` or `~/.codex`.
#[derive(Clone)]
pub struct Chores {
    pub link: Arc<dyn Fn(&AccountStore) + Send + Sync>,
    /// The usage pass; the device doctor it read (the Computer use page's
    /// displays and agent space).
    pub usage: Arc<dyn Fn(&Path) -> Option<coding::device_doctor::DeviceDoctor> + Send + Sync>,
}

impl Default for Chores {
    fn default() -> Self {
        Self { link: Arc::new(elocal::runs::link_cli_logins), usage: Arc::new(read_usage) }
    }
}

/// The logins' usage, the same pass and cache as the Exponential worker's.
fn read_usage(machine_dir: &Path) -> Option<coding::device_doctor::DeviceDoctor> {
    let settings = coding::Settings::load(&coding::Settings::default_path(machine_dir));
    let report = coding::doctor::run_doctor(&settings, machine_dir);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |at| at.as_secs());
    coding::agent_usage::collect_if_due(machine_dir, &settings, &report, now);
    Some(coding::device_doctor::current(&settings, machine_dir, &report))
}

/// The host's own tools for the desktops' agents, asked for as a desktop
/// starts (`None` = none on this computer).
pub type Tools = Arc<dyn Fn() -> Option<HostTools> + Send + Sync>;

#[derive(Clone)]
pub struct LocalKind {
    runners: Runners,
    chores: Chores,
    tools: Tools,
}

impl Default for LocalKind {
    fn default() -> Self {
        Self::with_runners(Arc::new(elocal::runs::installed_runners))
    }
}

impl LocalKind {
    pub fn with_runners(runners: Runners) -> Self {
        Self { runners, chores: Chores::default(), tools: Arc::new(|| None) }
    }

    pub fn with_tools(self, tools: Tools) -> Self {
        Self { tools, ..self }
    }
}

impl Kind for LocalKind {
    fn name(&self) -> &'static str {
        KIND
    }

    fn usage(&self) -> &'static str {
        "(always hosted: this computer's own agents, no sign-in)"
    }

    fn configure(&self, _data_dir: &Path, _args: &[String]) -> Result<serde_json::Value, String> {
        Err("the local backend is always there: nothing to add".to_string())
    }

    fn suggest_id(&self, _config: &serde_json::Value) -> String {
        KIND.to_string()
    }

    fn implicit(&self) -> bool {
        true
    }

    fn describe(&self, _entry: &Entry) -> String {
        "this computer's own agents".to_string()
    }

    fn run(&self, worker: Worker) -> Result<u8, String> {
        let pidfile = worker.pidfile();
        if let Some(pid) = runner_core::host::live_pid(&pidfile).filter(|pid| *pid != std::process::id()) {
            return Err(format!("A daemon is already running (pid {pid})."));
        }
        if let Some(parent) = pidfile.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        std::fs::write(&pidfile, std::process::id().to_string()).map_err(|err| format!("write the pidfile: {err}"))?;
        crate::daemon::install_signal_handler();
        let mut host = LocalHost::start(&worker.data_dir, Arc::clone(&self.runners), self.chores.clone(), Arc::clone(&self.tools), &worker.kinds);
        let mut layout = crate::machine::LayoutWatch::new(worker.data_dir.clone(), worker.kinds.clone(), &worker);
        let mut working = crate::background::Working::new(&worker.data_dir, &worker.entry.id);
        let binary = crate::self_update::BinaryStamp::now();
        let mut updating: Option<std::thread::JoinHandle<()>> = None;
        let mut last_binary = Instant::now();
        let mut restart = false;
        log::info!("local backend: hosting this computer's agents ({:?})", worker.mode);
        while !crate::daemon::shutdown_requested() && !worker.stop_requested() {
            std::thread::sleep(Duration::from_secs(1));
            if layout.changed() {
                log::info!("the machine's backends changed: restarting the daemon");
                restart = true;
                break;
            }
            host.tick();
            let turns = host.runs().values().filter(|runs| runs.any_turn()).count();
            working.set(turns);
            if last_binary.elapsed() >= Duration::from_secs(10) {
                last_binary = Instant::now();
                // The sole backend owns the machine: it keeps the runner up to
                // date, as the supervisor does for several.
                let sole = worker.mode == WorkerMode::Sole;
                if sole && updating.as_ref().is_none_or(|check| check.is_finished())
                    && crate::self_update::auto_check_due(&worker.data_dir, crate::self_update::DAEMON_CHECK_INTERVAL_SECS)
                {
                    let (machine_dir, started) = (worker.data_dir.clone(), binary.clone());
                    updating = Some(std::thread::spawn(move || match crate::self_update::check_and_install_shared(&machine_dir, &started) {
                        Ok(outcome) => log::info!("update check: {outcome:?}"),
                        Err(err) => log::warn!("update failed: {err:#}"),
                    }));
                }
                // The supervisor's own restart keeps its workers: this one
                // follows once nobody is at work here.
                if binary.replaced() && (sole || turns == 0) {
                    log::info!("a new build is installed: restarting the daemon");
                    restart = true;
                    break;
                }
            }
        }
        host.stop();
        let _ = std::fs::remove_file(&pidfile);
        Ok(match (restart, worker.mode) {
            (false, _) => EXIT_OK,
            (true, WorkerMode::Managed) => EXIT_RESTART,
            (true, WorkerMode::Sole) => {
                crate::self_update::exec_self();
                EXIT_OK
            }
        })
    }
}

/// The local backend's work on one machine data dir (its worker loop's
/// state; [`LocalHost::tick`] once a second).
pub struct LocalHost {
    machine_dir: PathBuf,
    store: AccountStore,
    runners: Runners,
    chores: Chores,
    tools: Tools,
    runs: HashMap<String, Arc<LocalRuns>>,
    last_look: Option<Instant>,
    last_usage: Option<Instant>,
    /// #AOS-1: the Settings pages this daemon serves (`crate::pages`).
    #[cfg(unix)]
    pages: Option<Arc<crate::pages::Pages>>,
    last_pages: Option<Instant>,
}

/// How often the shown pages are built again (their files may have moved).
const PAGES_EVERY: Duration = Duration::from_secs(3);

impl LocalHost {
    /// The machine's identity minted, the CLIs' logins linked, the
    /// desktops' runners started.
    pub fn start(machine_dir: &Path, runners: Runners, chores: Chores, tools: Tools, kinds: &Kinds) -> Self {
        let _ = api::device_identity::cli_device_id(machine_dir);
        if api::device_identity::cli_device_key(machine_dir).is_none() {
            log::warn!("local backend: this machine has no readable machine key");
        }
        #[cfg(not(unix))]
        let _ = kinds;
        coding::agent_profiles::migrate_claude_store(machine_dir);
        let mut host = Self {
            machine_dir: machine_dir.to_path_buf(),
            store: coding::agent_profiles::store(machine_dir),
            runners,
            chores,
            tools,
            runs: HashMap::new(),
            last_look: None,
            last_usage: None,
            #[cfg(unix)]
            pages: {
                let pages = crate::pages::Pages::new(machine_dir, kinds.clone());
                match pages.serve() {
                    Ok(()) => Some(pages),
                    Err(err) => {
                        log::warn!("local backend: the pages socket: {err}");
                        None
                    }
                }
            },
            last_pages: None,
        };
        host.tick();
        host
    }

    pub fn tick(&mut self) {
        if self.last_look.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
            self.last_look = Some(Instant::now());
            (self.chores.link)(&coding::agent_profiles::store(&self.machine_dir));
            self.start_desktops();
        }
        #[cfg(unix)]
        if self.last_pages.is_none_or(|at| at.elapsed() >= PAGES_EVERY) {
            self.last_pages = Some(Instant::now());
            if let Some(pages) = &self.pages {
                pages.refresh();
            }
        }
        if self.last_usage.is_none_or(|at| at.elapsed() >= USAGE_EVERY) {
            self.last_usage = Some(Instant::now());
            let (machine_dir, usage) = (self.machine_dir.clone(), Arc::clone(&self.chores.usage));
            #[cfg(unix)]
            let shared = self.pages.as_ref().map(|pages| Arc::clone(&pages.shared));
            // Off the loop: the doctor and the usage reads spawn the CLIs.
            let _ = std::thread::Builder::new().name("local-usage".into()).spawn(move || {
                let _doctor = usage(&machine_dir);
                // The Computer use page's displays and agent space.
                #[cfg(unix)]
                if let (Some(shared), Some(doctor)) = (shared, _doctor) {
                    if let Ok(mut slot) = shared.doctor.lock() {
                        *slot = Some(doctor);
                    }
                }
            });
        }
    }

    /// The Local desktops of this machine that have no runner here yet get
    /// one (none while no CLI can run: tried again on the next look). A
    /// machine that never made a desktop gets none made here.
    fn start_desktops(&mut self) {
        let root = self.machine_dir.join("desktops");
        if !root.join("desktops.json").is_file() {
            return;
        }
        let desktops = match elocal::Desktops::open(&root) {
            Ok(desktops) => desktops,
            Err(err) => {
                log::warn!("local backend: the desktops index: {err}");
                return;
            }
        };
        let active: Vec<String> = desktops.active().iter().map(|entry| entry.id.clone()).collect();
        self.runs.retain(|id, runs| {
            let keep = active.contains(id);
            if !keep {
                runs.stop_all();
            }
            keep
        });
        for id in active {
            if self.runs.contains_key(&id) {
                continue;
            }
            let runners = (self.runners)(&self.store);
            if runners.is_empty() {
                return;
            }
            let desktop = match desktops.open_desktop(&id) {
                Ok(desktop) => Arc::new(desktop),
                Err(err) => {
                    log::warn!("local backend: desktop {id}: {err}");
                    continue;
                }
            };
            let cwd = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            match LocalRuns::start_with_runners(desktop, runners, cwd, (self.tools)()) {
                Ok(runs) => {
                    log::info!("local backend: desktop {id} runs here{}", if runs.is_runner() { "" } else { " (standing by)" });
                    self.runs.insert(id, runs);
                }
                Err(err) => log::warn!("local backend: desktop {id}: {err}"),
            }
        }
    }

    /// The desktops' runners on this machine, by desktop id.
    pub fn runs(&self) -> &HashMap<String, Arc<LocalRuns>> {
        &self.runs
    }

    pub fn stop(&mut self) {
        for runs in self.runs.values() {
            runs.stop_all();
        }
        self.runs.clear();
        // #AOS-4: only Linux ends the local interface model with us.
        coding::genui_tool::shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use eagent::provider::{Brief, EventSink, HubGrant};
    use eagent::wire::{ActivityEvent, TurnState};
    use elocal::runs::Run;
    use runner_core::backends::{Kinds, Registry};
    use serde_json::{json, Value};

    /// Answers every prompt with one turn: "Hi: <prompt>".
    struct EchoRun {
        sink: Arc<dyn EventSink>,
        done: AtomicBool,
    }

    impl EchoRun {
        fn turn(&self, text: &str) {
            let turn = |state| ActivityEvent::Turn { state, started_at: None, tokens: None, at: None, writing: None };
            self.sink.send(turn(TurnState::Started));
            self.sink.send(ActivityEvent::Narration { text: format!("Hi: {text}"), before_question_id: None, message_id: Some("a1".into()), subagent_id: None, at: None });
            self.sink.send(turn(TurnState::Ended));
        }
    }

    impl Run for EchoRun {
        fn send(&self, text: &str) {
            self.turn(text);
        }
        fn answer(&self, _: &str, _: Vec<String>, _: Option<String>) {}
        fn stop(&self) {
            self.done.store(true, Ordering::Relaxed);
        }
        fn is_done(&self) -> bool {
            self.done.load(Ordering::Relaxed)
        }
    }

    /// The person's CLI stand-in: records the login each brief asked for.
    #[derive(Default)]
    struct Echo {
        accounts: Mutex<Vec<Option<String>>>,
    }

    impl Runner for Echo {
        fn id(&self) -> &str {
            "claude"
        }
        fn start(&self, brief: Brief, _grant: HubGrant, sink: Arc<dyn EventSink>) -> Result<Box<dyn Run>, String> {
            self.accounts.lock().unwrap().push(brief.account.clone());
            let run = EchoRun { sink, done: AtomicBool::new(false) };
            run.turn(&brief.prompt);
            Ok(Box::new(run))
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-local-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Chores that never reach this computer's CLIs.
    fn no_chores() -> Chores {
        Chores { link: Arc::new(|_: &AccountStore| {}), usage: Arc::new(|_: &Path| None) }
    }

    fn echo_runners(echo: &Arc<Echo>) -> Runners {
        let echo = Arc::clone(echo);
        Arc::new(move |_: &AccountStore| vec![Arc::clone(&echo) as Arc<dyn Runner>])
    }

    /// #AOS-1 done-when: a fresh data dir with no Exponential login: the
    /// daemon's local backend runs a session queued on the Local desktop.
    #[test]
    fn a_fresh_machine_with_no_login_runs_a_local_session() {
        let dir = temp_dir("fresh");
        eagent::accounts::profiles::set_test_cli_homes(Some(&dir.join("cli")));
        assert!(api::accounts::AuthStore::load(dir.clone()).signed_in_accounts().is_empty());
        let desktops = elocal::Desktops::open(dir.join("desktops")).unwrap();
        let echo = Arc::new(Echo::default());
        let host = LocalHost::start(&dir, echo_runners(&echo), no_chores(), Arc::new(|| None), &Kinds::default());
        assert!(dir.join("cli-device-id").is_file() && dir.join("cli-device-key").is_file(), "the machine's identity exists before any sign-in");
        let id = desktops.current().unwrap().to_string();
        let runs = host.runs().get(&id).expect("the desktop runs in the daemon");
        assert!(runs.is_runner());
        let desktop = desktops.open_desktop(&id).unwrap();
        let mut send = api::sessions::SendInput::default();
        send.team_id = Some(desktop.executor.team_id().to_string());
        send.text = Some("say hi".into());
        send.account = Some("0a1b2c3d".into());
        let session = api::sessions::send(&desktop.client(), &send).unwrap().session_id;
        let deadline = Instant::now() + Duration::from_secs(120);
        let reply = loop {
            let agent: Vec<String> = desktop
                .store
                .rows_where("messages", "root_id", &session)
                .unwrap()
                .into_iter()
                .filter(|m| m["author_kind"] == json!("agent"))
                .filter_map(|m| m["body"].as_str().map(str::to_string))
                .collect();
            if let Some(reply) = agent.first() {
                break reply.clone();
            }
            assert!(Instant::now() < deadline, "no reply within 120 s");
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(reply, "Hi: say hi");
        assert_eq!(echo.accounts.lock().unwrap().as_slice(), [Some("0a1b2c3d".to_string())], "the session's login reaches the run");
        let mut host = host;
        host.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #AOS-1 done-when: connecting Exponential after the local backend ran
    /// keeps the device id, the machine key and the agent logins: the
    /// adopted account is the root backend, on the machine's own data dir.
    #[test]
    fn connecting_exponential_later_keeps_the_device_and_the_logins() {
        let dir = temp_dir("connect");
        eagent::accounts::profiles::set_test_cli_homes(Some(&dir.join("cli")));
        let kinds = Kinds::new(vec![Arc::new(crate::exponential_kind::ExponentialKind), Arc::new(LocalKind::default())]);
        assert_eq!(crate::machine::layout(&dir, &kinds), Ok(crate::machine::Layout::Sole(runner_core::backends::implicit_entry(&LocalKind::default()))));
        let echo = Arc::new(Echo::default());
        let mut host = LocalHost::start(&dir, echo_runners(&echo), no_chores(), Arc::new(|| None), &Kinds::default());
        host.stop();
        let device_id = api::device_identity::cli_device_id(&dir);
        let key = api::device_identity::cli_device_key(&dir).unwrap().public_key_hex();
        coding::agent_profiles::create(&dir, eagent::agent::CodingAgent::Claude).unwrap();
        // With the CLI's own login on this computer, linked in place too.
        let claude = |dir: &Path| -> Vec<String> { coding::agent_profiles::list(dir, eagent::agent::CodingAgent::Claude).into_iter().map(|p| p.id).collect() };
        let before = claude(&dir);

        // `exponential login` (or the app's sign-in) on this machine.
        let auth = api::accounts::AuthStore::load(dir.clone());
        let account = api::accounts::Account {
            id: api::accounts::account_id_for("https://app.exponential.at", "u1"),
            instance_url: "https://app.exponential.at".into(),
            user_id: "u1".into(),
            email: "me@x.at".into(),
            name: None,
            is_admin: false,
            onboarding_completed_at: None,
        };
        auth.mirror(&account, Some("token")).unwrap();
        let Ok(crate::machine::Layout::Supervised(hosted)) = crate::machine::layout(&dir, &kinds) else {
            panic!("the sign-in is adopted beside local");
        };
        let root = hosted.primary().cloned().expect("the account is the root backend");
        assert_eq!(Registry::data_dir_of(&root, &dir), dir, "its data is the machine's");
        let ctx = crate::context::build(dir.clone(), auth, account).unwrap();
        assert_eq!(ctx.device_id(), device_id, "the same device id");
        assert_eq!(api::device_identity::machine_key(&ctx.data_dir, &dir).unwrap().public_key_hex(), key, "the same machine key");
        assert_eq!(claude(&ctx.data_dir), before, "the same logins");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("backends.json")).unwrap()).unwrap();
        assert_eq!(saved["backends"].as_array().unwrap().len(), 1, "local is never written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

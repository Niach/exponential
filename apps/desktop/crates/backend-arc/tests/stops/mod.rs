//! How the ARC's part of the service ends (#ARC-44): asked to stop, by a
//! crash, with the installed service, and while an answer runs. Each run
//! starts the real `exponential` as `link_real.rs` does.

use std::collections::BTreeMap;

#[cfg(unix)]
use arc_proto::sealed::Event as Told;

#[cfg(unix)]
use super::phone::arc::Got;
use super::*;

type Processes = BTreeMap<u32, String>;

/// Those of `started` that still run (and not another with the same number).
fn still(started: &Processes) -> Processes {
    let now = rig::processes();
    started.iter().filter(|(pid, runs)| now.get(pid).is_some_and(|(_, now)| now == *runs)).map(|(pid, runs)| (*pid, runs.clone())).collect()
}

/// The workers that `bin`'s services run now. Every test here has a copy of
/// the program of its own.
fn workers(bin: &Path) -> Vec<u32> {
    let bin = bin.to_string_lossy().into_owned();
    let all = rig::processes().into_iter();
    all.filter(|(_, (_, runs))| runs.contains(&bin) && runs.contains("--backend arc")).map(|(pid, _)| pid).collect()
}

fn worker(dir: &Path) -> u32 {
    until("the ARC's worker", || runner_core::host::live_pid(&dir.join("backends/arc/worker.pid")))
}

/// How long `pid` still runs.
fn ends(pid: u32, what: &str) -> Duration {
    let from = Instant::now();
    while runner_core::host::is_live(pid) {
        assert!(from.elapsed() < Duration::from_secs(120), "{what}: {pid} still runs after 120 s");
        std::thread::sleep(Duration::from_millis(20));
    }
    from.elapsed()
}

/// Asks the ARC's worker to stop: how long it takes, and that nothing it
/// started stays.
fn stops_the_worker(dir: &Path, when: &str) {
    let pid = worker(dir);
    let started = rig::started_by(pid);
    rig::stop(pid);
    let took = ends(pid, when);
    std::thread::sleep(Duration::from_secs(1));
    let left = still(&started);
    println!("{when}: the worker ended {took:?} after it was asked to stop; of the {} processes it had started {} are left", started.len(), left.len());
    assert!(left.is_empty(), "{left:?}");
}

/// Kills the service alone and watches until one runs again (`again` starts
/// it where nobody else does): never two of the ARC's workers.
fn crashes(dir: &Path, bin: &Path, again: impl FnOnce()) {
    let (service, before) = (runner_core::host::daemon_pid(dir).expect("the service"), worker(dir));
    rig::kill(service);
    let from = Instant::now();
    let (mut most, mut again, mut back) = (0, Some(again), None);
    // Long enough for a second one to show.
    while back.is_none_or(|back: Duration| from.elapsed() < back + Duration::from_secs(8)) {
        assert!(from.elapsed() < Duration::from_secs(90), "no service again");
        most = most.max(workers(bin).len());
        if from.elapsed() > Duration::from_secs(3) {
            if let Some(again) = again.take() {
                println!("3 s after the service was killed its worker {}", if runner_core::host::is_live(before) { "still runs" } else { "is gone, too" });
                again();
            }
        }
        if back.is_none() && runner_core::host::daemon_pid(dir).is_some_and(|pid| pid != service) {
            back = Some(from.elapsed());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let now = worker(dir);
    println!("the service runs again {:?} after it was killed; the worker is {}; at most {most} at the same time", back.unwrap(), if now == before { "the same one, taken over" } else { "a new one" });
    assert_eq!((most, workers(bin)), (1, vec![now]));
}

struct Set {
    bin: PathBuf,
    server: String,
    root: PathBuf,
    seed: [u8; 3],
}

impl Set {
    /// What the run was given; `test` gets a folder of its own.
    fn of(test: &str) -> Set {
        let set = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
        let (from, server, root) = (PathBuf::from(set("LINK_REAL_BIN")), set("LINK_REAL_SERVER"), PathBuf::from(set("LINK_REAL_DIR")).join(test));
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        // With the launcher of Windows, which lies beside it.
        for name in [from.file_name().unwrap().to_str().unwrap(), "exponential-service.exe"] {
            if let Some(file) = Some(from.with_file_name(name)).filter(|file| file.exists()) {
                std::fs::copy(file, bin.join(name)).unwrap();
            }
        }
        let mut seed = [0u8; 3];
        getrandom::fill(&mut seed).unwrap();
        let server = if server == "stand-in" { rig::serve().0 } else { server };
        Set { bin: bin.join(from.file_name().unwrap()), server, root, seed }
    }

    async fn phones(&self) -> (Phone, Phone) {
        let net = || NetConfig { relay: RelayChoice::Disabled, ..NetConfig::default() };
        let [a, b, _] = self.seed;
        (Phone::new(a, b, net(), &[]).await, Phone::new(a.wrapping_add(1), b, net(), &[]).await)
    }

    fn tray(&self, dir: &Path) -> Tray {
        Tray::start(self.bin.to_str().unwrap(), &self.server, dir)
    }
}

/// The phone finds the service where it listens now.
fn meets(phone: &Phone, computer: EndpointId, dir: &Path) {
    for addr in until("the service's ports", || service_at(dir)) {
        phone.meet(computer, addr);
    }
}

fn blocking<T>(run: impl FnOnce() -> T) -> T {
    tokio::task::block_in_place(run)
}

/// The service manager's stop (SIGTERM, on Windows an event) ends the ARC's
/// worker soon, also while the phone signs this computer in: then no account
/// is kept, however the phone answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn a_stop_ends_the_arcs_worker() {
    let set = Set::of("stop");
    let anna = Person::new(&set.server, &format!("stop-{}", hex::encode(set.seed)));
    let (mut phone, other) = set.phones().await;
    let mut tray = set.tray(&set.root.join("data"));
    let dir = tray.dir.clone();
    let computer = scan(&tray, &mut phone, &other).await;

    let asked = code(&phone.asks(computer).await, &set.server);
    blocking(|| {
        stops_the_worker(&dir, "while the phone signs in");
        anna.approve(&asked);
        std::thread::sleep(Duration::from_secs(6));
    });
    assert_eq!((tray.account(), anna.computers().len()), (None, 0), "signed out, whatever the phone says now");
    println!("the phone approved after the stop: no account is kept");
    let mut again = None;
    blocking(|| {
        meets(&phone, computer, &dir);
        std::thread::sleep(Duration::from_secs(5));
        stops_the_worker(&dir, "with nothing to do");
        meets(&phone, computer, &dir);
        // The app goes first: with a data folder of its own the service is
        // its child, and nobody else would notice that it is gone.
        tray.press(json!({"do": "quit"}));
        let _ = tray.child.wait();
        crashes(&dir, &set.bin, || again = Some(service_of(&set, &dir)));
        meets(&phone, computer, &dir);
    });
    assert!(phone.say(computer, Command::AgentLinkCancel).await, "the phone reaches the computer again");

    let service = runner_core::host::daemon_pid(&dir).expect("the service");
    let mut started = rig::started_by(service);
    let arc = worker(&dir);
    started.extend(rig::started_by(arc));
    started.extend(rig::processes().remove(&arc).map(|(_, runs)| (arc, runs)));
    let from = Instant::now();
    rig::stop(service);
    let _ = blocking(|| again.take().expect("started again").wait());
    let took = from.elapsed();
    let left = still(&started);
    println!("the service, with the worker it took over, ended in {took:?}; of its {} processes {} are left", started.len(), left.len());
    assert!(left.is_empty() && workers(&set.bin).is_empty(), "{left:?}");
    assert!(!phone.say(computer, Command::AgentLinkCancel).await, "nobody is there");
    println!("the phone reaches nothing ({:?} after the stop)", from.elapsed());
    drop(tray);
}

/// The service, started by hand on `dir`.
fn service_of(set: &Set, dir: &Path) -> Child {
    let mut service = Process::new(&set.bin);
    service.arg("daemon").env("EXP_DATA_DIR", dir).env("EXP_INSTANCE", &set.server).env("EXP_RUN_SCOPE", "off").env("EXP_DIAGNOSTICS", "0");
    service.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

/// The time of day, to compare with the server's.
#[cfg(unix)]
fn time_of_day() -> String {
    chrono::Utc::now().format("%H:%M:%S%.3f").to_string()
}

/// `exponential daemon install` | `uninstall`. Whoever reads what
/// it says must see it end: the service it starts may not hold that pipe.
fn daemon(bin: &Path, what: &str) {
    let mut run = Process::new(bin);
    run.args(["daemon", what]).env_remove("EXP_DATA_DIR").env_remove("EXP_RUN_SCOPE");
    let mut run = run.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let mut from = BufReader::new(run.stderr.take().unwrap());
    let (said, hears) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        while from.read_line(&mut line).is_ok_and(|read| read > 0) {
            let _ = said.send(std::mem::take(&mut line));
        }
    });
    let done = run.wait().unwrap();
    let (mut all, until) = (String::new(), Instant::now() + Duration::from_secs(3));
    let ended = loop {
        match hears.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(line) => all += &line,
            Err(err) => break err == std::sync::mpsc::RecvTimeoutError::Disconnected,
        }
    };
    println!("`daemon {what}` has ended, its output {}", if ended { "closed" } else { "is still held open" });
    assert!(ended, "somebody still holds the output of `daemon {what}` open");
    assert!(done.success(), "daemon {what}: {all}");
}

/// What the person's service manager does to stop it.
fn stops_the_service() {
    #[cfg(not(windows))]
    assert!(Process::new("systemctl").args(["--user", "stop", "exponential-daemon"]).status().unwrap().success());
    #[cfg(windows)]
    assert!(runner_service::win::stop_service(), "the launcher runs");
}

/// The installed service of this user, in the person's own data folder: ONLY
/// on a computer nobody uses (a container, GitHub's), so it asks for
/// `LINK_REAL_INSTALLED=1`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn the_installed_service_ends_with_its_worker() {
    if std::env::var("LINK_REAL_INSTALLED").as_deref() != Ok("1") {
        println!("not asked for");
        return;
    }
    let set = Set::of("installed");
    let (mut phone, other) = set.phones().await;
    let dir = api::default_data_dir();
    assert!(!dir.join("backends.json").exists(), "somebody uses {}", dir.display());
    let tray = set.tray(&dir);
    let computer = scan(&tray, &mut phone, &other).await;
    blocking(|| drop(tray));

    for how in ["a stop", "`daemon uninstall`"] {
        blocking(|| {
            daemon(&set.bin, "install");
            until("the service", || runner_core::host::daemon_pid(&dir));
            meets(&phone, computer, &dir);
        });
        assert!(phone.say(computer, Command::AgentLinkCancel).await, "the phone reaches the computer");
        if how == "a stop" {
            // Its launcher starts it again.
            blocking(|| {
                crashes(&dir, &set.bin, || {});
                meets(&phone, computer, &dir);
            });
            assert!(phone.say(computer, Command::AgentLinkCancel).await, "the phone reaches the computer again");
        }
        // Another launcher waits for its turn, as the app started one while an
        // update had the service down: it may not bring the service back.
        #[cfg(windows)]
        if how != "a stop" {
            let launcher = set.bin.with_file_name(runner_service::EXE);
            runner_service::win::start_service(&launcher, &set.root.join("second.log"), &[]).unwrap();
            std::thread::sleep(Duration::from_secs(2));
        }
        let (service, arc) = (runner_core::host::daemon_pid(&dir).unwrap(), worker(&dir));
        let mut started = rig::started_by(service);
        started.extend(rig::started_by(arc));
        let from = Instant::now();
        let took = blocking(|| {
            if how == "a stop" {
                stops_the_service();
            } else {
                daemon(&set.bin, "uninstall");
            }
            ends(service, "the service");
            ends(arc, "the ARC's worker");
            from.elapsed()
        });
        let left = still(&started);
        println!("{how}: the service and the ARC's worker ended in {took:?}; of its {} processes {} are left", started.len(), left.len());
        assert!(left.is_empty() && workers(&set.bin).is_empty(), "{left:?}");
        assert!(!phone.say(computer, Command::AgentLinkCancel).await, "nobody is there");
        println!("{how}: the phone reaches nothing");
    }
}

/// An answer that runs while the service stops, is restarted or is updated:
/// what the phone gets, what is left of the agent and what the next start
/// makes of the conversation. It prints what it sees and asserts nothing
/// about it. The agent is the real `claude` on the PATH, with a stand-in for
/// its API; `HOME` is the test's own. `LINK_REAL_HOW` = `worker` | `stop` |
/// `restart` | `update` (a new program is there) | `command` (`exponential
/// update`) | `quit` (the app closes, "Run in the background" is off),
/// `LINK_REAL_ANSWER` = `text` | `tool`. `LINK_REAL_BESIDE=1` with a
/// real server: a session of Exponential answers at the same time.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn an_answer_that_runs() {
    let Ok(how) = std::env::var("LINK_REAL_HOW") else { return println!("not asked for") };
    let installed = matches!(how.as_str(), "stop" | "restart" | "command" | "quit");
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let done = home.join("the-command-ended");
    let tool = (std::env::var("LINK_REAL_ANSWER").as_deref() == Ok("tool")).then(|| format!("sleep 20; touch {}", done.display()));
    // The update looks for the release and loads it first: that takes a while.
    let words = if how == "command" { 110 } else { 40 };
    let api = rig::slow_answers(words, Duration::from_millis(500), tool.clone());
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    let env = json!({"ANTHROPIC_BASE_URL": api.base, "ANTHROPIC_AUTH_TOKEN": "made-up", "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"});
    std::fs::write(home.join(".claude/settings.json"), json!({"env": env}).to_string()).unwrap();

    let beside = std::env::var_os("LINK_REAL_BESIDE").is_some();
    let set = Set::of("answer");
    let (mut phone, other) = set.phones().await;
    let dir = if installed { api::default_data_dir() } else { set.root.join("data") };
    let tray = set.tray(&dir);
    let computer = scan(&tray, &mut phone, &other).await;
    let anna = beside.then(|| Person::new(&set.server, &format!("beside-{}", hex::encode(set.seed))));
    if let Some(anna) = &anna {
        anna.approve(&code(&phone.asks(computer).await, &set.server));
        assert_eq!(phone.ends().await, "done");
    }
    let claude = Command::AgentUse { who: "claude".into(), account: None, model: None };
    assert!(phone.say(computer, claude).await);
    tokio::time::sleep(Duration::from_secs(3)).await;
    // What an earlier answer drew.
    let button = json!({"id": "merge", "component": "Button", "props": {"label": "Merge"}, "on": {"press": {"event": {"name": "merge", "context": {"pr": 31}}}}});
    let surface = json!({"version": "1.0", "root": {"id": "root", "component": "Stack", "children": [button]}, "data": {}});
    std::fs::write(dir.join("arc").join(hex::encode(computer.as_bytes())).join("surface.json"), surface.to_string()).unwrap();
    let mut tray = Some(tray);
    let mut app = None::<Child>;
    blocking(|| {
        if installed {
            tray.take();
            daemon(&set.bin, "install");
            if how == "quit" {
                // The switch turned off, and the app open beside it.
                assert!(Process::new("systemctl").args(["--user", "disable", "exponential-daemon"]).status().unwrap().success());
                let mut open = Process::new(&set.bin);
                open.arg("__tray").env_remove("EXP_DATA_DIR").env_remove("EXP_RUN_SCOPE").env("EXP_INSTANCE", &set.server);
                app = Some(open.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
            }
        } else {
            let old = worker(&dir);
            rig::kill(old);
            until("a new worker", || runner_core::host::live_pid(&dir.join("backends/arc/worker.pid")).filter(|pid| *pid != old));
        }
        meets(&phone, computer, &dir);
    });

    if how == "service" {
        blocking(|| {
            let tray = tray.as_mut().unwrap();
            tray.press(json!({"do": "quit"}));
            let _ = tray.child.wait();
        });
    }
    let ask = |path: &str, body: Value| {
        let (status, said) = call(&set.server, Some(&anna.as_ref().unwrap().token), "POST", path, Some(body));
        assert_eq!(status, 200, "{path}: {said}");
        said["result"]["data"].clone()
    };
    let session = beside.then(|| {
        blocking(|| {
            anna.as_ref().unwrap().lists(&dir);
            let team = ask("/api/trpc/teams.create", json!({"name": "Anna's team"}))["team"]["id"].clone();
            let (_, said) = call(&set.server, Some(&anna.as_ref().unwrap().token), "GET", "/api/trpc/devices.mine", None);
            // The service says who is signed in on it a moment later.
            std::thread::sleep(Duration::from_secs(8));
            let message = json!({"teamId": team, "deviceId": said["result"]["data"][0]["deviceId"], "text": "Tell me something long", "cli": "claude"});
            ask("/api/trpc/sessions.send", message)["sessionId"].as_str().unwrap().to_string()
        })
    });
    if let Some(session) = &session {
        println!("the session of Exponential: {session}");
        blocking(|| until("the session's answer", || (!api.told.lock().unwrap().slow.is_empty()).then_some(())));
    }
    let mut arc = phone.arc(computer).await;
    phone.taps(&mut arc).await;
    let from = Instant::now();
    let tapped = |event: &Got| match event {
        Got::Said(Told::Reply { text, .. }) => Some(format!("reply ({} words) {:?}", text.split_whitespace().count(), text.chars().take(40).collect::<String>())),
        Got::Said(Told::State { s }) => Some(format!("state {s:?}")),
        Got::Said(Told::DisplayAck { ok, .. }) => Some(format!("tap taken: {ok}")),
        Got::Said(Told::Notify { text, .. }) => Some(format!("notify {text:?}")),
        Got::Said(Told::Ask { text, .. }) => Some(format!("ask {text:?}")),
        Got::Gone => Some("the connection closed".into()),
        _ => None,
    };
    // It runs: some words, or the command.
    loop {
        if let Some(said) = phone.got(&mut arc, Instant::now() + Duration::from_millis(200)).await.as_ref().and_then(tapped) {
            println!("before: {said}");
        }
        let runs = match &tool {
            Some(_) => rig::started_by(worker(&dir)).values().any(|runs| runs == "sleep 20"),
            None => {
                let slow = &api.told.lock().unwrap().slow;
                slow.len() == 1 + usize::from(beside) && slow.values().all(|(words, _)| *words >= 6)
            }
        };
        if runs {
            break;
        }
        assert!(from.elapsed() < Duration::from_secs(90), "the agent does not answer: {:?}", api.told.lock().unwrap().asked);
    }
    let (service, old) = (runner_core::host::daemon_pid(&dir).unwrap(), worker(&dir));
    let agent = rig::started_by(old);
    println!("the answer runs {:?} after the tap; the worker's processes: {}", from.elapsed(), agent.len());
    // Exponential's worker of the same service, and its agent.
    let theirs = beside.then(|| {
        let bin = set.bin.to_string_lossy().into_owned();
        let (pid, _) = rig::processes().into_iter().find(|(_, (_, runs))| runs.contains(&bin) && runs.contains("--backend exponential")).expect("Exponential's worker");
        (pid, rig::started_by(pid))
    });
    println!("at {} {how}", time_of_day());

    // Ready before the clock starts.
    let release = (how == "command").then(|| rig::releases(&set.bin));
    let mut updates = None;
    let from = Instant::now();
    match how.as_str() {
        "command" => {
            let (bin, list) = (set.bin.clone(), release.unwrap());
            let server = set.server.clone();
            updates = Some(std::thread::spawn(move || {
                let done = Process::new(bin).arg("update").env("EXP_UPDATE_API", list).env("EXP_INSTANCE", server).output().unwrap();
                println!("{:>8.2?} `exponential update` said: {} {}", from.elapsed(), String::from_utf8_lossy(&done.stdout).trim(), String::from_utf8_lossy(&done.stderr).trim());
            }));
        }
        "worker" => rig::stop(old),
        "service" => rig::stop(service),
        "quit" => writeln!(app.as_mut().unwrap().stdin.as_mut().unwrap(), "{}", json!({"do": "quit"})).unwrap(),
        "update" => {
            // Written beside it and moved over it, as the updater does.
            let new = set.bin.with_extension("new");
            std::fs::copy(&set.bin, &new).unwrap();
            std::fs::File::options().append(true).open(&new).unwrap().write_all(b"\n").unwrap();
            std::fs::rename(&new, &set.bin).unwrap();
        }
        _ => {
            Process::new("systemctl").args(["--user", "--no-block", how.as_str(), "exponential-daemon"]).status().unwrap();
        }
    }
    // Everything that happens in the time the answer would still take.
    let (mut worker_ended, mut service_ended, mut ended) = (None, None, BTreeMap::new());
    let short = |runs: &str| runs.split_whitespace().next().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_string();
    // Alone the service still waits a while for the app to come back.
    let watched = Duration::from_secs(if matches!(how.as_str(), "quit" | "command") { 60 } else { 26 });
    while from.elapsed() < watched {
        if let Some(said) = phone.got(&mut arc, Instant::now() + Duration::from_millis(50)).await.as_ref().and_then(tapped) {
            println!("{:>8.2?} the phone gets: {said}", from.elapsed());
        }
        for (pid, what, seen) in [(old, "worker", &mut worker_ended), (service, "service", &mut service_ended)] {
            if seen.is_none() && !runner_core::host::is_live(pid) {
                *seen = Some(from.elapsed());
                println!("{:>8.2?} the {what} ended", from.elapsed());
            }
        }
        let left = still(&agent);
        if let Some((pid, started)) = &theirs {
            let mut all = started.clone();
            all.insert(*pid, "Exponential's worker".into());
            let now = rig::processes();
            for (pid, runs) in &all {
                if !now.contains_key(pid) && ended.insert(*pid, ()).is_none() {
                    println!("{:>8.2?} of Exponential's session ended: {}", from.elapsed(), if runs.starts_with('E') { runs.clone() } else { short(runs) });
                }
            }
        }
        for (pid, runs) in &agent {
            if !left.contains_key(pid) && ended.insert(*pid, ()).is_none() {
                println!("{:>8.2?} a process of the answer ended: {}", from.elapsed(), short(runs));
            }
        }
    }
    let left = still(&agent);
    println!("after {watched:?}: the worker {}, {} of the answer's processes are left {:?}", if worker_ended.is_some() { "has ended" } else { "was never ended" }, left.len(), left.values().map(|runs| short(runs)).collect::<Vec<_>>());
    {
        let told = api.told.lock().unwrap();
        for (asked, (words, ended)) in &told.slow {
            println!("the API, {asked:?}: {words} words went out, the answer was {}", ended.unwrap_or("neither finished nor hung up on"));
        }
    }
    if tool.is_some() {
        println!("the command {}", if done.exists() { "ran to its end" } else { "was cut off" });
    }
    let kept = || {
        let mut files = Vec::new();
        for project in std::fs::read_dir(home.join(".claude/projects")).into_iter().flatten().flatten() {
            for file in std::fs::read_dir(project.path()).into_iter().flatten().flatten().filter(|file| file.path().extension().is_some_and(|end| end == "jsonl")) {
                let text = std::fs::read_to_string(file.path()).unwrap_or_default();
                let lines = text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
                let turns: Vec<String> = lines.filter(|line| line["type"] == "user" || line["type"] == "assistant").map(|line| rig::gist(&line["message"])).collect();
                files.push(turns);
            }
        }
        files
    };
    println!("the conversation on disk: {:#?}", kept());

    // The next start.
    blocking(|| {
        if let Some(updates) = updates.take() {
            updates.join().unwrap();
        }
        if matches!(how.as_str(), "stop" | "quit") {
            daemon(&set.bin, "install");
        }
        if how == "service" {
            assert!(workers(&set.bin).is_empty());
            let mut again = service_of(&set, &dir);
            std::thread::spawn(move || again.wait());
        }
        until("the service", || runner_core::host::daemon_pid(&dir));
        until("the worker", || runner_core::host::live_pid(&dir.join("backends/arc/worker.pid")));
        std::thread::sleep(Duration::from_secs(3));
        meets(&phone, computer, &dir);
    });
    if session.is_some() {
        // It goes on by itself, without anybody writing to it.
        blocking(|| {
            let from = Instant::now();
            let goes_on = || api.told.lock().unwrap().asked.iter().find(|asked| asked.iter().any(|text| text.contains("interrupted"))).cloned();
            while goes_on().is_none() && from.elapsed() < Duration::from_secs(90) {
                std::thread::sleep(Duration::from_millis(100));
            }
            println!("next start, {:.0?} later the session's agent is asked with: {:#?}", from.elapsed(), goes_on());
        });
    }
    let before = api.told.lock().unwrap().asked.len();
    let mut arc = phone.arc(computer).await;
    phone.taps(&mut arc).await;
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let Some(got) = phone.got(&mut arc, until).await else {
            println!("next start: NO reply within 60 s");
            break;
        };
        if let Some(said) = tapped(&got) {
            println!("next start, the phone gets: {said}");
        }
        if matches!(got, Got::Said(Told::Reply { .. })) {
            break;
        }
    }
    println!("next start, the agent is asked with: {:#?}", api.told.lock().unwrap().asked.get(before));
    println!("conversations on disk: {}", kept().len());
    if installed {
        blocking(|| daemon(&set.bin, "uninstall"));
    }
}

/// The stop of the whole service while the phone's sign-in waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn a_stop_of_the_service_while_the_phone_signs_in() {
    let set = Set::of("late");
    let anna = Person::new(&set.server, &format!("late-{}", hex::encode(set.seed)));
    let (mut phone, other) = set.phones().await;
    let mut tray = set.tray(&set.root.join("data"));
    let dir = tray.dir.clone();
    let computer = scan(&tray, &mut phone, &other).await;
    // The app goes first, so nobody starts the service again.
    blocking(|| {
        tray.press(json!({"do": "quit"}));
        let _ = tray.child.wait();
    });
    let asked = code(&phone.asks(computer).await, &set.server);
    let (service, arc) = (runner_core::host::daemon_pid(&dir).expect("the service"), worker(&dir));
    let mut started = rig::started_by(service);
    started.extend(rig::started_by(arc));
    blocking(|| {
        let from = Instant::now();
        rig::stop(service);
        ends(service, "the service");
        ends(arc, "the ARC's worker");
        println!("the service and the worker ended {:?} after the stop; of {} processes {} are left", from.elapsed(), started.len(), still(&started).len());
        assert!(still(&started).is_empty() && workers(&set.bin).is_empty());
        anna.approve(&asked);
        std::thread::sleep(Duration::from_secs(6));
    });
    assert_eq!((tray.account(), anna.computers().len(), kept_keys(&dir).len()), (None, 0, 0));
    assert!(!phone.say(computer, Command::AgentLinkCancel).await, "nobody is there");
    println!("approved late: no account, no key, no computer in the account; the phone reaches nothing");
    // The next start doesn't pick it up either.
    let mut again = service_of(&set, &dir);
    blocking(|| {
        meets(&phone, computer, &dir);
        std::thread::sleep(Duration::from_secs(8));
    });
    assert_eq!((tray.account(), anna.computers().len(), kept_keys(&dir).len()), (None, 0, 0));
    println!("after the next start: still none");
    rig::stop(again.id());
    let _ = blocking(|| again.wait());
    assert!(workers(&set.bin).is_empty());
}

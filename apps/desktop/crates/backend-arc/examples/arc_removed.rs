//! What is left of ARC after a person removes it from a Mac or a Linux
//! computer (#ARC-44). `.github/workflows/smoke-arc-removal.yml` runs it, ONLY
//! on a machine nobody uses: it works in the person's own folders and with
//! their real service.
//!
//! `arc_removed <way> <ARC.dmg | ARC-x86_64.deb> <version> <dir for the report>
//! [<older package> <older version>]`
//!
//! With an older package that one is installed and scanned, and the other one
//! comes over it: pairing, sign-in and conversation have to go on, also after
//! the service starts again.
//!
//! The ways, each on a fresh machine with a connected phone:
//! - `steps`: the support text. Disconnect the phone, "Run in the background"
//!   off, quit ARC, then the app goes.
//! - `running`: only the app goes, while it runs.
//! - `quit`: ARC is quit first, then the app goes.
//! - `connected`: like `steps`, but the phone is never disconnected.
//!
//! Then it looks what runs, what is still there and whether the phone gets an
//! answer: right away, a minute later, and after a new sign-in.
//!
//! The server is the stand-in of `tests/rig`, the agent the real `claude` with
//! a stand-in for its API. The window's buttons can't be pressed here: this
//! program runs the installed `exponential __tray` itself, which the ARC app
//! runs otherwise, and sends what the buttons send.

#[path = "../tests/phone/mod.rs"]
mod phone;
#[path = "../tests/rig/mod.rs"]
mod rig;
#[path = "../tests/steps/mod.rs"]
mod steps;

#[cfg(not(unix))]
fn main() {
    eprintln!("only for macOS and Linux");
    std::process::exit(2);
}

#[cfg(unix)]
#[tokio::main(flavor = "multi_thread", worker_threads = 6)]
async fn main() {
    unix::main().await;
}

#[cfg(unix)]
mod unix {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use arc_proto::sealed::Command as Say;
    use enet_core::{EndpointId, NetConfig, RelayChoice};
    use serde_json::json;

    use crate::phone::Phone;
    use crate::rig;
    use crate::steps::{answers, check, conversation_file, meets, replies, report, say, service, shows_a_button, signed_in, step, still_paired, until, watch, what_stays, Res, Tray, EMAIL};

    const MAC: bool = cfg!(target_os = "macos");
    const WORDS: usize = 6;
    const LABEL: &str = "at.exponential.cli";
    const UNIT: &str = "exponential-daemon";
    const AUTOSTART: &str = "/etc/xdg/autostart/com.agentremotecontrols.arc.desktop";

    fn home() -> PathBuf {
        dirs::home_dir().expect("a home")
    }

    /// Where the app copies its runner.
    fn runner() -> PathBuf {
        home().join(".local/bin/exponential")
    }

    fn app() -> &'static Path {
        Path::new(if MAC { "/Applications/ARC.app" } else { "/usr/lib/arc-computer" })
    }

    fn service_file() -> PathBuf {
        home().join(if MAC { "Library/LaunchAgents/at.exponential.cli.plist" } else { ".config/systemd/user/exponential-daemon.service" })
    }

    fn uid() -> String {
        asks("id", &["-u"]).1
    }

    /// What a command says, and whether it went well.
    fn asks(program: &str, args: &[&str]) -> (bool, String) {
        let done = Command::new(program).args(args).stdin(Stdio::null()).output();
        done.map_or((false, String::new()), |done| (done.status.success(), format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)).trim().to_string()))
    }

    fn does(program: &str, args: &[&str]) -> Res {
        let (well, said) = asks(program, args);
        well.then_some(()).ok_or_else(|| format!("{program} {}: {said}", args.join(" ")))
    }

    /// Every process of ARC's and of its runner's, and the agent they start.
    fn ours() -> Vec<(u32, String)> {
        let places = [app().display().to_string(), runner().display().to_string(), "/usr/bin/arc-tray".into(), "arc-tray".into(), "claude".into(), home().join(".local/bin/claude").display().to_string(), home().join(".local/share/claude").display().to_string()];
        let mine = |pid: u32, line: &str| {
            if pid == std::process::id() {
                return false;
            }
            let starts = |place: &String| line == place || line.strip_prefix(place.as_str()).is_some_and(|rest| rest.starts_with([' ', '/']));
            // A process whose file is gone keeps its place here.
            let file = std::fs::read_link(format!("/proc/{pid}/exe")).map(|file| file.display().to_string()).unwrap_or_default();
            places.iter().any(|place| starts(place) || (place.starts_with('/') && file.starts_with(place.as_str())))
        };
        rig::processes().into_iter().filter(|(pid, (_, line))| mine(*pid, line)).map(|(pid, (_, line))| (pid, line)).collect()
    }

    fn is_app(line: &str) -> bool {
        line.contains("ARC.app/") || line.contains("arc-tray") || line.contains(" __tray")
    }

    /// The app ends with the person's session, or because they close it.
    fn app_ends() -> Res {
        for (pid, line) in ours() {
            if is_app(&line) && !line.contains(" __tray") {
                rig::stop(pid);
            }
        }
        until("the app and its half of the runner end", 30, || (!ours().iter().any(|(_, line)| is_app(line))).then_some(()))
    }

    /// As from the Applications folder or the menu.
    fn app_opens(env: &[(&'static str, String)]) -> Res {
        if MAC {
            does("open", &["/Applications/ARC.app"])?;
        } else {
            let mut app = Command::new("/usr/bin/arc-tray").envs(env.iter().cloned()).stdin(Stdio::null()).spawn().map_err(|err| format!("arc-tray: {err}"))?;
            std::thread::spawn(move || app.wait());
        }
        until("the app starts its half of the runner", 60, || (runner().is_file() && ours().iter().any(|(_, line)| line.contains(" __tray"))).then_some(()))
    }

    fn installs(package: &str) -> Res {
        if !MAC {
            return does("sudo", &["apt-get", "install", "-y", package]);
        }
        let at = std::env::temp_dir().join("arc-dmg");
        let at = at.to_str().unwrap();
        does("hdiutil", &["attach", "-nobrowse", "-readonly", "-mountpoint", at, package])?;
        let copied = does("ditto", &[&format!("{at}/ARC.app"), "/Applications/ARC.app"]);
        does("hdiutil", &["detach", at])?;
        copied
    }

    fn removes() -> Res {
        if !MAC {
            does("sudo", &["apt-get", "remove", "-y", "arc-computer"])?;
        } else if does("/usr/bin/trash", &["/Applications/ARC.app"]).is_ok() {
            say("ARC.app was put in the Trash");
        } else {
            std::fs::create_dir_all(home().join(".Trash")).map_err(|err| format!("the Trash: {err}"))?;
            std::fs::rename(app(), home().join(".Trash/ARC.app")).map_err(|err| format!("to the Trash: {err}"))?;
            say("ARC.app was moved to the Trash's folder (this macOS has no command for it)");
        }
        check("the app is gone", !app().exists())
    }

    /// What the system says about the service.
    fn system() -> String {
        if MAC {
            let (known, said) = asks("launchctl", &["print", &format!("gui/{}/{LABEL}", uid())]);
            let state = said.lines().map(str::trim).find(|line| line.starts_with("state =")).unwrap_or("state unknown").to_string();
            return if known { format!("launchd has it, {state}") } else { "launchd doesn't have it".into() };
        }
        let one = |what: &str| asks("systemctl", &["--user", what, UNIT]).1.lines().next().unwrap_or_default().to_string();
        format!("systemd: {}, at sign-in: {}", one("is-active"), one("is-enabled"))
    }

    /// Signs out and in as far as a machine without a screen can: every
    /// program of the person's ends, and what the system starts at sign-in
    /// starts.
    fn signs_in_again(env: &[(&'static str, String)]) -> Res {
        app_ends()?;
        if MAC {
            let service = format!("gui/{}/{LABEL}", uid());
            let _ = asks("launchctl", &["bootout", &service]);
            until("launchd lets the service go", 120, || (!asks("launchctl", &["print", &service]).0).then_some(()))?;
            if service_file().exists() {
                let (well, said) = asks("launchctl", &["bootstrap", &format!("gui/{}", uid()), service_file().to_str().unwrap()]);
                say(format!("launchd reads the service's file again: {}", if well { "ok".into() } else { said }));
            } else {
                say("launchd finds no file of the service's");
            }
            return Ok(());
        }
        does("sudo", &["systemctl", "restart", &format!("user@{}.service", uid())])?;
        until("the service manager is back", 60, || asks("systemctl", &["--user", "show-environment"]).0.then_some(()))?;
        say("the person's service manager started again");
        if Path::new(AUTOSTART).exists() {
            let mut app = Command::new("/usr/bin/arc-tray").arg("--hidden").envs(env.iter().cloned()).stdin(Stdio::null()).spawn().map_err(|err| format!("arc-tray: {err}"))?;
            std::thread::spawn(move || app.wait());
            say("the app starts at sign-in");
        } else {
            say("no app starts at sign-in");
        }
        Ok(())
    }

    /// Asks by tapping a button.
    async fn answered(phone: &mut Phone, other: &Phone, computer: EndpointId, data: &Path) -> bool {
        // A new worker takes some seconds until it is found.
        let from = Instant::now();
        loop {
            if service(data).is_none() {
                return false;
            }
            if meets(phone, other, computer, data).is_ok() && phone.say(computer, Say::AgentLinkCancel).await {
                break;
            }
            if from.elapsed() > Duration::from_secs(60) {
                println!("the service runs, and the phone doesn't reach it");
                return false;
            }
        }
        let asked = async {
            let mut arc = phone.arc(computer).await;
            phone.taps(&mut arc).await;
            replies(phone, &mut arc, 60).await
        };
        // The stand-in says its words once, then only "All done.".
        match tokio::time::timeout(Duration::from_secs(120), asked).await {
            Ok(Ok(words)) => words == WORDS || words == 2,
            other => {
                println!("no answer: {other:?}");
                false
            }
        }
    }

    /// What is left now. `quiet` = nothing may run or answer.
    async fn looks(when: &str, quiet: bool, phone: &mut Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
        say(format!("**{when}**"));
        let runs = ours();
        for (pid, line) in &runs {
            say(format!("runs: `{line}` ({pid})"));
        }
        if runs.is_empty() {
            say("no process of ours runs");
        }
        let there = |file: &Path| if file.exists() { "there" } else { "gone" };
        say(format!("the service: {}; its file is {}; the program in ~/.local/bin is {}", system(), there(&service_file()), there(&runner())));
        let answers = answered(phone, other, computer, data).await;
        say(format!("the phone {}", if answers { "GETS an answer" } else { "gets no answer" }));
        if quiet {
            check("nothing of ours runs", runs.is_empty())?;
            check("the phone gets no answer", !answers)?;
        }
        Ok(())
    }

    /// The runner's processes the service started, not the app's.
    fn workers() -> Vec<(u32, String)> {
        ours().into_iter().filter(|(_, line)| line.contains("--backend")).collect()
    }

    /// Two questions, each with its answer, in the conversation it had.
    async fn goes_on(when: &str, phone: &mut Phone, other: &Phone, computer: EndpointId, data: &Path, conversation: &str) -> Res {
        for time in 1..=2 {
            let from = Instant::now();
            check(&format!("{when}, question {time} is answered"), answered(phone, other, computer, data).await)?;
            say(format!("after {:.1?}", from.elapsed()));
        }
        let now = std::fs::read_to_string(conversation_file(data, computer)).unwrap_or_default();
        check(&format!("{when}, the conversation is the same one"), !now.is_empty() && now == conversation)
    }

    /// The person puts the newer app in the older one's place.
    async fn updates(given: &Given, phone: &mut Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
        let conversation = std::fs::read_to_string(conversation_file(data, computer)).map_err(|err| format!("the conversation: {err}"))?;
        let (before, old) = (service(data).ok_or("the service doesn't run")?, workers());
        // Finder replaces no app that is open; apt does.
        if MAC {
            app_ends()?;
            does("rm", &["-rf", "/Applications/ARC.app"])?;
        }
        installs(&given.package)?;
        if !MAC {
            app_ends()?;
        }
        let from = Instant::now();
        app_opens(&given.env)?;
        let new = || asks(runner().to_str().unwrap(), &["version"]).1.ends_with(&given.version);
        until("the app brings the new program", 60, || new().then_some(()))?;
        // The service starts the new program in its own place: same number.
        let log = || std::fs::read_to_string(data.join("logs/exponential-daemon.log")).unwrap_or_default();
        let runs = |host: u32| log().lines().filter(|line| line.ends_with(&format!("(pid {host})"))).next_back().is_some_and(|line| line.contains(&format!("exponential {} ", given.version)));
        until("the service and the ARC's worker run the new version", 180, || service(data).filter(|now| runs(now.0) && now.1 != before.1))?;
        say(format!("ok: the service and the ARC's worker are new {:.1?} after the app opened; the service kept its number: {}", from.elapsed(), service(data).is_some_and(|now| now.0 == before.0)));
        // Long enough for a second one to show.
        std::thread::sleep(Duration::from_secs(20));
        let now = workers();
        for id in ["arc", "local", "exponential"] {
            let of = |all: &[(u32, String)]| all.iter().filter(|(_, line)| line.contains(&format!("--backend {id}"))).map(|(pid, _)| *pid).collect::<Vec<_>>();
            let (was, is) = (of(&old), of(&now));
            say(format!("workers for `{id}`: {} before, {} now, {} of them from before", was.len(), is.len(), is.iter().filter(|pid| was.contains(pid)).count()));
            check(&format!("at most one worker for `{id}`"), is.len() <= 1)?;
        }
        still_paired(phone, other, computer, data).await?;
        goes_on("after the update", phone, other, computer, data, &conversation).await?;

        let before = service(data).ok_or("the service doesn't run")?;
        if MAC {
            does("launchctl", &["kickstart", "-k", &format!("gui/{}/{LABEL}", uid())])?;
        } else {
            does("systemctl", &["--user", "restart", UNIT])?;
        }
        let now = until("the service runs again", 120, || service(data).filter(|now| now.0 != before.0))?;
        // launchd ends only the service: its worker runs on, and is taken over.
        if now.1 == before.1 {
            say("the ARC's worker ran on; it is ended, too");
            rig::kill(now.1);
        }
        until("a new worker", 60, || service(data).filter(|now| now.1 != before.1))?;
        still_paired(phone, other, computer, data).await?;
        goes_on("after a restart of the service", phone, other, computer, data, &conversation).await
    }

    struct Given {
        way: String,
        package: String,
        version: String,
        /// The package that is installed and scanned first, and its version.
        older: Option<(String, String)>,
        env: Vec<(&'static str, String)>,
    }

    async fn run(given: &Given, data: &Path, server: &rig::Shared, session: &str) -> Res {
        let mut seed = [0u8; 2];
        getrandom::fill(&mut seed).unwrap();
        let net = || NetConfig { relay: RelayChoice::Disabled, ..NetConfig::default() };
        let mut phone = Phone::new(seed[0], seed[1], net(), &[EMAIL, session]).await;
        let other = Phone::new(seed[0].wrapping_add(1), seed[1], net(), &[]).await;
        let _api = answers(WORDS);
        let way = given.way.as_str();

        let (package, version) = given.older.as_ref().map_or((&given.package, &given.version), |(package, version)| (package, version));
        step(&format!("1. Install {version}, open it"), 300);
        check("nothing of ours is there before", !app().exists() && !runner().exists() && !service_file().exists() && !data.exists())?;
        std::fs::create_dir_all(data).unwrap();
        std::fs::write(data.join("settings.json"), "{\"cliAutoUpdate\": false}\n").unwrap();
        installs(package)?;
        app_opens(&given.env)?;
        let said = asks(runner().to_str().unwrap(), &["version"]).1;
        check(&format!("the app brought its program: {said}"), said.ends_with(version.as_str()))?;

        step("2. Scan, connect, sign in, a question and its answer", 420);
        app_ends()?;
        let mut tray = Tray::start(&runner(), &[], &given.env)?;
        let computer = tray.scan(data, server, session, &mut phone, &other).await?;
        tray.press(json!({"do": "later"}));
        std::thread::sleep(Duration::from_secs(1));
        tray.ends()?;
        app_opens(&given.env)?;
        // The app sees the pairing and asks to open at sign-in.
        std::thread::sleep(Duration::from_secs(10));
        still_paired(&phone, &other, computer, data).await?;
        check("the phone picks Claude", phone.say(computer, Say::AgentUse { who: "claude".into(), account: None, model: None }).await)?;
        std::thread::sleep(Duration::from_secs(3));
        shows_a_button(&phone, &other, computer, data).await?;
        check("the phone gets an answer", answered(&mut phone, &other, computer, data).await)?;
        say(format!("the service: {}", system()));

        if given.older.is_some() {
            step(&format!("2b. {} over it", given.version), 900);
            updates(given, &mut phone, &other, computer, data).await?;
        }

        step("3. Remove it", 420);
        if matches!(way, "steps" | "connected") {
            app_ends()?;
            let mut tray = Tray::start(&runner(), &[], &given.env)?;
            if way == "steps" {
                let id = until("the phone in Settings", 60, || {
                    let rows = tray.shows()["settings"]["connected"].as_array().cloned().unwrap_or_default();
                    rows.iter().find(|row| row["what"] == "phone").map(|row| row["id"].clone())
                })?;
                tray.press(json!({"do": "connected", "what": "phone", "id": id}));
                until("the question whether to disconnect", 30, || (tray.shows()["setup"]["screen"] == "disconnect").then_some(()))?;
                let from = Instant::now();
                tray.press(json!({"do": "disconnect", "signOut": false}));
                until("the phone is disconnected", 120, || {
                    let shows = tray.shows();
                    (shows["setup"].is_null() && shows["settings"]["paired"] == false).then_some(())
                })
                .map_err(|err| format!("{err}; it shows {}", tray.shows()["setup"]))?;
                say(format!("disconnected after {:.1?}", from.elapsed()));
            }
            until("the switch \"Run in the background\" is shown", 60, || (tray.shows()["settings"]["hasBackground"] == true).then_some(()))?;
            tray.press(json!({"do": "set", "key": "background", "value": false}));
            until("the switch is off", 30, || (tray.shows()["settings"]["background"] == false).then_some(()))?;
            say(format!("the switch is off; the service: {}", system()));
            tray.ends()?;
            // The app itself sees it, and no longer opens at sign-in.
            app_opens(&given.env)?;
            std::thread::sleep(Duration::from_secs(10));
        }
        if way != "running" {
            app_ends()?;
            let mut tray = Tray::start(&runner(), &["--pages", "--hidden", "--opened"], &given.env)?;
            until("the runner's half is up", 60, || (!tray.shows().is_null()).then_some(()))?;
            tray.press(json!({"do": "quit"}));
            tray.ends()?;
            say("ARC was quit");
        }
        removes()?;

        let quiet = matches!(way, "steps" | "connected");
        step("4. What is left", 700);
        // The worker ends first, the service itself some seconds later.
        let from = Instant::now();
        let ended = until("the service ends", 60, || (!ours().iter().any(|(_, line)| line.contains(" daemon"))).then(|| from.elapsed()));
        say(ended.map_or("the service still runs a minute after the app went".into(), |took| format!("the service had ended {took:.1?} after the app went")));
        looks("right away", quiet, &mut phone, &other, computer, data).await?;
        std::thread::sleep(Duration::from_secs(60));
        looks("a minute later", quiet, &mut phone, &other, computer, data).await?;

        step("5. After signing out and in", 600);
        signs_in_again(&given.env)?;
        std::thread::sleep(Duration::from_secs(60));
        looks("a minute after the sign-in", quiet, &mut phone, &other, computer, data).await?;
        say(format!("the account is {}", if signed_in(data) { "still signed in" } else { "signed out" }));
        if !MAC {
            say(format!("the start at sign-in ({AUTOSTART}) is {}", if Path::new(AUTOSTART).exists() { "there" } else { "gone" }));
            say(asks("loginctl", &["show-user", &uid(), "-p", "Linger"]).1);
        }
        what_stays(data);
        Ok(())
    }

    /// The service gets the stand-in from its service manager, also after a
    /// new sign-in.
    fn service_env(env: &[(&'static str, String)]) -> Res {
        if MAC {
            return env.iter().try_for_each(|(name, value)| does("launchctl", &["setenv", name, value]));
        }
        let dir = home().join(".config/environment.d");
        let text: String = env.iter().map(|(name, value)| format!("{name}={value}\n")).collect();
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("50-stand-in.conf"), text)).map_err(|err| format!("environment.d: {err}"))?;
        does("systemctl", &["--user", "daemon-reload"])?;
        let has = asks("systemctl", &["--user", "show-environment"]).1;
        check("the service manager has the stand-in's address", env.iter().all(|(name, value)| has.contains(&format!("{name}={value}"))))
    }

    pub async fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let (way, package, version, out, older) = match args.as_slice() {
            [way, package, version, out] => (way, package, version, out, None),
            [way, package, version, out, older, old] => (way, package, version, out, Some((older.clone(), old.clone()))),
            _ => {
                eprintln!("arc_removed steps|running|quit|connected <ARC.dmg | ARC-x86_64.deb> <version> <out dir> [<older package> <older version>]");
                std::process::exit(2);
            }
        };
        if !matches!(way.as_str(), "steps" | "running" | "quit" | "connected") {
            eprintln!("no such way: {way}");
            std::process::exit(2);
        }
        if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted") {
            eprintln!("only on GitHub's own machines: this installs and removes ARC for the person who runs it");
            std::process::exit(2);
        }
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        watch(out.clone(), || ours().iter().map(|one| format!("{one:?}")).collect());
        let (address, server) = rig::serve();
        let session = server.lock().unwrap().sign_up(EMAIL);
        let env = vec![("EXP_INSTANCE", address), ("EXP_DIAGNOSTICS", "0".to_string()), ("RUST_LOG", "info,zbus=warn,tracing=warn".to_string())];
        let data = api::default_data_dir();
        let given = Given { way: way.clone(), package: package.clone(), version: version.clone(), older, env };
        let went = tokio::spawn(async move {
            let went = match service_env(&given.env) {
                Ok(()) => run(&given, &data, &server, &session).await,
                Err(err) => Err(err),
            };
            if went.is_err() {
                for one in ours() {
                    println!("  runs: {one:?}");
                }
            }
            println!("asked for and not there: {:?}", server.lock().unwrap().unknown);
            went
        })
        .await;
        let failed = match went {
            Ok(Ok(())) => None,
            Ok(Err(err)) => Some(err),
            Err(err) => Some(format!("the test itself: {err}")),
        };
        say(failed.as_ref().map_or("The run went through.".into(), |err| format!("FAILED: {err}")));
        report(&out);
        std::process::exit(i32::from(failed.is_some()));
    }
}

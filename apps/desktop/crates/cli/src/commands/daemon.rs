//! `exponential daemon` — register this machine as a persistent per-user
//! device and run the sessions queued for it. The loop itself is
//! [`runner::daemon`] (#EXP-2749: one library, shared with the desktop
//! app); this command parses its flags and manages the systemd user unit
//! (Linux) / launchd agent (macOS) / sign-in launcher (Windows,
//! `runner_service`): `daemon install|uninstall|status`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _};

use runner::background;

use super::{reject_unknown_flags, take_flag, take_value, CommandResult};
use crate::{context, registry};

pub use runner::daemon::{daemon_pid, install_signal_handler, shutdown_requested, viewer_socket};

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

pub fn run(args: &[String]) -> CommandResult {
    match args.first().map(String::as_str) {
        Some("install") => install(&args[1..]),
        Some("uninstall") => uninstall(&args[1..]),
        Some("status") => status(&args[1..]),
        _ => run_daemon(args),
    }
}

fn run_daemon(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    let label_flag = take_value(&mut args, "--label");
    // #EXP-2751: one backend's worker, as the machine's host started it.
    let backend = take_value(&mut args, "--backend");
    // Always runs in the foreground — systemd/launchd own daemonization.
    let _ = take_flag(&mut args, "--foreground");
    // Read off the command line by `runner::self_update::exec_self`.
    let _ = take_flag(&mut args, runner_service::SUPERVISED_FLAG);
    reject_unknown_flags(&args)?;
    let kinds = super::backends::kinds();
    // #AOS-2: the Agent page pairs an ARC through the tray's pairing.
    #[cfg(unix)]
    runner::pages::set_arc_pairing(std::sync::Arc::new(super::tray::PagesArc::default()));
    match backend {
        Some(id) => runner::machine::worker(&kinds, &id, label_flag),
        // #EXP-2751: the machine's backends as `backends.json` lists them,
        // and (#AOS-1) the local backend every machine runs.
        None => {
            // #EXP-2807: an older, separate arcd moves in by itself.
            super::arc_migrate::watch(&context::data_dir());
            runner::machine::host(&kinds, label_flag)
        }
    }
}

// ---------------------------------------------------------------------------
// Service management
// ---------------------------------------------------------------------------

/// EXP-1099: where the service manager appends the daemon's stdout/stderr.
fn service_log_path(data_dir: &std::path::Path) -> PathBuf {
    coding::logging::logs_dir(data_dir).join("daemon-service.log")
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn service_exec() -> anyhow::Result<PathBuf> {
    super::update::running_exe().context("resolve the exponential binary path")
}

/// The launchd agent / systemd user unit is ONE per user and runs the
/// daemon on the DEFAULT data dir (its invocation carries no
/// `EXP_DATA_DIR`). Under an override, installing, restarting or removing it
/// would act on a daemon that belongs to a different data dir — refused; a
/// daemon for the override runs in the foreground (`exponential daemon`),
/// keyed on that dir's own pidfile and socket.
pub fn service_guard(data_dir_override: Option<&std::path::Path>, action: &str) -> anyhow::Result<()> {
    match data_dir_override {
        Some(dir) => bail!(
            "`exponential {action}` manages the per-user daemon service, which runs on the default data dir, \
             but EXP_DATA_DIR={} is set. Unset EXP_DATA_DIR, or run `exponential daemon` in the foreground \
             for this data dir.",
            dir.display()
        ),
        None => Ok(()),
    }
}

fn install(args: &[String]) -> CommandResult {
    service_guard(api::data_dir_override().as_deref(), "daemon install")?;
    let mut args = args.to_vec();
    // `--label` bakes the machine name into the service invocation.
    let label = take_value(&mut args, "--label").filter(|value| !value.is_empty());
    // #EXP-2931: eDE's login makes sure of the service, it never turns "Run
    // in the background" back on: an installed one that is off only starts,
    // and one that was removed comes back off.
    let unless_off = take_flag(&mut args, "--unless-off");
    reject_unknown_flags(&args)?;
    if unless_off && background::is_on() == Some(false) {
        background::start()?;
        return report_started(&context::data_dir(), None);
    }
    // Only the installed service writes this log.
    let removed = unless_off && !service_installed() && service_log_path(&context::data_dir()).exists();
    let replaced = install_service(label, !removed)?;
    report_started(&context::data_dir(), replaced)
}

/// #EXP-2939: the desktop app brings this computer's service for `account`:
/// its own program, "Run in the background" off (it runs while the app is
/// open), where the computer has none yet. `true` = the service serves the
/// account from now on, so the app is no device of its own.
pub fn bring(data_dir: &Path, account: &api::Account) -> bool {
    let Some(program) = runner::inside_app::program() else { return false };
    let brought = match background::is_on() {
        Some(on) if runner::inside_app::moved(data_dir, &program) => Some(on),
        Some(_) => None,
        // One that can't run here (no systemd), or a daemon started by hand.
        None if service_installed() || !runner::computer::can_run() || daemon_pid(data_dir).is_some() => return false,
        None => Some(false),
    };
    let served = super::backends::serve(data_dir, account);
    if !matches!(served, Ok(true)) {
        if let Err(err) = served {
            log::warn!("this computer's service: {err:#}");
        }
        return false;
    }
    if let Some(on) = brought {
        log::info!("this computer's service: {} (run in the background: {on})", program.display());
        if let Err(err) = install_service(None, on) {
            log::error!("install this computer's service: {err:#}");
            // Never a second device beside the app.
            if let Err(err) = remove_service() {
                log::warn!("remove it again: {err:#}");
            }
            return false;
        }
    }
    // The app names the device before the service first ran.
    api::device_identity::cli_device_id(data_dir);
    true
}

/// Writes the service and starts it, "Run in the background" at `on`. The
/// answer is the daemon it replaced.
fn install_service(label: Option<String>, on: bool) -> anyhow::Result<Option<u32>> {
    // #AOS-1: no sign-in needed: the local backend runs this computer's
    // agents without one.
    super::backends::prepare_install(&context::data_dir())?;
    let exe = service_exec()?;
    // EXP-1111: a re-install (the installer re-run over a new binary)
    // restarts the running daemon onto it — unless that would kill live
    // agent sessions, which keep the old process until they end.
    let data_dir = context::data_dir();
    let previous = daemon_pid(&data_dir);
    let live = previous
        .map(|pid| registry::sessions_owned_by(&data_dir, pid))
        .unwrap_or(0);
    let keep_running = live > 0;
    // EXP-1099: the service's stdout/stderr go to a file under the data dir
    // (launchd drops them otherwise), so a crash trace survives; the regular
    // log lines are in the rotating `logs/exponential-daemon.log`.
    let service_log = service_log_path(&context::data_dir());
    if let Some(parent) = service_log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    coding::logging::make(&service_log);
    if cfg!(windows) {
        windows::install(&exe, &service_log, label.as_deref(), keep_running, on)?;
        if keep_running {
            println!("{}", keep_running_notice(previous.unwrap_or_default(), live));
        } else {
            println!("{}", if on { "The daemon starts when you sign in from now on." } else { "The daemon runs while the app is open." });
        }
        runner::inside_app::note_program(&data_dir, &exe);
        return Ok(if keep_running { None } else { previous });
    }
    let label_args_plist = label
        .as_deref()
        .map(|label| {
            format!(
                "\n    <string>--label</string>\n    <string>{}</string>",
                label.replace('&', "&amp;").replace('<', "&lt;")
            )
        })
        .unwrap_or_default();
    let label_args_unit = label
        .as_deref()
        .map(|label| format!(" --label \"{}\"", label.replace('"', "\\\"")))
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        let plist_dir = dirs::home_dir()
            .context("resolve home")?
            .join("Library/LaunchAgents");
        std::fs::create_dir_all(&plist_dir)?;
        let plist = plist_dir.join("at.exponential.cli.plist");
        let text = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>at.exponential.cli</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
    <string>daemon</string>
    <string>--foreground</string>{label_args_plist}
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ExitTimeOut</key><integer>100</integer>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#,
                exe = xml_escape(&exe.display().to_string()),
                log = xml_escape(&service_log.display().to_string())
            );
        std::fs::write(&plist, background::plist_with(&text, on).context("the launch agent's switch")?)?;
        println!("Wrote {}", plist.display());
        if keep_running {
            println!("{}", keep_running_notice(previous.unwrap_or_default(), live));
        } else {
            // Unload first (a no-op when it was never loaded): `load` on an
            // already-loaded label fails and would leave the old process.
            let _ = std::process::Command::new(terminal::process::system_tool("launchctl"))
                .args(["unload"])
                .arg(&plist)
                .stderr(std::process::Stdio::null())
                .status();
            let loaded = std::process::Command::new(terminal::process::system_tool("launchctl"))
                .args(["load", "-w"])
                .arg(&plist)
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
            if loaded && !on {
                // Loading starts only what runs in the background.
                background::start()?;
            } else if loaded {
                println!("Daemon loaded — it starts at login from now on.");
            } else if runner::inside_app::version().is_some() {
                bail!("launchctl load {} failed", plist.display());
            } else {
                println!("Load it with: launchctl load -w {}", plist.display());
            }
        }
    } else {
        // EXP-1111: linger FIRST — it also brings up the user manager a
        // headless SSH/provisioning shell may not have yet.
        if on {
            ensure_linger();
        }
        let unit_dir = dirs::config_dir()
            .context("resolve XDG config dir")?
            .join("systemd/user");
        std::fs::create_dir_all(&unit_dir)?;
        let unit = unit_dir.join("exponential-daemon.service");
        std::fs::write(
            &unit,
            format!(
                "[Unit]\nDescription=Exponential remote-start daemon\nAfter=network-online.target\n\n[Service]\n{image}ExecStart={exe} daemon --foreground{label_args_unit}\nRestart=on-failure\nRestartSec=5\nStandardOutput=append:{log}\nStandardError=append:{log}\n\n[Install]\nWantedBy=default.target\n",
                image = appimage_lines(),
                exe = unit_word(&exe),
                log = service_log.display()
            ),
        )?;
        println!("Wrote {}", unit.display());
        let systemctl = |args: &[&str]| {
            std::process::Command::new("systemctl")
                .arg("--user")
                .args(args)
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        };
        let enabled = systemctl(&["daemon-reload"]) && systemctl(&[if on { "enable" } else { "disable" }, "exponential-daemon"]);
        // `restart` starts a stopped unit too, and moves a running one onto
        // the new binary + unit.
        let started = enabled && (keep_running || systemctl(&["restart", "exponential-daemon"]));
        if started {
            let how = if on { "enabled" } else { "started" };
            println!("Daemon {how} (systemd user unit `exponential-daemon`{}).", if on { ", starts at boot" } else { "" });
            if keep_running {
                println!("{}", keep_running_notice(previous.unwrap_or_default(), live));
            }
        } else if runner::inside_app::version().is_some() {
            bail!("systemd did not start exponential-daemon");
        } else {
            println!("Enable it with: systemctl --user daemon-reload && systemctl --user enable --now exponential-daemon");
        }
    }
    runner::inside_app::note_program(&data_dir, &exe);
    Ok(if keep_running { None } else { previous })
}

/// A path as one word of a unit's command line.
fn unit_word(path: &Path) -> String {
    let path = path.display().to_string();
    if path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+@".contains(c)) {
        return path;
    }
    format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$"))
}

/// #EXP-2939: what the desktop app's AppImage needs of its unit: a stop goes
/// to the daemon alone (its mount has to outlive it, and then gets a second to
/// go by itself), and a computer without FUSE unpacks it as it did for the
/// app.
fn appimage_lines() -> String {
    if std::env::var_os("APPIMAGE").is_none() || runner::inside_app::version().is_none() {
        return String::new();
    }
    let unpacked = std::env::var_os("APPDIR").is_some_and(|dir| dir.to_string_lossy().contains("appimage_extracted"));
    format!("KillMode=mixed\nExecStopPost=-/bin/sleep 1\n{}", if unpacked { "Environment=APPIMAGE_EXTRACT_AND_RUN=1\n" } else { "" })
}

/// EXP-1111: say whether it actually came up — the installer's summary
/// and a person at a terminal both need "running", not "unit written".
fn report_started(data_dir: &Path, replaced: Option<u32>) -> CommandResult {
    match wait_for_daemon(data_dir, replaced) {
        Some(pid) if context::load().is_ok() => {
            println!("Daemon running (pid {pid}) — this machine is registered as a device.")
        }
        Some(pid) => println!("Daemon running (pid {pid})."),
        None => println!(
            "The daemon is not running yet — check `exponential daemon status` and {}",
            service_log_path(data_dir).display()
        ),
    }
    Ok(ExitCode::SUCCESS)
}

/// EXP-1111: the daemon keeps its process (live agent sessions) — what to do.
fn keep_running_notice(pid: u32, live: usize) -> String {
    format!(
        "The running daemon (pid {pid}) hosts {live} live session(s), so it was not restarted; it keeps the previous binary until you restart it: {}",
        restart_hint()
    )
}

/// Poll up to 15s for a daemon pid other than `replaced` (the process a
/// restart just stopped). At the deadline any live daemon counts: one
/// started by hand outside the service keeps running, and the service's
/// own instance defers to it.
fn wait_for_daemon(data_dir: &Path, replaced: Option<u32>) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(pid) = daemon_pid(data_dir).filter(|pid| Some(*pid) != replaced) {
            return Some(pid);
        }
        if Instant::now() >= deadline {
            return daemon_pid(data_dir);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The one-line instruction when this process may not enable lingering.
fn linger_hint(user: &str) -> String {
    format!("To keep the daemon running after logout and start it at boot, run once: sudo loginctl enable-linger {user}")
}

/// EXP-1111 (Linux): a systemd USER unit stops with the last login session
/// and never starts at boot unless the user lingers. Enable it when this
/// user may (polkit usually allows it for oneself; `--no-ask-password` keeps
/// a headless install from hanging on a prompt), else print the one line
/// that does it with sudo.
fn ensure_linger() {
    let user = std::env::var("USER")
        .ok()
        .filter(|user| !user.is_empty())
        .or_else(|| {
            std::process::Command::new(terminal::process::system_tool("id"))
                .arg("-un")
                .output()
                .ok()
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .filter(|user| !user.is_empty())
        });
    let Some(user) = user else {
        println!("{}", linger_hint("$USER"));
        return;
    };
    let lingering = match std::process::Command::new("loginctl")
        .args(["show-user", &user, "--property=Linger", "--value"])
        .stderr(std::process::Stdio::null())
        .output()
    {
        Ok(output) => String::from_utf8_lossy(&output.stdout).trim() == "yes",
        Err(_) => {
            println!("No loginctl on this machine: the daemon runs while you are logged in.");
            return;
        }
    };
    if lingering {
        return;
    }
    let enabled = std::process::Command::new("loginctl")
        .args(["--no-ask-password", "enable-linger", &user])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if enabled {
        println!("Enabled lingering for {user}: the daemon keeps running after logout and starts at boot.");
    } else {
        println!("{}", linger_hint(&user));
    }
}

fn uninstall(args: &[String]) -> CommandResult {
    reject_unknown_flags(args)?;
    remove_service()?;
    Ok(ExitCode::SUCCESS)
}

pub use runner::computer::service_installed;

/// EXP-641: restart the installed service so a daemon it supervises picks up
/// a freshly installed binary (`exponential update` swaps the file; the
/// running process keeps the old inode until it re-execs). `Ok(false)` when
/// no service is installed — the caller tells the user to restart by hand.
pub fn restart_service() -> anyhow::Result<bool> {
    // Under EXP_DATA_DIR the installed service is another data dir's daemon:
    // never restart it (the caller prints the restart-it-yourself line).
    if api::data_dir_override().is_some() {
        return Ok(false);
    }
    if cfg!(windows) {
        return windows::restart();
    }
    if cfg!(target_os = "macos") {
        let plist = dirs::home_dir()
            .context("resolve home")?
            .join("Library/LaunchAgents/at.exponential.cli.plist");
        if !plist.exists() {
            return Ok(false);
        }
        // `kickstart -k` restarts a loaded launchd service in place.
        let target = format!("{}/at.exponential.cli", launchd_domain());
        let status = std::process::Command::new(terminal::process::system_tool("launchctl"))
            .args(["kickstart", "-k", &target])
            .status()
            .context("run launchctl kickstart")?;
        if !status.success() {
            bail!("launchctl kickstart -k {target} exited with {status}");
        }
        Ok(true)
    } else {
        let unit = dirs::config_dir()
            .context("resolve XDG config dir")?
            .join("systemd/user/exponential-daemon.service");
        if !unit.exists() {
            return Ok(false);
        }
        let status = std::process::Command::new("systemctl")
            .args(["--user", "restart", "exponential-daemon"])
            .status()
            .context("run systemctl --user restart")?;
        if !status.success() {
            bail!("systemctl --user restart exponential-daemon exited with {status}");
        }
        Ok(true)
    }
}

pub use runner::background::launchd_domain;

/// The manual restart command for this platform's service (printed when
/// [`restart_service`] cannot do it).
pub fn restart_hint() -> &'static str {
    if cfg!(windows) {
        "exponential daemon install"
    } else if cfg!(target_os = "macos") {
        "launchctl kickstart -k gui/$(id -u)/at.exponential.cli"
    } else {
        "systemctl --user restart exponential-daemon"
    }
}

/// Stop and remove the launchd agent / systemd user unit. Shared with the
/// top-level `uninstall`, which removes the service before the binary.
pub fn remove_service() -> anyhow::Result<()> {
    service_guard(api::data_dir_override().as_deref(), "daemon uninstall")?;
    runner::app_start::follow(false);
    if cfg!(windows) {
        return windows::remove();
    }
    if cfg!(target_os = "macos") {
        let plist = dirs::home_dir()
            .context("resolve home")?
            .join("Library/LaunchAgents/at.exponential.cli.plist");
        let _ = std::process::Command::new(terminal::process::system_tool("launchctl"))
            .args(["unload", "-w"])
            .arg(&plist)
            .status();
        if plist.exists() {
            std::fs::remove_file(&plist)?;
            println!("Removed {}", plist.display());
        } else {
            println!("No launch agent installed.");
        }
    } else {
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "disable", "--now", "exponential-daemon"])
            .status();
        let unit = dirs::config_dir()
            .context("resolve XDG config dir")?
            .join("systemd/user/exponential-daemon.service");
        if unit.exists() {
            std::fs::remove_file(&unit)?;
            println!("Removed {}", unit.display());
        } else {
            println!("No systemd unit installed.");
        }
    }
    Ok(())
}

#[cfg(windows)]
pub use windows::remove_beside;

/// #EXP-2808: the per-user service on Windows: a value under the user's Run
/// key starts `exponential-service.exe` at sign-in, and that keeps the
/// daemon running ([`runner_service`]). No administrator is needed.
#[cfg(windows)]
mod windows {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use anyhow::{bail, Context as _};
    use runner_service::win;

    use crate::context;

    /// The Run value as installed.
    pub use runner::computer::run_entry as installed;
    use runner::computer::{RUN_KEY, RUN_VALUE};

    /// The daemon's own quit sweep takes up to 80 s.
    const STOP_WAIT: Duration = Duration::from_secs(100);

    fn reg(args: &[&str]) -> anyhow::Result<std::process::Output> {
        terminal::process::background_command(terminal::process::system_tool("reg")).args(args).output().context("run reg")
    }

    /// The Run value: every part quoted (a path never holds a quote).
    pub fn command_line(launcher: &Path, log: &Path, args: &[String]) -> String {
        let quoted = |part: &str| format!("\"{}\"", part.replace('"', ""));
        std::iter::once(quoted(&launcher.to_string_lossy()))
            .chain(win::own_arg(launcher).map(quoted))
            .chain([quoted(&log.to_string_lossy())])
            .chain(args.iter().map(|arg| quoted(arg)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn install(exe: &Path, log: &Path, label: Option<&str>, keep_running: bool, on: bool) -> anyhow::Result<()> {
        // The desktop app is its own launcher.
        let inside_app = runner::inside_app::version().is_some();
        let launcher = if inside_app { exe.to_path_buf() } else { exe.with_file_name(runner_service::EXE) };
        if !launcher.exists() {
            bail!("{} is missing: run the installer again", launcher.display());
        }
        let args: Vec<String> = label.into_iter().flat_map(|label| ["--label".to_string(), label.to_string()]).collect();
        let line = command_line(&launcher, log, &args);
        let added = reg(&["add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &line, "/f"])?;
        if !added.status.success() {
            bail!("start at sign-in: {}", String::from_utf8_lossy(&added.stderr).trim());
        }
        runner::background::approve(on)?;
        if keep_running {
            return Ok(());
        }
        stop()?;
        win::start_service(&launcher, log, &args).with_context(|| format!("start {}", launcher.display()))
    }

    /// Ends every launcher and the daemon, whoever started it, and waits. A
    /// launcher that waited for the first one's place is asked as well.
    fn stop() -> anyhow::Result<()> {
        let data_dir = context::data_dir();
        let until = Instant::now() + STOP_WAIT;
        loop {
            let service = win::stop_service();
            let daemon = super::daemon_pid(&data_dir);
            match daemon {
                Some(pid) if !service => drop(win::request_stop(pid)),
                None if !win::launcher_runs() => break,
                _ => {}
            }
            if Instant::now() >= until {
                match daemon {
                    Some(pid) => bail!("the running daemon (pid {pid}) does not stop"),
                    None => bail!("the service does not stop"),
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }

    pub fn restart() -> anyhow::Result<bool> {
        if installed().is_none() {
            return Ok(false);
        }
        let (launcher, log, args) =
            runner::computer::run_command().context("the start entry is damaged: run `exponential daemon install`")?;
        stop()?;
        win::start_service(&launcher, &log, &args).with_context(|| format!("start {}", launcher.display()))?;
        Ok(true)
    }

    pub fn remove() -> anyhow::Result<()> {
        if installed().is_some() {
            let removed = reg(&["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])?;
            if !removed.status.success() {
                bail!("remove the start entry: {}", String::from_utf8_lossy(&removed.stderr).trim());
            }
            stop()?;
            println!("The daemon no longer starts when you sign in.");
        } else {
            println!("No service installed.");
        }
        Ok(())
    }

    /// The installer's other files beside `exe` (`exponential uninstall`).
    pub fn remove_beside(exe: &Path) {
        let mut names = vec![runner_service::EXE, "arcd.cmd"];
        if exe.parent().is_some_and(is_installers) {
            // Microsoft's, which ARC's installer brings for the speech
            // (arc.nsi). In any other folder they may be another program's.
            names.extend(["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll", "vcomp140.dll"]);
        }
        for name in names {
            let path = exe.with_file_name(name);
            if path.exists() {
                if let Err(err) = std::fs::remove_file(&path) {
                    println!("Delete {} yourself: {err}", path.display());
                }
            }
        }
    }

    /// Whether `dir` is where ARC-Setup.exe installs, which holds only ours.
    fn is_installers(dir: &Path) -> bool {
        let Some(installs) = dirs::data_local_dir().map(|local| local.join(r"Programs\Exponential CLI")) else { return false };
        matches!((dir.canonicalize(), installs.canonicalize()), (Ok(dir), Ok(installs)) if dir == installs)
    }

    #[cfg(test)]
    mod tests {
        /// `EXP_INSTALL_DIR`, or a download started from a shared folder.
        #[test]
        fn another_folders_runtime_files_stay() {
            let dir = std::env::temp_dir().join(format!("exp-beside-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            for name in ["arcd.cmd", "vcruntime140.dll"] {
                std::fs::write(dir.join(name), "").unwrap();
            }
            super::remove_beside(&dir.join("exponential.exe"));
            assert!(!dir.join("arcd.cmd").exists() && dir.join("vcruntime140.dll").exists());
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn the_start_entry_reads_back_as_written() {
            let line = super::command_line(
                r"C:\Users\A B\exponential-service.exe".as_ref(),
                r"C:\logs\d.log".as_ref(),
                &["--label".into(), "Anna's PC".into()],
            );
            let parts: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
            assert_eq!(parts, [r"C:\Users\A B\exponential-service.exe", r"C:\logs\d.log", "--label", "Anna's PC"]);
        }
    }
}

/// Never called: every use is behind `cfg!(windows)`.
#[cfg(not(windows))]
mod windows {
    use std::path::Path;

    pub fn install(_: &Path, _: &Path, _: Option<&str>, _: bool, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    pub fn restart() -> anyhow::Result<bool> {
        Ok(false)
    }
    pub fn remove() -> anyhow::Result<()> {
        Ok(())
    }
}

fn status(args: &[String]) -> CommandResult {
    reject_unknown_flags(args)?;
    let data_dir = context::data_dir();
    match daemon_pid(&data_dir) {
        Some(pid) => {
            println!("Daemon running (pid {pid}).");
            Ok(ExitCode::SUCCESS)
        }
        None => {
            println!("Daemon not running.");
            println!("{}", super::account::NOT_REGISTERED_HINT);
            Ok(ExitCode::FAILURE)
        }
    }
}

/// #EXP-1821: the pickup's reads replayed over a COPY of a daemon's store,
/// reporting the process's resident memory — the before/after measure of
/// the idle daemon (run one mode per process: `--release`, `--ignored`).
/// `EXP_PROBE_MODE=all` is the old pass (every message and event, each
/// pass), `scoped` the current one; `EXP_PROBE_TRIM=0` skips the allocator
/// tuning.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_one_word_of_the_unit() {
        assert_eq!(unit_word("/home/a/.local/bin/exponential".as_ref()), "/home/a/.local/bin/exponential");
        assert_eq!(unit_word("/home/a/My Apps/100%.AppImage".as_ref()), "\"/home/a/My Apps/100%%.AppImage\"");
    }

    /// The per-user service belongs to the default data dir: an
    /// `EXP_DATA_DIR` override never installs, restarts or removes it.
    #[test]
    fn service_commands_refuse_an_overridden_data_dir() {
        assert!(service_guard(None, "daemon install").is_ok());
        let err = service_guard(Some(std::path::Path::new("/tmp/x")), "daemon install").unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("EXP_DATA_DIR=/tmp/x"), "{text}");
        assert!(text.contains("exponential daemon install"), "{text}");
    }
}

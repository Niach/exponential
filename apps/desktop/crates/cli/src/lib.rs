//! `exponential` — the headless CLI + daemon (EXP-403).
//!
//! One binary, the desktop's crates underneath: the SAME launcher
//! (`coding::prepare_with_hooks`), the same three agents on a real PTY
//! (`terminal` core — agents run as interactive TUIs, never `-p` print
//! mode), and the same steer publisher/activity machinery, so a session
//! started here is steerable from the web exactly like a desktop session.
//! `daemon` registers this machine as a persistent per-user device
//! (`devices.register`, kind `server`) and runs the sessions queued for it
//! (EXP-1292: picked up off its `sessions` / `messages` shapes).

pub mod commands;
mod term;

// #EXP-2749: the host loop and what it runs live in the runner library;
// the commands reach them under their old paths.
use runner::{context, launch, members, prefs, registry, session_host, space};
pub use runner::cli_version;

use std::process::ExitCode;


/// The CLI's stderr line (`[info] message`), the terminal half of the
/// logger.
fn print_stderr(record: &log::Record) {
    eprintln!("[{}] {}", record.level().as_str().to_lowercase(), record.args());
}

/// EXP-1099: stderr (as before) PLUS the rotating file under
/// `{data_dir}/logs/` — `exponential-daemon.log` for the daemon itself,
/// `exponential-cli.log` for every other command (the desktop app owns
/// `exponential.log` in the same shared data dir; one writer per file keeps
/// rotation race-free). A daemon under launchd/systemd (stderr not a
/// terminal) echoes only warnings and errors to stderr — the service log
/// file then holds crash traces, not a second copy of every line.
fn install_logger(command: &str, rest: &[String]) {
    use std::io::IsTerminal as _;
    let level = coding::logging::level_from_env();
    let in_space = space::is_space_command(command);
    let is_daemon = in_space || command == "daemon"
        && !matches!(
            rest.first().map(String::as_str),
            Some("install" | "uninstall" | "status")
        );
    // #EXP-2751: a backend's worker under the host logs apart from it (the
    // root backend's worker shares the host's data dir; one writer a file).
    let is_worker = is_daemon && rest.iter().any(|arg| arg == "--backend" || arg.starts_with("--backend="));
    let file_name = if is_worker {
        "exponential-worker.log"
    } else if is_daemon {
        "exponential-daemon.log"
    } else {
        "exponential-cli.log"
    };
    let stderr_min = if is_daemon && !std::io::stderr().is_terminal() {
        log::LevelFilter::Warn
    } else {
        log::LevelFilter::Trace
    };
    let logger = coding::logging::ExpLogger::new(level)
        .with_file(&context::data_dir(), file_name)
        .with_stderr(print_stderr, stderr_min)
        .with_tap(observability::log_tap);
    if let Some(logger) = coding::logging::install(logger) {
        // File only: an interactive command must not print a banner.
        logger.file_only(
            log::Level::Info,
            "exponential",
            format_args!(
                "exponential {} `{command}` started (pid {})",
                cli_version(),
                std::process::id()
            ),
        );
    }
    coding::logging::install_panic_hook();
    // #LOGS-2: from the cached server config (no network here); the daemon
    // connects once it knows its account. Off unless the server and the
    // person (`exponential diagnostics`, `EXP_DIAGNOSTICS=0`) both say on.
    // #EXP-2161: a member's space sends no diagnostics of its own.
    if in_space {
        return;
    }
    observability::init(observability::Setup {
        product: if runner::inside_app::version().is_some() { observability::Product::Desktop } else { observability::Product::Cli },
        version: cli_version().to_string(),
        data_dir: context::data_dir(),
        http: || api::http::shared().ok(),
        // #ERR-12: the long-running daemon only (a monitor per one-shot
        // command would cost more than it catches).
        native_crashes: is_daemon,
    });
}

const USAGE: &str = "\
exponential — Exponential from your terminal

Usage: exponential <command> [options]

Commands:
  login [--instance <url>] [--install-token <t>] [--no-browser]
                                          Sign in (device code, approved in any browser)
  logout                                  Sign out and drop local credentials
  whoami                                  Show the signed-in account
  status                                  Account + device + daemon + tooling summary
  doctor                                  Check git and the agent CLIs
  code <ISSUE> [options]                  Start a session on an issue
  run <prompt> [options]                  Run a team's saved prompt
  devices [--team <team-id>]              Your devices: online, agents, running sessions, team sets
  devices share|unshare <device> <team> [--ci]
                                          Share a device's sessions (or with --ci its CI) with a team
  sessions [--device <d>] [--status <s>] [--agents]
                                          Sessions, newest first
  sessions show|log|message|stop|end <id> Inspect, tail (--follow), message, interrupt or end one
  agents [list|message|new]               Your teams' agents: message one, start a new conversation
  repo add <team>/<name> [--create] [--remote <name>]
                                          Add a team's hosted repository as this git repo's remote
  members                                 Members whose Assistant runs on this server: state, approval code
  mcp serve                               MCP server (stdio) for your own clients: end-to-end encrypted
                                          through the daemon or desktop app on this machine
  mcp list|connect|set-secret|disconnect  Team MCP servers + your connection to each
  models import|list|remove|generate      UI generation models on this machine (private: your devices only)
  motion import|compile|decompile|check|render <file>
                                          Motion: convert, validate and preview animations
  bundle <package.app.json> --icon <svg> --config <bundle.toml> --target <list>
                                          Export an app to native binaries (macOS, Windows, Linux, Android, iOS, web)
  daemon [--foreground] [--label <name>]  Run the device daemon (runs the sessions queued here)
  daemon install|uninstall|status         Manage the systemd/launchd service
  backends list|add|remove                The backends this machine's daemon runs (several accounts at once)
  local run [--agent claude|codex] <prompt>  A session on this computer's own agents (no account needed)
  arc [pair|agent|voice|doctor|…]         Answer your ARC from this machine (also: `arcd`)
  update [--auto on|off]                  Self-update now, or switch auto-update
  lane ask|state|release|status           The device job queue (lane.sh asks through it)
  computer-use on|off|status              This machine's Computer use switch
  sweep-target [--if-low] [--dry-run] [<dir>]
                                          Delete stale build output from the shared cargo target
  diagnostics [on|off]                    Send diagnostics (errors, performance) to your server
  uninstall [--yes]                       Remove the daemon service and delete this binary
  version                                 Print the CLI version

Options for code/run:
  --agent claude|codex      --model <m>   --effort <e>
  --detach                  (headless; steer it from the web)
  --device <label|id>       start it on ANOTHER device instead (see `devices`);
                            with --account <profile> and --follow (tail it)
Options for run:
  --team <team-id>
  --prompt <text>           (appended to the prompt's body in the session's
                             first message)
Environment:
  EXP_INSTANCE, EXP_TOKEN (API key expu_… from Settings → Security, or a session
  token; non-interactive login), EXP_INSTALL_TOKEN (one-time expi_… token from
  the web's Add device dialog), EXP_ACCOUNT (email or id when several are signed
  in), EXP_DATA_DIR (data dir for accounts, tokens, settings and the daemon;
  default shared with the desktop app), EXP_LOG=debug, EXP_DIAGNOSTICS=0
";

/// `exponential diagnostics [on|off]`: the desktop's "Send diagnostics"
/// switch (`sendDiagnostics` in `{data_dir}/diagnostics.json`, shared).
fn diagnostics(rest: &[String]) -> anyhow::Result<ExitCode> {
    match rest.first().map(String::as_str) {
        Some("on") => observability::set_diagnostics_enabled(true),
        Some("off") => observability::set_diagnostics_enabled(false),
        None => {}
        Some(other) => {
            eprintln!("Unknown option `{other}`: exponential diagnostics [on|off]");
            return Ok(ExitCode::from(2));
        }
    }
    let on = observability::diagnostics_enabled();
    println!("Send diagnostics: {}", if on { "on" } else { "off" });
    Ok(ExitCode::SUCCESS)
}

fn maybe_prompt_auto_update() {
    if !term::stdin_is_tty() {
        return;
    }
    let data_dir = context::data_dir();
    if prefs::auto_update(&data_dir).is_some() {
        return;
    }
    let answer = term::prompt_line("Keep the exponential CLI up to date automatically? [Y/n] ")
        .unwrap_or_default();
    let enabled = !matches!(answer.trim().to_lowercase().as_str(), "n" | "no");
    prefs::set_auto_update(&data_dir, enabled);
    if enabled {
        println!("Auto-update enabled (cliAutoUpdate in settings.json turns it off).");
    } else {
        println!("Auto-update off — `exponential update` updates manually.");
    }
}

/// `exponential`.
pub fn main() -> ExitCode {
    // #EXP-2820: first: the PTY trampoline execs here and never returns.
    coding::run_env::install();
    // #EXP-2181: a CI step's namespace sandbox (`__ci-sandbox`): it unshares
    // namespaces, so before any thread, and it never returns.
    if let Some(code) = ci_runner::sandbox_main() {
        std::process::exit(code);
    }
    // #EXP-2304: an eCode git job's child (`__ecode-job`, this binary
    // re-entered by the runner): it reads the job on stdin and never returns.
    if let Some(code) = ci_runner::ecode_job_main() {
        std::process::exit(code);
    }
    // #EXP-2161: the launcher of a member's space (it forks, so before any
    // thread), and the test inside one.
    member_space::run_if_requested();
    // EXP-2060: first, before any thread: an inherited SIG_IGN of the
    // termination signals becomes a no-op handler, so every git this host
    // runs starts at the defaults through posix_spawn, never a fork of it.
    terminal::process::catch_ignored_signals();
    // #EXP-1616: started AS `git-remote-exp` (the link the daemon installs):
    // git's remote helper for exp:// and nothing else (stdout is git's pipe).
    if git_remote_exp::invoked_as_helper() {
        api::http::init();
        return git_remote_exp::main_with(coding::ecode_helper::helper_auth);
    }
    // #ERR-12: the crash monitor (this binary, `__exp-crash-monitor`) runs
    // and exits here, before anything else starts.
    observability::run_crash_monitor_if_requested();
    // EXP-1287: code mode's script worker (`__codemode-worker`, one
    // child per `exec`): the engine and nothing else, killable by its host.
    if coding::codemode::worker::requested() {
        coding::codemode::worker::run_and_exit();
    }
    // #EXP-1858: the speech worker of a server's calls (`__speech-worker`,
    // one child of the daemon, killable by it): the IDE's, headless.
    if etalk::requested() {
        // #ERR-29: its native crashes reach the daemon's next report
        // (the panics reach the daemon on its stdout, etalk-engine).
        if let Some(data_dir) = etalk::data_dir_arg() {
            observability::watch_helper_crashes(observability::Product::Cli, cli_version(), &data_dir, "speech-worker");
        }
        etalk_engine::run_and_exit();
    }
    // The CLI is its own 426-gated platform: every request must say
    // `cli/<version>`, never ride the desktop's gate. Before any HTTP.
    domain::client_version::set_client_identity("cli", cli_version());
    // ERR-48: the soft open-file limit up to the hard one (macOS: 256).
    api::fd_limit::raise_and_log();
    // The ONE process-wide blocking HTTP client (EXP-304) — main-thread init.
    api::http::init();

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // #EXP-2807: `arcd` is this binary under another name.
    // Windows' `arcd.cmd` (#EXP-2808, install.ps1) says so with `__arcd`.
    let arcd_cmd = args.first().is_some_and(|arg| arg == "__arcd");
    if arcd_cmd || commands::arc::invoked_as_arcd() {
        args = commands::arc::as_arcd(args.split_off(usize::from(arcd_cmd)));
    }
    let command = args.first().map(String::as_str).unwrap_or("");
    let rest = &args[1.min(args.len())..];
    if space::is_space_command(command) {
        api::member_spaces::enter();
    }
    install_logger(command, rest);

    // First interactive run: ask once whether to keep the CLI current
    // automatically (stored as `cliAutoUpdate` in settings.json; the daemon
    // and every later run honor it). Never prompts without a tty.
    if matches!(command, "login" | "code" | "run" | "doctor" | "status" | "whoami" | "daemon") {
        maybe_prompt_auto_update();
    }
    // One-shot commands: a throttled quiet check; a fresh install re-execs
    // this same invocation on the new binary. The daemon runs its own
    // cadence (and the web Update button) inside its loop instead.
    if matches!(command, "login" | "code" | "run" | "doctor" | "status") {
        commands::update::maybe_auto_update_and_reexec();
    }

    if matches!(command, "code" | "run" | "daemon") {
        start_host();
    }

    finish(match command {
        "login" => commands::login::run(rest),
        "logout" => commands::account::logout(rest),
        "whoami" => commands::account::whoami(rest),
        "status" => commands::account::status(rest),
        "doctor" => commands::doctor::run(rest),
        "code" => commands::code::run(rest),
        "computer-use" => commands::computer_use::run(rest),
        "run" => commands::run::run(rest),
        "devices" => commands::devices::run(rest),
        "agents" => commands::agents::run(rest),
        "backends" => commands::backends::run(rest),
        "arc" => commands::arc::run(rest),
        "sessions" => commands::sessions::run(rest),
        "mcp" => commands::mcp::run(rest),
        "members" => commands::members::run(rest),
        "repo" => commands::repo::run(rest),
        "__tray" => commands::tray::run(rest),
        "__space-daemon" => space::daemon(),
        "__space-save" => space::save(),
        "motion" => commands::motion::run(rest),
        "models" => commands::models::run(rest),
        "bundle" => commands::bundle::run(rest),
        "daemon" => commands::daemon::run(rest),
        "local" => commands::local::run(rest),
        "update" => commands::update::run(rest),
        "lane" => commands::lane::run(rest),
        "sweep-target" => commands::sweep_target::run(rest),
        "diagnostics" => diagnostics(rest),
        "uninstall" => commands::uninstall::run(rest),
        "version" | "--version" | "-V" => {
            println!("exponential {}", cli_version());
            Ok(ExitCode::SUCCESS)
        }
        "help" | "--help" | "-h" | "" => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        other => {
            eprintln!("Unknown command `{other}`.\n");
            print!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    })
}

/// EXP-1196: a host learns its Computer use switch at start. It asks the OS
/// for permissions only when the switch is turned on (the daemon's switch
/// watch), never at launch (#EXP-2805).
fn start_host() {
    let data_dir = context::data_dir();
    // #EXP-2818: the plain screen memory files an older desktop app left go
    // on a machine where only this service runs too.
    coding::old_screen_memory::purge(&data_dir);
    let settings = coding::Settings::load(&coding::Settings::default_path(&data_dir));
    // NEW-59: the Work screen the computer hub gates by.
    coding::computer::set_work_display(settings.computer_use_display_id.clone());
    coding::computer::set_switch(settings.computer_use);
}

/// #EXP-2939: the commands the desktop app's program has: `daemon …`, this
/// computer's service as the app brought it, and `logout`, which the service
/// runs to sign an account out ([`runner::machine::sign_out`]).
pub fn app_command(command: &str) -> bool {
    matches!(command, "daemon" | "logout")
}

/// Runs an [`app_command`]. The app's `main` did what every program of ours
/// does first (the worker modes, [`runner::inside_app::enter`]).
pub fn app_main(command: &str, args: &[String]) -> ExitCode {
    // #EXP-2820: it has the app's permissions on macOS, so only its own host
    // names it another data dir (a backend's), never another program.
    let from_host = (command == "logout" || args.iter().any(|arg| arg == "--backend")) && eagent::disclaim::started_by_this_binary();
    if api::data_dir_override().is_some() && !from_host && !cfg!(debug_assertions) {
        eprintln!("exponential: the app's service runs on the default data dir");
        return ExitCode::from(2);
    }
    // ERR-48: the soft open-file limit up to the hard one (macOS: 256).
    api::fd_limit::raise_and_log();
    api::http::init();
    install_logger(command, args);
    if command == "logout" {
        return finish(commands::account::logout(args));
    }
    start_host();
    finish(commands::daemon::run(args))
}

fn finish(result: anyhow::Result<ExitCode>) -> ExitCode {
    observability::flush();
    // #EXP-1892: the log file is written off-thread; land the last lines.
    log::logger().flush();
    match result {
        Ok(code) => code,
        Err(err) => {
            // ApiError::UpgradeRequired anywhere in the chain means the
            // server 426-gated this build — the one error with a fixed fix.
            if err
                .chain()
                .any(|cause| matches!(cause.downcast_ref::<api::ApiError>(), Some(api::ApiError::UpgradeRequired)))
            {
                eprintln!("This version of the exponential CLI is no longer supported by the server.");
                eprintln!("Run `exponential update` and try again.");
            } else {
                eprintln!("error: {err:#}");
            }
            ExitCode::FAILURE
        }
    }
}

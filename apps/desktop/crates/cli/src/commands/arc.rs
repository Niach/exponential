//! `exponential arc …` (#EXP-2807): this machine as the endpoint of the
//! user's ARCs. The ARC backend kind ([`backend_arc::ArcKind`]) runs beside
//! the Exponential accounts under the one daemon; these commands pair it and
//! set it up. No Exponential account is needed.
//!
//! `arcd` is another name of this binary (a link to it): [`as_arcd`] turns
//! `arcd <command>` into the command here.

use std::io::IsTerminal as _;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail};
use backend_arc::here::{Here, Link};
use backend_arc::kind::Settings;
use backend_arc::sign_in::{AgentSignIn, Attempt, Why};
use backend_arc::{accounts, doctor, genui, voice_cli, ArcKind};
use coding::agent_login::LoginProgress;
use coding::CodingAgent;
use runner::agent_login_host::{sign_in_for, Asker, End};
use runner::background::Working;
use runner_core::backends::Registry;

use super::{arc_migrate, reject_unknown_flags, CommandResult};
use crate::context;

/// The name the link to this binary has.
pub const ARCD: &str = "arcd";

/// The commands of `exponential arc` (and of `arcd`, which shares the rest
/// with `exponential`).
const COMMANDS: &[&str] = &["pair", "agent", "voice", "genui", "doctor", "caps", "migrate"];

/// Whether this process was started under the name `arcd`.
pub fn invoked_as_arcd() -> bool {
    std::env::args_os()
        .next()
        .is_some_and(|name| Path::new(&name).file_stem().is_some_and(|stem| stem == ARCD))
}

/// `arcd <args>` as this binary's own command line. What is not ARC's or the
/// service's stays as it is (`arcd daemon`, `arcd backends`, `arcd update`).
pub fn as_arcd(args: Vec<String>) -> Vec<String> {
    let to = |words: &[&str], rest: &[String]| -> Vec<String> {
        words.iter().map(|word| word.to_string()).chain(rest.iter().cloned()).collect()
    };
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => to(&["arc", "help"], &[]),
        Some("install") => to(&["arc", "install"], &args[1..]),
        // Never `exponential uninstall`, which deletes the binary.
        Some("uninstall") => to(&["daemon", "uninstall"], &args[1..]),
        Some(command) if COMMANDS.contains(&command) => to(&["arc"], &args),
        Some(_) => args,
    }
}

/// The ARC kind of this binary.
pub fn kind() -> ArcKind {
    let binary = runner::self_update::BinaryStamp::now();
    let told = Mutex::new(None::<Working>);
    ArcKind {
        speech_exe: runner_core::host::running_exe().ok(),
        stop: Some(Arc::new(runner::daemon::shutdown_requested)),
        renew: Some(Arc::new(move || binary.replaced())),
        working: Some(Arc::new(move |machine_dir, id, works| {
            let mut told = told.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            told.get_or_insert_with(|| Working::new(machine_dir, id)).set(usize::from(works));
        })),
        signed_in: Some(Arc::new(|machine_dir| {
            if let Err(err) = super::backends::prepare_install(machine_dir) {
                log::warn!("arc: the new sign-in isn't run yet: {err:#}");
            }
        })),
        agent_sign_in: Some(Arc::new(AgentSignIns)),
    }
}

/// Claude's and Codex's own sign-in, for the phones of this computer's ARCs.
struct AgentSignIns;

/// What the sign-in's program hears of the phone.
struct Phone<'a>(&'a Attempt<'a>);

impl Asker for Phone<'_> {
    fn page(&self, progress: &LoginProgress) {
        (self.0.page)(progress.url.clone().unwrap_or_default(), progress.code.clone());
    }

    /// A refused one ends the sign-in, and that is what the phone hears.
    fn code(&self, _id: &str, _ok: bool, _message: &str) {}

    fn may(&self) -> bool {
        (self.0.may)()
    }

    fn ends_on_refusal(&self) -> bool {
        true
    }

    fn keeps_time(&self) -> bool {
        true
    }
}

impl AgentSignIn for AgentSignIns {
    fn has(&self, machine_dir: &Path, agent: CodingAgent, account: &str) -> bool {
        coding::agent_profiles::get(machine_dir, agent, account).is_some()
    }

    fn run(&self, attempt: Attempt<'_>) -> Result<(), Why> {
        if api::member_spaces::active() {
            return Err(Why::Failed);
        }
        let stop = attempt.stop.clone();
        sign_in_for(&Phone(&attempt), attempt.machine_dir, attempt.agent, attempt.account, &attempt.codes, stop).map_err(|end| match end {
            End::NotStarted => Why::NotStarted,
            End::Refused => Why::Refused,
            End::Cancelled => Why::Cancelled,
            End::Expired => Why::Expired,
            End::Failed => Why::Failed,
        })
    }
}

/// Whether an answer for an ARC runs in this computer's service.
pub fn answers(data_dir: &Path) -> bool {
    let registry = Registry::load(data_dir).ok().flatten().unwrap_or_default();
    registry.backends.iter().any(|entry| entry.kind == "arc" && runner::background::works(data_dir, &entry.id))
}

/// How long a pairing without a person at the terminal waits for the phone to
/// start signing this computer in, and any for it to finish then.
const PHONE_ASKS: Duration = Duration::from_secs(20);
const PHONE_SIGNS: Duration = Duration::from_secs(150);

/// #EXP-2931: pairing an ARC turns "Run in the background" on, before the
/// phone comes back: only a running service answers it.
pub fn turn_on(data_dir: &Path) {
    if runner::background::is_on() != Some(false) {
        return;
    }
    runner::background::turn_on_if_off();
    let from = Instant::now();
    while runner_core::host::daemon_pid(data_dir).is_none() && from.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// After a pairing in the terminal: which phone is connected as backend `id`
/// and which Exponential account is signed in, each with its way out. For
/// the person at the screen only: the address is in no log.
pub fn say_connected(data_dir: &Path, id: &str) {
    let registry = Registry::load(data_dir).ok().flatten().unwrap_or_default();
    let Some(settings) = registry.get(id).and_then(|entry| Settings::of(entry, data_dir).ok()) else { return };
    for phone in settings.phones() {
        println!("Connected: {}. `exponential backends remove {id}` disconnects it.", phone.name);
    }
    let account = || {
        let accounts = api::accounts::AuthStore::load(data_dir.to_path_buf()).signed_in_accounts();
        accounts.into_iter().find(|account| !account.is_local()).map(|account| account.email)
    };
    let link = || Here::load(settings.store.dir()).link;
    let signs = settings.scanned.is_some() && account().is_none();
    if signs && runner_core::host::daemon_pid(data_dir).is_some() {
        // As long as the phone may; a script isn't kept that long.
        let person = std::io::stdout().is_terminal();
        let mut ends = Instant::now() + if person { backend_arc::link::WINDOW } else { PHONE_ASKS };
        if person {
            println!("Waiting for your phone to sign this computer in to Exponential, up to 10 minutes. Don't need that? Press Ctrl+C: your phone stays connected.");
        }
        let mut asked = false;
        let gone = || backend_arc::kind::disconnected(data_dir, &settings.device);
        while account().is_none() && link() != Some(Link::Failed) && Instant::now() < ends && !gone() {
            if !asked && link() == Some(Link::Confirm) {
                asked = true;
                // It asked in time: it may finish.
                ends = ends.max(Instant::now() + PHONE_SIGNS);
                println!("Your phone signs this computer in to Exponential…");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    if let Some(email) = account() {
        println!("Signed in to Exponential as {email}. `exponential logout` signs out.");
    } else if signs && link() == Some(Link::Failed) {
        println!("That didn't work on your phone. `exponential login` signs in here.");
    }
}

fn usage() -> String {
    format!(
        "\
Your ARC answered by this computer, with your own claude or codex.

Usage: exponential arc <command>   (or: arcd <command>)

  arcd pair [flags]                 pair this computer with your phone
  arcd install                      run at login; brings over an older arcd's pairing
  arcd doctor                       check pairing, agent and speech
  arcd caps                         what this build can do
  arcd voice check                  whether this computer can hear (downloads what that needs)
{}
{}
{}
  arcd migrate [--dry-run] [--now]  move an older arcd's pairing into this runner
  arcd migrate --rollback           put the older arcd back
  arcd daemon | backends | update | uninstall
                                    the machine's runner, shared with `exponential`

pair flags: {}
",
        accounts::USAGE,
        genui::USAGE,
        voice_cli::USAGE,
        backend_arc::kind::USAGE
    )
}

pub fn run(args: &[String]) -> CommandResult {
    let data = context::data_dir();
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => print!("{}", usage()),
        Some("pair") => {
            if let Some(old) = arc_migrate::legacy(&data) {
                bail!(
                    "an older arcd on this computer is paired already ({}): `arcd migrate` brings it over",
                    old.display()
                );
            }
            if !super::tray::view::possible() {
                let (title, line) = super::tray::view::no_voice();
                println!("{title}. {line}");
            }
            let mut add = vec!["add".to_string(), "arc".to_string()];
            add.extend(rest.iter().cloned());
            return super::backends::run(&add);
        }
        Some("install") => return install(&data, rest),
        Some("migrate") => return arc_migrate::run(rest),
        Some("doctor") => return doctor_command(&data),
        Some("caps") => {
            for cap in doctor::caps(true) {
                println!("{cap}");
            }
        }
        Some("agent") => println!("{}", accounts::cli(&data, rest).map_err(|err| anyhow!(err))?),
        Some("genui") => println!("{}", genui::cli(&data, rest).map_err(|err| anyhow!(err))?),
        Some("voice") if rest.first().is_some_and(|what| what == "check") => {
            reject_unknown_flags(&rest[1..])?;
            let heard = super::voice_check::run(runner_core::host::running_exe()?, &data);
            println!("{}", heard.map_err(|why| anyhow!("this computer can't hear: {why}"))?);
        }
        Some("voice") => {
            let exe = runner_core::host::running_exe()?;
            let speak = |preview: &voice_cli::Preview| voice_cli::preview_with_worker(exe.clone(), preview);
            println!("{}", voice_cli::cli(&data, rest, Some(&speak)).map_err(|err| anyhow!(err))?);
        }
        Some(other) => {
            eprintln!("Unknown command `{other}`.\n");
            print!("{}", usage());
            return Ok(ExitCode::from(2));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// `arcd install`: an older arcd's pairing first, then the one service.
fn install(data: &Path, args: &[String]) -> CommandResult {
    reject_unknown_flags(args)?;
    if arc_migrate::legacy(data).is_some() {
        // It starts the service itself.
        return arc_migrate::run(&[]);
    }
    super::daemon::run(&["install".to_string()])
}

fn doctor_command(data: &Path) -> CommandResult {
    let registry = Registry::load(data).map_err(|err| anyhow!(err))?.unwrap_or_default();
    println!("arcd {} ({})", crate::cli_version(), data.display());
    match runner_core::host::daemon_pid(data) {
        Some(pid) => println!("  ok   daemon       running (pid {pid})"),
        None => println!("  ??   daemon       not running (`arcd install`)"),
    }
    let mut failed = false;
    let mut paired = false;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    for entry in registry.backends.iter().filter(|entry| entry.kind == "arc") {
        paired = true;
        println!("{}:", entry.id);
        for check in doctor::backend(entry, data, true, now) {
            failed |= check.ok == Some(false);
            println!("  {}", check.line());
        }
    }
    if !paired {
        failed = true;
        match arc_migrate::legacy(data) {
            Some(old) => println!("  FAIL pairing      an older arcd has it ({}): `arcd migrate`", old.display()),
            None => println!("  FAIL pairing      none (`arcd pair`)"),
        }
    }
    println!("genUI:");
    for line in genui::status(data).lines() {
        println!("  {line}");
    }
    Ok(ExitCode::from(u8::from(failed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arcd(line: &str) -> String {
        as_arcd(line.split_whitespace().map(str::to_string).collect()).join(" ")
    }

    /// What closing the app and `exponential update` wait for. Only a
    /// process named `exponential` counts, so this looks at the file.
    #[test]
    fn an_answer_shows_while_it_runs() {
        let dir = std::env::temp_dir().join(format!("exp-arc-answers-{}", std::process::id()));
        let kind = kind();
        let tell = kind.working.as_ref().unwrap();
        let file = dir.join("working/arc");
        tell(&dir, "arc", false);
        assert!(!file.exists());
        tell(&dir, "arc", true);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{} 1", std::process::id()));
        tell(&dir, "arc", false);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arcds_commands_are_this_binarys() {
        assert_eq!(arcd(""), "arc help");
        assert_eq!(arcd("pair --name desk"), "arc pair --name desk");
        assert_eq!(arcd("agent use claude work opus"), "arc agent use claude work opus");
        assert_eq!(arcd("doctor"), "arc doctor");
        assert_eq!(arcd("daemon --backend arc"), "daemon --backend arc");
        assert_eq!(arcd("backends list"), "backends list");
        assert_eq!(arcd("update"), "update");
        assert_eq!(arcd("--version"), "--version");
        assert_eq!(arcd("install"), "arc install");
        // `exponential uninstall` would delete the binary.
        assert_eq!(arcd("uninstall"), "daemon uninstall");
    }
}

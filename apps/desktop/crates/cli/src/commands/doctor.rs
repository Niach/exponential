//! `exponential doctor` — THE device readiness block (EXP-1196/1218/1219,
//! `packages/domain-contract/fixtures/device-doctor.json`) as text: the same
//! rows every client renders from the `doctor` blob this machine sends,
//! built by `coding::device_doctor`. `status` and `login` print the same
//! block through [`render_block`].
//!
//! Exit code is non-zero when nothing can run: git is not ok, or NO agent is
//! runnable (`device_doctor::runnable_agents`). One agent is enough — a
//! blocked default agent beside a runnable one never fails the doctor.
//!
//! EXP-755/EXP-849: this command is the ONE deep pass (the codex handshake
//! below). Every other caller runs the plain doctor.

use std::path::Path;
use std::process::ExitCode;

use coding::device_doctor::{
    self, DeviceDoctor, DoctorAction, DoctorGroup, DoctorItem, DoctorState, KEY_AGENT_SPACE,
    KEY_COMPUTER_USE, KEY_GIT,
};
use coding::doctor::ToolCheck;
use coding::CodingAgent;

use super::{reject_unknown_flags, CommandResult};
use crate::context;

pub fn run(args: &[String]) -> CommandResult {
    reject_unknown_flags(args)?;
    let data_dir = context::data_dir();
    let settings = coding::Settings::load(&coding::Settings::default_path(&data_dir));
    let doctor = local_doctor(&settings, &data_dir, true);
    let space_cause = device_doctor::agent_space_cause();
    for line in render_doctor(&doctor, Some(&api::users::hostname()), space_cause.as_deref()) {
        println!("{line}");
    }
    // #EXP-2818: said while a plain screen memory file of an older version
    // is still on disk (the doctor tries to delete it once more first).
    if let Some(line) = coding::old_screen_memory::doctor_line(&data_dir) {
        println!();
        println!("{line}");
    }
    // #FEED-417: a CI runner that takes no job, and why.
    let held = super::account::actions_held(&data_dir, super::daemon::daemon_pid(&data_dir));
    if !held.is_empty() {
        println!();
        for line in held {
            println!("GitHub Actions runner {line}");
        }
    }
    let blocked = nothing_can_run(&doctor);
    if blocked {
        println!();
        println!("Nothing can run a coding session on this device yet.");
    }
    Ok(if blocked { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// The exit rule (pure): git not ok, or no agent runnable. The closing line
/// and the non-zero exit both hang off it.
fn nothing_can_run(doctor: &DeviceDoctor) -> bool {
    let git_ok = doctor
        .items
        .iter()
        .any(|item| item.key == KEY_GIT && item.state == DoctorState::Ok);
    !git_ok || device_doctor::runnable_agents(doctor).is_empty()
}

/// This machine's block. `deep` adds the real codex app-server handshake
/// (only `exponential doctor` pays for it).
pub fn local_doctor(settings: &coding::Settings, data_dir: &Path, deep: bool) -> DeviceDoctor {
    let mut report = coding::run_doctor(settings, data_dir);
    if deep {
        // EXP-746: `run_doctor` also runs on the launch path and inline in
        // the daemon every 5 minutes, so it takes codex's readiness on
        // presence. A hand-typed `exponential doctor` can afford the real
        // handshake.
        deep_probe_codex_acp(settings, &mut report.codex);
    }
    // #EXP-1514: this process asks once: the agent space row reads the
    // desktop's first answer, not an empty cache (a host reads its cache).
    if settings.computer_use {
        let _ = coding::computer::space_offer_settled(std::time::Duration::from_secs(3));
    }
    let mut doctor = device_doctor::current(settings, data_dir, &report);
    // #FEED-192: the key holder lives in the daemon's process, so read its
    // state; with no daemon running there is no holder to report on.
    if super::daemon::daemon_pid(data_dir).is_some() {
        let missing = device_doctor::read_key_holder(data_dir);
        device_doctor::add_key_holder(&mut doctor, missing.is_none(), missing.flatten().as_deref());
    }
    // #EXP-2161: a hand-typed `doctor` starts the test space itself.
    if deep && cfg!(target_os = "linux") {
        if let Ok(exe) = super::update::running_exe() {
            device_doctor::add_member_space(&mut doctor, &member_space::probe(&exe));
            // #EDE-340: and the session sandbox's, so a person reads why.
            device_doctor::add_sandbox(&mut doctor, &member_space::probe_session(&exe));
        }
    }
    doctor
}

fn glyph(state: DoctorState) -> &'static str {
    match state {
        DoctorState::Ok => "✓",
        DoctorState::Action => "!",
        DoctorState::Missing | DoctorState::Off => "–",
        DoctorState::Error => "✗",
    }
}

fn group_header(group: DoctorGroup) -> String {
    match group.tag() {
        Some(tag) => format!("{} ({tag})", group.label()),
        None => group.label().to_string(),
    }
}

/// The concrete fix for an `action`/`error` row, when there is one to type.
fn fix_hint(item: &DoctorItem) -> Option<String> {
    let agent = CodingAgent::parse(&item.key);
    let hint = match (item.action?, agent) {
        // EXP-1232: Codex is a managed download — its Update re-fetches the
        // pinned build and its Sign in fetches first; both run from any
        // Exponential app pointed at this device, never a typed command.
        // The daemon also retries a failed fetch on its own (bounded).
        (DoctorAction::Update, Some(CodingAgent::Codex)) => {
            "fetch again from the app: Devices → this device → Update (or wait a few minutes: the daemon retries on its own for a while)".to_string()
        }
        (DoctorAction::Update, Some(agent)) => format!("run: {} update", agent.id()),
        // Runs only ever use the device's account profiles: a terminal
        // `claude` login lands in the AMBIENT store, which nothing runs on.
        (DoctorAction::SignIn, Some(_)) => {
            "sign in from the app: Devices → this device → Sign in".to_string()
        }
        (DoctorAction::Install, Some(CodingAgent::Claude)) => {
            "install: curl -fsSL https://claude.ai/install.sh | bash".to_string()
        }
        (DoctorAction::Install, None) if item.key == KEY_GIT => git_install_hint().to_string(),
        (DoctorAction::Grant, _) => "System Settings > Privacy & Security".to_string(),
        _ => return None,
    };
    Some(hint)
}

fn git_install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "install: xcode-select --install"
    } else if cfg!(target_os = "windows") {
        "install: winget install Git.Git"
    } else {
        "install: git from your package manager"
    }
}

/// Label column width at the top level: the indented `Screen Recording`,
/// the longest label, still gets a two-space gap.
const LABEL_WIDTH: usize = 20;

/// The docs section Sandbox setup (device-doctor.json `sandbox*`).
const SANDBOX_SETUP: &str = "https://exponential.at/docs/using/sessions/#sandbox-setup";

fn row(indent: usize, item: &DoctorItem, label: &str) -> String {
    let pad = (LABEL_WIDTH + 2).saturating_sub(indent);
    let mut line = format!("{}{} {label:<pad$}", " ".repeat(indent), glyph(item.state));
    if let Some(detail) = &item.detail {
        line.push_str(detail);
    }
    if matches!(item.state, DoctorState::Action | DoctorState::Error) {
        if let Some(hint) = fix_hint(item) {
            line.push_str(&format!("  ({hint})"));
        }
    }
    line.trim_end().to_string()
}

/// THE block as text lines (pure): the device label line (when given), then
/// per group a header and its rows. The computer-use switch row reads `On`
/// (or its detail), `– Off` while switched off; permission rows indent under
/// it.
pub fn render_block(doctor: &DeviceDoctor, device_label: Option<&str>) -> Vec<String> {
    render_doctor(doctor, device_label, None)
}

/// [`render_block`] with the cause behind the agent space row's Not
/// available here (#EXP-1514; the device's log names it too), on that row
/// or on the switch row that carries it (Agent space only).
pub fn render_doctor(doctor: &DeviceDoctor, device_label: Option<&str>, space_cause: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(label) = device_label {
        lines.push(format!("This device: {label}"));
    }
    for group in DoctorGroup::ALL {
        let items: Vec<&DoctorItem> =
            doctor.items.iter().filter(|item| item.group == group).collect();
        if items.is_empty() {
            continue;
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(group_header(group));
        for item in items {
            let caused = |line: String| match space_cause {
                Some(cause) if item.key == KEY_AGENT_SPACE && item.detail.as_deref() == Some(device_doctor::UNAVAILABLE) => format!("{line}  ({cause})"),
                Some(cause) if item.key == KEY_COMPUTER_USE && item.detail.as_deref() == Some(device_doctor::space_only_blocked(device_doctor::UNAVAILABLE).as_str()) => format!("{line}  ({cause})"),
                _ => line,
            };
            if item.key == KEY_COMPUTER_USE {
                let text = match (item.state, item.detail.as_deref()) {
                    (DoctorState::Off, _) => "Off",
                    (_, Some(detail)) => detail,
                    _ => "On",
                };
                lines.push(caused(format!("  {} {text}", glyph(item.state))));
            } else if item.parent.is_some() {
                lines.push(caused(row(4, item, device_doctor::item_label(item))));
            } else {
                let mut line = row(2, item, device_doctor::item_label(item));
                // #EDE-340: the docs section a sandbox reason names.
                if item.detail.as_deref().is_some_and(|detail| detail.ends_with("see Sandbox setup")) {
                    line.push_str(&format!("  ({SANDBOX_SETUP})"));
                }
                lines.push(line);
            }
        }
    }
    lines
}

/// The real `codex app-server` handshake, replacing the presence-only answer
/// `run_doctor` gives (bounded by the doctor's own 10 s probe timeout, killed
/// on drop). Only ever DOWNGRADES: a codex that is not installed or not
/// signed in already reads as not ready, and there is nothing to probe.
fn deep_probe_codex_acp(settings: &coding::Settings, check: &mut ToolCheck) {
    if check.acp != Some(true) {
        return;
    }
    let program = settings.resolved_path_for(CodingAgent::Codex);
    if coding::doctor::probe_codex_acp(&program, &terminal::pty::login_path()) {
        return;
    }
    check.acp = Some(false);
    check.acp_note = Some("`codex app-server` did not answer".to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str =
        include_str!("../../../../../../packages/domain-contract/fixtures/device-doctor.json");

    fn case(index: usize) -> DeviceDoctor {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        serde_json::from_value(fixture["cases"][index]["doctor"].clone()).unwrap()
    }

    #[test]
    fn renders_the_ready_case() {
        assert_eq!(
            render_block(&case(0), Some("mac")),
            [
                "This device: mac",
                "",
                "Required",
                "  ✓ Git                 2.55.0",
                "",
                "Coding agents (optional)",
                "  ✓ Claude Code         2.1.289",
                "  – Codex               Signed out",
                "",
                "Computer use (optional)",
                "  – Off",
            ]
        );
    }

    /// #EXP-1514: the agent space row indents under the switch; behind Not
    /// available here `exponential doctor` names the cause, on the row or on
    /// the switch row of a blocked pick.
    #[test]
    fn renders_the_agent_space_row_and_its_cause() {
        let tail = |index: usize, cause: Option<&str>| render_doctor(&case(index), None, cause)[7..].to_vec();
        assert_eq!(tail(15, None), ["Computer use (optional)", "  ✓ On", "    ✓ Agent space       Ready · not a security barrier"]);
        assert_eq!(tail(16, None)[2], "    – Agent space       Needs arcOS");
        assert_eq!(tail(17, Some("ignored")), ["Computer use (optional)", "  ✓ On", "    – Agent space       Update arcOS"], "a cause only behind Not available here");
        assert_eq!(tail(18, None)[2], "    – Agent space       Not available here");
        assert_eq!(tail(18, Some("no systemd user manager"))[2], "    – Agent space       Not available here  (no systemd user manager)");
        assert_eq!(tail(23, None)[3], "    – Space guard       Agents can end your apps");
        let mut blocked = case(0);
        device_doctor::add_sandbox(&mut blocked, &Err("AppArmor blocks it · see Sandbox setup".into()));
        if cfg!(target_os = "linux") {
            assert_eq!(render_block(&blocked, None).last().unwrap(), "  – Sandbox support     AppArmor blocks it · see Sandbox setup  (https://exponential.at/docs/using/sessions/#sandbox-setup)");
        }
        assert_eq!(tail(19, None), ["Computer use (optional)", "  – Agent space · Update arcOS"]);
        let mut blocked = case(19);
        blocked.items[3].detail = Some(device_doctor::space_only_blocked(device_doctor::UNAVAILABLE));
        assert_eq!(render_doctor(&blocked, None, Some("an agent space's session did not start"))[8], "  – Agent space · Not available here  (an agent space's session did not start)");
        assert_eq!(render_block(&case(18), None), render_doctor(&case(18), None, None));
    }

    /// One agent is enough: the ready case passes whatever the default
    /// agent is (codex is missing there); a block with no runnable agent, or
    /// no git, fails.
    #[test]
    fn exits_non_zero_only_when_nothing_can_run() {
        assert!(!nothing_can_run(&case(0)));
        assert!(nothing_can_run(&case(1)), "claude too old, codex missing");
        assert!(nothing_can_run(&case(2)), "git missing");
        let mut no_git = case(0);
        no_git.items.retain(|item| item.key != KEY_GIT);
        assert!(nothing_can_run(&no_git));
    }

    #[test]
    fn renders_actions_with_their_fix() {
        assert_eq!(
            render_block(&case(1), None)[3..],
            [
                "Coding agents (optional)",
                "  ! Claude Code         2.1.222 · needs 2.1.263  (run: claude update)",
                "  – Codex               Signed out",
                "",
                "Computer use (optional)",
                "  ! On",
                "    ✓ Screen Recording  Granted",
                "    ! Accessibility     Not granted  (System Settings > Privacy & Security)",
            ]
        );
        let lines = render_block(&case(2), None);
        assert!(lines.contains(&format!("  ✗ Git                 Not installed  ({})", git_install_hint())));
        assert!(lines.contains(
            &"  ! Claude Code         Signed out  (sign in from the app: Devices → this device → Sign in)"
                .to_string()
        ));
        assert!(!lines.iter().any(|line| line.contains("Remote desktop")));
    }
}

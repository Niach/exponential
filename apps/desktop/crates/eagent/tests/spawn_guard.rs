//! #EXP-2820: every process the desktop crates start goes through the one
//! spawn wrapper (`eagent::process::background_command`, which disclaims by
//! default on macOS), a crate's spawn policy hook (emcp, eCode, genUI
//! Local) or `eagent::disclaim::prepare`. A plain `Command::new` is allowed
//! only where this list says why; a new one fails here until it goes
//! through the wrapper or is listed with its reason. Test code (`tests/`,
//! `tests.rs`, `#[cfg(test)] mod …`) is not counted.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `path (from crates/)` → (how many `Command::new(` it may hold, why).
const ALLOWED: &[(&str, usize, &str)] = &[
    ("api/src/opener.rs", 1, "Linux only (xdg-open and friends)"),
    ("app/src/desktop_integration.rs", 2, "Linux only (desktop entry registration)"),
    ("app/src/windows_integration.rs", 2, "Windows only"),
    ("backend-exponential/src/members.rs", 3, "Linux member spaces"),
    ("ci-runner/src/ecode_jobs.rs", 1, "this binary as `__ecode-job`, through ecode::spawn_policy (disclaimed)"),
    ("ci-runner/src/memory.rs", 1, "Linux only (systemctl: a step scope's result)"),
    ("ci-runner/src/sandbox.rs", 4, "Linux probes; `contain` (prepared by its caller) and the step shell (ecode::spawn_policy at the step's spawn)"),
    ("cli/src/commands/daemon.rs", 10, "service management the person runs from their own terminal (launchctl/id by absolute path; systemctl/loginctl Linux)"),
    ("cloud-guest/src/agent.rs", 1, "Linux cloud guest"),
    ("cloud-guest/src/boot.rs", 2, "Linux cloud guest"),
    ("cloud-host/src/platform.rs", 2, "Linux cloud host (Firecracker)"),
    ("coding/src/codemode_local.rs", 1, "Linux sandboxed shell; spawned through emcp's spawn policy"),
    ("crash-monitor/src/lib.rs", 1, "this binary as the crash monitor (keeps the app's identity)"),
    ("eagent/src/spawn.rs", 2, "login PATH probe and npm prefix, both `disclaim::prepare`d"),
    ("ecode/src/compose.rs", 1, "ecode::spawn_policy"),
    ("ecode/src/git.rs", 2, "ecode::spawn_policy"),
    ("ecode/src/runner.rs", 3, "ecode::spawn_policy (bash probe; steps at their spawn)"),
    ("disclaim/src/command.rs", 1, "the wrapper itself"),
    ("disclaim/src/lib.rs", 1, "the trampoline itself"),
    ("ede-shell/src/bin/ede-sealed/polkit.rs", 1, "eDE, Linux only"),
    ("ede-shell/src/choose.rs", 1, "eDE, Linux only: this binary as the file chooser's helper"),
    ("ede-shell/src/connect.rs", 3, "eDE, Linux only"),
    ("ede-shell/src/engine/shell_edit.rs", 1, "eDE, Linux only"),
    ("ede-shell/src/readings.rs", 1, "eDE, Linux only: /usr/bin/nvidia-smi by absolute path, fixed arguments"),
    ("ede-shell/src/screenshot.rs", 4, "eDE, Linux only"),
    ("ede-shell/src/settings_pages.rs", 3, "eDE, Linux only"),
    ("ede-shell/src/system.rs", 4, "eDE, Linux only"),
    ("eengine-bundle/src/kit.rs", 2, "`exponential bundle`, run by the person from their own terminal"),
    ("eengine-bundle/src/targets/android.rs", 8, "`exponential bundle` (person's terminal)"),
    ("eengine-bundle/src/targets/ios.rs", 6, "`exponential bundle` (person's terminal)"),
    ("eengine-bundle/src/targets/linux.rs", 1, "`exponential bundle` (person's terminal)"),
    ("eengine-bundle/src/targets/macos.rs", 9, "`exponential bundle` (person's terminal)"),
    ("eengine-bundle/src/targets/windows.rs", 2, "`exponential bundle` (person's terminal)"),
    ("eengine-gates/src/smt.rs", 1, "behind the `z3` feature, which no host enables"),
    ("eengine-provider/src/ports.rs", 3, "eengine_provider::spawn_policy (the OS's URL handler)"),
    ("eengine-provider/src/worker.rs", 2, "the worker through eengine_provider::spawn_policy; /bin/ps by absolute path, reading its size"),
    ("emcp/src/client.rs", 1, "emcp::spawn_policy"),
    ("emcp/src/codemode/local.rs", 2, "emcp::spawn_policy (`local.sh`)"),
    ("emcp/src/codemode/worker.rs", 1, "this binary as the code-mode worker (the app's own identity; its shells go through emcp::spawn_policy)"),
    ("epilot/src/notice.rs", 1, "/usr/bin/osascript: computer use's notice in the app's name (keeps the app's identity)"),
    ("etalk-engine/src/capture.rs", 2, "Linux audio tools by absolute system path"),
    ("etalk-engine/src/engine_link.rs", 1, "this binary as the speech engine (the app's own identity)"),
    ("etalk-engine/src/sink.rs", 1, "Linux audio tools by absolute system path"),
    ("etalk/src/apps/linux/pulse.rs", 1, "Linux only"),
    ("etalk/src/lib.rs", 1, "this binary as the speech worker (keeps the app's identity: the microphone)"),
    ("etalk/src/microphone.rs", 1, "Linux only (pactl)"),
    ("eui-gpui/src/audio.rs", 1, "Linux audio tools by absolute system path"),
    ("genui-local/src/server.rs", 1, "genui_local::spawn_policy"),
    ("member-space/src/lib.rs", 2, "Linux member spaces"),
    ("runner-service/src/win.rs", 2, "Windows only: the launcher and the daemon it keeps. The CLI's: `exponential-service.exe` and `exponential.exe` side by side in the per-user install folder. The app's: its own running program for both (one `.exe`, registered only below the person's own folder or Program Files: `runner::inside_app::stays`)"),
    ("runner/src/actions_runner.rs", 2, "`disclaim::prepare`d (config.sh, run.sh)"),
    ("runner/src/machine.rs", 1, "this binary as a backend's worker"),
    ("runner/src/self_update.rs", 2, "this binary re-execs itself after its own update (Unix exec, Windows spawn of its own path, in the per-user install folder)"),
    ("runner/src/session_env.rs", 1, "Linux only (systemd)"),
    ("ui/src/lag_bench.rs", 1, "a bench, not shipped behaviour"),
    ("ui/src/package_update.rs", 1, "Linux only (package managers)"),
    ("updater/src/app_shot.rs", 1, "no caller"),
    ("updater/src/lib.rs", 3, "/usr/bin/hdiutil and /usr/bin/rsync replacing this app's own bundle (keep the app's identity: App Management)"),
];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn is_test_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
    name == "tests.rs" || name == "test_support.rs" || name.ends_with("_tests.rs") || name == "build.rs"
        || path.components().any(|part| matches!(part.as_os_str().to_str(), Some("tests" | "benches" | "examples" | "target")))
}

/// The source up to its first test module (`#[cfg(test)]` or
/// `#[cfg(all(test, …))]` before a `mod`).
fn shipped(source: &str) -> &str {
    let mut first = source.len();
    for marker in ["#[cfg(test)]", "#[cfg(all(test"] {
        let mut from = 0;
        while let Some(found) = source[from..].find(marker) {
            let at = from + found;
            let after = &source[at..];
            let line_end = after.find('\n').unwrap_or(after.len());
            let rest = after[line_end..].trim_start();
            if rest.starts_with("mod ") || rest.starts_with("pub mod ") || rest.starts_with("pub(crate) mod ") {
                first = first.min(at);
                break;
            }
            from = at + 1;
        }
    }
    &source[..first]
}

fn count_plain_spawns(source: &str) -> usize {
    let needle = "Command::new(";
    let bytes = source.as_bytes();
    let mut count = 0;
    let mut from = 0;
    while let Some(found) = source[from..].find(needle) {
        let at = from + found;
        let before = if at == 0 { b' ' } else { bytes[at - 1] };
        if !(before.is_ascii_alphanumeric() || before == b'_') {
            count += 1;
        }
        from = at + needle.len();
    }
    count
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_plain_spawn_is_listed_with_its_reason() {
    let root = crates_dir();
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for file in files {
        let relative = file.strip_prefix(&root).unwrap();
        if is_test_file(relative) {
            continue;
        }
        let source = std::fs::read_to_string(&file).unwrap_or_default();
        let count = count_plain_spawns(shipped(&source));
        if count > 0 {
            found.insert(relative.to_string_lossy().replace('\\', "/"), count);
        }
    }
    let allowed: BTreeMap<String, usize> = ALLOWED.iter().map(|(path, count, _)| (path.to_string(), *count)).collect();
    let mut problems = Vec::new();
    for (path, count) in &found {
        match allowed.get(path) {
            None => problems.push(format!("{path}: {count} plain Command::new; use eagent::process::background_command (disclaims on macOS) or list it here with why")),
            Some(limit) if count > limit => problems.push(format!("{path}: {count} plain Command::new, {limit} listed; the new one must go through background_command or be listed with why")),
            _ => {}
        }
    }
    for (path, limit) in &allowed {
        if found.get(path).copied().unwrap_or(0) < *limit {
            problems.push(format!("{path}: listed for {limit}, has {}; lower the entry", found.get(path).copied().unwrap_or(0)));
        }
    }
    assert!(problems.is_empty(), "#EXP-2820 spawn guard:\n{}", problems.join("\n"));
}

/// Every host installs the trampoline, the stranger-mode refusal and the
/// spawn policies FIRST.
#[test]
fn every_host_installs_the_spawn_policy_first() {
    let root = crates_dir();
    for (file, entry, statement) in [
        ("app/src/lib.rs", "pub fn run(mode: Mode) -> ExitCode {", "coding::run_env::install();"),
        ("cli/src/lib.rs", "pub fn main() -> ExitCode {", "coding::run_env::install();"),
        ("cli/src/main.rs", "fn main() -> std::process::ExitCode {", "exp_cli::main()"),
        // ARC.app starts only its runner: the trampoline is all it needs.
        ("arc-tray/src/main.rs", "fn main() {", "disclaim::run_trampoline_if_asked();"),
    ] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        let body = &source[source.find(entry).unwrap_or_else(|| panic!("{file}: {entry}")) + entry.len()..];
        let first = body.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with("//")).unwrap_or("");
        assert_eq!(first, statement, "{file}: the first statement");
    }
}

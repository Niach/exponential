//! #EXP-2827 (option 1b): the permission epoch, on the Mac that runs the app.
//!
//! A release is signed with a designated requirement that names its
//! permission epoch (`info [ExpTccEpoch] = "<n>"`); macOS keeps Screen
//! Recording and Accessibility for the requirement the grant was made under.
//! Whether the grant stored now still accepts OLDER builds is asked of the
//! CANARY: `Contents/Helpers/ExpTccCanary.app`, the app's own bundle id and
//! signature but no epoch, so it meets only the older requirement. The app
//! copies it OUT of its bundle (nested, macOS judges Screen Recording by the
//! enclosing app), starts the copy with its responsibility disclaimed, checks
//! the RUNNING process's signature, and reads two booleans. Granted, or no
//! clear answer = the grant accepts older builds: reset this app's own two
//! grants once (this start), and the ordinary flow asks again. No marker
//! decides it: a program that writes or deletes a file changes nothing.
//!
//! Checked at the GUI start and again right before the app asks for either
//! permission; at most one reset per start. A program that keeps re-seeding
//! an old grant gets the person asked at each start: a nuisance, never a
//! way in. The notice (`computer-use-banner.json` `updateNotice`) is the only
//! file here, and it only shows or hides the explanation.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// What the canary said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canary {
    /// The stored grant accepts older builds (either permission).
    OldAccepted,
    /// It accepts neither for older builds.
    OldRefused,
    /// No clear answer (missing, copy or signature check failed, no start,
    /// no line in time): treated as [`Canary::OldAccepted`].
    CannotTell,
}

/// Whether a reset is due for a reading (pure).
pub fn reset_due(reading: Canary) -> bool {
    reading != Canary::OldRefused
}

/// The canary's line, read (pure): either permission granted = accepted.
pub fn parse_reading(line: &str) -> Canary {
    let field = |key: &str| line.split_whitespace().find_map(|word| word.strip_prefix(key)).map(|value| value == "true");
    match (field("accessibility="), field("screen=")) {
        (Some(ax), Some(screen)) => {
            if ax || screen {
                Canary::OldAccepted
            } else {
                Canary::OldRefused
            }
        }
        _ => Canary::CannotTell,
    }
}

/// The requirement the canary must meet (pure): this build's own designated
/// requirement without its epoch clause. `None` = this build carries no
/// epoch (a dev or older build: nothing to do here).
pub fn canary_requirement(own: &str) -> Option<String> {
    let own = own.trim().strip_prefix("designated => ").unwrap_or(own.trim());
    let at = own.find(" and info [ExpTccEpoch] = ")?;
    let rest = &own[at + " and info [ExpTccEpoch] = ".len()..];
    // The clause is the requirement's last; nothing may follow its value.
    let value = rest.strip_prefix('"')?.strip_suffix('"')?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(own[..at].to_string())
}

/// This app, as the start found it.
#[derive(Clone, Debug)]
pub struct Bundle {
    pub id: String,
    pub path: PathBuf,
}

static BUNDLE: OnceLock<Bundle> = OnceLock::new();
static RESET_THIS_START: AtomicBool = AtomicBool::new(false);

/// The app at its GUI start (macOS, bundled, not a test instance).
pub fn init(bundle: Bundle) {
    let _ = BUNDLE.set(bundle);
}

/// Ask the canary and reset when due; at most one reset per start. `true` =
/// reset now. A no-op before [`init`] and in a build without an epoch.
pub fn check() -> bool {
    let Some(bundle) = BUNDLE.get() else { return false };
    if RESET_THIS_START.load(Ordering::SeqCst) {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        // The RUNNING app's own requirement (by pid: what is on disk may have
        // been replaced since the start).
        let own = std::process::id().to_string();
        let Some(requirement) = own_requirement(std::ffi::OsStr::new(&own)).as_deref().and_then(canary_requirement) else {
            return false;
        };
        let reading = macos::ask(&bundle.path, &requirement);
        log::info!("[tcc] the permission canary read {reading:?}");
        if !reset_due(reading) || RESET_THIS_START.swap(true, Ordering::SeqCst) {
            return false;
        }
        macos::reset(&bundle.id);
        log::info!("[tcc] permissions reset: the stored grant accepted older builds");
        true
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bundle;
        false
    }
}

/// A designated requirement (`codesign -d -r-` of a path or a pid).
#[cfg(target_os = "macos")]
fn own_requirement(target: &std::ffi::OsStr) -> Option<String> {
    let output = std::process::Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(target).output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    text.lines().find(|line| line.starts_with("designated => ")).map(str::to_string)
}

// ---------------------------------------------------------------------------
// The notice: only shows or hides the explanation, never decides a reset
// ---------------------------------------------------------------------------

fn notice_path() -> Option<PathBuf> {
    let id = &BUNDLE.get()?.id;
    dirs::data_dir().map(|dir| dir.join("Exponential").join(format!("tcc-notice-{id}")))
}

/// The explanation is owed (written after a reset that will lead to asking).
pub fn set_notice_due() {
    if let Some(path) = notice_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, b"due\n");
    }
}

/// Whether the explanation is still owed (it survives a quit before Continue).
pub fn notice_due() -> bool {
    notice_path().is_some_and(|path| path.exists())
}

/// The person dismissed it.
pub fn notice_dismissed() {
    if let Some(path) = notice_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Whether this app holds either permission right now (before a reset: the
/// notice is shown only where something will ask).
pub fn holds_either() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::holds_either()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::ffi::{CString, OsStr};
    use std::io::{BufRead as _, BufReader};
    use std::os::fd::FromRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }

    pub(super) fn holds_either() -> bool {
        // SAFETY: plain queries.
        unsafe { AXIsProcessTrusted() || CGPreflightScreenCaptureAccess() }
    }

    /// The nested canary.
    fn nested(bundle: &Path) -> PathBuf {
        bundle.join("Contents/Helpers/ExpTccCanary.app")
    }

    /// A fresh private folder (mkdtemp: 0700, an unpredictable name).
    fn private_dir() -> Option<PathBuf> {
        let template = std::env::temp_dir().join("exp-tcc-canary.XXXXXXXX");
        let mut bytes = CString::new(template.as_os_str().as_bytes()).ok()?.into_bytes_with_nul();
        // SAFETY: a writable NUL-terminated template.
        let made = unsafe { libc::mkdtemp(bytes.as_mut_ptr().cast()) };
        if made.is_null() {
            return None;
        }
        bytes.pop();
        Some(PathBuf::from(OsStr::from_bytes(&bytes)))
    }

    /// `codesign --verify -R=<requirement> <target>` (`--strict` for a path;
    /// a pid is the running process's dynamic validity).
    fn meets(target: &OsStr, requirement: &str) -> bool {
        let pid = target.as_bytes().iter().all(u8::is_ascii_digit);
        let mut command = std::process::Command::new("/usr/bin/codesign");
        command.arg("--verify");
        if !pid {
            command.arg("--strict");
        }
        command
            .arg(format!("-R={requirement}"))
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    pub(super) fn ask(bundle: &Path, requirement: &str) -> Canary {
        let source = nested(bundle);
        if !source.is_dir() {
            return Canary::CannotTell;
        }
        let Some(dir) = private_dir() else { return Canary::CannotTell };
        let reading = ask_in(&source, &dir, requirement);
        let _ = std::fs::remove_dir_all(&dir);
        reading
    }

    fn ask_in(source: &Path, dir: &Path, requirement: &str) -> Canary {
        let copy = dir.join("ExpTccCanary.app");
        let copied = std::process::Command::new("/usr/bin/ditto").arg(source).arg(&copy).status();
        if !copied.is_ok_and(|status| status.success()) || !meets(copy.as_os_str(), requirement) {
            return Canary::CannotTell;
        }
        let exe = copy.join("Contents/MacOS/exp-tcc-canary");
        let Some(mut child) = spawn_disclaimed(&exe) else { return Canary::CannotTell };
        let line = child.read_line(Duration::from_secs(3));
        // The process that answered must be the canary, checked while it
        // runs (a swapped copy fails here).
        let genuine = meets(OsStr::new(&child.pid.to_string()), requirement);
        child.finish();
        match (line, genuine) {
            (Some(line), true) => parse_reading(&line),
            _ => Canary::CannotTell,
        }
    }

    struct Child {
        pid: libc::pid_t,
        stdin: Option<std::fs::File>,
        stdout: std::fs::File,
    }

    impl Child {
        fn read_line(&mut self, within: Duration) -> Option<String> {
            let mut poll = libc::pollfd { fd: std::os::fd::AsRawFd::as_raw_fd(&self.stdout), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let ready = unsafe { libc::poll(&mut poll, 1, within.as_millis() as libc::c_int) };
            if ready <= 0 {
                return None;
            }
            let mut line = String::new();
            BufReader::new(&self.stdout).take(256).read_line(&mut line).ok()?;
            Some(line)
        }

        /// Close its stdin (it exits), then reap it; killed if it lingers.
        fn finish(&mut self) {
            drop(self.stdin.take());
            for _ in 0..20 {
                let mut status = 0;
                // SAFETY: our child.
                if unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) } == self.pid {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // SAFETY: our own child, by the pid we spawned.
            unsafe {
                libc::kill(self.pid, libc::SIGKILL);
                let mut status = 0;
                libc::waitpid(self.pid, &mut status, 0);
            }
        }
    }

    use std::io::Read as _;

    /// posix_spawn with the responsibility disclaimed (macOS then judges the
    /// canary by its own signature), stdin and stdout piped, no arguments
    /// and an empty environment.
    fn spawn_disclaimed(exe: &Path) -> Option<Child> {
        type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;
        let name = CString::new("responsibility_spawnattrs_setdisclaim").ok()?;
        // SAFETY: a symbol lookup in the loaded images.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: the symbol has this signature (libquarantine/libsystem).
        let disclaim: Disclaim = unsafe { std::mem::transmute(symbol) };
        let path = CString::new(exe.as_os_str().as_bytes()).ok()?;
        let mut stdin = [0; 2];
        let mut stdout = [0; 2];
        // SAFETY: arrays of two fds.
        if unsafe { libc::pipe(stdin.as_mut_ptr()) } != 0 || unsafe { libc::pipe(stdout.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: the attr/file-action objects live for this call; the fds are ours.
        unsafe {
            let mut attrs: libc::posix_spawnattr_t = std::mem::zeroed();
            let mut actions: libc::posix_spawn_file_actions_t = std::mem::zeroed();
            libc::posix_spawnattr_init(&mut attrs);
            libc::posix_spawn_file_actions_init(&mut actions);
            disclaim(&mut attrs, 1);
            libc::posix_spawn_file_actions_adddup2(&mut actions, stdin[0], 0);
            libc::posix_spawn_file_actions_adddup2(&mut actions, stdout[1], 1);
            libc::posix_spawn_file_actions_addclose(&mut actions, stdin[1]);
            libc::posix_spawn_file_actions_addclose(&mut actions, stdout[0]);
            let argv = [path.as_ptr(), std::ptr::null()];
            let envp: [*const libc::c_char; 1] = [std::ptr::null()];
            let mut pid: libc::pid_t = 0;
            let spawned = libc::posix_spawn(&mut pid, path.as_ptr(), &actions, &attrs, argv.as_ptr() as *const *mut _, envp.as_ptr() as *const *mut _);
            libc::posix_spawn_file_actions_destroy(&mut actions);
            libc::posix_spawnattr_destroy(&mut attrs);
            libc::close(stdin[0]);
            libc::close(stdout[1]);
            if spawned != 0 {
                libc::close(stdin[1]);
                libc::close(stdout[0]);
                return None;
            }
            Some(Child { pid, stdin: Some(std::fs::File::from_raw_fd(stdin[1])), stdout: std::fs::File::from_raw_fd(stdout[0]) })
        }
    }

    /// `tccutil reset` of this app's own two grants (no root).
    pub(super) fn reset(bundle_id: &str) {
        for service in ["ScreenCapture", "Accessibility"] {
            let status = std::process::Command::new("/usr/bin/tccutil")
                .args(["reset", service, bundle_id])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if !status.as_ref().is_ok_and(|status| status.success()) {
                log::warn!("[tcc] could not reset {service}: {status:?}");
            }
        }
    }

    /// #EXP-2827: the real path on a throwaway Mac (`check-desktop-macos`
    /// job `tcc-epoch-stand-ins` sets the rows and EXP_TCC_*).
    #[cfg(test)]
    #[test]
    fn the_canary_reads_the_stored_row() {
        if std::env::var("EXP_DISPOSABLE_MAC").as_deref() != Ok("1") {
            return;
        }
        let bundle = PathBuf::from(std::env::var("EXP_TCC_OUTER").expect("EXP_TCC_OUTER"));
        let expect = std::env::var("EXP_TCC_EXPECT").expect("EXP_TCC_EXPECT");
        let own = own_requirement_for_test(&bundle);
        let requirement = canary_requirement(&own).expect("the outer build carries an epoch");
        let reading = ask(&bundle, &requirement);
        println!("PROOF canary reading: {reading:?} (expected {expect})");
        let want = match expect.as_str() {
            "accepted" => Canary::OldAccepted,
            "refused" => Canary::OldRefused,
            other => panic!("EXP_TCC_EXPECT={other}"),
        };
        assert_eq!(reading, want);
    }

    #[cfg(test)]
    fn own_requirement_for_test(bundle: &Path) -> String {
        super::own_requirement(bundle.as_os_str()).expect("codesign -d -r-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_resets_unless_old_builds_are_refused() {
        assert_eq!(parse_reading("accessibility=false screen=false\n"), Canary::OldRefused);
        assert_eq!(parse_reading("accessibility=true screen=false"), Canary::OldAccepted);
        assert_eq!(parse_reading("accessibility=false screen=true"), Canary::OldAccepted);
        assert_eq!(parse_reading(""), Canary::CannotTell);
        assert_eq!(parse_reading("screen=false"), Canary::CannotTell);
        assert!(!reset_due(Canary::OldRefused));
        assert!(reset_due(Canary::OldAccepted));
        assert!(reset_due(Canary::CannotTell), "no clear answer resets (once per start)");
    }

    #[test]
    fn the_canary_requirement_is_the_own_one_without_the_epoch() {
        let own = r#"designated => identifier "at.exponential.desktop" and anchor apple generic and certificate leaf[subject.OU] = V6W7BVCSM8 and info [ExpTccEpoch] = "2""#;
        assert_eq!(
            canary_requirement(own).as_deref(),
            Some(r#"identifier "at.exponential.desktop" and anchor apple generic and certificate leaf[subject.OU] = V6W7BVCSM8"#)
        );
        assert_eq!(canary_requirement(r#"designated => cdhash H"0123""#), None, "a dev build: nothing to do");
        assert_eq!(canary_requirement(r#"identifier "x" and info [ExpTccEpoch] = "2" or anchor apple"#), None, "the clause must be last");
        assert_eq!(canary_requirement(r#"identifier "x" and info [ExpTccEpoch] = "two""#), None);
    }
}

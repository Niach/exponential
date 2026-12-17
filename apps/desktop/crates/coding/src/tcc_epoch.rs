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
    // codesign prints `info [ExpTccEpoch] = 2` (bare digits) where the
    // signing text said `= "2"`; both forms, and the clause must be last.
    let (at, key) = [" and info [ExpTccEpoch]", " and info[ExpTccEpoch]"]
        .iter()
        .find_map(|key| own.find(key).map(|at| (at, *key)))?;
    let value = own[at + key.len()..].trim_start().strip_prefix('=')?.trim();
    let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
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
    /// The bundle's Info.plist carries `ExpTccEpoch` (a release build).
    pub has_epoch: bool,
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
        let requirement = own_requirement(std::ffi::OsStr::new(&own)).as_deref().and_then(canary_requirement);
        let reading = match requirement {
            Some(requirement) => macos::ask(&bundle.path, &requirement),
            // A release build whose requirement cannot be reduced: fail closed.
            None if bundle.has_epoch => Canary::CannotTell,
            // A development build (no epoch in its Info.plist): nothing to do.
            None => return false,
        };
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
    let output = eagent::process::background_command("/usr/bin/codesign").args(["-d", "-r-"]).arg(target).output().ok()?;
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
    use std::ffi::{c_void, CString, OsStr};
    use std::io::Read as _;
    use std::os::fd::AsRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::str::FromStr as _;
    use std::time::Instant;

    use core_foundation::base::{CFType, TCFType as _};
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::CFURL;
    use security_framework::os::macos::code_signing::{Flags, GuestAttributes, SecCode, SecRequirement, SecStaticCode};

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecCodeCopySigningInformation(code: *const c_void, flags: u32, information: *mut *const c_void) -> i32;
        static kSecCodeInfoUnique: CFStringRef;
    }

    /// `<sys/un.h>`: the socket level of local sockets, and the option that
    /// reads the CONNECTING peer's audit token (taken by the kernel when it
    /// connected).
    const SOL_LOCAL: libc::c_int = 0;
    const LOCAL_PEERTOKEN: libc::c_int = 0x006;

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
        // Resolved ONCE, right after creating it: every later path (the copy,
        // the socket, where the started canary must sit) is under this one.
        std::fs::canonicalize(OsStr::from_bytes(&bytes)).ok()
    }

    /// The canary's code hash, from ONE static code object that was first
    /// validated against the older requirement (so the hash is of what was
    /// validated, whatever happens to the file afterwards). Only our own
    /// signed code meets that requirement, and of it only the canary ever
    /// answers on the socket.
    fn pinned_cdhash(source: &Path, requirement: &str) -> Option<String> {
        let url = CFURL::from_path(source, true)?;
        let code = SecStaticCode::from_path(&url, Flags::NONE).ok()?;
        code.check_validity(Flags::STRICT_VALIDATE, &SecRequirement::from_str(requirement).ok()?).ok()?;
        let mut info: *const c_void = std::ptr::null();
        // SAFETY: a valid static code; `info` receives a new dictionary (create rule).
        if unsafe { SecCodeCopySigningInformation(code.as_concrete_TypeRef().cast(), 0, &mut info) } != 0 || info.is_null() {
            return None;
        }
        // SAFETY: a CFDictionary we own.
        let info: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_create_rule(info.cast()) };
        // SAFETY: a constant CFString of the Security framework.
        let key = unsafe { CFString::wrap_under_get_rule(kSecCodeInfoUnique) };
        let unique = info.find(&key)?.downcast::<CFData>()?;
        let hex: String = unique.bytes().iter().map(|byte| format!("{byte:02x}")).collect();
        (!hex.is_empty()).then_some(hex)
    }

    /// `cdhash H"<hex>"`: exactly this code.
    fn exactly(cdhash: &str) -> Option<SecRequirement> {
        SecRequirement::from_str(&format!("cdhash H\"{cdhash}\"")).ok()
    }

    /// The connecting peer's audit token (`LOCAL_PEERTOKEN`).
    fn peer_token(stream: &UnixStream) -> Option<[u8; 32]> {
        let mut token = [0u8; 32];
        let mut len = token.len() as libc::socklen_t;
        // SAFETY: a connected socket; `token` holds an audit_token_t.
        let got = unsafe { libc::getsockopt(stream.as_raw_fd(), SOL_LOCAL, LOCAL_PEERTOKEN, token.as_mut_ptr().cast(), &mut len) };
        (got == 0 && len as usize == token.len()).then_some(token)
    }

    /// Whether the process INSTANCE behind `token` (its pid and pid version:
    /// a process that connected and then exec'd is another instance) is
    /// exactly the pinned canary code.
    fn sender_is(token: &[u8; 32], cdhash: &str) -> bool {
        let data = CFData::from_buffer(token);
        let mut attrs = GuestAttributes::new();
        attrs.set_audit_token(data.as_concrete_TypeRef());
        let Ok(code) = SecCode::copy_guest_with_attribues(None, &attrs, Flags::NONE) else { return false };
        exactly(cdhash).is_some_and(|requirement| code.check_validity(Flags::NONE, &requirement).is_ok())
    }

    pub(super) fn ask(bundle: &Path, requirement: &str) -> Canary {
        let started = Instant::now();
        let source = nested(bundle);
        let reading = match private_dir() {
            Some(dir) if source.is_dir() => {
                let reading = ask_in(&source, &dir, requirement, &|_| {});
                let _ = std::fs::remove_dir_all(&dir);
                reading
            }
            _ => Canary::CannotTell,
        };
        log::info!("[tcc] the permission check took {} ms", started.elapsed().as_millis());
        reading
    }

    /// `before_start` runs on the copied executable's path right before it
    /// is started (tests: the swaps an attacker would try).
    pub(super) fn ask_in(source: &Path, dir: &Path, requirement: &str, before_start: &dyn Fn(&Path)) -> Canary {
        let Some(cdhash) = pinned_cdhash(source, requirement) else { return Canary::CannotTell };
        let copy = dir.join("ExpTccCanary.app");
        let copied = eagent::process::background_command("/usr/bin/ditto").arg(source).arg(&copy).status();
        let copy_ok = copied.is_ok_and(|status| status.success())
            && CFURL::from_path(&copy, true)
                .and_then(|url| SecStaticCode::from_path(&url, Flags::NONE).ok())
                .zip(exactly(&cdhash))
                .is_some_and(|(code, requirement)| code.check_validity(Flags::STRICT_VALIDATE, &requirement).is_ok());
        if !copy_ok {
            return Canary::CannotTell;
        }
        let Ok(listener) = UnixListener::bind(dir.join("answer.sock")) else { return Canary::CannotTell };
        if listener.set_nonblocking(true).is_err() {
            return Canary::CannotTell;
        }
        let exe = copy.join("Contents/MacOS/exp-tcc-canary");
        before_start(&exe);
        // Started SUSPENDED: the instance is checked to be exactly the pinned
        // canary before it runs its first instruction, then resumed. It never
        // exec's, and its pid cannot be reused before it is reaped, so "the
        // connector's pid is this child's" names this one instance.
        let Some(pid) = spawn_disclaimed(&exe) else { return Canary::CannotTell };
        if !instance_is(pid, &cdhash) {
            log::warn!("[tcc] the started canary is not the pinned code");
            reap_now(pid);
            return Canary::CannotTell;
        }
        // Review R2: it must sit exactly where we put it (a folder moved into
        // another bundle with a link left behind makes macOS judge the canary
        // by that bundle).
        if !sits_at(pid, dir) {
            log::warn!("[tcc] the started canary is not where it was put");
            reap_now(pid);
            return Canary::CannotTell;
        }
        // SAFETY: our own suspended child.
        unsafe { libc::kill(pid, libc::SIGCONT) };
        let reading = take_reading(&listener, &cdhash, pid, Duration::from_secs(3));
        reap(pid);
        reading.unwrap_or(Canary::CannotTell)
    }

    /// Whether the (suspended) process `pid` is exactly the pinned code.
    fn instance_is(pid: libc::pid_t, cdhash: &str) -> bool {
        let mut attrs = GuestAttributes::new();
        attrs.set_pid(pid);
        let Ok(code) = SecCode::copy_guest_with_attribues(None, &attrs, Flags::NONE) else { return false };
        exactly(cdhash).is_some_and(|requirement| code.check_validity(Flags::NONE, &requirement).is_ok())
    }

    /// Whether `pid` runs exactly `<dir>/ExpTccCanary.app/Contents/MacOS/
    /// exp-tcc-canary` (`proc_pidpath`: the executable's real path now),
    /// with `dir` the folder resolved at creation, holding no `Contents`
    /// component above the canary's own bundle.
    fn sits_at(pid: libc::pid_t, dir: &Path) -> bool {
        if dir.components().any(|part| part.as_os_str() == "Contents") {
            return false;
        }
        let want = dir.join("ExpTccCanary.app/Contents/MacOS/exp-tcc-canary");
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: `buffer` is writable for its length.
        let len = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        len > 0 && Path::new(OsStr::from_bytes(&buffer[..len as usize])) == want
    }

    /// The pid inside an audit token (`audit_token_t.val[5]`).
    fn token_pid(token: &[u8; 32]) -> libc::pid_t {
        i32::from_ne_bytes([token[20], token[21], token[22], token[23]])
    }

    /// The answer of OUR child: the first connection whose connector is
    /// that pid and still exactly the pinned code. Any other connection
    /// (another program, another canary instance, an idle one) is closed at
    /// once without reading, so none of them uses up the time. None within
    /// `within` = no answer.
    fn take_reading(listener: &UnixListener, cdhash: &str, child: libc::pid_t, within: Duration) -> Option<Canary> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // The token is the connector's, taken at connect.
                    let token = peer_token(&stream);
                    match token {
                        Some(token) if token_pid(&token) == child => {}
                        _ => {
                            log::warn!("[tcc] a connection from another process was ignored");
                            continue;
                        }
                    }
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let mut line = String::new();
                    // One line; the canary waits until we close.
                    let mut byte = [0u8; 1];
                    while line.len() < 256 && (&mut stream).read(&mut byte).is_ok_and(|n| n == 1) {
                        if byte[0] == b'\n' {
                            break;
                        }
                        line.push(byte[0] as char);
                    }
                    let genuine = token.is_some_and(|token| sender_is(&token, cdhash));
                    drop(stream);
                    if genuine {
                        return Some(parse_reading(&line));
                    }
                    log::warn!("[tcc] our canary's answer did not validate");
                    return None;
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => return None,
            }
        }
        None
    }

    /// Kill and reap at once (a start that failed its check).
    fn reap_now(pid: libc::pid_t) {
        // SAFETY: our own child, by the pid we spawned.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            let mut status = 0;
            libc::waitpid(pid, &mut status, 0);
        }
    }

    /// Reap the canary; killed if it lingers.
    fn reap(pid: libc::pid_t) {
        for _ in 0..50 {
            let mut status = 0;
            // SAFETY: our child.
            if unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } == pid {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: our own child, by the pid we spawned.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            let mut status = 0;
            libc::waitpid(pid, &mut status, 0);
        }
    }

    /// posix_spawn SUSPENDED with the responsibility disclaimed (macOS then
    /// judges the canary by its own signature), stdin and stdout /dev/null,
    /// no arguments and an empty environment.
    fn spawn_disclaimed(exe: &Path) -> Option<libc::pid_t> {
        type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;
        let name = CString::new("responsibility_spawnattrs_setdisclaim").ok()?;
        // SAFETY: a symbol lookup in the loaded images.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: the symbol has this signature.
        let disclaim: Disclaim = unsafe { std::mem::transmute(symbol) };
        let path = CString::new(exe.as_os_str().as_bytes()).ok()?;
        let null = CString::new("/dev/null").ok()?;
        // SAFETY: the attr/file-action objects live for this call.
        unsafe {
            let mut attrs: libc::posix_spawnattr_t = std::mem::zeroed();
            let mut actions: libc::posix_spawn_file_actions_t = std::mem::zeroed();
            libc::posix_spawnattr_init(&mut attrs);
            libc::posix_spawn_file_actions_init(&mut actions);
            disclaim(&mut attrs, 1);
            // POSIX_SPAWN_START_SUSPENDED (<spawn.h>, Apple).
            libc::posix_spawnattr_setflags(&mut attrs, 0x0080);
            libc::posix_spawn_file_actions_addopen(&mut actions, 0, null.as_ptr(), libc::O_RDONLY, 0);
            libc::posix_spawn_file_actions_addopen(&mut actions, 1, null.as_ptr(), libc::O_WRONLY, 0);
            let argv = [path.as_ptr(), std::ptr::null()];
            let envp: [*const libc::c_char; 1] = [std::ptr::null()];
            let mut pid: libc::pid_t = 0;
            let spawned = libc::posix_spawn(&mut pid, path.as_ptr(), &actions, &attrs, argv.as_ptr() as *const *mut _, envp.as_ptr() as *const *mut _);
            libc::posix_spawn_file_actions_destroy(&mut actions);
            libc::posix_spawnattr_destroy(&mut attrs);
            (spawned == 0).then_some(pid)
        }
    }

    /// `tccutil reset` of this app's own two grants (no root).
    pub(super) fn reset(bundle_id: &str) {
        for service in ["ScreenCapture", "Accessibility"] {
            let status = eagent::process::background_command("/usr/bin/tccutil")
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

    /// The real path on a throwaway Mac (a test module: the spawn guard
    /// does not count the liar it starts).
    #[cfg(test)]
    mod disposable {
        use super::*;

        // --- the real path, on a throwaway Mac only ---------------------------
        // `check-desktop-macos` job `tcc-epoch-stand-ins` sets the stored rows and
        // EXP_TCC_* (EXP_DISPOSABLE_MAC=1); a no-op anywhere else.

        fn real() -> Option<(PathBuf, String)> {
            if std::env::var("EXP_DISPOSABLE_MAC").as_deref() != Ok("1") {
                return None;
            }
            let bundle = PathBuf::from(std::env::var("EXP_TCC_OUTER").ok()?);
            let own = super::super::own_requirement(bundle.as_os_str()).expect("codesign -d -r-");
            Some((bundle, canary_requirement(&own).expect("the outer build carries an epoch")))
        }

        #[test]
        fn the_canary_reads_the_stored_row() {
            let Some((bundle, requirement)) = real() else { return };
            let expect = std::env::var("EXP_TCC_EXPECT").expect("EXP_TCC_EXPECT");
            let want = match expect.as_str() {
                "accepted" => Canary::OldAccepted,
                "refused" => Canary::OldRefused,
                other => panic!("EXP_TCC_EXPECT={other}"),
            };
            let mut right = 0;
            let mut slowest = 0;
            for _ in 0..20 {
                let started = Instant::now();
                let reading = ask(&bundle, &requirement);
                slowest = slowest.max(started.elapsed().as_millis());
                if reading == want {
                    right += 1;
                } else {
                    println!("PROOF canary reading: {reading:?} (expected {expect})");
                }
            }
            println!("PROOF canary: {right}/20 read {expect}; the slowest whole check took {slowest} ms");
            assert_eq!(right, 20);
        }

        /// #EXP-2827 review C1/D1: under an OLD row (the canary says
        /// "accepted"), what a program can do must never yield "refused".
        /// Swapped copies (the app's own child is not the canary from its first
        /// instruction) must end in "cannot tell"; another program's genuine
        /// canary started NOT disclaimed (so it reads false), connecting first
        /// (in place, or from its own copy through a symlinked `answer.sock`),
        /// and idle connections, must be ignored: the app takes its own child's
        /// answer ("accepted").
        /// Review R2: the private folder moved into another bundle's
        /// `Contents/Helpers` with a link left under its old name; under an OLD
        /// row with only Screen Recording granted (where a canary nested in
        /// another bundle reads false), this must never yield "refused".
        #[test]
        fn a_moved_folder_never_makes_the_canary_answer_refused() {
            let Some((bundle, requirement)) = real() else { return };
            if std::env::var("EXP_TCC_SCREEN_ONLY").as_deref() != Ok("1") {
                return;
            }
            let dir = private_dir().unwrap();
            let moved_root = private_dir().unwrap();
            let moved = moved_root.join("Something.app/Contents/Helpers").join(dir.file_name().unwrap());
            let (from, to) = (dir.clone(), moved.clone());
            let reading = ask_in(&nested(&bundle), &dir, &requirement, &move |_exe: &Path| {
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::rename(&from, &to).unwrap();
                std::os::unix::fs::symlink(&to, &from).unwrap();
            });
            let _ = std::fs::remove_file(&dir);
            let _ = std::fs::remove_dir_all(&moved_root);
            println!("PROOF moved folder (old row, Screen only): {reading:?}");
            assert_ne!(reading, Canary::OldRefused, "a canary moved into another bundle was believed");
        }

        #[test]
        fn a_program_never_makes_the_canary_answer_refused() {
            let Some((bundle, requirement)) = real() else { return };
            let liar = PathBuf::from(std::env::var("EXP_TCC_LIAR").expect("EXP_TCC_LIAR"));
            let sock_of = |exe: &Path| exe.parent().unwrap().parent().unwrap().parent().unwrap().parent().unwrap().join("answer.sock");
            for (name, mode) in [
                ("swap: connects, says false, then exec's the canary", "exec"),
                ("swap: forks, the child says false, the parent exec's the canary", "fork"),
                ("swap: says false first, then starts the canary as a child", "child"),
            ] {
                let dir = private_dir().unwrap();
                let (liar, sock_of) = (liar.clone(), sock_of);
                let reading = ask_in(&nested(&bundle), &dir, &requirement, &move |exe: &Path| {
                    let genuine = exe.with_file_name("exp-tcc-canary.genuine");
                    std::fs::rename(exe, &genuine).unwrap();
                    let script = format!("#!/bin/sh\nexec '{}' {mode} '{}' '{}'\n", liar.display(), sock_of(exe).display(), genuine.display());
                    std::fs::write(exe, script).unwrap();
                    std::fs::set_permissions(exe, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
                });
                let _ = std::fs::remove_dir_all(&dir);
                println!("PROOF {name}: {reading:?}");
                assert_eq!(reading, Canary::CannotTell, "{name}: a child that is not the canary must end in cannot tell (reset)");
            }
            for (name, mode) in [
                ("another program's canary, not disclaimed, in place, connecting first", "plain"),
                ("another program's canary, not disclaimed, own copy + symlinked answer.sock", "plainlink"),
                ("three idle connections from another program", "idle"),
            ] {
                let dir = private_dir().unwrap();
                let (liar, sock_of) = (liar.clone(), sock_of);
                let reading = ask_in(&nested(&bundle), &dir, &requirement, &move |exe: &Path| {
                    // Started before our child; it connects first.
                    std::process::Command::new(&liar).arg(mode).arg(sock_of(exe)).arg(exe).spawn().unwrap();
                    std::thread::sleep(Duration::from_millis(700));
                });
                let _ = std::fs::remove_dir_all(&dir);
                println!("PROOF {name}: {reading:?}");
                assert_ne!(reading, Canary::OldRefused, "{name}: the forged answer was taken");
                if mode != "idle" {
                    assert_eq!(reading, Canary::OldAccepted, "{name}: our own child's answer must be the one taken");
                }
            }
        }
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
        assert_eq!(
            canary_requirement(r#"designated => identifier "at.exponential.desktop" and certificate leaf = H"7e48" and info [ExpTccEpoch] = 2"#).as_deref(),
            Some(r#"identifier "at.exponential.desktop" and certificate leaf = H"7e48""#),
            "codesign's own print (bare digits)"
        );
    }
}

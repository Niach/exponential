//! #EXP-2820: agent-side processes on macOS start with their TCC
//! responsibility DISCLAIMED.
//!
//! macOS charges a child's privacy requests (Screen Recording, Accessibility,
//! Automation, Desktop/Documents/Downloads, camera, microphone) to its
//! "responsible process": for a plain child of `Exponential.app`, the app.
//! So every agent run, and every shell command it starts, used to inherit
//! the app's Screen Recording grant (the one computer use and screen memory
//! hold) without a question. A process started with
//! `responsibility_spawnattrs_setdisclaim(attrs, 1)` is its own responsible
//! process instead, and so is everything it starts: macOS then judges the
//! agent's own binary (`claude`, `codex`, `node`), which holds no grant.
//!
//! [`prepare`] is the ONE way an agent-side spawn is made on macOS: call it
//! LAST on a fully built `Command` (std, or a tokio one through
//! `as_std_mut`), then spawn as usual. The child is forked as std forks it
//! (stdio, cwd, process group and every earlier `pre_exec`, such as the
//! run's nice level, applied as before), and its final step is a
//! `posix_spawn(POSIX_SPAWN_SETEXEC)` carrying the disclaim instead of std's
//! `execvp`: the same pid, the same `Child`, the same pipes, so every caller
//! keeps its `std::process::Child` or `tokio::process::Child` and whatever
//! it registers by pid right after the spawn.
//!
//! `responsibility_spawnattrs_setdisclaim` is private libSystem API (present
//! since macOS 10.14; Chromium, LLDB and Qt's `QProcess` use it the same
//! way), so it is looked up with `dlsym`. Missing = the agent is REFUSED
//! ([`prepare`] returns an error), never started with the app's grants.
//! Elsewhere [`prepare`] does nothing: no other platform has the concept.

use std::process::Command;

/// What the child's environment starts from before the `Command`'s own
/// `env`/`env_remove` (std cannot report an `env_clear`, so the caller
/// says).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseEnv {
    /// This process's environment (a plain `Command`).
    Inherited,
    /// Nothing (`env_clear()` was called).
    Cleared,
}

/// Make `cmd` start disclaimed on macOS. Call it after every `arg`, `env`,
/// `current_dir` and `pre_exec`: it snapshots the program, argv and
/// environment now, and its own `pre_exec` execs (any added later never
/// runs). Stdio and `process_group` may still follow (std applies them
/// before any `pre_exec`). Err = this macOS lacks the private call (the
/// spawn must not happen) or the program is not found on the child's
/// `PATH`. A no-op off macOS.
pub fn prepare(cmd: &mut Command, base: BaseEnv) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        // Already the trampoline ([`trampolined`]): it disclaims itself.
        let trampoline = TRAMPOLINE_HOST.get().is_some_and(|exe| cmd.get_program() == exe.as_os_str())
            && cmd.get_args().next().is_some_and(|arg| arg == TRAMPOLINE_ARG);
        if trampoline {
            // It disclaims itself; a missing program still fails here, as
            // `NotFound`, like a plain spawn's.
            return macos::check_trampoline_target(cmd, base);
        }
        macos::prepare(cmd, base)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (cmd, base);
        Ok(())
    }
}

/// [`prepare`] over this process's environment: the shape of
/// `emcp::spawn_policy::Hook`, which the hosts install with it.
pub fn prepare_inherited(cmd: &mut Command) -> std::io::Result<()> {
    prepare(cmd, BaseEnv::Inherited)
}

/// The argv marker of the PTY trampoline: `<host exe> __exp-disclaimed
/// program args…` becomes `program`, disclaimed. A pseudo-terminal's child is
/// started by `portable_pty` (its own fork and `setsid`), which takes no
/// spawn attributes, so a PTY spawn that must be disclaimed starts the host
/// binary in this mode instead, and it execs the real program in place.
pub const TRAMPOLINE_ARG: &str = "__exp-disclaimed";

/// This binary's path once its `main` answered for the marker
/// ([`run_trampoline_if_asked`]); unset = no trampoline here.
static TRAMPOLINE_HOST: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// A host's `main`, FIRST (the desktop app, the CLI): started as the
/// trampoline, become the program and never return (exit 127 with the
/// reason on stderr when that fails); otherwise record that this binary
/// answers the marker, which [`pty_spec`] requires.
pub fn run_trampoline_if_asked() {
    let mut args = std::env::args_os();
    let _exe = args.next();
    if args.next().is_some_and(|arg| arg == TRAMPOLINE_ARG) {
        let rest: Vec<std::ffi::OsString> = args.collect();
        #[cfg(target_os = "macos")]
        let err = macos::exec_disclaimed(&rest);
        #[cfg(not(target_os = "macos"))]
        let err = std::io::Error::other("the trampoline is macOS-only");
        eprintln!("exponential: could not start {}: {err}", rest.first().map(|program| program.to_string_lossy()).unwrap_or_default());
        std::process::exit(127);
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = TRAMPOLINE_HOST.set(exe);
    }
}

/// #EXP-2820: `program` started through this host's trampoline, so it runs
/// disclaimed WITHOUT a `pre_exec` (std keeps its `posix_spawn` path: no
/// fork of a large app; one extra exec of this binary, ~8 ms measured).
/// On a host it always wraps: where this macOS cannot disclaim, the
/// trampoline itself refuses (exit 127), so the spawn fails instead of
/// running with the app's grants. `None` = run `program` plainly: off macOS,
/// or a binary that never called [`run_trampoline_if_asked`] (a test
/// harness, a library consumer).
pub fn trampolined(program: &std::ffi::OsStr) -> Option<Command> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = TRAMPOLINE_HOST.get()?;
    let mut command = Command::new(exe);
    command.arg(TRAMPOLINE_ARG).arg(program);
    Some(command)
}

/// #EXP-2820: the programs that KEEP this app's identity on macOS when
/// [`crate::process::background_command`] starts them; everything else it
/// starts disclaimed. Absolute paths only (a bare name resolves through
/// directories a run can write):
/// - this binary itself (its own workers: speech, crash monitor, code mode;
///   they ARE the app, disclaiming changes nothing for macOS);
/// - `/usr/bin/security`: the app's own Keychain items;
/// - `/usr/bin/osascript`: computer use's notice (an Apple Event in the
///   app's name);
/// - `/usr/bin/hdiutil`, `/usr/bin/rsync`: the updater
///   replacing this app's own bundle (App Management is the app's).
pub const KEEPS_APP_IDENTITY: [&str; 4] = ["/usr/bin/security", "/usr/bin/osascript", "/usr/bin/hdiutil", "/usr/bin/rsync"];

/// Does `program` keep the app's identity ([`KEEPS_APP_IDENTITY`] or this
/// binary)?
pub fn keeps_app_identity(program: &std::ffi::OsStr) -> bool {
    let path = std::path::Path::new(program);
    if KEEPS_APP_IDENTITY.iter().any(|kept| path == std::path::Path::new(kept)) {
        return true;
    }
    same_file(path, TRAMPOLINE_HOST.get().map(std::path::PathBuf::as_path))
}

/// The same file (device + inode) as `other`.
fn same_file(path: &std::path::Path, other: Option<&std::path::Path>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (Some(other), true) = (other, path.is_absolute()) else { return false };
        match (std::fs::metadata(path), std::fs::metadata(other)) {
            (Ok(one), Ok(two)) => one.dev() == two.dev() && one.ino() == two.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, other);
        false
    }
}

/// #EXP-2820: the hidden modes of the hosts' binaries that only this same
/// binary may start. On macOS a stranger can start the SIGNED app through
/// LaunchServices (`open -n -a Exponential --args __ecode-job`) or a launchd
/// job: then it is its own responsible process, with the app's grants, and
/// would run what the stranger chose (a CI job against a server of theirs,
/// a code-mode script reading folders on the app's permissions).
pub const SELF_ONLY_MODES: [&str; 13] = [
    "__ecode-job",
    "__ci-sandbox",
    "__codemode-worker",
    "__speech-worker",
    "__exp-crash-monitor",
    "__member-space",
    "__member-space-init",
    "__member-space-probe",
    "__session-space",
    "__session-space-init",
    "__session-space-probe",
    "__space-daemon",
    "__space-save",
];

/// A host's `main`, first: started in one of [`SELF_ONLY_MODES`] by anything
/// but this same binary (device + inode of the parent's executable), exit 2
/// before reading anything. macOS only (the threat is TCC's; elsewhere the
/// modes run under wrappers such as `systemd-run`).
pub fn refuse_stranger_modes() {
    let Some(mode) = std::env::args_os().nth(1) else { return };
    if !SELF_ONLY_MODES.iter().any(|known| mode == *known) {
        return;
    }
    if !started_by_this_binary() {
        eprintln!("exponential: {} is started only by this program itself", mode.to_string_lossy());
        std::process::exit(2);
    }
}

/// Was this process started by the same executable (its parent's image is
/// this file)? Always `true` off macOS.
pub fn started_by_this_binary() -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(exe) = std::env::current_exe() else { return false };
        // SAFETY: `getppid` cannot fail.
        let parent = unsafe { libc::getppid() };
        macos::pid_path(parent).is_some_and(|path| same_file(&path, Some(&exe)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// #EXP-2820: `spec` as a PTY spawn that starts disclaimed on macOS (an
/// agent CLI in a terminal tab, an agent sign-in): the host's own binary in
/// trampoline mode, which execs the program in place. Err = refused: this
/// macOS cannot disclaim, or this binary never called
/// [`run_trampoline_if_asked`]. Unchanged elsewhere.
pub fn pty_spec(spec: &crate::spawn::SpawnSpec) -> std::io::Result<crate::spawn::SpawnSpec> {
    #[cfg(target_os = "macos")]
    {
        if !available() {
            return Err(macos::missing());
        }
        let Some(exe) = TRAMPOLINE_HOST.get() else {
            return Err(std::io::Error::other("this binary cannot start a program without its privacy permissions (no trampoline): refused"));
        };
        let mut wrapped = spec.clone();
        wrapped.program = exe.to_string_lossy().into_owned();
        wrapped.args = std::iter::once(TRAMPOLINE_ARG.to_string()).chain(std::iter::once(spec.program.clone())).chain(spec.args.iter().cloned()).collect();
        Ok(wrapped)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(spec.clone())
    }
}

/// Is disclaiming available here? `true` off macOS (nothing to disclaim).
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::setdisclaim().is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// The pid macOS holds responsible for `pid` (`None` off macOS or when the
/// lookup is missing). Tests and the probe use it to prove a spawn was
/// disclaimed: a disclaimed child is responsible for itself.
pub fn responsible_pid(pid: u32) -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        macos::responsible_pid(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, CString, OsStr, OsString};
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
    use std::os::unix::process::CommandExt as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::BaseEnv;

    type SetDisclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;
    type ResponsibleFor = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;

    /// `responsibility_spawnattrs_setdisclaim`, if this macOS has it.
    pub(super) fn setdisclaim() -> Option<SetDisclaim> {
        // SAFETY: the symbol, when present, has exactly this signature
        // (libSystem's `responsibility.h`, private).
        lookup(c"responsibility_spawnattrs_setdisclaim").map(|symbol| unsafe { std::mem::transmute::<*mut libc::c_void, SetDisclaim>(symbol) })
    }

    pub(super) fn responsible_pid(pid: u32) -> Option<u32> {
        let symbol = lookup(c"responsibility_get_pid_responsible_for_pid")?;
        // SAFETY: as above, `pid_t (pid_t)`; a read-only query.
        let call = unsafe { std::mem::transmute::<*mut libc::c_void, ResponsibleFor>(symbol) };
        let responsible = unsafe { call(pid as libc::pid_t) };
        (responsible > 0).then_some(responsible as u32)
    }

    /// The executable of `pid` (`proc_pidpath`).
    pub(super) fn pid_path(pid: libc::pid_t) -> Option<PathBuf> {
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: a buffer of the documented maximum size.
        let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        (length > 0).then(|| PathBuf::from(OsString::from_vec(buffer[..length as usize].to_vec())))
    }

    fn lookup(name: &CStr) -> Option<*mut libc::c_void> {
        // SAFETY: `dlsym` over the global namespace with a NUL-terminated name.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        (!symbol.is_null()).then_some(symbol)
    }

    /// A `posix_spawnattr_t` set up in the parent and only READ by the
    /// child's `posix_spawn`.
    struct Attrs(libc::posix_spawnattr_t);

    // SAFETY: the attributes are written once, before the `Command` is
    // spawned, and only read afterwards (in the forked child).
    unsafe impl Send for Attrs {}
    unsafe impl Sync for Attrs {}

    impl Drop for Attrs {
        fn drop(&mut self) {
            // SAFETY: initialised by `posix_spawnattr_init` in `prepare`.
            unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
        }
    }

    /// The NUL-terminated argv/envp the child hands to `posix_spawn`, built
    /// in the parent (the child may not allocate).
    struct Vector {
        _owned: Vec<CString>,
        pointers: Vec<*mut libc::c_char>,
    }

    // SAFETY: immutable after construction; the pointers point into `_owned`.
    unsafe impl Send for Vector {}
    unsafe impl Sync for Vector {}

    impl Vector {
        fn new(items: Vec<CString>) -> Self {
            let mut pointers: Vec<*mut libc::c_char> = items.iter().map(|item| item.as_ptr() as *mut libc::c_char).collect();
            pointers.push(std::ptr::null_mut());
            Vector { _owned: items, pointers }
        }
    }

    fn c_string(bytes: &[u8]) -> std::io::Result<CString> {
        CString::new(bytes).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "a spawn argument holds a NUL byte"))
    }

    /// SETEXEC (the calling process becomes the program), the termination
    /// signals and SIGPIPE at their defaults, an empty mask, and the disclaim.
    fn exec_attrs(setdisclaim: SetDisclaim) -> std::io::Result<Attrs> {
        // SAFETY: a zeroed attr is what `posix_spawnattr_init` expects; each
        // setter writes into it; `Attrs` destroys it when dropped.
        unsafe {
            let mut attrs = Attrs(std::mem::zeroed());
            let failed = libc::posix_spawnattr_init(&mut attrs.0);
            if failed != 0 {
                std::mem::forget(attrs);
                return Err(std::io::Error::from_raw_os_error(failed));
            }
            let mut defaults: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut defaults);
            for signal in crate::process::DEFAULT_SIGNALS.into_iter().chain([libc::SIGPIPE]) {
                libc::sigaddset(&mut defaults, signal);
            }
            let mut mask: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut mask);
            let flags = libc::POSIX_SPAWN_SETEXEC | libc::POSIX_SPAWN_SETSIGDEF | libc::POSIX_SPAWN_SETSIGMASK;
            for failed in [
                libc::posix_spawnattr_setflags(&mut attrs.0, flags as libc::c_short),
                libc::posix_spawnattr_setsigdefault(&mut attrs.0, &defaults),
                libc::posix_spawnattr_setsigmask(&mut attrs.0, &mask),
                setdisclaim(&mut attrs.0, 1),
            ] {
                if failed != 0 {
                    return Err(std::io::Error::from_raw_os_error(failed));
                }
            }
            Ok(attrs)
        }
    }

    pub(super) fn missing() -> std::io::Error {
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this macOS cannot start an agent without the app's privacy permissions (responsibility_spawnattrs_setdisclaim is missing; it exists since macOS 10.14): refused rather than started with them",
        )
    }

    /// The trampoline's half: this process (started as `<exe> MARKER
    /// program args…`) becomes `program`, disclaimed, found on its own
    /// `PATH`. Returns only on failure.
    pub(super) fn exec_disclaimed(program_and_args: &[OsString]) -> std::io::Error {
        let Some(setdisclaim) = setdisclaim() else { return missing() };
        let attrs = match exec_attrs(setdisclaim) {
            Ok(attrs) => attrs,
            Err(err) => return err,
        };
        let argv = match program_and_args.iter().map(|arg| c_string(arg.as_bytes())).collect::<std::io::Result<Vec<_>>>() {
            Ok(argv) if !argv.is_empty() => Vector::new(argv),
            Ok(_) => return std::io::Error::new(std::io::ErrorKind::InvalidInput, "no program to start"),
            Err(err) => return err,
        };
        extern "C" {
            static environ: *const *mut libc::c_char;
        }
        let mut pid: libc::pid_t = 0;
        // SAFETY: NUL-terminated argv over live CStrings; `environ` is this
        // process's own environment; SETEXEC replaces the process on success.
        let failed = unsafe { libc::posix_spawnp(&mut pid, argv.pointers[0], std::ptr::null(), &attrs.0, argv.pointers.as_ptr(), environ) };
        std::io::Error::from_raw_os_error(if failed == 0 { libc::EIO } else { failed })
    }

    /// The child's environment, as std would hand it over.
    fn child_env(cmd: &Command, base: BaseEnv) -> Vec<(OsString, OsString)> {
        let mut env: Vec<(OsString, OsString)> = match base {
            BaseEnv::Inherited => std::env::vars_os().collect(),
            BaseEnv::Cleared => Vec::new(),
        };
        for (key, value) in cmd.get_envs() {
            env.retain(|(existing, _)| existing.as_os_str() != key);
            if let Some(value) = value {
                env.push((key.to_os_string(), value.to_os_string()));
            }
        }
        env
    }

    /// The trampoline's program (its argument after the marker) resolves on
    /// the child's `PATH`.
    pub(super) fn check_trampoline_target(cmd: &Command, base: BaseEnv) -> std::io::Result<()> {
        let Some(target) = cmd.get_args().nth(1) else {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "no program to start"));
        };
        let env = child_env(cmd, base);
        let path_env = env.iter().find(|(key, _)| key == "PATH").map(|(_, value)| value.clone());
        resolve(target, path_env.as_deref(), cmd.get_current_dir()).map(drop)
    }

    pub(super) fn prepare(cmd: &mut Command, base: BaseEnv) -> std::io::Result<()> {
        let Some(setdisclaim) = setdisclaim() else { return Err(missing()) };

        let env = child_env(cmd, base);
        let path_env = env.iter().find(|(key, _)| key == "PATH").map(|(_, value)| value.clone());
        let program = resolve(cmd.get_program(), path_env.as_deref(), cmd.get_current_dir())?;

        let argv = Vector::new(
            std::iter::once(Ok(c_string(cmd.get_program().as_bytes())?))
                .chain(cmd.get_args().map(|arg| c_string(arg.as_bytes())))
                .collect::<std::io::Result<_>>()?,
        );
        let envp = Vector::new(
            env.iter()
                .map(|(key, value)| {
                    let mut pair = key.clone().into_vec();
                    pair.push(b'=');
                    pair.extend_from_slice(value.as_bytes());
                    c_string(&pair)
                })
                .collect::<std::io::Result<_>>()?,
        );
        let program = c_string(program.as_os_str().as_bytes())?;

        let attrs = exec_attrs(setdisclaim)?;

        // SAFETY: runs between fork and exec, after std applied stdio, cwd,
        // the process group and every earlier `pre_exec`. It only calls
        // `posix_spawn` over memory built above: with SETEXEC that is an
        // exec (a syscall wrapper; no allocation, no lock). On success it
        // never returns; a failure goes back to `spawn` as its error.
        unsafe {
            cmd.pre_exec(move || {
                // The whole values, not their fields (edition 2021 would
                // capture `argv.pointers` alone, which is not `Sync`).
                let (program, argv, envp, attrs) = (&program, &argv, &envp, &attrs);
                let mut pid: libc::pid_t = 0;
                let failed = libc::posix_spawn(&mut pid, program.as_ptr(), std::ptr::null(), &attrs.0, argv.pointers.as_ptr(), envp.pointers.as_ptr());
                Err(std::io::Error::from_raw_os_error(if failed == 0 { libc::EIO } else { failed }))
            });
        }
        Ok(())
    }

    /// `program` as `execvp` would find it: a path with a `/` as is
    /// (relative to the child's cwd), else the first executable on the
    /// child's `PATH`.
    fn resolve(program: &OsStr, path_env: Option<&OsStr>, cwd: Option<&Path>) -> std::io::Result<PathBuf> {
        let program_path = Path::new(program);
        if program.as_bytes().contains(&b'/') {
            return Ok(match cwd {
                Some(cwd) if program_path.is_relative() => cwd.join(program_path),
                _ => program_path.to_path_buf(),
            });
        }
        let search = path_env.map(OsStr::to_os_string).unwrap_or_else(|| OsString::from("/usr/bin:/bin:/usr/sbin:/sbin"));
        for dir in std::env::split_paths(&search) {
            let dir = match cwd {
                Some(cwd) if dir.is_relative() => cwd.join(dir),
                _ => dir,
            };
            let candidate = dir.join(program_path);
            let Ok(c_candidate) = CString::new(candidate.as_os_str().as_bytes()) else { continue };
            // SAFETY: `access` over a NUL-terminated path.
            if candidate.is_file() && unsafe { libc::access(c_candidate.as_ptr(), libc::X_OK) } == 0 {
                return Ok(candidate);
            }
        }
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{} is not on the PATH", program.to_string_lossy())))
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::process::Stdio;

    /// The pid a disclaimed `sh` script prints, still running (it waits on
    /// stdin), so its responsibility can be read.
    fn pids_of(script: &str) -> (std::process::Child, Vec<u32>) {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        prepare(&mut cmd, BaseEnv::Inherited).expect("this Mac can disclaim");
        let mut child = cmd.spawn().expect("sh spawns");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let pids = lines.next().expect("a line").unwrap().split_whitespace().map(|pid| pid.parse().unwrap()).collect();
        (child, pids)
    }

    /// #EXP-2820: a disclaimed child, its grandchild and a double-forked
    /// orphan are each responsible for themselves, not for this process.
    #[test]
    fn a_disclaimed_tree_answers_for_itself() {
        let own = std::process::id();
        let parent_responsible = responsible_pid(own).expect("the lookup exists");
        // `$$` = the shell; `sleep &` = a grandchild; `( sleep & )` = a
        // double fork whose sleeper is re-parented to launchd.
        let (mut child, pids) = pids_of("sleep 30 & g=$!; ( sleep 30 & echo $! > \"$TMPDIR/exp-2820-orphan.$$\" ); o=$(cat \"$TMPDIR/exp-2820-orphan.$$\"); rm -f \"$TMPDIR/exp-2820-orphan.$$\"; echo $$ $g $o; read _; kill $g $o");
        assert_eq!(pids[0], child.id(), "SETEXEC keeps std's pid");
        for pid in &pids {
            let responsible = responsible_pid(*pid).expect("a live pid");
            assert_ne!(responsible, own, "pid {pid} answers to the test process");
            assert_ne!(responsible, parent_responsible, "pid {pid} answers to this process's responsible app");
        }
        assert_eq!(responsible_pid(pids[0]), Some(pids[0]), "the disclaimed child answers for itself");
        drop(child.stdin.take());
        let _ = child.wait();
    }

    /// The control: a plain child answers to whoever answers for us.
    #[test]
    fn a_plain_child_answers_to_the_parent() {
        let mut child = Command::new("sleep").arg("30").spawn().expect("sleep spawns");
        let parent_responsible = responsible_pid(std::process::id()).expect("the lookup exists");
        assert_eq!(responsible_pid(child.id()), Some(parent_responsible));
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Env, cwd, args, the process group and the exit code all arrive as
    /// a plain `Command` gives them.
    #[test]
    fn a_disclaimed_spawn_keeps_the_commands_shape() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo \"$EXP_2820_X|$EXP_2820_GONE|$(pwd -P)|$1|$(ps -o pgid= -p $$ | tr -d ' ')|$$\"; exit 7", "sh", "an arg"])
            .env("EXP_2820_X", "set")
            .env_remove("EXP_2820_GONE")
            .current_dir(&dir)
            .stdout(Stdio::piped());
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        prepare(&mut cmd, BaseEnv::Inherited).unwrap();
        let output = cmd.output().unwrap();
        let line = String::from_utf8(output.stdout).unwrap();
        let fields: Vec<&str> = line.trim().split('|').collect();
        assert_eq!(&fields[..4], ["set", "", dir.to_str().unwrap(), "an arg"]);
        assert_eq!(fields[4], fields[5], "its own process group");
        assert_eq!(output.status.code(), Some(7));
    }

    /// A program that is not there fails the spawn, as std's would.
    #[test]
    fn a_missing_program_fails_the_spawn() {
        let mut cmd = Command::new("exp-2820-no-such-program");
        assert_eq!(prepare(&mut cmd, BaseEnv::Inherited).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        let mut cmd = Command::new("/nonexistent/exp-2820");
        prepare(&mut cmd, BaseEnv::Inherited).unwrap();
        assert!(cmd.spawn().is_err());
    }

    /// `env_clear` callers say so, and the child sees only what was set.
    #[test]
    fn a_cleared_environment_stays_cleared() {
        let mut cmd = Command::new("/usr/bin/env");
        cmd.env_clear().env("ONLY", "this").stdout(Stdio::piped());
        prepare(&mut cmd, BaseEnv::Cleared).unwrap();
        let output = cmd.output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "ONLY=this\n");
    }
}

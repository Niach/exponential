//! #EDE-127: a process as `/proc` tells it, for the question whether it
//! belongs to an agent space. The compositor answers it for
//! [`crate::Request::SpaceOfProcess`] with what it launched and what
//! connected to a space's socket; eDE's polkit agent also looks at the
//! environments itself, so a request from a space is refused when the
//! compositor cannot be asked. Elsewhere than Linux there is no `/proc`:
//! every answer is "nothing".
//!
//! #EDE-138: what a space launches runs in a systemd scope of the space's
//! own slice, and its cgroup says so first ([`space_by_cgroup`]): a
//! process keeps its cgroup when it starts a session of its own, empties
//! its environment and lets its parent die. It is a sign, not a wall:
//! every cgroup under the user manager belongs to the user, so a process
//! that works at it can move itself to another one.

use std::path::Path;

use crate::SpaceId;

/// How far up from a process its lineage is followed.
pub const MAX_LINEAGE: usize = 64;

/// The two variables a launch into a space gets from the compositor that
/// name the space's own directory.
const SPACE_VARS: [&str; 2] = ["XDG_RUNTIME_DIR", "WAYLAND_DISPLAY"];

/// The slice of all agent spaces of the compositor whose process id is
/// `compositor`, in the person's user manager. The id is in every unit
/// name: two compositors of one user never share one, and what a crashed
/// compositor left is told apart from a running one's. A `-` in a slice's
/// name is a level, so this one is a child of `app.slice` itself (no
/// parent of its own is left behind when it stops).
pub fn spaces_slice(compositor: u32) -> String {
    format!("app-exponential_p{compositor}.slice")
}

/// The slice of that compositor's space number `space`, a child of
/// [`spaces_slice`].
pub fn space_slice(compositor: u32, space: u32) -> String {
    format!("app-exponential_p{compositor}-s{space}.slice")
}

/// The scope of launch number `launch` into that space.
pub fn launch_scope(compositor: u32, space: u32, launch: u32) -> String {
    format!("exponential-p{compositor}-s{space}-{launch}.scope")
}

/// A [`space_slice`] name read back: the compositor's process id and the
/// space's number.
pub fn parse_space_slice(unit: &str) -> Option<(u32, u32)> {
    let (compositor, space) = unit.strip_prefix("app-exponential_p")?.strip_suffix(".slice")?.split_once("-s")?;
    let number = |text: &str| (!text.is_empty() && text.len() <= 10 && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse::<u32>().ok()).flatten();
    Some((number(compositor)?, number(space)?))
}

/// The space slice a cgroup path runs through
/// (`…/app-exponential_p41.slice/app-exponential_p41-s3.slice/…`): the
/// compositor's process id and the space, `None` for a path of the
/// person's. `cgroup` is `/proc/<pid>/cgroup` as it is (every hierarchy's
/// line is looked at) or a bare path.
pub fn space_in_cgroup(cgroup: &str) -> Option<(u32, SpaceId)> {
    cgroup.lines().flat_map(|line| line.rsplit(':').next().unwrap_or(line).split('/')).find_map(|unit| {
        let (compositor, space) = parse_space_slice(unit)?;
        Some((compositor, SpaceId::new(&format!("space-{space}")).ok()?))
    })
}

/// `/proc/<pid>/cgroup`; `None` when there is no such process.
pub fn cgroup(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()
}

/// The space whose slice `pid`, or a process it descends from, runs in
/// ([`space_in_cgroup`]): the compositor's process id, the space and the
/// process that says so.
pub fn space_by_cgroup(pid: u32) -> Option<(u32, SpaceId, u32)> {
    space_by_cgroup_with(pid, cgroup)
}

/// [`space_by_cgroup`] with the cgroups read through `cgroup_of` (a test's).
pub fn space_by_cgroup_with(pid: u32, cgroup_of: impl Fn(u32) -> Option<String>) -> Option<(u32, SpaceId, u32)> {
    lineage(pid).into_iter().find_map(|stat| space_in_cgroup(&cgroup_of(stat.pid)?).map(|(compositor, space)| (compositor, space, stat.pid)))
}

/// A process's place among the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub pid: u32,
    pub ppid: u32,
    /// Its process group.
    pub pgid: u32,
}

/// `/proc/<pid>/stat`; `None` when there is no such process.
pub fn stat(pid: u32) -> Option<Stat> {
    parse_stat(pid, &std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The fields after the command name, which may hold spaces and parentheses
/// of its own: `pid (comm) state ppid pgrp …`.
pub fn parse_stat(pid: u32, text: &str) -> Option<Stat> {
    let mut fields = text.rsplit_once(')')?.1.split_whitespace();
    let _state = fields.next()?;
    let ppid = fields.next()?.parse().ok()?;
    let pgid = fields.next()?.parse().ok()?;
    Some(Stat { pid, ppid, pgid })
}

/// `pid` and the processes it descends from, nearest first, up to pid 1
/// (not included) and at most [`MAX_LINEAGE`]; empty when it is gone.
pub fn lineage(pid: u32) -> Vec<Stat> {
    let mut line: Vec<Stat> = Vec::new();
    let mut next = pid;
    while next > 1 && line.len() < MAX_LINEAGE && !line.iter().any(|s| s.pid == next) {
        let Some(stat) = stat(next) else { break };
        next = stat.ppid;
        line.push(stat);
    }
    line
}

/// The variables `names` of `pid`'s environment as it started
/// (`/proc/<pid>/environ`); empty when it cannot be read (another user's
/// process, or one that is not dumpable).
pub fn environment(pid: u32, names: &[&str]) -> Vec<(String, String)> {
    let Ok(bytes) = std::fs::read(format!("/proc/{pid}/environ")) else { return Vec::new() };
    bytes
        .split(|b| *b == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok()?.split_once('='))
        .filter(|(name, _)| names.contains(name))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// The space whose directory `path` is in: `<spaces>/space-n/…`, where
/// `spaces` is a compositor's directory of spaces ([`crate::spaces_path`]).
pub fn space_in(path: &Path, spaces: &Path) -> Option<SpaceId> {
    let first = path.strip_prefix(spaces).ok()?.components().next()?;
    let std::path::Component::Normal(name) = first else { return None };
    let name = name.to_str()?;
    name.strip_prefix("space-").filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))?;
    SpaceId::new(name).ok()
}

/// The space `pid`'s own environment points into: its runtime directory
/// or its Wayland socket in the space's directory under `spaces`.
pub fn space_in_environment(pid: u32, spaces: &Path) -> Option<SpaceId> {
    environment(pid, &SPACE_VARS).into_iter().find_map(|(_, value)| space_in(Path::new(&value), spaces))
}

/// The space `pid`'s environment, or the environment of a process it
/// descends from, points into ([`space_in_environment`]), with the process
/// that says so: what a client can tell without the compositor.
pub fn space_by_environment(pid: u32, spaces: &Path) -> Option<(SpaceId, u32)> {
    lineage(pid).into_iter().find_map(|stat| space_in_environment(stat.pid, spaces).map(|space| (space, stat.pid)))
}

/// #EDE-172 (P4): set in every process the compositor starts while it
/// starts its helpers itself (`[session] helpers = "compositor"`), and
/// exported to the user manager by `exponential-session --ready`: the
/// helpers' systemd units are conditioned off by it, and a helper started
/// without its channel (a copy run by hand) knows it is not the one.
pub const HELPERS_ENV: &str = "EDE_HELPERS_SPAWNED";

/// The descriptor a helper finds its control channel at
/// ([`crate::CONTROL_FD_ENV`]) and the one its Wayland connection is at
/// (`WAYLAND_SOCKET`), as [`hand_over`] puts them.
pub const CONTROL_FD: i32 = 3;
pub const WAYLAND_FD: i32 = 4;

/// The variable that names an inherited Wayland connection (libwayland's).
pub const WAYLAND_SOCKET_ENV: &str = "WAYLAND_SOCKET";

/// #EDE-172 (P4): what a helper's pinned environment left out of the
/// compositor's (a JSON object of names and values), so that what the
/// helper starts AS THE PERSON (the shell's launches) gets the person's
/// environment back ([`as_the_person`]); the helper itself never loads it.
pub const PERSON_ENV: &str = "EDE_PERSON_ENV";

/// #EDE-327 (M1): the compositor runs with a file capability, so glibc's
/// loader runs it in AT_SECURE mode and removes these variables from its
/// environment (glibc's `unsecure-envvars.def`, plus every `LD_` and
/// `MALLOC_` one and `GLIBC_TUNABLES`). They are the person's (their
/// `~/.profile`), so `exponential-session` takes them out of the
/// compositor's own start and hands them over in [`SESSION_STRIPPED_ENV`];
/// the compositor gives them back only to what it starts, never to itself.
pub const AT_SECURE_STRIPPED: [&str; 13] = ["GCONV_PATH", "GETCONF_DIR", "HOSTALIASES", "LOCALDOMAIN", "LOCPATH", "NIS_PATH", "NLSPATH", "RESOLV_HOST_CONF", "RES_OPTIONS", "TMPDIR", "TZDIR", "GLIBC_TUNABLES", "MALLOC_ARENA_MAX"];

/// The variable `exponential-session` hands [`AT_SECURE_STRIPPED`]'s
/// values over in (a JSON object of names and values).
pub const SESSION_STRIPPED_ENV: &str = "EDE_SESSION_STRIPPED_ENV";

/// Whether AT_SECURE takes `name` out of the compositor's environment.
pub fn at_secure_strips(name: &str) -> bool {
    AT_SECURE_STRIPPED.contains(&name) || name.starts_with("LD_") || name.starts_with("MALLOC_")
}

/// What `exponential-session` hands over from `env`: those that
/// [`at_secure_strips`], as JSON; `None` when there are none.
pub fn stripped_handoff(env: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>) -> Option<String> {
    let kept: std::collections::BTreeMap<String, String> = env.into_iter().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).filter(|(k, _)| at_secure_strips(k)).collect();
    (!kept.is_empty()).then(|| serde_json::to_string(&kept).unwrap_or_default())
}

/// The handed-over variables in `value`: only names that
/// [`at_secure_strips`] (nothing else can be smuggled in this way).
pub fn read_stripped_handoff(value: &str) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    serde_json::from_str::<std::collections::BTreeMap<String, String>>(value).unwrap_or_default().into_iter().filter(|(k, _)| at_secure_strips(k)).map(|(k, v)| (k.into(), v.into())).collect()
}

/// The variables the compositor pins in a helper's environment; a launch as
/// the person goes without them unless the person had them ([`PERSON_ENV`]).
pub const PINNED_NAMES: [&str; 3] = ["VK_LOADER_LAYERS_DISABLE", "VK_LOADER_LAYERS_ALLOW", "VK_IMPLICIT_LAYER_PATH"];

/// Their values: no implicit Vulkan layer but Mesa's own device_select,
/// only from the system's layer directories (the compositor's `PINNED`).
pub const PINNED: [(&str, &str); 3] = [
    ("VK_LOADER_LAYERS_DISABLE", "~implicit~"),
    ("VK_LOADER_LAYERS_ALLOW", "VK_LAYER_MESA_device_select"),
    ("VK_IMPLICIT_LAYER_PATH", "/usr/local/share/vulkan/implicit_layer.d:/usr/share/vulkan/implicit_layer.d:/etc/vulkan/implicit_layer.d"),
];

/// #EDE-375: what the installed supervisor passes on to the shell, by exact
/// name: the session's, the compositor's hand-over and the locale. The
/// shell draws through wgpu/Vulkan, Mesa and EGL and runs GIO, and reads
/// `EDE_*`/`EXP_*` switches (demo, apps and data folders, tokens): none of
/// that is on it, so the person's programs cannot steer the shell itself.
pub const SHELL_ALLOWED: [&str; 26] = [
    "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TZ", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY", "XAUTHORITY",
    "AT_SPI_BUS_ADDRESS", "RUST_LOG", "RUST_BACKTRACE", "XCURSOR_THEME", "XCURSOR_SIZE", "NOTIFY_SOCKET", "INVOCATION_ID",
    "JOURNAL_STREAM", "SYSTEMD_EXEC_PID", "MANAGERPID", crate::CONTROL_FD_ENV, HELPERS_ENV,
    "XDG_SEAT", "XDG_VTNR", "XDG_CURRENT_DESKTOP",
];

/// …and by prefix: the login's session and the locale; nothing else.
pub const SHELL_ALLOWED_PREFIXES: [&str; 2] = ["XDG_SESSION_", "LC_"];

/// The shell's own `PATH`; the person's goes into [`PERSON_ENV`].
pub const SHELL_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// The shell's XDG search folders, the specification's defaults; the
/// person's go into [`PERSON_ENV`].
pub const SHELL_XDG_DIRS: [(&str, &str); 2] = [("XDG_DATA_DIRS", "/usr/local/share:/usr/share"), ("XDG_CONFIG_DIRS", "/etc/xdg")];

/// The XDG base folders under `HOME`: the shell keeps one only at its default.
pub const XDG_HOMES: [(&str, &str); 4] = [("XDG_DATA_HOME", ".local/share"), ("XDG_CONFIG_HOME", ".config"), ("XDG_CACHE_HOME", ".cache"), ("XDG_STATE_HOME", ".local/state")];

/// #EDE-375: `base` as the installed supervisor starts the shell with it:
/// [`SHELL_ALLOWED`] and [`SHELL_ALLOWED_PREFIXES`] kept, `PATH`
/// ([`SHELL_PATH`]), the XDG search folders ([`SHELL_XDG_DIRS`]) and
/// [`PINNED`] set, an XDG base folder ([`XDG_HOMES`]) only at its default,
/// `XDG_RUNTIME_DIR` the login's own or a private given one
/// ([`login_runtime_dir`]) and the
/// session bus only at `unix:path=$XDG_RUNTIME_DIR/bus`; everything
/// else of the person's (their `PATH` and XDG folders too) saved in
/// [`PERSON_ENV`], on top of what it already held, for the apps the shell
/// launches as the person ([`as_the_person`]). Dev builds keep theirs (the
/// supervisor calls this only when it is the installed one).
pub fn shell_env(base: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let base: Vec<_> = base.into_iter().collect();
    let given = base.iter().find(|(k, _)| k == "XDG_RUNTIME_DIR").map(|(_, v)| v.to_string_lossy().into_owned());
    let runtime = login_runtime_dir(given.as_deref());
    shell_env_with(base, runtime)
}

/// The shell's runtime folder: the login's own `/run/user/<uid>`, else
/// (a login without systemd) `given`, the one the shell was started with;
/// either only when it is a directory of this user's with mode 0700
/// ([`private_dir_of`]), never a symlink.
pub fn login_runtime_dir(given: Option<&str>) -> Option<String> {
    #[cfg(unix)]
    {
        // Safety: getuid cannot fail.
        let uid = unsafe { libc::getuid() };
        pick_runtime_dir(&format!("/run/user/{uid}"), given, uid)
    }
    #[cfg(not(unix))]
    {
        let _ = given;
        None
    }
}

/// [`login_runtime_dir`] with `login`, the login's own folder, for `uid`.
#[cfg(unix)]
pub fn pick_runtime_dir(login: &str, given: Option<&str>, uid: u32) -> Option<String> {
    if std::fs::symlink_metadata(login).is_ok() {
        return private_dir_of(login, uid).then(|| login.to_string());
    }
    given.filter(|g| !g.is_empty() && private_dir_of(g, uid)).map(|g| g.trim_end_matches('/').to_string()).filter(|g| !g.is_empty())
}

/// Whether `path` (not followed) is a directory owned by `uid`, mode 0700.
#[cfg(unix)]
pub fn private_dir_of(path: &str, uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o777 == 0o700)
}

/// [`shell_env`] with `runtime`, the shell's `XDG_RUNTIME_DIR` ([`login_runtime_dir`]);
/// the person's own, when it differs, is theirs ([`PERSON_ENV`]).
pub fn shell_env_with(base: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>, runtime: Option<String>) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    use std::collections::BTreeMap;
    let allowed = |name: &str| SHELL_ALLOWED.contains(&name) || SHELL_ALLOWED_PREFIXES.iter().any(|p| name.starts_with(p));
    let base: Vec<(String, String)> = base.into_iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    let get = |name: &str| base.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    let home = get("HOME");
    let bus = runtime.as_ref().map(|dir| format!("unix:path={dir}/bus"));
    let mut person: BTreeMap<String, String> = BTreeMap::new();
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = Vec::new();
    for (name, value) in &base {
        let at_default = XDG_HOMES.iter().find(|(k, _)| k == name).map(|(_, rel)| home.as_ref().is_some_and(|h| std::path::Path::new(h).join(rel) == std::path::Path::new(value)));
        if name == PERSON_ENV {
            // Below: what the compositor saved is the person's own value.
        } else if PINNED_NAMES.contains(&name.as_str()) {
            // Ours again below; never the person's.
        } else if name == "XDG_RUNTIME_DIR" && runtime.as_ref() == Some(value) {
            // Set below, the login's own.
        } else if allowed(name) || at_default == Some(true) || (name == "DBUS_SESSION_BUS_ADDRESS" && bus.as_ref() == Some(value)) {
            env.push((name.into(), value.into()));
        } else {
            person.insert(name.clone(), value.clone());
        }
    }
    if let Some(saved) = get(PERSON_ENV).and_then(|v| serde_json::from_str::<BTreeMap<String, String>>(&v).ok()) {
        person.extend(saved);
    }
    if let Some(runtime) = runtime {
        env.push(("XDG_RUNTIME_DIR".into(), runtime.into()));
    }
    env.push(("PATH".into(), SHELL_PATH.into()));
    env.extend(SHELL_XDG_DIRS.iter().map(|(k, v)| ((*k).into(), (*v).into())));
    env.extend(PINNED.iter().map(|(k, v)| ((*k).into(), (*v).into())));
    env.push((PERSON_ENV.into(), serde_json::to_string(&person).unwrap_or_default().into()));
    env
}

/// #EDE-172 (P4): `command` (an app the person launches from a helper)
/// starts in the person's environment, not the helper's pinned one: the
/// pins go and what [`PERSON_ENV`] saved comes back. A process with no
/// pinned environment leaves `command` as it is.
pub fn as_the_person(command: &mut std::process::Command) {
    as_the_person_with(command, std::env::var(PERSON_ENV).ok());
}

/// [`as_the_person`] with `saved`, this process's [`PERSON_ENV`].
pub fn as_the_person_with(command: &mut std::process::Command, saved: Option<String>) {
    command.env_remove(PERSON_ENV);
    let Some(saved) = saved else { return };
    for name in PINNED_NAMES {
        command.env_remove(name);
    }
    if let Ok(saved) = serde_json::from_str::<std::collections::BTreeMap<String, String>>(&saved) {
        command.envs(saved);
    }
}

/// This session's compositor starts its helpers itself ([`HELPERS_ENV`]).
pub fn helpers_spawned() -> bool {
    std::env::var_os(HELPERS_ENV).is_some_and(|v| !v.is_empty() && v != "0")
}

/// #EDE-172 (P4): `command` starts with `control` at descriptor
/// [`CONTROL_FD`] ([`crate::CONTROL_FD_ENV`] names it) and `wayland` at
/// [`WAYLAND_FD`] (`WAYLAND_SOCKET`); without one, its variable is not
/// passed on either. No other descriptor of this process goes along (they
/// are closed on exec, as Rust opens them). Both are this process's own
/// until `command` spawns (or is dropped): then they close here.
#[cfg(unix)]
pub fn hand_over(command: &mut std::process::Command, control: Option<std::os::fd::OwnedFd>, wayland: Option<std::os::fd::OwnedFd>) -> std::io::Result<()> {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    // Above every number the child gets, so one dup2 never closes the other's source.
    let high = |fd: Option<std::os::fd::OwnedFd>| fd.map(|fd| rustix::io::fcntl_dupfd_cloexec(&fd, 10)).transpose();
    let (control, wayland) = (high(control)?, high(wayland)?);
    match &control {
        Some(_) => command.env(crate::CONTROL_FD_ENV, CONTROL_FD.to_string()),
        None => command.env_remove(crate::CONTROL_FD_ENV),
    };
    match &wayland {
        Some(_) => command.env(WAYLAND_SOCKET_ENV, WAYLAND_FD.to_string()),
        None => command.env_remove(WAYLAND_SOCKET_ENV),
    };
    let pairs: Vec<(std::os::fd::OwnedFd, i32)> = control.map(|fd| (fd, CONTROL_FD)).into_iter().chain(wayland.map(|fd| (fd, WAYLAND_FD))).collect();
    if pairs.is_empty() {
        return Ok(());
    }
    // Safety: dup2 only, between fork and exec; the sources are open
    // descriptors this closure owns, each above the targets. dup2 leaves
    // the copy open across exec.
    unsafe {
        command.pre_exec(move || {
            for (fd, at) in &pairs {
                if libc::dup2(fd.as_raw_fd(), *at) != *at {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(())
}

/// #EDE-172 (P4): the first thing a helper's `main` does after the crash
/// monitor's dispatch: the descriptors its parent named for it (the control
/// channel, `WAYLAND_SOCKET`) are closed on exec from here on, so nothing
/// it starts before it takes them (its crash monitor) holds them open. A
/// number that is not open, or is not a socket, is left alone.
#[cfg(unix)]
pub fn keep_inherited_to_this_process() {
    for name in [crate::CONTROL_FD_ENV, WAYLAND_SOCKET_ENV] {
        let Some(raw) = std::env::var(name).ok().and_then(|v| v.trim().parse::<i32>().ok()).filter(|fd| *fd > 2) else { continue };
        // Safety: fstat and fcntl on a number only; one that is not open fails.
        let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(raw) };
        if rustix::fs::fstat(fd).is_ok_and(|stat| rustix::fs::FileType::from_raw_mode(stat.st_mode) == rustix::fs::FileType::Socket) {
            let _ = rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::CLOEXEC);
        }
    }
}

/// #EDE-172 (P4): no other process of the person reads this one's memory,
/// descriptors or `/proc` files from now on, nor attaches a debugger
/// (`PR_SET_DUMPABLE 0`; only `CAP_SYS_PTRACE` still can). A helper calls
/// it after the first roundtrip on its Wayland and control connections:
/// the compositor reads a client's executable when it takes it in, and a
/// process that refuses ptrace has none to read. `execve` resets it, so
/// what the helper starts is as it was.
pub fn refuse_ptrace() -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    // Safety: a plain prctl on this process.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_at_secure_variables_are_handed_over_and_nothing_else() {
        let env = [("TMPDIR", "/tmp/n"), ("LD_LIBRARY_PATH", "/opt/x/lib"), ("MALLOC_CHECK_", "3"), ("HOME", "/home/n"), ("PATH", "/usr/bin")].map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v)));
        let handed = stripped_handoff(env).unwrap();
        let back = read_stripped_handoff(&handed);
        let names: Vec<_> = back.iter().map(|(k, _)| k.to_str().unwrap()).collect();
        assert_eq!(names, ["LD_LIBRARY_PATH", "MALLOC_CHECK_", "TMPDIR"]);
        assert!(read_stripped_handoff(r#"{"HOME":"/evil","PATH":"/evil","TMPDIR":"/t"}"#).iter().all(|(k, _)| k == "TMPDIR"), "nothing else smuggled in");
        assert_eq!(stripped_handoff([("HOME".into(), "/h".into())]), None);
        assert!(read_stripped_handoff("garbage").is_empty());
    }

    use super::*;

    /// #EDE-375: the shell gets the allow list and the pins; the rest is
    /// the person's, kept for what it launches.
    #[test]
    fn the_shell_gets_an_allow_list_and_the_person_keeps_the_rest() {
        let base = [
            ("HOME", "/home/p"), ("WAYLAND_DISPLAY", "wayland-1"), ("XDG_RUNTIME_DIR", "/run/user/1000"), ("LC_TIME", "de_AT.UTF-8"), ("EDE_CONTROL_FD", "4"),
            ("VK_INSTANCE_LAYERS", "VK_LAYER_evil"), ("LD_PRELOAD", "/tmp/x.so"), ("GIO_EXTRA_MODULES", "/tmp/gio"), ("GTK_THEME", "Adwaita:dark"),
            ("VK_LOADER_LAYERS_ALLOW", "VK_LAYER_evil"), (PERSON_ENV, r#"{"QT_QPA_PLATFORMTHEME":"gtk3"}"#),
        ];
        let env: std::collections::BTreeMap<String, String> = shell_env_with(base.iter().map(|(k, v)| ((*k).into(), (*v).into())), Some("/run/user/1000".into())).into_iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
        for kept in ["HOME", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "LC_TIME", "EDE_CONTROL_FD"] {
            assert!(env.contains_key(kept), "{kept}");
        }
        for gone in ["VK_INSTANCE_LAYERS", "LD_PRELOAD", "GIO_EXTRA_MODULES", "GTK_THEME"] {
            assert!(!env.contains_key(gone), "{gone}");
        }
        assert_eq!(env["VK_LOADER_LAYERS_ALLOW"], "VK_LAYER_MESA_device_select", "pinned, not the person's");
        let person: std::collections::BTreeMap<String, String> = serde_json::from_str(&env[PERSON_ENV]).unwrap();
        assert_eq!(person.get("GTK_THEME").map(String::as_str), Some("Adwaita:dark"), "the person's, for what the shell launches");
        assert_eq!(person.get("QT_QPA_PLATFORMTHEME").map(String::as_str), Some("gtk3"), "what was already saved stays");
        assert!(!person.contains_key("VK_LOADER_LAYERS_ALLOW"), "a pin is never the person's");
    }

    /// #EDE-375: the person's programs never steer the shell itself: its
    /// switches, tokens, data folder and a planted `PATH` stay out of the
    /// shell's own environment; an app it launches gets them back.
    #[test]
    fn the_shell_runs_on_its_own_names_and_a_launched_app_on_the_persons() {
        let base = [
            ("HOME", "/home/p"), ("XDG_RUNTIME_DIR", "/run/user/1000"), ("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "Exponential"), ("LANG", "de_AT.UTF-8"),
            ("EDE_CONTROL_FD", "3"), ("EDE_HELPERS_SPAWNED", "1"), ("WAYLAND_SOCKET", "4"),
            ("EDE_FACTORY_APPS_DIR", "/tmp/apps"), ("EDE_APPS_DIR", "/tmp/apps"), ("EDE_SHELL_DEMO", "1"), ("EDE_SHELL_SETTINGS_PAGE", "x"), ("EDE_TOKEN", "t"),
            ("EXP_DATA_DIR", "/tmp/exp"), ("EXP_FORCE_CRASH", "1"), ("EXPONENTIAL_DESKTOP_SOCKET", "/tmp/s"),
            ("PATH", "/tmp/planted:/usr/bin"), ("XDG_DATA_DIRS", "/tmp/planted-share:/usr/share"), ("XDG_CONFIG_DIRS", "/tmp/xdg"), ("XDG_MENU_PREFIX", "evil-"),
            ("XDG_DATA_HOME", "/home/p/.local/share"), ("XDG_CONFIG_HOME", "/tmp/conf"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/tmp/fake-bus"),
        ];
        let pairs = shell_env_with(base.iter().map(|(k, v)| ((*k).into(), (*v).into())), Some("/run/user/1000".into()));
        let env: std::collections::BTreeMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
        for gone in ["EDE_FACTORY_APPS_DIR", "EDE_APPS_DIR", "EDE_SHELL_DEMO", "EDE_SHELL_SETTINGS_PAGE", "EDE_TOKEN", "EXP_DATA_DIR", "EXP_FORCE_CRASH", "EXPONENTIAL_DESKTOP_SOCKET", "XDG_MENU_PREFIX", "XDG_CONFIG_HOME", "DBUS_SESSION_BUS_ADDRESS"] {
            assert!(!env.contains_key(gone), "{gone} reached the shell");
        }
        for kept in ["HOME", "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "LANG", "EDE_CONTROL_FD", "EDE_HELPERS_SPAWNED", "WAYLAND_SOCKET", "XDG_DATA_HOME"] {
            assert_eq!(env.get(kept).map(String::as_str), base.iter().find(|(k, _)| *k == kept).map(|(_, v)| *v), "{kept}");
        }
        assert_eq!(env["PATH"], SHELL_PATH, "the shell's own PATH, never a planted one");
        assert_eq!(env["XDG_DATA_DIRS"], "/usr/local/share:/usr/share");
        assert_eq!(env["XDG_CONFIG_DIRS"], "/etc/xdg");
        // The login's folder as given, not this machine's (a runner's uid has its own or none).
        let bus = shell_env_with([("XDG_RUNTIME_DIR", "/run/user/1000"), ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")].iter().map(|(k, v)| ((*k).into(), (*v).into())), Some("/run/user/1000".into()));
        assert!(bus.iter().any(|(k, v)| k == "DBUS_SESSION_BUS_ADDRESS" && v == "unix:path=/run/user/1000/bus"), "the login's own bus stays");
        let planted = shell_env_with([("XDG_RUNTIME_DIR", "/tmp/planted"), ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/tmp/planted/bus")].iter().map(|(k, v)| ((*k).into(), (*v).into())), Some("/run/user/1000".into()));
        assert!(planted.iter().any(|(k, v)| k == "XDG_RUNTIME_DIR" && v == "/run/user/1000"), "the login's runtime folder, never the person's");
        assert!(!planted.iter().any(|(k, _)| k == "DBUS_SESSION_BUS_ADDRESS"), "a bus in a planted folder");
        let saved: std::collections::BTreeMap<String, String> = serde_json::from_str(&planted.iter().find(|(k, _)| k == PERSON_ENV).unwrap().1.to_string_lossy()).unwrap();
        assert_eq!(saved.get("XDG_RUNTIME_DIR").map(String::as_str), Some("/tmp/planted"), "the person's, for what the shell launches");

        // An app the shell launches: the person's PATH and folders, back.
        let mut command = std::process::Command::new("true");
        command.env_clear().envs(pairs.iter().cloned());
        as_the_person_with(&mut command, Some(env[PERSON_ENV].clone()));
        let launched: std::collections::BTreeMap<String, String> = command.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().into_owned(), v?.to_string_lossy().into_owned()))).collect();
        assert_eq!(launched["PATH"], "/tmp/planted:/usr/bin");
        assert_eq!(launched["XDG_DATA_DIRS"], "/tmp/planted-share:/usr/share");
        assert_eq!(launched["XDG_CONFIG_HOME"], "/tmp/conf");
        assert_eq!(launched["EXP_DATA_DIR"], "/tmp/exp");
        assert!(!launched.contains_key(PERSON_ENV));
    }
    /// #EDE-375: the login's `/run/user/<uid>`; without it (no systemd) the
    /// given folder, only when it is the user's own with mode 0700.
    #[cfg(unix)]
    #[test]
    fn the_runtime_folder_is_the_logins_or_a_private_given_one() {
        use std::os::unix::fs::PermissionsExt;
        let uid = unsafe { libc::getuid() };
        let tmp = tempfile_dir();
        let login = tmp.join("run-user");
        let given = tmp.join("given");
        std::fs::create_dir(&given).unwrap();
        std::fs::set_permissions(&given, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (login_s, given_s) = (login.to_string_lossy().into_owned(), given.to_string_lossy().into_owned());
        assert_eq!(pick_runtime_dir(&login_s, Some(&given_s), uid), Some(given_s.clone()), "no login folder: the given private one");
        std::fs::set_permissions(&given, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(pick_runtime_dir(&login_s, Some(&given_s), uid), None, "a readable one is refused");
        std::fs::set_permissions(&given, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(pick_runtime_dir(&login_s, Some(&given_s), uid.wrapping_add(1)), None, "another user's is refused");
        let link = tmp.join("link");
        std::os::unix::fs::symlink(&given, &link).unwrap();
        assert_eq!(pick_runtime_dir(&login_s, Some(&link.to_string_lossy()), uid), None, "a symlink is refused");
        assert_eq!(pick_runtime_dir(&login_s, None, uid), None);
        std::fs::create_dir(&login).unwrap();
        std::fs::set_permissions(&login, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(pick_runtime_dir(&login_s, Some(&given_s), uid), Some(login_s.clone()), "the login's own wins");
        std::fs::set_permissions(&login, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(pick_runtime_dir(&login_s, Some(&given_s), uid), None, "a login folder that is not private: none, not the given one");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    fn tempfile_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ede-protocol-runtime-{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(target_os = "linux")]
    use std::process::{Command, Stdio};

    #[test]
    fn a_stat_line_whatever_the_command_name_holds() {
        assert_eq!(parse_stat(42, "42 (sleep) S 7 42 7 0 -1"), Some(Stat { pid: 42, ppid: 7, pgid: 42 }));
        assert_eq!(parse_stat(42, "42 (a) b (c) S 7 9 7 0 -1"), Some(Stat { pid: 42, ppid: 7, pgid: 9 }), "parentheses and spaces in the name");
        assert_eq!(parse_stat(42, "42 (x)"), None);
        assert_eq!(parse_stat(42, ""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_lineage_runs_from_the_process_up_to_init() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let line = lineage(child.id());
        assert_eq!(line[0].pid, child.id());
        assert_eq!(line[1].pid, std::process::id(), "its parent next");
        assert!(line.iter().all(|s| s.pid > 1) && line.len() <= MAX_LINEAGE);
        let _ = child.kill();
        let _ = child.wait();
        assert!(lineage(u32::MAX).is_empty(), "no such process");
        assert!(lineage(1).is_empty() && lineage(0).is_empty());
    }

    /// #EDE-138: the unit names and what reads them back are one pair.
    #[test]
    fn a_cgroup_under_a_spaces_slice_names_its_space() {
        assert_eq!(spaces_slice(41), "app-exponential_p41.slice");
        assert_eq!(space_slice(41, 3), "app-exponential_p41-s3.slice");
        assert_eq!(launch_scope(41, 3, 7), "exponential-p41-s3-7.scope");
        assert_eq!(parse_space_slice(&space_slice(41, 3)), Some((41, 3)));
        for not_a_space in ["app-exponential_p41.slice", "app-exponential.slice", "app-exponential_p-s3.slice", "app-exponential_p41-s.slice", "app-exponential_p41-s3.scope", "app-exponential_p41-sx.slice", "app-exponential_p4x-s3.slice", "xapp-exponential_p41-s3.slice", "app-exponential_p41-s3-1.slice", "app-exponential_p99999999999-s1.slice", "app-exponential-p41-s3.slice"] {
            assert_eq!(parse_space_slice(not_a_space), None, "{not_a_space}");
        }
        let space = |cgroup: &str| space_in_cgroup(cgroup).map(|(compositor, space)| (compositor, space.as_str().to_string()));
        let user = "/user.slice/user-1000.slice/user@1000.service";
        let slices = "app.slice/app-exponential_p41.slice/app-exponential_p41-s3.slice";
        assert_eq!(space(&format!("0::{user}/{slices}/exponential-p41-s3-7.scope\n")), Some((41, "space-3".into())), "a launch");
        assert_eq!(space(&format!("0::{user}/{slices}/exponential-p41-s3-session.scope/app.slice/snap.firefox.firefox-1f.scope\n")), Some((41, "space-3".into())), "what the space's own manager started");
        assert_eq!(space(&format!("{user}/{slices}")), Some((41, "space-3".into())), "a bare path");
        assert_eq!(space(&format!("12:pids:/x\n1:name=systemd:{user}/{slices}/a.scope\n0::/\n")), Some((41, "space-3".into())), "a v1 hierarchy's line");
        assert_eq!(space("0::/user.slice/user-1000.slice/session-3.scope\n"), None, "the person's login session");
        assert_eq!(space(&format!("0::{user}/app.slice/app-exponential_p41.slice/x.scope\n")), None, "the slice of all spaces is no space");
        assert_eq!(space(&format!("0::{user}/app.slice/app-flatpak-org.x.Y-1234.scope\n")), None);
        assert_eq!(space(""), None);
    }

    /// A process and what it starts are in one cgroup: this test's own is
    /// nobody's space, and neither is a child's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_of_the_person_is_in_no_spaces_slice() {
        assert!(cgroup(std::process::id()).is_some());
        assert_eq!(cgroup(u32::MAX), None, "no such process");
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        assert_eq!(space_by_cgroup(child.id()), None);
        // The nearest process that is in a space's slice answers: here the
        // child's parent, this test.
        let own = std::process::id();
        let in_space = |pid: u32| (pid == own).then(|| "0::/user.slice/a/app-exponential_p9.slice/app-exponential_p9-s2.slice/x.scope\n".to_string()).or_else(|| cgroup(pid));
        assert_eq!(space_by_cgroup_with(child.id(), in_space).map(|(compositor, space, pid)| (compositor, space.as_str().to_string(), pid)), Some((9, "space-2".into(), own)));
        let _ = child.kill();
        let _ = child.wait();
    }

    /// #EDE-172 (P4): a child started with [`hand_over`] finds its two
    /// descriptors at 3 and 4, named by their variables; without them,
    /// their variables do not go along.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_finds_what_it_is_handed_at_3_and_4() {
        use std::os::unix::net::UnixStream;
        let (control, _control_peer) = UnixStream::pair().unwrap();
        let (wayland, _wayland_peer) = UnixStream::pair().unwrap();
        let script = r#"for fd in 3 4; do [ -S /proc/self/fd/$fd ] && printf '%s ' "$fd:socket"; done; printf '|%s|%s' "$EDE_CONTROL_FD" "$WAYLAND_SOCKET""#;
        let mut handed = Command::new("sh");
        handed.args(["-c", script]).env(crate::CONTROL_FD_ENV, "9").env(WAYLAND_SOCKET_ENV, "9");
        hand_over(&mut handed, Some(control.into()), Some(wayland.into())).unwrap();
        let out = String::from_utf8(handed.output().unwrap().stdout).unwrap();
        assert_eq!(out, "3:socket 4:socket |3|4", "{out}");
        let mut bare = Command::new("sh");
        bare.args(["-c", script]).env(crate::CONTROL_FD_ENV, "9").env(WAYLAND_SOCKET_ENV, "9");
        hand_over(&mut bare, None, None).unwrap();
        assert_eq!(String::from_utf8(bare.output().unwrap().stdout).unwrap(), "||", "no descriptor and no variable");
    }

    /// #EDE-172 (P4): an app launched from a pinned helper gets the
    /// person's environment back; elsewhere a command stays as it is.
    #[test]
    fn a_launch_as_the_person_gets_the_persons_environment_back() {
        let saved = serde_json::json!({"LD_PRELOAD": "/opt/mangohud.so", "VK_ICD_FILENAMES": "/opt/icd.json"}).to_string();
        let child_env = |command: &std::process::Command| command.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect::<std::collections::BTreeMap<_, _>>();
        let mut launch = std::process::Command::new("true");
        as_the_person_with(&mut launch, Some(saved));
        let env = child_env(&launch);
        assert_eq!(env.get("LD_PRELOAD"), Some(&Some("/opt/mangohud.so".to_string())));
        assert_eq!(env.get("VK_ICD_FILENAMES"), Some(&Some("/opt/icd.json".to_string())));
        assert_eq!(env.get("VK_LOADER_LAYERS_DISABLE"), Some(&None), "the pin goes");
        assert_eq!(env.get(PERSON_ENV), Some(&None), "and so does what it was saved in");
        let mut plain = std::process::Command::new("true");
        as_the_person_with(&mut plain, None);
        assert_eq!(child_env(&plain).into_iter().filter(|(_, v)| v.is_some()).count(), 0, "nothing set without a pinned environment");
    }

    #[test]
    fn a_path_in_a_spaces_directory_names_its_space() {
        let spaces = Path::new("/run/user/1000/exponential-desktop/wayland-1.spaces");
        let space = |p: &str| space_in(Path::new(p), spaces).map(|s| s.as_str().to_string());
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces/space-3"), Some("space-3".into()));
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces/space-12/wayland-0"), Some("space-12".into()));
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces/space-2/home/config"), Some("space-2".into()));
        assert_eq!(space("/run/user/1000"), None, "the person's runtime directory");
        assert_eq!(space("wayland-1"), None, "a relative socket name");
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces"), None);
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces/../wayland-1.sock"), None);
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces/space-"), None);
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-1.spaces/spacey"), None);
        assert_eq!(space("/run/user/1000/exponential-desktop/wayland-2.spaces/space-3"), None, "another compositor's");
    }

    /// A process started with a space's runtime directory is the space's, and
    /// so is what it starts with an environment of its own; the person's
    /// environment is nobody's space.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_environment_of_a_process_or_its_ancestors_names_its_space() {
        let spaces = std::env::temp_dir().join(format!("ede-protocol-{}.spaces", std::process::id()));
        let dir = spaces.join("space-4");
        let mut shell = Command::new("sh")
            .args(["-c", "env -i sleep 30 & echo $!; wait"])
            .env("XDG_RUNTIME_DIR", &dir)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(shell.stdout.as_mut().unwrap()), &mut line).unwrap();
        let cleared: u32 = line.trim().parse().unwrap();
        // `$!` comes before the fork has run `env`, and `env` before `sleep`.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !std::fs::read_to_string(format!("/proc/{cleared}/comm")).is_ok_and(|comm| comm.trim() == "sleep") {
            assert!(std::time::Instant::now() < deadline, "the cleared child never ran sleep");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(space_in_environment(shell.id(), &spaces).map(|s| s.as_str().to_string()), Some("space-4".into()));
        assert_eq!(space_in_environment(cleared, &spaces), None, "its own environment is empty");
        assert_eq!(space_by_environment(cleared, &spaces).map(|(s, pid)| (s.as_str().to_string(), pid)), Some(("space-4".into(), shell.id())), "its parent's names the space");
        let mut person = Command::new("sleep").arg("30").env("XDG_RUNTIME_DIR", "/run/user/1000").env("WAYLAND_DISPLAY", "wayland-1").spawn().unwrap();
        assert_eq!(space_by_environment(person.id(), &spaces), None);
        for child in [&mut shell, &mut person] {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = Command::new("kill").arg(cleared.to_string()).status();
    }
}

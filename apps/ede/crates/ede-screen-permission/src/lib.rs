//! #EDE-327: the screen permission helper, `/usr/libexec/exponential-screen-permission
//! withdraw|restore [<app> <permission>]` (no more: the CLI's computer use). pkexec runs it as root for the person who asked
//! (`PKEXEC_UID`); polkit decides per argument
//! (`at.exponential.desktop.screen-permission.policy`): `withdraw` is
//! allowed to the active session's person, `restore` takes an
//! administrator's password every time, both are refused to an agent
//! space (`00-00-exponential-agent-spaces.rules`).
//!
//! It keeps one record per user, `/var/lib/exponential-desktop/screen/<uid>`
//! ([`DIR`]): present = that person withdrew the CLI daemon's screen
//! permission. It takes no other input: no path, no uid but pkexec's, no
//! environment but `PKEXEC_UID`. It refuses unless it runs as root and
//! `PKEXEC_UID` is the plain number of an existing user other than root,
//! so a direct run, or root's without pkexec, does nothing. Every path
//! component is opened without following a link, the record is written
//! to a temporary file in the same directory and renamed over (a link or
//! anything else at the record's name is replaced, never followed), and
//! the directory must be root's alone.

use std::{
    ffi::{CStr, CString, OsStr, OsString},
    os::{fd::FromRawFd, unix::ffi::OsStrExt},
    path::Path,
};

/// Where the records live (`ede_protocol::screen::DIR`).
pub const DIR: &str = "/var/lib/exponential-desktop/screen";

/// What the person asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// Keep the record: the signed CLI daemon no longer uses the screen.
    Withdraw,
    /// Remove it: the signed CLI daemon uses the screen without asking again.
    Restore,
}

const USAGE: &str = "usage: exponential-screen-permission withdraw|restore [<app> <permission>] (run by pkexec)";

/// The first argument: `withdraw` or `restore`; then nothing (the CLI's
/// computer use) or an app id and a permission ([`subject`]).
pub fn verb(args: &[OsString]) -> Result<Verb, String> {
    let verb = match args.first() {
        Some(one) if one == "withdraw" => Verb::Withdraw,
        Some(one) if one == "restore" => Verb::Restore,
        _ => return Err(USAGE.into()),
    };
    subject(args)?;
    Ok(verb)
}

/// #EDE-327 (the architect, for every app and all three permissions):
/// which app's permission: the CLI's computer use without more arguments
/// (`None`: on every server and account it is kept for), else
/// `<app> <permission>` (`exponential-cli:<binding>` or `sha256:<hex>`;
/// `computerUse`, `screenMemoryRead`, `voiceScreenRead`).
pub fn subject(args: &[OsString]) -> Result<(Option<ede_grants::App>, ede_grants::Permission), String> {
    use ede_grants::{App, Permission};
    match args {
        [_] => Ok((None, Permission::ComputerUse)),
        [_, app, permission] => {
            let app = App::new(app.to_str().ok_or(USAGE)?).map_err(|_| USAGE.to_string())?;
            let permission = match permission.to_str() {
                Some("computerUse") => Permission::ComputerUse,
                Some("screenMemoryRead") => Permission::ScreenMemoryRead,
                Some("voiceScreenRead") => Permission::VoiceScreenRead,
                _ => return Err(USAGE.into()),
            };
            Ok((Some(app), permission))
        }
        _ => Err(USAGE.into()),
    }
}

/// Whose record: pkexec's `PKEXEC_UID`, when this runs as root (real and
/// effective `uid`s, `ids`) and it is the plain decimal number of a user
/// other than root that `exists`.
pub fn target(ids: (u32, u32), pkexec_uid: Option<&OsStr>, exists: impl Fn(u32) -> bool) -> Result<u32, String> {
    if ids != (0, 0) {
        return Err("this runs as root, through pkexec only".into());
    }
    let Some(raw) = pkexec_uid else { return Err("PKEXEC_UID is not set: this runs through pkexec only".into()) };
    let raw = raw.as_bytes();
    let plain = !raw.is_empty() && raw.len() <= 10 && raw.iter().all(u8::is_ascii_digit) && (raw[0] != b'0' || raw.len() == 1);
    let uid = plain.then(|| std::str::from_utf8(raw).ok()?.parse::<u32>().ok()).flatten().ok_or("PKEXEC_UID is not a user id")?;
    if uid == 0 || uid == u32::MAX {
        return Err("PKEXEC_UID names no person".into());
    }
    if !exists(uid) {
        return Err(format!("no user {uid}"));
    }
    Ok(uid)
}

/// Whether user `uid` exists (the password database).
pub fn user_exists(uid: u32) -> bool {
    let mut buf = vec![0u8; 16 * 1024];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // Safety: every pointer is to a live buffer of the size given.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr().cast(), buf.len(), &mut found) };
    rc == 0 && !found.is_null()
}

/// Applies `verb` to user `uid`'s record in `dir`, which must be a
/// directory owned by `owner` (root; a test's own runner) that nobody else
/// may write, reached without following a link.
pub fn apply(dir: &Path, owner: u32, uid: u32, verb: Verb) -> Result<(), String> {
    let fd = roots_dir(dir, owner)?;
    let name = CString::new(uid.to_string()).expect("digits");
    match verb {
        Verb::Withdraw => write_record(&fd, &name, b"withdrawn\n"),
        Verb::Restore => {
            // Safety: fd is a directory we opened; name is a C string.
            if unsafe { libc::unlinkat(fd.0, name.as_ptr(), 0) } != 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("removing the record: {e}"));
                }
            }
            sync(&fd);
            Ok(())
        }
    }
}

/// `dir`, a directory owned by `owner` that nobody else may write.
fn roots_dir(dir: &Path, owner: u32) -> Result<Fd, String> {
    let fd = open_dir(dir)?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // Safety: fd is ours and open; st is a valid buffer.
    if unsafe { libc::fstat(fd.0, &mut st) } != 0 {
        return Err(format!("{}: {}", dir.display(), std::io::Error::last_os_error()));
    }
    if st.st_mode & libc::S_IFMT != libc::S_IFDIR || st.st_uid != owner || st.st_mode & 0o022 != 0 {
        return Err(format!("{} is not root's alone", dir.display()));
    }
    Ok(fd)
}

/// #EDE-327 (the reader's 3): after every change it made to user `uid`'s
/// answers, the helper rewrites `<uid>.changed` in `dir` (the record's
/// directory, which the person's compositor watches): the compositor then
/// reads the person's answers from the grants service again. Its content
/// is only the time; nothing reads it.
pub fn mark_changed(dir: &Path, owner: u32, uid: u32) -> Result<(), String> {
    let fd = roots_dir(dir, owner)?;
    let name = CString::new(format!("{uid}.changed")).expect("digits");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    write_record(&fd, &name, format!("{now}\n").as_bytes())
}

fn write_record(dir: &Fd, name: &CStr, content: &[u8]) -> Result<(), String> {
    let tmp = CString::new(format!(".{}.{}.tmp", name.to_str().unwrap_or_default(), std::process::id())).expect("no NUL");
    // A stale one of ours (a crash) goes; anything else at that name too.
    // Safety: as above.
    unsafe { libc::unlinkat(dir.0, tmp.as_ptr(), 0) };
    // Safety: as above; O_EXCL + O_NOFOLLOW: a new regular file or nothing.
    let raw = unsafe { libc::openat(dir.0, tmp.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o644 as libc::c_uint) };
    if raw < 0 {
        return Err(format!("creating the record: {}", std::io::Error::last_os_error()));
    }
    // Safety: raw is a descriptor we own from here.
    let mut file = unsafe { std::fs::File::from_raw_fd(raw) };
    let written = (|| {
        use std::io::Write;
        // Safety: the descriptor is the file's.
        if unsafe { libc::fchmod(raw, 0o644) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        file.write_all(content)?;
        file.sync_all()
    })();
    drop(file);
    // Safety: as above; renameat replaces whatever is at `name` (a link
    // included) without following it.
    let renamed = written.and_then(|()| match unsafe { libc::renameat(dir.0, tmp.as_ptr(), dir.0, name.as_ptr()) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    });
    if let Err(e) = renamed {
        // Safety: as above.
        unsafe { libc::unlinkat(dir.0, tmp.as_ptr(), 0) };
        return Err(format!("keeping the record: {e}"));
    }
    sync(dir);
    Ok(())
}

/// An open descriptor, closed on drop.
struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        // Safety: ours, closed once.
        unsafe { libc::close(self.0) };
    }
}

fn sync(dir: &Fd) {
    // Safety: ours and open.
    unsafe { libc::fsync(dir.0) };
}

/// `dir`, absolute, opened one component at a time from `/`, none of them
/// a link.
fn open_dir(dir: &Path) -> Result<Fd, String> {
    if !dir.is_absolute() {
        return Err(format!("{} is not absolute", dir.display()));
    }
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // Safety: a C string literal.
    let root = unsafe { libc::open(c"/".as_ptr(), flags) };
    if root < 0 {
        return Err(format!("/: {}", std::io::Error::last_os_error()));
    }
    let mut at = Fd(root);
    for part in dir.components().skip(1) {
        let std::path::Component::Normal(part) = part else { return Err(format!("{}: not a plain path", dir.display())) };
        let part = CString::new(part.as_bytes()).map_err(|_| format!("{}: a NUL in it", dir.display()))?;
        // Safety: `at` is an open directory; part a C string.
        let next = unsafe { libc::openat(at.0, part.as_ptr(), flags) };
        if next < 0 {
            return Err(format!("{}: {}", dir.display(), std::io::Error::last_os_error()));
        }
        at = Fd(next);
    }
    Ok(at)
}

/// #EDE-327 (piece A): `verb` in the grants store (`dir`, `owner`'s) for
/// user `uid` and `app`'s `permission`: a withdraw keeps it withdrawn; a
/// restore forgets it (a withdraw or a stored Don't allow), so the
/// compositor asks once again (never a grant: only the checked compositor
/// grants, after the person's own Allow).
/// `None` = the CLI on every server and account the store keeps it for.
pub fn grants(dir: &Path, owner: u32, uid: u32, verb: Verb, app: Option<&ede_grants::App>, permission: ede_grants::Permission) -> Result<(), String> {
    use ede_grants::{store, State};
    store::update(dir, owner, uid, |doc| {
        let apps: Vec<ede_grants::App> = match app {
            Some(app) => vec![app.clone()],
            None => doc.entries.iter().filter(|e| e.app.signed() && e.permission == permission).map(|e| e.app.clone()).collect(),
        };
        for app in apps {
            match verb {
                Verb::Withdraw => doc.set(store::Entry { app, permission, state: State::Withdrawn, key: None, floor: None, host: None, email: None, at: store::now() })?,
                Verb::Restore => doc.forget(&app, permission),
            }
        }
        Ok(())
    })
}

/// The whole run: `args` (without the program name), this process's real
/// and effective `ids`, `PKEXEC_UID`, the store `dir` and its `owner`.
pub fn run(args: &[OsString], ids: (u32, u32), pkexec_uid: Option<&OsStr>, dir: &Path, owner: u32, exists: impl Fn(u32) -> bool) -> Result<(u32, Verb), String> {
    let verb = verb(args)?;
    let uid = target(ids, pkexec_uid, exists)?;
    // The old record (`DIR`) is the CLI's computer use alone.
    if args.len() == 1 {
        apply(dir, owner, uid, verb)?;
    }
    Ok((uid, verb))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    fn me() -> u32 {
        // Safety: no preconditions.
        unsafe { libc::geteuid() }
    }

    fn store() -> tempfile_lite::Dir {
        let dir = tempfile_lite::Dir::new();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    #[test]
    fn only_root_through_pkexec_for_an_existing_person() {
        let any = |_| true;
        assert_eq!(target((0, 0), Some(OsStr::new("1000")), any), Ok(1000));
        assert!(target((1000, 1000), Some(OsStr::new("1000")), any).is_err(), "a direct run");
        assert!(target((1000, 0), Some(OsStr::new("1000")), any).is_err(), "setuid is not root");
        assert!(target((0, 0), None, any).is_err(), "root without pkexec");
        for bad in ["", "0", "00", "01000", "+1000", "-1", " 1000", "1000 ", "10x", "4294967295", "99999999999", "1e3"] {
            assert!(target((0, 0), Some(OsStr::new(bad)), any).is_err(), "{bad:?}");
        }
        assert!(target((0, 0), Some(OsStr::new("1000")), |_| false).is_err(), "no such user");
        assert!(user_exists(0) && !user_exists(u32::MAX - 7));
    }

    #[test]
    fn every_change_marks_the_watched_directory() {
        let dir = store();
        mark_changed(dir.path(), me(), 1000).unwrap();
        let first = std::fs::read_to_string(dir.path().join("1000.changed")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        mark_changed(dir.path(), me(), 1000).unwrap();
        assert_ne!(std::fs::read_to_string(dir.path().join("1000.changed")).unwrap(), first, "rewritten each time");
        assert!(!dir.path().join("1000").exists(), "never the record (a withdraw)");
        assert!(mark_changed(dir.path(), me() + 1, 1000).is_err(), "only in a directory root keeps alone");
    }

    #[test]
    fn one_argument_and_nothing_else() {
        assert_eq!(verb(&os(&["withdraw"])), Ok(Verb::Withdraw));
        assert_eq!(verb(&os(&["restore"])), Ok(Verb::Restore));
        assert_eq!(verb(&os(&["restore", "exponential-cli:0123456789abcdef0123456789abcdef", "screenMemoryRead"])), Ok(Verb::Restore));
        assert_eq!(subject(&os(&["withdraw", "exponential-cli:0123456789abcdef0123456789abcdef", "voiceScreenRead"])).unwrap().1, ede_grants::Permission::VoiceScreenRead);
        for bad in [&[][..], &["withdraw", "1001"], &["restore", "/tmp/x"], &["--dir", "/tmp", "withdraw"], &["Withdraw"], &["restore", "evil", "computerUse"], &["restore", "exponential-cli", "everything"], &["restore", "exponential-cli", "computerUse", "x"], &["restore", "exponential-app", "computerUse"], &["restore", "exponential-cli", "computerUse"]] {
            assert!(verb(&os(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn withdraw_and_restore_keep_one_record_for_pkexecs_user_alone() {
        let dir = store();
        let run_as = |args: &[&str], uid: &str| run(&os(args), (0, 0), Some(OsStr::new(uid)), dir.path(), me(), |_| true);
        assert_eq!(run_as(&["withdraw"], "1000"), Ok((1000, Verb::Withdraw)));
        let record = dir.path().join("1000");
        let meta = std::fs::symlink_metadata(&record).unwrap();
        assert!(meta.is_file() && meta.mode() & 0o7777 == 0o644, "{:o}", meta.mode());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file left");
        assert_eq!(run_as(&["withdraw"], "1000"), Ok((1000, Verb::Withdraw)), "again: still one");
        assert_eq!(run_as(&["restore"], "1001"), Ok((1001, Verb::Restore)), "another's restore is theirs");
        assert!(record.exists());
        assert_eq!(run_as(&["restore"], "1000"), Ok((1000, Verb::Restore)));
        assert!(!record.exists());
        assert_eq!(run_as(&["restore"], "1000"), Ok((1000, Verb::Restore)), "nothing to remove");
        assert!(run(&os(&["withdraw"]), (1000, 1000), Some(OsStr::new("1000")), dir.path(), me(), |_| true).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "a refused run writes nothing");
    }

    #[test]
    fn links_are_replaced_or_refused_never_followed() {
        let dir = store();
        let elsewhere = store();
        let victim = elsewhere.path().join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join("1000")).unwrap();
        apply(dir.path(), me(), 1000, Verb::Withdraw).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep", "the link's target is untouched");
        assert!(std::fs::symlink_metadata(dir.path().join("1000")).unwrap().is_file(), "the link was replaced");
        std::os::unix::fs::symlink(&victim, dir.path().join("1001")).unwrap();
        apply(dir.path(), me(), 1001, Verb::Restore).unwrap();
        assert!(victim.exists(), "restore removes the link, not its target");
        // The store reached through a link: refused.
        let link = elsewhere.path().join("store");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert!(apply(&link, me(), 1000, Verb::Withdraw).is_err());
        // A store others may write, or someone else's: refused.
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(apply(dir.path(), me(), 1000, Verb::Restore).is_err());
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(apply(dir.path(), me().wrapping_add(1), 1000, Verb::Restore).is_err());
        assert!(apply(Path::new("relative"), me(), 1000, Verb::Restore).is_err());
    }

    #[test]
    fn the_grants_store_gets_the_withdraw_and_forgets_on_restore() {
        use ede_grants::{store as grants_store, App, Permission, State};
        let dir = store();
        let cli = App::cli("0123456789abcdef0123456789abcdef").unwrap();
        grants(dir.path(), me(), 1000, Verb::Withdraw, Some(&cli), Permission::ComputerUse).unwrap();
        assert_eq!(grants_store::read(dir.path(), me(), 1000).unwrap().state(&cli, Permission::ComputerUse).map(|e| e.state), Some(State::Withdrawn));
        grants(dir.path(), me(), 1000, Verb::Restore, Some(&cli), Permission::ComputerUse).unwrap();
        assert_eq!(grants_store::read(dir.path(), me(), 1000).unwrap().state(&cli, Permission::ComputerUse), None, "asked once again, never granted");
        // Every app and permission: a stored Don't allow is forgotten too.
        let app = App::new(&format!("sha256:{}", "ab".repeat(32))).unwrap();
        grants_store::update(dir.path(), me(), 1000, |d| d.set(grants_store::Entry { app: app.clone(), permission: Permission::ScreenMemoryRead, state: State::Denied, key: None, floor: None, host: None, email: None, at: 1 })).unwrap();
        grants(dir.path(), me(), 1000, Verb::Restore, Some(&app), Permission::ScreenMemoryRead).unwrap();
        assert!(grants_store::read(dir.path(), me(), 1000).unwrap().entries.is_empty());
        // #EDE-327 (M5): no app named = the CLI on every server and account.
        let other = App::cli("fedcba9876543210fedcba9876543210").unwrap();
        for app in [&cli, &other] {
            grants_store::update(dir.path(), me(), 1000, |d| d.set(grants_store::Entry { app: app.clone(), permission: Permission::ComputerUse, state: State::Granted, key: None, floor: None, host: Some("app.exponential.at".into()), email: None, at: 1 })).unwrap();
        }
        grants(dir.path(), me(), 1000, Verb::Withdraw, None, Permission::ComputerUse).unwrap();
        let doc = grants_store::read(dir.path(), me(), 1000).unwrap();
        assert!(doc.entries.iter().all(|e| e.state == State::Withdrawn && e.host.as_deref() == Some("app.exponential.at")), "{:?}", doc.entries);
        grants(dir.path(), me(), 1000, Verb::Restore, None, Permission::ComputerUse).unwrap();
        assert!(grants_store::read(dir.path(), me(), 1000).unwrap().entries.is_empty());
        assert_eq!(ede_grants::STORE_DIR, "/var/lib/exponential-desktop/grants");
    }

    #[test]
    fn the_helper_and_the_store_are_the_ones_the_desktop_uses() {
        assert_eq!(DIR, ede_protocol::screen::DIR);
        assert!(ede_protocol::screen::HELPER.ends_with("/exponential-screen-permission"));
    }

    fn packaging(name: &str) -> String {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/polkit").join(name)).unwrap()
    }

    /// The action of `id` in the policy file, as text.
    fn action<'a>(policy: &'a str, id: &str) -> &'a str {
        let start = policy.find(&format!("<action id=\"{id}\">")).unwrap_or_else(|| panic!("{id} missing"));
        let end = start + policy[start..].find("</action>").unwrap();
        &policy[start..end]
    }

    #[test]
    fn withdraw_is_free_anywhere_and_restore_always_takes_a_password() {
        let policy = packaging("at.exponential.desktop.screen-permission.policy");
        let withdraw = action(&policy, ede_protocol::screen::ACTION_WITHDRAW);
        let restore = action(&policy, ede_protocol::screen::ACTION_RESTORE);
        for (body, verb) in [(withdraw, "withdraw"), (restore, "restore")] {
            assert!(body.contains(&format!("<annotate key=\"org.freedesktop.policykit.exec.path\">{}</annotate>", ede_protocol::screen::HELPER)), "{verb}: another program");
            assert!(body.contains(&format!("<annotate key=\"org.freedesktop.policykit.exec.argv1\">{verb}</annotate>")), "{verb}: matched by another argument");
        }
        // #EDE-327 (O1): an off holds when it is made while the person is
        // away (locked, switched away, the daemon lingering); on again only
        // in the active session, with a password.
        for (field, value) in [("allow_any", "yes"), ("allow_inactive", "yes"), ("allow_active", "yes")] {
            assert!(withdraw.contains(&format!("<{field}>{value}</{field}>")), "withdraw: {field}");
        }
        assert!(restore.contains("<allow_any>no</allow_any>") && restore.contains("<allow_inactive>no</allow_inactive>"), "restore outside the active session");
        assert!(restore.contains("<allow_active>auth_admin</allow_active>"), "restore must ask every time (never _keep)");
        assert!(!policy.contains(">auth_admin_keep<") && !policy.contains(">auth_self_keep<"), "no cached authorization");
        assert!(restore.contains("<message>Allow Exponential to use your screen again</message>"));
        assert_eq!(policy.matches("<action id=").count(), 2, "nothing else is run as root");
    }

    #[test]
    fn an_agent_space_is_refused_every_action_but_the_probe() {
        let rules = packaging("00-00-exponential-agent-spaces.rules");
        let space = rules.find("app-exponential_p[0-9]+").unwrap();
        let tail = &rules[space..];
        // In a space's slice: the probe is challenged, every other action
        // (the screen permission's both) is refused.
        let probe = tail.find("at.exponential.desktop.space-probe").unwrap();
        let no = tail.find("return polkit.Result.NO;").unwrap();
        assert!(probe < no && !tail.contains("Result.YES"), "the rule must never allow");
        assert!(!rules.contains("screen-permission"), "no exception for the screen permission");
    }

    /// A temporary directory, removed on drop (no dependency).
    mod tempfile_lite {
        pub struct Dir(std::path::PathBuf);
        impl Dir {
            pub fn new() -> Dir {
                use std::sync::atomic::{AtomicU32, Ordering};
                static N: AtomicU32 = AtomicU32::new(0);
                let p = std::env::temp_dir().join(format!("ede-screen-perm-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
            pub fn path(&self) -> &std::path::Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}

//! #EDE-327: the CLI daemon's screen permission, root-held.
//!
//! The person's withdraw is a record root keeps, `/var/lib/exponential-desktop/screen/<uid>`
//! ([`DIR`]; the directory 0755 root, the record 0644 root). No record =
//! not withdrawn: the signed CLI daemon uses the screen without asking (an
//! upgrade asks nothing). Only [`HELPER`] writes it, run by pkexec:
//! `withdraw` is the person's at will (polkit `allow_active=yes`),
//! `restore` takes an administrator's password every time
//! (`auth_admin`, never `_keep`), and polkit refuses both to a process of
//! an agent space. The compositor reads the record at each examination
//! and watches [`DIR`]: a withdraw from anywhere ends the daemon's grants
//! at once, and while withdrawn the daemon is refused without a prompt.
//!
//! What this does not do: a program running as the person can switch it
//! OFF at will (they then need the password to switch it on again), and
//! anyone who can become root (a member of the `docker` group can) can
//! remove the record.

use std::path::{Path, PathBuf};

/// Where root keeps the withdraws, one record per user id.
pub const DIR: &str = "/var/lib/exponential-desktop/screen";

/// The helper pkexec runs: `withdraw` or `restore`, for `PKEXEC_UID` alone.
pub const HELPER: &str = "/usr/libexec/exponential-screen-permission";

/// pkexec, by its path (never `$PATH`'s).
pub const PKEXEC: &str = "/usr/bin/pkexec";

/// The polkit actions, one per [`HELPER`] argument.
pub const ACTION_WITHDRAW: &str = "at.exponential.desktop.screen-permission.withdraw";
pub const ACTION_RESTORE: &str = "at.exponential.desktop.screen-permission.restore";

/// What [`DIR`] holds for user `uid`.
pub fn record(dir: &Path, uid: u32) -> PathBuf {
    dir.join(uid.to_string())
}

/// User `uid` withdrew the CLI daemon's screen permission ([`DIR`]).
pub fn withdrawn(uid: u32) -> bool {
    withdrawn_in(Path::new(DIR), uid).unwrap_or(true)
}

/// User `uid`'s record in `dir` (a test's own): `Ok(false)` only when
/// `dir` is absent (not installed: nothing was ever withdrawn) or is a
/// root-owned directory nobody else may write that holds no record for
/// `uid`. Anything present under that name counts as a withdraw, whoever
/// owns it, never followed. `Err` = `dir` cannot be trusted, which the
/// caller takes as withdrawn (it fails closed).
pub fn withdrawn_in(dir: &Path, uid: u32) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = match std::fs::symlink_metadata(dir) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        if !meta.is_dir() {
            return Err(format!("{} is not a directory", dir.display()));
        }
        if !dir_is_roots(&meta, dir) {
            return Err(format!("{} is not root's alone (owner {}, mode {:o})", dir.display(), meta.uid(), meta.mode() & 0o7777));
        }
        match std::fs::symlink_metadata(record(dir, uid)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("{}: {e}", record(dir, uid).display())),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, uid);
        Ok(false)
    }
}

/// `dir` is root's and nobody else writes it. A test's directory under
/// `/tmp` is its runner's: [`test_owner`] stands in for root there.
#[cfg(unix)]
fn dir_is_roots(meta: &std::fs::Metadata, dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let owner = if dir == Path::new(DIR) { 0 } else { test_owner() };
    meta.uid() == owner && meta.mode() & 0o022 == 0
}

/// Who owns a test's store: root on a real system ([`DIR`]); a test's own
/// directory may be its runner's.
#[cfg(unix)]
fn test_owner() -> u32 {
    // Safety: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

/// Withdraws it for the calling user: `pkexec HELPER withdraw` (no
/// password: polkit's `allow_active=yes`). Blocks until pkexec ends:
/// never on a UI loop.
pub fn withdraw() -> Result<(), String> {
    run_helper(Path::new(PKEXEC), "withdraw")
}

/// Trusts the signed daemon again for the calling user: `pkexec HELPER
/// restore`, which asks an administrator's password through the session's
/// polkit agent every time. Blocks until it is answered: never on a UI loop.
pub fn restore() -> Result<(), String> {
    run_helper(Path::new(PKEXEC), "restore")
}

/// `pkexec` (a test's stand-in) running [`HELPER`] with `verb`, in a clean
/// environment: nothing of the caller's reaches the helper but its uid,
/// which pkexec passes as `PKEXEC_UID`.
pub fn run_helper(pkexec: &Path, verb: &str) -> Result<(), String> {
    let out = std::process::Command::new(pkexec)
        .arg(HELPER)
        .arg(verb)
        .env_clear()
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", pkexec.display()))?;
    if out.status.success() {
        return Ok(());
    }
    // pkexec(1): 126 = the dialog was dismissed, 127 = not authorized
    // (a wrong password too) or an error, such as no helper installed.
    let why = match out.status.code() {
        Some(126) => "dismissed".to_string(),
        Some(127) => "not authorized, or the helper could not run".to_string(),
        _ => String::from_utf8_lossy(&out.stderr).trim().chars().take(200).collect(),
    };
    Err(format!("{verb}: {why}"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn no_directory_is_not_withdrawn_and_a_record_is() {
        let tmp = std::env::temp_dir().join(format!("ede-screen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(withdrawn_in(&tmp, 1000), Ok(false), "not installed");
        std::fs::create_dir(&tmp).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(withdrawn_in(&tmp, 1000), Ok(false), "no record");
        std::fs::write(record(&tmp, 1000), b"").unwrap();
        assert_eq!(withdrawn_in(&tmp, 1000), Ok(true));
        assert_eq!(withdrawn_in(&tmp, 1001), Ok(false), "another user's is theirs");
        std::os::unix::fs::symlink("/nonexistent", record(&tmp, 1002)).unwrap();
        assert_eq!(withdrawn_in(&tmp, 1002), Ok(true), "a dangling link counts, never followed");
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(withdrawn_in(&tmp, 1001).is_err(), "a directory others write is not trusted");
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn the_helper_runs_through_pkexec_with_nothing_of_the_callers() {
        let tmp = std::env::temp_dir().join(format!("ede-screen-pkexec-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let out = tmp.join("argv");
        let fake = tmp.join("pkexec");
        std::fs::write(&fake, format!("#!/bin/sh\necho \"$@\" > {}\nenv >> {}\n[ \"$2\" = withdraw ] && exit 0\nexit 126\n", out.display(), out.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Safety: this test's own variable, read by nothing else.
        unsafe { std::env::set_var("EDE_SCREEN_TEST_SECRET", "x") };
        assert_eq!(run_helper(&fake, "withdraw"), Ok(()));
        let said = std::fs::read_to_string(&out).unwrap();
        assert!(said.starts_with(&format!("{HELPER} withdraw\n")), "{said}");
        assert!(!said.contains("EDE_SCREEN_TEST_SECRET"), "the caller's environment stays: {said}");
        assert_eq!(run_helper(&fake, "restore"), Err("restore: not authorized".into()));
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}

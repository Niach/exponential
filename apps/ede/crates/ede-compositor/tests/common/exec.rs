//! Executables a test writes and then runs, written by a child process.
//!
//! A file this test process has open for writing is inherited by every
//! child another test thread forks meanwhile, until that child execs; while
//! any such copy of the descriptor is open the kernel refuses to run the
//! file (`ETXTBSY`, "Text file busy"). A child writes the file instead, so
//! no write descriptor for it ever lives in the test process
//! (#EDE-331, #EDE-346; as `coding`'s run shim, #EXP-2814).

use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path, process::Command};

fn sh(script: &str, args: &[&OsStr]) {
    let status = Command::new("/bin/sh").arg("-c").arg(script).arg("sh").args(args).status().unwrap();
    assert!(status.success(), "{script} {args:?}: {status}");
}

/// `path` = `text`, mode 0755.
pub fn write_exec(path: &Path, text: impl AsRef<[u8]>) {
    sh(r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, &[path.as_os_str(), OsStr::from_bytes(text.as_ref())]);
}

/// `to` = a copy of `from` with `extra` appended, mode 0755.
pub fn copy_exec(from: &Path, to: &Path, extra: &[u8]) {
    sh(r#"cat -- "$1" > "$2" && printf '%s' "$3" >> "$2" && chmod 755 "$2""#, &[from.as_os_str(), to.as_os_str(), OsStr::from_bytes(extra)]);
}

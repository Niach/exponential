//! The runner's side of the app: `exponential __tray`, a child process that
//! prints what to show as JSON lines and reads what was pressed.
//!
//! Out: first `{"package", "dark", "setupPackage"}`, the genUI package with
//! every screen, the popup's and the setup window's, then the whole state on each line: `{"setup": {"screen", "data"} | null, "page":
//! "home", "home": {…}, "settings": {…}, …, "height": {…}, "icon": {"title",
//! "svg", "tint"}?, "front": true?}` (`page`: the popup's, its template and
//! its data; `front`: the app was started a second time). In: `{"do":
//! "<event>", …its context}`.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use disclaim::background_command;

use serde_json::Value;

const NAME: &str = if cfg!(windows) { "exponential.exe" } else { "exponential" };

/// The runner this app starts: the installed one, which updates itself and
/// which the service runs. The one that came with the app is copied there
/// when it is missing or older (an app bundle and `/usr` can't update
/// themselves). Not the app's own copy: the screens and the service's files
/// have to be of the version the service runs, and `daemon install` writes
/// the path of the program it is.
fn exe() -> PathBuf {
    if let Some(exe) = std::env::var_os("ARC_TRAY_RUNNER") {
        return exe.into();
    }
    let own = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(NAME))).filter(|exe| exe.is_file());
    let installed = install_dir().map(|dir| dir.join(NAME));
    match (own, installed) {
        (Some(own), Some(installed)) if own != installed => {
            let newer = !installed.is_file() || version(&own) > version(&installed);
            match newer.then(|| copy(&own, &installed)).transpose() {
                Ok(_) => installed,
                Err(err) => {
                    log::error!("install the runner: {err}");
                    own
                }
            }
        }
        (Some(own), _) => own,
        (None, Some(installed)) if installed.is_file() => installed,
        _ => NAME.into(),
    }
}

/// Where `install.sh` puts it. Windows' installer puts both programs in one
/// place.
fn install_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/bin"))
}

/// `exponential 0.14.212` → its numbers; a build that can't say is oldest.
fn version(exe: &Path) -> Vec<u32> {
    let said = background_command(exe).arg("version").stdin(Stdio::null()).output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    numbers(&said.unwrap_or_default())
}

fn numbers(version: &str) -> Vec<u32> {
    let last = version.split_whitespace().last().unwrap_or_default();
    last.split('.').map_while(|part| part.parse().ok()).collect()
}

/// In one step: a running runner keeps its old file.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to.parent().unwrap_or(to))?;
    let next = to.with_extension("new");
    std::fs::copy(from, &next)?;
    #[cfg(target_os = "macos")]
    unmark(&next)?;
    std::fs::rename(&next, to)
}

/// The copy keeps the app's "downloaded from the internet" mark, which
/// Gatekeeper asks about when the service starts it; the app it came with
/// was already opened, so the copy goes without it.
#[cfg(target_os = "macos")]
fn unmark(file: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(file.as_os_str().as_bytes())?;
    // SAFETY: two NUL-terminated strings.
    let removed = unsafe { libc::removexattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), libc::XATTR_NOFOLLOW) };
    let err = std::io::Error::last_os_error();
    if removed == 0 || err.raw_os_error() == Some(libc::ENOATTR) { Ok(()) } else { Err(err) }
}

pub struct Runner {
    child: Child,
    presses: flume::Sender<Value>,
}

/// Who the runner starts for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The person opened the app.
    Opened,
    /// The system started it: no setup by itself.
    Hidden,
    /// The runner ended (an update) under an app the person opened.
    Again,
}

impl Start {
    fn args(self) -> &'static [&'static str] {
        match self {
            Start::Opened => &["--pages"],
            Start::Hidden => &["--pages", "--hidden"],
            Start::Again => &["--pages", "--hidden", "--opened"],
        }
    }
}

/// Starts it; `on` hears every state, then `None` once it ended.
pub fn start(start: Start, on: impl Fn(Option<Value>) + Send + 'static) -> std::io::Result<Runner> {
    // On macOS the runner answers for itself: its file is one the person's
    // other programs can write, so it never borrows ARC.app's permissions.
    let mut command = background_command(exe());
    command.arg("__tray").args(start.args()).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().expect("piped");
    let mut stdin = child.stdin.take().expect("piped");
    std::thread::Builder::new().name("runner-out".into()).spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(state @ Value::Object(_)) => on(Some(state)),
                // What its commands print for a terminal.
                _ => {}
            }
        }
        on(None);
    })?;
    let (presses, pressed) = flume::unbounded::<Value>();
    std::thread::Builder::new().name("runner-in".into()).spawn(move || {
        for press in pressed {
            if writeln!(stdin, "{press}").and_then(|()| stdin.flush()).is_err() {
                break;
            }
        }
    })?;
    Ok(Runner { child, presses })
}

impl Runner {
    pub fn send(&self, press: Value) {
        let _ = self.presses.send(press);
    }
}

impl Drop for Runner {
    /// Its stdin closes and it ends by itself; this only reaps it.
    fn drop(&mut self) {
        let (closed, _) = flume::unbounded();
        self.presses = closed;
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(numbers("exponential 0.14.212") > numbers("exponential 0.14.99"));
        assert!(numbers("exponential 0.14.1") > numbers(""));
    }

    #[test]
    fn a_copy_replaces_what_was_there() {
        let dir = std::env::temp_dir().join(format!("arc-tray-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), "new").unwrap();
        std::fs::write(dir.join("b"), "old").unwrap();
        copy(&dir.join("a"), &dir.join("b")).unwrap();
        copy(&dir.join("a"), &dir.join("sub/c")).unwrap();
        #[cfg(target_os = "macos")]
        {
            let marked = std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", "0083;00000000;Safari;"]).arg(dir.join("a")).status().unwrap();
            assert!(marked.success());
            copy(&dir.join("a"), &dir.join("b")).unwrap();
            let left = std::process::Command::new("/usr/bin/xattr").arg(dir.join("b")).output().unwrap();
            assert!(!String::from_utf8_lossy(&left.stdout).contains("com.apple.quarantine"));
        }
        assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

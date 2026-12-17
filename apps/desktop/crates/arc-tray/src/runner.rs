//! The runner's side of the app: `exponential __tray`, a child process that
//! prints what to show as JSON lines and reads what was pressed.
//!
//! Out, each line the whole state: `{"setup": {"screen", "data"} | null,
//! "tray": {…}, "settings": {…}, "front": true?}` (`front`: the app was
//! started a second time). In: `{"do": "<event>", …its context}`.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::Value;

/// The runner beside this app, else the one on the PATH.
fn exe() -> PathBuf {
    let name = if cfg!(windows) { "exponential.exe" } else { "exponential" };
    std::env::var_os("ARC_TRAY_RUNNER")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join(name)).filter(|path| path.is_file()))
        .unwrap_or_else(|| name.into())
}

pub struct Runner {
    child: Child,
    presses: flume::Sender<Value>,
}

/// Starts it; `on` hears every state, then `None` once it ended.
pub fn start(on: impl Fn(Option<Value>) + Send + 'static) -> std::io::Result<Runner> {
    let mut command = Command::new(exe());
    command.arg("__tray").stdin(Stdio::piped()).stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW: it is a console program.
        command.creation_flags(0x0800_0000);
    }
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

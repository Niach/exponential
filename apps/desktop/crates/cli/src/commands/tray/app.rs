//! #EXP-2939: the tray's link to the Exponential app on this computer, where
//! the voice agent lives (`ui::tray_host`): what it does now, and what the
//! person pressed. The app may be closed, or not installed at all.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use api::bus::{self, Client};
use serde_json::Value;

const RETRY: Duration = Duration::from_secs(1);
/// How long an app without a tray object (an older one) is left alone.
const RETRY_OLDER: Duration = Duration::from_secs(60);
/// How long a press waits for an app that starts.
const START: Duration = Duration::from_secs(60);

/// A press of the app's: one of [`bus::TRAY_ACTIONS`] and what it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act(pub &'static str, pub Option<String>);

pub struct App {
    data_dir: PathBuf,
    /// What the running app says; `None` = it doesn't run.
    pub says: Option<Value>,
    /// Pressed while it was closed: done once it is up.
    waiting: Option<(Act, Instant)>,
}

/// Follows the app on a thread of its own; `tell` hears every change and
/// answers `false` once nobody listens.
pub fn follow(data_dir: &Path, tell: impl Fn(Option<Value>) -> bool + Send + 'static) {
    let path = bus::socket_path(data_dir);
    let spawned = std::thread::Builder::new().name("tray-app".into()).spawn(move || {
        let mut up = false;
        loop {
            let mut pause = RETRY;
            if let Ok(mut client) = Client::connect(&path, bus::TRAY_TIMEOUT) {
                let mut after = None;
                loop {
                    match client.tray(after) {
                        Ok(Some((generation, says))) => {
                            if after != Some(generation) && !tell(Some(says)) {
                                return;
                            }
                            (after, up) = (Some(generation), true);
                        }
                        Ok(None) => {
                            pause = RETRY_OLDER;
                            break;
                        }
                        Err(_) => break,
                    }
                }
            }
            if std::mem::take(&mut up) && !tell(None) {
                return;
            }
            std::thread::sleep(pause);
        }
    });
    if let Err(err) = spawned {
        log::warn!("tray: the app: {err}");
    }
}

impl App {
    pub fn new(data_dir: &Path) -> Self {
        Self { data_dir: data_dir.to_path_buf(), says: None, waiting: None }
    }

    /// What the app wrote about itself: where it is, if it still is, and
    /// whether the voice agent is on this computer.
    fn file(&self) -> Option<(PathBuf, bool)> {
        let told: Value = serde_json::from_slice(&std::fs::read(self.data_dir.join("app.json")).ok()?).ok()?;
        let exe = PathBuf::from(told["exe"].as_str()?);
        exe.exists().then(|| (exe, told["voice"] == true))
    }

    pub fn installed(&self) -> bool {
        self.says.is_some() || self.file().is_some()
    }

    /// The voice agent: `None` = there is no app to have one; `Some(Null)` =
    /// not set up here.
    pub fn voice(&self) -> Option<Value> {
        if let Some(says) = &self.says {
            return Some(says["voice"].clone());
        }
        let (_, voice) = self.file()?;
        let starting = self.waiting.is_some();
        Some(if voice { serde_json::json!({"on": starting, "line": if starting { "Starting…" } else { "Off" }, "dot": "", "rows": []}) } else { Value::Null })
    }

    pub fn told(&mut self, says: Option<Value>) {
        self.says = says;
        if self.says.is_some() {
            if let Some((act, since)) = self.waiting.take() {
                if since.elapsed() < START {
                    self.send(act);
                }
            }
        }
    }

    /// Time passes: an app that never came up is no longer waited for.
    pub fn look(&mut self) {
        if self.waiting.as_ref().is_some_and(|(_, since)| since.elapsed() >= START) {
            self.waiting = None;
        }
    }

    /// Does `act`, in an app started for it if need be; `false` = there is
    /// none on this computer.
    pub fn act(&mut self, act: Act) -> bool {
        if self.says.is_some() {
            self.send(act);
            return true;
        }
        let Some((exe, _)) = self.file() else { return false };
        // The microphone needs no window; opening the app is its own window.
        let hidden = act.0 != "open";
        if !start(&exe, hidden) {
            return false;
        }
        if act != Act("open", None) {
            self.waiting = Some((act, Instant::now()));
        }
        true
    }

    /// The voice agent starts with the computer: the app without a window.
    pub fn start_for_voice(&mut self) {
        if let (None, Some((exe, true))) = (&self.says, self.file()) {
            start(&exe, true);
        }
    }

    /// Beside the loop: the app answers within a moment or not at all.
    fn send(&self, Act(action, item): Act) {
        let path = bus::socket_path(&self.data_dir);
        std::thread::spawn(move || match bus::tray_act(&path, action, item.as_deref()) {
            Ok(Ok(())) => {}
            Ok(Err(reason)) => log::warn!("tray: {action} {item:?}: {reason}"),
            Err(err) => log::warn!("tray: {action} {item:?}: {err}"),
        });
    }
}

fn start(exe: &Path, hidden: bool) -> bool {
    let mut command = if cfg!(target_os = "macos") && exe.extension().is_some_and(|ext| ext == "app") {
        let mut command = terminal::process::background_command("/usr/bin/open");
        if hidden {
            command.args(["-g", "-j"]);
        }
        command.arg(exe);
        if hidden {
            command.arg("--args");
        }
        command
    } else {
        terminal::process::background_command(exe)
    };
    if hidden {
        command.arg("--background");
    }
    match command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(err) => {
            log::warn!("tray: start {}: {err}", exe.display());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tray-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn without_the_app_there_is_no_voice_agent() {
        let dir = dir("none");
        let mut app = App::new(&dir);
        assert!(!app.installed() && app.voice().is_none());
        assert!(!app.act(Act("open", None)));
        // Its file outlives an uninstall; the program does not.
        std::fs::write(dir.join("app.json"), json!({"exe": dir.join("gone"), "voice": true}).to_string()).unwrap();
        assert!(app.voice().is_none());
        std::fs::write(dir.join("app.json"), json!({"exe": dir, "voice": false}).to_string()).unwrap();
        assert_eq!(app.voice(), Some(Value::Null), "installed, not set up");
        std::fs::write(dir.join("app.json"), json!({"exe": dir, "voice": true}).to_string()).unwrap();
        assert_eq!(app.voice().unwrap()["line"], "Off", "closed");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The app's end as `ui::tray_host` serves it.
    #[test]
    fn it_follows_the_app_and_hears_when_it_goes() {
        let dir = dir("follows");
        let board = std::sync::Arc::new(bus::FeedBoard::default());
        board.set(json!({"voice": null}));
        let (acts, acted) = flume::unbounded();
        let served = board.clone();
        bus::serve(&bus::socket_path(&dir), move |_, request| match request {
            bus::Request::Tray { after } => {
                let (generation, tray) = served.wait(after, Duration::from_millis(50));
                bus::Reply::Tray { generation, tray }
            }
            bus::Request::TrayAct { action, item } => {
                let _ = acts.send((action, item));
                bus::Reply::Done
            }
            _ => bus::Reply::Unsupported,
        })
        .unwrap();
        let (tx, rx) = flume::unbounded();
        follow(&dir, move |says| tx.send(says).is_ok());
        let wait = Duration::from_secs(5);
        let mut app = App::new(&dir);
        app.waiting = Some((Act("voice", Some("on".into())), Instant::now()));
        app.told(rx.recv_timeout(wait).unwrap());
        assert_eq!(app.voice(), Some(Value::Null));
        assert_eq!(acted.recv_timeout(wait).unwrap(), ("voice".to_string(), Some("on".to_string())), "pressed while it was closed");
        board.set(json!({"voice": {"on": true}}));
        app.told(rx.recv_timeout(wait).unwrap());
        assert_eq!(app.voice().unwrap()["on"], true);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "the same again is no news");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

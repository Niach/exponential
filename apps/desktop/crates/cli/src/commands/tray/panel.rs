//! #EXP-2939: the home page's rows for arcOS' panel. The holder
//! (`exponential-app`) keeps one while its device popup asks; there is no
//! window, icon or lock behind it, and nothing of it runs between two calls.

use std::path::Path;
use std::time::Duration;

use runner::ci_switch;
use serde_json::{json, Value};

use super::view::{self, Exponential};
use super::{Event, Tray};

/// How long the first rows wait for what the ARC's one who answers says.
const FIRST: Duration = Duration::from_millis(800);

pub struct Panel {
    tray: Tray,
    events: flume::Receiver<Event>,
}

impl Panel {
    pub fn new(data_dir: &Path) -> Self {
        let (tx, events) = flume::unbounded();
        let mut tray = Tray::new(data_dir.to_path_buf(), tx, true);
        if tray.entry().is_some() {
            if let Ok(event) = events.recv_timeout(FIRST) {
                tray.on(event);
            }
        }
        Panel { tray, events }
    }

    /// [`view::home`]'s rows now. `voice` = what the app says of its voice
    /// agent, `Null` = not set up. Without an account only the ARC is left:
    /// CI and the voice agent are Exponential's.
    pub fn rows(&mut self, voice: Value) -> Value {
        while let Ok(event) = self.events.try_recv() {
            self.tray.on(event);
        }
        self.tray.look();
        let computer = self.tray.computer();
        let exponential = if self.tray.account().is_some() {
            self.tray.app.told(Some(json!({"voice": voice})));
            self.tray.exponential()
        } else {
            Exponential { ci: None, voice: None }
        };
        view::home(&computer, self.tray.info.as_ref(), &exponential)["rows"].take()
    }

    /// The CI row's switch; `Err` = why it can't.
    pub fn switch_ci(&mut self, on: bool) -> Result<(), String> {
        if !ci_switch::ci(&self.tray.data_dir).is_some_and(|ci| ci.running) {
            return Err("Exponential isn’t running on this computer.".into());
        }
        self.tray.switch_ci(on).map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(rows: &Value) -> Vec<&str> {
        rows.as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn without_an_account_only_the_arc_is_left() {
        let dir = std::env::temp_dir().join(format!("tray-panel-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ci")).unwrap();
        // Left behind by the account that signed out.
        std::fs::write(dir.join("ci/main.json"), r#"{"pid": 999999999, "teams": 1, "off": false, "jobs": 0}"#).unwrap();
        let mut panel = Panel::new(&dir);
        let rows = panel.rows(json!({"on": true, "line": "Ready"}));
        assert_eq!((ids(&rows), rows[0]["state"].as_str()), (vec!["arc"], Some("Not set up")));
        assert!(panel.switch_ci(false).is_err(), "nobody is there to take it");
        assert!(!dir.join("ci/main.want").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

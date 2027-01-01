//! #EXP-2939: what runs on this computer, for the device popup of arcOS'
//! panel ([`api::bus::Request::Computer`]). The rows and their words are the
//! tray's (`exp_cli::commands::tray::panel`, brought by `app`), the voice
//! agent's part is this process's own ([`crate::tray_host`]).
//!
//! Everything here runs on the bus thread of a request, so nothing is read
//! while the popup is closed.

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How often the files are looked at while somebody asks.
const LOOK: Duration = Duration::from_millis(500);

/// The tray's home page ([`set_panel`]).
pub trait Panel: Send {
    /// Its rows; `voice` = the voice agent as the tray shows it.
    fn rows(&mut self, voice: Value) -> Value;
    fn switch_ci(&mut self, on: bool) -> Result<(), String>;
}

type Make = fn() -> Box<dyn Panel>;

static MAKE: OnceLock<Make> = OnceLock::new();
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

struct Shown {
    panel: Box<dyn Panel>,
    generation: u64,
    rows: Value,
}

impl Shown {
    fn look(&mut self, voice: Value) -> (u64, Value) {
        let rows = self.panel.rows(voice);
        if rows != self.rows {
            self.generation += 1;
            self.rows = rows;
        }
        (self.generation, self.rows.clone())
    }
}

/// Called once from `app`, before `app.run`.
pub fn set_panel(make: Make) {
    let _ = MAKE.set(make);
}

static OPEN_ARC: OnceLock<fn(&mut gpui::App) -> bool> = OnceLock::new();

/// Called once from `app`: opens the ARC's page as a window; `false` = no
/// ARC is connected.
pub fn set_open_arc(open: fn(&mut gpui::App) -> bool) {
    let _ = OPEN_ARC.set(open);
}

pub(crate) fn open_arc(cx: &mut gpui::App) -> Result<(), String> {
    let opened = OPEN_ARC.get().is_some_and(|open| open(cx));
    opened.then_some(()).ok_or_else(|| "no ARC is connected".into())
}

fn shown() -> Option<MutexGuard<'static, Option<Shown>>> {
    let make = MAKE.get()?;
    let mut shown = SHOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    shown.get_or_insert_with(|| Shown { panel: make(), generation: 0, rows: Value::Null });
    Some(shown)
}

/// The rows once they are newer than `after`, or after
/// [`api::bus::COMPUTER_WAIT`]; `None` = this app has none.
pub(crate) fn wait(after: Option<u64>) -> Option<(u64, Value)> {
    let until = Instant::now() + api::bus::COMPUTER_WAIT;
    let (mut heard, mut voice) = crate::tray_host::voice(None, Duration::ZERO);
    loop {
        let now = shown()?.as_mut()?.look(voice);
        if after != Some(now.0) || Instant::now() >= until {
            return Some(now);
        }
        (heard, voice) = crate::tray_host::voice(Some(heard), LOOK);
    }
}

pub(crate) fn switch_ci(on: bool) -> Result<(), String> {
    match shown().as_deref_mut() {
        Some(Some(shown)) => shown.panel.switch_ci(on),
        _ => Err("This app can’t run CI.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl Panel for Fake {
        fn rows(&mut self, voice: Value) -> Value {
            voice
        }

        fn switch_ci(&mut self, _: bool) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn only_a_change_is_a_new_generation() {
        let mut shown = Shown { panel: Box::new(Fake), generation: 0, rows: Value::Null };
        assert_eq!(shown.look("a".into()).0, 1);
        assert_eq!(shown.look("a".into()).0, 1);
        assert_eq!(shown.look("b".into()), (2, "b".into()));
    }
}

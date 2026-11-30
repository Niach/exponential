//! #FEED-329: say WHY the app quits. Mint's app quit three times in one night
//! (2026-11-29/30), each a clean quit with nothing in the log naming its
//! path, and stayed down for hours. Every quit path names itself here
//! ([`quit`]), the quit hook logs the reason once more beside its pushes,
//! and a run that ends WITHOUT any quit (a signal, a crash, a kill, power)
//! is named at the next start ([`note_start`]).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::App;

static REASON: Mutex<Option<&'static str>> = Mutex::new(None);

/// The marker a running app keeps; a clean quit removes it.
const RUNNING_FILE: &str = "app-running";

fn running_file() -> PathBuf {
    api::default_data_dir().join(RUNNING_FILE)
}

/// Quit the app for `reason` (logged).
pub fn quit(reason: &'static str, cx: &mut App) {
    note(reason);
    cx.quit();
}

/// Record `reason` for a quit that some other code path asks for.
pub fn note(reason: &'static str) {
    log::info!("[ui] quit requested: {reason}");
    if let Ok(mut held) = REASON.lock() {
        held.get_or_insert(reason);
    }
}

/// The reason the quit hook logs ([`note`]); a quit no path named is gpui's
/// own (a platform quit request).
pub fn reason() -> &'static str {
    REASON.lock().ok().and_then(|held| *held).unwrap_or("not named here (the tray: see the line before, or a platform quit request)")
}

/// At start: name a previous run that ended without a quit, then mark this
/// one running.
pub fn note_start() {
    // Tests that boot the UI never touch a real app's marker.
    if cfg!(test) {
        return;
    }
    let path = running_file();
    if let Some(previous) = previous_run(&path) {
        log::warn!("[ui] the previous run ({previous}) ended without a quit: killed by a signal, crashed or lost power");
    }
    let _ = std::fs::write(&path, format!("pid {}", std::process::id()));
}

/// At the quit hook: this run ends cleanly.
pub fn note_quit() {
    if cfg!(test) {
        return;
    }
    let _ = std::fs::remove_file(running_file());
}

/// The previous run's marker, if it was left behind. Pure over the file.
fn previous_run(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|text| text.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_left_behind_names_the_previous_run() {
        let dir = std::env::temp_dir().join(format!("exp-quit-reason-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(RUNNING_FILE);
        let _ = std::fs::remove_file(&path);
        assert_eq!(previous_run(&path), None, "a clean quit removed it");
        std::fs::write(&path, "pid 3068217\n").unwrap();
        assert_eq!(previous_run(&path).as_deref(), Some("pid 3068217"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_named_reason_wins() {
        note("Quit (menu or Ctrl+Q)");
        note("last window closed");
        assert_eq!(reason(), "Quit (menu or Ctrl+Q)");
    }
}

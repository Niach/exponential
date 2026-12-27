//! #EXP-2931: the app's side of "Run in the background"
//! ([`runner::background`]). With the switch off the computer's service
//! starts with the app and stops when the person closes it. Sessions still
//! at work are asked about first; a quit nobody chose (an update's restart,
//! the system's) asks nothing, and the service ends by itself once they are
//! done.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Window};
use gpui_component::button::ButtonVariant;

use crate::native_dialog::{self, AlertEnter, AlertSpec};

pub(crate) const KEEP: &str = "Keep running until they finish";

/// The person's close: the service stops with the app.
static STOP: AtomicBool = AtomicBool::new(false);
static ASKING: AtomicBool = AtomicBool::new(false);

/// At start: the app is open, and the service with it.
pub fn start(data_dir: &std::path::Path) {
    if !cfg!(test) {
        runner::background::open(data_dir);
    }
}

/// This computer has the service, and the switch is off.
pub(crate) fn off() -> bool {
    !cfg!(test) && runner::background::is_on() == Some(false)
}

/// The switch on a device's page, `own` = this computer's
/// (`EXP_DEV_BACKGROUND=on|off`: a picture's, whose data dir has no service).
pub(crate) fn shown(own: bool) -> Option<bool> {
    match std::env::var("EXP_DEV_BACKGROUND").as_deref() {
        Ok("on") => Some(true),
        Ok("off") => Some(false),
        _ if cfg!(test) || !own => None,
        _ => runner::background::is_on(),
    }
}

/// The sessions closing the app would stop (`None` = the service goes on).
fn ends_with_app() -> Option<usize> {
    if cfg!(test) {
        return None;
    }
    runner::background::ends_with_app(&api::default_data_dir())
}

/// The person closes the app.
pub fn leave(reason: &'static str, cx: &mut App) {
    match ends_with_app() {
        None => crate::quit_reason::quit(reason, cx),
        Some(0) => stop_and_quit(reason, cx),
        Some(sessions) => {
            let asked = crate::os_notifications::shell_window(cx).is_some_and(|window| {
                window
                    .update(cx, |_, window, cx| {
                        window.activate_window();
                        ask(sessions, reason, window, cx);
                    })
                    .is_ok()
            });
            // No window to ask in: they finish.
            if !asked {
                crate::quit_reason::quit(reason, cx);
            }
        }
    }
}

/// Whether `window` closes now: the last one asks first while sessions work.
/// (macOS keeps the app in the Dock without a window; Quit asks there.)
pub(crate) fn may_close(window: &mut Window, cx: &mut App) -> bool {
    let last = cx.try_global::<sync::Store>().is_some_and(|store| store.state().read(cx).windows_open <= 1);
    if cfg!(target_os = "macos") || !last || crate::window_hooks::stays_without_window(cx) {
        return true;
    }
    match ends_with_app() {
        None | Some(0) => true,
        Some(sessions) => {
            ask(sessions, "the last window closed", window, cx);
            false
        }
    }
}

fn stop_and_quit(reason: &'static str, cx: &mut App) {
    STOP.store(true, Ordering::SeqCst);
    crate::quit_reason::quit(reason, cx);
}

pub(crate) fn question(sessions: usize) -> AlertSpec {
    let title = if sessions == 1 { "1 session is still working".to_string() } else { format!("{sessions} sessions are still working") };
    AlertSpec::new(title, "", "Stop")
        .ok_variant(ButtonVariant::Danger)
        .enter(AlertEnter::Secondary)
        .width(gpui::px(480.))
}

fn ask(sessions: usize, reason: &'static str, window: &mut Window, cx: &mut App) {
    // Closed again while the question is up.
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spec = question(sessions)
        .on_closed(|_| ASKING.store(false, Ordering::SeqCst))
        .secondary(KEEP, move |_, cx| {
            cx.defer(move |cx| crate::quit_reason::quit(reason, cx));
            true
        })
        .on_ok(move |_, cx| {
            cx.defer(move |cx| stop_and_quit(reason, cx));
            true
        });
    native_dialog::open_alert(window, cx, spec);
}

/// The quit hook: the app is no longer open.
pub(crate) fn quitting(_: &App) {
    if !cfg!(test) {
        runner::background::close(&api::default_data_dir(), STOP.load(Ordering::SeqCst));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_counts_the_sessions_and_enter_keeps_them() {
        let spec = question(1).secondary(KEEP, |_, _| true);
        assert_eq!(spec.words().2, ["Cancel", KEEP, "Stop"]);
        assert_eq!(spec.enter_answer(), AlertEnter::Secondary);
    }
}

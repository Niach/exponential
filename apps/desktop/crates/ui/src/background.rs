//! #EXP-2931: the app's side of "Run in the background"
//! ([`runner::background`]). With the switch off the computer's service
//! starts with the app and stops when the person closes it. Sessions still
//! at work are asked about first; a quit nobody chose (an update's restart,
//! the system's) asks nothing, and the service ends by itself once they are
//! done.
//!
//! #EXP-2939: with the switch on, closing or quitting the app leaves its tray
//! ([`leave`]); the tray's own Quit ends everything, the service too
//! ([`quit_all`]).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use gpui::{App, Window};
use gpui_component::button::ButtonVariant;

use crate::native_dialog::{self, AlertEnter, AlertSpec};

pub(crate) const KEEP: &str = "Keep running until they finish";

/// What the person ends with the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Ends {
    /// The service as the switch says, after its sessions.
    App,
    /// The service of a computer whose switch is off, now.
    Service,
    /// The service, wherever the switch is: now, or after its sessions.
    All,
    AllWhenDone,
}

static ENDS: AtomicU8 = AtomicU8::new(Ends::App as u8);
static ASKING: AtomicBool = AtomicBool::new(false);

/// At start: the app is open, and the service with it.
pub fn start(data_dir: &std::path::Path) {
    if !cfg!(test) {
        runner::background::open(data_dir);
    }
}

/// The switch; `None` = this computer has no service.
pub(crate) fn switch() -> Option<bool> {
    if cfg!(test) { None } else { runner::background::is_on() }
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

/// The person closes the app. One that stays in its tray only closes its
/// windows.
pub fn leave(reason: &'static str, cx: &mut App) {
    if crate::window_hooks::stays_in_tray(cx) {
        log::info!("[ui] {reason}: the app stays in its tray");
        crate::window_hooks::set_tray_only(true, cx);
        // Not from inside the window that asked.
        cx.defer(|cx| {
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
        });
        return;
    }
    end(ends_with_app(), Ends::Service, Ends::App, reason, cx);
}

/// The tray's Quit: nothing of Exponential runs on this computer any more,
/// until it starts again or the person opens the app.
pub fn quit_all(cx: &mut App) {
    let sessions = if cfg!(test) { None } else { runner::background::ends_with_quit(&api::default_data_dir()) };
    end(sessions, Ends::All, Ends::AllWhenDone, "the tray's Quit", cx);
}

/// Whether [`quit_all`] also ends the answers to an ARC of this computer.
pub(crate) fn quit_stops_arc() -> bool {
    let dir = api::default_data_dir();
    let arc = || matches!(runner_core::backends::Registry::load(&dir), Ok(Some(registry)) if registry.backends.iter().any(|entry| entry.kind == "arc"));
    !cfg!(test) && arc() && runner::background::stops_with_quit(&dir)
}

/// Quits with `now`; while `sessions` work, asks whether to (or `later`).
fn end(sessions: Option<usize>, now: Ends, later: Ends, reason: &'static str, cx: &mut App) {
    match sessions {
        None => crate::quit_reason::quit(reason, cx),
        Some(0) => quit_with(now, reason, cx),
        Some(sessions) => {
            cx.spawn(async move |cx| {
                for wait in 0..WINDOW_LOOKS {
                    let asked = cx.update(|cx| {
                        let window = crate::os_notifications::shell_window(cx);
                        if window.is_none() && wait == 0 {
                            crate::window_hooks::request_shell_window(cx);
                        }
                        window.is_some_and(|window| {
                            window
                                .update(cx, |_, window, cx| {
                                    window.activate_window();
                                    ask(sessions, now, later, reason, window, cx);
                                })
                                .is_ok()
                        })
                    });
                    if asked {
                        return;
                    }
                    cx.background_executor().timer(WINDOW_LOOK).await;
                }
                // No window to ask in: they finish.
                cx.update(|cx| quit_with(later, reason, cx));
            })
            .detach();
        }
    }
}

/// How long a window to ask in may take to open.
const WINDOW_LOOK: std::time::Duration = std::time::Duration::from_millis(200);
const WINDOW_LOOKS: u32 = 25;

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
            ask(sessions, Ends::Service, Ends::App, "the last window closed", window, cx);
            false
        }
    }
}

fn quit_with(ends: Ends, reason: &'static str, cx: &mut App) {
    ENDS.store(ends as u8, Ordering::SeqCst);
    crate::quit_reason::quit(reason, cx);
}

pub(crate) fn question(sessions: usize) -> AlertSpec {
    let title = if sessions == 1 { "1 session is still working".to_string() } else { format!("{sessions} sessions are still working") };
    AlertSpec::new(title, "", "Stop")
        .ok_variant(ButtonVariant::Danger)
        .enter(AlertEnter::Secondary)
        .width(gpui::px(480.))
}

fn ask(sessions: usize, now: Ends, later: Ends, reason: &'static str, window: &mut Window, cx: &mut App) {
    // Closed again while the question is up.
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spec = question(sessions)
        .on_closed(|_| ASKING.store(false, Ordering::SeqCst))
        .secondary(KEEP, move |_, cx| {
            cx.defer(move |cx| quit_with(later, reason, cx));
            true
        })
        .on_ok(move |_, cx| {
            cx.defer(move |cx| quit_with(now, reason, cx));
            true
        });
    native_dialog::open_alert(window, cx, spec);
}

/// The quit hook: the app is no longer open.
pub(crate) fn quitting(_: &App) {
    if cfg!(test) {
        return;
    }
    let (data_dir, ends) = (api::default_data_dir(), ENDS.load(Ordering::SeqCst));
    if ends == Ends::All as u8 || ends == Ends::AllWhenDone as u8 {
        runner::background::quit(&data_dir, ends == Ends::All as u8);
    } else {
        runner::background::close(&data_dir, ends == Ends::Service as u8);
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

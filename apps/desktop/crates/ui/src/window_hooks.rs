//! Host callbacks `ui` needs but cannot implement itself (EXP-287).
//!
//! `ui` may not depend on `app` (the dependency runs the other way), so the
//! binary installs a closure here and `ui` calls it. Today there is exactly
//! one: "a window this crate opened just came up".
//!
//! Why that matters — `app::x11_window_icon` stamps `_NET_WM_ICON` on our X11
//! windows from a SHORT-LIVED thread started at launch (it expires ~16s in,
//! once the desktop shell has re-indexed our `.desktop` file). Every window
//! that opens later — a native dialog, an undocked terminal — maps with no
//! icon property, and since EXP-287 a dialog is a `WindowKind::Normal` window
//! with its own taskbar button, so that gap is now a visible generic gear
//! sitting next to the app's own button. Re-running the (idempotent) stamping
//! pass per window closes it. No-op on Wayland, macOS and Windows, where the
//! `app_id`/bundle association is the whole story.

use gpui::{App, Global};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

struct WindowOpenedHook(Rc<dyn Fn()>);

impl Global for WindowOpenedHook {}

/// Install the host's "window opened" callback. Called once from `app`.
pub fn set_window_opened_hook(f: impl Fn() + 'static, cx: &mut App) {
    cx.set_global(WindowOpenedHook(Rc::new(f)));
}

/// Fire the host hook, if one was installed.
pub(crate) fn notify_window_opened(cx: &App) {
    if let Some(hook) = cx.try_global::<WindowOpenedHook>() {
        (hook.0)();
    }
}

/// EXP-638: "open a shell window" — the OS-notification click path needs
/// one when every shell window is closed (macOS keeps the app alive in the
/// dock; a click on a banner must still land somewhere). The host owns
/// `open_shell_window` (per-window layout slots, cascade, platform chrome),
/// so `ui` calls back into it exactly like the window-opened hook above.
struct OpenShellWindowHook(Rc<dyn Fn(&mut App)>);

impl Global for OpenShellWindowHook {}

/// Install the host's "open a shell window" callback. Called once from `app`.
pub fn set_open_shell_window_hook(f: impl Fn(&mut App) + 'static, cx: &mut App) {
    cx.set_global(OpenShellWindowHook(Rc::new(f)));
}

/// Ask the host for a new shell window. `false` when no hook is installed
/// (headless/test harnesses) — the caller then simply has nowhere to route.
pub(crate) fn request_shell_window(cx: &mut App) -> bool {
    let Some(hook) = cx.try_global::<OpenShellWindowHook>().map(|hook| hook.0.clone()) else {
        return false;
    };
    (hook)(cx);
    true
}

/// #EDE-64: the IDE runs as the eDE session's device
/// (`arcos-device.service` sets `EXPONENTIAL_SESSION_DEVICE`): it
/// starts with no window and closing the last window keeps it running, so
/// the device stays online and its coding sessions live on. A launch from
/// the panel (a second launch, forwarded) brings a window up.
struct ResidentDevice;

/// #EDE-64: what eDE's `arcos-device.service` starts the app with.
const SESSION_DEVICE_ENV: &str = "EXPONENTIAL_SESSION_DEVICE";

/// #EDE-230: the same for the app's own relaunch (an update): the variable is
/// cleared at start, so the restart carries an argument instead.
const SESSION_DEVICE_ARG: &str = "--session-device";

/// This launch is the session's device. Clears the variable, so the terminals
/// and agents the app spawns don't inherit it: called once, before any thread.
pub fn take_session_device() -> bool {
    let env = std::env::var_os(SESSION_DEVICE_ENV);
    std::env::remove_var(SESSION_DEVICE_ENV);
    is_session_device(env.as_deref(), std::env::args_os().skip(1))
}

fn is_session_device(env: Option<&std::ffi::OsStr>, mut args: impl Iterator<Item = std::ffi::OsString>) -> bool {
    env.is_some_and(|value| value == "1") || args.any(|arg| arg == SESSION_DEVICE_ARG)
}

/// #EDE-230: the session's device relaunches as the session's device
/// (gpui's restart passes its arguments on; they reach no child of the app).
pub fn relaunch_as(app: gpui::Application, session_device: bool) -> gpui::Application {
    if session_device {
        app.with_restart_arguments(vec![SESSION_DEVICE_ARG.into()])
    } else {
        app
    }
}

impl Global for ResidentDevice {}

/// Mark this process as the session's resident device. Called once from `app`.
pub fn set_resident_device(cx: &mut App) {
    cx.set_global(ResidentDevice);
}

/// This process is the session's resident device.
pub fn resident_device(cx: &App) -> bool {
    cx.has_global::<ResidentDevice>()
}

/// #EXP-1938: gpui never quits the app by itself. Its default quits on
/// Linux and Windows the moment the last window is gone, before anything
/// here is asked: the tray's "closing the last window keeps the IDE
/// running" (`crate::tray_host`) and the resident device (#EDE-64)
/// could not hold. The quit is the shell's own (its release guard), the
/// tray's and [`init`]'s observer.
pub const QUIT_MODE: gpui::QuitMode = gpui::QuitMode::Explicit;

/// macOS: the app is its tray alone, out of the Dock.
static TRAY_ONLY: AtomicBool = AtomicBool::new(false);

/// #EXP-2939: no window is meant to be there (quit with "Run in the
/// background" on, started with the computer), or one opens again.
pub fn set_tray_only(on: bool, cx: &mut App) {
    if TRAY_ONLY.swap(on, Ordering::SeqCst) == on {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        cx.set_activation_policy(if on { gpui::ActivationPolicy::Accessory } else { gpui::ActivationPolicy::Regular });
        if !on {
            cx.activate(true);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

/// The app stays without a window: it is the session's resident device, or
/// in its tray.
pub(crate) fn stays_without_window(cx: &App) -> bool {
    resident_device(cx) || stays_in_tray(cx)
}

/// #EXP-2939: its tray is there and "Run in the background" is on. A computer
/// without the switch keeps it for the voice agent.
pub(crate) fn stays_in_tray(cx: &App) -> bool {
    !crate::ede_component::is_component()
        && crate::tray_host::shown()
        && crate::background::switch().unwrap_or_else(|| etalk_gpui::voice_tray::menu(cx).is_some())
}

/// Nothing keeps the app running: no window, no tray, not the resident
/// device.
pub(crate) fn nothing_keeps_running(cx: &App) -> bool {
    cx.windows().is_empty() && !stays_without_window(cx)
}

/// #EXP-1938: the windows that are no shell (the push-to-talk capsule, the
/// call pill, the computer-use banner) can be the last to close, after the
/// tray that kept the IDE went: the app ends then, as gpui's default did.
/// macOS keeps running without a window, as always, unless only its tray is
/// left ([`set_tray_only`]).
pub(crate) fn init(cx: &mut App) {
    cx.on_window_closed(|cx, _| {
        if (!cfg!(target_os = "macos") || TRAY_ONLY.load(Ordering::SeqCst)) && nothing_keeps_running(cx) {
            crate::background::leave("the last window closed", cx);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-1938: what the last window's close asks before it quits.
    #[gpui::test]
    async fn the_last_window_closing_quits_only_when_nothing_keeps_the_app(cx: &mut gpui::TestAppContext) {
        assert!(cx.update(|cx| nothing_keeps_running(cx)), "no window, no tray, no resident device");
        let window = cx.add_window(|_, _| gpui::Empty);
        assert!(!cx.update(|cx| nothing_keeps_running(cx)), "a window is open");
        cx.update(|cx| window.update(cx, |_, window, _| window.remove_window())).unwrap();
        cx.run_until_parked();
        assert!(cx.update(|cx| nothing_keeps_running(cx)));
        cx.update(set_resident_device);
        assert!(!cx.update(|cx| nothing_keeps_running(cx)), "#EDE-64: the session's device stays");
    }

    /// #EXP-1938: a real gpui loop (headless, in a child process) under the
    /// app's quit mode: the last window closes and the app is still there
    /// for whoever keeps it (the tray, the resident device). gpui's default
    /// ends the loop inside the close.
    #[cfg(target_os = "linux")]
    #[test]
    fn gpui_leaves_the_quit_to_the_app_when_the_last_window_closes() {
        use gpui::AppContext as _;
        use std::{cell::Cell, process::Command, time::Duration};

        const CHILD: &str = "EXP_QUIT_MODE_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let outlived = Rc::new(Cell::new(false));
            gpui_platform::headless().with_quit_mode(QUIT_MODE).run({
                let outlived = outlived.clone();
                move |cx| {
                    cx.spawn(async move |cx| {
                        let window = cx
                            .update(|cx| cx.open_window(gpui::WindowOptions::default(), |_, cx| cx.new(|_| gpui::Empty)))
                            .expect("a headless window opens");
                        cx.update(|cx| window.update(cx, |_, window, _| window.remove_window())).expect("it closes");
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                        outlived.set(true);
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
            });
            assert!(outlived.get(), "gpui quit with the last window");
            return;
        }
        // Test names don't include the crate's name.
        let module = module_path!().split_once("::").map_or(module_path!(), |(_, module)| module);
        let name = format!("{module}::gpui_leaves_the_quit_to_the_app_when_the_last_window_closes");
        let output = Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", &name, "--nocapture"])
            .env(CHILD, "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .expect("the child runs");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "the app did not outlive its last window\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn the_session_device_is_the_unit_s_launch_or_its_relaunch() {
        let device = |env: Option<&str>, args: &[&str]| is_session_device(env.map(std::ffi::OsStr::new), args.iter().map(|a| a.into()));
        assert!(device(Some("1"), &[]), "arcos-device.service");
        assert!(device(None, &[SESSION_DEVICE_ARG]), "its relaunch");
        assert!(!device(None, &[]) && !device(Some("0"), &["exponential://new-issue"]), "a person's launch");
    }

    /// #EDE-230: gpui's real restart (headless, in a child process) of the
    /// session's device: the new version is started as the device again, a
    /// person's app as a person's app. Before: never as the device.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_relaunch_of_the_session_device_is_the_session_device() {
        use std::{os::unix::fs::PermissionsExt as _, path::PathBuf, process::Command, time::Duration};

        const CHILD: &str = "EXP_RELAUNCH_CHILD";
        if let Some(next) = std::env::var_os(CHILD).map(PathBuf::from) {
            let device = take_session_device();
            relaunch_as(gpui_platform::headless(), device).run(move |cx| {
                cx.spawn(async move |cx| {
                    // Once the loop runs: a quit before it is lost.
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    cx.update(|cx| {
                        cx.set_restart_path(next);
                        cx.restart();
                    });
                })
                .detach();
            });
            return;
        }
        let module = module_path!().split_once("::").map_or(module_path!(), |(_, module)| module);
        let name = format!("{module}::a_relaunch_of_the_session_device_is_the_session_device");
        let dir = crate::test_home::tempdir().unwrap();
        for (device, expected) in [(true, "env= args=--session-device"), (false, "env= args=")] {
            let out = dir.path().join(format!("started-{device}"));
            // The "new version": writes down how it was started.
            let next = dir.path().join(format!("next-{device}"));
            std::fs::write(&next, format!("#!/bin/sh\necho \"env=${SESSION_DEVICE_ENV} args=$*\" > '{0}.part'\nmv '{0}.part' '{0}'\n", out.display())).unwrap();
            std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut child = Command::new(std::env::current_exe().expect("the test binary"));
            child.args(["--exact", &name, "--nocapture"]).env(CHILD, &next).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
            if device {
                child.env(SESSION_DEVICE_ENV, "1");
            } else {
                child.env_remove(SESSION_DEVICE_ENV);
            }
            // Reaped here: the restart script waits for the old pid to go.
            child.status().expect("the child runs");
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while !out.exists() {
                assert!(std::time::Instant::now() < deadline, "the new version was never started");
                std::thread::sleep(Duration::from_millis(50));
            }
            assert_eq!(std::fs::read_to_string(&out).unwrap().trim_end(), expected, "device {device}");
        }
    }
}

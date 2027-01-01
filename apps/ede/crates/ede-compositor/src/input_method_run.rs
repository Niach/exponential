//! `[input_method] use` (#AOS-15): the input method the person chose runs
//! as long as the session, and is started again when it ends by itself.
//! What an input method may do is [`crate::handlers`]' `input_method`.

use std::{
    process::{Child, Stdio},
    time::{Duration, Instant},
};

use ede_protocol::input_method::InputMethod;
use smithay::{
    reexports::{
        calloop::{generic::Generic, timer::{TimeoutAction, Timer}, Interest, Mode, PostAction},
        rustix::process::{pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal},
    },
    utils::{Logical, Point, Size},
};

use crate::{desk::DeskId, state::Ede};

/// One that ends sooner than this after its start is not started again.
const HELD: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct InputMethodRun {
    running: Option<Running>,
    /// The session's programs are up: the person's choice starts.
    ready: bool,
    /// The variables went to what D-Bus and systemd start.
    told: bool,
}

struct Running {
    method: InputMethod,
    pid: Pid,
    since: Instant,
}

impl Ede {
    /// The session's programs start: so does the person's input method.
    pub(crate) fn start_input_method(&mut self) {
        self.input_method_run.ready = true;
        self.settle_input_method();
    }

    /// Runs what the config names, and nothing else.
    pub(crate) fn settle_input_method(&mut self) {
        let wanted = self.config.input_method.r#use;
        if !self.input_method_run.ready || self.input_method_run.running.as_ref().map(|r| r.method) == wanted {
            return;
        }
        if let Some(before) = self.input_method_run.running.take() {
            tracing::info!("{} ends", before.method.name());
            // Its number is its own until the watch below has collected it.
            let _ = pidfd_open(before.pid, PidfdFlags::empty()).and_then(|fd| pidfd_send_signal(fd, Signal::TERM));
        }
        self.tell_input_method(wanted);
        if let Some(method) = wanted {
            self.run_input_method(method);
        }
    }

    fn run_input_method(&mut self, method: InputMethod) {
        let argv: &[&str] = match method {
            InputMethod::Ibus => &[method.program(), "--xim", "--replace"],
            InputMethod::Fcitx5 => &[method.program(), "--replace"],
        };
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        let Some(mut cmd) = self.client_command(&argv) else { return };
        cmd.stdin(Stdio::null());
        if method == InputMethod::Ibus && self.has_xwayland() {
            // Its list of words on Wayland is GNOME's and KDE's alone (it
            // tells the person so); as an X11 window it is shown here.
            cmd.env("GDK_BACKEND", "x11");
        }
        let child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                tracing::warn!("{}: {e}", method.program());
                return self.input_method_stays_off(method, 0);
            }
        };
        tracing::info!("{} (pid {}) starts", method.name(), child.id());
        let pid = Pid::from_child(&child);
        self.input_method_run.running = Some(Running { method, pid, since: Instant::now() });
        self.watch_input_method(child, pid);
    }

    fn watch_input_method(&mut self, mut child: Child, pid: Pid) {
        let pidfd = match pidfd_open(pid, PidfdFlags::empty()) {
            Ok(pidfd) => pidfd,
            Err(e) => return tracing::warn!("the input method is not watched: {e}"),
        };
        let watched = self.loop_handle.insert_source(Generic::new(pidfd, Interest::READ, Mode::Level), move |_, _, ede| {
            if matches!(child.try_wait(), Ok(None)) {
                return Ok(PostAction::Continue);
            }
            ede.input_method_ended(pid);
            Ok(PostAction::Remove)
        });
        if let Err(e) = watched {
            tracing::warn!("the input method is not watched: {e}");
        }
    }

    /// The process `pid` ended: again, unless the person chose another.
    fn input_method_ended(&mut self, pid: Pid) {
        let Some(ended) = self.input_method_run.running.take_if(|r| r.pid == pid) else { return };
        let ran = ended.since.elapsed();
        if ran < HELD {
            tracing::warn!("{} ended {} s after its start: it stays off", ended.method.name(), ran.as_secs());
            return self.input_method_stays_off(ended.method, 0);
        }
        tracing::warn!("{} ended, it starts again", ended.method.name());
        let _ = self.loop_handle.insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, ede| {
            ede.settle_input_method();
            TimeoutAction::Drop
        });
    }

    /// The shell tells the person; at the login it may not listen yet
    /// (`waited`: seconds so far).
    fn input_method_stays_off(&mut self, method: InputMethod, waited: u32) {
        if self.shell_listening() {
            return self.emit(ede_protocol::events::INPUT_METHOD_STOPPED, serde_json::json!(method));
        }
        if waited < 60 {
            let _ = self.loop_handle.insert_source(Timer::from_duration(Duration::from_secs(1)), move |_, _, ede| {
                ede.input_method_stays_off(method, waited + 1);
                TimeoutAction::Drop
            });
        }
    }

    /// The apps D-Bus and systemd start get the variables too (the others:
    /// [`Self::client_command`]). Only the login's own session has them.
    fn tell_input_method(&mut self, method: Option<InputMethod>) {
        if self.vt_switch.is_none() || (method.is_none() && !self.input_method_run.told) {
            return;
        }
        self.input_method_run.told = method.is_some();
        let set = |(name, value): (&str, &str)| format!("{name}={}", if method.is_some() { value } else { "" });
        let mut argv = vec!["dbus-update-activation-environment".to_string(), "--systemd".into()];
        argv.extend(method.unwrap_or(InputMethod::Ibus).environment().map(set));
        self.spawn(&argv);
    }

    fn has_xwayland(&self) -> bool {
        #[cfg(feature = "xwayland")]
        return self.xdisplay.is_some();
        #[cfg(not(feature = "xwayland"))]
        false
    }

    /// Where IBus's list of words goes, `size` large: IBus knows where the
    /// text is in an X11 window only and puts it in the screen's corner for
    /// any other. It comes up at the foot of the window written in.
    #[cfg(feature = "xwayland")]
    pub(crate) fn input_method_list_place(&self, surface: &smithay::xwayland::X11Surface) -> Option<Point<i32, Logical>> {
        if !surface.class().eq_ignore_ascii_case("ibus-ui-gtk3") {
            return None;
        }
        let window = self.focused_window(DeskId::PERSON).filter(|w| w.x11_surface().is_none())?;
        let on = self.desk.space.element_geometry(&window)?;
        let output = self.output_at(on.to_f64().loc + on.to_f64().size.downscale(2.0).to_point())?;
        Some(at_foot(on, self.desk.space.output_geometry(&output)?, surface.geometry().size))
    }
}

/// `size` centred on the lower edge inside `window`, all of it on `screen`.
fn at_foot(window: crate::layout::Rect, screen: crate::layout::Rect, size: Size<i32, Logical>) -> Point<i32, Logical> {
    const GAP: i32 = 12;
    let x = window.loc.x + (window.size.w - size.w) / 2;
    let y = window.loc.y + window.size.h - size.h - GAP;
    let fit = |at: i32, from: i32, room: i32, len: i32| at.min(from + room - len).max(from);
    (fit(x, screen.loc.x, screen.size.w, size.w), fit(y, screen.loc.y, screen.size.h, size.h)).into()
}

#[cfg(test)]
mod tests {
    use smithay::utils::Rectangle;

    use super::*;

    #[test]
    fn the_list_of_words_is_in_the_window_and_on_the_screen() {
        let screen = Rectangle::new((0, 0).into(), (1000, 800).into());
        let list = Size::from((200, 100));
        assert_eq!(at_foot(Rectangle::new((100, 100).into(), (400, 400).into()), screen, list), (200, 388).into());
        assert_eq!(at_foot(Rectangle::new((900, 700).into(), (400, 400).into()), screen, list), (800, 700).into());
        assert_eq!(at_foot(Rectangle::new((-300, 10).into(), (400, 50).into()), screen, list), (0, 0).into());
    }
}

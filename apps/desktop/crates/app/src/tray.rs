//! #EXP-2939: the app draws this computer's one tray (CI, the voice agent,
//! the ARC) itself: `arc_tray`'s windows, and `exp_cli`'s tray on a thread
//! behind them. An app that can be this computer's service has it while it
//! runs; any other (a dev build, a test instance, staging) only for a voice
//! agent. ARC's own tray may be there already: then that one shows it all,
//! and this one takes over once it is gone.

use std::rc::Rc;

use arc_tray::runner::Start;
use arc_tray::window::{self, Host, OnState, Runner};
use gpui::{App, SharedString};
use serde_json::Value;

struct Tray;

/// The tray's thread; it ends with its last press.
struct Thread(flume::Sender<Value>);

impl Runner for Thread {
    fn send(&self, press: Value) {
        let _ = self.0.send(press);
    }
}

impl Host for Tray {
    fn app_id(&self) -> &'static str {
        crate::channel::APP_ID
    }

    fn title(&self) -> &'static str {
        "Exponential"
    }

    fn icon(&self, name: &str) -> Option<SharedString> {
        ui::genui_icon_path(name)
    }

    fn start(&self, _: Start, on: OnState) -> std::io::Result<Box<dyn Runner>> {
        let (presses, pressed) = flume::unbounded();
        std::thread::Builder::new().name("tray".into()).spawn(move || {
            exp_cli::commands::tray::run_in_app(&api::default_data_dir(), pressed, |state| on(Some(state.clone())));
            on(None);
        })?;
        Ok(Box::new(Thread(presses)))
    }

    /// The thread waits for its turn.
    fn already(&self, _: &mut App) {}

    fn quit(&self, cx: &mut App) -> bool {
        ui::background::quit_all(cx);
        true
    }

    fn hosted(&self, hosted: bool, cx: &mut App) {
        ui::tray_host::set_icon(hosted, cx);
    }

    fn alone(&self) -> bool {
        false
    }
}

pub fn install(cx: &mut App) {
    let show = |cx: &mut App| drop(window::install(Rc::new(Tray), Start::Again, cx));
    if runner::inside_app::program().is_some() {
        show(cx);
    } else {
        ui::tray_host::on_voice(show, cx);
    }
}

/// The tray's rows in the device popup of arcOS' panel.
pub struct Panel(pub exp_cli::commands::tray::panel::Panel);

impl ui::ede_computer::Panel for Panel {
    fn rows(&mut self, voice: Value) -> Value {
        self.0.rows(voice)
    }

    fn switch_ci(&mut self, on: bool) -> Result<(), String> {
        self.0.switch_ci(on)
    }
}

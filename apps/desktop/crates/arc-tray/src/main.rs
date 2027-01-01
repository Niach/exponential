//! ARC in the menu bar or tray: the popup behind the icon, and the setup
//! window that connects this computer to the user's ARC ([`arc_tray::window`]).
//! Its runner's half is the `exponential` program beside it
//! ([`arc_tray::runner`]).

#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
#[cfg(target_os = "macos")]
mod login;

use std::cell::OnceCell;
use std::rc::Rc;

use arc_tray::runner::{self, Start};
use arc_tray::window::{self, Host, OnState, Runner};
use gpui::{App, SharedString};
#[cfg(target_os = "macos")]
use serde_json::Value;

/// Started by the system at sign-in: nothing opens by itself.
const HIDDEN: &str = "--hidden";

struct Arc;

impl Host for Arc {
    fn app_id(&self) -> &'static str {
        "com.agentremotecontrols.arc"
    }

    fn title(&self) -> &'static str {
        "ARC"
    }

    fn icon(&self, name: &str) -> Option<SharedString> {
        assets::icon_path(name)
    }

    fn start(&self, start: Start, on: OnState) -> std::io::Result<Box<dyn Runner>> {
        Ok(Box::new(runner::start(start, on)?))
    }

    /// A second start: the first app came to the front instead.
    fn already(&self, cx: &mut App) {
        cx.quit();
    }

    fn quit(&self, _: &mut App) -> bool {
        false
    }

    /// Set up: from now on it opens at sign-in, unless "Run in the
    /// background" is off (#EXP-2931).
    #[cfg(target_os = "macos")]
    fn state(&self, state: &Value) {
        let settings = &state["settings"];
        if settings["hasBackground"] == true && settings["background"] == false {
            login::keep_closed_at_login();
        } else if settings["paired"] == true {
            login::open_at_login();
        }
    }

    fn alone(&self) -> bool {
        true
    }
}

/// What went wrong, on stderr.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("arc-tray {}: {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

fn main() {
    disclaim::run_trampoline_if_asked();
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let start = if std::env::args().any(|arg| arg == HIDDEN) { Start::Hidden } else { Start::Opened };
    // arcOS has the ARC in its panel and Settings: no icon of its own. The
    // runner's half opens it there, when the person asked for it.
    if std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "Exponential")) {
        if let Err(err) = runner::start(start, |_| {}) {
            log::error!("start the runner: {err}");
        }
        return;
    }
    // The setup window and the popup come and go; the icon stays.
    let application = gpui_platform::application().with_assets(assets::Assets).with_quit_mode(gpui::QuitMode::Explicit);
    // In the menu bar only: no Dock icon, from the start (LSUIElement says so
    // too, but gpui would make it a regular app once it launched).
    #[cfg(target_os = "macos")]
    let application = application.with_windowing(gpui::WindowingRequest::Headless);
    let tray: Rc<OnceCell<window::Handle>> = Rc::default();
    {
        let tray = tray.clone();
        // macOS: the app opened again from Finder.
        application.on_reopen(move |_| {
            if let Some(tray) = tray.get() {
                tray.open();
            }
        });
    }
    application.run(move |cx: &mut App| {
        gpui_component::init(cx);
        let _ = cx.text_system().add_fonts(assets::fonts());
        let _ = tray.set(window::install(Rc::new(Arc), start, cx));
    });
}

mod dispatcher;
mod display_connection;
// Exponential patch (#EDE-227): an activation token handed in from outside.
mod handed_activation;
// Exponential patch (#EDE-322): an accessibility tree read, never acted on.
pub(crate) mod read_only_a11y;
mod headless;
mod keyboard;
mod platform;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod power;
mod system_notifications;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod text_system;
// Exponential patch (#EXP-1946): what a clipboard item offers, shared by X11 and Wayland.
#[cfg(any(feature = "wayland", feature = "x11"))]
mod clipboard_formats;
// Exponential patch (#ERR-4): dropped-data parsing shared by X11 and Wayland.
#[cfg(any(feature = "wayland", feature = "x11"))]
mod uri_list;
// Exponential patch (DESKTOP-2): the present mode both windows ask for.
#[cfg(any(feature = "wayland", feature = "x11"))]
mod present_mode;
// Exponential patch (DESKTOP-2): a draw never waits for a surface image.
#[cfg(feature = "x11")]
mod acquire_backoff;
#[cfg(feature = "wayland")]
mod wayland;
#[cfg(feature = "x11")]
mod x11;

#[cfg(any(feature = "wayland", feature = "x11"))]
mod xdg_desktop_portal;

pub use dispatcher::*;
pub use handed_activation::hand_activation_token;
pub use read_only_a11y::refuse_accessibility_actions;
// Exponential patch (#EDE-316).
#[cfg(any(feature = "wayland", feature = "x11"))]
pub use platform::set_clipboard_read_timeout;
// Exponential patch (#AOS-28): a file drop as a move.
#[cfg(feature = "wayland")]
pub use wayland::{drag_files_as_icons, dropped_as_move, prefer_drop_move};
#[allow(unused_imports)]
pub(crate) use handed_activation::take_handed_activation_token;
pub(crate) use display_connection::{Backend, DisplayConnection, select_backend, select_backends};
pub(crate) use headless::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use text_system::*;
#[cfg(feature = "wayland")]
pub(crate) use wayland::*;
#[cfg(feature = "x11")]
pub(crate) use x11::*;

use std::rc::Rc;

use gpui::WindowingModes;

/// Returns the default platform implementation for the current OS.
///
/// A windowed platform connects to the display server the process environment names, or starts
/// headless when it names none, and can switch between those modes later. A headless platform
/// stays headless.
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    if headless || std::env::var_os("ZED_HEADLESS").is_some() {
        linux_platform(WindowingModes::HEADLESS)
    } else {
        linux_platform(WindowingModes::all())
    }
}

/// Returns a platform that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`].
pub fn linux_platform(allowed_modes: WindowingModes) -> Rc<dyn gpui::Platform> {
    Rc::new(LinuxPlatform::new(allowed_modes))
}

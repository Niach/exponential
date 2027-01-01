//! The icon in the menu bar (macOS), the taskbar corner (Windows) or the
//! panel (Linux).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(target_os = "linux")]
pub use linux::{start, Icon};
#[cfg(target_os = "macos")]
pub use native::screens;
#[cfg(not(target_os = "linux"))]
pub use native::{at, start, Icon};

const TITLE: &str = "ARC";

pub enum Event {
    /// The icon was pressed; its place on the screen, when the system says.
    Press(Option<(f32, f32)>),
    /// Whether a panel shows the icon now.
    Hosted(bool),
    /// Quit, in the menu Linux panels draw themselves.
    #[cfg(target_os = "linux")]
    Quit,
}

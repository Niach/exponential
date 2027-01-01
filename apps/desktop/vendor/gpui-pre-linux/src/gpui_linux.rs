#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;

pub use linux::{current_platform, hand_activation_token, linux_platform, refuse_accessibility_actions};
// Exponential patch (#EDE-316).
#[cfg(any(feature = "wayland", feature = "x11"))]
pub use linux::set_clipboard_read_timeout;
// Exponential patch (#AOS-28).
#[cfg(feature = "wayland")]
pub use linux::{drag_files_as_icons, dropped_as_move, prefer_drop_move};

#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;

pub use linux::{current_platform, hand_activation_token, linux_platform, refuse_accessibility_actions};
// Exponential patch (#EDE-316).
#[cfg(any(feature = "wayland", feature = "x11"))]
pub use linux::set_clipboard_read_timeout;

//! The tray app's parts without a window: its assets and the runner it
//! starts ([`runner`]), which sends it the screens.

pub mod assets;
pub mod runner;

/// The setup window's size, and the popup's width.
pub const SETUP: (f32, f32) = (400.0, 600.0);
pub const POPUP_WIDTH: f32 = 360.0;

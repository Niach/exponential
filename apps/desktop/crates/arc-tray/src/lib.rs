//! The computer's one tray: its icon and windows ([`window`]), and the runner's
//! half ARC starts for them ([`runner`]), which sends the screens.

mod glyph;
pub mod runner;
mod tray;
pub mod window;

/// The setup window's size, and the popup's width.
pub const SETUP: (f32, f32) = (400.0, 600.0);
pub const POPUP_WIDTH: f32 = 360.0;

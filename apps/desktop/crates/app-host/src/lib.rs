//! Runs one of the user's Exponential apps for a small screen (#ARC-67):
//! [`face`] = what an app shows (a file on the computer, never code),
//! [`run`] = its action through the format 7 engine, [`screen`] = the round
//! screen as A2UI messages, [`host`] = the two together over [`host::Io`],
//! [`save`] = a drawn screen kept as an app (#AOS-5).

pub mod face;
pub mod host;
pub mod run;
pub mod save;
pub mod screen;

pub use face::Face;
pub use host::{AppRef, Clock, Io, IoError, LocalClock, Running};
pub use screen::{Do, HoursScreen, Phase};

//! Runs one of the user's Exponential apps for a small screen (#ARC-67):
//! [`face`] = what an app shows (a file on the computer, never code),
//! [`run`] = its action through the format 7 engine, [`screen`] = the round
//! screen as A2UI messages, [`host`] = the two together over [`host::Io`],
//! [`slot`] = an app that brings its own `arc` screen (#AOS-5),
//! [`count`] = its presses that count ("+1"), each saved on its own,
//! [`save`] = a drawn screen kept as an app (#AOS-5),
//! [`store`] = the packages our store offers, signed (#AOS-5).

pub mod count;
pub mod face;
pub mod host;
pub mod run;
pub mod save;
pub mod screen;
pub mod slot;
pub mod store;

pub use count::{Done, Job};
pub use face::Face;
pub use host::{AppRef, Clock, Io, IoError, LocalClock, Press, Running, Shown};
pub use screen::{Do, HoursScreen, Phase};
pub use slot::SlotApp;

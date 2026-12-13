//! #EXP-2750 (phase 2 of the generic runner, #EXP-2748): the runner core's
//! vocabulary, shared by every host (the CLI daemon, the desktop) and every
//! backend (Exponential today; ARC and MCP next).
//!
//! - [`work`]: the work a backend hands the host ([`WorkItem`] = one
//!   session of the tree, [`WorkMessage`] = one line of its conversation)
//!   and the device's writes about it ([`WorkSink`]: claim, consume,
//!   brief, report, reseal, picks, moves).
//! - [`run`]: what a running session writes back ([`RunSink`]: reports,
//!   replies, cards, subagents, memories, its end).
//! - [`backend`]: the adapter a backend implements ([`Backend`]: identity,
//!   presence, work source, run sink, commands, tools, git credentials,
//!   peers) and the per-backend state it owns ([`backend::Shutdown`]).
//! - [`host`]: the host process's own files (the daemon's pidfile, the
//!   running binary).
//!
//! Types and traits only: whoever plans (`coding::pickup::plan`) or runs
//! (`engine::lifecycle`) work reads these, never a backend's wire.

pub mod backend;
pub mod host;
pub mod run;
pub mod work;

pub use backend::Backend;
pub use run::RunSink;
pub use work::{WorkError, WorkItem, WorkMessage, WorkSink};

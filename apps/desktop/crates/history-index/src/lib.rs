//! #EXP-2340 THE DEVICE HISTORY INDEX (`packages/domain-contract/fixtures/
//! history-index.json`, whose `$comment` is the spec).
//!
//! Every agent transcript on this device (the claude CLI store, codex
//! rollouts, the engine journals) projected into SQLite with FTS5 (trigram over prose, porter over tool output),
//! masked, with a byte-range pointer back to the raw line. Devices only:
//! nothing here ever reaches the server.
//!
//! * The CORE ([`mask`], [`repair`], [`project`], [`retention`]) is pure
//!   and replays the fixture.
//! * [`store::HistoryIndex`] is the SQLite adapter; [`tailer`] the loop the
//!   desktop app and the headless daemon run ([`tailer::spawn`]), under
//!   the resource cap ([`throttle`]) and counting into [`stats`].

pub mod fanout;
pub mod history;
pub mod mask;
pub mod pin;
pub mod project;
pub mod repair;
pub mod retention;
pub mod stats;
pub mod store;
pub mod tailer;
pub mod throttle;

pub use mask::Masker;
pub use project::{Agent, Meta, Pointer, Projector, Row, Stats};
pub use store::{Counts, Hit, HistoryIndex, Ingest, Scope, TextMatch};
pub use tailer::{index_path, spawn, spawn_with, Runner, Tailer, Tick};
/// THE switch (`settings.json` `historyIndex`, on only when it is JSON
/// `true`), shared with every PR of #EXP-2336.
pub use retention::{enabled, enabled_in, ENABLED_KEY};
pub use pin::disable;

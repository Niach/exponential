//! `backend-arc` (#ARC-6): the ARC backend of the generic runner (#EXP-2748
//! phase 4). This machine is the endpoint of the user's ARCs: the ARC
//! seals its turns to it (ARC wire v1, `docs/proto.md`), the phone only
//! relays (`docs/arcd.md`).
//!
//! - [`kind::ArcKind`]: the `runner_core::backends::Kind` a host runs
//!   (`arcd`, `exponential daemon`): `backends add arc` pairs (the phone's
//!   `Approver` mints a cert with caps `runner`), `run` is the worker.
//! - [`backend::ArcBackend`]: the `Backend` facets.
//! - [`hub::Hub`]: the endpoint's core, I/O-free: the Noise responder per
//!   ARC ([`session`]), voice turns ([`audio`], [`speech`], [`agent`]), the
//!   show tool's screen (`arc_display`), the glances ([`modules`]) and the
//!   phone's live feed ([`publisher`]).
//! - [`accounts`] (#EXP-2806): the login and model the agent runs on, from
//!   Exponential's account store.
//! - [`net`], [`pair`], [`worker`], [`tools`]: eNet, pairing, the worker
//!   loop and the ARC's MCP tools.
//! - [`genui`] (#ARC-27): `generate_ui` among those tools: the machine's
//!   Interface model, then its Emergency fallback.
//! - [`link`] (#ARC-44): the phone that scanned this computer's code signs
//!   it in to Exponential.
//! - [`voices`] (#ARC-19): the user's voices (arc-voice's store, under
//!   [`store::Store::voices`]) copied between the user's own computers.

pub mod accounts;
pub mod agent;
pub mod answers;
pub mod app_lists;
pub mod apps;
pub mod audio;
pub mod backend;
pub mod doctor;
pub mod exponential;
pub mod genui;
pub mod here;
pub mod hub;
pub mod kind;
pub mod link;
#[cfg(unix)]
pub mod mail;
pub mod modules;
pub mod net;
pub mod outbox;
pub mod pair;
pub mod pictures;
pub mod publisher;
pub mod save_app;
pub mod session;
pub mod sign_in;
pub mod speech;
pub mod store;
pub mod tools;
pub mod trouble;
pub mod voice_cli;
pub mod voices;
pub mod worker;

pub use kind::ArcKind;

/// This crate's version (the tools server's `serverInfo.version`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

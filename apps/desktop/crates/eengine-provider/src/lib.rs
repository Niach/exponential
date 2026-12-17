//! EXP-2784: the runtime of the format 7 `provider` kind
//! (docs/spec/app-wrappers.md 3.2, 6, 8, 13.1; the body is
//! `packages/eengine/fixtures/express-provider.json`). An `app` consumes
//! ports; a provider IMPLEMENTS a port kind with a sandboxed Rhai script.
//! The pure engine never runs one (`kindNotLoadable`); this crate does, on
//! a desktop device, for every provider with or without a GUI.
//!
//! - **Loading** ([`package::load`]): the envelope checks, the content
//!   address, the asset hashes and the signature of eui-core's
//!   `host::package7`, then the body checker of the fixture ([`body`]).
//! - **The worker** ([`worker`]): one process per call
//!   (`eengine-provider-worker`), a Rhai engine with limits on operations,
//!   call depth, sizes, wall time and host calls, and a host-side memory
//!   watchdog; no file system, network, environment or clock. Every effect
//!   is a JSON-RPC call over stdio to the host. Ported from easy-bizz's
//!   extension kit (`ext-runtime`, same owner, Apache-2.0 OR MIT).
//! - **Host ports v1** ([`ports`], checked in [`host`]): `files` (read-only
//!   inside bound path slots), `net` (GET to declared https origins),
//!   `secret` (an opaque handle whose value never enters the worker), `open`
//!   (a URL of a declared scheme to the OS, an effect) and `log`, each
//!   behind a trait so hosts and tests inject their own.
//! - **Capabilities are typed values** ([`engine::PathSlot`],
//!   [`engine::SecretHandle`]): a script cannot pass a made-up string where
//!   one is expected.
//! - **An instance** ([`instance::Instance`]): one call at a time (a FIFO
//!   queue), typed failures, `unknown_outcome` for an effect whose result is
//!   not known, never an automatic retry, a step trace per call.
//! - **Spec as data** ([`HOST_API`], `host-api.json`): a test keeps the
//!   Rhai registrations equal to it.
//! - **Recorded tests** ([`conformance`]) and **MCP tools** (`mcp`, feature
//!   `mcp`: emcp's `ToolProvider`).
//!
//! - **The `ui` port** (a GUI wrapper's): this crate checks its blocks
//!   (`app`, `locators`, `dialogs`; [`body::UiSpec`]), hands the script
//!   typed [`engine::Locator`]s for declared names only, and serves the
//!   read functions through the [`ports::Ui`] trait, which epilot-wrap
//!   implements over the accessibility tree. READ OPS ONLY in this round;
//!   agents get them only until #EXP-2791.

pub mod body;
pub mod conformance;
mod convert;
pub mod engine;
mod error;
mod helpers;
pub mod host;
pub mod instance;
mod limits;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod package;
pub mod ports;
pub mod rpc;
pub mod spawn_policy;
pub mod worker;

pub use body::{ActClass, DestinationKind, Op, OpClass, OpDestination, Port, PortScope, Refusal, Spec};
pub use error::{ErrorKind, Failure, FailureKind, HostError, SeenNode, UiCode, UiFailure};
pub use instance::{CallResult, Grants, Instance, Step};
pub use limits::Limits;
pub use package::{load, load_dir, LoadOptions, Provider};
pub use worker::Runner;

/// The host API spec (`host-api.json`).
pub const HOST_API: &str = include_str!("../host-api.json");

/// The body contract (`packages/eengine/fixtures/express-provider.json`).
pub const PROVIDER_FIXTURE: &str = include_str!("../../../../../packages/eengine/fixtures/express-provider.json");

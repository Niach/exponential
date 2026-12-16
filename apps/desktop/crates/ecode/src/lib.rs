//! eCode on devices (#EXP-1615, epic #EXP-1612): git and CI as one library,
//! server-free. `ecode-core` is the pure half (the spec's model, replayed from
//! `packages/ecode/fixtures`); this crate puts the I/O behind five traits so
//! a host plugs in its own transport and storage:
//!
//! - [`Remote`]: where objects go (credentials, fetch, push);
//! - [`Forge`]: the review unit, every op of `forge.json`;
//! - [`Ci`]: pipelines, runs, jobs and logs (feature `runner`: [`run_job`]
//!   runs one job behind a [`Sandbox`], #EXP-1617);
//! - [`Store`]: review and run objects; [`Store::update_ref`] is the ONE
//!   serialization point (compare-and-swap);
//! - [`SecretSource`]: injects secrets into a process, never returns them.
//!
//! [`LocalRepo`] (feature `repo`) is the local git on gitoxide. Providers sit
//! behind features: `local` (a [`LocalForge`] over a file [`Store`] plus
//! [`LocalRepo`]), `github` (REST, a token or the device flow, polling) and
//! `exponential` (credentials from the server's `repositories.credentials`;
//! with `repo`, also [`exp_git`], the `exp://` transport `git-remote-exp`
//! runs on, and [`exp_jobs`], the git jobs a team device runs). Feature
//! `compose`: [`compose`], the merge train's engine (a port of
//! `scripts/merge-train/compose.ts`, resolver rules included), which
//! [`exp_jobs`]' `compose` job runs for an eCode repository's train.

pub use ecode_core as core;

mod ci;
mod credentials;
mod error;
mod forge;
mod git;
mod remote;
mod secrets;
pub mod spawn_policy;
mod store;

#[cfg(feature = "repo")]
mod repo;

#[cfg(feature = "local")]
mod local;

#[cfg(feature = "runner")]
mod runner;

#[cfg(feature = "workflows")]
mod workflows;

// #EXP-1617: the merge train's engine (compose.ts) on git argv.
#[cfg(feature = "compose")]
pub mod compose;

#[cfg(feature = "github")]
pub mod github;

#[cfg(feature = "exponential")]
pub mod exponential;

#[cfg(any(feature = "github", feature = "exponential"))]
mod http;

// #EXP-1616: `exp://` (the team bucket as the remote) and the device jobs of
// eCode's own forge: the exponential provider over a local repo.
#[cfg(all(feature = "exponential", feature = "repo"))]
pub mod exp_git;

#[cfg(all(feature = "exponential", feature = "repo"))]
pub mod exp_jobs;

pub use ci::*;
pub use credentials::*;
pub use error::*;
pub use forge::*;
pub use git::{git_available, GitCommand};
pub use remote::*;
pub use secrets::*;
pub use store::*;

#[cfg(feature = "repo")]
pub use repo::*;

#[cfg(feature = "local")]
pub use local::*;

#[cfg(feature = "runner")]
pub use runner::*;

#[cfg(feature = "workflows")]
pub use workflows::*;

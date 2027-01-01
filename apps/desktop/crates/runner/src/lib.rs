//! #EXP-2749 (phase 1 of the generic runner, #EXP-2748): the host loop of a
//! registered device, one library for both hosts.
//!
//! - [`daemon`]: the CLI daemon's loop whole (presence, the heartbeat and
//!   its work pull, the session pickup off the synced shapes, device
//!   commands, account rotation, updates), with [`launch`] /
//!   [`session_host`] / [`registry`] running the sessions it picks up and
//!   [`agent_login_host`] its remote sign-ins.
//! - [`caps`], [`device_commands`], [`pickup_steps`]: what the desktop app's
//!   gpui loop (`ui::device_sync`, `ui::session_pickup`,
//!   `ui::steer_wiring`) runs from here instead of its own copies.
//!
//! - [`machine`] (#EXP-2751): the machine host: no registry = the daemon
//!   as ever; one root backend = its worker in-process; several = one worker
//!   process each, supervised; [`exponential_kind`] = the Exponential
//!   backend kind those workers run.
//!
//! The Exponential calls (tRPC, the synced rows, `session_device.*`) stay
//! where they were; phase 2 (#EXP-2750) moves them behind a `Backend`.

pub mod actions_runner;
pub mod agent_login_host;
pub mod app_start;
pub mod background;
pub mod ci_switch;
pub mod caps;
pub mod cloud_guest;
pub mod computer;
pub mod context;
pub mod daemon;
pub mod device_commands;
pub mod exponential_kind;
pub mod inside_app;
pub mod inventory;
pub mod launch;
pub mod launch_defaults;
pub mod local_kind;
pub mod machine;
pub mod model_jobs;
#[cfg(unix)]
pub mod pages;
// #EXP-2750: the Exponential backend's (members' spaces, the voice host).
pub use backend_exponential::members;
pub mod pickup_steps;
pub mod prefs;
pub mod registry;
pub mod self_update;
pub mod session_env;
pub mod session_host;
pub mod space;
mod store_open;
pub use backend_exponential::voice_host;

/// The CLI's own version: release CI injects the `cli-v*` tag version via
/// `EXP_CLI_VERSION`; dev builds fall back to the workspace version. Inside
/// the desktop app ([`inside_app`]) it is the app's.
pub fn cli_version() -> &'static str {
    inside_app::version().unwrap_or(option_env!("EXP_CLI_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")))
}

//! The Engine (#VAPP-259): one runtime for Apps in every host. The Apps
//! format and its pure logic are genUI's host (`eui_core::host`); the Engine
//! is the stateful, I/O-bearing part every host re-implemented: app instances
//! and their lifecycle, sources over a [`providers::RecordStore`], dispatch,
//! the outbox and the device ports, over the providers a host hands it
//! ([`providers::HostConfig`]).
//!
//! The contract is `packages/eengine` (fixtures + the TS twin
//! `@exp/eengine`); `tests/fixtures.rs` replays it. Modules never depend on
//! the Engine; the Engine takes them through their release tags, the heavy
//! ones behind features (`sqlite`).

pub mod capability;
pub mod contract;
pub mod events;
pub mod express;
pub mod express_ports;
pub mod instance;
pub mod lifecycle;
pub mod outbox;
pub mod package;
pub mod pdf;
pub mod ports;
pub mod providers;
pub mod runner;
#[cfg(feature = "sqlite")]
pub mod sqlite;
pub mod stores;
pub mod synced;
pub mod tools;

pub use lifecycle::{lifecycle_step, Effect, LifecycleContext, LifecycleEvent, LifecycleState, Phase};
pub use providers::{
    BlobStore, Clock, EngineIdentity, Failure, HostConfig, HostInfo, HostZone, Identity, NetworkPolicy, Presentation, Pushed, RecordStore, RecordWrite, Subscription, SyncTransport, Vault, WindowHost, WriteAck, WriteBatch,
};
pub use capability::Capability;
pub use runner::{runner_config, runner_failure, runner_package, runner_say, runner_toast, FormFactor, RunnerConfig, RunnerFailure};
pub use instance::{AppInstance, CallResult};
#[cfg(feature = "sqlite")]
pub use sqlite::SqliteRecordStore;
pub use stores::{FsBlobStore, LocalIdentity, MemoryRecordStore, MemoryVault};
pub use synced::{record_call, OutboxLog, Submitted, SyncedListener, SyncedRecordStore};

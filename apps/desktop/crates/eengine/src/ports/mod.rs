//! #VAPP-313 (epic #VAPP-310, App Express v1): PORTS, THE ONE PERMISSION
//! MODEL. A package's authority is exactly its declared ports (and its
//! `app` imports), intersected with the grants the person gave at install.
//! Nothing is ambient: no network, files, clock or other app's records
//! without a port. Locked by `packages/eengine/fixtures/ports.json`.
//!
//! - [`port`]: the host port SDK. One [`Port`] trait a host (or erechner,
//!   for its own invoice/pdf/archive/mail ports) implements, a
//!   [`PortRegistry`] it registers them in, and [`HostProfile`]s (which
//!   kinds a host offers; a package whose `requires` a profile lacks is not
//!   installable there).
//! - [`decl`]: a package's port declarations and `app` imports (the format 7
//!   IR's `ports`/`uses`, #VAPP-311).
//! - [`broker`]: the check at load (declared kinds and ops exist, scopes are
//!   valid, used ⊆ declared, `app` imports installed, pinned by hash, signed,
//!   acyclic) and at call (declared op, granted, inside the scope), the
//!   grants and the consent sheet generated from the ports.
//! - [`effects`]: the outbox runner. Effects leave only after the action's
//!   transaction commits, each with the core's idempotency key, retried with a
//!   deterministic backoff, their status visible to the UI.
//! - [`trigger`]: package triggers (`schedule`, `event`, `record`,
//!   `webhook`) with debounce; webhook HMAC verification.
//! - [`jobs`]: long-running jobs: batches under a fuel budget, progress,
//!   cancel, a resumable cursor.
//! - [`builtin`]: the generic first-party ports: `files` (a picked folder),
//!   `net` (an https allow-list), `webhook`, `kv` and `vault` (the Vault).

pub mod broker;
pub mod builtin;
pub mod decl;
pub mod effects;
pub mod jobs;
pub mod port;
pub mod trigger;

pub use broker::{consent_grants, consent_sheet, grants_on_update, load_check, port_decide, Installed, InstalledApp, LoadIssue, LoadReport, PortGrants, PortVerdict};
pub use decl::{AppImport, PortDecl, PortUse};
pub use effects::{backoff_ms, EffectEntry, EffectOutbox, EffectStatus, EffectStore, EffectsSummary, MemoryEffectStore, PendingEffect};
pub use jobs::{Batch, Job, JobRunner, JobState, JobStore, MemoryJobStore};
pub use port::{HostProfile, OpClass, OpSpec, Port, PortContext, PortError, PortErrorCode, PortRegistry, PortSpec};
pub use trigger::{parse_duration_ms, verify_hmac, Cron, Fire, Trigger, TriggerDecl, TriggerRunner};

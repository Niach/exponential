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
//!   installable there), and [`PortRegistry::port_kinds`], the `portKinds`
//!   the core's checker reads.
//! - [`decl`]: a package's ports as the format 7 IR carries them
//!   (`body.ports`, docs/spec/apps.md A4/A7), `app` ports included.
//! - [`broker`]: what the host checks before load (its registered kinds and
//!   their scope values, `app` targets installed with the pinned hash,
//!   exporting the imports, acyclic; the type-level check is the core's),
//!   grants `{ops, scope}` (attenuation only), the consent sheet generated
//!   from the ports, grants across updates, and the check of every call.
//! - [`effects`]: the outbox runner. Effects leave only after the action's
//!   transaction commits, each with the core's idempotency key, retried with a
//!   deterministic backoff, their status visible to the UI.
//! - [`trigger`]: package triggers (`schedule`, `event`, `record`,
//!   `webhook`) with debounce; webhook HMAC verification.
//! - [`inbound`]: inbound webhooks on a device (#VAPP-325): a granted
//!   webhook port's route under the install's token, the HMAC check, and
//!   (feature `listener`) the loopback HTTP listener.
//! - [`jobs`]: long-running jobs: batches under a fuel budget, progress,
//!   cancel, a resumable cursor.
//! - [`builtin`]: the generic first-party ports: `files` (a picked folder),
//!   `net` (an https allow-list), `webhook`, `kv` and `vault` (the Vault).
//! - [`capability`]: format 6 capabilities migrated onto ports
//!   (`device.<name>` kinds over the existing natives and the bridge).

pub mod broker;
pub mod builtin;
pub mod capability;
pub mod decl;
pub mod effects;
pub mod inbound;
pub mod jobs;
pub mod port;
pub mod trigger;

pub use broker::{consent_grants, consent_sheet, grant_within, grants_on_update, host_check, port_decide, required_missing, Installed, InstalledApp, LoadIssue, PortGrant, PortGrants, PortVerdict};
pub use decl::{AppImports, AppTarget, PortDecl};
pub use effects::{backoff_ms, EffectEntry, EffectOutbox, EffectStatus, EffectStore, EffectsSummary, MemoryEffectStore, PendingEffect};
pub use jobs::{Batch, Job, JobRunner, JobState, JobStore, MemoryJobStore};
pub use port::{HostProfile, OpClass, OpSpec, Port, PortContext, PortError, PortErrorCode, PortRegistry, PortSpec};
pub use trigger::{parse_duration_ms, triggers_of_body, verify_hmac, Cron, Fire, Trigger, TriggerDecl, TriggerRunner};

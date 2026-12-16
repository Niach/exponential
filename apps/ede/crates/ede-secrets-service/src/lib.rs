//! `exponential-secrets` (#EDE-316): the process that runs ede-secrets. It
//! holds the [`ede_secrets::policy::Policy`] with its stores and log, the
//! adapter [`ede_secrets::adapter::Registry`] and the sync keeper's
//! settings behind ONE lock ([`service::Service`]), and answers the
//! `secrets` domain of `exponential-services` (the shell's Keys window).
//!
//! **Who may talk to it, the whole chain** ([`channel`]):
//!
//! 1. The compositor starts `exponential-services serve` as its helper
//!    (`[session] helpers = "compositor"`) and hands it each connection
//!    with the principal that asked, marked as the person's only when the
//!    shell helper it started asked (by connection: a consented
//!    `exponential-ctl` or a `control.toml` binary holds the root grant
//!    too, and is not the person).
//! 2. The services daemon serves its person-only `secrets` domain to those
//!    marked connections alone (never `services.sock`, never the command
//!    line, never the MCP face).
//! 3. With `[secrets] enabled = true` the compositor starts THIS process as
//!    a helper of its own too: its control channel at fd 3 (a bound child
//!    grant holding no capability, kept for the sealed prompt alone) and a
//!    link intake. Whenever this process or the services daemon starts,
//!    the compositor makes a socket pair and hands one end to each; the
//!    domain's requests come over that link.
//! 4. This process holds its parent by a pidfd ([`channel::Parent`]),
//!    takes both descriptors once and refuses each, and each link, unless
//!    its other end was made by that parent (`SO_PEERCRED`: same user, the
//!    parent's pid). Before it opens anything in its state folder,
//!    `helper_hello` on the control channel must name this helper and its
//!    pid (a compositor answers it only on a helper's own channel), and the
//!    parent must then still be running and still its parent. Its
//!    environment is the compositor's allow list. It binds nothing: there
//!    is no path another process could connect to. It refuses ptrace and
//!    core dumps, and ends with the compositor.
//!
//!    What that proves: the parent is a compositor of eDE that started this
//!    process as its helper. Not that it is the session's: a process of the
//!    same user can start a genuine compositor of its own (nested or
//!    headless) with its own `compositor.toml` and state folder, and its
//!    helper passes every check (design section 9). No proof against the
//!    person's own user. The parent's executable is not checked: a
//!    compositor that starts helpers refuses ptrace (`PR_SET_DUMPABLE 0`),
//!    which closes its `/proc/<pid>/exe` to its own children too.
//! 5. Inside the shell, only its built-in documents reach the domain
//!    (`ede-shell`'s `person_only`): an edited or overridden shell
//!    document can neither call `secrets` nor bind its snapshot.
//!
//! Every request on the channel is the person's: the only consumer this
//! process ever builds is `Consumer::from_channel("person", …)`. There is
//! no agent face: no MCP tool, no command a session could run, no
//! per-session socket, no `session` or `package` consumer.
//!
//! **Off by default**: with `[secrets] enabled` unset or false in
//! `compositor.toml` the compositor does not start it (started anyway,
//! [`paths::enabled`] ends it at once and it touches no file); the sync keeper is off ([`store::Sync::enabled`]) until
//! the person turns it on, and looks after no file until one is added.
//!
//! **The state folder** (`$XDG_STATE_HOME/exponential-desktop/secrets/`,
//! 0700, files 0600): the stores, `keeper.json`, the log in `log/` (this
//! process is its one writer and holds a lock on it; the shell reads its
//! lines through the snapshot) and the log's head in `head/`, outside
//! the log folder ([`ede_secrets::audit::FileHead`]).
//!
//! **What rests on configuration or a later slice** (design v4 §9): the
//! stores, the log and its head are the person's files (any process of the
//! same user can edit them; they move out of reach with the phase-4
//! sandbox); the sealed prompt is not wired yet ([`prompter::NoPrompter`]
//! drops the policy's seat: merges and confirmations answer "prompt not
//! available"); the screen lock arrives only when the shell calls
//! `screen_locked`, and no session ends reach the policy (there are no
//! session consumers yet); the policy sweeps every
//! [`service::SWEEP_EVERY`].

pub mod catalog;
pub mod channel;
pub mod checks;
pub mod harden;
pub mod keyring;
pub mod paths;
pub mod prompter;
pub mod service;
pub mod store;

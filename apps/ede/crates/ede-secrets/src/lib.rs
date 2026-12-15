//! Exponential Desktop's secrets (#EDE-316): the foundation of
//! `exponential-secrets`, the broker that asks the backends that keep the
//! secrets (KeePassXC, gpg-agent, SSH agents, the keyring) and stores no
//! value itself (design v2, `ede-secrets-design-v2.md` on #EDE-316).
//!
//! - [`adapter`]: the neutral interface every backend answers through, and
//!   the [`adapter::Registry`] that picks, per backend and operation, the
//!   adapter with the safest value channel. No real adapter lives here yet.
//! - [`sync`]: the sync keeper for KeePass files shared through Syncthing:
//!   conflict copies recognised, backed up, merged through a tool behind a
//!   trait (the `keepassxc-cli` runner is slice 2).
//!
//! A library only: no binary, no service, nothing runs and nothing is on
//! until a later slice wires it (`KeeperConfig::enabled` is false).

pub mod adapter;
pub mod audit; pub mod grants; pub mod policy; // #EDE-316: who may use a secret, the grants it keeps, the log (`policy` docs)
pub mod sealed; // #EDE-316: what the sealed prompt reads, checks, shows and answers (`sealed` docs)
pub mod sync;

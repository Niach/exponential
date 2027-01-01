//! ARC's core, shared by the phone apps (through their library), the
//! runner daemon (`arcd`) and the bridge.
//!
//! - [`Router`]: which agent backend ARC talks to.
//! - [`ModuleHost`]: the modules (tasks, code, ci), each with a local default
//!   provider that MCP can replace.
//! - [`Identity`]: the eNet identity (ed25519) every ARC install carries.
//! - [`whole`]: which questions an ARC shows in full (#ARC-135).
//! - [`bridge`]: what the ARC bridge and the phone exchange (#ARC-8).
//!
//! Skeleton (#ARC-1): the types the apps and daemon link against; the real
//! routing and module providers land with their own issues.

pub mod a2ui;
pub mod bridge;
pub mod skill;
pub mod whole;

use std::collections::BTreeMap;
use std::fmt;

/// This crate's version, shown by the apps and `arcd --version`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// An agent ARC can talk to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Backend {
    /// An Exponential runner's main assistant session.
    ExponentialRunner,
    /// A model running on the phone itself.
    Local,
    /// A vendor assistant reached through the bridge (Claude Duet, OpenAI
    /// Dots, Meta Muse).
    Bridge(String),
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Backend::ExponentialRunner => f.write_str("Exponential runner"),
            Backend::Local => f.write_str("On this phone"),
            Backend::Bridge(name) => f.write_str(name),
        }
    }
}

/// Picks the backend ARC's turns go to.
#[derive(Clone, Debug, Default)]
pub struct Router {
    selected: Option<Backend>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn select(&mut self, backend: Backend) {
        self.selected = Some(backend);
    }

    pub fn selected(&self) -> Option<&Backend> {
        self.selected.as_ref()
    }
}

/// A module's interface: what it does, independent of who provides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Module {
    Tasks,
    Code,
    Ci,
}

impl Module {
    pub const ALL: [Module; 3] = [Module::Tasks, Module::Code, Module::Ci];
}

/// Who provides a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provider {
    /// The built-in, on-device default.
    Local,
    /// An MCP server, by name.
    Mcp(String),
}

/// The modules and their providers. Every module starts on [`Provider::Local`].
#[derive(Clone, Debug)]
pub struct ModuleHost {
    providers: BTreeMap<Module, Provider>,
}

impl Default for ModuleHost {
    fn default() -> Self {
        Self {
            providers: Module::ALL.into_iter().map(|m| (m, Provider::Local)).collect(),
        }
    }
}

impl ModuleHost {
    pub fn provider(&self, module: Module) -> &Provider {
        &self.providers[&module]
    }

    pub fn set_provider(&mut self, module: Module, provider: Provider) {
        self.providers.insert(module, provider);
    }
}

/// An ARC install's eNet identity (an ed25519 key; its public half is the
/// iroh endpoint id peers dial and pin).
pub struct Identity(enet_core::Identity);

impl Identity {
    pub fn generate() -> Self {
        Self(enet_core::Identity::generate())
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(enet_core::Identity::from_bytes(bytes))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// The endpoint id as text (what a pairing ticket carries).
    pub fn endpoint_id(&self) -> String {
        self.0.endpoint_id().to_string()
    }

    /// The first characters of the endpoint id, for display.
    pub fn short_id(&self) -> String {
        self.endpoint_id().chars().take(10).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_start_local() {
        let mut host = ModuleHost::default();
        for m in Module::ALL {
            assert_eq!(host.provider(m), &Provider::Local);
        }
        host.set_provider(Module::Tasks, Provider::Mcp("linear".into()));
        assert_eq!(host.provider(Module::Tasks), &Provider::Mcp("linear".into()));
        assert_eq!(host.provider(Module::Code), &Provider::Local);
    }

    #[test]
    fn router_selects() {
        let mut router = Router::new();
        assert!(router.selected().is_none());
        router.select(Backend::ExponentialRunner);
        assert_eq!(router.selected(), Some(&Backend::ExponentialRunner));
    }

    #[test]
    fn identity_round_trips() {
        let id = Identity::generate();
        let again = Identity::from_bytes(id.to_bytes());
        assert_eq!(id.endpoint_id(), again.endpoint_id());
        assert_eq!(id.short_id().len(), 10);
    }
}

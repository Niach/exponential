//! #EXP-2302: the device half of the LOCAL genUI models (fixtures
//! genui-model.json + device-models.json). Private by the owner's rule: the
//! weights are never pinned, bundled, uploaded or offered by URL; a person
//! imports a GGUF on one machine and their other machines pull it peer to
//! peer. The runtime is a pinned upstream llama.cpp `llama-server`.

pub mod flavour;
pub mod grammar;
pub mod local;
pub mod runtime;
pub mod server;
pub mod spawn_policy;
pub mod store;
pub mod weights;

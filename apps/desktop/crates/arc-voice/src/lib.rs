//! ARC voice (#ARC-19, #ARC-20): which language a turn was in ([`lang`]),
//! the voices a user owns ([`store`]) and their copy between the user's
//! own computers ([`sync`]). Spec: `docs/voice.md`.

pub mod lang;
pub mod store;
pub mod sync;
pub mod wav;
pub mod wizard;

pub use lang::{detect, spoken, Guess, Lang, Setting};
pub use store::{Meta, Store, StoreError, Voice};

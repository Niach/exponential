//! #EDE-315: eDE's own clipboard manager (it replaces Mint's Diodon), the
//! part that builds anywhere. The shell reads every desk's selection from
//! the compositor (#EDE-126: the person's and each agent space's) and hands
//! the snapshot to [`admit`]; what passes becomes an [`Entry`] of the
//! [`History`]; [`feed`] is the clipboard popup's data (`$/clipboard`,
//! `apps/ede/ui/clipboard.express`).
//!
//! THE SECRET BOUNDARY: a selection carrying a password manager's hint
//! ([`secret::is_secret`]: KeePassXC's `x-kde-passwordManagerHint`, and the
//! like) is refused by [`admit`] before a byte of it is looked at, and
//! [`History::ingest`] only takes an [`Admitted`], which only [`admit`]
//! makes. So a secret is never stored, indexed (search), logged (no
//! [`Content`] prints its bytes) or offered as QR.

pub mod content;
pub mod feed;
pub mod history;
pub mod qr;
pub mod secret;

pub use content::{Content, Kind};
pub use feed::{feed, swatch_url, Key, Popup, PopupCommand};
pub use history::{ClearReport, Entry, History, Retention, SpaceId};
pub use qr::{qr_payload, QrUnavailable, QR_MAX_BYTES};
pub use secret::{admit, Admitted, Refused};

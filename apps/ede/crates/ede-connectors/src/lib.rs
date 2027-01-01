//! arcOS's connectors (#AOS-5): what an extension that signs in somewhere
//! needs, and the first of them, [`mail`].
//!
//! - **The sign-in** is in the person's keyring and nowhere else
//!   ([`keyring`]): a locked or missing keyring is said so, never answered
//!   with a file.
//! - **The accounts** ([`accounts`]) are a list without secrets.
//! - **What a connector keeps** is under `$XDG_DATA_HOME/arcos/connectors`,
//!   readable by the person's user alone ([`files`]), and goes with its account.
//! - **Logs** name an account by its random id and a failure by its kind:
//!   never an address, a server, a subject, or a server's own words.
//! - Nothing here is for an agent: `arcos-services` serves it as a domain of
//!   the person's alone.

pub mod accounts;
pub mod files;
pub mod keyring;
pub mod mail;

use serde::Serialize;

/// Why an account doesn't work right now. What a page says follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Trouble {
    /// The server refused the sign-in. Nothing asks again until the person does.
    Refused,
    /// No network, or the server does not answer.
    Offline,
    /// The server's certificate does not check out. There is no way around it.
    Certificate,
    /// The keyring is locked.
    KeyringLocked,
    /// There is no keyring.
    NoKeyring,
    /// The keyring has no sign-in for the account (any more).
    NoSignIn,
    /// The server answered something else than it should.
    Server,
    /// A file could not be written here.
    Disk,
}

impl From<keyring::KeyringError> for Trouble {
    fn from(e: keyring::KeyringError) -> Self {
        match e {
            keyring::KeyringError::Locked => Trouble::KeyringLocked,
            keyring::KeyringError::Missing => Trouble::NoKeyring,
        }
    }
}

//! #EDE-327 (design v4.1, piece A): Exponential Desktop's grants service.
//!
//! Danny's rule: computer use and the screen reads are asked ONCE PER APP,
//! for its lifetime. The answer is kept here, by root, so nothing the
//! person's programs can write decides it:
//!
//! - **The store** ([`store`]): `/var/lib/exponential-desktop/grants/<uid>`,
//!   root's (file 0600, directory 0755), one JSON document per person:
//!   per app ([`App`]: the CLI on one server and account,
//!   `exponential-cli:<binding>`, or an unsigned program's
//!   `sha256:<hex>`) and permission ([`Permission`]) a state
//!   ([`State`]), the signing key's id and release floor it was given
//!   under, and when. The compositor reads it through `entries` and
//!   watches its directory (M8); only this service and the helper write it.
//! - **The holds** ([`holds`]): a Stop, per login, for an app identity or
//!   a pinned root, under `/run/exponential-grants/holds/<uid>/<login>`:
//!   they outlive the app's connection and a compositor restart, and go
//!   with the login.
//! - **The verbs** ([`wire`]): `grant`, `deny`, `withdraw`, `hold`,
//!   `release_hold`, and the reads `holds` and `entries`. Nothing else, no
//!   free text; the permission is an enum in every one (M9).
//! - **The peer** ([`peer`]): every verb is checked against the asking
//!   process, by root, each time: the session's compositor, started as the
//!   display manager starts it, holding the seat's DRM master, with no
//!   code but root's (M3, v4.1 item 2). `withdraw` alone is also taken
//!   from the person's own helper (`exponential-screen-permission`, under
//!   pkexec), which links this crate and writes the store itself.

pub mod holds;
pub mod peer;
pub mod service;
pub mod store;
pub mod wire;

use serde::{Deserialize, Serialize};

/// Where the store lives.
pub const STORE_DIR: &str = "/var/lib/exponential-desktop/grants";
/// Where the holds live (`RuntimeDirectory=exponential-grants`, preserved).
pub const HOLDS_DIR: &str = "/run/exponential-grants/holds";
/// The per-login records of the checked compositor (root's, 0700; never a
/// grant by itself: "this process is the one we checked").
pub const TRUSTED_DIR: &str = "/run/exponential-grants/trusted";
/// The installed eDE release (the package's), read at a full check.
pub const RELEASE_FILE: &str = "/usr/lib/exponential-desktop/version";
/// Optional: a release that fixes the gate itself raises this; a compositor
/// checked under an older release grants nothing new until the next login.
pub const MIN_FOR_GRANTS_FILE: &str = "/usr/lib/exponential-desktop/min-version-for-grants";
/// The service's socket (`exponential-grants.socket`).
pub const SOCKET: &str = "/run/exponential-grants.sock";
/// The one program whose requests count.
pub const COMPOSITOR: &str = "/usr/bin/exponential-compositor";

/// The permissions an app is asked for once (`ede_protocol::Permission`'s
/// wire names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    ComputerUse,
    ScreenMemoryRead,
    VoiceScreenRead,
}

impl Permission {
    pub const ALL: [Permission; 3] = [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead];
}

/// An app's state for one permission. No entry = never asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The person allowed it, for the app's lifetime.
    Granted,
    /// The person said no when asked: not asked again until restored.
    Denied,
    /// The person took it back in Settings (or a terminal).
    Withdrawn,
}

/// An app's identity, as the compositor examined it (never as it says).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct App(String);

fn lower_hex(hex: &str, len: usize) -> bool {
    hex.len() == len && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl App {
    /// The CLI's ids begin with this and a colon.
    pub const CLI: &'static str = "exponential-cli";

    /// #EDE-327 (piece B, M5): the CLI's id on one server and account: its
    /// `binding`, 32 lowercase hex digits (128 bits) the compositor derives from both
    /// (another server or account is another app, asked once).
    pub fn cli(binding: &str) -> Result<App, String> {
        App::new(&format!("{}:{binding}", App::CLI))
    }

    /// `exponential-cli:` and 32, or `sha256:` and 64, lowercase hex
    /// digits; nothing else.
    pub fn new(id: &str) -> Result<App, String> {
        let unsigned = id.strip_prefix("sha256:").is_some_and(|hex| lower_hex(hex, 64));
        let cli = id.strip_prefix(App::CLI).and_then(|rest| rest.strip_prefix(':')).is_some_and(|hex| lower_hex(hex, 32));
        if cli || unsigned {
            Ok(App(id.to_string()))
        } else {
            Err("not an app id".into())
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Signed by Exponential (its key and floor are kept with a grant).
    pub fn signed(&self) -> bool {
        self.0.starts_with(App::CLI)
    }
}

/// #EDE-327 (M5): an address as the server answered it, for display: at
/// most 254 characters, one `@`, nothing blank or a control.
pub fn valid_email(email: &str) -> bool {
    email.len() <= 254 && email.matches('@').count() == 1 && !email.starts_with('@') && !email.ends_with('@') && !email.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// #EDE-327 (piece B, M5): a server's host as Settings and the prompt show
/// it (`app.exponential.at`, `exp.example.org:8443`, `http://` before
/// one reached without TLS): at most 253 of letters, digits, `.`, `-`,
/// `:`, `[` and `]`.
pub fn valid_host(host: &str) -> bool {
    let host = host.strip_prefix("http://").unwrap_or(host);
    !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
}

impl TryFrom<String> for App {
    type Error = String;
    fn try_from(id: String) -> Result<App, String> {
        App::new(&id)
    }
}

impl From<App> for String {
    fn from(app: App) -> String {
        app.0
    }
}

/// A root session id (the Assistant tree a hold covers): a session id's
/// characters, at most 64.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Root(String);

impl Root {
    pub fn new(id: &str) -> Result<Root, String> {
        let ok = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| Root(id.to_string())).ok_or_else(|| "not a root session id".into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Root {
    type Error = String;
    fn try_from(id: String) -> Result<Root, String> {
        Root::new(&id)
    }
}

impl From<Root> for String {
    fn from(root: Root) -> String {
        root.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ids_are_the_two_kinds_and_nothing_else() {
        let binding = "0123456789abcdef0123456789abcdef";
        assert!(App::cli(binding).unwrap().signed());
        assert_eq!(App::cli(binding).unwrap().as_str(), "exponential-cli:0123456789abcdef0123456789abcdef");
        assert!(App::cli("0123456789abcdef").is_err(), "128 bits, not 64");
        assert!(App::new("exponential-cli").is_err(), "the CLI always on a server and account (M5)");
        // M6: the desktop app is let in by its examination and holds no
        // grant on eDE: the store never names it.
        assert!(App::new("exponential-app").is_err());
        let hex = "ab".repeat(32);
        assert!(!App::new(&format!("sha256:{hex}")).unwrap().signed());
        for bad in ["", "exponential", "Exponential-cli", "exponential-cli:", "exponential-cli:0123456789ABCDEF0123456789ABCDEF", "exponential-cli:0123456789abcdef", "exponential-cli:0123456789abcdef0123456789abcdef0", "exponential-cli0123456789abcdef", "sha256:", &format!("sha256:{}", "AB".repeat(32)), &format!("sha256:{hex}0"), "../etc", "exponential-cli\n"] {
            assert!(App::new(bad).is_err(), "{bad:?}");
        }
        assert!(serde_json::from_str::<App>("\"evil\"").is_err(), "checked when read, too");
    }

    #[test]
    fn an_email_is_one_address() {
        assert!(valid_email("p@example.org"));
        for bad in ["", "p", "@x", "p@", "a@b@c", "p @x.org", "p@x.org\nline", &format!("{}@x.org", "a".repeat(250))] {
            assert!(!valid_email(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_host_is_a_host() {
        for good in ["app.exponential.at", "exp.example.org:8443", "[::1]:3000", "localhost", "http://app.exponential.at"] {
            assert!(valid_host(good), "{good}");
        }
        for bad in ["", "a b", "evil\nline", "https://x", "a/b", &"x".repeat(254)] {
            assert!(!valid_host(bad), "{bad:?}");
        }
    }

    #[test]
    fn root_ids_are_plain() {
        assert!(Root::new("6d78e609-c3e6-41ff-a490-0da336dfb901").is_ok());
        assert!(Root::new("capturer").is_ok());
        for bad in ["", "a/b", "a b", "a\n", &"x".repeat(65)] {
            assert!(Root::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn permissions_are_the_protocols_wire_names() {
        let names: Vec<String> = Permission::ALL.iter().map(|p| serde_json::to_string(p).unwrap()).collect();
        assert_eq!(names, ["\"computerUse\"", "\"screenMemoryRead\"", "\"voiceScreenRead\""]);
    }
}

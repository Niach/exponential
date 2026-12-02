//! A package's port declarations and `app` imports: the shape the broker
//! checks. The format 7 IR (#VAPP-311) carries them as `ports` and `uses`;
//! [`PortDecl::of_package`] and [`AppImport::of_package`] read them.
//!
//! ```text
//! port outbox: mail(smtp.send, account: "Versand")
//!   → {"name": "outbox", "kind": "mail", "ops": ["smtp.send"], "scope": {"account": "Versand"}, "why": "…"}
//! uses-app "rechnungen" (Invoice, issue)
//!   → {"name": "rechnungen", "app": "<app id>", "hash": "sha256:…", "signer": "…", "records": ["Invoice"], "actions": ["issue"]}
//! ```

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One `port name: kind(ops…, scope…)` line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PortDecl {
    /// The binding name the package calls it by (`outbox`).
    pub name: String,
    pub kind: String,
    /// The ops the package may call (⊆ the kind's ops).
    pub ops: Vec<String>,
    /// The scope (kind-specific: `{"origins": [...]}`, `{"folder": "picked"}`), checked by the port.
    #[serde(default)]
    pub scope: Value,
    /// Why the package needs it: the consent sheet's line.
    #[serde(default)]
    pub why: String,
}

impl PortDecl {
    pub fn of_package(pkg: &Value) -> Vec<PortDecl> {
        pkg.get("ports").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
}

/// One `uses-app` import: a port of kind `app` onto another installed
/// package's records and actions, pinned by its content hash and signer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppImport {
    /// The binding name (`rechnungen`: `call rechnungen.issue(…)`).
    pub name: String,
    /// The imported package's app id.
    pub app: String,
    /// Its content hash (`sha256:<hex>`): another build of it is another package.
    pub hash: String,
    /// The key it must be signed with (base64url Ed25519 public key).
    pub signer: String,
    #[serde(default)]
    pub records: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub why: String,
}

impl AppImport {
    pub fn of_package(pkg: &Value) -> Vec<AppImport> {
        pkg.get("uses").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
}

/// A use of a port the checker found in the package's actions (`outbox.smtp.send`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortUse {
    pub port: String,
    pub op: String,
}

//! A package's ports as the format 7 IR carries them (docs/spec/apps.md
//! A4, A7): `body.ports = {name: {kind, ops, scope, optional?, why?,
//! clearance?, target?, imports?}}`, read by [`PortDecl::of_body`] in name
//! order. An `app` port (`uses-app`) has `kind: "app"`, no ops, a `target`
//! `{id, major, hash}` and `imports {records, actions}`.
//!
//! ```text
//! port outbox?: test.mail(send, account: "Versand") why "Sends invoices"
//!   → "outbox": {"kind": "test.mail", "ops": ["send"], "scope": {"account": "Versand"}, "optional": true, "why": "Sends invoices"}
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The `app` kind: another installed package's records and actions.
pub const APP_KIND: &str = "app";

/// An `app` port's pinned target.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppTarget {
    pub id: String,
    pub major: u64,
    /// The content hash (`blake3:<hex>`): another build of it is another package.
    pub hash: String,
}

/// What an `app` port imports.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppImports {
    #[serde(default)]
    pub records: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
}

/// One `port` declaration (the binding `name` is the IR map's key).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PortDecl {
    #[serde(default)]
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub ops: Vec<String>,
    #[serde(default)]
    pub scope: Map<String, Value>,
    /// Without a grant it disables the actions that use it instead of refusing the load.
    #[serde(default)]
    pub optional: bool,
    /// Why the package needs it: the consent sheet's line.
    #[serde(default)]
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<AppTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imports: Option<AppImports>,
}

impl PortDecl {
    pub fn is_app(&self) -> bool {
        self.kind == APP_KIND
    }

    /// The ops an action may call on it: an `app` port's imported actions, else its `ops`.
    pub fn callable(&self) -> Vec<String> {
        if self.is_app() {
            self.imports.as_ref().map(|i| i.actions.clone()).unwrap_or_default()
        } else {
            self.ops.clone()
        }
    }

    /// `body.ports` in name order (absent or malformed = none).
    pub fn of_body(body: &Value) -> Vec<PortDecl> {
        let ports: BTreeMap<String, PortDecl> = body.get("ports").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        ports.into_iter().map(|(name, d)| PortDecl { name, ..d }).collect()
    }
}

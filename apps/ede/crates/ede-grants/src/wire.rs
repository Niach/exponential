//! The service's requests and replies: one JSON line each way. Nothing
//! else is accepted: unknown ops or fields are refused, and nothing a
//! request carries is a path or free text.

use serde::{Deserialize, Serialize};

use crate::{
    holds::{Hold, Scope},
    store::Entry,
    App, Permission,
};

/// A request is never longer.
pub const MAX_LINE: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// The person allowed `app` `permission` (the compositor's own prompt).
    /// A signed app's grant names the key and floor it was examined under.
    Grant {
        app: App,
        permission: Permission,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        floor: Option<String>,
        /// #EDE-327 (M5): the CLI's server and account as the prompt
        /// showed them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        email: Option<String>,
    },
    /// The person said no when asked: not asked again until restored.
    Deny {
        app: App,
        permission: Permission,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        email: Option<String>,
    },
    /// The person took it back (Settings, through the compositor first).
    Withdraw { app: App, permission: Permission },
    /// A Stop: `permission` held for `scope` in this login.
    Hold { scope: Scope, permission: Permission },
    /// The person allowed it again (the sealed button).
    ReleaseHold { scope: Scope, permission: Permission },
    /// Every hold of this login.
    Holds {},
    /// The person's entries (the compositor reads the store through this:
    /// the files are root's alone).
    Entries {},
}

/// What a read answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Holds(Vec<Hold>),
    Entries(Vec<Entry>),
}

impl Request {
    /// The granting direction: `grant`, `deny` (the person's stored
    /// answer) and `release_hold` ("Allow again").
    pub fn grants(&self) -> bool {
        matches!(self, Request::Grant { .. } | Request::Deny { .. } | Request::ReleaseHold { .. })
    }

    /// The op's name, for a log line (nothing the request carries).
    pub fn op(&self) -> &'static str {
        match self {
            Request::Grant { .. } => "grant",
            Request::Deny { .. } => "deny",
            Request::Withdraw { .. } => "withdraw",
            Request::Hold { .. } => "hold",
            Request::ReleaseHold { .. } => "release_hold",
            Request::Holds {} => "holds",
            Request::Entries {} => "entries",
        }
    }

    pub fn parse(line: &str) -> Result<Request, String> {
        if line.len() > MAX_LINE {
            return Err("the request is too long".into());
        }
        serde_json::from_str(line.trim_end_matches('\n')).map_err(|_| "not a request".into())
    }
}

/// The reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Vec<Hold>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<Entry>>,
}

impl Reply {
    pub fn line(result: &Result<Option<Answer>, String>) -> String {
        let reply = match result {
            Ok(None) => Reply { ok: true, error: None, holds: None, entries: None },
            Ok(Some(Answer::Holds(holds))) => Reply { ok: true, error: None, holds: Some(holds.clone()), entries: None },
            Ok(Some(Answer::Entries(entries))) => Reply { ok: true, error: None, holds: None, entries: Some(entries.clone()) },
            Err(e) => Reply { ok: false, error: Some(e.clone()), holds: None, entries: None },
        };
        let mut line = serde_json::to_string(&reply).unwrap_or_else(|_| r#"{"ok":false}"#.into());
        line.push('\n');
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seven_verbs_and_nothing_else() {
        let grant = Request::parse(r#"{"op":"grant","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse","key":"0123456789abcdef","floor":"0.14.211"}"#).unwrap();
        assert!(matches!(grant, Request::Grant { permission: Permission::ComputerUse, .. }));
        for ok in [
            r#"{"op":"deny","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"screenMemoryRead"}"#,
            r#"{"op":"withdraw","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"voiceScreenRead"}"#,
            r#"{"op":"entries"}"#,
            r#"{"op":"hold","scope":{"root":"tree-a"},"permission":"screenMemoryRead"}"#,
            r#"{"op":"release_hold","scope":{"root":"tree-a"},"permission":"screenMemoryRead"}"#,
            r#"{"op":"holds"}"#,
        ] {
            assert!(Request::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            r#"{"op":"grant","app":"evil","permission":"computerUse"}"#,
            r#"{"op":"grant","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"everything"}"#,
            r#"{"op":"grant","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse","uid":0}"#,
            r#"{"op":"read","path":"/etc/shadow"}"#,
            r#"{"op":"hold","scope":{"root":"../x"},"permission":"computerUse"}"#,
            r#"{"op":"hold","scope":{"app":"exponential-cli:0123456789abcdef0123456789abcdef","root":"tree-a"},"permission":"computerUse"}"#,
            r#"{"op":"hold","scope":{"app":"evil"},"permission":"computerUse"}"#,
            r#"{"op":"hold","scope":{"app":"exponential-cli:0123456789abcdef0123456789abcdef"},"permission":"computerUse"}"#,
            r#"{"op":"release_hold","scope":{"app":"exponential-cli:0123456789abcdef0123456789abcdef"},"permission":"screenMemoryRead"}"#,
            r#"{"op":"deny","app":"exponential-app","permission":"screenMemoryRead"}"#,
            r#"{"op":"holds","login":"c2"}"#,
            r#"{"op":"restore","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse"}"#,
            r#"{"op":"entries","uid":0}"#,
            "not json",
        ] {
            assert!(Request::parse(bad).is_err(), "{bad}");
        }
        assert!(Request::parse(&format!(r#"{{"op":"holds"}}{}"#, " ".repeat(MAX_LINE))).is_err());
    }

    #[test]
    fn replies_are_one_line() {
        assert_eq!(Reply::line(&Ok(None)), "{\"ok\":true}\n");
        assert_eq!(Reply::line(&Err("no".into())), "{\"ok\":false,\"error\":\"no\"}\n");
    }
}

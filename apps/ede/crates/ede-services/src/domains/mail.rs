//! `mail` (#AOS-5): the person's email, [`ede_connectors::mail`] as a
//! domain. Like `secrets` it is the person's alone
//! ([`Service::person_only`]): served only over the connections the
//! compositor marks as the shell's own, never an MCP tool, never on
//! `services.sock` or in the command line's registry. Without an account
//! nothing of it runs.

use std::sync::Arc;
use std::time::Duration;

use ede_connectors::{files, keyring::SecretService, mail};
use ede_protocol::Capability;
use serde_json::{json, Value};

use crate::{ActionSpec, Service};

pub struct Mail(Option<mail::Mail>);

impl Mail {
    /// As the daemon runs it: the person's keyring and data folder.
    pub fn from_env() -> Self {
        Mail(files::default_dir().map(|dir| mail::Mail::new(dir, Arc::new(SecretService::session()), mail::tls::Trust::default())))
    }
}

impl Service for Mail {
    fn name(&self) -> &'static str {
        "mail"
    }

    fn description(&self) -> &'static str {
        "The person's email: the inboxes of their accounts as one list, and what they write."
    }

    fn person_only(&self) -> bool {
        true
    }

    /// Every change is told ([`Service::start`]); this is a backstop.
    fn interval(&self) -> Duration {
        crate::WATCHED_INTERVAL
    }

    fn start(&self, moved: Box<dyn Fn() + Send + Sync>) {
        if let Some(mail) = &self.0 {
            mail.start(moved);
        }
    }

    fn snapshot(&self) -> Value {
        self.0.as_ref().map_or_else(|| crate::unavailable("There is no home folder."), mail::Mail::snapshot)
    }

    fn actions(&self) -> Vec<ActionSpec> {
        let text = json!({"type": "string"});
        let list = json!({"type": "array", "items": {"type": "string"}});
        let sys = Some(Capability::System);
        vec![
            ActionSpec::new("find", "What an address needs to sign in: its servers, an app password, or that it isn't supported.", json!({"address": text}), &["address"], sys),
            ActionSpec::new("add", "Tries a new account's sign-in and keeps it when it works (the snapshot's `setup` says how it went).", json!({"address": text, "password": text, "name": text, "servers": {"type": ["object", "null"]}}), &["address", "password"], sys),
            ActionSpec::new("sign_in", "Tries an account's new password, as `add` does.", json!({"account": text, "password": text}), &["account", "password"], sys),
            ActionSpec::new("cancel", "Ends the sign-in being tried.", json!({}), &[], sys),
            ActionSpec::new("remove", "Removes an account: its sign-in and its mail on this computer.", json!({"account": text}), &["account"], sys),
            ActionSpec::new("open", "A mail's text, and marks it as read.", json!({"mail": text}), &["mail"], sys),
            ActionSpec::new("mark", "Marks a mail as read or unread.", json!({"mail": text, "seen": {"type": "boolean"}}), &["mail", "seen"], sys),
            ActionSpec::new("archive", "Moves a mail to the archive.", json!({"mail": text}), &["mail"], sys),
            ActionSpec::new("save_attachment", "Saves an attachment (its place in the list) into a folder.", json!({"mail": text, "attachment": {"type": "integer"}, "folder": text}), &["mail", "attachment", "folder"], sys),
            ActionSpec::new("send", "Sends a mail; with `mail` it is the reply to that one, with `out` it takes the place of one that did not go.", json!({"account": text, "to": list, "cc": list, "subject": text, "text": text, "mail": {"type": ["string", "null"]}, "out": {"type": ["string", "null"]}}), &["account", "to", "text"], sys),
            ActionSpec::new("open_out", "A mail in the outbox as it was written.", json!({"out": text}), &["out"], sys),
            ActionSpec::new("send_again", "Sends a mail again that did not go, or may not have.", json!({"out": text}), &["out"], sys),
            ActionSpec::new("discard", "Takes a mail out of the outbox.", json!({"out": text}), &["out"], sys),
            ActionSpec::new("check", "Looks for new mail now.", json!({}), &[], sys),
            ActionSpec::new("dismiss", "Takes a notice away.", json!({"notice": {"type": "integer"}}), &["notice"], sys),
        ]
    }

    fn call(&self, action: &str, args: &Value) -> Result<Value, String> {
        self.0.as_ref().ok_or("There is no home folder.")?.call(action, args)
    }
}

//! #EXP-2143 follow-up: "Confirm it's you" — the step-up sheet's reducer,
//! locked ×4 by `packages/domain-contract/fixtures/step-up.json` (web
//! `@exp/domain-contract/step-up`, iOS ExpCore `StepUp`, Android
//! `domain/StepUp`). A SESSION_NOT_FRESH refusal opens the sheet in place; a
//! proof marks the same session fresh and the refused action resumes.
//!
//! The IDE's sheet is `ui::settings::step_up_dialog` (the email change's two
//! steps, linking a provider). The desktop runs no passkey ceremony itself
//! (Add passkey opens the web Account page, where the web sheet runs), so
//! the sheet offers [`provable`] of the account's methods only.

use serde::{Deserialize, Serialize};

pub const NOT_FRESH: &str = "SESSION_NOT_FRESH";
/// The person dismissed the system passkey prompt: no error.
pub const CANCELLED: &str = "CANCELLED";
pub const NOT_FRESH_COPY: &str = "Sign in again to do this (your current session is older than a day).";

/// The sheet's words (fixture `copy`; `{email}` = the account's address).
pub const TITLE: &str = "Confirm it's you";
pub const CONFIRM: &str = "Continue";
pub const RESEND: &str = "Send a new code";

/// The Change email dialog's code step (fixture `changeEmail`): what it says
/// and, above the code field, what the new address ends.
pub const CHANGE_EMAIL_SENT: &str = "Enter the code we sent to {email}. It expires in 10 minutes.";
pub const CHANGE_EMAIL_ENDS: &str = "All other devices, API keys and connected apps will be signed out. Computers that run agents have to be signed in again.";

/// The sign-in screen's code step (fixture `signIn`).
pub const SIGN_IN_SENT: &str = "We sent a code to {email}.";
/// A refused send with this code shows the server's message AND goes on to
/// the code field: the latest mailed code still works.
pub const TOO_MANY_CODES: &str = "TOO_MANY_CODES";
pub const TOO_MANY_TRIES: &str = "TOO_MANY_TRIES";
/// A provider sign-in that ended with `account_not_linked`.
pub const ACCOUNT_NOT_LINKED: &str = "An account with this email already exists but couldn't be linked to that sign-in. Sign in another way, for example with a sign-in code, and add it under Account, or ask your admin.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Passkey,
    Email,
    Password,
}

impl Method {
    /// The method's one line under the title.
    pub fn description(self, email: &str) -> String {
        match self {
            Method::Passkey => "Use your passkey to continue.".to_string(),
            Method::Email => "Enter the code we sent to {email}.".replace("{email}", email),
            Method::Password => "Enter your password to continue.".to_string(),
        }
    }

    /// Its field's label (`None` = no field).
    pub fn field(self) -> Option<&'static str> {
        match self {
            Method::Passkey => None,
            Method::Email => Some("Code"),
            Method::Password => Some("Password"),
        }
    }

    /// The link button that switches to it.
    pub fn switch(self) -> &'static str {
        match self {
            Method::Passkey => "Use a passkey",
            Method::Email => "Email me a code",
            Method::Password => "Use my password",
        }
    }
}

/// The methods the desktop can prove itself, in the server's order (no
/// passkey: it runs no ceremony).
pub fn provable(methods: &[Method]) -> Vec<Method> {
    methods.iter().copied().filter(|method| *method != Method::Passkey).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sheet {
    Closed,
    Open,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Idle,
    Waiting,
    Resume,
    Dropped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub sheet: Sheet,
    pub method: Option<Method>,
    pub methods: Vec<Method>,
    pub error: Option<String>,
    pub action: Action,
    pub retried: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { sheet: Sheet::Closed, method: None, methods: vec![], error: None, action: Action::Idle, retried: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "on", rename_all = "lowercase")]
pub enum Event {
    Refused { code: String, methods: Vec<Method> },
    Choose { method: Method },
    Submit,
    Proved,
    /// `message` = the server's own.
    Rejected {
        code: String,
        #[serde(default)]
        message: Option<String>,
    },
    Cancel,
    Done,
}

/// The sentence for a refused proof (`CANCELLED` = none). The two limits
/// (fixture `serverMessage`) read the server's message, which names the
/// minutes to wait.
pub fn error_copy(code: &str, message: Option<&str>) -> Option<String> {
    if matches!(code, TOO_MANY_TRIES | TOO_MANY_CODES) {
        if let Some(message) = message.filter(|message| !message.trim().is_empty()) {
            return Some(message.to_string());
        }
    }
    let text = match code {
        CANCELLED => return None,
        "INVALID_OTP" => "That code is not right. Check the email and try again.",
        "OTP_EXPIRED" => "That code expired. Request a new one.",
        "TOO_MANY_ATTEMPTS" => "Too many attempts. Request a new code.",
        "INVALID_PASSWORD" => "That password is not right.",
        "PASSKEY_FAILED" => "Couldn't confirm it with that passkey.",
        _ => "Couldn't confirm it's you. Try again.",
    };
    Some(text.to_string())
}

pub fn reduce(state: &State, event: &Event) -> State {
    let mut next = state.clone();
    match event {
        Event::Refused { code, methods } => {
            next.sheet = Sheet::Closed;
            next.action = Action::Failed;
            if code != NOT_FRESH {
                next.error = None;
            } else if state.retried || methods.is_empty() {
                next.error = Some(NOT_FRESH_COPY.to_string());
                if !state.retried {
                    next.methods = vec![];
                }
            } else {
                next.sheet = Sheet::Open;
                next.method = Some(methods[0]);
                next.methods = methods.clone();
                next.error = None;
                next.action = Action::Waiting;
            }
        }
        Event::Choose { method } => {
            if state.sheet == Sheet::Open && state.methods.contains(method) {
                next.method = Some(*method);
                next.error = None;
            }
        }
        Event::Submit => {
            if state.sheet == Sheet::Open {
                next.sheet = Sheet::Busy;
                next.error = None;
            }
        }
        Event::Proved => {
            if state.sheet == Sheet::Busy {
                next.sheet = Sheet::Closed;
                next.error = None;
                next.action = Action::Resume;
                next.retried = true;
            }
        }
        Event::Rejected { code, message } => {
            if state.sheet == Sheet::Busy {
                next.sheet = Sheet::Open;
                next.error = error_copy(code, message.as_deref());
            }
        }
        Event::Cancel => {
            if state.sheet != Sheet::Closed {
                next.sheet = Sheet::Closed;
                next.error = None;
                next.action = Action::Dropped;
            }
        }
        Event::Done => {
            next.action = Action::Idle;
            next.retried = false;
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/step-up.json");

    #[derive(Deserialize)]
    struct Flow {
        name: String,
        events: Vec<Event>,
        expect: State,
    }

    #[derive(Deserialize)]
    struct Fixture {
        initial: State,
        errors: BTreeMap<String, String>,
        copy: serde_json::Value,
        #[serde(rename = "serverMessage")]
        server_message: Vec<String>,
        #[serde(rename = "changeEmail")]
        change_email: serde_json::Value,
        #[serde(rename = "signIn")]
        sign_in: serde_json::Value,
        flows: Vec<Flow>,
    }

    fn fixture() -> Fixture {
        serde_json::from_str(FIXTURE).expect("the step-up fixture parses")
    }

    #[test]
    fn initial_state_and_copy_match_the_fixture() {
        let fixture = fixture();
        assert_eq!(fixture.initial, State::default());
        assert_eq!(fixture.copy["notFresh"], NOT_FRESH_COPY);
        for (code, text) in &fixture.errors {
            let code = if code == "default" { "SOMETHING_ELSE" } else { code.as_str() };
            assert_eq!(error_copy(code, Some("The server's words")).as_deref(), Some(text.as_str()), "{code}");
        }
        assert_eq!(error_copy(CANCELLED, None), None);
    }

    #[test]
    fn the_sheets_words_are_the_fixtures() {
        let copy = fixture().copy;
        assert_eq!(copy["title"], TITLE);
        assert_eq!(copy["confirm"], CONFIRM);
        assert_eq!(copy["resend"], RESEND);
        for (key, method) in [("passkey", Method::Passkey), ("email", Method::Email), ("password", Method::Password)] {
            assert_eq!(copy["description"][key], method.description("{email}"), "{key}");
            assert_eq!(copy["field"][key].as_str(), method.field(), "{key}");
            assert_eq!(copy["switch"][key], method.switch(), "{key}");
        }
        assert_eq!(Method::Email.description("dana@example.com"), "Enter the code we sent to dana@example.com.");
    }

    #[test]
    fn the_change_email_and_sign_in_words_are_the_fixtures() {
        let fixture = fixture();
        assert_eq!(fixture.change_email["sent"], CHANGE_EMAIL_SENT);
        assert_eq!(fixture.change_email["ends"], CHANGE_EMAIL_ENDS);
        assert_eq!(fixture.sign_in["sent"], SIGN_IN_SENT);
        assert_eq!(fixture.sign_in["tooManyCodes"], TOO_MANY_CODES);
        assert_eq!(fixture.sign_in["accountNotLinked"], ACCOUNT_NOT_LINKED);
    }

    #[test]
    fn the_limits_read_the_servers_message() {
        let fixture = fixture();
        assert_eq!(fixture.server_message, [TOO_MANY_TRIES, TOO_MANY_CODES]);
        for code in &fixture.server_message {
            assert_eq!(error_copy(code, Some("Wait 9 minutes.")).as_deref(), Some("Wait 9 minutes."));
            for none in [None, Some(" ")] {
                assert_eq!(error_copy(code, none).as_deref(), Some(fixture.errors["default"].as_str()));
            }
        }
    }

    #[test]
    fn a_passkey_is_left_out() {
        assert_eq!(provable(&[Method::Passkey, Method::Email, Method::Password]), [Method::Email, Method::Password]);
        assert!(provable(&[Method::Passkey]).is_empty());
    }

    #[test]
    fn flows() {
        for flow in fixture().flows {
            let end = flow.events.iter().fold(State::default(), |state, event| reduce(&state, event));
            assert_eq!(end, flow.expect, "{}", flow.name);
        }
    }
}

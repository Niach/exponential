//! #EXP-2804: one run on the person's own screen.
//!
//! Danny's rule (#EDE-327): Computer use is asked ONCE PER APP, for its
//! lifetime; nothing is asked per run, turn, login or start. A run's
//! preference ([`crate::host::Hosts`]) decides where its turns start: in
//! its agent space, or on the person's screen (a picked display); the run
//! moves with `use_screen`. On Exponential Desktop each turn on the
//! person's screen registers with the compositor (`confirm_screen_run`,
//! answered at once, never a prompt): the compositor checks that this app
//! holds the Computer use permission, that the screen is not locked, that
//! the Work screen is not "Agent space only" and that the person did not
//! take the screen back from the run (Esc, the tray's Stop), and it logs
//! the use. Its per-run grants are what drive the screen, so the take-back
//! stays the compositor's. What stays exposed: once Exponential is allowed,
//! every session of it can see and control the screen without a further
//! question; the banner, the tray row with Stop and Esc are the person's
//! signals and ways back.
//!
//! Elsewhere (X11, macOS, Windows) no desktop registers runs and no space
//! exists: a run there works on the person's screen as before
//! ([`Confirm::needed`] is false; the OS asks for its permission once).

/// The compositor's answer to a run's registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Allowed,
    /// This app does not hold the Computer use permission (never asked, or
    /// denied).
    NotAllowed,
    /// The person withdrew this app's Computer use permission in Settings.
    Revoked,
    /// The person's session is locked.
    Locked,
    /// The Work screen is "Agent space only".
    SpaceOnly,
    /// The person took the screen back from the session's tree (Esc,
    /// Stop): until they allow it again.
    TakenBack,
    /// No registration could be made (an older eDE, no connection): why.
    Unavailable(String),
    /// Not registered: this turn's access ended (Esc, Stop).
    Closed,
    /// Not registered: the desktop ended the run's registration itself
    /// (the screen locked, Agent space only): ended, never retried in the
    /// turn.
    Withdrawn,
}

/// Who registers a run with the desktop ([`Desktop`]; a stand-in in tests).
pub(crate) trait Confirm: Send + Sync {
    /// Whether a run registers before it reaches the person's screen here
    /// (Exponential Desktop).
    fn needed(&self) -> bool;
    /// Register `session`'s run `run` (a fresh, unguessable id per turn) on
    /// the person's screen; answered at once, never a prompt.
    fn register(&self, session: &str, run: &str) -> Answer;
    /// The registration ends (the turn's or the run's end, Esc, Stop, the
    /// switch going off): the desktop ends its grants too.
    fn end(&self, session: &str, run: &str);
}

/// This machine's desktop.
pub(crate) struct Desktop;

impl Confirm for Desktop {
    fn needed(&self) -> bool {
        crate::backend::confirms_screen_runs()
    }

    fn register(&self, session: &str, run: &str) -> Answer {
        crate::backend::confirm_screen_run(session, run, root_of(session).as_deref())
    }

    fn end(&self, session: &str, run: &str) {
        crate::backend::end_screen_run(session, run);
    }
}

/// Each session's root session (its chat or agent conversation), as the
/// launcher knows it from the session's row: the desktop pins it at the
/// session's first registration, and the person's Stop covers that tree.
static ROOTS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

/// [`crate::set_run_root`].
pub(crate) fn set_root(session: &str, root: &str) {
    ROOTS.lock().unwrap_or_else(|p| p.into_inner()).insert(session.to_string(), root.to_string());
}

/// The session's root; `None` = never told (the desktop refuses it).
pub(crate) fn root_of(session: &str) -> Option<String> {
    ROOTS.lock().unwrap_or_else(|p| p.into_inner()).get(session).cloned()
}

/// A fresh, unguessable id for one turn on the person's screen.
pub(crate) fn run_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// What a person-screen call or `use_screen` answers for `answer` (not
/// [`Answer::Allowed`]). Never "try another way": the person decides.
pub(crate) fn refusal(answer: &Answer) -> String {
    match answer {
        Answer::Allowed => String::new(),
        Answer::NotAllowed => NOT_ALLOWED.to_string(),
        Answer::Revoked => REVOKED.to_string(),
        Answer::Locked => "The person's screen is locked. Nothing was done; tell them.".to_string(),
        Answer::SpaceOnly => SPACE_ONLY.to_string(),
        Answer::TakenBack | Answer::Closed => TAKEN_BACK.to_string(),
        Answer::Unavailable(why) => format!("The person's screen could not be used: {why}. Nothing was done."),
        Answer::Withdrawn => WITHDRAWN.to_string(),
    }
}

/// The app was never allowed Computer use, or the person withdrew it.
pub(crate) const NOT_ALLOWED: &str = "Exponential is not allowed to use the person's screen on this computer (Settings, Computer use). Nothing was done; keep to your agent space, or tell them what you need.";

/// The person withdrew it in Settings.
pub(crate) const REVOKED: &str = "The person withdrew Exponential's permission to use their screen (Settings, Computer use). Nothing was done; keep to your agent space, or tell them what you need.";

/// The desktop ended the run's registration (the screen locked, Agent space only).
pub(crate) const WITHDRAWN: &str = "The person's screen is closed to this run for the rest of this turn: their desktop ended its use (the screen locked, or the Work screen became Agent space only). Nothing was done; tell them what you need.";
/// After the person's Esc or the tray's Stop: their desktop keeps the
/// screen closed to the whole session tree until they allow it again.
pub(crate) const TAKEN_BACK: &str = "The person took their screen back from this session (Esc or Stop): it stays closed to it until they allow it again in the computer-use tray. Nothing was done; tell them what you need.";

/// "Agent space only": the person's one standing no.
pub(crate) const SPACE_ONLY: &str = "This device's Work screen is set to Agent space only: no run works on the person's screen here. Nothing was done; keep working in your agent space; only the person can change that setting.";

/// What a space run reads once allowed.
pub(crate) const ON_PERSON: &str = "You now work on the person's own screen, for this turn only. Every coordinate is in your next screenshot's pixels, so take one first. Their keyboard and pointer are held only while you act; Esc gives them back and ends your access to their screen. Call use_screen with screen \"space\" to go back to your agent space; launch_app works only there.";

/// What a space run reads back in its space.
pub(crate) const IN_SPACE: &str = "You work in your agent space again. Take a screenshot before you act.";

/// The `use_screen` tool of a space run on Exponential Desktop.
pub(crate) fn tool() -> serde_json::Value {
    serde_json::json!({
        "name": "use_screen",
        "description": "Choose where your next calls work: \"space\" = your agent space (a desktop of your own, in the background; the person keeps theirs), \"person\" = the person's own screen (in the foreground: they see it and Esc takes it back). Each turn starts where this device's Work screen prefers. Use the person's screen only when the task is about what they see or needs their signed-in apps; else the space.",
        "inputSchema": { "type": "object", "properties": {
            "screen": { "type": "string", "enum": ["person", "space"], "description": "\"person\" = the person's own screen, \"space\" = your agent space" } },
            "required": ["screen"] }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A desktop that answers registrations from a script and records what
    /// it was told.
    #[derive(Default)]
    pub(crate) struct FakeConfirm {
        pub needed: bool,
        pub answers: Mutex<Vec<Answer>>,
        pub registered: Mutex<Vec<(String, String)>>,
        pub ended: Mutex<Vec<(String, String)>>,
    }

    impl FakeConfirm {
        pub(crate) fn answering(answers: Vec<Answer>) -> Self {
            FakeConfirm { needed: true, answers: Mutex::new(answers), ..Default::default() }
        }
    }

    impl Confirm for FakeConfirm {
        fn needed(&self) -> bool {
            self.needed
        }

        fn register(&self, session: &str, run: &str) -> Answer {
            self.registered.lock().unwrap().push((session.to_string(), run.to_string()));
            let mut answers = self.answers.lock().unwrap();
            if answers.is_empty() { Answer::Allowed } else { answers.remove(0) }
        }

        fn end(&self, session: &str, run: &str) {
            self.ended.lock().unwrap().push((session.to_string(), run.to_string()));
        }
    }

    #[test]
    fn every_refusal_says_nothing_was_done() {
        for answer in [Answer::NotAllowed, Answer::Revoked, Answer::Locked, Answer::SpaceOnly, Answer::TakenBack, Answer::Unavailable("update eDE".into()), Answer::Closed, Answer::Withdrawn] {
            assert!(refusal(&answer).contains("Nothing was done"), "{answer:?}");
        }
        let (a, b) = (run_id(), run_id());
        assert!(a != b && a.len() == 32, "{a}");
    }

    /// #EXP-2804: the tool says both ways and that the turn starts where
    /// the preference says; nothing in it promises a question.
    #[test]
    fn use_screen_tells_both_ways_and_asks_nothing() {
        let tool = tool();
        let text = tool["description"].as_str().unwrap();
        assert!(text.contains("\"space\"") && text.contains("\"person\"") && text.contains("Work screen prefers"));
        assert!(!text.contains("asked"), "{text}");
    }
}

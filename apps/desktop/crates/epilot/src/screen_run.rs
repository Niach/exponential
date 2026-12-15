//! #EXP-2804: the person's yes for ONE run on their own screen.
//!
//! A run works in its agent space by default. When the task is about the
//! person's own screen, a space run calls `use_screen` (`screen: "person"`)
//! and a run placed on the person's screen (a picked display) makes its
//! first call there: on Exponential Desktop either asks the person first,
//! on a sealed prompt the compositor raises and answers itself
//! (`confirm_screen_run`, #EXP-2805 route B): nothing local can press or
//! fake it, and how the run was started implies nothing. The yes holds for
//! that run only: its end, the person's Esc on their screen and the tray's
//! Stop drop it ([`crate::host::Hosts`]). A no holds for the run too: it is
//! not asked again.
//!
//! "Agent space only" refuses before anything is asked; a missing or broken
//! space never moves a run to the person's screen.
//!
//! Elsewhere (X11, macOS, Windows) no desktop can raise such a prompt and
//! no space exists: a run there works on the person's screen as before
//! ([`Confirm::needed`] is false).

/// The person's answer, as the compositor says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Allowed,
    /// The person said no: the run is not asked again.
    Declined,
    /// Another sealed prompt is open, or one was just answered.
    Busy,
    /// The person's session is locked.
    Locked,
    /// Nobody answered in time.
    Timeout,
    /// The run ended, or its turn was stopped, while the prompt waited.
    Cancelled,
    /// No prompt could be raised (an older eDE, no connection): why.
    Unavailable(String),
}

/// Who asks the person ([`Desktop`]; a stand-in in tests).
pub(crate) trait Confirm: Send + Sync {
    /// Whether a run needs the person's yes before it reaches their screen
    /// here (Exponential Desktop).
    fn needed(&self) -> bool;
    /// Ask the person whether `session` (`summary` = what the banner calls
    /// it) may see and control their screen; blocks until they answer or
    /// `cancelled` says so.
    fn ask(&self, session: &str, summary: &str, cancelled: &dyn Fn() -> bool) -> Answer;
    /// The run's yes ends (its end, Esc, Stop): the desktop drops it too.
    fn end(&self, session: &str);
}

/// This machine's desktop.
pub(crate) struct Desktop;

impl Confirm for Desktop {
    fn needed(&self) -> bool {
        crate::backend::confirms_screen_runs()
    }

    fn ask(&self, session: &str, summary: &str, cancelled: &dyn Fn() -> bool) -> Answer {
        crate::backend::confirm_screen_run(session, summary, cancelled)
    }

    fn end(&self, session: &str) {
        crate::backend::end_screen_run(session);
    }
}

/// What a person-screen call or `use_screen` answers for `answer` (not
/// [`Answer::Allowed`]). Never "try another way": the person decides.
pub(crate) fn refusal(answer: &Answer) -> String {
    match answer {
        Answer::Allowed => String::new(),
        Answer::Declined => DECLINED.to_string(),
        Answer::Busy => "The person's screen could not be asked for now (another Exponential Desktop prompt is open). Nothing was done; try again in a moment.".to_string(),
        Answer::Locked => "The person's screen is locked, so they could not be asked. Nothing was done; tell them.".to_string(),
        Answer::Timeout => "The person did not answer the prompt for their screen. Nothing was done; tell them in the chat to look for it, then try again.".to_string(),
        Answer::Cancelled => crate::host::CANCELLED.to_string(),
        Answer::Unavailable(why) => format!("The person could not be asked for their screen: {why}. Nothing was done."),
    }
}

/// A no, now or earlier in this run.
pub(crate) const DECLINED: &str = "The person did not allow this run on their screen. Nothing was done, and they will not be asked again in this run: keep to your agent space, or tell them what you need.";

/// "Agent space only": refused before anything is asked.
pub(crate) const SPACE_ONLY: &str = "This device's Work screen is set to Agent space only: no run works on the person's screen here, and nothing was asked. Keep working in your agent space; only the person can change that setting.";

/// What a space run reads once allowed.
pub(crate) const ON_PERSON: &str = "You now work on the person's own screen, for this run only. Every coordinate is in your next screenshot's pixels, so take one first. Their keyboard and pointer are held only while you act; Esc gives them back and ends your access to their screen. Call use_screen with screen \"space\" to go back to your agent space; launch_app works only there.";

/// What a space run reads back in its space.
pub(crate) const IN_SPACE: &str = "You work in your agent space again. Take a screenshot before you act.";

/// The `use_screen` tool of a space run on Exponential Desktop.
pub(crate) fn tool() -> serde_json::Value {
    serde_json::json!({
        "name": "use_screen",
        "description": "Choose where your next calls work. You start in your agent space. Only when the task is about the person's own screen (they ask you to look at or act on what they see), switch to \"person\": they are asked on their screen and decide; a no holds for this run. \"space\" goes back.",
        "inputSchema": { "type": "object", "properties": {
            "screen": { "type": "string", "enum": ["person", "space"], "description": "\"person\" = the person's own screen, \"space\" = your agent space" } },
            "required": ["screen"] }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A desktop that answers from a script and records what it was told.
    #[derive(Default)]
    pub(crate) struct FakeConfirm {
        pub needed: bool,
        pub answers: Mutex<Vec<Answer>>,
        pub asked: Mutex<Vec<(String, String)>>,
        pub ended: Mutex<Vec<String>>,
        /// Ask waits until `cancelled` says so (a prompt nobody answers).
        pub hang: bool,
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

        fn ask(&self, session: &str, summary: &str, cancelled: &dyn Fn() -> bool) -> Answer {
            self.asked.lock().unwrap().push((session.to_string(), summary.to_string()));
            if self.hang {
                while !cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                return Answer::Cancelled;
            }
            let mut answers = self.answers.lock().unwrap();
            if answers.is_empty() { Answer::Declined } else { answers.remove(0) }
        }

        fn end(&self, session: &str) {
            self.ended.lock().unwrap().push(session.to_string());
        }
    }

    #[test]
    fn every_refusal_says_nothing_was_done() {
        for answer in [Answer::Declined, Answer::Busy, Answer::Locked, Answer::Timeout, Answer::Unavailable("update eDE".into())] {
            assert!(refusal(&answer).contains("Nothing was done"), "{answer:?}");
        }
        assert!(SPACE_ONLY.contains("nothing was asked"));
    }
}

//! Forwarded issues at pick-up (`fixtures/session-brief.json` FORWARDED
//! ISSUES). A message that forwards issues names only their number
//! (`forwarded_issue_count`); their section is asked for when the message is
//! picked up (`sessions.forwardedIssues`), as the issues are then.
//!
//! Each pass runs its messages through [`ForwardedIssues::settle`]: a message
//! whose section is here carries it (`issue_brief`, worded after the body by
//! [`crate::pickup::plan`]), one whose section is not here yet is marked
//! (`awaits_issues`), and the plan holds it and what came after it in its
//! session. [`ask`] fetches off the host's thread and asks for the next pass
//! ([`crate::direct_inbox::run_pass`]).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use domain::contract::{SESSION_STATUS_IDLE, SESSION_STATUS_RUNNING};
use runner_core::work::{ForwardedIssues as Section, WorkError, WorkItem, WorkMessage, WorkSink};

use crate::pickup::{is_pending_input, LiveRegistry};

/// How long a fetched section is good for a message that is not handed on
/// yet; past it the issues are asked for again.
const FRESH_FOR: Duration = Duration::from_secs(5 * 60);

/// The wait after the n-th failed fetch in a row (the last one repeats).
const RETRY: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

/// `fixtures/session-brief.json` `headings.issues` / `unavailableIssues`.
const ISSUES_HEADING: &str = "Issues";
const UNAVAILABLE_ONE: &str =
    "A forwarded issue is no longer available: it was deleted or this chat can no longer reach it.";
const UNAVAILABLE_MANY: &str =
    "{count} forwarded issues are no longer available: they were deleted or this chat can no longer reach them.";

/// The section of `count` forwarded issues none of which can be read.
pub fn unavailable_section(count: i64) -> String {
    let line = if count == 1 {
        UNAVAILABLE_ONE.to_string()
    } else {
        UNAVAILABLE_MANY.replace("{count}", &count.to_string())
    };
    format!("## {ISSUES_HEADING}\n\n{line}")
}

/// One message whose section is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub message_id: String,
    pub count: i64,
    /// The copy the row carries itself, for a server without the call.
    pub copy: Option<String>,
}

/// One session's fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub session_id: String,
    pub messages: Vec<Asked>,
}

/// One pass's messages with what is known, and what is still to ask.
#[derive(Debug)]
pub struct Settled<'a> {
    pub messages: Cow<'a, [WorkMessage]>,
    pub asks: Vec<Ask>,
}

#[derive(Default)]
struct State {
    /// `messages.id` → its section and when it was read.
    sections: HashMap<String, (String, Instant)>,
    /// Sessions with a fetch (or the wait after a failed one) under way.
    asking: HashSet<String>,
    /// Failed fetches in a row, by session.
    failed: HashMap<String, usize>,
}

/// The sections this process holds ([`LiveRegistry::forwarded`]).
#[derive(Default)]
pub struct ForwardedIssues(Mutex<State>);

impl ForwardedIssues {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts the known sections into the pending messages of this device's
    /// running and idle sessions (a queued one's first prompt is composed by
    /// the server) and marks those that wait. `handed` = the session's
    /// engine has the message already: it keeps the section it went with.
    pub fn settle<'a>(
        &self,
        device_id: &str,
        sessions: &[WorkItem],
        messages: &'a [WorkMessage],
        handed: impl Fn(&str, &str) -> bool,
        now: Instant,
    ) -> Settled<'a> {
        let forwards = |m: &WorkMessage| m.forwarded_issue_count.is_some_and(|n| n > 0) && is_pending_input(m);
        let mut state = self.state();
        if !messages.iter().any(forwards) {
            state.sections.clear();
            state.failed.clear();
            return Settled { messages: Cow::Borrowed(messages), asks: Vec::new() };
        }
        let ours: HashSet<&str> = sessions
            .iter()
            .filter(|row| {
                row.on_device(device_id)
                    && (row.status_is(SESSION_STATUS_RUNNING) || row.status_is(SESSION_STATUS_IDLE))
            })
            .map(|row| row.id.as_str())
            .collect();
        let mut out = messages.to_vec();
        let mut pending = HashSet::new();
        let mut asks: Vec<Ask> = Vec::new();
        for message in out.iter_mut().filter(|m| forwards(m) && ours.contains(m.session_id.as_str())) {
            pending.insert(message.id.clone());
            let gone = handed(&message.session_id, &message.id);
            match state.sections.get(&message.id) {
                Some((section, at)) if gone || now.saturating_duration_since(*at) < FRESH_FOR => {
                    message.issue_brief = Some(section.clone());
                }
                _ if gone => {}
                _ => {
                    message.awaits_issues = true;
                    let asked = Asked {
                        message_id: message.id.clone(),
                        count: message.forwarded_issue_count.unwrap_or_default(),
                        copy: message.issue_brief.clone().filter(|copy| !copy.trim().is_empty()),
                    };
                    match asks.iter_mut().find(|ask| ask.session_id == message.session_id) {
                        Some(ask) => ask.messages.push(asked),
                        None => asks.push(Ask { session_id: message.session_id.clone(), messages: vec![asked] }),
                    }
                }
            }
        }
        state.sections.retain(|id, _| pending.contains(id));
        state.failed.retain(|id, _| asks.iter().any(|ask| ask.session_id == *id));
        Settled { messages: Cow::Owned(out), asks }
    }

    /// Whether a fetch for `session_id` may start (none is under way).
    fn begin(&self, session_id: &str) -> bool {
        self.state().asking.insert(session_id.to_string())
    }

    fn end(&self, session_id: &str) {
        self.state().asking.remove(session_id);
    }

    /// Keeps what a fetch brought; `Some(wait)` = part of it is still
    /// missing, and the next try comes after `wait`.
    fn keep(&self, session_id: &str, answer: Answer, now: Instant) -> Option<Duration> {
        let mut state = self.state();
        for (id, section) in answer.sections {
            state.sections.insert(id, (section, now));
        }
        if !answer.missing {
            state.failed.remove(session_id);
            return None;
        }
        let failed = state.failed.entry(session_id.to_string()).or_default();
        let wait = RETRY[(*failed).min(RETRY.len() - 1)];
        *failed += 1;
        Some(wait)
    }
}

/// What one fetch settled.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answer {
    sections: Vec<(String, String)>,
    /// Messages of the ask are left without a section.
    missing: bool,
}

/// An older server: it has no such call (every other 404 is a session this
/// member cannot reach).
fn no_such_call(err: &WorkError) -> bool {
    matches!(err, WorkError::Http { status: 404, message } if message.contains("No procedure found"))
}

/// The server's answer to `ask`, by message.
///
/// - A message it answered for: that section.
/// - One missing from a successful answer never waits for ever: the row's
///   own copy, else [`unavailable_section`].
/// - A server without the call: the row's own copy; without one it waits.
/// - Any other error: everything waits.
fn read_answer(ask: &Ask, answer: Result<Vec<Section>, WorkError>) -> Answer {
    let session = &ask.session_id;
    match answer {
        Ok(found) => {
            let mut found: HashMap<String, String> = found
                .into_iter()
                .filter(|section| !section.issue_brief.trim().is_empty())
                .map(|section| (section.message_id, section.issue_brief))
                .collect();
            let sections = ask
                .messages
                .iter()
                .map(|asked| {
                    let section = found.remove(&asked.message_id).unwrap_or_else(|| {
                        log::warn!(
                            "pickup: session {session} input {}: the server names no forwarded issues ({} expected)",
                            asked.message_id,
                            asked.count
                        );
                        asked.copy.clone().unwrap_or_else(|| unavailable_section(asked.count))
                    });
                    (asked.message_id.clone(), section)
                })
                .collect();
            Answer { sections, missing: false }
        }
        Err(err) if no_such_call(&err) => {
            let sections: Vec<(String, String)> = ask
                .messages
                .iter()
                .filter_map(|asked| Some((asked.message_id.clone(), asked.copy.clone()?)))
                .collect();
            let missing = sections.len() < ask.messages.len();
            if missing {
                log::warn!("pickup: session {session} waits for its forwarded issues: this server cannot name them yet");
            }
            Answer { sections, missing }
        }
        Err(err) => {
            log::warn!("pickup: session {session} waits for its forwarded issues, not handed on: {err}");
            Answer { sections: Vec::new(), missing: true }
        }
    }
}

/// Ends a session's fetch on every way out.
struct Asking {
    live: Arc<LiveRegistry>,
    session_id: String,
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.live.forwarded.end(&self.session_id);
    }
}

/// Fetches each of `asks` on a thread of its own (one per session at a
/// time) and asks the host for a pass once it is settled. A failed fetch
/// keeps its session's slot through the wait, so the pass after it is the
/// next try.
pub fn ask(live: &Arc<LiveRegistry>, sink: &Arc<dyn WorkSink>, device_id: &str, asks: Vec<Ask>) {
    for ask in asks {
        if !live.forwarded.begin(&ask.session_id) {
            continue;
        }
        let asking = Asking { live: Arc::clone(live), session_id: ask.session_id.clone() };
        let (sink, device_id) = (Arc::clone(sink), device_id.to_string());
        let spawned = std::thread::Builder::new().name("exp-pickup-issues".to_string()).spawn(move || {
            let ids: Vec<String> = ask.messages.iter().map(|asked| asked.message_id.clone()).collect();
            let answer = read_answer(&ask, sink.forwarded_issues(&ask.session_id, &device_id, &ids));
            let some = !answer.sections.is_empty();
            if let Some(wait) = asking.live.forwarded.keep(&ask.session_id, answer, Instant::now()) {
                if some {
                    crate::direct_inbox::run_pass();
                }
                std::thread::sleep(wait);
            }
            drop(asking);
            crate::direct_inbox::run_pass();
        });
        if let Err(err) = spawned {
            log::warn!("pickup: forwarded-issues thread failed to spawn: {err}");
        }
    }
}

#[cfg(test)]
mod tests;

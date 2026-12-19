//! #EXP-2818: what the screen (`epilot`, computer use's host) hears of this
//! device's microphone: an utterance the server stored for a session is
//! that session's voice conversation (and only the turn that very message
//! opens is a spoken one), and the end of listening ends every one of them. On
//! Exponential Desktop the screen-memory reader's spoken turns then ask the
//! person once for the conversation instead of every turn.
//!
//! The conversations are the process's (one microphone); a test hears what
//! was told on its own thread instead ([`told`]).

#[cfg(test)]
thread_local! {
    static TOLD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What this thread's test told the screen since the last call, in order
/// (`said <session> <message>`, `over`, `call <session>`, `call over <session>`).
#[cfg(test)]
pub(crate) fn told() -> Vec<String> {
    TOLD.with(|told| std::mem::take(&mut *told.borrow_mut()))
}

/// This microphone's utterance was stored for `session_id` as the
/// `messages` row `message_id`.
pub(crate) fn said(session_id: &str, message_id: &str) {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(format!("said {session_id} {message_id}")));
    #[cfg(not(test))]
    epilot::voice_said(session_id, message_id);
}

/// Listening ended or changed here (voice off or moved, another agent or
/// language, sign-out, Mute, the speech worker gone, a call takes the
/// microphone): every voice conversation is over.
pub(crate) fn over() {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push("over".to_string()));
    #[cfg(not(test))]
    epilot::voice_over();
}

/// A call whose microphone is THIS device's own (never one streamed in, a
/// turn call or a dialled one) runs in `session_id`, its own session: only
/// then does that session read screen memory.
pub(crate) fn call_began(session_id: &str) {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(format!("call {session_id}")));
    #[cfg(not(test))]
    epilot::voice_call_began(session_id);
}

/// That call is over: its session reads no more and its yes for the
/// person's screen ends at once.
pub(crate) fn call_ended(session_id: &str) {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(format!("call over {session_id}")));
    #[cfg(not(test))]
    epilot::voice_call_ended(session_id);
}

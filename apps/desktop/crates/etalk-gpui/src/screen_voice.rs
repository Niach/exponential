//! #EXP-2818: what the screen (`epilot`, computer use's host) hears of this
//! device's microphone: the `messages` row an utterance was stored as marks
//! the one turn that row opens as a SPOKEN one, and the end of listening
//! closes the person's screen to every spoken turn still running. A spoken turn of the member's private conversation
//! with their Assistant uses the person's screen under "Voice may read the
//! screen" (it sees, it does not act) instead of Computer use.
//!
//! The marks are the process's (one microphone); a test hears what
//! was told on its own thread instead ([`told`]).

#[cfg(test)]
thread_local! {
    static TOLD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What this thread's test told the screen since the last call, in order
/// (`sending <session>`, `unsent <session>`, `said <session> <message>`,
/// `over`, `muted <bool>`, `call <session>`, `call over <session>`).
#[cfg(test)]
pub(crate) fn told() -> Vec<String> {
    TOLD.with(|told| std::mem::take(&mut *told.borrow_mut()))
}

/// This microphone's utterance is about to be sent to `session_id` (`None`
/// = the server makes the conversation): said at SEND time, since only the
/// voice pipeline knows that the prompt is a spoken one, and a run's first
/// message and a steer reach the screen's host without their row.
pub(crate) fn sending(session_id: Option<&str>) {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(format!("sending {}", session_id.unwrap_or("-"))));
    #[cfg(not(test))]
    epilot::voice_sending(session_id);
}

/// That send failed: nothing waits for a turn.
pub(crate) fn unsent(session_id: Option<&str>) {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(format!("unsent {}", session_id.unwrap_or("-"))));
    #[cfg(not(test))]
    epilot::voice_unsent(session_id);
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
/// microphone): a spoken turn still running gets the person's screen no
/// more.
pub(crate) fn over() {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push("over".to_string()));
    #[cfg(not(test))]
    epilot::voice_over();
}

/// The tray's Mute changed. Muted, the desktop is told that this app
/// listens no more, which closes every spoken turn that would use THIS
/// desktop's screen, in whichever process it runs; unmuted, that it listens
/// again (for turns that start later). `Err` = the desktop could not be
/// told or refused: the caller shows it, Mute never fails silently.
pub(crate) fn muted(muted: bool) -> Result<(), String> {
    #[cfg(test)]
    {
        TOLD.with(|told| told.borrow_mut().push(format!("muted {muted}")));
        Ok(())
    }
    #[cfg(not(test))]
    epilot::voice_muted(muted)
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

/// That call is over: its session reads no more, and a spoken turn of it
/// still running gets the person's screen no more.
pub(crate) fn call_ended(session_id: &str) {
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(format!("call over {session_id}")));
    #[cfg(not(test))]
    epilot::voice_call_ended(session_id);
}

//! #EDE-322 (PR C): Ctrl+Alt+Delete. The compositor keeps the chord from
//! every client; the person's own, from a real keyboard, while this
//! prompt has the keyboard arms it there. This process asks on its own
//! channel (`sealed_armed`) while a prompt shows: until the answer is yes
//! no answer counts (`secret::armed_for`), a password prompt takes no
//! text, and the pinned line (`arm`) says to press it; then it says this is
//! Exponential Desktop's own prompt, in the success tone.

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Once,
    },
    time::Duration,
};

use ede_protocol::prompt::arm_chord;
use serde_json::{json, Value};

use super::control;

/// How often the channel is asked while a prompt shows.
pub const ASK_EVERY: Duration = Duration::from_millis(50);

static ARMED: AtomicBool = AtomicBool::new(false);
static WATCHING: AtomicBool = AtomicBool::new(false);
/// One per prompt shown: an answer about an earlier one is dropped.
static PROMPT: AtomicU64 = AtomicU64::new(0);
static ASKER: Once = Once::new();

/// Did the person's Ctrl+Alt+Delete arm the prompt that shows?
pub fn armed() -> bool {
    (WATCHING.load(Ordering::SeqCst) && ARMED.load(Ordering::SeqCst)) || armed_in_test()
}

#[cfg(test)]
thread_local! {
    /// A unit test's stand-in for the person's chord (its thread only).
    static TEST_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn armed_in_test() -> bool {
    TEST_ARMED.with(|a| a.get())
}

#[cfg(not(test))]
fn armed_in_test() -> bool {
    false
}

/// A unit test's prompt was armed by the person's Ctrl+Alt+Delete.
#[cfg(test)]
pub fn arm_in_test(armed: bool) {
    TEST_ARMED.with(|a| a.set(armed));
}

/// A prompt shows: not armed until the compositor says so.
pub fn watch() {
    PROMPT.fetch_add(1, Ordering::SeqCst);
    ARMED.store(false, Ordering::SeqCst);
    WATCHING.store(true, Ordering::SeqCst);
    ASKER.call_once(|| {
        let _ = std::thread::Builder::new().name("sealed-armed".into()).spawn(ask);
    });
}

/// No prompt shows.
pub fn stop() {
    PROMPT.fetch_add(1, Ordering::SeqCst);
    WATCHING.store(false, Ordering::SeqCst);
    ARMED.store(false, Ordering::SeqCst);
}

fn ask() {
    let mut said_error = false;
    loop {
        if WATCHING.load(Ordering::SeqCst) {
            let prompt = PROMPT.load(Ordering::SeqCst);
            match control::with(|c| c.sealed_armed(), || Err(ede_protocol::Error::Protocol("no channel".into()))) {
                Ok(armed) => {
                    if PROMPT.load(Ordering::SeqCst) == prompt {
                        ARMED.store(armed, Ordering::SeqCst);
                    }
                }
                Err(e) => {
                    if !std::mem::replace(&mut said_error, true) {
                        tracing::warn!(error = %e, "sealed_armed: the prompt stays unarmed");
                    }
                }
            }
        }
        std::thread::sleep(ASK_EVERY);
    }
}

/// The pinned lines' data (`/arm`): what the chord does now, and the
/// remote window's own Send Ctrl+Alt+Delete.
pub fn line(armed: bool) -> Value {
    let text = if armed { arm_chord::ARMED } else { arm_chord::INSTRUCTION };
    json!({"text": text, "armed": armed, "remote": arm_chord::IN_A_VM})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_what_to_press_then_that_it_is_ours() {
        assert_eq!(line(false)["text"], "Press Ctrl+Alt+Delete to continue");
        assert_eq!(line(true)["remote"], line(false)["remote"]);
        assert_eq!(line(false)["armed"], false);
        assert_eq!(line(true)["text"], arm_chord::ARMED);
        assert_eq!(line(true)["armed"], true);
    }

    #[test]
    fn nothing_is_armed_without_a_prompt() {
        assert!(!armed());
    }
}

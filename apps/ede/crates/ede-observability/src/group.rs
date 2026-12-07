//! #PERF-24: one GlitchTip issue per kind of libinput line. libinput writes
//! its numbers into the text ("event8 - <mouse>: client bug: event
//! processing lagging behind by 236ms", "scheduled expiry is in the past
//! (-32ms)"), and an event without a fingerprint is grouped by its message:
//! one new issue per stall. Its lines go by their text with every number
//! (device node, milliseconds) left out, and the flood guard counts them
//! the same way.

use std::borrow::Cow;

use sentry::protocol::Event;

/// The `tracing` target of libinput's lines (`ede-compositor`'s
/// `libinput_log`), which the error layer makes the event's logger.
const LIBINPUT: &str = "libinput";

/// `text` with each run of digits (and its minus sign) as `N`.
fn without_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let negative = c == '-' && chars.peek().is_some_and(char::is_ascii_digit);
        if c.is_ascii_digit() || negative {
            while chars.peek().is_some_and(char::is_ascii_digit) {
                chars.next();
            }
            out.push('N');
        } else {
            out.push(c);
        }
    }
    out
}

/// Gives a libinput line its fingerprint (its text without numbers).
pub fn fingerprint(e: &mut Event<'_>) {
    if e.logger.as_deref() != Some(LIBINPUT) {
        return;
    }
    let Some(text) = e.message.clone().or_else(|| e.logentry.as_ref().map(|l| l.message.clone())) else { return };
    e.fingerprint = Cow::Owned(vec![Cow::Borrowed(LIBINPUT), Cow::Owned(without_numbers(&text))]);
}

/// The fingerprint `e` was given, if it is not Sentry's default.
pub fn custom(e: &Event<'_>) -> Option<String> {
    let parts = e.fingerprint.as_ref();
    (!parts.is_empty() && parts != [Cow::Borrowed("{{ default }}")]).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn libinput(message: &str) -> Event<'static> {
        Event { logger: Some(LIBINPUT.into()), message: Some(message.into()), ..Default::default() }
    }

    #[test]
    fn two_stalls_of_different_lengths_are_one_issue() {
        let mut a = libinput("event8  - <mouse>: client bug: event processing lagging behind by 236ms, your system is too slow");
        let mut b = libinput("event5  - <mouse>: client bug: event processing lagging behind by 31ms, your system is too slow");
        fingerprint(&mut a);
        fingerprint(&mut b);
        assert_eq!(a.fingerprint, b.fingerprint);
        assert_eq!(custom(&a).unwrap(), "libinput eventN  - <mouse>: client bug: event processing lagging behind by Nms, your system is too slow");
    }

    #[test]
    fn a_negative_number_is_a_number_too() {
        let mut e = libinput("client bug: timer event8 debounce: scheduled expiry is in the past (-32ms), your system is too slow");
        fingerprint(&mut e);
        assert_eq!(custom(&e).unwrap(), "libinput client bug: timer eventN debounce: scheduled expiry is in the past (Nms), your system is too slow");
    }

    #[test]
    fn other_lines_keep_the_default_grouping() {
        let mut e = Event { logger: Some("ede_compositor::udev".into()), message: Some("render failed 3 times".into()), ..Default::default() };
        fingerprint(&mut e);
        assert_eq!(custom(&e), None);
    }
}

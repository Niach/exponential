//! #EDE-69: what says "computer use in progress" in a host without a banner
//! of its own (the `exponential` daemon, `exponential code`): a system
//! notification with the banner's words (`fixtures/computer-use-banner.json`)
//! for as long as the hold lasts. The IDE's observer
//! ([`crate::set_presence_observer`]) takes its place.

use std::sync::{mpsc, Arc};

use serde_json::Value;

use crate::host::Presence;

const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/computer-use-banner.json");

/// The notification's title and text for the run `label`.
fn words(label: &str) -> (String, String) {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("computer-use-banner.json parses");
    let copy = |key: &str| fixture["copy"][key].as_str().expect("the banner's copy").to_string();
    let way_out = format!("{} {}", copy("key"), copy("abort"));
    let body = if label.is_empty() { way_out } else { format!("{label} · {way_out}") };
    (copy("title"), body)
}

/// The observer: it never waits for the desktop (the hold's thread calls it).
pub(crate) fn presence() -> Presence {
    let (tx, rx) = mpsc::channel::<Option<String>>();
    let started = std::thread::Builder::new().name("computer-use-notice".into()).spawn(move || {
        let mut shown = None;
        while let Ok(label) = rx.recv() {
            match label {
                Some(label) => {
                    let (title, body) = words(&label);
                    shown = os::show(&title, &body, shown.take());
                }
                None => os::close(shown.take()),
            }
        }
    });
    if let Err(err) = started {
        log::warn!("[computer] no notice of computer use: {err}");
    }
    Arc::new(move |label| drop(tx.send(label)))
}

#[cfg(target_os = "linux")]
mod os {
    use std::collections::HashMap;

    use zbus::zvariant::Value;

    const NAME: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    pub(super) type Shown = (zbus::blocking::Connection, u32);

    fn notify(shown: Option<Shown>, title: &str, body: &str) -> zbus::Result<Shown> {
        let (bus, replaces) = match shown {
            Some(shown) => shown,
            None => (zbus::blocking::Connection::session()?, 0),
        };
        // Critical and without a timeout: it stays until it is closed.
        let hints: HashMap<&str, Value<'_>> = HashMap::from([("urgency", Value::U8(2)), ("transient", Value::Bool(true))]);
        let actions: [&str; 0] = [];
        let id: u32 = bus
            .call_method(Some(NAME), PATH, Some(NAME), "Notify", &("Exponential", replaces, "", title, body, &actions[..], hints, 0i32))?
            .body()
            .deserialize()?;
        Ok((bus, id))
    }

    pub(super) fn show(title: &str, body: &str, shown: Option<Shown>) -> Option<Shown> {
        notify(shown, title, body).inspect_err(|err| log::warn!("[computer] no notice of computer use: {err}")).ok()
    }

    pub(super) fn close(shown: Option<Shown>) {
        let Some((bus, id)) = shown else { return };
        if let Err(err) = bus.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &(id,)) {
            log::warn!("[computer] the notice of computer use stays: {err}");
        }
    }
}

#[cfg(target_os = "macos")]
mod os {
    pub(super) type Shown = ();

    /// Through `osascript` (the daemon is no app bundle); the words are its
    /// arguments, never script. macOS takes it down by itself.
    pub(super) fn show(title: &str, body: &str, _shown: Option<Shown>) -> Option<Shown> {
        let script = "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";
        match std::process::Command::new("/usr/bin/osascript").args(["-e", script, title, body]).status() {
            Ok(status) if status.success() => {}
            Ok(status) => log::warn!("[computer] no notice of computer use: osascript {status}"),
            Err(err) => log::warn!("[computer] no notice of computer use: {err}"),
        }
        None
    }

    pub(super) fn close(_shown: Option<Shown>) {}
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod os {
    pub(super) type Shown = ();

    pub(super) fn show(title: &str, body: &str, _shown: Option<Shown>) -> Option<Shown> {
        log::warn!("[computer] {title}: {body}");
        None
    }

    pub(super) fn close(_shown: Option<Shown>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_says_the_banners_words() {
        assert_eq!(words("EXP-1"), ("Computer use in progress".into(), "EXP-1 · Esc to abort".into()));
        assert_eq!(words("").1, "Esc to abort");
    }
}

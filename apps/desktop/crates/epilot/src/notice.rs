//! #EDE-69: what says "computer use in progress" in a host without a banner
//! of its own (the `exponential` daemon, `exponential code`): a system
//! notification with the banner's words (`fixtures/computer-use-banner.json`)
//! for as long as the banner lasts (every call on the person's screen,
//! #EXP-2842). The IDE's observer ([`crate::set_presence_observer`]) takes
//! its place. A notification the server took confirms the banner
//! ([`crate::Banner::visible`]); without one no call reaches the screen.
//! #FEED-429: on Windows it is a window of our own (`notice/windows.rs`).

use std::sync::{mpsc, Arc};

use serde_json::Value;

use crate::core::{Banner, Presence};

#[cfg(target_os = "windows")]
mod windows;

const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/computer-use-banner.json");

fn copy(key: &str) -> String {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("computer-use-banner.json parses");
    fixture["copy"][key].as_str().expect("the banner's copy").to_string()
}

/// The notification's title and text for the run `label`; the way out
/// only while the person's input is held (Esc is caught only then).
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn words(label: &str, holds: bool) -> (String, String) {
    let way_out = holds.then(|| format!("{} {}", copy("key"), copy("abort")));
    let body = match (label.is_empty(), way_out) {
        (true, Some(way_out)) => way_out,
        (false, Some(way_out)) => format!("{label} · {way_out}"),
        (_, None) => label.to_string(),
    };
    (copy("title"), body)
}

/// #EXP-2842: what a screen call answers when the banner did not show.
pub(crate) fn refusal() -> String {
    copy("refusal")
}

/// #FEED-429: why this host cannot show its banner, for the device check;
/// `None` = it can, or only the banner itself will tell (the notifications
/// of Linux and macOS).
pub(crate) fn blocked() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::blocked().map(|reason| format!("{} {reason}.", copy("unavailable")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// The observer: it never waits for the desktop (the hold's thread calls it).
pub(crate) fn presence() -> Presence {
    let (tx, rx) = mpsc::channel::<Option<Banner>>();
    let started = std::thread::Builder::new().name("computer-use-notice".into()).spawn(move || run(&rx));
    if let Err(err) = started {
        log::warn!("[computer] no notice of computer use: {err}");
    }
    Arc::new(move |label| drop(tx.send(label)))
}

#[cfg(target_os = "windows")]
use windows::run;

#[cfg(not(target_os = "windows"))]
fn run(rx: &mpsc::Receiver<Option<Banner>>) {
    let mut shown = None;
    // The words on screen now: a banner told again with the same ones
    // is confirmed without a second notification.
    let mut on_screen: Option<(String, String)> = None;
    while let Ok(banner) = rx.recv() {
        match banner {
            Some(banner) => {
                let words = words(&banner.label, banner.holds);
                if on_screen.as_ref() != Some(&words) {
                    let (ok, now) = os::show(&words.0, &words.1, shown.take());
                    shown = now;
                    on_screen = ok.then_some(words);
                }
                banner.visible(on_screen.is_some());
            }
            None => {
                on_screen = None;
                os::close(shown.take());
            }
        }
    }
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

    /// Whether the server took it, and the handle to replace or close it.
    pub(super) fn show(title: &str, body: &str, shown: Option<Shown>) -> (bool, Option<Shown>) {
        match notify(shown, title, body) {
            Ok(shown) => (true, Some(shown)),
            Err(err) => {
                log::warn!("[computer] no notice of computer use: {err}");
                (false, None)
            }
        }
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
    pub(super) fn show(title: &str, body: &str, _shown: Option<Shown>) -> (bool, Option<Shown>) {
        let script = "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";
        let ok = match std::process::Command::new("/usr/bin/osascript").args(["-e", script, title, body]).status() {
            Ok(status) if status.success() => true,
            Ok(status) => {
                log::warn!("[computer] no notice of computer use: osascript {status}");
                false
            }
            Err(err) => {
                log::warn!("[computer] no notice of computer use: {err}");
                false
            }
        };
        (ok, None)
    }

    pub(super) fn close(_shown: Option<Shown>) {}
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod os {
    pub(super) type Shown = ();

    /// #EXP-2842: no notification here, so no banner: the run does not get
    /// the screen.
    pub(super) fn show(title: &str, body: &str, _shown: Option<Shown>) -> (bool, Option<Shown>) {
        log::warn!("[computer] no banner can be shown here ({title}: {body})");
        (false, None)
    }

    pub(super) fn close(_shown: Option<Shown>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_says_the_banners_words() {
        assert_eq!(words("EXP-1", true), ("Computer use in progress".into(), "EXP-1 · Esc to abort".into()));
        assert_eq!(words("", true).1, "Esc to abort");
        // #EXP-2842: no hold, no Esc.
        assert_eq!(words("EXP-1", false).1, "EXP-1");
        assert!(refusal().contains("banner"));
    }
}

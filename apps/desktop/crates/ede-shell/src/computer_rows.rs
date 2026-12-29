//! #EXP-2939: the device popup's rows: what runs on this computer (CI, the
//! voice agent, the ARC). The holder says them ready to draw
//! ([`api::bus::Request::Computer`], the tray's own words); the shell adds
//! the Settings page each row opens. It asks only while the popup is open
//! and keeps the last rows for the next time.

use std::sync::mpsc;
use std::time::Duration;

use api::bus::Client;
use serde_json::{json, Value};

const RETRY: Duration = Duration::from_secs(2);

/// The ARC's row opens its window, [`AGENT`] while there is none.
pub const ARC: &str = "arc";
/// The Settings page where an ARC is connected.
pub const AGENT: &str = "coding-clis";

/// The Settings page behind a row.
fn page(id: &str) -> &'static str {
    match id {
        "ci" => "ci-runner",
        "voice" => "voice",
        _ => ARC,
    }
}

/// `/computer`.
pub fn feed(rows: &Value) -> Value {
    let rows: Vec<Value> = rows
        .as_array()
        .into_iter()
        .flatten()
        .cloned()
        .map(|mut row| {
            row["page"] = page(row["id"].as_str().unwrap_or_default()).into();
            row
        })
        .collect();
    json!({ "rows": rows })
}

/// The feed with the row `id` switched to `on`: at once on a press, and back
/// when it failed.
pub fn switched(feed: &Value, id: &str, on: bool) -> Value {
    let mut feed = feed.clone();
    for row in feed["rows"].as_array_mut().into_iter().flatten().filter(|row| row["id"] == id) {
        row["on"] = on.into();
    }
    feed
}

/// `watch` says whether the popup is open; every change goes to `tx`, no
/// rows while no holder answers.
pub fn follow(watch: mpsc::Receiver<bool>, tx: mpsc::Sender<Value>) {
    let spawned = std::thread::Builder::new().name("ede-shell-computer".into()).spawn(move || {
        let path = api::bus::socket_path(&api::default_data_dir());
        while let Ok(mut open) = watch.recv() {
            while open {
                let mut after = None;
                if let Ok(mut client) = Client::connect(&path, api::bus::COMPUTER_TIMEOUT) {
                    while let Ok(Some((generation, rows))) = client.computer(after) {
                        if after != Some(generation) && tx.send(feed(&rows)).is_err() {
                            return;
                        }
                        after = Some(generation);
                        open = watch.try_iter().last().unwrap_or(open);
                        if !open {
                            break;
                        }
                    }
                }
                if !open {
                    break;
                }
                if tx.send(feed(&Value::Null)).is_err() {
                    return;
                }
                open = match watch.recv_timeout(RETRY) {
                    Ok(now) => now,
                    Err(mpsc::RecvTimeoutError::Timeout) => true,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                };
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("computer rows: {e}");
    }
}

/// Turns the row's switch, off the main loop; `done` hears how it went.
pub fn switch(id: String, on: bool, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    std::thread::spawn(move || {
        let path = api::bus::socket_path(&api::default_data_dir());
        done(api::bus::computer_switch(&path, &id, on).unwrap_or_else(|_| Err("The Exponential app is not running".into())));
    });
}

/// Opens the ARC's window, off the main loop; `done` hears why there is none.
pub fn open_arc(token: Option<String>, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    std::thread::spawn(move || {
        let path = api::bus::socket_path(&api::default_data_dir());
        done(api::bus::arc_open(&path, token).unwrap_or_else(|err| Err(err.to_string())));
    });
}

/// What a failed switch's toast calls the row.
pub fn thing(id: &str) -> &'static str {
    match id {
        "ci" => "the CI runner",
        _ => "the voice agent",
    }
}

/// `EDE_SHELL_DEMO_COMPUTER=new|finishing|arc` (the goldens): the tray's own
/// samples; otherwise everything is on.
pub fn demo() -> Value {
    let state = std::env::var("EDE_SHELL_DEMO_COMPUTER").unwrap_or_default();
    let samples: Value = serde_json::from_str(include_str!("../../cli/src/commands/tray/ui/samples.json")).unwrap_or_default();
    let sample = match state.as_str() {
        "new" => "home-new-dark",
        "finishing" => "home-finishing-dark",
        _ => "home-dark",
    };
    let mut rows = samples[sample]["data"]["rows"].clone();
    if let (true, Some(rows)) = (demo_arc_only(), rows.as_array_mut()) {
        rows.retain(|row| row["id"] == "arc");
    }
    feed(&rows)
}

/// The demo's computer without an account.
pub fn demo_arc_only() -> bool {
    std::env::var("EDE_SHELL_DEMO_COMPUTER").is_ok_and(|state| state == "arc")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_leads_to_its_settings_page() {
        let feed = demo();
        let pages: Vec<&str> = feed["rows"].as_array().unwrap().iter().map(|row| row["page"].as_str().unwrap()).collect();
        assert_eq!(pages, ["ci-runner", "voice", ARC]);
        // Each a page a link opens, never the grid.
        for page in ["ci-runner", "voice", AGENT] {
            let event = uicore_model::settings::SettingsEvent::Link { target: page.into() };
            let to = uicore_model::settings::settings_navigate(&Default::default(), &event, &[]).state;
            assert!(!to.module.is_empty() && (to.tab.is_empty() || to.tab == page), "{page}: {to:?}");
        }
    }

    #[test]
    fn a_switch_moves_one_row_and_back() {
        let before = demo();
        let off = switched(&before, "ci", false);
        assert_eq!((&off["rows"][0]["on"], &off["rows"][1]["on"]), (&json!(false), &json!(true)));
        assert_eq!(switched(&off, "ci", true), before);
        assert_eq!(feed(&Value::Null), json!({"rows": []}));
    }
}

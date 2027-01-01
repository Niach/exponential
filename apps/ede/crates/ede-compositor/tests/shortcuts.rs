//! #AOS-15 headless: the person's own shortcuts from the config file, and a
//! new one recorded for Settings.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use ede_protocol::{events, Client, RecordingState, Request, ShortcutRecording, ShortcutSpec};
use smithay::backend::input::{ButtonState, KeyState};

const BLUE: u32 = 0xff00_00ff;
const KEY_ESC: u32 = 1;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTALT: u32 = 56;
const KEY_LEFTMETA: u32 = 125;
const KEY_Q: u32 = 16;
const KEY_A: u32 = 30;
const KEY_SEMICOLON: u32 = 39;
const KEY_F4: u32 = 62;
const KEY_N: u32 = 49;
const BTN_LEFT: u32 = 0x110;

fn harness(config: &str) -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::parse(config).unwrap(), &[(800, 600)])
}

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

fn key(h: &Harness, code: u32, pressed: bool) {
    h.with(move |ede| ede.keyboard_key((code + 8).into(), if pressed { KeyState::Pressed } else { KeyState::Released }, 0));
}

fn chord(h: &Harness, mods: &[u32], code: u32) {
    for m in mods {
        key(h, *m, true);
    }
    key(h, code, true);
    key(h, code, false);
    for m in mods.iter().rev() {
        key(h, *m, false);
    }
}

fn window(h: &Harness, title: &str) -> (Session, common::Toplevel) {
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel(title);
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    app.state.keys.clear();
    (app, t)
}

/// The shell's subscription, and a second connection of its for the calls.
fn shell(h: &Harness) -> (Client, Client) {
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let (mut heard, asks) = (h.ipc(), h.ipc());
    h.with(|ede| ede.shell_stand_in = None);
    heard.subscribe().unwrap();
    heard.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    (heard, asks)
}

fn said(shell: &mut Client) -> Vec<(RecordingState, String)> {
    let mut out = Vec::new();
    while let Ok(e) = shell.next_event() {
        assert_ne!(e.kind, events::HOTKEY, "nothing runs while a shortcut is recorded: {:?}", e.data);
        if e.kind == events::SHORTCUT_RECORDING {
            let r: ShortcutRecording = serde_json::from_value(e.data).unwrap();
            out.push((r.state, r.keys));
        }
    }
    out
}

fn hotkeys(shell: &mut Client) -> Vec<String> {
    let mut names = Vec::new();
    while let Ok(e) = shell.next_event() {
        if e.kind == events::HOTKEY {
            names.push(e.data["name"].as_str().unwrap().to_string());
        }
    }
    names
}

#[test]
fn changed_keys_run_the_command_and_the_stock_ones_reach_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let h = harness(&format!(
        "[shortcuts]\n\"notifications.open\" = [\"LOGO+q\"]\n[[custom_shortcuts]]\nname = \"Mark\"\ncommand = \"touch '{}'\"\nkeys = [\"CTRL+ALT+n\"]\n",
        marker.display()
    ));
    let (mut heard, mut asks) = shell(&h);
    let (mut app, _t) = window(&h, "notes");
    chord(&h, &[KEY_LEFTMETA], KEY_Q);
    assert_eq!(hotkeys(&mut heard), ["notifications.open"], "and no menu on Super's release");
    chord(&h, &[KEY_LEFTMETA], KEY_N);
    assert!(hotkeys(&mut heard).is_empty());
    app.roundtrip();
    assert!(app.state.keys.contains(&KEY_N), "the freed key is the app's: {:?}", app.state.keys);
    assert!(!app.state.keys.contains(&KEY_Q));

    chord(&h, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_N);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "the person's command ran");
        std::thread::sleep(Duration::from_millis(20));
    }

    // An app's global shortcut gets the freed key, never a taken one.
    let spec = |id: &str, trigger: &str| ShortcutSpec { id: id.into(), trigger: trigger.into() };
    let bound = asks.call(Request::BindShortcuts { owner: "/app".into(), shortcuts: vec![spec("a", "LOGO+n"), spec("b", "LOGO+q"), spec("c", "ALT+Tab")] }).unwrap();
    let got: Vec<bool> = bound.as_array().unwrap().iter().map(|b| !b["trigger"].is_null()).collect();
    assert_eq!(got, [true, false, false]);
}

#[test]
fn a_reload_brings_new_keys_and_a_wrong_one_is_refused() {
    let h = harness("");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compositor.toml");
    let p = path.clone();
    h.with(move |ede| ede.config_path = Some(p));
    let (mut heard, mut asks) = shell(&h);
    let _app = window(&h, "notes");
    std::fs::write(&path, "[shortcuts]\n\"notifications.open\" = [\"LOGO+q\"]\n").unwrap();
    asks.call(Request::ReloadConfig).unwrap();
    chord(&h, &[KEY_LEFTMETA], KEY_Q);
    assert_eq!(hotkeys(&mut heard), ["notifications.open"]);
    std::fs::write(&path, "[shortcuts]\n\"notifications.open\" = [\"q\"]\n").unwrap();
    assert!(asks.call(Request::ReloadConfig).is_err());
    chord(&h, &[KEY_LEFTMETA], KEY_Q);
    assert_eq!(hotkeys(&mut heard), ["notifications.open"], "the running keys stay");
}

/// The keys go to Settings alone: nothing runs, no app sees them.
#[test]
fn a_recording_takes_the_keys_until_it_has_some() {
    let h = harness("[keyboard]\nlayout = \"de\"\n");
    let (mut heard, mut asks) = shell(&h);
    let (mut app, _t) = window(&h, "Settings");
    asks.record_shortcut(true).unwrap();
    key(&h, KEY_A, true);
    key(&h, KEY_A, false);
    assert_eq!(said(&mut heard), [(RecordingState::Refused, String::new())]);
    key(&h, KEY_LEFTALT, true);
    key(&h, KEY_F4, true);
    key(&h, KEY_F4, false);
    key(&h, KEY_LEFTALT, false);
    assert_eq!(said(&mut heard), [(RecordingState::Held, "ALT".into()), (RecordingState::Recorded, "ALT+F4".into())], "Alt+F4 closed nothing");
    app.roundtrip();
    assert!(!app.state.keys.contains(&KEY_A) && !app.state.keys.contains(&KEY_F4), "{:?}", app.state.keys);
    key(&h, KEY_A, true);
    key(&h, KEY_A, false);
    wait_for(&mut app, |c| c.state.keys.contains(&KEY_A));

    // The German ö, and Super alone opening no menu.
    asks.record_shortcut(true).unwrap();
    chord(&h, &[], KEY_LEFTMETA);
    chord(&h, &[KEY_LEFTCTRL], KEY_SEMICOLON);
    let last = said(&mut heard).pop();
    assert_eq!(last, Some((RecordingState::Recorded, "CTRL+odiaeresis".into())));
}

#[test]
fn a_recording_ends_with_escape_a_click_another_window_or_the_shell() {
    let h = harness("");
    let (mut heard, mut asks) = shell(&h);
    let _settings = window(&h, "Settings");
    let cancelled = [(RecordingState::Cancelled, String::new())];
    asks.record_shortcut(true).unwrap();
    chord(&h, &[], KEY_ESC);
    assert_eq!(said(&mut heard), cancelled);
    asks.record_shortcut(true).unwrap();
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 0));
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 0));
    assert_eq!(said(&mut heard), cancelled);
    asks.record_shortcut(true).unwrap();
    asks.record_shortcut(false).unwrap();
    assert!(said(&mut heard).is_empty(), "the shell ended it itself");
    let (mut other, _t) = window(&h, "notes");
    asks.record_shortcut(true).unwrap();
    let second = other.toplevel("another of its windows");
    other.draw(&second, 300, 200, BLUE);
    wait_for(&mut other, |c| c.state.keyboard_focus.as_ref() == Some(&second.surface));
    key(&h, KEY_A, true);
    key(&h, KEY_A, false);
    assert_eq!(said(&mut heard), cancelled);
    wait_for(&mut other, |c| c.state.keys.contains(&KEY_A));

    // No other program of the person's records keys.
    assert!(h.ipc().record_shortcut(true).is_err());
}

//! #EXP-2939: the app's side of the computer's one tray (`exponential
//! __tray`, its window `arc-tray`). The voice agent lives in this process, so
//! the app publishes what the tray shows of it on the session bus
//! ([`api::bus::Request::Tray`]) and runs what the person presses there
//! ([`api::bus::Request::TrayAct`]).
//!
//! The app draws that tray itself (`app::tray`, which says so in
//! [`set_icon`]), unless another one runs already (ARC's): that one reads the
//! bus just the same.
//!
//! [`APP_FILE`] tells the tray where the app is and whether the voice agent
//! listens on this computer, for when the app is closed: the tray starts it
//! with [`BACKGROUND_ARG`], without a window.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use api::bus::{FeedBoard, Reply, Request};
use etalk::voice::{TrayIcon, TrayItem, TrayItemId};
use etalk_gpui::voice_tray;
use gpui::App;
use serde_json::{json, Value};

/// Started by a tray or with the computer: no window comes up.
pub const BACKGROUND_ARG: &str = runner::app_start::HIDDEN_ARG;
/// Left by an app without a window that restarts onto an update.
const HIDDEN_FILE: &str = "start-hidden";
/// `{"exe": …, "voice": bool}` in the data directory.
pub const APP_FILE: &str = "app.json";

/// How long the foreground may take to run a press.
const ACT_TIMEOUT: Duration = Duration::from_millis(1200);
/// The tray asks again right after each answer: silent this long, it is gone.
const GONE: Duration = Duration::from_secs(3);
/// How long an app started without a window waits for a voice agent.
const HIDDEN_WAIT: Duration = Duration::from_secs(120);

enum Event {
    Reading,
    Act { action: String, item: Option<String>, reply: flume::Sender<Result<(), String>> },
}

static EVENTS: OnceLock<flume::Sender<Event>> = OnceLock::new();
/// The requests of a tray held right now, and when the last one ended.
static READING: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// A tray shows the voice agent.
static READ: AtomicBool = AtomicBool::new(false);
/// The app's own icon: `None` = it has none, else whether a panel shows it.
static ICON: Mutex<Option<bool>> = Mutex::new(None);

fn board() -> Arc<FeedBoard> {
    static BOARD: OnceLock<Arc<FeedBoard>> = OnceLock::new();
    BOARD.get_or_init(Default::default).clone()
}

/// Whether this launch opens no window.
pub fn started_hidden() -> bool {
    static HIDDEN: OnceLock<bool> = OnceLock::new();
    *HIDDEN.get_or_init(|| {
        let file = api::default_data_dir().join(HIDDEN_FILE);
        let age = std::fs::metadata(&file).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
        // Not one of a restart that never came.
        let restarted = std::fs::remove_file(&file).is_ok() && age.is_some_and(|age| age < HIDDEN_WAIT);
        restarted || std::env::args().any(|arg| arg == BACKGROUND_ARG)
    })
}

/// The app restarts: without a window if it has none now.
pub(crate) fn restarting(cx: &App) {
    let windows = cx.try_global::<sync::Store>().is_some_and(|store| store.state().read(cx).windows_open > 0);
    if !windows {
        if let Err(err) = std::fs::write(api::default_data_dir().join(HIDDEN_FILE), "") {
            log::warn!("[tray] the app comes back with a window: {err}");
        }
    }
}

/// The app's own icon is there and a panel shows it, or none does (GNOME
/// without its extension).
pub fn set_icon(hosted: bool, cx: &mut App) {
    *icon() = Some(hosted);
    voice_tray::set_shown(Some(hosted), cx);
}

fn icon() -> std::sync::MutexGuard<'static, Option<bool>> {
    ICON.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A tray with the app in it is on the screen: its own, else another one
/// that reads it.
pub fn shown() -> bool {
    let own = *icon();
    own.unwrap_or_else(|| READ.load(Ordering::SeqCst))
}

/// This computer has a voice agent; `then` hears it once.
pub fn on_voice(then: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    let Some(tray) = voice_tray::entity(cx) else { return };
    let mut then = Some(then);
    cx.observe(&tray, move |_, cx| {
        if voice_tray::status(cx).is_some() {
            if let Some(then) = then.take() {
                then(cx);
            }
        }
    })
    .detach();
}

/// The bus's answer to a tray's request, on the bus's thread; `None` = not
/// one of the tray's.
pub(crate) fn answer(request: &Request) -> Option<Reply> {
    // eDE's shell has its own voice icon.
    let events = EVENTS.get().filter(|_| !crate::ede_component::is_component());
    Some(match (request, events) {
        (Request::Tray { .. } | Request::TrayAct { .. }, None) => Reply::Unsupported,
        (Request::Tray { after }, Some(events)) => {
            READING.fetch_add(1, Ordering::SeqCst);
            if !READ.swap(true, Ordering::SeqCst) {
                let _ = events.send(Event::Reading);
            }
            let (generation, tray) = board().wait(*after, api::bus::TRAY_WAIT);
            *LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Instant::now());
            READING.fetch_sub(1, Ordering::SeqCst);
            Reply::Tray { generation, tray }
        }
        (Request::TrayAct { action, .. }, _) if !api::bus::TRAY_ACTIONS.contains(&action.as_str()) => Reply::Refused { message: format!("no action {action}") },
        (Request::TrayAct { action, item }, Some(events)) => {
            let (reply, answer) = flume::bounded(1);
            let _ = events.send(Event::Act { action: action.clone(), item: item.clone(), reply });
            match answer.recv_timeout(ACT_TIMEOUT) {
                Ok(Ok(())) => Reply::Done,
                Ok(Err(message)) => Reply::Refused { message },
                Err(_) => Reply::Refused { message: "the app did not answer".into() },
            }
        }
        _ => return None,
    })
}

/// Once, after eTalk. On Linux the session bus serves it
/// (`crate::session_bus`); elsewhere this is all the bus there is.
pub fn install(cx: &mut App) {
    // #EXP-2939: arcOS' device popup shows its rows ([`crate::ede_computer`]);
    // the rest is for a tray.
    if crate::ede_component::is_component() {
        set_board(cx);
        if let Some(tray) = voice_tray::entity(cx) {
            cx.observe(&tray, |_, cx| set_board(cx)).detach();
        }
        return;
    }
    let (tx, rx) = flume::unbounded::<Event>();
    if EVENTS.set(tx).is_err() {
        return;
    }
    let data_dir = api::default_data_dir();
    #[cfg(not(target_os = "linux"))]
    {
        let served = api::bus::serve(&api::bus::socket_path(&data_dir), |_, request| match request {
            Request::Hello => Reply::Hello { version: api::bus::VERSION, pid: std::process::id(), role: api::bus::Role::Standalone },
            request => answer(&request).unwrap_or(Reply::Unsupported),
        });
        if let Err(err) = served {
            log::warn!("[tray] this computer's tray can't reach the app: {err}");
        }
    }
    let mut told = None;
    publish(&data_dir, &mut told, cx);
    if let Some(tray) = voice_tray::entity(cx) {
        cx.observe(&tray, move |_, cx| publish(&data_dir, &mut told, cx)).detach();
    }
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv_async().await {
            match event {
                Event::Reading => {
                    log::info!("[tray] this computer's tray shows the voice agent");
                    cx.update(|cx| voice_tray::set_shown(Some(shown()), cx));
                    cx.spawn(async move |cx| {
                        while !gone() {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                        }
                        READ.store(false, Ordering::SeqCst);
                        log::info!("[tray] this computer's tray is gone");
                        cx.update(|cx| voice_tray::set_shown(Some(shown()), cx));
                    })
                    .detach();
                }
                Event::Act { action, item, reply } => {
                    let _ = reply.send(cx.update(|cx| act(&action, item.as_deref(), cx)));
                }
            }
        }
    })
    .detach();
}

fn gone() -> bool {
    let last = *LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    READING.load(Ordering::SeqCst) == 0 && last.is_some_and(|last| last.elapsed() > GONE)
}

/// An app started without a window leaves again when there is nothing to stay
/// for.
pub fn leave_if_idle(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(HIDDEN_WAIT).await;
        cx.update(|cx| {
            if cx.windows().is_empty() && voice_tray::menu(cx).is_none() && !crate::window_hooks::stays_without_window(cx) {
                crate::quit_reason::quit("started without a window, and nothing to stay for", cx);
            }
        });
    })
    .detach();
}

fn publish(data_dir: &Path, told: &mut Option<bool>, cx: &mut App) {
    let status = voice_tray::status(cx);
    // The voice agent moved away, and it was all the app stayed for.
    let moved = *told == Some(true) && status.is_none() && etalk_gpui::speak_replies::settings_known(cx);
    if moved && !cfg!(target_os = "macos") && cx.windows().is_empty() && crate::background::switch() != Some(true) && crate::window_hooks::nothing_keeps_running(cx) {
        cx.defer(|cx| crate::background::leave("the voice agent is no longer here", cx));
    }
    // Before the settings are here nobody knows: what the last run knew.
    let known = status.is_some() || etalk_gpui::speak_replies::settings_known(cx);
    if known || told.is_none() {
        let voice = if known { status.is_some() } else { told_before(data_dir) };
        if *told != Some(voice) {
            *told = Some(voice);
            write_app_file(data_dir, voice);
        }
    }
    set_board(cx);
}

fn set_board(cx: &App) {
    let voice = voice_tray::status(cx).map(|status| voice_shown(&status, voice_tray::icon(cx), &voice_tray::menu(cx).unwrap_or_default()));
    board().set(json!({"voice": voice}));
}

/// The voice agent as the tray shows it (`Null` = not set up here), once it
/// is newer than `after` or `wait` ran out.
pub(crate) fn voice(after: Option<u64>, wait: Duration) -> (u64, Value) {
    let (generation, mut tray) = board().wait(after, wait);
    (generation, tray["voice"].take())
}

/// The voice agent as the tray shows it: its line, its switch, and the rows
/// of its own page (the footer and the switch cover the others).
fn voice_shown(status: &voice_tray::Status, icon: Option<TrayIcon>, menu: &[TrayItem]) -> Value {
    let row = |item: &TrayItem| {
        let (id, label, checked, enabled) = match item {
            TrayItem::Separator => return None,
            TrayItem::Action { id, label, enabled } => (id, label, None, enabled),
            TrayItem::Check { id, label, checked, enabled } => (id, label, Some(*checked), enabled),
        };
        if matches!(id, TrayItemId::Open | TrayItemId::Mute | TrayItemId::Quit) {
            return None;
        }
        Some(json!({"id": id, "label": label, "checked": checked, "enabled": enabled}))
    };
    let dot = match icon {
        Some(TrayIcon::Listening) => "listening",
        Some(TrayIcon::Recording) => "recording",
        _ => "",
    };
    json!({"on": status.on, "line": status.line, "dot": dot, "rows": menu.iter().filter_map(row).collect::<Vec<_>>()})
}

pub(crate) fn act(action: &str, item: Option<&str>, cx: &mut App) -> Result<(), String> {
    match (action, item) {
        ("voice", Some(on @ ("on" | "off"))) if voice_tray::status(cx).is_some() => voice_tray::set_muted(on == "off", cx),
        ("voice", _) => return Err("no voice agent here".into()),
        ("menu", Some(item)) => {
            let menu = voice_tray::menu(cx).unwrap_or_default();
            let id = etalk::voice::tray_item_of_value(item).filter(|id| shows(&menu, *id)).ok_or_else(|| format!("no row {item}"))?;
            voice_tray::click(id, cx);
        }
        ("open", page) => {
            cx.activate(true);
            match page {
                None => voice_tray::open_ide(cx),
                Some("voice") => crate::os_notifications::open_settings(crate::settings::SettingsSection::Voice, cx),
                Some("device") => crate::os_notifications::open_settings(crate::settings::SettingsSection::ThisDevice, cx),
                Some(page) => return Err(format!("no page {page}")),
            }
        }
        _ => return Err(format!("no {action}")),
    }
    Ok(())
}

/// The menu offers `id` now.
fn shows(menu: &[TrayItem], id: TrayItemId) -> bool {
    menu.iter().any(|item| matches!(item, TrayItem::Action { id: row, enabled: true, .. } | TrayItem::Check { id: row, enabled: true, .. } if *row == id))
}

fn told_before(data_dir: &Path) -> bool {
    let told = std::fs::read(data_dir.join(APP_FILE)).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    told.is_some_and(|told| told["voice"] == true)
}

fn write_app_file(data_dir: &Path, voice: bool) {
    let Some(exe) = launcher() else { return };
    let (file, part) = (data_dir.join(APP_FILE), data_dir.join(format!("{APP_FILE}.part")));
    let written = std::fs::write(&part, json!({"exe": exe, "voice": voice}).to_string()).and_then(|()| std::fs::rename(&part, &file));
    if let Err(err) = written {
        log::warn!("[tray] {}: {err}", file.display());
    }
}

/// What starts the app again: the bundle on macOS, the AppImage, else the
/// program.
fn launcher() -> Option<PathBuf> {
    if let Some(image) = std::env::var_os("APPIMAGE").filter(|_| cfg!(target_os = "linux")) {
        return Some(image.into());
    }
    let exe = std::env::current_exe().ok()?;
    let bundle = exe.ancestors().find(|dir| dir.extension().is_some_and(|ext| ext == "app")).map(Path::to_path_buf);
    Some(bundle.filter(|_| cfg!(target_os = "macos")).unwrap_or(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_voice_page_leaves_out_what_the_tray_has_itself() {
        let action = |id| TrayItem::Action { id, label: "x".into(), enabled: true };
        let menu = [
            action(TrayItemId::Open),
            TrayItem::Separator,
            TrayItem::Check { id: TrayItemId::WakeWord, label: "Wake word · Hey Max".into(), checked: true, enabled: true },
            TrayItem::Check { id: TrayItemId::Mute, label: "Mute".into(), checked: false, enabled: true },
            TrayItem::Action { id: TrayItemId::Call, label: "Call Max".into(), enabled: false },
            action(TrayItemId::Settings),
            action(TrayItemId::Quit),
        ];
        let status = voice_tray::Status { on: true, line: "Ready · Hey Max".into() };
        let shown = voice_shown(&status, Some(TrayIcon::Listening), &menu);
        let ids: Vec<&str> = shown["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["wakeWord", "call", "settings"]);
        assert_eq!((shown["dot"].as_str(), shown["rows"][0]["checked"].as_bool(), shown["rows"][1]["checked"].is_null()), (Some("listening"), Some(true), true));
        assert!(shows(&menu, TrayItemId::WakeWord) && !shows(&menu, TrayItemId::Call) && !shows(&menu, TrayItemId::Meeting));
    }

    #[test]
    fn the_app_file_keeps_what_was_known() {
        let dir = std::env::temp_dir().join(format!("tray-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!told_before(&dir));
        write_app_file(&dir, true);
        assert!(told_before(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

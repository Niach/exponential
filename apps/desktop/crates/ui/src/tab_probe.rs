//! DEV-ONLY tab-switch timing probe (#EXP-2242): how long a top-level view
//! switch takes from its start to the first frame that shows real content
//! (never a skeleton).
//!
//! `EXP_DEV_TAB_PROBE=1` arms it; `EXP_DEV_TOUR` drives the switches
//! ([`crate::navigation::start_dev_tour`] calls [`begin`] right before each
//! navigation). Every top-level view calls [`content`] from its render once
//! it draws its loaded state; the first such call of the awaited kind after
//! a [`begin`] prints one line to stderr:
//!
//! `[tab-probe] <step> kind=<kind> render_ms=<a> frame_ms=<b>`
//!
//! `render_ms` = switch start → the render that built the content,
//! `frame_ms` = switch start → the next frame callback after it (the content
//! frame is on screen by then; at most one frame interval late). A step the
//! next one overtakes prints `[tab-probe] <step> kind=<kind> no-content`.
//!
//! Off = one relaxed atomic load per call. Never document for users.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use gpui::Window;

use crate::navigation::Screen;

static PENDING: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<Pending>> = Mutex::new(None);

struct Pending {
    step: String,
    kind: &'static str,
    started: Instant,
    marks: Vec<&'static str>,
}

fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("EXP_DEV_TAB_PROBE").is_ok_and(|value| !value.trim().is_empty() && value != "0"))
}

/// The probe kind a screen's content call reports under.
fn kind_of(screen: &Screen) -> Option<&'static str> {
    Some(match screen {
        Screen::Home => "home",
        Screen::Chats => "chats",
        Screen::NeedsYou => "needs-you",
        Screen::Drafts => "drafts",
        Screen::Ci => "ci",
        Screen::Settings => "settings",
        Screen::Repository { .. } => "repository",
        Screen::Files => "files",
        Screen::SourceControl => "source-control",
        Screen::BoardIssues { .. } => "board",
        Screen::Device { .. } => "device",
        Screen::App { .. } | Screen::AppRun { .. } => "app",
        _ => return None,
    })
}

/// A switch to `screen` starts now (`step` = its tour spelling).
pub(crate) fn begin(step: &str, screen: &Screen) {
    if !enabled() {
        return;
    }
    let Some(kind) = kind_of(screen) else { return };
    let Ok(mut state) = STATE.lock() else { return };
    if let Some(old) = state.take() {
        eprintln!("[tab-probe] {} kind={} no-content", old.step, old.kind);
    }
    *state = Some(Pending { step: step.to_string(), kind, started: Instant::now(), marks: Vec::new() });
    PENDING.store(true, Ordering::Relaxed);
}

/// Whether a switch is open at all (gates a content check that costs).
pub(crate) fn awaiting() -> bool {
    PENDING.load(Ordering::Relaxed)
}

/// An earlier milestone of the awaited switch (a page's head before its
/// server-read sections): printed once per name, the switch stays open.
pub(crate) fn mark(kind: &'static str, name: &'static str) {
    if !PENDING.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut state) = STATE.lock() else { return };
    let Some(pending) = state.as_mut().filter(|pending| pending.kind == kind) else { return };
    if pending.marks.contains(&name) {
        return;
    }
    pending.marks.push(name);
    eprintln!("[tab-probe] {} kind={} mark={name} render_ms={:.1}", pending.step, pending.kind, pending.started.elapsed().as_secs_f64() * 1000.0);
}

/// The view of `kind` is rendering its loaded content.
pub(crate) fn content(kind: &'static str, window: &mut Window) {
    if !PENDING.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut state) = STATE.lock() else { return };
    if state.as_ref().is_none_or(|pending| pending.kind != kind) {
        return;
    }
    let Some(pending) = state.take() else { return };
    PENDING.store(false, Ordering::Relaxed);
    let render_ms = pending.started.elapsed().as_secs_f64() * 1000.0;
    window.on_next_frame(move |_, _| {
        let frame_ms = pending.started.elapsed().as_secs_f64() * 1000.0;
        eprintln!("[tab-probe] {} kind={} render_ms={render_ms:.1} frame_ms={frame_ms:.1}", pending.step, pending.kind);
    });
}

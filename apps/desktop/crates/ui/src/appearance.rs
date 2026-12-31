//! #EXP-2976 (`fixtures/appearance.json`): this device's appearance. The
//! choice is `appearance` in the device's `settings.json`; [`init`] applies it
//! before the first window opens (no dark flash),
//! [`choose`] when the person picks another, [`follow_window`] when the system's look changes.

use domain::appearance::Appearance;
use gpui::{App, Window, WindowAppearance};

use crate::coding_flow::CodingHub;

/// The stored choice, applied. Runs right after `theme::init`.
pub fn init(cx: &mut App) {
    apply(current(cx), cx);
}

/// This device's choice (dark until somebody picks).
pub(crate) fn current(cx: &mut App) -> Appearance {
    // DEV-ONLY (`packages/shots/src/desktop-env.md`): a capture names its look.
    if let Ok(named) = std::env::var("EXP_DEV_APPEARANCE") {
        return Appearance::parse(Some(named.trim()));
    }
    let hub = CodingHub::global(cx);
    Appearance::parse(hub.read(cx).settings.appearance.as_deref())
}

/// [`current`] while drawing (the hub is up by then).
pub(crate) fn current_ref(cx: &App) -> Appearance {
    let stored = CodingHub::global_ref(cx).and_then(|hub| hub.read(cx).settings.appearance.clone());
    Appearance::parse(stored.as_deref())
}

/// Store `choice` on this device and draw in it at once.
pub(crate) fn choose(choice: Appearance, cx: &mut App) {
    let hub = CodingHub::global(cx);
    let mut settings = hub.read(cx).settings.clone();
    settings.appearance = Some(choice.value().to_string());
    if let Err(err) = CodingHub::save_settings(&hub, settings, cx) {
        log::warn!("[ui] saving the appearance failed: {err}");
    }
    apply(choice, cx);
}

/// `System` follows the system while this window is open.
pub(crate) fn follow_window<T: 'static>(window: &mut Window, cx: &mut gpui::Context<T>) {
    cx.observe_window_appearance(window, |_, _, cx| {
        let choice = current(cx);
        apply(choice, cx);
    })
    .detach();
}

fn apply(choice: Appearance, cx: &mut App) {
    let system_dark = matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    let mode = if choice.is_light(system_dark) { theme::Mode::Light } else { theme::Mode::Dark };
    if theme::mode() == mode {
        return;
    }
    theme::set_mode(mode, cx);
    eui_gpui::chrome::install(cx, crate::controls::ide_chrome().clone());
}

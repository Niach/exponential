//! macOS and Windows: `tray-icon`, on gpui's main thread. No menu: a press
//! of either button opens the popup, which has Quit under Settings.

use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::{Event, TITLE};

/// Dropping it removes the icon.
pub fn start(on: impl Fn(Event) + Send + Sync + 'static) -> Option<TrayIcon> {
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let TrayIconEvent::Click { button: MouseButton::Left | MouseButton::Right, button_state: MouseButtonState::Up, rect, .. } = event else {
            return;
        };
        let (x, y) = (rect.position.x + f64::from(rect.size.width) / 2.0, rect.position.y);
        // The menu bar is at the top: its popup hangs below the icon.
        let y = if cfg!(target_os = "macos") { y + f64::from(rect.size.height) } else { y };
        on(Event::Press(Some(logical(x, y))));
    }));
    let size = 64;
    let icon = arc_tray::assets::tray_icon(size).and_then(|rgba| Icon::from_rgba(rgba, size, size).ok())?;
    let builder = TrayIconBuilder::new().with_tooltip(TITLE);
    // The menu bar tints a template image for light and dark.
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    builder.build().inspect_err(|err| log::error!("the tray icon: {err}")).ok()
}

/// Physical pixels → gpui's.
#[cfg(target_os = "windows")]
fn logical(x: f64, y: f64) -> (f32, f32) {
    // SAFETY: reads a system setting.
    let scale = f64::from(unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() }) / 96.0;
    ((x / scale) as f32, (y / scale) as f32)
}

#[cfg(target_os = "macos")]
fn logical(x: f64, y: f64) -> (f32, f32) {
    // tray-icon scales the point rect by the screen's factor.
    let scale = objc2_app_kit::NSScreen::mainScreen(objc2::MainThreadMarker::new().expect("the main thread")).map_or(1.0, |screen| screen.backingScaleFactor());
    ((x / scale) as f32, (y / scale) as f32)
}

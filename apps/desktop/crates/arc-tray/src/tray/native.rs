//! macOS and Windows: `tray-icon`, on gpui's main thread. No menu: a press
//! of either button opens the popup, which has Quit under Settings.

use std::cell::RefCell;

use tray_icon::{Icon as Image, MouseButton, MouseButtonState, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::{Event, TITLE};

thread_local! {
    /// The icon, for where it is when nobody pressed it (the app opened again).
    static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

const SIZE: u32 = 64;

/// Dropping it removes the icon.
pub struct Icon(Option<TrayIcon>);

impl Icon {
    /// Draws `svg` (`None`: the ARC's) under `title`; the menu bar tints one
    /// that is all one colour.
    pub fn draw(&self, title: Option<&str>, svg: Option<&str>, tint: bool, _quit: Option<&str>) {
        let Some(tray) = &self.0 else { return };
        let _ = tray.set_tooltip(Some(title.unwrap_or(TITLE)));
        let Some(image) = image(svg) else { return };
        #[cfg(target_os = "macos")]
        let drawn = if tint { tray.set_icon_templated(Some(image)) } else { tray.set_icon(Some(image)) };
        #[cfg(not(target_os = "macos"))]
        let drawn = {
            let _ = tint;
            tray.set_icon(Some(image))
        };
        if let Err(err) = drawn {
            log::warn!("the tray icon: {err}");
        }
    }
}

fn image(svg: Option<&str>) -> Option<Image> {
    let rgba = svg.map_or_else(|| crate::glyph::tray_icon(SIZE), |svg| crate::glyph::rasterize(svg, SIZE))?;
    Image::from_rgba(rgba, SIZE, SIZE).ok()
}

pub fn start(_id: &'static str, on: impl Fn(Event) + Send + Sync + 'static) -> Icon {
    let on = std::sync::Arc::new(on);
    let icon = Icon(build(on.clone()));
    on(Event::Hosted(icon.0.is_some()));
    icon
}

fn build(on: std::sync::Arc<dyn Fn(Event) + Send + Sync>) -> Option<TrayIcon> {
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let TrayIconEvent::Click { button: MouseButton::Left | MouseButton::Right, button_state: MouseButtonState::Up, rect, .. } = event else {
            return;
        };
        on(Event::Press(Some(below(rect))));
    }));
    let icon = image(None)?;
    let builder = TrayIconBuilder::new().with_tooltip(TITLE);
    // The menu bar tints a template image for light and dark.
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    let icon = builder.build().inspect_err(|err| log::error!("the tray icon: {err}")).ok()?;
    ICON.with(|kept| *kept.borrow_mut() = Some(icon.clone()));
    Some(icon)
}

/// Where the icon is, when the system says.
pub fn at() -> Option<(f32, f32)> {
    ICON.with(|icon| icon.borrow().as_ref()?.rect()).map(below)
}

/// The middle of the icon's edge the popup hangs from.
fn below(rect: Rect) -> (f32, f32) {
    let (x, y) = (rect.position.x + f64::from(rect.size.width) / 2.0, rect.position.y);
    // The menu bar is at the top: its popup hangs below the icon.
    let y = if cfg!(target_os = "macos") { y + f64::from(rect.size.height) } else { y };
    logical(x, y)
}

/// Physical pixels → gpui's.
#[cfg(target_os = "windows")]
fn logical(x: f64, y: f64) -> (f32, f32) {
    // SAFETY: reads a system setting.
    let scale = f64::from(unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() }) / 96.0;
    ((x / scale) as f32, (y / scale) as f32)
}

/// tray-icon scales by the factor of the screen the icon is on, which need
/// not be the main one's.
#[cfg(target_os = "macos")]
fn logical(x: f64, y: f64) -> (f32, f32) {
    on_screens(&screens(), x, y)
}

/// Taller than any menu bar, in points.
#[cfg(any(target_os = "macos", test))]
const MENU_BAR: f32 = 64.0;

/// The icon's screen is the one whose menu bar holds the point at its own
/// factor (the bottom of the icon is the bottom of the menu bar).
#[cfg(any(target_os = "macos", test))]
fn on_screens(screens: &[(gpui::Bounds<gpui::Pixels>, f64)], x: f64, y: f64) -> (f32, f32) {
    let at = |scale: f64| ((x / scale) as f32, (y / scale) as f32);
    let held = |&(bounds, scale): &(gpui::Bounds<gpui::Pixels>, f64)| {
        let (x, y) = at(scale);
        let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        ((left..=left + f32::from(bounds.size.width)).contains(&x) && (top..=top + MENU_BAR).contains(&y)).then_some((x, y))
    };
    screens.iter().find_map(held).unwrap_or_else(|| at(screens.first().map_or(1.0, |&(_, scale)| scale)))
}

/// Every screen in points, with the top left of the one with the menu bar
/// at 0 and y downward (what gpui's displays don't say: each has its origin
/// at 0), and its scale.
#[cfg(target_os = "macos")]
pub fn screens() -> Vec<(gpui::Bounds<gpui::Pixels>, f64)> {
    use gpui::{point, px, size, Bounds};
    use objc2_app_kit::NSScreen;
    let Some(main_thread) = objc2::MainThreadMarker::new() else { return Vec::new() };
    let screens = NSScreen::screens(main_thread);
    let frames: Vec<_> = (0..screens.count()).map(|index| screens.objectAtIndex(index)).map(|screen| (screen.frame(), screen.backingScaleFactor())).collect();
    let Some((first, _)) = frames.first() else { return Vec::new() };
    let height = first.size.height;
    frames
        .iter()
        .map(|(frame, scale)| {
            let top = height - (frame.origin.y + frame.size.height);
            let bounds = Bounds { origin: point(px(frame.origin.x as f32), px(top as f32)), size: size(px(frame.size.width as f32), px(frame.size.height as f32)) };
            (bounds, *scale)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size, Bounds};

    use super::on_screens;

    #[test]
    fn a_point_is_on_the_screen_whose_menu_bar_holds_it_at_its_scale() {
        // A Retina laptop with the menu bar, and a 1x display to its right
        // that is taller: (3000, 48) is in the laptop's menu bar at 2x and
        // inside the display at 1x, but not in its menu bar.
        let laptop = (Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1728.0), px(1117.0)) }, 2.0);
        let display = (Bounds { origin: point(px(1728.0), px(-300.0)), size: size(px(2560.0), px(1440.0)) }, 1.0);
        assert_eq!(on_screens(&[laptop, display], 3000.0, 48.0), (1500.0, 24.0));
        assert_eq!(on_screens(&[laptop, display], 3000.0, -276.0), (3000.0, -276.0));
        // The other way around: the 1x display holds the menu bar.
        let display = (Bounds { origin: point(px(0.0), px(0.0)), ..display.0 }, 1.0);
        let laptop = (Bounds { origin: point(px(2560.0), px(0.0)), ..laptop.0 }, 2.0);
        assert_eq!(on_screens(&[display, laptop], 6000.0, 48.0), (3000.0, 24.0));
        assert_eq!(on_screens(&[display, laptop], 2000.0, 24.0), (2000.0, 24.0));
        assert_eq!(on_screens(&[], 10.0, 10.0), (10.0, 10.0));
    }
}

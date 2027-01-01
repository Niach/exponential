//! "Identify" on the Display page (#AOS-23): for a moment every screen shows
//! its number and name, as the arrangement numbers them, so the person sees
//! which drawing is which monitor.

use std::{rc::Rc, time::Duration};

use gpui::{
    div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, size, AnyWindowHandle, App, AppContext as _, Bounds, Context, Hsla, IntoElement, ParentElement as _, PlatformDisplay, Render, SharedString, Styled as _, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};
use uuid::Uuid;

use crate::SharedShell;

/// How long the numbers stand.
const SHOWN: Duration = Duration::from_secs(3);
/// Logical px.
const SIZE: (f32, f32) = (320.0, 220.0);

/// The numbers on screen and which press put them there.
#[derive(Default)]
pub struct Identify {
    windows: Vec<AnyWindowHandle>,
    generation: u64,
}

struct Number {
    number: SharedString,
    name: SharedString,
    ink: Hsla,
    muted: Hsla,
    fill: Hsla,
    line: Hsla,
}

impl Render for Number {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .font_family("Inter")
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(16.0))
            .rounded(px(16.0))
            .border_1()
            .border_color(self.line)
            .bg(self.fill)
            .child(div().text_size(px(112.0)).line_height(px(120.0)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(self.ink).child(self.number.clone()))
            .child(div().max_w_full().truncate().text_size(px(16.0)).line_height(px(24.0)).text_color(self.muted).child(self.name.clone()))
    }
}

/// The display that is the connector `name` (gpui names one by a UUID made
/// of it).
fn display_named(displays: &[Rc<dyn PlatformDisplay>], name: &str) -> Option<gpui::DisplayId> {
    let wanted = Uuid::new_v5(&Uuid::NAMESPACE_DNS, name.as_bytes());
    displays.iter().find(|d| d.uuid().is_ok_and(|u| u == wanted)).map(|d| d.id())
}

/// Shows each screen its number for [`SHOWN`]; a second press starts anew.
pub fn show(shell: &SharedShell, cx: &mut App) {
    hide(shell, cx);
    let (screens, [ink, muted, fill, line]) = {
        let s = shell.borrow();
        let theme = s.surfaces.theme();
        let of = |name: &str, or: u32| eui_gpui::paint::parts::theme_color(Some(theme), eui_core::theme::Mode::Dark, name).unwrap_or_else(|| gpui::rgb(or).into());
        (s.display_layout.numbered(), [of("foreground", 0xf2f2f4), of("mutedForeground", 0xa1a1aa), of("popover", 0x18181b), of("border", 0x27272a)])
    };
    let displays = cx.displays();
    let mut windows = Vec::new();
    for (number, name, label) in screens {
        let Some(display) = display_named(&displays, &name) else {
            tracing::warn!("identify: no display {name}");
            continue;
        };
        let options = WindowOptions {
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "exponential-shell:identify".into(),
                layer: Layer::Overlay,
                // None: the compositor centres it.
                anchor: Anchor::empty(),
                exclusive_zone: None,
                exclusive_edge: None,
                margin: None,
                keyboard_interactivity: KeyboardInteractivity::None,
            }),
            display_id: Some(display),
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(SIZE.0), px(SIZE.1)) })),
            titlebar: None,
            focus: false,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let made = cx.open_window(options, |_, cx| cx.new(|_| Number { number: number.into(), name: label.into(), ink, muted, fill, line }));
        match made {
            Ok(window) => windows.push(window.into()),
            Err(e) => tracing::warn!("identify {name}: {e}"),
        }
    }
    let generation = {
        let mut s = shell.borrow_mut();
        s.identify.windows = windows;
        s.identify.generation
    };
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SHOWN).await;
        let _ = cx.update(|cx| {
            if shell.borrow().identify.generation == generation {
                hide(&shell, cx);
            }
        });
    })
    .detach();
}

fn hide(shell: &SharedShell, cx: &mut App) {
    let windows = {
        let mut s = shell.borrow_mut();
        s.identify.generation += 1;
        std::mem::take(&mut s.identify.windows)
    };
    for window in windows {
        // Gone already with its screen: fine.
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

//! #AOS-15: how every surface of the shell is drawn for the person: high
//! contrast, large text (Settings, Accessibility) and still or moving
//! (Effects, #AOS-32). Panels, menus, widgets, app windows and the settings
//! themselves follow at once.

use eui_core::surface::{ContrastSetting, SurfaceSettings};
use eui_gpui::view::SurfaceView;
use gpui::{App, Context, Global};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub high_contrast: bool,
    /// Every type size times this.
    pub font_scale: f32,
    pub still: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look { high_contrast: false, font_scale: 1.0, still: false }
    }
}

impl Global for Look {}

impl Look {
    fn onto(self, settings: &SurfaceSettings) -> SurfaceSettings {
        SurfaceSettings {
            contrast: if self.high_contrast { ContrastSetting::High } else { ContrastSetting::Normal },
            font_scale: self.font_scale,
            reduced_motion: self.still,
            ..settings.clone()
        }
    }
}

pub fn now(cx: &App) -> Look {
    cx.try_global().copied().unwrap_or_default()
}

/// Before the first window: every surface has `look` from its start and
/// takes each later one.
pub fn start(look: Look, cx: &mut App) {
    set(look, cx);
    cx.observe_new::<SurfaceView>(|view, _, cx| {
        drawn_so(view, cx);
        cx.observe_global::<Look>(drawn_so).detach();
    })
    .detach();
}

fn drawn_so(view: &mut SurfaceView, cx: &mut Context<SurfaceView>) {
    view.set_settings_without_window(now(cx).onto(view.surface().settings()), cx);
}

pub fn set(look: Look, cx: &mut App) {
    cx.set_reduce_motion(look.still);
    cx.set_global(look);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_changes_only_its_own_settings() {
        let before = SurfaceSettings { locale: "de-DE".into(), hosted_popups: true, ..Default::default() };
        let large = Look { high_contrast: true, font_scale: 1.25, still: true }.onto(&before);
        assert_eq!((large.contrast, large.font_scale, large.reduced_motion), (ContrastSetting::High, 1.25, true));
        assert!(large.hosted_popups && large.locale == "de-DE");
        let back = Look::default().onto(&large);
        assert_eq!((back.contrast, back.font_scale, back.reduced_motion), (before.contrast, before.font_scale, false));
    }
}

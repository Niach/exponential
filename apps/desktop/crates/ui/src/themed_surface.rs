//! #EXP-2329 — THE THEMED RENDER (design-system-pages.json `$comment`
//! THEMED RENDER): one nested genUI surface (the `exponential_show` /
//! plan-card form `{version, root: {id, component, props, children,
//! slots}, data}`) painted by eui-gpui with a STAMPED design system theme
//! (`domain::design_systems::stamp_theme`, handed to
//! [`eui_core::themes::theme_or_default`]: an unusable theme paints the
//! default and never fails), a MODE and a DENSITY, READ-ONLY (inputs show
//! their values, presses do nothing).
//!
//! It is the plan card's surface painter generalised: the plan / question /
//! surface cards paint through [`nested_surface_view`] with the IDE's own
//! look ([`ThemedLook::ide`]: the built-in `exponential` theme, dark, the
//! default density, Reduce motion), and the design system screens (the
//! specimen page, the editor's preview) through [`themed_surface_view`]
//! with a stamped one. PHASE 3 renders a plan page's inline surfaces with a
//! team's design system through the same entry point.

use std::rc::Rc;
use std::sync::Arc;

use domain::session_tree::CardSurface;
use eui_core::surface::SurfaceSettings;
use eui_core::theme::{Density, Mode, ModeSetting, ResolvedTheme, ThemeIssue};
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window};
use serde_json::Value;

/// How a themed surface paints: the resolved theme, the mode, the density.
#[derive(Clone)]
pub(crate) struct ThemedLook {
    pub(crate) theme: Arc<ResolvedTheme>,
    pub(crate) mode: Mode,
    pub(crate) density: Density,
    /// Why a stamped theme fell back to the default (empty = it loaded).
    pub(crate) issues: Vec<ThemeIssue>,
}

impl PartialEq for ThemedLook {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.theme, &other.theme) && self.mode == other.mode && self.density == other.density
    }
}

impl ThemedLook {
    /// The IDE's own look (the plan card's): `exponential`, the app's mode, default.
    pub(crate) fn ide() -> Self {
        Self {
            theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID).unwrap_or_else(eui_core::themes::default_theme),
            mode: theme::mode(),
            density: Density::Default,
            issues: Vec::new(),
        }
    }

    /// A STAMPED design system theme (`stamp_theme`'s JSON, or a built-in
    /// id as a JSON string) in `mode` at `density` (`compact` | `default` |
    /// `comfortable`; anything else = default). Never fails.
    pub(crate) fn stamped(theme: &Value, mode: Mode, density: &str) -> Self {
        let (theme, issues) = eui_core::themes::theme_or_default(theme);
        if !issues.is_empty() {
            log::debug!("[themed render] theme fell back to the default: {issues:?}");
        }
        Self { theme, mode, density: Density::parse(density).unwrap_or_default(), issues }
    }

    /// The theme's colour token for the mode (`background`, `border`…).
    pub(crate) fn color(&self, name: &str) -> Option<Hsla> {
        eui_gpui::paint::parts::theme_color(Some(&self.theme), self.mode, name)
    }

    fn settings(&self) -> Option<SurfaceSettings> {
        let reduced = theme::motion::reduce_motion();
        (reduced || self.density != Density::Default).then(|| SurfaceSettings {
            mode: match self.mode {
                Mode::Light => ModeSetting::Light,
                Mode::Dark => ModeSetting::Dark,
            },
            density: self.density,
            reduced_motion: reduced,
            ..Default::default()
        })
    }
}

/// The surface painter's options for `look` behind `host` (the frame's
/// width; Reduce motion makes the surface's transitions 0 ms).
pub(crate) fn themed_options(surface_id: &str, look: &ThemedLook, host: Rc<dyn HostPlugin>) -> SurfaceViewOptions {
    SurfaceViewOptions {
        surface_id: surface_id.to_string(),
        theme: Some(look.theme.clone()),
        mode: look.mode,
        host,
        // `None`: the surface follows its frame's width (a fixed width
        // left the surface's equal tile columns short of the frame).
        width: None,
        settings: look.settings(),
        ..Default::default()
    }
}

/// A nested surface (`surface`, A2UI 1.0) in a new [`SurfaceView`] built
/// with `options`, its `data` seeded. `None` when the surface is not 1.0 or
/// its root does not parse.
pub(crate) fn nested_surface_view(surface: &CardSurface, options: SurfaceViewOptions, window: &mut Window, cx: &mut App) -> Option<Entity<SurfaceView>> {
    if !surface.readable() {
        return None;
    }
    let surface_id = options.surface_id.clone();
    let tree: eui_core::NestedNode = match serde_json::from_value(surface.root.clone()) {
        Ok(tree) => tree,
        Err(error) => {
            log::warn!("[surface] the surface of {surface_id} does not parse: {error}");
            return None;
        }
    };
    let data = surface.data.clone();
    let view = cx.new(|cx| SurfaceView::new(options, window, cx));
    view.update(cx, |view, cx| {
        let outcome = view.set_nested(tree, cx);
        if !outcome.issues.is_empty() {
            log::warn!("[surface] the surface of {surface_id}: {:?}", outcome.issues);
        }
        if let Some(Value::Object(data)) = data {
            for (key, value) in data {
                let path = format!("/{}", key.replace('~', "~0").replace('/', "~1"));
                if let Err(error) = view.set_data(&path, Some(value), cx) {
                    log::warn!("[surface] the surface data {path}: {error}");
                }
            }
        }
    });
    Some(view)
}

/// **THE THEMED RENDER entry point** (#EXP-2329; phase 3 renders inline
/// plan pages with it): `surface` = the show / plan-card form
/// `{version: "1.0", root, data?}` painted READ-ONLY with `look`
/// ([`ThemedLook::stamped`] of a design system's stamped theme, its mode
/// and density). Wrap the view in [`themed_frame`] (the theme's ground and
/// the inert cover that makes it read-only); restyle a live one with
/// [`restyle`]. `None` = not a readable surface.
pub(crate) fn themed_surface_view(surface_id: &str, surface: &Value, look: &ThemedLook, window: &mut Window, cx: &mut App) -> Option<Entity<SurfaceView>> {
    let surface = domain::session_tree::card_surface(Some(surface))?;
    // Read-only: the IDE's icons and nothing else (no actions, no uploads).
    let host: Rc<dyn HostPlugin> = Rc::new(crate::exponential_ui_host::IdePlugin { media_origin: String::new(), uploads: None });
    nested_surface_view(&surface, themed_options(surface_id, look, host), window, cx)
}

/// A live themed view to `look` (the editor's preview follows the edited
/// document, the mode Segmented).
pub(crate) fn restyle(view: &Entity<SurfaceView>, look: &ThemedLook, window: &mut Window, cx: &mut App) {
    let settings = look.settings().unwrap_or_else(|| SurfaceSettings {
        mode: match look.mode {
            Mode::Light => ModeSetting::Light,
            Mode::Dark => ModeSetting::Dark,
        },
        ..Default::default()
    });
    let theme = look.theme.clone();
    let mode = look.mode;
    view.update(cx, |view, cx| {
        view.set_theme(Some(theme), cx);
        view.set_settings(settings, window, cx);
        view.set_mode(mode, cx);
    });
}

/// The themed view in its frame: the theme's `background` for the mode
/// under it (the surface paints on the design system's own ground), its
/// `border` hairline, `height` fixed (a screen) or the content's, and an
/// inert cover: READ-ONLY, nothing under the frame takes a press, a key or
/// a hover.
pub(crate) fn themed_frame(id: impl Into<gpui::ElementId>, view: Option<&Entity<SurfaceView>>, look: &ThemedLook, height: Option<f32>, padding: f32) -> AnyElement {
    let ground = look.color("background");
    let stroke = look.color("border");
    div()
        .id(id.into())
        .relative()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(theme::tokens::radius::LG))
        .border_1()
        .when_some(stroke, |frame, stroke| frame.border_color(stroke))
        .when_some(ground, |frame, ground| frame.bg(ground))
        .p(px(padding))
        .map(|frame| match height {
            Some(height) => frame.h(px(height)),
            None => frame.min_h(px(48.)),
        })
        .when_some(view.cloned(), |frame, view| frame.child(view))
        .child(div().absolute().inset_0().occlude())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::design_systems::{stamp_theme, VersionPick};
    use serde_json::json;

    /// A stamped design system theme loads over its `extends`; a broken one
    /// paints the default and says why.
    #[test]
    fn a_stamped_theme_loads_and_a_broken_one_falls_back() {
        let document = json!({"format": 1, "theme": {"extends": "neutral", "modes": {"light": {"color": {"primary": "#ea580c"}}}}});
        let stamped = stamp_theme(&document, "ABCDEF12-3456-4789-8abc-def012345678", "Brand", VersionPick::Draft);
        let look = ThemedLook::stamped(&stamped, Mode::Light, "compact");
        assert!(look.issues.is_empty(), "{:?}", look.issues);
        assert_eq!(look.theme.id, "ds-abcdef12-draft");
        assert_eq!(look.theme.modes.light.color.get("primary").map(String::as_str), Some("#ea580c"));
        assert_eq!(look.density, Density::Compact);
        assert!(look.settings().is_some());

        let broken = stamp_theme(&json!({"theme": {"extends": "nope"}}), "x", "", VersionPick::Number(1));
        let look = ThemedLook::stamped(&broken, Mode::Dark, "huge");
        assert!(!look.issues.is_empty());
        assert_eq!(look.theme.id, eui_core::themes::DEFAULT_THEME_ID);
        assert_eq!(look.density, Density::Default);
    }

    /// Every specimen surface of the fixture parses as a nested tree.
    #[test]
    fn the_specimen_surfaces_parse() {
        let mut surfaces = vec![domain::design_systems::specimen_components().clone()];
        surfaces.extend(domain::design_systems::specimen_screens().into_iter().map(|screen| screen.surface.clone()));
        for surface in surfaces {
            let card = domain::session_tree::card_surface(Some(&surface)).expect("a surface");
            assert!(card.readable());
            let _: eui_core::NestedNode = serde_json::from_value(card.root).expect("a nested tree");
        }
    }

    /// The IDE look IS the plan card's (no settings unless Reduce motion).
    #[test]
    fn the_ide_look_is_the_plan_cards() {
        let look = ThemedLook::ide();
        assert_eq!(look.theme.id, crate::exponential_ui_host::THEME_ID);
        assert_eq!(look.mode, Mode::Dark);
        assert_eq!(look.density, Density::Default);
    }
}

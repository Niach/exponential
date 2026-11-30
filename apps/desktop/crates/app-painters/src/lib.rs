//! #FEED-325: the Exponential app extension's natives as gpui painters, the
//! one set the IDE's app host (`ui::exponential_ui_host`) and the headless
//! `exponential-shot` (`eui-shot`) install. A native with no painter draws
//! its NAME (eui-gpui's placeholder), so a host without these drew "LiveDot".
//!
//! [`PAINTED`] is what this set paints; `extension.json` `painted.desktop`
//! names the same list (drift-gated below), and the server's upsert refuses
//! a native one of the four clients does not paint.

use std::rc::Rc;
use std::sync::Arc;

use eui_core::measure::LeafRequest;
use eui_core::surface::PlacedNode;
use eui_core::theme::{Mode, ResolvedTheme};
use eui_gpui::extension::{ExtensionPainter, PaintContext};
use gpui::{div, px, svg, AnyElement, App, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, Window};
use serde_json::Value;

/// The app extension catalog (`IconDisc`, `LiveDot`, …), byte for byte what
/// every client installs.
pub const APP_EXTENSION_JSON: &str = include_str!("../../../../../packages/ui/exponential-ui/extension.json");

/// The natives this set paints (= extension.json `painted.desktop`).
pub const PAINTED: [&str; 2] = ["IconDisc", "LiveDot"];

/// A host's icon rule: a concept or lucide name → an asset path it serves.
pub type IconPath = Rc<dyn Fn(&str) -> Option<SharedString>>;

/// The painters to pass as `HostOptions::painters`.
pub fn painters(icon: IconPath) -> Vec<(String, Rc<dyn ExtensionPainter>)> {
    vec![
        ("IconDisc".into(), Rc::new(IconDiscPainter { icon }) as Rc<dyn ExtensionPainter>),
        ("LiveDot".into(), Rc::new(LiveDotPainter) as Rc<dyn ExtensionPainter>),
    ]
}

pub fn theme_color(theme: Option<&Arc<ResolvedTheme>>, mode: Mode, key: &str) -> Option<Hsla> {
    theme?.modes.get(mode).color.get(key).and_then(|hex| eui_gpui::paint::color::parse_hex(hex))
}

pub fn prop_str<'a>(node: &'a PlacedNode, key: &str) -> Option<&'a str> {
    node.props.get(key).and_then(Value::as_str)
}

/// The disc tone → the theme colour key.
pub fn disc_color_key(tone: Option<&str>) -> &'static str {
    match tone {
        Some("success") => "success",
        Some("danger") => "destructive",
        Some("muted") => "mutedForeground",
        _ => "primary",
    }
}

/// `IconDisc`: a 32 px circle in the tone colour at 15 % with the icon
/// concept centred in the tone colour (the web's `IconDiscPainter`).
pub struct IconDiscPainter {
    icon: IconPath,
}

impl ExtensionPainter for IconDiscPainter {
    fn measure(&self, _: &LeafRequest, _: Option<f32>, _: &mut Window, _: &mut App) -> Option<(f32, f32)> {
        Some((32., 32.))
    }

    fn paint(&self, ctx: PaintContext, _: &mut Window, _: &mut App) -> AnyElement {
        let color = theme_color(ctx.theme, ctx.mode, disc_color_key(prop_str(ctx.node, "tone")))
            .or_else(|| theme_color(ctx.theme, ctx.mode, "primary"))
            .unwrap_or_else(|| theme::tokens::BLUE.to_hsla());
        let disc = div().size(px(32.)).flex_shrink_0().flex().items_center().justify_center().rounded_full().bg(color.opacity(0.15));
        match prop_str(ctx.node, "icon").and_then(|name| (self.icon)(name)) {
            Some(path) => disc.child(svg().path(path).size(px(16.)).text_color(color)),
            None => disc,
        }
        .into_any_element()
    }
}

/// `LiveDot`: the 8 px status dot (the SDK's `controls::live_dot`), in the
/// colours the IDE paints its device and session dots with.
pub struct LiveDotPainter;

/// The dot colour of a `liveTone`.
pub fn live_dot_color(theme: Option<&Arc<ResolvedTheme>>, mode: Mode, tone: Option<&str>) -> Hsla {
    let muted = theme_color(theme, mode, "mutedForeground").unwrap_or_else(|| theme::tokens::NEUTRAL.to_hsla());
    match tone {
        Some("live") => theme::tokens::GREEN.to_hsla(),
        Some("attention") => theme::tokens::YELLOW.to_hsla(),
        Some("done") => theme::tokens::BLUE.to_hsla(),
        Some("unread") => theme_color(theme, mode, "primary").unwrap_or(muted),
        Some("idle") => muted.opacity(0.4),
        _ => muted,
    }
}

impl ExtensionPainter for LiveDotPainter {
    fn measure(&self, _: &LeafRequest, _: Option<f32>, _: &mut Window, _: &mut App) -> Option<(f32, f32)> {
        let size = eui_gpui::controls::LIVE_DOT_PX;
        Some((size, size))
    }

    fn paint(&self, ctx: PaintContext, _: &mut Window, _: &mut App) -> AnyElement {
        let tone = live_dot_color(ctx.theme, ctx.mode, prop_str(ctx.node, "tone"));
        let ping = ctx.node.props.get("ping").and_then(Value::as_bool).unwrap_or(false);
        div().size_full().flex().items_center().justify_center().child(eui_gpui::controls::live_dot(tone, ping)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_painted_set_is_extension_json_painted_desktop() {
        let ext: Value = serde_json::from_str(APP_EXTENSION_JSON).unwrap();
        let mut listed: Vec<&str> = ext["painted"]["desktop"].as_array().expect("painted.desktop").iter().filter_map(Value::as_str).collect();
        listed.sort_unstable();
        let mut ours = PAINTED.to_vec();
        ours.sort_unstable();
        assert_eq!(listed, ours, "extension.json painted.desktop drifted from app-painters");
        let names: Vec<String> = painters(Rc::new(|_| None)).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, PAINTED.map(String::from).to_vec());
        for name in PAINTED {
            assert_eq!(ext["components"][name]["kind"], "native", "{name} is a native");
        }
        assert!(eui_core::extension::parse_extension(APP_EXTENSION_JSON).is_ok());
    }

    #[test]
    fn disc_tones_map_to_theme_keys() {
        assert_eq!(disc_color_key(Some("danger")), "destructive");
        assert_eq!(disc_color_key(Some("success")), "success");
        assert_eq!(disc_color_key(None), "primary");
    }
}

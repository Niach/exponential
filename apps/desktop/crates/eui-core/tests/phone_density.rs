//! #EXP-2427: genUI's phone density (Row 44 / inset 16 / title 16, the
//! SettingsRow label 16) follows the HOST's form factor: a 400 px pane on a
//! desktop (the app's default `Wide`, or the surface's own `form_factor`)
//! keeps 32 / 12 / 14; a phone (derived below `md`, or set) gets the
//! density. One test in its own binary: the app default is process-global.

use std::collections::HashMap;

use eui_core::conditions::{set_default_form_factor, FormFactor};
use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::theme::Mode;
use eui_core::themes::builtin_theme;
use eui_core::types::NestedNode;
use serde_json::json;

/// (row height, title font size, title x) of a plain Row at `width`.
fn row(width: f32, own: Option<FormFactor>) -> (f32, f64, f32) {
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [
        {"id": "r", "component": "Row", "props": {"title": "r/selfhosted", "meta": "312 posts"}}
    ]}))
    .expect("tree");
    let mut s = Surface::new("t", SurfaceOptions { theme: Some(builtin_theme("neutral").expect("theme")), mode: Mode::Dark, ..SurfaceOptions::default() });
    assert!(s.set_nested(tree).issues.is_empty());
    if own.is_some() {
        s.set_form_factor(own);
    }
    s.set_viewport(width, 800.0, None);
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    let out = s.layout(&mut m);
    let frame = |id: &str| {
        let i = s.index_of(id).unwrap_or_else(|| panic!("no node {id}"));
        out.frames.iter().find(|f| f.index == i).copied().unwrap_or_else(|| panic!("{id} not drawn"))
    };
    let title = s.index_of("r.body.title").expect("title");
    let font = s.text_style(title).map(|t| t.font_size as f64).unwrap_or(0.0);
    (frame("r").h, font, frame("r.body.title").x)
}

#[test]
fn the_phone_density_follows_the_host_form_factor() {
    // No app default: derived from the width (a phone below md).
    assert_eq!(row(390.0, None), (44.0, 16.0, 16.0), "phone");
    // Wide: the desktop density (the row as tall as its 14/20 text needs
    // under the fixed measure, never the 44 floor; 12 inset).
    let wide = row(1024.0, None);
    assert_eq!((wide.1, wide.2), (14.0, 12.0), "wide web");
    assert!(wide.0 < 44.0, "wide web: no 44 floor");
    // The surface's own form factor wins over the width.
    assert_eq!(row(400.0, Some(FormFactor::Wide)), wide, "a narrow desktop pane (host wide)");
    assert_eq!(row(1200.0, Some(FormFactor::Phone)), (44.0, 16.0, 16.0), "a phone frame on a desktop");
    // The desktop app's default (`ui::genui_wide_form_factor`): every
    // surface that names none is wide, however narrow.
    set_default_form_factor(Some(FormFactor::Wide));
    assert_eq!(row(400.0, None), wide, "a narrow IDE pane");
    assert_eq!(row(400.0, Some(FormFactor::Phone)), (44.0, 16.0, 16.0), "its phone frame still wins");
    set_default_form_factor(None);
    assert_eq!(row(400.0, None), (44.0, 16.0, 16.0), "unset again: derived");
}

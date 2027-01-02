//! #AOS-15: the accent the person picked (Settings › Themes): what marks
//! the active thing, a link and a chart's first line. Kept in the shell's
//! own file (`accent`, an id of [`ACCENTS`]); none = the theme's own. Hover,
//! buttons and text stay the theme's, so every tone reads on every ground.

use eui_core::theme::{Modes, ResolvedTheme};
use serde_json::{json, Value};

use crate::settings;

/// `(id, name, tone on a dark ground, tone on a light one)`.
pub const ACCENTS: [(&str, &str, &str, &str); 9] = [
    ("blue", "Blue", "#8ec5ff", "#1d5fb8"),
    ("teal", "Teal", "#5fd4c4", "#0b6e63"),
    ("green", "Green", "#7ddb8f", "#1f7034"),
    ("yellow", "Yellow", "#f0d264", "#7a5b00"),
    ("orange", "Orange", "#ffb46b", "#9a4a00"),
    ("red", "Red", "#ff9c9c", "#b3261e"),
    ("pink", "Pink", "#ffa3d1", "#a82a6e"),
    ("purple", "Purple", "#d2a8ff", "#7434b8"),
    ("grey", "Grey", "#c4c4cc", "#52525b"),
];

/// The tokens that take it.
const TOKENS: [&str; 3] = ["strokeActive", "chart1", "link"];

fn find(id: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    ACCENTS.iter().find(|a| a.0 == id)
}

/// The kept choice, `default` without one.
pub fn chosen() -> String {
    let shell = settings::shell_json();
    let id = shell.get("accent").and_then(Value::as_str).filter(|id| find(id).is_some());
    id.unwrap_or("default").to_string()
}

/// The Select's options.
pub fn options() -> Vec<Value> {
    std::iter::once(json!({"label": "Default", "value": "default"})).chain(ACCENTS.iter().map(|(id, name, ..)| json!({"label": name, "value": id}))).collect()
}

/// `theme` with the accent `id` in it; `default` = as it is.
pub fn over(theme: &mut ResolvedTheme, id: &str) {
    let Some((_, _, dark, light)) = find(id) else { return };
    let set = |modes: &mut Modes| {
        for token in TOKENS {
            for (mode, tone) in [(&mut modes.dark, dark), (&mut modes.light, light)] {
                if let Some(value) = mode.color.get_mut(token) {
                    *value = tone.to_string();
                }
            }
        }
    };
    set(&mut theme.modes);
}

/// Keeps `id` for the shell and tells the apps (the portal's
/// `accent-color`; the theme's own is no accent to them).
pub fn keep(id: &str) -> Result<(), String> {
    if id != "default" && find(id).is_none() {
        return Err(format!("{id}: no such accent"));
    }
    let before = chosen();
    settings::try_persist_shell(json!({"accent": id}))?;
    settings::persist_portal_appearance("accent", find(id).map(|a| toml::Value::String(a.2.into()))).inspect_err(|_| settings::persist_shell(json!({"accent": before})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: &str) -> f64 {
        let part = |i: usize| {
            let c = u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f64 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// A link reads as text on every ground of the shell, the hover fill too.
    #[test]
    fn every_accent_reads() {
        for (id, _, dark, light) in ACCENTS {
            assert!(contrast(dark, "#303035") >= 4.5, "{id} dark {}", contrast(dark, "#303035"));
            assert!(contrast(light, "#ebebeb") >= 4.5, "{id} light {}", contrast(light, "#ebebeb"));
        }
    }

    #[test]
    fn an_accent_changes_its_tokens_alone() {
        let base = (*uicore_docs::factory_theme()).clone();
        let mut theme = base.clone();
        over(&mut theme, "teal");
        assert_eq!(theme.modes.dark.color["strokeActive"], "#5fd4c4");
        for (token, value) in &base.modes.dark.color {
            assert_eq!(theme.modes.dark.color[token] != *value, TOKENS.contains(&token.as_str()), "{token}");
        }
        let mut same = base.clone();
        over(&mut same, "default");
        assert_eq!(same, base);
    }
}

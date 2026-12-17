//! Embedded assets: the pictures in `ui/`, the app's fonts and its Lucide
//! icons (`packages/icons`, named by concept).

use std::{borrow::Cow, collections::HashMap, sync::OnceLock};

use gpui::{AssetSource, Result, SharedString};

#[derive(rust_embed::RustEmbed)]
#[folder = "../../assets"]
#[include = "fonts/**/*.ttf"]
#[include = "icons/**/*.svg"]
struct Shared;

#[derive(rust_embed::RustEmbed)]
#[folder = "ui"]
#[include = "*.svg"]
struct Pictures;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Shared::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Shared::iter().filter(|p| p.starts_with(path)).map(|p| SharedString::from(p.to_string())).collect())
    }
}

pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    Shared::iter().filter(|p| p.ends_with(".ttf")).filter_map(|p| Shared::get(&p).map(|file| file.data)).collect()
}

/// `ui/<name>.svg` as a data URL.
pub fn picture(name: &str) -> Option<String> {
    let svg = Pictures::get(&format!("{name}.svg"))?;
    let mut url = String::from("data:image/svg+xml,");
    for &byte in svg.data.iter() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    Some(url)
}

/// The asset path of an icon named by concept or by Lucide name.
pub fn icon_path(name: &str) -> Option<SharedString> {
    static CONCEPTS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let concepts = CONCEPTS.get_or_init(|| {
        let icons: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/icons/icons.json")).unwrap_or_default();
        let named = icons["semantic"].as_object().cloned().unwrap_or_default();
        named.into_iter().filter_map(|(concept, icon)| Some((concept, icon.as_str()?.to_string()))).collect()
    });
    let path = format!("icons/{}.svg", concepts.get(name).map_or(name, String::as_str));
    Shared::get(&path).is_some().then(|| SharedString::from(path))
}

/// The tray glyph as straight RGBA, `size` px square. Windows' taskbar may be
/// light: there the white face gets a dark plate.
pub fn tray_icon(size: u32) -> Option<Vec<u8>> {
    let svg = String::from_utf8(Pictures::get("tray.svg")?.data.into_owned()).ok()?;
    let svg = if cfg!(target_os = "windows") {
        svg.replacen("<g ", "<rect width=\"20\" height=\"20\" rx=\"5\" fill=\"#121418\"/><g ", 1)
    } else {
        svg
    };
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(
        pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let c = pixel.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    )
}

//! The tray glyph, rasterized.

/// The tray glyph as straight RGBA, `size` px square. Windows' taskbar may be
/// light: there the white face gets a dark plate.
pub fn tray_icon(size: u32) -> Option<Vec<u8>> {
    let svg = include_str!("../ui/tray.svg");
    let svg = if cfg!(target_os = "windows") {
        svg.replacen("<g ", "<rect width=\"20\" height=\"20\" rx=\"5\" fill=\"#121418\"/><g ", 1)
    } else {
        svg.to_string()
    };
    rasterize(&svg, size)
}

/// A square SVG as straight RGBA, `size` px square.
pub fn rasterize(svg: &str, size: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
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

//! #EDE-310: what a space with no window shows, in its captures and so in
//! its live view: the person's ground, dimmed, never a black screen. The
//! ground is the configured background (what the person's output clears
//! to) with the ground document's panel (`ground.express`, the muted fill
//! inside a hairline, [`INSET`] from the edges; a space has no taskbar),
//! here at half its strength over the background, and a calm [`LABEL`]
//! centred on it. Its elements keep their ids, so the damage tracker sees
//! it once when it appears and once when the first window covers it.

use std::cell::RefCell;

use smithay::{
    backend::renderer::{
        element::{solid::SolidColorRenderElement, Id, Kind},
        utils::CommitCounter,
        ImportMem, Renderer,
    },
    utils::{Physical, Rectangle, Transform},
};

use crate::motion::Piece;
use crate::text::{self, colour, Canvas};

/// The label an empty space shows.
pub const LABEL: &str = "Idle";
/// The panel's margin from the space's edges (the ground's 10 px).
pub const INSET: i32 = 10;
/// The label's text size in px (a space is at scale 1).
const LABEL_SIZE: f32 = 18.0;
/// The ground's panel fill (`muted`) and its hairline over the
/// background, at these shares of their full strength: dimmed.
const PANEL: f32 = 0.5;
const HAIRLINE: f32 = 0.9;
/// sRGB of the ground's panel fill (`$color.muted`) and hairline.
const MUTED: [u8; 4] = colour::SECONDARY;
const BORDER: [u8; 4] = colour::BORDER_ON_CARD;

thread_local! {
    /// The panel's, the hairline's and the label's ids: the same on every
    /// call, so an unchanged ground is no damage.
    static IDS: RefCell<Option<[Id; 3]>> = const { RefCell::new(None) };
}

fn ids() -> [Id; 3] {
    IDS.with(|ids| ids.borrow_mut().get_or_insert_with(|| [Id::new(), Id::new(), Id::new()]).clone())
}

/// `over` blended toward `colour` (sRGB bytes) at `share`.
fn mix(over: [f32; 4], colour: [u8; 4], share: f32) -> [f32; 4] {
    let c = |i: usize| over[i] + (colour[i] as f32 / 255.0 - over[i]) * share;
    [c(0), c(1), c(2), 1.0]
}

/// The dimmed panel's fill over `background`.
pub fn panel_colour(background: [f32; 4]) -> [f32; 4] {
    mix(background, MUTED, PANEL)
}

/// The dimmed panel's hairline over `background`.
pub fn hairline_colour(background: [f32; 4]) -> [f32; 4] {
    mix(background, BORDER, HAIRLINE)
}

/// The panel's box in a space `(w, h)` px big; `None` for one too small.
pub fn panel_box((w, h): (i32, i32)) -> Option<Rectangle<i32, Physical>> {
    let (pw, ph) = (w - 2 * INSET, h - 2 * INSET);
    (pw > 2 && ph > 2).then(|| Rectangle::new((INSET, INSET).into(), (pw, ph).into()))
}

/// The panel, front to back: its fill, then its hairline under it (the
/// fill inset by one pixel).
pub fn solids(size: (i32, i32), background: [f32; 4]) -> Vec<SolidColorRenderElement> {
    let Some(panel) = panel_box(size) else { return Vec::new() };
    let [fill_id, line_id, _] = ids();
    let fill = Rectangle::new(panel.loc + smithay::utils::Point::from((1, 1)), (panel.size.w - 2, panel.size.h - 2).into());
    vec![
        SolidColorRenderElement::new(fill_id, fill, CommitCounter::default(), panel_colour(background), Kind::Unspecified),
        SolidColorRenderElement::new(line_id, panel, CommitCounter::default(), hairline_colour(background), Kind::Unspecified),
    ]
}

/// The label drawn on a transparent canvas: its size and pixels.
pub fn label_canvas() -> Canvas {
    let pad = 2.0;
    let width = (text::measure(LABEL, LABEL_SIZE) + 2.0 * pad).ceil() as u32;
    let height = (LABEL_SIZE * 1.5).ceil() as u32;
    let mut canvas = Canvas::new(width, height);
    let baseline = (height as f32 - LABEL_SIZE) / 2.0 + text::ascent(LABEL_SIZE);
    text::draw(&mut canvas, pad, baseline, LABEL, LABEL_SIZE, colour::MUTED_FOREGROUND);
    canvas
}

/// The label centred in a space `size` px big; `None` when it cannot be
/// imported (the panel still shows).
pub fn label<R>(renderer: &mut R, (w, h): (i32, i32)) -> Option<Piece<R::TextureId>>
where
    R: Renderer + ImportMem,
    R::TextureId: Clone + 'static,
{
    panel_box((w, h))?;
    let canvas = label_canvas();
    let (cw, ch) = (canvas.width as i32, canvas.height as i32);
    if cw > w || ch > h {
        return None;
    }
    let texture = renderer.import_memory(&canvas.premultiplied(), smithay::backend::allocator::Fourcc::Abgr8888, (cw, ch).into(), false).ok()?;
    let dst = Rectangle::new(((w - cw) / 2, (h - ch) / 2).into(), (cw, ch).into());
    let [_, _, id] = ids();
    Some(Piece { id, context: renderer.context_id(), src: Rectangle::from_size((cw as f64, ch as f64).into()), texture, dst, transform: Transform::Normal, alpha: 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dimmed panel stands off the factory background, never black,
    /// and stays below the ground's full panel fill.
    #[test]
    fn the_dimmed_panel_is_between_the_background_and_the_grounds_panel() {
        let background = [10.0 / 255.0, 10.0 / 255.0, 10.0 / 255.0, 1.0];
        let fill = panel_colour(background);
        assert!(fill[0] > background[0] + 0.03 && fill[0] < MUTED[0] as f32 / 255.0, "{fill:?}");
        assert_eq!(fill[3], 1.0);
        let line = hairline_colour(background);
        assert!(line[0] > fill[0], "the hairline shows against the fill");
        assert_eq!(panel_box((640, 480)), Some(Rectangle::new((10, 10).into(), (620, 460).into())));
        assert_eq!(panel_box((20, 20)), None);
        assert_eq!(solids((640, 480), background).len(), 2);
        let canvas = label_canvas();
        assert!(canvas.width > 20 && canvas.data.chunks_exact(4).any(|p| p[3] > 128), "the label has ink");
    }
}

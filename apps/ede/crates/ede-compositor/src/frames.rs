//! Server-side window frames (#EDE-16, Tier A): a title bar the compositor
//! draws itself above every window that asks for server-side decorations
//! (xdg-decoration) or is an X11 window without its own (Motif hints), so
//! apps without client-side decorations still have a title, the IDE's
//! window controls (minimize, maximize or restore, close), a draggable bar
//! and resizable edges. One rule (#EDE-65): every toplevel has exactly one
//! title bar. A client that draws its own (GTK 4 and libadwaita without
//! xdg-decoration, gpui's client-side windows asking `client_side`) keeps
//! it; one that asks for or leaves the choice to us gets this one. No gpui,
//! colour tokens only ([`crate::text::colour`]), never agent-editable.
//! Behaviour follows Cinnamon's (double-click maximizes, the frame stays
//! when maximized, none when fullscreen); no code is shared with it.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use smithay::{
    backend::renderer::{ImportMem, Renderer},
    desktop::Window,
    utils::{Logical, Point, Rectangle},
};

use crate::{
    grabs::resize::ResizeEdge,
    state::{window_state, Ede},
    text::{self, colour, Canvas, TextureCache},
};

/// The title bar's height in logical px.
pub const HEIGHT: i32 = 36;
/// The invisible resize band around a decorated window.
pub const EDGE: i32 = 6;
/// The widest bar drawn, in logical px (#EDE-103): a client's absurd
/// width never sizes the canvas; a wider window's bar ends here, and its
/// buttons with it ([`Ede::frame_under`] reads the same width).
pub const MAX_WIDTH: i32 = 8192;
const BUTTON: i32 = 28;
pub(crate) const RADIUS: f32 = 10.0;
/// #AOS-8: the pill behind the button under the pointer.
const HOVER: i32 = 24;
const HOVER_RADIUS: f32 = 6.0;
const TITLE_SIZE: f32 = 14.0;

/// #EDE-297: a frame button's tooltip waits this long under a still
/// pointer (Cinnamon's), and opens at once on a neighbour while one showed
/// [`TIP_SKIP`] ago or less.
pub const TIP_DELAY: Duration = Duration::from_millis(500);
pub const TIP_SKIP: Duration = Duration::from_millis(300);
const TIP_HEIGHT: i32 = 26;
const TIP_SIZE: f32 = 12.0;

/// #EDE-297: the frame buttons' tooltip: which button the pointer rests on
/// (`K`: the window and its button) since when, and when a shown one last
/// went. Pure over the clock, so its timing is testable.
pub struct FrameTip<K> {
    hover: Option<(K, Instant)>,
    last_hidden: Option<Instant>,
    pub(crate) cache: RefCell<TextureCache>,
}

impl<K> Default for FrameTip<K> {
    fn default() -> Self {
        Self { hover: None, last_hidden: None, cache: RefCell::default() }
    }
}

impl<K: PartialEq> FrameTip<K> {
    /// The pointer is on `key` (or on no button) at `now`. `Some(wait)` = a
    /// new button: its tooltip is due in `wait` (zero between neighbours).
    pub fn hover(&mut self, key: Option<K>, now: Instant) -> Option<Duration> {
        if self.hover.as_ref().map(|(k, _)| k) == key.as_ref() {
            return None;
        }
        let shown = self.shown(now);
        if shown {
            self.last_hidden = Some(now);
        }
        self.hover = None;
        let key = key?;
        let warm = shown || self.last_hidden.is_some_and(|t| now.saturating_duration_since(t) < TIP_SKIP);
        let since = if warm { now.checked_sub(TIP_DELAY).unwrap_or(now) } else { now };
        self.hover = Some((key, since));
        Some(if warm { Duration::ZERO } else { TIP_DELAY })
    }

    pub fn clear(&mut self, now: Instant) -> bool {
        let was = self.hover.is_some();
        let _ = self.hover(None, now);
        was
    }

    /// Is a tooltip showing at `now`?
    pub fn shown(&self, now: Instant) -> bool {
        self.hover.as_ref().is_some_and(|(_, since)| now.saturating_duration_since(*since) >= TIP_DELAY)
    }

    pub fn key(&self) -> Option<&K> {
        self.hover.as_ref().map(|(k, _)| k)
    }
}

/// #EDE-297: what a frame button's tooltip says.
pub fn tip_label(hit: Hit, maximized: bool) -> Option<&'static str> {
    match hit {
        Hit::Close => Some("Close"),
        Hit::Maximize if maximized => Some("Restore"),
        Hit::Maximize => Some("Maximize"),
        Hit::Minimize => Some("Minimize"),
        Hit::Title | Hit::Edge(_) => None,
    }
}

/// What is under the pointer on a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Title,
    Close,
    Maximize,
    Minimize,
    Edge(ResizeEdge),
}


impl Ede {
    /// Does `window` get a compositor-drawn frame?
    pub fn is_decorated(&self, window: &Window) -> bool {
        let st = window_state(window);
        st.decorated && st.fullscreen.is_none()
    }

    pub fn frame_height(&self, window: &Window) -> i32 {
        if self.is_decorated(window) {
            HEIGHT
        } else {
            0
        }
    }

    /// The title bar's rectangle in space coordinates.
    pub fn frame_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        if !self.is_decorated(window) {
            return None;
        }
        let geo = self.desk.space.element_geometry(window)?;
        Some(Rectangle::new((geo.loc.x, geo.loc.y - HEIGHT).into(), (geo.size.w, HEIGHT).into()))
    }

    /// The window's rectangle with its frame (what tiling fills).
    pub fn framed_geometry(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        let geo = self.desk.space.element_geometry(window)?;
        let fh = self.frame_height(window);
        Some(Rectangle::new((geo.loc.x, geo.loc.y - fh).into(), (geo.size.w, geo.size.h + fh).into()))
    }

    /// The decorated window and the frame part under `pos`, topmost first.
    /// `None` where the shell draws a layer above the windows: a press on
    /// a toast or the start menu is never the bar's under it (#EDE-119).
    pub fn frame_under(&self, pos: Point<f64, Logical>) -> Option<(Window, Hit)> {
        if self.layer_above_windows(pos) {
            return None;
        }
        self.window_frame_under(pos)
    }

    /// As [`Ede::frame_under`] among the windows alone, for a caller that
    /// has looked at the layers above them itself (and may hold their map).
    pub(crate) fn window_frame_under(&self, pos: Point<f64, Logical>) -> Option<(Window, Hit)> {
        if self.is_locked() {
            return None;
        }
        let p: Point<i32, Logical> = (pos.x.floor() as i32, pos.y.floor() as i32).into();
        for w in self.desk.space.elements().rev() {
            if !self.is_decorated(w) {
                // A window without our frame above a decorated one takes
                // the press itself.
                if self.desk.space.element_geometry(w).is_some_and(|g| g.contains(p)) {
                    return None;
                }
                continue;
            }
            let Some(framed) = self.framed_geometry(w) else { continue };
            let bar = Rectangle::new(framed.loc, (framed.size.w.min(MAX_WIDTH), HEIGHT).into());
            if bar.contains(p) {
                return Some((w.clone(), bar_hit(bar.loc.x + bar.size.w - p.x)));
            }
            let mut band = framed;
            band.loc -= (EDGE, EDGE).into();
            band.size += (2 * EDGE, 2 * EDGE).into();
            if band.contains(p) && !framed.contains(p) && window_state(w).tile.is_none() {
                let mut edges = ResizeEdge::empty();
                if p.x < framed.loc.x {
                    edges |= ResizeEdge::LEFT;
                }
                if p.x >= framed.loc.x + framed.size.w {
                    edges |= ResizeEdge::RIGHT;
                }
                if p.y < framed.loc.y {
                    edges |= ResizeEdge::TOP;
                }
                if p.y >= framed.loc.y + framed.size.h {
                    edges |= ResizeEdge::BOTTOM;
                }
                return Some((w.clone(), Hit::Edge(edges)));
            }
            // Inside the window itself: its own surface takes it.
            if framed.contains(p) {
                return None;
            }
        }
        None
    }

    /// The frame's render element at `loc` (output-local, logical), if any.
    pub fn frame_elements<R>(&self, renderer: &mut R, window: &Window, loc: Point<i32, Logical>, scale: f64, focused: bool, redact: bool) -> Vec<crate::motion::Piece<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if !self.is_decorated(window) {
            return vec![];
        }
        let width = window.geometry().size.w.min(MAX_WIDTH);
        if width <= 0 {
            return vec![];
        }
        let title = if redact { String::new() } else { crate::ipc::window_title_of(window) };
        let cache = window.user_data().get_or_insert(|| RefCell::new(TextureCache::default()));
        let maximized = window_state(window).tile == Some(crate::layout::Tile::Maximized);
        let hover = self.frame_hover(window);
        let pressed = hover.is_some_and(|hit| self.desk.frame_press.as_ref().is_some_and(|(w, on)| w == window && *on == hit));
        let key = text::key_of(&(&title, width, focused, maximized, hover.map(button_index), pressed, scale.to_bits()));
        let bar_top: Point<i32, Logical> = (loc.x, loc.y - HEIGHT).into();
        let at = bar_top.to_f64().to_physical(scale);
        let element = cache.borrow_mut().element(renderer, key, (width, HEIGHT).into(), at, scale, || draw_bar(&title, width, focused, maximized, hover, pressed, scale));
        element.into_iter().collect()
    }

    /// #AOS-8: the button of `window`'s frame the pointer is on: the
    /// tooltip's own target, highlighted without its wait. A sealed prompt
    /// clears that target as it maps ([`Self::frame_tip_hide_under_prompt`]);
    /// [`Self::frame_tip_blocked`] must not be asked here, it takes the layer
    /// map the renderer holds while it draws the windows.
    fn frame_hover(&self, window: &Window) -> Option<Hit> {
        let (_, hit) = self.frame_tip.key().filter(|(w, _)| w == window)?;
        (!self.is_locked() && !self.secret_prompt_up()).then_some(*hit)
    }
}

impl Ede {
    /// #EDE-297: the pointer moved to `pos`: the frame button under it (if
    /// any) starts its tooltip's wait; a redraw comes when it is due.
    pub fn frame_tip_track(&mut self, pos: Point<f64, Logical>) {
        // #EDE-213: no tooltip while a sealed surface is up.
        let under = if self.frame_tip_blocked() { None } else { self.frame_under(pos) };
        let under = under.filter(|(w, hit)| tip_label(*hit, window_state(w).tile == Some(crate::layout::Tile::Maximized)).is_some());
        let had = self.frame_tip.key().is_some();
        match self.frame_tip.hover(under, Instant::now()) {
            Some(wait) => {
                self.render_hint = true;
                if !wait.is_zero() {
                    let _ = self.loop_handle.insert_source(smithay::reexports::calloop::timer::Timer::from_duration(wait + Duration::from_millis(10)), |_, _, ede| {
                        ede.render_hint = true;
                        smithay::reexports::calloop::timer::TimeoutAction::Drop
                    });
                }
            }
            None if had && self.frame_tip.key().is_none() => self.render_hint = true,
            None => {}
        }
    }

    /// #EDE-213: the lock or a sealed prompt (polkit, consent, the share
    /// chooser, a secret prompt) is up: nothing of the frames' chrome is
    /// drawn over it, so no frame tooltip shows, and a shown one goes.
    pub(crate) fn frame_tip_blocked(&self) -> bool {
        self.is_locked()
            || self.secret_prompt_up()
            || self.desk.space.outputs().any(|o| {
                let map = smithay::desktop::layer_map_for_output(o);
                let sealed = map.layers().any(|l| crate::sealed::layer_origin(l).sealed);
                sealed
            })
    }

    /// #EDE-213: a sealed surface came up under a shown (or waiting)
    /// tooltip: it goes, and comes back only on the pointer's next move
    /// over a button once the prompt is gone.
    pub(crate) fn frame_tip_hide_under_prompt(&mut self) {
        if self.frame_tip.key().is_some() && self.frame_tip_blocked() {
            self.frame_tip.clear(Instant::now());
        }
    }

    /// #EDE-297: the showing tooltip of a frame button, below the button on
    /// `output` (output-local).
    pub fn frame_tip_elements<R>(&self, renderer: &mut R, output: &smithay::output::Output) -> Vec<crate::motion::Piece<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if !self.frame_tip.shown(Instant::now()) || self.frame_tip_blocked() {
            return vec![];
        }
        let Some((window, hit)) = self.frame_tip.key().cloned() else { return vec![] };
        let Some(label) = tip_label(hit, window_state(&window).tile == Some(crate::layout::Tile::Maximized)) else { return vec![] };
        let (Some(bar), Some(out)) = (self.frame_rect(&window), self.desk.space.output_geometry(output)) else { return vec![] };
        let index = button_index(hit);
        let right = bar.loc.x + bar.size.w.min(MAX_WIDTH) - 4 - BUTTON * index;
        let centre = right - BUTTON / 2;
        let scale = output.current_scale().fractional_scale();
        let width = (text::measure(label, TIP_SIZE) + 20.0).ceil() as i32;
        let mut x = centre - width / 2;
        x = x.min(out.loc.x + out.size.w - width - 4).max(out.loc.x + 4);
        let y = bar.loc.y + HEIGHT + 4;
        if !out.overlaps(Rectangle::new((x, y).into(), (width, TIP_HEIGHT).into())) {
            return vec![];
        }
        let at: Point<i32, Logical> = (x - out.loc.x, y - out.loc.y).into();
        let element = self.frame_tip.cache.borrow_mut().element(renderer, text::key_of(&(label, scale.to_bits())), (width, TIP_HEIGHT).into(), at.to_f64().to_physical(scale), scale, || draw_tip(label, width, scale));
        element.into_iter().collect()
    }
}

/// A tooltip: the label on the secondary surface, a hairline round it.
fn draw_tip(label: &str, width: i32, scale: f64) -> Canvas {
    let s = scale.max(0.5) as f32;
    let (w, h) = (((width as f32) * s).round() as u32, ((TIP_HEIGHT as f32) * s).round() as u32);
    let mut c = Canvas::new(w.max(1), h.max(1));
    c.fill_rect(0, 0, w as i32, h as i32, colour::BORDER_ON_CARD);
    c.fill_rect(1, 1, w as i32 - 2, h as i32 - 2, colour::SECONDARY);
    let size = TIP_SIZE * s;
    let tw = text::measure(label, size);
    text::draw(&mut c, (w as f32 - tw) / 2.0, h as f32 / 2.0 + text::ascent(size) / 2.0 - 1.0 * s, label, size, colour::FOREGROUND);
    c
}

/// A button's place, counted from the bar's right edge.
fn button_index(hit: Hit) -> i32 {
    match hit {
        Hit::Close => 0,
        Hit::Maximize => 1,
        _ => 2,
    }
}

/// The button under a press `from_right` px left of the bar's right edge.
fn bar_hit(from_right: i32) -> Hit {
    match (from_right - 4).max(0) / BUTTON {
        0 => Hit::Close,
        1 => Hit::Maximize,
        2 => Hit::Minimize,
        _ => Hit::Title,
    }
}

/// The bar: card background with rounded top corners, a hairline below,
/// the title (foreground when focused, muted when not) and the IDE's
/// window controls from the right: close, maximize (restore when
/// maximized), minimize. The one under the pointer (`hover`) stands on a
/// muted pill, close on the destructive one, as genUI's buttons do.
fn draw_bar(title: &str, width: i32, focused: bool, maximized: bool, hover: Option<Hit>, pressed: bool, scale: f64) -> Canvas {
    let s = scale.max(0.5) as f32;
    let width = width.min(MAX_WIDTH);
    let (w, h) = (((width as f32) * s).round() as u32, ((HEIGHT as f32) * s).round() as u32);
    let mut c = Canvas::new(w.max(1), h.max(1));
    c.fill_rounded_top(w as i32, h as i32, RADIUS * s, colour::CARD);
    c.fill_rect(0, h as i32 - 1, w as i32, 1, colour::BORDER_ON_CARD);
    let fg = if focused { colour::FOREGROUND } else { colour::MUTED_FOREGROUND };
    // Buttons from the right: close, maximize, minimize.
    let btn = BUTTON as f32 * s;
    let close_x = w as f32 - btn - 4.0 * s;
    let max_x = close_x - btn;
    let min_x = max_x - btn;
    let cy = h as f32 / 2.0;
    let glyph = 4.5 * s;
    let thick = 1.5 * s;
    if let Some(hit) = hover {
        let pill = HOVER as f32 * s;
        let centre = close_x + btn / 2.0 - btn * button_index(hit) as f32;
        let tone = if hit == Hit::Close { colour::DESTRUCTIVE_ON_CARD } else { colour::SECONDARY };
        // Held down: 12 % darker.
        let tone = if pressed { [tone[0], tone[1], tone[2]].map(|v| (v as u32 * 88 / 100) as u8) } else { [tone[0], tone[1], tone[2]] };
        c.fill_rounded(centre - pill / 2.0, cy - pill / 2.0, pill, pill, HOVER_RADIUS * s, [tone[0], tone[1], tone[2], 255]);
    }
    let of = |hit: Hit| if hover == Some(hit) { colour::FOREGROUND } else { fg };
    let (close_fg, max_fg, min_fg) = (of(Hit::Close), of(Hit::Maximize), of(Hit::Minimize));
    let cx = close_x + btn / 2.0;
    c.line(cx - glyph, cy - glyph, cx + glyph, cy + glyph, thick, close_fg);
    c.line(cx - glyph, cy + glyph, cx + glyph, cy - glyph, thick, close_fg);
    let mx = max_x + btn / 2.0;
    let square = |c: &mut Canvas, x: f32, y: f32, r: f32| {
        c.line(x - r, y - r, x + r, y - r, thick, max_fg);
        c.line(x + r, y - r, x + r, y + r, thick, max_fg);
        c.line(x + r, y + r, x - r, y + r, thick, max_fg);
        c.line(x - r, y + r, x - r, y - r, thick, max_fg);
    };
    if maximized {
        // Restore: two offset squares, the back one showing its top-right.
        let r = glyph * 0.8;
        let d = glyph * 0.4;
        c.line(mx - r + d, cy - r - d, mx + r + d, cy - r - d, thick, max_fg);
        c.line(mx + r + d, cy - r - d, mx + r + d, cy + r - d, thick, max_fg);
        square(&mut c, mx - d, cy + d, r);
    } else {
        square(&mut c, mx, cy, glyph);
    }
    let nx = min_x + btn / 2.0;
    c.line(nx - glyph, cy, nx + glyph, cy, thick, min_fg);
    // The title, centred in what the buttons leave.
    let size = TITLE_SIZE * s;
    let avail = (min_x - 12.0 * s * 2.0).max(0.0);
    let fitted = text::fit(title, size, avail);
    let tw = text::measure(&fitted, size);
    let x = ((min_x - tw) / 2.0).max(12.0 * s);
    let baseline = cy + text::ascent(size) / 2.0 - 1.0 * s;
    text::draw(&mut c, x, baseline, &fitted, size, fg);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_draws_at_any_scale() {
        for scale in [1.0, 1.5, 2.0] {
            for maximized in [false, true] {
                let c = draw_bar("Terminal", 400, true, maximized, None, false, scale);
                assert_eq!(c.height as f64, (HEIGHT as f64 * scale).round());
            }
        }
        let _ = draw_bar("", 1, false, false, Some(Hit::Close), true, 1.0);
    }

    /// #AOS-8: the button under the pointer stands on its pill, the others
    /// and the bar around them stay as they were.
    #[test]
    fn the_hovered_button_alone_is_highlighted() {
        // Inside a button's pill, clear of its glyph.
        let at = |c: &Canvas, hit: Hit| {
            let (x, y) = (400 - 4 - BUTTON * button_index(hit) - BUTTON / 2 - 8, HEIGHT / 2 - 7);
            let i = ((y * 400 + x) * 4) as usize;
            [c.data[i], c.data[i + 1], c.data[i + 2], c.data[i + 3]]
        };
        for hovered in [Hit::Close, Hit::Maximize, Hit::Minimize] {
            let c = draw_bar("", 400, false, false, Some(hovered), false, 1.0);
            for hit in [Hit::Close, Hit::Maximize, Hit::Minimize] {
                let want = match hit {
                    _ if hit != hovered => colour::CARD,
                    Hit::Close => colour::DESTRUCTIVE_ON_CARD,
                    _ => colour::SECONDARY,
                };
                assert_eq!(at(&c, hit), want, "{hit:?} while {hovered:?} is hovered");
            }
        }
    }

    /// #EDE-103: a client's absurd width (a viewport's destination) never
    /// sizes the bar's canvas past what can be shown.
    #[test]
    fn an_absurd_window_width_draws_a_bounded_bar() {
        for width in [5_000_000, 29_826_162, i32::MAX] {
            let c = draw_bar("", width, false, false, None, false, 2.0);
            assert!(c.width as usize * c.height as usize * 4 == c.data.len() && c.data.len() <= 64 << 20, "{width}: {}x{}", c.width, c.height);
        }
        assert!(Canvas::new(u32::MAX, u32::MAX).data.is_empty(), "a size past the address space is an empty canvas");
    }

    /// #EDE-297: a frame button's tooltip waits 500 ms, then a neighbour's
    /// opens at once, and the wait is back after a pause off the buttons.
    #[test]
    fn a_frame_buttons_tooltip_waits_then_neighbours_are_instant() {
        let t0 = Instant::now();
        let mut tip = FrameTip::<u8>::default();
        assert_eq!(tip.hover(Some(1), t0), Some(TIP_DELAY), "the first one waits");
        assert!(!tip.shown(t0 + Duration::from_millis(400)));
        assert!(tip.shown(t0 + TIP_DELAY));
        assert_eq!(tip.hover(Some(1), t0 + TIP_DELAY), None, "the same button: nothing new");
        let t1 = t0 + Duration::from_millis(700);
        assert_eq!(tip.hover(Some(2), t1), Some(Duration::ZERO), "the neighbour at once");
        assert!(tip.shown(t1));
        let t2 = t1 + Duration::from_millis(100);
        assert!(tip.clear(t2));
        assert!(!tip.shown(t2));
        assert_eq!(tip.hover(Some(3), t2 + Duration::from_millis(100)), Some(Duration::ZERO), "back within the skip window");
        assert!(tip.clear(t2 + Duration::from_millis(150)));
        assert_eq!(tip.hover(Some(1), t2 + Duration::from_secs(2)), Some(TIP_DELAY), "cold again");
        assert_eq!(tip_label(Hit::Maximize, true), Some("Restore"));
        assert_eq!(tip_label(Hit::Title, false), None);
        assert_eq!(draw_tip("Minimize", 80, 2.0).height, (TIP_HEIGHT * 2) as u32);
    }

    #[test]
    fn the_controls_read_close_maximize_minimize_from_the_right() {
        assert_eq!(bar_hit(0), Hit::Close);
        assert_eq!(bar_hit(BUTTON + 3), Hit::Close);
        assert_eq!(bar_hit(BUTTON + 4), Hit::Maximize);
        assert_eq!(bar_hit(2 * BUTTON + 4), Hit::Minimize);
        assert_eq!(bar_hit(3 * BUTTON + 4), Hit::Title);
    }
}

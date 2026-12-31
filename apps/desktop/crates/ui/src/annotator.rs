//! #EXP-2740 ANNOTATE ×desktop (`fixtures/annotation.json` `$comment`; web
//! `packages/ui annotator.tsx`): a picture of a WAITING card opens in THE
//! viewer with an Annotate button; annotate mode draws pen, arrow, box and
//! numbered notes in four swatches over it (undo/redo, the notes list beside
//! the picture when wide, the editing note's row over the toolbar when
//! narrow), and Add to answer flattens the source at `flatten_size` with the
//! marks burned in (ONE drawing routine: [`annotation_svg`], the same SVG for
//! the live overlay and the PNG) into the card's answer strip as an
//! annotated entry ([`crate::answer_attachments::stage_annotation`]).
//! Marks are normalised 0…1 of the source (`domain::annotation`).

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use domain::annotation::{self as model, Mark, Point, ANNOTATION};
use gpui::{
    canvas, div, img, prelude::FluentBuilder as _, px, size, AnyElement, App, AppContext as _, Bounds, Entity,
    FocusHandle, Focusable, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    Render, RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use resvg::{tiny_skia, usvg};

use crate::icons::{registry, ExpIcon};
use crate::markdown::{ImageCache, ImageSlot};
use crate::native_dialog::{self, DialogContent, DialogSpec};

/// What Add to answer hands back: the flattened PNG and the marks as sent.
pub(crate) struct AnnotateResult {
    pub png: Vec<u8>,
    pub name: String,
    pub marks: Vec<Mark>,
    /// The source picture's pixels.
    pub width: f64,
    pub height: f64,
}

pub(crate) type OnAnnotated = Rc<dyn Fn(AnnotateResult, &mut Window, &mut App)>;

/// A viewer's annotate target (absent = no Annotate button).
#[derive(Clone)]
pub(crate) struct AnnotateTarget {
    /// The full-size source (`/api/attachments/<id>`): the cache key.
    pub url: String,
    /// The picture's label (the viewer's header, the PNG's name).
    pub label: Option<String>,
    /// The drawing to continue (a staged one reopened), else none.
    pub marks: Vec<Mark>,
    pub on_done: OnAnnotated,
}

/// A staged drawing of a card's strip (by strip key).
#[derive(Clone, Debug)]
pub(crate) struct StagedAnnotation {
    pub key: u64,
    pub source: model::Source,
    pub url: String,
    pub width: f64,
    pub height: f64,
    pub marks: Vec<Mark>,
}

/// The attachment id of a card picture (`/api/attachments/<uuid>`, any
/// origin, any query); `None` = not an attachment.
pub(crate) fn source_id(src: &str) -> Option<String> {
    let at = src.find("/api/attachments/")? + "/api/attachments/".len();
    let id: String = src[at..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == '-').collect();
    (id.len() == 36 && id.matches('-').count() == 4).then_some(id)
}

/// The file name stem of a drawing (web `annotated-<label | id8>`).
pub(crate) fn png_name(label: Option<&str>, id: &str) -> String {
    let stem = label.map(str::to_owned).unwrap_or_else(|| id.chars().take(8).collect());
    format!("annotated-{stem}.png")
}

// ---------------------------------------------------------------------------
// THE drawing (one SVG for the overlay and the PNG)
// ---------------------------------------------------------------------------

/// Inter SemiBold: the labels' face on every platform (web `600 Inter`).
static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf").to_vec());
    Arc::new(db)
});

fn options() -> usvg::Options<'static> {
    let mut options = usvg::Options::default();
    options.fontdb = FONTS.clone();
    options.font_family = "Inter".into();
    options
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A label's width in pixels at `font` px.
fn text_width(text: &str, font: f64) -> f64 {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20000" height="{h}"><text x="0" y="{font}" font-family="Inter" font-weight="600" font-size="{font}" xml:space="preserve">{text}</text></svg>"#,
        h = font * 2.,
        text = escape(text),
    );
    usvg::Tree::from_str(&svg, &options())
        .ok()
        .and_then(|tree| {
            tree.root().children().iter().find_map(|node| match node {
                usvg::Node::Text(text) => Some(f64::from(text.bounding_box().width())),
                _ => None,
            })
        })
        .unwrap_or(text.chars().count() as f64 * font * 0.56)
}

/// A note's label fitted to `max` px (`…` when cut) and its width.
fn fit_label(text: &str, font: f64, max: f64) -> (String, f64) {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let width = text_width(&flat, font);
    if width <= max {
        return (flat, width);
    }
    let chars: Vec<char> = flat.chars().collect();
    let (mut lo, mut hi) = (1usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = chars[..mid].iter().collect();
        if text_width(&format!("{}…", cut.trim_end()), font) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out = format!("{}…", chars[..lo.max(1)].iter().collect::<String>().trim_end());
    let width = text_width(&out, font);
    (out, width)
}

/// THE drawing of `marks` on a `width` × `height` picture (its pixels), as
/// SVG (web `drawAnnotation`).
pub(crate) fn annotation_svg(marks: &[Mark], width: f64, height: f64) -> String {
    let g = model::geometry(width, height);
    let at = |p: Point| [p[0] * width, p[1] * height];
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#);
    let stroke = |hex: &str| {
        format!(r#" fill="none" stroke="{hex}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round""#, g.stroke)
    };
    for mark in marks {
        match mark {
            Mark::Pen { color, points } => {
                let mut d = String::new();
                for (i, p) in points.iter().map(|p| at(*p)).enumerate() {
                    d.push_str(&format!("{}{:.2} {:.2} ", if i == 0 { "M" } else { "L" }, p[0], p[1]));
                }
                if points.len() == 1 {
                    let p = at(points[0]);
                    d.push_str(&format!("L{:.2} {:.2}", p[0] + 0.01, p[1]));
                }
                svg.push_str(&format!(r#"<path d="{d}"{}/>"#, stroke(&model::swatch(color).hex)));
            }
            Mark::Arrow { color, from, to } => {
                let (from, to) = (at(*from), at(*to));
                let [a, b] = model::arrow_head(from, to, g.head);
                svg.push_str(&format!(
                    r#"<path d="M{:.2} {:.2} L{:.2} {:.2} M{:.2} {:.2} L{:.2} {:.2} L{:.2} {:.2}"{}/>"#,
                    from[0], from[1], to[0], to[1], a[0], a[1], to[0], to[1], b[0], b[1],
                    stroke(&model::swatch(color).hex)
                ));
            }
            Mark::Box { color, from, to } => {
                let (from, to) = (at(*from), at(*to));
                svg.push_str(&format!(
                    r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}"{}/>"#,
                    from[0].min(to[0]),
                    from[1].min(to[1]),
                    (to[0] - from[0]).abs(),
                    (to[1] - from[1]).abs(),
                    stroke(&model::swatch(color).hex)
                ));
            }
            Mark::Note { .. } => {}
        }
    }
    let font = g.font;
    let text_attrs = format!(r#"font-family="Inter" font-weight="600" font-size="{font}" dominant-baseline="central""#);
    for mark in marks {
        let Mark::Note { color, n, at: pin_at, text } = mark else { continue };
        let s = model::swatch(color);
        let p = at(*pin_at);
        if !text.trim().is_empty() {
            let (label, label_w) = fit_label(text, font, ANNOTATION.limits.max_label_fraction * width);
            let rect = model::label_rect(p, (label_w, font), (width, height), g.pin, g.label_pad, g.label_gap);
            svg.push_str(&format!(
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{}" fill="{}"/><text x="{:.2}" y="{:.2}" fill="{}" {text_attrs} xml:space="preserve">{}</text>"#,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                g.label_radius,
                s.hex,
                rect.x + g.label_pad,
                rect.y + rect.height / 2.,
                s.on,
                escape(&label)
            ));
        }
        svg.push_str(&format!(
            r##"<circle cx="{:.2}" cy="{:.2}" r="{}" fill="{}" stroke="#ffffff" stroke-width="{}"/><text x="{:.2}" y="{:.2}" fill="{}" text-anchor="middle" {text_attrs}>{n}</text>"##,
            p[0],
            p[1],
            g.pin / 2.,
            s.hex,
            ANNOTATION.geometry.pin_ring,
            p[0],
            p[1] + 0.5,
            s.on
        ));
    }
    svg.push_str("</svg>");
    svg
}

/// The drawing rasterised at `out_w` × `out_h` (the SVG is in flattened
/// pixels `width` × `height`).
fn raster(marks: &[Mark], width: f64, height: f64, out_w: u32, out_h: u32) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(&annotation_svg(marks, width, height), &options()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(out_w.max(1), out_h.max(1))?;
    let transform = tiny_skia::Transform::from_scale(out_w as f32 / width as f32, out_h as f32 / height as f32);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}

/// Add to answer: the source (`encoded`) at its flattened size with the
/// marks on top, as a PNG (web `flattenAnnotation`).
pub(crate) fn flatten(encoded: &[u8], marks: &[Mark]) -> Result<(Vec<u8>, f64, f64), String> {
    let source = image::load_from_memory(encoded).map_err(|e| e.to_string())?.to_rgba8();
    let (sw, sh) = (f64::from(source.width()), f64::from(source.height()));
    let (fw, fh) = model::flatten_size(sw, sh);
    let (w, h) = (fw as u32, fh as u32);
    let base = if (w, h) == source.dimensions() {
        source
    } else {
        image::imageops::resize(&source, w, h, image::imageops::FilterType::Triangle)
    };
    let overlay = raster(marks, fw, fh, w, h).ok_or("raster failed")?;
    // Source-over in straight alpha (the source is opaque in practice).
    let mut out = base;
    for (dst, src) in out.pixels_mut().zip(overlay.pixels()) {
        let a = f32::from(src.alpha()) / 255.;
        if a == 0. {
            continue;
        }
        let c = src.demultiply();
        let blend = |s: u8, d: u8| (f32::from(s) * a + f32::from(d) * (1. - a)).round() as u8;
        let da = f32::from(dst.0[3]) / 255.;
        dst.0 = [blend(c.red(), dst.0[0]), blend(c.green(), dst.0[1]), blend(c.blue(), dst.0[2]), ((a + da * (1. - a)) * 255.).round() as u8];
    }
    let mut png = Vec::new();
    out.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((png, sw, sh))
}

fn to_bgra(pixmap: &tiny_skia::Pixmap) -> image::RgbaImage {
    let (w, h) = (pixmap.width(), pixmap.height());
    let mut out = vec![0u8; (w * h * 4) as usize];
    for (src, dst) in pixmap.pixels().iter().zip(out.chunks_exact_mut(4)) {
        if src.alpha() == 0 {
            continue;
        }
        let c = src.demultiply();
        dst.copy_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    image::RgbaImage::from_raw(w, h, out).expect("w × h × 4 bytes")
}

// ---------------------------------------------------------------------------
// Small pieces shared with the strip and the closed card
// ---------------------------------------------------------------------------

/// THE annotate badge on a staged / answered thumbnail (`layout.badge`).
pub(crate) fn badge(cx: &App) -> AnyElement {
    let edge = ANNOTATION.layout.badge;
    div()
        .absolute()
        .left(px(2.))
        .bottom(px(2.))
        .size(px(edge))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().background.opacity(0.85))
        .debug_selector(|| ANNOTATION.test_ids.badge.clone())
        .child(Icon::new(registry::ANNOTATE).with_size(px(12.)).text_color(cx.theme().foreground))
        .into_any_element()
}

fn hex(hex: &str) -> gpui::Hsla {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    gpui::rgb(value).into()
}

/// A note's pin in its swatch (the notes list, the note row, a closed card).
pub(crate) fn note_pin(n: u32, color: &str, edge: f32) -> AnyElement {
    let s = model::swatch(color);
    div()
        .flex_shrink_0()
        .size(px(edge))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(gpui::white())
        .bg(hex(&s.hex))
        .text_color(hex(&s.on))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(SharedString::from(n.to_string()))
        .into_any_element()
}

/// The notes of a drawing, read-only: pin + text per note (the strip and a
/// closed card, web `AnnotationNotes`).
pub(crate) fn notes_list(id: impl Into<SharedString>, marks: &[Mark], cx: &App) -> Option<AnyElement> {
    let notes: Vec<_> = marks
        .iter()
        .filter_map(|mark| match mark {
            Mark::Note { n, color, text, .. } if !text.trim().is_empty() => Some((*n, color.clone(), text.clone())),
            _ => None,
        })
        .collect();
    if notes.is_empty() {
        return None;
    }
    let muted = cx.theme().muted_foreground;
    let mut list = v_flex().id(id.into()).gap_1().min_w_0();
    for (n, color, text) in notes {
        list = list.child(
            h_flex()
                .gap_1p5()
                .min_w_0()
                .items_start()
                .child(note_pin(n, &color, 16.))
                .child(div().min_w_0().text_xs().text_color(muted).child(SharedString::from(text))),
        );
    }
    Some(list.into_any_element())
}

// ---------------------------------------------------------------------------
// Opening
// ---------------------------------------------------------------------------

/// Open annotate mode over `target` (an in-window dialog filling the window
/// less the gutter). `images` = the caller's cache (decoded bytes show at
/// once), `None` = a fresh one over the account's transport.
pub(crate) fn open(target: AnnotateTarget, images: Option<Entity<ImageCache>>, window: &mut Window, cx: &mut App) {
    let images = images.unwrap_or_else(|| {
        let transport = crate::queries::attachment_transport(cx);
        cx.new(|_| ImageCache::new(transport))
    });
    let viewport = window.viewport_size();
    let spec = DialogSpec::new(ANNOTATION.copy.annotate.clone(), size(viewport.width - px(32.), viewport.height - px(32.))).chromeless();
    native_dialog::open_dialog_window(window, cx, spec, move |window, cx| {
        let view = cx.new(|cx| Annotator::new(target, images, AnnotatorStart::default(), window, cx));
        let dirty = view.downgrade();
        DialogContent::new(view)
            .padless()
            // A drawing in progress never closes on Escape or the scrim:
            // Cancel asks first.
            .can_close(move |cx| dirty.upgrade().is_none_or(|view| !view.read(cx).dirty()))
    });
}

/// THE Annotate button of a viewer.
pub(crate) fn annotate_button(id: &'static str, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
    use crate::controls::WebControl as _;
    Button::new(id)
        .ghost()
        .web_xs()
        .icon(Icon::from(registry::ANNOTATE).text_color(cx.theme().muted_foreground))
        .label(ANNOTATION.copy.annotate.clone())
        .debug_selector(|| ANNOTATION.test_ids.annotate.clone())
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// The annotate view
// ---------------------------------------------------------------------------

/// The specimen's starting state (annotation.json `specimen`).
#[derive(Clone, Default)]
pub(crate) struct AnnotatorStart {
    pub tool: Option<String>,
    pub color: Option<String>,
    pub editing: Option<u32>,
}

struct Overlay {
    key: (u64, u32, u32),
    image: Arc<RenderImage>,
}

pub(crate) struct Annotator {
    target: AnnotateTarget,
    images: Entity<ImageCache>,
    marks: Vec<Mark>,
    undo: Vec<Vec<Mark>>,
    redo: Vec<Vec<Mark>>,
    draft: Option<Mark>,
    /// The pen's raw points (unquantised) while drawing.
    pen_points: Vec<Point>,
    tool: String,
    color: String,
    editing: Option<u32>,
    inputs: HashMap<u32, (Entity<InputState>, Subscription)>,
    /// The picture's box (window coordinates), from the last paint.
    picture: Rc<Cell<Bounds<Pixels>>>,
    /// The stage's box, from the last paint.
    stage: Rc<Cell<Bounds<Pixels>>>,
    overlay: Option<Overlay>,
    stale: Vec<Arc<RenderImage>>,
    busy: bool,
    focus_handle: FocusHandle,
    _images: Subscription,
}

impl Annotator {
    pub(crate) fn new(target: AnnotateTarget, images: Entity<ImageCache>, start: AnnotatorStart, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let observe = cx.observe(&images, |_, _, cx| cx.notify());
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        Self {
            marks: target.marks.clone(),
            target,
            images,
            undo: Vec::new(),
            redo: Vec::new(),
            draft: None,
            pen_points: Vec::new(),
            tool: start.tool.unwrap_or_else(|| ANNOTATION.tools[0].clone()),
            color: start.color.unwrap_or_else(|| ANNOTATION.swatches[0].name.clone()),
            editing: start.editing,
            inputs: HashMap::new(),
            picture: Rc::new(Cell::new(Bounds::default())),
            stage: Rc::new(Cell::new(Bounds::default())),
            overlay: None,
            stale: Vec::new(),
            busy: false,
            focus_handle,
            _images: observe,
        }
    }

    /// Something to lose (the marks differ from what it opened with).
    pub(crate) fn dirty(&self) -> bool {
        self.marks != self.target.marks
    }

    fn natural(&self, cx: &mut gpui::Context<Self>) -> (ImageSlot, Option<(f64, f64)>) {
        let url = self.target.url.clone();
        let slot = self.images.update(cx, |cache, cx| cache.slot(&url, cx));
        let natural = match &slot {
            ImageSlot::Ready(image) => image.decoded_size().map(|(w, h)| (f64::from(w), f64::from(h))),
            _ => None,
        };
        (slot, natural)
    }

    fn commit(&mut self, next: Vec<Mark>, cx: &mut gpui::Context<Self>) {
        self.undo.push(std::mem::replace(&mut self.marks, next));
        self.redo.clear();
        cx.notify();
    }

    fn undo(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.marks, previous));
            self.sync_inputs(window, cx);
            cx.notify();
        }
    }

    fn redo(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.marks, next));
            self.sync_inputs(window, cx);
            cx.notify();
        }
    }

    /// The fields follow the marks after an undo / redo / delete.
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let texts: HashMap<u32, String> = self
            .marks
            .iter()
            .filter_map(|m| if let Mark::Note { n, text, .. } = m { Some((*n, text.clone())) } else { None })
            .collect();
        self.inputs.retain(|n, _| texts.contains_key(n));
        for (n, (input, _)) in &self.inputs {
            if input.read(cx).value() != texts[n].as_str() {
                let text = texts[n].clone();
                input.update(cx, |state, cx| state.set_value(text, window, cx));
            }
        }
        if self.editing.is_some_and(|n| !texts.contains_key(&n)) {
            self.editing = None;
        }
    }

    fn input(&mut self, n: u32, window: &mut Window, cx: &mut gpui::Context<Self>) -> Entity<InputState> {
        if let Some((input, _)) = self.inputs.get(&n) {
            return input.clone();
        }
        let text = self
            .marks
            .iter()
            .find_map(|m| if let Mark::Note { n: k, text, .. } = m { (*k == n).then(|| text.clone()) } else { None })
            .unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ANNOTATION.copy.note_placeholder.clone()).default_value(text)
        });
        let subscription = cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let mut text = input.read(cx).value().to_string();
                if text.chars().count() > ANNOTATION.limits.max_note_chars {
                    text = text.chars().take(ANNOTATION.limits.max_note_chars).collect();
                    let clamped = text.clone();
                    input.update(cx, |state, cx| state.set_value(clamped, window, cx));
                }
                // A note's text edit: not an undo step.
                for mark in &mut this.marks {
                    if let Mark::Note { n: k, text: t, .. } = mark {
                        if *k == n {
                            *t = text.clone();
                        }
                    }
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                window.focus(&this.focus_handle, cx);
            }
            _ => {}
        });
        self.inputs.insert(n, (input.clone(), subscription));
        input
    }

    fn delete_note(&mut self, n: u32, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let next = model::remove_note(&self.marks, n);
        self.commit(next, cx);
        // The later notes renumbered: their fields are rebuilt.
        self.inputs.clear();
        self.editing = None;
        self.sync_inputs(window, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// The press at `position` as a picture point (0…1 when on it).
    fn point_at(&self, position: gpui::Point<Pixels>) -> Option<Point> {
        let b = self.picture.get();
        let (w, h) = (f64::from(f32::from(b.size.width)), f64::from(f32::from(b.size.height)));
        if w <= 0. || h <= 0. {
            return None;
        }
        Some([f64::from(f32::from(position.x - b.origin.x)) / w, f64::from(f32::from(position.y - b.origin.y)) / h])
    }

    fn begin(&mut self, position: gpui::Point<Pixels>, natural: Option<(f64, f64)>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let (Some(p), Some((nw, nh))) = (self.point_at(position), natural) else { return };
        if !(0. ..=1.).contains(&p[0]) || !(0. ..=1.).contains(&p[1]) {
            return;
        }
        let at = [model::quantize(p[0]), model::quantize(p[1])];
        let color = self.color.clone();
        match self.tool.as_str() {
            "note" => {
                let size = model::flatten_size(nw, nh);
                let radius = model::geometry(size.0, size.1).pin / 2. + 4.;
                if let Some(hit) = model::note_at(&self.marks, p, size, radius) {
                    self.editing = Some(hit);
                } else {
                    let n = model::next_note(&self.marks);
                    let mut next = self.marks.clone();
                    next.push(Mark::Note { color, n, at, text: String::new() });
                    self.commit(next, cx);
                    self.editing = Some(n);
                }
                let n = self.editing.unwrap_or_default();
                let input = self.input(n, window, cx);
                input.update(cx, |state, cx| state.focus(window, cx));
                cx.notify();
            }
            "pen" => {
                self.pen_points = vec![p];
                self.draft = Some(Mark::Pen { color, points: vec![at] });
                window.focus(&self.focus_handle, cx);
            }
            tool => {
                self.draft = Some(if tool == "arrow" { Mark::Arrow { color, from: at, to: at } } else { Mark::Box { color, from: at, to: at } });
                window.focus(&self.focus_handle, cx);
            }
        }
        cx.notify();
    }

    fn drag(&mut self, position: gpui::Point<Pixels>, cx: &mut gpui::Context<Self>) {
        if self.draft.is_none() {
            return;
        }
        let Some(p) = self.point_at(position) else { return };
        let at = [model::quantize(p[0]), model::quantize(p[1])];
        match self.draft.as_mut() {
            Some(Mark::Pen { points, .. }) => {
                self.pen_points.push(p);
                *points = self.pen_points.iter().map(|q| [model::quantize(q[0]), model::quantize(q[1])]).collect();
            }
            Some(Mark::Arrow { to, .. } | Mark::Box { to, .. }) => *to = at,
            _ => {}
        }
        cx.notify();
    }

    fn end(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(mark) = self.draft.take() else { return };
        let mark = match mark {
            Mark::Pen { color, points } => Mark::Pen { color, points: model::simplify(&points) },
            other => other,
        };
        if !model::is_degenerate(&mark) {
            let mut next = self.marks.clone();
            next.push(mark);
            self.commit(next, cx);
        }
        cx.notify();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.dirty() {
            native_dialog::close_dialog_window(window, cx);
            return;
        }
        let copy = &ANNOTATION.copy;
        let view = cx.entity().downgrade();
        // Keep drawing = the alert's plain answer, Discard = its destructive one.
        let spec = native_dialog::AlertSpec::new(copy.discard_title.clone(), "", copy.keep.clone())
            .without_cancel()
            .ok_variant(gpui_component::button::ButtonVariant::Secondary)
            .destructive(copy.discard.clone(), move |window, cx| {
                // The alert closes itself; then the drawing goes.
                let view = view.clone();
                window.defer(cx, move |window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |this, _| this.target.marks = this.marks.clone());
                    }
                    native_dialog::close_dialog_window(window, cx);
                });
                true
            });
        native_dialog::open_alert(window, cx, spec);
    }

    fn done(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let marks = model::final_marks(&self.marks);
        if marks.is_empty() || self.busy {
            return;
        }
        let url = self.target.url.clone();
        let encoded = match self.images.update(cx, |cache, cx| cache.slot(&url, cx)) {
            ImageSlot::Ready(image) => image.encoded(),
            _ => return,
        };
        self.busy = true;
        cx.notify();
        let id = source_id(&url).unwrap_or_default();
        let name = png_name(self.target.label.as_deref(), &id);
        let view = cx.entity().downgrade();
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let flat_marks = marks.clone();
            let flattened = cx.background_executor().spawn(async move { flatten(encoded.bytes(), &flat_marks) }).await;
            let _ = window_handle.update(cx, |_, window, cx| {
                let Some(view) = view.upgrade() else { return };
                match flattened {
                    Ok((png, width, height)) => {
                        let on_done = view.update(cx, |this, _| {
                            this.target.marks = this.marks.clone();
                            this.target.on_done.clone()
                        });
                        native_dialog::close_then(window, cx, move |window, cx| {
                            on_done(AnnotateResult { png, name, marks, width, height }, window, cx);
                        });
                    }
                    Err(error) => {
                        log::warn!("[annotate] flatten failed: {error}");
                        view.update(cx, |this, cx| {
                            this.busy = false;
                            cx.notify();
                        });
                        crate::toast::show(crate::toast::Toast::error(ANNOTATION.copy.flatten_failed.clone()), window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The overlay image for the picture's box (re-drawn only on change).
    fn overlay_image(&mut self, natural: (f64, f64), box_w: f32, box_h: f32, scale: f32) -> Option<Arc<RenderImage>> {
        use std::hash::{Hash as _, Hasher as _};
        let (w, h) = ((box_w * scale).round().max(1.) as u32, (box_h * scale).round().max(1.) as u32);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(&(&self.marks, &self.draft)).unwrap_or_default().hash(&mut hasher);
        let key = (hasher.finish(), w, h);
        if let Some(overlay) = self.overlay.as_ref().filter(|overlay| overlay.key == key) {
            return Some(overlay.image.clone());
        }
        let mut marks = self.marks.clone();
        marks.extend(self.draft.clone());
        let (fw, fh) = model::flatten_size(natural.0, natural.1);
        let pixmap = raster(&marks, fw, fh, w, h)?;
        let image = Arc::new(RenderImage::new([image::Frame::new(to_bgra(&pixmap))]));
        if let Some(old) = self.overlay.replace(Overlay { key, image: image.clone() }) {
            self.stale.push(old.image);
        }
        Some(image)
    }
}

impl Focusable for Annotator {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for Annotator {
    fn drop(&mut self) {
        // The atlas tiles go with the window's next drop pass (gpui frees
        // a RenderImage's tile on `drop_image`; dropping the Arc is enough
        // for an in-window dialog whose window outlives it).
        self.stale.clear();
    }
}

fn toolbar_button(id: impl Into<SharedString>, icon: ExpIcon, label: &str, active: bool, disabled: bool, cx: &App) -> Button {
    let t = &ANNOTATION.layout.toolbar;
    let mut button = Button::new(gpui::ElementId::Name(id.into()))
        .ghost()
        .with_size(gpui_component::Size::Small)
        .size(px(t.button))
        .rounded(px(8.))
        .cursor_pointer()
        .icon(Icon::from(icon).with_size(px(18.)))
        .tooltip(label.to_string())
        .accessibility_label(label.to_string())
        .disabled(disabled);
    if active {
        button = button.bg(cx.theme().accent);
    }
    button
}

impl Render for Annotator {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Annotator").entered();
        for stale in self.stale.drain(..) {
            let _ = window.drop_image(stale);
        }
        let copy = &ANNOTATION.copy;
        let ids = &ANNOTATION.test_ids;
        let layout = &ANNOTATION.layout;
        let t = &layout.toolbar;
        let theme = cx.theme();
        // #EXP-2976: the stage stays black in both looks (the picture's own
        // ground): what stands right on it writes in the dark look's inks.
        let on_stage = |token: theme::Token| token.at(theme::Mode::Dark).to_hsla();
        let (muted, border) = (on_stage(theme::tokens::MUTED_FOREGROUND), theme.border);
        let stage_ink = on_stage(theme::tokens::FOREGROUND);
        let (slot, natural) = self.natural(cx);
        let stage = self.stage.get();
        let wide = f32::from(window.viewport_size().width) - 32. >= layout.notes_min_width;

        // ── header: the label · Cancel · Add to answer ──
        let can_done = !self.busy && !model::final_marks(&self.marks).is_empty() && natural.is_some();
        let header = h_flex()
            .flex_shrink_0()
            .h(px(56.))
            .px_4()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(muted)
                    .child(SharedString::from(self.target.label.clone().unwrap_or_default())),
            )
            .child(
                Button::new("annotate-cancel")
                    .ghost()
                    .small()
                    .child(div().text_color(stage_ink).child(SharedString::from(copy.cancel.clone())))
                    .accessibility_label(copy.cancel.clone())
                    .debug_selector(|| ANNOTATION.test_ids.cancel.clone())
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            )
            .child(
                Button::new("annotate-done")
                    .primary()
                    // A black button on the black stage: its outline shows it.
                    .when(theme::is_light(), |button| button.border_1().border_color(stage_ink.opacity(0.35)))
                    .small()
                    .label(copy.add_to_answer.clone())
                    .disabled(!can_done)
                    .loading(self.busy)
                    .debug_selector(|| ANNOTATION.test_ids.done.clone())
                    .on_click(cx.listener(|this, _, window, cx| this.done(window, cx))),
            );

        // ── the picture fitted into the stage, above the toolbar ──
        let reserve = t.button + 2. * t.padding + t.bottom;
        let (sw, sh) = (f32::from(stage.size.width), f32::from(stage.size.height));
        let fit = natural.map(|(nw, nh)| {
            let (aw, ah) = ((sw - 48.).max(1.), (sh - reserve - 24.).max(1.));
            let scale = (aw / nw as f32).min(ah / nh as f32).min(1.);
            (nw as f32 * scale, nh as f32 * scale)
        });
        let mut picture = div().relative().flex_shrink_0();
        if let (ImageSlot::Ready(image), Some((w, h)), Some(natural)) = (slot.clone(), fit, natural) {
            let scale = window.scale_factor();
            let overlay = self.overlay_image(natural, w, h, scale);
            let left = (sw - w) / 2.;
            let top = ((sh - reserve) - h) / 2.;
            self.picture.set(Bounds::new(
                stage.origin + gpui::point(px(left), px(top.max(0.))),
                size(px(w), px(h)),
            ));
            picture = picture
                .absolute()
                .left(px(left))
                .top(px(top.max(0.)))
                .w(px(w))
                .h(px(h))
                .rounded(px(6.))
                .overflow_hidden()
                .child(img(image).size_full())
                .children(overlay.map(|overlay| img(overlay).absolute().top_0().left_0().size_full()));
        } else if matches!(slot, ImageSlot::Loading) || natural.is_none() {
            picture = picture.size_full().flex().items_center().justify_center().child(crate::feedback::skeleton_block("annotate-loading", 80., cx));
        }

        // ── the toolbar ──
        let mut tools = h_flex()
            .id("annotate-toolbar")
            .debug_selector(|| ANNOTATION.test_ids.toolbar.clone())
            .absolute()
            .bottom(px(t.bottom))
            .left(px(((sw - toolbar_width()) / 2.).max(0.)))
            .items_center()
            .gap(px(t.gap))
            .p(px(t.padding))
            .rounded(px(t.radius))
            .border_1()
            .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
            .bg(crate::dock::card_fill())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for tool in &ANNOTATION.tools {
            let (icon, label) = match tool.as_str() {
                "pen" => (registry::ANNOTATE_PEN, &copy.tools.pen),
                "arrow" => (registry::ANNOTATE_ARROW, &copy.tools.arrow),
                "box" => (registry::ANNOTATE_BOX, &copy.tools.box_),
                _ => (registry::ANNOTATE_NOTE, &copy.tools.note),
            };
            let pick = tool.clone();
            tools = tools.child(
                toolbar_button(format!("annotate-tool-{tool}"), icon, label, &self.tool == tool, false, cx)
                    .debug_selector({
                        let id = format!("{}-{tool}", ids.tool);
                        move || id
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tool = pick.clone();
                        cx.notify();
                    })),
            );
        }
        let divider = || div().mx_1().h(px(20.)).w(px(1.)).bg(border);
        tools = tools.child(divider());
        for swatch in &ANNOTATION.swatches {
            let name = swatch.name.clone();
            let active = self.color == swatch.name;
            let ring = t.swatch_ring;
            let dot = div()
                .size(px(t.swatch))
                .rounded_full()
                .bg(hex(&swatch.hex))
                // The white one needs an edge on the light toolbar.
                .when(theme::is_light(), |dot| dot.border_1().border_color(theme::tokens::glass::STROKE_STRONG.to_hsla()))
                .when(active, |dot| dot.border(px(ring)).border_color(cx.theme().background));
            let outer = div()
                .size(px(t.swatch + 4. * ring))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(active, |outer| outer.border(px(ring)).border_color(cx.theme().foreground))
                .child(dot);
            tools = tools.child(
                div()
                    .id(SharedString::from(format!("annotate-swatch-{name}")))
                    .role(gpui::Role::Button)
                    .aria_label(SharedString::from(name.to_string()))
                    .debug_selector({
                        let id = format!("{}-{name}", ids.swatch);
                        move || id
                    })
                    .size(px(t.button))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|style| style.bg(cx.theme().muted))
                    .child(outer)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.color = name.clone();
                        cx.notify();
                    })),
            );
        }
        tools = tools.child(divider());
        tools = tools
            .child(
                toolbar_button("annotate-undo", registry::UI_UNDO, &copy.undo, false, self.undo.is_empty(), cx)
                    .debug_selector(|| ANNOTATION.test_ids.undo.clone())
                    .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
            )
            .child(
                toolbar_button("annotate-redo", registry::UI_REDO, &copy.redo, false, self.redo.is_empty(), cx)
                    .debug_selector(|| ANNOTATION.test_ids.redo.clone())
                    .on_click(cx.listener(|this, _, window, cx| this.redo(window, cx))),
            );

        // ── the notes: wide = the list beside, narrow = the editing row ──
        let notes: Vec<(u32, String)> = self
            .marks
            .iter()
            .filter_map(|m| if let Mark::Note { n, color, .. } = m { Some((*n, color.clone())) } else { None })
            .collect();
        let note_row = |this: &mut Self, n: u32, color: &str, window: &mut Window, cx: &mut gpui::Context<Self>| {
            let input = this.input(n, window, cx);
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2p5()
                .items_center()
                .child(note_pin(n, color, 20.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| ANNOTATION.test_ids.note.clone())
                        .child(Input::new(&input).appearance(false).small()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("annotate-note-delete-{n}")))
                        .role(gpui::Role::Button)
                        .aria_label(SharedString::from(ANNOTATION.copy.delete_note.clone()))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .cursor_pointer()
                        .hover(|style| style.text_color(cx.theme().foreground))
                        .child(SharedString::from(ANNOTATION.copy.delete_note.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| this.delete_note(n, window, cx))),
                )
        };
        let aside = if wide {
            let mut list = v_flex()
                .id("annotate-notes")
                .debug_selector(|| ANNOTATION.test_ids.notes.clone())
                .flex_shrink_0()
                .w(px(layout.notes_width))
                .h_full()
                .gap_2()
                .py_2()
                .pr_4()
                .overflow_y_scroll()
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(SharedString::from(copy.notes.clone())));
            for (n, color) in &notes {
                let row = note_row(self, *n, color, window, cx);
                list = list.child(div().w_full().rounded(px(8.)).bg(if theme::is_light() { cx.theme().popover } else { cx.theme().muted.opacity(0.6) }).px_2p5().py_2().child(row));
            }
            Some(list)
        } else {
            None
        };
        let narrow_row = (!wide)
            .then(|| self.editing.and_then(|n| notes.iter().find(|(k, _)| *k == n).cloned()))
            .flatten()
            .map(|(n, color)| {
                let row = note_row(self, n, &color, window, cx);
                div()
                    .id("annotate-note-row")
                    .absolute()
                    .left_3()
                    .right_3()
                    .bottom(px(reserve + 12.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
                    .bg(crate::dock::card_fill())
                    .px_3()
                    .py_2()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(row)
            });

        let stage_cell = self.stage.clone();
        let probe = canvas(
            move |bounds, window, _| {
                if stage_cell.get() != bounds {
                    stage_cell.set(bounds);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let stage_el = div()
            .id("annotate-stage")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .cursor(if self.tool == "note" { gpui::CursorStyle::PointingHand } else { gpui::CursorStyle::Crosshair })
            .child(probe)
            .child(picture)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| this.begin(event.position, natural, window, cx)),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag(event.position, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.end(cx)))
            .children(narrow_row)
            .child(tools);

        v_flex()
            .id("annotator")
            .debug_selector(|| "annotator".into())
            .key_context("Annotator")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(gpui::black().opacity(0.95))
            .text_color(stage_ink)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let modifier = keystroke.modifiers.platform || keystroke.modifiers.control;
                match keystroke.key.as_str() {
                    "z" if modifier && keystroke.modifiers.shift => this.redo(window, cx),
                    "z" if modifier => this.undo(window, cx),
                    "escape" => {
                        if this.focus_handle.is_focused(window) {
                            this.cancel(window, cx);
                        } else {
                            window.focus(&this.focus_handle, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(header)
            .child(h_flex().flex_1().min_h_0().w_full().child(stage_el).children(aside))
    }
}

/// The toolbar's width (4 tools, 4 swatches, undo, redo, 2 dividers).
fn toolbar_width() -> f32 {
    let t = &ANNOTATION.layout.toolbar;
    let buttons = (ANNOTATION.tools.len() + ANNOTATION.swatches.len() + 2) as f32;
    let gaps = buttons + 2. - 1.;
    buttons * t.button + gaps * t.gap + 2. * (8. + 1.) + 2. * t.padding + 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_ids_come_from_attachment_urls() {
        let id = "39c87ec6-4add-4a4d-970c-ca6b48d5ef06";
        assert_eq!(source_id(&format!("/api/attachments/{id}?w=640")).as_deref(), Some(id));
        assert_eq!(source_id(&format!("https://x.test/api/attachments/{id}")).as_deref(), Some(id));
        assert_eq!(source_id("https://example.com/a.png"), None);
        assert_eq!(png_name(Some("Part A"), id), "annotated-Part A.png");
        assert_eq!(png_name(None, id), "annotated-39c87ec6.png");
    }

    /// THE drawing parses and paints: every mark kind of the specimen, its
    /// notes' labels burned in (pixels of the label swatch beside the pin).
    #[test]
    fn the_specimen_drawing_flattens() {
        let spec = &ANNOTATION.specimen;
        let svg = annotation_svg(&spec.marks, spec.width, spec.height);
        assert!(usvg::Tree::from_str(&svg, &options()).is_ok(), "{svg}");
        assert!(text_width("Hero half as tall", 14.) > 50.);
        let (label, width) = fit_label(&"x".repeat(400), 14., 120.);
        assert!(label.ends_with('…') && width <= 120., "{label} {width}");
        let mut source = Vec::new();
        image::RgbaImage::from_pixel(960, 600, image::Rgba([20, 20, 20, 255]))
            .write_to(&mut std::io::Cursor::new(&mut source), image::ImageFormat::Png)
            .unwrap();
        let (png, w, h) = flatten(&source, &spec.marks).unwrap();
        assert_eq!((w, h), (960., 600.));
        let out = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(out.dimensions(), (960, 600));
        // Note 1's pin (red) sits at (.74, .04).
        let pin = out.get_pixel((0.74 * 960.) as u32, (0.04 * 600.) as u32 + 6);
        assert!(pin.0[0] > 180 && pin.0[1] < 120, "{pin:?}");
    }
}

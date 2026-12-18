//! #EDE-358 (`packages/exponential-ui/docs/diff-graph-contract.md`): the
//! Diff and Graph leaves. The core builds each as ONE leaf with its state
//! resolved (Diff `status`, `phase`, `open`, `language`; Graph `compact`,
//! `orientation`, `value`) and owns every write; these painters keep only
//! what the platform owns (the scroll position, the hover, the keyboard's
//! node, the tokenized rows) and send `toggle` (Diff) and `select {id}`
//! (Graph).
//!
//! Diff paints the header (letter · dir, truncated at its start · base ·
//! `← previousPath` · counts | failed · chevron) over the body: the rows of
//! `diff_view::diff_model`, `lineHeight` each, windowed to the rows in view
//! ± `windowOverscan`, every code line tokenized on its own with the
//! CodeBlock tokenizer (≤ 1500 rows, a language) and painted through the
//! `Diff/token` recipe; the body scrolls sideways as one (the gap rows'
//! text stays at the visible start) and vertically past `maxLines`.
//!
//! Graph paints `graph::graph_layout`: the cubic edges first (one canvas,
//! by tone, dashed 4 on 3 off, round ends), then the absolutely placed
//! nodes (icon · identifier · title; `compact` drops the title), with
//! hover, focus (the keyboard's node) and selected looks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use eui_core::code::{tokenize_code, CodeToken};
use eui_core::diff_view::{self, DiffModel, DiffRowKind, DIFF_VIEW};
use eui_core::graph::{self, GraphLayout, GRAPH};
use gpui::{canvas, div, point, prelude::*, px, AnyElement, Context, Font, Hsla, PathBuilder, SharedString, StyledText, TextRun, Window};
use serde_json::{json, Map, Value};

use super::ci_leaf::{boxed, fill, Look, Theme};
use super::SurfaceView;
use crate::paint::icons;
use crate::paint::natives::LeafCx;
use crate::paint::parts::{control, spacing};

/// What a Diff painted last (tests, automation).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiffState {
    /// Every row of the model.
    pub rows: usize,
    /// The row indices built this frame (the window), in order.
    pub built: Vec<usize>,
    /// The body shows (a ready, open Diff).
    pub body: bool,
    /// The rows painted with syntax colours.
    pub tokenized: bool,
    /// The note a Diff without rows shows (the strings.json id).
    pub note: Option<&'static str>,
    /// The body's scroll offset `(x, y)` and its largest `(x, y)`.
    pub scroll: (f32, f32),
    pub max_scroll: (f32, f32),
    pub header_hover: bool,
}

/// One Diff node's platform state.
#[derive(Default)]
pub(crate) struct DiffLeaf {
    key: u64,
    model: Rc<DiffModel>,
    language: String,
    tokenize: bool,
    /// The widest row in characters (tabs 4 wide).
    columns: usize,
    /// Row → its text (tabs expanded) and tokens.
    lines: HashMap<usize, Rc<(String, Vec<CodeToken>)>>,
    scroll: (f32, f32),
    max: (f32, f32),
    header_hover: bool,
    last: DiffState,
}

/// A code line as painted: whitespace kept, tabs 4 wide.
fn expand_tabs(text: &str) -> String {
    text.replace('\t', "    ")
}

impl DiffLeaf {
    fn sync(&mut self, props: &Map<String, Value>) {
        let language = props.get("language").and_then(Value::as_str).unwrap_or("plain").to_string();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        props.get("patch").map(Value::to_string).hash(&mut h);
        language.hash(&mut h);
        let key = h.finish() | 1;
        if key == self.key {
            return;
        }
        self.key = key;
        let model = diff_view::diff_model(props.get("patch"));
        self.columns = model.rows.iter().map(|r| expand_tabs(&r.text).chars().count()).max().unwrap_or(0);
        self.tokenize = diff_view::diff_tokenizes(&language, model.rows.len());
        self.language = language;
        self.model = Rc::new(model);
        self.lines.clear();
    }

    /// Row `i`'s painted text and (with a language) its tokens, once.
    fn line(&mut self, i: usize) -> Rc<(String, Vec<CodeToken>)> {
        if let Some(l) = self.lines.get(&i) {
            return l.clone();
        }
        let text = self.model.rows.get(i).map(|r| expand_tabs(&r.text)).unwrap_or_default();
        let tokens = if self.tokenize && !text.is_empty() { tokenize_code(&text, &self.language).into_iter().next().unwrap_or_default() } else { Vec::new() };
        let l = Rc::new((text, tokens));
        self.lines.insert(i, l.clone());
        l
    }
}

/// What a Graph painted last (tests, automation).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GraphState {
    pub orientation: &'static str,
    /// The node ids in paint (input) order.
    pub nodes: Vec<String>,
    /// The edges drawn: (from, to, tone, dashed).
    pub edges: Vec<(String, String, &'static str, bool)>,
    pub hovered: Option<String>,
    pub keyboard: Option<String>,
    pub selected: Option<String>,
    pub size: (f32, f32),
}

/// One Graph node's platform state.
pub(crate) struct GraphLeaf {
    key: u64,
    layout: Rc<GraphLayout>,
    hovered: Option<String>,
    /// The keyboard's node while the graph has the focus.
    keyboard: Option<String>,
    scroll: (f32, f32),
    max: (f32, f32),
    last: GraphState,
}

impl Default for GraphLeaf {
    fn default() -> Self {
        GraphLeaf { key: 0, layout: Rc::new(graph::graph_layout(None, None, None, false, &GRAPH)), hovered: None, keyboard: None, scroll: (0.0, 0.0), max: (0.0, 0.0), last: GraphState::default() }
    }
}

impl GraphLeaf {
    fn sync(&mut self, props: &Map<String, Value>) {
        let compact = props.get("compact").and_then(Value::as_bool) == Some(true);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        props.get("nodes").map(Value::to_string).hash(&mut h);
        props.get("edges").map(Value::to_string).hash(&mut h);
        props.get("orientation").map(Value::to_string).hash(&mut h);
        compact.hash(&mut h);
        let key = h.finish() | 1;
        if key != self.key {
            self.key = key;
            self.layout = Rc::new(graph::graph_layout(props.get("nodes"), props.get("edges"), props.get("orientation"), compact, &GRAPH));
        }
    }
}

#[derive(Default)]
pub(crate) struct DiffGraphLeaves {
    diffs: RefCell<HashMap<String, Rc<RefCell<DiffLeaf>>>>,
    graphs: RefCell<HashMap<String, Rc<RefCell<GraphLeaf>>>>,
}

impl DiffGraphLeaves {
    fn diff(&self, id: &str) -> Rc<RefCell<DiffLeaf>> {
        self.diffs.borrow_mut().entry(id.to_string()).or_default().clone()
    }

    fn graph(&self, id: &str) -> Rc<RefCell<GraphLeaf>> {
        self.graphs.borrow_mut().entry(id.to_string()).or_default().clone()
    }
}

fn kind_props(owner: &Map<String, Value>, kind: &str) -> Map<String, Value> {
    let mut p = owner.clone();
    p.insert("kind".into(), Value::String(kind.to_string()));
    p
}

fn text_of(look: &Look, font: Font, fallback: (f32, f32), ink: Hsla) -> gpui::Div {
    div().font(font).text_size(px(look.px("fontSize").unwrap_or(fallback.0))).line_height(px(look.px("lineHeight").unwrap_or(fallback.1))).text_color(look.s.color.unwrap_or(ink))
}

impl SurfaceView {
    // ------------------------------------------------------------------
    // Inspection (tests, automation)
    // ------------------------------------------------------------------

    /// What Diff `id` painted last.
    pub fn diff_state(&self, id: &str) -> Option<DiffState> {
        self.diff_graph_leaves.diffs.borrow().get(id).map(|d| d.borrow().last.clone())
    }

    /// What Graph `id` painted last.
    pub fn graph_state(&self, id: &str) -> Option<GraphState> {
        self.diff_graph_leaves.graphs.borrow().get(id).map(|g| g.borrow().last.clone())
    }

    /// Scroll Diff `id`'s body by `(dx, dy)` px as a person would (automation).
    pub fn diff_scroll_by(&mut self, id: &str, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.diff_scroll(id, dx, dy, cx);
    }

    /// Press Diff `id`'s header (automation: the pointer's click).
    pub fn diff_press_header(&mut self, id: &str, cx: &mut Context<Self>) {
        self.diff_toggle(id, cx);
    }

    /// Hover (or leave) Graph `id`'s node `node` (automation).
    pub fn graph_hover_node(&mut self, id: &str, node: &str, on: bool, cx: &mut Context<Self>) {
        self.dg_graph_hover(id, node, on, cx);
    }

    /// Press Graph `id`'s node `node` (automation: the pointer's click).
    pub fn graph_press_node(&mut self, id: &str, node: &str, cx: &mut Context<Self>) {
        self.ci_fire(id, "select", json!({"id": node}), cx);
    }

    // ------------------------------------------------------------------
    // Diff
    // ------------------------------------------------------------------

    fn diff_ready(&self, id: &str) -> bool {
        self.cache.index_of(id).and_then(|i| self.cache.node(i)).is_some_and(|n| eui_core::layout_tree::diff_phase_of(n.props.get("phase")) == "ready")
    }

    fn diff_toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.diff_ready(id) {
            self.ci_fire(id, "toggle", json!({}), cx);
        }
    }

    fn diff_hover(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let Some(d) = self.diff_graph_leaves.diffs.borrow().get(id).cloned() else { return };
        let mut d = d.borrow_mut();
        if d.header_hover != on {
            d.header_hover = on;
            cx.notify();
        }
    }

    fn diff_scroll(&mut self, id: &str, dx: f32, dy: f32, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.diff_graph_leaves.diffs.borrow().get(id).cloned() else { return false };
        let mut d = d.borrow_mut();
        let next = ((d.scroll.0 - dx).clamp(0.0, d.max.0), (d.scroll.1 - dy).clamp(0.0, d.max.1));
        if (next.0 - d.scroll.0).abs() < 0.01 && (next.1 - d.scroll.1).abs() < 0.01 {
            return false;
        }
        d.scroll = next;
        cx.notify();
        true
    }

    /// A key on a focused Diff: Enter / Space fold a ready one. `true` = handled.
    pub(crate) fn diff_key(&mut self, index: u32, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.cache.node(index).filter(|n| n.component == "Diff").map(|n| n.id.clone()) else { return false };
        if matches!(key, "enter" | "space") && self.diff_ready(&id) {
            self.diff_toggle(&id, cx);
            return true;
        }
        false
    }

    /// The Diff leaf: the header over the (windowed) body.
    pub(super) fn diff_element(&self, lcx: &LeafCx, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        let id = n.id.clone();
        let leaf_rc = self.diff_graph_leaves.diff(&id);
        let mut leaf = leaf_rc.borrow_mut();
        leaf.sync(&n.props);
        let props = &n.props;
        let status = props.get("status").and_then(Value::as_str).unwrap_or("modified").to_string();
        let phase = eui_core::layout_tree::diff_phase_of(props.get("phase"));
        let ready = phase == "ready";
        let open = props.get("open").and_then(Value::as_bool).unwrap_or(true);
        let path = props.get("path").and_then(Value::as_str).unwrap_or("").to_string();
        let previous = props.get("previousPath").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        let model = leaf.model.clone();
        let t = Theme { theme: lcx.theme, mode: lcx.mode };
        let ink = lcx.ink;
        let host = self.host.clone();
        let font = |look: &Look, weight: u16| self.fonts.font(look.p.get("fontFamily").and_then(Value::as_str), look.p.get("fontWeight").and_then(Value::as_f64).map(|w| w as u16).unwrap_or(weight), look.s.italic);
        // The leaf's own box (root recipe) is painted around us: inset by its
        // border, clipped to its inner corners.
        let b = lcx.style.border.iter().copied().fold(0.0, f32::max);
        let (w, h) = ((lcx.w - 2.0 * b).max(0.0), (lcx.h - 2.0 * b).max(0.0));
        let inner_radii = lcx.radii.map(|r| (r - b).max(0.0));
        let header_states: &[&str] = if ready && leaf.header_hover { &["hover"] } else { &[] };
        let header = t.look("Diff", "header", props, header_states);
        let hh = header.px("height").unwrap_or(DIFF_VIEW.header_height as f32);
        let pad_x = Some(header.pad_h()).filter(|p| *p > 0.0).unwrap_or(DIFF_VIEW.padding_x as f32);
        let sm = spacing(lcx.theme, "sm");
        let shows = ready && open;
        let hairline = if shows { control(lcx.theme, "hairline", 1.0).max(1.0) } else { 0.0 };
        let line_color = header.s.border_color.or(lcx.style.border_color).unwrap_or(ink.opacity(0.1));
        let header_size = (12.0, 16.0);

        // 1. The header.
        let letter = t.look("Diff", "letter", props, &[]);
        let dir_look = t.look("Diff", "dir", props, &[]);
        let base_look = t.look("Diff", "base", props, &[]);
        let (dir, base) = diff_view::diff_path_parts(props.get("path"));
        let (adds, dels) = diff_view::diff_count_labels(&model);
        let mut path_row = div().flex_1().min_w_0().overflow_hidden().flex().flex_row().items_center();
        if !dir.is_empty() {
            path_row = path_row.child(text_of(&dir_look, font(&dir_look, 400), header_size, ink).flex_shrink(1.0).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().child(SharedString::from(dir)));
        }
        path_row = path_row.child(text_of(&base_look, font(&base_look, 400), header_size, ink).flex_none().whitespace_nowrap().child(SharedString::from(base)));
        if let Some(p) = &previous {
            let look = t.look("Diff", "previousPath", props, &[]);
            path_row = path_row.child(text_of(&look, font(&look, 400), header_size, ink).flex_shrink(1.0).min_w_0().ml(px(header.gap(sm))).overflow_hidden().whitespace_nowrap().text_ellipsis().child(SharedString::from(format!("\u{2190} {p}"))));
        }
        let mut head = div()
            .id(SharedString::from(format!("{id}.header")))
            .flex_none()
            .w(px(w))
            .h(px(hh))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(header.gap(sm)))
            .px(px(pad_x))
            .font(font(&header, 400))
            .text_size(px(header.px("fontSize").unwrap_or(12.0)))
            .line_height(px(header.px("lineHeight").unwrap_or(16.0)))
            .when_some(header.s.bg, |d, bg| d.bg(bg))
            .child(text_of(&letter, font(&letter, 600), header_size, ink).flex_none().w(px(letter.px("width").unwrap_or(12.0))).flex().justify_center().child(SharedString::from(diff_view::diff_status_letter(&status))))
            .child(path_row);
        if ready {
            let a = t.look("Diff", "additions", props, &[]);
            let d = t.look("Diff", "deletions", props, &[]);
            head = head.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .whitespace_nowrap()
                    .child(text_of(&a, crate::measure::with_tabular_nums(font(&a, 400)), header_size, ink).child(SharedString::from(adds.clone())))
                    .child(div().child(" "))
                    .child(text_of(&d, crate::measure::with_tabular_nums(font(&d, 400)), header_size, ink).child(SharedString::from(dels.clone()))),
            );
        }
        if phase == "failed" {
            let f = t.look("Diff", "failed", props, &[]);
            head = head.child(text_of(&f, font(&f, 400), header_size, ink).flex_none().whitespace_nowrap().child(SharedString::from(self.builtin_string("diffFailed"))));
        }
        if ready || phase == "pending" {
            let c = t.look("Diff", "chevron", props, &[]);
            let size = c.px("width").unwrap_or(14.0);
            let turn = if open { if c.s.transform.rotate.abs() > 0.1 { c.s.transform.rotate } else { 180.0 } } else { 0.0 };
            head = head.child(div().flex_none().when_some(c.s.opacity, |d, o| d.opacity(o)).child(icons::concept_rotated(host.as_ref(), "ui-chevron-down", size, c.s.color.unwrap_or(ink), turn.to_radians())));
        }
        if shows {
            head = head.border_b(px(hairline)).border_color(line_color);
        }
        if ready {
            let (tid, hid) = (id.clone(), id.clone());
            head = head
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(format!("{path} {adds} {dels}")))
                .aria_expanded(open)
                .on_click(cx.listener(move |this, _, _, cx| this.diff_toggle(&tid, cx)))
                .on_hover(cx.listener(move |this, on: &bool, _, cx| this.diff_hover(&hid, *on, cx)));
        }
        if let Some(p) = self.probe(format!("{id}.header")) {
            head = head.child(p);
        }

        // 2. The body.
        let mut built = Vec::new();
        let mut note = None;
        let body_el = if shows {
            let body = t.look("Diff", "body", props, &[]);
            let lh = body.px("lineHeight").unwrap_or(DIFF_VIEW.line_height as f32);
            let pad_v = body.pad_v();
            let code_size = body.px("fontSize").unwrap_or(12.0);
            let mono = self.fonts.font(body.p.get("fontFamily").and_then(Value::as_str).or(Some(self.fonts.mono.as_ref())), 400, false);
            let view_w = w;
            let view_h = (h - hh - hairline).max(0.0);
            if model.rows.is_empty() {
                let id_ = diff_view::diff_note(&model, props.get("status"));
                note = Some(id_);
                let nl = t.look("Diff", "note", props, &[]);
                leaf.max = (0.0, 0.0);
                leaf.scroll = (0.0, 0.0);
                div()
                    .flex_none()
                    .w(px(view_w))
                    .h(px(view_h))
                    .pt(px(pad_v))
                    .child(text_of(&nl, font(&nl, 400), (12.0, 16.0), ink).px(px(nl.pad_h())).py(px(nl.pad_v())).child(SharedString::from(self.builtin_string(id_))))
                    .into_any_element()
            } else {
                let ch = {
                    let ts = window.text_system();
                    let fid = ts.resolve_font(&mono);
                    ts.advance(fid, px(code_size), '0').map(|s| f32::from(s.width)).unwrap_or(code_size * 0.6)
                };
                let gutter_w = DIFF_VIEW.gutter_width as f32;
                let sign_w = DIFF_VIEW.sign_width as f32;
                let px_ = DIFF_VIEW.padding_x as f32;
                let hunk_look = t.look("Diff", "hunk", props, &[]);
                let gap_look = t.look("Diff", "gap", props, &[]);
                let gutter = t.look("Diff", "gutter", props, &[]);
                // Every row is as wide as the widest (the body scrolls as one).
                let content_w = (2.0 * gutter_w + sign_w + leaf.columns as f32 * ch + px_).max(2.0 * hunk_look.pad_h() + leaf.columns as f32 * ch);
                let total = model.rows.len() as f32 * lh + 2.0 * pad_v;
                leaf.max = ((content_w - view_w).max(0.0), (total - view_h).max(0.0));
                leaf.scroll = (leaf.scroll.0.clamp(0.0, leaf.max.0), leaf.scroll.1.clamp(0.0, leaf.max.1));
                let (sx, sy) = leaf.scroll;
                let row_w = content_w.max(view_w + sx);
                let extents = vec![lh as f64; model.rows.len()];
                let range = eui_core::list::virtual_window(&extents, 0.0, (sy - pad_v) as f64, view_h as f64, eui_core::list::DEFAULT_OVERSCAN);
                let token_looks: RefCell<HashMap<String, (Hsla, u16, bool)>> = RefCell::new(HashMap::new());
                let token_look = |kind: &str| -> (Hsla, u16, bool) {
                    if let Some(l) = token_looks.borrow().get(kind) {
                        return *l;
                    }
                    let look = t.look("Diff", "token", &kind_props(props, kind), &[]);
                    let l = (look.s.color.unwrap_or(ink), look.p.get("fontWeight").and_then(Value::as_f64).map_or(400, |w| w as u16), look.s.italic);
                    token_looks.borrow_mut().insert(kind.to_string(), l);
                    l
                };
                let mono_family = body.p.get("fontFamily").and_then(Value::as_str).map(str::to_string);
                let mono_of = |weight: u16, italic: bool| self.fonts.font(mono_family.as_deref().or(Some(self.fonts.mono.as_ref())), weight, italic);
                let mut rows_el: Vec<AnyElement> = Vec::new();
                for r in range.start..range.end {
                    let Some(row) = model.rows.get(r) else { continue };
                    built.push(r);
                    let y = pad_v + r as f32 * lh - sy;
                    let kind = row.kind.as_str();
                    let el = match row.kind {
                        DiffRowKind::Gap => {
                            let text = if row.count == 1 { self.builtin_string("unchangedLine") } else { fill(self.builtin_string("unchangedLines"), &[("count", row.count.to_string())]) };
                            // The text stays at the visible start.
                            div().absolute().left_0().top(px(y)).w(px(view_w)).h(px(lh)).flex().items_center().px(px(gap_look.pad_h())).whitespace_nowrap().when_some(gap_look.s.bg, |d, bg| d.bg(bg)).text_color(gap_look.s.color.unwrap_or(ink)).child(SharedString::from(text)).into_any_element()
                        }
                        DiffRowKind::Hunk => div().absolute().left(px(-sx)).top(px(y)).w(px(row_w)).h(px(lh)).flex().items_center().px(px(hunk_look.pad_h())).whitespace_nowrap().when_some(hunk_look.s.bg, |d, bg| d.bg(bg)).text_color(hunk_look.s.color.unwrap_or(ink)).child(SharedString::from(row.text.clone())).into_any_element(),
                        _ => {
                            let kp = kind_props(props, kind);
                            let line = t.look("Diff", "line", &kp, &[]);
                            let code = t.look("Diff", "code", &kp, &[]);
                            let painted = leaf.line(r);
                            let (text, tokens) = (&painted.0, &painted.1);
                            let mut el = div().id(SharedString::from(format!("{id}.row.{r}"))).absolute().left(px(-sx)).top(px(y)).w(px(row_w)).h(px(lh)).flex().flex_row().items_center().whitespace_nowrap().when_some(line.s.bg, |d, bg| d.bg(bg));
                            let reader = match row.kind {
                                DiffRowKind::Add => format!("{} {text}", self.builtin_string("diffLineAdded")),
                                DiffRowKind::Del => format!("{} {text}", self.builtin_string("diffLineRemoved")),
                                _ => text.clone(),
                            };
                            el = el.role(gpui::Role::ListItem).aria_label(SharedString::from(reader));
                            if row.kind == DiffRowKind::Meta {
                                el = el.child(div().flex_none().w(px(px_)));
                            } else {
                                let num = |v: Option<i64>| {
                                    div().flex_none().w(px(gutter_w)).h_full().flex().items_center().justify_end().px(px(gutter.pad_h())).font(crate::measure::with_tabular_nums(mono.clone())).text_color(gutter.s.color.unwrap_or(ink)).child(SharedString::from(v.map(|n| n.to_string()).unwrap_or_default()))
                                };
                                let sign = t.look("Diff", "sign", &kp, &[]);
                                let glyph = match row.kind {
                                    DiffRowKind::Add => "+",
                                    DiffRowKind::Del => "\u{2212}",
                                    _ => "",
                                };
                                el = el.child(num(row.old)).child(num(row.new)).child(div().flex_none().w(px(sign_w)).flex().justify_center().text_color(sign.s.color.unwrap_or(ink)).child(SharedString::from(glyph)));
                            }
                            if !text.is_empty() {
                                if !tokens.is_empty() && row.kind != DiffRowKind::Meta {
                                    let runs: Vec<TextRun> = tokens
                                        .iter()
                                        .filter(|t| !t.text.is_empty())
                                        .map(|tk| {
                                            let (color, weight, italic) = token_look(if tk.kind.is_empty() { "plain" } else { tk.kind.as_str() });
                                            TextRun { len: tk.text.len(), font: mono_of(weight, italic), color, background_color: None, underline: None, strikethrough: None }
                                        })
                                        .collect();
                                    let joined: String = tokens.iter().map(|t| t.text.as_str()).collect();
                                    el = el.child(div().flex_none().child(StyledText::new(SharedString::from(joined)).with_runs(runs)));
                                } else {
                                    el = el.child(div().flex_none().font(mono_of(400, code.s.italic)).text_color(code.s.color.unwrap_or(ink)).child(SharedString::from(text.clone())));
                                }
                            }
                            el.child(div().flex_none().w(px(px_))).into_any_element()
                        }
                    };
                    rows_el.push(el.into_any_element());
                }
                let wid = id.clone();
                div()
                    .id(SharedString::from(format!("{id}.body")))
                    .flex_none()
                    .relative()
                    .w(px(view_w))
                    .h(px(view_h))
                    .overflow_hidden()
                    .font(mono.clone())
                    .text_size(px(code_size))
                    .line_height(px(lh))
                    .role(gpui::Role::List)
                    .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                        let d = ev.delta.pixel_delta(px(lh));
                        let (mut dx, mut dy) = (f32::from(d.x), f32::from(d.y));
                        if ev.modifiers.shift && dx == 0.0 {
                            dx = dy;
                            dy = 0.0;
                        }
                        if this.diff_scroll(&wid, dx, dy, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .children(rows_el)
                    .children(self.probe(format!("{id}.body")))
                    .into_any_element()
            }
        } else {
            leaf.max = (0.0, 0.0);
            div().into_any_element()
        };
        leaf.last = DiffState { rows: model.rows.len(), built, body: shows, tokenized: leaf.tokenize, note, scroll: leaf.scroll, max_scroll: leaf.max, header_hover: leaf.header_hover };
        drop(leaf);
        let mut content = div().absolute().top(px(b)).left(px(b)).w(px(w)).h(px(h)).flex().flex_col().overflow_hidden().child(head).child(body_el);
        content = content.rounded_tl(px(inner_radii[0])).rounded_tr(px(inner_radii[1])).rounded_br(px(inner_radii[2])).rounded_bl(px(inner_radii[3]));
        div().size_full().relative().child(content).into_any_element()
    }

    // ------------------------------------------------------------------
    // Graph
    // ------------------------------------------------------------------

    fn dg_graph_hover(&mut self, id: &str, node: &str, on: bool, cx: &mut Context<Self>) {
        let Some(g) = self.diff_graph_leaves.graphs.borrow().get(id).cloned() else { return };
        let mut g = g.borrow_mut();
        let next = if on { Some(node.to_string()) } else if g.hovered.as_deref() == Some(node) { None } else { g.hovered.clone() };
        if next != g.hovered {
            g.hovered = next;
            cx.notify();
        }
    }

    fn dg_graph_scroll(&mut self, id: &str, dx: f32, dy: f32, cx: &mut Context<Self>) -> bool {
        let Some(g) = self.diff_graph_leaves.graphs.borrow().get(id).cloned() else { return false };
        let mut g = g.borrow_mut();
        let next = ((g.scroll.0 - dx).clamp(0.0, g.max.0), (g.scroll.1 - dy).clamp(0.0, g.max.1));
        if (next.0 - g.scroll.0).abs() < 0.01 && (next.1 - g.scroll.1).abs() < 0.01 {
            return false;
        }
        g.scroll = next;
        cx.notify();
        true
    }

    /// The keyboard arrived on Graph `index` (Tab): its first node (the last
    /// one going backwards).
    pub(crate) fn graph_entered(&mut self, index: u32, backwards: bool) {
        let Some(n) = self.cache.node(index).filter(|n| n.component == "Graph" && n.part.is_none()).cloned() else { return };
        let g = self.diff_graph_leaves.graph(&n.id);
        let mut g = g.borrow_mut();
        g.sync(&n.props);
        let nodes = &g.layout.nodes;
        let pick = if backwards { nodes.last() } else { nodes.first() }.map(|n| n.id.clone());
        g.keyboard = pick;
    }

    /// A key on a focused Graph: Tab / arrows move between the nodes in
    /// input order (Tab past an end leaves the graph), Enter / Space select.
    /// `true` = handled.
    pub(crate) fn graph_key(&mut self, index: u32, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let Some(n) = self.cache.node(index).filter(|n| n.component == "Graph").cloned() else { return false };
        let g = self.diff_graph_leaves.graph(&n.id);
        let ids: Vec<String> = {
            let mut g = g.borrow_mut();
            g.sync(&n.props);
            g.layout.nodes.iter().map(|n| n.id.clone()).collect()
        };
        if ids.is_empty() {
            return false;
        }
        let at = g.borrow().keyboard.as_ref().and_then(|k| ids.iter().position(|i| i == k));
        let step: i64 = match key {
            "tab" if shift => -1,
            "tab" => 1,
            "right" | "down" => 1,
            "left" | "up" => -1,
            "home" | "end" => 0,
            "enter" | "space" => {
                let target = at.map(|i| ids[i].clone()).or_else(|| n.props.get("value").and_then(Value::as_str).filter(|v| ids.iter().any(|i| i == v)).map(str::to_string)).unwrap_or_else(|| ids[0].clone());
                self.ci_fire(&n.id, "select", json!({"id": target}), cx);
                return true;
            }
            _ => return false,
        };
        let next = match (key, at) {
            ("home", _) => 0,
            ("end", _) => ids.len() - 1,
            (_, None) => if step > 0 { 0 } else { ids.len() - 1 },
            (_, Some(i)) => {
                let j = i as i64 + step;
                if j < 0 || j >= ids.len() as i64 {
                    if key == "tab" {
                        g.borrow_mut().keyboard = None;
                        cx.notify();
                        return false;
                    }
                    i
                } else {
                    j as usize
                }
            }
        };
        g.borrow_mut().keyboard = Some(ids[next].clone());
        cx.notify();
        true
    }

    /// The Graph leaf: the edges behind the absolutely placed nodes.
    pub(super) fn graph_element(&self, lcx: &LeafCx, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        let id = n.id.clone();
        let g_rc = self.diff_graph_leaves.graph(&id);
        let mut g = g_rc.borrow_mut();
        g.sync(&n.props);
        let layout = g.layout.clone();
        let props = &n.props;
        let value = props.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let compact = props.get("compact").and_then(Value::as_bool) == Some(true);
        let focused = self.focused == Some(n.index);
        let keyboard = if focused { g.keyboard.clone() } else { None };
        let focus_visible = focused && self.interaction.get(&n.id).is_some_and(|s| s.focus_visible);
        let t = Theme { theme: lcx.theme, mode: lcx.mode };
        let ink = lcx.ink;
        let host = self.host.clone();
        let (lw, lh) = (layout.width as f32, layout.height as f32);
        g.max = ((lw - lcx.w).max(0.0), (lh - lcx.h).max(0.0));
        g.scroll = (g.scroll.0.clamp(0.0, g.max.0), g.scroll.1.clamp(0.0, g.max.1));
        let (sx, sy) = g.scroll;
        let mut inner = div().absolute().left(px(-sx)).top(px(-sy)).w(px(lw)).h(px(lh));
        // 1. The edges, behind the nodes.
        let edge_w = GRAPH.edge_width as f32;
        let drawn: Vec<([f32; 2], [f32; 2], [f32; 2], [f32; 2], Hsla, bool)> = layout
            .edges
            .iter()
            .map(|e| {
                let mut p = Map::new();
                p.insert("tone".into(), Value::String(e.tone.to_string()));
                let color = t.look("Graph", "edge", &p, &[]).s.color.unwrap_or(ink.opacity(0.3));
                let f = |a: [f64; 2]| [a[0] as f32, a[1] as f32];
                (f(e.start), f(e.c1), f(e.c2), f(e.end), color, e.dashed)
            })
            .collect();
        if !drawn.is_empty() {
            inner = inner.child(
                canvas(|_, _, _| {}, move |bounds, _, window, _| {
                    let o = bounds.origin;
                    let at = |p: [f32; 2]| point(o.x + px(p[0]), o.y + px(p[1]));
                    for (s, c1, c2, e, color, dashed) in &drawn {
                        let mut b = PathBuilder::stroke(px(edge_w));
                        if *dashed {
                            b = b.dash_array(&[px(4.0), px(3.0)]);
                        }
                        b.move_to(at(*s));
                        b.cubic_bezier_to(at(*e), at(*c1), at(*c2));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, *color);
                        }
                        // Round caps: a dot of the stroke's width at each end.
                        if !*dashed {
                            for p in [*s, *e] {
                                let r = edge_w / 2.0;
                                let mut d = PathBuilder::fill();
                                d.move_to(at([p[0] + r, p[1]]));
                                d.arc_to(point(px(r), px(r)), px(0.0), false, true, at([p[0] - r, p[1]]));
                                d.arc_to(point(px(r), px(r)), px(0.0), false, true, at([p[0] + r, p[1]]));
                                d.close();
                                if let Ok(path) = d.build() {
                                    window.paint_path(path, *color);
                                }
                            }
                        }
                    }
                })
                .absolute()
                .top_0()
                .left_0()
                .w(px(lw))
                .h(px(lh)),
            );
        }
        // 2. The nodes.
        let sans = |look: &Look, weight: u16| self.fonts.font(look.p.get("fontFamily").and_then(Value::as_str), look.p.get("fontWeight").and_then(Value::as_f64).map(|w| w as u16).unwrap_or(weight), false);
        let sm = spacing(lcx.theme, "sm");
        for node in &layout.nodes {
            let mut p = props.clone();
            p.insert("ring".into(), node.ring.map_or(Value::Null, |r| Value::String(r.to_string())));
            let mut states: Vec<&str> = Vec::new();
            if g.hovered.as_deref() == Some(node.id.as_str()) {
                states.push("hover");
            }
            if focus_visible && keyboard.as_deref() == Some(node.id.as_str()) {
                states.push("focus");
            }
            if value == node.id {
                states.push("selected");
            }
            let look = t.look("Graph", "node", &p, &states);
            let icon = t.look("Graph", "icon", &p, &[]);
            let ident = t.look("Graph", "identifier", &p, &[]);
            let title = t.look("Graph", "title", &p, &[]);
            let mut row = div().size_full().flex().flex_row().items_center().gap(px(look.gap(6.0))).px(px(Some(look.pad_h()).filter(|v| *v > 0.0).unwrap_or(sm)));
            if let Some(name) = &node.icon {
                let size = icon.px("width").unwrap_or(14.0);
                let color = node.icon_color.as_deref().and_then(|c| crate::paint::color::color_of(Some(c))).or(icon.s.color).unwrap_or(ink);
                row = row.child(div().flex_none().child(icons::concept(host.as_ref(), name, size, color)));
            }
            let text = |look: &Look, weight: u16| div().font(sans(look, weight)).text_size(px(look.px("fontSize").unwrap_or(12.0))).line_height(px(look.px("lineHeight").unwrap_or(16.0))).text_color(look.s.color.unwrap_or(ink)).whitespace_nowrap();
            if let Some(i) = &node.identifier {
                row = row.child(text(&ident, 400).flex_none().child(SharedString::from(i.clone())));
            }
            if !compact || node.identifier.is_none() {
                row = row.child(text(&title, 400).flex_1().min_w_0().overflow_hidden().text_ellipsis().child(SharedString::from(node.title.clone())));
            }
            let key = format!("{id}.node.{}", node.id);
            let (sid, hid, nid, nid2) = (id.clone(), id.clone(), node.id.clone(), node.id.clone());
            let mut el = boxed(div().id(SharedString::from(key.clone())).absolute().left(px(node.x as f32)).top(px(node.y as f32)).w(px(node.width as f32)).h(px(node.height as f32)).overflow_hidden().cursor_pointer(), &look.s)
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(node.label()))
                .aria_selected(value == node.id)
                .on_click(cx.listener(move |this, _, _, cx| this.ci_fire(&sid, "select", json!({"id": nid}), cx)))
                .on_hover(cx.listener(move |this, on: &bool, _, cx| this.dg_graph_hover(&hid, &nid2, *on, cx)))
                .child(row);
            if let Some(p) = self.probe(key) {
                el = el.child(p);
            }
            inner = inner.child(el);
        }
        g.last = GraphState {
            orientation: layout.orientation,
            nodes: layout.nodes.iter().map(|n| n.id.clone()).collect(),
            edges: layout.edges.iter().map(|e| (e.from.clone(), e.to.clone(), e.tone, e.dashed)).collect(),
            hovered: g.hovered.clone(),
            keyboard: keyboard.clone(),
            selected: Some(value.clone()).filter(|v| layout.nodes.iter().any(|n| n.id == *v)),
            size: (lw, lh),
        };
        drop(g);
        let wid = id.clone();
        div()
            .id(SharedString::from(format!("{id}.graph")))
            .size_full()
            .relative()
            .overflow_hidden()
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                let d = ev.delta.pixel_delta(px(20.0));
                let (mut dx, mut dy) = (f32::from(d.x), f32::from(d.y));
                if ev.modifiers.shift && dx == 0.0 {
                    dx = dy;
                    dy = 0.0;
                }
                if this.dg_graph_scroll(&wid, dx, dy, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(inner)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_paint_four_wide() {
        assert_eq!(expand_tabs("\tx\t"), "    x    ");
    }
}

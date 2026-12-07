//! #EXP-2549 (settings-nav.json `dialog` SEARCH): a settings page in
//! FILTER MODE, the web's `settings-filter.tsx` on the IDE. The results
//! pane draws every page with matches AS ITSELF (its live controls and
//! all) inside a [`FilterScope`]; while it lays out:
//!
//! - every settings DOCUMENT of the page ([`eui_gpui::view::SurfaceView`],
//!   filterable) shows [`filter_tree`]'s version of its tree: only the
//!   settings ROWS that match the query (every word in the row's text or
//!   the page's label, case- and diacritic-folded:
//!   [`sd::row_matches`]), the bands whose group still holds one, and the
//!   containers around them; everything else hides;
//! - a NATIVE row asks [`row`] whether it shows.
//!
//! Both count what they show into the scope's [`PageFilter`]: the results
//! head counts that, and a page that shows nothing hides its band.
//!
//! What a ROW is in a document: a genUI `SettingsRow` / `Row`, a form
//! control or a Button standing alone, a templated list, or any child of a
//! glass GROUP (the `fill_row` card, [`super::doc::Ink::group`]) other than
//! its hairlines. A BAND is the glass section strip (`fill_section`,
//! [`super::doc::Ink::band`]): it stays when the node right after it keeps
//! a row (or it holds a matching control itself).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use eui_core::surface::PlacedNode;
use eui_core::NestedNode;
use gpui::{AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Window};
use serde_json::Value;

use domain::settings_dialog as sd;

/// The components that are a row wherever they stand.
const ROW_COMPONENTS: &[&str] = &[
    "SettingsRow", "Row", "Button", "Link", "Input", "Textarea", "Select", "Switch", "Checkbox", "NumberField", "ChipInput", "Segmented", "ChoiceTiles", "ColorPicker", "IconPicker", "KeyRecorder",
];

/// The resolved props a row's text is read from.
const TEXT_PROPS: &[&str] = &["text", "label", "title", "description"];

/// One page's filter: the query's words, the page's label and the glass
/// fills that mark groups and bands in its documents; counts what shows.
pub(crate) struct PageFilter {
    key: String,
    words: Vec<String>,
    page_label: String,
    group_fill: String,
    band_fill: String,
    shown: Cell<usize>,
}

impl PageFilter {
    pub(crate) fn new(query: &str, page_label: &str, group_fill: &str, band_fill: &str) -> Self {
        let words = sd::search_words(query);
        Self {
            key: format!("{}\u{1}{page_label}", words.join(" ")),
            words,
            page_label: page_label.to_string(),
            group_fill: group_fill.to_string(),
            band_fill: band_fill.to_string(),
            shown: Cell::new(0),
        }
    }

    /// The filter for `page_label`'s page in the IDE's settings documents.
    pub(crate) fn of(query: &str, page_label: &str, cx: &App) -> Rc<Self> {
        let ink = super::doc::Ink::of(cx);
        Rc::new(Self::new(query, page_label, &ink.fill_row, &ink.fill_section))
    }

    /// Whether a row with `text` matches.
    pub(crate) fn matches(&self, text: &str) -> bool {
        sd::row_matches(&self.words, text, None, &self.page_label)
    }

    /// The rows shown since the last [`Self::reset`].
    pub(crate) fn shown(&self) -> usize {
        self.shown.get()
    }

    pub(crate) fn reset(&self) {
        self.shown.set(0);
    }

    fn add(&self, rows: usize) {
        self.shown.set(self.shown.get() + rows);
    }
}

impl eui_gpui::view::TreeFilter for PageFilter {
    fn key(&self) -> &str {
        &self.key
    }

    fn apply(&self, source: &NestedNode, placed: &[PlacedNode]) -> (NestedNode, usize) {
        filter_tree(self, source, placed)
    }

    fn report(&self, shown: usize) {
        self.add(shown);
    }
}

thread_local! {
    static PAGE: RefCell<Option<Rc<PageFilter>>> = const { RefCell::new(None) };
}

/// Run `f` with `filter` as the page filter (the documents' and the native
/// rows'), restored after.
pub(crate) fn with_page_filter<R>(filter: Option<Rc<PageFilter>>, f: impl FnOnce() -> R) -> R {
    let tree: Option<Rc<dyn eui_gpui::view::TreeFilter>> = filter.clone().map(|filter| filter as Rc<dyn eui_gpui::view::TreeFilter>);
    let previous = PAGE.with(|page| page.replace(filter));
    let out = eui_gpui::view::with_tree_filter(tree, f);
    PAGE.with(|page| *page.borrow_mut() = previous);
    out
}

/// Whether a page renders in filter mode now.
pub(crate) fn active() -> bool {
    PAGE.with(|page| page.borrow().is_some())
}

/// Whether `text` matches the page filter now (always outside filter mode);
/// counts nothing (a document beside it counts its own rows).
pub(crate) fn matches(text: &str) -> bool {
    PAGE.with(|page| page.borrow().as_ref().is_none_or(|filter| filter.matches(text)))
}

/// A NATIVE row labelled `label` (over `description`): whether it shows
/// (always outside filter mode); a shown one counts.
pub(crate) fn row(label: &str, description: Option<&str>) -> bool {
    PAGE.with(|page| match page.borrow().as_ref() {
        None => true,
        Some(filter) => {
            let shows = filter.matches(&format!("{label} {}", description.unwrap_or_default()));
            if shows {
                filter.add(1);
            }
            shows
        }
    })
}

// ---------------------------------------------------------------------------
// The document pass
// ---------------------------------------------------------------------------

struct Pass<'a> {
    filter: &'a PageFilter,
    placed: &'a [PlacedNode],
    by_id: HashMap<&'a str, usize>,
    shown: usize,
}

fn style_str<'a>(node: &'a NestedNode, key: &str) -> Option<&'a str> {
    node.style.as_ref()?.get(key)?.as_str()
}

fn is_divider(node: &NestedNode) -> bool {
    node.component == "Box" && node.children.as_ref().is_none_or(Vec::is_empty) && node.style.as_ref().and_then(|style| style.get("height")).and_then(Value::as_f64) == Some(1.)
}

impl Pass<'_> {
    /// The glass group: the `fill_row` column card.
    fn is_group(&self, node: &NestedNode) -> bool {
        node.component == "Box" && style_str(node, "backgroundColor") == Some(self.filter.group_fill.as_str()) && style_str(node, "flexDirection") != Some("row")
    }

    /// The glass section strip: the `fill_section` row.
    fn is_band(&self, node: &NestedNode) -> bool {
        node.component == "Box" && style_str(node, "backgroundColor") == Some(self.filter.band_fill.as_str()) && style_str(node, "flexDirection") == Some("row")
    }

    fn is_row(&self, node: &NestedNode, in_group: bool) -> bool {
        (in_group && !is_divider(node))
            || ROW_COMPONENTS.contains(&node.component.as_str())
            || node.template.is_some()
            || node.metadata.as_ref().and_then(|meta| meta.get("settingsRow")).and_then(Value::as_bool) == Some(true)
    }

    /// The text `id` shows now (its shown nodes' text props), `None` when it
    /// is not shown.
    fn shown_text(&self, id: &str) -> Option<String> {
        let at = *self.by_id.get(id)?;
        let node = &self.placed[at];
        if node.hidden || node.removed {
            return None;
        }
        let mut text = String::new();
        let mut stack = vec![at];
        while let Some(at) = stack.pop() {
            let node = &self.placed[at];
            if node.hidden || node.removed {
                continue;
            }
            for key in TEXT_PROPS {
                if let Some(value) = node.props.get(*key).and_then(Value::as_str) {
                    text.push_str(value);
                    text.push(' ');
                }
            }
            stack.extend(node.children.iter().rev().map(|child| *child as usize));
        }
        Some(text)
    }

    /// A row: kept when it shows and matches (counted).
    fn row(&mut self, node: &NestedNode) -> bool {
        let keep = self.shown_text(&node.id).is_some_and(|text| self.filter.matches(&text));
        if keep {
            self.shown += 1;
        }
        keep
    }

    /// Whether `node` keeps anything; hides the children that keep nothing.
    fn visit(&mut self, node: &mut NestedNode, in_group: bool) -> bool {
        if self.is_row(node, in_group) {
            return self.row(node);
        }
        let group = self.is_group(node);
        let band = self.is_band(node);
        let Some(children) = node.children.as_mut() else { return false };
        let mut kept = vec![false; children.len()];
        for (at, child) in children.iter_mut().enumerate() {
            if !self.is_band(child) && !is_divider(child) {
                kept[at] = self.visit(child, group);
            }
        }
        // A band stays when the node after it keeps a row (or a control of
        // its own matches); a hairline between two kept rows stays.
        for at in 0..children.len() {
            if self.is_band(&children[at]) {
                let original = children[at].clone();
                let own = self.visit(&mut children[at], false);
                kept[at] = own || kept.get(at + 1).copied().unwrap_or(false);
                // Kept for the group under it: the band whole (its label).
                if kept[at] && !own {
                    children[at] = original;
                }
            }
        }
        for at in 0..children.len() {
            if is_divider(&children[at]) {
                let before = (0..at).any(|i| kept[i] && !is_divider(&children[i]));
                let after = (at + 1..children.len()).any(|i| kept[i] && !is_divider(&children[i]));
                kept[at] = before && after;
            }
        }
        let any = kept.iter().any(|kept| *kept);
        // Inside a kept band everything stays (its label, its control).
        if !(band && any) {
            for (child, kept) in children.iter_mut().zip(&kept) {
                if !kept {
                    child.visible = Some(Value::Bool(false));
                }
            }
        }
        any
    }
}

/// `source` in filter mode (see the module doc) given what it places now,
/// and the number of rows it keeps.
pub(crate) fn filter_tree(filter: &PageFilter, source: &NestedNode, placed: &[PlacedNode]) -> (NestedNode, usize) {
    let mut by_id = HashMap::new();
    for (at, node) in placed.iter().enumerate() {
        if !node.removed {
            by_id.entry(node.id.as_str()).or_insert(at);
        }
    }
    let mut pass = Pass { filter, placed, by_id, shown: 0 };
    let mut tree = source.clone();
    if !pass.visit(&mut tree, false) {
        tree.visible = Some(Value::Bool(false));
    }
    (tree, pass.shown)
}

// ---------------------------------------------------------------------------
// The scope
// ---------------------------------------------------------------------------

/// `child` laid out, prepainted and painted with `filter` as the page
/// filter: the page's views render in filter mode.
pub(crate) struct FilterScope {
    filter: Rc<PageFilter>,
    child: AnyElement,
}

impl FilterScope {
    pub(crate) fn new(filter: Rc<PageFilter>, child: AnyElement) -> Self {
        Self { filter, child }
    }
}

impl IntoElement for FilterScope {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FilterScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let child = &mut self.child;
        (with_page_filter(Some(self.filter.clone()), || child.request_layout(window, cx)), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let child = &mut self.child;
        with_page_filter(Some(self.filter.clone()), || child.prepaint(window, cx));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let child = &mut self.child;
        with_page_filter(Some(self.filter.clone()), || child.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const GROUP: &str = "#ffffff0a";
    const BAND: &str = "#ffffff14";

    fn filter(query: &str, page: &str) -> PageFilter {
        PageFilter::new(query, page, GROUP, BAND)
    }

    fn band(id: &str, label: &str) -> Value {
        json!({"id": id, "component": "Box", "style": {"backgroundColor": BAND, "flexDirection": "row"}, "children": [{"id": format!("{id}_label"), "component": "Text", "props": {"text": label}}]})
    }

    fn row(id: &str, label: &str, hint: Option<&str>) -> Value {
        let mut children = vec![json!({"id": format!("{id}_label"), "component": "Text", "props": {"text": label}})];
        if let Some(hint) = hint {
            children.push(json!({"id": format!("{id}_hint"), "component": "Text", "props": {"text": hint}}));
        }
        json!({"id": id, "component": "Box", "style": {"display": "flex"}, "children": children})
    }

    fn divider(id: &str) -> Value {
        json!({"id": id, "component": "Box", "style": {"height": 1}})
    }

    fn group(id: &str, children: Vec<Value>) -> Value {
        json!({"id": id, "component": "Box", "style": {"backgroundColor": GROUP, "flexDirection": "column"}, "children": children})
    }

    /// A Notifications-like page: two bands, each over a group of rows.
    fn page() -> Value {
        json!({"id": "root", "component": "Box", "children": [
            {"id": "intro", "component": "Text", "props": {"text": "Choose what reaches you."}},
            band("sessions_band", "Sessions"),
            group("sessions", vec![row("assistant", "Personal Assistant", None), divider("d1"), row("temporary", "Temporary sessions", None)]),
            band("email_band", "Email"),
            group("email", vec![
                row("email_on", "Email notifications", Some("Notifications still unread are bundled into one digest email.")),
                divider("d2"),
                row("delivery", "Delivery", Some("Hourly digest")),
                divider("d3"),
                row("unsubscribe", "Unsubscribe link", None),
            ]),
            {"id": "save", "component": "Button", "props": {"label": "Send test email"}},
        ]})
    }

    fn run(tree: Value, filter: &PageFilter) -> (Value, usize) {
        let nested: NestedNode = serde_json::from_value(tree).expect("parses");
        let mut surface = eui_core::surface::Surface::new("filter-test", Default::default());
        surface.set_nested(nested.clone());
        let placed = surface.nodes();
        let (out, shown) = filter_tree(filter, &nested, &placed);
        (serde_json::to_value(out).unwrap(), shown)
    }

    fn hidden(tree: &Value, id: &str) -> bool {
        fn find<'a>(node: &'a Value, id: &str, hidden: bool) -> Option<bool> {
            let hidden = hidden || node["visible"] == json!(false);
            if node["id"] == id {
                return Some(hidden);
            }
            node["children"].as_array()?.iter().find_map(|child| find(child, id, hidden))
        }
        find(tree, id, false).unwrap_or_else(|| panic!("no node {id}"))
    }

    /// "digest" keeps the two matching rows of the Email group, its band and
    /// the hairline between them; everything else hides.
    #[test]
    fn a_page_filtered_by_digest_shows_only_its_matching_rows() {
        let (tree, shown) = run(page(), &filter("digest", "Notifications"));
        assert_eq!(shown, 2);
        for id in ["email_band", "email", "email_on", "d2", "delivery"] {
            assert!(!hidden(&tree, id), "{id} shows");
        }
        for id in ["intro", "sessions_band", "sessions", "assistant", "d3", "unsubscribe", "save"] {
            assert!(hidden(&tree, id), "{id} hides");
        }
        // Inside a kept band everything stays.
        assert!(!hidden(&tree, "email_band_label"));
    }

    /// Every word must occur, folded; the page's label counts as the row's.
    #[test]
    fn every_word_must_match_and_the_page_label_counts() {
        let (_, shown) = run(page(), &filter("EMAIL Digést", "Notifications"));
        assert_eq!(shown, 1);
        let (tree, shown) = run(page(), &filter("notifications", "Notifications"));
        // Every row and the lone Button match by the page's label.
        assert_eq!(shown, 6);
        assert!(!hidden(&tree, "sessions_band") && !hidden(&tree, "d1") && !hidden(&tree, "save"));
        assert!(hidden(&tree, "intro"));
    }

    /// A page with no matching row hides whole, and counts none.
    #[test]
    fn a_page_without_a_match_hides() {
        let (tree, shown) = run(page(), &filter("zzzz", "Notifications"));
        assert_eq!(shown, 0);
        assert!(hidden(&tree, "root"));
    }

    /// A row the page does not show (`visible` false) neither matches nor
    /// counts; a genUI SettingsRow and a standalone control are rows.
    #[test]
    fn hidden_rows_never_count_and_genui_rows_are_rows() {
        let tree = json!({"id": "root", "component": "Box", "children": [
            {"id": "gone", "component": "SettingsRow", "visible": false, "props": {"label": "Digest gone"}},
            {"id": "here", "component": "SettingsRow", "props": {"label": "Digest here"}},
            {"id": "field", "component": "Input", "props": {"label": "Branch prefix", "name": "prefix"}},
        ]});
        let (out, shown) = run(tree.clone(), &filter("digest", "Notifications"));
        assert_eq!(shown, 1);
        assert!(!hidden(&out, "here") && hidden(&out, "field"));
        let (out, shown) = run(tree, &filter("branch", "Tools"));
        assert_eq!(shown, 1);
        assert!(!hidden(&out, "field") && hidden(&out, "here"));
    }

    /// Native rows ask the scope; outside one they always show.
    #[test]
    fn native_rows_follow_the_scope() {
        assert!(super::row("Machine name", None) && !active());
        let page = Rc::new(filter("default", "General"));
        with_page_filter(Some(page.clone()), || {
            assert!(active());
            assert!(super::row("Default device", None));
            assert!(!super::row("Machine name", None));
        });
        assert_eq!(page.shown(), 1);
        assert!(!active());
    }
}

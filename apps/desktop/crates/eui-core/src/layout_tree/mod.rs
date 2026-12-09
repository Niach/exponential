//! The LAYOUT tree: the normalized `UiNode` tree (macros already expanded)
//! becomes a flat pre-order list of layout nodes the engine and the painters
//! work on. Here the core adds what painters must not invent: the BIND pass
//! (bindings, calls and `$string.<id>` copy resolved in props, styles and
//! recipe props; a node whose `visible` resolves falsy is dropped with its
//! subtree), template children instantiated per item (ids `<template>.<key>`
//! with the template `key`, else `<template>.<i>`), natives with structure
//! of their own get synthetic PART nodes (ids `<owner>.<part>`, recipes keyed
//! on the owner's component so a theme styles them), overlay natives and
//! every popup (Select, the pickers, menus and submenus, tooltips, hover
//! cards, toasts) put their content into LAYERS with their own roots, and
//! extension natives arrive as `Extension` leaves.
//!
//! The builder numbers nodes in pre-order; the surface maps them onto
//! STABLE SLOTS by id afterwards (`surface::reconcile`), so a re-windowed
//! list or an opened overlay keeps every other node's index.

mod containers;
pub mod fields;
mod misc;
mod overlays;
pub use misc::{log_lines_height, log_toolbar_height};
pub use overlays::is_context_menu;
pub mod search;
mod table;

use std::collections::HashMap;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::catalog::CatalogView;
use crate::data::{resolve_value, ResolveContext};
use crate::list::{ListWindow, VisibleRange};
use crate::overlay::{OverlayAlign, OverlaySide};
use crate::recipes::RecipeIndex;
use crate::strings::StringTable;
use crate::theme::RecipeQuery;
use crate::types::{Props, UiNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Container,
    Leaf,
}

/// One layout node. `style` keeps tokens UNRESOLVED and conditions NESTED;
/// the surface resolves them per theme/mode and flattens per pass.
#[derive(Debug, Clone, PartialEq)]
pub struct LNode {
    /// The SLOT (stable across rebuilds by id) once the surface reconciled;
    /// the pre-order position inside a fresh `Built`.
    pub index: u32,
    pub id: String,
    /// The native kind painted (`Box`, `Text`, `Button`, …, `Extension`).
    pub component: String,
    /// The synthetic part of a native (`Tabs/tab`, `Input/label`).
    pub part: Option<String>,
    /// The id of the native that owns the part.
    pub owner: Option<String>,
    pub owner_component: Option<String>,
    /// For `Extension` nodes: the extension's catalog id and native kind.
    pub catalog_id: Option<String>,
    pub extension_kind: Option<String>,
    pub depth: u32,
    pub parent: Option<u32>,
    pub children: Vec<u32>,
    pub layer: u32,
    pub kind: NodeKind,
    /// Props with bindings, calls and `$string.<id>` resolved.
    pub props: Props,
    /// The structural style (author's + template's), bindings resolved,
    /// token refs NOT resolved, conditions nested.
    pub base_style: Props,
    /// The keys of `base_style` a builder only DEFAULTED (`style_default`):
    /// the native's own root recipe wins over them (an author's key wins
    /// over the recipe).
    pub default_keys: Vec<String>,
    /// The native's own root recipe (Text/root for its variant).
    pub own_query: Option<RecipeQuery>,
    /// The macro or native PART recipe (Badge/label, Tabs/tab).
    pub part_query: Option<RecipeQuery>,
    /// #EXP-1760: a native part of a MACRO ROOT (an IconPicker's Popover
    /// content) also answers to `<Macro>/<part>`, layered over the native's
    /// part recipe.
    pub macro_query: Option<RecipeQuery>,
    /// VAPP-163: the `base_style` keys the author wrote ON the macro node
    /// (`recipe.authored`): they win over the part recipe.
    pub authored_keys: Vec<String>,
    pub hidden: bool,
    pub lines: Option<u32>,
    pub pressable: bool,
    /// The data scope (template item pointer) bindings resolved against.
    pub scope: String,
    /// Where the node's SOURCE `UiNode` lives when its id is an instance id
    /// (a template item's descendants, a Table slot cell's controls carry
    /// `<sourceId><suffix>`). `None` = the id itself names a node of the
    /// surface's tree (or the node is a synthetic part).
    pub source: Option<SourceRef>,
    /// The `on` map of the source node (events route through the owner).
    pub on: Option<IndexMap<String, Value>>,
    pub accessibility: Option<Value>,
    /// The overlay node this node opens (a trigger slot's root).
    pub trigger_for: Option<String>,
    /// The enclosing Form's id (fields and submit buttons).
    pub form: Option<String>,
    /// EXP-1653: `disabled` came from the enclosing Form, not the author.
    /// Behaviour sees it; recipe PROP conditions (`when: {disabled: true}`)
    /// do not, like web, where only the `disabled` state reaches the parts.
    pub form_disabled: bool,
    /// A live region: `polite | assertive` (Text `live`, Toast, Form errors).
    pub live: Option<String>,
    /// #PERF-16: a windowed List's row kept as it is: this build node only
    /// stands for the existing slot (and its whole subtree), which the
    /// reconcile keeps untouched ([`BuildContext::kept_rows`]).
    pub kept: Option<u32>,
}

/// #PERF-16: a windowed List's row a re-window keeps (its slot and the place
/// it was built at: the row is kept only at the same `posInSet`/`setSize`).
#[derive(Debug, Clone, PartialEq)]
pub struct KeptRow {
    pub slot: u32,
    /// The List's id.
    pub list: String,
    pub pos_in_set: Option<u64>,
    pub set_size: Option<u64>,
}

/// The source of an instance node: the source node's id and the template
/// component whose reduced tree holds it (`None` = the surface's tree).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    pub id: String,
    pub template: Option<String>,
}

/// #LOGS-9: template item instances kept between builds
/// ([`LocalState::items`]). Per template container, the items of the
/// current build and of the one before (a build takes an item from either;
/// what neither took is dropped), so it holds about one window per List.
/// [`Self::clear`] whenever the surface's templates are replaced.
#[derive(Debug, Clone, Default)]
pub(crate) struct ItemInstances {
    build: u64,
    by_container: HashMap<String, ContainerItems>,
    /// #EXP-2681: items instanced anew (no kept instance fitted).
    pub(crate) instanced: u64,
}

#[derive(Debug, Clone, Default)]
struct ContainerItems {
    build: u64,
    current: HashMap<String, std::sync::Arc<ItemInstance>>,
    previous: HashMap<String, std::sync::Arc<ItemInstance>>,
    /// #EXP-2681: an item's other shape (another `visible` set: a row's
    /// hover gear shown or not), so a row that flips back reuses it.
    other: HashMap<String, std::sync::Arc<ItemInstance>>,
}

impl ContainerItems {
    /// A new build: the last build's items become the previous ones (what
    /// neither build took is dropped, its other shape with it).
    fn rotate(&mut self, build: u64) {
        if self.build != build {
            self.previous = std::mem::take(&mut self.current);
            self.build = build;
            let (current, previous) = (&self.current, &self.previous);
            self.other.retain(|k, _| current.contains_key(k) || previous.contains_key(k));
        }
    }
}

/// One instanced item: the template it came from (by address, valid until
/// the templates are replaced), the instance, and the sources it recorded.
#[derive(Debug)]
pub(crate) struct ItemInstance {
    template: usize,
    node: UiNode,
    sources: HashMap<String, SourceRef>,
    /// #EXP-2457: the `visible` of every template node with one, in walk
    /// order, as the item's data had it when it was instanced: a hidden
    /// node's subtree is not instanced ([`instance_pruned`]). `None` =
    /// instanced whole.
    shown: Option<Vec<bool>>,
}

impl ItemInstances {
    /// The templates were replaced: no instance is valid any more.
    pub(crate) fn clear(&mut self) {
        self.by_container.clear();
    }

    /// A build starts. Containers no build took items from for a while (a
    /// nested list's rows scrolled away) let go of theirs.
    fn next_build(&mut self) {
        self.build += 1;
        if self.by_container.len() > 64 {
            let build = self.build;
            self.by_container.retain(|_, items| build - items.build <= 64);
        }
    }

    /// The kept instance of item `suffix` of `template` that shows `shown`
    /// (its last shape or, #EXP-2681, the one before: a hover's row flips
    /// between two).
    fn take(&mut self, container: &str, suffix: &str, template: usize, shown: &[bool]) -> Option<std::sync::Arc<ItemInstance>> {
        let build = self.build;
        let items = self.by_container.get_mut(container)?;
        items.rotate(build);
        let fits = |item: &std::sync::Arc<ItemInstance>| item.template == template && item.shown.as_deref() == Some(shown);
        let last = items.current.get(suffix).cloned().or_else(|| items.previous.remove(suffix));
        if let Some(item) = last.as_ref().filter(|item| fits(item)) {
            items.current.insert(suffix.to_string(), item.clone());
            return Some(item.clone());
        }
        let Some(other) = items.other.get(suffix).filter(|item| fits(item)).cloned() else {
            // Neither fits: the caller instances it anew; the last shape
            // waits as the other.
            if let Some(last) = last.filter(|last| last.template == template) {
                items.other.insert(suffix.to_string(), last);
            }
            return None;
        };
        // The other shape comes back; the last one waits as the other.
        match last {
            Some(last) => items.other.insert(suffix.to_string(), last),
            None => items.other.remove(suffix),
        };
        items.current.insert(suffix.to_string(), other.clone());
        Some(other)
    }

    fn keep(&mut self, container: &str, suffix: &str, item: std::sync::Arc<ItemInstance>) {
        let build = self.build;
        let items = self.by_container.entry(container.to_string()).or_default();
        items.rotate(build);
        let last = items.current.insert(suffix.to_string(), item.clone()).or_else(|| items.previous.remove(suffix));
        if let Some(last) = last.filter(|last| last.template == item.template && last.shown != item.shown) {
            items.other.insert(suffix.to_string(), last);
        }
        // An `other` of this very shape is the one just replaced.
        if items.other.get(suffix).is_some_and(|o| o.shown == item.shown) {
            items.other.remove(suffix);
        }
    }

    /// #EXP-2681: item `suffix` stays in the tree untouched (a kept row):
    /// its instances stay kept too.
    fn touch(&mut self, container: &str, suffix: &str) {
        let build = self.build;
        let Some(items) = self.by_container.get_mut(container) else { return };
        items.rotate(build);
        if !items.current.contains_key(suffix) {
            if let Some(item) = items.previous.remove(suffix) {
                items.current.insert(suffix.to_string(), item);
            }
        }
    }
}

/// How an overlay layer is placed.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerPlacement {
    /// Centred in the viewport (Dialog).
    Centered,
    /// Pinned to one viewport edge (Drawer).
    Edge(OverlaySide),
    /// Against the anchor node's frame (Popover, Tooltip, menus, pickers).
    Anchored { anchor: u32, side: OverlaySide, align: OverlayAlign },
    /// Against a point (a context Menu opened at the pointer).
    AtPoint { x: f32, y: f32 },
    /// The toast stack (bottom-centre on phones, bottom-end from `md`),
    /// `order` 0 = nearest the edge.
    Toast { order: u32 },
}

/// Which band a layer stacks in: base < overlay < toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerClass {
    Overlay,
    Toast,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec {
    pub layer: u32,
    pub root: u32,
    pub kind: String,
    pub owner: String,
    pub placement: LayerPlacement,
    pub class: LayerClass,
    /// Dialog/Drawer: a scrim under it, the focus trapped inside.
    pub modal: bool,
    /// Escape / a scrim press / a drag closes it.
    pub dismissible: bool,
    /// The popup is at least as wide as its anchor (Select, pickers).
    pub match_anchor_width: bool,
    /// The popup is EXACTLY as wide as its anchor (Popover
    /// `matchAnchorWidth`: the IDE's typeahead at the composer card's width),
    /// re-measured every pass against the anchor's frame.
    pub exact_anchor_width: bool,
    /// The layer's body that scrolls when the content is taller than the
    /// viewport (Dialog/Drawer `body`, a popup list).
    pub scroll_body: Option<u32>,
    /// #EXP-1629: the gap to the anchor when not the overlay default (a
    /// `row` Select's popup hangs right off its value: `selectRowPopupOffset`).
    pub offset: Option<f32>,
    /// #EXP-1629: how close to the view's edges it may go when not the
    /// overlay default (`selectRowPopupMargin`).
    pub margin: Option<f32>,
    /// #EXP-1765: how far the popup's aligned edge sits OUTSIDE its anchor's
    /// (a `pill` Select's border box starts a hairline before the pill:
    /// `selectPillPopupInset`, the IDE popover's ring outside its content).
    pub inset: Option<f32>,
    /// The side is LOGICAL (a submenu opens at the inline end): right in
    /// LTR, left in RTL.
    pub mirror: bool,
    /// #EXP-2549: a `panel` Dialog: `Some(false)` = the centred
    /// `panel_frame` (it grows with the view), `Some(true)` = the full-screen
    /// sheet below `sm` (its content inset by the safe area).
    pub panel: Option<bool>,
}

/// A windowed list's state for one build.
#[derive(Debug, Clone, PartialEq)]
pub struct ListSpec {
    pub node: u32,
    /// The scroll key (the List's or the Table's id).
    pub id: String,
    pub keys: std::sync::Arc<Vec<String>>,
    pub range: VisibleRange,
    pub offsets: std::sync::Arc<Vec<f32>>,
    /// The content extent on the list's axis (height, or width when
    /// `horizontal`).
    pub content_height: f32,
    pub windowed: bool,
    /// Round 2: a horizontal List windows on x.
    pub horizontal: bool,
    /// The gap the offsets use (a `divided` list adds the hairline).
    pub gap: f32,
    /// The DATA index of each row position (`scrollToIndex` takes data
    /// indices): `None` = position i is item i (minus static children).
    pub data_index: Option<std::sync::Arc<Vec<Option<usize>>>>,
    /// Row positions of the section headers (ascending).
    pub headers: std::sync::Arc<Vec<usize>>,
    /// `stickyHeaders`: the header pinned at the scroll offset.
    pub sticky: bool,
    /// Static children before the template items (List).
    pub static_count: usize,
}

/// Round 2 (§5): where a windowed list's viewport comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum ListViewSource {
    /// The list scrolls itself (bounded and taller content).
    Own,
    /// Its nearest scrolling ancestor `id`; `rel` = the list's content
    /// start inside that ancestor's content.
    Ancestor { id: String, rel: f32 },
    /// The host viewport (`Surface::set_surface_scroll`); `rel` = the
    /// list's content start in the surface.
    Host { rel: f32 },
}

/// A list's viewport on its axis, recorded after each pass.
#[derive(Debug, Clone, PartialEq)]
pub struct ListView {
    pub source: ListViewSource,
    pub viewport: f32,
}

/// A form field's validation state after a submit: its failed messages.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldErrors {
    pub name: String,
    /// Every failing `error` message, in checks order (a Form's summary;
    /// empty = nothing blocks, the entry only carries an advisory).
    pub messages: Vec<String>,
    /// Round 9 §6.6: the ONE message the field paints, of any severity;
    /// `None` = every one of `messages` (a FileUpload's refused files).
    pub shown: Option<FieldMessage>,
}

/// Round 9 §6.6 (`fieldChecks`): a field's shown check result. `severity` is
/// `error`, `warning` or `info`; the last two are advisory: the `error` part
/// in that recipe state, never the `invalid` state, never blocking.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldMessage {
    pub severity: String,
    pub message: String,
}

/// VAPP-279: a strip tab's reorder drag, from its start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabDrag {
    /// The dragged tab's slot among the visible ones.
    pub from_slot: usize,
    /// The `tabs` array index of each visible slot, in strip order.
    pub slots: Vec<usize>,
    /// Each visible item's centre x at the start (screen px).
    pub centers: Vec<f32>,
    /// The strip order (array indexes, hidden ones too) at the start.
    pub order: Vec<usize>,
    pub rtl: bool,
}

/// FEED-200: a `swipeable` Tabs as measured after a pass (`Surface::fit_tab_pagers`):
/// the panels' width, the reading direction and each tab's header span
/// (`tabs` array index → `(x, y, w, h)` from the list's origin; `None` =
/// not drawn, a strip tab folded into `+N`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabPager {
    pub width: f32,
    pub rtl: bool,
    pub spans: Vec<Option<(f32, f32, f32, f32)>>,
}

/// Local UI state the core owns (never sent to the producer unless bound).
#[derive(Debug, Clone, Default)]
pub struct LocalState {
    pub tabs: HashMap<String, String>,
    /// VAPP-279: a `strip` Tabs' visible tabs (`tabs` array indexes; the
    /// rest fold into `+N`), refitted after each pass; absent = all.
    pub tab_fit: HashMap<String, Vec<usize>>,
    /// VAPP-279: a strip's live drag preview: the `tabs` array indexes in
    /// strip order while a reorder drag moves (absent = the array order).
    pub tab_order: HashMap<String, Vec<usize>>,
    /// VAPP-279: reorder drags in progress per Tabs id.
    pub tab_drags: HashMap<String, TabDrag>,
    /// EXP-1832: a reorderable List's drag in progress, by List id
    /// (`Surface::list_drag`).
    pub list_drags: HashMap<String, crate::list_reorder::ListDragState>,
    /// FEED-200: a swipeable Tabs' live swipe: the DRAWN offset (screen px,
    /// `swipe::swipe_offset`) while a finger is down; absent = at rest.
    pub tab_swipe: HashMap<String, f32>,
    /// FEED-200: each swipeable Tabs' measured pager.
    pub tab_pager: HashMap<String, TabPager>,
    pub accordion: HashMap<String, Vec<String>>,
    pub carousel: HashMap<String, i64>,
    pub open: HashMap<String, bool>,
    pub pressed_toggles: HashMap<String, bool>,
    /// VAPP-162: Button `hold` gestures per button id (`Surface::hold`).
    pub holds: HashMap<String, crate::hold::HoldTracker>,
    pub lists: HashMap<String, ListWindow>,
    /// Any scroll container's offset by node id (x, y).
    pub scroll: HashMap<String, (f32, f32)>,
    /// #EXP-1804: the `follow` scroll containers (a CodeBlock body) the
    /// person scrolled up from the bottom: they stop following until
    /// scrolled back to it.
    pub unfollowed: std::collections::HashSet<String>,
    /// A searchable Select's query / a ChipInput's typed text.
    pub query: HashMap<String, String>,
    /// A calendar's visible month (year, month 1–12).
    pub month: HashMap<String, (i32, u32)>,
    /// A DateRangePicker's first pick, waiting for the second.
    pub range_anchor: HashMap<String, String>,
    /// The open submenu of a menu (item index).
    pub submenu: HashMap<String, usize>,
    /// #EXP-1629: each open menu's item `preview` state (which row's shows).
    pub menu_preview: HashMap<String, crate::menu_preview::MenuPreview>,
    /// EXP-1259: the highlighted row of a SearchList (by its id) or of a
    /// searchable submenu (by its `search` part's id), a position in the
    /// FILTERED rows.
    pub active: HashMap<String, usize>,
    /// Where a context Menu was opened (surface coordinates).
    pub context_point: HashMap<String, (f32, f32)>,
    /// The host's latest value of a field (text inputs are host-owned).
    pub field_values: HashMap<String, Value>,
    /// Failed checks per field id, set by a refused submit.
    pub errors: HashMap<String, FieldErrors>,
    /// Unbound Table sort and selection.
    pub sort: HashMap<String, (String, String)>,
    pub selected: HashMap<String, Vec<String>>,
    /// Unbound ChipInput values and FileUpload files.
    pub chips: HashMap<String, Vec<String>>,
    pub files: HashMap<String, Vec<Value>>,
    /// CodeBlocks whose copy button shows `copied`.
    pub copied: HashMap<String, bool>,
    /// The child keys of a container with STATIC children (per reduce).
    pub static_keys: HashMap<String, std::sync::Arc<Vec<String>>>,
    /// Round 2: each windowed list's viewport (own, ancestor or host).
    pub list_views: HashMap<String, ListView>,
    /// The host's scroll offset of the whole surface (x, y); `None` = the
    /// host never set one (a page-scrolled list then takes the offset the
    /// host gives the list itself, `Surface::scroll`).
    pub surface_scroll: Option<(f32, f32)>,
    /// Resizable sizes moved by a drag or a key (unbound groups, and the
    /// live sizes during a drag).
    pub sizes: HashMap<String, Vec<f64>>,
    /// Resizable drags in progress: handle id → the sizes at the START.
    pub drags: HashMap<String, Vec<f64>>,
    /// The last pass placed a `position: sticky` node (a scroll lays out again).
    pub sticky_any: bool,
    /// Template item keys and child keys per (array, key) / (node, scope),
    /// valid while the data model's version holds: a scroll step over a
    /// 100,000-item list never re-keys it.
    pub key_cache: HashMap<String, (u64, std::sync::Arc<Vec<String>>)>,
    /// #LOGS-9: the template items the last builds instanced, per template
    /// container: a re-windowed List takes its staying rows' instances
    /// back and instances only the rows entering its window.
    pub(crate) items: ItemInstances,
    /// #EXP-1629: the open Selects whose list has options below its
    /// visible end (the last pass's; its bottom `fade` shows).
    pub select_fade: std::collections::HashSet<String>,
}

pub struct BuildContext<'a> {
    /// Round 9 §6.8: a reactive failure, with the node it hit.
    pub on_failure: &'a dyn Fn(&crate::data::Failure, &str),
    /// Round 9 §6.5: the host's routing of reactive calls.
    pub route: Option<&'a dyn Fn(crate::data::RoutedCall) -> crate::data::RouteAnswer>,
    /// Round 9 §5.5: the surface's default catalog.
    pub catalog_id: &'a str,
    pub view: &'a CatalogView,
    pub recipes: &'a RecipeIndex,
    pub data: &'a Value,
    pub local: &'a mut LocalState,
    /// A template component by id, reduced into a normalized subtree
    /// (borrowed: an item instantiates it without copying it first).
    pub template: &'a dyn Fn(&str) -> Option<&'a UiNode>,
    pub viewport_height: f32,
    /// Round 2: the viewport width (horizontal windows).
    pub viewport_width: f32,
    /// `$control.hairline` (Resizable handles, list dividers) and
    /// `$control.row` (the extent of an unmeasured list item).
    pub hairline: f32,
    pub row_extent: f32,
    /// EXP-1259: a menu row's height (a searchable submenu's list window):
    /// the theme's `Menu/item` height, else `$control.buttonSm` (#EXP-2419).
    pub menu_row: f32,
    /// VAPP-162: `$control.tabBar`, the item height of a vertical `bar`
    /// Segmented (the navigation rail).
    pub tab_bar: f32,
    /// EXP-1548: `$control.checkbox`, the width of a Table's selection
    /// column (part of the table's minimum width).
    pub checkbox: f32,
    /// #EXP-2204: `$control.input`, the LogLines toolbar's height.
    pub control_input: f32,
    /// The theme's default gap for `List` items per `gap` enum, in px.
    pub gap_px: &'a dyn Fn(&str) -> f32,
    /// Expand form controls into label/field/description parts (a themed
    /// surface); off = geometry mode, every native is ONE measured leaf.
    pub expand_controls: bool,
    /// The surface's built-in string table.
    pub strings: &'a StringTable,
    /// The active breakpoint (`None` = base) for responsive native props.
    pub breakpoint: Option<String>,
    /// The surface locale (week start).
    pub locale: &'a str,
    /// The surface is at least `md` wide (the toast stack sits bottom-end).
    pub wide: bool,
    /// #EXP-2460: a press Menu opens as a bottom action sheet (a touch
    /// phone; [`crate::overlay::menu_presents_as_sheet`]).
    pub menu_sheet: bool,
    /// Today as `yyyy-mm-dd` (the host's clock; calendars open on it).
    pub today: Option<String>,
    /// Round 2: the surface formatter (Table cells, NumberField, chart
    /// ticks, pickers, calendar names, the format functions).
    pub formatter: &'a dyn crate::format::Formatter,
    /// The clock (epoch ms) relative times read.
    pub now: f64,
    /// Bumped on every write to the data model (the key caches' version).
    pub data_version: u64,
    /// VAPP-200: a read-only surface: every writing control builds as
    /// `disabled: true` ([`crate::read_only::disables`]).
    pub read_only: bool,
    /// #PERF-16: when a rebuild only re-windows (no other input moved since
    /// the last build), the rows of the windowed Lists the surface may keep
    /// as they are, by row id.
    pub kept_rows: Option<&'a HashMap<String, KeptRow>>,
}

pub struct Built {
    pub nodes: Vec<LNode>,
    pub layers: Vec<LayerSpec>,
    pub lists: Vec<ListSpec>,
    /// A native read a responsive prop: a breakpoint change rebuilds.
    pub responsive: bool,
    /// Text whose live region announces when it changes: id → (text, live).
    pub toasts: Vec<ToastSpec>,
    /// Literal Table rows as data scopes (`/$row/<table>/<i>` → the row):
    /// events resolve against them after the build.
    pub row_scopes: HashMap<String, Value>,
    /// Form id → (disabled, busy), seeded into a later subtree rebuild.
    pub forms: HashMap<String, (bool, bool)>,
    /// VAPP-103: what the build refused (template items past the limit).
    pub issues: Vec<crate::types::ReduceIssue>,
    /// VAPP-276: the node ids overlays are anchored to (`anchor`): a subtree
    /// rebuild over one of them rebuilds fully (the link is the full build's).
    pub anchors: Vec<String>,
    /// #PERF-15: the data pointers each node's build read, by node id
    /// (`""` = outside any node): a data write rebuilds its readers only.
    pub deps: HashMap<String, Vec<String>>,
}

/// What a SUBTREE rebuild inherits from the full build: the enclosing
/// Forms' flags and the literal Table rows.
#[derive(Debug, Clone, Default)]
pub struct BuildSeed {
    pub row_scopes: HashMap<String, Value>,
    pub forms: HashMap<String, (bool, bool)>,
}

/// An open Toast the host times (`duration` 0 = sticky).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToastSpec {
    pub id: String,
    pub duration_ms: f64,
    #[serde(rename = "type")]
    pub kind: String,
}

pub(crate) struct Builder<'a, 'b> {
    pub(crate) ctx: &'b mut BuildContext<'a>,
    pub(crate) nodes: Vec<LNode>,
    pub(crate) layers: Vec<LayerSpec>,
    pub(crate) lists: Vec<ListSpec>,
    pub(crate) responsive: bool,
    pub(crate) toasts: Vec<ToastSpec>,
    /// Toast nodes waiting for the toast band (built after every overlay).
    pub(crate) pending_toasts: Vec<(u32, UiNode)>,
    /// The next layer number (layers nest: a submenu opens inside a menu).
    pub(crate) next_layer: u32,
    /// Literal Table rows as data scopes (`/$row/<table>/<i>` → the row).
    pub(crate) row_scopes: HashMap<String, Value>,
    /// Form id → (disabled, busy), for the fields and buttons inside.
    pub(crate) forms: HashMap<String, (bool, bool)>,
    /// Instance id → its source (filled by [`Builder::instance`]).
    pub(crate) sources: HashMap<String, SourceRef>,
    /// #LOGS-9: the kept template items this build took, whose sources
    /// count as [`Self::sources`] ([`Builder::source_of`]) without being
    /// copied into it.
    pub(crate) item_sources: Vec<std::sync::Arc<ItemInstance>>,
    /// Template item suffixes per array (and key) for this build.
    pub(crate) suffixes: HashMap<String, std::sync::Arc<Vec<String>>>,
    /// The flex gap of each windowed container (its spacers subtract it).
    pub(crate) flex_gaps: HashMap<u32, f32>,
    /// VAPP-103: template items this build instantiated (`maxTemplateItems`).
    pub(crate) template_items: usize,
    /// VAPP-103 rfix: the nodes this build holds (`maxComponents`): the
    /// reduced tree's, plus every instantiated item's template subtree (a
    /// 500-node row × 1000 items never builds).
    pub(crate) template_nodes: usize,
    /// An item was refused: every later one is too (the rest).
    pub(crate) template_refused: bool,
    /// What the build refused (template items past the limit).
    pub(crate) issues: Vec<crate::types::ReduceIssue>,
    /// VAPP-276: Popovers / Menus whose `anchor` names a node elsewhere,
    /// linked once the whole tree is built.
    pub(crate) anchor_links: Vec<AnchorLink>,
    /// #PERF-15: the pointers read since the last flush, the node being
    /// built (innermost last) and what each node read.
    pub(crate) reads: std::cell::RefCell<Vec<String>>,
    pub(crate) read_owner: Vec<String>,
    pub(crate) deps: HashMap<String, Vec<String>>,
}

/// VAPP-276: an overlay opened against a node named by its `anchor` prop.
#[derive(Debug, Clone)]
pub(crate) struct AnchorLink {
    /// The anchor node's id.
    pub target: String,
    /// The overlay's id.
    pub owner: String,
    /// The open layer's root (`None` = closed).
    pub root: Option<u32>,
    pub open: bool,
    /// `openOn: hover`: the anchor opens it on hover, not press.
    pub hover: bool,
}

/// The nodes of a template subtree (children and slots; iterative).
pub(crate) fn subtree_nodes(root: &UiNode) -> usize {
    let mut count = 0;
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        count += 1;
        stack.extend(n.children.iter());
        stack.extend(n.slots.iter().flat_map(|s| s.values()));
    }
    count
}

pub(crate) fn obj(v: Value) -> Props {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn with_suffix(node: &UiNode, suffix: &str, template: Option<&str>, sources: &mut HashMap<String, SourceRef>) -> UiNode {
    // #LOGS-7: the node alone (its children and slots are instanced below),
    // never a deep copy of its subtree at every depth.
    let mut out = UiNode {
        id: format!("{}{suffix}", node.id),
        component: node.component.clone(),
        props: node.props.clone(),
        style: node.style.clone(),
        visible: node.visible.clone(),
        on: node.on.clone(),
        accessibility: node.accessibility.clone(),
        children: Vec::new(),
        slots: None,
        template: node.template.clone(),
        recipe: node.recipe.clone(),
        metadata: node.metadata.clone(),
    };
    // An id that is already an instance keeps ITS source (a Table slot
    // inside a template row); an original id is its own source.
    let source = sources.get(&node.id).cloned().unwrap_or_else(|| SourceRef { id: node.id.clone(), template: template.map(str::to_string) });
    sources.insert(out.id.clone(), source);
    out.children = node.children.iter().map(|c| with_suffix(c, suffix, template, sources)).collect();
    if let Some(slots) = &node.slots {
        out.slots = Some(slots.iter().map(|(k, v)| (k.clone(), with_suffix(v, suffix, template, sources))).collect());
    }
    out
}

/// #EXP-2457: [`with_suffix`], but a hidden child of a plain Box (its
/// `visible` false for the item, `shown`) is instanced alone, without its
/// subtree: the build skips it (its `visible` is evaluated again there,
/// where the read is recorded), so its subtree is never read. A row
/// template holding a variant per kind instances one variant, not all.
/// Only under Boxes, which build their children in the item's own scope
/// (a Table's or a List's slots build in rows of their own).
fn instance_pruned(node: &UiNode, suffix: &str, template: Option<&str>, sources: &mut HashMap<String, SourceRef>, shown: &mut dyn FnMut(&UiNode) -> bool) -> UiNode {
    if !prunes(node) {
        return with_suffix(node, suffix, template, sources);
    }
    let mut out = suffixed(node, suffix, template, sources);
    out.children = node.children.iter().map(|c| if c.visible.is_some() && !shown(c) { suffixed(c, suffix, template, sources) } else { instance_pruned(c, suffix, template, sources, shown) }).collect();
    out
}

/// A plain Box: its children build as its children, in its scope.
fn prunes(node: &UiNode) -> bool {
    node.component == "Box" && node.template.is_none() && node.slots.is_none()
}

/// `node` alone (no children, no slots) with `suffix`, its source recorded.
fn suffixed(node: &UiNode, suffix: &str, template: Option<&str>, sources: &mut HashMap<String, SourceRef>) -> UiNode {
    let out = UiNode {
        id: format!("{}{suffix}", node.id),
        component: node.component.clone(),
        props: node.props.clone(),
        style: node.style.clone(),
        visible: node.visible.clone(),
        on: node.on.clone(),
        accessibility: node.accessibility.clone(),
        children: Vec::new(),
        slots: None,
        template: node.template.clone(),
        recipe: node.recipe.clone(),
        metadata: node.metadata.clone(),
    };
    let source = sources.get(&node.id).cloned().unwrap_or_else(|| SourceRef { id: node.id.clone(), template: template.map(str::to_string) });
    sources.insert(out.id.clone(), source);
    out
}

/// The `visible` of every template node [`instance_pruned`] asks about, in
/// its order.
fn shown_walk(node: &UiNode, shown: &mut dyn FnMut(&UiNode) -> bool, out: &mut Vec<bool>) {
    if !prunes(node) {
        return;
    }
    for c in &node.children {
        if c.visible.is_some() {
            let v = shown(c);
            out.push(v);
            if !v {
                continue;
            }
        }
        shown_walk(c, shown, out);
    }
}

/// The overlay natives whose content lives in a layer.
pub const OVERLAYS: &[&str] = &["Dialog", "Drawer", "Popover", "Tooltip", "Menu"];

/// The form fields a Form collects (when they carry a `name`).
pub const FORM_FIELDS: &[&str] =
    &["Input", "Textarea", "NumberField", "Checkbox", "Radio", "ChoiceTiles", "Switch", "Select", "ChipInput", "DatePicker", "DateRangePicker", "TimePicker", "FileUpload", "Slider"];

/// Text props (`string`/`markdown` schemas) bound to a number or a boolean
/// show its [`crate::format::display_string`] (`412`, `true`): painters read
/// strings.
pub(crate) fn display_text_props(def: &crate::types::ComponentDef, props: &mut Props) {
    for (k, v) in props.iter_mut() {
        if matches!(v, Value::Number(_) | Value::Bool(_)) && def.props.get(k).is_some_and(|s| s.type_ == "string" || s.type_ == "markdown") {
            *v = Value::String(crate::format::display_string(v));
        }
    }
}

pub(crate) fn str_prop<'p>(props: &'p Props, key: &str) -> Option<&'p str> {
    props.get(key).and_then(Value::as_str)
}

/// The props a recipe's `when` reads: the author's, without a `disabled`
/// only the enclosing Form injected (EXP-1653).
pub(crate) fn recipe_props(props: &Props, form_disabled: bool) -> std::borrow::Cow<'_, Props> {
    if !form_disabled {
        return std::borrow::Cow::Borrowed(props);
    }
    let mut own = props.clone();
    own.remove("disabled");
    std::borrow::Cow::Owned(own)
}

pub(crate) fn bool_prop(props: &Props, key: &str) -> bool {
    props.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub(crate) fn js(v: &Value) -> String {
    crate::json::to_js_string(v)
}

impl<'a, 'b> Builder<'a, 'b> {
    /// #EXP-2457: a template container read the SHAPE of the array at
    /// `base`: its length and, per item, the `fields` (item-relative
    /// pointers: the template `key`, a List's `sectionBy`). A write inside
    /// an item elsewhere leaves its own build as it was ([`shape_read`]).
    pub(crate) fn note_shape(&self, base: &str, fields: &[Option<&str>]) {
        self.reads.borrow_mut().push(shape_read(base, fields));
    }

    /// #PERF-15: the reads so far belong to the node being built.
    fn flush_reads(&mut self) {
        let reads = std::mem::take(self.reads.get_mut());
        if !reads.is_empty() {
            let owner = self.read_owner.last().cloned().unwrap_or_default();
            self.deps.entry(owner).or_default().extend(reads);
        }
    }

    /// #PERF-15: the build's reads by node, deduplicated.
    fn take_deps(&mut self) -> HashMap<String, Vec<String>> {
        self.flush_reads();
        let mut deps = std::mem::take(&mut self.deps);
        for reads in deps.values_mut() {
            reads.sort_unstable();
            reads.dedup();
        }
        deps
    }

    pub(crate) fn resolve_ctx<'s>(&'s self, scope: &'s str) -> ResolveContext<'s> {
        let ctx = ResolveContext::new(self.ctx.data, scope).with_reads(&self.reads).with_strings(self.ctx.strings).with_formatter(self.ctx.formatter).with_now(self.ctx.now).with_catalog(self.ctx.catalog_id, None);
        let ctx = match self.ctx.route {
            Some(route) => ctx.with_route(route),
            None => ctx,
        };
        match row_scope_root(scope).and_then(|root| self.row_scopes.get_key_value(root)) {
            Some((root, row)) => ctx.with_overlay(root, row),
            None => ctx,
        }
    }

    pub(crate) fn resolve(&self, value: &Value, scope: &str) -> Option<Value> {
        resolve_value(value, &self.resolve_ctx(scope))
    }

    pub(crate) fn resolve_map(&self, map: &Props, scope: &str) -> Props {
        obj(resolve_value(&Value::Object(map.clone()), &self.resolve_ctx(scope)).unwrap_or(Value::Null))
    }

    /// A built-in string by id.
    pub(crate) fn string(&self, id: &str) -> String {
        self.ctx.strings.get(id).cloned().unwrap_or_else(|| id.to_string())
    }

    /// A built-in string with its `{name}` placeholders filled
    /// (`strings::format_string`), e.g. `removeItem` = "Remove {name}".
    pub(crate) fn string_with(&self, id: &str, params: &[(&str, &str)]) -> String {
        let params: Map<String, Value> = params.iter().map(|(k, v)| (k.to_string(), Value::String(v.to_string()))).collect();
        crate::strings::format_string(&self.string(id), &params)
    }

    /// An INSTANCE of `node` (every id + `suffix`), its sources recorded:
    /// `template` = the template component the original ids belong to
    /// (`None` = the surface's tree).
    pub(crate) fn instance(&mut self, node: &UiNode, suffix: &str, template: Option<&str>) -> UiNode {
        self.own_item_sources();
        with_suffix(node, suffix, template, &mut self.sources)
    }

    /// An instance's source ([`Self::sources`], then the kept items').
    fn source_of(&self, id: &str) -> Option<&SourceRef> {
        self.sources.get(id).or_else(|| self.item_sources.iter().rev().find_map(|item| item.sources.get(id)))
    }

    /// The kept items' sources copied into [`Self::sources`] (an instance
    /// made from the tree reads and writes it directly).
    fn own_item_sources(&mut self) {
        for item in std::mem::take(&mut self.item_sources) {
            self.sources.extend(item.sources.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }

    /// #LOGS-9: template item `suffix` of `container` ([`Self::instance`]),
    /// taken from the last builds when it was instanced from this template.
    /// Only while none of the template's ids has a source of its own in this
    /// build (then its instance and its sources come out the same).
    fn item_instance(&mut self, container: &str, tpl: &UiNode, suffix: &str, component: &str, scope: &str) -> std::sync::Arc<ItemInstance> {
        let template = tpl as *const UiNode as usize;
        if self.ids_unsourced(tpl) {
            // #EXP-2457: what the item's data shows of the template now.
            let mut now = Vec::new();
            {
                let ctx = ResolveContext { reads: None, ..self.resolve_ctx(scope) };
                shown_walk(tpl, &mut |n: &UiNode| crate::data::is_visible(n.visible.as_ref(), &ctx), &mut now);
            }
            let item = match self.ctx.local.items.take(container, suffix, template, &now) {
                Some(item) => item,
                None => {
                    self.ctx.local.items.instanced += 1;
                    let mut sources = HashMap::new();
                    let node = {
                        let ctx = ResolveContext { reads: None, ..self.resolve_ctx(scope) };
                        instance_pruned(tpl, suffix, Some(component), &mut sources, &mut |n: &UiNode| crate::data::is_visible(n.visible.as_ref(), &ctx))
                    };
                    let item = std::sync::Arc::new(ItemInstance { template, node, sources, shown: Some(now) });
                    self.ctx.local.items.keep(container, suffix, item.clone());
                    item
                }
            };
            self.item_sources.push(item.clone());
            return item;
        }
        let node = self.instance(tpl, suffix, Some(component));
        std::sync::Arc::new(ItemInstance { template, node, sources: HashMap::new(), shown: None })
    }

    /// No node of `tpl` has a source of its own in this build (its
    /// instances then record the template's ids as their sources).
    fn ids_unsourced(&self, tpl: &UiNode) -> bool {
        self.source_of(&tpl.id).is_none() && tpl.children.iter().all(|c| self.ids_unsourced(c)) && tpl.slots.iter().flat_map(|s| s.values()).all(|c| self.ids_unsourced(c))
    }

    pub(crate) fn push(&mut self, mut node: LNode) -> u32 {
        let index = self.nodes.len() as u32;
        node.index = index;
        if let Some(p) = node.parent {
            self.nodes[p as usize].children.push(index);
        }
        self.nodes.push(node);
        index
    }

    pub(crate) fn blank(&self, id: &str, component: &str, parent: Option<u32>, layer: u32, kind: NodeKind, scope: &str) -> LNode {
        let (depth, hidden, form) = parent
            .map(|p| {
                let pn = &self.nodes[p as usize];
                (pn.depth + 1, pn.hidden, pn.form.clone())
            })
            .unwrap_or((0, false, None));
        LNode {
            index: 0,
            id: id.to_string(),
            component: component.to_string(),
            part: None,
            owner: None,
            owner_component: None,
            catalog_id: None,
            extension_kind: None,
            depth,
            parent,
            children: Vec::new(),
            layer,
            kind,
            props: Map::new(),
            base_style: Map::new(),
            default_keys: Vec::new(),
            own_query: None,
            part_query: None,
            macro_query: None,
            authored_keys: Vec::new(),
            hidden,
            lines: None,
            pressable: false,
            scope: scope.to_string(),
            source: None,
            on: None,
            accessibility: None,
            trigger_for: None,
            form,
            form_disabled: false,
            live: None,
            kept: None,
        }
    }

    /// A synthetic part of `owner` under `parent`, id `<owner>.<part><suffix>`,
    /// with the owner's recipe for that part.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn part_in(&mut self, parent: u32, owner: &LNode, part: &str, component: &str, kind: NodeKind, style: Value, props: Value, suffix: &str) -> u32 {
        let id = format!("{}.{part}{suffix}", owner.id);
        let layer = self.nodes[parent as usize].layer;
        let mut n = self.blank(&id, component, Some(parent), layer, kind, &owner.scope);
        n.part = Some(part.to_string());
        n.owner = Some(owner.id.clone());
        n.owner_component = Some(owner.component.clone());
        n.base_style = obj(style);
        n.props = obj(props);
        let query_props = self.ctx.recipes.native_recipe_props(&owner.component, &recipe_props(&owner.props, owner.form_disabled));
        n.part_query = Some(RecipeQuery::new(owner.component.clone(), part, query_props, Vec::new()));
        // #EXP-1760: the owner is a macro's root (its own part query names
        // the macro): the macro styles this native part too.
        n.macro_query = owner.part_query.as_ref().filter(|q| q.part == "root" && q.component != owner.component).map(|q| RecipeQuery::new(q.component.clone(), part, q.props.clone(), Vec::new()));
        if let Some(l) = n.props.get("lines").and_then(Value::as_u64) {
            n.lines = Some(l as u32);
        }
        self.push(n)
    }

    /// [`Self::part_in`] directly under the owner.
    pub(crate) fn part(&mut self, owner: &LNode, part: &str, component: &str, kind: NodeKind, style: Value, props: Value) -> u32 {
        self.part_in(owner.index, owner, part, component, kind, style, props, "")
    }

    pub(crate) fn text_part(&mut self, parent: u32, owner: &LNode, part: &str, text: &str, variant: &str, suffix: &str) -> u32 {
        self.part_in(parent, owner, part, "Text", NodeKind::Leaf, json!({}), json!({"text": text, "variant": variant}), suffix)
    }

    /// An icon leaf part with the builtin glyph of `<Owner>.<slot>`.
    pub(crate) fn icon_part(&mut self, parent: u32, owner: &LNode, part: &str, glyph_slot: &str, suffix: &str) -> u32 {
        let name = builtin_icon(glyph_slot).unwrap_or("ui-icon-placeholder");
        self.part_in(parent, owner, part, "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": name, "size": "sm"}), suffix)
    }

    /// Round 2: an accessibility key the author did not set (a built-in
    /// label such as `$string.dialog` on a title-less Dialog).
    pub(crate) fn default_a11y(&mut self, index: u32, key: &str, value: Value) {
        let a = self.nodes[index as usize].accessibility.get_or_insert_with(|| json!({}));
        if let Some(m) = a.as_object_mut() {
            m.entry(key.to_string()).or_insert(value);
        }
    }

    /// Add a state to a node's part query (`selected`, `open`, `checked`…).
    pub(crate) fn add_state(&mut self, index: u32, state: &str) {
        let n = &mut self.nodes[index as usize];
        for q in [&mut n.part_query, &mut n.macro_query].into_iter().flatten() {
            if !q.states.iter().any(|s| s == state) {
                q.states.push(state.to_string());
            }
        }
    }

    /// Set a recipe prop on a node's part query (a part-level discriminator).
    pub(crate) fn query_prop(&mut self, index: u32, key: &str, value: Value) {
        if let Some(q) = &mut self.nodes[index as usize].part_query {
            q.props.insert(key.to_string(), value);
        }
    }

    pub(crate) fn style_default(&mut self, index: u32, entries: &[(&str, Value)]) {
        let n = &mut self.nodes[index as usize];
        for (k, v) in entries {
            if !n.base_style.contains_key(*k) {
                n.base_style.insert(k.to_string(), v.clone());
                n.default_keys.push(k.to_string());
            }
        }
    }

    /// Image / Video (round 2 §7): the box takes `aspectRatio` (a Video
    /// always, an Image without a `height`; default `mediaAspectRatio`), so
    /// height = width / ratio before and after the media loads.
    fn media_ratio(&mut self, index: u32) {
        let n = &self.nodes[index as usize];
        let given = n.props.get("aspectRatio").and_then(Value::as_f64).filter(|r| r.is_finite() && *r > 0.0);
        let has_height = n.props.get("height").is_some_and(|v| !v.is_null()) || n.base_style.contains_key("height");
        let ratio = given.or_else(|| (n.component == "Video" || !has_height).then_some(crate::layout::MEDIA_ASPECT_RATIO));
        if let Some(r) = ratio {
            self.style_default(index, &[("aspectRatio", json!(r))]);
        }
    }

    /// EXP-1586: THE ZoomableImage box (catalog/style.json `zoomableImage`):
    /// as wide as its parent; without a style `height` it takes
    /// [`zoomable_aspect_ratio`].
    fn zoomable_box(&mut self, index: u32) {
        let n = &self.nodes[index as usize];
        let has_height = n.base_style.contains_key("height");
        let ratio = zoomable_aspect_ratio(&n.props);
        self.style_default(index, &[("width", json!("100%"))]);
        if !has_height {
            self.style_default(index, &[("aspectRatio", json!(ratio))]);
        }
    }

    /// EXP-1604: THE Motion box (eui-motion README "Painting a Motion" §4):
    /// unstyled, the composition's px size, shrinking to the available
    /// width with its aspect kept (`width: W`, `maxWidth: 100%`,
    /// `aspectRatio: W/H`). A style `width` / `height` wins; a `src`
    /// animation (size unknown until fetched) gets no default.
    fn motion_box(&mut self, index: u32) {
        let n = &self.nodes[index as usize];
        let Some((w, h)) = motion_size(&n.props) else { return };
        let (has_w, has_h) = (n.base_style.contains_key("width"), n.base_style.contains_key("height"));
        if !has_w && !has_h {
            self.style_default(index, &[("width", json!(w)), ("maxWidth", json!("100%"))]);
        }
        if !(has_w && has_h) {
            self.style_default(index, &[("aspectRatio", json!(w / h))]);
        }
    }

    pub(crate) fn is_overlay(component: &str) -> bool {
        OVERLAYS.contains(&component)
    }

    /// Is a node visible under the data model (`visible` absent = yes)?
    fn visible(&self, node: &UiNode, scope: &str) -> bool {
        let report = |f: &crate::data::Failure| (self.ctx.on_failure)(f, &node.id);
        crate::data::is_visible(node.visible.as_ref(), &self.resolve_ctx(scope).with_on_error(&report))
    }

    /// Add `node` under `parent`; `None` when its `visible` is falsy.
    pub(crate) fn add(&mut self, node: &UiNode, parent: Option<u32>, layer: u32, scope: &str, force_hidden: bool) -> Option<u32> {
        crate::deep(|| self.add_node(node, parent, layer, scope, force_hidden))
    }

    fn add_node(&mut self, node: &UiNode, parent: Option<u32>, layer: u32, scope: &str, force_hidden: bool) -> Option<u32> {
        if !self.visible(node, scope) {
            return None;
        }
        // #PERF-15: its `visible` is its parent's read (it decides the
        // parent's children); from here on the reads are the node's.
        self.flush_reads();
        self.read_owner.push(node.id.clone());
        let index = self.add_node_body(node, parent, layer, scope, force_hidden);
        self.flush_reads();
        self.read_owner.pop();
        Some(index)
    }

    fn add_node_body(&mut self, node: &UiNode, parent: Option<u32>, layer: u32, scope: &str, force_hidden: bool) -> u32 {
        let view = self.ctx.view;
        let def = view.component(&node.component);
        // Round 2: props resolve ALONG THEIR SCHEMA (a literal Table `rows`
        // holding `{path}` is data), then a bound number or boolean in a
        // text prop shows as its display string.
        let report = |f: &crate::data::Failure| (self.ctx.on_failure)(f, &node.id);
        let mut props = crate::data::resolve_node_props(def, &node.props, &self.resolve_ctx(scope).with_on_error(&report), &view.defs);
        if let Some(def) = def {
            display_text_props(def, &mut props);
        }
        // #EXP-1843: a Row's bound `depth` resolves to whatever the data
        // holds; every painter (gpui, SwiftUI, Compose) and the layout get
        // the ONE number the web painters compute (`treeGuideDepth`).
        if node.component == "TreeGuides" {
            let depth = crate::tree_guides::tree_guide_depth(props.get("depth"));
            props.insert("depth".into(), Value::from(depth));
        }
        self.local_overrides(&node.id, &node.component, &mut props);
        // VAPP-200: a read-only surface disables its writing controls as if
        // their author had (before the Form cascade: a disabled Form
        // disables what is inside).
        if self.ctx.read_only && crate::read_only::disables(&node.component, node.on.as_ref()) {
            props.insert("disabled".into(), Value::Bool(true));
        }
        // Inside a disabled Form every field (and button) is inert; inside a
        // busy one the submit buttons show loading.
        let form = parent.and_then(|p| self.nodes[p as usize].form.clone());
        // Round 9 §6.6: a failing `error` check disables a Button (warning
        // and info never do); `checks` are resolved here.
        if node.component == "Button" && crate::data::checks_block(props.get("checks")) {
            props.insert("disabled".into(), Value::Bool(true));
        }
        let mut form_disabled = false;
        if let Some((disabled, busy)) = form.as_ref().and_then(|f| self.forms.get(f)).copied() {
            if disabled && (FORM_FIELDS.contains(&node.component.as_str()) || node.component == "Button") {
                form_disabled = !bool_prop(&props, "disabled");
                props.insert("disabled".into(), Value::Bool(true));
            }
            if busy && node.component == "Button" && bool_prop(&props, "submit") {
                props.insert("loading".into(), Value::Bool(true));
            }
        }
        let ext = view.extension_of(&node.component).map(str::to_string);
        let children_rule = def.map(|d| d.children.as_str()).unwrap_or("none");
        let has_children = !node.children.is_empty() || node.template.is_some();
        let component = if ext.is_some() { "Extension".to_string() } else { node.component.clone() };
        let kind = if ext.is_some() {
            if has_children {
                NodeKind::Container
            } else {
                NodeKind::Leaf
            }
        } else {
            match (node.component.as_str(), children_rule) {
                ("Box", _) => NodeKind::Container,
                (_, "none") => NodeKind::Leaf,
                ("Button", "one") => {
                    if has_children {
                        NodeKind::Container
                    } else {
                        NodeKind::Leaf
                    }
                }
                _ => NodeKind::Container,
            }
        };
        let mut n = self.blank(&node.id, &component, parent, layer, kind, scope);
        n.hidden |= force_hidden;
        if let Some(e) = ext {
            n.catalog_id = Some(e);
            n.extension_kind = Some(node.component.clone());
        }
        // The author's `style` (top level) wins over a `style` PROP; both may
        // carry bound values after expansion (resolved here).
        let mut base: Props = props.get("style").and_then(Value::as_object).cloned().unwrap_or_default();
        if let Some(s) = &node.style {
            for (k, v) in self.resolve_map(s, scope) {
                base.insert(k, v);
            }
        }
        n.base_style = base;
        n.lines = props.get("lines").and_then(Value::as_u64).map(|l| l as u32);
        // #EXP-1778: a `truncate` Text keeps one line (`middle`: start…end).
        if node.component == "Text" && matches!(str_prop(&props, "truncate"), Some("end" | "middle")) {
            n.lines = Some(1);
        }
        n.pressable = (node.on.as_ref().is_some_and(|o| o.contains_key("press")) || bool_prop(&props, "pressable") || (node.component == "Button" && (bool_prop(&props, "submit") || bool_prop(&props, "hold"))) || node.component == "Toggle" || (matches!(node.component.as_str(), "Box" | "Button" | "Link") && str_prop(&props, "href").is_some_and(|href| !href.is_empty()))) && !bool_prop(&props, "disabled") && !bool_prop(&props, "loading");
        n.on = node.on.clone();
        n.source = self.source_of(&node.id).cloned();
        n.accessibility = node.accessibility.as_ref().and_then(|a| self.resolve(a, scope));
        // Round 9 §5.1: `accessibility.live` wins over `Text.live`.
        let live = n.accessibility.as_ref().and_then(|a| a.get("live")).and_then(Value::as_str).or(str_prop(&props, "live"));
        n.live = live.filter(|l| *l != "off").map(str::to_string);
        n.form_disabled = form_disabled;
        n.own_query = Some(RecipeQuery::new(node.component.clone(), "root", self.ctx.recipes.native_recipe_props(&node.component, &recipe_props(&props, form_disabled)), Vec::new()));
        if let Some(r) = &node.recipe {
            n.part_query = Some(RecipeQuery::new(r.macro_.clone(), r.part.clone(), self.resolve_map(&r.props, scope), Vec::new()));
            n.authored_keys = r.authored.clone();
        }
        if node.component == "Form" {
            n.form = Some(node.id.clone());
        }
        // #FEED-232: a CountBadge shows its label as `text` (what every
        // measurer and painter reads); `""` = no badge, no box.
        if node.component == "CountBadge" {
            let label = crate::count_badge::label(props.get("count"), props.get("max"));
            n.hidden |= label.is_empty();
            props.insert("text".into(), Value::String(label));
        }
        // Round 4 group B (fixtures/text-runs.json): `runs` in the normal
        // form, `text` = their joined text, `dropCap` = its lines.
        if node.component == "Text" {
            crate::text_runs::normalise_text_props(&mut props);
        }
        n.props = props;
        let index = self.push(n);
        // VAPP-162: a held `hold` Button carries `pressed` (the core's state).
        if node.component == "Button" && self.ctx.local.holds.get(&node.id).is_some_and(crate::hold::HoldTracker::active) {
            self.add_state_own(index, "pressed");
        }
        if let Some(errors) = self.ctx.local.errors.get(&node.id) {
            if !errors.messages.is_empty() {
                let _ = errors;
                self.add_state_own(index, "invalid");
            }
        }

        // The component-specific structure; everything else: slots first
        // (pre-order like the reference `preorder`), then children.
        let expand = self.ctx.expand_controls;
        // Round 2 §7: explicit sizes instead of browser defaults.
        match node.component.as_str() {
            "Image" | "Video" => self.media_ratio(index),
            "ZoomableImage" => self.zoomable_box(index),
            // Round 8: a Canvas boxes like a Motion with a declared `size`.
            "Motion" | "Canvas" => self.motion_box(index),
            // VAPP-162: a vertical `bar` (THE navigation rail) is a column of
            // fixed items: as wide as its root recipe (72), `items × tabBar`
            // tall, never stretched across its parent (full height is the
            // author's style). Painters stack the items top to bottom.
            "Segmented" if crate::segmented::is_rail(&self.nodes[index as usize].props) => {
                let tall = crate::segmented::rail_height(&self.nodes[index as usize].props, self.ctx.tab_bar);
                self.style_default(index, &[("alignSelf", json!("flex-start")), ("flexShrink", json!(0)), ("height", json!(tall))])
            }
            // VAPP-164: a horizontal `bar` is `width: 100%` (base-css.ts), so
            // it fills its parent even in an `align: start` column, with or
            // without icons.
            "Segmented" if str_prop(&self.nodes[index as usize].props, "variant") == Some("bar") => {
                self.style_default(index, &[("width", json!("100%"))])
            }
            // A Segmented is content-sized unless `fill` (a `bar` always fills).
            "Segmented" if !bool_prop(&self.nodes[index as usize].props, "fill") && str_prop(&self.nodes[index as usize].props, "variant") != Some("bar") => {
                self.style_default(index, &[("alignSelf", json!("flex-start"))])
            }
            // VAPP-162: a Button's one custom child sits centred in its box
            // (the web's inline-flex button; CallSurface's round 56 px
            // buttons hold a 24 px Icon).
            "Button" if self.nodes[index as usize].kind == NodeKind::Container => {
                self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("row")), ("alignItems", json!("center")), ("justifyContent", json!("center"))])
            }
            // #FEED-232: one centred line in tabular figures, never squeezed.
            "CountBadge" => self.style_default(index, &[("flexShrink", json!(0)), ("textAlign", json!("center")), ("fontVariantNumeric", json!("tabular-nums"))]),
            // NEW-77: the one child sits centred in the wave box at its own size.
            "VoiceWave" => self.style_default(index, &[("display", json!("flex")), ("alignItems", json!("center")), ("justifyContent", json!("center"))]),
            // TreeGuides: depth × `treeGuideColumn` wide, stretched to its row.
            "TreeGuides" => {
                let depth = self.nodes[index as usize].props.get("depth").and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
                self.style_default(index, &[("alignSelf", json!("stretch")), ("width", json!(depth * crate::layout::TREE_GUIDE_COLUMN)), ("flexShrink", json!(0))]);
            }
            _ => {}
        }
        match node.component.as_str() {
            "Tabs" => self.tabs(index, node, scope),
            "Accordion" => self.accordion(index, node, scope),
            "Carousel" => self.carousel(index, node, scope),
            "List" => self.list(index, node, scope),
            "Resizable" => self.resizable(index, node, scope),
            "Table" => self.table(index, node, scope),
            "Toast" => self.toast(index, node),
            c if Self::is_overlay(c) => self.overlay(index, node, scope),
            "Form" => self.form(index, node, scope),
            "Input" | "Textarea" if expand => self.field(index),
            "Select" if expand => self.select(index),
            "DatePicker" | "DateRangePicker" if expand => self.date_picker(index),
            "TimePicker" if expand => self.time_picker(index),
            "NumberField" if expand => self.number_field(index),
            "ChipInput" if expand => self.chip_input(index),
            "FileUpload" if expand => self.file_upload(index),
            "CodeBlock" if expand => self.code_block(index),
            "Checkbox" | "Switch" if expand => self.check(index),
            "Radio" if expand => self.radio(index),
            "ChoiceTiles" if expand => self.choice_tiles(index),
            "Slider" if expand => self.slider(index),
            "SearchList" if expand => self.search_list(index),
            "Skeleton" => self.skeleton_rows(index),
            "Chart" => self.chart(index),
            "LogLines" => self.log_lines(index),
            "JobGraph" => self.job_graph(index),
            "Composer" if node.slots.is_some() => self.composer_slots(index, node, layer, scope),
            _ => {
                if let Some(slots) = &node.slots {
                    for slot in slots.values() {
                        self.add(slot, Some(index), layer, scope, false);
                    }
                }
                self.children_of(index, node, scope, false);
            }
        }
        index
    }

    /// A state on a node's OWN recipe query (an invalid field's root).
    fn add_state_own(&mut self, index: u32, state: &str) {
        if let Some(q) = &mut self.nodes[index as usize].own_query {
            if !q.states.iter().any(|s| s == state) {
                q.states.push(state.to_string());
            }
        }
    }

    /// Local UI state that overrides an UNBOUND prop for this build (the
    /// host's latest field value, unbound chips/files/sort/selection).
    fn local_overrides(&self, id: &str, component: &str, props: &mut Props) {
        let local = &self.ctx.local;
        if let Some(v) = local.field_values.get(id) {
            match component {
                "DateRangePicker" => {
                    for k in ["start", "end"] {
                        if let Some(x) = v.get(k) {
                            props.insert(k.into(), x.clone());
                        }
                    }
                }
                _ => {
                    let key = match component {
                        "Checkbox" | "Switch" => "checked",
                        "ChipInput" => "values",
                        "FileUpload" => "files",
                        _ => "value",
                    };
                    props.insert(key.into(), v.clone());
                }
            }
        }
        // Round 8: an unbound mixed Checkbox a press resolved.
        if component == "Checkbox" {
            if let Some(v) = local.field_values.get(&format!("{id}.indeterminate")) {
                props.insert("indeterminate".into(), v.clone());
            }
        }
        // #EXP-2204: the unbound LogLines / JobGraph / CodeBlock state an
        // event left (`<id>.<prop>`, Surface::ci_write).
        let kept: &[&str] = match component {
            "LogLines" => &["open", "query", "selection", "follow", "timestamps"],
            "JobGraph" => &["value"],
            "CodeBlock" => &["selection"],
            _ => &[],
        };
        for k in kept {
            if let Some(v) = local.field_values.get(&format!("{id}.{k}")) {
                props.insert((*k).into(), v.clone());
            }
        }
        // VAPP-162: a held `hold` Button paints its `holdingLabel`.
        if component == "Button" && local.holds.get(id).is_some_and(crate::hold::HoldTracker::active) {
            if let Some(label) = props.get("holdingLabel").and_then(Value::as_str).filter(|l| !l.is_empty()).map(str::to_string) {
                props.insert("label".into(), Value::String(label));
            }
        }
        if component == "Toggle" {
            if let Some(pressed) = local.pressed_toggles.get(id) {
                props.insert("pressed".into(), Value::Bool(*pressed));
            }
        }
        if component == "ChipInput" {
            if let Some(chips) = local.chips.get(id) {
                props.insert("values".into(), Value::Array(chips.iter().cloned().map(Value::String).collect()));
            }
        }
        if component == "FileUpload" {
            if let Some(files) = local.files.get(id) {
                props.insert("files".into(), Value::Array(files.clone()));
            }
        }
        if component == "Table" {
            if let Some((key, dir)) = local.sort.get(id) {
                props.insert("sort".into(), json!({"key": key, "direction": dir}));
            }
            if let Some(sel) = local.selected.get(id) {
                props.insert("selected".into(), Value::Array(sel.iter().cloned().map(Value::String).collect()));
            }
        }
    }

    /// The id suffixes of a template's items (the reference's
    /// `templateItems`): `.<index>` without a `key`; with one, `.<value>`
    /// (objects as JSON; `~`/`.` escaped as `~0`/`~1`), and `.#<index>` when the value is missing, null,
    /// empty or a DUPLICATE of an earlier item's (more `#` until unique), so
    /// instance ids never collide. Once per array per build.
    fn item_suffixes(&mut self, t: &crate::types::Template, base: &str) -> std::sync::Arc<Vec<String>> {
        self.note_shape(base, &[t.key.as_deref()]);
        let cache_key = format!("{base}\u{0}{}", t.key.as_deref().unwrap_or(""));
        if let Some(s) = self.suffixes.get(&cache_key) {
            return s.clone();
        }
        let version = self.ctx.data_version;
        if let Some((v, keys)) = self.ctx.local.key_cache.get(&format!("s\u{0}{cache_key}")) {
            if *v == version {
                let keys = keys.clone();
                self.suffixes.insert(cache_key, keys.clone());
                return keys;
            }
        }
        let items = crate::data::get_pointer(self.ctx.data, base).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let out: Vec<String> = crate::list::template_item_keys(items, t.key.as_deref()).into_iter().map(|k| format!(".{}", crate::list::instance_segment(&k))).collect();
        let out = std::sync::Arc::new(out);
        self.ctx.local.key_cache.insert(format!("s\u{0}{cache_key}"), (version, out.clone()));
        self.suffixes.insert(cache_key, out.clone());
        out
    }

    /// The instance suffix `node` already wears (`.ops` for a node of the
    /// `ops` item): a template inside it ACCUMULATES it (round 2,
    /// `issue.title.ops.1`), so nested items never collide.
    pub(crate) fn enclosing_suffix(&self, node: &UiNode) -> String {
        match self.source_of(&node.id) {
            Some(src) if node.id.len() > src.id.len() && node.id.starts_with(src.id.as_str()) => node.id[src.id.len()..].to_string(),
            _ => String::new(),
        }
    }

    /// The node's children (static or from its template) under `parent`.
    pub(crate) fn children_of(&mut self, parent: u32, node: &UiNode, scope: &str, hidden: bool) -> Vec<u32> {
        let mut out = Vec::new();
        let layer = self.nodes[parent as usize].layer;
        for child in &node.children {
            out.extend(self.add(child, Some(parent), layer, scope, hidden));
        }
        if let Some(t) = &node.template {
            let base = crate::data::absolute_path(&t.path, scope);
            self.note_shape(&base, &[t.key.as_deref()]);
            let count = crate::data::get_pointer(self.ctx.data, &base).and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            if let Some(tpl) = (self.ctx.template)(&t.component) {
                let suffixes = self.item_suffixes(t, &base);
                let enclosing = self.enclosing_suffix(node);
                for i in 0..count {
                    if !self.take_template_item(&t.component, tpl) {
                        break;
                    }
                    let item_scope = format!("{base}/{i}");
                    let suffix = format!("{enclosing}{}", suffixes[i]);
                    let item = self.instance(tpl, &suffix, Some(&t.component));
                    out.extend(self.add(&item, Some(parent), layer, &item_scope, hidden));
                }
            }
        }
        out
    }

    /// Count one template item against `maxTemplateItems` and its template
    /// subtree's nodes (the template node + every descendant through
    /// children and slots; nested template items are charged when THEY are
    /// instantiated) against `maxComponents`, on top of the reduced tree's
    /// own nodes (the build starts there). The first item that does not
    /// fit either is refused with ONE issue per build, and so is every
    /// later item (the rest is not rendered).
    fn take_template_item(&mut self, template: &str, tpl: &UiNode) -> bool {
        if self.template_refused {
            return false;
        }
        let nodes = subtree_nodes(tpl);
        let message = if self.template_items >= crate::limits::MAX_TEMPLATE_ITEMS {
            crate::limits::template_items_issue()
        } else if self.template_nodes + nodes > crate::limits::MAX_COMPONENTS {
            crate::limits::components_issue()
        } else {
            self.template_items += 1;
            self.template_nodes += nodes;
            return true;
        };
        self.template_refused = true;
        self.issues.push(crate::types::ReduceIssue::new(template.to_string(), message));
        false
    }

    /// The keys of a node's children without building them (the windowing
    /// keys: static ids, then template items by key or index). Static lists
    /// are computed once per reduce.
    pub(crate) fn child_keys(&mut self, node: &UiNode, scope: &str) -> std::sync::Arc<Vec<String>> {
        if node.template.is_none() {
            if let Some(k) = self.ctx.local.static_keys.get(&node.id) {
                if k.len() == node.children.len() {
                    return k.clone();
                }
            }
            let keys = std::sync::Arc::new(node.children.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
            self.ctx.local.static_keys.insert(node.id.clone(), keys.clone());
            return keys;
        }
        if let Some(t) = &node.template {
            self.note_shape(&crate::data::absolute_path(&t.path, scope), &[t.key.as_deref()]);
        }
        let enclosing = self.enclosing_suffix(node);
        let cache_key = format!("c\u{0}{}\u{0}{scope}", node.id);
        if let Some((v, keys)) = self.ctx.local.key_cache.get(&cache_key) {
            if *v == self.ctx.data_version && keys.len() >= node.children.len() {
                return keys.clone();
            }
        }
        let mut keys: Vec<String> = node.children.iter().map(|c| c.id.clone()).collect();
        if let Some(t) = &node.template {
            let base = crate::data::absolute_path(&t.path, scope);
            for suffix in self.item_suffixes(t, &base).iter() {
                keys.push(format!("{}{enclosing}{suffix}", t.component));
            }
        }
        let keys = std::sync::Arc::new(keys);
        self.ctx.local.key_cache.insert(cache_key, (self.ctx.data_version, keys.clone()));
        keys
    }

    /// Child `i` (static children first, then template items).
    pub(crate) fn one_child(&mut self, parent: u32, node: &UiNode, i: usize, scope: &str, hidden: bool) -> Option<u32> {
        let layer = self.nodes[parent as usize].layer;
        if let Some(child) = node.children.get(i) {
            return self.add(child, Some(parent), layer, scope, hidden);
        }
        let t = node.template.as_ref()?;
        let base = crate::data::absolute_path(&t.path, scope);
        self.note_shape(&base, &[t.key.as_deref()]);
        let count = crate::data::get_pointer(self.ctx.data, &base).and_then(Value::as_array).map(Vec::len)?;
        let idx = i.checked_sub(node.children.len())?;
        if idx >= count {
            return None;
        }
        let tpl = (self.ctx.template)(&t.component)?;
        if !self.take_template_item(&t.component, tpl) {
            return None;
        }
        let item_scope = format!("{base}/{idx}");
        let suffix = format!("{}{}", self.enclosing_suffix(node), self.item_suffixes(t, &base).get(idx).cloned().unwrap_or_else(|| format!(".{idx}")));
        let item = self.item_instance(&node.id, tpl, &suffix, &t.component, &item_scope);
        self.add(&item.node, Some(parent), layer, &item_scope, hidden)
    }

    /// #PERF-16: child `i` of the windowed List (temp `parent`) as a
    /// KEPT row: the surface's slot stands for it, nothing is built
    /// ([`BuildContext::kept_rows`]). `None` = build it.
    pub(crate) fn kept_row(&mut self, parent: u32, node: &UiNode, i: usize, set_size: usize, scope: &str) -> Option<u32> {
        let kept = self.ctx.kept_rows?;
        if kept.is_empty() {
            return None;
        }
        let (id, tpl) = if let Some(child) = node.children.get(i) {
            (child.id.clone(), None)
        } else {
            let t = node.template.as_ref()?;
            let base = crate::data::absolute_path(&t.path, scope);
            let idx = i.checked_sub(node.children.len())?;
            let tpl = (self.ctx.template)(&t.component)?;
            let suffix = self.item_suffixes(t, &base).get(idx).cloned()?;
            let suffix = format!("{}{suffix}", self.enclosing_suffix(node));
            (format!("{}{suffix}", tpl.id), Some((t.component.clone(), tpl, suffix)))
        };
        let row = kept.get(&id)?;
        if row.list != self.nodes[parent as usize].id || row.pos_in_set != Some(i as u64 + 1) || row.set_size != Some(set_size as u64) {
            return None;
        }
        if let Some((component, tpl, suffix)) = tpl {
            // The item still counts against `maxTemplateItems`.
            if !self.take_template_item(&component, tpl) {
                return None;
            }
            // #EXP-2681: its instances stay kept for when it rebuilds.
            self.ctx.local.items.touch(&node.id, &suffix);
        }
        let layer = self.nodes[parent as usize].layer;
        let mut n = self.blank(&id, "Box", Some(parent), layer, NodeKind::Container, scope);
        n.kept = Some(row.slot);
        Some(self.push(n))
    }

    /// A responsive native prop at the active breakpoint (`Drawer.side`).
    pub(crate) fn responsive_prop(&mut self, props: &Props, key: &str) -> Option<Value> {
        let v = props.get(key)?;
        if crate::macros::is_responsive_value(v) {
            self.responsive = true;
            return crate::macros::responsive_at(v, self.ctx.breakpoint.as_deref()).cloned();
        }
        Some(v.clone())
    }

    /// Is the overlay `id` open (local state over the prop)?
    pub(crate) fn is_open(&self, id: &str, props: &Props, default: bool) -> bool {
        self.ctx.local.open.get(id).copied().unwrap_or_else(|| props.get("open").and_then(Value::as_bool).unwrap_or(default))
    }

    /// Start a new layer: its root container (a synthetic part of `owner`).
    pub(crate) fn layer_root(&mut self, owner: &LNode, part: &str, style: Value) -> (u32, u32) {
        let layer = self.next_layer;
        self.next_layer += 1;
        let mut root = self.blank(&format!("{}.{part}", owner.id), "Box", None, layer, NodeKind::Container, &owner.scope);
        root.part = Some(part.to_string());
        root.owner = Some(owner.id.clone());
        root.owner_component = Some(owner.component.clone());
        root.form = owner.form.clone();
        root.base_style = obj(style);
        root.part_query = Some(RecipeQuery::new(owner.component.clone(), part, self.ctx.recipes.native_recipe_props(&owner.component, &recipe_props(&owner.props, owner.form_disabled)), vec!["open".into()]));
        root.macro_query = owner.part_query.as_ref().filter(|q| q.part == "root" && q.component != owner.component).map(|q| RecipeQuery::new(q.component.clone(), part, q.props.clone(), vec!["open".into()]));
        let index = self.push(root);
        (layer, index)
    }

    #[allow(clippy::too_many_arguments)]
    /// VAPP-276: link every `anchor`ed overlay to its node: the node becomes
    /// the overlay's TRIGGER (a press toggles it, focus returns to it, it
    /// shows `open`) and an open layer is placed against its frame. An id
    /// that names no built node leaves the overlay against its own wrapper.
    fn link_anchors(&mut self) -> Vec<String> {
        let links = std::mem::take(&mut self.anchor_links);
        let mut out = Vec::with_capacity(links.len());
        for l in links {
            out.push(l.target.clone());
            let Some(a) = self.nodes.iter().position(|n| n.id == l.target && n.trigger_for.is_none()).map(|i| i as u32) else { continue };
            self.nodes[a as usize].pressable |= !l.hover;
            self.nodes[a as usize].trigger_for = Some(l.owner.clone());
            if l.open {
                self.add_state(a, "open");
            }
            if let Some(root) = l.root {
                for spec in self.layers.iter_mut().filter(|s| s.root == root) {
                    if let LayerPlacement::Anchored { anchor, .. } = &mut spec.placement {
                        *anchor = a;
                    }
                }
            }
        }
        out
    }

    pub(crate) fn push_layer(&mut self, layer: u32, root: u32, owner: &LNode, placement: LayerPlacement, modal: bool, dismissible: bool, match_anchor_width: bool, scroll_body: Option<u32>) {
        let class = if matches!(placement, LayerPlacement::Toast { .. }) { LayerClass::Toast } else { LayerClass::Overlay };
        self.layers.push(LayerSpec { layer, root, kind: owner.component.clone(), owner: owner.id.clone(), placement, class, modal, dismissible, match_anchor_width, exact_anchor_width: false, scroll_body, offset: None, margin: None, inset: None, mirror: false, panel: None });
    }
}

/// `/$row/<table>/<i>[/…]` → `/$row/<table>/<i>` (a literal Table row's
/// scope root).
pub fn row_scope_root(scope: &str) -> Option<&str> {
    let rest = scope.strip_prefix("/$row/")?;
    let mut end = "/$row/".len();
    for (k, part) in rest.splitn(3, '/').enumerate().take(2) {
        end += part.len() + usize::from(k == 0);
    }
    Some(&scope[..end])
}

/// The builtin glyph of a part (`core.catalog.json` `builtinIcons`).
pub fn builtin_icon(slot: &str) -> Option<&'static str> {
    let g = crate::generated::catalog::BUILTIN_ICON_SLOTS.iter().position(|s| *s == slot)?;
    crate::generated::catalog::BUILTIN_ICON_NAMES.get(g).copied()
}

/// #EXP-1764: an icon's OWN colour (`#RRGGBB`, icons.json `imported[].fill`:
/// `brand-claude` = Anthropic's orange), painted instead of the ink.
pub fn icon_fill(name: &str) -> Option<&'static str> {
    let i = crate::generated::catalog::ICON_FILL_NAMES.iter().position(|n| *n == name)?;
    crate::generated::catalog::ICON_FILL_COLORS.get(i).copied()
}

/// #EXP-2457: the dependency entry of a SHAPE read (`note_shape`):
/// `\u{1}<fields, \u{2}-separated>\u{1}<base>`, every field an
/// item-relative pointer (`/id`). Data pointers never start with `\u{1}`.
pub(crate) fn shape_read(base: &str, fields: &[Option<&str>]) -> String {
    let fields: Vec<String> = fields.iter().flatten().filter(|f| !f.is_empty()).map(|f| if f.starts_with('/') { f.to_string() } else { format!("/{f}") }).collect();
    format!("\u{1}{}\u{1}{base}", fields.join("\u{2}"))
}

/// #EXP-2457: does a write at `path` change what a SHAPE read
/// ([`shape_read`]) saw? Yes at or above its array, for a whole item (one
/// added, removed or replaced: the length or a key may move) and inside an
/// item's field; no for anything else inside an item.
pub(crate) fn shape_overlaps(read: &str, path: &str) -> Option<bool> {
    let rest = read.strip_prefix('\u{1}')?;
    let (fields, base) = rest.split_once('\u{1}')?;
    if path == base || base.strip_prefix(path).is_some_and(|r| r.starts_with('/')) {
        return Some(true);
    }
    let Some(inside) = path.strip_prefix(base).and_then(|r| r.strip_prefix('/')) else { return Some(false) };
    let Some((_, field)) = inside.split_once('/') else { return Some(true) };
    let field = format!("/{field}");
    let touches = |f: &str| field == f || field.strip_prefix(f).is_some_and(|r| r.starts_with('/')) || f.strip_prefix(field.as_str()).is_some_and(|r| r.starts_with('/'));
    Some(fields.split('\u{2}').filter(|f| !f.is_empty()).any(touches))
}

/// Build the layout tree for a normalized root. `Unknown` nodes become
/// leaves the painter renders as the placeholder.
pub fn build(root: &UiNode, ctx: &mut BuildContext) -> Built {
    ctx.local.items.next_build();
    let mut b = Builder { ctx, nodes: Vec::new(), layers: Vec::new(), lists: Vec::new(), responsive: false, toasts: Vec::new(), pending_toasts: Vec::new(), next_layer: 1, row_scopes: HashMap::new(), forms: HashMap::new(), sources: HashMap::new(), item_sources: Vec::new(), suffixes: HashMap::new(), flex_gaps: HashMap::new(), template_items: 0, template_nodes: subtree_nodes(root), template_refused: false, issues: Vec::new(), anchor_links: Vec::new(), reads: Default::default(), read_owner: Vec::new(), deps: HashMap::new() };
    if b.add(root, None, 0, "", false).is_none() {
        // An invisible root: an empty surface (one hidden Box).
        let mut n = b.blank(&root.id, "Box", None, 0, NodeKind::Container, "");
        n.hidden = true;
        b.push(n);
    }
    b.flush_toasts();
    let anchors = b.link_anchors();
    // Layers in paint order: a parent layer before the layers it opened
    // (layer numbers are handed out when a layer's root is created).
    b.layers.sort_by_key(|l| (l.class == LayerClass::Toast, l.layer));
    let deps = b.take_deps();
    Built { nodes: b.nodes, layers: b.layers, lists: b.lists, responsive: b.responsive, toasts: b.toasts, row_scopes: b.row_scopes, forms: b.forms, issues: b.issues, anchors, deps }
}

/// Rebuild ONE subtree (a re-windowed List/Table) under an existing parent:
/// node 0 of the result is a stub of `parent` (the caller keeps the real
/// one), the rest is the subtree in pre-order. `seed` = what the full build
/// knew above it (the enclosing Forms' disabled/busy, literal Table rows),
/// so the subtree comes out exactly as a full rebuild would build it.
pub fn build_subtree(node: &UiNode, parent: &LNode, scope: &str, seed: BuildSeed, ctx: &mut BuildContext) -> Built {
    let mut stub = parent.clone();
    stub.index = 0;
    stub.parent = None;
    stub.children.clear();
    let layer = stub.layer;
    ctx.local.items.next_build();
    let mut b = Builder { ctx, nodes: vec![stub], layers: Vec::new(), lists: Vec::new(), responsive: false, toasts: Vec::new(), pending_toasts: Vec::new(), next_layer: u32::MAX / 2, row_scopes: seed.row_scopes, forms: seed.forms, sources: HashMap::new(), item_sources: Vec::new(), suffixes: HashMap::new(), flex_gaps: HashMap::new(), template_items: 0, template_nodes: subtree_nodes(node), template_refused: false, issues: Vec::new(), anchor_links: Vec::new(), reads: Default::default(), read_owner: vec![parent.id.clone()], deps: HashMap::new() };
    b.add(node, Some(0), layer, scope, false);
    b.flush_toasts();
    let anchors = b.link_anchors();
    let deps = b.take_deps();
    Built { nodes: b.nodes, layers: b.layers, lists: b.lists, responsive: b.responsive, toasts: b.toasts, row_scopes: b.row_scopes, forms: b.forms, issues: b.issues, anchors, deps }
}

/// EXP-1604: a Motion's composition size in px: the dialect's `size`, else
/// the inline Lottie's `w` × `h`; `None` for a `src` animation. Round 8: a
/// Canvas's drawing `size` (the same rule; it has no `lottie`).
pub fn motion_size(props: &Props) -> Option<(f64, f64)> {
    let pos = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
    let size = props.get("size").and_then(Value::as_array);
    let from_size = size.and_then(|a| Some((pos(a.first())?, pos(a.get(1))?)));
    from_size.or_else(|| {
        let l = props.get("lottie")?;
        Some((pos(l.get("w"))?, pos(l.get("h"))?))
    })
}

/// EXP-1586: a ZoomableImage's width / height without a style `height`:
/// naturalWidth / naturalHeight (a TALL picture, w/h under `tallAspect`,
/// capped at a square so a full-page capture opens as a window onto its
/// top), else `mediaAspectRatio` (16:9).
pub fn zoomable_aspect_ratio(props: &Props) -> f64 {
    let num = |k: &str| props.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
    match (num("naturalWidth"), num("naturalHeight")) {
        (Some(w), Some(h)) if crate::zoom::zoom_is_tall(crate::zoom::ZoomSize { width: w, height: h }) => 1.0,
        (Some(w), Some(h)) => w / h,
        _ => crate::layout::MEDIA_ASPECT_RATIO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_glyphs_resolve() {
        assert_eq!(builtin_icon("CodeBlock.copy"), Some("ui-copy"));
        assert_eq!(builtin_icon("Table.sortIcon.asc"), Some("ui-chevron-up"));
        assert_eq!(builtin_icon("Nope.x"), None);
    }

    #[test]
    fn a_zoomable_box_follows_its_picture() {
        let p = |v: Value| v.as_object().cloned().unwrap_or_default();
        assert!((zoomable_aspect_ratio(&p(json!({"naturalWidth": 1440, "naturalHeight": 900}))) - 1.6).abs() < 1e-9);
        // A tall picture opens as a square window onto its top.
        assert_eq!(zoomable_aspect_ratio(&p(json!({"naturalWidth": 1000, "naturalHeight": 8000}))), 1.0);
        assert!((zoomable_aspect_ratio(&p(json!({"naturalWidth": 600, "naturalHeight": 900}))) - 600.0 / 900.0).abs() < 1e-9);
        assert_eq!(zoomable_aspect_ratio(&p(json!({}))), crate::layout::MEDIA_ASPECT_RATIO);
    }
}

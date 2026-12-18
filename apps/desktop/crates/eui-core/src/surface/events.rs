//! Interactions: local UI state (tabs, accordion, carousel, overlays,
//! popups, calendars, menus, tables, chips, files, forms), write-through of
//! bound props, `on` handlers (evaluated like `src/dynamic.ts runAction`:
//! context and function args against the data AS IT IS, then `set`, then
//! the event), scrolling and the host commands.

use serde_json::{json, Map, Value};

use super::{OutEvent, Surface, SurfaceCommand};
use crate::data::{absolute_path, is_binding, run_action, set_pointer, ResolveContext};
use crate::layout_tree::fields::{clamp_number_value, dates, number_prop, number_step_precision, parse_time};
use crate::layout_tree::{FieldErrors, LNode, FORM_FIELDS};
use crate::types::UiNode;

fn js(v: &Value) -> String {
    crate::json::to_js_string(v)
}


/// #EXP-1804: px above a following container's bottom that still count as
/// at the bottom (sub-pixel offsets, a fling's last frame).
const FOLLOW_SLACK: f32 = 4.0;

/// The index suffix of a part id (`<owner>.item.3` → 3).
fn suffix_index(id: &str) -> Option<usize> {
    id.rsplit('.').next().and_then(|s| s.parse().ok())
}

impl Surface {
    // ------------------------------------------------------------------
    // Scrolling
    // ------------------------------------------------------------------

    /// A scroll container scrolled vertically (content offset in px): any
    /// `overflow: scroll|auto` node or a windowed List/Table (moves the
    /// window; only the rows entering/leaving change).
    pub fn scroll(&mut self, id: &str, offset: f32) -> bool {
        let x = self.scroll_offset(id).0;
        self.scroll_to(id, x, offset)
    }

    /// A scroll container named by its node id or its window key (a
    /// Table's body or the Table) → the key its offset lives under.
    fn scroll_id(&self, id: &str) -> String {
        self.slot_of.get(id).map(|&s| self.scroll_key(s)).filter(|k| k != id && self.lists.iter().any(|l| l.id == *k)).unwrap_or_else(|| id.to_string())
    }

    /// #LOGS-9: whether the windowed list `spec` scrolled to `scroll` (on
    /// its axis) lays out other rows or other spacers than it was built
    /// with (a sticky list re-windows always: its pinned header moves).
    fn window_moves(&mut self, spec: &crate::layout_tree::ListSpec, scroll: f32) -> bool {
        let Some(viewport) = self.local.list_views.get(&spec.id).map(|v| v.viewport) else { return true };
        let Some(window) = self.local.lists.get_mut(&spec.id) else { return true };
        if spec.sticky || window.gap != spec.gap || spec.offsets.len() != spec.keys.len() + 1 {
            return true;
        }
        let offsets = window.offsets_cached(&spec.keys);
        let before = window.scroll_offset;
        window.scroll_offset = scroll.max(0.0);
        let range = window.visible_range(&offsets, viewport.max(1.0));
        window.scroll_offset = before;
        let count = spec.keys.len();
        let pad = |o: &[f32], r: crate::list::VisibleRange| (o[r.start.min(count)], o[count] - o[r.end.min(count)]);
        range != spec.range || pad(&offsets, range) != pad(&spec.offsets, spec.range)
    }

    /// Both axes. Offsets clamp to the content the last pass measured (a
    /// fling past the end lands on the last page, never on blank rows).
    pub fn scroll_to(&mut self, id: &str, x: f32, y: f32) -> bool {
        let key = self.scroll_id(id);
        let id = key.as_str();
        let (mut x, mut y) = (x.max(0.0), y.max(0.0));
        if let Some((max_x, max_y)) = self.scroll_max(id) {
            x = x.min(max_x);
            y = y.min(max_y);
        }
        // #EXP-1804: a following container (a `follow` CodeBlock's body)
        // scrolled up from its bottom stops following; back at it, follows.
        if self.slot_of.get(id).is_some_and(|&s| self.nodes[s as usize].props.get("follow") == Some(&Value::Bool(true))) {
            let bottom = self.scroll_max(id).map(|m| m.1).filter(|m| m.is_finite()).unwrap_or(0.0);
            if y >= bottom - FOLLOW_SLACK {
                self.local.unfollowed.remove(id);
            } else {
                self.local.unfollowed.insert(id.to_string());
            }
        }
        let current = self.local.scroll.get(id).copied().unwrap_or((0.0, 0.0));
        if (current.0 - x).abs() < 0.5 && (current.1 - y).abs() < 0.5 {
            return false;
        }
        self.local.scroll.insert(id.to_string(), (x, y));
        // #EXP-1739: an overlay anchored inside what scrolled closes.
        if let Some(&container) = self.slot_of.get(id) {
            self.close_overlays_in(container);
        }
        // A windowed container re-windows (its subtree only), and so does
        // every windowed list this container is the viewport of (round 2);
        // a plain one only moves paint. #LOGS-9: only when the scroll moves
        // its window (the rows or the spacers): a step inside the overscan
        // keeps the built rows.
        let candidates: Vec<(crate::layout_tree::ListSpec, f32)> = self
            .lists
            .iter()
            .filter(|l| l.windowed)
            .filter_map(|l| {
                let along = if l.horizontal { x } else { y };
                let scroll = match self.local.list_views.get(&l.id).map(|v| &v.source) {
                    _ if l.id == id => along,
                    Some(crate::layout_tree::ListViewSource::Ancestor { id: a, rel }) if a == id => along - rel,
                    _ => return None,
                };
                Some((l.clone(), scroll))
            })
            .collect();
        let lists: Vec<String> = candidates.into_iter().filter(|(l, scroll)| self.window_moves(l, *scroll)).map(|(l, _)| l.id).collect();
        for id in lists {
            self.rewindow_list(&id);
        }
        // #EXP-1629: a Select's fade refits after the pass (`refit_select_fades`).
        if self.slot_of.get(id).is_some_and(|&s| self.nodes[s as usize].part.as_deref() == Some("list") && self.nodes[s as usize].owner_component.as_deref() == Some("Select")) && !self.pending.iter().any(|e| matches!(e, OutEvent::Relayout)) {
            self.pending.push(OutEvent::Relayout);
        }
        // EXP-1259: a search list's bottom fade shows only while rows sit
        // below its window.
        if self.slot_of.get(id).is_some_and(|&s| self.nodes[s as usize].part.as_deref() == Some("list") && matches!(self.nodes[s as usize].owner_component.as_deref(), Some("SearchList" | "Menu"))) {
            self.needs_build = true;
            if !self.pending.iter().any(|e| matches!(e, OutEvent::Relayout)) {
                self.pending.push(OutEvent::Relayout);
            }
        }
        if (self.local.sticky_any || self.lists.iter().any(|l| l.sticky)) && !self.pending.iter().any(|e| matches!(e, OutEvent::Relayout)) {
            // Sticky offsets follow the scroll.
            self.pending.push(OutEvent::Relayout);
        }
        true
    }

    /// Round 2 (§5): the host's scroll offset of the WHOLE surface (a
    /// surface laid out taller than its host viewport, the host scrolls
    /// it). Lists without a bounded size window against it; sticky nodes
    /// without a scrolling ancestor pin against it. Returns whether
    /// anything must lay out again.
    pub fn set_surface_scroll(&mut self, x: f32, y: f32) -> bool {
        if self.local.surface_scroll == Some((x, y)) {
            return false;
        }
        self.local.surface_scroll = Some((x, y));
        let lists: Vec<String> = self.lists.iter().filter(|l| l.windowed && matches!(self.local.list_views.get(&l.id).map(|v| &v.source), Some(crate::layout_tree::ListViewSource::Host { .. }))).map(|l| l.id.clone()).collect();
        let any = !lists.is_empty() || self.local.sticky_any;
        self.subtree_pending.extend(lists);
        any
    }

    /// The largest offsets of a scroll container as the last pass laid it
    /// out (`None` before its first pass); an axis whose content fits is
    /// not clamped (a windowed list inside a scrolling PAGE takes the page's
    /// offset past its top).
    fn scroll_max(&self, id: &str) -> Option<(f32, f32)> {
        let slot = self.lists.iter().find(|l| l.id == id).map(|l| l.node).or_else(|| self.slot_of.get(id).copied())?;
        let s = self.scrolls.iter().find(|s| s.index == slot)?;
        let f = self.last_frames.get(slot as usize)?;
        let max = |content: f32, size: f32, on: bool| if on && content > size + 0.5 { content - size } else { f32::INFINITY };
        Some((max(s.content_width, f.w, s.scroll_x), max(s.content_height, f.h, s.scroll_y)))
    }

    /// The key a scroll container's offset is kept under: a windowed
    /// Table's BODY scrolls under the Table's id (its window key), every
    /// other container under its own id.
    pub(super) fn scroll_key(&self, slot: u32) -> String {
        self.lists.iter().find(|l| l.node == slot).map(|l| l.id.clone()).unwrap_or_else(|| self.nodes[slot as usize].id.clone())
    }

    /// The current offset of a scroll container.
    pub fn scroll_offset(&self, id: &str) -> (f32, f32) {
        self.local.scroll.get(&self.scroll_id(id)).copied().unwrap_or((0.0, 0.0))
    }

    // ------------------------------------------------------------------
    // Overlays
    // ------------------------------------------------------------------

    /// Open or close an overlay or popup (Dialog, Drawer, Popover, Tooltip,
    /// Menu, Select, the pickers, Toast).
    pub fn set_open(&mut self, id: &str, open: bool) -> Vec<OutEvent> {
        self.ensure_reduced();
        // #EXP-2668 (select-picker.json (13)): a `readOnly` Select never
        // opens: the write is ignored, no `change` or `open` fires.
        if self.read_only_select(id) {
            return vec![];
        }
        let opening = open && !self.is_open_now(id);
        self.local.open.insert(id.to_string(), open);
        if let Some(&slot) = self.slot_of.get(id) {
            self.reveal_touch(slot);
        }
        if !open {
            self.local.submenu.remove(id);
            self.local.menu_preview.remove(id);
            self.local.query.remove(id);
            self.local.range_anchor.remove(id);
        }
        self.needs_build = true;
        let mut out = vec![];
        let written = self.write_through(id, "open", Value::Bool(open));
        // A bound `open` now holds the value: the local copy would outlive it
        // and shadow the next `set` from the data model (a dismissed Drawer
        // that never reopens).
        if !written.is_empty() {
            self.local.open.remove(id);
        }
        out.extend(written);
        out.extend(self.fire(id, "change", Some(json!({"open": open}))));
        // #EXP-1629: a Select's `open` fires as its popup opens (the IDE
        // picker's lazy fetch hangs off it).
        if opening && self.node_by_id(id).is_some_and(|n| n.component == "Select") {
            out.extend(self.fire(id, "open", None));
        }
        out.push(OutEvent::Relayout);
        out
    }

    /// #EXP-1739 (overlayAnchor): every anchored overlay (Popover, Menu,
    /// Tooltip, a picker's popup; a context menu by its owner) whose anchor
    /// sits inside `container` closes: its anchor scrolled.
    pub(crate) fn close_overlays_in(&mut self, container: u32) {
        let inside = |surface: &Self, mut slot: u32| loop {
            if slot == container {
                return true;
            }
            match surface.nodes.get(slot as usize).and_then(|n| n.parent) {
                Some(parent) => slot = parent,
                None => return false,
            }
        };
        let owners: Vec<String> = self
            .layers
            .iter()
            .filter_map(|l| match l.placement {
                crate::layout_tree::LayerPlacement::Anchored { anchor, .. } => Some((l.owner.clone(), anchor)),
                crate::layout_tree::LayerPlacement::AtPoint { .. } => self.slot_of.get(&l.owner).map(|&slot| (l.owner.clone(), slot)),
                _ => None,
            })
            .filter(|(_, anchor)| inside(self, *anchor))
            .map(|(owner, _)| owner)
            .collect();
        for owner in owners {
            self.close_lost_overlay(&owner);
        }
    }

    /// #EXP-1739: close an overlay whose anchor was lost, as Escape would
    /// (`open: false` + `change`), raised through [`Surface::take_events`].
    pub(crate) fn close_lost_overlay(&mut self, owner: &str) {
        if !self.is_open_now(owner) {
            return;
        }
        let out = self.set_open(owner, false);
        for event in out {
            if matches!(event, OutEvent::Relayout) && self.pending.iter().any(|e| matches!(e, OutEvent::Relayout)) {
                continue;
            }
            self.pending.push(event);
        }
    }

    pub(super) fn is_open_now(&self, id: &str) -> bool {
        self.local.open.get(id).copied().unwrap_or_else(|| self.node_by_id(id).and_then(|o| o.props.get("open").and_then(Value::as_bool)).unwrap_or(false))
    }

    /// A Toast's timeout (or its close button): `open: false`, `dismiss` +
    /// `change`.
    pub fn dismiss_toast(&mut self, id: &str) -> Vec<OutEvent> {
        self.ensure_reduced();
        let mut out = self.fire(id, "dismiss", None);
        out.extend(self.set_open(id, false));
        out
    }

    // ------------------------------------------------------------------
    // Lookup
    // ------------------------------------------------------------------

    /// #EXP-2668: `id` is a `readOnly` Select or one of its parts.
    pub(super) fn read_only_select(&self, id: &str) -> bool {
        let Some(n) = self.node_by_id(id) else { return false };
        let owner = match &n.owner {
            Some(o) if n.owner_component.as_deref() == Some("Select") => self.node_by_id(o),
            None if n.component == "Select" => Some(n),
            _ => None,
        };
        owner.is_some_and(|o| o.props.get("readOnly").and_then(Value::as_bool) == Some(true))
    }

    pub(super) fn node_by_id(&self, id: &str) -> Option<&LNode> {
        self.slot_of.get(id).map(|s| &self.nodes[*s as usize])
    }

    /// The SOURCE node of `id` (its `on`, its raw bindings, its `checks`),
    /// renamed to `id`: an instance node (inside a template row or a Table
    /// slot cell, at any depth) resolves through the source the build
    /// recorded on it.
    pub(super) fn source_node(&self, id: &str) -> Option<UiNode> {
        let source = self.node_by_id(id).and_then(|n| n.source.as_ref());
        let (source_id, tree) = match source {
            Some(s) => (s.id.as_str(), match &s.template {
                Some(t) => self.template_cache.get(t)?.as_ref()?,
                None => self.root.as_ref()?,
            }),
            None => (id, self.root.as_ref()?),
        };
        let mut found = None;
        tree.walk(&mut |n| {
            if found.is_none() && n.id == source_id {
                found = Some(n.clone());
            }
        });
        found.map(|mut n| {
            n.id = id.to_string();
            n
        })
    }

    /// The instance suffix of `id` (what its build appended to the source
    /// id; empty for a node of the surface's tree).
    fn instance_suffix(&self, id: &str) -> String {
        self.node_by_id(id).and_then(|n| n.source.as_ref()).and_then(|s| id.strip_prefix(s.id.as_str())).unwrap_or("").to_string()
    }

    fn scope_of(&self, id: &str) -> String {
        self.node_by_id(id).map(|n| n.scope.clone()).unwrap_or_default()
    }

    /// The resolve context of a scope: the data model, the strings and, for
    /// a literal Table row's scope, the row standing in for its pointer.
    fn resolve_ctx<'s>(&'s self, scope: &'s str) -> ResolveContext<'s> {
        let ctx = ResolveContext::new(&self.data, scope).with_strings(&self.strings).with_formatter(&*self.formatter).with_catalog(&self.catalog_id, None);
        let ctx = match &self.call_route {
            Some(route) => ctx.with_route(&**route),
            None => ctx,
        };
        let ctx = match self.clock {
            Some(now) => ctx.with_now(now),
            None => ctx,
        };
        match crate::layout_tree::row_scope_root(scope).and_then(|root| self.seed.row_scopes.get_key_value(root)) {
            Some((root, row)) => ctx.with_overlay(root, row),
            None => ctx,
        }
    }

    /// The binding path of `prop` on `id`, made absolute. A RELATIVE path
    /// inside a literal Table row (`/$row/…`) has no place in the data model:
    /// the control keeps its value locally like an unbound one.
    fn binding_path(&self, id: &str, prop: &str) -> Option<String> {
        let node = self.source_node(id)?;
        let binding = node.props.get(prop).filter(|v| is_binding(v))?;
        Some(absolute_path(binding["@path"].as_str().unwrap_or(""), &self.scope_of(id))).filter(|p| !p.starts_with("/$row/"))
    }

    /// If `prop` on `id` is bound, write `value` to the data model.
    pub(super) fn write_through(&mut self, id: &str, prop: &str, value: Value) -> Vec<OutEvent> {
        let Some(path) = self.binding_path(id, prop) else { return vec![] };
        // A refused write (VAPP-103 pointer limits) keeps the value locally.
        if set_pointer(&mut self.data, &path, Some(value.clone())).is_err() {
            return vec![];
        }
        self.data_written(&path);
        vec![OutEvent::DataChanged { path, value }]
    }

    /// Write a field's new value: through its binding, else into the local
    /// field state (so the control shows it and a Form collects it).
    fn write_field(&mut self, id: &str, prop: &str, value: Value) -> Vec<OutEvent> {
        let out = self.write_through(id, prop, value.clone());
        if out.is_empty() {
            self.local.field_values.insert(id.to_string(), value);
            self.needs_build = true;
        } else {
            self.local.field_values.remove(id);
        }
        out
    }

    /// Fire a node's `on.<event>` handler. The component's OWN write has
    /// already landed (round 4, `src/dynamic.ts withOwnWrites`: every caller
    /// writes EXACTLY what the component wrote — `write_through` /
    /// `write_field` — before it fires; nothing is inferred from the
    /// payload, whose keys may name other things: an `upload`'s `added`),
    /// so the context and the function's args resolve against that data
    /// (#EDE-264: a relative path whose first key the payload carries reads
    /// the payload), then `set` writes, then the event goes out with the payload merged
    /// into its context.
    pub(super) fn fire(&mut self, id: &str, event: &str, payload: Option<Value>) -> Vec<OutEvent> {
        let Some(node) = self.source_node(id) else { return vec![] };
        let Some(action) = node.on.as_ref().and_then(|o| o.get(event)).cloned() else { return vec![] };
        let mut out = vec![];
        let scope = self.scope_of(id);
        // VAPP-206: a Table's `rowPress` resolves in the pressed row: a
        // relative `{path: "id"}` reads it.
        let pressed = if event == "rowPress" { payload.as_ref().and_then(|p| p.get("row")).cloned() } else { None };
        let outcome = {
            let ctx = self.resolve_ctx(&scope);
            // #EDE-264: every other event's relative paths read its payload
            // first (`fn(value=$value)` on a Menu `select`), then the scope.
            let ctx = match (&pressed, &payload) {
                (Some(row), _) => ctx.with_item(row),
                (None, Some(p)) if p.is_object() => ctx.with_event(p),
                _ => ctx,
            };
            run_action(&action, &ctx)
        };
        if let Some(failure) = outcome.failure {
            out.push(OutEvent::ActionFailed { component_id: id.to_string(), code: failure.code, message: failure.message });
            return out;
        }
        if let Some((path, value)) = outcome.written {
            self.data = outcome.data;
            // #VAPP-288: an action's `set` is a programmatic write.
            self.write_epoch += 1;
            self.data_written(&path);
            out.push(OutEvent::DataChanged { path, value });
        }
        // Round 9 §6.8: the function runs first, then the event.
        if let Some(call) = outcome.call {
            if call.call == "openUrl" {
                if let Some(url) = call.args.get("url").and_then(Value::as_str) {
                    out.push(OutEvent::OpenUrl { url: url.to_string() });
                }
            } else if !call.call.is_empty() && (call.call == "bind" || !crate::host::is_builtin_function(&call.call)) {
                // A host function: the host's registry + policy gate decide
                // (VAPP-91). `bind` is a built-in the HOST runs (it re-follows
                // a source). The other built-ins are value functions: no effect.
                out.push(OutEvent::FunctionCall { component_id: id.to_string(), name: call.call, args: Value::Object(call.args) });
            }
        }
        if let Some(ev) = outcome.event {
            let mut context = match ev.context {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            if let Some(Value::Object(p)) = &payload {
                for (k, v) in p {
                    context.insert(k.clone(), v.clone());
                }
            }
            out.push(OutEvent::Action { name: ev.name, component_id: id.to_string(), event: event.to_string(), context: Value::Object(context), payload, user_message: ev.user_message });
        }
        out
    }

    /// Whether a press on layout node `index` runs an `on.press` handler
    /// now, and which: `None` without one and on a control that takes no
    /// press (disabled, loading, a `hold` Button). The value only compares
    /// ([`crate::data::action_identity`]): it changes when the action or one
    /// of its resolved arguments does. Ask after a layout.
    pub fn press_action(&self, index: u32) -> Option<Value> {
        if !self.live.get(index as usize).copied().unwrap_or(false) || self.ghosts.contains(&index) {
            return None;
        }
        let n = &self.nodes[index as usize];
        if !n.pressable || n.part.is_some() || self.is_inert(n) {
            return None;
        }
        if n.component == "Button" && n.props.get("hold").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        let action = self.source_node(&n.id)?.on?.get("press")?.clone();
        let mut identity = crate::data::action_identity(&action, &self.resolve_ctx(&n.scope));
        identity["href"] = n.props.get("href").cloned().unwrap_or(Value::Null);
        Some(identity)
    }

    // ------------------------------------------------------------------
    // Events
    // ------------------------------------------------------------------

    /// An interaction on layout node `index`: `press`, `change` (with a
    /// payload such as `{value}` / `{open}` / `{page}`), `select`, `submit`,
    /// `commit`, `dismiss`, `contextmenu {x, y}`, `upload {files}`. Local UI
    /// state is updated here; bound props write through; `on` handlers fire.
    pub fn event(&mut self, index: u32, event: &str, payload: Option<Value>) -> Vec<OutEvent> {
        self.ensure_reduced();
        if !self.live.get(index as usize).copied().unwrap_or(false) || self.ghosts.contains(&index) {
            return vec![];
        }
        let n = self.nodes[index as usize].clone();
        // A disabled (or loading) control is inert whatever the host
        // dispatches (keyboard activation, an accessibility action): only
        // closing and leaving go through.
        if !matches!(event, "dismiss" | "blur" | "reset") && self.is_inert(&n) {
            return vec![];
        }
        if event == "contextmenu" {
            return self.context_menu(&n, payload);
        }
        // #EXP-1629 (interactions-round1.json keyRecorder): a KeyRecorder's
        // field presses only while idle; `record` and `blur` count only while
        // it records (its `recording` recipe prop, resolved at build).
        if let Some(q) = n.part_query.as_ref().filter(|q| q.component == "KeyRecorder" && q.part == "field") {
            let recording = q.props.get("recording").and_then(Value::as_bool) == Some(true);
            match event {
                "press" if recording => return vec![],
                "record" | "blur" if !recording => return vec![],
                _ => {}
            }
        }
        // VAPP-162: a `hold` Button never fires `press` (Surface::hold drives it).
        if event == "press" && n.component == "Button" && n.part.is_none() && n.props.get("hold").and_then(Value::as_bool) == Some(true) {
            return vec![];
        }
        // #VAPP-285: the tree keys on a treeitem (focus moves), then
        // #VAPP-284: ArrowRight / ArrowLeft on a node that folds.
        if event == "key" {
            if let Some(out) = self.tree_key_event(&n, index, payload.as_ref()) {
                return out;
            }
            if let Some(out) = self.fold_key_event(&n, index, payload.as_ref()) {
                return out;
            }
        }
        if event == "press" {
            if let Some(target) = n.trigger_for.clone() {
                let mut out = self.fire(&n.id, "press", None);
                let open = !self.is_open_now(&target);
                out.extend(self.set_open(&target, open));
                return out;
            }
        }
        let owner_id = n.owner.clone().unwrap_or_else(|| n.id.clone());
        let owner_component = n.owner_component.clone().unwrap_or_else(|| n.component.clone());
        let part = n.part.clone();
        let mut out = vec![];
        // #EXP-1674: a Button's or a Row's (its root Box) `href` opens like a
        // Link's, ahead of the press event; the host's URL policy decides.
        if event == "press" && n.part.is_none() && matches!(n.component.as_str(), "Box" | "Button") {
            if let Some(url) = n.props.get("href").and_then(Value::as_str).filter(|url| !url.is_empty()) {
                out.push(OutEvent::OpenUrl { url: url.to_string() });
            }
        }
        // #EXP-2204: LogLines / JobGraph / CodeBlock anchors.
        if let Some(ci) = self.ci_event(&n, &owner_id, &owner_component, part.as_deref(), event, payload.as_ref()) {
            out.extend(ci);
            return out;
        }
        match (owner_component.as_str(), part.as_deref(), event) {
            // #EXP-2696: a disabled tab ignores presses.
            ("Tabs", Some("tab"), "press") if n.props.get("disabled").and_then(Value::as_bool) == Some(true) => {}
            ("Tabs", Some("tab"), "press") => {
                let value = n.props.get("value").map(js).unwrap_or_default();
                self.subtree_pending.insert(owner_id.clone());
                // A bound `value` is the host's: the binding holds the pick
                // (a host write later moves it); unbound, the local state.
                let written = self.write_through(&owner_id, "value", Value::String(value.clone()));
                if written.is_empty() {
                    self.local.tabs.insert(owner_id.clone(), value.clone());
                } else {
                    self.local.tabs.remove(&owner_id);
                }
                out.extend(written);
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": value}))));
                out.push(OutEvent::Relayout);
            }
            ("Accordion", Some("trigger"), "press") => {
                let Some(owner) = self.node_by_id(&owner_id).cloned() else { return out };
                let value = n.props.get("value").map(js).unwrap_or_default();
                let multiple = owner.props.get("type").and_then(Value::as_str) == Some("multiple");
                let mut open = self.local.accordion.get(&owner_id).cloned().unwrap_or_else(|| owner.props.get("value").map(js).map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default());
                if open.contains(&value) {
                    open.retain(|v| *v != value);
                } else if multiple {
                    open.push(value.clone());
                } else {
                    open = vec![value.clone()];
                }
                let joined = open.join(",");
                self.local.accordion.insert(owner_id.clone(), open);
                self.subtree_pending.insert(owner_id.clone());
                out.extend(self.write_through(&owner_id, "value", Value::String(joined.clone())));
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": joined}))));
                out.push(OutEvent::Relayout);
            }
            ("Carousel", _, "change") | ("Carousel", Some("previous" | "next" | "thumbnail"), "press") => {
                // A previous/next button or a thumbnail carries the page it goes to.
                let page = if event == "press" { n.props.get("target").and_then(Value::as_i64) } else { payload.as_ref().and_then(|p| p.get("page")).and_then(Value::as_i64) }.unwrap_or(0);
                self.local.carousel.insert(owner_id.clone(), page);
                self.subtree_pending.insert(owner_id.clone());
                out.extend(self.write_through(&owner_id, "page", json!(page)));
                out.extend(self.fire(&owner_id, "change", Some(json!({"page": page}))));
                out.push(OutEvent::Relayout);
            }
            ("Menu", Some("item"), "press") => out.extend(self.menu_select(&n, &owner_id)),
            ("Menu", Some("back"), "press") => out.extend(self.menu_back(&owner_id)),
            ("Toast", Some("action"), "press") => {
                out.extend(self.fire(&owner_id, "action", None));
                out.extend(self.dismiss_toast(&owner_id));
            }
            ("Toast", Some("close"), "press") | ("Toast", _, "dismiss") => out.extend(self.dismiss_toast(&owner_id)),
            ("Dialog" | "Drawer" | "Popover" | "Tooltip" | "Menu", part, "press") if part.is_some() || n.id == owner_id => {
                if part == Some("close") {
                    out.extend(self.set_open(&owner_id, false));
                } else if part.is_none() || part == Some("trigger") {
                    let open = !self.is_open_now(&owner_id);
                    out.extend(self.set_open(&owner_id, open));
                }
            }
            (_, _, "dismiss") => {
                // Escape, a scrim press, a drag: close the overlay if allowed.
                let dismissible = self.layers.iter().find(|l| l.owner == owner_id).map(|l| l.dismissible).unwrap_or(true);
                if dismissible {
                    out.extend(self.set_open(&owner_id, false));
                }
            }
            ("Dialog" | "Drawer" | "Popover" | "Tooltip" | "Menu" | "Select" | "DatePicker" | "DateRangePicker" | "TimePicker", _, "change") if payload.as_ref().and_then(|p| p.get("open")).is_some() => {
                let open = payload.as_ref().and_then(|p| p.get("open")).and_then(Value::as_bool).unwrap_or(false);
                out.extend(self.set_open(&owner_id, open));
            }
            ("Select", Some("item"), "press") => out.extend(self.select_option(&n, &owner_id)),
            // #EXP-2625: the phone sheet's Done closes a multiple Select.
            ("Select", Some("done"), "press") => out.extend(self.set_open(&owner_id, false)),
            // #EXP-1629: a host's PLATFORM picker (Compose's native menu)
            // opened outside the core's layers: its `open` fires all the same.
            ("Select", _, "open") => out.extend(self.fire(&owner_id, "open", None)),
            // EXP-1259: the Tabs close glyph and the + button.
            ("Tabs", Some("close"), "press") => {
                let value = n.props.get("value").cloned().unwrap_or(Value::Null);
                out.extend(self.fire(&owner_id, "close", Some(json!({"value": value}))));
            }
            ("Tabs", Some("new"), "press") => out.extend(self.fire(&owner_id, "new", None)),
            // VAPP-279: a strip's `+N`, the reorder drag and keyboard move.
            ("Tabs", Some("more"), "press") => out.extend(self.tab_more(&owner_id)),
            ("Tabs", None | Some("content"), "swipe") => out.extend(self.tab_swipe(&owner_id, payload.as_ref())),
            ("Tabs", Some("tab"), "drag") if self.is_tab_strip(&owner_id) => out.extend(self.tab_drag(&n.id, &owner_id, payload.as_ref())),
            ("Tabs", Some("tab"), "key") if self.is_tab_strip(&owner_id) => out.extend(self.tab_key(&n.id, &owner_id, payload.as_ref())),
            // EXP-1259: the SearchList field and rows.
            ("SearchList", Some("search"), "change") => {
                let query = payload.as_ref().and_then(|p| p.get("value")).map(js).unwrap_or_default();
                out.extend(self.search_query(&owner_id, &owner_id, &format!("{owner_id}.list"), query.clone()));
                out.extend(self.write_through(&owner_id, "query", Value::String(query.clone())));
                out.extend(self.fire(&owner_id, "search", Some(json!({"query": query}))));
            }
            ("SearchList", Some("search"), "key") => {
                let key = payload.as_ref().and_then(|p| p.get("key")).map(js).unwrap_or_default();
                out.extend(self.search_key(&owner_id, &owner_id, &format!("{owner_id}.list"), &key));
            }
            ("SearchList", Some("item"), "press") => out.extend(self.search_pick(&n, &owner_id)),
            ("Menu", Some("search"), "change") => {
                let query = payload.as_ref().and_then(|p| p.get("value")).map(js).unwrap_or_default();
                let list = format!("{owner_id}.list{}", n.id.get(owner_id.len() + ".search".len()..).unwrap_or_default());
                out.extend(self.search_query(&n.id, &owner_id, &list, query));
            }
            ("Menu", Some("search"), "key") => {
                let key = payload.as_ref().and_then(|p| p.get("key")).map(js).unwrap_or_default();
                if key == "ArrowLeft" {
                    // Back to the parent menu (the field's caret sits at its
                    // start): up one level (#EXP-2696).
                    out.extend(self.menu_back(&owner_id));
                } else {
                    let list = format!("{owner_id}.list{}", n.id.get(owner_id.len() + ".search".len()..).unwrap_or_default());
                    out.extend(self.search_key(&n.id, &owner_id, &list, &key));
                }
            }
            ("Select", Some("search"), "change") => {
                let query = payload.as_ref().and_then(|p| p.get("value")).map(js).unwrap_or_default();
                self.local.query.insert(owner_id.clone(), query.clone());
                self.needs_build = true;
                out.extend(self.fire(&owner_id, "search", Some(json!({"query": query}))));
                out.push(OutEvent::Relayout);
            }
            ("DatePicker" | "DateRangePicker", Some("previous" | "next"), "press") => {
                let delta = if part.as_deref() == Some("next") { 1 } else { -1 };
                let current = self.calendar_month(&owner_id);
                let (y, m) = dates::shift_month(current.0, current.1, delta);
                self.local.month.insert(owner_id.clone(), (y, m));
                self.needs_build = true;
                // #VAPP-282 (fixtures/month-grid.json): the view moved.
                if owner_component == "DatePicker" {
                    out.extend(self.fire(&owner_id, "month", Some(json!({"month": format!("{y:04}-{m:02}")}))));
                }
                out.push(OutEvent::Relayout);
            }
            ("DatePicker", Some("day"), "press") => {
                let date = n.props.get("date").map(js).unwrap_or_default();
                out.extend(self.write_field(&owner_id, "value", Value::String(date.clone())));
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": date}))));
                // An inline grid has no popup to close.
                if self.node_by_id(&owner_id).is_some_and(|o| o.props.get("inline").and_then(Value::as_bool) == Some(true)) {
                    self.needs_build = true;
                    out.push(OutEvent::Relayout);
                } else {
                    out.extend(self.set_open(&owner_id, false));
                }
            }
            ("DateRangePicker", Some("day"), "press") => out.extend(self.range_pick(&n, &owner_id)),
            ("TimePicker", Some("item"), "press") => {
                let value = n.props.get("value").map(js).unwrap_or_default();
                out.extend(self.write_field(&owner_id, "value", Value::String(value.clone())));
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": value}))));
                out.extend(self.set_open(&owner_id, false));
            }
            ("NumberField", Some("decrement" | "increment"), "press") => {
                let up = part.as_deref() == Some("increment");
                out.extend(self.number_step(&owner_id, up));
            }
            ("NumberField", _, "submit") => {
                out.extend(self.fire(&owner_id, "submit", payload.clone()));
                if let Some(form) = n.form.clone() {
                    out.extend(self.submit_form(&form));
                }
            }
            ("NumberField", _, "change" | "commit") => {
                // Text parses in the surface formatter's separators and
                // digits (what the field shows); unreadable text changes
                // nothing (the reference's NumberField), empty text clears.
                let raw = payload.as_ref().and_then(|p| p.get("value")).cloned().unwrap_or(Value::Null);
                let parsed = match &raw {
                    Value::Number(_) => raw.as_f64(),
                    Value::String(s) => match crate::format::parse_number(self.formatter.as_ref(), s) {
                        None if !s.trim().is_empty() => return out,
                        v => v,
                    },
                    _ => None,
                };
                let value = parsed.map(|v| if event == "commit" { self.clamp_number(&owner_id, v) } else { v });
                let v = value.map(crate::json::number).unwrap_or(Value::Null);
                self.local.errors.remove(&owner_id);
                out.extend(self.write_field(&owner_id, "value", v.clone()));
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": v}))));
                out.push(OutEvent::Relayout);
            }
            ("ChipInput", Some("input"), "change") => {
                let text = payload.as_ref().and_then(|p| p.get("value")).map(js).unwrap_or_default();
                if let Some(entry) = text.strip_suffix(',') {
                    out.extend(self.chip_add(&owner_id, entry.trim()));
                } else {
                    self.local.query.insert(owner_id.clone(), text);
                    self.needs_build = true;
                    out.push(OutEvent::Relayout);
                }
            }
            ("ChipInput", Some("input"), "submit" | "commit") => {
                let text = payload.as_ref().and_then(|p| p.get("value")).map(js).unwrap_or_default();
                out.extend(self.chip_add(&owner_id, text.trim()));
            }
            ("ChipInput", Some("suggestion"), "press") => {
                let value = n.props.get("value").map(js).unwrap_or_default();
                out.extend(self.chip_add(&owner_id, &value));
            }
            ("ChipInput", Some("remove"), "press") => {
                let value = n.props.get("value").map(js).unwrap_or_default();
                out.extend(self.chip_remove(&owner_id, &value));
            }
            ("FileUpload", Some("dropzone" | "browse"), "press") => {
                let owner = self.node_by_id(&owner_id).cloned();
                let accept = owner.as_ref().and_then(|o| o.props.get("accept")).and_then(Value::as_str).map(str::to_string);
                let multiple = owner.as_ref().and_then(|o| o.props.get("multiple")).and_then(Value::as_bool).unwrap_or(false);
                out.push(OutEvent::PickFiles { component_id: owner_id.clone(), accept, multiple });
            }
            ("FileUpload", _, "upload") => out.extend(self.files_upload(&owner_id, payload)),
            ("FileUpload", Some("remove"), "press") => {
                let i = suffix_index(&n.id).unwrap_or(0);
                out.extend(self.file_remove(&owner_id, i));
            }
            ("Table", Some("headerCell"), "press") => out.extend(self.table_sort(&n, &owner_id)),
            ("Table", Some("row"), "press") => out.extend(self.table_row(&n, &owner_id)),
            ("Table", Some("checkbox"), "press") => out.extend(self.table_check(&n, &owner_id)),
            ("CodeBlock", Some("copy"), "press") => {
                // EXP-1324: the text the block shows (`ansi`: escapes removed).
                let owner = self.node_by_id(&owner_id);
                let raw = owner.and_then(|o| o.props.get("code")).map(js).unwrap_or_default();
                let language = owner.and_then(|o| o.props.get("language")).and_then(Value::as_str).unwrap_or("plain").to_string();
                let code = crate::code::code_text(&raw, &language);
                self.local.copied.insert(owner_id.clone(), true);
                self.subtree_pending.insert(owner_id.clone());
                out.push(OutEvent::Copy { text: code });
                out.push(OutEvent::Announce { text: self.strings.get("copied").cloned().unwrap_or_default(), live: "polite".into() });
                out.push(OutEvent::Relayout);
            }
            ("CodeBlock", Some("copy"), "reset") => {
                self.local.copied.remove(&owner_id);
                self.subtree_pending.insert(owner_id.clone());
                out.push(OutEvent::Relayout);
            }
            ("Resizable", Some("handle"), "drag" | "key") => out.extend(self.resize_event(&n, &owner_id, event, payload.as_ref())),
            // Round 8: a Canvas without `pointer: true` is inert (an image);
            // with it, `press` / `move` / `release` / `leave` fire with the
            // painter's `{x, y}` (drawing units, eui-motion
            // `canvas::to_drawing`).
            ("Canvas", _, "press" | "move" | "release" | "leave") if n.props.get("pointer").and_then(Value::as_bool) != Some(true) => {}
            ("Checkbox" | "Switch", _, "press" | "change") => {
                let current = self.current_prop(&owner_id, "checked").and_then(|v| v.as_bool()).unwrap_or(false);
                // Round 8 (fixtures/interactions-round1.json `checkbox`): a
                // MIXED Checkbox resolves to checked whatever the painter
                // sent, writes `indeterminate: false` (only then) and says
                // both in `change`.
                let mixed = owner_component == "Checkbox" && self.current_prop(&owner_id, "indeterminate").and_then(|v| v.as_bool()) == Some(true);
                let checked = if mixed { true } else { payload.as_ref().and_then(|p| p.get("checked")).and_then(Value::as_bool).unwrap_or(!current) };
                self.local.errors.remove(&owner_id);
                out.extend(self.write_field(&owner_id, "checked", Value::Bool(checked)));
                if mixed {
                    let wrote = self.write_through(&owner_id, "indeterminate", Value::Bool(false));
                    if wrote.is_empty() {
                        // Unbound: kept locally under `<id>.indeterminate`
                        // (a part-style key, so it lives while the
                        // component is unchanged, like any field value).
                        self.local.field_values.insert(format!("{owner_id}.indeterminate"), Value::Bool(false));
                        self.needs_build = true;
                    }
                    out.extend(wrote);
                }
                let change = if owner_component == "Checkbox" { json!({"checked": checked, "indeterminate": false}) } else { json!({"checked": checked}) };
                out.extend(self.fire(&owner_id, "change", Some(change)));
                out.push(OutEvent::Relayout);
            }
            ("Radio", Some("item" | "dot" | "label"), "press") => {
                // The option index is the id suffix (`<owner>.dot.2`); the
                // ROW (`<owner>.item.2`) carries the option's value.
                let suffix = n.id.rsplit('.').next().unwrap_or_default();
                let row_id = format!("{owner_id}.item.{suffix}");
                let value = self.node_by_id(&row_id).and_then(|row| row.props.get("value").cloned()).unwrap_or(Value::Null);
                self.local.errors.remove(&owner_id);
                out.extend(self.write_field(&owner_id, "value", value.clone()));
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": value}))));
                out.push(OutEvent::Relayout);
            }
            ("ChoiceTiles", Some("tile" | "picture" | "label" | "description"), "press") => {
                // EXP-1280: the option index is the id suffix
                // (`<owner>.label.2`); the TILE (`<owner>.tile.2`) carries the
                // option's value and whether it is disabled.
                let suffix = n.id.rsplit('.').next().unwrap_or_default();
                let tile = self.node_by_id(&format!("{owner_id}.tile.{suffix}")).cloned();
                let Some(tile) = tile.filter(|t| t.props.get("disabled").and_then(Value::as_bool) != Some(true)) else { return out };
                let value = tile.props.get("value").map(js).unwrap_or_default();
                let mut props = self.node_by_id(&owner_id).map(|o| o.props.clone()).unwrap_or_default();
                if let Some(current) = self.current_prop(&owner_id, "value") {
                    props.insert("value".into(), current);
                }
                let next = Value::String(crate::layout_tree::fields::choice_toggle(&props, &value));
                self.local.errors.remove(&owner_id);
                out.extend(self.write_field(&owner_id, "value", next.clone()));
                out.extend(self.fire(&owner_id, "change", Some(json!({"value": next}))));
                out.push(OutEvent::Relayout);
            }
            ("Toggle", _, "press") => {
                let current = self.local.pressed_toggles.get(&owner_id).copied().unwrap_or_else(|| n.props.get("pressed").and_then(Value::as_bool).unwrap_or(false));
                self.local.pressed_toggles.insert(owner_id.clone(), !current);
                self.subtree_pending.insert(owner_id.clone());
                out.extend(self.write_through(&owner_id, "pressed", Value::Bool(!current)));
                out.extend(self.fire(&owner_id, "change", Some(json!({"pressed": !current}))));
                out.push(OutEvent::Relayout);
            }
            ("Link", _, "press") => {
                if let Some(url) = n.props.get("href").and_then(Value::as_str) {
                    out.push(OutEvent::OpenUrl { url: url.to_string() });
                }
                out.extend(self.fire(&owner_id, "press", None));
            }
            ("Button", None, "press") if n.props.get("submit").and_then(Value::as_bool) == Some(true) => {
                out.extend(self.fire(&owner_id, "press", None));
                if let Some(form) = n.form.clone() {
                    out.extend(self.submit_form(&form));
                }
            }
            ("Input" | "Textarea" | "Select" | "DatePicker" | "Slider" | "Composer" | "Segmented" | "ChoiceTiles" | "TimePicker" | "DateRangePicker", _, "change" | "commit" | "submit") => {
                let value = payload.as_ref().and_then(|p| p.get("value")).cloned().unwrap_or(Value::Null);
                let name = n.props.get("name").or_else(|| self.node_by_id(&owner_id).and_then(|o| o.props.get("name"))).and_then(Value::as_str).unwrap_or(&owner_id).to_string();
                let path = self.binding_path(&owner_id, "value");
                // A submit carries the text as it stands: written only when
                // it differs (the own write lands before the action fires).
                if event != "submit" || self.current_prop(&owner_id, "value").as_ref() != Some(&value) {
                    out.extend(self.write_field(&owner_id, "value", value.clone()));
                    // `validateOn: change` checks as the user types; a field
                    // already showing errors re-checks on every change.
                    if event == "change" && (self.validate_on(&owner_id) == "change" || self.local.errors.contains_key(&owner_id)) {
                        self.validate_field(&owner_id);
                    }
                }
                out.push(OutEvent::Input { component_id: owner_id.clone(), name, path, value: value.clone(), commit: event != "change" });
                out.extend(self.fire(&owner_id, event, Some(json!({"value": value}))));
                // Enter in a single-line field submits its Form.
                if event == "submit" && owner_component != "Textarea" {
                    if let Some(form) = n.form.clone() {
                        out.extend(self.submit_form(&form));
                    }
                }
            }
            // EXP-1586: a settled zoom writes the bound `scale` (two-way),
            // then fires `zoom {scale, atFit}`.
            ("ZoomableImage", None, "zoom") => {
                if let Some(scale) = payload.as_ref().and_then(|p| p.get("scale")).filter(|s| s.is_number()).cloned() {
                    out.extend(self.write_through(&owner_id, "scale", scale));
                }
                out.extend(self.fire(&owner_id, "zoom", payload));
            }
            ("Form", _, "submit") => out.extend(self.submit_form(&owner_id)),
            ("Input" | "Textarea" | "NumberField" | "Select" | "DatePicker" | "TimePicker" | "ChipInput", _, "blur") => {
                if self.validate_on(&owner_id) == "blur" {
                    self.validate_field(&owner_id);
                    out.push(OutEvent::Relayout);
                }
                out.extend(self.fire(&owner_id, "blur", None));
            }
            _ => {
                out.extend(self.fire(&owner_id, event, payload));
            }
        }
        // #EXP-1760: a pick in an IconPicker / ColorPicker grid (a cell, a
        // swatch, the No icon row) closes the picker's popover, the macro's
        // root, as the IDE's pickers do.
        if event == "press" {
            if let Some(root) = n.part_query.as_ref().and_then(|q| picker_root(&n.id, &q.component, &q.part)) {
                if self.is_open_now(&root) {
                    out.extend(self.set_open(&root, false));
                }
            }
        }
        out
    }

    /// The node, or the native owning it, is `disabled`/`loading` (its own
    /// props, a Form's injection, or the host's `disabled` state).
    /// VAPP-162 (round-5 contract §9): one pointer / key / focus input on a
    /// `hold: true` Button at layout node `index` ([`crate::hold::HoldInput`],
    /// coordinates relative to the button's top-left; the box is the last
    /// laid-out frame). Fires `holdStart` / `holdEnd` / `holdCancel`, and
    /// while held the node carries the `pressed` state and paints its
    /// `holdingLabel` (a relayout follows every start and stop). Anything
    /// but an enabled hold Button: nothing.
    pub fn hold(&mut self, index: u32, input: &crate::hold::HoldInput) -> Vec<OutEvent> {
        self.ensure_reduced();
        if !self.live.get(index as usize).copied().unwrap_or(false) || self.ghosts.contains(&index) {
            return vec![];
        }
        let n = self.nodes[index as usize].clone();
        if n.component != "Button" || n.part.is_some() || n.props.get("hold").and_then(Value::as_bool) != Some(true) {
            return vec![];
        }
        if self.is_inert(&n) {
            // A button disabled mid-hold drops the hold silently.
            if self.local.holds.remove(&n.id).is_some_and(|t| t.active()) {
                self.subtree_pending.insert(n.id.clone());
                return vec![OutEvent::Relayout];
            }
            return vec![];
        }
        let frame = self.last_frame(index).unwrap_or_default();
        let tracker = self.local.holds.entry(n.id.clone()).or_default();
        let Some(fired) = tracker.input(input, frame.w, frame.h) else { return vec![] };
        if !tracker.active() {
            self.local.holds.remove(&n.id);
        }
        self.subtree_pending.insert(n.id.clone());
        let mut out = self.fire(&n.id, fired.name(), None);
        out.push(OutEvent::Relayout);
        out
    }

    /// Whether a `hold` Button is held now.
    pub fn is_held(&self, id: &str) -> bool {
        self.local.holds.get(id).is_some_and(crate::hold::HoldTracker::active)
    }

    pub(super) fn is_inert(&self, n: &LNode) -> bool {
        // #EXP-1765: a `loading` Select stays live (its popup shows the
        // skeleton rows while the options load); `loading` freezes the rest.
        let select = n.component == "Select" || n.owner_component.as_deref() == Some("Select");
        let flagged = |p: &crate::types::Props| p.get("disabled").and_then(Value::as_bool) == Some(true) || (!select && p.get("loading").and_then(Value::as_bool) == Some(true));
        if flagged(&n.props) || self.states.get(&n.id).is_some_and(|s| s.iter().any(|x| x == "disabled")) {
            return true;
        }
        // #EXP-2668: a `readOnly` Select takes no press, key or pick.
        if select && self.read_only_select(&n.id) {
            return true;
        }
        n.owner.as_ref().and_then(|o| self.node_by_id(o)).is_some_and(|o| flagged(&o.props))
    }

    fn context_menu(&mut self, n: &LNode, payload: Option<Value>) -> Vec<OutEvent> {
        // The nearest context Menu (`openOn: contextmenu`) at or above the
        // node; #EXP-2460 (interactions-round1.json `rowLongPress`): a Row on
        // the way opens the press Menu in its trailing slot instead (the
        // natives' long-press), as a press on its trigger would.
        let mut cur = Some(n.index);
        while let Some(c) = cur {
            if let Some(menu) = self.row_menu(c) {
                return self.set_open(&menu, true);
            }
            let node = &self.nodes[c as usize];
            if crate::layout_tree::is_context_menu(&node.component, &node.props) {
                let id = node.id.clone();
                let x = payload.as_ref().and_then(|p| p.get("x")).and_then(Value::as_f64);
                let y = payload.as_ref().and_then(|p| p.get("y")).and_then(Value::as_f64);
                match (x, y) {
                    (Some(x), Some(y)) => {
                        self.local.context_point.insert(id.clone(), (x as f32, y as f32));
                    }
                    _ => {
                        self.local.context_point.remove(&id);
                    }
                }
                return self.set_open(&id, true);
            }
            cur = node.parent;
        }
        vec![]
    }

    /// #EXP-2460: when `index` is a Row's root, the id of the LAST press
    /// Menu inside it (its trailing slot's), never one of a nested Row.
    pub(crate) fn row_menu(&self, index: u32) -> Option<String> {
        let row = self.nodes.get(index as usize)?;
        if !is_row_root(row) {
            return None;
        }
        let mut found = None;
        let mut stack: Vec<u32> = row.children.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            let Some(c) = self.nodes.get(i as usize) else { continue };
            if !self.live.get(i as usize).copied().unwrap_or(false) || c.layer != row.layer || is_row_root(c) {
                continue;
            }
            if c.component == "Menu" && c.part.is_none() && !crate::layout_tree::is_context_menu(&c.component, &c.props) {
                found = Some(c.id.clone());
                continue;
            }
            stack.extend(c.children.iter().rev().copied());
        }
        found
    }

    /// A menu entry pressed: a checkbox (or switch) toggles (its `checked` binding
    /// written), a submenu opens beside its row, an action selects + closes.
    fn menu_select(&mut self, n: &LNode, owner_id: &str) -> Vec<OutEvent> {
        let kind = n.props.get("kind").and_then(Value::as_str).unwrap_or("item").to_string();
        let path: Vec<usize> = n.id.strip_prefix(&format!("{owner_id}.item.")).map(|s| s.split('.').filter_map(|p| p.parse().ok()).collect()).unwrap_or_default();
        let mut out = vec![];
        if kind == "submenu" {
            // #EXP-2696: open it (closing any deeper one), or close it (and
            // what it opened) when it is open; two levels at most.
            let row: Vec<usize> = path.iter().copied().take(crate::layout_tree::MENU_SUBMENU_DEPTH).collect();
            let open = self.local.submenu.get(owner_id).cloned().unwrap_or_default();
            let mut next = if open.starts_with(&row) { row[..row.len().saturating_sub(1)].to_vec() } else { row };
            if next.is_empty() {
                self.local.submenu.remove(owner_id);
            } else {
                next.truncate(crate::layout_tree::MENU_SUBMENU_DEPTH);
                self.local.submenu.insert(owner_id.to_string(), next);
            }
            self.needs_build = true;
            out.push(OutEvent::Relayout);
            return out;
        }
        let value = n.props.get("value").cloned().unwrap_or(Value::Null);
        // FEED-316: a `switch` entry IS a checkbox (same `select`, stays open).
        if kind == "checkbox" || kind == "switch" {
            let checked = !n.props.get("checked").and_then(Value::as_bool).unwrap_or(false);
            // The item's `checked` binding inside the source `items`.
            if let Some(source) = self.source_node(owner_id) {
                let mut item = source.props.get("items");
                for (depth, i) in path.iter().enumerate() {
                    let at = item.and_then(|a| a.get(*i));
                    item = if depth + 1 < path.len() { at.and_then(|x| x.get("items")) } else { at };
                }
                if let Some(binding) = item.and_then(|i| i.get("checked")).filter(|b| is_binding(b)) {
                    let p = absolute_path(binding["@path"].as_str().unwrap_or(""), &self.scope_of(owner_id));
                    if set_pointer(&mut self.data, &p, Some(Value::Bool(checked))).is_ok() {
                        self.data_written(&p);
                        out.push(OutEvent::DataChanged { path: p, value: Value::Bool(checked) });
                    }
                }
            }
            out.extend(self.fire(owner_id, "select", Some(json!({"value": value, "checked": checked}))));
            // A checkbox entry toggles and the menu STAYS open (a11y.json,
            // the React renderer); an action closes it.
        } else {
            out.extend(self.fire(owner_id, "select", Some(json!({"value": value}))));
            // #EXP-2696: a `keepOpen` action stays open (multi-pick).
            if n.props.get("keepOpen").and_then(Value::as_bool) != Some(true) {
                out.extend(self.set_open(owner_id, false));
            }
        }
        out
    }

    /// #EXP-2696: a phone sheet's `back` row: up one submenu level.
    fn menu_back(&mut self, owner_id: &str) -> Vec<OutEvent> {
        if let Some(path) = self.local.submenu.get_mut(owner_id) {
            path.pop();
            if path.is_empty() {
                self.local.submenu.remove(owner_id);
            }
        }
        self.needs_build = true;
        vec![OutEvent::Relayout]
    }

    /// EXP-1259: a search field's text changed: the filter reruns, the
    /// highlight goes back to the top row, the list to its start. `key` =
    /// the SearchList's id or a searchable submenu's `search` part id.
    fn search_query(&mut self, key: &str, owner_id: &str, list_id: &str, query: String) -> Vec<OutEvent> {
        let _ = owner_id;
        self.local.query.insert(key.to_string(), query);
        self.local.active.remove(key);
        self.local.scroll.remove(list_id);
        self.needs_build = true;
        vec![OutEvent::Relayout]
    }

    /// The live rows of a search list (`item` parts under `list_id`), in
    /// order: (slot, position).
    fn search_rows(&self, list_id: &str) -> Vec<u32> {
        let Some(&list) = self.slot_of.get(list_id) else { return vec![] };
        self.nodes[list as usize].children.iter().copied().filter(|&c| self.live.get(c as usize).copied().unwrap_or(false) && self.nodes[c as usize].part.as_deref() == Some("item")).collect()
    }

    /// A key in a search field: ArrowDown / ArrowUp move the highlighted
    /// row (no wrap) and scroll it into the list's window; Enter / Tab
    /// pick it.
    fn search_key(&mut self, key: &str, owner_id: &str, list_id: &str, pressed: &str) -> Vec<OutEvent> {
        let rows = self.search_rows(list_id);
        if rows.is_empty() {
            return vec![];
        }
        let active = self.local.active.get(key).copied().unwrap_or(0).min(rows.len() - 1);
        match pressed {
            "ArrowDown" | "ArrowUp" => {
                let next = if pressed == "ArrowDown" { (active + 1).min(rows.len() - 1) } else { active.saturating_sub(1) };
                if next == active {
                    return vec![];
                }
                self.local.active.insert(key.to_string(), next);
                // Keep the row inside the window (the frames of the last pass).
                let slot = rows[next];
                if let (Some(&list), Some(row)) = (self.slot_of.get(list_id), self.last_frames.get(slot as usize).copied()) {
                    if let Some(view) = self.last_frames.get(list as usize).copied() {
                        let offset = self.scroll_offset(list_id).1;
                        let reveal = crate::layout_tree::search::reveal_offset(next, row.h, view.h, offset);
                        if (reveal - offset).abs() > 0.5 {
                            self.local.scroll.insert(list_id.to_string(), (0.0, reveal));
                        }
                    }
                }
                self.needs_build = true;
                vec![OutEvent::Relayout]
            }
            "Enter" | "Tab" => {
                let n = self.nodes[rows[active] as usize].clone();
                if n.props.get("disabled").and_then(Value::as_bool) == Some(true) {
                    return vec![];
                }
                if self.nodes[rows[active] as usize].owner_component.as_deref() == Some("Menu") {
                    self.menu_select(&n, owner_id)
                } else {
                    self.search_pick(&n, owner_id)
                }
            }
            _ => vec![],
        }
    }

    /// A SearchList row picked: `value` written (bound, else held locally),
    /// `select` fired.
    fn search_pick(&mut self, n: &LNode, owner_id: &str) -> Vec<OutEvent> {
        let value = n.props.get("value").cloned().unwrap_or(Value::Null);
        let mut out = self.write_field(owner_id, "value", value.clone());
        out.extend(self.fire(owner_id, "select", Some(json!({"value": value}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn select_option(&mut self, n: &LNode, owner_id: &str) -> Vec<OutEvent> {
        let v = n.props.get("value").map(js).unwrap_or_default();
        let owner = self.node_by_id(owner_id).cloned();
        let multiple = owner.as_ref().and_then(|o| o.props.get("multiple")).and_then(Value::as_bool).unwrap_or(false);
        // #EXP-2628: the create row fires `create {query}`; a single Select
        // closes, a multiple one stays open.
        if n.props.get("create").and_then(Value::as_bool) == Some(true) {
            let query = n.props.get("query").map(js).unwrap_or_default();
            let mut out = self.fire(owner_id, "create", Some(json!({"query": query})));
            if multiple {
                out.push(OutEvent::Relayout);
            } else {
                out.extend(self.set_open(owner_id, false));
            }
            return out;
        }
        // #EXP-2625: a preset row sets its whole set (option order).
        let preset = n.props.get("preset").and_then(Value::as_bool).unwrap_or(false);
        let value = if multiple && preset {
            v.clone()
        } else if multiple {
            let current = self.current_prop(owner_id, "value").filter(|v| !v.is_null()).map(|v| js(&v)).unwrap_or_default();
            let mut set: Vec<String> = current.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
            if set.contains(&v) {
                set.retain(|x| *x != v);
            } else {
                set.push(v.clone());
            }
            set.join(",")
        } else {
            // VAPP-146: picking the option that holds the current value ("" for
            // an unseeded one) only closes: nothing is written or fired.
            if self.current_prop(owner_id, "value").filter(|v| !v.is_null()).map(|v| js(&v)).unwrap_or_default() == v {
                return self.set_open(owner_id, false);
            }
            v
        };
        self.local.errors.remove(owner_id);
        let mut out = self.write_field(owner_id, "value", Value::String(value.clone()));
        out.extend(self.fire(owner_id, "change", Some(json!({"value": value}))));
        if multiple {
            out.push(OutEvent::Relayout);
        } else {
            out.extend(self.set_open(owner_id, false));
        }
        out
    }

    fn calendar_month(&self, id: &str) -> (i32, u32) {
        if let Some(m) = self.local.month.get(id) {
            return *m;
        }
        let owner = self.node_by_id(id);
        let start = owner.and_then(|o| o.props.get("value").or_else(|| o.props.get("start"))).and_then(Value::as_str).and_then(dates::parse);
        // The builder's order: the value, `today` (the prop, else the host's), `min`.
        let prop = |k: &str| owner.and_then(|o| o.props.get(k)).and_then(Value::as_str).and_then(dates::parse).map(|(y, m, _)| (y, m));
        start
            .map(|(y, m, _)| (y, m))
            .or_else(|| prop("today"))
            .or_else(|| self.settings.today.as_deref().and_then(dates::parse).map(|(y, m, _)| (y, m)))
            .or_else(|| prop("min"))
            .unwrap_or((2026, 1))
    }

    /// DateRangePicker: the first pick anchors, the second completes the
    /// range (ordered) and closes.
    fn range_pick(&mut self, n: &LNode, owner_id: &str) -> Vec<OutEvent> {
        let date = n.props.get("date").map(js).unwrap_or_default();
        let mut out = vec![];
        match self.local.range_anchor.remove(owner_id) {
            None => {
                self.local.range_anchor.insert(owner_id.to_string(), date);
                self.needs_build = true;
                out.push(OutEvent::Relayout);
            }
            Some(first) => {
                let (start, end) = if first <= date { (first, date) } else { (date, first) };
                let a = self.write_through(owner_id, "start", Value::String(start.clone()));
                let b = self.write_through(owner_id, "end", Value::String(end.clone()));
                if a.is_empty() && b.is_empty() {
                    self.local.field_values.insert(owner_id.to_string(), json!({"start": start, "end": end}));
                }
                out.extend(a);
                out.extend(b);
                out.extend(self.fire(owner_id, "change", Some(json!({"start": start, "end": end}))));
                out.extend(self.set_open(owner_id, false));
            }
        }
        out
    }

    /// The reference's `clamp`: into `[min, max]`, then rounded to the
    /// precision (`precision`, else the step's decimals) like `toFixed`.
    fn clamp_number(&self, id: &str, v: f64) -> f64 {
        let Some(owner) = self.node_by_id(id) else { return v };
        let (_, precision) = number_step_precision(&owner.props);
        clamp_number_value(v, number_prop(&owner.props, "min"), number_prop(&owner.props, "max"), precision)
    }

    /// A stepper press: from the value, else `min` when it is above 0, else
    /// 0 (the reference's `stepBy`).
    fn number_step(&mut self, id: &str, up: bool) -> Vec<OutEvent> {
        let owner = self.node_by_id(id).cloned();
        let (step, _) = owner.as_ref().map(|o| number_step_precision(&o.props)).unwrap_or((1.0, 0));
        let min = owner.as_ref().and_then(|o| number_prop(&o.props, "min"));
        let value = self.current_prop(id, "value").filter(|v| !v.is_null() && v.as_str() != Some("")).map(|v| match v {
            Value::Number(n) => n.as_f64().unwrap_or(0.0),
            other => crate::json::to_number(&other),
        });
        let current = value.unwrap_or_else(|| min.filter(|m| *m > 0.0).unwrap_or(0.0));
        let next = self.clamp_number(id, if up { current + step } else { current - step });
        let v = crate::json::number(next);
        self.local.errors.remove(id);
        let mut out = self.write_field(id, "value", v.clone());
        out.extend(self.fire(id, "change", Some(json!({"value": v}))));
        out.push(OutEvent::Relayout);
        out
    }

    /// A prop's CURRENT value: the data model when bound, else the local
    /// state an event left, else the node's props (events may arrive
    /// several times between two layouts).
    fn current_prop(&self, id: &str, prop: &str) -> Option<Value> {
        if let Some(path) = self.binding_path(id, prop) {
            let scope = self.scope_of(id);
            return self.resolve_ctx(&scope).read(&path).cloned();
        }
        let local = match prop {
            "values" => self.local.chips.get(id).map(|v| Value::Array(v.iter().cloned().map(Value::String).collect())),
            "files" => self.local.files.get(id).map(|f| Value::Array(f.clone())),
            "selected" => self.local.selected.get(id).map(|v| Value::Array(v.iter().cloned().map(Value::String).collect())),
            "sort" => self.local.sort.get(id).map(|(k, d)| json!({"key": k, "direction": d})),
            "checked" | "value" => self.local.field_values.get(id).cloned(),
            "indeterminate" => self.local.field_values.get(&format!("{id}.indeterminate")).cloned(),
            _ => None,
        };
        local.or_else(|| self.node_by_id(id).and_then(|o| o.props.get(prop)).cloned())
    }

    fn chip_values(&self, id: &str) -> Vec<String> {
        self.current_prop(id, "values").and_then(|v| v.as_array().map(|a| a.iter().map(js).collect())).unwrap_or_default()
    }

    fn chips_write(&mut self, id: &str, values: Vec<String>) -> Vec<OutEvent> {
        let value = Value::Array(values.iter().cloned().map(Value::String).collect());
        let out = self.write_through(id, "values", value);
        if out.is_empty() {
            self.local.chips.insert(id.to_string(), values);
        } else {
            self.local.chips.remove(id);
        }
        self.needs_build = true;
        out
    }

    fn chip_add(&mut self, id: &str, value: &str) -> Vec<OutEvent> {
        self.local.query.remove(id);
        self.needs_build = true;
        let mut values = self.chip_values(id);
        let max = self.node_by_id(id).and_then(|o| o.props.get("max")).and_then(Value::as_f64);
        if value.is_empty() || values.iter().any(|v| v == value) || max.is_some_and(|m| values.len() as f64 >= m) {
            return vec![OutEvent::Relayout];
        }
        values.push(value.to_string());
        let mut out = self.chips_write(id, values.clone());
        out.extend(self.fire(id, "add", Some(json!({"value": value}))));
        out.extend(self.fire(id, "change", Some(json!({"values": values}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn chip_remove(&mut self, id: &str, value: &str) -> Vec<OutEvent> {
        let mut values = self.chip_values(id);
        values.retain(|v| v != value);
        let mut out = self.chips_write(id, values.clone());
        out.extend(self.fire(id, "remove", Some(json!({"value": value}))));
        out.extend(self.fire(id, "change", Some(json!({"values": values}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn files_of(&self, id: &str) -> Vec<Value> {
        self.current_prop(id, "files").and_then(|v| v.as_array().cloned()).unwrap_or_default()
    }

    fn files_write(&mut self, id: &str, files: Vec<Value>) -> Vec<OutEvent> {
        let out = self.write_through(id, "files", Value::Array(files.clone()));
        if out.is_empty() {
            self.local.files.insert(id.to_string(), files);
        } else {
            self.local.files.remove(id);
        }
        self.needs_build = true;
        out
    }

    /// Picked or dropped files (`{files: [{name, size, type}]}`): too-large
    /// ones are refused (the field shows `fileTooLargeNamed`), the rest attached
    /// and announced to the host as `upload`.
    fn files_upload(&mut self, id: &str, payload: Option<Value>) -> Vec<OutEvent> {
        let incoming: Vec<Value> = payload.as_ref().and_then(|p| p.get("files")).and_then(Value::as_array).cloned().unwrap_or_default();
        let owner = self.node_by_id(id).cloned();
        let max = owner.as_ref().and_then(|o| o.props.get("maxSize")).and_then(Value::as_f64);
        let multiple = owner.as_ref().and_then(|o| o.props.get("multiple")).and_then(Value::as_bool).unwrap_or(false);
        let (ok, refused): (Vec<Value>, Vec<Value>) = incoming.into_iter().partition(|f| !max.is_some_and(|m| f.get("size").and_then(Value::as_f64).is_some_and(|s| s > m)));
        if !refused.is_empty() {
            let name = owner.as_ref().and_then(|o| o.props.get("name")).map(js).unwrap_or_default();
            let template = self.strings.get("fileTooLargeNamed").cloned().unwrap_or_default();
            let messages = refused
                .iter()
                .map(|f| {
                    let mut params = serde_json::Map::new();
                    params.insert("name".into(), Value::String(f.get("name").map(js).unwrap_or_default()));
                    crate::strings::format_string(&template, &params)
                })
                .collect();
            self.local.errors.insert(id.to_string(), FieldErrors { name, messages, shown: None });
        } else {
            self.local.errors.remove(id);
        }
        let accepted: Vec<Value> = if multiple { ok } else { ok.into_iter().take(1).collect() };
        if accepted.is_empty() {
            // Nothing attached: the list stays (the refusals show).
            self.needs_build = true;
            return vec![OutEvent::Relayout];
        }
        // A re-picked name replaces its earlier entry (the React reference).
        let mut files: Vec<Value> = if multiple { self.files_of(id) } else { Vec::new() };
        files.retain(|f| !accepted.iter().any(|a| a.get("name") == f.get("name")));
        files.extend(accepted.iter().cloned());
        // The own write = the whole list; the payload = the whole list plus
        // the new batch (`added`).
        let mut out = self.files_write(id, files.clone());
        out.extend(self.fire(id, "upload", Some(json!({"files": files, "added": accepted}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn file_remove(&mut self, id: &str, i: usize) -> Vec<OutEvent> {
        let mut files = self.files_of(id);
        if i >= files.len() {
            return vec![];
        }
        let removed = files.remove(i);
        let mut out = self.files_write(id, files.clone());
        out.extend(self.fire(id, "remove", Some(json!({"name": removed.get("name").cloned().unwrap_or(Value::Null), "files": files}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn table_sort(&mut self, n: &LNode, id: &str) -> Vec<OutEvent> {
        if n.props.get("sortable").and_then(Value::as_bool) != Some(true) {
            return vec![];
        }
        let key = n.props.get("key").map(js).unwrap_or_default();
        let current = self.current_prop(id, "sort");
        let same = current.as_ref().and_then(|s| s.get("key")).map(js).as_deref() == Some(key.as_str());
        let dir = if same && current.as_ref().and_then(|s| s.get("direction")).and_then(Value::as_str) == Some("asc") { "desc" } else { "asc" };
        let sort = json!({"key": key, "direction": dir});
        let mut out = self.write_through(id, "sort", sort.clone());
        if out.is_empty() {
            self.local.sort.insert(id.to_string(), (key, dir.to_string()));
        }
        self.needs_build = true;
        out.extend(self.fire(id, "sort", Some(json!({"sort": sort}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn table_selected(&self, id: &str) -> Vec<String> {
        self.current_prop(id, "selected").and_then(|v| v.as_array().map(|a| a.iter().map(js).collect())).unwrap_or_default()
    }

    fn table_select(&mut self, id: &str, selected: Vec<String>) -> Vec<OutEvent> {
        let value = Value::Array(selected.iter().cloned().map(Value::String).collect());
        let mut out = self.write_through(id, "selected", value.clone());
        if out.is_empty() {
            self.local.selected.insert(id.to_string(), selected);
        }
        self.needs_build = true;
        out.extend(self.fire(id, "select", Some(json!({"selected": value}))));
        out.push(OutEvent::Relayout);
        out
    }

    fn table_row(&mut self, n: &LNode, id: &str) -> Vec<OutEvent> {
        let key = n.props.get("key").map(js).unwrap_or_default();
        let row = self.node_by_id(id).and_then(|o| o.props.get("rows")).and_then(|r| r.get(n.props.get("index").and_then(Value::as_u64).unwrap_or(0) as usize)).cloned().unwrap_or(Value::Null);
        let mut out = self.fire(id, "rowPress", Some(json!({"key": key, "row": row})));
        let selectable = self.node_by_id(id).and_then(|o| o.props.get("selectable")).and_then(Value::as_str).unwrap_or("none").to_string();
        if selectable == "single" {
            let current = self.table_selected(id);
            let next = if current == [key.clone()] { vec![] } else { vec![key] };
            out.extend(self.table_select(id, next));
        }
        out
    }

    fn table_check(&mut self, n: &LNode, id: &str) -> Vec<OutEvent> {
        let mut selected = self.table_selected(id);
        if n.props.get("header").and_then(Value::as_bool) == Some(true) {
            let all: Vec<String> = self.nodes.iter().enumerate().filter(|(i, r)| self.live[*i] && r.owner.as_deref() == Some(id) && r.part.as_deref() == Some("row")).filter_map(|(_, r)| r.props.get("key").map(js)).collect();
            let rows = self.node_by_id(id).and_then(|o| o.props.get("rows")).and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            let checked = n.props.get("checked").and_then(Value::as_bool).unwrap_or(false);
            selected = if checked {
                vec![]
            } else if all.len() == rows {
                all
            } else {
                let key = self.node_by_id(id).and_then(|o| o.props.get("rowKey")).map(js).unwrap_or_else(|| "id".into());
                self.node_by_id(id).and_then(|o| o.props.get("rows")).and_then(Value::as_array).map(|rs| rs.iter().enumerate().map(|(i, r)| r.get(&key).map(js).unwrap_or_else(|| i.to_string())).collect()).unwrap_or_default()
            };
        } else {
            let key = n.props.get("key").map(js).unwrap_or_default();
            if selected.contains(&key) {
                selected.retain(|k| *k != key);
            } else {
                selected.push(key);
            }
        }
        self.table_select(id, selected)
    }

    // ------------------------------------------------------------------
    // Resizable (round 2 §1)
    // ------------------------------------------------------------------

    /// #VAPP-285: a key on a `treeitem` (a Tree row): `crate::tree::tree_key`
    /// over the tree's visible treeitems (pre-order under the nearest
    /// `tree`): a move = a `Focus` event; a fold falls through to the fold
    /// keys (`None`); nothing = handled, no events.
    fn tree_key_event(&mut self, n: &LNode, index: u32, payload: Option<&Value>) -> Option<Vec<OutEvent>> {
        let role = |node: &LNode| node.accessibility.as_ref().and_then(|a| a.get("role")).and_then(Value::as_str).map(str::to_string);
        if role(n).as_deref() != Some("treeitem") {
            return None;
        }
        let mut container = n.parent;
        while let Some(p) = container {
            let node = &self.nodes[p as usize];
            if role(node).as_deref() == Some("tree") {
                break;
            }
            container = node.parent;
        }
        let container = container?;
        let mut items: Vec<u32> = Vec::new();
        let mut stack: Vec<u32> = self.nodes[container as usize].children.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            let Some(node) = self.nodes.get(i as usize) else { continue };
            if !self.live.get(i as usize).copied().unwrap_or(false) || node.hidden {
                continue;
            }
            if role(node).as_deref() == Some("treeitem") {
                items.push(i);
            }
            stack.extend(node.children.iter().rev().copied());
        }
        let rows: Vec<crate::tree::TreeKeyRow> = items
            .iter()
            .map(|&i| {
                let a = self.nodes[i as usize].accessibility.as_ref();
                crate::tree::TreeKeyRow {
                    level: a.and_then(|a| a.get("level")).and_then(Value::as_f64).unwrap_or(1.0) as u32,
                    expanded: a.and_then(|a| a.get("expanded")).and_then(Value::as_bool),
                }
            })
            .collect();
        let at = items.iter().position(|&i| i == index)?;
        let key = payload.and_then(|p| p.get("key")).and_then(Value::as_str).unwrap_or_default();
        let rtl = self.node_state.get(index as usize).is_some_and(|s| s.direction == taffy::style::Direction::Rtl);
        match crate::tree::tree_key(&rows, at, key, rtl) {
            Some(crate::tree::TreeKeyResult::Focus(to)) => {
                let slot = items[to];
                Some(vec![OutEvent::Focus { id: self.nodes[slot as usize].id.clone(), index: slot }])
            }
            Some(crate::tree::TreeKeyResult::Toggle) => None,
            None => Some(vec![]),
        }
    }

    /// #VAPP-284: a key on a node with an `on.toggle` and a boolean
    /// `expanded` (a foldable Row's head or fold button): `toggle` when the
    /// key changes the state (`crate::fold::fold_key`, the node's own
    /// direction), nothing otherwise. `None` = not a folding node.
    fn fold_key_event(&mut self, n: &LNode, index: u32, payload: Option<&Value>) -> Option<Vec<OutEvent>> {
        let expanded = n.accessibility.as_ref().and_then(|a| a.get("expanded")).and_then(Value::as_bool)?;
        let folds = n.on.as_ref().is_some_and(|on| on.contains_key("toggle"));
        if !folds {
            return None;
        }
        let key = payload.and_then(|p| p.get("key")).and_then(Value::as_str).unwrap_or_default();
        let rtl = self.node_state.get(index as usize).is_some_and(|s| s.direction == taffy::style::Direction::Rtl);
        if !crate::fold::fold_key(key, expanded, rtl) {
            return Some(vec![]);
        }
        let mut out = self.fire(&n.id, "toggle", None);
        out.push(OutEvent::Relayout);
        Some(out)
    }

    /// A Resizable's sizes as shown, its limits, axis, rtl and slot.
    fn resizable_state(&self, owner_id: &str) -> Option<ResizableState> {
        let slot = *self.slot_of.get(owner_id)?;
        let owner = &self.nodes[slot as usize];
        let sizes: Vec<f64> = owner.props.get("sizes").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect())?;
        let limits = crate::resizable::PanelLimits::list(owner.props.get("panels"));
        let orientation = if owner.props.get("direction").and_then(Value::as_str) == Some("vertical") { crate::resizable::Orientation::Vertical } else { crate::resizable::Orientation::Horizontal };
        let rtl = self.node_state.get(slot as usize).is_some_and(|s| s.direction == taffy::style::Direction::Rtl);
        Some((sizes, limits, orientation, rtl, slot))
    }

    /// A handle drag or key. `drag {phase: start|move|end, delta}` (`delta`
    /// = px on the main axis since the drag STARTED, screen direction):
    /// sizes follow from the START sizes (no drift), the end writes a bound
    /// `sizes` and fires `change {sizes}`. `key {key}` (Arrow*/Home/End/
    /// Enter, `keyboardResize`) writes and fires at once. Like the
    /// reference, nothing is written or fired when the sizes did not change
    /// (a click without movement, a key at a limit, any other key).
    fn resize_event(&mut self, n: &LNode, owner_id: &str, event: &str, payload: Option<&Value>) -> Vec<OutEvent> {
        let Some((sizes, limits, orientation, rtl, slot)) = self.resizable_state(owner_id) else { return vec![] };
        let handle = n.props.get("handle").and_then(Value::as_u64).unwrap_or(0) as usize;
        let hairline = self.effective.as_ref().and_then(|t| t.tokens.control.get("hairline").copied()).unwrap_or(1.0);
        let next = if event == "key" {
            let key = payload.and_then(|p| p.get("key")).and_then(Value::as_str).unwrap_or("");
            if !crate::resizable::RESIZE_KEYS.contains(&key) {
                return vec![];
            }
            let next = crate::resizable::keyboard_resize(&sizes, handle, key, orientation, rtl, &limits);
            if next == sizes {
                return vec![];
            }
            next
        } else {
            let phase = payload.and_then(|p| p.get("phase")).and_then(Value::as_str).unwrap_or("move");
            if phase == "start" {
                self.local.drags.insert(n.id.clone(), sizes);
                return vec![];
            }
            let start = self.local.drags.get(&n.id).cloned().unwrap_or(sizes.clone());
            let px = payload.and_then(|p| p.get("delta")).and_then(Value::as_f64).unwrap_or(0.0);
            let frame = self.last_frames.get(slot as usize).copied().unwrap_or_default();
            let container = if orientation == crate::resizable::Orientation::Vertical { frame.h } else { frame.w } as f64;
            let delta = crate::resizable::drag_delta(px, container, start.len(), orientation, rtl, hairline);
            let next = crate::resizable::resize_panels(&start, handle, delta, &limits);
            if phase != "end" {
                if next != sizes {
                    self.local.sizes.insert(owner_id.to_string(), next);
                    self.subtree_pending.insert(owner_id.to_string());
                    return vec![OutEvent::Relayout];
                }
                return vec![];
            }
            self.local.drags.remove(&n.id);
            if next == start {
                // No net movement: drop the live preview, commit nothing.
                if sizes != start {
                    if self.binding_path(owner_id, "sizes").is_some() {
                        self.local.sizes.remove(owner_id);
                    } else {
                        self.local.sizes.insert(owner_id.to_string(), start);
                    }
                    self.subtree_pending.insert(owner_id.to_string());
                    return vec![OutEvent::Relayout];
                }
                return vec![];
            }
            next
        };
        let value = json!(next);
        let mut out = self.write_through(owner_id, "sizes", value.clone());
        if out.is_empty() {
            self.local.sizes.insert(owner_id.to_string(), next);
        } else {
            self.local.sizes.remove(owner_id);
        }
        self.needs_build = true;
        out.extend(self.fire(owner_id, "change", Some(json!({"sizes": value}))));
        out.push(OutEvent::Relayout);
        out
    }

    // ------------------------------------------------------------------
    // Forms
    // ------------------------------------------------------------------

    /// Validation `checks` of a field evaluated against the data model: the
    /// messages of the failing `error`s (round 9 §6.6: warning and info never
    /// block). The reference's `failingChecks`: a check WITH a `condition`
    /// fails when it resolves to nothing (an unseeded path), `null`, `false`
    /// or `""` (0 passes); a `$string.<id>` message resolves through the
    /// surface's strings; a message that is not a string reads
    /// `$string.checkFailed`.
    pub fn failing_checks(&self, id: &str) -> Vec<String> {
        self.field_checks(id).0
    }

    /// Round 9 §6.6: a field's check state: the blocking messages and the
    /// ONE message it paints.
    pub fn field_checks(&self, id: &str) -> (Vec<String>, Option<crate::layout_tree::FieldMessage>) {
        let Some(node) = self.source_node(id) else { return (vec![], None) };
        let scope = self.scope_of(id);
        let ctx = self.resolve_ctx(&scope);
        let results: Vec<Value> = node
            .props
            .get("checks")
            .and_then(Value::as_array)
            .map(|checks| checks.iter().filter(|c| c.get("condition").is_some()).map(|c| crate::data::evaluate_check(c, &ctx)).collect())
            .unwrap_or_default();
        crate::data::field_checks(&results, |r| {
            r.get("message").and_then(Value::as_str).map(|message| crate::strings::resolve_string(message, &self.strings).to_string()).unwrap_or_else(|| {
                self.strings.get("checkFailed").or_else(|| self.strings.get("invalidValue")).cloned().unwrap_or_else(|| "Invalid value".into())
            })
        })
    }

    /// A field's `validateOn` (its prop, else the catalog default, else blur).
    fn validate_on(&self, id: &str) -> String {
        let node = self.node_by_id(id);
        node.and_then(|n| n.props.get("validateOn"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| node.and_then(|n| self.view.component(&n.component)).and_then(|d| d.props.get("validateOn")).and_then(|p| p.default.as_ref()).and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| "blur".into())
    }

    /// Run one field's checks now (its errors show or clear).
    fn validate_field(&mut self, id: &str) {
        let (messages, shown) = self.field_checks(id);
        let name = self.node_by_id(id).and_then(|n| n.props.get("name")).map(js).unwrap_or_default();
        let before = self.local.errors.get(id).cloned();
        if shown.is_none() {
            self.local.errors.remove(id);
        } else {
            self.local.errors.insert(id.to_string(), FieldErrors { name, messages, shown });
        }
        if before != self.local.errors.get(id).cloned() {
            self.needs_build = true;
        }
    }

    /// The value a field contributes to its Form's `submit`.
    fn field_value(&self, id: &str, component: &str) -> Value {
        if let Some(v) = self.local.field_values.get(id) {
            return v.clone();
        }
        let props = self.node_by_id(id).map(|n| n.props.clone()).unwrap_or_default();
        match component {
            "Checkbox" | "Switch" => props.get("checked").cloned().unwrap_or(Value::Bool(false)),
            "ChipInput" => props.get("values").cloned().unwrap_or(json!([])),
            "FileUpload" => props.get("files").cloned().unwrap_or(json!([])),
            "DateRangePicker" => json!({"start": props.get("start").cloned().unwrap_or(Value::Null), "end": props.get("end").cloned().unwrap_or(Value::Null)}),
            "TimePicker" => props.get("value").filter(|v| v.as_str().and_then(parse_time).is_some()).cloned().unwrap_or(Value::Null),
            _ => props.get("value").cloned().unwrap_or(Value::Null),
        }
    }

    /// Submit a Form: every field's checks run; any failure → no `submit`,
    /// `invalid {errors}`, every failing field shows its messages, focus
    /// moves to the first and `invalidFields` is announced. A busy form
    /// refuses.
    pub fn submit_form(&mut self, form_id: &str) -> Vec<OutEvent> {
        self.ensure_reduced();
        let Some(form) = self.source_node(form_id) else { return vec![] };
        if self.node_by_id(form_id).and_then(|n| n.props.get("busy")).and_then(Value::as_bool) == Some(true) {
            return vec![];
        }
        let mut fields: Vec<(String, String, String)> = Vec::new();
        fn walk(n: &UiNode, out: &mut Vec<(String, String, String)>, top: bool) {
            if !top && n.component == "Form" {
                return;
            }
            if FORM_FIELDS.contains(&n.component.as_str()) {
                if let Some(name) = n.props.get("name").and_then(Value::as_str) {
                    out.push((n.id.clone(), n.component.clone(), name.to_string()));
                }
            }
            for s in n.slots.iter().flat_map(|s| s.values()) {
                walk(s, out, false);
            }
            for c in &n.children {
                walk(c, out, false);
            }
        }
        walk(&form, &mut fields, true);
        // A Form inside a template row / slot cell: its fields are instances
        // with the same suffix as the Form.
        let suffix = self.instance_suffix(form_id);
        if !suffix.is_empty() {
            for f in &mut fields {
                f.0.push_str(&suffix);
            }
        }
        let mut errors = Vec::new();
        let mut first_invalid: Option<String> = None;
        for (id, _, name) in &fields {
            let (failed, shown) = self.field_checks(id);
            if shown.is_none() {
                self.local.errors.remove(id);
                continue;
            }
            // Round 9 §6.6: only an `error` blocks; a submit reveals the rest.
            if !failed.is_empty() {
                first_invalid.get_or_insert_with(|| id.clone());
            }
            for m in &failed {
                errors.push(json!({"name": name, "message": m}));
            }
            self.local.errors.insert(id.clone(), FieldErrors { name: name.clone(), messages: failed, shown });
        }
        self.needs_build = true;
        let mut out = vec![];
        if let Some(first) = first_invalid {
            out.extend(self.fire(form_id, "invalid", Some(json!({"errors": errors}))));
            let index = self.slot_of.get(&first).copied().unwrap_or(0);
            out.push(OutEvent::Focus { id: first, index });
            out.push(OutEvent::Announce { text: self.strings.get("invalidFields").cloned().unwrap_or_default(), live: "assertive".into() });
            out.push(OutEvent::Relayout);
            return out;
        }
        let mut values = Map::new();
        for (id, component, name) in &fields {
            values.insert(name.clone(), self.field_value(id, component));
        }
        let fired = self.fire(form_id, "submit", Some(json!({"values": values})));
        let calls = fired.iter().any(|e| matches!(e, OutEvent::FunctionCall { .. }));
        out.extend(fired);
        // Round 4 (VAPP-103, `src/dynamic.ts submitClosesOverlay`): a valid
        // submit closes the nearest overlay around the form when it is a
        // dismissible Dialog or Drawer, like a dismiss (`open` false
        // written through, `change {open: false}`). #VAPP-330: a submit that
        // calls a host function closes only once the call succeeded.
        if let Some(overlay) = self.enclosing_modal(form_id) {
            if calls {
                out.push(OutEvent::CloseAfterCall { id: overlay });
            } else {
                out.extend(self.set_open(&overlay, false));
            }
        }
        out.push(OutEvent::Relayout);
        out
    }

    /// The overlay a valid submit of form `id` closes (`src/dynamic.ts
    /// submitClosesOverlay`): the NEAREST enclosing overlay of any kind
    /// decides — up the parent chain, a layer's root continuing at the
    /// overlay that owns it — and closes only when it is a dismissible
    /// Dialog or Drawer (`dismissible: false`, an AlertDialog, never
    /// auto-closes); a nearest Popover, Menu, Tooltip or Toast closes
    /// nothing.
    fn enclosing_modal(&self, id: &str) -> Option<String> {
        const OVERLAYS: [&str; 6] = ["Dialog", "Drawer", "Popover", "Tooltip", "Menu", "Toast"];
        let mut cur = self.node_by_id(id).map(|n| n.index);
        let mut guard = 0;
        let nearest = loop {
            let Some(i) = cur else { return None };
            guard += 1;
            if guard > 100_000 {
                return None;
            }
            let n = &self.nodes[i as usize];
            if n.part.is_none() && OVERLAYS.contains(&n.component.as_str()) && n.id != id {
                break n.id.clone();
            }
            if n.owner_component.as_deref().is_some_and(|c| OVERLAYS.contains(&c)) {
                break n.owner.clone()?;
            }
            cur = n.parent.or_else(|| n.owner.as_deref().and_then(|o| self.node_by_id(o)).map(|o| o.index));
        };
        let overlay = self.node_by_id(&nearest)?;
        let modal = matches!(overlay.component.as_str(), "Dialog" | "Drawer");
        let dismissible = overlay.props.get("dismissible").and_then(Value::as_bool) != Some(false);
        (modal && dismissible).then_some(nearest)
    }

    // ------------------------------------------------------------------
    // Host commands
    // ------------------------------------------------------------------

    /// `focus {id}`, `announce {text, live}`, `scrollIntoView {id}`.
    pub fn command(&mut self, command: &SurfaceCommand) -> Vec<OutEvent> {
        self.ensure_reduced();
        match command {
            SurfaceCommand::Announce { text, live } => vec![OutEvent::Announce { text: text.clone(), live: live.clone().unwrap_or_else(|| "polite".into()) }],
            SurfaceCommand::Focus { id } => {
                let Some(&slot) = self.slot_of.get(id) else { return vec![] };
                // The first focusable node at or below it.
                let mut stack = vec![slot];
                while let Some(s) = stack.pop() {
                    let n = &self.nodes[s as usize];
                    if n.hidden {
                        continue;
                    }
                    if n.pressable || matches!(n.part.as_deref(), Some("field" | "input" | "trigger" | "search")) {
                        return vec![OutEvent::Focus { id: n.id.clone(), index: s }];
                    }
                    stack.extend(n.children.iter().rev());
                }
                vec![OutEvent::Focus { id: id.clone(), index: slot }]
            }
            SurfaceCommand::ScrollIntoView { id } => self.scroll_into_view(id),
            SurfaceCommand::ScrollToIndex { id, index, align } => self.scroll_to_index(id, *index as usize, align.as_deref().and_then(crate::list::ScrollAlign::parse).unwrap_or_default()),
        }
    }

    /// Round 2 (§5): bring item `index` (DATA order, before a local sort)
    /// of the List or Table `id` into view, `align`ed, the pinned section
    /// header subtracted. Its own, its scrolling ancestor's or the host's
    /// offset moves (the host's: [`OutEvent::ScrollSurface`]); a windowed
    /// list renders the item on the next pass.
    pub fn scroll_to_index(&mut self, id: &str, index: usize, align: crate::list::ScrollAlign) -> Vec<OutEvent> {
        self.ensure_reduced();
        use crate::layout_tree::ListViewSource;
        let Some(spec) = self.lists.iter().find(|l| l.id == id).cloned() else { return vec![] };
        let pos = match &spec.data_index {
            Some(map) => map.iter().position(|d| *d == Some(index)),
            None => Some(spec.static_count + index),
        };
        let Some(pos) = pos.filter(|p| *p < spec.keys.len()) else { return vec![] };
        // Over the window's cached offsets: a row's extent = the next
        // offset − the gap (O(1) past the cache).
        let Some(window) = self.local.lists.get_mut(id) else { return vec![] };
        window.gap = spec.gap;
        let offsets = window.offsets_cached(&spec.keys);
        let count = spec.keys.len();
        let extent = |r: usize| (offsets[r + 1] - offsets[r] - if r + 1 < count { spec.gap } else { 0.0 }) as f64;
        let h = spec.horizontal;
        let axis = |p: (f32, f32)| if h { p.0 } else { p.1 };
        let own = self.local.scroll.get(id).copied().map(axis).unwrap_or(0.0);
        let view = self.local.list_views.get(id).cloned();
        let (source, viewport) = match view {
            Some(v) => (v.source, v.viewport),
            None => (ListViewSource::Own, if h { self.viewport.0 } else if self.viewport.1 > 0.0 { self.viewport.1 } else { self.max_height.unwrap_or(2000.0) }),
        };
        let scroll = match &source {
            ListViewSource::Own => own,
            ListViewSource::Ancestor { id: a, rel } => self.local.scroll.get(a).copied().map(axis).unwrap_or(0.0) - rel,
            ListViewSource::Host { rel } => self.local.surface_scroll.map(|p| axis(p) - rel).unwrap_or(own),
        };
        // The pinned header over the item: its section's header extent.
        let inset = if spec.sticky {
            let before = spec.headers.partition_point(|&hp| hp < pos);
            before.checked_sub(1).map(|i| extent(spec.headers[i])).unwrap_or(0.0)
        } else {
            0.0
        };
        // #EDE-133: in an ancestor's coordinates (the list `rel` below its
        // top, a heading above it): a row already in view moves nothing,
        // and the clamp at 0 is the ancestor's top, not the list's.
        let rel = match &source {
            ListViewSource::Ancestor { rel, .. } => *rel,
            _ => 0.0,
        };
        let target = crate::list::scroll_offset_at((offsets[pos] + rel) as f64, extent(pos), (offsets[count] + rel) as f64, viewport as f64, (scroll + rel).max(0.0) as f64, align, inset) as f32 - rel;
        let with_axis = |p: (f32, f32), v: f32| if h { (v, p.1) } else { (p.0, v) };
        let mut out = vec![];
        match source {
            ListViewSource::Own => {
                let (x, y) = with_axis(self.local.scroll.get(id).copied().unwrap_or_default(), target);
                self.local.scroll.insert(id.to_string(), (x, y));
            }
            ListViewSource::Ancestor { id: a, rel } => {
                let (x, y) = with_axis(self.local.scroll.get(&a).copied().unwrap_or_default(), target + rel);
                self.local.scroll.insert(a.clone(), (x, y));
            }
            ListViewSource::Host { rel } => match self.local.surface_scroll {
                Some(p) => {
                    let (x, y) = with_axis(p, target + rel);
                    self.local.surface_scroll = Some((x, y));
                    out.push(OutEvent::ScrollSurface { x, y });
                }
                None => {
                    let (x, y) = with_axis(self.local.scroll.get(id).copied().unwrap_or_default(), target);
                    self.local.scroll.insert(id.to_string(), (x, y));
                }
            },
        }
        if spec.windowed {
            self.rewindow_list(id);
        }
        out.push(OutEvent::Relayout);
        out
    }

    /// #EDE-65 lane O: the List or Table `id`'s row keys (row positions, the
    /// static children first) and each row's top in the list's content (the
    /// rows laid out at their height, the rest at the estimate), the content
    /// extent last: what a host keeping a reader's row in place reads.
    pub fn list_rows(&mut self, id: &str) -> Option<(std::sync::Arc<Vec<String>>, std::sync::Arc<Vec<f32>>)> {
        let spec = self.lists.iter().find(|l| l.id == id)?;
        let (keys, gap) = (spec.keys.clone(), spec.gap);
        let window = self.local.lists.get_mut(id)?;
        window.gap = gap;
        let offsets = window.offsets_cached(&keys);
        Some((keys, offsets))
    }

    /// Scroll every scroll container above `id` so the node is in view (a
    /// windowed row that is not rendered scrolls by its key's offset).
    pub fn scroll_into_view(&mut self, id: &str) -> Vec<OutEvent> {
        self.ensure_reduced();
        let mut out = vec![];
        if let Some(&slot) = self.slot_of.get(id) {
            let target = self.last_frames.get(slot as usize).copied().unwrap_or_default();
            let mut cur = self.nodes[slot as usize].parent;
            while let Some(p) = cur {
                if let Some(s) = self.scrolls.iter().find(|s| s.index == p).copied() {
                    let frame = self.last_frames[p as usize];
                    let pid = self.scroll_key(p);
                    let (mut ox, mut oy) = (s.offset_x, s.offset_y);
                    let top = target.y - frame.y;
                    let left = target.x - frame.x;
                    if s.scroll_y {
                        if top < oy {
                            oy = top;
                        } else if top + target.h > oy + frame.h {
                            oy = top + target.h - frame.h;
                        }
                    }
                    if s.scroll_x {
                        if left < ox {
                            ox = left;
                        } else if left + target.w > ox + frame.w {
                            ox = left + target.w - frame.w;
                        }
                    }
                    if self.scroll_to(&pid, ox, oy) {
                        out.push(OutEvent::Relayout);
                    }
                }
                cur = self.nodes[p as usize].parent;
            }
            return out;
        }
        // A windowed row outside the window: scroll its list to it.
        for l in self.lists.clone() {
            if let Some(pos) = l.keys.iter().position(|k| k == id || id.ends_with(&format!(".{k}"))) {
                let y = l.offsets.get(pos).copied().unwrap_or(0.0);
                if self.scroll_to(&l.id, 0.0, y) {
                    out.push(OutEvent::Relayout);
                }
            }
        }
        out
    }
}

/// What a Resizable event reads: sizes, limits, orientation, rtl, slot.
type ResizableState = (Vec<f64>, Vec<crate::resizable::PanelLimits>, crate::resizable::Orientation, bool, u32);

/// #EXP-1760: the root (the Popover) of the IconPicker / ColorPicker whose
/// pick `id` is (`<root>.scroll.grid.cell.<i>`, `<root>.grid.swatch.<i>`,
/// `<root>.none`), `None` for any other node.
fn picker_root(id: &str, component: &str, part: &str) -> Option<String> {
    let marker = match (component, part) {
        ("IconPicker", "cell") => ".scroll.grid.cell.",
        ("IconPicker", "none") => ".none",
        ("ColorPicker", "swatch") => ".grid.swatch.",
        _ => return None,
    };
    id.rfind(marker).map(|at| id[..at].to_string())
}

// ----------------------------------------------------------------------
// #EXP-2204 (docs/ci-components-contract.md §2, §4-§6): LogLines,
// JobGraph and the CodeBlock anchors. Every bound prop writes through; an
// unbound one is kept locally under `<id>.<prop>` (layout_tree
// `local_overrides` hands it back to the build).
// ----------------------------------------------------------------------

impl Surface {
    /// The CI events the painters send; `None` = not one of them.
    ///
    /// - LogLines `toggle {section}` (a section row): flips it in `open`,
    ///   fires `toggle {section, open}`; `reveal {line}` (stepping to a
    ///   match, a link): opens the section holding `line`, fires nothing;
    ///   `search {query}`, `follow {follow}`, `timestamps {timestamps}`:
    ///   write and fire the same; `select {line, shift}` (a gutter number):
    ///   `extend_line_anchor` over the current `selection`, fires `select
    ///   {anchor, start, end}`.
    /// - JobGraph `select {id}` / `press {id}` (a node or list row): writes
    ///   `value`, fires `select {id}`.
    /// - CodeBlock `press {shift}` on an anchored `lineNumber`: as LogLines
    ///   `select`, the line from the part.
    fn ci_event(&mut self, n: &LNode, owner_id: &str, component: &str, part: Option<&str>, event: &str, payload: Option<&Value>) -> Option<Vec<OutEvent>> {
        let p = |k: &str| payload.and_then(|p| p.get(k));
        let shift = p("shift").and_then(Value::as_bool).unwrap_or(false);
        let mut out = vec![];
        match (component, part, event) {
            ("LogLines", None, "toggle") => {
                let section = p("section").and_then(Value::as_u64)? as usize;
                let model = self.ci_model(owner_id);
                if section >= model.sections.len() {
                    return Some(vec![]);
                }
                let mut open = self.ci_open(owner_id, &model);
                let now = p("open").and_then(Value::as_bool).unwrap_or(!open.contains(&section));
                open.retain(|s| *s != section);
                if now {
                    open.push(section);
                    open.sort_unstable();
                }
                out.extend(self.ci_write(owner_id, "open", json!(open)));
                out.extend(self.fire(owner_id, "toggle", Some(json!({"section": section, "open": now}))));
            }
            ("LogLines", None, "reveal") => {
                let line = p("line").and_then(Value::as_u64)? as usize;
                let model = self.ci_model(owner_id);
                let open = self.ci_open(owner_id, &model);
                let revealed = crate::ci_log::log_reveal(&model, Some(&json!(open)), line);
                if revealed.len() != open.len() {
                    out.extend(self.ci_write(owner_id, "open", json!(revealed)));
                }
            }
            ("LogLines", None, "search") => {
                let query = p("query").and_then(Value::as_str).unwrap_or("").to_string();
                out.extend(self.ci_write(owner_id, "query", Value::String(query.clone())));
                out.extend(self.fire(owner_id, "search", Some(json!({"query": query}))));
            }
            ("LogLines", None, "follow" | "timestamps") => {
                let current = self.current_prop(owner_id, event).and_then(|v| v.as_bool()).unwrap_or(event == "follow");
                let on = p(event).and_then(Value::as_bool).unwrap_or(!current);
                out.extend(self.ci_write(owner_id, event, Value::Bool(on)));
                let mut payload = Map::new();
                payload.insert(event.to_string(), Value::Bool(on));
                out.extend(self.fire(owner_id, event, Some(Value::Object(payload))));
            }
            ("LogLines", None, "select") => {
                let line = p("line").and_then(Value::as_u64).filter(|l| *l >= 1)?;
                out.extend(self.ci_select(owner_id, line, shift));
            }
            ("CodeBlock", Some("lineNumber"), "press") if n.pressable => {
                let line = n.props.get("line").and_then(Value::as_u64).filter(|l| *l >= 1)?;
                out.extend(self.ci_select(owner_id, line, shift));
            }
            ("JobGraph", None, "select" | "press") => {
                let id = p("id").and_then(Value::as_str)?.to_string();
                out.extend(self.ci_write(owner_id, "value", Value::String(id.clone())));
                out.extend(self.fire(owner_id, "select", Some(json!({"id": id}))));
            }
            // #EDE-358 (docs/diff-graph-contract.md §1.2): a press on a ready
            // Diff's header (`toggle {open?}` or `press`) flips `open` (a bound
            // one is written), fires `change {open}`; not ready = nothing.
            ("Diff", None, "toggle" | "press") => {
                let node = self.node_by_id(owner_id);
                if crate::layout_tree::diff_phase_of(node.and_then(|o| o.props.get("phase"))) != "ready" {
                    return Some(vec![]);
                }
                let current = self.ci_current(owner_id, "open").and_then(|v| v.as_bool()).unwrap_or(true);
                let now = p("open").and_then(Value::as_bool).unwrap_or(!current);
                out.extend(self.ci_write(owner_id, "open", Value::Bool(now)));
                out.extend(self.fire(owner_id, "change", Some(json!({"open": now}))));
            }
            // #EDE-358 §2: a node press (or Enter / Space) writes `value`,
            // fires `select {id}`; an id that is not a node = nothing.
            ("Graph", None, "select" | "press") => {
                let id = p("id").and_then(Value::as_str)?.to_string();
                let node = self.node_by_id(owner_id);
                let layout = crate::graph::graph_layout(node.and_then(|o| o.props.get("nodes")), None, None, false, &crate::graph::GRAPH);
                if !layout.nodes.iter().any(|g| g.id == id) {
                    return Some(vec![]);
                }
                out.extend(self.ci_write(owner_id, "value", Value::String(id.clone())));
                out.extend(self.fire(owner_id, "select", Some(json!({"id": id}))));
            }
            _ => return None,
        }
        out.push(OutEvent::Relayout);
        Some(out)
    }

    /// The log model of a LogLines from its built props.
    fn ci_model(&self, id: &str) -> crate::ci_log::LogModel {
        let node = self.node_by_id(id);
        crate::ci_log::log_model(node.and_then(|o| o.props.get("lines")), node.and_then(|o| o.props.get("sections")))
    }

    /// The CURRENT open sections (bound, local or built; else the default).
    fn ci_open(&self, id: &str, model: &crate::ci_log::LogModel) -> Vec<usize> {
        match self.ci_current(id, "open") {
            Some(v @ Value::Array(_)) => crate::ci_log::open_set(Some(&v), model),
            _ => crate::ci_log::log_open_default(model),
        }
    }

    /// A prop's current value: the data model when bound, else the local
    /// `<id>.<prop>`, else the built props.
    fn ci_current(&self, id: &str, prop: &str) -> Option<Value> {
        if self.binding_path(id, prop).is_some() {
            return self.current_prop(id, prop).filter(|v| !v.is_null());
        }
        self.local.field_values.get(&format!("{id}.{prop}")).cloned().or_else(|| self.node_by_id(id).and_then(|o| o.props.get(prop)).cloned())
    }

    /// Write `prop` through its binding, else keep it locally.
    fn ci_write(&mut self, id: &str, prop: &str, value: Value) -> Vec<OutEvent> {
        let key = format!("{id}.{prop}");
        let out = self.write_through(id, prop, value.clone());
        if out.is_empty() {
            self.local.field_values.insert(key, value);
        } else {
            self.local.field_values.remove(&key);
        }
        self.needs_build = true;
        out
    }

    /// A press on line `line` (Shift extends): the new `selection`, `select`.
    fn ci_select(&mut self, id: &str, line: u64, shift: bool) -> Vec<OutEvent> {
        let current = self.ci_current(id, "selection");
        let anchor = crate::ci_log::extend_line_anchor(current.as_ref(), line, shift);
        let range = crate::ci_log::parse_line_anchor(&anchor).unwrap_or(crate::ci_log::LineRange { start: line, end: line });
        let mut out = self.ci_write(id, "selection", Value::String(anchor.clone()));
        out.extend(self.fire(id, "select", Some(json!({"anchor": anchor, "start": range.start, "end": range.end}))));
        out
    }
}

/// #EXP-2460: the expanded root of a `Row` macro (its part recipe names the
/// macro, no owner).
fn is_row_root(n: &LNode) -> bool {
    n.owner.is_none() && n.part_query.as_ref().is_some_and(|q| q.component == "Row" && q.part == "root")
}

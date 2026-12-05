//! #PERF-15: an `updateComponents` that only re-sends components IN PLACE
//! (same component, catalog, children, slots and `visible`: their own props,
//! style, actions changed) re-reduces just those components' subtrees and
//! splices them into the reduced tree, then rebuilds only those subtrees of
//! the layout tree ([`Surface::rebuild_subtree`]); reconcile + the engine's
//! dirty marks then restyle, remeasure and relayout only what changed.
//!
//! The splice is taken only where it is EXACTLY what the full reduce and
//! build would produce, else the update falls back to them:
//! - the surface has no issues (no id is missing, cyclic, placed twice or
//!   over a limit, so a subtree reduces the same on its own) and the new
//!   subtree reduces without one;
//! - every ancestor in the reduced tree is a plain `Box` (macro parts
//!   included, unless their macro hands props down with `$pass`) built from
//!   a non-basic component: nothing above reads the subtree (a Form's
//!   fields, a Tabs' panels, a List's rows, a basic component's children)
//!   or builds it in a special way (hidden panels, row wrappers);
//! - the subtree holds no data template and expands to as many nodes as
//!   before (the component budget is unchanged);
//! - Row tree guides: the sibling group is refilled (a guide is its
//!   siblings').
//!
//! `EUI_CHECK_INCREMENTAL=1` (debug builds): every splice is compared with
//! the full reduce, every subtree rebuild with the full build; a mismatch
//! panics (the test suites run with it).

use std::collections::{HashMap, HashSet};

use super::Surface;
use crate::layout_tree::LNode;
use crate::reducer::{reduce_subtree, ReduceOptions};
use crate::types::{FlatComponent, UiNode};

/// #EXP-2457: what a data write rebuilds: whole subtrees, and (List id,
/// row id) pairs: one row of a List, the List keeping its other rows
/// (`None`: the List's own shape moved, no row of its own).
#[derive(Debug, Default)]
struct DataUnits {
    whole: Vec<String>,
    rows: Vec<(String, Option<String>)>,
}

/// One step from a node to a child: a `children` index or a slot name.
#[derive(Debug, Clone)]
enum Step {
    Child(usize),
    Slot(String),
}

fn path_to(node: &UiNode, id: &str, path: &mut Vec<Step>) -> bool {
    if node.id == id {
        return true;
    }
    for (name, slot) in node.slots.iter().flatten() {
        path.push(Step::Slot(name.clone()));
        if path_to(slot, id, path) {
            return true;
        }
        path.pop();
    }
    for (i, child) in node.children.iter().enumerate() {
        path.push(Step::Child(i));
        if path_to(child, id, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn step<'a>(node: &'a UiNode, s: &Step) -> Option<&'a UiNode> {
    match s {
        Step::Child(i) => node.children.get(*i),
        Step::Slot(name) => node.slots.as_ref()?.get(name),
    }
}

fn step_mut<'a>(node: &'a mut UiNode, s: &Step) -> Option<&'a mut UiNode> {
    match s {
        Step::Child(i) => node.children.get_mut(*i),
        Step::Slot(name) => node.slots.as_mut()?.get_mut(name),
    }
}

fn count(node: &UiNode) -> usize {
    let mut n = 0;
    node.walk(&mut |_| n += 1);
    n
}

/// The parts of a component the reduced tree's SHAPE depends on.
fn same_shape(old: &FlatComponent, new: &FlatComponent) -> bool {
    old.component == new.component && old.catalog_id == new.catalog_id && old.children == new.children && old.slots == new.slots && old.visible == new.visible
}

pub(super) fn checking() -> bool {
    cfg!(debug_assertions) && std::env::var_os("EUI_CHECK_INCREMENTAL").is_some()
}

impl Surface {
    /// The path to `id` in the reduced tree when its subtree may be reduced
    /// and built on its own: every ancestor a plain Box (its own or a macro
    /// part) of a non-basic component, no macro handing props down
    /// (`reduce`; #EXP-2457: a BUILD alone, for a data write, takes the
    /// handed props from the reduced tree, where they already are).
    fn unit_path<'r>(&self, root: &'r UiNode, id: &str, reduce: bool) -> Option<(Vec<Step>, &'r UiNode)> {
        let mut path = Vec::new();
        if !path_to(root, id, &mut path) {
            return None;
        }
        let mut node = root;
        for s in &path {
            if node.component != "Box" {
                return None;
            }
            if let Some(r) = &node.recipe {
                if self.view.macros.get(&r.macro_).is_none_or(|m| reduce && !m.pass.is_empty()) {
                    return None;
                }
            }
            if let Some(&k) = self.component_index.get(&node.id) {
                let catalog = self.components[k].catalog_id.as_deref().unwrap_or(&self.catalog_id);
                if crate::functions::is_basic_catalog(catalog) {
                    return None;
                }
            }
            node = step(node, s)?;
        }
        Some((path, node))
    }

    /// A data write at `path` landed: rebuild the subtrees whose build read
    /// it (the binding dependents), else everything. #EXP-2457: a reader
    /// inside a List's row rebuilds that row alone (the List keeps the rest).
    pub(super) fn data_written(&mut self, path: &str) {
        self.data_written_all(&[path.to_string()]);
    }

    /// [`Self::data_written`] for every one of `paths` (one write's changed
    /// pointers), in ONE pass over the readers (#PERF-31: a pass per pointer
    /// was pointers × readers: a moved row of a 100-row List rewrote ~230
    /// pointers against ~300 readers, 1.5 ms per write).
    pub(super) fn data_written_all(&mut self, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        self.data_version += paths.len() as u64;
        if self.needs_build || self.reduce_pending || !self.deps_ready || !self.build_issues.is_empty() {
            self.needs_build = true;
            return;
        }
        match self.data_units(paths) {
            Some(units) => {
                for id in units.whole {
                    self.subtree_pending.insert(id.clone());
                    self.written_whole.insert(id);
                    self.in_place_pending = true;
                }
                for (list, row) in units.rows {
                    self.row_writes.entry(list).or_default().extend(row);
                    self.in_place_pending = true;
                }
            }
            None => self.needs_build = true,
        }
    }

    /// The nearest rebuildable subtree (`unit_path`) of every node that read
    /// `path` or a pointer under or above it; `None` = rebuild everything (a
    /// read outside any node, the whole model, no unit up to the root).
    /// #EXP-2457: when that subtree is a List and the reader sits in one of
    /// its rows, the row ([`DataUnits::rows`]).
    fn data_units(&self, paths: &[String]) -> Option<DataUnits> {
        let paths: std::collections::BTreeSet<&str> = paths.iter().map(|path| path.trim_end_matches('/')).collect();
        if paths.contains("") {
            return None;
        }
        let root = self.root.as_ref()?;
        // `at` or a pointer above it was written.
        let at_or_above = |at: &str| {
            let mut at = at;
            loop {
                if paths.contains(at) {
                    return true;
                }
                match at.rfind('/') {
                    Some(i) if i > 0 => at = &at[..i],
                    _ => return false,
                }
            }
        };
        // The written pointers under `at` (not `at` itself).
        let below = |at: &str| {
            let (from, to) = (format!("{at}/"), format!("{at}0"));
            paths.range::<str, _>((std::ops::Bound::Included(from.as_str()), std::ops::Bound::Excluded(to.as_str()))).copied().collect::<Vec<&str>>()
        };
        // A read overlaps a written pointer: the same, above or below it
        // (a List's shape read: its base or above, or a field it reads of
        // an item under it).
        let overlaps = |read: &str| {
            if let Some(base) = read.strip_prefix('\u{1}').and_then(|rest| rest.split_once('\u{1}')).map(|(_, base)| base) {
                return at_or_above(base) || below(base).into_iter().any(|path| crate::layout_tree::shape_overlaps(read, path) == Some(true));
            }
            let read = read.trim_end_matches('/');
            read.is_empty() || at_or_above(read) || !below(read).is_empty()
        };
        let mut units = DataUnits::default();
        for (owner, reads) in &self.data_deps {
            let mut hits = reads.iter().filter(|r| overlaps(r)).peekable();
            if hits.peek().is_none() {
                continue;
            }
            // A List that read only its items' shape (their count, keys):
            // it rebuilds, keeping every row no reader of its own wrote.
            let shape_only = hits.all(|r| r.starts_with('\u{1}'));
            if owner.is_empty() {
                return None;
            }
            // A reader no longer in the tree reads nothing.
            let Some(&slot) = self.slot_of.get(owner) else { continue };
            if !self.live[slot as usize] || self.nodes[slot as usize].id != *owner {
                continue;
            }
            let (mut s, mut below) = (slot, None::<u32>);
            loop {
                let n = &self.nodes[s as usize];
                if n.source.is_none() && self.unit_path(root, &n.id, false).is_some() {
                    let list = n.component == "List" && n.part.is_none();
                    match below.map(|b| &self.nodes[b as usize]) {
                        Some(row) if list && row.part.is_none() => units.rows.push((n.id.clone(), Some(row.id.clone()))),
                        None if list && shape_only => units.rows.push((n.id.clone(), None)),
                        _ => units.whole.push(n.id.clone()),
                    }
                    break;
                }
                below = Some(s);
                s = n.parent?;
            }
        }
        units.whole.sort_unstable();
        units.whole.dedup();
        Some(units)
    }

    /// #EXP-2457: the Lists rebuilt for row writes alone (no other pending
    /// rebuild covers them), each keeping every row but the written ones.
    fn take_row_writes(&mut self) -> HashMap<String, HashSet<String>> {
        let writes = std::mem::take(&mut self.row_writes);
        let whole = std::mem::take(&mut self.written_whole);
        let mut keep = HashMap::new();
        for (list, rows) in writes {
            let alone = !whole.contains(&list) && (!self.subtree_pending.contains(&list) || self.rewindow.contains(&list));
            if alone && !self.pending_above(&list) {
                keep.insert(list.clone(), rows);
            }
            self.subtree_pending.insert(list);
        }
        keep
    }

    /// Is an ancestor of `id` pending a rebuild (it builds `id` too)?
    fn pending_above(&self, id: &str) -> bool {
        let Some(&slot) = self.slot_of.get(id) else { return true };
        let mut p = self.nodes[slot as usize].parent;
        while let Some(s) = p {
            if self.subtree_pending.contains(&self.nodes[s as usize].id) {
                return true;
            }
            p = self.nodes[s as usize].parent;
        }
        false
    }

    pub(super) fn reduce_options(&self) -> ReduceOptions {
        ReduceOptions { streaming: self.streaming, ..ReduceOptions::new(&self.catalog_id).with_view(self.view.clone()) }
    }

    /// Re-reduce the updated components in place (`replaced` = each id's
    /// previous version, `None` = new). `true` = done: the reduced tree is
    /// current and the ids' subtrees are queued for a subtree rebuild;
    /// `false` = nothing changed, reduce and build fully.
    pub(super) fn reduce_in_place(&mut self, replaced: &HashMap<String, Option<FlatComponent>>, order: &[String]) -> bool {
        if self.reduce_pending || self.needs_build || self.nested.is_some() || !self.issues.is_empty() || crate::functions::is_basic_catalog(&self.catalog_id) {
            return false;
        }
        let Some(mut root) = self.root.take() else { return false };
        let options = self.reduce_options();
        let ok = order.iter().all(|id| self.splice(&mut root, id, replaced.get(id).and_then(Option::as_ref), &options));
        if !ok {
            // The full reduce redoes every splice from `components`.
            self.root = Some(root);
            return false;
        }
        if checking() {
            let full = crate::reducer::reduce_surface(&self.components, &options);
            assert!(full.issues.is_empty(), "#PERF-15 in-place reduce: the full reduce has issues {:?}", full.issues);
            assert!(full.templates.as_ref().is_none_or(|t| t.iter().all(|(id, n)| self.template_cache.get(id).and_then(Option::as_ref) == Some(n))), "#PERF-15 in-place reduce: templates differ");
            assert_eq!(full.root, root, "#PERF-15 in-place reduce differs from the full reduce after updating {order:?}");
        }
        self.root = Some(root);
        self.subtree_pending.extend(order.iter().cloned());
        self.written_whole.extend(order.iter().cloned());
        self.in_place_pending = true;
        true
    }

    fn splice(&self, root: &mut UiNode, id: &str, old: Option<&FlatComponent>, options: &ReduceOptions) -> bool {
        let Some(old) = old else { return false };
        let Some(&i) = self.component_index.get(id) else { return false };
        let new = &self.components[i];
        if !same_shape(old, new) {
            return false;
        }
        let Some((path, node)) = self.unit_path(root, id, true) else { return false };
        let old_count = count(node);
        let (components, index) = (&self.components, &self.component_index);
        let lookup = |id: &str| index.get(id).map(|&k| &components[k]);
        let Some(fresh) = reduce_subtree(id, path.len() + 1, &lookup, options) else { return false };
        if count(&fresh) != old_count || fresh.id != id {
            return false;
        }
        // Splice, then refill the guides of the node's sibling group.
        let Some((last, above)) = path.split_last() else {
            *root = fresh;
            crate::tree_guides::refill_siblings(std::slice::from_mut(root));
            return true;
        };
        let mut parent = &mut *root;
        for s in above {
            let Some(next) = step_mut(parent, s) else { return false };
            parent = next;
        }
        match last {
            Step::Child(k) => {
                parent.children[*k] = fresh;
                crate::tree_guides::refill_siblings(&mut parent.children);
            }
            Step::Slot(name) => {
                let Some(slot) = parent.slots.as_mut().and_then(|s| s.get_mut(name)) else { return false };
                *slot = fresh;
                crate::tree_guides::refill_siblings(std::slice::from_mut(slot));
            }
        }
        true
    }

    /// The pending build: the whole tree, else the queued subtrees (a
    /// subtree that cannot rebuild on its own rebuilds everything).
    /// #PERF-16: when every pending subtree is a windowed List whose window
    /// only moved (no data or component update is pending), the rows still
    /// in its window are kept as they are.
    pub(super) fn build_pending(&mut self) {
        if self.needs_build {
            self.subtree_pending.clear();
            self.rewindow.clear();
            self.in_place_pending = false;
            self.rebuild();
            return;
        }
        self.reuse_rows = !self.in_place_pending && !self.subtree_pending.is_empty() && self.subtree_pending.iter().all(|id| self.rewindow.contains(id));
        self.row_keep = self.take_row_writes();
        self.rewindow.clear();
        for id in std::mem::take(&mut self.subtree_pending) {
            if !self.rebuild_subtree(&id) {
                self.in_place_pending = false;
                // A full build keeps no written List's rows.
                self.row_keep.clear();
                self.rebuild();
                self.reuse_rows = false;
                self.kept_rows.clear();
                return;
            }
        }
        self.reuse_rows = false;
        self.row_keep.clear();
        self.kept_rows.clear();
        if std::mem::take(&mut self.in_place_pending) && checking() {
            self.check_against_full_build();
        }
    }

    /// `EUI_CHECK_INCREMENTAL`: the live slots against a full build.
    fn check_against_full_build(&mut self) {
        if !self.ghosts.is_empty() {
            return;
        }
        let Some(root) = self.root.take() else { return };
        let breakpoint = self.breakpoint.clone();
        let built = self.with_build_context(breakpoint, |ctx| crate::layout_tree::build(&root, ctx));
        self.root = Some(root);
        let norm = |n: &LNode, ids: &dyn Fn(u32) -> String| {
            let mut m = n.clone();
            m.index = 0;
            m.parent = None;
            m.children.clear();
            (m, n.parent.map(ids), n.children.iter().map(|c| ids(*c)).collect::<Vec<_>>())
        };
        let live = self.live.iter().filter(|l| **l).count();
        assert_eq!(live, built.nodes.len(), "#PERF-15 subtree rebuild: {live} live nodes, the full build has {}", built.nodes.len());
        for n in &built.nodes {
            let Some(&slot) = self.slot_of.get(&n.id) else { panic!("#PERF-15 subtree rebuild: {} missing", n.id) };
            let full = norm(n, &|t| built.nodes[t as usize].id.clone());
            let mine = norm(&self.nodes[slot as usize], &|s| self.nodes[s as usize].id.clone());
            assert_eq!(mine, full, "#PERF-15 subtree rebuild differs from the full build at {}", n.id);
        }
    }
}

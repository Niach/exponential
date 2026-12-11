//! Rebuild = build the layout tree (the bind pass) + RECONCILE it onto the
//! stable slots by id: unchanged nodes keep their slot, style, visual and
//! measurement; the rest is reported as a `NodeDelta`.

use std::collections::{HashMap, HashSet};

use serde_json::Value;


use super::{Carried, NodeState, Surface};
use crate::layout_tree::{self, BuildContext, LNode, LayerPlacement, NodeKind};
use crate::types::UiNode;

/// Compact (renumber in pre-order) once this many slots are dead and they
/// outnumber the live ones.
const COMPACT_MIN_DEAD: usize = 64;

impl Surface {
    /// #PERF-16: the windowed List `id` re-windows (its window moved): its
    /// subtree rebuilds next pass, keeping the rows that stay.
    pub(super) fn rewindow_list(&mut self, id: &str) {
        self.subtree_pending.insert(id.to_string());
        self.rewindow.insert(id.to_string());
    }

    /// #PERF-16: the rows of the windowed Lists this build may keep: every
    /// row (a direct child of the List, not a part) whose subtree the build
    /// would write nothing else for (no nested List, Table, Form, overlay,
    /// toast, anchor or exit ghost), with the place it was built at.
    /// #EXP-2457: also every row of a List rebuilt for row writes alone
    /// (`row_keep`, windowed or not) but the written ones.
    fn collect_kept_rows(&mut self) {
        self.kept_rows.clear();
        if !self.reuse_rows && self.row_keep.is_empty() {
            return;
        }
        let lists: HashSet<u32> = self.lists.iter().map(|l| l.node).collect();
        let special: HashSet<&str> = self.layers.iter().map(|l| l.owner.as_str()).chain(self.toasts.iter().map(|t| t.id.as_str())).chain(self.anchor_ids.iter().map(String::as_str)).collect();
        let mut kept = HashMap::new();
        for spec in &self.lists {
            let written = self.row_keep.get(&spec.id);
            if written.is_none() && !(self.reuse_rows && spec.windowed) {
                continue;
            }
            let Some(list) = self.nodes.get(spec.node as usize).filter(|_| self.live[spec.node as usize]) else { continue };
            for &row in &list.children {
                let n = &self.nodes[row as usize];
                if n.part.is_some() || !self.live[row as usize] || self.ghosts.contains(&row) || written.is_some_and(|w| w.contains(&n.id)) {
                    continue;
                }
                let keeps = self.subtree(row).iter().all(|&d| {
                    let m = &self.nodes[d as usize];
                    !lists.contains(&d) && !self.ghosts.contains(&d) && !special.contains(m.id.as_str()) && !matches!(m.component.as_str(), "Form" | "Table")
                });
                if !keeps {
                    continue;
                }
                let a11y = |k: &str| n.accessibility.as_ref().and_then(|a| a.get(k)).and_then(Value::as_u64);
                kept.insert(n.id.clone(), crate::layout_tree::KeptRow { slot: row, list: list.id.clone(), pos_in_set: a11y("posInSet"), set_size: a11y("setSize") });
            }
        }
        self.kept_rows = kept;
    }

    /// #PERF-16: the ids of the kept rows' subtrees in `nodes` (a build).
    fn kept_ids(&self, nodes: &[LNode]) -> HashSet<String> {
        nodes.iter().filter_map(|n| n.kept).flat_map(|s| self.subtree(s)).map(|d| self.nodes[d as usize].id.clone()).collect()
    }

    /// Rebuild the layout tree and reconcile it onto the slots.
    pub(super) fn rebuild(&mut self) {
        crate::roomy(|| self.rebuild_now())
    }

    fn rebuild_now(&mut self) {
        self.needs_build = false;
        // #EXP-2457: a full build covers every pending row write.
        self.row_writes.clear();
        self.written_whole.clear();
        self.rebuilt = true;
        // The tree is borrowed for the build, never cloned (a 2,000-row
        // list's rebuild costs its window, not its rows).
        let Some(root) = self.root.take() else {
            self.clear_slots();
            self.main_root = None;
            self.layers.clear();
            self.lists.clear();
            self.toasts.clear();
            return;
        };
        let breakpoint = self.active_breakpoint();
        self.collect_kept_rows();
        let mut built = self.with_build_context(breakpoint.clone(), |ctx| layout_tree::build(&root, ctx));
        self.root = Some(root);
        // A full build replaces the previous build's refusals.
        self.build_issues.clear();
        self.note_build_issues(&built.issues);
        let kept = built.nodes.iter().filter(|n| n.kept.is_some()).count();
        self.built_nodes += (built.nodes.len() - kept) as u32;
        // #PERF-16: a kept row read its responsive props when it was built.
        self.responsive = built.responsive || (kept > 0 && self.responsive);
        // #PERF-16: a kept row's reads stay those it was built with.
        let mut deps = std::mem::take(&mut built.deps);
        for id in self.kept_ids(&built.nodes) {
            if let Some(reads) = self.data_deps.remove(&id) {
                deps.entry(id).or_default().extend(reads);
            }
        }
        self.data_deps = deps;
        self.deps_ready = true;
        self.breakpoint = breakpoint;
        self.reconcile(built);
        let dead = self.live.iter().filter(|l| !**l).count();
        if dead >= COMPACT_MIN_DEAD && dead > self.live.len() - dead {
            self.compact();
        }
    }

    /// The build's refusals join the surface issues (once each).
    fn note_build_issues(&mut self, issues: &[crate::types::ReduceIssue]) {
        for issue in issues {
            if !self.build_issues.contains(issue) {
                self.build_issues.push(issue.clone());
            }
        }
        self.refresh_issues();
    }

    /// Run `f` with the build context of this surface (templates reduced,
    /// gaps, breakpoint, strings, locale…).
    pub(super) fn with_build_context<R>(&mut self, breakpoint: Option<String>, f: impl FnOnce(&mut BuildContext) -> R) -> R {
        let templates = std::mem::take(&mut self.template_cache);
        let (vw, vh) = self.viewport;
        let window_height = if vh > 0.0 { vh } else { self.max_height.unwrap_or(2000.0) };
        let gaps: HashMap<&str, f32> = ["none", "xxs", "xs", "sm", "md", "lg", "xl", "xl2", "xl3"].iter().map(|g| (*g, self.gap_px(g))).collect();
        let wide = self.breakpoints().get("md").is_some_and(|md| vw >= *md);
        let menu_sheet = self.menu_sheet();
        self.built_menu_sheet = menu_sheet;
        let token = |name: &str, default: f32| self.effective.as_ref().and_then(|t| t.tokens.control.get(name).copied()).map(|v| v as f32).unwrap_or(default);
        // #EXP-2419: a menu row is the theme's `Menu/item` height (the
        // exponential theme pins it apart from the Button ladder), else
        // `$control.buttonSm`.
        let menu_item = self.effective.as_ref().and_then(|t| {
            let query = crate::theme::RecipeQuery::new("Menu", "item", crate::types::Props::new(), Vec::new());
            crate::theme::resolve_recipe(t, &query, crate::theme::Mode::Light).get("height").and_then(Value::as_f64)
        });
        let (hairline, row_extent, menu_row) = (token("hairline", 1.0), token("row", crate::list::DEFAULT_ESTIMATED_ITEM_HEIGHT), menu_item.map(|v| v as f32).unwrap_or_else(|| token("buttonSm", 32.0)));
        // VAPP-162: `$control.tabBar`, a vertical bar Segmented's item height.
        let tab_bar = token("tabBar", 56.0);
        // EXP-1548: `$control.checkbox`, a Table's selection column.
        let checkbox = token("checkbox", 16.0);
        // #EXP-2204: `$control.input`, the LogLines toolbar.
        let control_input = token("input", 36.0);
        let expand = self.expand_controls.unwrap_or(self.theme.is_some());
        let out = {
            let template = |id: &str| -> Option<&UiNode> { templates.get(id).and_then(Option::as_ref) };
            let gap = |name: &str| -> f32 { gaps.get(name).copied().unwrap_or(0.0) };
            let failures = self.failures.clone();
            let on_failure = move |failure: &crate::data::Failure, id: &str| {
                let authored = id.split('.').next().unwrap_or(id);
                let path = format!("/components/{}", authored.replace('~', "~0").replace('/', "~1"));
                if let Ok(mut list) = failures.lock() {
                    list.push(crate::data::Failure { path: Some(path), ..failure.clone() });
                }
            };
            let mut ctx = BuildContext {
                on_failure: &on_failure,
                catalog_id: &self.catalog_id,
                route: self.call_route.as_deref().map(|r| r as &dyn Fn(crate::data::RoutedCall) -> crate::data::RouteAnswer),
                view: &self.view,
                recipes: &self.recipes,
                data: &self.data,
                local: &mut self.local,
                template: &template,
                viewport_height: window_height,
                viewport_width: if vw > 0.0 { vw } else { 2000.0 },
                hairline,
                row_extent,
                menu_row,
                tab_bar,
                checkbox,
                control_input,
                gap_px: &gap,
                expand_controls: expand,
                strings: &self.strings,
                breakpoint,
                locale: &self.settings.locale,
                wide,
                menu_sheet,
                today: self.settings.today.clone(),
                formatter: &*self.formatter,
                now: self.clock.unwrap_or_else(crate::format::now_ms),
                data_version: self.data_version,
                read_only: self.settings.read_only,
                kept_rows: (self.reuse_rows || !self.row_keep.is_empty()).then_some(&self.kept_rows),
            };
            f(&mut ctx)
        };
        self.template_cache = templates;
        out
    }

    /// Rebuild ONE subtree: a scrolled List/Table re-windows, a Tabs /
    /// Accordion / Carousel / Toggle / CodeBlock whose LOCAL state changed
    /// re-renders; only that subtree is built and reconciled (the rest of
    /// the surface untouched). `false` when that is not possible (an overlay
    /// or a toast lives inside, the node is the root or a template item):
    /// the caller rebuilds fully.
    pub(super) fn rebuild_subtree(&mut self, list_id: &str) -> bool {
        crate::roomy(|| self.rebuild_subtree_now(list_id))
    }

    fn rebuild_subtree_now(&mut self, list_id: &str) -> bool {
        let Some(&slot) = self.slot_of.get(list_id) else { return false };
        let Some(parent) = self.nodes[slot as usize].parent else { return false };
        let old = self.subtree(slot);
        let old_ids: HashSet<&str> = old.iter().map(|s| self.nodes[*s as usize].id.as_str()).collect();
        // VAPP-276: an overlay's anchor inside is linked by the full build.
        if self.layers.iter().any(|l| old_ids.contains(l.owner.as_str())) || self.toasts.iter().any(|t| old_ids.contains(t.id.as_str())) || self.anchor_ids.iter().any(|a| old_ids.contains(a.as_str())) {
            return false;
        }
        let Some(root) = self.root.take() else { return false };
        let Some(node) = find_ui(&root, list_id) else {
            self.root = Some(root);
            return false;
        };
        let parent_node = self.nodes[parent as usize].clone();
        let scope = self.nodes[slot as usize].scope.clone();
        let breakpoint = self.breakpoint.clone();
        let seed = std::mem::take(&mut self.seed);
        self.collect_kept_rows();
        let mut built = self.with_build_context(breakpoint, |ctx| layout_tree::build_subtree(node, &parent_node, &scope, seed, ctx));
        self.root = Some(root);
        self.note_build_issues(&built.issues);
        self.seed = layout_tree::BuildSeed { row_scopes: std::mem::take(&mut built.row_scopes), forms: std::mem::take(&mut built.forms) };
        if !built.layers.is_empty() || !built.toasts.is_empty() {
            return false;
        }
        self.rebuilt = true;
        // #PERF-15: a subtree that now reads the breakpoint makes the
        // surface responsive (a stale `true` only costs a rebuild).
        self.responsive |= built.responsive;
        // #PERF-15: the subtree's reads replace its old nodes' (the parent
        // keeps its own and adds the subtree root's `visible`); #PERF-16: a
        // kept row keeps the reads it was built with.
        let kept_ids = self.kept_ids(&built.nodes);
        for s in &old {
            let id = &self.nodes[*s as usize].id;
            if !kept_ids.contains(id) {
                self.data_deps.remove(id);
            }
        }
        for (owner, reads) in std::mem::take(&mut built.deps) {
            let entry = self.data_deps.entry(owner).or_default();
            entry.extend(reads);
            entry.sort_unstable();
            entry.dedup();
        }
        let kept = built.nodes.iter().filter(|n| n.kept.is_some()).count();
        self.built_nodes += (built.nodes.len() - kept) as u32 - 1;
        let old_lists: HashSet<u32> = old.iter().copied().collect();
        let windowed: HashSet<u32> = built.lists.iter().filter(|l| l.windowed).map(|l| l.node).collect();
        let (map, structure_changed) = self.reconcile_core(built.nodes, Some(parent), old, &windowed);
        self.lists.retain(|l| !old_lists.contains(&l.node));
        self.lists.extend(built.lists.into_iter().map(|mut l| {
            l.node = map[l.node as usize];
            l
        }));
        if structure_changed {
            self.structure_version += 1;
        }
        true
    }

    /// A slot and every descendant.
    fn subtree(&self, slot: u32) -> Vec<u32> {
        let mut out = vec![slot];
        let mut i = 0;
        while i < out.len() {
            out.extend(self.nodes[out[i] as usize].children.iter().copied());
            i += 1;
        }
        out
    }

    /// Forget every slot (a new surface, a compaction).
    fn clear_slots(&mut self) {
        // #PERF-16: no slot survives to be kept.
        self.reuse_rows = false;
        self.kept_rows.clear();
        self.archive_all();
        self.exits.clear();
        self.ghosts.clear();
        self.ghost_roots.clear();
        if !self.nodes.is_empty() {
            self.renumbered = true;
            self.structure_version += 1;
        }
        self.nodes.clear();
        self.live.clear();
        self.slot_of.clear();
        self.free.clear();
        self.node_state.clear();
        self.engine.clear();
        self.memo.clear();
        self.memo_versions.clear();
        self.style_dirty.clear();
        self.visuals_dirty.clear();
        self.delta_added.clear();
        self.delta_removed.clear();
        self.delta_changed.clear();
    }

    /// Renumber in pre-order: every index moves (`NodeDelta::renumbered`).
    fn compact(&mut self) {
        self.clear_slots();
        self.restyle_all = true;
        if self.root.is_some() {
            self.rebuild();
        }
    }

    /// Every memo entry into the id-keyed archive.
    fn archive_all(&mut self) {
        for i in 0..self.nodes.len() {
            if self.live.get(i).copied().unwrap_or(false) {
                self.archive_slot(i as u32);
            }
        }
    }

    fn archive_slot(&mut self, slot: u32) {
        let Some(intr) = self.memo.intrinsics.get(&slot).copied() else { return };
        let heights = self.memo.heights_of(slot).to_vec();
        let n = &self.nodes[slot as usize];
        self.archive.insert(n.id.clone(), Carried { intrinsics: intr, heights, props: n.props.clone(), lines: n.lines });
    }

    fn alloc(&mut self, reusable: &mut Vec<u32>) -> u32 {
        if let Some(slot) = reusable.pop() {
            return slot;
        }
        let slot = self.nodes.len() as u32;
        self.nodes.push(LNode {
            index: slot,
            id: String::new(),
            component: "Box".into(),
            part: None,
            owner: None,
            owner_component: None,
            catalog_id: None,
            extension_kind: None,
            depth: 0,
            parent: None,
            children: Vec::new(),
            layer: 0,
            kind: NodeKind::Container,
            props: Default::default(),
            base_style: Default::default(),
            default_keys: Vec::new(),
            own_query: None,
            part_query: None,
            macro_query: None,
            authored_keys: Vec::new(),
            hidden: true,
            lines: None,
            pressable: false,
            scope: String::new(),
            source: None,
            on: None,
            accessibility: None,
            trigger_for: None,
            form: None,
            form_disabled: false,
            live: None,
            kept: None,
        });
        self.live.push(false);
        self.node_state.push(NodeState::default());
        self.engine.resize(self.nodes.len());
        slot
    }

    fn kill(&mut self, slot: u32) {
        self.archive_slot(slot);
        let id = self.nodes[slot as usize].id.clone();
        if self.slot_of.get(&id) == Some(&slot) {
            self.slot_of.remove(&id);
            // A node that left the tree keeps no hover/focus (a closed hover
            // card's content must not hold it open when it opens again).
            self.states.remove(&id);
        }
        self.live[slot as usize] = false;
        self.ghosts.remove(&slot);
        self.ghost_roots.remove(&slot);
        self.engine.set_children(slot, &[]);
        self.memo.forget(slot);
        self.memo_versions.remove(&slot);
        self.node_state[slot as usize] = NodeState::default();
        self.style_dirty.remove(&slot);
        self.visuals_dirty.remove(&slot);
        self.delta_changed.remove(&slot);
        if !self.delta_added.remove(&slot) {
            self.delta_removed.insert(slot);
        }
        self.free.push(slot);
    }

    fn reconcile(&mut self, mut built: layout_tree::Built) {
        self.seed = layout_tree::BuildSeed { row_scopes: std::mem::take(&mut built.row_scopes), forms: std::mem::take(&mut built.forms) };
        let candidates: Vec<u32> = (0..self.nodes.len() as u32).filter(|s| self.live[*s as usize]).collect();
        let windowed: HashSet<u32> = built.lists.iter().filter(|l| l.windowed).map(|l| l.node).collect();
        let (map, structure_changed) = self.reconcile_core(built.nodes, None, candidates, &windowed);
        self.main_root = map.first().copied();
        self.anchor_ids = std::mem::take(&mut built.anchors).into_iter().collect();
        self.layers = built
            .layers
            .into_iter()
            .map(|mut l| {
                l.root = map[l.root as usize];
                l.scroll_body = l.scroll_body.map(|b| map[b as usize]);
                if let LayerPlacement::Anchored { anchor, .. } = &mut l.placement {
                    *anchor = map[*anchor as usize];
                }
                l
            })
            .collect();
        self.lists = built
            .lists
            .into_iter()
            .map(|mut l| {
                l.node = map[l.node as usize];
                l
            })
            .collect();
        // A toast that just opened speaks (assertive for errors); it never
        // takes focus.
        for t in &built.toasts {
            if !self.toasts.iter().any(|old| old.id == t.id) {
                if let Some(n) = self.node_by_id(&t.id) {
                    // Round 2: non-string values show as display strings.
                    let title = crate::format::display_opt(n.props.get("title"));
                    let text = match n.props.get("description").filter(|d| !d.is_null()) {
                        Some(d) => format!("{title}. {}", crate::format::display_string(d)),
                        None => title,
                    };
                    let live = if t.kind == "error" { "assertive" } else { "polite" };
                    self.pending.push(super::OutEvent::Announce { text, live: live.into() });
                }
            }
        }
        self.toasts = built.toasts;
        if structure_changed {
            self.structure_version += 1;
        }
    }

    /// Map built nodes (pre-order, temp indices) onto slots by id, write
    /// them, kill the `candidates` nobody claimed. `pinned` = temp node 0 is
    /// an existing slot (the parent of a rebuilt subtree) that stays as it is.
    fn reconcile_core(&mut self, mut nodes: Vec<LNode>, pinned: Option<u32>, mut candidates: Vec<u32>, windowed: &HashSet<u32>) -> (Vec<u32>, bool) {
        // #PERF-16: a kept row's slot and its whole subtree stay as they are
        // (never a candidate to kill or to ghost).
        if nodes.iter().any(|n| n.kept.is_some()) {
            let mut keep: HashSet<u32> = HashSet::new();
            for s in nodes.iter().filter_map(|n| n.kept) {
                keep.extend(self.subtree(s));
            }
            candidates.retain(|s| !keep.contains(s));
        }
        // Round 4 motion: leaving nodes with an exit stay as ghosts.
        let ghost_temps = self.splice_ghosts(&mut nodes, &candidates, windowed, pinned.is_some());
        let mut reusable = std::mem::take(&mut self.free);
        // Lowest slots first (pop from the end).
        reusable.sort_unstable_by(|a, b| b.cmp(a));
        // Slots claimed by this build (a bitmap: a 10,000-item rebind claims
        // 10,000).
        let mut claimed: Vec<bool> = vec![false; self.nodes.len() + nodes.len()];
        let is_claimed = |claimed: &[bool], s: u32| claimed.get(s as usize).copied().unwrap_or(false);
        let mut map: Vec<u32> = Vec::with_capacity(nodes.len());
        let reclaimable: HashSet<u32> = if pinned.is_some() { candidates.iter().copied().collect() } else { HashSet::new() };
        for (t, n) in nodes.iter().enumerate() {
            let slot = match (t, pinned, n.kept) {
                (_, _, Some(k)) => k,
                (0, Some(p), _) => p,
                _ => match self.slot_of.get(&n.id).copied() {
                    // A node back from its exit enters anew (a new slot).
                    Some(s) if !is_claimed(&claimed, s) && self.live[s as usize] && (pinned.is_none() || reclaimable.contains(&s)) && (!self.ghosts.contains(&s) || ghost_temps.contains(&t)) => s,
                    _ => self.alloc(&mut reusable),
                },
            };
            if claimed.len() <= slot as usize {
                claimed.resize(slot as usize + 1, false);
            }
            claimed[slot as usize] = true;
            map.push(slot);
        }
        // Round 4 motion: the stagger offset of every entering node (the
        // children of one parent entering in this pass, i × its
        // `animationStagger`; a windowed List only in its own first pass).
        let reduced = self.settings.reduced_motion;
        let entering: Vec<bool> = nodes.iter().enumerate().map(|(t, n)| !(t == 0 && pinned.is_some()) && !(self.live[map[t] as usize] && self.nodes[map[t] as usize].id == n.id)).collect();
        let mut stagger = vec![0.0f64; nodes.len()];
        if !reduced {
            for (p, n) in nodes.iter().enumerate() {
                let per = n.base_style.get("animationStagger");
                if crate::animation::enter_delay(None, Some(1), per, false) <= 0.0 || (windowed.contains(&(p as u32)) && !entering[p]) {
                    continue;
                }
                let mut i = 0u32;
                for &c in &n.children {
                    let c = c as usize;
                    if entering[c] && !ghost_temps.contains(&c) {
                        stagger[c] = crate::animation::enter_delay(None, Some(i), per, false);
                        i += 1;
                    }
                }
            }
        }
        let kept_t: Vec<bool> = nodes.iter().map(|n| n.kept.is_some()).collect();
        let mut structure_changed = false;
        let stale: Vec<u32> = candidates.into_iter().filter(|s| self.live[*s as usize] && !is_claimed(&claimed, *s)).collect();
        for s in stale {
            self.kill(s);
            structure_changed = true;
        }
        // Slots freed now are reusable from the NEXT rebuild on (a delta
        // never names one slot as removed and added).
        let freed_now = std::mem::take(&mut self.free);
        self.free = reusable;
        self.free.extend(freed_now);

        for (t, mut n) in nodes.into_iter().enumerate() {
            if (t == 0 && pinned.is_some()) || n.kept.is_some() {
                continue;
            }
            let slot = map[t];
            n.index = slot;
            n.parent = n.parent.map(|p| map[p as usize]);
            n.children = n.children.iter().map(|c| map[*c as usize]).collect();
            let existing = self.live[slot as usize] && self.nodes[slot as usize].id == n.id;
            if existing {
                let old = &self.nodes[slot as usize];
                let static_changed = old.props != n.props
                    || old.lines != n.lines
                    || old.pressable != n.pressable
                    || old.hidden != n.hidden
                    || old.accessibility != n.accessibility
                    || old.trigger_for != n.trigger_for
                    || old.component != n.component
                    || old.part != n.part
                    || old.kind != n.kind
                    || old.layer != n.layer
                    || old.parent != n.parent
                    || old.children != n.children
                    || old.form != n.form
                    || old.live != n.live
                    || old.part_query.as_ref().map(|q| &q.states) != n.part_query.as_ref().map(|q| &q.states)
                    || old.own_query.as_ref().map(|q| &q.states) != n.own_query.as_ref().map(|q| &q.states);
                let style_changed = old.base_style != n.base_style || old.default_keys != n.default_keys || old.own_query != n.own_query || old.part_query != n.part_query || old.macro_query != n.macro_query || old.hidden != n.hidden || old.kind != n.kind || old.component != n.component;
                let measure_changed = old.props != n.props || old.lines != n.lines || old.component != n.component || old.kind != n.kind || old.part != n.part;
                if old.parent != n.parent || old.children != n.children || old.layer != n.layer {
                    structure_changed = true;
                }
                if live_text_changed(old, &n) {
                    let text = crate::format::display_opt(n.props.get("text"));
                    let live = n.live.clone().unwrap_or_else(|| "polite".into());
                    self.pending.push(super::OutEvent::Announce { text, live });
                }
                if static_changed && !self.delta_added.contains(&slot) {
                    self.delta_changed.insert(slot);
                }
                if style_changed {
                    self.style_dirty.insert(slot);
                }
                if measure_changed {
                    self.node_state[slot as usize].content_version += 1;
                    self.memo.forget(slot);
                    self.memo_versions.remove(&slot);
                    self.engine.mark_dirty(slot);
                }
            } else {
                // Round 9 §6.6: a field message appearing speaks, a first
                // build's stays quiet (a live region's first text never does).
                if self.structure_version > 0 && n.live.is_some() && n.part.as_deref() == Some("error") && !n.hidden {
                    let text = crate::format::display_opt(n.props.get("text"));
                    let live = n.live.clone().unwrap_or_else(|| "polite".into());
                    self.pending.push(super::OutEvent::Announce { text, live });
                }
                structure_changed = true;
                self.delta_removed.remove(&slot);
                self.delta_changed.remove(&slot);
                self.delta_added.insert(slot);
                self.style_dirty.insert(slot);
                self.node_state[slot as usize] = NodeState { stagger_ms: stagger[t], ..NodeState::default() };
                self.memo.forget(slot);
                self.memo_versions.remove(&slot);
                // #EDE-232: a reused slot drops the layout taffy cached for
                // its last node: with the same layout style (two Buttons)
                // nothing else clears it, and the node came back at the old
                // one's size ("Continue in the browser" as wide as "Cancel").
                self.engine.mark_dirty(slot);
                if let Some(c) = self.archive.get(&n.id) {
                    if c.props == n.props && c.lines == n.lines {
                        self.memo.intrinsics.insert(slot, c.intrinsics);
                        if crate::measure::follows_width(&n.component, n.part.as_deref(), &n.props) {
                            self.memo.width_dependent.insert(slot);
                        }
                        for (w, h) in &c.heights {
                            self.memo.insert_height(slot, *w, *h);
                        }
                        self.memo_versions.insert(slot, 0);
                    }
                }
            }
            self.engine.set_measured(slot, n.kind == NodeKind::Leaf && !n.hidden);
            self.slot_of.insert(n.id.clone(), slot);
            self.live[slot as usize] = true;
            self.nodes[slot as usize] = n;
        }
        for (t, slot) in map.iter().enumerate() {
            if (t == 0 && pinned.is_some()) || kept_t[t] {
                continue;
            }
            let children = self.nodes[*slot as usize].children.clone();
            self.engine.set_children(*slot, &children);
        }
        // The ghost slots of this pass (a subtree pass keeps the others').
        let was_roots = if pinned.is_none() { std::mem::take(&mut self.ghost_roots) } else { self.ghost_roots.clone() };
        if pinned.is_none() {
            self.ghosts.clear();
        }
        for &t in &ghost_temps {
            self.ghosts.insert(map[t]);
            if self.exits.contains(&self.nodes[map[t] as usize].id) {
                self.ghost_roots.insert(map[t]);
            }
        }
        // A node turning into a ghost (`exiting`, `pressable` off) is a
        // changed node for the painters' caches.
        for &t in &ghost_temps {
            let slot = map[t];
            if (!was_roots.contains(&slot) || self.ghost_roots.contains(&slot) != was_roots.contains(&slot)) && !self.delta_added.contains(&slot) {
                self.delta_changed.insert(slot);
            }
        }
        (map, structure_changed)
    }

    /// Round 4 motion: append to `nodes` (the new build, temp indices) the
    /// last painted subtree of every candidate that LEFT the tree while its
    /// parent stayed, when it has an exit (newly leaving with `Visual::exit`,
    /// or still in `exits`): hooked into the parent's children right after
    /// the nearest previous sibling still there (else first), in the old
    /// order. Never under reduced motion, nor for a windowed List's rows, a
    /// layer root, or when an id of the subtree is back in the build (the
    /// node returned: its exit is cancelled). Returns the ghost temp indices.
    fn splice_ghosts(&mut self, nodes: &mut Vec<LNode>, candidates: &[u32], windowed: &HashSet<u32>, subtree: bool) -> HashSet<usize> {
        let mut out = HashSet::new();
        if self.settings.reduced_motion {
            self.exits.clear();
            return out;
        }
        if self.ghosts.is_empty() && !candidates.iter().any(|s| self.node_state[*s as usize].visual.exit.is_some()) {
            if !subtree {
                self.exits.clear();
            }
            return out;
        }
        let by_id: HashMap<String, usize> = nodes.iter().enumerate().map(|(t, n)| (n.id.clone(), t)).collect();
        let mut keep: HashSet<String> = HashSet::new();
        // (parent temp, insert position, root slot) in the old order.
        let mut roots: Vec<(usize, u32)> = Vec::new();
        for &s in candidates {
            let n = &self.nodes[s as usize];
            if !self.live[s as usize] || by_id.contains_key(&n.id) {
                continue;
            }
            let leaving = self.exits.contains(&n.id) || (!self.ghosts.contains(&s) && self.node_state[s as usize].visual.exit.is_some());
            let Some(p) = n.parent else { continue };
            let parent = &self.nodes[p as usize];
            let Some(&pt) = by_id.get(&parent.id) else { continue };
            if !leaving || n.layer != parent.layer || windowed.contains(&(pt as u32)) || nodes[pt].hidden {
                continue;
            }
            let sub = self.subtree(s);
            if sub.iter().any(|d| by_id.contains_key(&self.nodes[*d as usize].id) || self.nodes[*d as usize].layer != n.layer) {
                continue;
            }
            keep.insert(n.id.clone());
            roots.push((pt, s));
        }
        // In the old paint order (parent, then sibling position).
        roots.sort_by_key(|(_, s)| {
            let p = self.nodes[*s as usize].parent.unwrap_or(0);
            (p, self.nodes[p as usize].children.iter().position(|c| c == s).unwrap_or(0))
        });
        let built = nodes.len();
        // Exits whose node is no longer a ghost (it came back, its parent
        // left) are over.
        if !subtree {
            self.exits.retain(|id| keep.contains(id));
        }
        for (pt, s) in roots {
            let id = self.nodes[s as usize].id.clone();
            self.exits.insert(id);
            // Where: after the nearest previous old sibling still present
            // (or a ghost placed earlier), else first.
            let p = self.nodes[s as usize].parent.unwrap_or(0);
            let siblings = self.nodes[p as usize].children.clone();
            let at = siblings.iter().position(|c| *c == s).unwrap_or(0);
            let anchor = siblings[..at].iter().rev().find_map(|c| {
                let cid = &self.nodes[*c as usize].id;
                by_id.get(cid).copied().filter(|t| nodes[pt].children.contains(&(*t as u32))).or_else(|| {
                    // An earlier ghost of the same parent (appended below).
                    nodes.iter().enumerate().skip(built).find(|(_, g)| &g.id == cid && g.parent == Some(pt as u32)).map(|(t, _)| t)
                })
            });
            // Append the old subtree with temp indices.
            let sub = self.subtree(s);
            let base = nodes.len();
            let temp_of: HashMap<u32, usize> = sub.iter().enumerate().map(|(k, slot)| (*slot, base + k)).collect();
            for slot in &sub {
                let mut g = self.nodes[*slot as usize].clone();
                g.parent = if *slot == s { Some(pt as u32) } else { g.parent.and_then(|q| temp_of.get(&q)).map(|t| *t as u32) };
                g.children = g.children.iter().filter_map(|c| temp_of.get(c)).map(|t| *t as u32).collect();
                out.insert(temp_of[slot]);
                nodes.push(g);
            }
            let kids = &mut nodes[pt].children;
            let pos = anchor.and_then(|a| kids.iter().position(|c| *c as usize == a)).map(|i| i + 1).unwrap_or(0);
            kids.insert(pos, base as u32);
        }
        out
    }
}

/// The node with `id` in a normalized tree (slots first, like `walk`).
fn find_ui<'a>(node: &'a UiNode, id: &str) -> Option<&'a UiNode> {
    if node.id == id {
        return Some(node);
    }
    node.slots.iter().flat_map(|s| s.values()).chain(node.children.iter()).find_map(|c| find_ui(c, id))
}

/// A live region whose text changed (an announcement for screen readers).
fn live_text_changed(old: &LNode, new: &LNode) -> bool {
    new.live.is_some() && matches!(new.component.as_str(), "Text" | "Markdown") && old.props.get("text") != new.props.get("text") && !new.hidden
}

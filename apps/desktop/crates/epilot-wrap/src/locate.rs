//! LOCATOR RESOLUTION (security-relevant; app-wrappers.md 4.2).
//!
//! - **Afresh, every op call.** Nothing here keeps a node between op
//!   calls: a [`NodeRef`] lives only inside one resolution (Qt reorders
//!   siblings at run time and has no stable ids, measured). The reads of
//!   the main windows ([`Reads`]) may serve the ui calls of ONE op call
//!   (#EXP-2840): the port decides when they go (`crate::port`).
//! - **Strict.** A locator without `many` matches exactly one node, else
//!   `not_found` or `ambiguous`, naming the locator and listing up to
//!   [`MAX_SEEN`] nodes of its role that the search did see, sanitised:
//!   the evidence a later repair uses. No silent fallback, no index path.
//! - **Scoped.** A locator with `within` is searched only in the subtree of
//!   its parent, which is resolved first and strictly, inside the read that
//!   found it (one read of the window per chain, not one per level: a read
//!   of Element's window is ~3,500 D-Bus calls). One without `within` is
//!   searched in the app's main windows.
//! - **Only the wrapped app.** A node of another app (a cross-app
//!   reference a hostile tree can hold), a protected node, and everything
//!   below them are never matched and never descended into.
//! - **Whole, or it fails.** A scope is read by [`walk`]: snapshot by
//!   snapshot ([`MAX_DEPTH`] levels each, as many nodes as the backend
//!   reads at once), continuing from every node whose children the backend
//!   left unread, within [`MAX_WALK_NODES`] nodes and the call's deadline.
//!   What it cannot read whole (the budget or the deadline spent, a node
//!   with more children than one read takes, an app in `skipped`, a
//!   backend that stops short without saying where) fails `truncated`:
//!   never `not_found`, never one match where there may be two, never
//!   `ui_exists` = false. Partial reads that may pass (a child that went)
//!   carry [`PARTIAL`]; the port retries them inside its auto-wait.
//! - **Narrow by markup where nothing else names it.** `class` takes a
//!   node only when its `class` attribute holds that word (Chromium's DOM
//!   classes): Element's timeline, not every list of its window.
//! - **Parts: all or nothing.** [`resolve_with_parts`] hands each found
//!   node over with every node below it that carries a name, a text or a
//!   class, in document order; more than the caps fails `truncated`,
//!   nothing is cut in silence. One pass per call, within the deadline.
//! - **Sanitised.** Names and ids are compared and reported through
//!   [`app_text`] (`epilot_tree::text::clean`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use eengine_provider::body::{LocatorDef, UiSpec};
use eengine_provider::{SeenNode, UiCode, UiFailure};
use epilot_tree::{text, Fields, Node, NodeRef, Role, Scope, TreeBackend, TreeError};

/// How deep one snapshot reads; a walk continues below it ([`walk`]).
pub const MAX_DEPTH: u32 = 32;
/// The most nodes one walk reads, over all its snapshots (the AT-SPI
/// backend reads 2,000 per snapshot; a recorded or hostile backend may
/// claim anything).
pub const MAX_WALK_NODES: usize = 50_000;
/// How many nodes a `not_found` or `ambiguous` lists.
pub const MAX_SEEN: usize = 6;
/// The characters of a listed node's name or id.
pub const SEEN_TEXT: usize = 80;
/// How long a `within` chain may be (the loader refuses cycles; this is
/// the second wall).
const MAX_CHAIN: usize = 64;

/// An app-supplied string as this crate hands it on: one line, no control,
/// bidi or zero-width characters, at most `epilot_tree::text::MAX_STRING`.
pub fn app_text(s: &str) -> String {
    text::clean(s, text::MAX_STRING)
}

/// The neutral role a locator names (`express-provider.json` `ui.roles`).
pub fn role_of(name: &str) -> Option<Role> {
    serde_json::from_value::<Role>(serde_json::Value::String(name.to_string())).ok().filter(|r| *r != Role::Unknown)
}

/// A role by its neutral name.
pub fn role_name(role: Role) -> String {
    serde_json::to_value(role).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

/// The wrapped app as one resolution sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppView {
    /// The app's connection: every node it owns carries it (`NodeRef::app`).
    pub bus: String,
    /// Its main windows (the `app` block's `window`): where a locator
    /// without `within` is searched.
    pub windows: Vec<NodeRef>,
}

/// A failure of the tree itself.
pub fn tree_failure(locator: Option<&str>, e: &TreeError) -> UiFailure {
    let code = match e {
        TreeError::Protected { .. } => UiCode::Protected,
        _ => UiCode::Unavailable,
    };
    UiFailure { code, locator: locator.map(String::from), seen: Vec::new(), dialog: None, detail: Some(text::clean(&e.to_string(), 200)) }
}

fn failure(code: UiCode, locator: &str, seen: &[&Node]) -> UiFailure {
    UiFailure { code, locator: Some(locator.into()), seen: seen.iter().take(MAX_SEEN).map(|n| seen_node(n)).collect(), dialog: None, detail: None }
}

/// A node as a failure lists it.
pub fn seen_node(n: &Node) -> SeenNode {
    SeenNode { role: role_name(n.role), name: text::clean(&n.name, SEEN_TEXT), id: n.id.as_deref().map(|id| text::clean(id, SEEN_TEXT)) }
}

fn matches(def: &LocatorDef, node: &Node, params: &BTreeMap<String, String>) -> bool {
    if let Some(id) = &def.id {
        if node.id.as_deref().map(app_text).as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    if let Some(class) = &def.class {
        if !node.attributes.get("class").is_some_and(|c| c.split_whitespace().any(|w| w == class)) {
            return false;
        }
    }
    match &def.name {
        Some(pattern) => pattern.matches(&app_text(&node.name), params),
        None => true,
    }
}

/// A node of the wrapped app as a walk read it: no children, its parent's
/// index in the walk.
#[derive(Debug, Clone)]
pub struct Walked {
    pub node: Node,
    pub parent: Option<usize>,
}

/// The whole reads of the app's main windows one resolution made
/// ([`walk`], by window), for the port to hand to the next ui call of the
/// same op call (#EXP-2840). Only whole reads are in it (a read that
/// failed is never kept), each exactly as [`walk`] returned it: the same
/// filter by owner, the same checks. When it may be used and when it goes
/// is the port's rule, not this module's.
#[derive(Debug, Default)]
pub struct Reads {
    walks: BTreeMap<NodeRef, Arc<Vec<Walked>>>,
    reused: bool,
}

impl Reads {
    /// No read in it.
    pub fn is_empty(&self) -> bool {
        self.walks.is_empty()
    }

    /// A resolution took a window's read from it rather than reading.
    pub fn reused(&self) -> bool {
        self.reused
    }

    /// The same reads, not yet used by the next resolution.
    pub fn unused(mut self) -> Self {
        self.reused = false;
        self
    }

    /// The window `scope` read whole: from these reads, else read now
    /// ([`walk`]) and kept.
    fn window(&mut self, backend: &dyn TreeBackend, scope: &NodeRef, bus: &str, until: Instant, asked: &str) -> Result<Arc<Vec<Walked>>, UiFailure> {
        if let Some(w) = self.walks.get(scope) {
            self.reused = true;
            return Ok(w.clone());
        }
        let w = Arc::new(walk(backend, scope, bus, until, asked)?);
        self.walks.insert(scope.clone(), w.clone());
        Ok(w)
    }
}

/// The prefix of a `truncated` failure's detail when the read was
/// partial for a reason that may pass (a child that went, an app that did
/// not answer in time): the port retries those inside its auto-wait.
pub const PARTIAL: &str = "partial: ";

/// Reads the subtree at `root` WHOLE, or fails `truncated`: snapshot by
/// snapshot, continuing from every node the backend left children of
/// unread (its depth or node limit, a child that went), within
/// [`MAX_WALK_NODES`] nodes and the deadline `until`. Another app's nodes,
/// protected nodes and everything below them are left out (never read
/// further). The root comes first.
pub fn walk(backend: &dyn TreeBackend, root: &NodeRef, bus: &str, until: Instant, locator: &str) -> Result<Vec<Walked>, UiFailure> {
    let mut out: Vec<Walked> = Vec::new();
    // Nodes to read (again), each with its index in `out` once it is there.
    let mut frontier: VecDeque<(NodeRef, Option<usize>)> = VecDeque::from([(root.clone(), None)]);
    let mut expanded: BTreeSet<NodeRef> = BTreeSet::new();
    while let Some((at, known)) = frontier.pop_front() {
        if Instant::now() >= until {
            return Err(truncated(locator, format!("{PARTIAL}the call's time ran out before its scope was read whole")));
        }
        if !expanded.insert(at.clone()) {
            return Err(truncated(locator, "a node came back to be read twice".into()));
        }
        // Content only: no description, extents or action names are read
        // (none is used here), the tree and its unread marks the same.
        let snapshot = backend.snapshot_fields(&Scope::Node(at.clone()), MAX_DEPTH, Fields::CONTENT).map_err(|e| match e {
            // A node that went between two reads: the next poll looks again.
            TreeError::Gone if known.is_some() => truncated(locator, format!("{PARTIAL}a node went while its scope was read")),
            e => tree_failure(Some(locator), &e),
        })?;
        if !snapshot.skipped.is_empty() {
            return Err(truncated(locator, format!("{PARTIAL}part of the scope did not answer in time")));
        }
        let mut marked = false;
        let mut stack: Vec<(&Node, Option<usize>, bool)> = vec![(&snapshot.root, known, known.is_some())];
        while let Some((node, parent, is_known)) = stack.pop() {
            if node.node.app != bus || node.protected {
                continue;
            }
            let idx = if is_known {
                // Read again for its children: it is in the walk already.
                parent.expect("a known node has its index")
            } else {
                if out.len() >= MAX_WALK_NODES {
                    return Err(truncated(locator, format!("the window holds more than {MAX_WALK_NODES} nodes: more than this reads")));
                }
                out.push(Walked { node: bare(node), parent });
                out.len() - 1
            };
            if node.unread_children.is_some_and(|n| n > 0) {
                marked = true;
                if is_known {
                    // Read again and still not whole: more children than
                    // the budget (final), or some went while it was read
                    // or a child limit cut it (maybe next time).
                    let left = node.unread_children.unwrap_or(0) as usize;
                    let partial = if node.children.len() + left > MAX_WALK_NODES { "" } else { PARTIAL };
                    return Err(truncated(locator, format!("{partial}a node's children could not all be read ({left} left)")));
                }
                // Its read children are left: the node is read again whole.
                frontier.push_back((node.node.clone(), Some(idx)));
                continue;
            }
            for child in node.children.iter().rev() {
                stack.push((child, Some(idx), false));
            }
        }
        // A backend that says it stopped short but marks nowhere where.
        if snapshot.truncated && !marked {
            return Err(truncated(locator, "the backend stopped short without saying where".into()));
        }
    }
    Ok(out)
}

/// A node's own fields, without copying its subtree.
fn bare(n: &Node) -> Node {
    Node {
        node: n.node.clone(),
        role: n.role,
        name: n.name.clone(),
        description: n.description.clone(),
        id: n.id.clone(),
        states: n.states.clone(),
        text: n.text.clone(),
        value: n.value.clone(),
        actions: n.actions.clone(),
        attributes: n.attributes.clone(),
        bounds: n.bounds,
        supports: n.supports.clone(),
        protected: n.protected,
        unread_children: None,
        children: Vec::new(),
    }
}

fn truncated(locator: &str, detail: String) -> UiFailure {
    UiFailure { code: UiCode::Truncated, locator: Some(locator.into()), seen: Vec::new(), dialog: None, detail: Some(detail) }
}

/// The most parts ([`Part`]) one found node carries: a node with more
/// fails `truncated`, never a part dropped in silence.
pub const MAX_PARTS: usize = 256;
/// The most nodes one call looks through below its found nodes for their
/// parts (unnamed wrappers too).
pub const MAX_PARTS_SCAN: usize = MAX_WALK_NODES;

/// A node below a found one, as the walk that found it read it: its
/// depth under that node (1 = a child) and its own fields. What a script
/// needs to tell the pieces of one row apart (a chat message's sender,
/// body and time) when the toolkit names none of them: read from the
/// same walk, never a second read, never another app's node.
#[derive(Debug, Clone)]
pub struct Part {
    pub depth: u32,
    pub node: Node,
}

/// The nodes `locator` names now: exactly one, or any number for `many`,
/// from scopes read whole ([`walk`]) before `until`. The returned nodes
/// carry no children.
pub fn resolve(backend: &dyn TreeBackend, ui: &UiSpec, app: &AppView, locator: &str, params: &BTreeMap<String, String>, until: Instant, reads: &mut Reads) -> Result<Vec<Node>, UiFailure> {
    let found = search(backend, ui, app, locator, locator, params, until, 0, reads)?;
    Ok(found.hits.iter().map(|&(w, i)| found.walks[w][i].node.clone()).collect())
}

/// [`resolve`], each node with its parts: the nodes below it that carry a
/// name, a text ([`part_text`]) or a class (a web toolkit's markup: what
/// tells a quoted message from the message), in document order, ALL of
/// them or the
/// call fails `truncated` (more than [`MAX_PARTS`] for one node, more than
/// [`MAX_PARTS_SCAN`] nodes looked through, or the deadline). A node's
/// parts stop at another found node (that one is its own result), and
/// nothing below a password field is a part (the field itself is, without
/// its text).
pub fn resolve_with_parts(backend: &dyn TreeBackend, ui: &UiSpec, app: &AppView, locator: &str, params: &BTreeMap<String, String>, until: Instant, reads: &mut Reads) -> Result<Vec<(Node, Vec<Part>)>, UiFailure> {
    let found = search(backend, ui, app, locator, locator, params, until, 0, reads)?;
    // One child index per walk that holds a hit, built once.
    let mut children: BTreeMap<usize, Vec<Vec<usize>>> = BTreeMap::new();
    for &(w, _) in &found.hits {
        children.entry(w).or_insert_with(|| {
            let nodes = &found.walks[w];
            let mut c = vec![Vec::new(); nodes.len()];
            for (j, n) in nodes.iter().enumerate() {
                if let Some(p) = n.parent.filter(|&p| p < j) {
                    c[p].push(j);
                }
            }
            c
        });
    }
    let hits: BTreeSet<(usize, usize)> = found.hits.iter().copied().collect();
    let mut scanned = 0usize;
    let mut out = Vec::with_capacity(found.hits.len());
    for &(w, at) in &found.hits {
        let nodes = &found.walks[w];
        let index = &children[&w];
        let hit = &nodes[at].node;
        let mut parts = Vec::new();
        if hit.role != Role::PasswordInput {
            // Depth first, children in order: document order.
            let mut stack: Vec<(usize, u32)> = index[at].iter().rev().map(|&c| (c, 1)).collect();
            while let Some((j, depth)) = stack.pop() {
                scanned += 1;
                if scanned > MAX_PARTS_SCAN {
                    return Err(truncated(locator, format!("the found nodes hold more than {MAX_PARTS_SCAN} nodes")));
                }
                if scanned % 512 == 0 && Instant::now() >= until {
                    return Err(truncated(locator, format!("{PARTIAL}the call's time ran out while its parts were read")));
                }
                if hits.contains(&(w, j)) {
                    continue;
                }
                let n = &nodes[j].node;
                let classed = n.attributes.get("class").is_some_and(|c| !c.trim().is_empty());
                if classed || !app_text(&n.name).is_empty() || part_text(n, text::MAX_STRING).is_some() {
                    if parts.len() == MAX_PARTS {
                        return Err(truncated(locator, format!("a found node has more than {MAX_PARTS} parts")));
                    }
                    parts.push(Part { depth, node: n.clone() });
                }
                if n.role == Role::PasswordInput {
                    continue;
                }
                stack.extend(index[j].iter().rev().map(|&c| (c, depth + 1)));
            }
        }
        out.push((hit.clone(), parts));
    }
    Ok(out)
}

/// A node's own text as a part carries it: sanitised (at most `max`
/// characters, as a read of a text), without Chromium's embedded object
/// marks (U+FFFC), trimmed; `None` when that leaves nothing, and always for
/// a password field.
pub fn part_text(n: &Node, max: usize) -> Option<String> {
    if n.role == Role::PasswordInput {
        return None;
    }
    let t = n.text.as_deref()?;
    Some(text::clean(&t.replace('\u{fffc}', ""), max).trim().to_string()).filter(|t| !t.is_empty())
}

/// What one search found: the walks it read (one per scope it read whole)
/// and its hits and same-role nodes as (walk, index) in them.
struct Found {
    walks: Vec<Arc<Vec<Walked>>>,
    hits: Vec<(usize, usize)>,
    same_role: Vec<(usize, usize)>,
}

/// The indexes of `nodes[at]` and every node below it in a walk (every
/// parent comes before its children), in walk order.
fn subtree(nodes: &[Walked], at: usize) -> Vec<usize> {
    if at >= nodes.len() {
        return Vec::new();
    }
    let mut inside: BTreeSet<usize> = BTreeSet::from([at]);
    let mut out = vec![at];
    for (j, w) in nodes.iter().enumerate().skip(at + 1) {
        if w.parent.is_some_and(|p| inside.contains(&p)) {
            inside.insert(j);
            out.push(j);
        }
    }
    out
}

/// One locator's search. A locator without `within` reads the app's main
/// windows whole ([`walk`]); one with `within` searches the subtree of its
/// parent's one match INSIDE the read that found the parent: that read
/// already holds the parent's subtree whole, so a chain of locators costs
/// one read of its window, not one per level (on Chromium a read of
/// Element's window is ~3,500 D-Bus calls, measured). A window already in
/// `reads` is not read again; one read here is put there. A read that
/// cannot be whole fails truncated under `asked`, the locator the caller named.
#[allow(clippy::too_many_arguments)]
fn search(backend: &dyn TreeBackend, ui: &UiSpec, app: &AppView, asked: &str, locator: &str, params: &BTreeMap<String, String>, until: Instant, depth: usize, reads: &mut Reads) -> Result<Found, UiFailure> {
    let Some(def) = ui.locators.get(locator) else {
        return Err(UiFailure { code: UiCode::Unavailable, locator: Some(locator.into()), seen: Vec::new(), dialog: None, detail: Some("the package declares no such locator".into()) });
    };
    if depth > MAX_CHAIN {
        return Err(UiFailure { code: UiCode::Unavailable, locator: Some(locator.into()), seen: Vec::new(), dialog: None, detail: Some("its within chain is too long".into()) });
    }
    let role = role_of(&def.role);
    // The scopes as (walk, root) and whether the root itself may match.
    let (walks, roots, include_scope) = match &def.within {
        None => {
            let mut walks = Vec::new();
            for scope in &app.windows {
                // A window that is another app's node or protected reads as
                // nothing: there is nothing of this app to search in it.
                let w = reads.window(backend, scope, &app.bus, until, asked)?;
                if !w.is_empty() {
                    walks.push(w);
                }
            }
            let roots = (0..walks.len()).map(|w| (w, 0)).collect::<Vec<_>>();
            (walks, roots, true)
        }
        Some(parent) => {
            let f = search(backend, ui, app, asked, parent, params, until, depth + 1, reads)?;
            match f.hits.as_slice() {
                [one] => {
                    let one = *one;
                    (f.walks, vec![one], false)
                }
                [] => return Err(failure(UiCode::NotFound, parent, &f.same_role.iter().map(|&(w, i)| &f.walks[w][i].node).collect::<Vec<_>>())),
                more => return Err(failure(UiCode::Ambiguous, parent, &more.iter().map(|&(w, i)| &f.walks[w][i].node).collect::<Vec<_>>())),
            }
        }
    };
    let mut hits = Vec::new();
    let mut same_role = Vec::new();
    for &(w, root) in &roots {
        for i in subtree(&walks[w], root) {
            let n = &walks[w][i].node;
            if (i != root || include_scope) && Some(n.role) == role {
                if matches(def, n, params) {
                    hits.push((w, i));
                }
                if same_role.len() < MAX_SEEN {
                    same_role.push((w, i));
                }
            }
        }
    }
    match (hits.len(), def.many) {
        (_, true) | (1, false) => Ok(Found { walks, hits, same_role }),
        (0, false) => Err(failure(UiCode::NotFound, locator, &same_role.iter().map(|&(w, i)| &walks[w][i].node).collect::<Vec<_>>())),
        _ => Err(failure(UiCode::Ambiguous, locator, &hits.iter().map(|&(w, i)| &walks[w][i].node).collect::<Vec<_>>())),
    }
}

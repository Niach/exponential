//! LOCATOR RESOLUTION (security-relevant; app-wrappers.md 4.2).
//!
//! - **Afresh, every use.** Nothing here keeps a node between calls: a
//!   [`NodeRef`] lives only inside one resolution (Qt reorders siblings at
//!   run time and has no stable ids, measured).
//! - **Strict.** A locator without `many` matches exactly one node, else
//!   `not_found` or `ambiguous`, naming the locator and listing up to
//!   [`MAX_SEEN`] nodes of its role that the search did see, sanitised:
//!   the evidence a later repair uses. No silent fallback, no index path.
//! - **Scoped.** A locator with `within` is searched only in the subtree of
//!   its parent, which is resolved first and strictly; never a whole-app
//!   read then (a full Qt tree is ~27,000 D-Bus calls, an 86-node subtree
//!   71 ms). One without `within` is searched in the app's main windows.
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
//! - **Sanitised.** Names and ids are compared and reported through
//!   [`app_text`] (`epilot_tree::text::clean`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

use eengine_provider::body::{LocatorDef, UiSpec};
use eengine_provider::{SeenNode, UiCode, UiFailure};
use epilot_tree::{text, Node, NodeRef, Role, Scope, TreeBackend, TreeError};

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
        let snapshot = backend.snapshot(&Scope::Node(at.clone()), MAX_DEPTH).map_err(|e| match e {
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
                    return Err(truncated(locator, format!("the scope holds more than {MAX_WALK_NODES} nodes; narrow it with `within`")));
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

/// The nodes `locator` names now: exactly one, or any number for `many`,
/// from scopes read whole ([`walk`]) before `until`. The returned nodes
/// carry no children.
pub fn resolve(backend: &dyn TreeBackend, ui: &UiSpec, app: &AppView, locator: &str, params: &BTreeMap<String, String>, until: Instant) -> Result<Vec<Node>, UiFailure> {
    resolve_at(backend, ui, app, locator, params, until, 0)
}

fn resolve_at(backend: &dyn TreeBackend, ui: &UiSpec, app: &AppView, locator: &str, params: &BTreeMap<String, String>, until: Instant, depth: usize) -> Result<Vec<Node>, UiFailure> {
    let Some(def) = ui.locators.get(locator) else {
        return Err(UiFailure { code: UiCode::Unavailable, locator: Some(locator.into()), seen: Vec::new(), dialog: None, detail: Some("the package declares no such locator".into()) });
    };
    if depth > MAX_CHAIN {
        return Err(UiFailure { code: UiCode::Unavailable, locator: Some(locator.into()), seen: Vec::new(), dialog: None, detail: Some("its within chain is too long".into()) });
    }
    let role = role_of(&def.role);
    // The parent first, strictly: then only its subtree, without itself.
    let (scopes, include_scope) = match &def.within {
        None => (app.windows.clone(), true),
        Some(parent) => {
            let found = resolve_at(backend, ui, app, parent, params, until, depth + 1)?;
            match found.as_slice() {
                [one] => (vec![one.node.clone()], false),
                [] => return Err(failure(UiCode::NotFound, parent, &[])),
                more => return Err(failure(UiCode::Ambiguous, parent, &more.iter().collect::<Vec<_>>())),
            }
        }
    };
    let mut hits: Vec<Node> = Vec::new();
    let mut same_role: Vec<Node> = Vec::new();
    for scope in &scopes {
        let nodes = walk(backend, scope, &app.bus, until, locator)?;
        for (i, w) in nodes.iter().enumerate() {
            if (i > 0 || include_scope) && Some(w.node.role) == role {
                if matches(def, &w.node, params) {
                    hits.push(w.node.clone());
                }
                if same_role.len() < MAX_SEEN {
                    same_role.push(w.node.clone());
                }
            }
        }
    }
    match (hits.len(), def.many) {
        (_, true) | (1, false) => Ok(hits),
        (0, false) => Err(failure(UiCode::NotFound, locator, &same_role.iter().collect::<Vec<_>>())),
        _ => Err(failure(UiCode::Ambiguous, locator, &hits.iter().collect::<Vec<_>>())),
    }
}

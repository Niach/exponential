//! #EXP-2549: a HOST's filter over the documents it draws (the Settings
//! dialog's search renders each page in FILTER MODE: only its matching rows,
//! live controls and all). The host scopes a filter around the subtree it
//! lays out ([`with_tree_filter`]); every [`super::SurfaceView`] rendered
//! inside that scope shows the filter's version of its nested tree
//! (re-derived when the filter or the view's data moves) and reports what it
//! shows; outside a scope the view shows its own tree again.

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::surface::PlacedNode;
use eui_core::NestedNode;

/// What a host filters a document with.
pub trait TreeFilter {
    /// The filter's identity: a new key re-derives every filtered tree.
    fn key(&self) -> &str;
    /// The tree to show for `source` (the view's own tree) given what
    /// `source` places now (`placed`: resolved props, hidden flags), and the
    /// number of rows it keeps.
    fn apply(&self, source: &NestedNode, placed: &[PlacedNode]) -> (NestedNode, usize);
    /// A filtered view rendered, showing `shown` rows.
    fn report(&self, shown: usize);
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<dyn TreeFilter>>> = const { RefCell::new(None) };
}

/// Run `f` with `filter` as the current one (restored after).
pub fn with_tree_filter<R>(filter: Option<Rc<dyn TreeFilter>>, f: impl FnOnce() -> R) -> R {
    let previous = CURRENT.with(|current| current.replace(filter));
    let out = f();
    CURRENT.with(|current| *current.borrow_mut() = previous);
    out
}

/// The filter of the scope rendering now.
pub fn current_tree_filter() -> Option<Rc<dyn TreeFilter>> {
    CURRENT.with(|current| current.borrow().clone())
}

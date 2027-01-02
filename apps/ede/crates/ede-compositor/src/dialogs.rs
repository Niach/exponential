//! #AOS-15: a dialog and the window it belongs to, as Muffin keeps them: it
//! opens over its parent, stays in front of it, lives on its workspace and
//! goes to the taskbar and back with it. The parent is the one the client
//! named: `xdg_toplevel.set_parent`, another client's window
//! ([`crate::foreign`]), or on X11 `WM_TRANSIENT_FOR`.
//!
//! The person's windows only: a space's fill its output
//! ([`crate::spaces`]), its dialogs are centred on it.

use smithay::{
    desktop::Window,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle, Size},
    wayland::seat::WaylandFocus,
};

use crate::{
    desk::DeskId,
    layout,
    state::{set_window_state, window_state, Ede},
};

/// `order` (bottom to top) with every window behind its parent moved to
/// just in front of it; whoever is already in front keeps its place.
fn in_front_of_parents<T: PartialEq + Clone>(order: &[T], parent: impl Fn(&T) -> Option<T>) -> Vec<T> {
    fn put<T: PartialEq + Clone>(at: usize, order: &[T], parents: &[Option<T>], done: &mut [bool], out: &mut Vec<T>) {
        done[at] = true;
        out.push(order[at].clone());
        // Those that were waiting behind it.
        for child in 0..at {
            if !done[child] && parents[child].as_ref() == Some(&order[at]) {
                put(child, order, parents, done, out);
            }
        }
    }
    let parents: Vec<Option<T>> = order.iter().map(parent).collect();
    let mut done = vec![false; order.len()];
    let mut out = Vec::with_capacity(order.len());
    for at in 0..order.len() {
        let waits = parents[at].as_ref().and_then(|p| order.iter().position(|w| w == p)).is_some_and(|p| !done[p]);
        if !done[at] && !waits {
            put(at, order, &parents, &mut done, &mut out);
        }
    }
    // X11 lets two windows name each other: they stay where they are.
    out.extend(order.iter().zip(&done).filter(|(_, done)| !**done).map(|(w, _)| w.clone()));
    out
}

impl Ede {
    /// The person's window `window` is a dialog of, wherever that one is
    /// (on screen, parked, minimized).
    pub fn parent_of(&self, window: &Window) -> Option<Window> {
        self.parent_among(window, &self.all_windows())
    }

    fn parent_among(&self, window: &Window, all: &[Window]) -> Option<Window> {
        if self.desk_of_window(window) != DeskId::PERSON {
            return None;
        }
        #[cfg(feature = "xwayland")]
        if let Some(x11) = window.x11_surface() {
            // A menu or a tooltip names its window too; it places itself.
            let id = x11.is_transient_for().filter(|_| !x11.is_override_redirect())?;
            return all.iter().find(|w| *w != window && w.x11_surface().is_some_and(|x| x.window_id() == id)).cloned();
        }
        let parent = window.toplevel()?.parent()?;
        all.iter().find(|w| w.toplevel().is_some_and(|t| *t.wl_surface() == parent)).cloned()
    }

    /// The windows `window` is a dialog of, the outermost first.
    pub(crate) fn ancestors(&self, window: &Window) -> Vec<Window> {
        let all = self.all_windows();
        let mut up = Vec::new();
        let mut at = window.clone();
        while let Some(parent) = self.parent_among(&at, &all).filter(|p| p != window && !up.contains(p)) {
            up.push(parent.clone());
            at = parent;
        }
        up.reverse();
        up
    }

    /// The dialogs of `window` and theirs, bottom to top.
    pub(crate) fn dialogs_of(&self, window: &Window) -> Vec<Window> {
        let all = self.all_windows();
        let mut found = vec![window.clone()];
        loop {
            let more: Vec<Window> = all.iter().filter(|w| !found.contains(w) && self.parent_among(w, &all).is_some_and(|p| found.contains(&p))).cloned().collect();
            if more.is_empty() {
                break;
            }
            found.extend(more);
        }
        all.into_iter().filter(|w| w != window && found.contains(w)).collect()
    }

    /// Every dialog back in front of its window; who is activated stays.
    pub(crate) fn restack_dialogs(&mut self) {
        let order: Vec<Window> = self.desk.space.elements().cloned().collect();
        let wanted = in_front_of_parents(&order, |w| self.parent_among(w, &order));
        let Some(from) = order.iter().zip(&wanted).position(|(a, b)| a != b) else { return };
        for w in &wanted[from..] {
            self.raise_quietly(w);
        }
    }

    /// To the front of its kind, on X11 too; who is activated stays.
    pub(crate) fn raise_quietly(&mut self, window: &Window) {
        self.desk.space.raise_element(window, false);
        #[cfg(feature = "xwayland")]
        if let (Some(xwm), Some(x11)) = (self.xwm.as_mut(), window.x11_surface()) {
            let _ = xwm.raise_window(x11);
        }
    }

    /// Where a dialog of `size` (its frame included) opens over `parent`:
    /// its frame's corner, kept in the work area of the parent's output.
    pub(crate) fn over_parent(&self, parent: &Window, size: Size<i32, Logical>) -> Option<(smithay::output::Output, smithay::utils::Point<i32, Logical>)> {
        let geo = self.framed_geometry(parent).or_else(|| {
            let fh = self.frame_height(parent);
            let size = parent.geometry().size;
            window_state(parent).parked_at.map(|at| Rectangle::new((at.x, at.y - fh).into(), (size.w, size.h + fh).into()))
        })?;
        let output = self.output_at(geo.loc.to_f64() + geo.size.to_f64().to_point().downscale(2.0))?;
        let area = self.work_area(&output)?;
        Some((output, layout::place_dialog(size, geo, area)))
    }

    /// A new dialog goes where its window is: to the taskbar, to another
    /// workspace, or along on every one.
    pub(crate) fn join_parent(&mut self, window: &Window, parent: &Window) {
        let theirs = window_state(parent);
        let mut st = window_state(window);
        st.sticky = theirs.sticky;
        set_window_state(window, st);
        if theirs.workspace != st.workspace {
            self.shift_to_workspace(window, theirs.workspace);
        }
        if theirs.minimized {
            self.take_to_taskbar(window, true);
        }
    }

    /// `child`'s client named another parent (or none) for it.
    pub(crate) fn dialog_reparented(&mut self, child: &WlSurface) {
        let window = self.desk.space.elements().chain(&self.desk.workspaces.parked).find(|w| w.wl_surface().is_some_and(|s| *s == *child)).cloned();
        let Some(window) = window else { return };
        if let Some(parent) = self.parent_of(&window) {
            let workspace = window_state(&parent).workspace;
            if workspace != window_state(&window).workspace {
                self.move_to_workspace(&window, workspace, false);
            }
        }
        self.restack_dialogs();
    }
}

#[cfg(test)]
mod tests {
    use super::in_front_of_parents;

    fn order(windows: &str, parents: &[(char, char)]) -> String {
        let windows: Vec<char> = windows.chars().collect();
        in_front_of_parents(&windows, |w| parents.iter().find(|(child, _)| child == w).map(|(_, parent)| *parent)).into_iter().collect()
    }

    #[test]
    fn a_dialog_comes_in_front_of_its_window_only_when_it_is_behind_it() {
        assert_eq!(order("dwx", &[('d', 'w')]), "wdx");
        assert_eq!(order("wxd", &[('d', 'w')]), "wxd", "further in front is fine");
        assert_eq!(order("abw", &[('a', 'w'), ('b', 'w')]), "wab", "two dialogs keep their order");
        assert_eq!(order("edw", &[('d', 'w'), ('e', 'd')]), "wde", "a dialog's dialog");
        assert_eq!(order("dwe", &[('d', 'w'), ('e', 'd')]), "wde");
        assert_eq!(order("dx", &[('d', 'w')]), "dx", "its window is not here");
    }

    #[test]
    fn windows_that_name_each_other_all_stay() {
        assert_eq!(order("abx", &[('a', 'b'), ('b', 'a')]), "xab");
    }
}

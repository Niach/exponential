//! Minimize (#EDE-48): Mint's click on the focused taskbar button. A
//! minimized window leaves the space (unmapped: not drawn, not hit, not
//! focusable, skipped by the fallback Alt+Tab and by the lock's focus
//! fallback as any unmapped window is) but keeps its geometry and its
//! workspace, so a restore puts it back where it was. The shell hears
//! `window.minimized` and `window.restored`; a `focus_window` on a
//! minimized window restores it first.

use smithay::desktop::Window;

use crate::gtk_shell::Configure;
use crate::state::{set_window_state, window_state, Ede};

impl Ede {
    /// Into the taskbar. A window on another workspace (parked) can be
    /// minimized too; one already minimized is left alone.
    pub fn minimize_window(&mut self, window: &Window) {
        if window_state(window).minimized {
            return;
        }
        let desk = self.desk_of_window(window);
        let focused = self.focused_window(desk);
        // #AOS-15: its dialogs go with it.
        let dialogs = self.dialogs_of(window);
        if !self.take_to_taskbar(window, false) {
            return;
        }
        for dialog in &dialogs {
            self.take_to_taskbar(dialog, true);
        }
        if focused.is_some_and(|f| f == *window || dialogs.contains(&f)) {
            // Focus falls to the window now on top, as on Cinnamon.
            let next = self.desk.space.elements().last().cloned();
            self.focus(desk, next);
        }
    }

    /// Takes `window` off the screen; the focus is the caller's. `along` =
    /// it went with the window it is a dialog of. `false` = it is in the
    /// taskbar already, or nowhere.
    pub(crate) fn take_to_taskbar(&mut self, window: &Window, along: bool) -> bool {
        let mut st = window_state(window);
        if st.minimized {
            return false;
        }
        let in_space = self.desk.space.element_location(window);
        if in_space.is_none() && !self.desk.workspaces.parked.contains(window) {
            return false;
        }
        if let Some(at) = in_space {
            st.parked_at = Some(at);
        }
        st.minimized = true;
        st.minimized_along = along;
        set_window_state(window, st);
        self.desk.space.unmap_elem(window);
        self.desk.workspaces.parked.retain(|w| w != window);
        self.desk.minimized.push(window.clone());
        window.set_activated(false);
        if let Some(t) = window.toplevel() {
            t.configure_changed();
        }
        #[cfg(feature = "xwayland")]
        if let Some(x11) = window.x11_surface() {
            // WM_STATE Iconic: the X client knows it is minimized.
            let _ = x11.set_mapped(false);
        }
        self.window_event(ede_protocol::events::WINDOW_MINIMIZED, window);
        true
    }

    /// Back from the taskbar, where it was. On the active workspace it maps
    /// again; on another it is parked there until that workspace shows (a
    /// `focus_window` switches to it). `true` = it was minimized.
    pub fn restore_window(&mut self, window: &Window) -> bool {
        if !window_state(window).minimized {
            return false;
        }
        // #AOS-15: with the windows it is a dialog of, and with the dialogs
        // that went along.
        for parent in self.ancestors(window) {
            self.bring_from_taskbar(&parent);
        }
        self.bring_from_taskbar(window);
        for dialog in self.dialogs_of(window) {
            if window_state(&dialog).minimized_along {
                self.bring_from_taskbar(&dialog);
            }
        }
        self.restack_dialogs();
        true
    }

    fn bring_from_taskbar(&mut self, window: &Window) {
        let mut st = window_state(window);
        if !st.minimized {
            return;
        }
        st.minimized = false;
        st.minimized_along = false;
        set_window_state(window, st);
        self.desk.minimized.retain(|w| w != window);
        #[cfg(feature = "xwayland")]
        if let Some(x11) = window.x11_surface() {
            let _ = x11.set_mapped(true);
        }
        if st.workspace != self.desk.workspaces.active {
            self.desk.workspaces.parked.push(window.clone());
        } else {
            self.map_parked(window, true);
        }
        self.window_event(ede_protocol::events::WINDOW_RESTORED, window);
    }

    /// A minimized window that closed.
    pub fn forget_minimized(&mut self, window: &Window) {
        self.desk.minimized.retain(|w| w != window);
    }
}

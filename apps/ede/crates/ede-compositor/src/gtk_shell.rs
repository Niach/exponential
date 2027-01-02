//! #AOS-28: `gtk_shell1`, for one thing: which edges of a window can be
//! resized. GTK 3 takes its tiled look back (square corners, no shadow) only
//! when it hears of an edge that is free again; without this a window tiled
//! once kept that look for good.
//!
//! GTK forgets the edges with every configure, so each one is preceded by
//! them: a toplevel of the person's is configured through [`Configure`].
//! Everything else GTK says here (its menus, modal windows, the bell, a wish
//! to come to the front) is heard and left: xdg-shell and xdg-activation
//! decide those.

use std::sync::Mutex;

use smithay::{
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
        wayland_server::{protocol::wl_surface::WlSurface, Client, DataInit, DisplayHandle, New, Resource, Weak},
    },
    wayland::{compositor::with_states, shell::xdg::ToplevelSurface, Dispatch2, GlobalDispatch2},
};

use crate::state::Ede;

#[allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables, non_upper_case_globals, non_snake_case, unused_imports, missing_docs, clippy::all)]
pub mod protocol {
    use smithay::reexports::wayland_server;
    use smithay::reexports::wayland_server::protocol::*;

    pub mod __interfaces {
        use smithay::reexports::wayland_server::backend as wayland_backend;
        use smithay::reexports::wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/gtk-shell.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocols/gtk-shell.xml");
}

use protocol::{
    gtk_shell1::{self, GtkShell1},
    gtk_surface1::{self, EdgeConstraint, GtkSurface1},
};

/// The one that brought the edges; later ones add wishes arcOS hears not.
const VERSION: u32 = 2;

pub struct GtkShellGlobal;
pub struct GtkShell;
pub struct GtkSurface;

/// A surface's `gtk_surface1`, the last one asked for.
#[derive(Default)]
struct Edges(Mutex<Option<Weak<GtkSurface1>>>);

impl GlobalDispatch2<GtkShell1, Ede> for GtkShellGlobal {
    fn bind(&self, _state: &mut Ede, _handle: &DisplayHandle, _client: &Client, resource: New<GtkShell1>, data_init: &mut DataInit<'_, Ede>) {
        data_init.init(resource, GtkShell);
    }

    fn can_view(&self, client: &Client) -> bool {
        crate::desk::on_person(client)
    }
}

impl Dispatch2<GtkShell1, Ede> for GtkShell {
    fn request(&self, _state: &mut Ede, _client: &Client, _resource: &GtkShell1, request: gtk_shell1::Request, _dhandle: &DisplayHandle, data_init: &mut DataInit<'_, Ede>) {
        if let gtk_shell1::Request::GetGtkSurface { gtk_surface, surface } = request {
            let made = data_init.init(gtk_surface, GtkSurface);
            with_states(&surface, |s| {
                s.data_map.insert_if_missing_threadsafe(Edges::default);
                *s.data_map.get::<Edges>().unwrap().0.lock().unwrap() = Some(made.downgrade());
            });
        }
    }
}

impl Dispatch2<GtkSurface1, Ede> for GtkSurface {
    fn request(&self, _state: &mut Ede, _client: &Client, _resource: &GtkSurface1, _request: gtk_surface1::Request, _dhandle: &DisplayHandle, _data_init: &mut DataInit<'_, Ede>) {}
}

/// The edges free to move in a window of these states: none of a maximized
/// or fullscreen one, of a tile those that touch nothing.
fn free_edges(has: impl Fn(State) -> bool) -> Vec<EdgeConstraint> {
    if has(State::Maximized) || has(State::Fullscreen) {
        return vec![];
    }
    [
        (State::TiledTop, EdgeConstraint::ResizableTop),
        (State::TiledRight, EdgeConstraint::ResizableRight),
        (State::TiledBottom, EdgeConstraint::ResizableBottom),
        (State::TiledLeft, EdgeConstraint::ResizableLeft),
    ]
    .into_iter()
    .filter_map(|(tiled, free)| (!has(tiled)).then_some(free))
    .collect()
}

fn send_edges(toplevel: &ToplevelSurface) {
    let Some(gtk) = of(toplevel.wl_surface()) else { return };
    let edges = toplevel.with_pending_state(|s| free_edges(|state| s.states.contains(state)));
    gtk.configure_edges(edges.into_iter().flat_map(|e| (e as u32).to_ne_bytes()).collect());
}

fn of(surface: &WlSurface) -> Option<GtkSurface1> {
    if !surface.is_alive() {
        return None;
    }
    with_states(surface, |s| s.data_map.get::<Edges>()?.0.lock().unwrap().as_ref()?.upgrade().ok())
}

/// How a toplevel is configured: with its edges first.
pub trait Configure {
    fn configure(&self);
    /// Only if something changed.
    fn configure_changed(&self);
}

impl Configure for ToplevelSurface {
    fn configure(&self) {
        send_edges(self);
        self.send_configure();
    }

    fn configure_changed(&self) {
        if self.has_pending_changes() {
            self.configure();
        }
    }
}

/// Announces `gtk_shell1` ([`Ede::new`]).
pub fn create_global(dh: &DisplayHandle) {
    dh.create_global::<Ede, GtkShell1, _>(VERSION, GtkShellGlobal);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_that_touch_nothing_are_free() {
        let edges = |states: &[State]| free_edges(|s| states.contains(&s)).into_iter().map(|e| e as u32).collect::<Vec<_>>();
        assert_eq!(edges(&[State::Activated]), [1, 2, 3, 4]);
        assert_eq!(edges(&[State::TiledLeft, State::TiledTop, State::TiledBottom]), [2]);
        assert!(edges(&[State::Maximized]).is_empty() && edges(&[State::Fullscreen]).is_empty());
    }
}

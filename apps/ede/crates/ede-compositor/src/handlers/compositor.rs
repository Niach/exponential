use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    reexports::wayland_server::{
        protocol::{wl_buffer, wl_surface::WlSurface},
        Client, Resource,
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{get_parent, is_sync_subsurface, with_surface_tree_upward, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes, TraversalAction},
        shm::{ShmHandler, ShmState},
    },
};

use super::{layer_shell, xdg_shell};
use crate::{
    grabs::resize,
    state::{ClientState, Ede},
};

impl CompositorHandler for Ede {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        #[cfg(feature = "xwayland")]
        if let Some(state) = super::xwayland::client_compositor_state(client) {
            return state;
        }
        &client.get_data::<ClientState>().expect("every other client is inserted with ClientState").compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        super::dmabuf::install_blockers(surface);
        crate::spaces::tag_surface(self, surface);
        // #EDE-162: a space's Wayland apps present at most once per tick.
        let space_client = self.display_handle.get_client(surface.id()).ok().and_then(|c| c.get_data::<ClientState>().map(|d| d.desk != crate::desk::DeskId::PERSON));
        if space_client == Some(true) {
            crate::spaces::frames::pace::install(surface);
        }
    }

    fn commit(&mut self, surface: &WlSurface) {
        // #EXP-2567: read before the buffer handler takes them. A commit
        // with nothing (a frame callback request alone, what gpui sends
        // every refresh while it draws nothing) never wakes a render.
        let content = carries_content(surface);
        on_commit_buffer_handler::<Self>(surface);
        if let Some(id) = crate::spaces::space_of_surface(surface) {
            return self.space_commit(id, surface);
        }
        if content {
            self.render_hint = true;
        }
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self.window_for_surface(&root) {
                window.on_commit();
            }
        }

        xdg_shell::handle_commit(self, surface);
        layer_shell::handle_commit(self, surface);
        let resized = resize::finishing(surface);
        resize::handle_commit(&mut self.desk.space, surface);
        // #EDE-352: a move's or resize's end is told: the shell's space view
        // follows its window's box.
        if let Some(window) = resized.then(|| self.window_for_surface(surface)).flatten() {
            self.window_event(ede_protocol::events::WINDOW_CHANGED, &window);
        }
    }
}

/// Whether this commit applies a buffer (new or removed) or damage
/// anywhere in `surface`'s tree (a sync subsurface's state lands with its
/// parent's commit).
fn carries_content(surface: &WlSurface) -> bool {
    if is_sync_subsurface(surface) {
        return false;
    }
    let content = std::cell::Cell::new(false);
    with_surface_tree_upward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| {
            if !content.get() {
                let mut attrs = states.cached_state.get::<SurfaceAttributes>();
                let current = attrs.current();
                content.set(current.buffer.is_some() || !current.damage.is_empty());
            }
        },
        |_, _, _| !content.get(),
    );
    content.get()
}

impl BufferHandler for Ede {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for Ede {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}


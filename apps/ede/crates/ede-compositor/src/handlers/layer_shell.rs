//! wlr-layer-shell: the panel, wallpaper, OSD and notifications of the
//! future `arcos-shell` are layer surfaces; exclusive zones shrink the work
//! area windows place and tile into.

use smithay::{
    desktop::{layer_map_for_output, LayerSurface, WindowSurfaceType},
    output::Output,
    reexports::wayland_server::{
        protocol::{wl_output, wl_surface::WlSurface},
        Resource,
    },
    utils::{IsAlive, Serial, SERIAL_COUNTER},
    wayland::{
        compositor::{get_parent, with_states},
        seat::WaylandFocus,
        shell::wlr_layer::{KeyboardInteractivity, Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState},
    },
};

use crate::{desk::DeskId, state::Ede};

/// The keyboard a layer surface holds (#EDE-71): an Exclusive one takes it
/// once, with its first buffer, and whatever had it before gets it back
/// when the layer closes.
#[derive(Default)]
struct LayerFocus {
    taken: std::sync::atomic::AtomicBool,
    previous: std::sync::Mutex<Option<WlSurface>>,
}

fn layer_focus(layer: &LayerSurface) -> &LayerFocus {
    layer.user_data().insert_if_missing_threadsafe(LayerFocus::default);
    layer.user_data().get::<LayerFocus>().unwrap()
}

fn asks_exclusive(layer: &LayerSurface) -> bool {
    layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive && matches!(layer.layer(), Layer::Top | Layer::Overlay)
}

/// An Exclusive top or overlay layer (a polkit, consent or share prompt)
/// that drew. #EDE-322 (PR C): only a client the compositor made (a
/// helper, a sealed prompt, a launch from the shell's menu) or the shell's
/// takes the keyboard so; anyone else's is OnDemand (a click gives it the
/// keyboard), so no program of the person's session can hold every key a
/// sealed prompt or the person types elsewhere.
fn shows_exclusive(layer: &LayerSurface) -> bool {
    asks_exclusive(layer)
        && crate::sealed::layer_origin(layer).made
        && smithay::backend::renderer::utils::with_renderer_surface_state(layer.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false)
}

/// A sealed prompt (#EDE-107): a top or overlay layer of
/// `arcos-sealed` (polkit, consent, share) that drew and takes the
/// keyboard, at once (Exclusive) or on a click (OnDemand: #EDE-143, a
/// polkit request from outside the person's session). It is the one layer
/// a fullscreen window does not hide: drawn above it, and the press on it
/// is its own.
pub(crate) fn is_sealed_prompt(layer: &LayerSurface) -> bool {
    crate::sealed::layer_origin(layer).sealed
        && matches!(layer.cached_state().keyboard_interactivity, KeyboardInteractivity::Exclusive | KeyboardInteractivity::OnDemand)
        && matches!(layer.layer(), Layer::Top | Layer::Overlay)
        && smithay::backend::renderer::utils::with_renderer_surface_state(layer.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false)
}

/// #EDE-225: what a fullscreen window does not hide: a sealed prompt
/// (above everything), and the shell's switcher, Expo, Scale and OSD
/// (Danny's pick; its toasts stay hidden) once they drew. Drawn above the
/// window at the refresh rate, and the press on them is theirs.
pub(crate) fn is_above_fullscreen(layer: &LayerSurface) -> bool {
    is_sealed_prompt(layer)
        || (crate::sealed::layer_origin(layer).shell_overlay
            && matches!(layer.layer(), Layer::Top | Layer::Overlay)
            && smithay::backend::renderer::utils::with_renderer_surface_state(layer.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false))
}

fn root_of(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

impl Ede {
    /// The layer surface `surface` (or the surface its subsurface hangs off) is.
    fn layer_for(&self, surface: &WlSurface) -> Option<LayerSurface> {
        let root = root_of(surface);
        self.desk.space.outputs().find_map(|o| {
            let map = layer_map_for_output(o);
            let layer = map.layer_for_surface(&root, WindowSurfaceType::TOPLEVEL).cloned();
            layer
        })
        // #EDE-322 (read): a sealed prompt whose output went away keeps the
        // keyboard and stays a prompt while it waits for another.
        .or_else(|| self.prompts.homeless.iter().find(|l| l.alive() && *l.wl_surface() == root).cloned())
    }

    /// The Exclusive prompt that holds the keyboard, if one does (#EDE-82:
    /// no window takes it then). A prompt's popup is the prompt's.
    pub(crate) fn exclusive_prompt(&self) -> Option<LayerSurface> {
        let focus = self.desk.seat.get_keyboard()?.current_focus().filter(|f| f.alive())?;
        let root = self.popups.find_popup(&focus).and_then(|p| smithay::desktop::find_popup_root_surface(&p).ok()).unwrap_or(focus);
        self.layer_for(&root).filter(shows_exclusive)
    }

    /// #EDE-322 (PR C): the sealed prompt that holds the keyboard (taken at
    /// once, or on the person's click), if one does.
    pub fn sealed_prompt_with_keyboard(&self) -> Option<LayerSurface> {
        let focus = self.desk.seat.get_keyboard()?.current_focus().filter(|f| f.alive())?;
        let root = self.popups.find_popup(&focus).and_then(|p| smithay::desktop::find_popup_root_surface(&p).ok()).unwrap_or(focus);
        self.layer_for(&root).filter(is_sealed_prompt)
    }

    /// The window that gets the keyboard back when that prompt closes.
    pub(crate) fn prompt_previous_window(&self) -> Option<smithay::desktop::Window> {
        let previous = layer_focus(&self.exclusive_prompt()?).previous.lock().unwrap().clone()?;
        self.desk.space.elements().find(|w| w.wl_surface().is_some_and(|s| *s == previous)).cloned()
    }

    /// The keyboard goes to `surface`; when it is a layer's, the layer
    /// remembers what had the keyboard and gives it back as it closes.
    pub(crate) fn focus_layer(&mut self, surface: WlSurface, serial: Serial) {
        let keyboard = self.desk.seat.get_keyboard().unwrap();
        if let Some(layer) = self.layer_for(&surface) {
            let previous = keyboard.current_focus().filter(|p| p.alive());
            let own = previous.as_ref().is_some_and(|p| self.layer_for(p).as_ref() == Some(&layer));
            if !own {
                *layer_focus(&layer).previous.lock().unwrap() = previous;
            }
        }
        keyboard.set_focus(self, Some(surface), serial);
    }

    /// Unlocked: the keyboard goes back to the topmost window, then to an
    /// Exclusive prompt that is open (it mapped behind the lock, or had the
    /// keyboard before it): what is typed next is the prompt's. `lock_pid`
    /// is the sealed lock client, whose own surface is about to close.
    pub(crate) fn focus_after_unlock(&mut self, lock_pid: Option<u32>) {
        let top = self.desk.space.elements().last().cloned();
        self.focus(DeskId::PERSON, top);
        let prompt = self.desk.space.outputs().find_map(|o| {
            let map = layer_map_for_output(o);
            let found = [Layer::Overlay, Layer::Top].into_iter().find_map(|on| map.layers_on(on).rev().find(|l| Some(crate::sealed::layer_origin(l).pid) != lock_pid && shows_exclusive(l)).cloned());
            found
        });
        // #EDE-322 (read): or one that waits for an output.
        let prompt = prompt.or_else(|| self.prompts.homeless.iter().find(|l| l.alive() && Some(crate::sealed::layer_origin(l).pid) != lock_pid && shows_exclusive(l)).cloned());
        if let Some(layer) = prompt {
            layer_focus(&layer).taken.store(true, std::sync::atomic::Ordering::Relaxed);
            self.focus_layer(layer.wl_surface().clone(), SERIAL_COUNTER.next_serial());
        }
    }

    /// A layer that held the keyboard closed: back to what had it before
    /// (a window, a shell surface), else to the topmost window.
    fn restore_focus_after_layer(&mut self, layer: &LayerSurface) {
        let previous = layer_focus(layer).previous.lock().unwrap().take();
        if self.is_locked() {
            return;
        }
        let keyboard = self.desk.seat.get_keyboard().unwrap();
        let held = keyboard.current_focus().is_some_and(|f| !f.alive() || root_of(&f) == *layer.wl_surface());
        if !held {
            return;
        }
        let previous = previous.filter(|p| p.alive());
        let window = previous.as_ref().and_then(|p| self.desk.space.elements().find(|w| w.wl_surface().is_some_and(|s| *s == *p)).cloned());
        match (window, previous) {
            (Some(window), _) => self.focus(DeskId::PERSON, Some(window)),
            (None, Some(surface)) if self.layer_takes_keyboard(&surface) => keyboard.set_focus(self, Some(surface), SERIAL_COUNTER.next_serial()),
            _ => {
                let top = self.desk.space.elements().last().cloned();
                self.focus(DeskId::PERSON, top);
            }
        }
    }
}

impl WlrLayerShellHandler for Ede {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(&mut self, surface: WlrLayerSurface, wl_output: Option<wl_output::WlOutput>, _layer: Layer, namespace: String) {
        let origin = crate::sealed::origin_of(self, surface.wl_surface(), &namespace);
        // #EDE-225: a shell overlay (Alt-Tab) that names no output opens
        // where the person works: the output of the focused window.
        let focused = || origin.shell_overlay.then(|| self.focused_window(DeskId::PERSON)).flatten().and_then(|w| crate::backend::primary_output(self, &w));
        // #AOS-34: a menu at a point stands on that point's display.
        let pointed = || {
            let at_point = origin.shell && ede_protocol::AT_POINT_NAMESPACES.contains(&namespace.as_str());
            at_point.then_some(self.menu_point).flatten().and_then(|p| self.desk.space.output_under(p.to_f64()).next().cloned())
        };
        let named = wl_output.as_ref().and_then(Output::from_resource).or_else(pointed).or_else(focused);
        let on_primary = named.is_none();
        // #EDE-318: one that names none (the taskbar) is the primary output's.
        let Some(output) = named.or_else(|| self.primary_output()) else {
            // No output yet: nothing can show it.
            surface.send_close();
            return;
        };
        let layer = LayerSurface::new(surface, namespace);
        layer.user_data().insert_if_missing(|| origin);
        if on_primary {
            layer.user_data().insert_if_missing(|| crate::outputs::OnPrimary);
        }
        // #EDE-250: its output's scale. Its wp_fractional_scale came before
        // the layer surface (gpui asks first), when it was on no output yet.
        crate::outputs::set_surface_scale(layer.wl_surface(), output.current_scale().fractional_scale());
        let mut map = layer_map_for_output(&output);
        if let Err(e) = map.map_layer(&layer) {
            tracing::warn!("layer surface refused: {e}");
        }
        drop(map);
        if matches!(&self.lock, crate::lock::LockState::Sealed(s) if s.pid == origin.pid) {
            self.focus_sealed_lock();
        }
    }

    /// #EDE-252: a layer surface's popup (`get_popup`: the panel's menus,
    /// previews, the start menu) is placed now that it has its parent: kept on
    /// the panel's output (xdg-shell's `new_popup` came before, parentless).
    fn new_popup(&mut self, parent: WlrLayerSurface, popup: smithay::wayland::shell::xdg::PopupSurface) {
        let _ = parent;
        self.unconstrain_layer_popup(&popup);
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let found = self.desk.space.outputs().find_map(|o| {
            let map = layer_map_for_output(o);
            let layer = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            layer.map(|l| (o.clone(), l))
        });
        if let Some((output, layer)) = found {
            let mut map = layer_map_for_output(&output);
            let zone = map.non_exclusive_zone();
            map.unmap_layer(&layer);
            let zone_changed = map.non_exclusive_zone() != zone;
            drop(map);
            if zone_changed {
                self.refit_tiles(&output);
            }
            self.restore_focus_after_layer(&layer);
            // #EDE-266: a space driven through this layer lets the person's hand go.
            self.space_view_layer_gone();
        } else if let Some(i) = self.prompts.homeless.iter().position(|l| l.layer_surface() == &surface) {
            // #EDE-322: a prompt that waited for an output closed.
            let layer = self.prompts.homeless.remove(i);
            self.restore_focus_after_layer(&layer);
        } else {
            self.homeless_layers.retain(|l| l.layer_surface() != &surface);
        }
    }
}

pub fn handle_commit(state: &mut Ede, surface: &WlSurface) {
    let Some(output) = state
        .desk.space
        .outputs()
        .find(|o| layer_map_for_output(o).layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some())
        .cloned()
    else {
        return;
    };
    let initial_configure_sent =
        with_states(surface, |states| states.data_map.get::<LayerSurfaceData>().unwrap().lock().unwrap().initial_configure_sent);
    let mut map = layer_map_for_output(&output);
    // Arrange first so the initial configure carries the size the client asked for.
    let zone = map.non_exclusive_zone();
    map.arrange();
    let zone_changed = map.non_exclusive_zone() != zone;
    if !initial_configure_sent {
        if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL) {
            layer.layer_surface().send_configure();
        }
    }
    // An Exclusive top or overlay surface (a polkit, consent or share
    // prompt) takes the keyboard as it shows: what is typed right away is
    // never the window's behind it. The lock keeps its own focus: a prompt
    // that maps behind it takes the keyboard at unlock.
    let layer = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).cloned();
    drop(map);
    // #EDE-139: a panel's exclusive zone came or changed (the taskbar can
    // map after a window maximized at login, or come back after a shell
    // restart): the tiled windows fill the new work area.
    if zone_changed {
        state.refit_tiles(&output);
    }
    let Some(layer) = layer else { return };
    if asks_exclusive(&layer) && !crate::sealed::layer_origin(&layer).made {
        if let Ok(client) = state.display_handle.get_client(surface.id()) {
            if client.get_data::<crate::state::ClientState>().is_some_and(|c| c.exclusive_downgraded.set(()).is_ok()) {
                tracing::info!(pid = crate::sealed::layer_origin(&layer).pid, namespace = layer.namespace(), "an Exclusive layer of a client the compositor did not make: it takes the keyboard on a click (OnDemand)");
            }
        }
    }
    // #EDE-316 / #EDE-366: a sealed prompt drops what holds the pointer
    // (a game's lock or confinement, the fullscreen rule), keyboard or not.
    if crate::sealed::layer_origin(&layer).sealed {
        state.pointer_keep_refresh();
    }
    if !shows_exclusive(&layer) {
        return;
    }
    if state.is_locked() {
        if state.is_lock_surface(surface) {
            layer_focus(&layer).taken.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    } else if !layer_focus(&layer).taken.swap(true, std::sync::atomic::Ordering::Relaxed) {
        state.focus_layer(surface.clone(), SERIAL_COUNTER.next_serial());
    }
}

//! A minimal Wayland client for the headless tests: xdg toplevels and layer
//! surfaces filled with one solid colour from a wl_shm buffer.

#![allow(dead_code)]

pub mod a11y;
pub mod exec;
pub mod prompt;
pub mod space;

use std::{io::Write, os::fd::AsFd, os::unix::net::UnixStream};

use wayland_client::{
    delegate_noop,
    protocol::{wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_subcompositor, wl_subsurface, wl_surface},
    Connection, Dispatch, EventQueue, QueueHandle, WEnum,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1, zwp_virtual_keyboard_v1};
use wayland_protocols::xdg::decoration::zv1::client::{zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1};
use wayland_protocols::{
    ext::idle_notify::v1::client::{ext_idle_notification_v1, ext_idle_notifier_v1},
    ext::session_lock::v1::client::{ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1},
    wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    wp::presentation_time::client::{wp_presentation, wp_presentation_feedback},
    wp::primary_selection::zv1::client::{zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1, zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1},
    wp::idle_inhibit::zv1::client::{zwp_idle_inhibit_manager_v1, zwp_idle_inhibitor_v1},
    xdg::foreign::zv1::client::{zxdg_exported_v1, zxdg_exporter_v1, zxdg_imported_v1, zxdg_importer_v1},
    xdg::foreign::zv2::client::{zxdg_exported_v2, zxdg_exporter_v2, zxdg_imported_v2, zxdg_importer_v2},
    xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base},
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

/// #EXP-2041: `exponential_popup_namespace_v1`, the client side (gpui's in
/// the shell), from ede-protocol's XML.
#[allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables, non_upper_case_globals, non_snake_case, unused_imports, missing_docs, clippy::all)]
pub mod popup_namespace {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../../desktop/crates/ede-protocol/protocols/exponential-popup-namespace-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../../../desktop/crates/ede-protocol/protocols/exponential-popup-namespace-v1.xml");
}
use popup_namespace::exponential_popup_namespace_v1::ExponentialPopupNamespaceV1;

/// #AOS-28: GTK's own extension, the client side.
#[allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables, non_upper_case_globals, non_snake_case, unused_imports, missing_docs, clippy::all)]
pub mod gtk_shell {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../ede-compositor/protocols/gtk-shell.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../ede-compositor/protocols/gtk-shell.xml");
}
use gtk_shell::{gtk_shell1::GtkShell1, gtk_surface1::{self, GtkSurface1}};

#[derive(Default)]
pub struct Client {
    pub compositor: Option<wl_compositor::WlCompositor>,
    pub subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    pub shm: Option<wl_shm::WlShm>,
    pub wm_base: Option<xdg_wm_base::XdgWmBase>,
    pub layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    /// #EXP-2041: the popup namespace global (the person's clients only).
    pub popup_namespace: Option<ExponentialPopupNamespaceV1>,
    pub gtk_shell: Option<GtkShell1>,
    /// Each `configure_edges`, and how many toplevel configures came before it.
    pub gtk_edges: Vec<(Vec<u32>, u32)>,
    /// #AOS-15: `xdg_foreign` 1 and 2, the last handle each exported window
    /// got, and how many imported ones were `destroyed`.
    pub exporter_v1: Option<zxdg_exporter_v1::ZxdgExporterV1>,
    pub importer_v1: Option<zxdg_importer_v1::ZxdgImporterV1>,
    pub exporter_v2: Option<zxdg_exporter_v2::ZxdgExporterV2>,
    pub importer_v2: Option<zxdg_importer_v2::ZxdgImporterV2>,
    pub foreign_handle: Option<String>,
    pub foreign_gone: usize,
    pub outputs: Vec<wl_output::WlOutput>,
    /// The name and the current mode each bound wl_output announced.
    pub output_names: Vec<String>,
    pub output_modes: Vec<(i32, i32)>,
    /// #EDE-250: each wl_output's `geometry` position and `scale`, as sent.
    pub output_positions: Vec<(i32, i32)>,
    pub output_scales: Vec<i32>,
    pub toplevels: Vec<ToplevelState>,
    pub layers: Vec<LayerState>,
    pub lock_manager: Option<ext_session_lock_manager_v1::ExtSessionLockManagerV1>,
    pub idle_inhibit_manager: Option<zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1>,
    pub seat: Option<wl_seat::WlSeat>,
    /// The name each bound wl_seat announced.
    pub seat_names: Vec<String>,
    pub decoration_manager: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    /// The decoration mode the compositor configured per toplevel index.
    pub decoration_modes: std::collections::HashMap<usize, u32>,
    /// Every global the compositor advertised.
    pub globals: Vec<String>,
    /// Their registry names, and the names it took back (`global_remove`).
    pub global_names: Vec<u32>,
    pub removed: Vec<u32>,
    /// `locked` / `finished` on our lock object.
    pub locked: bool,
    pub finished: bool,
    pub lock_surfaces: Vec<LayerState>,
    /// The surface our keyboard is on, and the keys it received (evdev codes).
    pub keyboard_focus: Option<wl_surface::WlSurface>,
    pub keys: Vec<u32>,
    /// The serial of the last key press (what gpui hands `set_selection`).
    pub key_serial: Option<u32>,
    /// The keys it was told were let go, and how often it was sent a keymap.
    pub key_releases: Vec<u32>,
    pub keymaps: u32,
    /// The depressed modifiers of every `modifiers` event (Shift = 1).
    pub modifiers: Vec<u32>,
    /// What our pointer heard: enters, motions, and each button with its state.
    pub pointer_enters: u32,
    pub pointer_motions: u32,
    pub buttons: Vec<(u32, bool)>,
    /// Every scroll it heard (#EDE-140): each `axis` (0 = vertical, 1 =
    /// horizontal) with its value, each `axis_discrete` with its steps.
    pub axes: Vec<(u32, f64)>,
    pub axis_steps: Vec<(u32, i32)>,
    /// #EDE-311: every scroll event and `frame`, in wire order (see
    /// [`Session::connect_seat`] for a seat new enough to hear value120).
    pub scroll_log: Vec<String>,
    /// The wl_seat version to bind (0 = 7).
    pub seat_version: u32,
    pub idle_notifier: Option<ext_idle_notifier_v1::ExtIdleNotifierV1>,
    /// `idled` and `resumed` on our idle notifications.
    pub idled: u32,
    pub resumed: u32,
    /// The keymap the compositor sent (format, fd, size), for a virtual
    /// keyboard to upload.
    pub keymap: Option<(u32, std::os::fd::OwnedFd, u32)>,
    /// #EDE-85: what each pressed key typed under the keymap the client
    /// held at that moment (keysyms), the keymap's text, and the last
    /// `modifiers` (depressed, latched, locked, group).
    pub typed: Vec<u32>,
    pub keymap_text: Option<String>,
    pub mods: (u32, u32, u32, u32),
    pub virtual_keyboard_manager: Option<zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1>,
    /// The serial of the last button press our pointer received (what a
    /// client-side title bar hands back with `move` and `resize`).
    pub press_serial: Option<u32>,
    /// Where the pointer is on the surface under it (enter, motion) and
    /// where it was at the last button press, surface-local.
    pub pointer_at: Option<(f64, f64)>,
    pub press_at: Option<(f64, f64)>,
    pub data_device_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    /// Every offer the data device announced, with its types.
    pub offers: Vec<(wl_data_offer::WlDataOffer, Vec<String>)>,
    /// How often a drag entered one of our surfaces.
    pub drag_enters: u32,
    /// What a drop would do, as last told ([`wl_data_offer::Event::Action`]).
    pub drop_action: Option<wl_data_device_manager::DndAction>,
    pub source_actions: Option<wl_data_device_manager::DndAction>,
    /// The offer the data device last named the selection (`None` = cleared).
    pub selection: Option<wl_data_offer::WlDataOffer>,
    /// What our own source serves per type; a type missing here is never
    /// answered (a hung client: its fd is kept open in `held`).
    pub source_data: Vec<(String, Vec<u8>)>,
    pub held: Vec<std::os::fd::OwnedFd>,
    /// #EDE-315: every type the compositor asked this client's source for.
    pub sent: Vec<String>,
    pub source_cancelled: bool,
    /// #EDE-365: the primary selection's manager, its offers, the offer it
    /// names now, and what our own primary source serves.
    pub primary_manager: Option<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1>,
    pub primary_offers: Vec<(zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, Vec<String>)>,
    pub primary: Option<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1>,
    pub primary_source_data: Vec<(String, Vec<u8>)>,
    pub fractional_scale_manager: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    /// Every preferred scale a surface of ours was told, in 120ths.
    pub preferred_scales: Vec<u32>,
    /// Every popup configure: x, y (in its parent's geometry), width, height.
    pub popup_configures: Vec<(i32, i32, i32, i32)>,
    /// Frame callbacks received through [`Session::count_frames`].
    pub frames: u32,
    /// The callback [`Session::count_frames`] waits on (another surface's
    /// earlier one is not counted).
    pub frame_pending: Option<wl_callback::WlCallback>,
    /// #EXP-2568: wp_presentation, and what [`Session::draw_paced`] heard,
    /// in the order it arrived.
    pub presentation: Option<wp_presentation::WpPresentation>,
    pub paced: Vec<Paced>,
}

/// One event of a [`Session::draw_paced`] frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paced {
    /// wp_presentation_feedback `presented`: CLOCK_MONOTONIC ns, refresh ns, seq.
    Presented { at_ns: u64, refresh_ns: u32, seq: u64 },
    Discarded,
    /// The frame callback.
    Done,
}

/// A frame callback [`Session::draw_paced`] asked for.
pub struct PacedFrame;

#[derive(Default, Debug, Clone)]
pub struct ToplevelState {
    /// The last configure's size (0 = client's choice) and states.
    pub size: (i32, i32),
    pub states: Vec<xdg_toplevel::State>,
    pub pending_serial: Option<u32>,
    pub configures: u32,
    pub closed: bool,
}

#[derive(Default, Debug, Clone)]
pub struct LayerState {
    pub size: (u32, u32),
    pub pending_serial: Option<u32>,
}

pub struct Toplevel {
    pub index: usize,
    pub surface: wl_surface::WlSurface,
    pub xdg_surface: xdg_surface::XdgSurface,
    pub toplevel: xdg_toplevel::XdgToplevel,
}

pub struct Layer {
    pub index: usize,
    pub surface: wl_surface::WlSurface,
    pub layer: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
}

pub struct Popup {
    pub surface: wl_surface::WlSurface,
    pub xdg_surface: xdg_surface::XdgSurface,
    pub popup: xdg_popup::XdgPopup,
}

pub struct LockSurface {
    pub index: usize,
    pub surface: wl_surface::WlSurface,
    pub lock_surface: ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
}

pub struct Session {
    pub conn: Connection,
    pub queue: EventQueue<Client>,
    pub qh: QueueHandle<Client>,
    pub state: Client,
}

impl Session {
    pub fn connect(stream: UnixStream) -> Self {
        Self::connect_seat(stream, 0)
    }

    /// [`Session::connect`] binding wl_seat at `seat_version` (0 = 7).
    pub fn connect_seat(stream: UnixStream, seat_version: u32) -> Self {
        let conn = Connection::from_socket(stream).expect("connect");
        let queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut s = Self { conn, queue, qh, state: Client { seat_version, ..Client::default() } };
        s.roundtrip();
        s.roundtrip();
        assert!(s.state.compositor.is_some() && s.state.shm.is_some() && s.state.wm_base.is_some(), "core globals advertised");
        s
    }

    pub fn roundtrip(&mut self) {
        self.queue.roundtrip(&mut self.state).expect("roundtrip");
    }

    /// Asks for a server-side frame on `t` (xdg-decoration, #EDE-16);
    /// `None` = ask the compositor to decide.
    pub fn decorate(&mut self, t: &Toplevel, mode: Option<zxdg_toplevel_decoration_v1::Mode>) -> zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1 {
        let manager = self.state.decoration_manager.as_ref().expect("xdg-decoration advertised");
        let decoration = manager.get_toplevel_decoration(&t.toplevel, &self.qh, t.index);
        match mode {
            Some(m) => decoration.set_mode(m),
            None => decoration.unset_mode(),
        }
        t.surface.commit();
        self.roundtrip();
        decoration
    }

    pub fn toplevel(&mut self, title: &str) -> Toplevel {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.toplevels.len();
        self.state.toplevels.push(ToplevelState::default());
        let xdg_surface = self.state.wm_base.as_ref().unwrap().get_xdg_surface(&surface, &self.qh, index);
        let toplevel = xdg_surface.get_toplevel(&self.qh, index);
        toplevel.set_title(title.into());
        surface.commit();
        self.roundtrip();
        Toplevel { index, surface, xdg_surface, toplevel }
    }

    /// A toplevel with an app id, set before its first commit.
    #[allow(dead_code)]
    pub fn toplevel_with_app_id(&mut self, title: &str, app_id: &str) -> Toplevel {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.toplevels.len();
        self.state.toplevels.push(ToplevelState::default());
        let xdg_surface = self.state.wm_base.as_ref().unwrap().get_xdg_surface(&surface, &self.qh, index);
        let toplevel = xdg_surface.get_toplevel(&self.qh, index);
        toplevel.set_title(title.into());
        toplevel.set_app_id(app_id.into());
        surface.commit();
        self.roundtrip();
        Toplevel { index, surface, xdg_surface, toplevel }
    }

    /// A toplevel that names `parent` before its first commit (a dialog).
    pub fn child_toplevel(&mut self, parent: &Toplevel, title: &str) -> Toplevel {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.toplevels.len();
        self.state.toplevels.push(ToplevelState::default());
        let xdg_surface = self.state.wm_base.as_ref().unwrap().get_xdg_surface(&surface, &self.qh, index);
        let toplevel = xdg_surface.get_toplevel(&self.qh, index);
        toplevel.set_parent(Some(&parent.toplevel));
        toplevel.set_title(title.into());
        surface.commit();
        self.roundtrip();
        Toplevel { index, surface, xdg_surface, toplevel }
    }

    /// Acks the last configure and commits a `w`×`h` buffer of `argb`.
    pub fn draw(&mut self, t: &Toplevel, w: i32, h: i32, argb: u32) {
        self.draw_with(t, w, h, |_, _| argb);
    }

    /// [`Session::draw`] with the pixel at (x, y) from `argb`.
    pub fn draw_with(&mut self, t: &Toplevel, w: i32, h: i32, argb: impl Fn(i32, i32) -> u32) {
        if let Some(serial) = self.state.toplevels[t.index].pending_serial.take() {
            t.xdg_surface.ack_configure(serial);
        }
        let buffer = self.buffer_with(w, h, argb);
        t.surface.attach(Some(&buffer), 0, 0);
        t.surface.damage_buffer(0, 0, w, h);
        t.surface.commit();
        self.roundtrip();
    }

    /// As GTK does for each of its windows.
    pub fn gtk_surface(&mut self, t: &Toplevel) -> GtkSurface1 {
        let gtk = self.state.gtk_shell.as_ref().expect("gtk_shell1 advertised").get_gtk_surface(&t.surface, &self.qh, t.index);
        self.roundtrip();
        gtk
    }

    /// Draws at the size the compositor last asked for (falls back to `w`×`h`).
    pub fn draw_configured(&mut self, t: &Toplevel, w: i32, h: i32, argb: u32) {
        let (cw, ch) = self.state.toplevels[t.index].size;
        let (w, h) = if cw > 0 && ch > 0 { (cw, ch) } else { (w, h) };
        self.draw(t, w, h, argb);
    }

    pub fn layer(&mut self, namespace: &str, anchor: zwlr_layer_surface_v1::Anchor, size: (u32, u32), exclusive: i32) -> Layer {
        self.layer_on(namespace, None, anchor, size, exclusive)
    }

    /// [`Self::layer`] on the output `output` (`None` = the compositor picks).
    pub fn layer_on(&mut self, namespace: &str, output: Option<&wl_output::WlOutput>, anchor: zwlr_layer_surface_v1::Anchor, size: (u32, u32), exclusive: i32) -> Layer {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.layers.len();
        self.state.layers.push(LayerState::default());
        let layer = self.state.layer_shell.as_ref().expect("layer shell advertised").get_layer_surface(
            &surface,
            output,
            zwlr_layer_shell_v1::Layer::Top,
            namespace.into(),
            &self.qh,
            index,
        );
        layer.set_anchor(anchor);
        layer.set_size(size.0, size.1);
        layer.set_exclusive_zone(exclusive);
        surface.commit();
        self.roundtrip();
        Layer { index, surface, layer }
    }

    /// A layer surface on `on` with no anchors (the compositor centres it)
    /// and the keyboard interactivity a prompt or a shell surface asks for.
    pub fn keyboard_layer(&mut self, namespace: &str, on: zwlr_layer_shell_v1::Layer, size: (u32, u32), keyboard: zwlr_layer_surface_v1::KeyboardInteractivity) -> Layer {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.layers.len();
        self.state.layers.push(LayerState::default());
        let layer = self.state.layer_shell.as_ref().expect("layer shell advertised").get_layer_surface(&surface, None, on, namespace.into(), &self.qh, index);
        layer.set_size(size.0, size.1);
        layer.set_keyboard_interactivity(keyboard);
        surface.commit();
        self.roundtrip();
        Layer { index, surface, layer }
    }

    /// A drawn `w`×`h` `xdg_popup` under the layer surface `l` (the shell's
    /// start menu under its taskbar); `grab` = it asks for the grab, that
    /// is for the keyboard (#EDE-86).
    pub fn layer_popup(&mut self, l: &Layer, size: (i32, i32), grab: bool, argb: u32) -> Popup {
        self.named_layer_popup(l, (0, 0), size, grab, argb, None)
    }

    /// [`Self::layer_popup`] anchored at `at` of the layer (its top-left
    /// corner there: anchor and gravity bottom right of a 1×1 rect), named
    /// `namespace` before its first commit through
    /// `exponential_popup_namespace_v1`, as gpui names the shell's (#EXP-2041).
    pub fn named_layer_popup(&mut self, l: &Layer, at: (i32, i32), (w, h): (i32, i32), grab: bool, argb: u32, namespace: Option<&str>) -> Popup {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.toplevels.len();
        self.state.toplevels.push(ToplevelState::default());
        let wm_base = self.state.wm_base.clone().unwrap();
        let xdg_surface = wm_base.get_xdg_surface(&surface, &self.qh, index);
        let positioner = wm_base.create_positioner(&self.qh, ());
        positioner.set_size(w, h);
        positioner.set_anchor_rect(at.0, at.1, 1, 1);
        if at != (0, 0) {
            positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
            positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        }
        let popup = xdg_surface.get_popup(None, &positioner, &self.qh, ());
        l.layer.get_popup(&popup);
        positioner.destroy();
        if let Some(namespace) = namespace {
            self.state.popup_namespace.as_ref().expect("the popup namespace global advertised").set_namespace(&surface, namespace.into());
        }
        if grab {
            // No press to name: a hotkey opened it.
            popup.grab(self.state.seat.as_ref().expect("seat advertised"), 0);
        }
        surface.commit();
        self.roundtrip();
        if let Some(serial) = self.state.toplevels[index].pending_serial.take() {
            xdg_surface.ack_configure(serial);
        }
        let buffer = self.buffer(w, h, argb);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w, h);
        surface.commit();
        self.roundtrip();
        Popup { surface, xdg_surface, popup }
    }

    pub fn close_popup(&mut self, p: Popup) {
        p.popup.destroy();
        p.xdg_surface.destroy();
        p.surface.destroy();
        self.roundtrip();
    }

    /// Frame callbacks `surface` gets during `period`, asked for again after
    /// each one like a client that animates (#EDE-100).
    pub fn count_frames(&mut self, surface: &wl_surface::WlSurface, period: std::time::Duration) -> u32 {
        let (start, until) = (self.state.frames, std::time::Instant::now() + period);
        self.state.frame_pending = None;
        while std::time::Instant::now() < until {
            if self.state.frame_pending.is_none() {
                self.state.frame_pending = Some(surface.frame(&self.qh, ()));
                surface.commit();
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
            self.roundtrip();
        }
        self.state.frames - start
    }

    /// An empty input region: no pointer event reaches `surface`, what is
    /// under it gets them (#EXP-1912: the computer-use banner).
    pub fn no_input(&mut self, surface: &wl_surface::WlSurface) {
        self.input_region(surface, None);
    }

    /// The input region of `surface` is `rect` (x, y, w, h) alone (#EXP-1912:
    /// the call pill inside its layer surface); `None` = empty.
    pub fn input_region(&mut self, surface: &wl_surface::WlSurface, rect: Option<(i32, i32, i32, i32)>) {
        let region = self.state.compositor.as_ref().unwrap().create_region(&self.qh, ());
        if let Some((x, y, w, h)) = rect {
            region.add(x, y, w, h);
        }
        surface.set_input_region(Some(&region));
        region.destroy();
        surface.commit();
        self.roundtrip();
    }

    pub fn draw_layer(&mut self, l: &Layer, argb: u32) {
        let st = self.state.layers[l.index].clone();
        if let Some(serial) = st.pending_serial {
            l.layer.ack_configure(serial);
        }
        let (w, h) = (st.size.0 as i32, st.size.1 as i32);
        let buffer = self.buffer(w, h, argb);
        l.surface.attach(Some(&buffer), 0, 0);
        l.surface.damage_buffer(0, 0, w, h);
        l.surface.commit();
        self.roundtrip();
    }

    /// The placeholder lock screen: `ext_session_lock_manager_v1.lock`.
    pub fn lock(&mut self) -> ext_session_lock_v1::ExtSessionLockV1 {
        let lock = self.state.lock_manager.as_ref().expect("session lock advertised").lock(&self.qh, ());
        self.roundtrip();
        lock
    }

    /// One lock surface per output we know of.
    pub fn lock_surfaces(&mut self, lock: &ext_session_lock_v1::ExtSessionLockV1) -> Vec<LockSurface> {
        let outputs = self.state.outputs.clone();
        let made = outputs
            .iter()
            .map(|output| {
                let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
                let index = self.state.lock_surfaces.len();
                self.state.lock_surfaces.push(LayerState::default());
                let lock_surface = lock.get_lock_surface(&surface, output, &self.qh, index);
                LockSurface { index, surface, lock_surface }
            })
            .collect();
        self.roundtrip();
        made
    }

    /// Acks the configure and fills the lock surface with `argb`.
    pub fn draw_lock(&mut self, l: &LockSurface, argb: u32) {
        let st = self.state.lock_surfaces[l.index].clone();
        if let Some(serial) = st.pending_serial {
            l.lock_surface.ack_configure(serial);
        }
        let (w, h) = (st.size.0 as i32, st.size.1 as i32);
        let buffer = self.buffer(w, h, argb);
        l.surface.attach(Some(&buffer), 0, 0);
        l.surface.damage_buffer(0, 0, w, h);
        l.surface.commit();
        self.roundtrip();
    }

    /// Binds the seat's keyboard so `keyboard_focus` and `keys` fill in.
    pub fn keyboard(&mut self) -> wl_keyboard::WlKeyboard {
        let keyboard = self.state.seat.as_ref().expect("seat advertised").get_keyboard(&self.qh, ());
        self.roundtrip();
        keyboard
    }

    /// Binds the seat's pointer so `press_serial` fills in.
    pub fn pointer(&mut self) -> wl_pointer::WlPointer {
        let pointer = self.state.seat.as_ref().expect("seat advertised").get_pointer(&self.qh, ());
        self.roundtrip();
        pointer
    }

    /// A virtual keyboard with the seat's keymap (call [`Session::keyboard`] first).
    pub fn virtual_keyboard(&mut self) -> zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 {
        let seat = self.state.seat.clone().expect("seat advertised");
        let vk = self.state.virtual_keyboard_manager.as_ref().expect("virtual keyboard advertised").create_virtual_keyboard(&seat, &self.qh, ());
        let (format, fd, size) = self.state.keymap.as_ref().expect("keymap received");
        vk.keymap(*format, fd.as_fd(), *size);
        self.roundtrip();
        vk
    }

    pub fn inhibit_idle(&mut self, surface: &wl_surface::WlSurface) -> zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1 {
        let inhibitor = self.state.idle_inhibit_manager.as_ref().expect("idle inhibit advertised").create_inhibitor(surface, &self.qh, ());
        self.roundtrip();
        inhibitor
    }

    /// Like [`Session::draw`], with `rect` (x, y, w, h, buffer pixels) in
    /// `fg`: a button on its window.
    pub fn draw_with_rect(&mut self, t: &Toplevel, (w, h): (i32, i32), bg: u32, rect: (i32, i32, i32, i32), fg: u32) {
        if let Some(serial) = self.state.toplevels[t.index].pending_serial.take() {
            t.xdg_surface.ack_configure(serial);
        }
        let buffer = self.buffer_with(w, h, |x, y| if (rect.0..rect.0 + rect.2).contains(&x) && (rect.1..rect.1 + rect.3).contains(&y) { fg } else { bg });
        t.surface.attach(Some(&buffer), 0, 0);
        t.surface.damage_buffer(0, 0, w, h);
        t.surface.commit();
        self.roundtrip();
    }

    fn buffer(&mut self, w: i32, h: i32, argb: u32) -> wl_buffer::WlBuffer {
        self.buffer_with(w, h, |_, _| argb)
    }

    fn buffer_with(&mut self, w: i32, h: i32, argb: impl Fn(i32, i32) -> u32) -> wl_buffer::WlBuffer {
        let mut file = tempfile::tempfile().expect("shm file");
        let bytes: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| argb(x, y).to_le_bytes()).collect();
        file.write_all(&bytes).unwrap();
        let pool = self.state.shm.as_ref().unwrap().create_pool(file.as_fd(), w * h * 4, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        pool.destroy();
        buffer
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::GlobalRemove { name } = event {
            state.removed.push(name);
        }
        if let wl_registry::Event::Global { name, interface, version } = event {
            state.globals.push(interface.clone());
            state.global_names.push(name);
            match interface.as_str() {
                "ext_session_lock_manager_v1" => state.lock_manager = Some(registry.bind(name, 1, qh, ())),
                "zwp_idle_inhibit_manager_v1" => state.idle_inhibit_manager = Some(registry.bind(name, 1, qh, ())),
                "zwp_virtual_keyboard_manager_v1" => state.virtual_keyboard_manager = Some(registry.bind(name, 1, qh, ())),
                "ext_idle_notifier_v1" => state.idle_notifier = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, version.min(if state.seat_version == 0 { 7 } else { state.seat_version }), qh, ())),
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(5), qh, ())),
                "wl_subcompositor" => state.subcompositor = Some(registry.bind(name, 1, qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "xdg_wm_base" => state.wm_base = Some(registry.bind(name, version.min(5), qh, ())),
                "zwlr_layer_shell_v1" => state.layer_shell = Some(registry.bind(name, version.min(4), qh, ())),
                "exponential_popup_namespace_v1" => state.popup_namespace = Some(registry.bind(name, 1, qh, ())),
                "gtk_shell1" => state.gtk_shell = Some(registry.bind(name, 2, qh, ())),
                "zxdg_exporter_v1" => state.exporter_v1 = Some(registry.bind(name, 1, qh, ())),
                "zxdg_importer_v1" => state.importer_v1 = Some(registry.bind(name, 1, qh, ())),
                "zxdg_exporter_v2" => state.exporter_v2 = Some(registry.bind(name, 1, qh, ())),
                "zxdg_importer_v2" => state.importer_v2 = Some(registry.bind(name, 1, qh, ())),
                "wl_output" => state.outputs.push(registry.bind(name, version.min(4), qh, ())),
                "wl_data_device_manager" => state.data_device_manager = Some(registry.bind(name, version.min(3), qh, ())),
                "zwp_primary_selection_device_manager_v1" => state.primary_manager = Some(registry.bind(name, 1, qh, ())),
                "zxdg_decoration_manager_v1" => state.decoration_manager = Some(registry.bind(name, 1, qh, ())),
                "wp_fractional_scale_manager_v1" => state.fractional_scale_manager = Some(registry.bind(name, 1, qh, ())),
                "wp_presentation" => state.presentation = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, ()> for Client {
    fn event(_: &mut Self, _: &zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, _: zxdg_decoration_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, usize> for Client {
    fn event(state: &mut Self, _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, event: zxdg_toplevel_decoration_v1::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            if let wayland_client::WEnum::Value(m) = mode {
                state.decoration_modes.insert(*index, m as u32);
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
    fn event(_: &mut Self, wm_base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, usize> for Client {
    fn event(state: &mut Self, _: &xdg_surface::XdgSurface, event: xdg_surface::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            let t = &mut state.toplevels[*index];
            t.pending_serial = Some(serial);
            t.configures += 1;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for Client {
    fn event(state: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let t = &mut state.toplevels[*index];
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                t.size = (width, height);
                t.states = states
                    .chunks_exact(4)
                    .filter_map(|c| xdg_toplevel::State::try_from(u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).ok())
                    .collect();
            }
            xdg_toplevel::Event::Close => t.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, usize> for Client {
    fn event(
        state: &mut Self,
        _: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, width, height } = event {
            let l = &mut state.layers[*index];
            l.pending_serial = Some(serial);
            l.size = (width, height);
        }
    }
}

impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for Client {
    fn event(state: &mut Self, _: &ext_session_lock_v1::ExtSessionLockV1, event: ext_session_lock_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_session_lock_v1::Event::Locked => state.locked = true,
            ext_session_lock_v1::Event::Finished => state.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, usize> for Client {
    fn event(
        state: &mut Self,
        _: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = event {
            let l = &mut state.lock_surfaces[*index];
            l.pending_serial = Some(serial);
            l.size = (width, height);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Client {
    fn event(state: &mut Self, _: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_seat::Event::Name { name } = event {
            state.seat_names.push(name);
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for Client {
    fn event(state: &mut Self, _: &wl_output::WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_output::Event::Name { name } => state.output_names.push(name),
            wl_output::Event::Geometry { x, y, .. } => state.output_positions.push((x, y)),
            wl_output::Event::Scale { factor } => state.output_scales.push(factor),
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } if flags.contains(wl_output::Mode::Current) => state.output_modes.push((width, height)),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Client {
    fn event(state: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(format), fd, size } => {
                state.keymaps += 1;
                state.keymap_text = keymap_text(&fd, size);
                state.keymap = Some((format as u32, fd, size));
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Released), .. } => state.key_releases.push(key),
            wl_keyboard::Event::Enter { surface, .. } => state.keyboard_focus = Some(surface),
            wl_keyboard::Event::Leave { .. } => state.keyboard_focus = None,
            wl_keyboard::Event::Key { key, serial, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                state.key_serial = Some(serial);
                state.keys.push(key);
                let typed = state.keymap_text.as_deref().map_or(0, |text| typed_under(text, state.mods, key));
                state.typed.push(typed);
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                state.modifiers.push(mods_depressed);
                state.mods = (mods_depressed, mods_latched, mods_locked, group);
            }
            _ => {}
        }
    }
}

/// A keymap fd's text (without its NUL).
fn keymap_text(fd: &std::os::fd::OwnedFd, size: u32) -> Option<String> {
    use std::os::unix::fs::FileExt;
    let file = std::fs::File::from(fd.try_clone().ok()?);
    let mut bytes = vec![0; size as usize];
    file.read_exact_at(&mut bytes, 0).ok()?;
    Some(String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_string())
}

/// The keysym evdev `key` makes under `text` with `mods`.
fn typed_under(text: &str, (depressed, latched, locked, group): (u32, u32, u32, u32), key: u32) -> u32 {
    use smithay::input::keyboard::xkb;
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let Some(keymap) = xkb::Keymap::new_from_string(&context, text.to_string(), xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS) else { return 0 };
    let mut state = xkb::State::new(&keymap);
    state.update_mask(depressed, latched, locked, 0, 0, group);
    state.key_get_one_sym((key + 8).into()).raw()
}

impl Dispatch<wl_pointer::WlPointer, ()> for Client {
    fn event(state: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => {
                state.pointer_enters += 1;
                state.pointer_at = Some((surface_x, surface_y));
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                state.pointer_motions += 1;
                state.pointer_at = Some((surface_x, surface_y));
            }
            wl_pointer::Event::Leave { .. } => state.pointer_at = None,
            wl_pointer::Event::Button { serial, button, state: WEnum::Value(pressed), .. } => {
                let pressed = pressed == wl_pointer::ButtonState::Pressed;
                state.buttons.push((button, pressed));
                if pressed {
                    state.press_serial = Some(serial);
                    state.press_at = state.pointer_at;
                }
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. } => {
                state.axes.push((axis.into(), value));
                state.scroll_log.push(format!("axis {} {value}", u32::from(axis)));
            }
            wl_pointer::Event::AxisDiscrete { axis: WEnum::Value(axis), discrete } => {
                state.axis_steps.push((axis.into(), discrete));
                state.scroll_log.push(format!("discrete {} {discrete}", u32::from(axis)));
            }
            wl_pointer::Event::AxisValue120 { axis: WEnum::Value(axis), value120 } => state.scroll_log.push(format!("value120 {} {value120}", u32::from(axis))),
            wl_pointer::Event::AxisSource { axis_source: WEnum::Value(source) } => state.scroll_log.push(format!("source {}", u32::from(source))),
            wl_pointer::Event::AxisStop { axis: WEnum::Value(axis), .. } => state.scroll_log.push(format!("stop {}", u32::from(axis))),
            wl_pointer::Event::AxisRelativeDirection { axis: WEnum::Value(axis), direction: WEnum::Value(direction) } => {
                state.scroll_log.push(format!("direction {} {}", u32::from(axis), u32::from(direction)))
            }
            wl_pointer::Event::Frame => state.scroll_log.push("frame".into()),
            _ => {}
        }
    }
}

impl Session {
    /// The seat's data device (call [`Session::keyboard`] first: the
    /// selection goes to the keyboard-focused client only).
    pub fn data_device(&mut self) -> wl_data_device::WlDataDevice {
        let seat = self.state.seat.clone().expect("seat advertised");
        let device = self.state.data_device_manager.as_ref().expect("data device manager advertised").get_data_device(&seat, &self.qh, ());
        self.roundtrip();
        device
    }

    /// Starts a drag of one text type from `origin` with the last press.
    pub fn start_drag(&mut self, device: &wl_data_device::WlDataDevice, origin: &wl_surface::WlSurface) -> wl_data_source::WlDataSource {
        let source = self.state.data_device_manager.as_ref().unwrap().create_data_source(&self.qh, ());
        source.offer("text/plain".into());
        device.start_drag(Some(&source), origin, None, self.state.press_serial.expect("a press"));
        self.roundtrip();
        source
    }

    /// An idle notification on our seat after `ms` without input.
    pub fn idle_notification(&mut self, ms: u32) -> ext_idle_notification_v1::ExtIdleNotificationV1 {
        let seat = self.state.seat.clone().expect("seat advertised");
        let notification = self.state.idle_notifier.as_ref().expect("idle notify advertised").get_idle_notification(ms, &seat, &self.qh, ());
        self.roundtrip();
        notification
    }

    /// Sets the clipboard to a source offering `types` (`None` data = never answered).
    pub fn set_selection(&mut self, device: &wl_data_device::WlDataDevice, types: &[(&str, Option<&[u8]>)]) -> wl_data_source::WlDataSource {
        let source = self.state.data_device_manager.as_ref().unwrap().create_data_source(&self.qh, ());
        self.state.source_data.clear();
        self.state.source_cancelled = false;
        for (mime, data) in types {
            source.offer(mime.to_string());
            if let Some(data) = data {
                self.state.source_data.push((mime.to_string(), data.to_vec()));
            }
        }
        device.set_selection(Some(&source), 0);
        self.roundtrip();
        source
    }

    /// [`Session::set_selection`] as gpui does it (the IDE, #EDE-365):
    /// only with the serial of the key press that copied (Ctrl+C).
    pub fn copy_with_key_serial(&mut self, device: &wl_data_device::WlDataDevice, types: &[(&str, &[u8])]) -> wl_data_source::WlDataSource {
        let serial = self.state.key_serial.expect("a key press (gpui skips the copy without one)");
        let source = self.state.data_device_manager.as_ref().unwrap().create_data_source(&self.qh, ());
        self.state.source_data.clear();
        self.state.source_cancelled = false;
        for (mime, data) in types {
            source.offer(mime.to_string());
            self.state.source_data.push((mime.to_string(), data.to_vec()));
        }
        device.set_selection(Some(&source), serial);
        self.roundtrip();
        source
    }

    /// The types of the current selection's offer.
    pub fn selection_types(&self) -> Option<Vec<String>> {
        let offer = self.state.selection.as_ref()?;
        self.state.offers.iter().find(|(o, _)| o == offer).map(|(_, types)| types.clone())
    }

    /// Reads `mime` of the current selection to the end, pumping events
    /// while the compositor writes.
    pub fn read_selection(&mut self, mime: &str) -> Vec<u8> {
        use std::io::Read;
        let offer = self.state.selection.clone().expect("a selection");
        let (mut read, write) = std::io::pipe().expect("pipe");
        offer.receive(mime.into(), write.as_fd());
        drop(write);
        self.roundtrip();
        let mut out = Vec::new();
        read.read_to_end(&mut out).expect("read the selection");
        out
    }
}

impl Session {
    /// #EDE-365: the seat's primary selection device.
    pub fn primary_device(&mut self) -> zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1 {
        let seat = self.state.seat.clone().expect("seat advertised");
        let device = self.state.primary_manager.as_ref().expect("primary selection manager advertised").get_device(&seat, &self.qh, ());
        self.roundtrip();
        device
    }

    /// Selects text: the primary selection becomes a source offering `types`.
    pub fn set_primary(&mut self, device: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, types: &[(&str, &[u8])], serial: u32) -> zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1 {
        let source = self.state.primary_manager.as_ref().unwrap().create_source(&self.qh, ());
        self.state.primary_source_data.clear();
        for (mime, data) in types {
            source.offer(mime.to_string());
            self.state.primary_source_data.push((mime.to_string(), data.to_vec()));
        }
        device.set_selection(Some(&source), serial);
        self.roundtrip();
        source
    }

    /// The types of the current primary selection's offer.
    pub fn primary_types(&self) -> Option<Vec<String>> {
        let offer = self.state.primary.as_ref()?;
        self.state.primary_offers.iter().find(|(o, _)| o == offer).map(|(_, types)| types.clone())
    }

    /// Reads `mime` of the current primary selection to the end (a
    /// middle-click paste).
    pub fn read_primary(&mut self, mime: &str) -> Vec<u8> {
        use std::io::Read;
        let offer = self.state.primary.clone().expect("a primary selection");
        let (mut read, write) = std::io::pipe().expect("pipe");
        offer.receive(mime.into(), write.as_fd());
        drop(write);
        self.roundtrip();
        let mut out = Vec::new();
        read.read_to_end(&mut out).expect("read the primary selection");
        out
    }
}

impl Dispatch<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, ()> for Client {
    fn event(state: &mut Self, _: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, event: zwp_primary_selection_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer } => state.primary_offers.push((offer, Vec::new())),
            zwp_primary_selection_device_v1::Event::Selection { id } => state.primary = id,
            _ => {}
        }
    }

    wayland_client::event_created_child!(Client, zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()),
    ]);
}

impl Dispatch<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()> for Client {
    fn event(state: &mut Self, offer: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, event: zwp_primary_selection_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            if let Some((_, types)) = state.primary_offers.iter_mut().find(|(o, _)| o == offer) {
                types.push(mime_type);
            }
        }
    }
}

impl Dispatch<zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, ()> for Client {
    fn event(state: &mut Self, _: &zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, event: zwp_primary_selection_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwp_primary_selection_source_v1::Event::Send { mime_type, fd } = event {
            if let Some((_, data)) = state.primary_source_data.iter().find(|(m, _)| *m == mime_type) {
                let _ = std::fs::File::from(fd).write_all(data);
            }
        }
    }
}

delegate_noop!(Client: ignore zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1);

impl Dispatch<wl_data_device::WlDataDevice, ()> for Client {
    fn event(state: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::DataOffer { id } => state.offers.push((id, Vec::new())),
            wl_data_device::Event::Selection { id } => state.selection = id,
            wl_data_device::Event::Enter { .. } => state.drag_enters += 1,
            _ => {}
        }
    }

    wayland_client::event_created_child!(Client, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for Client {
    fn event(state: &mut Self, offer: &wl_data_offer::WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Action { dnd_action } = &event {
            state.drop_action = dnd_action.into_result().ok();
        }
        if let wl_data_offer::Event::SourceActions { source_actions } = &event {
            state.source_actions = source_actions.into_result().ok();
        }
        if let wl_data_offer::Event::Offer { mime_type } = event {
            if let Some((_, types)) = state.offers.iter_mut().find(|(o, _)| o == offer) {
                types.push(mime_type);
            }
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Client {
    fn event(state: &mut Self, _: &wl_data_source::WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => match {
                state.sent.push(mime_type.clone());
                state.source_data.iter().find(|(m, _)| *m == mime_type)
            } {
                Some((_, data)) => {
                    let _ = std::fs::File::from(fd).write_all(data);
                }
                None => state.held.push(fd),
            },
            wl_data_source::Event::Cancelled => state.source_cancelled = true,
            _ => {}
        }
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, ()> for Client {
    fn event(state: &mut Self, _: &ext_idle_notification_v1::ExtIdleNotificationV1, event: ext_idle_notification_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_idle_notification_v1::Event::Idled => state.idled += 1,
            ext_idle_notification_v1::Event::Resumed => state.resumed += 1,
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Client {
    fn event(state: &mut Self, callback: &wl_callback::WlCallback, event: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if matches!(event, wl_callback::Event::Done { .. }) && state.frame_pending.as_ref() == Some(callback) {
            state.frames += 1;
            state.frame_pending = None;
        }
    }
}

impl Dispatch<wl_callback::WlCallback, PacedFrame> for Client {
    fn event(state: &mut Self, _: &wl_callback::WlCallback, event: wl_callback::Event, _: &PacedFrame, _: &Connection, _: &QueueHandle<Self>) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.paced.push(Paced::Done);
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, ()> for Client {
    fn event(state: &mut Self, _: &wp_presentation_feedback::WpPresentationFeedback, event: wp_presentation_feedback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wp_presentation_feedback::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, refresh, seq_hi, seq_lo, .. } => {
                let secs = ((tv_sec_hi as u64) << 32) | tv_sec_lo as u64;
                state.paced.push(Paced::Presented { at_ns: secs * 1_000_000_000 + tv_nsec as u64, refresh_ns: refresh, seq: ((seq_hi as u64) << 32) | seq_lo as u64 });
            }
            wp_presentation_feedback::Event::Discarded => state.paced.push(Paced::Discarded),
            _ => {}
        }
    }
}

impl Dispatch<zxdg_exported_v1::ZxdgExportedV1, ()> for Client {
    fn event(state: &mut Self, _: &zxdg_exported_v1::ZxdgExportedV1, event: zxdg_exported_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_exported_v1::Event::Handle { handle } = event {
            state.foreign_handle = Some(handle);
        }
    }
}

impl Dispatch<zxdg_imported_v1::ZxdgImportedV1, ()> for Client {
    fn event(state: &mut Self, _: &zxdg_imported_v1::ZxdgImportedV1, event: zxdg_imported_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_imported_v1::Event::Destroyed = event {
            state.foreign_gone += 1;
        }
    }
}

delegate_noop!(Client: ignore zxdg_exporter_v1::ZxdgExporterV1);
delegate_noop!(Client: ignore zxdg_importer_v1::ZxdgImporterV1);

impl Dispatch<zxdg_exported_v2::ZxdgExportedV2, ()> for Client {
    fn event(state: &mut Self, _: &zxdg_exported_v2::ZxdgExportedV2, event: zxdg_exported_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            state.foreign_handle = Some(handle);
        }
    }
}

impl Dispatch<zxdg_imported_v2::ZxdgImportedV2, ()> for Client {
    fn event(state: &mut Self, _: &zxdg_imported_v2::ZxdgImportedV2, event: zxdg_imported_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_imported_v2::Event::Destroyed = event {
            state.foreign_gone += 1;
        }
    }
}

delegate_noop!(Client: ignore zxdg_exporter_v2::ZxdgExporterV2);
delegate_noop!(Client: ignore zxdg_importer_v2::ZxdgImporterV2);

delegate_noop!(Client: ignore wp_presentation::WpPresentation);
delegate_noop!(Client: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Client: ignore ExponentialPopupNamespaceV1);
delegate_noop!(Client: ignore GtkShell1);

impl Dispatch<GtkSurface1, usize> for Client {
    fn event(state: &mut Self, _: &GtkSurface1, event: gtk_surface1::Event, toplevel: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let gtk_surface1::Event::ConfigureEdges { constraints } = event {
            let edges = constraints.chunks_exact(4).map(|b| u32::from_ne_bytes(b.try_into().unwrap())).collect();
            let before = state.toplevels[*toplevel].configures;
            state.gtk_edges.push((edges, before as u32));
        }
    }
}
delegate_noop!(Client: ignore ext_idle_notifier_v1::ExtIdleNotifierV1);
delegate_noop!(Client: ignore zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1);
delegate_noop!(Client: ignore zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1);
delegate_noop!(Client: ignore ext_session_lock_manager_v1::ExtSessionLockManagerV1);
delegate_noop!(Client: ignore zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1);
delegate_noop!(Client: ignore zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1);
delegate_noop!(Client: ignore wl_compositor::WlCompositor);
delegate_noop!(Client: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(Client: ignore wl_subsurface::WlSubsurface);
delegate_noop!(Client: ignore wl_surface::WlSurface);
delegate_noop!(Client: wl_region::WlRegion);
delegate_noop!(Client: ignore wl_shm::WlShm);
delegate_noop!(Client: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Client: ignore wl_buffer::WlBuffer);
delegate_noop!(Client: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(Client: xdg_positioner::XdgPositioner);
delegate_noop!(Client: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Client {
    fn event(state: &mut Self, _: &wp_fractional_scale_v1::WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.preferred_scales.push(scale);
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for Client {
    fn event(state: &mut Self, _: &xdg_popup::XdgPopup, event: xdg_popup::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_popup::Event::Configure { x, y, width, height } = event {
            state.popup_configures.push((x, y, width, height));
        }
    }
}

impl Session {
    /// The preferred scale of `surface` (in 120ths), as the compositor says it now.
    pub fn preferred_scale(&mut self, surface: &wl_surface::WlSurface) -> Option<u32> {
        let told = self.state.preferred_scales.len();
        let scale = self.state.fractional_scale_manager.as_ref().expect("fractional scale advertised").get_fractional_scale(surface, &self.qh, ());
        self.roundtrip();
        scale.destroy();
        self.state.preferred_scales[told..].last().copied()
    }

    /// A drawn `w`x`h` `xdg_popup` of the window `parent`, its top left
    /// corner asked for at `at` in the window (the compositor may slide
    /// it); `grab` = it asks for the grab. Its configure, when one came,
    /// is the last of [`Client::popup_configures`].
    pub fn window_popup(&mut self, parent: &Toplevel, at: (i32, i32), (w, h): (i32, i32), grab: bool, argb: u32) -> Popup {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let index = self.state.toplevels.len();
        self.state.toplevels.push(ToplevelState::default());
        let wm_base = self.state.wm_base.clone().unwrap();
        let xdg_surface = wm_base.get_xdg_surface(&surface, &self.qh, index);
        let positioner = wm_base.create_positioner(&self.qh, ());
        positioner.set_size(w, h);
        positioner.set_anchor_rect(at.0, at.1, 1, 1);
        positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        positioner.set_constraint_adjustment(xdg_positioner::ConstraintAdjustment::SlideX | xdg_positioner::ConstraintAdjustment::SlideY);
        let popup = xdg_surface.get_popup(Some(&parent.xdg_surface), &positioner, &self.qh, ());
        positioner.destroy();
        if grab {
            popup.grab(self.state.seat.as_ref().expect("seat advertised"), 0);
        }
        surface.commit();
        self.roundtrip();
        if let Some(serial) = self.state.toplevels[index].pending_serial.take() {
            xdg_surface.ack_configure(serial);
            let buffer = self.buffer(w, h, argb);
            surface.attach(Some(&buffer), 0, 0);
            surface.damage_buffer(0, 0, w, h);
            surface.commit();
            self.roundtrip();
        }
        Popup { surface, xdg_surface, popup }
    }

    /// Commits one new `w`×`h` buffer per colour of `argbs`, back to back,
    /// without waiting for a frame or a roundtrip between them (an app
    /// with vsync off).
    pub fn draw_burst(&mut self, t: &Toplevel, w: i32, h: i32, argbs: &[u32]) {
        if let Some(serial) = self.state.toplevels[t.index].pending_serial.take() {
            t.xdg_surface.ack_configure(serial);
        }
        for &argb in argbs {
            let buffer = self.buffer(w, h, argb);
            t.surface.attach(Some(&buffer), 0, 0);
            t.surface.damage_buffer(0, 0, w, h);
            t.surface.commit();
        }
        self.roundtrip();
    }

    /// #EXP-2568: commits a new `w`×`h` buffer of `argb` asking for a frame
    /// callback and presentation feedback, and returns what the two
    /// answered, in order, once both did (5 s at most).
    pub fn draw_paced(&mut self, t: &Toplevel, w: i32, h: i32, argb: u32) -> Vec<Paced> {
        if let Some(serial) = self.state.toplevels[t.index].pending_serial.take() {
            t.xdg_surface.ack_configure(serial);
        }
        let buffer = self.buffer(w, h, argb);
        t.surface.attach(Some(&buffer), 0, 0);
        t.surface.damage_buffer(0, 0, w, h);
        self.state.presentation.as_ref().expect("wp_presentation advertised").feedback(&t.surface, &self.qh, ());
        t.surface.frame(&self.qh, PacedFrame);
        self.state.paced.clear();
        t.surface.commit();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let answered = |p: &[Paced]| p.contains(&Paced::Done) && p.iter().any(|e| !matches!(e, Paced::Done));
        while !answered(&self.state.paced) {
            assert!(std::time::Instant::now() < deadline, "no frame callback and feedback: {:?}", self.state.paced);
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.roundtrip();
        }
        std::mem::take(&mut self.state.paced)
    }

    /// A drawn `w`x`h` subsurface of `parent` at `at` (synchronized: it
    /// shows with the parent's next commit, which this makes).
    pub fn subsurface(&mut self, parent: &wl_surface::WlSurface, at: (i32, i32), (w, h): (i32, i32), argb: u32) -> (wl_surface::WlSurface, wl_subsurface::WlSubsurface) {
        let surface = self.state.compositor.as_ref().unwrap().create_surface(&self.qh, ());
        let sub = self.state.subcompositor.as_ref().expect("wl_subcompositor advertised").get_subsurface(&surface, parent, &self.qh, ());
        sub.set_position(at.0, at.1);
        let buffer = self.buffer(w, h, argb);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w, h);
        surface.commit();
        parent.commit();
        self.roundtrip();
        (surface, sub)
    }
}

/// #EDE-330: one Xwayland-starting test at a time in this test binary.
/// Every server takes a one-digit display (`:0`–`:9`, machine-wide), and a
/// test with a space runs two or more; parallel tests ran out of them, and
/// a restart took a display a sibling's server had just left. Take it as
/// the test's FIRST line, so it is held until its harness and servers are
/// gone. New X11 tests take it too.
#[cfg(feature = "xwayland")]
pub fn one_xwayland_test_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// #EDE-138: a connection to the Xwayland on `:display` that shows the
/// cookie in `xauthority` (`None`: none, as a stranger to that server).
#[cfg(feature = "xwayland")]
pub fn x11_connect(display: u32, xauthority: Option<&std::path::Path>) -> Result<x11rb::rust_connection::RustConnection, x11rb::errors::ConnectError> {
    use x11rb::{
        reexports::x11rb_protocol::parse_display::ConnectAddress,
        rust_connection::{DefaultStream, RustConnection},
    };
    let (stream, _) = DefaultStream::connect(&ConnectAddress::Socket(format!("/tmp/.X11-unix/X{display}").into()))?;
    let cookie = xauthority.and_then(|path| ede_compositor::xauth::cookie_for(path, display));
    let (name, data) = cookie.map_or((Vec::new(), Vec::new()), |cookie| (ede_compositor::xauth::MIT_MAGIC_COOKIE.to_vec(), cookie));
    RustConnection::connect_to_stream_with_auth_info(stream, 0, name, data)
}

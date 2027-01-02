//! The compositor state every backend drives: the Wayland globals, the space
//! of floating windows, the seat. Backends (winit, headless) only add outputs,
//! feed input through [`crate::input`] and render [`Ede::space`].

use std::{cell::RefCell, ffi::OsString, sync::Arc, time::Instant};

use smithay::{
    desktop::{layer_map_for_output, LayerMap, PopupManager, Space, Window, WindowSurfaceType},
    wayland::seat::WaylandFocus,
    input::{keyboard::XkbConfig, pointer::CursorImageStatus, Seat, SeatState},
    output::Output,
    reexports::{
        calloop::{generic::Generic, Interest, LoopHandle, LoopSignal, Mode, PostAction},
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::wl_surface::WlSurface,
            Display, DisplayHandle,
        },
    },
    utils::{IsAlive, Logical, Point, Rectangle, Size, SERIAL_COUNTER},
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        output::OutputManagerState,
        selection::data_device::DataDeviceState,
        shell::{wlr_layer::{Layer as WlrLayer, WlrLayerShellState}, xdg::XdgShellState},
        shm::ShmState,
        socket::ListeningSocketSource,
    },
};

use crate::{
    config::Config,
    desk::{on_person, DeskId},
    gtk_shell::Configure,
    handlers::{
        input_method::on_person_input_method,
        layer_shell::{is_above_fullscreen, is_sealed_prompt},
    },
    layout::{self, Rect, Tile},
};

pub struct Ede {
    pub start_time: Instant,
    /// [`CLIENTS_GONE`] as this compositor last saw it.
    clients_gone: u64,
    pub display_handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, Ede>,
    pub loop_signal: LoopSignal,
    /// `wayland-N` once [`Ede::listen`] ran; `None` for in-process clients only.
    pub socket_name: Option<OsString>,
    pub config: Config,

    pub popups: PopupManager,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Ede>,
    pub data_device_state: DataDeviceState,
    /// #EDE-365: the primary selection (select to copy, middle-click to
    /// paste), per seat like CLIPBOARD: each desk has its own.
    pub primary_selection_state: smithay::wayland::selection::primary_selection::PrimarySelectionState,
    /// The person's desk: seat, windows, clipboard, cursor ([`crate::desk`]).
    pub desk: crate::desk::Desk,
    /// The agent spaces: each a desk of its own beside the person's
    /// ([`crate::spaces`]). The person's desk is in no collection.
    pub spaces: crate::spaces::Spaces,

    /// Set by a backend that owns a seat session: switch to VT n.
    pub vt_switch: Option<Box<dyn FnMut(i32)>>,
    /// What is on its way in or out on the monitors (#AOS-32).
    pub motion: crate::motion::Motion,
    pub pointer_devices: crate::pointer_devices::PointerDevices,
    /// #AOS-22: the screens the person switched off.
    pub outputs_off: crate::outputs_off::OutputsOff,
    /// #AOS-15: sticky, slow and bounce keys, the number pad as a mouse.
    pub typing_aids: crate::typing_aids::TypingAids,
    /// #AOS-15: the input method the person chose.
    pub input_method_run: crate::input_method_run::InputMethodRun,
    /// How much larger the monitor under the pointer is shown.
    pub zoom: crate::zoom::Zoom,
    /// Commands started once clients can connect (after Xwayland is up).
    pub autostart: Vec<Vec<String>>,
    pub dmabuf_state: smithay::wayland::dmabuf::DmabufState,
    /// Set by the backend that owns the renderer: can it import this buffer?
    pub dmabuf_importer: Option<DmabufImporter>,
    /// Draws captures on the renderer that draws the outputs (udev, winit:
    /// GLES, which reads the GPU clients' dmabufs pixman cannot, #EDE-100);
    /// `None` = pixman (headless).
    pub capture_renderer: Option<crate::backend::CaptureRenderer>,
    /// #PERF-24: the same renderer lent for the person's `ede-protocol`
    /// captures, drawn and read back asynchronously ([`crate::backend::readback`]);
    /// `None` = they use `capture_renderer` or pixman.
    pub capture_gles: Option<crate::backend::readback::GlesAccess>,
    pub(crate) readbacks: crate::backend::readback::Readbacks,
    /// Explicit sync (drm-syncobj), when the primary GPU (udev) or the
    /// spaces' GPU (#EDE-162) supports it.
    #[cfg(feature = "gpu")]
    pub syncobj_state: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,

    #[cfg(feature = "xwayland")]
    pub xwayland_shell_state: smithay::wayland::xwayland_shell::XWaylandShellState,
    /// The X11 window manager once Xwayland is up.
    #[cfg(feature = "xwayland")]
    pub xwm: Option<smithay::xwayland::X11Wm>,
    /// Xwayland's display number (`DISPLAY=:N`).
    #[cfg(feature = "xwayland")]
    pub xdisplay: Option<u32>,
    /// #EDE-138: the person's Xwayland's source, X authority and deaths.
    #[cfg(feature = "xwayland")]
    pub(crate) person_x11: crate::handlers::xwayland::PersonX11,
    /// #EDE-341: the highest display the person's Xwayland may take. Always
    /// [`crate::handlers::xwayland::PERSON_X_DISPLAY_MAX`] (one digit) in
    /// production; only a test raises it (`set_person_x_display_max_for_tests`).
    #[cfg(feature = "xwayland")]
    pub(crate) person_x_display_max: u32,

    /// ext-session-lock: while locked only the lock client is shown and
    /// gets input ([`crate::lock`]).
    pub session_lock_state: smithay::wayland::session_lock::SessionLockManagerState,
    pub lock: crate::lock::LockState,
    /// ext-idle-notify (the shell's blanking/suspend), zwp-idle-inhibit, and
    /// the compositor's own idle lock ([`crate::idle`]).
    pub idle_notifier: smithay::wayland::idle_notify::IdleNotifierState<Ede>,
    pub idle_inhibit_state: smithay::wayland::idle_inhibit::IdleInhibitManagerState,
    pub idle: crate::idle::Idle,
    /// input-method-v2 + text-input-v3 (ibus, fcitx5) and the virtual
    /// keyboard IMEs forward keys through. #EDE-172: the input-method and
    /// virtual keyboard managers are the installed input methods' alone
    /// ([`crate::InputMethods`]); text-input-v3 is every app's.
    pub input_method_state: smithay::wayland::input_method::InputMethodManagerState,
    pub text_input_state: smithay::wayland::text_input::TextInputManagerState,
    pub virtual_keyboard_state: smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState,
    /// #EDE-172: the input methods by file, decided per client of the
    /// person's socket when it connects ([`ClientState::input_method`]).
    pub input_methods: crate::InputMethods,
    /// ede-protocol: the control socket, its grants and clients.
    pub ipc: crate::ipc::Ipc,
    /// Alt+Tab, Super, the media keys: what the shell answers ([`crate::hotkeys`]).
    pub hotkeys: crate::hotkeys::Hotkeys,
    pub drag_keys: crate::drag_keys::DragKeys,
    /// #EDE-246: the pointer against the hot corners.
    pub corners: crate::hot_corners::HotCorners,
    /// The windows Show desktop sent to the taskbar ([`Ede::toggle_desktop`]).
    pub desktop_shown: Vec<Window>,
    /// wp-fractional-scale + wp-viewporter: HiDPI at 1.5× and the like.
    pub fractional_scale_state: smithay::wayland::fractional_scale::FractionalScaleManagerState,
    pub viewporter_state: smithay::wayland::viewporter::ViewporterState,
    /// #EXP-2568: wp_presentation, a frame's real presentation time.
    pub presentation_state: smithay::wayland::presentation::PresentationState,
    /// Set by a backend that can change an output's mode (udev: a modeset).
    pub set_mode: Option<Box<dyn FnMut(&Output, smithay::output::Mode) -> Result<(), String>>>,
    /// xdg-decoration: who draws a window's frame ([`crate::frames`]).
    pub xdg_decoration_state: smithay::wayland::shell::xdg::decoration::XdgDecorationState,
    /// xdg-activation and the person's launch tokens ([`crate::launch`]).
    pub xdg_activation_state: smithay::wayland::xdg_activation::XdgActivationState,
    /// The windows clients handed to another program for its dialogs
    /// (#AOS-15, [`crate::foreign`]).
    pub foreign: crate::foreign::Foreign,
    /// The recovery screen's state ([`crate::recovery`]).
    pub recovery: crate::recovery::Recovery,
    /// #EDE-297: the frame buttons' tooltip.
    /// The shell's layer surfaces while there is no output
    /// ([`Ede::layers_off`]).
    pub(crate) homeless_layers: Vec<smithay::desktop::LayerSurface>,
    pub frame_tip: crate::frames::FrameTip<(Window, crate::frames::Hit)>,
    /// Why the backend stopped the loop (#EDE-40: the outputs never drew);
    /// the run ends with this error.
    pub fatal: Option<String>,
    /// `--debug-captures` (headless and nested only): captures are not redacted.
    pub debug_captures: bool,
    /// Is this process a desktop portal's ([`crate::focus::portal_process`])?
    /// Tests swap it for their own process.
    pub portal_process: fn(u32) -> bool,
    /// A test's own process standing in for `arcos-sealed` (as
    /// [`Ede::begin_sealed_lock_as`] does for the lock): a layer surface it
    /// maps meanwhile is a sealed one ([`crate::sealed::origin_of`]). It
    /// decides what counts as sealed, so only code inside this process
    /// sets it (the headless tests): no protocol request, no config key
    /// and no environment variable ever does. Always `None` in a session.
    pub sealed_stand_in: Option<u32>,
    /// #EXP-2024: a test's own process standing in for `arcos-shell`:
    /// a layer it maps meanwhile with the space view's namespace is the
    /// shell's pinned view ([`crate::sealed::origin_of`]), a popup it names
    /// meanwhile the Agent spaces list's namespace is the shell's list
    /// (#EXP-2041, [`crate::popup_namespace`]). As `sealed_stand_in`, only
    /// the headless tests set it; `None` in a session.
    pub shell_stand_in: Option<u32>,
    /// #AOS-34: where the last menu at a point was asked for (global
    /// logical): the shell's overlay for it opens on that display.
    pub menu_point: Option<smithay::utils::Point<i32, smithay::utils::Logical>>,
    /// #EDE-322 (PR C): a test's own process standing in for a client the
    /// compositor made (a launch from the shell's menu): a layer it maps
    /// meanwhile may take the keyboard Exclusive. As `sealed_stand_in`,
    /// only the headless tests set it; `None` in a session.
    pub made_stand_in: Option<u32>,
    /// #EDE-172: eDE's root-owned binaries, by file ([`crate::peer`]): a
    /// sealed or shell surface is one of these processes', never a name's.
    pub installed: crate::peer::Installed,
    /// Counts presented frames ([`crate::backend::frame_done`]); a capture
    /// with `since` equal to it carries no pixels.
    pub frame_serial: u64,
    /// #EXP-2567: something since the last loop turn may have changed what
    /// the person's outputs show (a commit carrying a buffer or damage, the
    /// person's input). An idle output renders on it at once instead of
    /// waiting a refresh for its frame clock; [`Ede::take_render_hint`].
    pub render_hint: bool,
    /// Where `reload_config` reads from; `None` in safe mode.
    pub config_path: Option<std::path::PathBuf>,
    /// #EDE-172 (P4): the session's programs the compositor starts itself
    /// (`[session] helpers = "compositor"`, [`crate::helpers`]).
    pub helpers: crate::helpers::Helpers,
    /// #EDE-172 (P13): the services daemon the compositor runs, by its
    /// intake ([`crate::services`]).
    pub services: crate::services::Services,
    /// #EDE-316: the secret prompt the compositor runs for the secrets
    /// service ([`crate::secret`]).
    pub secret: crate::secret::SecretPrompts,
    /// #EDE-323: the virtual input devices and what reaches a sealed prompt
    /// from them.
    pub virtual_input: crate::virtual_input::VirtualInput,
    /// #EDE-322: the consent and share prompts the compositor runs
    /// ([`crate::prompts`]).
    pub prompts: crate::prompts::Prompts,
    /// #EXP-2898: the person's one answer for Exponential, and the chats on
    /// their screen ([`crate::screen_gate`]).
    pub screen_gate: crate::screen_gate::ScreenGate,
    /// ext-image-copy-capture + wlr-screencopy for the person's own
    /// unsandboxed tools ([`crate::screencopy`]).
    pub screencopy: crate::screencopy::Screencopy,
    /// The person picking a part of their screen (`pick_region`,
    /// [`crate::screen_pick`]); one at a time.
    pub screen_pick: Option<crate::screen_pick::Pick>,
    /// #EDE-366: games' pointer locks and confinements, and the fullscreen
    /// rule ([`crate::pointer_keep`]); the relative pointer they read.
    pub pointer_constraints_state: smithay::wayland::pointer_constraints::PointerConstraintsState,
    pub relative_pointer_state: smithay::wayland::relative_pointer::RelativePointerManagerState,
    pub pointer_keep: crate::pointer_keep::Keep,
}

/// Tries a client's dmabuf on the backend's renderer.
pub type DmabufImporter = Box<dyn FnMut(&smithay::backend::allocator::dmabuf::Dmabuf) -> bool>;

/// Per-window floating state, kept in the window's user data.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowState {
    pub tile: Option<Tile>,
    /// The floating geometry to go back to when the window leaves a tile.
    pub restore: Option<Rect>,
    /// Fullscreen, with the geometry to go back to.
    pub fullscreen: Option<Rect>,
    /// The workspace it lives on (0-based, [`crate::workspaces`]).
    pub workspace: usize,
    /// Where it sat when it was parked (its workspace left the screen).
    pub parked_at: Option<Point<i32, Logical>>,
    /// The compositor draws its title bar ([`crate::frames`]).
    pub decorated: bool,
    /// In the taskbar only ([`crate::minimize`]); `parked_at` keeps its place.
    pub minimized: bool,
    /// Its window took it to the taskbar and brings it back (#AOS-15,
    /// [`crate::dialogs`]).
    pub minimized_along: bool,
    /// Always on Top (#EDE-253, [`crate::window_menu`]).
    pub above: bool,
    /// Always on Visible Workspace: rides along on a switch (#EDE-253).
    pub sticky: bool,
    /// #EDE-255: asks for attention until focused ([`Ede::mark_urgent`]).
    pub urgent: bool,
}

pub fn window_state(window: &Window) -> WindowState {
    *window.user_data().get_or_insert(|| RefCell::new(WindowState::default())).borrow()
}

pub fn set_window_state(window: &Window, state: WindowState) {
    *window.user_data().get_or_insert(|| RefCell::new(WindowState::default())).borrow_mut() = state;
}

impl Ede {
    /// #EXP-2567: whether an idle output should render on this loop turn
    /// ([`Ede::render_hint`]), and clears it.
    pub fn take_render_hint(&mut self) -> bool {
        std::mem::take(&mut self.render_hint)
    }

    pub fn new(display: Display<Ede>, loop_handle: LoopHandle<'static, Ede>, loop_signal: LoopSignal, config: Config) -> Self {
        let dh = display.handle();
        let zoom = crate::zoom::Zoom::new(&config.zoom);

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new_with_filter::<Self, _>(&dh, on_person);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = smithay::wayland::selection::primary_selection::PrimarySelectionState::new::<Self>(&dh);
        let mut seat_state = SeatState::new();

        // #EDE-125: the person's seat is announced to the person's clients only.
        let mut seat: Seat<Self> = seat_state.new_wl_seat_with_filter(&dh, "seat0", on_person);
        #[cfg(feature = "xwayland")]
        let mut x11_focus_seat = seat_state.new_seat("x11-focus");
        // smithay's Wayland enter wants a keyboard on the seat; no client
        // ever binds this one (no wl_seat global), so it sends nothing.
        #[cfg(feature = "xwayland")]
        x11_focus_seat.add_keyboard(XkbConfig::default(), 600, 25).expect("default xkb keymap");
        let kb = &config.keyboard;
        let xkb = XkbConfig { layout: &kb.layout, variant: &kb.variant, options: Some(kb.options.clone()).filter(|o| !o.is_empty()), ..Default::default() };
        if let Err(e) = seat.add_keyboard(xkb, kb.repeat_delay, kb.repeat_rate) {
            tracing::warn!("keyboard layout {:?} rejected ({e:?}); using the system default", kb.layout);
            seat.add_keyboard(XkbConfig::default(), kb.repeat_delay, kb.repeat_rate).expect("default xkb keymap");
        }
        seat.add_pointer();

        loop_handle
            .insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
                // Safety: the display is never dropped while the source lives.
                unsafe { display.get_mut().dispatch_clients(state).expect("dispatch clients") };
                // A client that quit may have held the clipboard ([`crate::clipboard`]).
                let gone = CLIENTS_GONE.load(std::sync::atomic::Ordering::Relaxed);
                if gone != state.clients_gone {
                    state.clients_gone = gone;
                    state.clipboard_clients_gone();
                }
                Ok(PostAction::Continue)
            })
            .expect("insert the display source");

        // #EXP-2041: the shell names its Agent spaces list (black in captures).
        crate::popup_namespace::create_global(&dh);
        crate::gtk_shell::create_global(&dh);
        crate::foreign::create_globals(&dh);
        let idle_notifier = smithay::wayland::idle_notify::IdleNotifierState::new(&dh, loop_handle.clone());
        crate::idle::start_timer(&loop_handle);
        let mut helpers = crate::helpers::Helpers::new(config.session.helpers() == crate::config::Helpers::Compositor);
        // #EDE-322: root's `helpers = "units"` still gets the polkit agent
        // from the compositor (its prompt is sealed only so).
        helpers.polkit_alone = config.session.helpers == Some(crate::config::Helpers::Units);

        Self {
            start_time: Instant::now(),
            clients_gone: CLIENTS_GONE.load(std::sync::atomic::Ordering::Relaxed),
            display_handle: dh.clone(),
            loop_handle,
            loop_signal,
            socket_name: None,
            config,
            popups: PopupManager::default(),
            compositor_state,
            xdg_shell_state,
            layer_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            desk: crate::desk::Desk {
                id: crate::desk::DeskId::PERSON,
                seat,
                cursor_status: CursorImageStatus::default_named(),
                virtual_keymap: None,
                #[cfg(feature = "xwayland")]
                pending_x11_focus: None,
                #[cfg(feature = "xwayland")]
                x11_focus: (x11_focus_seat, None),
                keysyms: Default::default(),
                hold: Default::default(),
                driven: Default::default(),
                clipboard: Default::default(),
                space: Space::default(),
                unmapped: Vec::new(),
                minimized: Vec::new(),
                workspaces: crate::workspaces::Workspaces::default(),
                title_click: None,
                frame_press: None,
                swallowed_button: None,
                tile_preview: Default::default(),
            },
            spaces: Default::default(),
            vt_switch: None,
            motion: Default::default(),
            pointer_devices: Default::default(),
            outputs_off: Default::default(),
            typing_aids: Default::default(),
            input_method_run: Default::default(),
            zoom,
            autostart: Vec::new(),
            dmabuf_state: smithay::wayland::dmabuf::DmabufState::new(),
            dmabuf_importer: None,
            capture_renderer: None,
            capture_gles: None,
            readbacks: Default::default(),
            #[cfg(feature = "gpu")]
            syncobj_state: None,
            #[cfg(feature = "xwayland")]
            xwayland_shell_state: smithay::wayland::xwayland_shell::XWaylandShellState::new::<Self>(&dh),
            #[cfg(feature = "xwayland")]
            xwm: None,
            #[cfg(feature = "xwayland")]
            xdisplay: None,
            #[cfg(feature = "xwayland")]
            person_x11: Default::default(),
            #[cfg(feature = "xwayland")]
            person_x_display_max: crate::handlers::xwayland::PERSON_X_DISPLAY_MAX,
            session_lock_state: smithay::wayland::session_lock::SessionLockManagerState::new::<Self, _>(&dh, on_person),
            lock: crate::lock::LockState::default(),
            idle_notifier,
            idle_inhibit_state: smithay::wayland::idle_inhibit::IdleInhibitManagerState::new::<Self>(&dh),
            idle: crate::idle::Idle::default(),
            input_method_state: smithay::wayland::input_method::InputMethodManagerState::new::<Self, _>(&dh, on_person_input_method),
            text_input_state: smithay::wayland::text_input::TextInputManagerState::new::<Self>(&dh),
            virtual_keyboard_state: smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState::new::<Self, _>(&dh, on_person_input_method),
            input_methods: crate::InputMethods::system(),
            ipc: crate::ipc::Ipc::default(),
            drag_keys: Default::default(),
            hotkeys: crate::hotkeys::Hotkeys::default(),
            corners: Default::default(),
            desktop_shown: Vec::new(),
            fractional_scale_state: smithay::wayland::fractional_scale::FractionalScaleManagerState::new::<Self>(&dh),
            viewporter_state: smithay::wayland::viewporter::ViewporterState::new::<Self>(&dh),
            presentation_state: smithay::wayland::presentation::PresentationState::new::<Self>(&dh, crate::backend::presentation_clock()),
            set_mode: None,
            xdg_decoration_state: smithay::wayland::shell::xdg::decoration::XdgDecorationState::new_with_filter::<Self, _>(&dh, on_person),
            xdg_activation_state: smithay::wayland::xdg_activation::XdgActivationState::new::<Self>(&dh),
            foreign: Default::default(),
            recovery: crate::recovery::Recovery::default(),
            homeless_layers: Vec::new(),
            frame_tip: Default::default(),
            fatal: None,
            debug_captures: false,
            portal_process: crate::focus::portal_process,
            sealed_stand_in: None,
            shell_stand_in: None,
            menu_point: None,
            made_stand_in: None,
            installed: crate::peer::Installed::system(),
            frame_serial: 0,
            render_hint: false,
            config_path: None,
            helpers,
            services: Default::default(),
            secret: Default::default(),
            virtual_input: Default::default(),
            prompts: Default::default(),
            screen_gate: Default::default(),
            screencopy: crate::screencopy::Screencopy::new(&dh),
            screen_pick: None,
            pointer_constraints_state: smithay::wayland::pointer_constraints::PointerConstraintsState::new::<Self>(&dh),
            relative_pointer_state: smithay::wayland::relative_pointer::RelativePointerManagerState::new::<Self>(&dh),
            pointer_keep: Default::default(),
        }
    }

    /// A client of the person's Wayland socket. #EDE-172: who connected is
    /// taken now, before its first request ([`crate::peer::Peer`]), and
    /// with it whether it is an installed input method (P3).
    pub fn insert_person_client(&mut self, stream: std::os::unix::net::UnixStream) {
        let peer = crate::peer::Peer::of_socket(std::os::fd::AsFd::as_fd(&stream)).map(Arc::new);
        let input_method = peer.as_deref().is_some_and(|peer| self.input_methods.admits(peer));
        if let Err(e) = self.display_handle.insert_client(stream, Arc::new(ClientState { peer, input_method, ..ClientState::default() })) {
            tracing::warn!("client refused: {e}");
        }
    }

    /// Opens the next free `$XDG_RUNTIME_DIR/wayland-N` socket.
    pub fn listen(&mut self) -> std::io::Result<OsString> {
        let source = ListeningSocketSource::new_auto().map_err(std::io::Error::other)?;
        let name = source.socket_name().to_os_string();
        self.loop_handle
            .insert_source(source, |stream, _, state| state.insert_person_client(stream))
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        self.socket_name = Some(name.clone());
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            match self.ipc_listen(std::path::Path::new(&runtime), &name.to_string_lossy()) {
                Ok(path) => tracing::info!("ede-protocol on {}", path.display()),
                Err(e) => tracing::warn!("ede-protocol socket: {e}"),
            }
            // The agent spaces' directories live beside it; nothing of an
            // earlier compositor of this name is kept (#EDE-125).
            self.spaces.open(ede_protocol::spaces_path(std::path::Path::new(&runtime), &name.to_string_lossy()));
            // #EDE-138: their homes on disk, not in the runtime directory.
            let cache = std::env::var_os("XDG_CACHE_HOME").filter(|dir| !dir.is_empty()).map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".cache")));
            if let Some(cache) = cache {
                self.spaces.open_homes(cache.join("arcos").join("spaces"));
            }
            // App-wrappers.md 17.2: wrapper profiles, kept across restarts.
            self.spaces.services.homes = crate::spaces::service::wrapper_homes_root(|name| std::env::var_os(name).filter(|v| !v.is_empty()));
        }
        Ok(name)
    }

    /// Starts Xwayland if enabled, then the autostart commands.
    pub fn start_session(&mut self) {
        self.start_space_units();
        // #EDE-138: X11 apps in spaces too, each space with its own Xwayland.
        self.spaces.x11 = cfg!(feature = "xwayland") && self.config.xwayland;
        #[cfg(feature = "xwayland")]
        if self.config.xwayland {
            // Autostart runs from the Ready/Error event.
            self.start_xwayland();
            return;
        }
        self.run_autostart();
    }

    pub fn run_autostart(&mut self) {
        // #EDE-172 (P4): the session's helpers first (the autostart's
        // `arcos-session --ready` then finds their units conditioned off).
        self.start_helpers();
        for argv in std::mem::take(&mut self.autostart) {
            self.spawn(&argv);
        }
        self.start_input_method();
    }

    /// Starts `argv` as our client: our Wayland socket, our Xwayland (never
    /// the parent session's displays).
    pub fn spawn(&self, argv: &[String]) {
        self.spawn_with_env(argv, &[]);
    }

    /// [`Self::spawn`] with extra environment.
    pub fn spawn_with_env(&self, argv: &[String], env: &[(&str, &str)]) {
        let Some(mut cmd) = self.client_command(argv) else { return };
        for (k, v) in env {
            cmd.env(k, v);
        }
        let program = argv[0].clone();
        // Starting a program waits until its file is read, on a busy disk
        // for a while: never on the main loop. The thread then waits for
        // its end, so none is left behind as a zombie.
        let started = std::thread::Builder::new().name("spawn".into()).stack_size(128 * 1024).spawn(move || match cmd.spawn() {
            Ok(mut child) => {
                let _ = child.wait();
            }
            Err(e) => tracing::warn!("{program}: {e}"),
        });
        if let Err(e) = started {
            tracing::warn!("{}: no thread to start it: {e}", argv[0]);
        }
    }

    /// Collects `child` once it ends (nothing else waits for it): without
    /// this it stays a zombie for as long as the session runs. `ended` runs
    /// before its process number is free for another program.
    pub(crate) fn reap_later(&self, mut child: std::process::Child, ended: impl Fn() + 'static) {
        use smithay::reexports::{
            calloop::{generic::Generic, Interest, Mode, PostAction},
            rustix,
        };
        let pidfd = rustix::process::Pid::from_raw(child.id() as i32).and_then(|pid| rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()).ok());
        let Some(pidfd) = pidfd else { return tracing::warn!("process {}: no pidfd, not reaped", child.id()) };
        let inserted = self.loop_handle.insert_source(Generic::new(pidfd, Interest::READ, Mode::Level), move |_, _, _| {
            ended();
            match child.try_wait() {
                Ok(None) => Ok(PostAction::Continue),
                _ => Ok(PostAction::Remove),
            }
        });
        if let Err(e) = inserted {
            tracing::warn!("a started program is not reaped: {e}");
        }
    }

    /// `argv` as a command for a client of ours ([`Self::spawn`]).
    pub fn client_command(&self, argv: &[String]) -> Option<std::process::Command> {
        let (program, args) = argv.split_first()?;
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").env_remove("XAUTHORITY");
        if let Some(socket) = &self.socket_name {
            cmd.env("WAYLAND_DISPLAY", socket);
        }
        // #AOS-15: an app finds the person's input method.
        if let Some(method) = self.config.input_method.r#use {
            cmd.envs(method.environment());
        }
        // #EDE-172 (P4): the helpers' units stay off, a helper run by hand knows it is none.
        if self.helpers.on {
            cmd.env(ede_protocol::process::HELPERS_ENV, "1");
        }
        #[cfg(feature = "xwayland")]
        if let Some(n) = self.xdisplay {
            cmd.env("DISPLAY", format!(":{n}"));
            // #EDE-138: the cookie our Xwayland asks for.
            if let Some(xauthority) = self.xauthority(DeskId::PERSON) {
                cmd.env("XAUTHORITY", xauthority);
            }
            // #EDE-250: Steam's own UI reads neither XSETTINGS nor Xft.dpi;
            // its variable is read by nothing else.
            let scale = self.person_x11_scale();
            if scale > 1.0 && std::env::var_os("STEAM_FORCE_DESKTOPUI_SCALING").is_none() {
                cmd.env("STEAM_FORCE_DESKTOPUI_SCALING", format!("{scale}"));
            }
        }
        Some(cmd)
    }

    /// The `wl_output` global of one of the person's outputs: announced to
    /// the person's clients only (#EDE-125). Every backend makes its
    /// outputs' globals here.
    pub fn person_output_global(&self, output: &Output) -> smithay::reexports::wayland_server::backend::GlobalId {
        output.create_global_with_filter::<Ede, _>(&self.display_handle, on_person)
    }

    /// Lays outputs out left to right in the order they were added, unless
    /// `[[outputs]]` in the config names a position; a configured scale
    /// applies too ([`crate::outputs`]).
    pub fn add_output(&mut self, output: &Output) {
        let sealed = self.sealed_places();
        let settings = self.config.output(&output.name()).cloned();
        // Its configured scale, else 200 % on a HiDPI panel (#EDE-250).
        if let Some(scale) = self.initial_scale(output) {
            output.change_current_state(None, None, Some(smithay::output::Scale::Fractional(scale)), None);
        }
        // #EDE-317: its configured rotation, before it is placed (a 90°
        // output takes its height's width).
        match settings.as_ref().and_then(|s| s.parsed_transform()) {
            Some(_) if output.user_data().get::<crate::outputs::FixedTransform>().is_some() => tracing::warn!("{}: a nested window does not rotate", output.name()),
            Some(t) => output.change_current_state(None, Some(t), None, None),
            None => {}
        }
        let at = match settings.as_ref().and_then(|s| s.position) {
            Some([x, y]) => (x, y),
            None => (self.desk.space.outputs().filter_map(|o| self.desk.space.output_geometry(o)).map(|g| g.loc.x + g.size.w).max().unwrap_or(0), 0),
        };
        let first = self.desk.space.outputs().next().is_none();
        self.place_output(output, at.into());
        layer_map_for_output(output).arrange();
        if first {
            self.first_output_back(output);
        }
        // #EDE-318: the configured primary takes the taskbar as it comes.
        if settings.as_ref().is_some_and(|s| s.primary) {
            self.set_primary(output, true);
        }
        self.sealed_rehome();
        self.sealed_prompts_rehome();
        self.sealed_prompts_moved(&sealed);
        self.windows_back(output);
        self.update_x11_scale();
        self.output_changed(output.name());
    }

    /// Unplugged: the rest close ranks left to right, and the windows that
    /// were on it (or end up on no output) reopen on the first one
    /// ([`Self::relayout`]).
    pub fn remove_output(&mut self, output: &Output) {
        let sealed = self.sealed_places();
        let before = self.laid_out();
        let left = self.windows_leaving(output);
        self.desk.space.unmap_output(output);
        self.lock_output_removed(output);
        self.sealed_prompts_off(output);
        self.layers_off(output);
        self.relayout(&before);
        self.windows_left(left);
        self.pointer_onto_outputs();
        self.sealed_prompts_moved(&sealed);
        self.update_x11_scale();
        self.output_changed(output.name());
    }

    /// Windows in `also`, and any whose centre is on no output, reopen on
    /// the first output (an output went away or shrank under them).
    pub fn rehome_lost_windows(&mut self, also: &[Window]) {
        let center = |space: &Space<Window>, w: &Window| {
            space.element_geometry(w).map(|g| g.loc.to_f64() + g.size.to_f64().to_point().downscale(2.0))
        };
        let Some(first) = self.primary_output() else { return };
        let orphans: Vec<Window> = self
            .desk.space
            .elements()
            .filter(|w| also.contains(w) || center(&self.desk.space, w).is_some_and(|c| self.desk.space.output_under(c).next().is_none()))
            .cloned()
            .collect();
        for w in orphans {
            self.rehome(&w, &first);
        }
    }

    /// `window` reopens in a free spot of `output`'s work area, where it
    /// stands in the stack: a tiled one floating again at its old size, a
    /// fullscreen one filling `output`, leaving fullscreen to that spot
    /// (#EDE-139: never to the place on an output that went away).
    pub fn rehome(&mut self, window: &Window, output: &Output) {
        let st = window_state(window);
        let size = st.restore.or(st.fullscreen).map_or(window.geometry().size, |r| r.size);
        let at = self.reopened(window, Rectangle::from_size(size), output);
        let (loc, asked, size) = (at.loc, size, at.size);
        if st.fullscreen.is_some() {
            set_window_state(window, WindowState { fullscreen: Some(Rectangle::new(loc, size)), tile: None, restore: None, ..st });
            self.fit_fullscreen(window, output);
            return;
        }
        self.untile(window, None);
        self.relocate_window(window, loc);
        if asked != size {
            self.resize_floating(window, at);
        }
    }

    /// Where a `size` window (its title bar not counted) opens in
    /// `output`'s work area beside the other windows.
    pub(crate) fn free_spot(&self, window: &Window, size: Size<i32, Logical>, output: &Output) -> Option<Point<i32, Logical>> {
        let area = self.work_area(output)?;
        let fh = self.frame_height(window);
        let taken: Vec<_> = self.desk.space.elements().filter(|o| *o != window).filter_map(|o| self.desk.space.element_location(o)).collect();
        let mut loc = layout::place_new((size.w, size.h + fh).into(), area, &taken, 32);
        loc.y += fh;
        Some(loc)
    }

    /// `r` moved by `delta` along with `output`; one `output` no longer
    /// holds (it shrank) gets a free spot on it instead. A size its work
    /// area has no room for is cut to it.
    ///
    /// #AOS-28: on an output `was` another size (its mode or scale changed)
    /// it keeps its share of the way across the work area, so one in the
    /// middle stays in the middle.
    pub(crate) fn moved_along(&self, window: &Window, r: Rect, was: Option<Rect>, output: &Output) -> Rect {
        let now = self.desk.space.output_geometry(output);
        let delta = was.zip(now).map_or_else(Point::default, |(was, now)| now.loc - was.loc);
        if let (Some(was), Some(now), Some(area)) = (was, now, self.work_area(output)) {
            if was.size != now.size {
                // What the panel and the margins take is the same as before.
                let before = Rectangle::new(was.loc + (area.loc - now.loc), was.size - (now.size - area.size));
                let (before, area) = (self.without_frame(window, before), self.without_frame(window, area));
                let size = self.fitted(window, r.size, self.work_area(output).unwrap_or(area));
                return Rectangle::new(layout::same_share(r, before, size, area), size);
            }
        }
        let r = Rectangle::new(r.loc + delta, r.size);
        let center = r.loc.to_f64() + r.size.to_f64().to_point().downscale(2.0);
        if self.desk.space.output_geometry(output).is_some_and(|g| g.to_f64().contains(center)) {
            // #EDE-317: an output that got narrower (a rotation, a smaller
            // mode) slides the window back into its work area.
            return self.work_area(output).map_or(r, |area| {
                let r = Rectangle::new(r.loc, self.fitted(window, r.size, area));
                Rectangle::new(slid_into(r, self.without_frame(window, area)), r.size)
            });
        }
        self.reopened(window, r, output)
    }

    /// `r` at a free spot on `output`, cut to its work area.
    pub(crate) fn reopened(&self, window: &Window, r: Rect, output: &Output) -> Rect {
        let size = self.work_area(output).map_or(r.size, |area| self.fitted(window, r.size, area));
        self.free_spot(window, size, output).map_or(r, |loc| Rectangle::new(loc, size))
    }

    /// The output's area minus exclusive layer-shell zones (a panel), inset
    /// by `[windows] panel_margin` on every side (the IDE look, #EDE-48),
    /// in space coordinates.
    pub fn work_area(&self, output: &Output) -> Option<Rect> {
        let geo = self.desk.space.output_geometry(output)?;
        let zone = layer_map_for_output(output).non_exclusive_zone();
        Some(layout::inset(Rectangle::new(geo.loc + zone.loc, zone.size), self.config.windows.panel_margin))
    }

    pub fn output_at(&self, p: Point<f64, Logical>) -> Option<Output> {
        self.desk.space.output_under(p).next().cloned().or_else(|| self.primary_output())
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<Window> {
        self.desk.space.elements().chain(self.desk.unmapped.iter()).find(|w| w.wl_surface().is_some_and(|s| *s == *surface)).cloned()
    }

    /// The topmost surface under `pos`: overlay/top layers, then windows, then
    /// bottom/background layers, with that surface's origin.
    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.desk.space.output_under(pos).next()?;
        let output_geo = self.desk.space.output_geometry(output)?;
        if self.is_locked() {
            // Only the lock client, nothing behind it.
            let lock = self.lock_surface_on(output)?;
            return Some((lock, output_geo.loc.to_f64()));
        }
        if let Some(window) = self.fullscreen_on(output) {
            // #EDE-103: the output draws only that window (and its popups):
            // nothing hidden behind it takes the pointer. #EDE-107: but a
            // sealed prompt, drawn above it; #EDE-225: and the shell's
            // overlays under that (the switcher's tiles).
            let layers = layer_map_for_output(output);
            let prompt = sealed_prompt_under(&layers, output_geo.loc, pos, is_sealed_prompt).or_else(|| sealed_prompt_under(&layers, output_geo.loc, pos, is_above_fullscreen));
            drop(layers);
            if prompt.is_some() {
                return prompt;
            }
            let location = self.desk.space.element_location(&window)? - window.geometry().loc;
            return window.surface_under(pos - location.to_f64(), WindowSurfaceType::ALL).map(|(s, p)| (s, (p + location).to_f64()));
        }
        let layers = layer_map_for_output(output);
        let above = layers_above_windows(&layers, output_geo.loc, pos);
        if above.is_some() {
            return above;
        }
        // #EDE-103: a server-side bar (or its resize band) is the
        // compositor's: the window drawn under it takes neither press nor hover.
        if self.window_frame_under(pos).is_some() {
            return None;
        }
        self.desk.space
            .element_under(pos)
            .and_then(|(window, location)| window.surface_under(pos - location.to_f64(), WindowSurfaceType::ALL).map(|(s, p)| (s, (p + location).to_f64())))
            .or_else(|| layer_surface_under(&layers, output_geo.loc, WlrLayer::Bottom, pos))
            .or_else(|| layer_surface_under(&layers, output_geo.loc, WlrLayer::Background, pos))
    }

    /// Whether the shell draws a layer surface, or a popup of one, above
    /// the windows at `pos` (a toast, the start menu). A press there is the
    /// shell's, never a title bar's under it (#EDE-119). A fullscreen window
    /// hides those layers (#EDE-103).
    pub fn layer_above_windows(&self, pos: Point<f64, Logical>) -> bool {
        let Some(output) = self.desk.space.output_under(pos).next() else { return false };
        let Some(output_geo) = self.desk.space.output_geometry(output) else { return false };
        if self.is_locked() || self.fullscreen_on(output).is_some() {
            return false;
        }
        layers_above_windows(&layer_map_for_output(output), output_geo.loc, pos).is_some()
    }

    /// Raises `window` and gives it keyboard focus; `None` clears focus.
    pub fn focus(&mut self, desk: DeskId, window: Option<Window>) {
        if self.desk_locked(desk) {
            // Windows (a new one mapping, a click) never take focus from
            // the lock screen.
            return;
        }
        if self.exclusive_prompt().is_some() {
            // Nor from an Exclusive prompt (#EDE-82): what had the keyboard
            // before it gets it back when the prompt closes.
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let keyboard = self.desk(desk).seat.get_keyboard().unwrap();
        if let Some(window) = &window {
            // #AOS-15: a dialog comes with the window it belongs to.
            for parent in self.ancestors(window) {
                self.raise_quietly(&parent);
            }
            self.desk_mut(desk).space.raise_element(window, true);
            #[cfg(feature = "xwayland")]
            if let (Some(xwm), Some(x11)) = (self.xwm.as_mut(), window.x11_surface()) {
                let _ = xwm.raise_window(x11);
            }
            // #EDE-253: Always on Top stays in front of what was raised.
            if desk == DeskId::PERSON {
                self.restack_above();
            }
        } else {
            for w in self.desk(desk).space.elements() {
                w.set_activated(false);
            }
        }
        // A fresh X11 window has no wl_surface until Xwayland associates
        // one; focus follows then (see the xwayland shell handler). One
        // back from the taskbar still names the surface Xwayland destroyed
        // when it was minimized (#EDE-122): it waits for its new one too.
        let surface = window.as_ref().and_then(|w| w.wl_surface()).map(|s| s.into_owned()).filter(|s| s.alive());
        #[cfg(feature = "xwayland")]
        {
            self.desk_mut(desk).pending_x11_focus = window.as_ref().filter(|_| surface.is_none()).and_then(|w| w.x11_surface().cloned());
        }
        #[cfg(feature = "xwayland")]
        let unset = surface.is_none();
        keyboard.set_focus(self, surface, serial);
        // The seat reports no change when the keyboard goes to nothing, so
        // X's own focus is told here (#EDE-122): else the X11 window that
        // gets the keyboard back next would still count as holding it.
        #[cfg(feature = "xwayland")]
        if unset {
            self.sync_x11_focus(None);
        }
        if let Some(w) = &window {
            // #EDE-255: the focus answers the window's call for attention.
            let mut st = window_state(w);
            if st.urgent {
                st.urgent = false;
                set_window_state(w, st);
            }
            self.window_event(ede_protocol::events::WINDOW_FOCUSED, w);
        }
        for w in self.desk(desk).space.elements() {
            if let Some(t) = w.toplevel() {
                t.configure_changed();
            }
        }
    }

    /// #EDE-255: `window` asks for the person's attention (Muffin's
    /// `window-demands-attention` / `window-marked-urgent`): urgent until it
    /// is focused; the focused window is never urgent.
    pub fn mark_urgent(&mut self, window: &Window) {
        if self.focused_window(DeskId::PERSON).as_ref() == Some(window) {
            return;
        }
        // #EDE-277: an X11 window given the focus before Xwayland handed
        // it a surface holds it already (the keyboard follows on
        // `surface_associated`): its call came in with the focus.
        #[cfg(feature = "xwayland")]
        if window.x11_surface().is_some() && self.desk.pending_x11_focus.as_ref() == window.x11_surface() {
            return;
        }
        let mut st = window_state(window);
        if st.urgent {
            return;
        }
        st.urgent = true;
        set_window_state(window, st);
        self.window_event(ede_protocol::events::WINDOW_CHANGED, window);
    }

    pub fn focused_window(&self, desk: DeskId) -> Option<Window> {
        let focus = self.desk(desk).seat.get_keyboard()?.current_focus()?;
        self.window_for_surface(&focus)
    }

    /// Moves `window` to `loc` in the space; X11 windows also learn where
    /// they are (their position is part of their state).
    pub fn move_window(&mut self, window: &Window, loc: Point<i32, Logical>, activate: bool) {
        self.desk.space.map_element(window.clone(), loc, activate);
        self.restack_dialogs();
        #[cfg(feature = "xwayland")]
        if let Some(x11) = window.x11_surface() {
            let _ = x11.configure(Some(Rectangle::new(loc, x11.last_configure().size)));
        }
    }

    /// [`Self::move_window`] where it stands in the stack: who is in front
    /// and who is activated stay (a display change, #EDE-139).
    pub fn relocate_window(&mut self, window: &Window, loc: Point<i32, Logical>) {
        self.remap(window, loc);
        #[cfg(feature = "xwayland")]
        if let Some(x11) = window.x11_surface() {
            let _ = x11.configure(Some(Rectangle::new(loc, x11.last_configure().size)));
        }
    }

    /// `size` cut to what `area` holds beside `window`'s title bar, never
    /// below its own minimum.
    pub(crate) fn fitted(&self, window: &Window, size: Size<i32, Logical>, area: Rect) -> Size<i32, Logical> {
        let room = self.without_frame(window, area).size;
        let (min, _) = size_limits(window);
        (size.w.min(room.w.max(min.w)), size.h.min(room.h.max(min.h))).into()
    }

    /// Asks a floating `window` to take `rect`.
    pub(crate) fn resize_floating(&self, window: &Window, rect: Rect) {
        self.configure_window(window, Some(rect), None, false);
    }

    /// First buffer arrived: pick a spot on the pointer's output and map.
    /// #AOS-18: `floats` = it opens neither maximized nor fullscreen, so
    /// one bigger than the work area is asked to shrink into it (Muffin's
    /// rule), down to its own minimum size.
    pub fn place_new_window(&mut self, desk: DeskId, window: Window, floats: bool) {
        self.desk_mut(desk).unmapped.retain(|w| w != &window);
        let pointer = self.desk(desk).seat.get_pointer().unwrap().current_location();
        let mut st = window_state(&window);
        st.workspace = self.desk(desk).workspaces.active;
        set_window_state(&window, st);
        let fh = self.frame_height(&window);
        let mut shrink = None;
        let parent = self.parent_of(&window);
        let over = parent.as_ref().and_then(|p| self.over_parent(p, window.geometry().size));
        let output = over.map(|(o, _)| o).or_else(|| self.output_at(pointer));
        let loc = match output.as_ref().and_then(|o| self.work_area(o)) {
            Some(area) => {
                let taken: Vec<_> = self.desk(desk).space.elements().filter_map(|w| self.desk(desk).space.element_location(w)).collect();
                let mut size = window.geometry().size;
                // A frameless window of exactly the screen's size (a
                // borderless game) means to cover it.
                let covers = fh == 0 && output.as_ref().and_then(|o| self.desk.space.output_geometry(o)).is_some_and(|g| g.size == size);
                if floats && !covers {
                    let fitted = self.fitted(&window, size, area);
                    if fitted != size {
                        shrink = Some(fitted);
                        size = fitted;
                    }
                }
                size.h += fh;
                let over = parent.as_ref().and_then(|p| self.over_parent(p, size));
                let mut at = over.map_or_else(|| layout::place_new(size, area, &taken, 32), |(_, at)| at);
                at.y += fh;
                at
            }
            None => (0, fh).into(),
        };
        // #EDE-82, #EDE-76: only a window of the focused app, one the
        // person launched or a portal's dialog (it answers what the person
        // just did, Muffin maps it in front) takes the keyboard; never from
        // a prompt.
        let person = self.person_started(&window) || self.is_portal_dialog(&window);
        // One whose window is out of sight waits with it (#AOS-15).
        let hidden = parent.clone().filter(|p| self.desk.space.element_location(p).is_none());
        let takes = hidden.is_none() && (self.takes_keyboard(&window) || (person && self.exclusive_prompt().is_none()));
        self.move_window(&window, loc, takes);
        if let Some(size) = shrink {
            self.resize_floating(&window, Rectangle::new(loc, size));
        }
        self.send_preferred_scale(&window);
        self.window_event(ede_protocol::events::WINDOW_OPENED, &window);
        if takes {
            self.focus(desk, Some(window.clone()));
        } else {
            self.keep_behind(&window);
        }
        if let Some(parent) = &parent {
            self.join_parent(&window, parent);
        }
        if let Some(parent) = hidden {
            self.mark_urgent(&parent);
        }
    }

    /// Tells a window's surface the fractional scale of the output under
    /// its centre (wp-fractional-scale), so HiDPI clients draw crisply.
    pub fn send_preferred_scale(&self, window: &Window) {
        let Some(surface) = window.wl_surface() else { return };
        let geo = self.desk.space.element_geometry(window).unwrap_or_else(|| Rectangle::from_size(window.geometry().size));
        let center = geo.loc.to_f64() + geo.size.to_f64().to_point().downscale(2.0);
        let Some(output) = self.output_at(center) else { return };
        let scale = output.current_scale().fractional_scale();
        smithay::wayland::compositor::with_states(&surface, |states| {
            smithay::wayland::fractional_scale::with_fractional_scale(states, |f| f.set_preferred_scale(scale));
        });
    }

    /// Gives `window` the geometry `rect` with the xdg states of `tile`
    /// (`None` = floating), on either shell.
    fn configure_window(&self, window: &Window, rect: Option<Rect>, tile: Option<Tile>, fullscreen: bool) {
        if let Some(t) = window.toplevel() {
            t.with_pending_state(|s| {
                s.size = rect.map(|r| r.size);
                for st in TILE_STATES {
                    s.states.unset(st);
                }
                s.states.unset(xdg_toplevel::State::Maximized);
                s.states.unset(xdg_toplevel::State::Fullscreen);
                if fullscreen {
                    s.states.set(xdg_toplevel::State::Fullscreen);
                } else if tile == Some(Tile::Maximized) {
                    s.states.set(xdg_toplevel::State::Maximized);
                } else if let Some(t) = tile {
                    for st in tile_edges(t) {
                        s.states.set(st);
                    }
                }
            });
            t.configure_changed();
        }
        #[cfg(feature = "xwayland")]
        if let Some(x11) = window.x11_surface() {
            let _ = x11.set_fullscreen(fullscreen);
            let _ = x11.set_maximized(tile == Some(Tile::Maximized));
            if let Some(rect) = rect {
                let _ = x11.configure(Some(rect));
            }
        }
    }

    /// Tiles `window` into `tile` on the output under its centre, remembering
    /// the floating geometry the first time.
    /// `false` = it stays as it was ([`Self::can_tile`]).
    pub fn tile(&mut self, window: &Window, tile: Tile) -> bool {
        let Some(geo) = self.desk.space.element_geometry(window) else { return false };
        let center = geo.loc.to_f64() + geo.size.to_f64().to_point().downscale(2.0);
        match self.output_at(center) {
            Some(output) => self.tile_on(window, tile, &output),
            None => false,
        }
    }

    /// Can `window` take `tile` in `area` (Muffin's `meta_window_can_tile`
    /// and `recalc_features`)? Not with a fixed size (minimum = maximum);
    /// a half or quarter needs room for its minimum size, maximizing a
    /// work area larger than it. The maximum size is no bar: the window
    /// is handed the whole tile, as Muffin does.
    pub fn can_tile(&self, window: &Window, tile: Tile, area: Rect) -> bool {
        let (min, max) = size_limits(window);
        if max.w > 0 && max.h > 0 && min == max {
            return false;
        }
        let room = self.without_frame(window, tile.rect(area)).size;
        if tile == Tile::Maximized {
            min.w < room.w && min.h < room.h
        } else {
            min.w <= room.w && min.h <= room.h
        }
    }

    /// [`Self::tile`] on `output`, whichever output its old tile's centre
    /// lies on now (#EDE-139: the outputs moved under it).
    pub fn tile_on(&mut self, window: &Window, tile: Tile, output: &Output) -> bool {
        let Some(geo) = self.desk.space.element_geometry(window) else { return false };
        let Some(area) = self.work_area(output) else { return false };
        let mut st = window_state(window);
        if st.fullscreen.is_some() {
            return false;
        }
        // A tile it holds already follows its area whatever the hints.
        if st.tile != Some(tile) && !self.can_tile(window, tile, area) {
            return false;
        }
        if st.tile.is_none() {
            st.restore = Some(geo);
        }
        let was_maximized = st.tile == Some(Tile::Maximized);
        st.tile = Some(tile);
        set_window_state(window, st);
        let rect = self.without_frame(window, tile.rect(area));
        self.configure_window(window, Some(rect), Some(tile), false);
        self.remap(window, rect.loc);
        // #EDE-254: the taskbar's menu says Maximize or Unmaximize.
        if was_maximized != (tile == Tile::Maximized) {
            self.window_event(ede_protocol::events::WINDOW_CHANGED, window);
        }
        true
    }

    /// `output`'s work area changed (a panel's exclusive zone came, changed
    /// or went, #EDE-139): its tiled and maximized windows fill the new one,
    /// in place (who is in front stays).
    pub fn refit_tiles(&mut self, output: &Output) {
        for w in self.desk.space.elements().cloned().collect::<Vec<_>>() {
            let Some(tile) = window_state(&w).tile else { continue };
            let Some(geo) = self.desk.space.element_geometry(&w) else { continue };
            let center = geo.loc.to_f64() + geo.size.to_f64().to_point().downscale(2.0);
            if self.desk.space.output_under(center).next() == Some(output) {
                self.tile(&w, tile);
            }
        }
    }

    /// `rect` minus the title bar at its top (what the window itself gets).
    pub fn without_frame(&self, window: &Window, rect: Rect) -> Rect {
        let fh = self.frame_height(window);
        Rectangle::new((rect.loc.x, rect.loc.y + fh).into(), (rect.size.w, (rect.size.h - fh).max(1)).into())
    }

    /// Back to the floating geometry it had before tiling; `at` overrides the
    /// location (a drag pulling it off a tile).
    pub fn untile(&mut self, window: &Window, at: Option<Point<i32, Logical>>) {
        let mut st = window_state(window);
        let Some(was) = st.tile.take() else { return };
        let restore = st.restore.take();
        set_window_state(window, st);
        let loc = at.or(restore.map(|r| r.loc));
        let rect = restore.map(|r| Rectangle::new(loc.unwrap_or(r.loc), r.size));
        self.configure_window(window, rect, None, false);
        if let Some(loc) = loc {
            self.remap(window, loc);
        }
        if was == Tile::Maximized {
            self.window_event(ede_protocol::events::WINDOW_CHANGED, window);
        }
    }

    /// The person is about to resize `window`: a tile floats from the size
    /// it has. `false` = it has none of its own to change, maximized or
    /// fullscreen (Muffin's `META_WINDOW_ALLOWS_RESIZE`).
    pub fn float_to_resize(&mut self, window: &Window) -> bool {
        let mut st = window_state(window);
        if st.fullscreen.is_some() || st.tile == Some(Tile::Maximized) {
            return false;
        }
        if st.tile.take().is_some() {
            st.restore = None;
            set_window_state(window, st);
            self.configure_window(window, self.desk.space.element_geometry(window), None, false);
        }
        true
    }

    /// Fullscreen covers the whole output, panel included, and the output
    /// then draws only that window (games, video).
    pub fn set_fullscreen(&mut self, window: &Window, on: bool) {
        self.set_fullscreen_on(window, on, None);
    }

    /// [`Self::set_fullscreen`] on `wanted`, the output the app named; one
    /// fullscreen elsewhere moves there. None = the one it is on.
    pub fn set_fullscreen_on(&mut self, window: &Window, on: bool, wanted: Option<&Output>) {
        let mut st = window_state(window);
        let wanted = wanted.filter(|w| self.desk.space.outputs().any(|o| o == *w));
        if on == st.fullscreen.is_some() {
            if let (true, Some(output)) = (on, wanted) {
                self.fit_fullscreen(window, output);
            }
            return;
        }
        if on {
            let Some(geo) = self.desk.space.element_geometry(window).or_else(|| {
                let p = self.desk.seat.get_pointer().unwrap().current_location();
                Some(Rectangle::new(p.to_i32_round(), window.geometry().size))
            }) else {
                return;
            };
            let center = geo.loc.to_f64() + geo.size.to_f64().to_point().downscale(2.0);
            let Some(out) = wanted.cloned().or_else(|| self.output_at(center)).and_then(|o| self.desk.space.output_geometry(&o)) else { return };
            st.fullscreen = Some(geo);
            set_window_state(window, st);
            self.configure_window(window, Some(out), None, true);
            // #EDE-82: a window in the background goes fullscreen where it
            // is, behind the one being typed into.
            let takes = self.takes_keyboard(window);
            self.remap(window, out.loc);
            if takes {
                self.focus(self.desk_of_window(window), Some(window.clone()));
            }
        } else {
            let back = st.fullscreen.take();
            set_window_state(window, st);
            match (st.tile, back) {
                (Some(tile), _) => {
                    let center = back.map(|b| b.loc.to_f64()).unwrap_or_default();
                    if let Some(area) = self.output_at(center).and_then(|o| self.work_area(&o)) {
                        let rect = self.without_frame(window, tile.rect(area));
                        self.configure_window(window, Some(rect), Some(tile), false);
                        self.remap(window, rect.loc);
                    }
                }
                (None, Some(back)) => {
                    self.configure_window(window, Some(back), None, false);
                    self.remap(window, back.loc);
                }
                (None, None) => {}
            }
        }
        // #EDE-352: in or out of full screen is told (the shell's space view's button and Escape follow it).
        self.window_event(ede_protocol::events::WINDOW_CHANGED, window);
    }

    /// A fullscreen `window` covers `output` as it is now (its mode, scale
    /// or place changed, or the window came over from another, #EDE-139).
    pub fn fit_fullscreen(&mut self, window: &Window, output: &Output) {
        let Some(out) = self.desk.space.output_geometry(output) else { return };
        self.configure_window(window, Some(out), None, true);
        self.remap(window, out.loc);
    }

    /// The output background until the shell draws a wallpaper; black
    /// while locked (behind the lock surface, or instead of it).
    pub fn clear_color(&self) -> [f32; 4] {
        if self.is_locked() {
            return [0.0, 0.0, 0.0, 1.0];
        }
        self.config.background_rgba().unwrap_or([0.04, 0.04, 0.04, 1.0])
    }

    /// The window filling `output` fullscreen: the topmost window on it,
    /// when that one is fullscreen (#EDE-82: one behind another window
    /// never hides what is typed into). X11 menus and tooltips do not count.
    pub fn fullscreen_on(&self, output: &Output) -> Option<Window> {
        let out = self.desk.space.output_geometry(output)?;
        let top = self.desk.space.elements().rev().find(|w| {
            #[cfg(feature = "xwayland")]
            if w.x11_surface().is_some_and(|x| x.is_override_redirect()) {
                return false;
            }
            self.desk.space.element_geometry(w).is_some_and(|g| g.overlaps(out))
        })?;
        (window_state(top).fullscreen.is_some() && self.desk.space.element_location(top) == Some(out.loc)).then(|| top.clone())
    }

    /// Where a move that ends at `pointer` would tile `window`, if it may
    /// ([`layout::tile_zone`], [`Self::can_tile`]): the tile and the
    /// rectangle it covers, its title bar included.
    pub fn drop_tile(&self, window: &Window, pointer: Point<f64, Logical>) -> Option<(Tile, Rect)> {
        let w = &self.config.windows;
        if !w.edge_tiling || window_state(window).tile.is_some() {
            return None;
        }
        let area = self.output_at(pointer).and_then(|o| self.work_area(&o))?;
        let tile = layout::tile_zone(pointer, area, w.edge_tiling_px, w.corner_px)?;
        self.can_tile(window, tile, area).then(|| (tile, tile.rect(area)))
    }

    /// The floating size a window returns to, if it is tiled.
    pub fn restore_size(&self, window: &Window) -> Option<Size<i32, Logical>> {
        window_state(window).restore.map(|r| r.size)
    }

    /// Asks the focused window to close (Alt+F4).
    pub fn close_focused(&mut self) {
        let Some(w) = self.focused_window(DeskId::PERSON) else { return };
        self.close_window(&w);
    }

    /// Asks `w` to close (it may ask the person first).
    pub fn close_window(&mut self, w: &Window) {
        if let Some(t) = w.toplevel() {
            t.send_close();
        }
        #[cfg(feature = "xwayland")]
        if let Some(x11) = w.x11_surface() {
            let _ = x11.close();
        }
    }
}

/// The topmost surface of `layer` under `pos`, with its origin. `origin` is
/// the output's place in the space.
fn layer_surface_under(layers: &LayerMap, origin: Point<i32, Logical>, layer: WlrLayer, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
    layers.layer_under(layer, pos - origin.to_f64()).and_then(|l| {
        let loc = layers.layer_geometry(l)?.loc + origin;
        l.surface_under(pos - loc.to_f64(), WindowSurfaceType::ALL).map(|(s, p)| (s, (p + loc).to_f64()))
    })
}

/// The topmost layer `which` picks under `pos` (a sealed prompt, a shell
/// overlay), or its popup: what a fullscreen window does not hide
/// (#EDE-107, #EDE-225).
fn sealed_prompt_under(layers: &LayerMap, origin: Point<i32, Logical>, pos: Point<f64, Logical>, which: fn(&smithay::desktop::LayerSurface) -> bool) -> Option<(WlSurface, Point<f64, Logical>)> {
    layers.layers().rev().filter(|l| which(l)).find_map(|l| {
        let loc = layers.layer_geometry(l)?.loc + origin;
        l.surface_under(pos - loc.to_f64(), WindowSurfaceType::ALL).map(|(s, p)| (s, (p + loc).to_f64()))
    })
}

/// What the shell draws above every window at `pos`: a popup of an overlay
/// or top layer (the scene draws a layer's popups above the whole layer, so
/// they take the hit first), then those layers themselves.
fn layers_above_windows(layers: &LayerMap, origin: Point<i32, Logical>, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
    let popup = |layer| {
        layers.layers_on(layer).rev().find_map(|l| {
            let loc = layers.layer_geometry(l)?.loc + origin;
            l.surface_under(pos - loc.to_f64(), WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE).map(|(s, p)| (s, (p + loc).to_f64()))
        })
    };
    // #EDE-213: a sealed surface and its popups first, as the scene draws
    // them above every other layer's popups.
    sealed_under(layers, origin, pos)
        .or_else(|| popup(WlrLayer::Overlay))
        .or_else(|| popup(WlrLayer::Top))
        .or_else(|| layer_surface_under(layers, origin, WlrLayer::Overlay, pos))
        .or_else(|| layer_surface_under(layers, origin, WlrLayer::Top, pos))
}

/// The topmost sealed overlay or top layer (any `arcos-sealed`
/// surface, prompt or not) under `pos`, or one of its popups.
fn sealed_under(layers: &LayerMap, origin: Point<i32, Logical>, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
    let upper = |l: &&smithay::desktop::LayerSurface| matches!(l.layer(), WlrLayer::Overlay | WlrLayer::Top) && crate::sealed::layer_origin(l).sealed;
    let on = |kinds| {
        layers.layers().rev().filter(upper).find_map(|l| {
            let loc = layers.layer_geometry(l)?.loc + origin;
            l.surface_under(pos - loc.to_f64(), kinds).map(|(s, p)| (s, (p + loc).to_f64()))
        })
    };
    on(WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE).or_else(|| on(WindowSurfaceType::ALL))
}

pub(crate) const TILE_STATES: [xdg_toplevel::State; 4] =
    [xdg_toplevel::State::TiledLeft, xdg_toplevel::State::TiledRight, xdg_toplevel::State::TiledTop, xdg_toplevel::State::TiledBottom];

/// The edges a tile touches neighbours on (xdg `tiled_*` = no rounded corners
/// or shadow on that side).
fn tile_edges(tile: Tile) -> Vec<xdg_toplevel::State> {
    use xdg_toplevel::State::*;
    match tile {
        Tile::Maximized => vec![],
        Tile::Left => vec![TiledLeft, TiledTop, TiledBottom],
        Tile::Right => vec![TiledRight, TiledTop, TiledBottom],
        Tile::Top => vec![TiledTop, TiledLeft, TiledRight],
        Tile::Bottom => vec![TiledBottom, TiledLeft, TiledRight],
        Tile::TopLeft => vec![TiledLeft, TiledTop],
        Tile::TopRight => vec![TiledRight, TiledTop],
        Tile::BottomLeft => vec![TiledLeft, TiledBottom],
        Tile::BottomRight => vec![TiledRight, TiledBottom],
    }
}

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// The desk its socket belongs to; the person's unless said otherwise.
    pub desk: DeskId,
    /// #EDE-162: its space draws on the GPU (decided when it connected): it
    /// sees the spaces' linux-dmabuf and drm-syncobj ([`crate::desk::on_gpu_space`]).
    pub gpu: bool,
    /// #EDE-172: the process that connected the person's socket, as it
    /// connected ([`crate::peer::Peer::of_socket`]); `None` for the
    /// compositor's own clients (Xwayland, a space's, a test's pair).
    pub peer: Option<Arc<crate::peer::Peer>>,
    /// #EDE-172 (P3): that process is an installed input method
    /// ([`crate::InputMethods::admits`]): it sees the virtual keyboard and
    /// input-method managers. Set only there, and on a headless test's
    /// own pair ([`crate::backend::headless::Harness::connect_input_method`]).
    pub input_method: bool,
    /// #EDE-172 (P4): the compositor made this client for one of its
    /// helpers ([`crate::helpers`]): what it is, by construction.
    pub helper: Option<crate::helpers::Kind>,
    /// That helper's process, once it was started (0 = not known: the
    /// shell its supervisor starts). A socket pair's credentials name the
    /// compositor itself.
    pub helper_pid: std::sync::atomic::AtomicU32,
    /// #EDE-322 (PR C): its Exclusive top or overlay layer was taken as
    /// OnDemand (logged once).
    pub exclusive_downgraded: std::sync::OnceLock<()>,
}

/// #EDE-172 (P4): the process behind `client`: the helper's the compositor
/// recorded for a client it made ([`ClientState::helper_pid`]), else its
/// socket's credentials; 0 = not known.
pub fn client_pid(dh: &DisplayHandle, client: &smithay::reexports::wayland_server::Client) -> u32 {
    match client.get_data::<ClientState>() {
        Some(state) if state.helper.is_some() => state.helper_pid.load(std::sync::atomic::Ordering::Relaxed),
        _ => client.get_credentials(dh).map(|c| c.pid as u32).unwrap_or(0),
    }
}

/// Clients that went away, in this process (every compositor of a test
/// binary counts here: each compares with the count it saw last).
static CLIENTS_GONE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {
        CLIENTS_GONE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The client's minimum and maximum size (0 = none): xdg-shell's, or an
/// X11 window's `WM_NORMAL_HINTS`.
pub fn size_limits(window: &Window) -> (Size<i32, Logical>, Size<i32, Logical>) {
    if let Some(xdg) = window.toplevel() {
        return smithay::wayland::compositor::with_states(xdg.wl_surface(), |states| {
            let mut guard = states.cached_state.get::<smithay::wayland::shell::xdg::SurfaceCachedState>();
            let data = guard.current();
            (data.min_size, data.max_size)
        });
    }
    #[cfg(feature = "xwayland")]
    if let Some(x11) = window.x11_surface() {
        return (x11.min_size().unwrap_or_default(), x11.max_size().unwrap_or_default());
    }
    (Size::default(), Size::default())
}

/// `r`'s place moved the least to lie inside `area`; a window bigger than
/// the area keeps its top-left corner on the area's.
pub(crate) fn slid_into(r: Rect, area: Rect) -> Point<i32, Logical> {
    let axis = |at: i32, len: i32, start: i32, size: i32| if len >= size { start } else { at.clamp(start, start + size - len) };
    (axis(r.loc.x, r.size.w, area.loc.x, area.size.w), axis(r.loc.y, r.size.h, area.loc.y, area.size.h)).into()
}

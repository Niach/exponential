//! The real session: libseat for device access and VT switching, udev for
//! GPU discovery and hotplug, DRM/KMS + GBM + GLES per connector, libinput
//! for input. Outputs line up left to right in connector order; unplugging
//! one moves its windows onto a remaining output.
//!
//! Structure follows smithay's anvil (MIT, Copyright (c) 2017 Victor Berger
//! and Smithay contributors), cut down to what eDE needs today: one render
//! GPU (the primary), no DRM leases. Explicit sync for NVIDIA comes with
//! Xwayland in #NEW-102. #EDE-18: the mode from `[[outputs]]`, a live
//! modeset through [`Ede::set_mode`], and a per-output dmabuf feedback
//! with a scanout tranche of the primary plane's formats, sent to a
//! fullscreen window so games and video allocate buffers the DRM
//! compositor can put straight on the plane (direct scanout). A connector
//! that changes while connected (a VM window resized: VirtualBox's
//! VBoxDRMClient and VMware push a new preferred mode through vmwgfx and
//! raise a hotplug; a monitor re-reading its EDID) follows its new
//! preferred mode unless `[[outputs]]` pins one it still offers. Frames on
//! a GPU without IN_FENCE_FD (vmwgfx, virtio-gpu, llvmpipe) wait for the
//! renderer before the flip, else the host shows them half drawn.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    rc::Rc,
    time::Duration,
};

use smithay::{
    backend::{
        allocator::{
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc,
        },
        drm::{
            compositor::{FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
        },
        egl::{EGLDevice, EGLDisplay},
        input::InputEvent,
        libinput::LibinputInputBackend,
        renderer::{
            element::memory::MemoryRenderBuffer,
            gles::GlesRenderer,
            multigpu::{gbm::GbmGlesBackend, GpuManager, MultiRenderer},
            ImportDma, ImportMemWl,
        },
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    output::{Mode as WlMode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            EventLoop, RegistrationToken,
        },
        drm::{
            control::{connector, crtc, Device as _, Mode, ModeTypeFlags},
            ClientCapability, Device as _,
        },
        input::Libinput,
        rustix::fs::OFlags,
        wayland_server::Display,
    },
    utils::{DeviceFd, Physical, Point},
    wayland::{
        dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
        drm_syncobj::{supports_syncobj_eventfd, DrmSyncobjState},
    },
};

use super::{cursor::Cursor, OutputElements};
use crate::{config::Config, state::Ede};

/// 10-bit first when the display takes it, else 8-bit.
const COLOR_FORMATS: &[Fourcc] = &[Fourcc::Abgr2101010, Fourcc::Argb2101010, Fourcc::Abgr8888, Fourcc::Argb8888];

type UdevRenderer<'a> = MultiRenderer<'a, 'a, GbmGlesBackend<GlesRenderer, DrmDeviceFd>, GbmGlesBackend<GlesRenderer, DrmDeviceFd>>;
/// A queued flip carries the presentation feedback of what it shows
/// (#EXP-2568), marked presented at its vblank.
type Feedback = Option<smithay::desktop::utils::OutputPresentationFeedback>;
type GbmDrmOutput = DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, Feedback, DrmDeviceFd>;
type GbmDrmOutputManager = DrmOutputManager<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, Feedback, DrmDeviceFd>;

/// Which device + CRTC an [`Output`] is, kept in its user data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OutputId {
    node: DrmNode,
    crtc: crtc::Handle,
}

struct Surface {
    output: Output,
    connector: connector::Handle,
    drm_output: GbmDrmOutput,
    /// A page flip is queued; the next render waits for its vblank.
    queued: bool,
    /// An idle re-check is scheduled (nothing changed last time).
    idle_timer: Option<RegistrationToken>,
    /// What a fullscreen window hears: render formats, then the primary
    /// plane's formats as a scanout tranche (`None` = no feedback).
    feedback: Option<(DmabufFeedback, DmabufFeedback)>,
    /// The HOTSPOT_X/Y last given to the cursor planes (virtual GPUs only).
    hotspot: Option<Point<i32, Physical>>,
    /// The `color_profile` on the card now (#AOS-15); `None` = not written.
    calibrated: Option<Option<String>>,
}

struct Device {
    manager: GbmDrmOutputManager,
    surfaces: HashMap<crtc::Handle, Surface>,
    render_node: DrmNode,
    token: RegistrationToken,
    /// A virtual GPU that took DRM_CLIENT_CAP_CURSOR_PLANE_HOTSPOT: its
    /// cursor plane is the host's cursor, placed by its HOTSPOT_X/Y.
    cursor_hotspot: bool,
    /// A connector scan is due ([`RESCAN_DELAY`] after the last change).
    rescan_timer: Option<RegistrationToken>,
}

/// Connector changes come in bursts (a VM window being dragged pushes a new
/// layout every 250 ms, a monitor waking re-reads its EDID): one scan this
/// long after the last change, so a drag ends in one modeset.
const RESCAN_DELAY: Duration = Duration::from_millis(150);

pub struct Udev {
    session: LibSeatSession,
    primary_gpu: DrmNode,
    gpus: GpuManager<GbmGlesBackend<GlesRenderer, DrmDeviceFd>>,
    devices: HashMap<DrmNode, Device>,
    cursor: Cursor,
    cursor_buffers: Vec<(xcursor::parser::Image, MemoryRenderBuffer)>,
    /// Whether the outputs ever drew (#EDE-40).
    health: super::FrameHealth,
    /// Safe mode: software rendering on a real GPU is tolerated (#EDE-59),
    /// so a broken driver still gets a desktop to fix it from.
    safe_mode: bool,
}

type Shared = Rc<RefCell<Udev>>;

/// Runs eDE as the session's compositor until the loop stops; `autostart`
/// (if any) starts once clients can connect. `safe_mode` = the stock
/// settings run (`--safe-mode`, `EDE_SAFE_MODE`): software rendering is
/// tolerated on any GPU.
pub fn run(config: Config, config_path: Option<std::path::PathBuf>, autostart: Vec<String>, safe_mode: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut event_loop: EventLoop<'static, Ede> = EventLoop::try_new()?;
    let display: Display<Ede> = Display::new()?;

    let open_seat = || LibSeatSession::new().map_err(|e| format!("no seat session (run it from a TTY or a login manager): {e}"));
    let (session, notifier) = open_seat()?;
    let seat_name = session.seat();
    let ours = std::env::var("XDG_SESSION_ID").ok().filter(|id| !id.is_empty()).unwrap_or_else(|| "auto".into());
    // #EDE-370: a start that could not drive a display while logind does not
    // call this login active (a text console switched in front during the
    // start) is not a fault: arcos-session starts it again, and the
    // seat wait waits; only a failure while active gets safe mode.
    let failed = |reason: String| -> Box<dyn std::error::Error> {
        let ours_now = || super::activation::holder(&seat_name, &ours, super::activation::loginctl);
        if super::activation::still_ours(ours_now, std::thread::sleep, 4) {
            reason.into()
        } else {
            Box::new(super::activation::NotActive(format!("this login lost the displays during its start: {reason}")))
        }
    };
    // #EDE-218, #EDE-219: no GPU is opened before the seat is ours. An
    // inactive session's DRM device comes without DRM master, and the start
    // ended as "no GPU could be driven" and at the login screen. Logind
    // says when it is ours, not this session: see `activation`.
    let (session, notifier) = if session.is_active() {
        (session, notifier)
    } else {
        tracing::warn!("the seat is not active (the login manager has not switched to this session yet, or another session has the displays: the login screen after logind restarted, another VT); waiting for it before a GPU is opened");
        let since = std::time::Instant::now();
        let seat = super::activation::wait_for_seat(
            (session, notifier),
            |(session, _)| session.is_active(),
            |old| {
                // One seat session at a time: logind gives a session's
                // control to one connection.
                drop(old);
                open_seat()
            },
            || super::activation::holder(&seat_name, &ours, super::activation::loginctl),
            || super::activation::activate(&ours),
            std::thread::sleep,
            std::time::Instant::now,
            || super::activation::gave_up_message(&seat_name),
        )?;
        tracing::info!("the seat is active after {:.1?}", since.elapsed());
        seat
    };

    // The GPU everything renders on: `EDE_DRM_DEVICE`, else the card with
    // the displays (#EDE-59: a desktop whose monitors hang off the discrete
    // card while the firmware booted on the iGPU renders on the discrete
    // one, not through a copy per frame), else udev's boot GPU, else any.
    let cards = crate::doctor::read_drm_cards(Path::new("/sys/class/drm"));
    let primary_gpu = match std::env::var("EDE_DRM_DEVICE") {
        Ok(path) => {
            let node = DrmNode::from_path(path)?;
            super::render_node_for(None, node.node_with_type(NodeType::Render).and_then(Result::ok), node)
        }
        Err(_) => crate::doctor::primary_card(&cards)
            .and_then(|c| DrmNode::from_path(Path::new("/dev/dri").join(&c.name)).ok()?.node_with_type(NodeType::Render)?.ok())
            .or_else(|| primary_gpu(&seat_name).ok().flatten().and_then(|p| DrmNode::from_path(p).ok()?.node_with_type(NodeType::Render)?.ok()))
            .or_else(|| all_gpus(&seat_name).ok()?.into_iter().find_map(|p| DrmNode::from_path(p).ok()))
            .ok_or("no GPU found")?,
    };
    match crate::doctor::primary_card(&cards) {
        Some(card) => tracing::info!(
            "primary GPU {primary_gpu} ({} {}{}: {})",
            card.name,
            card.driver.as_deref().unwrap_or("unknown driver"),
            if card.boot_vga { ", boot GPU" } else { "" },
            if card.connected.is_empty() { "nothing connected".to_string() } else { card.connected.join(", ") }
        ),
        None => tracing::info!("primary GPU {primary_gpu}"),
    }

    let mut state = Ede::new(display, event_loop.handle(), event_loop.get_signal(), config);
    state.config_path = config_path;
    let socket = state.listen()?;
    tracing::info!("listening on {}", socket.to_string_lossy());
    std::env::set_var("WAYLAND_DISPLAY", &socket);
    if !autostart.is_empty() {
        state.autostart.push(autostart);
    }

    let udev = Rc::new(RefCell::new(Udev {
        session: session.clone(),
        primary_gpu,
        gpus: GpuManager::new(GbmGlesBackend::default())?,
        devices: HashMap::new(),
        cursor: Cursor::load(),
        cursor_buffers: Vec::new(),
        health: super::FrameHealth::default(),
        safe_mode,
    }));

    // Input.
    let mut libinput = Libinput::new_with_udev::<super::seat::SeatInterface<LibSeatSession>>(session.clone().into());
    crate::libinput_log::route(&libinput);
    libinput.udev_assign_seat(&seat_name).map_err(|()| "libinput could not take the seat")?;
    // The seat was lost again since the wait above (a VT switch in these
    // milliseconds): logind handed every input device over revoked; as
    // after any VT switch away, libinput lets go of them and finds them
    // again at the resume below.
    if !session.is_active() {
        libinput.suspend();
    }
    event_loop.handle().insert_source(LibinputInputBackend::new(libinput.clone()), move |event, _, state| {
        match &event {
            // #EDE-316, #EDE-323: which devices are virtual (uinput: any
            // process of the person's that may open /dev/uinput makes one).
            InputEvent::DeviceAdded { device } => {
                // #AOS-15: `[mouse]` and `[touchpad]` on it from the start.
                if let Some(pointer) = crate::pointer_devices::pointer(device) {
                    state.pointer_devices.add(pointer, &state.config.mouse, &state.config.touchpad);
                }
                if crate::secret::virtual_sysname(device.sysname()) {
                    let name = device.name();
                    let listed = state.ipc.consent.policy().input.virtual_devices.iter().any(|n| *n == name);
                    let person_can_make = crate::virtual_input::person_can_make_devices();
                    state.virtual_input.added(device.sysname(), &name, listed, person_can_make);
                } else {
                    // Review K4: a device on a bus the person's user can write.
                    use smithay::reexports::input::DeviceCapability;
                    let devnode = format!("/dev/input/{}", device.sysname());
                    if crate::virtual_input::person_can_write(std::path::Path::new(&devnode)) {
                        use crate::virtual_input::Controllable;
                        let mut kinds = Vec::new();
                        if device.has_capability(DeviceCapability::Keyboard) {
                            kinds.push(Controllable::Keyboard);
                        }
                        if device.has_capability(DeviceCapability::Pointer) {
                            kinds.push(Controllable::Mouse);
                        }
                        let as_virtual = state.ipc.consent.policy().input.writable_devices_as_virtual;
                        let name = device.name();
                        // Re-check K4: a press prompt up decided its
                        // warning without this one: it ends.
                        if state.virtual_input.added_writable(device.sysname(), &name, &devnode, &kinds, as_virtual) && state.sealed_prompt_kind() == Some(crate::virtual_input::Prompt::Press) {
                            state.close_press_prompts_for_device();
                        }
                    }
                }
            }
            InputEvent::DeviceRemoved { device } => {
                state.virtual_input.removed(device.sysname());
                state.pointer_devices.remove(device.sysname());
            }
            // #EDE-323: while a sealed prompt is up, a virtual device's
            // events reach it only as far as the prompt takes them
            // (`crate::virtual_input`): keys for a typed secret, nothing
            // for a press; the release of what was down before passes.
            _ if !virtual_admits(state, &event) => {
                tracing::debug!("an event of a virtual input device was dropped: a sealed prompt is up");
            }
            _ => state.process_input_event(event),
        }
    })?;

    // VT switches: pause the DRM devices and libinput while away.
    let u = udev.clone();
    event_loop.handle().insert_source(notifier, move |event, _, state| match event {
        SessionEvent::PauseSession => {
            tracing::info!("session paused");
            libinput.suspend();
            for device in u.borrow_mut().devices.values_mut() {
                device.manager.pause();
            }
        }
        SessionEvent::ActivateSession => {
            tracing::info!("session resumed");
            if let Err(e) = libinput.resume() {
                tracing::error!("libinput resume failed: {e:?}");
            }
            let nodes: Vec<_> = {
                let mut udev = u.borrow_mut();
                // Back from a VT switch or a suspend: every output draws a
                // whole first frame from fresh buffers, and the cursor
                // images are uploaded again. On NVIDIA without
                // NVreg_PreserveVideoMemoryAllocations the GPU forgot its
                // memory while asleep (#EDE-59; the doctor's "NVIDIA
                // sleep" row), so nothing cached before is trusted.
                udev.cursor_buffers.clear();
                let mut nodes = Vec::new();
                for (node, device) in udev.devices.iter_mut() {
                    // #AOS-22: a text console lights every screen; one that
                    // is switched off goes dark again.
                    let activated = device.manager.lock().activate(state.outputs_off.any_of(node.dev_id()));
                    if let Err(e) = &activated {
                        tracing::error!("DRM resume failed: {e}");
                    }
                    for s in device.surfaces.values_mut() {
                        s.drm_output.reset_buffers();
                        s.queued = false;
                        // Whoever had the screen may have written its own.
                        s.calibrated = None;
                    }
                    nodes.push((*node, activated.is_ok()));
                }
                nodes
            };
            for (node, activated) in nodes {
                for step in super::on_resume(activated) {
                    match step {
                        super::Resume::Scan => {
                            scan_connectors(&u, state, node);
                        }
                        super::Resume::Render => render_device(&u, state, node, false),
                    }
                }
            }
        }
    })?;

    // GPUs: the primary first, so outputs on other cards can render through it.
    let udev_backend = UdevBackend::new(&seat_name)?;
    let mut devices: Vec<_> = udev_backend.device_list().map(|(id, path)| (id, path.to_path_buf())).collect();
    let primary_id = primary_gpu.node_with_type(NodeType::Primary).and_then(|n| n.ok()).map(|n| n.dev_id());
    devices.sort_by_key(|(id, _)| *id != primary_gpu.dev_id() && primary_id != Some(*id));
    let mut failures: Vec<String> = Vec::new();
    // Connected displays that could not be driven.
    let mut dark: Vec<String> = Vec::new();
    for (id, path) in devices {
        let added = DrmNode::from_dev_id(id).map_err(|e| e.to_string()).and_then(|node| device_added(&udev, &mut state, node, &path).map_err(|e| e.to_string()));
        match added {
            Ok(failed) => dark.extend(failed),
            Err(e) => {
                tracing::warn!("skipping {}: {e}", path.display());
                failures.push(format!("{}: {e}", path.display()));
            }
        }
    }
    if udev.borrow().devices.is_empty() {
        // Nothing to draw on: stop here with every card's reason instead of
        // holding the seat's input devices (#EDE-59: a GPU whose driver
        // stack is broken says so on the recovery screen).
        return Err(failed(super::no_gpu_message(&failures)));
    }
    // #EDE-69: a display is there and none came up: the recovery screen says
    // why, never a black session. (No display at all is fine: one may come;
    // on another VT the scan at the switch back tries them again.)
    let active = udev.borrow().session.is_active();
    if let Some(reason) = super::all_dark_message(state.desk.space.outputs().count(), &dark).filter(|_| active) {
        return Err(failed(reason));
    }
    {
        let mut u = udev.borrow_mut();
        // The primary GPU must be a node a renderer was registered under
        // (#EDE-40: on a software EGL device the card's render node is not
        // what EGL names), else every frame would ask for a renderer that
        // does not exist.
        let registered: Vec<DrmNode> = u.devices.values().map(|d| d.render_node).collect();
        if let Some(fallback) = super::reconcile_primary(u.primary_gpu, &registered) {
            tracing::warn!("primary GPU {} has no renderer; rendering through {fallback}", u.primary_gpu);
            u.primary_gpu = fallback;
        }
        let primary = u.primary_gpu;
        match u.gpus.single_renderer(&primary) {
            Ok(renderer) => {
                state.shm_state.update_formats(renderer.shm_formats());
                // linux-dmabuf v4 on the primary GPU's formats.
                let formats = renderer.dmabuf_formats();
                match DmabufFeedbackBuilder::new(primary.dev_id(), formats).build() {
                    Ok(feedback) => {
                        // #EDE-125: GPU buffers and explicit sync are the person's clients' alone.
                        state.dmabuf_state.create_global_with_filter_and_default_feedback::<Ede, _>(&state.display_handle, &feedback, crate::desk::on_person);
                    }
                    Err(e) => tracing::warn!("no dmabuf feedback ({e}); GPU clients fall back to shm"),
                }
            }
            Err(e) => return Err(format!("no renderer on the primary GPU {primary}: {e}").into()),
        }
        // Explicit sync when the primary GPU's DRM fd supports syncobj eventfds
        // (NVIDIA needs it for flicker-free Xwayland and games).
        let primary_node = primary.node_with_type(NodeType::Primary).and_then(|n| n.ok());
        let fd = primary_node.and_then(|n| u.devices.get(&n)).map(|d| d.manager.device().device_fd().clone());
        match fd {
            Some(fd) if supports_syncobj_eventfd(&fd) => {
                // #EDE-162: and a GPU space's clients.
                state.syncobj_state = Some(DrmSyncobjState::new_with_filter::<Ede, _>(&state.display_handle, fd, |c| crate::desk::on_person(c) || crate::desk::on_gpu_space(c)));
                tracing::info!("explicit sync (drm-syncobj) on");
            }
            _ => tracing::info!("explicit sync (drm-syncobj) unavailable on this GPU/kernel"),
        }
    }
    let mut session_for_vt = session.clone();
    state.motion.live = true;
    state.vt_switch = Some(Box::new(move |vt| {
        if let Err(e) = session_for_vt.change_vt(vt) {
            tracing::warn!("VT {vt}: {e}");
        }
    }));
    // A modeset for `set_output` (#EDE-18).
    let modeset = udev.clone();
    state.set_mode = Some(Box::new(move |output, wl_mode| {
        let id = *output.user_data().get::<OutputId>().ok_or("not a DRM output")?;
        let mut u = modeset.borrow_mut();
        let u = &mut *u;
        let device = u.devices.get_mut(&id.node).ok_or("its GPU is gone")?;
        let surface = device.surfaces.get_mut(&id.crtc).ok_or("its output is gone")?;
        let info = device.manager.device().get_connector(surface.connector, false).map_err(|e| e.to_string())?;
        let mode = info
            .modes()
            .iter()
            .find(|m| WlMode::from(**m) == wl_mode)
            .copied()
            .ok_or_else(|| format!("{} has no mode {}x{}@{}", output.name(), wl_mode.size.w, wl_mode.size.h, wl_mode.refresh))?;
        let mut renderer = u.gpus.single_renderer(&device.render_node).map_err(|e| e.to_string())?;
        surface.drm_output.use_mode(mode, &mut renderer, &DrmOutputRenderElements::<_, OutputElements<UdevRenderer<'_>>>::default()).map_err(|e| format!("{e:?}"))?;
        output.change_current_state(Some(wl_mode), None, None, None);
        surface.queued = false;
        tracing::info!("output {} now {}x{}@{}", output.name(), wl_mode.size.w, wl_mode.size.h, wl_mode.refresh);
        Ok(())
    }));
    // #AOS-22: screens switched on and off: every GPU's connectors again.
    let switched = udev.clone();
    state.outputs_off.settle = Some(Box::new(move |state| {
        if !switched.borrow().session.is_active() {
            // The scan at the switch back does it.
            return Err("the session is not on the screen".into());
        }
        let nodes: Vec<DrmNode> = switched.borrow().devices.keys().copied().collect();
        // Once more where a screen had to wait for another one: to go off
        // for the one that came on, or to get its CRTC.
        let mut again: Vec<DrmNode> = nodes.into_iter().filter(|node| !scan_device(&switched, state, *node).is_empty()).collect();
        again.extend(unsettled(&switched, state));
        for (i, node) in again.iter().enumerate() {
            if !again[..i].contains(node) {
                scan_device(&switched, state, *node);
            }
        }
        Ok(())
    }));
    let importer = udev.clone();
    state.dmabuf_importer = Some(Box::new(move |dmabuf| {
        let mut u = importer.borrow_mut();
        let primary = u.primary_gpu;
        u.gpus.single_renderer(&primary).is_ok_and(|mut r| r.import_dmabuf(dmabuf, None).is_ok())
    }));
    // Captures on the primary GPU's GLES renderer, which reads the GPU
    // clients' dmabufs (#EDE-100).
    let capturer = udev.clone();
    state.capture_renderer = Some(Box::new(move |state, what| {
        let mut u = capturer.borrow_mut();
        let primary = u.primary_gpu;
        let mut renderer = u.gpus.single_renderer(&primary).map_err(|e| e.to_string())?;
        super::capture_on_gles(renderer.as_mut(), state, what)
    }));
    // #PERF-24: and lent for the asynchronous ones.
    let lender = udev.clone();
    state.capture_gles = Some(Box::new(move |state, f| {
        let mut u = lender.borrow_mut();
        let primary = u.primary_gpu;
        let mut renderer = u.gpus.single_renderer(&primary).map_err(|e| e.to_string())?;
        f(renderer.as_mut(), state);
        Ok(())
    }));
    let u = udev.clone();
    event_loop.handle().insert_source(udev_backend, move |event, _, state| match event {
        UdevEvent::Added { device_id, path } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                if let Err(e) = device_added(&u, state, node, &path) {
                    tracing::warn!("skipping {}: {e}", path.display());
                }
            }
        }
        UdevEvent::Changed { device_id } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                schedule_scan(&u, state, node);
            }
        }
        UdevEvent::Removed { device_id } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                device_removed(&u, state, node);
            }
        }
    })?;

    crate::logind::start(&mut state);
    state.start_session();
    // A wake-up each second: the recovery screen (#EDE-16) appears on an
    // idle desktop without waiting for input.
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, _| TimeoutAction::ToDuration(Duration::from_secs(1)))?;
    // #EDE-162: agent spaces on a GPU of their own choosing, never in safe mode.
    state.start_space_gpu(udev.borrow().safe_mode);
    super::watch_main_loop(&event_loop.handle());
    super::watch_space_lateness(&event_loop.handle(), state.spaces_stats_on());

    // Every loop turn: repaint outputs that are not waiting for a vblank.
    // Clean frames submit nothing, so an idle desktop stays idle.
    let u = udev.clone();
    event_loop.run(None, &mut state, move |state| {
        state.typing_aids_prompts();
        let hint = state.take_render_hint();
        let nodes: Vec<_> = u.borrow().devices.keys().copied().collect();
        for node in nodes {
            render_device(&u, state, node, hint);
        }
        calibrate(&u, state);
        // #EDE-162: a space's capture never runs between a vblank and the
        // person's frame: only after the outputs of this turn were drawn.
        state.spaces_after_frames();
        // #EDE-315: every desk's new selection, to the clipboard manager.
        state.clipboard_announce();
        let _ = state.display_handle.flush_clients();
    })?;
    match state.fatal.take() {
        Some(reason) => Err(reason.into()),
        None => Ok(()),
    }
}

fn device_added(udev: &Shared, state: &mut Ede, node: DrmNode, path: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut u = udev.borrow_mut();
    let fd = u.session.open(path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    // A virtual GPU (vmwgfx, virtio-gpu, qxl, vboxvideo) hides its cursor
    // plane from atomic clients that do not set its hotspot, so the cursor
    // was drawn into the frame while VirtualBox's mouse integration showed
    // the host's own pointer as well: two cursors. Taking the cap (it needs
    // atomic first; DrmDevice::new maps the planes it then sees) puts the
    // cursor on that plane, which the host draws as its one pointer.
    // Real GPUs refuse the cap and keep their cursor plane as it was.
    let cursor_hotspot = fd.set_client_capability(ClientCapability::Atomic, true).is_ok()
        && fd.set_client_capability(ClientCapability::CursorPlaneHotspot, true).is_ok();
    if cursor_hotspot {
        tracing::info!("{node}: virtual GPU, the cursor plane carries the hotspot (one host cursor)");
    }
    let (drm, notifier) = DrmDevice::new(fd.clone(), true)?;
    // What this card's KMS offers, in the journal (#EDE-59: the first run on
    // real hardware tells whether atomic, the cursor plane, modifiers and
    // explicit sync are there). Legacy KMS is never silent: no cursor
    // plane, no direct scanout, and on NVIDIA it means modeset is off.
    let kms = crate::doctor::KmsProbe::read(&fd);
    let driver = kms.as_ref().map(|k| k.driver.clone()).unwrap_or_default();
    match &kms {
        Ok(probe) => tracing::info!("{node} {}", probe.describe()),
        Err(e) => tracing::warn!("{node}: KMS capabilities unreadable: {e}"),
    }
    if !drm.is_atomic() {
        if driver.contains("nvidia") {
            return Err("nvidia-drm has no atomic modesetting: nvidia-drm.modeset=1 is not in effect (run `arcos-compositor doctor`)".into());
        }
        tracing::warn!("{node} ({driver}): legacy KMS only; no cursor plane, no direct scanout");
    }
    let gbm = GbmDevice::new(fd).map_err(|e| format!("GBM on {driver}: {e}"))?;

    // One render GPU: the node EGL's device names, else the card's own
    // render node (Mesa's software device names none: llvmpipe on vmwgfx
    // without 3D, a firmware framebuffer; #EDE-40), else the card itself.
    let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| {
        let hint = if driver.contains("nvidia") { " (the driver's GBM backend nvidia-drm_gbm.so or its EGL GBM platform is missing; run `arcos-compositor doctor`)" } else { "" };
        format!("EGL on {driver}'s GBM device failed: {e}{hint}")
    })?;
    let egl_device = EGLDevice::device_for_display(&display)?;
    let egl_node = egl_device.try_get_render_node().ok().flatten();
    let render_node = super::render_node_for(egl_node, node.node_with_type(NodeType::Render).and_then(Result::ok), node);
    if egl_device.is_software() {
        // A real GPU in software is a broken driver, never a desktop to
        // keep quiet about (#EDE-59): refused unless this is safe mode.
        match crate::doctor::software_rendering(&driver, u.safe_mode) {
            Ok(note) => tracing::warn!("{node}: {note}; rendering through {render_node}"),
            Err(reason) => return Err(reason.into()),
        }
    }
    u.gpus.as_mut().add_node(render_node, gbm.clone())?;

    let allocator = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
    let exporter = GbmFramebufferExporter::new(gbm.clone(), render_node.into());
    let render_formats = u
        .gpus
        .single_renderer(&render_node)?
        .as_mut()
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .copied()
        .collect::<FormatSet>();
    let manager = DrmOutputManager::new(drm, allocator, exporter, Some(gbm), COLOR_FORMATS.iter().copied(), render_formats);

    let ud = udev.clone();
    let token = state.loop_handle.insert_source(notifier, move |event, metadata, state| match event {
        DrmEvent::VBlank(crtc) => vblank(&ud, state, node, crtc, metadata.as_ref()),
        DrmEvent::Error(e) => tracing::error!("DRM error on {node}: {e:?}"),
    })?;

    u.devices.insert(node, Device { manager, surfaces: HashMap::new(), render_node, token, cursor_hotspot, rescan_timer: None });
    drop(u);
    Ok(scan_connectors(udev, state, node))
}

fn device_removed(udev: &Shared, state: &mut Ede, node: DrmNode) {
    let Some(mut device) = udev.borrow_mut().devices.remove(&node) else { return };
    for (_, surface) in device.surfaces.drain() {
        drop_surface(state, surface);
    }
    state.loop_handle.remove(device.token);
    if let Some(t) = device.rescan_timer.take() {
        state.loop_handle.remove(t);
    }
    udev.borrow_mut().gpus.as_mut().remove_node(&device.render_node);
    state.set_off_outputs(Some(node.dev_id()), Vec::new());
    if udev.borrow().session.is_active() {
        settle_others(udev, state, node);
    }
}

/// Scans `node`'s connectors [`RESCAN_DELAY`] after the last change event.
fn schedule_scan(udev: &Shared, state: &mut Ede, node: DrmNode) {
    let mut u = udev.borrow_mut();
    let Some(device) = u.devices.get_mut(&node) else { return };
    if let Some(t) = device.rescan_timer.take() {
        state.loop_handle.remove(t);
    }
    let ud = udev.clone();
    device.rescan_timer = state
        .loop_handle
        .insert_source(Timer::from_duration(RESCAN_DELAY), move |_, _, state| {
            if let Some(d) = ud.borrow_mut().devices.get_mut(&node) {
                d.rescan_timer = None;
            }
            // #EDE-109: a paused device cannot take a new output or mode;
            // the scan on resume picks the change up.
            if ud.borrow().session.is_active() {
                scan_connectors(&ud, state, node);
            }
            TimeoutAction::Drop
        })
        .ok();
}

/// The connector's preferred mode (the first one when it marks none).
fn preferred_mode(info: &connector::Info) -> Mode {
    info.modes().iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).copied().unwrap_or(info.modes()[0])
}

/// The connector's mode `[[outputs]]` asks for (`refresh` 0 = the highest
/// of that size), if it offers one.
fn configured_drm_mode(info: &connector::Info, (w, h, refresh): (i32, i32, i32)) -> Option<Mode> {
    let mut fitting: Vec<Mode> = info.modes().iter().filter(|m| m.size() == (w as u16, h as u16)).copied().collect();
    fitting.sort_by_key(|m| std::cmp::Reverse(m.vrefresh()));
    if refresh == 0 {
        fitting.first().copied()
    } else {
        let meant = crate::outputs::nearest_mode(fitting.iter().map(|m| WlMode::from(*m)).collect(), Some(WlMode::from(preferred_mode(info))), refresh)?;
        fitting.into_iter().find(|m| WlMode::from(*m) == meant)
    }
}

/// Connects outputs for newly connected connectors and drops the ones that
/// went away (hotplug). Returns why each connected one could not be driven.
///
/// #AOS-22: whether a switched-off screen stays off depends on the other
/// GPUs' too, so those it concerns are scanned after it.
fn scan_connectors(udev: &Shared, state: &mut Ede, node: DrmNode) -> Vec<String> {
    let failed = scan_device(udev, state, node);
    settle_others(udev, state, node);
    failed
}

/// Scans the GPUs besides `node` that are [`unsettled`].
fn settle_others(udev: &Shared, state: &mut Ede, node: DrmNode) {
    for other in unsettled(udev, state).into_iter().filter(|n| *n != node) {
        scan_device(udev, state, other);
    }
}

/// The GPUs with a switched-off screen that is on, or off, against
/// [`Ede::stays_off`].
fn unsettled(udev: &Shared, state: &Ede) -> Vec<DrmNode> {
    let lit = state.a_wanted_output_is_on();
    udev.borrow()
        .devices
        .iter()
        .filter(|(n, d)| if lit { d.surfaces.values().any(|s| state.wants_off(&s.output.name())) } else { state.outputs_off.any_of(n.dev_id()) })
        .map(|(n, _)| *n)
        .collect()
}

/// The output of a connected connector with its modes, at the one it starts
/// with ([`Ede::configured_mode`], else its preferred one).
fn connector_output(state: &Ede, info: &connector::Info, name: &str) -> (Output, Mode) {
    let preferred = preferred_mode(info);
    // `[[outputs]]` may name a mode (refresh 0 = the highest of that size).
    let mode = match state.configured_mode(name) {
        Some(wanted @ (w, h, refresh)) => configured_drm_mode(info, wanted).unwrap_or_else(|| {
            tracing::warn!("{name}: no mode {w}x{h}@{}; using the preferred one", refresh as f64 / 1000.0);
            preferred
        }),
        None => preferred,
    };
    let (mm_w, mm_h) = info.size().unwrap_or((0, 0));
    let output = Output::new(
        name.to_string(),
        PhysicalProperties { size: (mm_w as i32, mm_h as i32).into(), subpixel: Subpixel::Unknown, make: "Unknown".into(), model: name.to_string(), serial_number: "Unknown".into() },
    );
    for m in info.modes() {
        output.add_mode(WlMode::from(*m));
    }
    output.set_preferred(WlMode::from(preferred));
    output.change_current_state(Some(WlMode::from(mode)), None, None, None);
    (output, mode)
}

fn connector_name(info: &connector::Info) -> String {
    format!("{}-{}", info.interface().as_str(), info.interface_id())
}

fn scan_device(udev: &Shared, state: &mut Ede, node: DrmNode) -> Vec<String> {
    let mut failed = Vec::new();
    let mut u = udev.borrow_mut();
    let u = &mut *u;
    let Some(device) = u.devices.get_mut(&node) else { return failed };
    let drm = device.manager.device();
    let Ok(resources) = drm.resource_handles() else { return failed };
    let infos: Vec<connector::Info> = resources.connectors().iter().filter_map(|c| drm.get_connector(*c, true).ok()).collect();

    // Gone: connector no longer connected.
    let gone: Vec<crtc::Handle> = device
        .surfaces
        .iter()
        .filter(|(_, s)| !infos.iter().any(|i| i.handle() == s.connector && i.state() == connector::State::Connected))
        .map(|(c, _)| *c)
        .collect();
    for crtc in gone {
        if let Some(surface) = device.surfaces.remove(&crtc) {
            tracing::info!("output {} disconnected", surface.output.name());
            drop_surface(state, surface);
        }
    }

    // Still connected, but its modes changed: follow the new preferred
    // mode (a VM window resized, a monitor's new EDID) unless `[[outputs]]`
    // pins a mode the connector still offers.
    let mut resized: Vec<Output> = Vec::new();
    for surface in device.surfaces.values_mut() {
        let Some(info) = infos.iter().find(|i| i.handle() == surface.connector) else { continue };
        if info.modes().is_empty() {
            continue;
        }
        let name = surface.output.name();
        let preferred = preferred_mode(info);
        let pinned = state.configured_mode(&name).and_then(|wanted| configured_drm_mode(info, wanted));
        let Some(wanted) = super::mode_to_follow(surface.output.current_mode(), WlMode::from(preferred), pinned.map(WlMode::from)) else { continue };
        let Some(mode) = info.modes().iter().find(|m| WlMode::from(**m) == wanted).copied() else { continue };
        let Ok(mut renderer) = u.gpus.single_renderer(&device.render_node) else { continue };
        let set = surface.drm_output.use_mode(mode, &mut renderer, &DrmOutputRenderElements::<_, OutputElements<UdevRenderer<'_>>>::default());
        drop(renderer);
        if let Err(e) = set {
            tracing::warn!("{name}: could not switch to {}x{}@{}: {e:?}", wanted.size.w, wanted.size.h, wanted.refresh);
            continue;
        }
        // wl_output's list follows the connector's; the current mode stays listed.
        let offered: Vec<WlMode> = info.modes().iter().map(|m| WlMode::from(*m)).collect();
        for m in surface.output.modes() {
            if !offered.contains(&m) && m != wanted {
                surface.output.delete_mode(m);
            }
        }
        for m in &offered {
            surface.output.add_mode(*m);
        }
        surface.output.set_preferred(WlMode::from(preferred));
        surface.output.change_current_state(Some(wanted), None, None, None);
        surface.queued = false;
        tracing::info!("output {name} now {}x{}@{} (its preferred mode changed)", wanted.size.w, wanted.size.h, wanted.refresh);
        resized.push(surface.output.clone());
    }
    for output in &resized {
        state.output_resized(output);
    }

    // New: connected, not set up yet, with a free CRTC its encoders reach.
    // #AOS-22: the switched-off ones last: they stay off once another is on.
    let mut connected: Vec<&connector::Info> = infos.iter().filter(|i| i.state() == connector::State::Connected).collect();
    connected.sort_by_key(|i| state.wants_off(&connector_name(i)));
    let mut off: Vec<Output> = Vec::new();
    for info in connected {
        let name = connector_name(info);
        if state.stays_off(&name) && !info.modes().is_empty() {
            let crtc = device.surfaces.iter().find(|(_, s)| s.connector == info.handle()).map(|(c, _)| *c);
            if let Some(surface) = crtc.and_then(|c| device.surfaces.remove(&c)) {
                tracing::info!("output {name} switched off");
                drop_surface(state, surface);
            }
            let (output, _) = connector_output(state, info, &name);
            state.configure_off_output(&output);
            off.push(output);
            continue;
        }
        if device.surfaces.values().any(|s| s.connector == info.handle()) || info.modes().is_empty() {
            continue;
        }
        let drm = device.manager.device();
        let used: Vec<crtc::Handle> = device.surfaces.keys().copied().collect();
        let crtc = info
            .encoders()
            .iter()
            .filter_map(|e| drm.get_encoder(*e).ok())
            .flat_map(|enc| resources.filter_crtcs(enc.possible_crtcs()))
            .find(|c| !used.contains(c));
        let Some(crtc) = crtc else {
            tracing::warn!("{name}: no free CRTC");
            failed.push(format!("{name}: no free CRTC"));
            continue;
        };
        let (output, mode) = connector_output(state, info, &name);
        let wl_mode = WlMode::from(mode);
        output.user_data().insert_if_missing(|| OutputId { node, crtc });

        let mut planes = match drm.planes(&crtc) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("{name}: no planes: {e}");
                failed.push(format!("{name}: no planes: {e}"));
                continue;
            }
        };
        // Overlay planes break on NVIDIA's driver (anvil found the same).
        let nvidia = drm.get_driver().map(|d| d.name().to_string_lossy().to_lowercase().contains("nvidia")).unwrap_or(false);
        let atomic = drm.is_atomic();
        if nvidia {
            planes.overlay.clear();
        }

        let mut renderer = match u.gpus.single_renderer(&device.render_node) {
            Ok(renderer) => renderer,
            Err(e) => {
                tracing::warn!("{name}: no renderer: {e}");
                failed.push(format!("{name}: no renderer: {e}"));
                continue;
            }
        };
        let drm_output = match device.manager.lock().initialize_output::<_, OutputElements<UdevRenderer<'_>>>(
            crtc,
            mode,
            &[info.handle()],
            &output,
            Some(planes),
            &mut renderer,
            &DrmOutputRenderElements::default(),
        ) {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!("{name}: could not drive it: {e}");
                failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        tracing::info!("output {name} connected, {}x{}@{}", wl_mode.size.w, wl_mode.size.h, wl_mode.refresh);
        // Direct scanout: what the primary plane takes, as a tranche after
        // the render formats; a fullscreen window hears it (render_surface).
        let feedback = {
            let render_formats = renderer.dmabuf_formats();
            let plane_formats = drm_output.with_compositor(|c| c.surface().plane_info().formats.clone());
            let (cursor_planes, overlay_planes) = drm_output.with_compositor(|c| (c.surface().planes().cursor.len(), c.surface().planes().overlay.len()));
            tracing::info!(
                "output {name}: {} ({}), primary plane takes {} formats ({} with modifiers), {cursor_planes} cursor and {overlay_planes} overlay planes in use",
                drm_output.format(),
                if atomic { "atomic" } else { "legacy" },
                plane_formats.iter().count(),
                plane_formats.iter().filter(|f| !matches!(f.modifier, smithay::backend::allocator::Modifier::Invalid | smithay::backend::allocator::Modifier::Linear)).count()
            );
            let render = DmabufFeedbackBuilder::new(device.render_node.dev_id(), render_formats.clone()).build().ok();
            let scanout = DmabufFeedbackBuilder::new(device.render_node.dev_id(), render_formats)
                .add_preference_tranche(node.dev_id(), smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags::Scanout, plane_formats, 4u32..=u32::MAX)
                .build()
                .ok();
            render.zip(scanout)
        };
        drop(renderer);
        // Advertised once it draws: a client never sees an output that failed.
        state.announce_output(&output);
        state.add_output(&output);
        device.surfaces.insert(crtc, Surface { output, connector: info.handle(), drm_output, queued: false, idle_timer: None, feedback, hotspot: None, calibrated: None });
    }
    state.set_off_outputs(Some(node.dev_id()), off);
    failed
}

fn drop_surface(state: &mut Ede, mut surface: Surface) {
    state.remove_output(&surface.output);
    state.withdraw_output(&surface.output);
    if let Some(t) = surface.idle_timer.take() {
        state.loop_handle.remove(t);
    }
}

/// Gives each screen the calibration of its `color_profile` where the card
/// has another one (#AOS-15).
fn calibrate(udev: &Shared, state: &mut Ede) {
    let mut changed = Vec::new();
    let mut u = udev.borrow_mut();
    if !u.session.is_active() {
        return;
    }
    for device in u.devices.values_mut() {
        for (crtc, surface) in &mut device.surfaces {
            let name = surface.output.name();
            let wanted = state.config.output(&name).and_then(|s| s.color_profile.as_deref());
            if surface.calibrated.as_ref().is_some_and(|now| now.as_deref() == wanted) {
                continue;
            }
            if crate::gamma::calibrate(&surface.output, wanted, &crate::gamma::Crtc { drm: device.manager.device(), crtc: *crtc }) {
                changed.push(name);
            }
            surface.calibrated = Some(wanted.map(String::from));
        }
    }
    drop(u);
    for name in changed {
        state.output_changed(name);
    }
}

/// The queued flip is on screen. #EXP-2568: its surfaces' presentation
/// feedback is marked presented, with the kernel's timestamp and sequence.
fn vblank(udev: &Shared, state: &mut Ede, node: DrmNode, crtc: crtc::Handle, metadata: Option<&smithay::backend::drm::DrmEventMetadata>) {
    use smithay::{reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind, wayland::presentation::Refresh};
    {
        let mut u = udev.borrow_mut();
        let Some(surface) = u.devices.get_mut(&node).and_then(|d| d.surfaces.get_mut(&crtc)) else { return };
        let feedback = match surface.drm_output.frame_submitted() {
            Ok(feedback) => feedback.flatten(),
            Err(e) => {
                tracing::warn!("frame_submitted: {e:?}");
                None
            }
        };
        surface.queued = false;
        if let Some(mut feedback) = feedback {
            let refresh = surface.output.current_mode().map(|m| m.refresh).filter(|r| *r > 0).map_or(Refresh::Unknown, |r| Refresh::fixed(Duration::from_nanos(1_000_000_000_000 / r as u64)));
            let kernel = metadata.and_then(|m| match m.time {
                smithay::backend::drm::DrmEventTime::Monotonic(t) if !t.is_zero() => Some(t),
                _ => None,
            });
            let seq = metadata.map_or(0, |m| m.sequence as u64);
            match kernel {
                Some(t) => feedback.presented::<_, smithay::utils::Monotonic>(t, refresh, seq, Kind::Vsync | Kind::HwClock | Kind::HwCompletion),
                None => feedback.presented(super::presentation_now(), refresh, seq, Kind::Vsync),
            }
        }
    }
    render_device(udev, state, node, false);
}

/// Whether an output renders on this loop turn: never while a flip waits
/// for its vblank (one frame per refresh), and while an idle refresh is
/// pending only on a render hint (#EDE-65: the last render found nothing
/// new, so its frame callbacks go out a refresh later and that timer
/// renders next. Every gpui surface commits once per frame callback even
/// when it draws nothing, and each commit is a loop turn: an idle desktop
/// ran a full render attempt per commit, ~240/s with the three bars and
/// the app, instead of one per refresh). #EXP-2567: those empty commits
/// carry no hint; a commit with a buffer or damage, or the person's input,
/// does ([`Ede::render_hint`]), and renders at once: the frame is queued for
/// the next vblank instead of waiting up to a refresh for the timer first
/// (and then, its flip queued just after a vblank, a whole refresh more).
fn wants_render(queued: bool, idle_pending: bool, hint: bool) -> bool {
    !queued && (!idle_pending || hint)
}

fn render_device(udev: &Shared, state: &mut Ede, node: DrmNode, hint: bool) {
    let crtcs: Vec<crtc::Handle> = match udev.borrow().devices.get(&node) {
        Some(d) => d.surfaces.iter().filter(|(_, s)| wants_render(s.queued, s.idle_timer.is_some(), hint)).map(|(c, _)| *c).collect(),
        None => return,
    };
    for crtc in crtcs {
        render_surface(udev, state, node, crtc);
    }
}

fn render_surface(udev: &Shared, state: &mut Ede, node: DrmNode, crtc: crtc::Handle) {
    let mut u = udev.borrow_mut();
    let u = &mut *u;
    if !u.session.is_active() {
        return;
    }
    let primary = u.primary_gpu;
    let Some(device) = u.devices.get_mut(&node) else { return };
    let Some(surface) = device.surfaces.get_mut(&crtc) else { return };
    let output = surface.output.clone();
    let Some(output_geo) = state.desk.space.output_geometry(&output) else { return };
    // #LOGS-2: the frame's time, elements through the queued flip.
    let frame_started = std::time::Instant::now();

    let render_node = device.render_node;
    let renderer = if render_node == primary {
        u.gpus.single_renderer(&render_node)
    } else {
        let format = surface.drm_output.format();
        u.gpus.renderer(&primary, &render_node, format)
    };
    let mut renderer = match renderer {
        Ok(r) => r,
        Err(e) => {
            frame_failed(u, state, &output, format!("no renderer for {node}: {e}"));
            return;
        }
    };

    // The cursor: the client's surface if it set one, else the theme's
    // arrow at this output's scale.
    let pointer = state.desk.seat.get_pointer().unwrap().current_location();
    let scale = output.current_scale().fractional_scale();
    let mut elements: Vec<OutputElements<UdevRenderer<'_>>> = Vec::new();
    let mut cursor_animates = false;
    let zoom = state.zoom_on(&output);
    if output_geo.to_f64().contains(pointer) {
        // A named icon the compositor shows itself (the screen pick's
        // crosshair), else the arrow.
        let icon = match &state.desk.cursor_status {
            smithay::input::pointer::CursorImageStatus::Named(icon) => *icon,
            _ => smithay::input::pointer::CursorIcon::Default,
        };
        let image = u.cursor.named_image(icon, super::cursor_buffer_scale(scale), state.start_time.elapsed());
        cursor_animates = u.cursor.animates(icon, super::cursor_buffer_scale(scale));
        let buffer_scale = u.cursor.buffer_scale(&image);
        let buffer = match u.cursor_buffers.iter().find(|(i, _)| *i == image) {
            Some((_, b)) => b.clone(),
            None => {
                let b = MemoryRenderBuffer::from_slice(
                    &image.pixels_rgba,
                    Fourcc::Abgr8888,
                    (image.width as i32, image.height as i32),
                    buffer_scale,
                    smithay::utils::Transform::Normal,
                    None,
                );
                u.cursor_buffers.push((image.clone(), b.clone()));
                b
            }
        };
        let hotspot = Point::from((image.xhot as f64, image.yhot as f64)).downscale(buffer_scale as f64);
        let (cursor, hotspot) = super::cursor_elements(state, &mut renderer, pointer - output_geo.loc.to_f64(), scale, &buffer, hotspot);
        elements.extend(cursor);
        // Zoomed, the pointer's picture is as much larger as what it is on.
        let hotspot = hotspot.map(|h| h.to_f64().upscale(zoom.factor).to_i32_round());
        if device.cursor_hotspot && hotspot.is_some() && hotspot != surface.hotspot {
            // No flip is pending here (render_surface only runs unqueued),
            // so a blocking commit of the two properties cannot collide.
            let planes: Vec<_> = surface.drm_output.with_compositor(|c| c.surface().planes().cursor.iter().map(|p| p.handle).collect());
            match set_cursor_hotspot(device.manager.device(), &planes, hotspot.unwrap()) {
                Ok(()) => surface.hotspot = hotspot,
                Err(e) => {
                    tracing::warn!("{}: cursor hotspot: {e}", output.name());
                    device.cursor_hotspot = false;
                }
            }
        }
    }
    elements.extend(super::output_elements(state, &output, &mut renderer));
    let elements = zoom.show(elements);

    let started = std::time::Instant::now();
    let result = surface.drm_output.render_frame(&mut renderer, &elements, state.clear_color(), FrameFlags::DEFAULT);
    drop(renderer);
    match result {
        Ok(frame) if !frame.is_empty => {
            // #EDE-65: what each frame did, for a flicker only a real display
            // shows (RUST_LOG=ede_frames=debug in the session's environment).
            if tracing::enabled!(target: "ede_frames", tracing::Level::DEBUG) {
                let (primary, damage) = match &frame.primary_element {
                    PrimaryPlaneElement::Swapchain(e) => ("composited", e.damage.damage_since(None).map(|d| d.len()).unwrap_or(0)),
                    PrimaryPlaneElement::Element(_) => ("scanout", 0),
                };
                tracing::debug!(target: "ede_frames", output = %output.name(), primary, damage_rects = damage, cursor_plane = frame.cursor_element.is_some(), elements = elements.len(), render_ms = started.elapsed().as_secs_f32() * 1000.0, "frame");
            }
            // No IN_FENCE_FD on this plane (vmwgfx, virtio-gpu, llvmpipe's
            // EGL fences cannot be exported): the kernel would scan out the
            // buffer while the renderer still draws into it, and the host
            // shows half-drawn frames (flicker). Wait for the renderer here,
            // like anvil does.
            if frame.needs_sync() {
                if let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element {
                    let _ = element.sync.wait();
                }
            }
            // The fullscreen window alone on this output may go straight to
            // the plane: tell it which buffers make that possible.
            if let (Some((render_fb, scanout_fb)), Some(w)) = (surface.feedback.as_ref(), state.fullscreen_on(&output)) {
                use smithay::backend::renderer::element::utils::select_dmabuf_feedback;
                w.send_dmabuf_feedback(&output, |_, _| Some(output.clone()), |s, _| select_dmabuf_feedback(s, &frame.states, render_fb, scanout_fb));
            }
            let feedback = super::take_presentation_feedback(state, &output, &frame.states);
            let queued = surface.drm_output.queue_frame(Some(feedback)).map_err(|e| format!("{}: queue_frame: {e:?}", output.name()));
            match u.health.flipped(queued) {
            Ok(()) => {
                surface.queued = true;
                if let Some(t) = surface.idle_timer.take() {
                    state.loop_handle.remove(t);
                }
                super::frame_done(state, &output, true);
                ede_observability::record_frame(&output.name(), frame_started.elapsed());
            }
            Err((failure, error)) => {
                // #EDE-65: smithay counted this frame as shown (the slot's
                // age, the elements' damage) though it never reached the
                // screen; vmwgfx copies only the next frames' damage clips to
                // the host, so what changed in it stayed stale on screen.
                // The next frame redraws the whole output instead.
                surface.drm_output.reset_buffers();
                // #EDE-109: a refused flip is a failed frame (it counts
                // toward the stop when nothing was ever shown), retried a
                // refresh later instead of on every loop turn; clients still
                // get their frame callbacks.
                idle_refresh(udev, state, surface, &output, node, crtc);
                on_failure(state, &output, failure, format!("{error}; the next frame redraws the whole output"));
            }
            }
        }
        // Nothing changed. Clients still waiting on a frame callback get
        // one a refresh later, so they never stall. #EXP-2555: with none
        // waiting (and no animated cursor), the output parks: it renders
        // again on the loop's next event (a commit, input, IPC, a timer),
        // not every refresh (~60 empty render attempts a second per output
        // on an idle desktop).
        Ok(_) => {
            if !super::park_when_idle(super::frame_callbacks_pending(state, &output), cursor_animates || state.motion.running(&output) || state.zooming()) {
                idle_refresh(udev, state, surface, &output, node, crtc);
            }
        }
        Err(e) => frame_failed(u, state, &output, format!("{}: render failed: {e:?}", output.name())),
    }
}

/// Arms `surface`'s idle timer: its frame callbacks go out a refresh later,
/// and it renders again then ([`wants_render`]).
fn idle_refresh(udev: &Shared, state: &mut Ede, surface: &mut Surface, output: &Output, node: DrmNode, crtc: crtc::Handle) {
    if surface.idle_timer.is_some() {
        return;
    }
    let refresh = output.current_mode().map(|m| m.refresh).filter(|r| *r > 0).unwrap_or(60_000);
    let ud = udev.clone();
    let o = output.clone();
    surface.idle_timer = state
        .loop_handle
        .insert_source(Timer::from_duration(Duration::from_micros(1_000_000_000 / refresh as u64)), move |_, _, state| {
            if let Some(s) = ud.borrow_mut().devices.get_mut(&node).and_then(|d| d.surfaces.get_mut(&crtc)) {
                s.idle_timer = None;
            }
            super::frame_done(state, &o, false);
            TimeoutAction::Drop
        })
        .ok();
}

/// Gives the cursor `planes` the image's `hotspot` (physical pixels from
/// its top-left), which a virtual GPU passes to the host so its pointer
/// shows the image with the hotspot under it.
fn set_cursor_hotspot(drm: &DrmDevice, planes: &[smithay::reexports::drm::control::plane::Handle], hotspot: Point<i32, Physical>) -> Result<(), String> {
    use smithay::reexports::drm::control::{atomic::AtomicModeReq, property, AtomicCommitFlags};
    if planes.is_empty() {
        return Ok(());
    }
    let mut req = AtomicModeReq::new();
    for plane in planes {
        let props = drm.get_properties(*plane).map_err(|e| e.to_string())?;
        for (handle, _) in &props {
            let Ok(info) = drm.get_property(*handle) else { continue };
            let value = match info.name().to_bytes() {
                b"HOTSPOT_X" => hotspot.x,
                b"HOTSPOT_Y" => hotspot.y,
                _ => continue,
            };
            req.add_property(*plane, *handle, property::Value::SignedRange(value as i64));
        }
    }
    drm.atomic_commit(AtomicCommitFlags::empty(), req).map_err(|e| e.to_string())
}

/// An output got no frame: logged (the first time, then rarely), and when
/// no output has drawn anything since start and this keeps happening, the
/// session stops with the reason instead of staying black (#EDE-40);
/// arcos-session shows it and falls back.
fn frame_failed(u: &mut Udev, state: &mut Ede, output: &Output, error: String) {
    let failure = u.health.failed(&error);
    on_failure(state, output, failure, error);
}

fn on_failure(state: &mut Ede, output: &Output, failure: super::Failure, error: String) {
    match failure {
        super::Failure::Log => tracing::error!("{error}"),
        super::Failure::Quiet => {}
        super::Failure::Fatal => {
            let reason = format!("{} never drew a frame: {error}", output.name());
            tracing::error!("{reason}; stopping");
            state.fatal = Some(reason);
            state.loop_signal.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wants_render;
    use crate::backend::park_when_idle;

    /// #EXP-2555: an output whose frame came out empty keeps its frame
    /// clock only while a client waits for a frame callback or the cursor
    /// animates; otherwise it parks until the next event.
    #[test]
    fn an_idle_output_parks_without_waiting_clients() {
        assert!(park_when_idle(false, false), "nothing waits: park");
        assert!(!park_when_idle(true, false), "a client waits for its frame callback: a refresh later");
        assert!(!park_when_idle(false, true), "an animated cursor: keep drawing it");
        // A parked output (no idle timer, no flip) renders on the loop's
        // next turn, hint or not: input on an idle output renders at once.
        assert!(wants_render(false, false, false));
        assert!(wants_render(false, false, true));
    }

    /// #EDE-65: an output renders once per refresh while idle, never per
    /// empty client commit, and never over a pending flip. #EXP-2567: a
    /// render hint (new content, input) renders an idle output at once.
    #[test]
    fn an_idle_output_renders_once_per_refresh() {
        assert!(wants_render(false, false, false), "nothing pending: render");
        assert!(!wants_render(true, false, false), "a flip waits for its vblank");
        assert!(!wants_render(true, false, true), "a hint never renders over a queued flip");
        assert!(!wants_render(false, true, false), "an idle refresh is pending: its timer renders");
        assert!(wants_render(false, true, true), "new content on an idle output: render now, not at the timer");
    }

    /// #EDE-65 probe: llvmpipe GLES on card0's GBM (vmwgfx without 3D, the
    /// VM's stack) renders partial-damage frames into a rotating swapchain the
    /// way the DrmCompositor does (buffer age per slot); every buffer, read
    /// back through a CPU map of the BO (what scanout reads), must hold the
    /// whole scene. Needs /dev/dri/card0 (any session's ACL, no DRM master).
    #[test]
    #[ignore]
    fn partial_frames_on_card0_hold_the_whole_scene() {
        use smithay::backend::allocator::{dmabuf::AsDmabuf, gbm::{GbmAllocator, GbmBufferFlags, GbmDevice}, Fourcc, Modifier, Swapchain};
        use smithay::backend::drm::DrmDeviceFd;
        use smithay::backend::egl::{EGLContext, EGLDisplay};
        use smithay::backend::renderer::{damage::OutputDamageTracker, element::{solid::SolidColorRenderElement, Id, Kind}, gles::GlesRenderer, utils::CommitCounter, Bind};
        use smithay::utils::{Rectangle, Transform};

        let file = std::fs::OpenOptions::new().read(true).write(true).open("/dev/dri/card0").unwrap();
        let fd = DrmDeviceFd::new(smithay::utils::DeviceFd::from(std::os::fd::OwnedFd::from(file)));
        let gbm = GbmDevice::new(fd).unwrap();
        let display = unsafe { EGLDisplay::new(gbm.clone()) }.unwrap();
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display).unwrap()) }.unwrap();
        let (w, h) = (256i32, 128i32);
        let allocator = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
        let mut swapchain = Swapchain::new(allocator, w as u32, h as u32, Fourcc::Argb8888, vec![Modifier::Linear, Modifier::Invalid]);
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        let square = Id::new();
        let (red, green) = ([1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]);
        let mut held = std::collections::VecDeque::new();
        let mut failures = Vec::new();
        for i in 0..12 {
            let x = 32 * (i % 7);
            let slot = swapchain.acquire().unwrap().expect("a free slot");
            let age = slot.age() as usize;
            let mut dmabuf = slot.export().unwrap();
            {
                let mut fb = renderer.bind(&mut dmabuf).unwrap();
                let elements = [SolidColorRenderElement::new(square.clone(), Rectangle::new((x, 32).into(), (32, 32).into()), CommitCounter::default(), green, Kind::Unspecified)];
                let out = tracker.render_output(&mut renderer, &mut fb, age, &elements, red).unwrap();
                let _ = out.sync.wait();
            }
            swapchain.submitted(&slot);
            // What scanout reads: green under the square, red everywhere else.
            let pixels = slot.map(0, 0, w as u32, h as u32, |m| (m.stride(), m.buffer().to_vec())).unwrap();
            let at = |px: i32, py: i32| {
                let o = py as usize * pixels.0 as usize + px as usize * 4;
                [pixels.1[o + 2], pixels.1[o + 1], pixels.1[o]]
            };
            for sx in (0..w).step_by(16) {
                let want = if sx >= x && sx < x + 32 { [0, 255, 0] } else { [255, 0, 0] };
                if at(sx, 40) != want {
                    failures.push(format!("frame {i} (age {age}) x={sx}: {:?}, want {want:?}", at(sx, 40)));
                }
            }
            held.push_back(slot);
            if held.len() > 2 {
                held.pop_front();
            }
        }
        assert!(failures.is_empty(), "stale pixels in scanout buffers:\n{}", failures.join("\n"));
    }
}

/// #EDE-323: whether `event` reaches the desk ([`crate::virtual_input`]).
fn virtual_admits(state: &mut Ede, event: &InputEvent<LibinputInputBackend>) -> bool {
    use crate::virtual_input::Class;
    use smithay::backend::input::{ButtonState, KeyState, KeyboardKeyEvent, PointerButtonEvent};
    if state.virtual_input.devices.is_empty() {
        return true;
    }
    let Some(sysname) = event_sysname(event) else { return true };
    let class = match event {
        InputEvent::Keyboard { event } => Class::Key { code: event.key_code().raw(), pressed: event.state() == KeyState::Pressed },
        InputEvent::PointerButton { event } => Class::Button { code: event.button_code(), pressed: event.state() == ButtonState::Pressed },
        _ => Class::Other,
    };
    let prompt = state.sealed_prompt_kind();
    state.virtual_input.admits(&sysname, prompt, class)
}

/// #EDE-316: the libinput device an input event came from, by sysname.
fn event_sysname(event: &InputEvent<LibinputInputBackend>) -> Option<String> {
    use smithay::backend::input::Event;
    let device = match event {
        InputEvent::Keyboard { event } => event.device(),
        InputEvent::PointerMotion { event } => event.device(),
        InputEvent::PointerMotionAbsolute { event } => event.device(),
        InputEvent::PointerButton { event } => event.device(),
        InputEvent::PointerAxis { event } => event.device(),
        InputEvent::TouchDown { event } => event.device(),
        InputEvent::TouchMotion { event } => event.device(),
        InputEvent::TouchUp { event } => event.device(),
        InputEvent::TabletToolAxis { event } => event.device(),
        InputEvent::TabletToolTip { event } => event.device(),
        InputEvent::TabletToolButton { event } => event.device(),
        InputEvent::TabletToolProximity { event } => event.device(),
        InputEvent::TouchCancel { event } => event.device(),
        InputEvent::TouchFrame { event } => event.device(),
        InputEvent::GestureSwipeBegin { event } => event.device(),
        InputEvent::GestureSwipeUpdate { event } => event.device(),
        InputEvent::GestureSwipeEnd { event } => event.device(),
        InputEvent::GesturePinchBegin { event } => event.device(),
        InputEvent::GesturePinchUpdate { event } => event.device(),
        InputEvent::GesturePinchEnd { event } => event.device(),
        InputEvent::GestureHoldBegin { event } => event.device(),
        InputEvent::GestureHoldEnd { event } => event.device(),
        InputEvent::SwitchToggle { event } => event.device(),
        _ => return None,
    };
    Some(device.sysname().to_string())
}

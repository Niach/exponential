//! Nested: one winit window = one output. On Cinnamon/X11 (the dev setup)
//! winit opens an X11 window; inside another Wayland compositor it opens a
//! Wayland one.

use std::{cell::RefCell, rc::Rc, time::Duration};

use smithay::{
    backend::{
        egl::EGLDevice,
        renderer::{damage::OutputDamageTracker, gles::GlesRenderer, ImportDma},
        winit::{self, WinitEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::{
        timer::{TimeoutAction, Timer},
        EventLoop,
    },
    utils::Transform,
    wayland::dmabuf::DmabufFeedbackBuilder,
};

use crate::state::Ede;

pub fn init(event_loop: &mut EventLoop<'static, Ede>, state: &mut Ede) -> Result<(), Box<dyn std::error::Error>> {
    let (mut backend, winit) = winit::init::<GlesRenderer>()?;
    backend.window().set_title("arcOS");

    let mode = Mode { size: backend.window_size(), refresh: 60_000 };
    let output = Output::new(
        "winit".to_string(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Exponential".into(), model: "Desktop (nested)".into(), serial_number: "Unknown".into() },
    );
    let _global = state.person_output_global(&output);
    output.change_current_state(Some(mode), Some(Transform::Flipped180), None, Some((0, 0).into()));
    // #EDE-317: that flip is the GL's, not a rotation; this output does not rotate.
    output.user_data().insert_if_missing_threadsafe(|| crate::outputs::FixedTransform);
    output.set_preferred(mode);
    state.add_output(&output);

    let mut damage_tracker = OutputDamageTracker::from_output(&output);

    // linux-dmabuf v4 when the EGL device names its render node, else v3.
    let formats = backend.renderer().dmabuf_formats();
    let node = EGLDevice::device_for_display(backend.renderer().egl_context().display())
        .ok()
        .and_then(|d| d.try_get_render_node().ok().flatten());
    let feedback = node.and_then(|n| DmabufFeedbackBuilder::new(n.dev_id(), formats.clone()).build().ok());
    let global = match &feedback {
        // #EDE-125: GPU buffers are the person's clients' alone.
        Some(f) => state.dmabuf_state.create_global_with_filter_and_default_feedback::<Ede, _>(&state.display_handle, f, crate::desk::on_person),
        None => state.dmabuf_state.create_global_with_filter::<Ede, _>(&state.display_handle, formats, crate::desk::on_person),
    };
    let _ = global;
    let backend = Rc::new(RefCell::new(backend));
    let importer = backend.clone();
    state.dmabuf_importer = Some(Box::new(move |dmabuf| importer.borrow_mut().renderer().import_dmabuf(dmabuf, None).is_ok()));
    state.motion.live = true;
    // Captures on the window's GLES renderer (#EDE-100).
    let capturer = backend.clone();
    state.capture_renderer = Some(Box::new(move |state, what| super::capture_on_gles(capturer.borrow_mut().renderer(), state, what)));
    // #PERF-24: and lent for the asynchronous ones.
    let lender = backend.clone();
    state.capture_gles = Some(Box::new(move |state, f| {
        f(lender.borrow_mut().renderer(), state);
        Ok(())
    }));

    event_loop.handle().insert_source(winit, move |event, _, state| {
        let mut backend_ref = backend.borrow_mut();
        let backend_mut = &mut *backend_ref;
        match event {
        WinitEvent::Resized { size, .. } => {
            let mode = Mode { size, refresh: 60_000 };
            output.change_current_state(Some(mode), None, None, None);
            output.set_preferred(mode);
            smithay::desktop::layer_map_for_output(&output).arrange();
            // #EDE-322: as a hotplug's resize: a sealed prompt on it ends or
            // is disarmed before the next input event is dispatched.
            state.output_resized(&output);
        }
        WinitEvent::Input(event) => state.process_input_event(event),
        WinitEvent::Redraw => {
            // #LOGS-2: the frame's time, render through submit.
            let frame_started = std::time::Instant::now();
            let age = backend_mut.buffer_age().unwrap_or(0);
            let damage = {
                let (renderer, mut framebuffer) = match backend_mut.bind() {
                    Ok(b) => b,
                    Err(e) => {
                        tracing::error!("bind failed: {e}");
                        return;
                    }
                };
                match super::render(state, &output, renderer, &mut framebuffer, age, &mut damage_tracker) {
                    Ok(r) => r.damage.cloned().map(|d| (d, r.states)),
                    Err(e) => {
                        tracing::error!("render failed: {e:?}");
                        None
                    }
                }
            };
            // Damage tracking: only the rectangles that changed go out, and
            // the swap paces the next frame. A clean frame swaps nothing, so
            // look again one refresh later instead of spinning (a spin
            // starves winit's input).
            let presented = damage.is_some();
            match damage {
                Some((damage, states)) => {
                    if let Err(e) = backend_mut.submit(Some(&damage)) {
                        tracing::warn!("submit failed: {e}");
                    }
                    ede_observability::record_frame(&output.name(), frame_started.elapsed());
                    // #EXP-2568: shown at the swap (development only).
                    super::take_presentation_feedback(state, &output, &states).presented(
                        super::presentation_now(),
                        smithay::wayland::presentation::Refresh::Unknown,
                        0,
                        smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind::empty(),
                    );
                    backend_mut.window().request_redraw();
                }
                None => {
                    let b = backend.clone();
                    let _ = state.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(16)), move |_, _, _| {
                        b.borrow().window().request_redraw();
                        TimeoutAction::Drop
                    });
                }
            }
            super::frame_done(state, &output, presented);
        }
        WinitEvent::CloseRequested => state.loop_signal.stop(),
        _ => (),
        }
    })?;

    Ok(())
}

//! Moving a window: magnetic edges while dragging, edge tiling on release,
//! and a tiled window pulled off its tile goes back to its floating size.
//! The gesture passthroughs are smithay's smallvil example (MIT, Copyright
//! (c) 2017 Victor Berger and Smithay contributors).

use smithay::{
    desktop::Window,
    input::pointer::{
        AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
        GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
        GestureSwipeUpdateEvent, GrabStartData as PointerGrabStartData, MotionEvent, PointerGrab,
        PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use crate::{layout, state::{window_state, Ede}};

/// How far (px) a tiled window must be dragged before it leaves its tile.
const UNTILE_PX: f64 = 8.0;

pub struct MoveSurfaceGrab {
    pub start_data: PointerGrabStartData<Ede>,
    pub window: Window,
    pub initial_window_location: Point<i32, Logical>,
}

impl MoveSurfaceGrab {
    pub fn new(start_data: PointerGrabStartData<Ede>, window: Window, initial_window_location: Point<i32, Logical>) -> Self {
        Self { start_data, window, initial_window_location }
    }
}

impl PointerGrab<Ede> for MoveSurfaceGrab {
    fn motion(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        // While the grab is active, no client has pointer focus
        handle.motion(data, None, event);
        // The button that drives the grab is up and its release never came
        // here (a grab started after it, an input device gone): it ends
        // now instead of dragging the window after the pointer (#EDE-222).
        // A keyboard move/resize (Alt+F7/F8, #EDE-243) has no button: a click ends it.
        if self.start_data.button != 0 && !handle.current_pressed().contains(&self.start_data.button) {
            handle.unset_grab(self, data, event.serial, event.time, true);
            return;
        }

        let delta = event.location - self.start_data.location;
        if window_state(&self.window).tile.is_some() {
            if delta.x.hypot(delta.y) < UNTILE_PX {
                return;
            }
            let Some(tiled) = data.desk.space.element_geometry(&self.window) else { return };
            let restore = data.restore_size(&self.window).unwrap_or(tiled.size);
            // From where the press was: a client-side title bar asks for
            // the move only past its own drag threshold, so the pointer is
            // already further down by now (#EDE-65).
            self.initial_window_location = layout::untile_location(self.start_data.location, tiled, restore);
            let loc = (self.initial_window_location.to_f64() + delta).to_i32_round();
            data.motion.pulled = Some((crate::ipc::window_id(&self.window), std::time::Instant::now()));
            data.untile(&self.window, Some(loc));
            return;
        }

        // Muffin's tile preview: where a release here would tile it.
        data.desk.tile_preview.show(&self.window, data.drop_tile(&self.window, event.location).map(|(_, r)| r));

        let new_location = (self.initial_window_location.to_f64() + delta).to_i32_round();
        let threshold = data.config.windows.snap_threshold;
        let snapped = match (data.desk.space.element_geometry(&self.window), data.output_at(event.location).and_then(|o| data.work_area(&o))) {
            (Some(geo), Some(area)) if threshold > 0 => {
                let others: Vec<_> = data
                    .desk.space
                    .elements()
                    .filter(|w| *w != &self.window)
                    .filter_map(|w| data.desk.space.element_geometry(w))
                    .collect();
                let rect = smithay::utils::Rectangle::new(new_location, geo.size);
                layout::magnetic(rect, area, &others, threshold)
            }
            _ => new_location,
        };
        data.move_window(&self.window.clone(), snapped, true);
    }

    fn relative_motion(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, focus, event);
    }

    fn button(&mut self, data: &mut Ede, handle: &mut PointerInnerHandle<'_, Ede>, event: &ButtonEvent) {
        handle.button(data, event);
        // #EDE-243: a keyboard move (Alt+F7, button 0) ends at the first click.
        let button = self.start_data.button;
        if button == 0 || !handle.current_pressed().contains(&button) {
            let pointer = handle.current_location();
            handle.unset_grab(self, data, event.serial, event.time, true);
            if let Some((tile, _)) = data.drop_tile(&self.window, pointer) {
                data.tile(&self.window.clone(), tile);
            }
        }
    }

    fn axis(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        details: AxisFrame,
    ) {
        handle.axis(data, details)
    }

    fn frame(&mut self, data: &mut Ede, handle: &mut PointerInnerHandle<'_, Ede>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(data, event)
    }

    fn gesture_swipe_update(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(data, event)
    }

    fn gesture_swipe_end(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(data, event)
    }

    fn gesture_pinch_begin(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(data, event)
    }

    fn gesture_pinch_update(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(data, event)
    }

    fn gesture_pinch_end(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(data, event)
    }

    fn gesture_hold_begin(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(data, event)
    }

    fn gesture_hold_end(
        &mut self,
        data: &mut Ede,
        handle: &mut PointerInnerHandle<'_, Ede>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(data, event)
    }

    fn start_data(&self) -> &PointerGrabStartData<Ede> {
        &self.start_data
    }

    fn unset(&mut self, data: &mut Ede) {
        data.desk.tile_preview.show(&self.window, None);
        // #EDE-352: where it went is told (the shell's space view follows its window).
        data.window_event(ede_protocol::events::WINDOW_CHANGED, &self.window);
    }
}

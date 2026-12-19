//! #EDE-340: the person's REAL seat in a headless test: the events a
//! backend (libinput) gives the compositor for their own mouse, which is
//! what alone may arm and press the tray's "Allow again".

use ede_compositor::backend::headless::Harness;
use smithay::backend::input::{self as input, ButtonState, Device, DeviceCapability, InputBackend, InputEvent, InputTime, PointerButtonEvent, PointerMotionEvent, UnusedEvent};

pub const BTN_LEFT: u32 = 0x110;

/// A backend that only presses buttons: what libinput's pointer button says.
#[derive(Debug)]
pub struct Fake;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FakeDevice;

impl Device for FakeDevice {
    fn id(&self) -> String {
        "fake".into()
    }
    fn name(&self) -> String {
        "fake mouse".into()
    }
    fn has_capability(&self, capability: DeviceCapability) -> bool {
        capability == DeviceCapability::Pointer
    }
    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }
    fn syspath(&self) -> Option<std::path::PathBuf> {
        None
    }
}

#[derive(Debug)]
pub struct Button(pub ButtonState);

impl input::Event<Fake> for Button {
    fn time(&self) -> InputTime {
        InputTime::from_millis(0)
    }
    fn device(&self) -> FakeDevice {
        FakeDevice
    }
}

impl PointerButtonEvent<Fake> for Button {
    fn button_code(&self) -> u32 {
        BTN_LEFT
    }
    fn state(&self) -> ButtonState {
        self.0
    }
}

impl InputBackend for Fake {
    type Device = FakeDevice;
    type KeyboardKeyEvent = UnusedEvent;
    type PointerAxisEvent = UnusedEvent;
    type PointerButtonEvent = Button;
    type PointerMotionEvent = Motion;
    type PointerMotionAbsoluteEvent = UnusedEvent;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = ();
}

#[derive(Debug)]
pub struct Motion(pub f64, pub f64);

impl input::Event<Fake> for Motion {
    fn time(&self) -> InputTime {
        InputTime::from_millis(0)
    }
    fn device(&self) -> FakeDevice {
        FakeDevice
    }
}

impl PointerMotionEvent<Fake> for Motion {
    fn delta_x(&self) -> f64 {
        self.0
    }
    fn delta_y(&self) -> f64 {
        self.1
    }
    fn delta_x_unaccel(&self) -> f64 {
        self.0
    }
    fn delta_y_unaccel(&self) -> f64 {
        self.1
    }
}

/// A click of the person's real mouse at the pointer.
pub fn real_click(h: &Harness) {
    h.with(|ede| {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(state) });
        }
    });
}

/// The person's real mouse moves the pointer to (x, y).
pub fn real_move(h: &Harness, x: f64, y: f64) {
    h.with(move |ede| {
        let at = ede.desk.seat.get_pointer().unwrap().current_location();
        ede.process_input_event(InputEvent::<Fake>::PointerMotion { event: Motion(x - at.x, y - at.y) });
    });
}


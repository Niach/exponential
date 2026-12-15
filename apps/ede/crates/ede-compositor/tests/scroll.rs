//! #EDE-311 headless: the person's wheel and touchpad, as the libinput
//! backend hands them to `process_input_event`, reach the window under the
//! pointer as wl_pointer axis events (value, value120, source, stop, frame).

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use smithay::backend::input::{
    self as input, Axis, AxisRelativeDirection, AxisSource, Device, DeviceCapability, InputBackend, InputEvent, InputTime, PointerAxisEvent, UnusedEvent,
};

const BLUE: u32 = 0xff00_00ff;

/// A backend that only scrolls: what libinput's `PointerScrollAxis` says.
#[derive(Debug)]
struct Fake;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FakeDevice;

impl Device for FakeDevice {
    fn id(&self) -> String {
        "fake".into()
    }
    fn name(&self) -> String {
        "fake pointer".into()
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

/// One libinput scroll event: per axis (horizontal, vertical) the amount
/// (`None` = the axis is not in the event) and, for a wheel, its v120.
#[derive(Debug, Clone, Copy)]
struct Scroll {
    time: u32,
    source: AxisSource,
    amount: (Option<f64>, Option<f64>),
    v120: (Option<f64>, Option<f64>),
    natural: bool,
}

impl input::Event<Fake> for Scroll {
    fn time(&self) -> InputTime {
        InputTime::from_millis(self.time)
    }
    fn device(&self) -> FakeDevice {
        FakeDevice
    }
}

impl PointerAxisEvent<Fake> for Scroll {
    fn amount(&self, axis: Axis) -> Option<f64> {
        match axis {
            Axis::Horizontal => self.amount.0,
            Axis::Vertical => self.amount.1,
        }
    }
    fn amount_v120(&self, axis: Axis) -> Option<f64> {
        match axis {
            Axis::Horizontal => self.v120.0,
            Axis::Vertical => self.v120.1,
        }
    }
    fn source(&self) -> AxisSource {
        self.source
    }
    fn relative_direction(&self, _axis: Axis) -> AxisRelativeDirection {
        if self.natural {
            AxisRelativeDirection::Inverted
        } else {
            AxisRelativeDirection::Identical
        }
    }
}

impl InputBackend for Fake {
    type Device = FakeDevice;
    type KeyboardKeyEvent = UnusedEvent;
    type PointerAxisEvent = Scroll;
    type PointerButtonEvent = UnusedEvent;
    type PointerMotionEvent = UnusedEvent;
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

fn scroll(h: &Harness, events: Vec<Scroll>) {
    h.with(move |ede| {
        for event in events {
            ede.process_input_event(InputEvent::<Fake>::PointerAxis { event });
        }
    });
}

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

const VERTICAL: u32 = 0;

/// A seat-v9 client (value120 and relative direction) with one window,
/// the pointer over it and its scroll log empty.
fn scrolled_window(h: &Harness) -> Session {
    let mut app = Session::connect_seat(h.connect(), 9);
    app.pointer();
    let t = app.toplevel("terminal");
    app.draw(&t, 300, 200, BLUE);
    let mut ipc = h.ipc();
    let w = ipc.windows().unwrap().into_iter().next().unwrap();
    ipc.input(ede_protocol::InputEvent::PointerMotion { x: (w.x + w.width / 2) as f64, y: (w.y + w.height / 2) as f64 }).unwrap();
    wait_for(&mut app, |c| c.state.pointer_at.is_some());
    app.state.scroll_log.clear();
    app
}

fn wheel(time: u32, v120: f64) -> Scroll {
    // libinput: a wheel's amount is in degrees, 15 per notch.
    Scroll { time, source: AxisSource::Wheel, amount: (None, Some(v120 * 15.0 / 120.0)), v120: (None, Some(v120)), natural: false }
}

fn finger(time: u32, dy: f64, natural: bool) -> Scroll {
    Scroll { time, source: AxisSource::Finger, amount: (None, Some(dy)), v120: (None, None), natural }
}

fn frames(app: &mut Session, n: usize) -> Vec<String> {
    wait_for(app, |c| c.state.scroll_log.iter().filter(|e| *e == "frame").count() >= n);
    std::mem::take(&mut app.state.scroll_log)
}

/// One notch up of a plain wheel, then one of a high-resolution wheel's
/// eighth-notch events: wheel source, value120, the value, one frame each.
#[test]
fn a_wheel_notch_reaches_the_window_as_value120_and_a_frame() {
    let h = harness();
    let mut app = scrolled_window(&h);

    scroll(&h, vec![wheel(10, -120.0)]);
    assert_eq!(frames(&mut app, 1), ["source 0", "value120 0 -120", "direction 0 0", "axis 0 -15", "frame"], "one notch up");

    scroll(&h, vec![wheel(11, -15.0), wheel(12, -15.0)]);
    let hi_res = ["source 0", "value120 0 -15", "direction 0 0", "axis 0 -1.875", "frame"];
    assert_eq!(frames(&mut app, 2), [hi_res, hi_res].concat(), "a high-resolution wheel, an eighth of a notch per event");
    assert!(app.state.axes.iter().all(|(axis, _)| *axis == VERTICAL));
}

/// A two-finger swipe: finger source, continuous values with no value120,
/// and libinput's closing zero becomes axis_stop (kinetic scrolling's cue);
/// natural scrolling is told as an inverted direction.
#[test]
fn a_touchpad_swipe_reaches_the_window_with_its_stop() {
    let h = harness();
    let mut app = scrolled_window(&h);

    scroll(&h, vec![finger(20, -4.0, false), finger(21, -2.5, false), finger(22, 0.0, false)]);
    assert_eq!(
        frames(&mut app, 3),
        ["source 1", "direction 0 0", "axis 0 -4", "frame", "source 1", "direction 0 0", "axis 0 -2.5", "frame", "source 1", "stop 0", "frame"],
        "two moves and the stop"
    );

    scroll(&h, vec![finger(30, 3.0, true), finger(31, 0.0, true)]);
    assert_eq!(frames(&mut app, 2), ["source 1", "direction 0 1", "axis 0 3", "frame", "source 1", "stop 0", "frame"], "natural scrolling");
}

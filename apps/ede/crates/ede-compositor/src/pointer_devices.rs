//! #AOS-15: `[mouse]` and `[touchpad]` on the devices themselves: what
//! libinput can set, set when a device appears and on every config reload.
//! An unset key is the device's own default, so taking a key out of the
//! file puts the device back.

use ede_protocol::PointerDevice as Info;

use crate::config::{Mouse, Touchpad};

/// A device refused a value it can be set to.
type Set = Result<(), String>;

/// One device's switches. What it cannot be set to answers `None` (or no
/// method) and is never set.
pub trait Device {
    fn name(&self) -> String;
    fn is_touchpad(&self) -> bool;
    fn default_speed(&self) -> Option<f64>;
    fn default_natural_scroll(&self) -> Option<bool>;
    fn default_tap(&self) -> Option<bool>;
    /// [`ede_protocol::SCROLL_METHODS`] it has, its default first.
    fn scroll_methods(&self) -> Vec<&'static str>;
    fn set_speed(&mut self, speed: f64) -> Set;
    fn set_natural_scroll(&mut self, on: bool) -> Set;
    fn set_tap(&mut self, on: bool) -> Set;
    fn set_scroll(&mut self, method: &str) -> Set;
}

/// Everything `mouse` or `touchpad` says of `device`; the first refusal,
/// after all of it was tried.
pub fn apply(device: &mut dyn Device, mouse: &Mouse, touchpad: &Touchpad) -> Set {
    let touch = device.is_touchpad();
    let (speed, natural) = if touch { (touchpad.speed, touchpad.natural_scroll) } else { (mouse.speed, mouse.natural_scroll) };
    let mut results = Vec::new();
    if let Some(default) = device.default_speed() {
        results.push(device.set_speed(speed.unwrap_or(default)));
    }
    if let Some(default) = device.default_natural_scroll() {
        results.push(device.set_natural_scroll(natural.unwrap_or(default)));
    }
    if touch {
        if let Some(default) = device.default_tap() {
            results.push(device.set_tap(touchpad.tap.unwrap_or(default)));
        }
        let methods = device.scroll_methods();
        let wanted = touchpad.scroll.as_deref().and_then(|m| methods.iter().find(|have| **have == m));
        if let Some(method) = wanted.or(methods.first()) {
            results.push(device.set_scroll(method));
        }
    }
    results.into_iter().collect::<Result<(), String>>().map_err(|e| format!("{}: {e}", device.name()))
}

/// What the devices together can be set to: one that can is enough.
pub fn info<'a>(devices: impl Iterator<Item = &'a dyn Device>) -> ede_protocol::PointerDevices {
    let mut out = ede_protocol::PointerDevices::default();
    for device in devices {
        let slot = if device.is_touchpad() { &mut out.touchpad } else { &mut out.mouse };
        let info: &mut Info = slot.get_or_insert_with(Default::default);
        info.natural_scroll = info.natural_scroll.or(device.default_natural_scroll());
        info.tap = info.tap.or(device.default_tap());
        for method in device.scroll_methods() {
            if !info.scroll.iter().any(|m| m == method) {
                info.scroll.push(method.into());
            }
        }
    }
    out
}

/// The pointers plugged in (none without the real session's libinput).
#[derive(Default)]
pub struct PointerDevices {
    devices: Vec<Box<dyn Device>>,
}

impl PointerDevices {
    /// Applies the config to every device; the first refusal.
    pub fn configure(&mut self, mouse: &Mouse, touchpad: &Touchpad) -> Set {
        let results: Vec<Set> = self.devices.iter_mut().map(|d| apply(d.as_mut(), mouse, touchpad)).collect();
        results.into_iter().collect()
    }

    pub fn info(&self) -> ede_protocol::PointerDevices {
        info(self.devices.iter().map(|d| d.as_ref()))
    }

    /// A device appeared: it is set at once.
    pub fn add(&mut self, mut device: Box<dyn Device>, mouse: &Mouse, touchpad: &Touchpad) {
        if let Err(e) = apply(device.as_mut(), mouse, touchpad) {
            tracing::warn!("a pointer setting was refused: {e}");
        }
        self.devices.push(device);
    }

    pub fn remove(&mut self, name: &str) {
        self.devices.retain(|d| d.name() != name);
    }
}

#[cfg(feature = "udev")]
mod libinput {
    use smithay::reexports::input::{Device as Input, DeviceCapability, DeviceConfigError, ScrollMethod};

    use super::{Device, Set};

    fn said(result: Result<(), DeviceConfigError>, what: &str) -> Set {
        result.map_err(|e| format!("{what}: {e:?}"))
    }

    fn method(name: &str) -> ScrollMethod {
        if name == "edge" {
            ScrollMethod::Edge
        } else {
            ScrollMethod::TwoFinger
        }
    }

    /// `device`, when it moves the pointer.
    pub fn pointer(device: &Input) -> Option<Box<dyn Device>> {
        device.has_capability(DeviceCapability::Pointer).then(|| Box::new(device.clone()) as Box<dyn Device>)
    }

    impl Device for Input {
        fn name(&self) -> String {
            self.sysname().to_string()
        }
        /// As every desktop tells them apart: it can tap.
        fn is_touchpad(&self) -> bool {
            self.config_tap_finger_count() > 0
        }
        fn default_speed(&self) -> Option<f64> {
            self.config_accel_is_available().then(|| self.config_accel_default_speed())
        }
        fn default_natural_scroll(&self) -> Option<bool> {
            self.config_scroll_has_natural_scroll().then(|| self.config_scroll_default_natural_scroll_enabled())
        }
        fn default_tap(&self) -> Option<bool> {
            (self.config_tap_finger_count() > 0).then(|| self.config_tap_default_enabled())
        }
        fn scroll_methods(&self) -> Vec<&'static str> {
            let have = self.config_scroll_methods();
            let mut methods: Vec<&'static str> = ede_protocol::SCROLL_METHODS.into_iter().filter(|m| have.contains(&method(m))).collect();
            if self.config_scroll_default_method() == Some(ScrollMethod::Edge) {
                methods.reverse();
            }
            methods
        }
        fn set_speed(&mut self, speed: f64) -> Set {
            said(self.config_accel_set_speed(speed), "speed")
        }
        fn set_natural_scroll(&mut self, on: bool) -> Set {
            said(self.config_scroll_set_natural_scroll_enabled(on), "natural scrolling")
        }
        fn set_tap(&mut self, on: bool) -> Set {
            said(self.config_tap_set_enabled(on), "tap to click")
        }
        fn set_scroll(&mut self, name: &str) -> Set {
            said(self.config_scroll_set_method(method(name)), "scrolling")
        }
    }
}
#[cfg(feature = "udev")]
pub use libinput::pointer;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        touchpad: bool,
        speed: f64,
        natural: bool,
        tap: bool,
        scroll: String,
        refuses: bool,
    }

    impl Device for Fake {
        fn name(&self) -> String {
            if self.touchpad { "event7" } else { "event3" }.into()
        }
        fn is_touchpad(&self) -> bool {
            self.touchpad
        }
        fn default_speed(&self) -> Option<f64> {
            Some(0.0)
        }
        fn default_natural_scroll(&self) -> Option<bool> {
            Some(false)
        }
        fn default_tap(&self) -> Option<bool> {
            self.touchpad.then_some(false)
        }
        fn scroll_methods(&self) -> Vec<&'static str> {
            if self.touchpad { vec!["two-finger"] } else { vec![] }
        }
        fn set_speed(&mut self, speed: f64) -> Set {
            if self.refuses {
                return Err("speed: Invalid".into());
            }
            self.speed = speed;
            Ok(())
        }
        fn set_natural_scroll(&mut self, on: bool) -> Set {
            self.natural = on;
            Ok(())
        }
        fn set_tap(&mut self, on: bool) -> Set {
            self.tap = on;
            Ok(())
        }
        fn set_scroll(&mut self, method: &str) -> Set {
            self.scroll = method.into();
            Ok(())
        }
    }

    #[test]
    fn each_kind_takes_its_own_table_and_an_unset_key_is_the_devices_own() {
        let mouse = Mouse { speed: Some(-0.27), natural_scroll: None };
        let touchpad = Touchpad { speed: Some(0.5), natural_scroll: Some(true), scroll: Some("edge".into()), tap: Some(true) };
        let mut m = Fake { natural: true, ..Default::default() };
        apply(&mut m, &mouse, &touchpad).unwrap();
        assert_eq!((m.speed, m.natural, m.tap), (-0.27, false, false), "its own default again");
        let mut t = Fake { touchpad: true, ..Default::default() };
        apply(&mut t, &mouse, &touchpad).unwrap();
        assert_eq!((t.speed, t.natural, t.tap, t.scroll.as_str()), (0.5, true, true, "two-finger"), "a way it does not scroll is its default");
    }

    #[test]
    fn a_refusal_is_said_and_the_rest_is_still_set() {
        let mut m = Fake { refuses: true, ..Default::default() };
        let error = apply(&mut m, &Mouse { speed: Some(0.3), natural_scroll: Some(true) }, &Touchpad::default()).unwrap_err();
        assert!(error.contains("event3") && error.contains("speed"), "{error}");
        assert!(m.natural);
    }

    #[test]
    fn what_is_plugged_in_is_what_settings_offers() {
        let mut devices = PointerDevices::default();
        assert_eq!(devices.info(), ede_protocol::PointerDevices::default());
        devices.add(Box::new(Fake::default()), &Mouse::default(), &Touchpad::default());
        assert!(devices.info().touchpad.is_none());
        devices.add(Box::new(Fake { touchpad: true, ..Default::default() }), &Mouse::default(), &Touchpad::default());
        assert_eq!(devices.info().touchpad.unwrap(), Info { natural_scroll: Some(false), tap: Some(false), scroll: vec!["two-finger".into()] });
        devices.remove("event7");
        assert!(devices.info().touchpad.is_none() && devices.info().mouse.is_some());
    }
}

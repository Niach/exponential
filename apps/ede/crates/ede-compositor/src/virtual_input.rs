//! #EDE-323: what a virtual input device (uinput: any process of the
//! person's that may open `/dev/uinput` makes one) reaches while a sealed
//! prompt is up. Split by what the prompt takes, not by device alone:
//!
//! - **Typed** ([`Prompt::Typed`]: the lock, polkit, the secret password
//!   prompt): answered by a secret the person knows, so a virtual
//!   keyboard's KEYS pass (a remapper such as keyd grabs the hardware
//!   keyboard: its virtual one is the person's only keys). Garbage typed or
//!   Cancel is harmless; these prompts have no other control. Everything
//!   else of a virtual device (pointer, touch, tablet, gestures) is dropped.
//! - **Press** ([`Prompt::Press`]: consent, the share chooser, the secret
//!   approval): answered by a press alone, so ALL of a virtual device's
//!   input is dropped.
//!
//! Either way, the release of a key or button that was down before the
//! prompt opened passes (and is forgotten), so nothing stays stuck for
//! the clients after it. A device root's policy file names
//! (`[input] virtual_devices`, [`crate::consent::POLICY_PATH`]) passes
//! everything, but only where the person cannot open `/dev/uinput` for
//! writing: there only root made it, so its name means something. Where
//! the person can (e.g. a Steam udev rule's ACL), any process could take
//! the name: the list is ignored and that is logged once.
//!
//! Review K4: a device on a bus whose device file the person's user can
//! open for writing (a udev `uaccess` rule, e.g. OpenRGB's for keyboards
//! and mice) is one any of their programs can drive. It is NOT blocked:
//! the compositor logs it once per device, and a press prompt says so in
//! one plain line while it is the keyboard or mouse in use
//! ([`VirtualInput::controllable`]). Root's policy may treat such devices
//! as virtual on press prompts (`[input] writable_devices_as_virtual =
//! true`, off by default); never on a typed prompt (the lock, polkit).

use std::collections::{HashMap, HashSet};

/// The sealed prompt that is up, as far as input goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// Answered by typing a secret the person knows.
    Typed,
    /// Answered by a press alone.
    Press,
}

/// What an event of a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Key { code: u32, pressed: bool },
    Button { code: u32, pressed: bool },
    /// Motion, axis, touch, tablet, gestures.
    Other,
}

/// A virtual device the compositor knows.
#[derive(Debug, Default)]
pub struct Device {
    pub name: String,
    /// Root's policy names it and the person cannot make devices.
    pub trusted: bool,
    /// Review K4: a device on a bus the person's user can write, treated
    /// as virtual on press prompts alone (root's policy asked for it).
    pub hardware: bool,
    keys: HashSet<u32>,
    buttons: HashSet<u32>,
    /// Every key of it held, passed or not (review C1: a chord dropped
    /// over a press prompt still gets its line).
    held: HashSet<u32>,
}

impl Device {
    pub fn new(name: impl Into<String>, trusted: bool) -> Self {
        Device { name: name.into(), trusted, ..Device::default() }
    }

    /// Whether `event` reaches the desk while `prompt` is up (none = no
    /// sealed prompt). What passes is tracked, so a release later knows.
    pub fn admits(&mut self, prompt: Option<Prompt>, event: Class) -> bool {
        if let Class::Key { code, pressed } = event {
            if pressed {
                self.held.insert(code);
            } else {
                self.held.remove(&code);
            }
        }
        let pass = match (prompt, event) {
            (None, _) => true,
            _ if self.trusted => true,
            (Some(Prompt::Typed), _) if self.hardware => true,
            (Some(Prompt::Typed), Class::Key { .. }) => true,
            // The release of what was down before.
            (Some(_), Class::Key { code, pressed: false }) => self.keys.contains(&code),
            (Some(_), Class::Button { code, pressed: false }) => self.buttons.contains(&code),
            (Some(_), _) => false,
        };
        if pass {
            match event {
                Class::Key { code, pressed: true } => {
                    self.keys.insert(code);
                }
                Class::Key { code, pressed: false } => {
                    self.keys.remove(&code);
                }
                Class::Button { code, pressed: true } => {
                    self.buttons.insert(code);
                }
                Class::Button { code, pressed: false } => {
                    self.buttons.remove(&code);
                }
                Class::Other => {}
            }
        }
        pass
    }
}

/// The virtual devices, by libinput sysname.
#[derive(Debug, Default)]
pub struct VirtualInput {
    pub devices: HashMap<String, Device>,
    /// The policy names a device but the person can write `/dev/uinput`:
    /// said once.
    pub said_ignored: bool,
    /// Review K4: devices on a bus the person's user can write, by sysname:
    /// what they are (a virtual device is never here).
    pub writable: HashMap<String, Vec<Controllable>>,
    /// Their names, logged once each.
    said_writable: HashSet<String>,
}

pub use ede_protocol::prompt::Controllable;

/// Whether this process (the person's compositor) may open `devnode` for
/// writing: then any process of the person's may.
pub fn person_can_write(devnode: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(devnode.as_os_str().as_bytes()) else { return false };
    // Safety: a NUL-terminated path; access(2) reads nothing else.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// Whether this process (the person's compositor) may open `/dev/uinput`
/// for writing: then any process of theirs may make a device of any name.
pub fn person_can_make_devices() -> bool {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(std::path::Path::new("/dev/uinput").as_os_str().as_bytes()).unwrap_or_default();
    // Safety: a NUL-terminated path; access(2) reads nothing else.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

impl VirtualInput {
    /// A virtual device appeared: trusted when `listed` (root's policy
    /// names it) and `person_can_make` is false.
    pub fn added(&mut self, sysname: &str, name: &str, listed: bool, person_can_make: bool) {
        let trusted = listed && !person_can_make;
        if listed && person_can_make && !self.said_ignored {
            self.said_ignored = true;
            tracing::warn!(device = name, "root's policy names this virtual device, but the person can write /dev/uinput, so any process could take its name: it gets no input through a sealed prompt");
        }
        tracing::info!(device = name, sysname, trusted, "a virtual input device");
        self.devices.insert(sysname.to_string(), Device::new(name, trusted));
    }

    pub fn removed(&mut self, sysname: &str) {
        self.devices.remove(sysname);
        self.writable.remove(sysname);
    }

    /// Review K4: a device on a bus appeared that the person's user can
    /// write (`kinds`: what it is). Logged once per device; with
    /// `as_virtual` (root's policy) it gets no input through a press prompt.
    /// Whether it is a keyboard or a pointer (it counts for the warning).
    pub fn added_writable(&mut self, sysname: &str, name: &str, devnode: &str, kinds: &[Controllable], as_virtual: bool) -> bool {
        if kinds.is_empty() {
            return false;
        }
        if self.said_writable.insert(name.to_string()) {
            tracing::warn!(device = name, devnode, as_virtual, "other programs of the person's can control this input device: its device file is writable by the person's user (a udev uaccess rule)");
        }
        self.writable.insert(sysname.to_string(), kinds.to_vec());
        if as_virtual {
            self.devices.insert(sysname.to_string(), Device { name: name.to_string(), hardware: true, ..Device::default() });
        }
        true
    }

    /// Re-check K4: what kinds of input device present other programs of
    /// the person's can control: ANY keyboard or pointer on a bus whose
    /// node the person's user can write, used or not (what was used last
    /// is no one's to decide: a virtual tap moved it). A press prompt's
    /// warning, decided as it starts.
    pub fn controllable(&self) -> Vec<Controllable> {
        let any = |k: Controllable| self.writable.values().any(|kinds| kinds.contains(&k));
        [Controllable::Keyboard, Controllable::Mouse].into_iter().filter(|k| any(*k)).collect()
    }

    /// Review C1: `event` of device `sysname` is Ctrl+Alt+Delete going down
    /// (with Ctrl and Alt held on that device; codes are xkb, evdev + 8).
    pub fn is_chord(&self, sysname: &str, event: Class) -> bool {
        const CTRL: [u32; 2] = [29 + 8, 97 + 8];
        const ALT: [u32; 2] = [56 + 8, 100 + 8];
        let Class::Key { code, pressed: true } = event else { return false };
        self.devices.get(sysname).is_some_and(|d| {
            let held = |keys: [u32; 2]| keys.iter().any(|k| d.held.contains(k));
            ede_protocol::prompt::arm_chord::is_near(code.saturating_sub(8), held(CTRL), held(ALT))
        })
    }

    /// Whether `event` of device `sysname` reaches the desk: a device that
    /// is not virtual always does.
    pub fn admits(&mut self, sysname: &str, prompt: Option<Prompt>, event: Class) -> bool {
        self.devices.get_mut(sysname).is_none_or(|d| d.admits(prompt, event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 30;
    const ENTER: u32 = 28;
    const LEFT: u32 = 0x110;

    fn key(code: u32, pressed: bool) -> Class {
        Class::Key { code, pressed }
    }

    fn button(code: u32, pressed: bool) -> Class {
        Class::Button { code, pressed }
    }

    #[test]
    fn with_no_prompt_everything_passes() {
        let mut d = Device::new("v", false);
        for e in [key(A, true), key(A, false), button(LEFT, true), button(LEFT, false), Class::Other] {
            assert!(d.admits(None, e));
        }
    }

    #[test]
    fn a_typed_prompt_takes_a_virtual_keyboard_but_nothing_else() {
        let mut d = Device::new("keyd virtual keyboard", false);
        for e in [key(A, true), key(A, false), key(ENTER, true), key(ENTER, false)] {
            assert!(d.admits(Some(Prompt::Typed), e), "{e:?}");
        }
        for e in [button(LEFT, true), button(LEFT, false), Class::Other] {
            assert!(!d.admits(Some(Prompt::Typed), e), "{e:?}");
        }
    }

    #[test]
    fn a_press_prompt_takes_nothing_of_a_virtual_device() {
        let mut d = Device::new("v", false);
        for e in [key(A, true), key(A, false), key(ENTER, true), key(ENTER, false), button(LEFT, true), button(LEFT, false), Class::Other] {
            assert!(!d.admits(Some(Prompt::Press), e), "{e:?}");
        }
    }

    /// Review C1: a virtual keyboard's Ctrl+Alt+Delete dropped over a press
    /// prompt is still known as the chord (its line says it armed
    /// nothing); a writable device root's policy treats as virtual too.
    #[test]
    fn a_dropped_chord_is_known() {
        const CTRL: u32 = 29 + 8;
        const ALT: u32 = 56 + 8;
        const DELETE: u32 = 111 + 8;
        let mut v = VirtualInput::default();
        v.added("event9", "keyd virtual keyboard", false, false);
        v.added_writable("event4", "Keychron K2", "/dev/input/event4", &[Controllable::Keyboard], true);
        for sysname in ["event9", "event4"] {
            for code in [CTRL, ALT] {
                assert!(!v.admits(sysname, Some(Prompt::Press), key(code, true)));
            }
            assert!(!v.admits(sysname, Some(Prompt::Press), key(DELETE, true)));
            assert!(v.is_chord(sysname, key(DELETE, true)), "{sysname}");
            assert!(!v.is_chord(sysname, key(DELETE, false)));
            assert!(!v.admits(sysname, Some(Prompt::Press), key(ALT, false)));
            assert!(!v.is_chord(sysname, key(DELETE, true)), "{sysname}: Alt is up");
        }
        assert!(!v.is_chord("event1", key(DELETE, true)), "not a virtual device");
    }

    #[test]
    fn what_was_down_before_the_prompt_is_released_once() {
        for prompt in [Prompt::Typed, Prompt::Press] {
            let mut d = Device::new("v", false);
            assert!(d.admits(None, key(A, true)));
            assert!(d.admits(None, button(LEFT, true)));
            assert!(d.admits(Some(prompt), key(A, false)), "{prompt:?}: the key's release");
            assert!(d.admits(Some(prompt), button(LEFT, false)), "{prompt:?}: the button's release");
            assert!(!d.admits(Some(prompt), button(LEFT, false)), "{prompt:?}: only once");
            if prompt == Prompt::Press {
                assert!(!d.admits(Some(prompt), key(A, false)), "only once");
            }
        }
    }

    #[test]
    fn a_key_pressed_into_a_typed_prompt_is_released_under_a_press_prompt() {
        let mut d = Device::new("v", false);
        assert!(d.admits(Some(Prompt::Typed), key(A, true)));
        assert!(!d.admits(Some(Prompt::Press), key(A, true)), "no repeat press");
        assert!(d.admits(Some(Prompt::Press), key(A, false)));
    }

    /// Review K4: a writable device on a bus is not blocked by default; the
    /// warning names what of it is in use; with root's setting it is
    /// treated as virtual on press prompts alone, never on a typed one.
    #[test]
    fn a_writable_device_warns_and_is_blocked_only_on_press_prompts_when_root_says() {
        let mut v = VirtualInput::default();
        v.added_writable("event4", "Keychron K2", "/dev/input/event4", &[Controllable::Keyboard], false);
        v.added_writable("event5", "Logitech mouse", "/dev/input/event5", &[Controllable::Mouse], false);
        assert_eq!(v.controllable(), [Controllable::Keyboard, Controllable::Mouse], "present is enough: nothing need be used");
        // A virtual keyboard tapped changes nothing (it is never writable).
        v.added("event9", "py-evdev-uinput", false, true);
        assert_eq!(v.controllable(), [Controllable::Keyboard, Controllable::Mouse]);
        assert!(v.admits("event4", Some(Prompt::Press), key(ENTER, true)), "not blocked by default");
        v.added_writable("event6", "Keychron K2", "/dev/input/event6", &[Controllable::Keyboard, Controllable::Mouse], true);
        assert!(!v.admits("event6", Some(Prompt::Press), key(ENTER, true)), "root's setting: virtual on a press prompt");
        assert!(!v.admits("event6", Some(Prompt::Press), button(LEFT, true)));
        assert!(v.admits("event6", Some(Prompt::Typed), key(A, true)), "never on the lock or polkit");
        assert!(v.admits("event6", Some(Prompt::Typed), button(LEFT, true)));
        assert!(v.admits("event6", None, button(LEFT, true)));
        v.removed("event4");
        assert!(v.controllable().contains(&Controllable::Keyboard), "event6 is a keyboard too");
        v.removed("event6");
        assert_eq!(v.controllable(), [Controllable::Mouse], "gone");
        v.removed("event5");
        assert!(v.controllable().is_empty());
    }

    #[test]
    fn a_trusted_device_passes_only_where_the_person_cannot_make_devices() {
        let mut v = VirtualInput::default();
        v.added("event7", "mouse remapper", true, false);
        v.added("event8", "mouse remapper", true, true);
        v.added("event9", "other", false, false);
        assert!(v.admits("event7", Some(Prompt::Press), button(LEFT, true)));
        assert!(!v.admits("event8", Some(Prompt::Press), button(LEFT, true)), "the name could be anyone's");
        assert!(!v.admits("event9", Some(Prompt::Press), button(LEFT, true)));
        assert!(v.said_ignored);
        assert!(v.admits("event3", Some(Prompt::Press), button(LEFT, true)), "a device on a bus");
    }
}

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
    keys: HashSet<u32>,
    buttons: HashSet<u32>,
}

impl Device {
    pub fn new(name: impl Into<String>, trusted: bool) -> Self {
        Device { name: name.into(), trusted, ..Device::default() }
    }

    /// Whether `event` reaches the desk while `prompt` is up (none = no
    /// sealed prompt). What passes is tracked, so a release later knows.
    pub fn admits(&mut self, prompt: Option<Prompt>, event: Class) -> bool {
        let pass = match (prompt, event) {
            (None, _) => true,
            _ if self.trusted => true,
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

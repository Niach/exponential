//! macOS: ARC opens at sign-in once this computer is set up. The app itself
//! is the login item (SMAppService): it shows as ARC under Login Items, the
//! person can turn it off there, and it goes away with the app.

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSBundle, NSString, NSUserDefaults};

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

/// Asked once: turned off under Login Items, it stays off.
const ASKED: &str = "OpensAtLogin";
/// `SMAppServiceStatusNotRegistered`, `SMAppServiceStatusEnabled`.
const NOT_REGISTERED: isize = 0;
const ENABLED: isize = 1;

static DONE: AtomicBool = AtomicBool::new(false);

pub fn open_at_login() {
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    // Only the app in its bundle, not a build run from a terminal.
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let defaults = NSUserDefaults::standardUserDefaults();
    let asked = NSString::from_str(ASKED);
    if defaults.boolForKey(&asked) {
        return;
    }
    // macOS 13 and later.
    let Some(class) = AnyClass::get(c"SMAppService") else { return };
    // SAFETY: SMAppService's documented methods, on the main thread.
    unsafe {
        let service: Option<Retained<AnyObject>> = msg_send![class, mainAppService];
        let Some(service) = service else { return };
        let status: isize = msg_send![&*service, status];
        if status == NOT_REGISTERED {
            let mut error: *mut AnyObject = std::ptr::null_mut();
            let registered: Bool = msg_send![&*service, registerAndReturnError: &mut error];
            if !registered.as_bool() {
                let error: Option<Retained<NSString>> = error.as_ref().and_then(|error| msg_send![error, localizedDescription]);
                return log::error!("open at login: {}", error.map(|error| error.to_string()).unwrap_or_default());
            }
        }
    }
    defaults.setBool_forKey(true, &asked);
}

/// #EXP-2931: "Run in the background" is off: ARC no longer opens at
/// sign-in, until the switch is on again. One the person turned off
/// themselves stays theirs.
pub fn keep_closed_at_login() {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let Some(class) = AnyClass::get(c"SMAppService") else { return };
    // SAFETY: SMAppService's documented methods, on the main thread.
    unsafe {
        let service: Option<Retained<AnyObject>> = msg_send![class, mainAppService];
        let Some(service) = service else { return };
        let status: isize = msg_send![&*service, status];
        if status != ENABLED {
            return;
        }
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let removed: Bool = msg_send![&*service, unregisterAndReturnError: &mut error];
        if !removed.as_bool() {
            let error: Option<Retained<NSString>> = error.as_ref().and_then(|error| msg_send![error, localizedDescription]);
            return log::error!("stay closed at login: {}", error.map(|error| error.to_string()).unwrap_or_default());
        }
    }
    NSUserDefaults::standardUserDefaults().setBool_forKey(false, &NSString::from_str(ASKED));
    DONE.store(false, Ordering::Relaxed);
}

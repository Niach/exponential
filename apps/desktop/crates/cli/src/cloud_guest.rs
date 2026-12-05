//! #EXP-2365: the daemon inside a cloud device's VM. The guest's boot helper
//! (`exponential-cloud-guest boot`, crates/cloud-guest) writes [`MARKER`]
//! from the host's MMDS; its presence makes this daemon register as kind
//! `cloud` and take SIGUSR1 as "the VM was just restored from a snapshot:
//! reconnect now" (sent by the guest agent after the host's vsock ping).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by the resume signal beside [`sync::request_wake`] (that one has a
/// single taker, the sync watchdog): the daemon loop takes this one and
/// redials its steer control channel at once.
static CONTROL_REDIAL: AtomicBool = AtomicBool::new(false);

/// Take a pending resume for the control channel (one taker: the daemon's
/// main loop, at its next 1 s tick).
pub fn take_control_redial() -> bool {
    CONTROL_REDIAL.swap(false, Ordering::SeqCst)
}

/// Written by the guest's boot helper; never carries the install token.
pub const MARKER: &str = "/etc/exponential/cloud-guest.json";

/// The device kind this daemon registers as.
pub fn device_kind() -> &'static str {
    kind_for(Path::new(MARKER).exists())
}

fn kind_for(cloud_guest: bool) -> &'static str {
    if cloud_guest {
        "cloud"
    } else {
        "server"
    }
}

/// On a cloud guest: SIGUSR1 → [`sync::request_wake`] (the sync watchdog
/// restarts the pipelines and drops pooled connections at its next 1s
/// tick) and [`take_control_redial`] (the daemon redials the steer control
/// socket and re-announces presence). Anywhere else SIGUSR1 keeps its
/// default.
pub fn install_resume_signal() {
    if Path::new(MARKER).exists() {
        install_handler();
    }
}

#[cfg(unix)]
fn install_handler() {
    extern "C" fn on_resume(_: libc::c_int) {
        // Async-signal-safe: atomic stores only.
        sync::request_wake();
        CONTROL_REDIAL.store(true, Ordering::SeqCst);
    }
    // SAFETY: installs a handler that only stores atomics.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_resume as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut()) != 0 {
            log::warn!("cloud guest: SIGUSR1 handler: {}", std::io::Error::last_os_error());
        }
    }
}

#[cfg(not(unix))]
fn install_handler() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_decides_the_kind() {
        assert_eq!(kind_for(true), "cloud");
        assert_eq!(kind_for(false), "server");
    }

    #[cfg(unix)]
    #[test]
    fn sigusr1_requests_a_wake() {
        install_handler();
        while sync::take_wake_request() {}
        while take_control_redial() {}
        // SAFETY: signals this test process only.
        unsafe { libc::raise(libc::SIGUSR1) };
        assert!(sync::take_wake_request());
        // The control channel gets its own copy of the same resume.
        assert!(take_control_redial());
        assert!(!take_control_redial());
    }
}

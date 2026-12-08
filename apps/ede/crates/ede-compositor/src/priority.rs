//! #EXP-2555 (workstream 3): the compositor's main thread (its event loop,
//! which also renders and presents) above same-weight work in its cgroup.
//!
//! The compositor runs in the person's logind session scope; whatever it
//! starts without a scope of its own (autostart commands, Xwayland) and a
//! build started from there share it at the same nice. RealtimeKit
//! (`org.freedesktop.RealtimeKit1`, the system bus; what PipeWire uses) is
//! the unprivileged way up: nice [`UI_NICE`], weight 9548 against a nice-0
//! thread's 1024. rtkit sets SCHED_RESET_ON_FORK too, so a helper or an app
//! the compositor starts afterwards begins at nice 0, never at -10.
//!
//! `busctl` (as for the user manager's units), from a short-lived thread:
//! the main loop never waits on D-Bus. No rtkit, or a refusal: one log
//! line, nothing changes. `EXP_UI_PRIORITY=0` skips it (the bench's A/B).
//! Not SCHED_RR: a realtime compositor that spins (a stuck GPU wait) would
//! take a core from everything, rtkit's watchdog demotes it after a while
//! anyway, and nice already wins the frame.

use std::process::{Command, Stdio};

/// The main thread's nice (rtkit allows down to -15).
pub const UI_NICE: i32 = -10;

/// Call on the main thread, before the event loop runs.
pub fn raise_main_thread() {
    if std::env::var_os("EXP_UI_PRIORITY").is_some_and(|v| v == "0") {
        tracing::info!("ui priority: off (EXP_UI_PRIORITY=0)");
        return;
    }
    // SAFETY: getpid/gettid have no preconditions.
    let (pid, tid) = unsafe { (libc::getpid(), libc::syscall(libc::SYS_gettid)) };
    let spawned = std::thread::Builder::new().name("ui-priority".into()).spawn(move || {
        let out = Command::new("busctl").args(rtkit_args(pid as u64, tid as u64, UI_NICE)).stdin(Stdio::null()).output();
        match out {
            Ok(out) if out.status.success() => tracing::info!("ui priority: the main thread at nice {UI_NICE} (rtkit)"),
            Ok(out) => tracing::info!("ui priority: rtkit refused, the main thread unchanged: {}", String::from_utf8_lossy(&out.stderr).trim()),
            Err(e) => tracing::info!("ui priority: no busctl, the main thread unchanged: {e}"),
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("ui priority: no thread for the rtkit call: {e}");
    }
}

/// `busctl`'s arguments for rtkit's `MakeThreadHighPriorityWithPID`
/// (`--` so the negative nice is not read as an option).
pub fn rtkit_args(pid: u64, tid: u64, nice: i32) -> Vec<String> {
    ["--system", "--timeout=5", "call", "org.freedesktop.RealtimeKit1", "/org/freedesktop/RealtimeKit1", "org.freedesktop.RealtimeKit1", "MakeThreadHighPriorityWithPID", "tti", "--"]
        .iter()
        .map(|s| s.to_string())
        .chain([pid.to_string(), tid.to_string(), nice.to_string()])
        .collect()
}

/// The CPU weight of a helper's scope (#EXP-2555): the helpers that draw
/// what the person is looking at (the panel, the polkit prompt) outweigh
/// their siblings tenfold; the rest keep the default.
pub fn helper_cpu_weight(name: &str) -> Option<u32> {
    matches!(name, "exponential-shell" | "exponential-polkit-agent").then_some(1000)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_rtkit_call_names_this_thread_and_ends_the_options() {
        let args = super::rtkit_args(41, 42, -10);
        assert_eq!(args[args.len() - 5..], ["tti", "--", "41", "42", "-10"]);
        assert_eq!(args[0], "--system");
    }

    #[test]
    fn only_the_drawing_helpers_outweigh_their_siblings() {
        assert_eq!(super::helper_cpu_weight("exponential-shell"), Some(1000));
        assert_eq!(super::helper_cpu_weight("exponential-polkit-agent"), Some(1000));
        assert_eq!(super::helper_cpu_weight("exponential-services"), None);
        assert_eq!(super::helper_cpu_weight("xdg-desktop-portal-exponential"), None);
    }
}

//! #EXP-2555 (workstream 3): the UI thread wins the CPU, against the app's
//! own background threads and against same-weight work in its cgroup.
//!
//! Linux schedules threads, not processes: every thread of the IDE runs at
//! the same nice as its main thread, so a sync burst, an engine run or 32
//! busy gpui workers take the CPU from the thread that paints the next
//! frame. Inside one cgroup (the desktop session's scope) the scheduler
//! splits a core by weight: nice 0 = 1024, nice 10 = 110, so a UI thread
//! beside ten busy nice-10 workers still gets ~half of its core instead of
//! a ~tenth.
//!
//! [`background`] marks the calling thread as background work: Linux nice
//! [`NICE`] (never raised when it already runs lower), macOS QoS utility,
//! Windows `THREAD_PRIORITY_BELOW_NORMAL`. Call it first thing on a thread
//! the UI never waits on in a frame (a tokio runtime's `on_thread_start`, a
//! sync loop). A thread it spawns afterwards inherits the priority (Linux,
//! macOS).

/// The UI thread's nice on Linux (rtkit allows down to -15; PipeWire asks
/// for -11): weight 9548 against a nice-0 thread's 1024.
pub const UI_NICE: i32 = -10;

/// The calling thread is the UI thread (gpui's event loop, which also
/// renders): call it on the main thread before the event loop starts.
///
/// On mint the IDE runs in the desktop session's scope beside the person's
/// terminals, and eDE's shell beside whatever its compositor starts; a
/// build there runs at the same nice, so with every core busy the thread
/// that paints got its slice as one of ~33 runnable threads per core (real
/// window: hover 17 → 101 ms, typing 33 → 202 ms, `scripts/perf/README.md`).
///
/// Linux (feature `rtkit`): RealtimeKit (`org.freedesktop.RealtimeKit1`,
/// the system bus) sets nice [`UI_NICE`], the unprivileged way up
/// (RLIMIT_NICE is 0 for a person). rtkit also sets SCHED_RESET_ON_FORK, so
/// a thread the UI thread spawns afterwards starts at nice 0, never at -10.
/// The call runs on a short-lived thread (the bus connection is the slow
/// part); no rtkit or a refusal = one log line, nothing changes.
/// `EXP_UI_PRIORITY=0` skips it (the lag rig's A/B). Windows:
/// `THREAD_PRIORITY_ABOVE_NORMAL`. macOS: nothing, the main thread already
/// runs at QoS user-interactive, above gpui's GCD workers.
pub fn ui() {
    if std::env::var_os("EXP_UI_PRIORITY").is_some_and(|v| v == "0") {
        return;
    }
    #[cfg(all(target_os = "linux", feature = "rtkit"))]
    {
        // SAFETY: getpid/gettid have no preconditions.
        let (pid, tid) = unsafe { (libc::getpid() as u64, libc::syscall(libc::SYS_gettid) as u64) };
        let spawned = std::thread::Builder::new().name("ui-priority".into()).spawn(move || match rtkit_high_priority(pid, tid, UI_NICE) {
            Ok(()) => log::info!("ui priority: the UI thread at nice {UI_NICE} (rtkit)"),
            Err(err) => log::info!("ui priority: rtkit refused or absent, the UI thread unchanged: {err}"),
        });
        if let Err(err) = spawned {
            log::warn!("ui priority: no thread for the rtkit call: {err}");
        }
    }
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
        // SAFETY: the pseudo handle of the calling (main) thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
}

/// rtkit's `MakeThreadHighPriorityWithPID` (the plain variant would name
/// the bus connection's process, which is this one anyway, but the PID
/// variant is what rtkit checks against the thread's owner).
#[cfg(all(target_os = "linux", feature = "rtkit"))]
fn rtkit_high_priority(pid: u64, tid: u64, nice: i32) -> zbus::Result<()> {
    let bus = zbus::blocking::Connection::system()?;
    bus.call_method(Some("org.freedesktop.RealtimeKit1"), "/org/freedesktop/RealtimeKit1", Some("org.freedesktop.RealtimeKit1"), "MakeThreadHighPriorityWithPID", &(pid, tid, nice))?;
    Ok(())
}

/// The background threads' nice on Linux (SCHED_OTHER weight 110 against
/// the UI thread's 1024).
pub const NICE: i32 = 10;

/// The calling thread below the UI: see the crate docs. Best effort: a
/// refused call leaves the thread as it was.
pub fn background() {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: plain syscalls on the calling thread (gettid; `who` = that
        // tid is this thread only, nice being per-thread on Linux).
        unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
            *libc::__errno_location() = 0;
            let now = libc::getpriority(libc::PRIO_PROCESS, tid);
            if *libc::__errno_location() == 0 && now < NICE {
                libc::setpriority(libc::PRIO_PROCESS, tid, NICE);
            }
        }
    }
    #[cfg(target_os = "macos")]
    // SAFETY: sets the calling thread's own QoS class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        // SAFETY: the pseudo handle of the calling thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}

/// The calling thread's Linux nice (tests and diagnostics); `None` elsewhere.
pub fn current_nice() -> Option<i32> {
    #[cfg(target_os = "linux")]
    // SAFETY: as in `background`.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        *libc::__errno_location() = 0;
        let nice = libc::getpriority(libc::PRIO_PROCESS, tid);
        return (*libc::__errno_location() == 0).then_some(nice);
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(target_os = "linux")]
    fn background_lowers_only_the_calling_thread() {
        std::thread::spawn(|| {
            let before = super::current_nice().unwrap();
            super::background();
            assert_eq!(super::current_nice(), Some(before.max(super::NICE)));
            // A thread spawned now inherits it; a sibling made before does not.
            let child = std::thread::spawn(super::current_nice).join().unwrap();
            assert_eq!(child, Some(before.max(super::NICE)));
        })
        .join()
        .unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn never_raises_a_thread_that_already_runs_lower() {
        std::thread::spawn(|| {
            // Lower than NICE (or lower still when the test runs niced).
            let low = super::current_nice().unwrap().max(super::NICE + 5).min(19);
            // SAFETY: the calling thread's own nice.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::syscall(libc::SYS_gettid) as libc::id_t, low) };
            super::background();
            assert_eq!(super::current_nice(), Some(low));
        })
        .join()
        .unwrap();
    }
}

//! #EXP-2353: glibc's allocator, tuned for an app that runs for days.
//!
//! glibc hands every allocating thread its own arena (up to 8 per core: a
//! 32-core machine had ~230 arenas right after start) and an arena keeps
//! what its threads freed. The sync threads rebuild whole tables (a full
//! refetch holds the old and the new one at once) and the engines, steer
//! and gpui's workers each churn their own, so the app sat on every peak it
//! ever had: 9.4 GB after 19 h, 8.1 GB of it in thread arenas. Replaying a
//! real store's hydrate plus ten full refetches of its big shapes (about
//! 840 MB live) ended at 2.2 GB resident with the defaults and 1.4 GB with
//! two arenas plus a trim, 1.65 GB with four (chosen: the UI thread shares
//! its arena with fewer workers, #EXP-2441's lag allows no extra lock
//! contention). The CLI daemon does the same (#EXP-1821).
//!
//! #EXP-2441 (2026-12-06): no `malloc_trim` any more. On mint (0.14.196)
//! every one of 67 periodic trims took 24–75 ms, and a trim holds each
//! arena's lock while it walks it: a UI-thread allocation waited behind it
//! for several frames every 10 min. A churn model (24 workers rebuilding
//! tables plus 1–8 MB buffers, a "UI" thread allocating every 1 ms; 3 runs
//! each, 60 s, `~/.cache/exp-6a1224a0/malloc/churn.c`) measured: with the
//! trim, UI malloc worst case 28–78 ms (trims 148–197 ms) at 3.03–3.15 GB
//! resident; without it but with fixed mmap/trim thresholds, 6–21 ms (the
//! machine's scheduling noise, the same without any tuning) at 3.02–3.15
//! GB. The 4-arena cap holds the memory; the fixed thresholds
//! ([`MMAP_THRESHOLD`], [`TRIM_THRESHOLD`]) stop glibc's sliding mmap
//! threshold from moving big buffers into the arenas, so they go back to
//! the OS when freed, without any walk.


/// Arenas for the whole process (the main thread's plus three shared).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const ARENA_MAX: i32 = 4;

/// Allocations from this size on are their own mmap and are unmapped when
/// freed; fixed, so glibc never raises it after a big free (its dynamic
/// threshold climbs to 32 MB and then keeps such buffers in an arena).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MMAP_THRESHOLD: i32 = 256 * 1024;

/// Free memory at an arena's top beyond this goes back to the OS on free
/// (fixed for the same reason).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const TRIM_THRESHOLD: i32 = 1024 * 1024;

/// Caps the arenas and fixes the mmap/trim thresholds. Before any thread
/// starts: an arena a thread already took stays.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn tune() {
    // SAFETY: mallopt only adjusts allocator parameters.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, ARENA_MAX);
        libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD);
        libc::mallopt(libc::M_TRIM_THRESHOLD, TRIM_THRESHOLD);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn tune() {}

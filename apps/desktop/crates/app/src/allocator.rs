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
//! two arenas plus a trim. The CLI daemon does the same (#EXP-1821).

/// Arenas for the whole process (the main thread's plus one shared one).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const ARENA_MAX: i32 = 2;

/// How often the freed pages go back to the OS ([`start_trimming`]).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const TRIM_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Caps the arenas. Before any thread starts: an arena a thread already
/// took stays.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn tune() {
    // SAFETY: mallopt only adjusts allocator parameters.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, ARENA_MAX);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn tune() {}

/// Hands the pages the arenas hold free back to the OS every
/// [`TRIM_EVERY`] (glibc returns only an arena's free top on its own).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn start_trimming() {
    let spawned = std::thread::Builder::new().name("exp-malloc-trim".to_string()).spawn(|| loop {
        std::thread::sleep(TRIM_EVERY);
        // SAFETY: malloc_trim only releases free memory; any thread may call it.
        unsafe {
            libc::malloc_trim(0);
        }
    });
    if let Err(err) = spawned {
        log::warn!("[app] could not start the allocator trim: {err}");
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn start_trimming() {}

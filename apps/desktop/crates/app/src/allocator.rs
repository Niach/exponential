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

/// Arenas for the whole process (the main thread's plus three shared).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const ARENA_MAX: i32 = 4;

/// A trim longer than one frame at 60 Hz: the next ones come less often.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// The longest gap between two trims after backing off.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const TRIM_EVERY_MAX: std::time::Duration = std::time::Duration::from_secs(600);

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
/// [`TRIM_EVERY`] (glibc returns only an arena's free top on its own), on a
/// thread of its own, never the UI thread. `malloc_trim` locks one arena at
/// a time while it walks it, so a UI-thread allocation can wait for at most
/// that one arena's walk: each trim is timed, and one longer than a frame
/// ([`FRAME`]) doubles the gap (up to [`TRIM_EVERY_MAX`]) and is logged.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn start_trimming() {
    let spawned = std::thread::Builder::new().name("exp-malloc-trim".to_string()).spawn(|| {
        let mut every = TRIM_EVERY;
        loop {
            std::thread::sleep(every);
            let started = std::time::Instant::now();
            // SAFETY: malloc_trim only releases free memory; any thread may call it.
            unsafe {
                libc::malloc_trim(0);
            }
            let took = started.elapsed();
            every = next_gap(every, took);
            if took > FRAME {
                log::warn!("[app] allocator trim took {} ms: next in {} s", took.as_millis(), every.as_secs());
            }
        }
    });
    if let Err(err) = spawned {
        log::warn!("[app] could not start the allocator trim: {err}");
    }
}

/// The gap before the next trim: doubled (up to [`TRIM_EVERY_MAX`]) after
/// one longer than a frame, else back to [`TRIM_EVERY`].
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn next_gap(every: std::time::Duration, took: std::time::Duration) -> std::time::Duration {
    if took > FRAME {
        (every * 2).min(TRIM_EVERY_MAX)
    } else {
        TRIM_EVERY
    }
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_slow_trim_backs_off_and_a_fast_one_resets() {
        let slow = FRAME + Duration::from_millis(1);
        assert_eq!(next_gap(TRIM_EVERY, slow), TRIM_EVERY * 2);
        assert_eq!(next_gap(TRIM_EVERY_MAX, slow), TRIM_EVERY_MAX);
        assert_eq!(next_gap(TRIM_EVERY * 4, Duration::from_millis(2)), TRIM_EVERY);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn start_trimming() {}

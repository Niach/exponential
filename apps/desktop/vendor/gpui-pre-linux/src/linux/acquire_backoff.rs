//! Exponential patch (DESKTOP-2, #EXP-2731): a window's draw never waits on
//! the main thread for a surface image.
//!
//! Vulkan's acquire waits for the fence of the image's previous use and
//! again for the image itself, up to wgpu's timeout per wait (1 s
//! upstream). The X server hands a window on no live CRTC (the display
//! asleep, the window on no output) a fake vblank once a second, so the
//! presentation engine gives an image back once a second, and the NVIDIA
//! driver waits in a sleep loop: the IDE's main thread hung for 2.0 s at a
//! time in `hrtimer_nanosleep` under wgpu-hal's `acquire_texture`, also in
//! Mailbox (GlitchTip DESKTOP-2, Linux Mint X11 on an RTX 4090, 0.14.206).
//!
//! X11 windows now set the acquire timeout to [`ACQUIRE_TIMEOUT`]
//! (vendor/wgpu-core `set_frame_timeout`), and a frame that finds no image
//! in time is skipped and presented again on a later tick. [`AcquireBackoff`]
//! spaces those attempts out once several in a row timed out, so a window
//! the display does not take tries about once a second, never a full frame
//! per tick.

use std::time::{Duration, Instant};

/// How long one wait of an acquire may take (fence, then image): at most
/// twice this per skipped frame, about one 60 Hz frame each.
pub(crate) const ACQUIRE_TIMEOUT: Duration = Duration::from_millis(16);
/// Timed-out frames retried on the very next tick (a GPU briefly behind).
const RETRIES_AT_ONCE: u32 = 3;
/// The wait before the first spaced-out retry; it doubles per timeout.
const FIRST_BACKOFF: Duration = Duration::from_millis(100);
/// The longest wait between two attempts.
const MAX_BACKOFF: Duration = Duration::from_secs(1);

/// When a window whose last acquires timed out may try again.
#[derive(Debug, Default)]
pub(crate) struct AcquireBackoff {
    /// Consecutive timed-out acquires.
    timeouts: u32,
    retry_at: Option<Instant>,
}

impl AcquireBackoff {
    /// The frame drawn at `now` found no image in time.
    pub(crate) fn timed_out(&mut self, now: Instant) {
        self.timeouts = self.timeouts.saturating_add(1);
        if self.timeouts > RETRIES_AT_ONCE {
            let doublings = (self.timeouts - RETRIES_AT_ONCE - 1).min(16);
            let wait = FIRST_BACKOFF.saturating_mul(1 << doublings).min(MAX_BACKOFF);
            self.retry_at = Some(now + wait);
        }
    }

    /// A frame got its image (or failed some other way): back to normal.
    pub(crate) fn acquired(&mut self) {
        *self = Self::default();
    }

    /// Whether a frame may be drawn at `now`.
    pub(crate) fn may_draw(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|at| now >= at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquire_backoff_retries_at_once_then_spaces_out_to_a_second() {
        let start = Instant::now();
        let mut backoff = AcquireBackoff::default();
        assert!(backoff.may_draw(start));
        for _ in 0..RETRIES_AT_ONCE {
            backoff.timed_out(start);
            assert!(backoff.may_draw(start), "a GPU briefly behind retries on the next tick");
        }
        let mut waits = Vec::new();
        let mut now = start;
        for _ in 0..8 {
            backoff.timed_out(now);
            assert!(!backoff.may_draw(now));
            let at = backoff.retry_at.expect("spaced out");
            waits.push((at - now).as_millis());
            assert!(!backoff.may_draw(at - Duration::from_millis(1)));
            assert!(backoff.may_draw(at));
            now = at;
        }
        assert_eq!(waits, [100, 200, 400, 800, 1000, 1000, 1000, 1000]);
    }

    #[test]
    fn acquire_backoff_an_acquired_image_resets_it() {
        let now = Instant::now();
        let mut backoff = AcquireBackoff::default();
        for _ in 0..10 {
            backoff.timed_out(now);
        }
        assert!(!backoff.may_draw(now));
        backoff.acquired();
        assert!(backoff.may_draw(now));
        backoff.timed_out(now);
        assert!(backoff.may_draw(now), "the count starts over");
    }

    /// The worst main-thread block of one attempt stays within two 60 Hz
    /// frames (upstream: 2 s), and a stalled window spends at most that
    /// once a second.
    #[test]
    fn acquire_backoff_bounds_the_main_thread_wait() {
        assert!(ACQUIRE_TIMEOUT * 2 <= Duration::from_millis(33));
        assert_eq!(MAX_BACKOFF, Duration::from_secs(1));
    }
}

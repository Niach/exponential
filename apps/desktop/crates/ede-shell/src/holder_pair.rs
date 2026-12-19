//! #EDE-375 (i): the shell's end of the pair the compositor brokers between
//! it and the Exponential app (the login's holder). A shell the compositor
//! started asks the holder only over it (`api::bus::pair_only`): every bus
//! connection is dialed over the pair, never the socket file any process of
//! the person's uid could take, and the app answers the shell only there.
//!
//! The pair is asked on the inherited channel (the one the shell's
//! supervisor opened for this start, which the compositor marked): no app
//! yet = wait for `holder.ready`; the pair ended (the app went or restarted)
//! = wait for the next `holder.ready`, then pair again; a dial that failed
//! on a live pair (a slow answer) = pair again at once. The pair's own
//! credentials are never asked: the compositor made both ends.
//!
//! A shell its unit started (units mode, no channel) keeps the bus by uid:
//! the named residual.

use std::{
    os::unix::net::UnixStream,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use ede_protocol::{events, Error, ErrorCode};

/// `kernel.yama.ptrace_scope` is 0: the compositor pairs no app
/// (`holderUnreachable`'s Yama line says so).
static YAMA_REFUSED: AtomicBool = AtomicBool::new(false);

/// How long one wait for `holder.ready` holds the inherited channel (other
/// threads open their connections on it in between).
const READY_SLICE: Duration = Duration::from_millis(200);
/// A `holder.ready` lost (the shell restarted after the app registered):
/// ask again at this pace anyway.
const READY_AT_MOST: Duration = Duration::from_secs(15);
/// Asked again too soon (the compositor's rate limit) or a failure.
const AGAIN: Duration = Duration::from_millis(600);

/// The compositor refused the pair because of Yama.
pub fn yama_refused() -> bool {
    YAMA_REFUSED.load(Ordering::SeqCst)
}

/// Pairs with the holder for the life of the shell (a shell the compositor
/// started; else nothing).
pub fn start() {
    if !crate::control::held() {
        return;
    }
    api::bus::pair_only();
    let spawned = std::thread::Builder::new().name("ede-shell-holder-pair".into()).spawn(|| {
        let mut back_off = LetGo::default();
        loop {
        match crate::control::with_base(|base| base.holder_pair()) {
            None => return,
            Some(Ok((fd, generation))) => {
                YAMA_REFUSED.store(false, Ordering::SeqCst);
                tracing::info!(generation, "paired with the Exponential app");
                api::bus::set_pair(generation, UnixStream::from(fd));
                let paired_at = Instant::now();
                if api::bus::wait_pair_end(generation) {
                    // The app closed it (it went): pair again once one registers.
                    tracing::info!(generation, "the pair with the Exponential app ended");
                    wait_ready();
                } else {
                    // A dial failed on it (a slow answer): a new pair at once,
                    // backing off while the app stays stuck.
                    let wait = back_off.next(paired_at.elapsed());
                    tracing::info!(generation, ?wait, "the pair with the Exponential app was let go; pairing again");
                    std::thread::sleep(wait);
                }
            }
            Some(Err(Error::Failed(f))) if f.code == ErrorCode::NotFound => wait_ready(),
            Some(Err(Error::Failed(f))) if f.code == ErrorCode::Unavailable => {
                if !YAMA_REFUSED.swap(true, Ordering::SeqCst) {
                    tracing::warn!("no pair with the Exponential app: {}", f.message);
                }
                wait_ready();
            }
            Some(Err(Error::Failed(f))) if f.code == ErrorCode::Conflict => std::thread::sleep(AGAIN),
            Some(Err(e)) => {
                tracing::warn!("pairing with the Exponential app: {e}");
                std::thread::sleep(READY_AT_MOST);
            }
        }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("the holder pair thread: {e}");
    }
}

/// The pause before pairing again after this end let a pair go: none the
/// first time (or after a pair that served a while), then doubling from
/// half a second up to [`READY_AT_MOST`] while the app stays stuck.
#[derive(Default)]
struct LetGo {
    wait: Duration,
}

/// A pair that lasted this long served: the next let-go pairs at once.
const SERVED_A_WHILE: Duration = Duration::from_secs(30);

impl LetGo {
    fn next(&mut self, lasted: Duration) -> Duration {
        let now = self.wait;
        self.wait = if lasted >= SERVED_A_WHILE { Duration::ZERO } else { (self.wait * 2).max(Duration::from_millis(500)).min(READY_AT_MOST) };
        if lasted >= SERVED_A_WHILE { Duration::ZERO } else { now }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-375 (i): a stuck app is paired again at once, then ever more
    /// slowly; a pair that served a while resets it.
    #[test]
    fn a_stuck_app_is_paired_again_more_slowly() {
        let mut back_off = LetGo::default();
        let quick = Duration::from_secs(2);
        let waits: Vec<u64> = (0..7).map(|_| back_off.next(quick).as_millis() as u64).collect();
        assert_eq!(waits, [0, 500, 1000, 2000, 4000, 8000, 15000]);
        assert_eq!(back_off.next(SERVED_A_WHILE), Duration::ZERO, "a pair that served a while");
        assert_eq!(back_off.next(quick), Duration::ZERO, "starts over");
        assert_eq!(back_off.next(quick), Duration::from_millis(500));
    }
}

/// Until `holder.ready` comes on the inherited channel (or a while passed).
fn wait_ready() {
    let until = Instant::now() + READY_AT_MOST;
    while Instant::now() < until {
        let got = crate::control::with_base(|base| base.event_within(READY_SLICE));
        match got {
            None => return,
            Some(Ok(Some(event))) if event.kind == events::HOLDER_READY => return,
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                tracing::warn!("the inherited channel: {e}");
                std::thread::sleep(READY_AT_MOST);
                return;
            }
        }
        // Let the others open their connections.
        std::thread::sleep(Duration::from_millis(20));
    }
}

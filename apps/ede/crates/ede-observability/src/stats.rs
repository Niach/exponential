//! Where the lag comes from (#LOGS-2): the compositor's frame times and
//! main-loop hangs.
//!
//! - Every drawn frame goes through [`record_frame`]. One at or over
//!   [`LONG_FRAME`] is a `ui.frame.long` transaction; once a minute a
//!   `ui.frames` transaction carries the minute's p50/p95/p99/max.
//! - [`LoopWatch`]'s thread reads the main loop's thread from `/proc`
//!   (#EXP-2555: no timer on the loop); out of its `epoll_wait` for [`HANG`]
//!   or more is a `ui.hang` transaction for the time the loop was blocked,
//!   and a loop stuck for [`STUCK`] (a deadlock) is a warning event.
//! - `EXP_FRAME_STATS=1` prints a summary to stderr every 5 s, Sentry or not,
//!   through the log's thread (#EDE-185: a frame never waits on stderr).
//!
//! The transactions are sampled like every other (`tracesSampleRate`), and
//! at most one long-frame or hang span goes out a second.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use sentry::protocol::Value;

use crate::blocked::Blocked;

/// A frame this long is a long frame (two refreshes at 60 Hz).
pub const LONG_FRAME: Duration = Duration::from_millis(33);
/// A main loop blocked this long is a hang.
pub const HANG: Duration = Duration::from_millis(100);
/// No heartbeat for this long: the watchdog reports the loop stuck.
pub const STUCK: Duration = Duration::from_secs(2);

const PRINT_EVERY: Duration = Duration::from_secs(5);
const SUMMARY_EVERY: Duration = Duration::from_secs(60);
const SPAN_GAP: Duration = Duration::from_secs(1);

static STATS: AtomicBool = AtomicBool::new(false);
static SENTRY: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<State>> = Mutex::new(None);

pub(crate) fn init(sentry_on: bool) {
    STATS.store(std::env::var("EXP_FRAME_STATS").is_ok_and(|v| v.trim() == "1"), Ordering::Relaxed);
    SENTRY.store(sentry_on, Ordering::Relaxed);
}

/// Whether anyone listens (stderr summary or Sentry).
pub fn active() -> bool {
    STATS.load(Ordering::Relaxed) || SENTRY.load(Ordering::Relaxed)
}

/// Frame times in 0.5 ms buckets up to 100 ms (the last bucket holds
/// everything longer).
#[derive(Clone)]
pub struct Histogram {
    buckets: [u32; Self::BUCKETS],
    pub count: u32,
    pub sum_ms: f64,
    pub max_ms: f32,
    pub long: u32,
    pub hangs: u32,
    pub max_hang_ms: f32,
}

impl Default for Histogram {
    fn default() -> Self {
        Self { buckets: [0; Self::BUCKETS], count: 0, sum_ms: 0.0, max_ms: 0.0, long: 0, hangs: 0, max_hang_ms: 0.0 }
    }
}

impl Histogram {
    const BUCKETS: usize = 201;
    const BUCKET_MS: f32 = 0.5;

    pub fn frame(&mut self, ms: f32) {
        let i = ((ms / Self::BUCKET_MS) as usize).min(Self::BUCKETS - 1);
        self.buckets[i] += 1;
        self.count += 1;
        self.sum_ms += ms as f64;
        self.max_ms = self.max_ms.max(ms);
        if ms >= LONG_FRAME.as_secs_f32() * 1000.0 {
            self.long += 1;
        }
    }

    pub fn hang(&mut self, ms: f32) {
        self.hangs += 1;
        self.max_hang_ms = self.max_hang_ms.max(ms);
    }

    /// The upper edge of the bucket holding the `p`-th percentile (the
    /// maximum for the last bucket); 0 with no frames.
    pub fn percentile(&self, p: f32) -> f32 {
        if self.count == 0 {
            return 0.0;
        }
        let rank = ((p as f64 * self.count as f64) / 100.0).ceil().max(1.0) as u32;
        let mut seen = 0;
        for (i, n) in self.buckets.iter().enumerate() {
            seen += n;
            if seen >= rank {
                return if i == Self::BUCKETS - 1 { self.max_ms } else { ((i + 1) as f32 * Self::BUCKET_MS).min(self.max_ms) };
            }
        }
        self.max_ms
    }

    pub fn avg_ms(&self) -> f32 {
        if self.count == 0 {
            0.0
        } else {
            (self.sum_ms / self.count as f64) as f32
        }
    }

    /// `EXP_FRAME_STATS`'s line.
    pub fn summary(&self, over: Duration) -> String {
        let secs = over.as_secs_f32().max(0.001);
        format!(
            "frame stats {secs:.1}s: {} frames ({:.1}/s) avg {:.2} ms, p50 {:.1}, p95 {:.1}, p99 {:.1}, max {:.1} ms; {} long (>= {} ms); {} hangs (max {:.0} ms)",
            self.count,
            self.count as f32 / secs,
            self.avg_ms(),
            self.percentile(50.0),
            self.percentile(95.0),
            self.percentile(99.0),
            self.max_ms,
            self.long,
            LONG_FRAME.as_millis(),
            self.hangs,
            self.max_hang_ms,
        )
    }
}

struct State {
    printed: Instant,
    print: Histogram,
    summarised: Instant,
    summary: Histogram,
    last_span: Option<Instant>,
}

impl State {
    fn new(now: Instant) -> Self {
        Self { printed: now, print: Histogram::default(), summarised: now, summary: Histogram::default(), last_span: None }
    }

    /// One span a second at most.
    fn span_allowed(&mut self, now: Instant) -> bool {
        if self.last_span.is_some_and(|t| now.duration_since(t) < SPAN_GAP) {
            return false;
        }
        self.last_span = Some(now);
        true
    }
}

fn with_state<R>(f: impl FnOnce(&mut State, Instant) -> R) -> R {
    let now = Instant::now();
    let mut guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
    f(guard.get_or_insert_with(|| State::new(now)), now)
}

/// A drawn frame on `output` that took `took` (render through submit).
pub fn record_frame(output: &str, took: Duration) {
    let stats = STATS.load(Ordering::Relaxed);
    let sentry = SENTRY.load(Ordering::Relaxed);
    if !stats && !sentry {
        return;
    }
    let ms = took.as_secs_f32() * 1000.0;
    let long = took >= LONG_FRAME;
    let (span, summary) = with_state(|s, now| {
        if stats {
            s.print.frame(ms);
        }
        if sentry {
            s.summary.frame(ms);
        }
        let span = sentry && long && s.span_allowed(now);
        (span, flush_windows(s, now, stats, sentry))
    });
    if span {
        transaction("long frame", "ui.frame.long", took, &[("output", Value::from(output)), ("frame_ms", Value::from(ms as f64))]);
    }
    if let Some((over, h)) = summary {
        send_summary(over, &h);
    }
}

/// Prints the stderr window when due; hands back the Sentry minute when due.
fn flush_windows(s: &mut State, now: Instant, stats: bool, sentry: bool) -> Option<(Duration, Histogram)> {
    if stats && now.duration_since(s.printed) >= PRINT_EVERY {
        crate::log_thread::line(format_args!("exponential-desktop: {}", s.print.summary(now.duration_since(s.printed))));
        s.print = Histogram::default();
        s.printed = now;
    }
    if sentry && now.duration_since(s.summarised) >= SUMMARY_EVERY {
        let over = now.duration_since(s.summarised);
        let h = std::mem::take(&mut s.summary);
        s.summarised = now;
        if h.count > 0 || h.hangs > 0 {
            return Some((over, h));
        }
    }
    None
}

fn send_summary(over: Duration, h: &Histogram) {
    transaction(
        "frame time",
        "ui.frames",
        over,
        &[
            ("frames", Value::from(h.count)),
            ("fps", Value::from((h.count as f64) / over.as_secs_f64().max(0.001))),
            ("avg_ms", Value::from(h.avg_ms() as f64)),
            ("p50_ms", Value::from(h.percentile(50.0) as f64)),
            ("p95_ms", Value::from(h.percentile(95.0) as f64)),
            ("p99_ms", Value::from(h.percentile(99.0) as f64)),
            ("max_ms", Value::from(h.max_ms as f64)),
            ("long_frames", Value::from(h.long)),
            ("hangs", Value::from(h.hangs)),
            ("max_hang_ms", Value::from(h.max_hang_ms as f64)),
        ],
    );
}

/// A finished transaction that ran for `took` up to now.
fn transaction(name: &str, op: &str, took: Duration, data: &[(&str, Value)]) {
    let end = SystemTime::now();
    let start = end.checked_sub(took).unwrap_or(end);
    let tx = sentry::start_transaction_with_timestamp(sentry::TransactionContext::new(name, op), start);
    for (k, v) in data {
        tx.set_data(k, v.clone());
    }
    tx.finish_with_timestamp(end);
}

/// #EXP-2555: the main loop's watchdog, a thread of its own that reads
/// the loop's thread from `/proc` every [`WATCH_EVERY`] (no timer on the
/// loop: it woke the compositor 20 times a second, and with idle outputs
/// parked each of those turns was a render attempt). A loop sitting in
/// `epoll_wait` is idle however long; out of it for [`HANG`] or more is a
/// hang, for [`STUCK`] or more stuck. Events, spans and the stuck message
/// are the #LOGS-2 / #PERF-24 ones.
pub struct LoopWatch;

/// #PERF-24: a loop out of `epoll_wait` this long has the watchdog keep
/// what it waits in (a hang's span then says it).
pub const SAMPLE_AFTER: Duration = Duration::from_millis(150);
/// How often the watchdog reads the loop's thread.
const WATCH_EVERY: Duration = Duration::from_millis(50);

/// What the watchdog saw the loop's thread doing, one read.
#[derive(Debug, Clone, PartialEq)]
enum Seen {
    /// In `epoll_wait` (the loop waits for its next event).
    Idle,
    /// Anything else: running, or waiting outside the loop's poll.
    Busy(Blocked),
    /// The thread is gone.
    Gone,
}

fn seen(blocked: Option<Blocked>) -> Seen {
    match blocked {
        None => Seen::Gone,
        Some(b) if b.in_poll() => Seen::Idle,
        Some(b) => Seen::Busy(b),
    }
}

/// What a read makes the watchdog report.
#[derive(Debug, Clone, PartialEq)]
enum Report {
    /// The loop came back after `took` out of its poll ([`HANG`] or more),
    /// with what it waited in once it was [`SAMPLE_AFTER`] late.
    Hang { took: Duration, blocked: Option<Blocked> },
    /// Out of its poll for [`STUCK`]: what it waits in now.
    Stuck(Blocked),
}

/// The watchdog's state between reads (a pure step, so the reports are
/// testable without a thread or a clock).
#[derive(Default)]
struct Watchdog {
    /// The first and the last read that found the loop out of its poll.
    busy: Option<(Instant, Instant)>,
    sample: Option<Blocked>,
    stuck_reported: bool,
}

impl Watchdog {
    fn step(&mut self, now: Instant, seen: Seen) -> Option<Report> {
        match seen {
            Seen::Idle | Seen::Gone => {
                self.stuck_reported = false;
                let sample = self.sample.take();
                let (first, last) = self.busy.take()?;
                // It left its poll between the read before `first` and
                // `first`, and came back between `last` and now: one
                // period over the reads that saw it out.
                let took = last.duration_since(first) + WATCH_EVERY;
                (took >= HANG).then_some(Report::Hang { took, blocked: sample })
            }
            Seen::Busy(b) => {
                let (first, _) = *self.busy.get_or_insert((now, now));
                self.busy = Some((first, now));
                let age = now.duration_since(first) + WATCH_EVERY;
                if age >= SAMPLE_AFTER && self.sample.is_none() {
                    self.sample = Some(b.clone());
                }
                if age >= STUCK && !self.stuck_reported {
                    self.stuck_reported = true;
                    return Some(Report::Stuck(b));
                }
                None
            }
        }
    }
}

/// A hang, as the loop's own tick reported it before (#LOGS-2 + #PERF-24):
/// the stats line, the minute's summary, a log line at a second or more,
/// a `ui.hang` transaction (at most one a second).
fn record_hang(took: Duration, blocked: Option<Blocked>) {
    let stats = STATS.load(Ordering::Relaxed);
    let sentry = SENTRY.load(Ordering::Relaxed);
    let ms = took.as_secs_f32() * 1000.0;
    let span = with_state(|s, now| {
        if stats {
            s.print.hang(ms);
        }
        if sentry {
            s.summary.hang(ms);
        }
        sentry && s.span_allowed(now)
    });
    if took >= Duration::from_secs(1) {
        match &blocked {
            Some(b) => tracing::warn!(target: "ede_hang", blocked_ms = ms as u64, blocked_in = %b.describe(), "main loop blocked"),
            None => tracing::warn!(target: "ede_hang", blocked_ms = ms as u64, "main loop blocked"),
        }
    }
    if span {
        let mut data = vec![("blocked_ms", Value::from(ms as f64))];
        if let Some(b) = &blocked {
            data.push(("blocked_call", Value::from(b.call.clone())));
            data.push(("blocked_in", Value::from(b.describe())));
        }
        transaction("main loop hang", "ui.hang", took, &data);
    }
}

impl LoopWatch {
    /// Watches the calling thread (the loop's: call it where the loop
    /// runs); `None` when nobody listens (no thread at all).
    pub fn start() -> Option<Self> {
        if !active() {
            return None;
        }
        let tid = crate::blocked::current_tid()?;
        Self::watch(tid, |report| match report {
            Report::Hang { took, blocked } => record_hang(took, blocked),
            Report::Stuck(b) => {
                if SENTRY.load(Ordering::Relaxed) {
                    report_stuck(Some(b));
                }
            }
        })
        .then_some(Self)
    }

    /// The watchdog thread over thread `tid`, `on` each report; it ends
    /// with the thread. Also flushes the stats windows (the loop's tick did).
    fn watch(tid: u32, on: impl Fn(Report) + Send + 'static) -> bool {
        std::thread::Builder::new()
            .name("ede-loop-watchdog".into())
            .spawn(move || {
                let mut dog = Watchdog::default();
                let syscall = Blocked::syscall_file(tid);
                loop {
                    std::thread::sleep(WATCH_EVERY);
                    // One file while idle; the whole read when it is not.
                    let seen = match syscall.as_ref().map(Blocked::polling) {
                        Some(Some(true)) => Seen::Idle,
                        Some(None) => Seen::Gone,
                        Some(Some(false)) | None => seen(Blocked::read(tid, syscall.as_ref())),
                    };
                    let gone = seen == Seen::Gone;
                    if let Some(report) = dog.step(Instant::now(), seen) {
                        on(report);
                    }
                    let stats = STATS.load(Ordering::Relaxed);
                    let sentry = SENTRY.load(Ordering::Relaxed);
                    if let Some((over, h)) = with_state(|s, now| flush_windows(s, now, stats, sentry)) {
                        send_summary(over, &h);
                    }
                    if gone {
                        return;
                    }
                }
            })
            .is_ok()
    }
}

/// The stuck report: one message (one issue in GlitchTip), what the loop
/// waits in as its tags and context.
fn report_stuck(blocked: Option<Blocked>) {
    let message = format!("main loop stuck for over {} s", STUCK.as_secs());
    match blocked {
        Some(b) => {
            tracing::warn!(target: "ede_hang", blocked_in = %b.describe(), "main loop stuck");
            sentry::with_scope(
                |scope| {
                    scope.set_tag("blocked_call", &b.call);
                    scope.set_tag("blocked_state", b.state);
                    let mut context = std::collections::BTreeMap::new();
                    context.insert("call".to_string(), Value::from(b.call.clone()));
                    context.insert("on".to_string(), Value::from(b.on.clone()));
                    context.insert("state".to_string(), Value::from(b.state.to_string()));
                    context.insert("wchan".to_string(), Value::from(b.wchan.clone()));
                    scope.set_context("blocked", sentry::protocol::Context::Other(context));
                },
                || sentry::capture_message(&message, sentry::Level::Warning),
            );
        }
        None => {
            sentry::capture_message(&message, sentry::Level::Warning);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_from_the_buckets() {
        let mut h = Histogram::default();
        assert_eq!(h.percentile(50.0), 0.0);
        for _ in 0..98 {
            h.frame(2.2);
        }
        h.frame(40.0);
        h.frame(250.0);
        assert_eq!(h.count, 100);
        assert_eq!(h.percentile(50.0), 2.5);
        assert_eq!(h.percentile(99.0), 40.5);
        assert_eq!(h.percentile(100.0), 250.0);
        assert_eq!(h.max_ms, 250.0);
        assert_eq!(h.long, 2);
        assert!((h.avg_ms() - (98.0 * 2.2 + 290.0) / 100.0).abs() < 0.01);
    }

    #[test]
    fn the_summary_line() {
        let mut h = Histogram::default();
        h.frame(1.0);
        h.hang(150.0);
        let line = h.summary(Duration::from_secs(5));
        assert!(line.starts_with("frame stats 5.0s: 1 frames (0.2/s) avg 1.00 ms"), "{line}");
        assert!(line.ends_with("1 hangs (max 150 ms)"), "{line}");
    }

    /// #EDE-185: with the log's output a pipe nobody reads, a frame and the
    /// loop's tick return at once although each prints its summary: the
    /// lines queue, or drop and are counted.
    #[test]
    fn a_frame_never_waits_for_the_log() {
        use crate::log_thread::{self, tests::{assert_never_waited, timed}};
        let (mut reader, pipe) = std::io::pipe().unwrap();
        let log = log_thread::install_with(|| log_thread::Log::start(pipe, 16)).expect("the test's log thread");
        STATS.store(true, Ordering::Relaxed);
        let took = timed(5000, |n| {
            // Due at every call: each one prints.
            with_state(|s, now| s.printed = now.checked_sub(PRINT_EVERY).unwrap_or(now));
            if n % 2 == 0 {
                record_frame("test", Duration::from_millis(2));
            } else {
                record_hang(Duration::from_millis(120), None);
            }
        });
        STATS.store(false, Ordering::Relaxed);
        eprintln!("5000 frames and hangs printing into a pipe nobody reads: median {:?}, worst {:?}", took.0, took.1);
        assert_never_waited(took);
        assert!(log.dropped() > 0, "the pipe was full");
        // Read at last: the lines get out (and the exit has none to wait for).
        std::thread::spawn(move || std::io::copy(&mut reader, &mut std::io::sink()));
        assert!(log.flush(Duration::from_secs(10)));
    }

    fn busy(call: &str) -> Seen {
        Seen::Busy(Blocked { state: 'S', call: call.into(), on: None, wchan: None })
    }

    /// #EXP-2555 (3): a loop in its poll for minutes is idle, never a hang.
    #[test]
    fn a_loop_in_its_poll_for_minutes_is_no_hang() {
        let mut dog = Watchdog::default();
        let t0 = Instant::now();
        for k in 0..(10 * 60 * 20) {
            assert_eq!(dog.step(t0 + WATCH_EVERY * k, Seen::Idle), None, "read {k}");
        }
        assert_eq!(seen(Some(Blocked { state: 'S', call: "epoll_wait".into(), on: None, wchan: Some("ep_poll".into()) })), Seen::Idle);
        assert_eq!(seen(Some(Blocked { state: 'S', call: "epoll_pwait".into(), on: None, wchan: None })), Seen::Idle);
    }

    /// #EXP-2555 (1, 2): out of its poll for a hang's time is one hang, with
    /// what it waited in once it was late; a short frame is none; a loop
    /// out for STUCK is reported stuck once, then its hang when it returns.
    #[test]
    fn the_watchdog_reports_hangs_and_a_stuck_loop_from_its_reads() {
        let t0 = Instant::now();
        let at = |k: u32| t0 + WATCH_EVERY * k;
        let mut dog = Watchdog::default();
        // A 10 ms frame caught by one read: no hang.
        assert_eq!(dog.step(at(1), busy("user code")), None);
        assert_eq!(dog.step(at(2), Seen::Idle), None);
        // A long render: out of its poll over 4 reads.
        for k in 3..7 {
            assert_eq!(dog.step(at(k), busy(&format!("ioctl {k}"))), None);
        }
        let Some(Report::Hang { took, blocked }) = dog.step(at(7), Seen::Idle) else { panic!("a hang") };
        assert_eq!(took, WATCH_EVERY * 4);
        assert_eq!(blocked.map(|b| b.call), Some("ioctl 5".into()), "what it waited in once SAMPLE_AFTER late");
        // A deadlock: stuck once at STUCK, then the hang when it returns.
        let mut stuck = 0;
        for k in 10..(10 + 60) {
            match dog.step(at(k), busy("futex")) {
                Some(Report::Stuck(b)) => {
                    stuck += 1;
                    assert_eq!(b.call, "futex");
                    assert!(WATCH_EVERY * (k - 10 + 1) >= STUCK, "stuck at {:?}", WATCH_EVERY * (k - 10 + 1));
                    assert!(WATCH_EVERY * (k - 10) < STUCK, "reported as soon as STUCK passed");
                }
                None => {}
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(stuck, 1, "stuck once");
        assert!(matches!(dog.step(at(70), Seen::Idle), Some(Report::Hang { took, .. }) if took == WATCH_EVERY * 60));
        // The thread gone: no report for an idle loop.
        assert_eq!(dog.step(at(71), Seen::Gone), None);
    }

    /// #EXP-2555 (1, 2), on a real thread: the watchdog reading it from
    /// `/proc` sees a busy loop of 300 ms as a hang of about that, and a
    /// thread blocked on a lock for over 2 s as stuck.
    #[test]
    fn the_watchdog_reads_a_real_thread() {
        let (tx, rx) = std::sync::mpsc::channel::<Report>();
        let lock = std::sync::Arc::new(Mutex::new(()));
        let held = lock.lock().unwrap();
        let (tid_tx, tid_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let thread_lock = lock.clone();
        let loop_thread = std::thread::spawn(move || {
            tid_tx.send(crate::blocked::current_tid().unwrap()).unwrap();
            // Idle in a poll, as the loop is between events (epoll_wait).
            let ep = unsafe { libc::epoll_create1(0) };
            let mut ev = libc::epoll_event { events: 0, u64: 0 };
            unsafe { libc::epoll_wait(ep, &mut ev, 1, 600) };
            // A long render: 300 ms of work.
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(300) {
                std::hint::black_box(0u64.wrapping_add(1));
            }
            unsafe { libc::epoll_wait(ep, &mut ev, 1, 400) };
            go_rx.recv().unwrap();
            // A deadlock until the test lets go.
            drop(thread_lock.lock().unwrap());
            unsafe { libc::epoll_wait(ep, &mut ev, 1, 400) };
            unsafe { libc::close(ep) };
        });
        let tid = tid_rx.recv().unwrap();
        assert!(LoopWatch::watch(tid, move |r| {
            let _ = tx.send(r);
        }));
        let Report::Hang { took, .. } = rx.recv_timeout(Duration::from_secs(5)).expect("the render's hang") else { panic!("not a hang") };
        assert!(took >= Duration::from_millis(250) && took <= Duration::from_millis(450), "a 300 ms render read as {took:?}");
        go_tx.send(()).unwrap();
        let started = Instant::now();
        let Report::Stuck(b) = rx.recv_timeout(Duration::from_secs(5)).expect("stuck") else { panic!("not stuck") };
        assert!(started.elapsed() >= Duration::from_millis(1800), "stuck after {:?}", started.elapsed());
        assert_eq!(b.call, "futex", "what it waits in: {b:?}");
        drop(held);
        let Report::Hang { took, .. } = rx.recv_timeout(Duration::from_secs(5)).expect("the deadlock's hang") else { panic!("not a hang") };
        assert!(took >= STUCK, "{took:?}");
        loop_thread.join().unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "no hang while it sits in its poll");
    }

    /// #PERF-24 (EDE-3 on 0.2.50–0.2.54, `blocked_call=unknown`, state S):
    /// a real session's compositor is non-dumpable, its `/proc` files are
    /// root's and a fresh open of a thread's `syscall` is refused. A loop
    /// idle in its poll for longer than STUCK must still read as idle (the
    /// file kept from before, or the kernel's wchan), and a busy one as a
    /// hang. In a child process of its own: non-dumpable is process-wide.
    #[test]
    fn a_non_dumpable_loop_in_its_poll_is_no_hang() {
        const CHILD: &str = "EDE_OBS_TEST_NON_DUMPABLE";
        if std::env::var_os(CHILD).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["stats::tests::a_non_dumpable_loop_in_its_poll_is_no_hang", "--exact", "--nocapture", "--test-threads=1"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        // One loop thread whose file was kept, one whose was not.
        let spawn = |keep: bool| {
            let (tid_tx, tid_rx) = std::sync::mpsc::channel();
            let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                if keep {
                    crate::blocked::keep_syscall_file();
                }
                tid_tx.send(crate::blocked::current_tid().unwrap()).unwrap();
                go_rx.recv().unwrap();
                let ep = unsafe { libc::epoll_create1(0) };
                let mut ev = libc::epoll_event { events: 0, u64: 0 };
                // Idle past STUCK.
                unsafe { libc::epoll_wait(ep, &mut ev, 1, 2600) };
                // A 300 ms render.
                let t = Instant::now();
                while t.elapsed() < Duration::from_millis(300) {
                    std::hint::black_box(0u64.wrapping_add(1));
                }
                unsafe { libc::epoll_wait(ep, &mut ev, 1, 400) };
                unsafe { libc::close(ep) };
            });
            (tid_rx.recv().unwrap(), go_tx, thread)
        };
        let (kept_tid, kept_go, kept) = spawn(true);
        let (bare_tid, bare_go, bare) = spawn(false);
        assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) }, 0);
        assert!(std::fs::File::open(format!("/proc/self/task/{bare_tid}/syscall")).is_err(), "non-dumpable: a fresh open is refused");
        let watch = |tid: u32| {
            let (tx, rx) = std::sync::mpsc::channel::<Report>();
            assert!(LoopWatch::watch(tid, move |r| {
                let _ = tx.send(r);
            }));
            rx
        };
        let kept_rx = watch(kept_tid);
        let bare_rx = watch(bare_tid);
        kept_go.send(()).unwrap();
        bare_go.send(()).unwrap();
        for (name, rx) in [("kept", &kept_rx), ("bare", &bare_rx)] {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Report::Hang { took, blocked }) => {
                    assert!(took >= Duration::from_millis(250) && took <= Duration::from_millis(450), "{name}: a 300 ms render read as {took:?}");
                    if name == "kept" {
                        assert_eq!(blocked.map(|b| b.call), Some("user code".into()), "{name}: the call is read");
                    }
                }
                other => panic!("{name}: an idle loop then a 300 ms render read as {other:?}"),
            }
        }
        kept.join().unwrap();
        bare.join().unwrap();
    }

    #[test]
    fn one_span_a_second() {
        let t = Instant::now();
        let mut s = State::new(t);
        assert!(s.span_allowed(t));
        assert!(!s.span_allowed(t + Duration::from_millis(500)));
        assert!(s.span_allowed(t + Duration::from_millis(1500)));
    }
}

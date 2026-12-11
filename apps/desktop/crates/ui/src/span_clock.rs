//! #PERF-2/3/4 (benches and guards): a `tracing` subscriber that adds up
//! each span's SELF time on the thread it is installed on, the way the
//! hang watchdog attributes a hang (`observability::lag`). A bench names
//! the stage a frame spent its time in; a guard asserts a stage stayed
//! quiet (ran zero times) across a change that must not reach it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// A span's name plus its first string field (`render(RailView)`).
fn label(attrs: &Attributes<'_>) -> String {
    struct First(Option<String>);
    impl tracing::field::Visit for First {
        fn record_str(&mut self, _: &tracing::field::Field, value: &str) {
            if self.0.is_none() {
                self.0 = Some(value.to_string());
            }
        }
        fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
    }
    let mut first = First(None);
    attrs.record(&mut first);
    match first.0 {
        Some(field) => format!("{}({field})", attrs.metadata().name()),
        None => attrs.metadata().name().to_string(),
    }
}

#[derive(Default)]
struct State {
    names: HashMap<u64, String>,
    stack: Vec<(u64, Instant, Duration)>,
    totals: HashMap<String, (Duration, u64)>,
    /// #PERF-19..22: inclusive time and the longest single entry per label
    /// (what a hang's stack names: a span and everything under it).
    inclusive: HashMap<String, (Duration, Duration)>,
    /// Each label's inclusive time directly under a `sync.apply(..)` span.
    under_apply: HashMap<String, Duration>,
    /// #PERF-31: spans closing meanwhile count nowhere (a bench's untimed
    /// stretch between two samples).
    paused: bool,
}

/// Self time and entries per span label.
#[derive(Clone, Default)]
pub(crate) struct SpanClock {
    state: Rc<RefCell<State>>,
}

struct Sub {
    state: Rc<RefCell<State>>,
    next: AtomicU64,
}

// The bench installs it with `set_default` on ONE thread and only that
// thread ever reaches it.
unsafe impl Send for Sub {}
unsafe impl Sync for Sub {}

impl Subscriber for Sub {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.state.borrow_mut().names.insert(id, label(attrs));
        Id::from_u64(id)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, _: &Event<'_>) {}
    fn enter(&self, id: &Id) {
        self.state.borrow_mut().stack.push((id.into_u64(), Instant::now(), Duration::ZERO));
    }
    fn exit(&self, id: &Id) {
        let mut state = self.state.borrow_mut();
        let Some(at) = state.stack.iter().rposition(|(live, ..)| *live == id.into_u64()) else { return };
        let (_, start, children) = state.stack.remove(at);
        let total = start.elapsed();
        if state.paused {
            return;
        }
        if let Some(parent) = at.checked_sub(1).and_then(|ix| state.stack.get_mut(ix)) {
            parent.2 += total;
        }
        let name = state.names.get(&id.into_u64()).cloned().unwrap_or_default();
        let parent = at.checked_sub(1).and_then(|ix| state.stack.get(ix)).and_then(|(parent, ..)| state.names.get(parent)).cloned();
        if parent.is_some_and(|parent| parent.starts_with("sync.apply")) {
            *state.under_apply.entry(name.clone()).or_default() += total;
        }
        let whole = state.inclusive.entry(name.clone()).or_default();
        whole.0 += total;
        whole.1 = whole.1.max(total);
        let entry = state.totals.entry(name).or_default();
        entry.0 += total.saturating_sub(children);
        entry.1 += 1;
    }
    fn try_close(&self, id: Id) -> bool {
        self.state.borrow_mut().names.remove(&id.into_u64());
        true
    }
}

impl SpanClock {
    /// Collects on this thread until the guard drops.
    pub(crate) fn install() -> (Self, tracing::subscriber::DefaultGuard) {
        let clock = Self::default();
        let guard = tracing::subscriber::set_default(Sub { state: clock.state.clone(), next: AtomicU64::new(0) });
        (clock, guard)
    }

    /// Forget what was counted so far.
    pub(crate) fn reset(&self) {
        let mut state = self.state.borrow_mut();
        state.totals.clear();
        state.inclusive.clear();
        state.under_apply.clear();
    }

    /// #PERF-31: stop counting until [`Self::resume`] (the untimed part of
    /// a bench's loop).
    pub(crate) fn pause(&self) {
        self.state.borrow_mut().paused = true;
    }

    pub(crate) fn resume(&self) {
        self.state.borrow_mut().paused = false;
    }

    /// The spans right under a `sync.apply(..)`, most time first.
    pub(crate) fn under_apply(&self) -> String {
        let state = self.state.borrow();
        let mut rows: Vec<(&String, &Duration)> = state.under_apply.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1));
        rows.iter().take(8).map(|(label, time)| format!("{label} {:.1}ms", time.as_secs_f64() * 1e3)).collect::<Vec<_>>().join(" · ")
    }

    /// #PERF-19..22: the labels starting with one of `watch`, inclusive time
    /// first: `label Σ ms · max ms ×count` (absent = never ran here).
    pub(crate) fn watched(&self, watch: &[&str]) -> String {
        let state = self.state.borrow();
        let mut rows: Vec<(&String, &(Duration, Duration))> =
            state.inclusive.iter().filter(|(label, _)| watch.iter().any(|w| label.starts_with(w))).collect();
        rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        rows.iter()
            .map(|(label, (time, max))| {
                let count = state.totals.get(*label).map_or(0, |(_, n)| *n);
                format!("{label} Σ{:.1}ms max {:.2}ms ×{count}", ms(*time), ms(*max))
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// `label`'s inclusive time since the last reset, in ms.
    pub(crate) fn inclusive_ms(&self, label: &str) -> f64 {
        self.state.borrow().inclusive.get(label).map_or(0.0, |(time, _)| time.as_secs_f64() * 1e3)
    }

    /// How many times `label` closed since the last reset.
    pub(crate) fn entries(&self, label: &str) -> u64 {
        self.state.borrow().totals.get(label).map_or(0, |(_, n)| *n)
    }

    /// The `n` labels with the most self time, `label ms ×count`.
    pub(crate) fn top(&self, n: usize) -> String {
        let state = self.state.borrow();
        let mut rows: Vec<(&String, &(Duration, u64))> = state.totals.iter().collect();
        rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
        rows.iter()
            .take(n)
            .map(|(label, (time, count))| format!("{label} {:.1}ms ×{count}", time.as_secs_f64() * 1e3))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

//! #EXP-2653: a named span around a synchronous wait.
//!
//! The hang watchdog (`observability::lag`) reports the main thread's live
//! span stack. A wait on a lock another thread holds, a file or a pipe runs
//! inside no span of its own, so a hang there read `(no span)`. Wrapped:
//!
//! ```ignore
//! let state = {
//!     let _wait = main_wait::wait("engine.state");
//!     lock(&state)
//! };
//! ```
//!
//! the hang reads `wait(engine.state)`, and a main-thread wait over
//! `observability::lag::SLOW_WAIT` logs a warning naming it. Off the main
//! thread, or with nothing listening, it costs one relaxed load.
//!
//! Only `tracing`: every crate that waits on something can take it.

/// The span target `observability::lag` reads waits by (one of its own).
pub const TARGET: &str = "observability::wait";

/// Enters a `wait(<what>)` span until the guard drops. `what` = a short
/// dotted name of the thing waited on (`engine.state`, `sync.db`).
#[must_use = "the wait span closes when the guard drops"]
pub fn wait(what: &'static str) -> tracing::span::EnteredSpan {
    tracing::trace_span!(target: "observability::wait", "wait", what).entered()
}

/// Runs `f` inside a `wait(<what>)` span.
pub fn waited<T>(what: &'static str, f: impl FnOnce() -> T) -> T {
    let _wait = wait(what);
    f()
}

thread_local! {
    static MAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// #EXP-2555: marks the calling thread as the UI thread
/// (`observability::lag::mark_main_thread` calls it once, before the event
/// loop runs), so a lock can hand it a resource no other thread holds.
pub fn mark_main_thread() {
    MAIN.with(|main| main.set(true));
}

/// Whether the calling thread is the one [`mark_main_thread`] marked.
pub fn is_main_thread() -> bool {
    MAIN.with(std::cell::Cell::get)
}

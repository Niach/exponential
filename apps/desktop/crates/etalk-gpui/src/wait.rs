//! #EXP-2653: a named span around a synchronous wait on the main thread (a
//! call into the shell), so a hang names it.
//!
//! The same span the app's `main-wait` crate opens (target
//! `observability::wait`, field `what`), kept here because etalk-gpui links no
//! app crate (#EXP-2683, tests/dependency_gate.rs): the host's hang watchdog
//! reads it as `wait(<what>)`; with nothing listening it costs one relaxed load.

/// Enters a `wait(<what>)` span until the guard drops.
#[must_use = "the wait span closes when the guard drops"]
pub(crate) fn wait(what: &'static str) -> tracing::span::EnteredSpan {
    tracing::trace_span!(target: "observability::wait", "wait", what).entered()
}

//! #EDE-314: ONE shared sampler for every widget. Pure cadence over injected
//! time (ms): only what visible widgets need, at most once per interval
//! (CPU, RAM, GPU every 2 s, temperatures every 5 s), nothing at all while none is visible.

use crate::feed::WidgetKind;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// CPU, RAM and GPU: a reading every 2 s on a taskbar that is on screen all day.
pub const DEFAULT_INTERVAL_MS: u64 = 2_000;
/// Temperatures move slowly (and some sensors block in their drivers).
pub const TEMP_INTERVAL_MS: u64 = 5_000;
pub const MIN_INTERVAL_MS: u64 = 1_000;
/// Points a sparkline keeps.
pub const HISTORY_CAP: usize = 60;

/// What one sample reads. Weather has its own cadence; the colour picker
/// samples nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Cpu,
    Mem,
    Temp,
    Gpu,
}

impl Source {
    pub const ALL: [Source; 4] = [Source::Cpu, Source::Mem, Source::Temp, Source::Gpu];
}

pub fn sources_for(kind: &WidgetKind) -> &'static [Source] {
    match kind {
        WidgetKind::Cpu => &[Source::Cpu],
        WidgetKind::Ram => &[Source::Mem],
        WidgetKind::Temp => &[Source::Temp],
        WidgetKind::Gpu => &[Source::Gpu],
        WidgetKind::Color | WidgetKind::Weather | WidgetKind::Other(_) => &[],
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sampler {
    interval_ms: u64,
    visible: BTreeMap<String, WidgetKind>,
    last: BTreeMap<Source, u64>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new(DEFAULT_INTERVAL_MS)
    }
}

impl Sampler {
    /// `interval_ms` is clamped to ≥ 1000.
    pub fn new(interval_ms: u64) -> Self {
        Self { interval_ms: interval_ms.max(MIN_INTERVAL_MS), visible: BTreeMap::new(), last: BTreeMap::new() }
    }

    pub fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    /// A widget instance shown (on screen, popup open) or hidden.
    pub fn set_visible(&mut self, widget_id: &str, kind: WidgetKind, visible: bool) {
        if visible {
            self.visible.insert(widget_id.to_string(), kind);
        } else {
            self.visible.remove(widget_id);
        }
    }

    /// The union of what the visible widgets need.
    pub fn needed(&self) -> BTreeSet<Source> {
        self.visible.values().flat_map(sources_for).copied().collect()
    }

    /// The interval of `source`: [`TEMP_INTERVAL_MS`] at least for temperatures.
    pub fn interval_for(&self, source: Source) -> u64 {
        match source {
            Source::Temp => self.interval_ms.max(TEMP_INTERVAL_MS),
            _ => self.interval_ms,
        }
    }

    fn due_at(&self, source: Source, now: u64) -> u64 {
        self.last.get(&source).map_or(now, |l| l.saturating_add(self.interval_for(source)))
    }

    /// When to wake next (≥ now); None = nothing needed, the sampler sleeps.
    pub fn next_due(&self, now: u64) -> Option<u64> {
        self.needed().into_iter().map(|s| self.due_at(s, now).max(now)).min()
    }

    /// Sources to read now: needed, never sampled or a full interval old.
    pub fn due_sources(&self, now: u64) -> Vec<Source> {
        self.needed()
            .into_iter()
            .filter(|s| self.last.get(s).map_or(true, |l| now.saturating_sub(*l) >= self.interval_for(*s)))
            .collect()
    }

    pub fn mark_sampled(&mut self, source: Source, now: u64) {
        self.last.insert(source, now);
    }

    pub fn weather_visible(&self) -> bool {
        self.visible.values().any(|k| *k == WidgetKind::Weather)
    }

    /// Fetch weather now? Only while a weather widget with a place is
    /// visible (the shell registers it only once a place is picked), and not
    /// before `not_before` ([`crate::weather::not_before`]: the service's
    /// `Expires`, at least 30 minutes, plus jitter; `None` = never fetched).
    pub fn weather_due(&self, now: u64, not_before: Option<u64>) -> bool {
        self.next_weather_due(now, not_before).is_some_and(|at| at <= now)
    }

    /// When the next weather fetch is due (≥ now); None while none is visible.
    pub fn next_weather_due(&self, now: u64, not_before: Option<u64>) -> Option<u64> {
        self.weather_visible().then(|| not_before.unwrap_or(now).max(now))
    }
}

/// A sparkline series, the last [`HISTORY_CAP`] points.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    points: VecDeque<f32>,
}

impl History {
    pub fn push(&mut self, value: f32) {
        if self.points.len() == HISTORY_CAP {
            self.points.pop_front();
        }
        self.points.push_back(value);
    }

    pub fn values(&self) -> Vec<f32> {
        self.points.iter().copied().collect()
    }

    pub fn last(&self) -> Option<f32> {
        self.points.back().copied()
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the sampler loop the way the shell will: sleep to `next_due`,
    /// read what's due, mark it. Returns (time, source) of every read.
    fn run(s: &mut Sampler, from: u64, until: u64) -> Vec<(u64, Source)> {
        let mut reads = Vec::new();
        let mut now = from;
        while let Some(at) = s.next_due(now) {
            if at > until {
                break;
            }
            now = at;
            for src in s.due_sources(now) {
                s.mark_sampled(src, now);
                reads.push((now, src));
            }
            now += 1;
        }
        reads
    }

    #[test]
    fn nothing_due_while_nothing_visible() {
        let mut s = Sampler::default();
        assert_eq!(s.next_due(0), None);
        assert!(s.due_sources(0).is_empty());
        s.set_visible("color-1", WidgetKind::Color, true);
        s.set_visible("weather-1", WidgetKind::Weather, true);
        s.set_visible("x", WidgetKind::Other("clock".into()), true);
        assert_eq!(s.next_due(0), None);
        assert!(run(&mut s, 0, 60_000).is_empty());
    }

    #[test]
    fn at_most_once_per_source_per_second() {
        let mut s = Sampler::new(10);
        assert_eq!(s.interval_ms(), 1_000);
        for i in 0..20 {
            s.set_visible(&format!("cpu-{i}"), WidgetKind::Cpu, true);
            s.set_visible(&format!("gpu-{i}"), WidgetKind::Gpu, true);
        }
        s.set_visible("temp-1", WidgetKind::Temp, true);
        let reads = run(&mut s, 5_000, 14_999);
        for (src, count, gap) in [(Source::Cpu, 10, 1_000), (Source::Gpu, 10, 1_000), (Source::Temp, 2, TEMP_INTERVAL_MS)] {
            let at: Vec<u64> = reads.iter().filter(|r| r.1 == src).map(|r| r.0).collect();
            assert_eq!(at.len(), count, "{src:?}");
            assert!(at.windows(2).all(|w| w[1] - w[0] >= gap));
        }
        assert!(reads.iter().all(|r| r.1 != Source::Mem));
        // Asking again in the same second yields nothing.
        assert!(s.due_sources(14_500).is_empty());
    }

    #[test]
    fn hiding_the_last_widget_stops_sampling() {
        let mut s = Sampler::default();
        s.set_visible("cpu-1", WidgetKind::Cpu, true);
        s.set_visible("ram-1", WidgetKind::Ram, true);
        assert_eq!(s.due_sources(0), vec![Source::Cpu, Source::Mem]);
        s.mark_sampled(Source::Cpu, 0);
        s.mark_sampled(Source::Mem, 0);
        assert_eq!(s.next_due(10), Some(DEFAULT_INTERVAL_MS));
        s.set_visible("ram-1", WidgetKind::Ram, false);
        assert_eq!(s.due_sources(DEFAULT_INTERVAL_MS), vec![Source::Cpu]);
        s.set_visible("cpu-1", WidgetKind::Cpu, false);
        assert_eq!(s.next_due(DEFAULT_INTERVAL_MS), None);
        assert!(s.due_sources(99_000).is_empty());
        // Shown again: due at once, the old sample being stale.
        s.set_visible("cpu-1", WidgetKind::Cpu, true);
        assert_eq!(s.next_due(99_000), Some(99_000));
    }

    #[test]
    fn weather_cadence() {
        let mut s = Sampler::default();
        let min = 60_000;
        assert!(!s.weather_due(0, None));
        assert_eq!(s.next_weather_due(0, None), None);
        s.set_visible("weather-1", WidgetKind::Weather, true);
        assert!(s.weather_due(0, None));
        assert!(!s.weather_due(29 * min, Some(30 * min)));
        assert!(s.weather_due(30 * min, Some(30 * min)));
        assert_eq!(s.next_weather_due(min, Some(30 * min)), Some(30 * min));
        // Hidden: never, however stale; shown again with a stale cache: at once.
        s.set_visible("weather-1", WidgetKind::Weather, false);
        assert!(!s.weather_due(300 * min, Some(30 * min)));
        s.set_visible("weather-1", WidgetKind::Weather, true);
        assert!(s.weather_due(300 * min, Some(30 * min)));
        // Weather never wakes the system sampler.
        assert_eq!(s.next_due(0), None);
    }

    #[test]
    fn history_keeps_sixty() {
        let mut h = History::default();
        for i in 0..100 {
            h.push(i as f32);
        }
        assert_eq!(h.len(), HISTORY_CAP);
        assert_eq!(h.values()[0], 40.0);
        assert_eq!(h.last(), Some(99.0));
    }
}

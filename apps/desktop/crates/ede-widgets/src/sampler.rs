//! #EDE-314: ONE shared sampler for every widget. Pure cadence over injected
//! time (ms): only what visible widgets need, at most once per interval
//! (CPU, RAM, GPU every 2 s, temperatures every 5 s), nothing at all while none is visible.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// CPU, RAM and GPU: a reading every 2 s on a taskbar that is on screen all day.
pub const DEFAULT_INTERVAL_MS: u64 = 2_000;
/// Temperatures move slowly (and some sensors block in their drivers).
pub const TEMP_INTERVAL_MS: u64 = 5_000;
/// Points a sparkline keeps.
pub const HISTORY_CAP: usize = 60;

/// What one sample reads.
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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sampler {
    /// What the widgets on screen need.
    pub needed: BTreeSet<Source>,
    last: BTreeMap<Source, u64>,
}

/// The least time between two readings of `source`.
pub fn interval(source: Source) -> u64 {
    match source {
        Source::Temp => TEMP_INTERVAL_MS,
        _ => DEFAULT_INTERVAL_MS,
    }
}

impl Sampler {
    /// When to wake next (≥ now); None = nothing needed, the sampler sleeps.
    pub fn next_due(&self, now: u64) -> Option<u64> {
        self.needed.iter().map(|s| self.last.get(s).map_or(now, |l| l.saturating_add(interval(*s))).max(now)).min()
    }

    /// Sources to read now: needed, never sampled or a full interval old.
    pub fn due_sources(&self, now: u64) -> Vec<Source> {
        self.needed.iter().filter(|s| self.last.get(s).is_none_or(|l| now.saturating_sub(*l) >= interval(**s))).copied().collect()
    }

    pub fn mark_sampled(&mut self, source: Source, now: u64) {
        self.last.insert(source, now);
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
    fn nothing_is_read_while_nothing_is_needed() {
        let mut s = Sampler::default();
        assert_eq!(s.next_due(0), None);
        assert!(run(&mut s, 0, 60_000).is_empty());
        s.needed = BTreeSet::from([Source::Cpu, Source::Mem]);
        assert_eq!(s.due_sources(0), vec![Source::Cpu, Source::Mem]);
        s.mark_sampled(Source::Cpu, 0);
        s.mark_sampled(Source::Mem, 0);
        assert_eq!(s.next_due(10), Some(DEFAULT_INTERVAL_MS));
        s.needed.remove(&Source::Mem);
        assert_eq!(s.due_sources(DEFAULT_INTERVAL_MS), vec![Source::Cpu]);
        s.needed.clear();
        assert_eq!(s.next_due(DEFAULT_INTERVAL_MS), None);
        assert!(s.due_sources(99_000).is_empty());
        // Needed again: due at once, the old sample being stale.
        s.needed.insert(Source::Cpu);
        assert_eq!(s.next_due(99_000), Some(99_000));
    }

    #[test]
    fn at_most_once_per_source_and_interval() {
        let mut s = Sampler { needed: BTreeSet::from([Source::Cpu, Source::Gpu, Source::Temp]), ..Default::default() };
        let reads = run(&mut s, 5_000, 14_999);
        for (src, count) in [(Source::Cpu, 5), (Source::Gpu, 5), (Source::Temp, 2), (Source::Mem, 0)] {
            let at: Vec<u64> = reads.iter().filter(|r| r.1 == src).map(|r| r.0).collect();
            assert_eq!(at.len(), count, "{src:?}");
            assert!(at.windows(2).all(|w| w[1] - w[0] >= interval(src)));
        }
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

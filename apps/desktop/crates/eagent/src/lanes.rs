//! #EXP-2582: the device job queue (`packages/eagent/fixtures/lanes.json`,
//! TS reference `packages/eagent/src/lanes.ts`). Pure: the daemon hosts one
//! per device and feeds it asks, releases and ticks with the device's
//! reading; `scripts/lanes/lane.sh` is its thin client. A grant to a queued
//! job with a session is a `wake` the daemon reports, and the server fires
//! that session's `lane:<class>` watch.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

/// A lane class, in the order a settle grants them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaneClass {
    Ios,
    Android,
    Heavy,
    Light,
}

impl LaneClass {
    pub const ALL: [LaneClass; 4] = [LaneClass::Ios, LaneClass::Android, LaneClass::Heavy, LaneClass::Light];

    pub fn as_str(self) -> &'static str {
        match self {
            LaneClass::Ios => "ios",
            LaneClass::Android => "android",
            LaneClass::Heavy => "heavy",
            LaneClass::Light => "light",
        }
    }

    /// The watch a queued session is woken on when granted.
    pub fn watch(self) -> String {
        format!("lane:{}", self.as_str())
    }
}

/// Per-device rules (`rules.defaults`; a device's `lane-slots` overrides
/// the slots).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneConfig {
    pub slots: BTreeMap<LaneClass, u32>,
    pub min_free_gb: f64,
    pub min_available_gb: BTreeMap<LaneClass, Option<f64>>,
    pub max_hold_seconds: BTreeMap<LaneClass, Option<u64>>,
}

impl Default for LaneConfig {
    fn default() -> Self {
        fn by<T>(ios: T, android: T, heavy: T, light: T) -> BTreeMap<LaneClass, T> {
            BTreeMap::from([(LaneClass::Ios, ios), (LaneClass::Android, android), (LaneClass::Heavy, heavy), (LaneClass::Light, light)])
        }
        Self {
            slots: by(1, 1, 1, 3),
            min_free_gb: 30.,
            min_available_gb: by(None, Some(8.), Some(8.), Some(4.)),
            max_hold_seconds: by(None, None, Some(2700), Some(2700)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneJob {
    pub id: String,
    pub class: LaneClass,
    /// The session it runs for; `None` = a person's shell.
    pub session_id: Option<String>,
    pub owner: String,
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneHolder {
    #[serde(flatten)]
    pub job: LaneJob,
    pub slot: u32,
    pub since: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneWaiter {
    #[serde(flatten)]
    pub job: LaneJob,
    pub ticket: u64,
    pub since: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneState {
    pub next: u64,
    pub holders: Vec<LaneHolder>,
    pub waiters: Vec<LaneWaiter>,
}

impl Default for LaneState {
    fn default() -> Self {
        Self { next: 1, holders: Vec::new(), waiters: Vec::new() }
    }
}

/// The device's reading on every event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneDevice {
    /// MemAvailable, GB.
    pub available_gb: f64,
    /// Free GB on the build disk.
    pub free_gb: f64,
    /// The session slice is at `memory.high`.
    pub memory_high: bool,
    pub alive: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LaneEvent {
    Ask { at: i64, job: LaneJob, device: LaneDevice },
    #[serde(rename_all = "camelCase")]
    Release { at: i64, job_id: String, device: LaneDevice },
    Tick { at: i64, device: LaneDevice },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndWhy {
    Overdue,
    Dead,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LaneEffect {
    #[serde(rename_all = "camelCase")]
    Grant { job_id: String, class: LaneClass, slot: u32 },
    #[serde(rename_all = "camelCase")]
    Wake { session_id: String, watch: String },
    #[serde(rename_all = "camelCase")]
    End { job_id: String, why: EndWhy },
    #[serde(rename_all = "camelCase")]
    Refused { job_id: String, why: Saturated },
}

/// Why a device takes no new session start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Saturated {
    Disk,
    Memory,
}

/// The answer to an ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AskResult {
    Granted(bool),
    /// Its place in its class's queue (1 = next).
    Queued(usize),
    Refused(Saturated),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneStep {
    pub state: LaneState,
    pub effects: Vec<LaneEffect>,
    pub result: Option<AskResult>,
    pub saturated: Option<Saturated>,
}

/// `saturatedCases`: the disk first (under the floor), else the slice at
/// memory.high, else none.
pub fn saturated(free_gb: f64, memory_high: bool, config: &LaneConfig) -> Option<Saturated> {
    if free_gb < config.min_free_gb {
        Some(Saturated::Disk)
    } else if memory_high {
        Some(Saturated::Memory)
    } else {
        None
    }
}

fn admits(class: LaneClass, device: &LaneDevice, config: &LaneConfig) -> bool {
    match config.min_available_gb.get(&class).copied().flatten() {
        None => true,
        Some(floor) => !device.memory_high && device.available_gb >= floor,
    }
}

fn free_slot(state: &LaneState, class: LaneClass, config: &LaneConfig) -> Option<u32> {
    let taken: HashSet<u32> = state.holders.iter().filter(|h| h.job.class == class).map(|h| h.slot).collect();
    (1..=config.slots.get(&class).copied().unwrap_or(0)).find(|slot| !taken.contains(slot))
}

/// Drop the dead, end the overdue holders someone waits behind, then grant
/// each class's head in ticket order while a slot is free and memory admits
/// it; a head that cannot go blocks its class.
fn settle(mut state: LaneState, at: i64, device: &LaneDevice, config: &LaneConfig, effects: &mut Vec<LaneEffect>) -> LaneState {
    let alive: HashSet<u32> = device.alive.iter().copied().collect();
    state.holders.retain(|holder| {
        let keep = alive.contains(&holder.job.pid);
        if !keep {
            effects.push(LaneEffect::End { job_id: holder.job.id.clone(), why: EndWhy::Dead });
        }
        keep
    });
    state.waiters.retain(|waiter| alive.contains(&waiter.job.pid));
    let waiting: HashSet<LaneClass> = state.waiters.iter().map(|w| w.job.class).collect();
    state.holders.retain(|holder| {
        let max = config.max_hold_seconds.get(&holder.job.class).copied().flatten();
        let overdue = max.is_some_and(|max| waiting.contains(&holder.job.class) && at - holder.since >= max as i64 * 1000);
        if overdue {
            effects.push(LaneEffect::End { job_id: holder.job.id.clone(), why: EndWhy::Overdue });
        }
        !overdue
    });
    for class in LaneClass::ALL {
        loop {
            let Some(head) = state.waiters.iter().filter(|w| w.job.class == class).min_by_key(|w| w.ticket).cloned() else {
                break;
            };
            if !admits(class, device, config) {
                break;
            }
            let Some(slot) = free_slot(&state, class, config) else { break };
            state.waiters.retain(|w| w.job.id != head.job.id);
            effects.push(LaneEffect::Grant { job_id: head.job.id.clone(), class, slot });
            if let Some(session) = &head.job.session_id {
                effects.push(LaneEffect::Wake { session_id: session.clone(), watch: class.watch() });
            }
            state.holders.push(LaneHolder { job: head.job, slot, since: at });
        }
    }
    state
}

/// One event against the queue.
pub fn reduce(state: &LaneState, event: &LaneEvent, config: &LaneConfig) -> LaneStep {
    let mut effects = Vec::new();
    match event {
        LaneEvent::Ask { at, job, device } => {
            let saturation = saturated(device.free_gb, device.memory_high, config);
            if device.free_gb < config.min_free_gb {
                effects.push(LaneEffect::Refused { job_id: job.id.clone(), why: Saturated::Disk });
                return LaneStep { state: state.clone(), effects, result: Some(AskResult::Refused(Saturated::Disk)), saturated: saturation };
            }
            let mut queued = state.clone();
            queued.waiters.push(LaneWaiter { job: job.clone(), ticket: state.next, since: *at });
            queued.next += 1;
            let settled = settle(queued, *at, device, config, &mut effects);
            let mut waiting: Vec<&LaneWaiter> = settled.waiters.iter().filter(|w| w.job.class == job.class).collect();
            waiting.sort_by_key(|w| w.ticket);
            let place = waiting.iter().position(|w| w.job.id == job.id).map(|i| i + 1);
            if place.is_none() {
                // The asker hears its grant in the answer, never as a wake.
                let own = job.class.watch();
                effects.retain(|effect| {
                    !matches!(effect, LaneEffect::Wake { session_id, watch } if Some(session_id) == job.session_id.as_ref() && *watch == own)
                });
            }
            let result = match place {
                Some(place) => AskResult::Queued(place),
                None => AskResult::Granted(true),
            };
            LaneStep { state: settled, effects, result: Some(result), saturated: saturation }
        }
        LaneEvent::Release { at, job_id, device } => {
            let mut base = state.clone();
            base.holders.retain(|h| &h.job.id != job_id);
            base.waiters.retain(|w| &w.job.id != job_id);
            let next = settle(base, *at, device, config, &mut effects);
            LaneStep { state: next, effects, result: None, saturated: saturated(device.free_gb, device.memory_high, config) }
        }
        LaneEvent::Tick { at, device } => {
            let next = settle(state.clone(), *at, device, config, &mut effects);
            LaneStep { state: next, effects, result: None, saturated: saturated(device.free_gb, device.memory_high, config) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/eagent/fixtures/lanes.json")).expect("lanes.json parses")
    }

    #[test]
    fn the_defaults_are_the_fixtures() {
        let fixture = fixture();
        let defaults: LaneConfig = serde_json::from_value(fixture["rules"]["defaults"].clone()).unwrap();
        assert_eq!(defaults, LaneConfig::default());
        let classes: Vec<LaneClass> = serde_json::from_value(fixture["rules"]["classes"].clone()).unwrap();
        assert_eq!(classes, LaneClass::ALL);
    }

    #[test]
    fn every_case_replays() {
        let fixture = fixture();
        let config = LaneConfig::default();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let mut state = LaneState::default();
            for step in case["steps"].as_array().unwrap() {
                let event: LaneEvent = serde_json::from_value(step["event"].clone()).unwrap();
                let out = reduce(&state, &event, &config);
                let effects: Vec<LaneEffect> = serde_json::from_value(step["effects"].clone()).unwrap();
                assert_eq!(out.effects, effects, "{name}: effects");
                let saturation: Option<Saturated> = serde_json::from_value(step["saturated"].clone()).unwrap();
                assert_eq!(out.saturated, saturation, "{name}: saturated");
                let result: Option<AskResult> = serde_json::from_value(step.get("result").cloned().unwrap_or(Value::Null)).unwrap();
                assert_eq!(out.result, result, "{name}: result");
                state = out.state;
            }
            let expect: LaneState = serde_json::from_value(case["expect"].clone()).unwrap();
            assert_eq!(state, expect, "{name}: state");
        }
        for case in fixture["saturatedCases"].as_array().unwrap() {
            let device = &case["device"];
            let expected: Option<Saturated> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(
                saturated(device["freeGb"].as_f64().unwrap(), device["memoryHigh"].as_bool().unwrap(), &config),
                expected,
                "{}",
                case["name"]
            );
        }
    }
}

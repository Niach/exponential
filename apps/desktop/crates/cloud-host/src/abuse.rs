//! Abuse controls (#EXP-2367, cloud devices package 6): the miner watchdog
//! and the audit trail every abuse action leaves.
//!
//! THE WATCHDOG runs on the host, without the server: a VM that burns CPU
//! while no session of it is busy is a miner until a person shows up.
//! Every `sampleSecs` it reads the VMM's CPU time (the jail's cgroup, else
//! `/proc/<pid>/stat`) and steps one VM's [`WatchState`]:
//!
//! - **clear** → **flagged** once the VM was busy (≥ `busyPermille` of its
//!   vCPUs) for `flagAfterSecs` in a row with no busy session;
//! - **flagged** → **throttled** after `throttleAfterSecs` more of the same:
//!   `cpu.max` drops to `throttlePermille` of one CPU;
//! - **throttled** → the VM is **suspended** once it stayed busy (now against
//!   the throttled quota) `suspendAfterSecs` after the throttle.
//!
//! A busy session (the server's `sessionBusy`) clears every stage and lifts
//! the throttle; a quiet sample clears a flag, never a throttle (pausing
//! does not reset the suspend clock). Each step is an [`AuditEvent`]: one
//! JSON line in `<dataDir>/audit.jsonl` and one `audit` frame to the server
//! (which writes the audit row). The monthly egress throttle is audited the
//! same way (`egress`).

use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::tier::CPU_PERIOD_US;

/// Thresholds (config `watchdog`; tests shorten them to seconds).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WatchdogConfig {
    pub sample_secs: u64,
    /// Busy = CPU time ≥ this share (per mille) of the VM's vCPUs.
    pub busy_permille: u64,
    pub flag_after_secs: u64,
    pub throttle_after_secs: u64,
    pub suspend_after_secs: u64,
    /// `cpu.max` while throttled, per mille of ONE CPU.
    pub throttle_permille: u64,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            sample_secs: 60,
            busy_permille: 500,
            flag_after_secs: 15 * 60,
            throttle_after_secs: 15 * 60,
            suspend_after_secs: 30 * 60,
            throttle_permille: 100,
        }
    }
}

impl WatchdogConfig {
    /// The throttled `cpu.max`.
    pub fn throttled_cpu_max(&self) -> String {
        format!("{} {CPU_PERIOD_US}", self.throttle_permille * CPU_PERIOD_US / 1000)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    #[default]
    Clear,
    Flagged,
    Throttled,
}

/// One VM's watchdog state (persisted in its record).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchState {
    pub stage: Stage,
    /// Start of the current busy streak (no busy session) in `Clear`.
    pub busy_since_ms: Option<u64>,
    /// When the current stage began.
    pub stage_since_ms: Option<u64>,
    /// The last sample: (wall ms, VMM CPU µs).
    pub last: Option<(u64, u64)>,
}

/// What the host must do after a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Flag,
    Throttle,
    Suspend,
    /// Back to clear; `true` = the throttle must be lifted.
    Clear { unthrottle: bool },
}

impl WatchState {
    /// Feed one sample. `vcpus` = the tier's vCPUs; `session_busy` = the
    /// server says a session of this device is busy. Returns the step and
    /// the measured load (per mille of the current allowance), if any.
    pub fn step(&mut self, cfg: &WatchdogConfig, now_ms: u64, cpu_usec: u64, vcpus: u32, session_busy: bool) -> (Step, Option<u64>) {
        let prev = self.last.replace((now_ms, cpu_usec));
        // A first sample, a restarted VMM (the counter went back) or a gap
        // (the VM was suspended, the daemon down) only sets the baseline.
        let Some((then, cpu_then)) = prev else { return (Step::Nothing, None) };
        let wall_ms = now_ms.saturating_sub(then);
        if cpu_usec < cpu_then || wall_ms == 0 || wall_ms > cfg.sample_secs.max(1) * 3000 {
            self.busy_since_ms = None;
            return (Step::Nothing, None);
        }
        // Allowance in CPU-µs over the window: the vCPUs, or the throttle quota.
        let allowance_usec = match self.stage {
            Stage::Throttled => wall_ms * cfg.throttle_permille,
            _ => wall_ms * 1000 * vcpus.max(1) as u64,
        };
        let load = (cpu_usec - cpu_then) * 1000 / allowance_usec.max(1);
        let busy = load >= cfg.busy_permille;
        if session_busy {
            let unthrottle = self.stage == Stage::Throttled;
            let was = self.stage;
            *self = WatchState { last: self.last, ..Default::default() };
            return (if was == Stage::Clear { Step::Nothing } else { Step::Clear { unthrottle } }, Some(load));
        }
        let since = |s: Option<u64>| now_ms.saturating_sub(s.unwrap_or(now_ms)) / 1000;
        let step = match self.stage {
            Stage::Clear if busy => {
                let start = *self.busy_since_ms.get_or_insert(then);
                if since(Some(start)) >= cfg.flag_after_secs {
                    self.enter(Stage::Flagged, now_ms);
                    Step::Flag
                } else {
                    Step::Nothing
                }
            }
            Stage::Clear => {
                self.busy_since_ms = None;
                Step::Nothing
            }
            Stage::Flagged if !busy => {
                *self = WatchState { last: self.last, ..Default::default() };
                Step::Clear { unthrottle: false }
            }
            Stage::Flagged if since(self.stage_since_ms) >= cfg.throttle_after_secs => {
                self.enter(Stage::Throttled, now_ms);
                Step::Throttle
            }
            Stage::Flagged => Step::Nothing,
            Stage::Throttled if busy && since(self.stage_since_ms) >= cfg.suspend_after_secs => {
                // The VMM ends with the suspend: the next run starts clean.
                *self = WatchState::default();
                Step::Suspend
            }
            Stage::Throttled => Step::Nothing,
        };
        (step, Some(load))
    }

    fn enter(&mut self, stage: Stage, now_ms: u64) {
        self.stage = stage;
        self.stage_since_ms = Some(now_ms);
        self.busy_since_ms = None;
    }
}

/// One abuse action, for the audit row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEvent {
    pub vm_id: String,
    pub at_ms: u64,
    /// `miner` or `egress`.
    pub kind: String,
    /// miner: `flagged`, `throttled`, `suspended`, `cleared`; egress: `throttled`.
    pub action: String,
    /// What the host saw (load per mille, bytes, the cpu.max written).
    pub detail: String,
}

/// Append events to `<dataDir>/audit.jsonl` (kept on the box: the server's
/// copy can be lost with a dropped connection).
pub fn append(path: &Path, events: &[AuditEvent]) -> Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    for e in events {
        writeln!(f, "{}", serde_json::to_string(e)?)?;
    }
    Ok(())
}

/// User + system time of a process in µs from `/proc/<pid>/stat` (all its
/// threads: the vCPUs and the VMM's own).
pub fn parse_proc_stat_usec(stat: &str, ticks_per_sec: u64) -> Option<u64> {
    // Fields after the parenthesised comm: state is field 3, utime 14, stime 15.
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let utime: u64 = f.get(11)?.parse().ok()?;
    let stime: u64 = f.get(12)?.parse().ok()?;
    Some((utime + stime) * 1_000_000 / ticks_per_sec.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WatchdogConfig {
        WatchdogConfig { sample_secs: 60, busy_permille: 500, flag_after_secs: 600, throttle_after_secs: 600, suspend_after_secs: 1200, throttle_permille: 100 }
    }

    /// Feed `minutes` one-minute samples at `load` (per mille of `vcpus`, or
    /// of the throttle quota once throttled); returns the steps that did something.
    fn run(w: &mut WatchState, t: &mut u64, cpu: &mut u64, minutes: u64, cpu_per_min_usec: u64, busy: bool) -> Vec<Step> {
        let c = cfg();
        let mut out = vec![];
        for _ in 0..minutes {
            *t += 60_000;
            *cpu += cpu_per_min_usec;
            let (s, _) = w.step(&c, *t, *cpu, 1, busy);
            if s != Step::Nothing {
                out.push(s);
            }
        }
        out
    }

    const FULL: u64 = 60_000_000; // one CPU for a minute

    #[test]
    fn a_miner_is_flagged_throttled_then_suspended() {
        let (mut w, mut t, mut cpu) = (WatchState::default(), 0, 0);
        w.step(&cfg(), t, cpu, 1, false);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 9, FULL, false), vec![]);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 1, FULL, false), vec![Step::Flag], "10 busy minutes");
        assert_eq!(run(&mut w, &mut t, &mut cpu, 10, FULL, false), vec![Step::Throttle]);
        assert_eq!(w.stage, Stage::Throttled);
        // Throttled to 10 % of a CPU: a miner using all of it is still busy.
        let throttled = FULL / 10;
        assert_eq!(run(&mut w, &mut t, &mut cpu, 19, throttled, false), vec![]);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 1, throttled, false), vec![Step::Suspend]);
        assert_eq!(w, WatchState::default());
    }

    #[test]
    fn a_busy_session_is_never_a_miner_and_lifts_the_throttle() {
        let (mut w, mut t, mut cpu) = (WatchState::default(), 0, 0);
        w.step(&cfg(), t, cpu, 1, false);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 120, FULL, true), vec![], "a build in a session");
        run(&mut w, &mut t, &mut cpu, 20, FULL, false);
        assert_eq!(w.stage, Stage::Throttled);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 1, FULL / 10, true), vec![Step::Clear { unthrottle: true }]);
        assert_eq!(w.stage, Stage::Clear);
    }

    #[test]
    fn quiet_clears_a_flag_but_not_a_throttle() {
        let (mut w, mut t, mut cpu) = (WatchState::default(), 0, 0);
        w.step(&cfg(), t, cpu, 1, false);
        run(&mut w, &mut t, &mut cpu, 10, FULL, false);
        assert_eq!(w.stage, Stage::Flagged);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 1, FULL / 100, false), vec![Step::Clear { unthrottle: false }]);
        // Bursty: 9 busy minutes, one quiet, never flagged.
        for _ in 0..5 {
            assert_eq!(run(&mut w, &mut t, &mut cpu, 9, FULL, false), vec![]);
            run(&mut w, &mut t, &mut cpu, 1, 0, false);
        }
        run(&mut w, &mut t, &mut cpu, 20, FULL, false);
        assert_eq!(w.stage, Stage::Throttled);
        // Pausing while throttled keeps the throttle and the suspend clock.
        assert_eq!(run(&mut w, &mut t, &mut cpu, 30, 0, false), vec![]);
        assert_eq!(w.stage, Stage::Throttled);
        assert_eq!(run(&mut w, &mut t, &mut cpu, 1, FULL / 10, false), vec![Step::Suspend]);
    }

    #[test]
    fn half_the_vcpus_is_busy_and_gaps_or_restarts_only_rebase() {
        let c = cfg();
        let mut w = WatchState::default();
        w.step(&c, 0, 0, 2, false);
        // M (2 vCPUs) mining on one of them: 500 ‰.
        let (_, load) = w.step(&c, 60_000, FULL, 2, false);
        assert_eq!(load, Some(500));
        assert!(w.busy_since_ms.is_some());
        // The VMM restarted: its counter is back near zero.
        assert_eq!(w.step(&c, 120_000, 5, 2, false), (Step::Nothing, None));
        assert_eq!(w.busy_since_ms, None);
        // A ten-minute gap (suspended): no load is computed across it.
        assert_eq!(w.step(&c, 720_000, 6, 2, false), (Step::Nothing, None));
    }

    #[test]
    fn throttled_cpu_max_and_proc_stat() {
        assert_eq!(cfg().throttled_cpu_max(), "10000 100000");
        let stat = "4242 (fc_vcpu 0) S 1 4242 4242 0 -1 4194560 1 0 0 0 250 50 0 0 20 0 3 0 1 2 3";
        assert_eq!(parse_proc_stat_usec(stat, 100), Some(3_000_000));
        assert_eq!(parse_proc_stat_usec("garbage", 100), None);
    }

    #[test]
    fn audit_lines_append() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let e = AuditEvent { vm_id: "vm1".into(), at_ms: 1, kind: "miner".into(), action: "flagged".into(), detail: "load 1000‰".into() };
        append(&path, &[e.clone()]).unwrap();
        append(&path, &[e]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.starts_with(r#"{"vmId":"vm1","atMs":1,"kind":"miner","action":"flagged""#));
    }
}

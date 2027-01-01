//! The Display page's "Keep these display settings?" (#EDE-250), as
//! Cinnamon and GNOME ask it: a scale or resolution applies at once, and
//! unless the person keeps it within [`REVERT_AFTER`] seconds the output
//! goes back to what it was. Only a kept change is written to
//! `compositor.toml`, so a scale that leaves the person unable to reach the
//! button never outlives the countdown or a restart.

use serde_json::{json, Value};

/// Seconds until an unconfirmed change goes back (Cinnamon's 15).
pub const REVERT_AFTER: u32 = 15;

/// One output's settings: `mode` as `WxH@R`, `scale`, `position` (logical
/// px, #EDE-313), `transform` (`"normal"`, `"90"`…, #EDE-317: a rotation
/// asks Keep as a scale does).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutputSetting {
    pub mode: Option<String>,
    pub scale: Option<f64>,
    pub position: Option<(i32, i32)>,
    pub transform: Option<String>,
    /// #AOS-22: on or off.
    pub enabled: Option<bool>,
    /// The taskbar's screen goes off: it is that again once it is back.
    pub primary: Option<bool>,
}

/// A change waiting for Keep: one output's, or a whole arrangement's
/// (#EDE-313: Apply moves several outputs at once and Revert moves them all
/// back).
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    /// Each output: what it was before the first unconfirmed change, what
    /// it is now (what Keep writes).
    pub outputs: Vec<(String, OutputSetting, OutputSetting)>,
    pub seconds_left: u32,
    /// Bumped by every change: a countdown of an older one stops.
    pub generation: u64,
}

impl Pending {
    fn names(&self) -> Vec<&str> {
        self.outputs.iter().map(|(n, _, _)| n.as_str()).collect()
    }
}

/// What the page asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Apply each `(name, after)` now; `persist` = an unrelated unconfirmed
    /// change to write first (it counts as kept).
    Apply { apply: Vec<(String, OutputSetting)>, persist: Vec<(String, OutputSetting)> },
}

#[derive(Debug, Default)]
pub struct Confirm {
    pub pending: Option<Pending>,
    generation: u64,
}

fn merge(after: &mut OutputSetting, wanted: OutputSetting) {
    if wanted.mode.is_some() {
        after.mode = wanted.mode;
    }
    if wanted.scale.is_some() {
        after.scale = wanted.scale;
    }
    if wanted.position.is_some() {
        after.position = wanted.position;
    }
    if wanted.transform.is_some() {
        after.transform = wanted.transform;
    }
    if wanted.enabled.is_some() {
        after.enabled = wanted.enabled;
    }
    if wanted.primary.is_some() {
        after.primary = wanted.primary;
    }
}

impl Confirm {
    /// The page changed `name` from `current` to `wanted` (each field
    /// `None` = unchanged). A second change of the same output keeps its
    /// first `before` (Revert goes back to where the person started); a
    /// change of another output keeps the first output's.
    pub fn change(&mut self, name: &str, current: OutputSetting, wanted: OutputSetting) -> Step {
        self.change_many(vec![(name.to_string(), current, wanted)])
    }

    /// Several outputs at once (an arrangement): one question, one
    /// countdown. A pending change of the same outputs keeps its `before`;
    /// any other pending change is kept first.
    pub fn change_many(&mut self, changes: Vec<(String, OutputSetting, OutputSetting)>) -> Step {
        self.generation += 1;
        let mut persist = Vec::new();
        let mut outputs: Vec<(String, OutputSetting, OutputSetting)> = Vec::new();
        let names: Vec<&str> = changes.iter().map(|(n, _, _)| n.as_str()).collect();
        if let Some(p) = self.pending.take() {
            if p.names().iter().all(|n| names.contains(n)) {
                outputs = p.outputs;
            } else {
                persist = p.outputs.into_iter().map(|(n, _, after)| (n, after)).collect();
            }
        }
        for (name, current, wanted) in changes {
            match outputs.iter_mut().find(|(n, _, _)| *n == name) {
                Some((_, _, after)) => merge(after, wanted),
                None => {
                    let mut after = current.clone();
                    merge(&mut after, wanted);
                    outputs.push((name, current, after));
                }
            }
        }
        let apply = outputs.iter().map(|(n, _, a)| (n.clone(), a.clone())).collect();
        self.pending = Some(Pending { outputs, seconds_left: REVERT_AFTER, generation: self.generation });
        Step::Apply { apply, persist }
    }

    /// One second of `generation`'s countdown went by: `Some(revert)` when
    /// it ran out (the outputs and what they go back to), `None` while it
    /// runs or when it is no longer the pending one.
    pub fn tick(&mut self, generation: u64) -> Option<Vec<(String, OutputSetting)>> {
        let p = self.pending.as_mut().filter(|p| p.generation == generation)?;
        p.seconds_left = p.seconds_left.saturating_sub(1);
        if p.seconds_left > 0 {
            return None;
        }
        Some(self.revert())
    }

    /// Keep: what to write, and the question goes.
    pub fn keep(&mut self) -> Vec<(String, OutputSetting)> {
        self.pending.take().map(|p| p.outputs.into_iter().map(|(n, _, a)| (n, a)).collect()).unwrap_or_default()
    }

    /// Revert (pressed, or the countdown ran out): where they go back to.
    pub fn revert(&mut self) -> Vec<(String, OutputSetting)> {
        self.pending.take().map(|p| p.outputs.into_iter().map(|(n, b, _)| (n, b)).collect()).unwrap_or_default()
    }

    pub fn generation(&self) -> u64 {
        self.pending.as_ref().map_or(0, |p| p.generation)
    }

    /// `/display/confirm` for the page.
    pub fn json(&self) -> Value {
        match &self.pending {
            Some(p) => json!({"open": true, "name": p.names().join(", "), "seconds": p.seconds_left, "caption": format!("Reverting in {} s", p.seconds_left)}),
            None => json!({"open": false, "name": "", "seconds": 0, "caption": ""}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(scale: f64) -> OutputSetting {
        OutputSetting { mode: Some("2560x1440@144".into()), scale: Some(scale), ..Default::default() }
    }
    fn scale(s: f64) -> OutputSetting {
        OutputSetting { scale: Some(s), ..Default::default() }
    }

    #[test]
    fn an_unkept_scale_goes_back_after_the_countdown() {
        let mut c = Confirm::default();
        let Step::Apply { apply, persist } = c.change("DP-2", at(1.0), scale(2.0));
        assert_eq!((apply, persist), (vec![("DP-2".to_string(), at(2.0))], vec![]));
        let g = c.generation();
        for _ in 1..REVERT_AFTER {
            assert_eq!(c.tick(g), None);
        }
        assert_eq!(c.json()["seconds"], 1);
        assert_eq!(c.tick(g), Some(vec![("DP-2".into(), at(1.0))]));
        assert_eq!(c.json()["open"], false);
    }

    #[test]
    fn keep_writes_the_new_settings_and_stops_the_countdown() {
        let mut c = Confirm::default();
        c.change("DP-2", at(1.0), scale(1.5));
        let g = c.generation();
        assert_eq!(c.keep(), vec![("DP-2".into(), at(1.5))]);
        assert_eq!(c.tick(g), None, "a kept change never reverts");
    }

    #[test]
    fn a_second_change_restarts_the_countdown_and_reverts_to_the_start() {
        let mut c = Confirm::default();
        c.change("DP-2", at(1.0), scale(1.5));
        let first = c.generation();
        for _ in 0..10 {
            c.tick(first);
        }
        c.change("DP-2", at(1.5), scale(2.0));
        assert_eq!(c.tick(first), None, "the old countdown stopped");
        assert_eq!(c.json()["seconds"], REVERT_AFTER, "a fresh countdown");
        assert_eq!(c.revert(), vec![("DP-2".into(), at(1.0))]);
    }

    #[test]
    fn changing_another_output_keeps_the_first() {
        let mut c = Confirm::default();
        c.change("DP-2", at(1.0), scale(1.5));
        let other = OutputSetting { mode: Some("3840x2160@60".into()), scale: Some(1.0), ..Default::default() };
        let Step::Apply { persist, .. } = c.change("HDMI-A-3", other, scale(1.5));
        assert_eq!(persist, vec![("DP-2".into(), at(1.5))]);
        assert_eq!(c.revert().into_iter().map(|r| r.0).collect::<Vec<_>>(), vec!["HDMI-A-3".to_string()]);
    }

    #[test]
    fn an_arrangement_applies_and_reverts_as_one() {
        let mut c = Confirm::default();
        let moved = |x: i32| OutputSetting { position: Some((x, 0)), ..Default::default() };
        let Step::Apply { apply, .. } = c.change_many(vec![("DP-1".into(), moved(2560), moved(0)), ("HDMI-A-1".into(), moved(0), moved(2560))]);
        assert_eq!(apply.len(), 2);
        assert_eq!(c.json()["name"], "DP-1, HDMI-A-1");
        let back = c.revert();
        assert_eq!(back, vec![("DP-1".into(), moved(2560)), ("HDMI-A-1".into(), moved(0))]);
        assert_eq!(c.json()["open"], false, "the question goes with Revert");
    }

    /// #EDE-317: a rotation applies at once and turns back unless kept.
    #[test]
    fn an_unkept_rotation_goes_back() {
        let mut c = Confirm::default();
        let upright = OutputSetting { transform: Some("normal".into()), ..at(1.0) };
        let turned = OutputSetting { transform: Some("90".into()), ..Default::default() };
        let Step::Apply { apply, .. } = c.change("DP-2", upright.clone(), turned);
        assert_eq!(apply, vec![("DP-2".to_string(), OutputSetting { transform: Some("90".into()), ..at(1.0) })]);
        let g = c.generation();
        let mut back = None;
        for _ in 0..REVERT_AFTER {
            back = c.tick(g);
        }
        assert_eq!(back, Some(vec![("DP-2".into(), upright)]));
    }

    /// #AOS-22: a screen that was switched off comes back unless it is kept,
    /// with the others where they were.
    #[test]
    fn an_unkept_switch_goes_back() {
        let mut c = Confirm::default();
        let is = |x: i32, on: bool| OutputSetting { position: Some((x, 0)), enabled: Some(on), ..at(1.0) };
        let wanted = |x: i32, on: Option<bool>| OutputSetting { position: Some((x, 0)), enabled: on, ..Default::default() };
        let Step::Apply { apply, .. } = c.change_many(vec![("DP-1".into(), is(0, true), wanted(0, Some(false))), ("DP-2".into(), is(1920, true), wanted(1920, None))]);
        assert_eq!(apply, vec![("DP-1".to_string(), is(0, false)), ("DP-2".to_string(), is(1920, true))]);
        assert_eq!(c.revert(), vec![("DP-1".to_string(), is(0, true)), ("DP-2".to_string(), is(1920, true))]);
    }
}

//! #EXP-2939: the tray's CI row. The service tells what it does with CI in
//! one file per backend, and takes the row's switch the same way, so the
//! tray needs no login of its own.
//!
//! The switch is the device's CI teams (`ci.setRunnerTeams`): Off serves
//! none, so no new job comes and a running one finishes (the server lets the
//! teams' runs wait, `paused`); the teams are kept here for On. CI that was
//! turned off in the settings, or never on, has none kept: that is "Not set
//! up".

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use api::TrpcClient;
use runner_core::host::is_live;
use serde::{Deserialize, Serialize};

const DIR: &str = "ci";
/// How often the device's row is read.
const LOOK: Duration = Duration::from_secs(5);
/// A switch's write is in the row by then.
const SETTLED: Duration = Duration::from_secs(60);

/// What the row is about, from the synced rows.
pub struct Teams {
    /// Whose CI this device runs.
    pub served: Vec<String>,
    /// Every team its person is in.
    pub member: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    pid: u32,
    /// How many teams' CI runs here.
    teams: usize,
    /// Turned off with the switch.
    off: bool,
    jobs: usize,
}

/// `<machine dir>/ci/<backend>.<what>`.
fn file(machine_dir: &Path, backend: &str, what: &str) -> PathBuf {
    machine_dir.join(DIR).join(format!("{backend}.{what}"))
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(path))?;
    // Its own beside each file: the tray and the service both write here.
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, text)?;
    std::fs::rename(&part, path)
}

// ---------------------------------------------------------------------------
// The service's side
// ---------------------------------------------------------------------------

pub struct CiSwitch {
    said: PathBuf,
    want: PathBuf,
    kept: PathBuf,
    now: Said,
    looked: Option<Instant>,
    /// The last press that asked for something, and when.
    switched: Option<(bool, Instant)>,
}

impl CiSwitch {
    pub fn new(machine_dir: &Path, backend: &str) -> Self {
        let want = file(machine_dir, backend, "want");
        // A press nobody took in time is no longer meant.
        let _ = std::fs::remove_file(&want);
        Self { said: file(machine_dir, backend, "json"), want, kept: file(machine_dir, backend, "teams"), now: Said::default(), looked: None, switched: None }
    }

    /// Every second: takes a press, tells what changed.
    pub fn look(&mut self, trpc: &Arc<TrpcClient>, device_id: &str, jobs: usize, teams: impl FnOnce() -> Option<Teams>) {
        let want = std::fs::read_to_string(&self.want).ok();
        if want.is_none() && self.looked.is_some_and(|at| at.elapsed() < LOOK) {
            let now = Said { jobs, ..self.now.clone() };
            return self.tell(now);
        }
        let Some(teams) = teams() else { return };
        self.looked = Some(Instant::now());
        if let Some(want) = want {
            let _ = std::fs::remove_file(&self.want);
            if let Some(next) = self.switch(want.trim() == "on", &teams) {
                let (trpc, device_id) = (trpc.clone(), device_id.to_string());
                let written = std::thread::Builder::new().name("ci-switch".into()).spawn(move || {
                    // Off = paused (#EXP-2942): the teams' runs wait for On.
                    let sent = if next.is_empty() { api::ci::pause_runner_teams(&trpc, &device_id) } else { api::ci::set_runner_teams(&trpc, &device_id, &next) };
                    match sent {
                        Ok(()) => log::info!("the tray's CI switch: this computer runs CI for {} teams", next.len()),
                        Err(err) => log::warn!("the tray's CI switch: {err}"),
                    }
                });
                if let Err(err) = written {
                    log::warn!("the tray's CI switch: {err}");
                }
            }
        }
        let now = Said { pid: std::process::id(), teams: teams.served.len(), off: self.off(&teams), jobs };
        self.tell(now);
    }

    /// Turned off with the switch, and there is a team to come back to.
    fn off(&self, teams: &Teams) -> bool {
        if teams.served.is_empty() {
            return !self.kept_teams(teams).is_empty();
        }
        // On again, here or in the settings. Only an Off the row doesn't
        // show yet still needs them.
        if !self.asked(false) {
            let _ = std::fs::remove_file(&self.kept);
        }
        false
    }

    /// Whether the last press asked for `on` just now: the row may not show
    /// it yet.
    fn asked(&self, on: bool) -> bool {
        self.switched.is_some_and(|(last, at)| last == on && at.elapsed() < SETTLED)
    }

    /// The teams to serve from now on; `None` = it is so already.
    fn switch(&mut self, on: bool, teams: &Teams) -> Option<Vec<String>> {
        // Not so for long, if the press before this one asked for the other.
        if on != teams.served.is_empty() && !self.asked(!on) {
            return None;
        }
        let next = if on {
            let kept = self.kept_teams(teams);
            if kept.is_empty() {
                return None;
            }
            kept
        } else if teams.served.is_empty() {
            // The On before it isn't in the row yet: they are kept already.
            Vec::new()
        } else {
            if let Err(err) = write(&self.kept, &teams.served.join("\n")) {
                log::warn!("the tray's CI switch: {}: {err}", self.kept.display());
                return None;
            }
            Vec::new()
        };
        self.switched = Some((on, Instant::now()));
        Some(next)
    }

    /// The kept teams the person is still in.
    fn kept_teams(&self, teams: &Teams) -> Vec<String> {
        let kept = std::fs::read_to_string(&self.kept).unwrap_or_default();
        kept.lines().filter(|team| teams.member.iter().any(|member| member == team)).map(str::to_string).collect()
    }

    fn tell(&mut self, now: Said) {
        if now == self.now {
            return;
        }
        match write(&self.said, &serde_json::to_string(&now).unwrap_or_default()) {
            Ok(()) => self.now = now,
            Err(err) => log::warn!("{}: {err}", self.said.display()),
        }
    }
}

// ---------------------------------------------------------------------------
// The tray's side
// ---------------------------------------------------------------------------

/// CI on this computer, all accounts together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ci {
    pub on: bool,
    /// Turned off with the switch: it can come back.
    pub off: bool,
    pub jobs: usize,
    /// A service is there to run them.
    pub running: bool,
}

/// `None` = no account of Exponential's runs here (yet).
pub fn ci(machine_dir: &Path) -> Option<Ci> {
    ci_by(machine_dir, is_live)
}

fn all_said(machine_dir: &Path) -> Vec<(String, Said)> {
    let files = std::fs::read_dir(machine_dir.join(DIR)).into_iter().flatten().flatten();
    files
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            Some((name.strip_suffix(".json")?.to_string(), serde_json::from_slice(&std::fs::read(file.path()).ok()?).ok()?))
        })
        .collect()
}

fn ci_by(machine_dir: &Path, live: impl Fn(u32) -> bool) -> Option<Ci> {
    let said = all_said(machine_dir);
    if said.is_empty() {
        return None;
    }
    let mut ci = Ci::default();
    for (_, said) in said {
        ci.on |= said.teams > 0;
        ci.off |= said.off;
        // One a killed worker left behind runs nothing.
        if live(said.pid) {
            ci.running = true;
            ci.jobs += said.jobs;
        }
    }
    Some(ci)
}

/// The row's switch: every account that has CI here follows it.
pub fn set(machine_dir: &Path, on: bool) -> std::io::Result<()> {
    for (backend, _) in all_said(machine_dir).iter().filter(|(_, said)| said.off || said.teams > 0) {
        write(&file(machine_dir, backend, "want"), if on { "on" } else { "off" })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ci-switch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn teams(served: &[&str], member: &[&str]) -> Teams {
        let owned = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
        Teams { served: owned(served), member: owned(member) }
    }

    #[test]
    fn off_keeps_the_teams_for_on() {
        let dir = dir("keeps");
        let mut switch = CiSwitch::new(&dir, "main");
        assert_eq!(switch.switch(true, &teams(&[], &["a"])), None, "never set up: nothing to turn on");
        assert_eq!(switch.switch(false, &teams(&["a", "b"], &["a", "b", "c"])), Some(vec![]));
        assert_eq!(switch.switch(false, &teams(&[], &["a"])), None, "off already");
        // The person left team b meanwhile; c was never served.
        assert_eq!(switch.switch(true, &teams(&[], &["a", "c"])), Some(vec!["a".to_string()]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_press_before_the_row_follows_counts() {
        let dir = dir("quick");
        let mut switch = CiSwitch::new(&dir, "main");
        let (on, off) = (teams(&["a"], &["a"]), teams(&[], &["a"]));
        assert_eq!(switch.switch(false, &on), Some(vec![]));
        assert!(!switch.off(&on), "the row still shows it on");
        assert_eq!(switch.switch(true, &on), Some(vec!["a".to_string()]), "Off is on its way: On takes it back");
        assert_eq!(switch.switch(false, &off), Some(vec![]), "and the other way round");
        assert!(switch.off(&off));
        assert_eq!(switch.switch(true, &off), Some(vec!["a".to_string()]), "the teams are still there");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn off_is_only_what_the_switch_can_turn_on_again() {
        let dir = dir("off");
        let mut switch = CiSwitch::new(&dir, "main");
        switch.switch(false, &teams(&["a"], &["a"]));
        assert!(switch.off(&teams(&[], &["a"])));
        assert!(!switch.off(&teams(&[], &["c"])), "the person left its only team");
        switch.switch(true, &teams(&[], &["a"]));
        assert!(!switch.off(&teams(&["a"], &["a"])), "on again");
        assert!(!switch.off(&teams(&[], &["a"])), "then off in the settings: not set up");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_tray_reads_what_every_account_says_and_a_dead_one_runs_nothing() {
        let dir = dir("reads");
        assert_eq!(ci_by(&dir, |_| true), None);
        let mut switch = CiSwitch::new(&dir, "main");
        switch.tell(Said { pid: 1, teams: 2, off: false, jobs: 3 });
        CiSwitch::new(&dir, "other").tell(Said { pid: 2, teams: 0, off: false, jobs: 1 });
        assert_eq!(ci_by(&dir, |_| true), Some(Ci { on: true, off: false, jobs: 4, running: true }));
        assert_eq!(ci_by(&dir, |pid| pid == 2), Some(Ci { on: true, off: false, jobs: 1, running: true }));
        assert_eq!(ci_by(&dir, |_| false), Some(Ci { on: true, off: false, jobs: 0, running: false }));
        // Only the account that has CI hears the switch.
        set(&dir, false).unwrap();
        assert_eq!(std::fs::read_to_string(&switch.want).unwrap(), "off");
        assert!(!file(&dir, "other", "want").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

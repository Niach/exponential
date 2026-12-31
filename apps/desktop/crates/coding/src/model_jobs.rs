//! #AOS-4: this computer's copy of the ONE model per job
//! (`fixtures/model-jobs.json`), `{data}/models.json`. Whatever draws,
//! drives or falls back reads only this file, so it works with no account.
//!
//! ```json
//! { "jobs": {…}, "converted": ["settings", "genui"], "account": "…", "syncedAt": "…", "pending": ["interface"] }
//! ```
//!
//! `pending` = the picks made here that the person's row doesn't have yet;
//! `account` + `syncedAt` = whose row was last taken over, at which stamp
//! (compared for equality only). The desktop app and the background service
//! share the file: every write is one locked read-modify-write.

use std::path::{Path, PathBuf};

use api::model_jobs::{Pushed, StoredModelJobs};
use domain::model_jobs::{from_legacy, Legacy, ModelJob, ModelJobs, ModelPick};
use serde::{Deserialize, Serialize};

use crate::agent::CodingAgent;
use crate::settings::Settings;

pub const FILE: &str = "models.json";

/// Whose old values a computer converted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `settings.json` (the desktop app and the CLI).
    Settings,
    /// The ARC's `genui.json`.
    Genui,
}

impl Source {
    fn id(self) -> &'static str {
        match self {
            Source::Settings => "settings",
            Source::Genui => "genui",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Held {
    jobs: ModelJobs,
    converted: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    synced_at: Option<String>,
    pending: Vec<ModelJob>,
}

impl Held {
    /// The pending picks alone.
    fn unsent(&self) -> ModelJobs {
        let mut jobs = ModelJobs::default();
        for job in &self.pending {
            jobs.set(*job, self.jobs.get(*job).cloned());
        }
        jobs
    }

    fn put(&mut self, job: ModelJob, pick: ModelPick) {
        self.jobs.set(job, Some(pick));
        if !self.pending.contains(&job) {
            self.pending.push(job);
        }
    }

    /// Take the row over: it wins for every job it has; a pending pick for
    /// one it hasn't stays, and stays pending.
    fn adopt(&mut self, row: &StoredModelJobs) {
        let mine = self.unsent();
        self.jobs = row.jobs.clone();
        self.synced_at = Some(row.updated_at.clone());
        self.pending.clear();
        for job in ModelJob::ALL {
            if let (None, Some(pick)) = (row.jobs.get(job), mine.get(job)) {
                self.put(job, pick.clone());
            }
        }
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn read(dir: &Path) -> Held {
    std::fs::read_to_string(path(dir)).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
}

/// One locked read-modify-write; written only when something changed.
fn change<T>(dir: &Path, edit: impl FnOnce(&mut Held) -> T) -> std::io::Result<T> {
    std::fs::create_dir_all(dir)?;
    let _guard = api::settings_lock::locked_at(&dir.join(format!("{FILE}.lock")));
    let before = read(dir);
    let mut copy = before.clone();
    let out = edit(&mut copy);
    if copy != before {
        let mut text = serde_json::to_string_pretty(&copy).expect("models.json renders");
        text.push('\n');
        api::atomic_file::write_atomic(&path(dir), &text)?;
    }
    Ok(out)
}

/// The picks this computer runs on.
pub fn load(dir: &Path) -> ModelJobs {
    read(dir).jobs
}

/// [`load`], the old `settings.json` converted first.
pub fn current(dir: &Path) -> ModelJobs {
    if let Err(err) = convert_settings(dir) {
        log::warn!("model jobs: converting settings.json: {err}");
    }
    load(dir)
}

/// The model Computer use's subagent runs on (always an account's).
pub fn computer_use(dir: &Path) -> String {
    match current(dir).pick(ModelJob::ComputerUse) {
        ModelPick::Account { model, .. } => model,
        ModelPick::Off | ModelPick::Local { .. } => crate::settings::DEFAULT_COMPUTER_USE_MODEL.to_string(),
    }
}

/// A pick made on this computer; the next beat hands it up.
pub fn set(dir: &Path, job: ModelJob, pick: ModelPick) -> std::io::Result<()> {
    change(dir, |copy| copy.put(job, pick))
}

/// Convert `source`'s old values, once: they fill the jobs without a pick.
/// `profile` = the Claude login they ran on, `None` = the one last used here.
/// Only in the computer's main folder: a second account's own began as a
/// copy of the main one's settings, which are no choice of that account.
/// Where the interface has a pick already, the old model isn't taken over,
/// and its default fallback isn't either.
pub fn convert(dir: &Path, source: Source, old: &Legacy, profile: Option<&str>) -> std::io::Result<()> {
    if runner_core::backends::machine_dir(dir) != dir || read(dir).converted.iter().any(|done| done == source.id()) {
        return Ok(());
    }
    let mut old = old.clone();
    if load(dir).interface.is_some() {
        old.genui_model = None;
    }
    let picks = from_legacy(&old, claude_email(dir, profile).as_deref());
    change(dir, |copy| {
        if copy.converted.iter().any(|done| done == source.id()) {
            return;
        }
        copy.converted.push(source.id().to_string());
        for job in ModelJob::ALL {
            if let (None, Some(pick)) = (copy.jobs.get(job), picks.get(job)) {
                copy.put(job, pick.clone());
            }
        }
    })
}

/// [`convert`] of `{dir}/settings.json`.
pub fn convert_settings(dir: &Path) -> std::io::Result<()> {
    let settings = Settings::load(&Settings::default_path(dir));
    let old = Legacy {
        computer_use_model: Some(settings.computer_use_model),
        genui_model: settings.genui_model,
        genui_fallback: settings.genui_fallback,
    };
    convert(dir, Source::Settings, &old, None)
}

fn claude_email(dir: &Path, profile: Option<&str>) -> Option<String> {
    let last_used = || crate::agent_profiles::active_profile(dir, CodingAgent::Claude);
    let profile = profile.map(str::to_string).or_else(last_used)?;
    crate::agent_profiles::known_email(dir, CodingAgent::Claude, &profile)
}

/// Whose row the copy was last taken from.
pub fn owner(dir: &Path) -> Option<String> {
    read(dir).account
}

/// What a computer hands up: its pending picks on the stamp it knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    pub jobs: ModelJobs,
    pub expected: Option<String>,
}

/// `account`'s row as a beat brought it (`None` = there is no row): taken
/// over when it moved. Returns what is left to hand up.
pub fn observe(dir: &Path, account: &str, row: Option<&StoredModelJobs>) -> std::io::Result<Option<Push>> {
    change(dir, |copy| {
        if copy.account.as_deref().is_some_and(|known| known != account) {
            // Another person's picks are never handed to this one's row.
            copy.pending.clear();
            copy.synced_at = None;
        }
        copy.account = Some(account.to_string());
        match row {
            Some(row) if copy.synced_at.as_deref() != Some(&row.updated_at) => copy.adopt(row),
            Some(_) => {}
            None => copy.synced_at = None,
        }
        (!copy.pending.is_empty()).then(|| Push { jobs: copy.unsent(), expected: copy.synced_at.clone() })
    })
}

/// The answer to `push`. Returns what is left to hand up after a conflict.
pub fn answered(dir: &Path, account: &str, push: &Push, answer: &Pushed) -> std::io::Result<Option<Push>> {
    if answer.conflict {
        return observe(dir, account, answer.current.as_ref());
    }
    let Some(row) = &answer.current else { return Ok(None) };
    change(dir, |copy| {
        if copy.account.as_deref() == Some(account) {
            // A pick made while the push was on its way stays pending.
            let later: Vec<_> = copy
                .pending
                .iter()
                .filter(|job| copy.jobs.get(**job) != push.jobs.get(**job))
                .filter_map(|job| Some((*job, copy.jobs.get(*job)?.clone())))
                .collect();
            copy.pending.clear();
            copy.adopt(row);
            for (job, pick) in later {
                copy.put(job, pick);
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Dir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    fn dir(tag: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("exp-model-jobs-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn jobs(value: serde_json::Value) -> ModelJobs {
        domain::model_jobs::clamp(&value)
    }

    fn row(value: serde_json::Value, stamp: &str) -> StoredModelJobs {
        StoredModelJobs { jobs: jobs(value), updated_at: stamp.to_string() }
    }

    fn off() -> serde_json::Value {
        json!({ "kind": "off" })
    }

    fn claude(model: &str) -> serde_json::Value {
        json!({ "kind": "account", "agent": "claude", "model": model })
    }

    fn arc_never_written() -> Legacy {
        Legacy { genui_model: Some("local".into()), genui_fallback: Some("haiku".into()), computer_use_model: None }
    }

    #[test]
    fn an_untouched_computer_converts_to_nothing_and_hands_nothing_up() {
        let dir = dir("untouched");
        convert_settings(&dir).unwrap();
        assert_eq!(load(&dir), ModelJobs::default());
        assert_eq!(observe(&dir, "a", None).unwrap(), None);
    }

    /// The app converted first and found nothing: the ARC still draws.
    #[test]
    fn an_arc_after_an_untouched_app_keeps_what_it_drew_with() {
        let dir = dir("arc");
        convert_settings(&dir).unwrap();
        convert(&dir, Source::Genui, &arc_never_written(), None).unwrap();
        let want = jobs(json!({ "interface": { "kind": "local", "id": "qwen3.5-4b" }, "fallback": claude("haiku") }));
        assert_eq!(load(&dir), want);
        let push = observe(&dir, "a", None).unwrap().unwrap();
        assert_eq!((push.jobs, push.expected), (want, None));
    }

    #[test]
    fn the_app_s_choice_wins_over_the_arc_s_and_nothing_converts_twice() {
        let dir = dir("once");
        std::fs::write(dir.join("settings.json"), r#"{"computerUseModel":"opus","genuiModel":"opus","genuiFallback":"off"}"#).unwrap();
        convert_settings(&dir).unwrap();
        convert(&dir, Source::Genui, &arc_never_written(), None).unwrap();
        let want = jobs(json!({ "interface": claude("opus"), "computerUse": claude("opus"), "fallback": off() }));
        assert_eq!(load(&dir), want);
        std::fs::write(dir.join("settings.json"), r#"{"computerUseModel":"fable"}"#).unwrap();
        convert_settings(&dir).unwrap();
        assert_eq!(load(&dir), want);
    }

    /// The app's chosen model has no fallback of its own; the ARC's default
    /// one is no pick either.
    #[test]
    fn an_app_s_interface_model_takes_no_default_fallback_from_the_arc() {
        let dir = dir("no-fallback");
        std::fs::write(dir.join("settings.json"), r#"{"genuiModel":"opus"}"#).unwrap();
        convert_settings(&dir).unwrap();
        convert(&dir, Source::Genui, &arc_never_written(), None).unwrap();
        assert_eq!(load(&dir), jobs(json!({ "interface": claude("opus") })));
    }

    #[test]
    fn the_row_wins_where_it_has_a_pick_and_the_rest_is_handed_up() {
        let dir = dir("row");
        convert(&dir, Source::Genui, &arc_never_written(), None).unwrap();
        let push = observe(&dir, "a", Some(&row(json!({ "fallback": off() }), "1"))).unwrap().unwrap();
        assert_eq!(push.jobs, jobs(json!({ "interface": { "kind": "local", "id": "qwen3.5-4b" } })));
        assert_eq!(push.expected.as_deref(), Some("1"));
        assert_eq!(load(&dir).fallback, Some(ModelPick::Off));
        let now = row(json!({ "interface": { "kind": "local", "id": "qwen3.5-4b" }, "fallback": off() }), "2");
        assert_eq!(answered(&dir, "a", &push, &Pushed { conflict: false, current: Some(now.clone()) }).unwrap(), None);
        assert_eq!(load(&dir), now.jobs);
        assert_eq!(observe(&dir, "a", Some(&now)).unwrap(), None);
    }

    #[test]
    fn a_conflict_takes_the_row_over() {
        let dir = dir("conflict");
        assert_eq!(observe(&dir, "a", Some(&row(json!({ "interface": off() }), "1"))).unwrap(), None);
        set(&dir, ModelJob::Interface, serde_json::from_value(claude("opus")).unwrap()).unwrap();
        let push = observe(&dir, "a", Some(&row(json!({ "interface": off() }), "1"))).unwrap().unwrap();
        assert_eq!(push.jobs, jobs(json!({ "interface": claude("opus") })));
        let moved = Pushed { conflict: true, current: Some(row(json!({ "interface": claude("fable") }), "2")) };
        assert_eq!(answered(&dir, "a", &push, &moved).unwrap(), None);
        assert_eq!(load(&dir), jobs(json!({ "interface": claude("fable") })));
    }

    #[test]
    fn a_pick_made_during_the_push_is_kept_and_handed_up_next() {
        let dir = dir("during");
        set(&dir, ModelJob::Interface, serde_json::from_value(claude("opus")).unwrap()).unwrap();
        let push = observe(&dir, "a", None).unwrap().unwrap();
        set(&dir, ModelJob::Interface, ModelPick::Off).unwrap();
        let sent = row(json!({ "interface": claude("opus") }), "1");
        answered(&dir, "a", &push, &Pushed { conflict: false, current: Some(sent.clone()) }).unwrap();
        assert_eq!(load(&dir).interface, Some(ModelPick::Off));
        let next = observe(&dir, "a", Some(&sent)).unwrap().unwrap();
        assert_eq!((next.jobs, next.expected.as_deref()), (jobs(json!({ "interface": off() })), Some("1")));
    }

    #[test]
    fn another_person_s_row_never_gets_the_last_one_s_picks() {
        let dir = dir("person");
        set(&dir, ModelJob::Interface, ModelPick::Off).unwrap();
        assert!(observe(&dir, "a", None).unwrap().is_some());
        assert_eq!(observe(&dir, "b", None).unwrap(), None);
        assert_eq!(load(&dir).interface, Some(ModelPick::Off), "the computer keeps working as it did");
        assert_eq!(owner(&dir).as_deref(), Some("b"));
        // The same stamp of another person's row is another row.
        observe(&dir, "a", Some(&row(json!({ "interface": claude("opus") }), "1"))).unwrap();
        observe(&dir, "b", Some(&row(json!({ "fallback": off() }), "1"))).unwrap();
        assert_eq!(load(&dir), jobs(json!({ "fallback": off() })));
    }

    #[test]
    fn a_damaged_file_reads_as_nothing_picked() {
        let dir = dir("damaged");
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(load(&dir), ModelJobs::default());
        set(&dir, ModelJob::Fallback, ModelPick::Off).unwrap();
        assert_eq!(load(&dir).fallback, Some(ModelPick::Off));
    }
}

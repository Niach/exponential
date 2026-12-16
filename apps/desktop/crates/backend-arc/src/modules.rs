//! The ARC modules this endpoint provides (#ARC-6 "Tools"): what the ARC's
//! glance screens show (`glance {g: tasks|ci}`, #ARC-3 amendments 5) and
//! what the agent edits through the MCP tools ([`crate::tools`]).
//!
//! - **tasks**: the local default provider (arc-core `Module::Tasks`,
//!   `Provider::Local`): a JSON list in the backend's dir. #ARC-7 may put
//!   another provider behind the same tools.
//! - **ci**: the latest CI runs, as the agent reports them (`ci_report`,
//!   from ecode or any CI it reads); kept in memory and on disk.

use std::path::PathBuf;

use arc_proto::sealed::{GlanceItem, MAX_GLANCE_ITEMS, MAX_GLANCE_TEXT};
use serde::{Deserialize, Serialize};

/// One task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    /// `todo` | `doing` | `done`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
}

/// One CI run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiRun {
    pub title: String,
    /// `running` | `passed` | `failed`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
}

pub const TASK_STATES: [&str; 3] = ["todo", "doing", "done"];
pub const CI_STATES: [&str; 3] = ["running", "passed", "failed"];

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    tasks: Vec<Task>,
    #[serde(default)]
    ci: Vec<CiRun>,
    #[serde(default)]
    next: u64,
}

/// The modules' state.
pub struct Modules {
    file: Option<PathBuf>,
    s: Stored,
}

/// Cuts `s` to `max` bytes on a character boundary.
pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn item(title: &str, state: &str, meta: Option<&str>) -> GlanceItem {
    GlanceItem {
        title: clip(title, MAX_GLANCE_TEXT),
        state: state.to_string(),
        meta: meta.map(|m| clip(m, MAX_GLANCE_TEXT)),
    }
}

impl Modules {
    pub fn new(file: Option<PathBuf>) -> Self {
        let s = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Modules { file, s }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let tmp = file.with_extension("tmp");
        let r = serde_json::to_vec_pretty(&self.s)
            .map_err(std::io::Error::other)
            .and_then(|b| std::fs::write(&tmp, b))
            .and_then(|_| std::fs::rename(&tmp, file));
        if let Err(e) = r {
            log::warn!("arc: save modules to {}: {e}", file.display());
        }
    }

    pub fn tasks(&self) -> &[Task] {
        &self.s.tasks
    }

    pub fn add_task(&mut self, title: &str, state: Option<&str>, meta: Option<&str>) -> Result<Task, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("title is empty".into());
        }
        let state = state.unwrap_or("todo");
        if !TASK_STATES.contains(&state) {
            return Err(format!("state must be one of {TASK_STATES:?}"));
        }
        self.s.next += 1;
        let task = Task {
            id: format!("t{}", self.s.next),
            title: title.into(),
            state: state.into(),
            meta: meta.map(str::to_string),
        };
        self.s.tasks.push(task.clone());
        self.save();
        Ok(task)
    }

    /// Changes a task's title, state or meta; `remove` deletes it.
    pub fn update_task(
        &mut self,
        id: &str,
        title: Option<&str>,
        state: Option<&str>,
        meta: Option<&str>,
        remove: bool,
    ) -> Result<Option<Task>, String> {
        let at = self
            .s
            .tasks
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| format!("no task {id}"))?;
        if remove {
            self.s.tasks.remove(at);
            self.save();
            return Ok(None);
        }
        if let Some(state) = state {
            if !TASK_STATES.contains(&state) {
                return Err(format!("state must be one of {TASK_STATES:?}"));
            }
        }
        let t = &mut self.s.tasks[at];
        if let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) {
            t.title = title.into();
        }
        if let Some(state) = state {
            t.state = state.into();
        }
        if let Some(meta) = meta {
            t.meta = (!meta.is_empty()).then(|| meta.to_string());
        }
        let t = t.clone();
        self.save();
        Ok(Some(t))
    }

    /// The CI runs, newest first, replacing the previous report.
    pub fn report_ci(&mut self, runs: Vec<CiRun>) -> Result<(), String> {
        if let Some(bad) = runs.iter().find(|r| !CI_STATES.contains(&r.state.as_str())) {
            return Err(format!("state `{}` must be one of {CI_STATES:?}", bad.state));
        }
        self.s.ci = runs;
        self.save();
        Ok(())
    }

    /// `glance {g: tasks}`: doing, then todo, then done; at most 8.
    pub fn tasks_glance(&self) -> Vec<GlanceItem> {
        let mut items: Vec<&Task> = self.s.tasks.iter().collect();
        items.sort_by_key(|t| order(&t.state));
        items
            .into_iter()
            .take(MAX_GLANCE_ITEMS)
            .map(|t| item(&t.title, &t.state, t.meta.as_deref()))
            .collect()
    }

    /// `glance {g: ci}`: the newest 8.
    pub fn ci_glance(&self) -> Vec<GlanceItem> {
        self.s
            .ci
            .iter()
            .take(MAX_GLANCE_ITEMS)
            .map(|r| item(&r.title, &r.state, r.meta.as_deref()))
            .collect()
    }
}

fn order(state: &str) -> usize {
    match state {
        "doing" => 0,
        "todo" => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_and_glances() {
        let mut m = Modules::new(None);
        let a = m.add_task("Write the arcd docs", None, None).unwrap();
        let b = m.add_task("Ship ARC-6", Some("doing"), Some("PR")).unwrap();
        m.add_task(&"x".repeat(300), Some("done"), None).unwrap();
        assert!(m.add_task(" ", None, None).is_err());
        assert!(m.add_task("y", Some("blocked"), None).is_err());
        let g = m.tasks_glance();
        assert_eq!(g[0].title, "Ship ARC-6");
        assert_eq!(g[1].title, a.title);
        assert_eq!(g[2].title.len(), MAX_GLANCE_TEXT);
        m.update_task(&b.id, None, Some("done"), None, false).unwrap();
        assert_eq!(m.tasks_glance()[0].title, a.title);
        m.update_task(&a.id, None, None, None, true).unwrap();
        assert_eq!(m.tasks().len(), 2);
        for i in 0..10 {
            m.add_task(&format!("t{i}"), None, None).unwrap();
        }
        assert_eq!(m.tasks_glance().len(), MAX_GLANCE_ITEMS);
        m.report_ci(vec![CiRun {
            title: "main".into(),
            state: "passed".into(),
            meta: None,
        }])
        .unwrap();
        assert!(m
            .report_ci(vec![CiRun {
                title: "x".into(),
                state: "ok".into(),
                meta: None
            }])
            .is_err());
        assert_eq!(m.ci_glance()[0].state, "passed");
    }
}

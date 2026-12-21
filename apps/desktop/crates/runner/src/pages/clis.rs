//! #AOS-1: `settings:coding-clis`, the agents on this computer: one Section
//! per connection (Claude Code, Codex) with its logins (the CLI's own,
//! linked in place, and the ones added here), then its model, effort and,
//! for Claude Code, the program path. ONE builder for the Settings page and
//! the setup's Agent step (#AOS-2), which shows the same document; a later
//! connection (Exponential, Dots, an ARC) is one more Section.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use api::bus::DocEvent;
use coding::{choices, CodingAgent};
use domain::agent_accounts::{self as accounts, Health};
use serde_json::{json, Value};

use super::{edit_settings, options, picked, Page, Shared};

pub const KEY: &str = "settings:coding-clis";
pub const SURFACE: &str = "settings-agents";

/// How long a CLI's installed check holds (it spawns `--version`).
const CHECK_EVERY: Duration = Duration::from_secs(60);

pub struct Clis {
    dir: PathBuf,
    installed: Arc<Mutex<Installed>>,
}

/// The CLIs' installed checks: the last result and when it was taken
/// (`None` = due), and whether a check runs now.
#[derive(Default)]
struct Installed {
    known: Option<Vec<bool>>,
    at: Option<Instant>,
    checking: bool,
}

impl Clis {
    pub fn new(dir: &Path) -> Clis {
        Clis { dir: dir.to_path_buf(), installed: Arc::default() }
    }

    /// Its CLIs' installed checks given (a demo, a test): never spawned.
    pub fn with_installed(self, installed: Vec<bool>) -> Clis {
        *self.installed.lock().expect("installed") = Installed { known: Some(installed), at: Some(Instant::now() + Duration::from_secs(365 * 24 * 3600)), checking: false };
        self
    }

    /// The last checks; a due one runs on a thread of its own (it spawns
    /// each CLI's `--version`), never on the host loop that builds the
    /// page: its result lands with the next refresh. Before the first, a
    /// CLI counts as installed ("Not signed in").
    fn installed(&mut self) -> Vec<bool> {
        let Ok(mut state) = self.installed.lock() else { return vec![true; CodingAgent::ALL.len()] };
        let due = state.at.is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        if due && !state.checking {
            state.checking = true;
            let (dir, shared) = (self.dir.clone(), Arc::clone(&self.installed));
            let spawned = std::thread::Builder::new().name("pages-cli-check".into()).spawn(move || {
                let path_env = eagent::spawn::login_path();
                let settings = coding::Settings::load(&coding::Settings::default_path(&dir));
                let installed: Vec<bool> = CodingAgent::ALL
                    .into_iter()
                    .map(|agent| eagent::detect::check_tool(eagent::detect::Tool::for_agent(agent), &settings.resolved_path_for(agent), &path_env).ok)
                    .collect();
                if let Ok(mut state) = shared.lock() {
                    *state = Installed { known: Some(installed), at: Some(Instant::now()), checking: false };
                }
            });
            if spawned.is_err() {
                state.checking = false;
            }
        }
        state.known.clone().unwrap_or_else(|| vec![true; CodingAgent::ALL.len()])
    }
}

/// The wire key of an agent's data (`/claude`, `/codex`).
fn slot(agent: CodingAgent) -> &'static str {
    agent.id()
}

/// Its logins as the Section's rows bind them.
fn logins(dir: &Path, agent: CodingAgent) -> Vec<Value> {
    let store = coding::agent_profiles::store(dir);
    store
        .usage(agent)
        .into_iter()
        .map(|login| {
            let health = Health::parse(login.health.as_str());
            let status = accounts::status(health, false);
            let linked = coding::agent_profiles::is_linked(dir, agent, &login.profile_id);
            let label = Some(login.name.trim()).filter(|name| !name.is_empty()).map(str::to_string).unwrap_or_else(|| agent.label().to_string());
            json!({
                "key": login.profile_id,
                "label": label,
                "status": status.map(|status| status.text()).unwrap_or_default(),
                "linked": linked,
            })
        })
        .collect()
}

impl Page for Clis {
    fn surface(&self) -> &'static str {
        SURFACE
    }

    fn build(&mut self, _shared: &Shared) -> (Value, Value) {
        let settings = coding::Settings::load(&coding::Settings::default_path(&self.dir));
        let installed = self.installed();
        let mut data = serde_json::Map::new();
        let mut sections = Vec::new();
        for (agent, installed) in CodingAgent::ALL.into_iter().zip(installed) {
            let logins = logins(&self.dir, agent);
            let (model, effort) = match agent {
                CodingAgent::Claude => (&settings.claude_model, &settings.claude_effort),
                CodingAgent::Codex => (&settings.codex_model, &settings.codex_effort),
            };
            // What the Section says when it has no login row to show.
            let empty = match installed {
                false => "Not installed",
                true => "Not signed in",
            };
            data.insert(
                slot(agent).into(),
                json!({
                    "logins": logins,
                    "hasLogins": !logins.is_empty(),
                    "empty": empty,
                    "noLogins": logins.is_empty(),
                    "model": model,
                    "effort": effort,
                    "models": options(choices::model_choices_for(agent)),
                    "efforts": options(choices::effort_choices_for(agent)),
                    "path": settings.claude_path,
                    "pathPlaceholder": coding::settings::DEFAULT_CLAUDE_PATH,
                }),
            );
            sections.push(section(agent));
        }
        let root = json!({"id": "agents", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 16, "width": "100%", "minWidth": 0}, "children": sections});
        (root, Value::Object(data))
    }

    fn event(&mut self, event: DocEvent, _shared: &Shared) -> Result<(), String> {
        if let DocEvent::Input { name, value, commit, .. } = &event {
            if name != "cliPath" || !commit {
                return Ok(());
            }
            let path = value.as_str().map(str::trim).filter(|path| !path.is_empty()).unwrap_or(coding::settings::DEFAULT_CLAUDE_PATH).to_string();
            if let Ok(mut state) = self.installed.lock() {
                state.at = None;
            }
            return edit_settings(&self.dir, |settings| settings.claude_path = path);
        }
        let Some(("pick", context, value)) = picked(&event) else { return Ok(()) };
        let Some(value) = value.as_str().map(str::to_string) else { return Ok(()) };
        let field = context.get("field").and_then(Value::as_str).unwrap_or_default().to_string();
        let allowed = |agent: CodingAgent, list: fn(CodingAgent) -> &'static [(&'static str, &'static str)]| list(agent).iter().any(|(_, choice)| *choice == value);
        let ok = match field.as_str() {
            "claudeModel" => allowed(CodingAgent::Claude, choices::model_choices_for),
            "claudeEffort" => allowed(CodingAgent::Claude, choices::effort_choices_for),
            "codexModel" => allowed(CodingAgent::Codex, choices::model_choices_for),
            "codexEffort" => allowed(CodingAgent::Codex, choices::effort_choices_for),
            _ => false,
        };
        if !ok {
            return Ok(());
        }
        edit_settings(&self.dir, |settings| match field.as_str() {
            "claudeModel" => settings.claude_model = value,
            "claudeEffort" => settings.claude_effort = value,
            "codexModel" => settings.codex_model = value,
            _ => settings.codex_effort = value,
        })
    }
}

/// One connection's Section.
fn section(agent: CodingAgent) -> Value {
    let id = slot(agent);
    let at = |path: &str| json!({"@path": format!("/{id}/{path}")});
    let field = |what: &str| format!("{id}{what}");
    let select = |what: &str, label: &str, value: &str, list: &str| {
        json!({"id": format!("{id}_{what}"), "component": "Select",
            "props": {"label": label, "name": format!("{id}_{what}"), "triggerVariant": "row", "value": at(value), "options": at(list)},
            "on": {"change": {"event": {"name": "pick", "context": {"field": field(&format!("{}{}", what[..1].to_uppercase(), &what[1..]))}}}}})
    };
    let effort_label = match agent {
        CodingAgent::Claude => "Effort",
        CodingAgent::Codex => "Reasoning",
    };
    let mut children = vec![
        json!({"id": format!("{id}_empty"), "component": "Row", "visible": at("noLogins"), "props": {"title": at("empty"), "density": "compact"}}),
        json!({"id": format!("{id}_logins"), "component": "List", "visible": at("hasLogins"), "props": {"gap": "none"},
            "template": {"component": format!("{id}_login"), "path": format!("/{id}/logins"), "key": "key"},
            "children": [{"id": format!("{id}_login"), "component": "Row",
                "props": {"title": {"@path": "label"}, "meta": {"@path": "status"}, "icon": "user", "density": "compact"}}]}),
        select("model", "Model", "model", "models"),
        select("effort", effort_label, "effort", "efforts"),
    ];
    if agent == CodingAgent::Claude {
        children.push(json!({"id": "cli_path", "component": "Input",
            "props": {"variant": "row", "label": "CLI path", "name": "cliPath", "value": at("path"), "placeholder": at("pathPlaceholder")}}));
    }
    let icon = match agent {
        CodingAgent::Claude => "brand-claude",
        CodingAgent::Codex => "brand-codex",
    };
    json!({"id": format!("{id}_section"), "component": "Section", "props": {"title": agent.label(), "icon": icon}, "children": children})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A linked login (the CLI's own) is listed with the ones added here;
    /// an agent with none says so.
    #[test]
    fn the_logins_found_on_this_computer_are_listed() {
        let dir = std::env::temp_dir().join(format!("runner-pages-clis-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        eagent::accounts::profiles::set_test_cli_homes(Some(&dir.join("cli")));
        let store = coding::agent_profiles::store(&dir);
        eagent::accounts::profiles::link_found(store.dir(), CodingAgent::Claude, Some("me@x.at"), "now").unwrap().unwrap();
        let mut page = Clis::new(&dir).with_installed(vec![true, false]);
        let (root, data) = page.build(&Shared::default());
        assert_eq!(root["children"].as_array().unwrap().len(), 2, "one Section per connection");
        let logins = data["claude"]["logins"].as_array().unwrap();
        assert_eq!(logins.len(), 1);
        assert_eq!(logins[0]["label"], "me@x.at");
        assert_eq!(logins[0]["linked"], true);
        assert_eq!(data["codex"]["noLogins"], true);
        assert_eq!(data["codex"]["empty"], "Not installed");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

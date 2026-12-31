//! #AOS-4: `settings:models`, the ONE model per job of this computer's person
//! (`fixtures/model-jobs.json`; the copy: [`coding::model_jobs`]): a row per
//! job, then Local AI while this computer has a local model to show. The
//! first-run wizard's Models step draws the same page. It works with no
//! Exponential account; with one, the beat hands a pick to the person's row.

use std::path::{Path, PathBuf};

use api::bus::DocEvent;
use coding::CodingAgent;
use domain::model_jobs::{row_node, view, AgentLogin, Context, LocalHere, ModelJob, ModelJobRow, ModelJobs, EVENT_PICK};
use eagent::accounts::Health;
use serde_json::{json, Value};

use super::{picked, Page, Shared};

pub const KEY: &str = "settings:models";
pub const SURFACE: &str = "settings-models";

/// The Local AI row's press.
const EVENT_LOCAL_AI: &str = "localAi";

pub struct Models {
    dir: PathBuf,
    go: Option<&'static str>,
    /// The goldens' logins and local models.
    demo: Option<(Vec<AgentLogin>, Vec<LocalHere>)>,
}

impl Models {
    pub fn new(dir: &Path) -> Models {
        Models { dir: dir.to_path_buf(), go: None, demo: None }
    }

    /// The goldens: one login, the larger local model here, the smaller not.
    pub fn demo(dir: &Path) -> Models {
        let login = AgentLogin { agent: CodingAgent::Claude.id().into(), email: Some("alex@example.com".into()), signed_in: true };
        let locals = genui_local::base::BASES.iter().enumerate().map(|(at, base)| LocalHere { id: base.id.into(), installed: at == 0 }).collect();
        Models { demo: Some((vec![login], locals)), ..Models::new(dir) }
    }

    fn context(&self) -> Context {
        let (accounts, locals) = self.demo.clone().unwrap_or_else(|| (logins(&self.dir), coding::genui_tool::locals(&self.dir)));
        Context { jobs: coding::model_jobs::current(&self.dir), accounts, locals, here: true }
    }

    /// Local AI as one row that opens its page.
    fn local_ai(&self, ctx: &Context) -> Option<Value> {
        if self.demo.is_none() && !genui_local::local::offered(&self.dir) {
            return None;
        }
        let here = ctx.locals.iter().filter(|local| local.installed).filter_map(|local| genui_local::base::find(&local.id));
        let names: Vec<&str> = here.map(|base| base.name).collect();
        let subtitle = if names.is_empty() { "Not downloaded".to_string() } else { format!("{} · Installed", names.join(", ")) };
        Some(json!({"id": "local_ai", "component": "Section", "children": [
            {"id": "local_ai_row", "component": "Row",
                "props": {"title": "Local AI", "subtitle": subtitle, "icon": "ui-download", "value": "Manage", "chevron": "right", "pressable": true},
                "on": {"press": {"event": {"name": EVENT_LOCAL_AI}}}},
        ]}))
    }
}

/// The Claude logins found on this computer.
fn logins(dir: &Path) -> Vec<AgentLogin> {
    let store = coding::agent_profiles::store(dir);
    let agent = CodingAgent::Claude;
    let allowed = store.usage(agent).into_iter().filter(|login| coding::agent_profiles::backend_allows(dir, agent, &login.profile_id));
    allowed
        .map(|login| AgentLogin {
            agent: agent.id().into(),
            email: coding::agent_profiles::known_email(dir, agent, &login.profile_id),
            signed_in: !matches!(Health::parse(login.health.as_str()), Health::SignedOut | Health::NeedsRelogin),
        })
        .collect()
}

impl Page for Models {
    fn surface(&self) -> &'static str {
        SURFACE
    }

    fn build(&mut self, _shared: &Shared) -> (Value, Value) {
        let ctx = self.context();
        let rows: Vec<ModelJobRow> = view(&ctx);
        let mut children = vec![json!({"id": "model_jobs", "component": "Section", "children": rows.iter().map(row_node).collect::<Vec<_>>()})];
        children.extend(self.local_ai(&ctx));
        let picks: serde_json::Map<String, Value> = rows.iter().map(|row| (row.job.id().to_string(), json!(row.value))).collect();
        (json!({"id": "models_page", "component": "Stack", "props": {"gap": "lg"}, "children": children}), json!({"jobs": picks}))
    }

    fn go(&mut self) -> Option<String> {
        self.go.take().map(str::to_string)
    }

    fn event(&mut self, event: DocEvent, _shared: &Shared) -> Result<(), String> {
        if matches!(&event, DocEvent::Action { name, .. } if name == EVENT_LOCAL_AI) {
            self.go = Some(super::local_ai::KEY);
            return Ok(());
        }
        let Some((EVENT_PICK, context, Value::String(key))) = picked(&event) else { return Ok(()) };
        // Only what the page offers now (a stale or forged pick is dropped).
        let rows = view(&self.context());
        let Some(row) = rows.iter().find(|row| context["job"].as_str() == Some(row.job.id())) else { return Ok(()) };
        let Some(option) = row.options.iter().find(|option| option.key == *key) else { return Ok(()) };
        coding::model_jobs::set(&self.dir, row.job, option.pick.clone()).map_err(|err| err.to_string())
    }
}

/// The goldens' picks.
pub(super) fn demo_jobs() -> ModelJobs {
    domain::model_jobs::clamp(&json!({ ModelJob::Interface.id(): {"kind": "account", "agent": "claude", "email": "alex@example.com", "model": "opus"} }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-models-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn act(page: &mut Models, name: &str, context: Value, payload: Option<Value>) {
        page.event(DocEvent::Action { name: name.into(), event: "change".into(), component_id: String::new(), context, payload }, &Shared::default()).unwrap();
    }

    fn text(page: &mut Models) -> String {
        page.build(&Shared::default()).0.to_string()
    }

    /// With no local model of ours there is no fallback row and no Local AI.
    #[test]
    fn a_computer_without_a_local_model_shows_two_jobs() {
        let dir = temp();
        let mut page = Models { demo: None, ..Models::demo(&dir) };
        let shown = text(&mut page);
        assert!(shown.contains("model_job_interface") && shown.contains("model_job_computerUse"), "{shown}");
        assert!(!shown.contains("model_job_fallback") && !shown.contains("local_ai"), "{shown}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pick_is_saved_and_only_an_offered_one() {
        let dir = temp();
        let mut page = Models::demo(&dir);
        let opus = "account:claude:opus:alex@example.com";
        act(&mut page, EVENT_PICK, json!({"job": "interface"}), Some(json!({"value": opus})));
        act(&mut page, EVENT_PICK, json!({"job": "fallback"}), Some(json!({"value": "local:qwen3.5-2b"})));
        act(&mut page, EVENT_PICK, json!({"job": "computerUse"}), Some(json!({"value": "local:qwen3.5-4b"})));
        act(&mut page, EVENT_PICK, json!({"job": "interface"}), Some(json!({"value": "account:claude:opus:else@example.com"})));
        let data = page.build(&Shared::default()).1;
        assert_eq!(data["jobs"], json!({"interface": opus, "computerUse": "account:claude:haiku:", "fallback": "local:qwen3.5-2b"}));
        assert_eq!(coding::model_jobs::load(&dir).computer_use, None, "Computer use never runs on a local model");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_ai_opens_its_page_once() {
        let dir = temp();
        let mut page = Models::demo(&dir);
        assert!(text(&mut page).contains("Qwen3.5 4B · Installed"));
        act(&mut page, EVENT_LOCAL_AI, json!({}), None);
        assert_eq!((page.go().as_deref(), page.go()), (Some("settings:local-ai"), None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

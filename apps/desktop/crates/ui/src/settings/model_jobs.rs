//! #AOS-4: Settings › Models (`settings-nav.json` page `model-jobs`,
//! `fixtures/model-jobs.json`): the person's ONE model per job, picked from
//! the logins and local models of their own computers. The document is the
//! one arcOS and every client draw ([`jobs::tree`]); a pick is saved at once
//! (`modelJobs.update`, only the job that changed) and goes back, toasted,
//! when the save fails.

use std::rc::Rc;

use gpui::{div, App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window};
use serde_json::{json, Value};

use domain::model_jobs::{self as jobs, ModelJob, ModelJobRow, ModelJobs, ModelPick, ModelSaves};
use eui_gpui::host::ActionEvent;
use sync::Store;

use crate::queries;

enum Load {
    Idle,
    Loading,
    Ready(ModelSaves),
    Error,
}

pub struct ModelJobsPane {
    part: crate::ci_run::Part,
    /// The picks last handed to the document.
    picks: Value,
    rows: Vec<ModelJobRow>,
    load: Load,
    /// Re-read behind what shows (every entry into the page).
    stale: bool,
    /// Counts reads and picks: an answer older than either is dropped.
    generation: u64,
    account_id: Option<String>,
    retry_pressed: bool,
}

impl ModelJobsPane {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(&event, cx));
        });
        let part = crate::ci_run::Part::mounted("settings-model-jobs", on_action, window, cx);
        // The options follow the person's synced computers.
        let devices = Store::global(cx).collections().devices.clone();
        cx.observe(&devices, |_, _, cx| cx.notify()).detach();
        Self { part, picks: Value::Null, rows: Vec::new(), load: Load::Idle, stale: false, generation: 0, account_id: None, retry_pressed: false }
    }

    /// The next render reads the setting again, behind what it shows.
    pub fn mark_stale(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        let account_id = Store::global(cx).session(cx).account_id().map(str::to_string);
        if self.account_id != account_id {
            self.account_id = account_id;
            self.load = Load::Idle;
        }
        let refresh = self.stale && matches!(self.load, Load::Ready(_));
        if !matches!(self.load, Load::Idle) && !refresh {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else { return };
        self.stale = false;
        if !refresh {
            self.load = Load::Loading;
        }
        self.generation += 1;
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let answer = cx.background_executor().spawn(async move { api::model_jobs::get(&trpc) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                let attended = std::mem::take(&mut this.retry_pressed);
                match answer {
                    Ok(row) => {
                        let saved = row.map(|row| row.jobs).unwrap_or_default();
                        match &mut this.load {
                            Load::Ready(saves) => saves.reload(saved),
                            load => *load = Load::Ready(ModelSaves::new(saved)),
                        }
                    }
                    // A re-read that failed keeps what shows.
                    Err(err) if refresh => log::debug!("model jobs: {err}"),
                    Err(err) => {
                        crate::action_error::failed_load("your models", attended, crate::action_error::action_error_description(&err), cx);
                        this.load = Load::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_action(&mut self, event: &ActionEvent, cx: &mut Context<Self>) {
        if let Some((job, pick)) = picked(&self.rows, event) {
            self.save(job, pick, cx);
        }
    }

    fn save(&mut self, job: ModelJob, pick: ModelPick, cx: &mut Context<Self>) {
        let Some(trpc) = queries::trpc_client(cx) else { return };
        let Load::Ready(saves) = &mut self.load else { return };
        let n = saves.pick(job, pick.clone());
        let account_id = self.account_id.clone();
        self.generation += 1;
        let mut change = ModelJobs::default();
        change.set(job, Some(pick.clone()));
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let answer = cx.background_executor().spawn(async move { api::model_jobs::update(&trpc, &change) }).await;
            let _ = this.update(cx, |this, cx| {
                // Another account's picks count from 1 again.
                if this.account_id == account_id {
                    if let Load::Ready(saves) = &mut this.load {
                        saves.answered(n, answer.is_ok());
                    }
                }
                cx.notify();
                let Err(err) = answer else { return };
                let weak = cx.entity().downgrade();
                crate::action_error::failed_action_with_retry(
                    "update",
                    "the model",
                    crate::action_error::action_error_description(&err),
                    move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.save(job, pick.clone(), cx));
                    },
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }

    /// The document as the setting and the computers read now.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let Load::Ready(saves) = &self.load else { return };
        let stored = saves.shown();
        crate::private_models::refresh(cx);
        let (accounts, locals) = fleet(cx);
        self.rows = jobs::view(&jobs::Context { jobs: stored, accounts, locals, here: false });
        let tree = jobs::tree(&self.rows);
        let redrawn = *self.part.tree() != tree;
        self.part.show(tree, cx);
        let picks = jobs::data(&self.rows)["jobs"].take();
        if redrawn || self.picks != picks {
            self.part.set_data("/jobs", picks.clone(), cx);
            self.picks = picks;
        }
    }
}

/// The logins and local models of the person's own computers, their private
/// `ui` models put back.
fn fleet(cx: &App) -> (Vec<jobs::AgentLogin>, Vec<jobs::LocalHere>) {
    let devices: Vec<(Option<Value>, Option<Value>)> = Store::global(cx)
        .collections()
        .devices
        .read(cx)
        .iter()
        .filter(|row| domain::member_space::is_listed(row) && crate::private_models::mine(row, cx))
        .map(|row| {
            let models = crate::private_models::merged(row, true, cx).map(|report| {
                let items: Vec<Value> = report.items.iter().map(|item| json!({ "id": item.id, "kind": item.kind, "state": item.state })).collect();
                json!({ "items": items })
            });
            (row.agent_accounts.clone(), models)
        })
        .collect();
    jobs::fleet(devices.iter().map(|(accounts, models)| (accounts.as_ref(), models.as_ref())))
}

/// The pick of a Select's `change`; its popup's open / close fires one
/// without a value.
fn picked(rows: &[ModelJobRow], event: &ActionEvent) -> Option<(ModelJob, ModelPick)> {
    if event.name != jobs::EVENT_PICK {
        return None;
    }
    let key = event.payload.as_ref()?.get("value")?.as_str()?;
    let row = rows.iter().find(|row| event.context["job"] == row.job.id())?;
    let option = row.options.iter().find(|option| option.key == key)?;
    Some((row.job, option.pick.clone()))
}

impl Render for ModelJobsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "ModelJobsPane").entered();
        self.ensure_loaded(cx);
        self.sync(cx);
        let body = match &self.load {
            Load::Idle | Load::Loading => super::settings_skeleton("model-jobs-skeleton", cx),
            Load::Error => crate::action_error::load_failed_state(
                "model-jobs-retry",
                gpui_component::Icon::new(crate::icons::registry::SETTINGS_MODELS),
                "No models",
                cx.listener(|this, _, _, cx| {
                    this.retry_pressed = true;
                    this.load = Load::Idle;
                    cx.notify();
                }),
                cx,
            )
            .into_any_element(),
            Load::Ready(_) => {
                crate::tab_probe::content("settings", window);
                div().w_full().min_w_0().children(self.part.view()).into_any_element()
            }
        };
        div().w_full().min_w_0().child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str, job: &str, payload: Value) -> ActionEvent {
        ActionEvent {
            surface_id: String::new(),
            event: "change".into(),
            name: name.into(),
            component_id: String::new(),
            context: json!({ "job": job }),
            payload: Some(payload),
            user_message: None,
        }
    }

    /// Where the pickers lie in a list this wide: (x, width) each.
    fn laid_out(width: f32, form_factor: eui_core::conditions::FormFactor) -> Vec<(f32, f32)> {
        use eui_core::surface::{Surface, SurfaceOptions};
        let account = |email: &str| jobs::AgentLogin { agent: "claude".into(), email: Some(email.into()), signed_in: true };
        let interface = ModelPick::Account { agent: "claude".into(), email: Some("somebody@example.com".into()), model: "opus".into() };
        let mut ctx = jobs::Context { accounts: vec![account("dev@example.com"), account("somebody@example.com")], ..Default::default() };
        ctx.locals = vec![jobs::LocalHere { id: "qwen3.5-4b".into(), installed: true }];
        ctx.jobs.interface = Some(interface);
        let rows = jobs::view(&ctx);
        let mut surface = Surface::new("t", SurfaceOptions::default());
        surface.set_data("/jobs", Some(jobs::data(&rows)["jobs"].clone())).unwrap();
        surface.set_nested(serde_json::from_value(jobs::tree(&rows)).unwrap());
        surface.set_form_factor(Some(form_factor));
        surface.set_viewport(width, 800.0, None);
        let out = surface.layout(&mut eui_core::measure::FixedMeasure { sizes: Default::default(), wrap: true });
        let frame = |id: String| {
            let index = surface.index_of(&id).unwrap();
            out.frames.iter().find(|frame| frame.index == index).map(|frame| (frame.x, frame.w)).unwrap()
        };
        rows.iter().map(|row| frame(format!("model_job_{}_pick", row.job.id()))).collect()
    }

    #[test]
    fn the_pickers_line_up_wherever_this_is_not_a_phone() {
        use eui_core::conditions::FormFactor::{Phone, Wide};
        for width in [1000.0, 639.0, 560.0, 520.0] {
            for form_factor in [Wide, Phone] {
                let all = laid_out(width, form_factor);
                assert!(all.len() == 3 && all.iter().all(|pick| *pick == (width - 12.0 - 280.0, 280.0)), "{width} {form_factor:?}: {all:?}");
            }
        }
        for width in [410.0, 300.0] {
            let all = laid_out(width, Wide);
            assert!(all.iter().all(|pick| *pick == all[0]) && all[0].1 < 280.0 && all[0].1 > 0.5 * (width - 48.0), "{width}: {all:?}");
        }
        let phone = laid_out(390.0, Phone);
        // The stand-in measure gives every Select's own content 160 px.
        assert!(phone.iter().all(|pick| *pick == (218.0, 160.0)), "each as wide as its content: {phone:?}");
    }

    /// A pick is read off the row's own options; the popup's open / close,
    /// another event and an option the row doesn't offer change nothing.
    #[test]
    fn a_pick_is_an_option_of_its_row() {
        let accounts = vec![jobs::AgentLogin { agent: "claude".into(), email: Some("dev@example.com".into()), signed_in: true }];
        let rows = jobs::view(&jobs::Context { accounts, ..Default::default() });
        let row = rows.iter().find(|row| row.job == ModelJob::Interface).unwrap();
        let option = row.options.iter().find(|option| matches!(option.pick, ModelPick::Account { .. })).unwrap();
        let change = |value: Value| event(jobs::EVENT_PICK, "interface", value);
        assert_eq!(picked(&rows, &change(json!({ "value": option.key }))), Some((ModelJob::Interface, option.pick.clone())));
        assert_eq!(picked(&rows, &change(json!({ "value": "off" }))), Some((ModelJob::Interface, ModelPick::Off)));
        assert_eq!(picked(&rows, &change(json!({ "open": true }))), None);
        assert_eq!(picked(&rows, &change(json!({ "value": "local:unknown" }))), None);
        assert_eq!(picked(&rows, &event("other", "interface", json!({ "value": "off" }))), None);
    }
}

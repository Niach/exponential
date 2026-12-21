//! #AOS-1: `settings:computer-use`, this computer's one Computer use switch
//! (settings.json `computer_use`, no device row: it works with no account),
//! the model its screen-driving runs use and the work screen. With
//! Exponential connected, the daemon's beat carries the change to the
//! person's devices (`launch_defaults::reconcile_local`).

use std::path::{Path, PathBuf};

use api::bus::DocEvent;
use coding::{choices, CodingAgent};
use domain::work_screen;
use serde_json::{json, Value};

use super::{edit_settings, options, picked, Page, Shared};

pub const KEY: &str = "settings:computer-use";
pub const SURFACE: &str = "settings-computer-use";

pub struct ComputerUse {
    dir: PathBuf,
}

impl ComputerUse {
    pub fn new(dir: &Path) -> ComputerUse {
        ComputerUse { dir: dir.to_path_buf() }
    }
}

/// The Work screen's options from the machine's last doctor.
fn screens(shared: &Shared, stored: Option<&str>) -> Vec<Value> {
    let doctor = shared.doctor.lock().ok().and_then(|doctor| doctor.clone());
    let displays: Vec<work_screen::WorkScreenDisplay> = doctor
        .as_ref()
        .map(|doctor| {
            doctor
                .displays
                .iter()
                .filter(|display| !display.id.is_empty())
                .map(|display| work_screen::WorkScreenDisplay { id: display.id.clone(), number: display.number, width: display.width, height: display.height, primary: display.primary })
                .collect()
        })
        .unwrap_or_default();
    let space = doctor.as_ref().is_some_and(|doctor| work_screen::space_offered(doctor.items.iter().map(|item| (item.key.as_str(), item.state == coding::device_doctor::DoctorState::Ok))));
    work_screen::work_screen_options(&displays, stored, space)
        .into_iter()
        .map(|option| json!({"label": option.label, "value": work_screen::work_screen_picker_key(option.value.as_deref())}))
        .collect()
}

/// Whether `key` is one of the Work screen's options now.
fn offered(shared: &Shared, dir: &Path, key: &str) -> bool {
    let stored = coding::Settings::load(&coding::Settings::default_path(dir)).computer_use_display_id;
    screens(shared, stored.as_deref()).iter().any(|option| option["value"].as_str() == Some(key))
}

impl Page for ComputerUse {
    fn surface(&self) -> &'static str {
        SURFACE
    }

    fn build(&mut self, shared: &Shared) -> (Value, Value) {
        let settings = coding::Settings::load(&coding::Settings::default_path(&self.dir));
        let stored = settings.computer_use_display_id.as_deref();
        let data = json!({
            "on": settings.computer_use,
            "model": settings.computer_use_model,
            "models": options(choices::model_choices_for(CodingAgent::Claude)),
            "screen": work_screen::work_screen_picker_key(stored),
            "screens": screens(shared, stored),
        });
        let root = json!({"id": "computer_use_section", "component": "Section", "props": {"title": "Computer use", "icon": "nav-computer"}, "children": [
            // THE list row with the switch trailing, as the Select rows under it.
            {"id": "computer_use_row", "component": "Row", "props": {"title": "Computer use"}, "slots": {"trailing":
                {"id": "computer_use", "component": "Switch", "props": {"label": "", "name": "computerUse", "checked": {"@path": "/on"}},
                    "on": {"change": {"event": {"name": "computerUse"}}}}}},
            {"id": "computer_use_model", "component": "Select", "visible": {"@path": "/on"},
                "props": {"label": "Model", "name": "computerUseModel", "triggerVariant": "row", "value": {"@path": "/model"}, "options": {"@path": "/models"}},
                "on": {"change": {"event": {"name": "computerUseModel"}}}},
            {"id": "work_screen", "component": "Select", "visible": {"@path": "/on"},
                "props": {"label": "Work screen", "name": "workScreen", "triggerVariant": "row", "value": {"@path": "/screen"}, "options": {"@path": "/screens"}},
                "on": {"change": {"event": {"name": "workScreen"}}}},
        ]});
        (root, data)
    }

    fn event(&mut self, event: DocEvent, shared: &Shared) -> Result<(), String> {
        let Some((name, _, value)) = picked(&event) else { return Ok(()) };
        match (name, value) {
            ("computerUse", Value::Bool(on)) => {
                let on = *on;
                edit_settings(&self.dir, |settings| settings.computer_use = on)
            }
            ("computerUseModel", Value::String(model)) if choices::model_choices_for(CodingAgent::Claude).iter().any(|(_, choice)| choice == model) => {
                let model = model.clone();
                edit_settings(&self.dir, |settings| settings.computer_use_model = model)
            }
            // Only a screen the page offers (a stale or forged pick is dropped).
            ("workScreen", Value::String(key)) if offered(shared, &self.dir, key) => {
                let id = work_screen::work_screen_picked_id(key);
                edit_settings(&self.dir, |settings| settings.computer_use_display_id = id)
            }
            _ => Ok(()),
        }
    }
}

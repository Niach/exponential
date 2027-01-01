//! The ARC's tools for the agent (#ARC-6 "Tools", the `Tools` facet): a
//! loopback eMCP server (`arc`) the run reaches with its own bearer token.
//!
//! - `show`: "the same MCP call" as the Exponential show tool, `target: arc`
//!   (`charm` kept as an alias): the surface is kept and drawn on the ARC
//!   ([`crate::display`]); `surface: null` clears it.
//! - `tasks_list`, `tasks_add`, `tasks_update`: the tasks module.
//! - `ci_report`: the latest CI runs (from ecode or any CI the agent reads)
//!   for the ARC's CI glance.
//! - `save_app` (#AOS-5): on arcOS, a screen kept as an app ([`crate::save_app`]).
//! - `generate_ui` (#ARC-27, when the machine's genUI model is on): an
//!   `<a2ui>` Express block from the machine's genUI model ([`crate::genui`]).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use arc_core::bridge::{CORE_MICRO_CATALOG, CORE_MICRO_COMPONENTS, SURFACE_VERSION};
use arc_display::Origin;
use emcp::{Caller, ToolProvider};
use serde_json::{json, Value};

use crate::genui::Genui;
use crate::hub::Input;
use crate::modules::{CiRun, Modules, CI_STATES, TASK_STATES};

/// How long `show` waits for the hub.
const SHOW_TIMEOUT: Duration = Duration::from_secs(5);

/// The `arc` MCP server's tools.
pub struct ArcTools {
    modules: Arc<Mutex<Modules>>,
    hub: flume::Sender<Input>,
    genui: Option<Arc<Genui>>,
}

impl ArcTools {
    /// `genui`: `generate_ui` (listed while the Interface job isn't Off).
    pub fn new(modules: Arc<Mutex<Modules>>, hub: flume::Sender<Input>, genui: Option<Arc<Genui>>) -> Self {
        ArcTools { modules, hub, genui }
    }
}

/// The server's `initialize` instructions.
pub const INSTRUCTIONS: &str = "The user's ARC, a small voice remote. `show` draws on its screen (target `arc`); \
the tasks tools keep the user's task list the ARC glances at; `ci_report` sets its CI glance.";

fn text_result(text: impl Into<String>, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }], "isError": is_error })
}

fn ok(v: Value) -> Value {
    json!({ "content": [{ "type": "text", "text": v.to_string() }], "structuredContent": v, "isError": false })
}

fn str_arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str)
}

impl ToolProvider for ArcTools {
    fn tools(&self) -> Result<Vec<Value>, String> {
        let mut tools = self.arc_tools();
        if crate::save_app::on_arcos() {
            tools.push(app_host::save::tool());
        }
        if self.genui.as_ref().is_some_and(|genui| genui.on()) {
            tools.push(crate::genui::tool_spec());
        }
        Ok(tools)
    }

    fn call(&self, caller: &Caller, name: &str, args: Value) -> Value {
        match (&self.genui, name) {
            (Some(genui), name) if name == crate::genui::tool_name() => genui.call(&args),
            _ => self.arc_call(caller, name, args),
        }
    }
}

impl ArcTools {
    fn arc_tools(&self) -> Vec<Value> {
        vec![
            json!({
                "name": "show",
                "title": "Show on the ARC",
                "description": format!(
                    "Draw on the ARC's small round screen. The surface is laid out and centred for you with room for 164 x 164 px, and nothing scrolls: add no padding and keep it short. target is `arc`. surface is a list of A2UI 1.0 messages on the catalog {}: [{{version: \"1.0\", updateComponents: {{surfaceId: \"arc\", components: [...]}}}}], each component flat {{id, component, ...props, style?, on?, children?: [ids]}}, the one with id \"root\" drawn; updateDataModel fills {{\"@path\": \"/x\"}} bindings (genUI's nested {{version, root, data}} is still taken). Components: {}. The latest surface stays on the ARC until the next show; surface null clears it. A node with on: {{press: {{event: {{name, context?}}}}}} can be tapped: the tap comes back to you as a message; answer it with another show. An Image is a picture: src (an https address or the full path of a PNG, JPEG or WebP file on this computer), always alt, and its size in style. If it doesn't fit, or an icon doesn't exist, nothing is shown and the answer says what to change.",
                    CORE_MICRO_CATALOG,
                    CORE_MICRO_COMPONENTS.join(", ")
                ),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "enum": ["arc", "charm"] },
                        "surface": {
                            "description": "A2UI 1.0 messages; null clears. genUI's nested {version, root, data} is still taken.",
                            "type": ["array", "object", "null"],
                            "items": { "type": "object", "properties": { "version": { "const": SURFACE_VERSION } }, "required": ["version"] }
                        }
                    },
                    "required": ["target", "surface"]
                }
            }),
            json!({
                "name": "tasks_list",
                "title": "List the user's tasks",
                "description": "The user's tasks (the ARC's task glance), with ids for tasks_update.",
                "inputSchema": { "type": "object", "properties": {} }
            }),
            json!({
                "name": "tasks_add",
                "title": "Add a task",
                "description": "Adds a task to the user's list.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "state": { "type": "string", "enum": TASK_STATES },
                        "meta": { "type": "string", "description": "A short note (a due date, a repo)." }
                    },
                    "required": ["title"]
                }
            }),
            json!({
                "name": "tasks_update",
                "title": "Change a task",
                "description": "Changes a task's title, state or note; remove: true deletes it.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "title": { "type": "string" },
                        "state": { "type": "string", "enum": TASK_STATES },
                        "meta": { "type": "string" },
                        "remove": { "type": "boolean" }
                    },
                    "required": ["id"]
                }
            }),
            json!({
                "name": "ci_report",
                "title": "Report CI runs to the ARC",
                "description": "Sets the ARC's CI glance: the newest runs first (at most 8 are shown).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "runs": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "title": { "type": "string" },
                                    "state": { "type": "string", "enum": CI_STATES },
                                    "meta": { "type": "string" }
                                },
                                "required": ["title", "state"]
                            }
                        }
                    },
                    "required": ["runs"]
                }
            }),
        ]
    }

    fn arc_call(&self, _caller: &Caller, name: &str, args: Value) -> Value {
        match name {
            "show" => self.show(&args),
            app_host::save::TOOL if crate::save_app::on_arcos() => crate::save_app::call(&args),
            "tasks_list" => ok(json!({ "tasks": self.modules.lock().unwrap().tasks() })),
            "tasks_add" => {
                let r = self.modules.lock().unwrap().add_task(
                    str_arg(&args, "title").unwrap_or_default(),
                    str_arg(&args, "state"),
                    str_arg(&args, "meta"),
                );
                self.changed(r.map(|t| json!({ "task": t })), "tasks")
            }
            "tasks_update" => {
                let r = self.modules.lock().unwrap().update_task(
                    str_arg(&args, "id").unwrap_or_default(),
                    str_arg(&args, "title"),
                    str_arg(&args, "state"),
                    str_arg(&args, "meta"),
                    args.get("remove").and_then(Value::as_bool).unwrap_or(false),
                );
                self.changed(r.map(|t| json!({ "task": t })), "tasks")
            }
            "ci_report" => {
                let runs: Result<Vec<CiRun>, String> =
                    serde_json::from_value(args.get("runs").cloned().unwrap_or(Value::Null))
                        .map_err(|e| format!("runs: {e}"));
                let r = runs.and_then(|runs| self.modules.lock().unwrap().report_ci(runs));
                self.changed(r.map(|()| json!({ "ok": true })), "ci")
            }
            other => text_result(format!("unknown tool {other}"), true),
        }
    }
}

impl ArcTools {
    fn changed(&self, r: Result<Value, String>, g: &'static str) -> Value {
        match r {
            Ok(v) => {
                let _ = self.hub.send(Input::Glance { g });
                ok(v)
            }
            Err(e) => text_result(e, true),
        }
    }

    fn show(&self, args: &Value) -> Value {
        match str_arg(args, "target") {
            Some("arc" | "charm") => {}
            _ => return text_result("target must be `arc`", true),
        }
        let surface = match args.get("surface") {
            None => return text_result("surface is required (null clears the screen)", true),
            Some(v) => match arc_core::a2ui::surface_arg(v) {
                Ok(None) => None,
                Ok(Some(s)) => match arc_display::Display::check_drawing_from(&s, Origin::ThisComputer) {
                    Ok(()) => Some(s),
                    Err(e) => return text_result(e, true),
                },
                Err(e) => return text_result(e, true),
            },
        };
        let (tx, rx) = flume::bounded(1);
        if self
            .hub
            .send(Input::Show {
                surface,
                // The agent behind this tool runs here: only its screens may name files.
                origin: Origin::ThisComputer,
                reply: Some(tx),
            })
            .is_err()
        {
            return text_result("the ARC backend is stopping", true);
        }
        match rx.recv_timeout(SHOW_TIMEOUT) {
            Ok(Ok(text)) => text_result(text, false),
            Ok(Err(e)) => text_result(e, true),
            Err(_) => text_result("the ARC backend did not answer", true),
        }
    }
}

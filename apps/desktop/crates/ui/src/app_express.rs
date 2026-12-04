//! #VAPP-324 (format 7 flag day): a SYNCED app read as format 7. The app
//! screen reads ONLY `apps.express` (the run view) or `express_draft ??
//! express` (the editor's head preview); there is no format 6 fallback.
//!
//! - [`project`]: the envelope → the screens' package (`host::view` of crate
//!   eengine-express: the format 6 shape the eUI host paints, MARKED with
//!   `express: {actions}`) + the body the engine runs (`engineBody`).
//! - [`plan`]: a press of one of the view's engine actions (`actions_<name>`
//!   or `Event(name)`, routed by eui-gpui's `express_action` hook) runs the
//!   action through the engine (`eengine_express::run`) over the app's
//!   synced records (`host::state`); a commit becomes the
//!   `apps.records.batch` writes (`host::changes`, PascalCase kinds: the
//!   server stores them under the app's spelling), then the `ui` effects
//!   (`setSurface` → the surface data, `toast`, `navigate`). A refusal or a
//!   rollback lands nothing: the failed-action toast with its message.
//!
//! The engine's ports (#VAPP-340, express-host.json `portCallCases` /
//! `outboxCases`): the built-in `ui` kind and the `exponential` kind
//! (`eengine::express_ports`). An `exponential` call is a format 6 typed
//! action (`exponential_<noun>_<op>`), gated as a press of one is (the app's
//! grants, else the consent window) and run as the viewer: a `read` op during
//! the run (the run replays with the answers it has), an effect gated before
//! the commit and run after it, before the toasts. Any other port answers
//! `portUnavailable` (the action lands nothing).

use std::rc::Rc;

use eengine::express_ports;
use eengine_express::host;
use eui_gpui::runtime::{ExpressActionHook, ExpressActionPlan, ExpressActionRequest};
use gpui::{App, Task};
use serde_json::{json, Map, Value};

use crate::toast::{self, Toast};

/// A format 7 envelope projected for this host.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Projected {
    /// The screens' package (format 6 shape, marked).
    pub(crate) view: Value,
    /// The body the engine runs (the keys engine 1 parses).
    pub(crate) engine_body: Value,
}

/// The envelope's projection, `Err(why)` = refused (`format`, `version`,
/// `kind`, `body`): the host paints nothing of it.
pub(crate) fn project(envelope: &Value) -> Result<Projected, String> {
    let v = host::view(envelope);
    if let Some(why) = v.get("refused").and_then(Value::as_str) {
        return Err(why.to_string());
    }
    // #VAPP-340: the screens' direct `exponential_*` calls the body declares
    // run as format 6 ran them (express-host.json `functionCases`).
    let mut view = v["view"].clone();
    view["functions"] = json!(express_ports::host_functions(&envelope["body"]));
    Ok(Projected { view, engine_body: v["engineBody"].clone() })
}

/// What a committed run lands (the pure part of [`plan`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Planned {
    /// `apps.records.batch` writes.
    pub(crate) writes: Vec<Value>,
    /// `ui.setSurface` writes, in step order.
    pub(crate) sets: Vec<(String, Value)>,
    /// `ui.toast`: (message, tone).
    pub(crate) toasts: Vec<(String, String)>,
    /// `ui.navigate`: the last one (screen, params).
    pub(crate) navigate: Option<(String, Map<String, Value>)>,
    /// #VAPP-340: the `exponential` calls (`{function, args}`), in step
    /// order: each gated before the commit, run after it.
    pub(crate) calls: Vec<Value>,
}

/// One engine run of [`plan`]: a `read` call it needs answered first
/// (`{function, args}`; then run again with one more answer), or done.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Read(Value),
    Done(Planned),
}

/// One run's inputs that are not the app's.
pub(crate) struct RunInputs<'a> {
    pub(crate) now_ms: i64,
    pub(crate) rand_hex: &'a str,
    pub(crate) device: &'a str,
}

/// The engine's ports on this host: the `exponential` reads, replayed
/// ([`express_ports::Replay`]); `ui` ops are effects (never called here).
struct Ports(express_ports::Replay);

impl eengine_express::PortHost for Ports {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Value) -> Result<Value, String> {
        self.0.answer(port, op, args)
    }
}

/// Past this many `read` answers a run stops (a loop that never settles).
pub(crate) const MAX_PORT_READS: usize = 32;

/// `{op: insert|update|delete, kind, id, data?}` (`host::changes`) → the
/// `apps.records.batch` write.
pub(crate) fn batch_write(change: &Value) -> Option<Value> {
    let (kind, id) = (change.get("kind")?.as_str()?, change.get("id")?.as_str()?);
    let data = change.get("data").cloned().unwrap_or_else(|| json!({}));
    Some(match change.get("op")?.as_str()? {
        "insert" => json!({ "op": "upsert", "kind": kind, "data": data, "newId": id }),
        "update" => json!({ "op": "upsert", "kind": kind, "id": id, "data": data }),
        "delete" => json!({ "op": "delete", "id": id }),
        _ => return None,
    })
}

/// Run `action` of the app (`app_id` = the apps row) over its stored `rows`
/// (`{id, kind, data}`) with the `read` answers so far: `Ok(Done)` =
/// committed (what to land), `Ok(Read)` = a read to answer first, `Err` =
/// refused or rolled back (the package's message, else the code).
pub(crate) fn plan(app_id: &str, envelope: &Value, rows: &[Value], action: &str, args: &Value, inputs: &RunInputs<'_>, answers: &[Result<Value, String>]) -> Result<Step, String> {
    let projected = project(envelope).map_err(|why| format!("refused: {why}"))?;
    let body = &envelope["body"];
    let package = envelope.get("id").and_then(Value::as_str).unwrap_or_default();
    let rows = Value::Array(rows.to_vec());
    let state = host::state(&json!({ "body": body, "rows": rows }))?;
    let args = host::args(&json!({ "body": body, "action": action, "args": args, "rows": rows }))?;
    let request = json!({
        "package": package,
        "body": projected.engine_body,
        "portKinds": express_ports::port_kinds(),
        "state": state,
        "invocation": {
            "action": action,
            "args": args,
            "origin": "gesture",
            "now": eengine_core::value::format_datetime(inputs.now_ms),
            "rand": inputs.rand_hex,
            "device": inputs.device,
        },
        // #VAPP-337: the ui effects in the screens' forms (`screenArgs`).
        "screenForms": true,
    });
    let mut ports = Ports(express_ports::Replay::new(body.clone(), answers.to_vec()));
    let answer: Value = serde_json::from_str(&eengine_express::run(&request.to_string(), &mut ports)?).map_err(|e| e.to_string())?;
    if let Some(call) = ports.0.pending.take() {
        return Ok(Step::Read(call));
    }
    if answer["outcome"] != "committed" {
        let code = answer["code"].as_str().unwrap_or("rolledBack");
        return Err(answer["message"].as_str().unwrap_or(code).to_string());
    }
    let released = express_ports::outbox(body, &answer["outbox"]);
    if let Some(error) = released["error"].as_str() {
        return Err(error.to_string());
    }
    let changes = host::changes(&json!({ "app": app_id, "body": body, "rows": rows, "post": answer["state"] }))?;
    let mut out = Planned { writes: changes["changes"].as_array().into_iter().flatten().filter_map(batch_write).collect(), ..Planned::default() };
    out.calls = released["calls"].as_array().into_iter().flatten().map(|c| json!({ "function": c["function"], "args": c["args"] })).collect();
    for e in released["ui"].as_array().into_iter().flatten() {
        let a = &e["args"];
        match e["op"].as_str() {
            Some("setSurface") => out.sets.push((a["path"].as_str().unwrap_or_default().to_string(), a.get("value").cloned().unwrap_or(Value::Null))),
            Some("toast") => out.toasts.push((a["message"].as_str().unwrap_or_default().to_string(), a["tone"].as_str().unwrap_or("info").to_string())),
            Some("navigate") => {
                out.navigate = Some((a["screen"].as_str().unwrap_or_default().to_string(), a["params"].as_object().cloned().unwrap_or_default()));
            }
            _ => {}
        }
    }
    Ok(Step::Done(out))
}

/// The app's synced records as the boundary reads them (`{id, kind, data}`).
fn stored_rows(app_id: &str, cx: &App) -> Vec<Value> {
    let Some(store) = sync::Store::try_global(cx) else { return Vec::new() };
    store.collections().app_records.read(cx).iter().filter(|r| r.app_id == app_id).map(|r| json!({ "id": r.id, "kind": r.kind, "data": r.data })).collect()
}

fn toast_of(message: String, tone: &str) -> Toast {
    match tone {
        "success" => Toast::success(message),
        "warning" => Toast::warning(message),
        "danger" | "error" => Toast::error(message),
        _ => Toast::info(message),
    }
}

/// The screen's navigation for `ui.navigate` (screen, params).
pub(crate) type Navigate = Rc<dyn Fn(String, Map<String, Value>, &mut App)>;

/// #VAPP-340: how a run reaches Exponential: the gate (the app's grants,
/// else the consent window: `true` = allowed) and a typed action's call as
/// the viewer (its result, else the failure, already toasted).
#[derive(Clone)]
pub(crate) struct Exponential {
    pub(crate) gate: Rc<dyn Fn(&eui_gpui::runtime::FunctionCallInfo, &mut App) -> Task<bool>>,
    pub(crate) call: Rc<dyn Fn(&str, Value, &mut App) -> Task<Result<Value, String>>>,
}

/// The eui-gpui hook running app `app_id`'s `envelope` for its marked view.
pub(crate) fn hook(app_id: String, envelope: Value, navigate: Option<Navigate>, exponential: Exponential) -> ExpressActionHook {
    Rc::new(move |request: &ExpressActionRequest, cx: &mut App| {
        let rows = stored_rows(&app_id, cx);
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        let rand_hex = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let device = crate::device_page::this_device_row_id(cx).unwrap_or_else(|| "desktop".into());
        let (app_id, envelope, navigate, exponential, request) = (app_id.clone(), envelope.clone(), navigate.clone(), exponential.clone(), request.clone());
        let info = move |call: &Value| eui_gpui::runtime::FunctionCallInfo {
            surface_id: request.surface_id.clone(),
            component_id: String::new(),
            name: call["function"].as_str().unwrap_or_default().to_string(),
            args: call["args"].clone(),
        };
        cx.spawn(async move |cx| {
            let inputs = RunInputs { now_ms, rand_hex: &rand_hex, device: &device };
            let mut answers: Vec<Result<Value, String>> = Vec::new();
            let planned = loop {
                match plan(&app_id, &envelope, &rows, &request.action, &request.args, &inputs, &answers)? {
                    Step::Done(p) => break p,
                    Step::Read(call) => {
                        if answers.len() >= MAX_PORT_READS {
                            return Err("portFailed".into());
                        }
                        let c = info(&call);
                        if !cx.update(|cx| (exponential.gate)(&c, cx)).await {
                            return Err(format!("{} was not allowed", c.name));
                        }
                        let result = cx.update(|cx| (exponential.call)(&c.name, c.args.clone(), cx)).await?;
                        answers.push(Ok(result));
                    }
                }
            };
            // Every call is allowed BEFORE anything lands, as format 6 gated its calls.
            for call in &planned.calls {
                let c = info(call);
                if !cx.update(|cx| (exponential.gate)(&c, cx)).await {
                    return Err(format!("{} was not allowed", c.name));
                }
            }
            let (calls, toasts, navigate_to) = (planned.calls.iter().map(info).collect::<Vec<_>>(), planned.toasts, planned.navigate);
            Ok(ExpressActionPlan {
                writes: planned.writes,
                sets: planned.sets,
                after: Some(Box::new(move |cx: &mut App| {
                    // The calls in order after the commit, then the toasts and
                    // the navigation; a failed call (toasted) stops there.
                    cx.spawn(async move |cx| {
                        for c in calls {
                            if cx.update(|cx| (exponential.call)(&c.name, c.args.clone(), cx)).await.is_err() {
                                return;
                            }
                        }
                        cx.update(|cx| {
                            for (message, tone) in toasts {
                                toast::show_in_active_window(toast_of(message, &tone), cx);
                            }
                            if let (Some((screen, params)), Some(navigate)) = (navigate_to, navigate) {
                                navigate(screen, params, cx);
                            }
                        });
                    })
                    .detach();
                })),
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope() -> Value {
        serde_json::from_str(include_str!("../../../../../samples/apps/v7/time-tracker/package.json")).unwrap()
    }

    const APP: &str = "5f0b6c1e-0000-4000-8000-000000000001";
    const ENTRY: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";

    fn rows() -> Vec<Value> {
        vec![json!({ "id": ENTRY, "kind": "entry", "data": { "date": "2026-11-12", "hours": 7.5, "note": "Review", "minutes": 450 } })]
    }

    fn done(step: Result<Step, String>) -> Planned {
        match step {
            Ok(Step::Done(p)) => p,
            other => panic!("not done: {other:?}"),
        }
    }

    /// express-host.json `portEnvelope`: a converted linear-sync-shaped app.
    fn port_envelope() -> Value {
        let f: Value = serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/express-host.json")).unwrap();
        f["portEnvelope"].clone()
    }

    #[test]
    fn start_releases_sessions_send_with_the_device_and_its_toast() {
        let device = "4b3c2d1e-0f9a-4b8c-8d7e-6f5a4b3c2d1e";
        let p = done(plan(APP, &port_envelope(), &[], "start", &json!({ "device": device }), &inputs(), &[]));
        assert_eq!(p.writes.len(), 1, "{p:?}");
        assert_eq!(p.calls.len(), 1, "{p:?}");
        assert_eq!(p.calls[0]["function"], "exponential_sessions_send");
        assert_eq!(p.calls[0]["args"]["text"], "Sync Linear now");
        assert!(p.calls[0]["args"]["deviceId"].as_str().is_some());
        assert_eq!(p.toasts, vec![("Started".to_string(), "info".to_string())]);
    }

    #[test]
    fn reads_are_asked_one_at_a_time_then_the_run_commits() {
        let env = port_envelope();
        let first = plan(APP, &env, &[], "count", &json!({}), &inputs(), &[]).unwrap();
        assert_eq!(first, Step::Read(json!({ "function": "exponential_issues_list", "args": { "search": "sync", "limit": 5 } })));
        let answers = vec![Ok(json!({ "issues": [] }))];
        let second = plan(APP, &env, &[], "count", &json!({}), &inputs(), &answers).unwrap();
        assert_eq!(second, Step::Read(json!({ "function": "exponential_issues_list", "args": { "search": "linear", "limit": 5 } })));
        let answers = vec![Ok(json!({ "issues": [] })), Ok(json!({ "issues": [] }))];
        let p = done(plan(APP, &env, &[], "count", &json!({}), &inputs(), &answers));
        assert!(p.calls.is_empty() && p.writes.is_empty());
        assert_eq!(p.toasts.len(), 1);
    }

    #[test]
    fn an_unserved_port_lands_nothing() {
        let mut env = port_envelope();
        env["body"]["ports"]["exponential"]["kind"] = json!("net");
        assert!(plan(APP, &env, &[], "start", &json!({ "device": "d1" }), &inputs(), &[]).is_err());
    }

    fn inputs() -> RunInputs<'static> {
        RunInputs { now_ms: 1_794_000_000_000, rand_hex: "ab".repeat(32).leak(), device: "d1" }
    }

    #[test]
    fn the_time_tracker_projects_a_marked_view() {
        let p = project(&envelope()).unwrap();
        assert_eq!(p.view["express"]["actions"], json!(["addProject", "edit", "log", "log_hours", "remove", "setTarget"]));
        assert!(p.view["records"].get("Entry").is_some());
        assert!(p.engine_body.get("exposes").is_none() && p.engine_body.get("actions").is_some());
        let issues = eui_core::host::validate_package(&p.view, &["https://ui.exponential.at/catalogs/exponential-app/v1"]);
        assert!(issues.is_empty(), "{issues:#?}");
    }

    #[test]
    fn the_view_lets_screens_call_the_declared_exponential_ops() {
        let p = project(&port_envelope()).unwrap();
        assert_eq!(p.view["functions"], json!(["records_*", "exponential_issues_list", "exponential_sessions_send"]));
    }

    #[test]
    fn a_format_6_package_is_refused() {
        assert_eq!(project(&json!({ "formatVersion": 6, "id": "x", "templates": {} })), Err("format".into()));
    }

    #[test]
    fn log_inserts_with_the_screen_s_number_and_runs_the_ui_effects() {
        let args = json!({ "date": "2026-11-13", "hours": 1.5, "note": "", "project": "" });
        let p = done(plan(APP, &envelope(), &rows(), "log", &args, &inputs(), &[]));
        assert_eq!(p.writes.len(), 1, "{p:?}");
        let w = &p.writes[0];
        assert_eq!((w["op"].as_str(), w["kind"].as_str()), (Some("upsert"), Some("Entry")));
        assert_eq!(w["data"]["hours"], json!(1.5));
        assert_eq!(w["data"]["date"], json!("2026-11-13"));
        assert!(w["newId"].as_str().is_some_and(|id| id.len() == 36));
        assert_eq!(p.sets, vec![("/draft/open".to_string(), json!(false))]);
        assert_eq!(p.toasts.len(), 1);
        assert!(p.toasts[0].0.starts_with("Logged 1:30"), "{:?}", p.toasts);
    }

    #[test]
    fn edit_and_remove_name_the_stored_row() {
        let args = json!({ "entry": ENTRY, "date": "2026-11-12", "hours": 8, "note": "Review", "project": null });
        let p = done(plan(APP, &envelope(), &rows(), "edit", &args, &inputs(), &[]));
        assert_eq!(p.writes, vec![json!({ "op": "upsert", "kind": "Entry", "id": ENTRY, "data": { "hours": 8 } })]);
        let p = done(plan(APP, &envelope(), &rows(), "remove", &json!({ "entry": ENTRY }), &inputs(), &[]));
        assert_eq!(p.writes, vec![json!({ "op": "delete", "id": ENTRY })]);
    }

    #[test]
    fn a_false_require_lands_nothing_with_its_message() {
        let args = json!({ "date": "2026-11-13", "hours": 0, "note": "", "project": "" });
        assert_eq!(plan(APP, &envelope(), &rows(), "log", &args, &inputs(), &[]), Err("Log more than 0 hours".into()));
    }

    #[test]
    fn batch_writes_follow_the_boundary_changes() {
        assert_eq!(batch_write(&json!({ "op": "delete", "kind": "Entry", "id": "x" })), Some(json!({ "op": "delete", "id": "x" })));
        assert_eq!(batch_write(&json!({ "op": "move", "kind": "Entry", "id": "x" })), None);
    }
}

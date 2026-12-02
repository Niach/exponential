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
//! The engine's ports: only the built-in `ui` kind runs here; a `read` or
//! `reserve` op of any other port answers `unavailable` (the action rolls back).

use std::rc::Rc;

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
    Ok(Projected { view: v["view"].clone(), engine_body: v["engineBody"].clone() })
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
}

/// One run's inputs that are not the app's.
pub(crate) struct RunInputs<'a> {
    pub(crate) now_ms: i64,
    pub(crate) rand_hex: &'a str,
    pub(crate) device: &'a str,
}

/// The engine's ports on this host: nothing but the built-in `ui` kind,
/// whose ops are effects (never called here).
struct NoPorts;

impl eengine_express::PortHost for NoPorts {
    fn call(&mut self, _package: &str, _port: &str, _op: &str, _args: &Value) -> Result<Value, String> {
        Err("unavailable".into())
    }
}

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
/// (`{id, kind, data}`): `Ok` = committed (what to land), `Err` = refused or
/// rolled back (the package's message, else the code).
pub(crate) fn plan(app_id: &str, envelope: &Value, rows: &[Value], action: &str, args: &Value, inputs: &RunInputs<'_>) -> Result<Planned, String> {
    let projected = project(envelope).map_err(|why| format!("refused: {why}"))?;
    let body = &envelope["body"];
    let package = envelope.get("id").and_then(Value::as_str).unwrap_or_default();
    let rows = Value::Array(rows.to_vec());
    let state = host::state(&json!({ "body": body, "rows": rows }))?;
    let args = host::args(&json!({ "body": body, "action": action, "args": args }))?;
    let request = json!({
        "package": package,
        "body": projected.engine_body,
        "state": state,
        "invocation": {
            "action": action,
            "args": args,
            "origin": "gesture",
            "now": eengine_core::value::format_datetime(inputs.now_ms),
            "rand": inputs.rand_hex,
            "device": inputs.device,
        },
    });
    let answer: Value = serde_json::from_str(&eengine_express::run(&request.to_string(), &mut NoPorts)?).map_err(|e| e.to_string())?;
    if answer["outcome"] != "committed" {
        let code = answer["code"].as_str().unwrap_or("rolledBack");
        return Err(answer["message"].as_str().unwrap_or(code).to_string());
    }
    let changes = host::changes(&json!({ "app": app_id, "body": body, "rows": rows, "post": answer["state"] }))?;
    let mut out = Planned { writes: changes["changes"].as_array().into_iter().flatten().filter_map(batch_write).collect(), ..Planned::default() };
    let ui_port = |port: &str| body["ports"][port]["kind"] == "ui";
    for e in answer["outbox"].as_array().into_iter().flatten().filter(|e| e["port"].as_str().is_some_and(ui_port)) {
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
    Ok(out)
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

/// The eui-gpui hook running app `app_id`'s `envelope` for its marked view.
pub(crate) fn hook(app_id: String, envelope: Value, navigate: Option<Navigate>) -> ExpressActionHook {
    Rc::new(move |request: &ExpressActionRequest, cx: &mut App| {
        let rows = stored_rows(&app_id, cx);
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        let rand_hex = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let device = crate::device_page::this_device_row_id(cx).unwrap_or_else(|| "desktop".into());
        let planned = plan(&app_id, &envelope, &rows, &request.action, &request.args, &RunInputs { now_ms, rand_hex: &rand_hex, device: &device });
        let navigate = navigate.clone();
        Task::ready(planned.map(|p| ExpressActionPlan {
            writes: p.writes,
            sets: p.sets,
            after: Some(Box::new(move |cx: &mut App| {
                for (message, tone) in p.toasts {
                    toast::show_in_active_window(toast_of(message, &tone), cx);
                }
                if let (Some((screen, params)), Some(navigate)) = (p.navigate, navigate) {
                    navigate(screen, params, cx);
                }
            })),
        }))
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
    fn a_format_6_package_is_refused() {
        assert_eq!(project(&json!({ "formatVersion": 6, "id": "x", "templates": {} })), Err("format".into()));
    }

    #[test]
    fn log_inserts_with_the_screen_s_number_and_runs_the_ui_effects() {
        // The sample's toast adds a Date to Text (`+ ' on ' + date`): engine 1
        // refuses that (`typeMismatch`, reported on #VAPP-324); the toast
        // without it here.
        let mut env = envelope();
        let steps = env["body"]["actions"]["log"]["steps"].as_array_mut().unwrap();
        let toast = steps.iter_mut().find(|s| s["call"] == "toast").unwrap();
        toast["args"]["message"] = json!("'Logged ' + formatDuration(hours, 'h:mm')");
        let args = json!({ "date": "2026-11-13", "hours": 1.5, "note": "", "project": "" });
        let p = plan(APP, &env, &rows(), "log", &args, &inputs()).unwrap();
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
        let p = plan(APP, &envelope(), &rows(), "edit", &args, &inputs()).unwrap();
        assert_eq!(p.writes, vec![json!({ "op": "upsert", "kind": "Entry", "id": ENTRY, "data": { "hours": 8 } })]);
        let p = plan(APP, &envelope(), &rows(), "remove", &json!({ "entry": ENTRY }), &inputs()).unwrap();
        assert_eq!(p.writes, vec![json!({ "op": "delete", "id": ENTRY })]);
    }

    #[test]
    fn a_false_require_lands_nothing_with_its_message() {
        let args = json!({ "date": "2026-11-13", "hours": 0, "note": "", "project": "" });
        assert_eq!(plan(APP, &envelope(), &rows(), "log", &args, &inputs()), Err("Log more than 0 hours".into()));
    }

    #[test]
    fn batch_writes_follow_the_boundary_changes() {
        assert_eq!(batch_write(&json!({ "op": "delete", "kind": "Entry", "id": "x" })), Some(json!({ "op": "delete", "id": "x" })));
        assert_eq!(batch_write(&json!({ "op": "move", "kind": "Entry", "id": "x" })), None);
    }
}

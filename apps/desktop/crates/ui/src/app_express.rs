//! #VAPP-324 (format 7 flag day): a SYNCED app read as format 7. The app
//! screen reads ONLY `apps.express` (the run view) or `express_draft ??
//! express` (the editor's head preview); there is no format 6 fallback.
//!
//! The envelope's screens and one action's run are crate `eengine-plan`'s
//! ([`project`], [`plan`]); this is the IDE's half, eui-gpui's
//! `express_action` hook: the app's synced records in, the plan's writes out
//! (`apps.records.batch`; the server stores the kinds under the app's
//! spelling), then the `ui` effects. A refusal or a rollback lands nothing:
//! the failed-action toast with its message.
//!
//! An `exponential` call (#VAPP-340) is a format 6 typed action
//! (`exponential_<noun>_<op>`), gated as a press of one is (the app's
//! grants, else the consent window) and run as the viewer: a `read` op during
//! the run (the run replays with the answers it has), an effect gated before
//! the commit and run after it, before the toasts.

use std::rc::Rc;

use eengine_plan::{plan, RunInputs, Step, MAX_PORT_READS};
pub(crate) use eengine_plan::{project, Projected};
use eui_gpui::runtime::{ExpressActionHook, ExpressActionPlan, ExpressActionRequest};
use gpui::{App, Task};
use serde_json::{json, Map, Value};

use crate::toast::{self, Toast};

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
        // #VAPP-328: the action's own inputs: the team zone's day, the member.
        let team = sync::Store::try_global(cx).and_then(|s| s.collections().apps.read(cx).get(app_id.as_str())?.team_id.clone());
        let offset = crate::exponential_ui_host::host_zone(team.as_deref(), cx)(now_ms as f64);
        let today = chrono::DateTime::from_timestamp_millis(now_ms + i64::from(offset) * 60_000).map(|t| t.format("%Y-%m-%d").to_string());
        let me = crate::queries::active_account(cx).map(|a| a.user_id);
        let device = crate::device_page::this_device_row_id(cx).unwrap_or_else(|| "desktop".into());
        let (app_id, envelope, navigate, exponential, request) = (app_id.clone(), envelope.clone(), navigate.clone(), exponential.clone(), request.clone());
        let info = move |call: &Value| eui_gpui::runtime::FunctionCallInfo {
            surface_id: request.surface_id.clone(),
            component_id: String::new(),
            name: call["function"].as_str().unwrap_or_default().to_string(),
            args: call["args"].clone(),
        };
        cx.spawn(async move |cx| {
            let inputs = RunInputs { now_ms, rand_hex: &rand_hex, device: &device, today: today.as_deref(), me: me.as_deref(), devices: &[] };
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
    use eengine_plan::{batch_write, Planned, Refused};

    fn envelope() -> Value {
        serde_json::from_str(include_str!("../../../../../samples/apps/v7/time-tracker/package.json")).unwrap()
    }

    const APP: &str = "5f0b6c1e-0000-4000-8000-000000000001";
    const ENTRY: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";

    fn rows() -> Vec<Value> {
        vec![json!({ "id": ENTRY, "kind": "entry", "data": { "date": "2026-11-12", "hours": 7.5, "note": "Review", "minutes": 450 } })]
    }

    fn done(step: Result<Step, Refused>) -> Planned {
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

    /// A number no host stores yet would be given out twice.
    #[test]
    fn a_seq_number_lands_nothing() {
        let env = json!({ "format": "exponential-app", "version": 7, "kind": "app", "id": "acme-seq", "packageVersion": "1.0.0", "engine": 1, "name": "Seq", "body": {
            "catalogId": "https://ui.exponential.at/catalogs/core/v1",
            "ports": { "seq": { "kind": "seq", "ops": ["next"], "scope": {} }, "ui": { "kind": "ui", "ops": ["toast"], "scope": {} } },
            "actions": { "draw": { "params": [], "uses": ["seq", "ui"], "steps": [
                { "op": "port", "port": "seq", "call": "next", "args": { "name": "\"invoice\"" }, "let": "no" },
                { "op": "port", "port": "ui", "call": "toast", "args": { "message": "no" } }
            ] } },
            "templates": { "main": { "components": [{ "id": "root", "component": "Column", "children": [] }] } }
        } });
        let f: Value = serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/express-host.json")).unwrap();
        let words = f["seqRefused"].as_str().unwrap();
        assert_eq!(plan(APP, &env, &[], "draw", &json!({}), &inputs(), &[]), Err(Refused::Host(words.into())));
    }

    fn inputs() -> RunInputs<'static> {
        RunInputs { now_ms: 1_794_000_000_000, rand_hex: "ab".repeat(32).leak(), device: "d1", today: None, me: None, devices: &[] }
    }

    #[test]
    fn the_time_tracker_projects_a_marked_view() {
        let p = project(&envelope(), &[]).unwrap();
        assert_eq!(p.view["express"]["actions"], json!(["addProject", "edit", "log", "log_hours", "remove", "setTarget"]));
        assert!(p.view["records"].get("Entry").is_some());
        assert!(p.engine_body.get("exposes").is_none() && p.engine_body.get("actions").is_some());
        let issues = eui_core::host::validate_package(&p.view, &["https://ui.exponential.at/catalogs/exponential-app/v1"]);
        assert!(issues.is_empty(), "{issues:#?}");
    }

    #[test]
    fn the_view_lets_screens_call_the_declared_exponential_ops() {
        let p = project(&port_envelope(), &[]).unwrap();
        assert_eq!(p.view["functions"], json!(["records_*", "exponential_issues_list", "exponential_sessions_send"]));
    }

    #[test]
    fn a_format_6_package_is_refused() {
        assert_eq!(project(&json!({ "formatVersion": 6, "id": "x", "templates": {} }), &[]), Err("format".into()));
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

    /// #VAPP-328: an action that declares `today` and `me` gets the host's.
    #[test]
    fn the_host_fills_the_inputs_an_action_declares() {
        let mut env = envelope();
        env["body"]["actions"]["log"]["params"].as_array_mut().unwrap().iter_mut().find(|p| p["name"] == "date").unwrap()["name"] = json!("today");
        let text = env["body"]["actions"]["log"].to_string().replace("\"date\":\"date\"", "\"date\":\"today\"").replace("text(date)", "text(today)");
        env["body"]["actions"]["log"] = serde_json::from_str(&text).unwrap();
        let args = json!({ "hours": 1.5, "note": "", "project": "" });
        assert!(plan(APP, &env, &rows(), "log", &args, &inputs(), &[]).is_err());
        let p = done(plan(APP, &env, &rows(), "log", &args, &RunInputs { today: Some("2026-11-13"), me: Some("u1"), ..inputs() }, &[]));
        assert_eq!(p.writes[0]["data"]["date"], json!("2026-11-13"));
    }

    #[test]
    fn a_false_require_lands_nothing_with_its_message() {
        let args = json!({ "date": "2026-11-13", "hours": 0, "note": "", "project": "" });
        assert_eq!(plan(APP, &envelope(), &rows(), "log", &args, &inputs(), &[]), Err(Refused::App("Log more than 0 hours".into())));
    }

    #[test]
    fn batch_writes_follow_the_boundary_changes() {
        assert_eq!(batch_write(&json!({ "op": "delete", "kind": "Entry", "id": "x" })), Some(json!({ "op": "delete", "id": "x" })));
        assert_eq!(batch_write(&json!({ "op": "move", "kind": "Entry", "id": "x" })), None);
    }
}

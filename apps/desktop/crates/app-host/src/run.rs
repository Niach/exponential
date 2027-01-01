//! One app action through the format 7 engine (crate eengine-plan, as the
//! desktop app runs one): the `apps.records.batch` writes. Its `ui` effects
//! (a toast, the screen's draft) are the app's own screens' and are left out.

pub use eengine_plan::Refused;
use eengine_plan::{RunInputs, Step};
use serde_json::{json, Value};

/// Runs `action` of the app (`app_id` = its apps row; `envelope` = the
/// published format 7 package) over its `rows` (`{id, kind, data}`): the
/// writes to commit as one batch. Empty = nothing changes. What an action
/// reads from or calls in Exponential this screen can't do yet.
#[allow(clippy::too_many_arguments)]
pub fn plan(app_id: &str, envelope: &Value, rows: &[Value], action: &str, args: &Value, now_ms: i64, rand_hex: &str, device: &str) -> Result<Vec<Value>, Refused> {
    let rows: Vec<Value> = rows.iter().map(|r| json!({ "id": r["id"], "kind": r["kind"], "data": r["data"] })).collect();
    match eengine_plan::plan(app_id, envelope, &rows, action, args, &RunInputs { now_ms, rand_hex, device, today: None, me: None, devices: &[] }, &[])? {
        Step::Read(_) => Err(Refused::Host("the action reads from Exponential, which this screen can't do yet".into())),
        Step::Done(p) if !p.calls.is_empty() => Err(Refused::Host("the action calls Exponential, which this screen can't do yet".into())),
        Step::Done(p) => Ok(p.writes),
    }
}

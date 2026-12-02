//! #VAPP-324: a host's stored rows carry no computed fields (express-host.json
//! `hostState`): the JSON surface reads a package kind's row as packtest
//! does: computed fields skipped (ignored when sent), a missing stored
//! field = its default, else null; an unknown field is refused.

use eengine_express as ex;
use serde_json::{json, Value as Json};

struct NoPorts;
impl ex::PortHost for NoPorts {
    fn call(&mut self, _package: &str, _port: &str, _op: &str, _args: &Json) -> Result<Json, String> {
        Err("portUnavailable".into())
    }
}

fn body() -> Json {
    json!({
        "records": {"Entry": {"fields": {
            "hours": {"type": "Dec"},
            "note": {"type": "Text?"},
            "billable": {"type": "Bool", "default": true},
            "minutes": {"type": "Dec", "computed": "round(hours * 60)"}
        }}},
        "actions": {"bump": {"params": [{"name": "entry", "type": "Ref<Entry>"}], "steps": [
            {"op": "update", "target": "entry", "fields": {"hours": "entry.hours + 1"}}
        ]}}
    })
}

const ID: &str = "0123456789abcdef0123456789abcdef";

fn run(row: Json) -> Result<Json, String> {
    let req = json!({
        "package": "p@blake3:00", "body": body(), "state": {"Entry": [row]},
        "invocation": {"action": "bump", "args": {"entry": ID}, "origin": "gesture", "now": "2026-12-02T10:00:00.000Z", "rand": "ab".repeat(32), "device": "d"}
    });
    ex::run(&req.to_string(), &mut NoPorts).map(|s| serde_json::from_str(&s).unwrap())
}

#[test]
fn a_row_without_computed_fields_runs() {
    let got = run(json!({"id": ID, "hours": "2"})).unwrap();
    assert_eq!(got["outcome"], "committed", "{got}");
    let row = &got["state"]["Entry"][0];
    assert_eq!(row["hours"], "3");
    // a missing stored field: its default, else null; a computed one is never stored
    assert_eq!(row["billable"], true);
    assert_eq!(row["note"], Json::Null);
    assert!(row.get("minutes").is_none(), "{row}");
}

#[test]
fn a_sent_computed_field_is_ignored() {
    let got = run(json!({"id": ID, "hours": "2", "minutes": "120"})).unwrap();
    assert_eq!(got["outcome"], "committed", "{got}");
    assert!(got["state"]["Entry"][0].get("minutes").is_none());
}

#[test]
fn an_unknown_field_is_refused() {
    assert!(run(json!({"id": ID, "hours": "2", "hourz": "1"})).unwrap_err().contains("hourz"));
}

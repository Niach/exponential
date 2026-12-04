//! #EXP-2412 (domain core P1): replays `rows-hydration.json` on the
//! hand-written `domain::rows` structs and their `crate::hydrate` tolerant
//! deserializers. A case patches one column of its table's Electric-form base
//! row, the row deserializes through serde as the sync store hands it over,
//! and the probed column reads back. Today's Rust-only differences are the
//! fixture's `platforms.rust` overrides.

use domain::rows::{Attachment, DeviceRow, Issue, User};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/rows-hydration.json")).unwrap()
}

/// What a decode produced, in the fixture's outcome vocabulary.
#[derive(Debug)]
enum Outcome {
    Dropped,
    Decoded,
    Value(Value),
    UnknownEnum,
}

fn decode<T: DeserializeOwned>(row: Value, read: impl Fn(&T) -> Option<Outcome>) -> Outcome {
    match serde_json::from_value::<T>(row) {
        Err(_) => Outcome::Dropped,
        Ok(row) => read(&row).unwrap_or(Outcome::Decoded),
    }
}

fn wire_enum(wire: Option<&'static str>) -> Outcome {
    wire.map_or(Outcome::UnknownEnum, |value| Outcome::Value(json!(value)))
}

/// The probed columns, read off today's structs (`None` = not a probe: an
/// extra column the struct does not know).
fn hydrate(table: &str, column: &str, row: Value) -> Outcome {
    let v = |value: Value| Some(Outcome::Value(value));
    match table {
        "issues" => decode::<Issue>(row, |r| match column {
            "status_id" => v(json!(r.status_id)),
            "board_id" => v(json!(r.board_id)),
            "description" => v(json!(r.description)),
            "title" => v(json!(r.title)),
            "estimate" => v(json!(r.estimate)),
            "sort_order" => v(json!(r.sort_order)),
            "due_date" => v(json!(r.due_date)),
            "completed_at" => v(json!(r.completed_at)),
            "created_at" => v(json!(r.created_at)),
            "status" => Some(wire_enum(r.status.as_wire())),
            "priority" => Some(wire_enum(r.priority.as_wire())),
            "source" => v(json!(r.source)),
            _ => None,
        }),
        "attachments" => decode::<Attachment>(row, |r| match column {
            "size_bytes" => v(json!(r.size_bytes)),
            "as_file" => v(json!(r.as_file)),
            _ => None,
        }),
        "users" => decode::<User>(row, |r| match column {
            "email" => v(json!(r.email)),
            "created_at" => v(json!(r.created_at)),
            _ => None,
        }),
        "devices" => decode::<DeviceRow>(row, |r| match column {
            "active_sessions" => v(json!(r.active_sessions)),
            "sandbox" => v(json!(r.sandbox)),
            "launch_defaults" => v(json!(r.launch_defaults)),
            "agents" => v(json!(r.agents)),
            "shared_team_ids" => v(json!(r.shared_team_ids)),
            "sandbox_hosts" => v(json!(r.sandbox_hosts)),
            _ => None,
        }),
        other => panic!("no Rust row struct wired for probe table {other}"),
    }
}

/// JSON equality with numbers compared by value (`2` == `2.0`), exact for integers.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(x), Some(y)) => x == y,
            _ => x.as_f64() == y.as_f64(),
        },
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(key, x)| y.get(key).is_some_and(|y| same(x, y)))
        }
        _ => a == b,
    }
}

fn matches(outcome: &Outcome, expect: &Value) -> bool {
    match outcome {
        Outcome::Dropped => expect.get("dropped") == Some(&json!(true)),
        Outcome::Decoded => expect.get("decoded") == Some(&json!(true)),
        Outcome::UnknownEnum => expect.get("unknownEnum") == Some(&json!(true)),
        Outcome::Value(value) => expect.get("value").is_some_and(|want| same(value, want)),
    }
}

fn run(case: &Value, bases: &Value) -> Option<String> {
    let table = case["table"].as_str().unwrap();
    let column = case["column"].as_str().unwrap();
    let mut row = bases[table].clone();
    let cells = row.as_object_mut().unwrap();
    match case["kind"].as_str().unwrap() {
        "missing" => {
            cells.remove(column);
        }
        _ => {
            cells.insert(column.to_string(), case["wire"].clone());
        }
    }
    let expect = case["platforms"]["rust"]["expect"].as_object().map_or(&case["expect"], |_| &case["platforms"]["rust"]["expect"]);
    let outcome = hydrate(table, column, row);
    (!matches(&outcome, expect)).then(|| format!("{}: got {outcome:?}, want {expect}", case["name"].as_str().unwrap()))
}

#[test]
fn rows_hydration_replays_on_domain_rows() {
    let fixture = fixture();
    let bases = &fixture["baseRows"];
    let cases: Vec<&Value> = fixture["families"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|family| family["cases"].as_array().unwrap())
        .chain(fixture["extraColumns"].as_array().unwrap())
        .collect();
    assert!(cases.len() > 60, "{} cases", cases.len());
    let failures: Vec<String> = cases.iter().filter_map(|case| run(case, bases)).collect();
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn every_base_row_decodes_as_is() {
    let fixture = fixture();
    for table in ["issues", "attachments", "users", "devices"] {
        let outcome = hydrate(table, "", fixture["baseRows"][table].clone());
        assert!(matches!(outcome, Outcome::Decoded), "{table}: {outcome:?}");
    }
}

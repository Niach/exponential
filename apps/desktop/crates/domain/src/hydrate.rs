//! Tolerant hydrate deserializers (masterplan-v3 §5.5) — the `string → native`
//! coercion layer every typed row struct uses.
//!
//! The sync store pins ONE canonical storage form — TEXT — at bind time, but
//! wire-hydrated values can still surface as bare numbers / bools (Electric
//! delivers heterogeneous scalars) and SQLite hydration re-wraps TEXT/NULL as
//! JSON. These deserializers accept every form the four clients have seen in
//! the wild. Notably NOT `serde_with::BoolFromInt` (§5.5): a Postgres/Electric
//! boolean surfaces as `true`/`false`, `"t"`/`"f"`, `"true"`/`"false"`, or
//! `0`/`1` — all must hydrate.

use serde::Deserialize;
use serde_json::Value;

/// String-tolerant bool: accepts `"t"`/`"f"`/`"true"`/`"false"`/`"0"`/`"1"`
/// (any case), bare `0`/`1`, and real JSON bools (§5.5).
pub fn tolerant_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    value_to_bool(&value)
        .ok_or_else(|| serde::de::Error::custom(format!("not a tolerant bool: {value}")))
}

/// `Option` flavor of [`tolerant_bool`] — JSON `null` (or SQL `NULL` rewrapped
/// as JSON null by the store's hydrate read) hydrates to `None`.
pub fn tolerant_opt_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    value_to_bool(&value)
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom(format!("not a tolerant bool: {value}")))
}

/// EXP-1294: a NOT NULL boolean the UI branches on (`sessions.busy`,
/// `shared`, …): every [`tolerant_bool`] form, and `false` for null or
/// anything unparsable — a partial row reads "not busy", never a dropped row.
pub fn tolerant_bool_or_false<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value_to_bool(&value).unwrap_or(false))
}

fn value_to_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_i64() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        },
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "t" | "true" | "1" => Some(true),
            "f" | "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Tolerant i64: accepts bare numbers and their TEXT forms (`"1"` | `1` → 1).
pub fn tolerant_i64<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    value_to_i64(&value)
        .ok_or_else(|| serde::de::Error::custom(format!("not a tolerant i64: {value}")))
}

/// `Option` flavor of [`tolerant_i64`].
pub fn tolerant_opt_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    value_to_i64(&value)
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom(format!("not a tolerant i64: {value}")))
}

fn value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Tolerant f64: accepts bare numbers and their TEXT forms (`"1.5"` → 1.5).
pub fn tolerant_f64<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    value_to_f64(&value)
        .ok_or_else(|| serde::de::Error::custom(format!("not a tolerant f64: {value}")))
}

/// `Option` flavor of [`tolerant_f64`].
pub fn tolerant_opt_f64<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    value_to_f64(&value)
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom(format!("not a tolerant f64: {value}")))
}

fn value_to_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// #EXP-2445: a jsonb cell kept as its compact JSON TEXT and parsed only when
/// read ([`RawJson::value`]). A `serde_json::Value` tree costs ~20× its text
/// (every object an index map, every key its own allocation): 41,890 synced
/// `ci_jobs` held 335 MB as `Value`s against 52 MB on disk. Shared (`Arc`),
/// so the readers' per-render row clones stay cheap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawJson(std::sync::Arc<str>);

impl RawJson {
    /// The cell as its structured value (a parse per call: read it where it
    /// is shown, not per row of a list).
    pub fn value(&self) -> Value {
        serde_json::from_str(&self.0).unwrap_or(Value::Null)
    }

    /// The compact JSON text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A structured value kept as compact text (fixtures, hand-built rows).
    pub fn from_value(value: &Value) -> Self {
        Self(serde_json::to_string(value).unwrap_or_else(|_| "null".into()).into())
    }
}

/// #EXP-2445: [`tolerant_opt_json`]'s rules, kept as text ([`RawJson`]):
/// JSON `null` = `None`; a stored string that holds a JSON container is kept
/// verbatim (validated, unknown fields and all); any other string stays a
/// JSON string; a wire-delivered value is serialized compactly.
pub fn tolerant_opt_raw_json<'de, D>(deserializer: D) -> Result<Option<RawJson>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(match value {
        Value::Null => None,
        Value::String(s) => {
            let container = matches!(s.trim_start().as_bytes().first(), Some(b'{') | Some(b'['))
                && serde_json::from_str::<serde::de::IgnoredAny>(&s).is_ok();
            Some(if container { RawJson(s.trim().into()) } else { RawJson::from_value(&Value::String(s)) })
        }
        other => Some(RawJson::from_value(&other)),
    })
}

/// Tolerant jsonb: the store pins ONE canonical storage form — TEXT — so a
/// `jsonb` column (e.g. `issue_events.payload`) hydrates from SQLite as a
/// STRING holding serialized JSON. Re-parse it back into the structured value;
/// wire-delivered objects/arrays pass through untouched; JSON `null` hydrates
/// to `None`; a string that is not a JSON container stays a string (never
/// invent structure).
pub fn tolerant_opt_json<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(match value {
        Value::Null => None,
        Value::String(s) => {
            let parsed = match s.trim_start().as_bytes().first() {
                Some(b'{') | Some(b'[') => serde_json::from_str::<Value>(&s).ok(),
                _ => None,
            };
            Some(parsed.unwrap_or(Value::String(s)))
        }
        other => Some(other),
    })
}

/// FEED-33: a Postgres `uuid[]` column (`devices.shared_team_ids`). Electric
/// ships the cell as the array TEXT literal inside a JSON string
/// (`"{a,b}"`, `"{}"` when empty), the store re-wraps that unchanged, and a
/// hand-built fixture may hand over a real JSON array. Anything else (null,
/// absent, garbage) reads as EMPTY: a device the row cannot describe is
/// simply not shared, never a dropped row.
pub fn tolerant_id_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value_to_id_list(&value))
}

/// #EXP-1715: a nullable `uuid[]` cell (`sessions.scope_team_ids`): null,
/// absent, empty or garbage = `None`, else the ids ([`tolerant_id_list`]'s
/// wire forms).
pub fn tolerant_opt_id_list<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    let ids = value_to_id_list(&value);
    Ok((!ids.is_empty()).then_some(ids))
}

/// #NEW-49: `sessions.watching` (jsonb `[{id, kind, subjectId, label, at?}]`,
/// a SQLite TEXT cell re-parses): null, absent or garbage = empty; an entry
/// that is no watch drops alone, unknown kinds stay.
pub fn tolerant_watching<'de, D>(deserializer: D) -> Result<Vec<crate::rows::SessionWatch>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = tolerant_opt_json(deserializer)?;
    Ok(match value {
        Some(Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value::<crate::rows::SessionWatch>(item).ok())
            .filter(|watch| !watch.id.is_empty())
            .collect(),
        _ => Vec::new(),
    })
}

/// #EXP-1943: `sessions.voice_call` (jsonb, or a SQLite TEXT cell); null,
/// absent or unparsable = not a call.
pub fn tolerant_voice_call<'de, D>(deserializer: D) -> Result<Option<crate::rows::VoiceCall>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = tolerant_opt_json(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value::<crate::rows::VoiceCall>(value).ok()))
}

fn value_to_id_list(value: &Value) -> Vec<String> {
    let clean = |raw: &str| {
        let id = raw.trim().trim_matches('"').trim();
        (!id.is_empty()).then(|| id.to_string())
    };
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().and_then(clean))
            .collect(),
        Value::String(s) => {
            let text = s.trim();
            // A JSON array stored as TEXT (the jsonb path) parses first.
            if text.starts_with('[') {
                return serde_json::from_str::<Value>(text)
                    .map(|v| value_to_id_list(&v))
                    .unwrap_or_default();
            }
            let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
                return Vec::new();
            };
            inner.split(',').filter_map(clean).collect()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tolerant_watching_reads_every_wire_form() {
        let parse = |watching: Value| {
            let row: crate::rows::SessionRow =
                serde_json::from_value(json!({"id": "s1", "watching": watching})).expect("the row survives");
            row.watching.iter().map(|watch| (watch.id.clone(), watch.kind.clone(), watch.label.clone())).collect::<Vec<_>>()
        };
        let one = json!([
            {"id": "w1", "kind": "pr_checks", "subjectId": "p1", "label": "CI #1130"},
            {"id": "w2", "kind": "someday", "subjectId": null, "label": "Later", "at": null},
            {"kind": "at", "label": "no id"},
            42
        ]);
        let expected = vec![
            ("w1".to_string(), "pr_checks".to_string(), "CI #1130".to_string()),
            ("w2".to_string(), "someday".to_string(), "Later".to_string()),
        ];
        assert_eq!(parse(one.clone()), expected, "an array; unknown kinds stay, garbage entries drop");
        assert_eq!(parse(Value::String(one.to_string())), expected, "a SQLite TEXT cell re-parses");
        for empty in [Value::Null, json!("garbage"), json!({"id": "w1"}), json!(7), json!([])] {
            assert!(parse(empty.clone()).is_empty(), "{empty}");
        }
        let absent: crate::rows::SessionRow = serde_json::from_value(json!({"id": "s1"})).unwrap();
        assert!(absent.watching.is_empty());
    }

    #[test]
    fn tolerant_bool_accepts_all_wire_forms() {
        #[derive(Deserialize)]
        struct T {
            #[serde(deserialize_with = "tolerant_bool")]
            v: bool,
        }
        for (input, expected) in [
            (json!({"v": "t"}), true),
            (json!({"v": "f"}), false),
            (json!({"v": "true"}), true),
            (json!({"v": "false"}), false),
            (json!({"v": "TRUE"}), true),
            (json!({"v": "0"}), false),
            (json!({"v": "1"}), true),
            (json!({"v": 0}), false),
            (json!({"v": 1}), true),
            (json!({"v": true}), true),
            (json!({"v": false}), false),
        ] {
            let t: T = serde_json::from_value(input.clone()).unwrap_or_else(|e| {
                panic!("{input} should deserialize: {e}");
            });
            assert_eq!(t.v, expected, "{input}");
        }
        assert!(serde_json::from_value::<T>(json!({"v": "yes"})).is_err());
        assert!(serde_json::from_value::<T>(json!({"v": 2})).is_err());
    }

    #[test]
    fn tolerant_numbers_accept_text_and_bare_forms() {
        #[derive(Deserialize)]
        struct T {
            #[serde(deserialize_with = "tolerant_i64")]
            n: i64,
            #[serde(deserialize_with = "tolerant_opt_f64")]
            s: Option<f64>,
            #[serde(deserialize_with = "tolerant_opt_bool")]
            b: Option<bool>,
        }
        let t: T = serde_json::from_value(json!({"n": "1", "s": "1.5", "b": "t"})).unwrap();
        assert_eq!((t.n, t.s, t.b), (1, Some(1.5), Some(true)));
        let t: T = serde_json::from_value(json!({"n": 1, "s": 1.5, "b": null})).unwrap();
        assert_eq!((t.n, t.s, t.b), (1, Some(1.5), None));
        let t: T = serde_json::from_value(json!({"n": 1.0, "s": null, "b": true})).unwrap();
        assert_eq!((t.n, t.s, t.b), (1, None, Some(true)));
    }

    #[test]
    fn tolerant_json_reparses_text_stored_containers() {
        #[derive(Deserialize)]
        struct T {
            #[serde(default, deserialize_with = "tolerant_opt_json")]
            p: Option<Value>,
        }
        // The store's TEXT form of a jsonb object re-parses to the object.
        let t: T = serde_json::from_value(json!({"p": "{\"to\":\"done\"}"})).unwrap();
        assert_eq!(t.p, Some(json!({"to": "done"})));
        // Wire-delivered objects pass through.
        let t: T = serde_json::from_value(json!({"p": {"to": "done"}})).unwrap();
        assert_eq!(t.p, Some(json!({"to": "done"})));
        // Arrays re-parse too; plain strings stay strings; null → None.
        let t: T = serde_json::from_value(json!({"p": "[1,2]"})).unwrap();
        assert_eq!(t.p, Some(json!([1, 2])));
        let t: T = serde_json::from_value(json!({"p": "not json"})).unwrap();
        assert_eq!(t.p, Some(Value::String("not json".into())));
        let t: T = serde_json::from_value(json!({"p": null})).unwrap();
        assert_eq!(t.p, None);
        // A malformed container-looking string survives as its text.
        let t: T = serde_json::from_value(json!({"p": "{broken"})).unwrap();
        assert_eq!(t.p, Some(Value::String("{broken".into())));
    }
    /// FEED-33: the `uuid[]` cell in every wire form, plus everything that
    /// must read as "private".
    #[test]
    fn tolerant_id_list_accepts_pg_array_literals_and_json_arrays() {
        #[derive(Deserialize)]
        struct T {
            #[serde(default, deserialize_with = "tolerant_id_list")]
            v: Vec<String>,
        }
        let parse = |input: Value| -> Vec<String> {
            serde_json::from_value::<T>(input.clone())
                .unwrap_or_else(|e| panic!("{input} should deserialize: {e}"))
                .v
        };
        assert!(parse(json!({"v": "{}"})).is_empty());
        assert_eq!(parse(json!({"v": "{team-1}"})), vec!["team-1"]);
        assert_eq!(
            parse(json!({"v": "{7b62ba88-8dda-4166-9b8e-606acb5d1954,9836918a-8de3-4299-a167-1dc987a99f2b}"})),
            vec![
                "7b62ba88-8dda-4166-9b8e-606acb5d1954",
                "9836918a-8de3-4299-a167-1dc987a99f2b"
            ]
        );
        // Quoted elements and stray whitespace.
        assert_eq!(
            parse(json!({"v": "{ \"team-1\" , team-2 ,}"})),
            vec!["team-1", "team-2"]
        );
        // A real JSON array, and the same array TEXT-stored.
        assert_eq!(parse(json!({"v": ["team-1", "team-2"]})), vec!["team-1", "team-2"]);
        assert_eq!(parse(json!({"v": "[\"team-1\"]"})), vec!["team-1"]);
        // null / absent / garbage all mean private.
        assert!(parse(json!({"v": null})).is_empty());
        assert!(parse(json!({})).is_empty());
        assert!(parse(json!({"v": "not an array"})).is_empty());
        assert!(parse(json!({"v": 42})).is_empty());
        assert!(parse(json!({"v": [1, 2]})).is_empty());
    }
}

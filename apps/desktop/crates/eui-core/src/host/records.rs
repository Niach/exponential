//! VAPP-122: an app's RECORDS, its own data. The manifest declares every
//! kind with a JSON Schema SUBSET (`records: {<kind>: {schema}}`); a host
//! validates a record against it before it is stored. Mirrors
//! `packages/exponential-ui/src/host/records.ts` line by line;
//! `fixtures/host-router.json` `records` replays it.

use serde_json::Value;

use super::package::PackageIssue;

/// `^[a-z][a-z0-9_]{0,31}$`: a kind's name (catalog/host.json `package.records`).
pub fn is_record_kind(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase()) && name.len() <= 32 && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// #VAPP-324: `^[A-Z][A-Za-z0-9]{0,63}$`: a format 7 kind (`TimeEntry`),
/// allowed in a MARKED view ([`express_actions`]).
pub fn is_express_kind(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase()) && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric())
}

/// #VAPP-324: a MARKED view's engine actions: a format 7 app's screens
/// (`express: {actions: [names]}`, eengine-express `host::view`) carry the
/// marker; its kinds are PascalCase and a press `actions_<name>` names one
/// of these (run by the host's engine, no format 6 args). `None` = unmarked.
pub fn express_actions(pkg: &serde_json::Map<String, Value>) -> Option<Vec<&str>> {
    let list = pkg.get("express")?.as_object()?.get("actions")?.as_array()?;
    Some(list.iter().filter_map(Value::as_str).collect())
}

/// The keys every record row carries; a schema may not declare them.
pub const RECORD_RESERVED_KEYS: &[&str] = &["id", "createdAt", "updatedAt", "createdBy", "authorId", "author"];
pub const RECORD_FIELD_TYPES: &[&str] = &["string", "number", "integer", "boolean", "array"];
pub const RECORD_ITEM_TYPES: &[&str] = &["string", "number", "integer", "boolean"];
/// #VAPP-331: a MARKED (format 7, `express`) view's kinds also take `object`
/// (a field or a list item): a format 7 `File` or an embedded record kind,
/// whose values are JSON objects the engine checks; a format 6 package never
/// declares one.
pub const RECORD_EXPRESS_FIELD_TYPES: &[&str] = &["string", "number", "integer", "boolean", "array", "object"];
pub const RECORD_EXPRESS_ITEM_TYPES: &[&str] = &["string", "number", "integer", "boolean", "object"];
pub const RECORD_FORMATS: &[&str] = &["date", "date-time", "time", "attachment"];

/// eApps R7 (VAPP-221): the id of an `attachment` value
/// (`^/api/attachments/<lowercase uuid>$`), else `None`.
pub fn record_attachment_id(s: &str) -> Option<&str> {
    let id = s.strip_prefix("/api/attachments/")?;
    let b = id.as_bytes();
    let ok = b.len() == 36 && b.iter().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_digit() || (b'a'..=b'f').contains(c) });
    ok.then_some(id)
}

fn issue(path: impl Into<String>, message: impl Into<String>) -> PackageIssue {
    PackageIssue { path: path.into(), message: message.into() }
}

fn string_list(v: &Value) -> Option<Vec<&str>> {
    v.as_array().and_then(|list| list.iter().map(Value::as_str).collect())
}

fn non_empty_string_list(v: &Value) -> bool {
    string_list(v).is_some_and(|l| !l.is_empty())
}

/// VAPP-206: a create's data without its null fields: absent stays absent (a
/// patch keeps them: null clears a field).
pub fn without_nulls(data: &Value) -> Value {
    match data.as_object() {
        Some(m) => Value::Object(m.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect()),
        None => data.clone(),
    }
}

/// Every problem with a kind's schema, each with a JSON pointer under `at`.
pub fn validate_record_schema(schema: &Value, at: &str) -> Vec<PackageIssue> {
    validate_schema(schema, at, true, false)
}

/// #VAPP-331: a marked (format 7) view's kind: also `object` fields and items.
pub fn validate_express_record_schema(schema: &Value, at: &str) -> Vec<PackageIssue> {
    validate_schema(schema, at, true, true)
}

/// VAPP-206: an action's params are no record: they may name a reserved key (`id`).
pub fn validate_params_schema(schema: &Value, at: &str) -> Vec<PackageIssue> {
    validate_schema(schema, at, false, false)
}

fn validate_schema(schema: &Value, at: &str, reserved: bool, express: bool) -> Vec<PackageIssue> {
    let mut issues = Vec::new();
    let (field_types, item_types) = if express { (RECORD_EXPRESS_FIELD_TYPES, RECORD_EXPRESS_ITEM_TYPES) } else { (RECORD_FIELD_TYPES, RECORD_ITEM_TYPES) };
    let Some((obj, properties)) = schema.as_object().filter(|o| o.get("type").and_then(Value::as_str) == Some("object")).and_then(|o| o.get("properties").and_then(Value::as_object).map(|p| (o, p))) else {
        return vec![issue(at, "a record schema is {type: \"object\", properties}")];
    };
    // Keys in sorted order (the TS reference sorts too): the issue order never
    // depends on how a host's JSON layer ordered the object.
    let mut names: Vec<&String> = properties.keys().collect();
    names.sort();
    for name in names {
        let field = &properties[name];
        let fp = format!("{at}/properties/{name}");
        if reserved && RECORD_RESERVED_KEYS.contains(&name.as_str()) {
            issues.push(issue(&fp, format!("{name} is a reserved record key")));
        }
        let Some(field) = field.as_object().filter(|f| f.get("type").and_then(Value::as_str).is_some_and(|t| field_types.contains(&t))) else {
            issues.push(issue(&fp, format!("a field is {{type: {}}}", field_types.join("|"))));
            continue;
        };
        let ty = field["type"].as_str().unwrap_or("");
        if let Some(e) = field.get("enum") {
            if !non_empty_string_list(e) || ty != "string" {
                issues.push(issue(format!("{fp}/enum"), "enum is a non-empty list of strings on a string field"));
            }
        }
        if ty == "array" {
            match field.get("items").and_then(Value::as_object).filter(|i| i.get("type").and_then(Value::as_str).is_some_and(|t| item_types.contains(&t))) {
                None => issues.push(issue(format!("{fp}/items"), format!("items is {{type: {}}}", item_types.join("|")))),
                Some(items) => {
                    if let Some(e) = items.get("enum") {
                        if !non_empty_string_list(e) || items["type"].as_str() != Some("string") {
                            issues.push(issue(format!("{fp}/items/enum"), "enum is a non-empty list of strings on a string item"));
                        }
                    }
                    if let Some(f) = items.get("format") {
                        if !f.as_str().is_some_and(|f| RECORD_FORMATS.contains(&f)) || items["type"].as_str() != Some("string") {
                            issues.push(issue(format!("{fp}/items/format"), format!("format is {} on a string item", RECORD_FORMATS.join("|"))));
                        }
                    }
                }
            }
        } else if field.get("items").is_some() {
            issues.push(issue(format!("{fp}/items"), "items belongs to an array field"));
        }
        if let Some(f) = field.get("format") {
            if !f.as_str().is_some_and(|f| RECORD_FORMATS.contains(&f)) || ty != "string" {
                issues.push(issue(format!("{fp}/format"), format!("format is {} on a string field", RECORD_FORMATS.join("|"))));
            }
        }
        for key in ["maxLength", "minimum", "maximum"] {
            if field.get(key).is_some_and(|v| !v.is_number()) {
                issues.push(issue(format!("{fp}/{key}"), format!("{key} is a number")));
            }
        }
    }
    if let Some(required) = obj.get("required") {
        match string_list(required) {
            None => issues.push(issue(format!("{at}/required"), "required is a list of field names")),
            Some(list) => {
                for (i, name) in list.iter().enumerate() {
                    if !properties.contains_key(*name) {
                        issues.push(issue(format!("{at}/required/{i}"), format!("{name} is not a declared field")));
                    }
                }
            }
        }
    }
    if obj.get("additionalProperties").is_some_and(|v| !v.is_boolean()) {
        issues.push(issue(format!("{at}/additionalProperties"), "additionalProperties is a boolean"));
    }
    issues
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

fn is_time(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    (b.len() == 5 && digits(0..2) && b[2] == b':' && digits(3..5)) || (b.len() == 8 && digits(0..2) && b[2] == b':' && digits(3..5) && b[5] == b':' && digits(6..8))
}

/// `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:\d{2})$`
fn is_date_time(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 17 || !is_date(&s[..10]) || b[10] != b'T' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| r.end <= b.len() && b[r].iter().all(u8::is_ascii_digit);
    if !(digits(11..13) && b[13] == b':' && digits(14..16)) {
        return false;
    }
    let mut i = 16;
    if b.get(i) == Some(&b':') {
        if !digits(i + 1..i + 3) {
            return false;
        }
        i += 3;
        if b.get(i) == Some(&b'.') {
            let start = i + 1;
            let mut j = start;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j == start {
                return false;
            }
            i = j;
        }
    }
    match b.get(i) {
        Some(b'Z') => i + 1 == b.len(),
        Some(b'+' | b'-') => i + 6 == b.len() && digits(i + 1..i + 3) && b[i + 3] == b':' && digits(i + 4..i + 6),
        _ => false,
    }
}

fn number_text(v: &Value) -> String {
    crate::json::to_js_string(v)
}

fn check_scalar(ty: &str, value: &Value, at: &str, field: &serde_json::Map<String, Value>) -> Vec<PackageIssue> {
    let mut issues = Vec::new();
    match ty {
        "string" => {
            let Some(s) = value.as_str() else { return vec![issue(at, "a string")] };
            if let Some(list) = field.get("enum").and_then(string_list) {
                if !list.contains(&s) {
                    issues.push(issue(at, format!("one of {}", list.join("|"))));
                }
            }
            if let Some(max) = field.get("maxLength").and_then(Value::as_f64) {
                if (s.chars().count() as f64) > max {
                    issues.push(issue(at, format!("at most {} characters", number_text(&field["maxLength"]))));
                }
            }
            match field.get("format").and_then(Value::as_str) {
                Some("date") if !is_date(s) => issues.push(issue(at, "a date (YYYY-MM-DD)")),
                Some("date-time") if !is_date_time(s) => issues.push(issue(at, "a date-time (ISO 8601)")),
                Some("time") if !is_time(s) => issues.push(issue(at, "a time (HH:MM)")),
                Some("attachment") if record_attachment_id(s).is_none() => issues.push(issue(at, "an attachment (/api/attachments/<id>)")),
                _ => {}
            }
            issues
        }
        "number" | "integer" => {
            let Some(n) = value.as_f64().filter(|n| n.is_finite()) else { return vec![issue(at, "a number")] };
            if ty == "integer" && n.fract() != 0.0 {
                return vec![issue(at, "an integer")];
            }
            if let Some(min) = field.get("minimum").and_then(Value::as_f64) {
                if n < min {
                    issues.push(issue(at, format!("at least {}", number_text(&field["minimum"]))));
                }
            }
            if let Some(max) = field.get("maximum").and_then(Value::as_f64) {
                if n > max {
                    issues.push(issue(at, format!("at most {}", number_text(&field["maximum"]))));
                }
            }
            issues
        }
        "boolean" => {
            if value.is_boolean() {
                issues
            } else {
                vec![issue(at, "a boolean")]
            }
        }
        // #VAPP-331: a marked view's File or embedded record; the engine checks its shape.
        "object" => {
            if value.is_object() {
                issues
            } else {
                vec![issue(at, "an object")]
            }
        }
        _ => issues,
    }
}

/// Every problem with `data` against `schema` (a valid one): `/field`
/// pointers. A null or missing optional field passes; a required one does
/// not; a key the schema does not declare is refused unless
/// `additionalProperties` is true.
pub fn validate_record(schema: &Value, data: &Value) -> Vec<PackageIssue> {
    let Some(data) = data.as_object() else { return vec![issue("", "a record is an object")] };
    let mut issues = Vec::new();
    let properties = schema.get("properties").and_then(Value::as_object);
    let required: Vec<&str> = schema.get("required").and_then(string_list).unwrap_or_default();
    let mut names: Vec<&String> = properties.into_iter().flat_map(|p| p.keys()).collect();
    names.sort();
    for name in names {
        let Some(field) = properties.and_then(|p| p.get(name)).and_then(Value::as_object) else { continue };
        let value = data.get(name);
        if value.is_none_or(Value::is_null) {
            if required.contains(&name.as_str()) {
                issues.push(issue(format!("/{name}"), "required"));
            }
            continue;
        }
        let value = value.unwrap();
        let ty = field.get("type").and_then(Value::as_str).unwrap_or("");
        if ty == "array" {
            let Some(list) = value.as_array() else {
                issues.push(issue(format!("/{name}"), "a list"));
                continue;
            };
            if let Some(max) = field.get("maxLength").and_then(Value::as_f64) {
                if (list.len() as f64) > max {
                    issues.push(issue(format!("/{name}"), format!("at most {} items", number_text(&field["maxLength"]))));
                }
            }
            let fallback = serde_json::Map::from_iter([("type".to_string(), Value::String("string".into()))]);
            let items = field.get("items").and_then(Value::as_object).unwrap_or(&fallback);
            let item_type = items.get("type").and_then(Value::as_str).unwrap_or("string");
            let mut item_field = serde_json::Map::new();
            if let Some(e) = items.get("enum") {
                item_field.insert("enum".into(), e.clone());
            }
            if let Some(f) = items.get("format") {
                item_field.insert("format".into(), f.clone());
            }
            for (i, item) in list.iter().enumerate() {
                issues.extend(check_scalar(item_type, item, &format!("/{name}/{i}"), &item_field));
            }
            continue;
        }
        issues.extend(check_scalar(ty, value, &format!("/{name}"), field));
    }
    if schema.get("additionalProperties").and_then(Value::as_bool) != Some(true) {
        let mut keys: Vec<&String> = data.keys().collect();
        keys.sort();
        for key in keys {
            if !properties.is_some_and(|p| p.contains_key(key)) {
                issues.push(issue(format!("/{key}"), "not in the schema"));
            }
        }
    }
    issues
}

fn is_attachment_field(field: &Value) -> bool {
    match field.get("type").and_then(Value::as_str) {
        Some("array") => field.get("items").is_some_and(|i| i.get("type").and_then(Value::as_str) == Some("string") && i.get("format").and_then(Value::as_str) == Some("attachment")),
        Some("string") => field.get("format").and_then(Value::as_str) == Some("attachment"),
        _ => false,
    }
}

/// eApps R7 (VAPP-221): the attachment fields of a schema, sorted.
pub fn record_attachment_fields(schema: &Value) -> Vec<String> {
    let mut names: Vec<String> = schema.get("properties").and_then(Value::as_object).into_iter().flat_map(|p| p.iter().filter(|(_, f)| is_attachment_field(f)).map(|(n, _)| n.clone())).collect();
    names.sort();
    names
}

/// eApps R7 (VAPP-221): the attachment ids `data` references through the
/// schema's `attachment` fields, fields sorted, each id once in the order
/// first met; non-refs are skipped (`validate_record` names them).
pub fn record_attachment_ids(schema: &Value, data: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let Some(data) = data.as_object() else { return ids };
    let mut take = |v: &Value| {
        if let Some(id) = v.as_str().and_then(record_attachment_id) {
            if !ids.iter().any(|x| x == id) {
                ids.push(id.to_string());
            }
        }
    };
    for name in record_attachment_fields(schema) {
        let list_field = schema["properties"][&name]["type"].as_str() == Some("array");
        match data.get(&name) {
            Some(Value::Array(list)) if list_field => list.iter().for_each(&mut take),
            Some(v) if !list_field => take(v),
            _ => {}
        }
    }
    ids

}

/// eApps R5 (VAPP-219): a kind's `refs` (`{field: {kind} | "issue" | "member"}`),
/// each issue at `<at>/refs/<field>`: the field is a declared string field
/// (not an array), a `{kind}` names a declared kind of the package.
pub fn validate_record_refs(kind: &Value, at: &str, records: Option<&Value>) -> Vec<PackageIssue> {
    let Some(refs) = kind.get("refs") else { return Vec::new() };
    let Some(refs) = refs.as_object() else {
        return vec![issue(format!("{at}/refs"), r#"refs is {field: {kind} | "issue" | "member"}"#)];
    };
    let props = kind.get("schema").and_then(|s| s.get("properties")).and_then(Value::as_object);
    let mut names: Vec<&String> = refs.keys().collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut issues = Vec::new();
    for name in names {
        let fp = format!("{at}/refs/{name}");
        let target = &refs[name];
        match props.and_then(|p| p.get(name)) {
            Some(Value::Object(field)) => {
                if field.get("type").and_then(Value::as_str) != Some("string") {
                    issues.push(issue(&fp, "a ref is a string field"));
                }
            }
            _ => issues.push(issue(&fp, format!("{name} is not a declared field"))),
        }
        if matches!(target.as_str(), Some("issue" | "member")) {
            continue;
        }
        let target_kind = target.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("kind")).and_then(Value::as_str).filter(|k| !k.is_empty());
        let Some(target_kind) = target_kind else {
            issues.push(issue(&fp, r#"a ref is {kind}, "issue" or "member""#));
            continue;
        };
        if !records.and_then(Value::as_object).is_some_and(|r| r.contains_key(target_kind)) {
            issues.push(issue(format!("{fp}/kind"), format!("records:{target_kind} names no declared kind")));
        }
    }
    issues
}

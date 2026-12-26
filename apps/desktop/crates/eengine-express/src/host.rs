//! #VAPP-324: THE HOST BOUNDARY of a synced format 7 app, the Rust twin of
//! `packages/eengine/src/express-host.ts` (the spec is the `$comment` of
//! `packages/eengine/fixtures/express-host.json`, replayed by
//! `tests/host.rs`). Desktop, iOS and Android read a synced app with these
//! functions and nothing else:
//!
//! - [`view`]: a format 7 `app` envelope → the screens' package (the format 6
//!   shape every renderer paints) + the body's action names. An `Event` whose
//!   name is an action runs that action through [`crate::run`].
//! - [`state`]: stored `app_records` rows (format 6 JSON forms, lowercase
//!   kinds, uuid ids) → the engine's state.
//! - [`changes`]: a committed run's post state → the record writes, in
//!   stored forms (`apps.records.commit`).
//! - [`kind_name7`], [`stored_kind`]: kind spellings.
//!
//! Object key order: the `required` list of a record schema follows the
//! body's field order when `serde_json`'s `preserve_order` is on (every
//! native host: eengine-ffi and the desktop app pull it in through eui-core),
//! else field-name order. Nothing reads that list's order.

use alloc::borrow::ToOwned;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use eengine_core::value::{blake3, civil_from_days, days_from_civil, format_datetime, hex};
use serde_json::{json, Map, Number, Value as Json};

use crate::Bad;

/// The body keys the screens read, copied unchanged into the view.
pub const VIEW_KEYS: [&str; 10] =
    ["catalogId", "templates", "screens", "sources", "queries", "theme", "share", "exposes", "upstreams", "extensions"];

/// The body keys engine 1 parses (eengine-core `ir::parse_body`); a format 6
/// key the converter keeps for the hosts (`exposes`, `upstreams`,
/// `extensions`) is refused there, so a host hands the engine `engineBody`.
pub const ENGINE_BODY_KEYS: [&str; 14] =
    ["records", "fns", "invariants", "ports", "actions", "screens", "templates", "tests", "queryTests", "catalogId", "theme", "sources", "queries", "share"];

/// A format 6 kind (`time_entry`) → its format 7 name (`TimeEntry`); idempotent on PascalCase.
pub fn kind_name7(kind: &str) -> String {
    kind.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut cs = p.chars();
            let first = cs.next().unwrap_or_default();
            first.to_uppercase().chain(cs).collect::<String>()
        })
        .collect()
}

/// The stored spelling of a format 7 kind: the first stored kind whose
/// [`kind_name7`] is `kind`, else `kind` itself.
pub fn stored_kind(kind: &str, stored: &[String]) -> String {
    stored.iter().find(|s| kind_name7(s) == kind).cloned().unwrap_or_else(|| kind.to_owned())
}

fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// A stored id (uuid) → an engine `Ref` (32 lowercase hex); anything else unchanged.
pub fn ref_of(id: &str) -> String {
    if is_uuid(id) {
        id.replace('-', "").to_ascii_lowercase()
    } else {
        id.to_owned()
    }
}

/// An engine `Ref` → the stored id (uuid); anything else unchanged.
pub fn uuid_of(r: &str) -> String {
    if is_hex32(r) {
        format!("{}-{}-{}-{}-{}", &r[0..8], &r[8..12], &r[12..16], &r[16..20], &r[20..])
    } else {
        r.to_owned()
    }
}

/// The stored id of a `singleton` kind's record created by a run: stable per app and kind.
pub fn singleton_id(app: &str, kind: &str) -> String {
    let h = blake3(&[b"exp.singleton.v1\0", app.as_bytes(), b"\0", kind.as_bytes()]);
    uuid_of(&hex(&h)[..32])
}

/// A JSON number as Dec text: plain digits, no exponent (`1e-7` → `0.0000001`).
/// The same text as JavaScript's `String(n)` expanded (the shortest round trip).
pub fn dec_text(n: f64) -> String {
    if n == 0.0 {
        return "0".to_owned();
    }
    // Rust's `Display` for f64 is the shortest round-trip digits, never an exponent.
    format!("{n}")
}

/// A JSON number as the f64 JavaScript reads.
fn num_f64(n: &Number) -> f64 {
    n.as_f64().unwrap_or(0.0)
}

/// An f64 as the JSON number `JSON.stringify` writes (integral → an integer; non-finite → null).
fn js_number(f: f64) -> Json {
    if !f.is_finite() {
        return Json::Null;
    }
    if f.abs() < 9_007_199_254_740_992.0 && (f as i64) as f64 == f {
        return Json::Number(Number::from(f as i64));
    }
    Number::from_f64(f).map(Json::Number).unwrap_or(Json::Null)
}

/// JavaScript's `Number(text)` for decimal text (empty = 0, unreadable = NaN → null).
fn js_parse_number(s: &str) -> Json {
    let t = s.trim();
    if t.is_empty() {
        return js_number(0.0);
    }
    let ok = t.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'+' | b'e' | b'E'));
    match (ok, t.parse::<f64>()) {
        (true, Ok(f)) => js_number(f),
        _ => Json::Null,
    }
}

fn digits(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// An ISO 8601 date or date-time (`YYYY-MM-DD[THH:MM[:SS[.f…]]][Z|±HH:MM]`)
/// → epoch milliseconds, as `Date.parse` reads it (no offset = UTC here; the
/// stored forms always carry one).
pub fn parse_iso(s: &str) -> Option<i64> {
    let (date, rest) = match s.find(['T', 't', ' ']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let mut dp = date.split('-');
    let (y, m, d) = (dp.next()?, dp.next()?, dp.next()?);
    if dp.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (y, m, d) = (digits(y)? as i64, digits(m)?, digits(d)?);
    if !(1..=12).contains(&m) || d < 1 || d > 31 {
        return None;
    }
    let day = days_from_civil(y, m, d);
    if civil_from_days(day) != (y, m, d) {
        return None;
    }
    let mut ms = day * 86_400_000;
    let Some(rest) = rest else { return Some(ms) };
    let (time, offset) = match rest.find(['Z', 'z', '+', '-']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let (hms, frac) = match time.split_once('.') {
        Some((a, f)) => (a, Some(f)),
        None => (time, None),
    };
    let mut tp = hms.split(':');
    let h = digits(tp.next().filter(|p| p.len() == 2)?)?;
    let mi = digits(tp.next().filter(|p| p.len() == 2)?)?;
    let se = match tp.next() {
        Some(p) if p.len() == 2 => digits(p)?,
        Some(_) => return None,
        None => 0,
    };
    if tp.next().is_some() || h > 24 || mi > 59 || se > 59 || (h == 24 && (mi > 0 || se > 0)) {
        return None;
    }
    let mut milli = 0i64;
    if let Some(f) = frac {
        if f.is_empty() || !f.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let three: String = f.chars().chain(core::iter::repeat('0')).take(3).collect();
        milli = digits(&three)? as i64;
    }
    ms += h as i64 * 3_600_000 + mi as i64 * 60_000 + se as i64 * 1000 + milli;
    match offset {
        "" | "Z" | "z" => {}
        o => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let o = &o[1..];
            let (oh, om) = match o.split_once(':') {
                Some((a, b)) => (a, b),
                None if o.len() == 4 => (&o[..2], &o[2..]),
                None => return None,
            };
            if oh.len() != 2 || om.len() != 2 {
                return None;
            }
            ms -= sign * (digits(oh)? as i64 * 3_600_000 + digits(om)? as i64 * 60_000);
        }
    }
    Some(ms)
}

/// A field type without its `?`.
fn bare(t: &str) -> &str {
    t.strip_suffix('?').unwrap_or(t)
}

fn list_item(t: &str) -> Option<&str> {
    t.strip_prefix("List<").and_then(|r| r.strip_suffix('>'))
}

/// Stored JSON → the engine's JSON form of `type`.
fn to_engine(ty: &str, v: Option<&Json>) -> Json {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Json::Null };
    let t = bare(ty);
    match v {
        Json::Number(n) if t == "Dec" || t == "Money" => Json::String(dec_text(num_f64(n))),
        Json::String(s) if t == "DateTime" => match parse_iso(s) {
            Some(ms) => Json::String(format_datetime(ms)),
            None => v.clone(),
        },
        Json::String(s) if t.starts_with("Ref<") => Json::String(ref_of(s)),
        Json::Array(items) if list_item(t).is_some() => {
            let item = list_item(t).unwrap_or_default();
            Json::Array(items.iter().map(|x| to_engine(item, Some(x))).collect())
        }
        _ => v.clone(),
    }
}

/// The engine's JSON form → the stored format 6 JSON (Dec a number, Ref a uuid).
fn to_stored(ty: &str, v: Option<&Json>) -> Json {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Json::Null };
    let t = bare(ty);
    match v {
        Json::String(s) if t == "Dec" || t == "Money" => js_parse_number(s),
        Json::String(s) if t.starts_with("Ref<") => Json::String(uuid_of(s)),
        Json::Array(items) if list_item(t).is_some() => {
            let item = list_item(t).unwrap_or_default();
            Json::Array(items.iter().map(|x| to_stored(item, Some(x))).collect())
        }
        _ => v.clone(),
    }
}

/// #VAPP-331: the catalog of a view whose body names none (a compiled `.express` body).
pub const DEFAULT_CATALOG_ID: &str = "https://ui.exponential.at/catalogs/core/v1";

/// A format 7 field type → its format 6 record schema field. #VAPP-331: a
/// File or a kind the body declares (an embedded record) is an `object`,
/// which a marked view's renderers accept.
fn schema_field(ty: &str, kinds: &[&str]) -> Map<String, Json> {
    let t = bare(ty);
    let mut m = Map::new();
    if kinds.contains(&t) {
        m.insert("type".to_owned(), json!("object"));
        return m;
    }
    let mut put = |k: &str, v: Json| {
        m.insert(k.to_owned(), v);
    };
    match t {
        "Int" => put("type", json!("integer")),
        "Dec" | "Money" => put("type", json!("number")),
        "Bool" => put("type", json!("boolean")),
        "Date" => {
            put("type", json!("string"));
            put("format", json!("date"));
        }
        "DateTime" => {
            put("type", json!("string"));
            put("format", json!("date-time"));
        }
        "File" => put("type", json!("object")),
        _ => {
            if let Some(inner) = t.strip_prefix("enum(").and_then(|r| r.strip_suffix(')')) {
                put("type", json!("string"));
                put("enum", Json::Array(inner.split(',').map(|s| Json::String(s.trim().to_owned())).collect()));
            } else if let Some(item) = list_item(t) {
                put("type", json!("array"));
                put("items", Json::Object(schema_field(item, kinds)));
            } else {
                put("type", json!("string"));
            }
        }
    }
    m
}

fn kinds_of(body: &Json) -> Option<&Map<String, Json>> {
    body.get("records").and_then(Json::as_object)
}

/// A field's type, when the field is a stored (typed, non-computed) one.
fn stored_type(f: &Json) -> Option<&str> {
    let f = f.as_object()?;
    if f.contains_key("computed") {
        return None;
    }
    f.get("type")?.as_str()
}

fn stored_fields(k: &Json) -> Vec<(&str, &str)> {
    k.get("fields")
        .and_then(Json::as_object)
        .map(|fs| fs.iter().filter_map(|(n, f)| Some((n.as_str(), stored_type(f)?))).collect())
        .unwrap_or_default()
}

/// #VAPP-328: the HOST-FILLED field (express-host.json): a kind's `authorId:
/// Text?` is the row's author (`authorId`, else `createdBy`); never written
/// back, never in the view's schema.
pub const AUTHOR_FIELD: &str = "authorId";

fn is_author_field(name: &str, ty: &str) -> bool {
    name == AUTHOR_FIELD && ty == "Text?"
}

fn is_singleton(k: &Json) -> bool {
    k.get("singleton").and_then(Json::as_bool).unwrap_or(false)
}

/// A format 7 kind → its format 6 record kind (schema, computed, title, description, policy).
fn record_kind6(k: &Json, kinds: &[&str]) -> Json {
    let mut properties = Map::new();
    let mut required = Vec::new();
    let mut computed = Map::new();
    if let Some(fields) = k.get("fields").and_then(Json::as_object) {
        for (name, f) in fields {
            let Some(ty) = f.get("type").and_then(Json::as_str) else { continue };
            if let Some(Json::String(c)) = f.get("computed") {
                computed.insert(name.clone(), Json::String(c.clone()));
                continue;
            }
            if is_author_field(name, ty) {
                continue;
            }
            let mut field = schema_field(ty, kinds);
            if let Some(max) = f.get("max") {
                if field.get("type") == Some(&json!("array")) {
                    field.insert("maxLength".into(), max.clone());
                }
            }
            let default = f.get("default");
            if let Some(d) = default {
                field.insert("default".into(), to_stored(ty, Some(d)));
            }
            properties.insert(name.clone(), Json::Object(field));
            if !ty.ends_with('?') && default.is_none() {
                required.push(Json::String(name.clone()));
            }
        }
    }
    let mut schema = Map::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("properties".into(), Json::Object(properties));
    if !required.is_empty() {
        schema.insert("required".into(), Json::Array(required));
    }
    let mut out = Map::new();
    out.insert("schema".into(), Json::Object(schema));
    if !computed.is_empty() {
        out.insert("computed".into(), Json::Object(computed));
    }
    for key in ["title", "description", "policy"] {
        if let Some(v) = k.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    Json::Object(out)
}

/// The screens' package of a format 7 `app` envelope: `{ok, id, hash, actions, view, engineBody}`
/// (engineBody = the body restricted to [`ENGINE_BODY_KEYS`], what the engine runs),
/// else `{refused: "format" | "version" | "kind" | "body"}`.
pub fn view(envelope: &Json) -> Json {
    let refused = |why: &str| json!({ "refused": why });
    let Some(env) = envelope.as_object() else { return refused("format") };
    if env.get("format").and_then(Json::as_str) != Some("exponential-app") {
        return refused("format");
    }
    if env.get("version").and_then(Json::as_f64) != Some(7.0) {
        return refused("version");
    }
    if env.get("kind").and_then(Json::as_str) != Some("app") {
        return refused("kind");
    }
    let (Some(body @ Json::Object(b)), Some(id)) = (env.get("body"), env.get("id").and_then(Json::as_str)) else {
        return refused("body");
    };
    let mut v = Map::new();
    v.insert("formatVersion".into(), json!(6));
    v.insert("id".into(), json!(id));
    v.insert("name".into(), json!(env.get("name").and_then(Json::as_str).unwrap_or(id)));
    v.insert("version".into(), json!(env.get("packageVersion").and_then(Json::as_str).unwrap_or("0.0.0")));
    for key in ["description", "icon"] {
        if let Some(x) = env.get(key) {
            v.insert(key.into(), x.clone());
        }
    }
    for key in VIEW_KEYS {
        if let Some(x) = b.get(key) {
            v.insert(key.into(), x.clone());
        }
    }
    // #VAPP-316: the catalogs the app pins in `uses`, delivered in
    // `body.catalogs`: checked by hash and major, then carried as the view's
    // `catalogs` with their `extensions` pins (TS `resolveCatalogUses`).
    let delivered: Vec<Json> = b.get("catalogs").and_then(Json::as_array).cloned().unwrap_or_default();
    let resolved = match resolve_catalog_uses(envelope, &delivered) {
        Ok(r) => r,
        Err(why) => return refused(why),
    };
    if !resolved.catalogs.is_empty() {
        v.insert("catalogs".into(), Json::Array(resolved.catalogs));
        let mut ext: Vec<Json> = v.get("extensions").and_then(Json::as_array).cloned().unwrap_or_default();
        ext.extend(resolved.extensions);
        v.insert("extensions".into(), Json::Array(ext));
        if !v.contains_key("theme") {
            if let Some(t) = resolved.theme {
                v.insert("theme".into(), t);
            }
        }
    }
    if !v.get("catalogId").and_then(Json::as_str).is_some_and(|c| !c.is_empty()) {
        v.insert("catalogId".into(), json!(DEFAULT_CATALOG_ID));
    }
    v.entry("templates").or_insert_with(|| json!({}));
    v.entry("sources").or_insert_with(|| json!([]));
    // The records host functions the converted templates call directly.
    v.insert("functions".into(), json!(["records_*"]));
    let kind_names: Vec<&str> = kinds_of(body).map(|ks| ks.keys().map(String::as_str).collect()).unwrap_or_default();
    let records: Map<String, Json> =
        kinds_of(body).map(|ks| ks.iter().map(|(k, x)| (k.clone(), record_kind6(x, &kind_names))).collect()).unwrap_or_default();
    v.insert("records".into(), Json::Object(records));
    let mut actions: Vec<&String> = b.get("actions").and_then(Json::as_object).map(|a| a.keys().collect()).unwrap_or_default();
    actions.sort();
    // The marker the renderers' package check reads: PascalCase kinds are
    // fine, and a press names one of these engine actions (no format 6 args).
    v.insert("express".into(), json!({ "actions": actions }));
    let engine_body: Map<String, Json> = ENGINE_BODY_KEYS.iter().filter_map(|k| Some(((*k).to_owned(), b.get(*k)?.clone()))).collect();
    json!({
        "ok": true,
        "id": id,
        "hash": env.get("hash").and_then(Json::as_str),
        "actions": actions,
        "view": Json::Object(v),
        "engineBody": Json::Object(engine_body),
    })
}

/// #VAPP-316: the extension catalog id a catalog package renders as.
pub fn catalog_extension_id(id: &str, major: u64) -> String {
    format!("https://ui.exponential.at/catalogs/packages/{id}/v{major}")
}

const CORE_CATALOG_ID: &str = "https://ui.exponential.at/catalogs/core/v1";

/// `blake3:` + hex over "exp.catalog.v1" + the JCS of the catalog without `hash`.
fn catalog_hash(c: &Map<String, Json>) -> String {
    let mut rest = c.clone();
    rest.remove("hash");
    let mut text = String::new();
    eengine_core::log::jcs(&Json::Object(rest), &mut text);
    format!("blake3:{}", hex(&blake3(&[b"exp.catalog.v1", text.as_bytes()])))
}

fn major_of(version: &str) -> Option<u64> {
    version.split('.').next()?.parse().ok()
}

/// A catalog envelope as the screens' catalog (TS `catalogFromEnvelope`).
pub fn catalog_from_envelope(env: &Json) -> Json {
    let empty = Map::new();
    let body = env.get("body").and_then(Json::as_object).unwrap_or(&empty);
    let id = env.get("id").and_then(Json::as_str).unwrap_or("");
    let version = env.get("packageVersion").and_then(Json::as_str).unwrap_or("0.0.0");
    let mut out = Map::new();
    out.insert("kind".into(), json!("catalog"));
    out.insert("id".into(), json!(catalog_extension_id(id, major_of(version).unwrap_or(0))));
    out.insert("name".into(), json!(env.get("name").and_then(Json::as_str).unwrap_or(id)));
    out.insert("version".into(), json!(version.split('-').next().unwrap_or(version)));
    out.insert("extends".into(), json!(CORE_CATALOG_ID));
    out.insert("components".into(), body.get("components").filter(|c| c.is_object()).cloned().unwrap_or_else(|| json!({})));
    for key in ["macros", "enums", "defs", "instructions"] {
        if let Some(x) = body.get(key) {
            out.insert(key.into(), x.clone());
        }
    }
    let uses: Vec<Json> = catalog_pins(env)
        .iter()
        .map(|(uid, major, _)| json!({ "id": catalog_extension_id(uid, *major), "version": format!("{major}.0.0") }))
        .collect();
    if !uses.is_empty() {
        out.insert("uses".into(), Json::Array(uses));
    }
    let hash = catalog_hash(&out);
    out.insert("hash".into(), json!(hash));
    Json::Object(out)
}

/// An envelope's `uses` of kind `catalog`: (id, major, hash).
fn catalog_pins(env: &Json) -> Vec<(String, u64, String)> {
    env.get("uses")
        .and_then(Json::as_array)
        .map(|l| {
            l.iter()
                .filter(|u| u.get("kind").and_then(Json::as_str) == Some("catalog"))
                .map(|u| {
                    (
                        u.get("id").and_then(Json::as_str).unwrap_or("").to_string(),
                        u.get("major").and_then(Json::as_u64).unwrap_or(u64::MAX),
                        u.get("hash").and_then(Json::as_str).unwrap_or("").to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What [`resolve_catalog_uses`] hands the view.
pub struct CatalogResolution {
    pub catalogs: Vec<Json>,
    pub extensions: Vec<Json>,
    pub theme: Option<Json>,
}

/// #VAPP-316 (TS `resolveCatalogUses`): the delivered catalog envelopes each
/// load (kind `catalog`) with their content address, every catalog pin of the
/// app and of each catalog names one by id, hash and major; the used ones
/// (transitively, in delivered order) as screens' catalogs, the app's pins,
/// the first used catalog's theme. Err = the refusal code.
pub fn resolve_catalog_uses(app: &Json, installed: &[Json]) -> Result<CatalogResolution, &'static str> {
    let mut envs: Vec<&Json> = Vec::new();
    for env in installed {
        if !env.is_object() {
            return Err("catalogs");
        }
        let requires: BTreeSet<String> = env.get("requires").and_then(Json::as_array).map(|r| r.iter().filter_map(Json::as_str).map(str::to_string).collect()).unwrap_or_default();
        if eengine_core::envelope::load(env, &requires).is_err() || env.get("kind").and_then(Json::as_str) != Some("catalog") {
            return Err("catalogs");
        }
        if env.get("hash").and_then(Json::as_str) != Some(eengine_core::envelope::package_hash(env).as_str()) {
            return Err("catalogHash");
        }
        envs.push(env);
    }
    let id_of = |e: &Json| e.get("id").and_then(Json::as_str).unwrap_or("").to_string();
    for e in core::iter::once(app).chain(envs.iter().copied()) {
        for (uid, major, hash) in catalog_pins(e) {
            let Some(hit) = envs.iter().find(|x| id_of(x) == uid) else { return Err("usesMissing") };
            if hit.get("hash").and_then(Json::as_str) != Some(hash.as_str()) {
                return Err("usesHash");
            }
            if hit.get("packageVersion").and_then(Json::as_str).and_then(major_of) != Some(major) {
                return Err("usesMajor");
            }
        }
    }
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = catalog_pins(app).into_iter().map(|p| p.0).rev().collect();
    while let Some(uid) = stack.pop() {
        if !wanted.insert(uid.clone()) {
            continue;
        }
        if let Some(dep) = envs.iter().find(|x| id_of(x) == uid) {
            for p in catalog_pins(dep).into_iter().rev() {
                stack.push(p.0);
            }
        }
    }
    let used: Vec<&Json> = envs.iter().copied().filter(|e| wanted.contains(&id_of(e))).collect();
    let catalogs: Vec<Json> = used.iter().map(|e| catalog_from_envelope(e)).collect();
    let extensions: Vec<Json> = catalog_pins(app)
        .iter()
        .filter_map(|(uid, major, _)| {
            let ext = catalog_extension_id(uid, *major);
            let c = catalogs.iter().find(|c| c.get("id").and_then(Json::as_str) == Some(ext.as_str()))?;
            Some(json!({ "id": c["id"], "version": c["version"], "hash": c["hash"] }))
        })
        .collect();
    let theme = used.iter().find_map(|e| e.get("body").and_then(|b| b.get("theme")).cloned());
    Ok(CatalogResolution { catalogs, extensions, theme })
}

/// One stored row, read from `{id, kind, data}`.
struct Row<'a> {
    id: &'a str,
    kind: &'a str,
    data: Option<&'a Map<String, Json>>,
    /// The row's author: `authorId`, else `createdBy` (#VAPP-328).
    author: Option<&'a str>,
}

fn rows_of(rows: &Json) -> Result<Vec<Row<'_>>, Bad> {
    let list: &[Json] = match rows {
        Json::Null => &[],
        Json::Array(a) => a,
        _ => return Err("`rows`: a list".to_owned()),
    };
    list.iter()
        .map(|r| {
            let id = r.get("id").and_then(Json::as_str).ok_or("`rows[].id`: a string")?;
            let kind = r.get("kind").and_then(Json::as_str).ok_or("`rows[].kind`: a string")?;
            let author = r.get("authorId").and_then(Json::as_str).or_else(|| r.get("createdBy").and_then(Json::as_str));
            Ok(Row { id, kind, data: r.get("data").and_then(Json::as_object), author })
        })
        .collect::<Result<_, &str>>()
        .map_err(ToOwned::to_owned)
}

fn sort_by_id(list: &mut [Json]) {
    list.sort_by(|a, b| {
        let id = |r: &Json| r.get("id").map(|i| i.as_str().map(ToOwned::to_owned).unwrap_or_else(|| i.to_string()));
        id(a).cmp(&id(b))
    });
}

fn state_of(body: &Json, rows: &[Row<'_>]) -> BTreeMap<String, Vec<Json>> {
    let empty = Map::new();
    let kinds = kinds_of(body).unwrap_or(&empty);
    let mut state: BTreeMap<String, Vec<Json>> = BTreeMap::new();
    for row in rows {
        let kind = kind_name7(row.kind);
        let Some(k) = kinds.get(&kind) else { continue };
        let list = state.entry(kind).or_default();
        let id = if is_singleton(k) {
            if !list.is_empty() {
                continue;
            }
            "singleton".to_owned()
        } else {
            ref_of(row.id)
        };
        let mut rec = Map::new();
        rec.insert("id".into(), Json::String(id));
        for (name, ty) in stored_fields(k) {
            let v = if is_author_field(name, ty) { row.author.map_or(Json::Null, |a| Json::String(a.to_owned())) } else { to_engine(ty, row.data.and_then(|d| d.get(name))) };
            rec.insert(name.to_owned(), v);
        }
        list.push(Json::Object(rec));
    }
    for list in state.values_mut() {
        sort_by_id(list);
    }
    state
}

/// The engine ids (32 hex) of the stored rows [`state`] keeps as records
/// with their own id: declared kinds, not singletons.
fn stored_ids(body: &Json, rows: &[Row<'_>]) -> BTreeSet<String> {
    let empty = Map::new();
    let kinds = kinds_of(body).unwrap_or(&empty);
    rows.iter()
        .filter(|r| is_uuid(r.id) && kinds.get(&kind_name7(r.kind)).is_some_and(|k| !is_singleton(k)))
        .map(|r| ref_of(r.id))
        .collect()
}

/// A run's typed value → the screens' (format 6) JSON form (#VAPP-337): a
/// Dec → a JSON number (as [`changes`] writes it), a Ref → the stored uuid,
/// a Text naming a record of the run (`ids`: the engine ids, 32 hex) → its
/// stored uuid (a screen compares it with the uuids its sources show; any
/// other Text stays), lists and maps per item, everything else its engine
/// JSON form.
pub fn screen_value(v: &eengine_core::value::Value, ids: &BTreeSet<String>) -> Json {
    use eengine_core::value::Value;
    match v {
        Value::Dec(d) => js_parse_number(&d.to_text()),
        Value::Ref(_, id) => Json::String(uuid_of(id)),
        Value::Text(t) if is_hex32(t) && ids.contains(t) => Json::String(uuid_of(t)),
        Value::List(l) => Json::Array(l.iter().map(|x| screen_value(x, ids)).collect()),
        Value::Record(r) => Json::Object(r.iter().map(|(k, x)| (k.clone(), screen_value(x, ids))).collect()),
        other => eengine_core::value::to_json(other),
    }
}

/// Stored rows → the engine state of `body` (`{body, rows}` → `{Kind: [records]}`).
pub fn state(request: &Json) -> Result<Json, Bad> {
    let body = request.get("body").unwrap_or(&Json::Null);
    let rows = rows_of(request.get("rows").unwrap_or(&Json::Null))?;
    let st = state_of(body, &rows);
    Ok(Json::Object(st.into_iter().map(|(k, v)| (k, Json::Array(v))).collect()))
}

fn id_key(r: &Json) -> String {
    match r.get("id") {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Null) | None => "undefined".to_owned(),
        Some(other) => other.to_string(),
    }
}

/// A post-state field value as it is written: an OPTIONAL field's "" is no
/// value (null), as format 6's records_upsert stored it (VAPP-206): an
/// insert leaves it out, an update clears it; a required field keeps "".
fn written<'a>(ty: &str, v: Option<&'a Json>) -> &'a Json {
    static NULL: Json = Json::Null;
    match v {
        None => &NULL,
        Some(Json::String(s)) if s.is_empty() && ty.trim_end().ends_with('?') => &NULL,
        Some(x) => x,
    }
}

/// A committed run's post state against the stored rows it ran on → the
/// writes (`{app, body, rows, post}` → `{changes}`), by kind (sorted), then
/// id (sorted): deletes, updates, inserts.
pub fn changes(request: &Json) -> Result<Json, Bad> {
    let app = request.get("app").and_then(Json::as_str).ok_or("`app`: a string")?;
    let body = request.get("body").unwrap_or(&Json::Null);
    let rows = rows_of(request.get("rows").unwrap_or(&Json::Null))?;
    let post = match request.get("post") {
        Some(Json::Object(p)) => p.clone(),
        None | Some(Json::Null) => Map::new(),
        _ => return Err("`post`: an object".to_owned()),
    };
    let empty = Map::new();
    let kinds = kinds_of(body).unwrap_or(&empty);
    let pre = state_of(body, &rows);
    let mut stored_singleton: BTreeMap<String, &str> = BTreeMap::new();
    for row in &rows {
        let kind = kind_name7(row.kind);
        if kinds.get(&kind).is_some_and(is_singleton) && !stored_singleton.contains_key(&kind) {
            stored_singleton.insert(kind, row.id);
        }
    }
    let stored_id = |kind: &str, id: &str| -> String {
        if id == "singleton" {
            stored_singleton.get(kind).map(|s| (*s).to_owned()).unwrap_or_else(|| singleton_id(app, kind))
        } else {
            uuid_of(id)
        }
    };
    let all_kinds: BTreeSet<&String> = pre.keys().chain(post.keys()).collect();
    let mut out = Vec::new();
    let no_rows = Vec::new();
    for kind in all_kinds {
        let Some(k) = kinds.get(kind) else { continue };
        let fields: Vec<(&str, &str)> = stored_fields(k).into_iter().filter(|(n, t)| !is_author_field(n, t)).collect();
        let before: BTreeMap<String, &Json> = pre.get(kind).unwrap_or(&no_rows).iter().map(|r| (id_key(r), r)).collect();
        let after: BTreeMap<String, &Json> =
            post.get(kind).and_then(Json::as_array).unwrap_or(&no_rows).iter().map(|r| (id_key(r), r)).collect();
        let ids: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        let (mut deletes, mut updates, mut inserts) = (Vec::new(), Vec::new(), Vec::new());
        for id in ids {
            match (before.get(id), after.get(id)) {
                (Some(_), None) => deletes.push(json!({ "op": "delete", "kind": kind, "id": stored_id(kind, id) })),
                (None, Some(b)) => {
                    let mut data = Map::new();
                    for (name, ty) in &fields {
                        let x = written(ty, b.get(*name));
                        if !x.is_null() {
                            data.insert((*name).to_owned(), to_stored(ty, Some(x)));
                        }
                    }
                    inserts.push(json!({ "op": "insert", "kind": kind, "id": stored_id(kind, id), "data": data }));
                }
                (Some(a), Some(b)) => {
                    let mut data = Map::new();
                    for (name, ty) in &fields {
                        let (x, y) = (a.get(*name).unwrap_or(&Json::Null), written(ty, b.get(*name)));
                        if x != y {
                            data.insert((*name).to_owned(), to_stored(ty, Some(y)));
                        }
                    }
                    if !data.is_empty() {
                        updates.push(json!({ "op": "update", "kind": kind, "id": stored_id(kind, id), "data": data }));
                    }
                }
                (None, None) => {}
            }
        }
        out.extend(deletes);
        out.extend(updates);
        out.extend(inserts);
    }
    Ok(json!({ "changes": out }))
}

/// An action's arguments in the engine's JSON forms (`{body, action, args,
/// rows?}` → the args): each declared param converted like [`state`]
/// converts a field (a Dec as a JSON number → Dec text, a Ref uuid → hex
/// always, a DateTime → ms Z, per List item); undeclared args unchanged, an
/// unknown action = the args unchanged (the engine refuses it); #VAPP-337: a
/// Text param (or a `List<Text>` item) holding a uuid → its 32 hex ONLY when
/// it names a stored row of `rows` (a converted `id == (param)` query
/// compares engine ids), any other uuid (a member id) stays text; an
/// optional param holding "" → null (format 6's VAPP-206 rule). A screen's
/// controls hold numbers and stored ids; the engine reads a Dec only as text.
pub fn args(request: &Json) -> Result<Json, Bad> {
    let action = request.get("action").and_then(Json::as_str).ok_or("`action`: a string")?;
    let mut args = match request.get("args") {
        Some(Json::Object(a)) => a.clone(),
        None | Some(Json::Null) => Map::new(),
        _ => return Err("`args`: an object".to_owned()),
    };
    let params = request.get("body").and_then(|b| b.get("actions")).and_then(|a| a.get(action)).and_then(|a| a.get("params")).and_then(Json::as_array);
    let ids = stored_ids(request.get("body").unwrap_or(&Json::Null), &rows_of(request.get("rows").unwrap_or(&Json::Null))?);
    // A stored row's id (any spelling of its uuid) → the engine's id; anything else unchanged.
    let row_ref = |v: &Json| match v {
        Json::String(s) if is_uuid(s) && ids.contains(&ref_of(s)) => Json::String(ref_of(s)),
        _ => v.clone(),
    };
    // #VAPP-360: `_cleared: List<Text>?` (the converter declares it) = the
    // optional params passed as "": an emptied field, not one left out.
    let mut emptied: Vec<Json> = Vec::new();
    for p in params.into_iter().flatten() {
        let (Some(name), Some(ty)) = (p.get("name").and_then(Json::as_str), p.get("type").and_then(Json::as_str)) else { continue };
        if let Some(v) = args.get(name) {
            if ty.ends_with('?') && v.as_str() == Some("") {
                emptied.push(Json::String(name.to_owned()));
            }
            // A Text param holding a stored record's id (a format 6 screen
            // passes the row's uuid; a Table's select a list of them): the
            // engine's ids are 32 hex, so `id == (param)` matches. Any other
            // uuid (a member id) is text.
            // An optional param left "" (an unpicked Select, an emptied
            // Input) is no value, as format 6 passed it (VAPP-206).
            let converted = match v {
                Json::String(s) if s.is_empty() && ty.ends_with('?') => Json::Null,
                _ if bare(ty) == "Text" => row_ref(v),
                Json::Array(items) if bare(ty) == "List<Text>" => Json::Array(items.iter().map(row_ref).collect()),
                _ => to_engine(ty, Some(v)),
            };
            args.insert(name.to_owned(), converted);
        }
    }
    let names_cleared = params.into_iter().flatten().any(|p| p.get("name").and_then(Json::as_str) == Some("_cleared") && p.get("type").and_then(Json::as_str) == Some("List<Text>?"));
    if names_cleared && !emptied.is_empty() && !args.contains_key("_cleared") {
        args.insert("_cleared".to_owned(), Json::Array(emptied));
    }
    // #VAPP-328: the action INPUTS (`inputs: {now, today, me}`): the param
    // `_<input>`, else `<input>`, declared with exactly the input's type and
    // absent from the args gets the host's value.
    if let Some(inputs) = request.get("inputs").and_then(Json::as_object) {
        for (input, ty) in [("now", "DateTime"), ("today", "Date"), ("me", "Text")] {
            let Some(v) = inputs.get(input).filter(|v| v.is_string()) else { continue };
            let declared = |n: &str| params.into_iter().flatten().any(|p| p.get("name").and_then(Json::as_str) == Some(n) && p.get("type").and_then(Json::as_str) == Some(ty));
            let under = format!("_{input}");
            let name = if declared(&under) { under } else if declared(input) { input.to_owned() } else { continue };
            if !args.contains_key(&name) {
                args.insert(name, to_engine(ty, Some(v)));
            }
        }
    }
    Ok(Json::Object(args))
}

/// [`args`] over JSON text.
pub fn args_json(request_json: &str) -> Result<String, Bad> {
    Ok(args(&parse(request_json, "request")?)?.to_string())
}

fn parse(text: &str, what: &str) -> Result<Json, Bad> {
    serde_json::from_str(text).map_err(|e| format!("{what}: {e}"))
}

/// [`view`] over JSON text (the bindings' surface).
pub fn view_json(envelope_json: &str) -> Result<String, Bad> {
    Ok(view(&parse(envelope_json, "envelope")?).to_string())
}

/// [`state`] over JSON text.
pub fn state_json(request_json: &str) -> Result<String, Bad> {
    Ok(state(&parse(request_json, "request")?)?.to_string())
}

/// [`changes`] over JSON text.
pub fn changes_json(request_json: &str) -> Result<String, Bad> {
    Ok(changes(&parse(request_json, "request")?)?.to_string())
}

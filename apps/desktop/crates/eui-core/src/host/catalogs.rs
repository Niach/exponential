//! #VAPP-316: catalogue extensions shipped IN a package (decision 8: macros
//! only). The twin of TS `src/host/catalogs.ts`: a package's `catalogs` are
//! extension catalogs of kind `catalog` whose components are all macros over
//! the core (and the extensions they `use`), content-addressed by `hash`
//! (`blake3:` over "exp.catalog.v1" + the RFC 8785 JSON without `hash`) and pinned from
//! `extensions` (`{id, version, hash}`). Templates read only their props, call
//! only pure core functions, re-emit only declared events, style with tokens
//! only and stay under the expansion caps. The package `theme` may be a theme
//! JSON that `extends` a built-in. `fixtures/host-package.json` `catalogs`
//! replays both.

use serde_json::Value;
use std::collections::{HashMap, HashSet};

use super::package::{version_satisfies, AvailableExtension, PackageIssue};
use super::signature::canonical_json;
use crate::catalog::{CatalogView, CORE};
use crate::types::ExtensionDef;

pub const CATALOG_KIND: &str = "catalog";
pub const CATALOG_HASH_PREFIX: &str = "blake3:";
pub const CATALOG_HASH_DOMAIN: &str = "exp.catalog.v1";
pub const MAX_PACKAGE_CATALOGS: usize = 8;
pub const MAX_CATALOG_PARTS: usize = 200;
pub const MAX_CATALOG_CHAIN: usize = 4;
const IMPURE_FUNCTIONS: &[&str] = &["set", "openUrl", "bind"];
const COLOR_FUNCTIONS: &[&str] = &["rgb", "rgba", "hsl", "hsla", "hwb", "lab", "lch", "oklab", "oklch", "color"];
const COLOR_KEYWORDS: &[&str] = &["transparent", "currentColor", "inherit"];
const SHAPE: &str = "a catalog is {kind: \"catalog\", id, name, version, extends, components, macros, hash}";

fn issue(path: impl Into<String>, message: impl Into<String>) -> PackageIssue {
    PackageIssue { path: path.into(), message: message.into() }
}

fn esc(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn is_semver(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p.len() == 1 || !p.starts_with('0')))
}

fn is_hash(h: &str) -> bool {
    h.strip_prefix(CATALOG_HASH_PREFIX).is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The content hash of a catalog: `blake3:` + hex over "exp.catalog.v1" +
/// its RFC 8785 JSON without `hash`.
pub fn catalog_hash(catalog: &serde_json::Map<String, Value>) -> String {
    let rest: serde_json::Map<String, Value> = catalog.iter().filter(|(k, _)| *k != "hash").map(|(k, v)| (k.clone(), v.clone())).collect();
    let digest = blake3::hash(format!("{CATALOG_HASH_DOMAIN}{}", canonical_json(&Value::Object(rest))).as_bytes());
    let mut out = String::from(CATALOG_HASH_PREFIX);
    for b in digest.as_bytes() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// `#rgb…` (3 to 8 hex digits) or `name(…)` for a CSS colour function.
fn is_color_literal(value: &str) -> bool {
    let t = value.trim();
    if let Some(hex) = t.strip_prefix('#') {
        return (3..=8).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    COLOR_FUNCTIONS.iter().any(|f| t.strip_prefix(f).is_some_and(|rest| rest.starts_with('(') && rest.ends_with(')')))
}

/// `//host…` or `scheme://…`.
fn is_url_literal(value: &str) -> bool {
    let t = value.trim_start();
    if t.starts_with("//") {
        return true;
    }
    let mut chars = t.char_indices();
    match chars.next() {
        Some((_, c)) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for (i, c) in chars {
        if c == ':' {
            return t[i + 1..].starts_with("//");
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '.' || c == '-') {
            return false;
        }
    }
    false
}

fn is_color_key(key: &str) -> bool {
    key == "color" || key.strip_suffix("Color").is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphabetic()))
}

/// The first impure value under `value` (see the TS `impurity`).
fn impurity(value: &Value, at: &str, key: Option<&str>) -> Option<PackageIssue> {
    match value {
        Value::String(s) => {
            if is_color_literal(s) {
                return Some(issue(at, format!("a catalog styles with theme tokens only ($color.*): {s}")));
            }
            if is_url_literal(s) {
                return Some(issue(at, format!("a catalog reaches no network: {s}")));
            }
            if key.is_some_and(is_color_key) && !s.starts_with('$') && !s.contains('{') && !COLOR_KEYWORDS.contains(&s.as_str()) {
                return Some(issue(at, format!("a catalog styles with theme tokens only ($color.*): {s}")));
            }
            None
        }
        Value::Array(items) => items.iter().enumerate().find_map(|(i, v)| impurity(v, &format!("{at}/{i}"), None)),
        Value::Object(map) => {
            if let Some(path) = map.get("@path") {
                if path.as_str().is_none_or(|p| p.starts_with('/')) {
                    return Some(issue(format!("{at}/@path"), "a catalog reads only its props: no data bindings"));
                }
            }
            if map.contains_key("functionCall") {
                return Some(issue(format!("{at}/functionCall"), "a catalog has no actions of its own"));
            }
            if let Some(name) = map.get("@call") {
                let pure = name.as_str().is_some_and(|n| !IMPURE_FUNCTIONS.contains(&n) && CORE.functions.names.iter().any(|x| x == n));
                if !pure {
                    let shown = match name {
                        Value::String(s) => s.clone(),
                        other => js_string(other),
                    };
                    return Some(issue(format!("{at}/@call"), format!("a catalog calls pure core functions only: {shown}")));
                }
            }
            map.iter().find_map(|(k, v)| impurity(v, &format!("{at}/{}", esc(k)), Some(k)))
        }
        _ => None,
    }
}

/// JS `String(value)` for the few non-string values a message names.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Object(_) => "[object Object]".into(),
        Value::Array(a) => a.iter().map(|v| if v.is_null() { String::new() } else { js_string(v) }).collect::<Vec<_>>().join(","),
        Value::String(s) => s.clone(),
    }
}

/// Every template part of a macro with its pointer below the macro.
fn macro_parts(def: &serde_json::Map<String, Value>) -> Vec<(&serde_json::Map<String, Value>, String)> {
    fn walk<'a>(node: &'a Value, at: String, out: &mut Vec<(&'a serde_json::Map<String, Value>, String)>) {
        let Some(n) = node.as_object() else { return };
        if !n.get("component").is_some_and(Value::is_string) {
            return;
        }
        out.push((n, at.clone()));
        if let Some(children) = n.get("children").and_then(Value::as_array) {
            for (i, c) in children.iter().enumerate() {
                walk(c, format!("{at}/children/{i}"), out);
            }
        }
        if let Some(slots) = n.get("slots").and_then(Value::as_object) {
            for (name, s) in slots {
                walk(s, format!("{at}/slots/{}", esc(name)), out);
            }
        }
        if let Some(t) = n.get("$template").and_then(Value::as_object) {
            if let Some(item) = t.get("item") {
                walk(item, format!("{at}/$template/item"), out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(root) = def.get("root") {
        walk(root, "/root".into(), &mut out);
    }
    if let Some(alts) = def.get("alternatives").and_then(Value::as_array) {
        for (i, a) in alts.iter().enumerate() {
            if let Some(root) = a.get("root") {
                walk(root, format!("/alternatives/{i}/root"), &mut out);
            }
        }
    }
    out
}

/// One bundled catalog's issues (pointers under `at`). `provided` = the
/// extensions it may `use` (the host's, then the catalogs bundled before it);
/// `open` = host catalog ids known without a definition.
pub fn validate_catalog_package(catalog: &Value, at: &str, provided: &[AvailableExtension], open: &[String]) -> Vec<PackageIssue> {
    let Some(c) = catalog.as_object() else { return vec![issue(at, SHAPE)] };
    let mut issues = Vec::new();
    if c.get("kind").and_then(Value::as_str) != Some(CATALOG_KIND) {
        issues.push(issue(format!("{at}/kind"), format!("kind is \"{CATALOG_KIND}\"")));
    }
    if !c.get("version").and_then(Value::as_str).is_some_and(is_semver) {
        issues.push(issue(format!("{at}/version"), "version is MAJOR.MINOR.PATCH"));
    }
    match c.get("hash").and_then(Value::as_str) {
        Some(h) if is_hash(h) => {
            let want = catalog_hash(c);
            if h != want {
                issues.push(issue(format!("{at}/hash"), format!("hash does not match the catalog's content ({want})")));
            }
        }
        _ => issues.push(issue(format!("{at}/hash"), "hash is blake3:<64 hex>")),
    }
    let components = c.get("components").and_then(Value::as_object);
    let macros_ok = c.get("macros").is_none_or(Value::is_object);
    let (Some(components), true, Some(id), true) = (components, macros_ok, c.get("id").and_then(Value::as_str), c.get("extends").is_some_and(Value::is_string)) else {
        issues.push(issue(at, SHAPE));
        return issues;
    };
    if provided.iter().any(|p| p.id == id) || open.iter().any(|o| o == id) {
        issues.push(issue(format!("{at}/id"), format!("catalog {id} is already provided")));
        return issues;
    }
    match serde_json::from_value::<ExtensionDef>(catalog.clone()) {
        Ok(def) => issues.extend(crate::extension::validate_extension(&def).into_iter().map(|e| issue(at, e))),
        Err(_) => {
            issues.push(issue(at, SHAPE));
            return issues;
        }
    }
    let mut used: Vec<&AvailableExtension> = Vec::new();
    let mut opened = false;
    if let Some(uses) = c.get("uses") {
        match uses.as_array() {
            None => issues.push(issue(format!("{at}/uses"), "uses is a list of {id, version}")),
            Some(list) => {
                for (i, u) in list.iter().enumerate() {
                    let ua = format!("{at}/uses/{i}");
                    let uid = u.get("id").and_then(Value::as_str);
                    let uv = u.get("version").and_then(Value::as_str).filter(|v| is_semver(v));
                    let (Some(uid), Some(uv), true) = (uid, uv, u.is_object()) else {
                        issues.push(issue(ua, "a use is {id, version}"));
                        continue;
                    };
                    let have = provided.iter().find(|p| p.id == uid);
                    let Some(have) = have else {
                        if open.iter().any(|o| o == uid) {
                            opened = true;
                        } else {
                            issues.push(issue(format!("{ua}/id"), format!("catalog {uid} is not available")));
                        }
                        continue;
                    };
                    if let Some(hv) = have.version.as_deref() {
                        if !version_satisfies(hv, uv) {
                            issues.push(issue(format!("{ua}/version"), format!("catalog {uid} {hv} does not satisfy ^{uv}")));
                        }
                    }
                    if have.components.is_none() {
                        opened = true;
                    }
                    used.push(have);
                }
            }
        }
    }
    let names: HashSet<&str> = provided.iter().flat_map(|p| p.components.iter().flatten().map(String::as_str)).collect();
    let own: Vec<&str> = components.keys().map(String::as_str).collect();
    for (name, component) in components {
        let ca = format!("{at}/components/{}", esc(name));
        if names.contains(name.as_str()) {
            issues.push(issue(&ca, format!("{name} is already defined by another catalog")));
        }
        let kind = component.get("kind");
        if kind.and_then(Value::as_str) != Some("macro") {
            let shown = kind.map(|k| k.as_str().map(str::to_string).unwrap_or_else(|| js_string(k))).unwrap_or_else(|| "undefined".into());
            issues.push(issue(format!("{ca}/kind"), format!("a catalog ships macros only: {name} is {shown}")));
        }
        if let Some(props) = component.get("props").and_then(Value::as_object) {
            for (prop, schema) in props {
                if schema.get("type").and_then(Value::as_str) == Some("componentId") {
                    issues.push(issue(format!("{ca}/props/{}/type", esc(prop)), "a catalog prop is data: components arrive through slots and children"));
                } else if schema.get("host").and_then(Value::as_bool) == Some(true) {
                    issues.push(issue(format!("{ca}/props/{}/host", esc(prop)), "a catalog prop is never host-filled"));
                }
            }
        }
    }
    let mut allowed: HashSet<&str> = CORE.components.keys().map(String::as_str).collect();
    allowed.extend(own.iter().copied());
    for u in &used {
        allowed.extend(u.components.iter().flatten().map(String::as_str));
    }
    let mut refs: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(macros) = c.get("macros").and_then(Value::as_object) {
        for (name, m) in macros {
            let ma = format!("{at}/macros/{}", esc(name));
            let Some(m) = m.as_object() else { continue };
            let parts = macro_parts(m);
            if parts.len() > MAX_CATALOG_PARTS {
                issues.push(issue(&ma, format!("{name} has {} parts; a catalog macro has at most {MAX_CATALOG_PARTS}", parts.len())));
            }
            let mut mine: Vec<String> = Vec::new();
            let events: Vec<&str> = components.get(name).and_then(|d| d.get("events")).and_then(Value::as_array).map(|e| e.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            for (part, pa) in &parts {
                let component = part.get("component").and_then(Value::as_str).unwrap_or_default();
                if !allowed.contains(component) && !opened {
                    issues.push(issue(format!("{ma}{pa}/component"), format!("{component} is no core component and no component of a catalog it uses")));
                }
                if own.contains(&component) && !mine.iter().any(|x| x == component) {
                    mine.push(component.to_string());
                }
                if part.contains_key("on") {
                    issues.push(issue(format!("{ma}{pa}/on"), "a catalog has no actions of its own"));
                }
                if let Some(on) = part.get("$on").and_then(Value::as_object) {
                    for (part_event, route) in on {
                        let event = match route {
                            Value::String(s) => Some(s.as_str()),
                            Value::Object(r) => r.get("event").and_then(Value::as_str),
                            _ => None,
                        };
                        let rp = format!("{ma}{pa}/$on/{}", esc(part_event));
                        match event {
                            Some(e) if !e.contains('{') && !part_event.contains('{') => {
                                if !events.contains(&e) {
                                    issues.push(issue(rp, format!("{name} re-emits only the events it declares: {e}")));
                                }
                            }
                            _ => issues.push(issue(rp, "a catalog routes literal event names only")),
                        }
                    }
                }
                if part.get("$template").is_some_and(Value::is_object) && !part["$template"].get("path").and_then(Value::as_str).is_some_and(|p| p.starts_with("{props.")) {
                    issues.push(issue(format!("{ma}{pa}/$template/path"), "a catalog reads only its props: the path is a prop expression"));
                }
                for key in ["props", "style", "$context", "$recipe", "$a11y", "$on", "$set", "$if", "$any", "$each", "$wrap"] {
                    if let Some(v) = part.get(key) {
                        if let Some(hit) = impurity(v, &format!("{ma}{pa}/{}", esc(key)), None) {
                            issues.push(hit);
                        }
                    }
                }
            }
            if let Some(passes) = m.get("$pass").and_then(Value::as_array) {
                for (i, pass) in passes.iter().enumerate() {
                    let pc = pass.get("component").and_then(Value::as_str).unwrap_or_default();
                    if !allowed.contains(pc) && !opened {
                        issues.push(issue(format!("{ma}/$pass/{i}/component"), format!("{pc} is no core component and no component of a catalog it uses")));
                    }
                    let mut probe = serde_json::Map::new();
                    for k in ["props", "style", "$if"] {
                        if let Some(v) = pass.get(k) {
                            probe.insert(k.to_string(), v.clone());
                        }
                    }
                    if let Some(hit) = impurity(&Value::Object(probe), &format!("{ma}/$pass/{i}"), None) {
                        issues.push(hit);
                    }
                }
            }
            refs.push((name.clone(), mine));
        }
    }
    // Own macros nest at most MAX_CATALOG_CHAIN deep, never in a cycle.
    let graph: HashMap<&str, &Vec<String>> = refs.iter().map(|(n, r)| (n.as_str(), r)).collect();
    let mut depth: HashMap<String, usize> = HashMap::new();
    fn chain(name: &str, graph: &HashMap<&str, &Vec<String>>, depth: &mut HashMap<String, usize>, visiting: &mut HashSet<String>) -> usize {
        if let Some(d) = depth.get(name) {
            return *d;
        }
        if visiting.contains(name) {
            return usize::MAX;
        }
        visiting.insert(name.to_string());
        let mut d = 1usize;
        for next in graph.get(name).map(|v| v.as_slice()).unwrap_or_default() {
            d = d.max(chain(next, graph, depth, visiting).saturating_add(1));
        }
        visiting.remove(name);
        depth.insert(name.to_string(), d);
        d
    }
    for (name, _) in &refs {
        let d = chain(name, &graph, &mut depth, &mut HashSet::new());
        if d == usize::MAX {
            issues.push(issue(format!("{at}/macros/{}", esc(name)), format!("{name} expands into itself")));
        } else if d > MAX_CATALOG_CHAIN {
            issues.push(issue(format!("{at}/macros/{}", esc(name)), format!("{name} nests {d} catalog macros; at most {MAX_CATALOG_CHAIN}")));
        }
    }
    issues
}

/// What a definition provides to a later catalog.
fn provides(def: &ExtensionDef) -> AvailableExtension {
    super::package::available_extensions(std::slice::from_ref(def)).remove(0)
}

/// A package's bundled catalogs: their issues (under `/catalogs`) and the
/// definitions of the valid ones, in order (what a host registers before it
/// installs the package). `host` = the host's own extensions.
pub fn package_catalogs(pkg: &Value, host: &[AvailableExtension], open: &[String]) -> (Vec<ExtensionDef>, Vec<PackageIssue>) {
    let Some(list) = pkg.get("catalogs") else { return (Vec::new(), Vec::new()) };
    let Some(list) = list.as_array() else { return (Vec::new(), vec![issue("/catalogs", "catalogs is a list of catalog packages")]) };
    let mut issues = Vec::new();
    if list.len() > MAX_PACKAGE_CATALOGS {
        issues.push(issue("/catalogs", format!("at most {MAX_PACKAGE_CATALOGS} catalogs")));
    }
    let mut defs: Vec<ExtensionDef> = Vec::new();
    for (i, catalog) in list.iter().take(MAX_PACKAGE_CATALOGS).enumerate() {
        let mut provided: Vec<AvailableExtension> = host.to_vec();
        provided.extend(defs.iter().map(provides));
        let found = validate_catalog_package(catalog, &format!("/catalogs/{i}"), &provided, open);
        if found.is_empty() {
            if let Ok(def) = serde_json::from_value::<ExtensionDef>(catalog.clone()) {
                defs.push(def);
            }
        }
        issues.extend(found);
    }
    (defs, issues)
}

/// The package's `theme` when it is a theme JSON: it `extends` a built-in
/// theme and loads clean against `view` (recipes for the core and the
/// extensions). A string stays the host's to resolve.
pub fn package_theme_issues(theme: Option<&Value>, view: &CatalogView) -> Vec<PackageIssue> {
    let Some(theme) = theme else { return Vec::new() };
    if theme.is_string() {
        return Vec::new();
    }
    let Some(t) = theme.as_object() else { return vec![issue("/theme", "theme is a built-in theme id or a theme JSON")] };
    if !t.get("extends").is_some_and(Value::is_string) {
        return vec![issue("/theme/extends", "a package theme extends a built-in theme")];
    }
    let refs = crate::themes::builtin_refs();
    let options = crate::theme::ThemeOptions { themes: &refs, view };
    match crate::theme::try_load_theme(theme, &options) {
        Ok(_) => Vec::new(),
        Err(found) => found.into_iter().map(|i| issue(format!("/theme/{}", i.path.split('.').map(esc).collect::<Vec<_>>().join("/")), i.message)).collect(),
    }
}

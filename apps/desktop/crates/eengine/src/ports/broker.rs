//! The host side of the port broker (docs/spec/apps.md A7): what the host
//! checks before a package loads, the grants consent produces, and the
//! check of every port call. The type-level load check (`uses`, declared ⊆
//! the kind's ops, scope keys, grants, `disabled` actions) is the core's,
//! on the IR (express-check.json `portCases`, #VAPP-312); this module adds
//! what only the host knows: its registered kinds and their value checks,
//! the installed apps behind `app` ports, and the scope of each call.
//! Pure; locked by ports.json `hostCheckCases`, `decideCases`,
//! `consentCases`, `withinCases` and `updateCases`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::contract::{strings, PORTS};
use crate::ports::decl::PortDecl;
use crate::ports::port::PortRegistry;

/// One port's grant (express-check.json `grants`): the ops and the scope
/// the person allowed, never more than declared (attenuation only).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortGrant {
    pub ops: Vec<String>,
    #[serde(default)]
    pub scope: Map<String, Value>,
}

/// Grants per binding name (absent = not granted).
pub type PortGrants = BTreeMap<String, PortGrant>;

/// The engine's own kinds (`app`, `seq`): never registered by a host.
pub fn engine_kind(kind: &str) -> bool {
    strings(&PORTS, "/engineKinds").iter().any(|k| k == kind)
}

/// Kinds granted without asking: they reach nothing outside the package (`seq`).
fn silent_kind(kind: &str) -> bool {
    strings(&PORTS, "/silentKinds").iter().any(|k| k == kind)
}

/// An installed package as the host sees it for `app` ports.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub hash: String,
    /// The records and actions it exports to importers.
    #[serde(default)]
    pub records: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    /// The app ids its own `app` ports target (for the cycle check).
    #[serde(default)]
    pub imports: Vec<String>,
}

/// The installed packages a host knows.
pub trait Installed {
    fn app(&self, id: &str) -> Option<InstalledApp>;
}

impl Installed for Vec<InstalledApp> {
    fn app(&self, id: &str) -> Option<InstalledApp> {
        self.iter().find(|a| a.id == id).cloned()
    }
}

/// One reason a package cannot load on this host (`path` = a JSON pointer into the body).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadIssue {
    pub code: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

fn issue(code: &str, path: String, detail: impl Into<String>) -> LoadIssue {
    LoadIssue { code: code.into(), path, detail: detail.into() }
}

/// Is `to` reachable from `from` over installed `app` ports?
fn reaches(installed: &dyn Installed, from: &str, to: &str, seen: &mut BTreeSet<String>) -> bool {
    if from == to {
        return true;
    }
    if !seen.insert(from.to_string()) {
        return false;
    }
    installed.app(from).is_some_and(|a| a.imports.iter().any(|next| reaches(installed, next, to, seen)))
}

/// THE HOST CHECK before install and load (`app` = the package's id),
/// ports in name order: a non-engine kind is registered here
/// (`portKindUnknown`), each op exists (`opUnknown`), the port accepts the
/// scope's values (`scopeInvalid`, detail = its message); an `app` port's
/// target is another app (`selfImport`), installed (`appNotInstalled`) with
/// the pinned hash (`appHash`), exporting every import (`importUnknown`),
/// and closes no cycle over installed `app` ports (`importCycle`).
pub fn host_check(app: &str, decls: &[PortDecl], registry: &PortRegistry, installed: &dyn Installed) -> Vec<LoadIssue> {
    let mut issues = Vec::new();
    for d in decls {
        let at = |rest: &str| format!("/ports/{}{rest}", d.name);
        if d.is_app() {
            let Some(target) = &d.target else {
                issues.push(issue("appNotInstalled", at("/target"), ""));
                continue;
            };
            if target.id == app {
                issues.push(issue("selfImport", at("/target/id"), ""));
                continue;
            }
            let Some(found) = installed.app(&target.id) else {
                issues.push(issue("appNotInstalled", at("/target/id"), target.id.clone()));
                continue;
            };
            if found.hash != target.hash {
                issues.push(issue("appHash", at("/target/hash"), found.hash.clone()));
                continue;
            }
            let imports = d.imports.clone().unwrap_or_default();
            for (i, r) in imports.records.iter().enumerate() {
                if !found.records.contains(r) {
                    issues.push(issue("importUnknown", at(&format!("/imports/records/{i}")), r.clone()));
                }
            }
            for (i, a) in imports.actions.iter().enumerate() {
                if !found.actions.contains(a) {
                    issues.push(issue("importUnknown", at(&format!("/imports/actions/{i}")), a.clone()));
                }
            }
            if reaches(installed, &target.id, app, &mut BTreeSet::new()) {
                issues.push(issue("importCycle", at("/target/id"), target.id.clone()));
            }
            continue;
        }
        if engine_kind(&d.kind) {
            continue;
        }
        let Some(port) = registry.get(&d.kind) else {
            issues.push(issue("portKindUnknown", at("/kind"), d.kind.clone()));
            continue;
        };
        let spec = port.spec();
        for (i, op) in d.ops.iter().enumerate() {
            if spec.op(op).is_none() {
                issues.push(issue("opUnknown", at(&format!("/ops/{i}")), op.clone()));
            }
        }
        if let Err(e) = port.check_scope(&Value::Object(d.scope.clone())) {
            issues.push(issue("scopeInvalid", at("/scope"), e.message));
        }
    }
    issues
}

/// Is `granted` within `declared`? Every granted key is declared, and its
/// value is the declared one or, for lists, a subset of it.
pub fn scope_within(granted: &Map<String, Value>, declared: &Map<String, Value>) -> bool {
    granted.iter().all(|(k, g)| match (declared.get(k), g) {
        (Some(Value::Array(d)), Value::Array(g)) => g.iter().all(|v| d.contains(v)),
        (Some(d), g) => d == g,
        (None, _) => false,
    })
}

/// Is a grant attenuation-only (`grantExceedsDeclared` otherwise)?
pub fn grant_within(decl: &PortDecl, grant: &PortGrant) -> bool {
    grant.ops.iter().all(|o| decl.ops.contains(o)) && scope_within(&grant.scope, &decl.scope)
}

/// The scope a call runs under: the declaration's, narrowed by the grant's keys.
pub fn effective_scope(decl: &PortDecl, grant: &PortGrant) -> Value {
    let mut scope = decl.scope.clone();
    for (k, v) in &grant.scope {
        scope.insert(k.clone(), v.clone());
    }
    Value::Object(scope)
}

/// The full grant of a declaration (what Allow on the sheet gives).
pub fn full_grant(decl: &PortDecl) -> PortGrant {
    PortGrant { ops: decl.ops.clone(), scope: decl.scope.clone() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VerdictKind {
    Call,
    Denied,
    Unknown,
    Unavailable,
}

/// The broker's answer to one port call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortVerdict {
    pub verdict: VerdictKind,
    pub reason: Option<String>,
}

fn verdict(kind: VerdictKind, reason: Option<&str>) -> PortVerdict {
    PortVerdict { verdict: kind, reason: reason.map(str::to_string) }
}

/// THE CALL CHECK, at every `port.op(args)` and again when the outbox
/// runs an effect: an undeclared binding = unknown `undeclaredPort`; an op
/// it does not declare (an `app` port: does not import) = denied
/// `undeclaredOp`; no grant = denied `portNotGranted`; an op outside the
/// grant = denied `opNotGranted` (an `app` port's grant covers its
/// imports); a kind this host lacks = unavailable; the call outside the
/// effective scope = denied `outOfScope: <message>`; else call.
pub fn port_decide(decls: &[PortDecl], grants: &PortGrants, registry: &PortRegistry, port: &str, op: &str, args: &Value) -> PortVerdict {
    let Some(d) = decls.iter().find(|d| d.name == port) else { return verdict(VerdictKind::Unknown, Some("undeclaredPort")) };
    if !d.callable().iter().any(|o| o == op) {
        return verdict(VerdictKind::Denied, Some("undeclaredOp"));
    }
    let Some(grant) = grants.get(port) else { return verdict(VerdictKind::Denied, Some("portNotGranted")) };
    if d.is_app() {
        return verdict(VerdictKind::Call, None);
    }
    if !grant.ops.iter().any(|o| o == op) {
        return verdict(VerdictKind::Denied, Some("opNotGranted"));
    }
    if engine_kind(&d.kind) {
        return verdict(VerdictKind::Call, None);
    }
    let Some(native) = registry.get(&d.kind) else { return verdict(VerdictKind::Unavailable, Some("unavailable")) };
    if let Err(e) = native.admits(&effective_scope(d, grant), op, args) {
        return PortVerdict { verdict: VerdictKind::Denied, reason: Some(format!("outOfScope: {}", e.message)) };
    }
    verdict(VerdictKind::Call, None)
}

fn copy(key: &str) -> String {
    PORTS["copy"][key].as_str().unwrap_or_default().to_string()
}

/// One consent line per binding the person decides: `(name, label, why)`.
fn consent_lines(decls: &[PortDecl], registry: &PortRegistry) -> Vec<(String, String, String)> {
    let mut lines = Vec::new();
    for d in decls.iter().filter(|d| !silent_kind(&d.kind)) {
        let label = if d.is_app() {
            let imports = d.imports.clone().unwrap_or_default();
            let target = d.target.as_ref().map_or(d.name.clone(), |t| t.id.clone());
            copy("appLine").replace("{app}", &target).replace("{actions}", &imports.actions.join(", "))
        } else {
            let (label, verbs, scope) = match registry.get(&d.kind) {
                Some(p) => {
                    let spec = p.spec();
                    let verbs: Vec<String> = d.ops.iter().map(|o| spec.op(o).map_or(o.clone(), |s| s.verb.clone())).collect();
                    (spec.label, verbs.join(", "), p.describe(&Value::Object(d.scope.clone())))
                }
                None => (d.kind.clone(), d.ops.join(", "), String::new()),
            };
            match (verbs.is_empty(), scope.is_empty()) {
                (true, true) => label,
                (true, false) => format!("{label} ({scope})"),
                (false, true) => format!("{label}: {verbs}"),
                (false, false) => format!("{label}: {verbs} ({scope})"),
            }
        };
        let why = if d.optional { format!("{} {}", d.why, copy("optional")).trim().to_string() } else { d.why.clone() };
        lines.push((d.name.clone(), label, why));
    }
    lines
}

/// THE CONSENT SHEET at install, generated from the ports: one Switch per
/// port the person decides (name order; `silentKinds` such as `seq` reach
/// nothing outside and are granted without a line), all on; the footer
/// Button answers `ports.consent {grants}`, dismissing answers
/// `ports.consent {dismissed: true}`. Only existing genUI components.
pub fn consent_sheet(app_name: &str, decls: &[PortDecl], registry: &PortRegistry) -> (Vec<Value>, Value) {
    let lines = consent_lines(decls, registry);
    let ids: Vec<String> = (0..lines.len()).map(|i| format!("port_{i}")).collect();
    let mut components = vec![json!({
        "id": "root", "component": "Drawer", "title": copy("sheetTitle").replace("{app}", app_name), "open": true, "side": "bottom",
        "children": ids, "slots": {"footer": "confirm"},
        "on": {"change": {"event": {"name": "ports.consent", "context": {"dismissed": true}}}}
    })];
    let mut grants = Map::new();
    for (i, (name, label, why)) in lines.iter().enumerate() {
        components.push(json!({
            "id": format!("port_{i}"), "component": "Switch", "name": name, "label": label, "description": why,
            "checked": {"@path": format!("/grants/{name}")}
        }));
        grants.insert(name.clone(), Value::Bool(true));
    }
    components.push(json!({"id": "confirm", "component": "Button", "label": copy("confirm"), "on": {"press": {"event": {"name": "ports.consent", "context": {"grants": {"@path": "/grants"}}}}}}));
    (components, json!({"grants": grants}))
}

/// The sheet's answer (`{binding: bool}`, the press is the gesture) →
/// grants: true = the full grant, anything else = none; `silentKinds`
/// always get theirs; names the package does not declare are ignored.
pub fn consent_grants(decls: &[PortDecl], answer: &Value) -> PortGrants {
    decls.iter().filter(|d| silent_kind(&d.kind) || answer.get(&d.name).and_then(Value::as_bool) == Some(true)).map(|d| (d.name.clone(), full_grant(d))).collect()
}

/// The required ports without a grant (non-empty = the install is refused, `portNotGranted`).
pub fn required_missing(decls: &[PortDecl], grants: &PortGrants) -> Vec<String> {
    decls.iter().filter(|d| !d.optional && !grants.contains_key(&d.name)).map(|d| d.name.clone()).collect()
}

/// A package update: a grant survives where the binding asks for no more
/// than was granted (same kind, ops ⊆ the granted ops, its scope within the
/// granted one; an `app` port: the same target and imports ⊆ before),
/// renewed as the new declaration's full grant so it never exceeds it.
/// Everything else is asked again; gone bindings drop.
pub fn grants_on_update(old: &[PortDecl], new: &[PortDecl], grants: &PortGrants) -> PortGrants {
    let mut next = PortGrants::new();
    for d in new {
        let (Some(o), Some(g)) = (old.iter().find(|o| o.name == d.name), grants.get(&d.name)) else { continue };
        if o.kind != d.kind {
            continue;
        }
        let keep = if d.is_app() {
            let (oi, ni) = (o.imports.clone().unwrap_or_default(), d.imports.clone().unwrap_or_default());
            o.target == d.target && ni.actions.iter().all(|a| oi.actions.contains(a)) && ni.records.iter().all(|r| oi.records.contains(r))
        } else {
            let granted = effective_scope(o, g);
            d.ops.iter().all(|op| g.ops.contains(op)) && scope_within(&d.scope, granted.as_object().expect("an object"))
        };
        if keep {
            next.insert(d.name.clone(), full_grant(d));
        }
    }
    next
}

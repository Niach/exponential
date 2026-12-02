//! The port broker: the check at LOAD (the package's declarations against
//! this host's registry and the installed apps) and at CALL (declared,
//! granted, inside the scope), the grants, and the consent sheet generated
//! from the ports. Pure; locked by ports.json `loadCases`, `decideCases`,
//! `consentCases` and `updateCases`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::broker::{GrantValue, VerdictKind};
use crate::contract::PORTS;
use crate::ports::decl::{AppImport, PortDecl, PortUse};
use crate::ports::port::{name_valid, PortRegistry};

/// Grants per binding name (absent = undecided).
pub type PortGrants = BTreeMap<String, GrantValue>;

/// An installed package as the broker sees it for `app` imports.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub hash: String,
    /// The key its signature verified with (the loader verified it).
    pub signer: String,
    /// The records and actions it exposes to importers.
    #[serde(default)]
    pub records: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    /// The app ids it imports itself (for the cycle check).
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

/// One reason a package does not load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadIssue {
    pub code: String,
    pub port: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

fn issue(code: &str, port: &str, detail: impl Into<String>) -> LoadIssue {
    LoadIssue { code: code.into(), port: port.into(), detail: detail.into() }
}

/// The load check's answer: `issues` refuse the package; `unused` are
/// declared ports or ops no action uses (minimality, a gate warning).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadReport {
    pub issues: Vec<LoadIssue>,
    pub unused: Vec<String>,
}

impl LoadReport {
    pub fn ok(&self) -> bool {
        self.issues.is_empty()
    }
}

/// Is `to` reachable from `from` over installed imports?
fn reaches(installed: &dyn Installed, from: &str, to: &str, seen: &mut BTreeSet<String>) -> bool {
    if from == to {
        return true;
    }
    if !seen.insert(from.to_string()) {
        return false;
    }
    installed.app(from).is_some_and(|a| a.imports.iter().any(|next| reaches(installed, next, to, seen)))
}

/// THE LOAD CHECK. `app` = the loading package's id; `uses` = every port
/// call the checker found in its actions. Order of issues: declarations in
/// order, then imports in order, then uses in order.
pub fn load_check(app: &str, decls: &[PortDecl], imports: &[AppImport], registry: &PortRegistry, installed: &dyn Installed, uses: &[PortUse]) -> LoadReport {
    let mut report = LoadReport::default();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut name_ok = |name: &str, report: &mut LoadReport| {
        if !name_valid(name) {
            report.issues.push(issue("badName", name, ""));
            false
        } else if !names.insert(name.to_string()) {
            report.issues.push(issue("duplicateName", name, ""));
            false
        } else {
            true
        }
    };
    for d in decls {
        name_ok(&d.name, &mut report);
        let Some(port) = registry.get(&d.kind) else {
            report.issues.push(issue("unknownKind", &d.name, d.kind.clone()));
            continue;
        };
        let spec = port.spec();
        if d.ops.is_empty() {
            report.issues.push(issue("noOps", &d.name, ""));
        }
        for op in &d.ops {
            if spec.op(op).is_none() {
                report.issues.push(issue("unknownOp", &d.name, op.clone()));
            }
        }
        if let Err(e) = port.check_scope(&d.scope) {
            report.issues.push(issue("badScope", &d.name, e.message));
        }
    }
    for i in imports {
        name_ok(&i.name, &mut report);
        if i.app == app {
            report.issues.push(issue("selfImport", &i.name, ""));
            continue;
        }
        let Some(target) = installed.app(&i.app) else {
            report.issues.push(issue("notInstalled", &i.name, i.app.clone()));
            continue;
        };
        if target.hash != i.hash {
            report.issues.push(issue("hashMismatch", &i.name, target.hash.clone()));
            continue;
        }
        if target.signer != i.signer {
            report.issues.push(issue("signerMismatch", &i.name, ""));
            continue;
        }
        for r in &i.records {
            if !target.records.contains(r) {
                report.issues.push(issue("notExposed", &i.name, r.clone()));
            }
        }
        for a in &i.actions {
            if !target.actions.contains(a) {
                report.issues.push(issue("notExposed", &i.name, a.clone()));
            }
        }
        if reaches(installed, &i.app, app, &mut BTreeSet::new()) {
            report.issues.push(issue("importCycle", &i.name, i.app.clone()));
        }
    }
    let mut used: BTreeSet<(String, String)> = BTreeSet::new();
    for u in uses {
        let declared = match (decls.iter().find(|d| d.name == u.port), imports.iter().find(|i| i.name == u.port)) {
            (Some(d), _) => d.ops.contains(&u.op),
            (None, Some(i)) => i.actions.contains(&u.op),
            (None, None) => false,
        };
        if declared {
            used.insert((u.port.clone(), u.op.clone()));
        } else {
            report.issues.push(issue("undeclaredUse", &u.port, u.op.clone()));
        }
    }
    for d in decls {
        for op in &d.ops {
            if !used.contains(&(d.name.clone(), op.clone())) {
                report.unused.push(format!("{}.{op}", d.name));
            }
        }
    }
    for i in imports {
        for a in &i.actions {
            if !used.contains(&(i.name.clone(), a.clone())) {
                report.unused.push(format!("{}.{a}", i.name));
            }
        }
    }
    report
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

/// THE CALL CHECK: `port.op(args)` from the package. `foreground` = a
/// sheet may show (an undecided grant asks instead of refusing).
pub fn port_decide(decls: &[PortDecl], imports: &[AppImport], grants: &PortGrants, registry: &PortRegistry, foreground: bool, port: &str, op: &str, args: &Value) -> PortVerdict {
    if let Some(d) = decls.iter().find(|d| d.name == port) {
        if !d.ops.iter().any(|o| o == op) {
            return verdict(VerdictKind::Denied, Some("undeclaredOp"));
        }
        let Some(native) = registry.get(&d.kind) else { return verdict(VerdictKind::Unavailable, Some("unavailable")) };
        if let Err(e) = native.admits(&d.scope, op, args) {
            return PortVerdict { verdict: VerdictKind::Denied, reason: Some(format!("outOfScope: {}", e.message)) };
        }
    } else if let Some(i) = imports.iter().find(|i| i.name == port) {
        if !i.actions.iter().any(|a| a == op) {
            return verdict(VerdictKind::Denied, Some("undeclaredOp"));
        }
    } else {
        return verdict(VerdictKind::Unknown, Some("undeclaredPort"));
    }
    match grants.get(port) {
        Some(GrantValue::Granted) => verdict(VerdictKind::Call, None),
        Some(GrantValue::Denied) => verdict(VerdictKind::Denied, Some("consentDenied")),
        None if foreground => verdict(VerdictKind::Ask, None),
        None => verdict(VerdictKind::Denied, Some("consentNeeded")),
    }
}

fn copy(key: &str) -> String {
    PORTS["copy"][key].as_str().unwrap_or_default().to_string()
}

/// One consent line per binding: `(name, label, description)`.
fn consent_lines(decls: &[PortDecl], imports: &[AppImport], registry: &PortRegistry) -> Vec<(String, String, String)> {
    let mut lines = Vec::new();
    for d in decls {
        let (label, verbs, scope) = match registry.get(&d.kind) {
            Some(p) => {
                let spec = p.spec();
                let verbs: Vec<String> = d.ops.iter().map(|o| spec.op(o).map_or(o.clone(), |s| s.verb.clone())).collect();
                (spec.label, verbs.join(", "), p.describe(&d.scope))
            }
            None => (d.kind.clone(), d.ops.join(", "), String::new()),
        };
        let label = if scope.is_empty() { format!("{label}: {verbs}") } else { format!("{label}: {verbs} ({scope})") };
        lines.push((d.name.clone(), label, d.why.clone()));
    }
    for i in imports {
        let label = copy("appLine").replace("{app}", &i.name).replace("{actions}", &i.actions.join(", "));
        lines.push((i.name.clone(), label, i.why.clone()));
    }
    lines
}

/// THE CONSENT SHEET, generated from the ports: one Switch per binding
/// (its kind's label, the ops' verbs, the scope, the package's why), all on
/// by default; the footer's Button answers `ports.consent {grants}`.
/// Answer it with [`consent_grants`]. Only existing genUI components.
pub fn consent_sheet(app_name: &str, decls: &[PortDecl], imports: &[AppImport], registry: &PortRegistry) -> (Vec<Value>, Value) {
    let lines = consent_lines(decls, imports, registry);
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

/// The sheet's answer → grants. Only after a gesture (the press is it);
/// `answer` = `{binding: bool}`; a binding missing from it stays undecided,
/// a name the package does not declare is ignored.
pub fn consent_grants(decls: &[PortDecl], imports: &[AppImport], grants: &PortGrants, answer: &Value) -> PortGrants {
    let mut next = grants.clone();
    let names = decls.iter().map(|d| d.name.as_str()).chain(imports.iter().map(|i| i.name.as_str()));
    for name in names {
        match answer.get(name).and_then(Value::as_bool) {
            Some(true) => {
                next.insert(name.to_string(), GrantValue::Granted);
            }
            Some(false) => {
                next.insert(name.to_string(), GrantValue::Denied);
            }
            None => {}
        }
    }
    next
}

/// A package update: a grant survives only where the binding asks for no
/// more than before (same kind, ops ⊆ the old ops, the same scope; an
/// import: the same app, hash and signer, actions and records ⊆ the old
/// ones). Everything else is asked again. Bindings gone lose their grant.
pub fn grants_on_update(old: (&[PortDecl], &[AppImport]), new: (&[PortDecl], &[AppImport]), grants: &PortGrants) -> PortGrants {
    let mut next = PortGrants::new();
    for d in new.0 {
        let keep = old.0.iter().find(|o| o.name == d.name).is_some_and(|o| o.kind == d.kind && o.scope == d.scope && d.ops.iter().all(|op| o.ops.contains(op)));
        if let (true, Some(g)) = (keep, grants.get(&d.name)) {
            next.insert(d.name.clone(), *g);
        }
    }
    for i in new.1 {
        let keep = old.1.iter().find(|o| o.name == i.name).is_some_and(|o| {
            o.app == i.app && o.hash == i.hash && o.signer == i.signer && i.actions.iter().all(|a| o.actions.contains(a)) && i.records.iter().all(|r| o.records.contains(r))
        });
        if let (true, Some(g)) = (keep, grants.get(&i.name)) {
            next.insert(i.name.clone(), *g);
        }
    }
    next
}

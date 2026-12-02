//! Gate 1: the app compiles. `.express` → the format 7 envelope through
//! a2ui-express (screens against eUI's core catalog), then the envelope
//! refusals and the IR shape (eengine-core `envelope::load`).

use std::collections::BTreeSet;

use serde_json::Value as Json;

use eengine_core::ir::Body;

use crate::{GateResult, HostProfile, Reason, Source};

/// eUI's core catalog, the one generated screens compile against.
#[cfg(feature = "express")]
const CATALOG_JSON: &str = include_str!("../../eui-core/src/generated/express.catalog.json");

#[cfg(feature = "express")]
fn screens_compiler() -> &'static a2ui_express::compile::Compiler {
    use std::sync::OnceLock;
    static C: OnceLock<a2ui_express::compile::Compiler> = OnceLock::new();
    C.get_or_init(|| {
        let catalog = a2ui_express::schema::Catalog::from_json_str(CATALOG_JSON).expect("eUI's generated catalog loads");
        a2ui_express::compile::Compiler::new(vec![catalog], None).expect("eUI's generated catalog is usable")
    })
}

#[cfg(feature = "express")]
fn compile_source(src: &str, profile: &HostProfile) -> Result<Json, Reason> {
    use a2ui_express::app::{compile_app, AppOptions};
    let opts = AppOptions { port_kinds: Some(&profile.port_kinds), resolved: None, screens: Some(screens_compiler()) };
    compile_app(src, &opts).map_err(|e| Reason::with(&e.code, format!("{}:{}", e.line, e.column), e.message))
}

#[cfg(not(feature = "express"))]
fn compile_source(_src: &str, _profile: &HostProfile) -> Result<Json, Reason> {
    Err(Reason::with("noCompiler", "", "built without feature `express`: give the format 7 package JSON"))
}

/// Gate 1's verdict and, when it passed, (envelope, package id, body).
pub fn compile(source: &Source, profile: &HostProfile) -> (GateResult, Option<(Json, String, Body)>) {
    let mut g = GateResult::new(1);
    let envelope = match source {
        Source::Express(src) => match compile_source(src, profile) {
            Ok(e) => e,
            Err(r) => {
                g.reasons.push(r);
                return (g.settle(), None);
            }
        },
        Source::Package(p) => p.clone(),
    };
    let host: BTreeSet<String> = profile.kinds.keys().cloned().collect();
    match eengine_core::envelope::load(&envelope, &host) {
        Err(r) => {
            g.reasons.push(Reason { code: r.code.to_string(), path: r.detail.clone().unwrap_or_default(), detail: None });
            (g.settle(), None)
        }
        Ok(loaded) => match loaded.body {
            Some(body) => {
                let size = serde_json::to_string(&envelope).map(|s| s.len() as u64).unwrap_or(0);
                g.stats.insert("irBytes".into(), size);
                if size > 4 << 20 {
                    g.reasons.push(Reason::new("packageTooLarge", ""));
                    return (g.settle(), None);
                }
                (g.settle(), Some((envelope, loaded.id, body)))
            }
            None => {
                g.reasons.push(Reason::with("kind", "/kind", format!("a `{}` package is no app", loaded.kind)));
                (g.settle(), None)
            }
        },
    }
}

//! #VAPP-318: the erechner MVP (plan v3 §2.9.3) as two App Express
//! packages, `samples/apps/erechner/rechnungen.express` and
//! `shopify-rechnungen.express`, plus erechner's TEST native ports
//! registered through the host port SDK ([`eengine::ports::Port`]):
//!
//! - `invoice`, `pdf`, `archive`: deterministic stubs ([`stubs`]) whose
//!   outputs for the sample invoices are recorded in
//!   `samples/apps/erechner/fixtures`;
//! - `mail`: plain IMAP + SMTP ([`mail`]) against the local test server
//!   ([`mailserver`]);
//! - `storage`: a folder standing in for SMB/WebDAV ([`storage`]);
//! - `files` (the Engine's builtin, a picked folder) and `seq` (the engine's own).
//!
//! Sample code: erechner ships its real ports itself; nothing here goes
//! upstream into the Engine.

pub mod blobs;
pub mod host;
pub mod mail;
pub mod mailserver;
pub mod mime;
pub mod shopify;
pub mod stubs;
pub mod storage;
pub mod ui;

use std::sync::Arc;

use a2ui_express::app::{compile_app, AppError, AppOptions};
use a2ui_express::compile::Compiler;
use a2ui_express::schema::Catalog;
use eengine::ports::builtin::{FilesPort, NetPort, WebhookPort};
use eengine::ports::PortRegistry;
use serde_json::Value;

pub const RECHNUNGEN: &str = include_str!("../../../../../samples/apps/erechner/rechnungen.express");
pub const SHOPIFY: &str = include_str!("../../../../../samples/apps/erechner/shopify-rechnungen.express");
/// genUI's core catalog, the one the screens compile against.
const CATALOG: &str = include_str!("../../eui-core/src/generated/express.catalog.json");

/// The ports one test host serves, with handles for the tests.
pub struct TestPorts {
    pub registry: PortRegistry,
    pub archive: Arc<stubs::ArchiveStub>,
    pub files: Arc<FilesPort>,
    pub mail: Arc<mail::MailPort>,
    pub shopify: Arc<shopify::RecordedShopify>,
    pub ui: Arc<ui::UiPort>,
}

/// Register erechner's test ports (+ the Engine's builtins `files`, `net` over a recorded Shopify, `webhook`) for a
/// mail server at `imap`/`smtp` and a backup folder at `storage_root`.
pub fn test_ports(imap: std::net::SocketAddr, smtp: std::net::SocketAddr, storage_root: impl Into<std::path::PathBuf>) -> TestPorts {
    let mut registry = PortRegistry::new();
    let archive = Arc::new(stubs::ArchiveStub::default());
    let files = Arc::new(FilesPort::new());
    let mail = Arc::new(mail::MailPort::new(imap, smtp));
    registry.register(Arc::new(stubs::InvoiceStub)).expect("invoice");
    registry.register(Arc::new(stubs::PdfStub)).expect("pdf");
    registry.register(archive.clone()).expect("archive");
    registry.register(mail.clone()).expect("mail");
    registry.register(Arc::new(storage::StoragePort::new(storage_root))).expect("storage");
    registry.register(files.clone()).expect("files");
    let shopify = Arc::new(shopify::RecordedShopify::new(&[("acme", "Acme Tassen")]));
    registry.register(Arc::new(NetPort::new(shopify.clone()))).expect("net");
    registry.register(Arc::new(WebhookPort)).expect("webhook");
    // The core's built-in `ui` kind, served by the host (eengine lists only app + seq yet).
    let ui = Arc::new(ui::UiPort::default());
    registry.register(ui.clone()).expect("ui");
    TestPorts { registry, archive, files, mail, shopify, ui }
}

/// The screens' compiler (genUI's core catalog).
pub fn screens_compiler() -> Compiler {
    let catalog = Catalog::from_json_str(CATALOG).expect("the core catalog loads");
    Compiler::new(vec![catalog], None).expect("the core catalog compiles")
}

/// Compile one `.express` file against this host's port kinds; `resolved`
/// = the `uses-app` dependencies (`{id: {major, hash, actionParams}}`).
pub fn compile(source: &str, registry: &PortRegistry, resolved: Option<&Value>) -> Result<Value, AppError> {
    let kinds = Value::Object(registry.port_kinds());
    let screens = screens_compiler();
    let mut ir = compile_app(source, &AppOptions { port_kinds: Some(&kinds), resolved, screens: Some(&screens) })?;
    final_test_shape(&mut ir);
    Ok(ir)
}

/// a2ui-express 0.4.0 writes a test's rows as `given: {Kind: [rows]}`; the
/// final shape (0.4.1, express-package.json `$defs.test`) is
/// `given: {state: {Kind: [rows with id]}}`, a row without an `id` taking
/// the next of the test (32 hex digits from 1, in source order). Drop this
/// once eui-core pins 0.4.1.
pub fn final_test_shape(ir: &mut Value) {
    let Some(tests) = ir.pointer_mut("/body/tests").and_then(Value::as_array_mut) else { return };
    for t in tests {
        let Some(given) = t.get_mut("given").and_then(Value::as_object_mut) else { continue };
        if given.contains_key("state") {
            continue;
        }
        let mut n: u64 = 0;
        let mut state = serde_json::Map::new();
        for (kind, rows) in std::mem::take(given) {
            let rows: Vec<Value> = rows
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut row| {
                    n += 1;
                    if let Value::Object(o) = &mut row {
                        o.entry("id").or_insert_with(|| Value::String(format!("{n:032x}")));
                    }
                    row
                })
                .collect();
            state.insert(kind, Value::Array(rows));
        }
        given.insert("state".into(), Value::Object(state));
    }
}

/// The package's content address (docs/spec/apps.md A3): `blake3:` + hex
/// of blake3("exp.package.v1" ‖ JCS(envelope without hash, signature)).
/// serde_json's compact form with sorted keys is JCS for these packages
/// (integers only, no floats).
// TODO(#3834): eui_core::host::package7::envelope_hash once it is on master.
pub fn package_hash(env: &Value) -> String {
    let mut e = env.clone();
    if let Some(o) = e.as_object_mut() {
        o.remove("hash");
        o.remove("signature");
    }
    let mut h = blake3::Hasher::new();
    h.update(b"exp.package.v1");
    h.update(serde_json::to_string(&sorted(&e)).expect("json").as_bytes());
    format!("blake3:{}", h.finalize().to_hex())
}

fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let b: std::collections::BTreeMap<&String, Value> = m.iter().map(|(k, v)| (k, sorted(v))).collect();
            Value::Object(b.into_iter().map(|(k, v)| (k.clone(), v)).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        v => v.clone(),
    }
}

/// What a dependant's compile needs to know of an installed package
/// (`AppOptions::resolved`): `{id: {major, hash, actionParams}}`.
pub fn resolved_of(env: &Value) -> Value {
    let id = env["id"].as_str().unwrap_or_default();
    let major: u64 = env["packageVersion"].as_str().and_then(|v| v.split('.').next()).and_then(|m| m.parse().ok()).unwrap_or(0);
    let params: serde_json::Map<String, Value> = env["body"]["actions"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, a)| (name.clone(), Value::Array(a["params"].as_array().into_iter().flatten().map(|p| p["name"].clone()).collect())))
        .collect();
    serde_json::json!({ id: {"major": major, "hash": package_hash(env), "actionParams": params} })
}

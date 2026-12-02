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

/// The package's content address (docs/spec/apps.md A3), `blake3:<hex>`.
pub fn package_hash(env: &Value) -> String {
    eui_core::host::package7::envelope_hash(env)
}

/// Sign an envelope (Ed25519 over the 32 hash bytes, A3) with a 32-byte seed:
/// sets `hash` and `signature`.
pub fn sign(env: &Value, seed: &[u8; 32]) -> Value {
    use eui_core::host::package7::{base64url_encode, envelope_digest};
    use ring::signature::KeyPair;
    let mut e = env.clone();
    if let Some(o) = e.as_object_mut() {
        o.remove("hash");
        o.remove("signature");
    }
    let digest = envelope_digest(&e);
    let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(seed).expect("a 32-byte seed");
    let sig = pair.sign(&digest);
    let o = e.as_object_mut().expect("an envelope object");
    o.insert("hash".into(), Value::String(package_hash(env)));
    o.insert("signature".into(), serde_json::json!({"alg": "ed25519", "key": base64url_encode(pair.public_key().as_ref()), "sig": base64url_encode(sig.as_ref())}));
    e
}

/// Verify a signed envelope (hash, signature; no assets) with ring's Ed25519.
pub fn verify(env: &Value) -> eui_core::host::package7::Verification {
    let ed = |key: &[u8], msg: &[u8], sig: &[u8]| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(msg, sig).is_ok();
    eui_core::host::package7::verify_envelope(env, None, false, &ed)
}

/// Both packages compiled for this host: `[rechnungen, shopify-rechnungen]`
/// (the second pinned to the first's hash).
pub fn packages(registry: &PortRegistry) -> Result<[Value; 2], AppError> {
    let base = compile(RECHNUNGEN, registry, None)?;
    let shop = compile(SHOPIFY, registry, Some(&resolved_of(&base)))?;
    Ok([base, shop])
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

/// samples/apps/v7: where the signed format 7 samples live.
pub fn v7_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../samples/apps/v7")
}

/// The samples' pinned signer key (packages/domain-contract/fixtures/app-templates.json), base64url.
pub fn pinned_signer() -> String {
    let fixture: Value = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/app-templates.json")).expect("app-templates.json");
    fixture["signer"]["key"].as_str().unwrap_or_default().trim_start_matches("ed25519:").to_string()
}

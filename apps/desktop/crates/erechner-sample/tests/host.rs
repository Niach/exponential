//! #VAPP-318 B: the erechner packages end to end on a host. Every action runs
//! through `eengine::express` against erechner's test ports registered via
//! the host port SDK, real IMAP/SMTP to the local test server included:
//! issue (and its rollback, which consumes no number and aborts the archive
//! reservation), importFile, datevExport, pollInbox (from its schedule
//! trigger), sendInvoice, backup, markPaid, and the Shopify extension's
//! webhook into Rechnungen through the cross-app call. Effects leave only
//! through the outbox, after commit.
//!
//! Outputs for the sample invoice are compared with the recordings in
//! samples/apps/erechner/fixtures (`ERECHNER_RECORD=1` rewrites them).

use std::path::PathBuf;

use eengine::express::RunResult;
use eengine::ports::effects::EffectStatus;
use eengine::ports::trigger::verify_hmac;
use eengine_core::run::Origin;
use erechner_sample::host::SampleHost;
use erechner_sample::{compile, mime, resolved_of, RECHNUNGEN, SHOPIFY};
use serde_json::{json, Value};

/// 2026-12-02T10:00:00Z
const NOW: i64 = 1_796_205_600_000;
const MIN: i64 = 60_000;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../samples/apps/erechner/fixtures")
}

/// Compare with the recording (or record it).
fn recorded(name: &str, got: &[u8]) {
    let path = fixtures().join(name);
    if std::env::var("ERECHNER_RECORD").is_ok() {
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read(&path).unwrap_or_else(|_| panic!("no recording {name}: run with ERECHNER_RECORD=1"));
    assert!(want == got, "{name} differs from its recording:\n{}", String::from_utf8_lossy(got));
}

fn committed(r: &RunResult) {
    assert!(matches!(r, RunResult::Committed { .. }), "{r:?}");
}

fn rolled_back(r: &RunResult) -> (String, Option<String>) {
    match r {
        RunResult::RolledBack { code, message, .. } => (code.clone(), message.clone()),
        other => panic!("expected a rollback: {other:?}"),
    }
}

fn host() -> (tempfile::TempDir, SampleHost) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = SampleHost::new(dir.path()).unwrap();
    let ir = compile(RECHNUNGEN, &h.ports.registry, None).unwrap();
    h.install(&ir, &SampleHost::all(&ir), NOW).unwrap_or_else(|e| panic!("install: {e:?}"));
    (dir, h)
}

fn id_of(h: &SampleHost, kind: &str, field: &str, value: &str) -> String {
    h.rows("rechnungen", kind).iter().find(|r| r[field] == value).unwrap_or_else(|| panic!("{kind}.{field} = {value}"))["id"].as_str().unwrap().to_string()
}

fn contact(h: &mut SampleHost, name: &str, email: &str, public: bool) -> String {
    committed(&h.run("rechnungen", "addContact", json!({"name": name, "email": email, "isPublic": public, "leitwegId": ""}), Origin::Gesture, NOW));
    id_of(h, "Contact", "name", name)
}

fn draft(h: &mut SampleHost, buyer: &str, text: &str) -> String {
    let before: Vec<Value> = h.rows("rechnungen", "Invoice");
    let lines = json!([{"text": text, "qty": "2", "unit": "C62", "price": "100.00", "vat": "19"}, {"text": "Fahrtkosten", "qty": "1", "unit": "C62", "price": "40.00", "vat": "7"}]);
    committed(&h.run("rechnungen", "draft", json!({"buyer": buyer, "lines": lines, "due": "2026-12-16"}), Origin::Gesture, NOW));
    let after = h.rows("rechnungen", "Invoice");
    after.iter().find(|r| !before.iter().any(|b| b["id"] == r["id"])).unwrap()["id"].as_str().unwrap().to_string()
}

#[test]
fn issue_numbers_renders_archives_and_a_rollback_consumes_nothing() {
    let (_dir, mut h) = host();
    let ada = contact(&mut h, "Ada GmbH", "ada@example.org", false);

    // A validation failure (BR-25: a line without a name) rolls back the whole issue.
    let bad = draft(&mut h, &ada, "");
    let (code, message) = rolled_back(&h.run("rechnungen", "issue", json!({"inv": bad}), Origin::Gesture, NOW));
    assert_eq!((code.as_str(), message.as_deref()), ("require", Some("BR-25: Artikelname (BT-153) fehlt")));
    assert!(h.rows("rechnungen", "Invoice").iter().all(|r| r["status"] == "draft" && r["number"].is_null()));

    // A failure AFTER the archive put (the invariant: a public buyer needs a
    // Leitweg-ID) aborts the archive's reservation.
    let city = contact(&mut h, "Stadt Linz", "einkauf@linz.example", true);
    let public = draft(&mut h, &city, "Beratung");
    h.apps.get_mut("rechnungen").unwrap();
    // ZUGFeRD: the stub codec has no Leitweg rule, so the put happens first.
    set_format(&mut h, &public, "zugferd_en16931");
    let (code, _) = rolled_back(&h.run("rechnungen", "issue", json!({"inv": public}), Origin::Gesture, NOW));
    assert_eq!(code, "invariant");
    assert_eq!(h.ports.archive.aborted(), 1);
    assert!(h.ports.archive.committed().is_empty());

    // The next good invoice still gets number 1: the rollbacks consumed none (GoBD, gap-free).
    let good = draft(&mut h, &ada, "Beratung");
    set_format(&mut h, &good, "zugferd_en16931");
    committed(&h.run("rechnungen", "issue", json!({"inv": good}), Origin::Gesture, NOW));
    let inv = h.rows("rechnungen", "Invoice").into_iter().find(|r| r["id"] == good.as_str()).unwrap();
    assert_eq!((inv["number"].as_str(), inv["status"].as_str(), inv["issued"].as_str()), (Some("RE-2026-1"), Some("issued"), Some("2026-12-02")));
    // 2 × 100.00 at 19 % + 40.00 at 7 %: net 240.00, VAT 38.00 + 2.80 per rate, gross 280.80
    assert_eq!(inv["total"], "280.80");
    let archived = h.ports.archive.committed();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].path, "outgoing/RE-2026-1.pdf");
    let pdf = h.bytes("rechnungen", &inv["archived"]).unwrap();
    recorded("RE-2026-1.pdf", &pdf);
    // The issue had no effects: nothing in the outbox.
    assert!(h.outbox.entries("rechnungen").is_empty());
}

/// Drafts are XRechnung; flip one (the screen's format picker would).
fn set_format(h: &mut SampleHost, inv: &str, format: &str) {
    let app = h.apps.get_mut("rechnungen").unwrap();
    let rec = app.state.kinds.get_mut("Invoice").unwrap().get_mut(inv).unwrap();
    rec.insert("format".into(), eengine_core::value::Value::Enum(format.into()));
}

#[test]
fn send_invoice_mails_after_commit_only() {
    let (_dir, mut h) = host();
    let ada = contact(&mut h, "Ada GmbH", "ada@example.org", false);
    let inv = draft(&mut h, &ada, "Beratung");
    committed(&h.run("rechnungen", "issue", json!({"inv": inv}), Origin::Gesture, NOW));
    committed(&h.run("rechnungen", "sendInvoice", json!({"inv": inv}), Origin::Gesture, NOW));
    // Committed: the invoice is `sent`, the mail waits in the outbox, nothing reached SMTP yet.
    assert_eq!(h.rows("rechnungen", "Invoice")[0]["status"], "sent");
    let entries = h.outbox.entries("rechnungen");
    assert_eq!((entries.len(), entries[0].op.as_str(), entries[0].status.clone()), (1, "smtp.send", EffectStatus::Pending));
    assert!(h.mail.sent().is_empty());
    // A second send is refused (requires: issued), nothing queued.
    assert!(matches!(h.run("rechnungen", "sendInvoice", json!({"inv": inv}), Origin::Gesture, NOW), RunResult::Refused { ref code, .. } if code == "requires"));
    // The outbox releases it: one mail over SMTP, the XML attached, the key as Message-ID.
    assert_eq!(h.run_effects(NOW).len(), 1);
    let sent = h.mail.sent();
    assert_eq!(sent.len(), 1);
    let m = mime::read(&sent[0]);
    assert_eq!((m.to.as_str(), m.subject.as_str(), m.from.as_str()), ("ada@example.org", "Rechnung RE-2026-1", "rechnung@erechner.test"));
    assert_eq!(m.message_id, format!("<{}@erechner.test>", entries[0].id));
    assert!(m.body.contains("280,80 EUR"), "{}", m.body);
    assert_eq!(m.attachments.len(), 1);
    assert_eq!(m.attachments[0].name, "RE-2026-1.xml");
    recorded("RE-2026-1.xml", &m.attachments[0].bytes);
    assert_eq!(h.outbox.entries("rechnungen")[0].status, EffectStatus::Done);
}

#[test]
fn poll_inbox_runs_from_its_schedule_and_files_the_mail_after_commit() {
    let (_dir, mut h) = host();
    let xml = std::fs::read(fixtures().join("incoming-L-77.xml")).unwrap();
    let raw = mime::write(&mime::Mail {
        from: "rechnung@lieferant.example".into(),
        to: "eingang@erechner.test".into(),
        subject: "Rechnung L-77".into(),
        message_id: "<l77@lieferant.example>".into(),
        body: "Anbei unsere Rechnung.".into(),
        attachments: vec![mime::Attachment { name: "L-77.xml".into(), mime: "application/xml".into(), bytes: xml }, mime::Attachment { name: "agb.txt".into(), mime: "text/plain".into(), bytes: b"AGB".to_vec() }],
    });
    h.mail.deliver("INBOX", &raw);
    // */10: the first fire is at 10:10 (armed at 10:00).
    assert!(h.tick(NOW + 5 * MIN).is_empty());
    let ran = h.tick(NOW + 10 * MIN);
    // pollInbox from its schedule, then `refresh` from the Incoming insert it committed.
    let fired: Vec<(&str, &str)> = ran.iter().map(|(f, _)| (f.action.as_str(), f.kind.as_str())).collect();
    assert_eq!(fired, [("pollInbox", "schedule"), ("refresh", "record")]);
    ran.iter().for_each(|(_, r)| committed(r));
    // `refresh` filled the screen's data through the engine's `ui` kind (no outbox).
    let screen = h.ui.data("rechnungen");
    assert_eq!(screen["incoming"][0]["title"], "Lieferant AG · L-77");
    assert_eq!(screen["incoming"][0]["gross"], "119,00 EUR");
    let inc = h.rows("rechnungen", "Incoming");
    assert_eq!(inc.len(), 1, "the XML is imported, the .txt is not");
    assert_eq!((inc[0]["supplier"].as_str(), inc[0]["number"].as_str(), inc[0]["gross"].as_str(), inc[0]["status"].as_str()), (Some("Lieferant AG"), Some("L-77"), Some("119.00"), Some("checked")));
    // The move is an effect: until the outbox runs, the mail stays in INBOX.
    assert_eq!(h.mail.folder("INBOX").len(), 1);
    assert_eq!(h.ports.archive.committed()[0].path, "incoming/L-77.xml");
    h.run_effects(NOW + 10 * MIN);
    assert!(h.mail.folder("INBOX").is_empty());
    assert_eq!(h.mail.folder("Verarbeitet").len(), 1);
    // The next poll finds nothing new.
    let ran = h.tick(NOW + 20 * MIN);
    assert_eq!(ran.len(), 1, "nothing inserted, so no refresh");
    committed(&ran[0].1);
    assert_eq!(h.rows("rechnungen", "Incoming").len(), 1);
}

#[test]
fn import_file_reads_a_zugferd_pdf_and_refuses_a_plain_one() {
    let (_dir, mut h) = host();
    let ada = contact(&mut h, "Ada GmbH", "ada@example.org", false);
    let inv = draft(&mut h, &ada, "Beratung");
    set_format(&mut h, &inv, "zugferd_en16931");
    committed(&h.run("rechnungen", "issue", json!({"inv": inv}), Origin::Gesture, NOW));
    let pdf = h.bytes("rechnungen", &h.rows("rechnungen", "Invoice")[0]["archived"]).unwrap();
    // A supplier sends us a ZUGFeRD PDF (here: our own, read back).
    let f = h.file("rechnungen", "RE-2026-1.pdf", "application/pdf", &pdf);
    committed(&h.run("rechnungen", "importFile", json!({"f": f}), Origin::Gesture, NOW));
    let inc = h.rows("rechnungen", "Incoming");
    assert_eq!((inc[0]["number"].as_str(), inc[0]["gross"].as_str(), inc[0]["format"].as_str()), (Some("RE-2026-1"), Some("280.80"), Some("xrechnung_cii")));
    let plain = h.file("rechnungen", "scan.pdf", "application/pdf", b"%PDF-1.4\n%%EOF\n");
    let (code, message) = rolled_back(&h.run("rechnungen", "importFile", json!({"f": plain}), Origin::Gesture, NOW));
    assert_eq!((code.as_str(), message.as_deref()), ("require", Some("PDF ohne eingebettete E-Rechnung")));
    assert_eq!(h.rows("rechnungen", "Incoming").len(), 1);
}

#[test]
fn datev_export_writes_the_extf_file_into_the_picked_folder_after_commit() {
    let (dir, mut h) = host();
    let ada = contact(&mut h, "Ada GmbH", "ada@example.org", false);
    let inv = draft(&mut h, &ada, "Beratung");
    committed(&h.run("rechnungen", "issue", json!({"inv": inv}), Origin::Gesture, NOW));
    let _still_draft = draft(&mut h, &ada, "Wartung");
    committed(&h.run("rechnungen", "datevExport", json!({"from": "2026-12-01", "to": "2026-12-31"}), Origin::Gesture, NOW));
    let target = dir.path().join("datev/EXTF_Buchungsstapel_20261201_20261231.csv");
    assert!(!target.exists(), "a write is an effect: nothing before the outbox runs");
    h.run_effects(NOW);
    let csv = std::fs::read(&target).unwrap();
    recorded("EXTF_Buchungsstapel_20261201_20261231.csv", &csv);
    let text: String = csv.iter().map(|&b| b as char).collect(); // windows-1252 ⊇ these bytes
    assert_eq!(text.split("\r\n").count(), 3, "header, columns, one issued invoice: {text}");
    assert!(text.contains("280,80;S;EUR;;;;10000;8400;;0212;RE-2026-1;;;Ada GmbH"), "{text}");
    assert!(csv.contains(&0xFC), "ü in windows-1252 (Buchungsschlüssel)");
}

#[test]
fn backup_copies_the_archive_and_resumes_from_its_cursor() {
    let (dir, mut h) = host();
    let ada = contact(&mut h, "Ada GmbH", "ada@example.org", false);
    for text in ["Beratung", "Wartung"] {
        let inv = draft(&mut h, &ada, text);
        committed(&h.run("rechnungen", "issue", json!({"inv": inv}), Origin::Gesture, NOW));
    }
    committed(&h.run("rechnungen", "backup", json!({}), Origin::Gesture, NOW));
    assert_eq!(h.rows("rechnungen", "BackupState")[0]["cursor"], "2");
    h.run_effects(NOW);
    let nas = dir.path().join("nas/webdav/rechnungen/outgoing");
    assert!(nas.join("RE-2026-1.xml").exists() && nas.join("RE-2026-2.xml").exists());
    // Nothing new: the cursor stays, nothing is queued.
    committed(&h.run("rechnungen", "backup", json!({}), Origin::Gesture, NOW + MIN));
    assert_eq!(h.rows("rechnungen", "BackupState")[0]["cursor"], "2");
    assert_eq!(h.outbox.entries("rechnungen").iter().filter(|e| e.op == "put").count(), 2);
    // Its schedule: 18:00 local (UTC+1) = 17:00 UTC.
    let ran = h.tick(NOW + 7 * 60 * MIN);
    assert!(ran.iter().any(|(f, r)| f.action == "backup" && matches!(r, RunResult::Committed { .. })), "{ran:?}");
}

#[test]
fn mark_paid_and_the_status_flow() {
    let (_dir, mut h) = host();
    let ada = contact(&mut h, "Ada GmbH", "ada@example.org", false);
    let inv = draft(&mut h, &ada, "Beratung");
    assert!(matches!(h.run("rechnungen", "markPaid", json!({"inv": inv}), Origin::Gesture, NOW), RunResult::Refused { ref code, .. } if code == "requires"));
    committed(&h.run("rechnungen", "issue", json!({"inv": inv}), Origin::Gesture, NOW));
    committed(&h.run("rechnungen", "markPaid", json!({"inv": inv}), Origin::Gesture, NOW));
    assert_eq!(h.rows("rechnungen", "Invoice")[0]["status"], "paid");
    // A trigger may only run actions with `on`.
    assert!(matches!(h.run("rechnungen", "markPaid", json!({"inv": inv}), Origin::Trigger, NOW), RunResult::Refused { ref code, .. } if code == "origin"));
}

#[test]
fn a_paid_shopify_order_becomes_a_sent_invoice_through_the_cross_app_call() {
    let (_dir, mut h) = host();
    let base = h.apps["rechnungen"].ir.clone();
    let ir = compile(SHOPIFY, &h.ports.registry, Some(&resolved_of(&base))).unwrap();
    h.install(&ir, &SampleHost::all(&ir), NOW).unwrap_or_else(|e| panic!("install: {e:?}"));
    committed(&h.run("shopify-rechnungen", "connect", json!({"shop": "acme"}), Origin::Gesture, NOW));
    assert_eq!(h.ports.shopify.requests.lock().unwrap()[0], "GET https://acme.myshopify.com/admin/api/2024-10/shop.json");
    // An unknown shop: the net port fails the read (HTTP 404), the action rolls back.
    let (code, message) = rolled_back(&h.run("shopify-rechnungen", "connect", json!({"shop": "nope"}), Origin::Gesture, NOW));
    assert_eq!((code.as_str(), message.as_deref()), ("portFailed", Some("failed: HTTP 404")));

    // Shopify posts orders/paid; the host checks the HMAC, then fires the webhook trigger.
    let body = br##"{"order":{"orderId":1001,"name":"#1001","customer":{"name":"Ada GmbH","email":"ada@example.org"},"lineItems":[{"title":"Tasse","quantity":2,"price":"12.50","taxRate":"0.19"}]}}"##;
    let secret = b"shopify-test-secret";
    let sig = hmac_sha256_hex(secret, body);
    assert!(verify_hmac(secret, body, &sig));
    let payload: Value = serde_json::from_slice(body).unwrap();
    let fires = h.triggers.lock().unwrap().webhook("shopify-rechnungen", "hook", &payload, NOW);
    assert_eq!(fires.len(), 1);
    let ran = h.fire(fires);
    committed(&ran[0].1);
    // Both sides committed together: the order here, contact + issued invoice + queued mail there.
    assert_eq!(h.rows("shopify-rechnungen", "Order")[0]["total"], "25.00");
    let inv = &h.rows("rechnungen", "Invoice")[0];
    assert_eq!((inv["number"].as_str(), inv["status"].as_str(), inv["total"].as_str(), inv["format"].as_str()), (Some("RE-2026-1"), Some("sent"), Some("29.75"), Some("zugferd_en16931")));
    assert_eq!(h.rows("rechnungen", "Contact")[0]["email"], "ada@example.org");
    assert_eq!(h.outbox.entries("rechnungen").len(), 1);
    assert!(h.outbox.entries("shopify-rechnungen").is_empty());
    h.run_effects(NOW);
    let m = mime::read(&h.mail.sent()[0]);
    assert_eq!((m.subject.as_str(), m.attachments[0].name.as_str()), ("Rechnung RE-2026-1", "RE-2026-1.pdf"));

    // The same customer again: upsert keeps one contact; auto off refuses and leaves Rechnungen untouched.
    committed(&h.run("shopify-rechnungen", "toggleAuto", json!({"auto": false}), Origin::Gesture, NOW));
    let fires = h.triggers.lock().unwrap().webhook("shopify-rechnungen", "hook", &payload, NOW + MIN);
    let ran = h.fire(fires);
    assert_eq!(rolled_back(&ran[0].1).0, "require");
    assert_eq!(h.rows("rechnungen", "Invoice").len(), 1);
}

/// Shopify's signature: HMAC-SHA256 of the raw body (hex; Shopify sends base64, the verifier takes both).
fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    let tag = ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key), msg);
    tag.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// #VAPP-325: the signed samples/apps/v7 Shopify extension's `on webhook`
/// fires end to end from a real HTTP POST to the desktop's loopback
/// listener: route under the install's token, the granted port, the
/// Shopify HMAC (base64 in `X-Shopify-Hmac-Sha256`), the trigger, the
/// cross-app call into Rechnungen. A wrong signature fires nothing.
#[test]
fn a_shopify_post_to_the_loopback_listener_fires_the_webhook_trigger() {
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    use base64::Engine as _;
    use eengine::ports::inbound::answer;
    use eengine::ports::inbound::listener::WebhookListener;

    let dir = tempfile::tempdir().unwrap();
    let mut h = SampleHost::new(dir.path()).unwrap();
    let signed = |id: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(erechner_sample::v7_dir().join(id).join("package.json")).unwrap()).unwrap() };
    for id in ["rechnungen", "shopify-rechnungen"] {
        let env = signed(id);
        h.install(&env, &SampleHost::all(&env), NOW).unwrap_or_else(|e| panic!("install {id}: {e:?}"));
    }
    let host = Arc::new(Mutex::new(h));
    let tokens: BTreeMap<String, String> = [("shopify-rechnungen".to_string(), "9f3c1d2e7a4b4c5d8e6f0a1b2c3d4e5f".to_string())].into();
    let secret: &'static [u8] = b"shopify-test-secret";
    let served = host.clone();
    let listener = WebhookListener::start(
        0,
        Arc::new(move |req| {
            let lookup = |app: &str, name: &str| (app == "shopify-rechnungen" && name == "shopify").then(|| String::from_utf8_lossy(secret).into_owned());
            answer(&served.lock().unwrap().deliver(&tokens, &lookup, &req, NOW).map(|ran| ran.len()))
        }),
    )
    .unwrap();
    let post = |path: &str, signature: &str, body: &[u8]| -> String {
        let mut s = std::net::TcpStream::connect(listener.addr()).unwrap();
        let head = format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nX-Shopify-Hmac-Sha256: {signature}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(body).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    };
    let body = br##"{"order":{"orderId":1001,"name":"#1001","customer":{"name":"Ada GmbH","email":"ada@example.org"},"lineItems":[{"title":"Tasse","quantity":2,"price":"12.50","taxRate":"0.19"}]}}"##;
    let sig = base64::engine::general_purpose::STANDARD.encode(ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret), body).as_ref());
    let url = "/hooks/9f3c1d2e7a4b4c5d8e6f0a1b2c3d4e5f/shopify/orders-paid";

    // A forged signature and a wrong token: refused, nothing ran.
    let forged = post(url, "AAAA", body);
    assert!(forged.starts_with("HTTP/1.1 401") && forged.contains("badSignature"), "{forged}");
    let lost = post("/hooks/0000/shopify/orders-paid", &sig, body);
    assert!(lost.starts_with("HTTP/1.1 404"), "{lost}");
    assert!(host.lock().unwrap().rows("shopify-rechnungen", "Order").is_empty());

    // Shopify's signed POST: 202, one fire, the order here and the issued invoice in Rechnungen.
    let ok = post(url, &sig, body);
    assert!(ok.starts_with("HTTP/1.1 202") && ok.contains(r#""ok":true"#), "{ok}");
    let h = host.lock().unwrap();
    assert_eq!(h.rows("shopify-rechnungen", "Order")[0]["total"], "25.00");
    let inv = &h.rows("rechnungen", "Invoice")[0];
    assert_eq!((inv["number"].as_str(), inv["status"].as_str(), inv["total"].as_str()), (Some("RE-2026-1"), Some("sent"), Some("29.75")));
}

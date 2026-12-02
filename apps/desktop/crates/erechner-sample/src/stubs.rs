//! TEST stubs of erechner's native document ports: `invoice` (the codec),
//! `pdf` and `archive`. They are deterministic, small and honest about
//! being stubs: the codec writes a minimal CII document and checks three
//! rules, the pdf port wraps the XML in a PDF-shaped envelope, the archive
//! keeps objects in memory with real reserve semantics (a put is prepared
//! inside the action's transaction and only lands on commit). Their outputs
//! for the sample invoices are RECORDED under samples/apps/erechner/fixtures
//! (tests compare against them; `ERECHNER_RECORD=1` rewrites them).
//! erechner's real ports (KoSIT-parity rules, Typst + PDF/A-3, GoBD archive)
//! are erechner's own and register through the same SDK.

use std::collections::BTreeMap;
use std::sync::Mutex;

use eengine::ports::{OpClass, OpSpec, Port, PortContext, PortError, PortErrorCode, PortSpec};
use eengine::providers::BlobStore;
use serde_json::{json, Map, Value};

use crate::blobs::put_file;

fn shape(fields: &[(&str, &str)]) -> Value {
    let f: Map<String, Value> = fields.iter().map(|(n, t)| (n.to_string(), json!({"type": t}))).collect();
    json!({"fields": f})
}

fn list_shape(fields: &[(&str, &str, u64)]) -> Value {
    let f: Map<String, Value> = fields
        .iter()
        .map(|(n, t, max)| (n.to_string(), if *max > 0 { json!({"type": t, "max": max}) } else { json!({"type": t}) }))
        .collect();
    json!({"fields": f})
}

fn blobs<'a>(cx: &'a PortContext) -> Result<&'a dyn BlobStore, PortError> {
    cx.blobs.ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "no blob store"))
}

fn file_bytes(cx: &PortContext, file: &Value) -> Result<Vec<u8>, PortError> {
    let id = file.get("hash").and_then(Value::as_str).ok_or_else(|| PortError::invalid("file is required"))?;
    blobs(cx)?.get(cx.app, id).map_err(|f| PortError::transient(f.message))?.ok_or_else(|| PortError::failed("file not found"))
}

fn stored(cx: &PortContext, name: &str, mime: &str, bytes: &[u8]) -> Result<Value, PortError> {
    put_file(blobs(cx)?, cx.app, name, mime, bytes).map_err(|f| PortError::transient(f.message))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The text of the first `<tag>…</tag>` after `from` (the stub's own documents only).
fn tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{tag}>"))? + start;
    Some(&xml[start..end])
}

/// `invoice`: encode, validate, detect, decode.
#[derive(Default)]
pub struct InvoiceStub;

pub fn invoice_spec() -> PortSpec {
    let mut types = Map::new();
    types.insert("Finding".into(), shape(&[("code", "Text"), ("message", "Text")]));
    types.insert("Report".into(), list_shape(&[("errors", "List<Finding>", 1000), ("warnings", "List<Finding>", 1000)]));
    types.insert("Party".into(), shape(&[("name", "Text")]));
    types.insert("Totals".into(), shape(&[("gross", "Dec")]));
    types.insert("Doc".into(), shape(&[("seller", "Party"), ("number", "Text"), ("issued", "Date"), ("totals", "Totals")]));
    PortSpec {
        kind: "invoice".into(),
        label: "E-Rechnung".into(),
        ops: vec![
            OpSpec::new("encode", OpClass::Read, "write e-invoices").param("invoice", "Any").param("format", "Text").returns("File"),
            OpSpec::new("validate", OpClass::Read, "check e-invoices").param("file", "File").returns("Report"),
            OpSpec::new("detect", OpClass::Read, "recognise e-invoices").param("file", "File").returns("Text"),
            OpSpec::new("decode", OpClass::Read, "read e-invoices").param("file", "File").param("format", "Text").returns("Doc"),
        ],
        types,
        scope: Map::new(),
    }
}

/// The stub's CII document for an invoice (`codec.encode`'s `invoice`).
pub fn encode_cii(inv: &Value, format: &str) -> String {
    let buyer = &inv["buyer"];
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<rsm:CrossIndustryInvoice xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100\" xmlns:ram=\"urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100\">\n");
    x.push_str(&format!("  <ram:GuidelineID>{}</ram:GuidelineID>\n", esc(format)));
    x.push_str(&format!("  <ram:ID>{}</ram:ID>\n", esc(s(inv, "number"))));
    x.push_str(&format!("  <ram:IssueDate>{}</ram:IssueDate>\n", esc(s(inv, "issued"))));
    x.push_str(&format!("  <ram:DueDate>{}</ram:DueDate>\n", esc(s(inv, "due"))));
    x.push_str("  <ram:SellerTradeParty><ram:Name>erechner Test GmbH</ram:Name></ram:SellerTradeParty>\n");
    x.push_str(&format!(
        "  <ram:BuyerTradeParty><ram:Name>{}</ram:Name><ram:Public>{}</ram:Public><ram:BuyerReference>{}</ram:BuyerReference></ram:BuyerTradeParty>\n",
        esc(s(buyer, "name")),
        buyer.get("isPublic").and_then(Value::as_bool).unwrap_or(false),
        esc(s(buyer, "leitwegId"))
    ));
    for l in inv["lines"].as_array().into_iter().flatten() {
        x.push_str(&format!(
            "  <ram:LineItem><ram:ItemName>{}</ram:ItemName><ram:Quantity>{}</ram:Quantity><ram:Price>{}</ram:Price><ram:VAT>{}</ram:VAT></ram:LineItem>\n",
            esc(s(l, "text")),
            esc(s(l, "qty")),
            esc(s(l, "price")),
            esc(s(l, "vat"))
        ));
    }
    x.push_str(&format!(
        "  <ram:Totals><ram:Net>{}</ram:Net><ram:Tax>{}</ram:Tax><ram:Gross>{}</ram:Gross><ram:Currency>{}</ram:Currency></ram:Totals>\n",
        esc(s(inv, "net")),
        esc(s(inv, "vat")),
        esc(s(inv, "gross")),
        esc(s(inv, "currency"))
    ));
    x.push_str("</rsm:CrossIndustryInvoice>\n");
    x
}

/// The stub's three rules (a small subset of EN 16931 / XRechnung).
pub fn validate_cii(xml: &str) -> Value {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    if !xml.contains("CrossIndustryInvoice") {
        errors.push(json!({"code": "CII-SR-001", "message": "Kein CII-Dokument"}));
    }
    if xml.contains("<ram:ItemName></ram:ItemName>") {
        errors.push(json!({"code": "BR-25", "message": "BR-25: Artikelname (BT-153) fehlt"}));
    }
    // XRechnung only (ZUGFeRD carries no BR-DE rules)
    if xml.contains("<ram:GuidelineID>xrechnung") && xml.contains("<ram:Public>true</ram:Public>") && xml.contains("<ram:BuyerReference></ram:BuyerReference>") {
        errors.push(json!({"code": "BR-DE-15", "message": "BR-DE-15: Leitweg-ID (BT-10) fehlt"}));
    }
    if !xml.contains("<ram:LineItem>") {
        errors.push(json!({"code": "BR-16", "message": "BR-16: Keine Rechnungsposition"}));
    }
    if xml.contains("<ram:DueDate></ram:DueDate>") {
        warnings.push(json!({"code": "BR-CO-25", "message": "BR-CO-25: Fälligkeitsdatum fehlt"}));
    }
    json!({"errors": errors, "warnings": warnings})
}

impl Port for InvoiceStub {
    fn spec(&self) -> PortSpec {
        invoice_spec()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        match op {
            "encode" => {
                let format = args.get("format").and_then(Value::as_str).unwrap_or("xrechnung_cii");
                if !matches!(format, "xrechnung_cii" | "zugferd_en16931") {
                    return Err(PortError::failed(format!("the test codec writes CII only, not {format}")));
                }
                let xml = encode_cii(&args["invoice"], format);
                let name = format!("{}.xml", s(&args["invoice"], "number"));
                stored(cx, &name, "application/xml", xml.as_bytes())
            }
            "validate" => {
                let bytes = file_bytes(cx, &args["file"])?;
                Ok(validate_cii(&String::from_utf8_lossy(&bytes)))
            }
            "detect" => {
                let bytes = file_bytes(cx, &args["file"])?;
                let xml = String::from_utf8_lossy(&bytes);
                if xml.contains("CrossIndustryInvoice") {
                    Ok(json!("xrechnung_cii"))
                } else if xml.contains("urn:oasis:names:specification:ubl") {
                    Ok(json!("xrechnung_ubl"))
                } else {
                    Err(PortError::failed("Kein bekanntes E-Rechnungsformat"))
                }
            }
            "decode" => {
                let bytes = file_bytes(cx, &args["file"])?;
                let xml = String::from_utf8_lossy(&bytes);
                if !xml.contains("CrossIndustryInvoice") {
                    return Err(PortError::failed("the test codec reads CII only"));
                }
                let seller = xml.find("<ram:SellerTradeParty>").and_then(|i| tag(&xml[i..], "ram:Name")).unwrap_or("");
                Ok(json!({
                    "seller": {"name": seller},
                    "number": tag(&xml, "ram:ID").unwrap_or(""),
                    "issued": tag(&xml, "ram:IssueDate").unwrap_or(""),
                    "totals": {"gross": tag(&xml, "ram:Gross").unwrap_or("0")},
                }))
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}

const PDF_HEAD: &str = "%PDF-1.7\n% erechner TEST stub (not PDF/A-3: erechner's real pdf port renders Typst)\n";
const EMBED_OPEN: &str = "\n% embedded factur-x.xml\nstream\n";
const EMBED_CLOSE: &str = "\nendstream\n";

/// `pdf`: render (wraps the XML), extract (finds it again).
#[derive(Default)]
pub struct PdfStub;

pub fn pdf_spec() -> PortSpec {
    PortSpec {
        kind: "pdf".into(),
        label: "PDF".into(),
        ops: vec![
            OpSpec::new("render", OpClass::Read, "make PDFs").param("template", "Text").param("data", "Any").param("embed", "File?").returns("File"),
            OpSpec::new("extract", OpClass::Read, "read files inside PDFs").param("file", "File").param("names", "List<Text>").returns("File?"),
        ],
        types: Map::new(),
        scope: Map::new(),
    }
}

impl Port for PdfStub {
    fn spec(&self) -> PortSpec {
        pdf_spec()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        match op {
            "render" => {
                let data = &args["data"];
                let mut pdf = String::from(PDF_HEAD);
                pdf.push_str(&format!("% template {}\n% Rechnung {} an {} ueber {} {}\n", s(args, "template"), s(data, "number"), s(&data["buyer"], "name"), s(data, "gross"), s(data, "currency")));
                if !args["embed"].is_null() {
                    let xml = file_bytes(cx, &args["embed"])?;
                    pdf.push_str(EMBED_OPEN);
                    pdf.push_str(&String::from_utf8_lossy(&xml));
                    pdf.push_str(EMBED_CLOSE);
                }
                pdf.push_str("%%EOF\n");
                stored(cx, &format!("{}.pdf", s(data, "number")), "application/pdf", pdf.as_bytes())
            }
            "extract" => {
                let bytes = file_bytes(cx, &args["file"])?;
                let text = String::from_utf8_lossy(&bytes);
                let Some(start) = text.find(EMBED_OPEN).map(|i| i + EMBED_OPEN.len()) else { return Ok(Value::Null) };
                let Some(len) = text[start..].find(EMBED_CLOSE) else { return Ok(Value::Null) };
                stored(cx, "factur-x.xml", "application/xml", text[start..start + len].as_bytes())
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}

/// One archived object.
#[derive(Clone, Debug, PartialEq)]
pub struct Archived {
    pub app: String,
    pub path: String,
    pub file: Value,
    pub retain_years: i64,
}

/// `archive`: put (reserve: prepared per transaction, kept on commit,
/// dropped on abort), since (a cursor over the committed objects).
#[derive(Default)]
pub struct ArchiveStub {
    prepared: Mutex<BTreeMap<(String, String), Vec<Archived>>>,
    committed: Mutex<Vec<Archived>>,
    aborted: Mutex<usize>,
}

pub fn archive_spec() -> PortSpec {
    let mut types = Map::new();
    types.insert("Object".into(), shape(&[("path", "Text"), ("file", "File")]));
    types.insert("Batch".into(), list_shape(&[("items", "List<Object>", 1000), ("next", "Text?", 0)]));
    PortSpec {
        kind: "archive".into(),
        label: "Archiv".into(),
        ops: vec![
            OpSpec::new("put", OpClass::Reserve, "archive documents").param("file", "File").param("kind", "Text").param("retainYears", "Int").returns("File"),
            {
                let mut o = OpSpec::new("since", OpClass::Read, "read the archive").param("cursor", "Text?").param("limit", "Int").returns("Batch");
                o.more.insert("maxItems".into(), json!(1000));
                o
            },
        ],
        types,
        scope: Map::new(),
    }
}

impl ArchiveStub {
    /// The committed objects, in commit order.
    pub fn committed(&self) -> Vec<Archived> {
        self.committed.lock().unwrap().clone()
    }
    /// How many transactions aborted with something prepared.
    pub fn aborted(&self) -> usize {
        *self.aborted.lock().unwrap()
    }
}

impl Port for ArchiveStub {
    fn spec(&self) -> PortSpec {
        archive_spec()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        match op {
            "put" => {
                let txn = cx.txn.ok_or_else(|| PortError::invalid("put is a reserve op"))?;
                let file = args.get("file").cloned().ok_or_else(|| PortError::invalid("file is required"))?;
                let kind = s(args, "kind");
                let path = format!("{kind}/{}", s(&file, "name"));
                let entry = Archived { app: cx.app.into(), path, file: file.clone(), retain_years: args["retainYears"].as_i64().unwrap_or(0) };
                self.prepared.lock().unwrap().entry((cx.app.into(), txn.into())).or_default().push(entry);
                Ok(file)
            }
            "since" => {
                let from: usize = args["cursor"].as_str().and_then(|c| c.parse().ok()).unwrap_or(0);
                let limit = args["limit"].as_u64().unwrap_or(1000).min(1000) as usize;
                let all: Vec<Archived> = self.committed.lock().unwrap().iter().filter(|a| a.app == cx.app).cloned().collect();
                let items: Vec<Value> = all.iter().skip(from).take(limit).map(|a| json!({"path": a.path, "file": a.file})).collect();
                let next = from + items.len();
                Ok(json!({"items": items, "next": if next == from { Value::Null } else { json!(next.to_string()) }}))
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
    fn commit(&self, app: &str, txn: &str) {
        if let Some(objs) = self.prepared.lock().unwrap().remove(&(app.to_string(), txn.to_string())) {
            self.committed.lock().unwrap().extend(objs);
        }
    }
    fn abort(&self, app: &str, txn: &str) {
        if self.prepared.lock().unwrap().remove(&(app.to_string(), txn.to_string())).is_some() {
            *self.aborted.lock().unwrap() += 1;
        }
    }
}

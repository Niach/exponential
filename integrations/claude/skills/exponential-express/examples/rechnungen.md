# Rechnungen (rechnungen.express)

> Generated from samples/apps/erechner/rechnungen.express (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

```
// erechner MVP (plan v3 §2.9.3, #VAPP-318): Rechnungen, an App Express package.
// The invoice, pdf, archive, mail and storage ports are erechner's own
// native ports, registered through the host port SDK (here: the test ports
// of apps/desktop/crates/erechner-sample). `seq` is the engine's.

app "rechnungen" { name: "Rechnungen", version: "1.0.0", requires: [seq, invoice, pdf, archive, mail, storage, files] }

record Contact { name: Text, vatId: Text?, email: Text? @unique?, leitwegId: Text?, isPublic: Bool = false,
                 datevAccount: Int?, country: Text = "DE" }
record Line { text: Text, qty: Dec, unit: Text = "C62", price: Money, vat: Dec }
record Invoice {
  number: Text? @unique?, issued: Date?, due: Date, buyer: Ref<Contact>, lines: List<Line> @max(500),
  format: enum(xrechnung_cii, xrechnung_ubl, zugferd_en16931, ebinterface_61, peppol_bis3),
  status: enum(draft, issued, sent, paid) = draft, archived: File?, currency: Text = "EUR",
  total: Money?   // gross, frozen at issue (GoBD: what was sent is what is booked)
}
record Incoming { supplier: Text, number: Text, issued: Date, gross: Money, format: Text,
                  file: File, findings: List<Text> @max(2000), status: enum(checked, invalid, paid) }
record BackupState @singleton { cursor: Text?, lastRun: DateTime? }

fn lineNet(l: Line): Money = round(l.qty * l.price, 2)
fn net(i: Invoice): Money = sum(i.lines.map(l, lineNet(l)))
fn vatOf(i: Invoice, rate: Dec): Money = round(sum(i.lines.filter(l, l.vat == rate).map(l, lineNet(l))) * rate / 100, 2)
fn vat(i: Invoice): Money = sum(distinct(i.lines.map(l, l.vat)).map(r, vatOf(i, r)))
fn gross(i: Invoice): Money = net(i) + vat(i)

invariant Invoice.flow: transition(draft -> issued, issued -> sent, sent -> paid, issued -> paid)
invariant Invoice.numbered: status == draft || number != null
invariant Invoice.leitweg: status == draft || !(buyer.isPublic) || buyer.leitwegId != null || format == ebinterface_61
invariant Invoice.lines: status == draft || size(lines) > 0
invariant Invoice.total: status == draft || total != null

// (1) issue: number, XML, validation, PDF/A-3, archive. One transaction.
port seq: seq(next)
port codec: invoice(encode, validate, detect, decode) why "Schreibt und prüft E-Rechnungen (XRechnung, ZUGFeRD)"
port pdf: pdf(render, extract) why "PDF/A-3 mit eingebetteter Rechnung"
port archive: archive(put, since) why "GoBD-Archiv, 8 Jahre aufbewahrt"

action issue(inv: Ref<Invoice>)
  requires inv.status == draft
  uses [codec, pdf, archive, seq]
{
  let today = date(now, 60)
  let no = seq.next("invoice", prefix: fill("RE-{y}-", {y: year(today)}))
  set inv.number = no
  set inv.issued = today
  set inv.status = issued
  set inv.total = gross(inv)
  let data = {number: no, issued: today, due: inv.due, currency: inv.currency,
              buyer: {name: inv.buyer.name, email: inv.buyer.email ?? "", leitwegId: inv.buyer.leitwegId ?? "", isPublic: inv.buyer.isPublic},
              lines: inv.lines, net: net(inv), vat: vat(inv), gross: gross(inv)}
  let xml = codec.encode(data, format: text(inv.format))
  let rep = codec.validate(xml)
  require size(rep.errors) == 0 else rep.errors[0].message
  let file = if inv.format == zugferd_en16931 { pdf.render("invoice.typ", data: data, embed: xml) } else { xml }
  let ref = archive.put(file, kind: "outgoing", retainYears: 8)
  set inv.archived = ref
}
ensures inv.archived != null

// (2) import: XML or PDF with an embedded e-invoice.
action importFile(f: File) uses [pdf, codec, archive] {
  let xml = if f.mime == "application/pdf" { pdf.extract(f, names: ["factur-x.xml", "zugferd-invoice.xml", "xrechnung.xml"]) } else { f }
  require xml != null else "PDF ohne eingebettete E-Rechnung"
  let fmt = codec.detect(xml)
  let doc = codec.decode(xml, format: fmt)
  let rep = codec.validate(xml)
  let ref = archive.put(f, kind: "incoming", retainYears: 8)
  insert Incoming { supplier: doc.seller.name, number: doc.number, issued: doc.issued, gross: doc.totals.gross,
                    format: fmt, file: ref, findings: rep.errors.map(e, e.message) + rep.warnings.map(w, w.message),
                    status: size(rep.errors) == 0 ? checked : invalid }
}

// (3) DATEV export: pure, apart from one file write (an effect, after commit).
port out: files(write, scope: "picked-folder") why "Speichert den DATEV-Export"

fn de(d: Dec): Text = replace(text(round(d, 2)), ".", ",")
fn extfRow(i: Invoice): Text = join([de(i.total ?? 0), "S", "EUR", "", "", "", text(i.buyer.datevAccount ?? 10000), "8400", "",
    formatDate(i.issued ?? i.due, "ddMM"), i.number ?? "", "", "", i.buyer.name], ";")

action datevExport(from: Date, to: Date) uses [out] {
  let rows = query(Invoice, where: status != draft && issued != null && issued >= from && issued <= to, orderBy: number, limit: 10000)
  let head = join(["\"EXTF\"", "700", "21", "\"Buchungsstapel\"", "12", "", "", "", "", "", "", "", "",
                   formatDate(from, "yyyyMMdd"), formatDate(to, "yyyyMMdd")], ";")
  let cols = "Umsatz (ohne Soll/Haben-Kz);Soll/Haben-Kennzeichen;WKZ Umsatz;Kurs;Basis-Umsatz;WKZ Basis-Umsatz;Konto;Gegenkonto (ohne BU-Schlüssel);BU-Schlüssel;Belegdatum;Belegfeld 1;Belegfeld 2;Skonto;Buchungstext"
  let csv = join([head, cols] + rows.map(i, extfRow(i)), "\r\n")
  out.write(fill("EXTF_Buchungsstapel_{a}_{b}.csv", {a: formatDate(from, "yyyyMMdd"), b: formatDate(to, "yyyyMMdd")}),
            encode(csv, "windows-1252"))
}

// (4) IMAP intake + SMTP send.
port inbox: mail(imap.fetch, imap.move, account: "Rechnungseingang") why "Holt eingehende E-Rechnungen ab"
port outbox: mail(smtp.send, account: "Versand") why "Versendet Rechnungen an Kunden"

action pollInbox() on schedule("*/10 * * * *") uses [inbox] {
  for m in inbox.imap.fetch(folder: "INBOX", unseen: true, limit: 50) {
    for a in m.attachments where a.mime == "application/pdf" || a.mime == "application/xml" || endsWith(a.name, ".xml") {
      call importFile(a.file)
    }
    inbox.imap.move(m.id, to: "Verarbeitet")
  }
}

action sendInvoice(inv: Ref<Invoice>)
  requires inv.status == issued && inv.buyer.email != null && inv.archived != null
  uses [outbox]
{
  set inv.status = sent
  outbox.smtp.send(to: inv.buyer.email ?? "", subject: fill("Rechnung {n}", {n: inv.number ?? ""}),
                   body: fill("Guten Tag {name},\n\nanbei Rechnung {n} über {g} EUR.\n", {name: inv.buyer.name, n: inv.number ?? "", g: de(inv.total ?? 0)}),
                   attachments: [inv.archived])
}

// (5) Backup: every archived object to the NAS, resumable by cursor.
port nas: storage(put, target: "webdav") why "Tägliche Sicherung des Archivs"

action backup() on schedule("0 18 * * *") on event("archive.put", debounce: "10m") uses [nas, archive] {
  let st = singleton(BackupState)
  let batch = archive.since(st.cursor, limit: 1000)
  for o in batch.items { nas.put(o.path, o.file) }
  set st.cursor = batch.next ?? st.cursor
  set st.lastRun = now
}

// Contacts, drafts and the Shopify extension's entry point.
action addContact(name: Text, email: Text, isPublic: Bool, leitwegId: Text) uses [] {
  require size(trim(name)) > 0 else "Name fehlt"
  insert Contact { name: trim(name), email: size(trim(email)) > 0 ? trim(email) : null, isPublic: isPublic,
                   leitwegId: size(trim(leitwegId)) > 0 ? trim(leitwegId) : null }
}

action draft(buyer: Ref<Contact>, lines: List<Line> @max(500), due: Date) uses [] {
  insert Invoice { buyer: buyer, lines: lines, due: due, format: xrechnung_cii }
}

action invoiceOrder(name: Text, email: Text, lines: List<Line> @max(500), due: Date)
  uses [codec, pdf, archive, seq, outbox]
{
  let c = upsert Contact by email { name: name, email: email }
  let i = insert Invoice { buyer: c, due: due, lines: lines, format: zugferd_en16931 }
  call issue(i)
  call sendInvoice(i)
}

action markPaid(inv: Ref<Invoice>) requires inv.status == issued || inv.status == sent uses [] {
  set inv.status = paid
}

// The screen. Its data comes from `refresh`, which the host runs when the
// screen opens and after every commit that touches the kinds it shows.
port ui: ui(setSurface)

fn statusText(i: Invoice): Text = i.status == draft ? "Entwurf" : (i.status == issued ? "Ausgestellt" : (i.status == sent ? "Versendet" : "Bezahlt"))
fn checkText(x: Incoming): Text = x.status == checked ? "Geprüft" : (x.status == invalid ? "Fehlerhaft" : "Bezahlt")
fn row(i: Invoice): Text = fill("{n} · {b}", {n: i.number ?? "Entwurf", b: i.buyer.name})

action refresh()
  on event("screen.open") on record(Invoice, insert) on record(Invoice, update)
  on record(Incoming, insert) on record(Contact, insert)
  uses [ui]
{
  let invs = query(Invoice, orderBy: due desc, limit: 200)
  let incs = query(Incoming, orderBy: issued desc, limit: 200)
  let cs = query(Contact, orderBy: name, limit: 500)
  ui.setSurface(path: "/invoices", value: invs.map(i, {id: i.id, title: row(i), due: fill("fällig {d}", {d: formatDate(i.due, "dd.MM.yyyy")}),
    total: i.total == null ? "–" : fill("{g} EUR", {g: de(i.total ?? 0)}), status: statusText(i),
    canIssue: i.status == draft, canSend: i.status == issued && i.buyer.email != null, canPay: i.status == issued || i.status == sent}))
  ui.setSurface(path: "/incoming", value: incs.map(x, {title: fill("{s} · {n}", {s: x.supplier, n: x.number}), gross: fill("{g} EUR", {g: de(x.gross)}),
    status: checkText(x), findings: join(x.findings, " · ")}))
  ui.setSurface(path: "/contacts", value: cs.map(c, {label: c.name, value: c.id}))
}

action draftOne(buyer: Ref<Contact>, line: Line, due: Date) uses [] {
  require size(trim(line.text)) > 0 else "Position fehlt"
  // public buyers take XRechnung (B2G), everyone else ZUGFeRD
  insert Invoice { buyer: buyer, lines: [line], due: due, format: buyer.isPublic ? xrechnung_cii : zugferd_en16931 }
}

root = Page(title="Rechnungen", children=[
  Toolbar(children=[
    Button(label="Posteingang abrufen", variant="outline", icon="mail", on={press: Event("pollInbox")}),
    Button(label="E-Rechnung importieren", variant="outline", icon="upload", on={press: Event("importFile")}),
    Button(label="DATEV-Export", variant="outline", icon="download", on={press: Event("datevExport", {from: $/period/from, to: $/period/to})}),
    Button(label="Sicherung", variant="outline", icon="hard-drive", on={press: Event("backup")})]),
  Card(title="Ausgang", children=[List(divided=true, children=_template($/invoices, invoiceRow))]),
  Card(title="Eingang", children=[List(divided=true, children=_template($/incoming, incomingRow))]),
  Card(title="Neue Rechnung", children=[Form(name="draft", children=[
    Select(label="Kunde", name="buyer", options=$/contacts, value=$/draft/buyer),
    FieldGroup(columns=2, children=[
      Input(label="Position", name="text", value=$/draft/text),
      Input(label="Menge", name="qty", value=$/draft/qty),
      Input(label="Preis netto", name="price", value=$/draft/price),
      Input(label="USt %", name="vat", value=$/draft/vat)]),
    DatePicker(label="Fällig", name="due", value=$/draft/due),
    FormActions(submit="Entwurf anlegen", on={cancel: Event("refresh")})],
    on={submit: Event("draftOne", {buyer: $/draft/buyer, line: {text: $/draft/text, qty: $/draft/qty, price: $/draft/price, vat: $/draft/vat}, due: $/draft/due})})]),
  Card(title="Neuer Kunde", children=[Form(name="contact", children=[
    FieldGroup(columns=2, children=[
      Input(label="Name", name="name", value=$/contact/name),
      Input(label="E-Mail", name="email", type="email", value=$/contact/email)]),
    Switch(label="Öffentlicher Auftraggeber", name="isPublic", checked=$/contact/isPublic),
    Input(label="Leitweg-ID", name="leitwegId", value=$/contact/leitwegId),
    FormActions(submit="Kunde anlegen")],
    on={submit: Event("addContact", {name: $/contact/name, email: $/contact/email, isPublic: $/contact/isPublic, leitwegId: $/contact/leitwegId})})])])
invoiceRow = Row(title=$title, subtitle=$due, meta=$total, slots={trailing: Stack(direction="horizontal", gap="xs", children=[
  Badge(text=$status, variant="secondary"),
  Button(label="Ausstellen", size="sm", variant="outline", visible=$canIssue, on={press: Event("issue", {inv: $id})}),
  Button(label="Senden", size="sm", variant="outline", visible=$canSend, on={press: Event("sendInvoice", {inv: $id})}),
  Button(label="Bezahlt", size="sm", variant="ghost", visible=$canPay, on={press: Event("markPaid", {inv: $id})})])})
incomingRow = Row(title=$title, subtitle=$findings, meta=$gross, slots={trailing: Badge(text=$status, variant="outline")})
$/invoices = []
$/incoming = []
$/contacts = []
$/period = {from: "2026-12-01", to: "2026-12-31"}
$/draft = {buyer: "", text: "", qty: "1", price: "", vat: "19", due: "2026-12-16"}
$/contact = {name: "", email: "", isPublic: false, leitwegId: ""}

test "issue numbers, validates, renders and archives" {
  given Contact { name: "Ada GmbH", email: "ada@example.org" }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "zugferd_en16931",
                  lines: [{text: "Beratung", qty: "2", price: "100.00", vat: "19", unit: "C62"}] }
  run issue(inv: "00000000000000000000000000000002") at "2026-12-02T10:00:00.000Z"
  port codec.encode -> {hash: "1111111111111111111111111111111111111111111111111111111111111111", name: "invoice.xml", mime: "application/xml", size: 4096}
  port codec.validate -> {errors: [], warnings: []}
  port pdf.render -> {hash: "2222222222222222222222222222222222222222222222222222222222222222", name: "RE-2026-1.pdf", mime: "application/pdf", size: 52000}
  port archive.put -> {hash: "2222222222222222222222222222222222222222222222222222222222222222", name: "RE-2026-1.pdf", mime: "application/pdf", size: 52000}
  expect inv.number == "RE-2026-1"
  expect inv.status == issued
  expect gross(inv) == 238.00
}

test "a failed validation rolls back" {
  given Contact { name: "Ada GmbH", email: "ada@example.org" }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "xrechnung_cii",
                  lines: [{text: "Beratung", qty: "2", price: "100.00", vat: "19", unit: "C62"}] }
  run issue(inv: "00000000000000000000000000000002")
  port codec.encode -> {hash: "1111111111111111111111111111111111111111111111111111111111111111", name: "invoice.xml", mime: "application/xml", size: 4096}
  port codec.validate -> {errors: [{code: "BR-DE-15", message: "Leitweg-ID fehlt"}], warnings: []}
  expect rollback "require"
}

test "a public buyer without Leitweg-ID breaks the invariant" {
  given Contact { name: "Stadt Linz", email: "einkauf@linz.example", isPublic: true }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "xrechnung_cii",
                  lines: [{text: "Beratung", qty: "1", price: "50.00", vat: "19", unit: "C62"}] }
  run issue(inv: "00000000000000000000000000000002")
  port codec.encode -> {hash: "1111111111111111111111111111111111111111111111111111111111111111", name: "invoice.xml", mime: "application/xml", size: 4096}
  port codec.validate -> {errors: [], warnings: []}
  port archive.put -> {hash: "1111111111111111111111111111111111111111111111111111111111111111", name: "invoice.xml", mime: "application/xml", size: 4096}
  expect rollback "invariant"
}

test "importFile reads an XRechnung" {
  run importFile(f: {hash: "3333333333333333333333333333333333333333333333333333333333333333", name: "lieferant.xml", mime: "application/xml", size: 3000})
  port codec.detect -> "xrechnung_cii"
  port codec.decode -> {seller: {name: "Lieferant AG"}, number: "L-77", issued: "2026-11-30", totals: {gross: "119.00"}}
  port codec.validate -> {errors: [], warnings: [{code: "W1", message: "Skonto ohne Frist"}]}
  port archive.put -> {hash: "3333333333333333333333333333333333333333333333333333333333333333", name: "lieferant.xml", mime: "application/xml", size: 3000}
  expect size(Incoming) == 1 && Incoming[0].supplier == "Lieferant AG" && Incoming[0].status == checked
}

test "importFile refuses a PDF without an e-invoice" {
  run importFile(f: {hash: "4444444444444444444444444444444444444444444444444444444444444444", name: "scan.pdf", mime: "application/pdf", size: 90000})
  port pdf.extract -> null
  expect rollback "require"
}

test "datevExport writes one file after commit" {
  given Contact { name: "Ada GmbH", email: "ada@example.org", datevAccount: 10001 }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "xrechnung_cii", status: "issued", total: "238.00",
                  number: "RE-2026-1", issued: "2026-12-02", lines: [{text: "Beratung", qty: "2", price: "100.00", vat: "19", unit: "C62"}] }
  run datevExport(from: "2026-12-01", to: "2026-12-31")
  expect Invoice[0].status == issued
}

test "sendInvoice queues the mail" {
  given Contact { name: "Ada GmbH", email: "ada@example.org" }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "xrechnung_cii", status: "issued", number: "RE-2026-1", total: "238.00",
                  issued: "2026-12-02", archived: {hash: "1111111111111111111111111111111111111111111111111111111111111111", name: "RE-2026-1.xml", mime: "application/xml", size: 4096},
                  lines: [{text: "Beratung", qty: "2", price: "100.00", vat: "19", unit: "C62"}] }
  run sendInvoice(inv: "00000000000000000000000000000002")
  expect inv.status == sent
  expect effect outbox.smtp.send {to: "ada@example.org", subject: "Rechnung RE-2026-1"}
}

test "sendInvoice refuses a draft" {
  given Contact { name: "Ada GmbH", email: "ada@example.org" }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "xrechnung_cii",
                  lines: [{text: "Beratung", qty: "2", price: "100.00", vat: "19"}] }
  run sendInvoice(inv: "00000000000000000000000000000002")
  expect refused "requires"
}

test "pollInbox runs from its schedule and files the mail after commit" {
  run pollInbox() at "2026-12-02T10:10:00.000Z" as trigger
  port inbox.imap.fetch -> [{id: "7", from: "rechnung@lieferant.example", subject: "Rechnung L-77", unseen: true,
                             attachments: [{name: "L-77.xml", mime: "application/xml", file: {hash: "3333333333333333333333333333333333333333333333333333333333333333", name: "L-77.xml", mime: "application/xml", size: 3000}}]}]
  port codec.detect -> "xrechnung_cii"
  port codec.decode -> {seller: {name: "Lieferant AG"}, number: "L-77", issued: "2026-11-30", totals: {gross: "119.00"}}
  port codec.validate -> {errors: [], warnings: []}
  port archive.put -> {hash: "3333333333333333333333333333333333333333333333333333333333333333", name: "L-77.xml", mime: "application/xml", size: 3000}
  expect size(Incoming) == 1
  expect effect inbox.imap.move {id: "7", to: "Verarbeitet"}
}

test "backup copies a batch and moves the cursor" {
  run backup()
  port archive.since -> {items: [{path: "outgoing/RE-2026-1.pdf", file: {hash: "2222222222222222222222222222222222222222222222222222222222222222", name: "RE-2026-1.pdf", mime: "application/pdf", size: 52000}}], next: "c1"}
  expect BackupState[0].cursor == "c1"
}

test "addContact refuses an empty name" {
  run addContact(name: " ", email: "", isPublic: false, leitwegId: "")
  expect rollback "require"
}

test "markPaid closes an issued invoice" {
  given Contact { name: "Ada GmbH", email: "ada@example.org" }
  given Invoice { buyer: "00000000000000000000000000000001", due: "2026-12-16", format: "xrechnung_cii", status: "issued", number: "RE-2026-1", total: "238.00",
                  issued: "2026-12-02", lines: [{text: "Beratung", qty: "2", price: "100.00", vat: "19", unit: "C62"}] }
  run markPaid(inv: "00000000000000000000000000000002")
  expect inv.status == paid
}
```

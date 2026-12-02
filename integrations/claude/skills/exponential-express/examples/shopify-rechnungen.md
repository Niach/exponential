# Shopify-Bestellungen (shopify-rechnungen.express)

> Generated from samples/apps/erechner/shopify-rechnungen.express (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

```
// erechner MVP (plan v3 §2.9.3 (6), #VAPP-318): a store extension. Paid
// Shopify orders become issued, archived and mailed ZUGFeRD invoices in
// Rechnungen, through a cross-app call pinned by the package hash.

app "shopify-rechnungen" { name: "Shopify-Bestellungen", version: "0.6.0", requires: [net, webhook] }

port shop: net(https.get, origins: ["https://{shop}.myshopify.com"]) why "Prüft die Verbindung zum Shop"
port hook: webhook(path: "shopify/orders-paid", hmac: "shopify") why "Hört bezahlte Bestellungen"
uses-app "rechnungen" @1 (invoiceOrder)

record ShopCustomer { name: Text, email: Text }
record ShopLine { title: Text, quantity: Int, price: Text, taxRate: Dec }
record ShopOrder { orderId: Int, name: Text, customer: ShopCustomer, lineItems: List<ShopLine> @max(250) }
record Order { ref: Text @unique, total: Money, paidAt: DateTime }
record ShopSettings @singleton { shop: Text?, auto: Bool = true }

action connect(shop: Text) uses [shop] {
  let r = shop.https.get(fill("https://{s}.myshopify.com/admin/api/2024-10/shop.json", {s: shop}))
  require r.status == 200 else fill("Shopify antwortet {c}", {c: r.status})
  let st = singleton(ShopSettings)
  set st.shop = shop
}

action toggleAuto(auto: Bool) uses [] {
  let st = singleton(ShopSettings)
  set st.auto = auto
}

action onPaid(order: ShopOrder) on hook uses [rechnungen] {
  let st = singleton(ShopSettings)
  require st.auto else "Automatische Abrechnung ist aus"
  insert Order { ref: order.name, total: sum(order.lineItems.map(li, money(li.price) * li.quantity)), paidAt: now }
  call rechnungen.invoiceOrder(order.customer.name, order.customer.email,
    order.lineItems.map(li, {text: li.title, qty: dec(li.quantity), unit: "C62", price: money(li.price), vat: li.taxRate * 100}),
    dateAdd(date(now, 60), 14, "day"))
}

root = Page(title="Shopify", children=[
  Card(title="Verbindung", children=[Row(title=$/settings/shop, subtitle="verbunden", icon="shopping-bag")]),
  Switch(label="Bezahlte Bestellungen automatisch abrechnen", name="auto", checked=$/settings/auto,
         on={change: Event("toggleAuto", {auto: $/settings/auto})}),
  Card(title="Bestellungen", children=[List(divided=true, children=_template($/orders, orderRow))])])
orderRow = Row(title=$ref, subtitle=$paidAt, meta=$total)
$/settings = {shop: "", auto: true}
$/orders = []

test "toggleAuto switches it off" {
  run toggleAuto(false)
  expect ShopSettings[0].auto == false
}

test "connect checks the shop" {
  run connect("acme")
  port shop.https.get -> {status: 200, body: "{\"shop\":{\"name\":\"Acme\"}}"}
  expect ShopSettings[0].shop == "acme"
}

test "connect refuses an unknown shop" {
  run connect("nope")
  port shop.https.get -> {status: 204, body: ""}
  expect rollback "require"
}

test "onPaid does nothing with auto off" {
  given ShopSettings { id: "singleton", auto: false }
  run onPaid({orderId: 1001, name: "#1001", customer: {name: "Ada GmbH", email: "ada@example.org"},
              lineItems: [{title: "Tasse", quantity: 2, price: "12.50", taxRate: "0.19"}]})
  expect rollback "require"
}
```

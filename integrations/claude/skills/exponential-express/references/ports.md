# Ports: declared, granted, decided; the built-in and first-party kinds

> Generated from docs/spec/apps.md Part I (A7) and packages/eengine/fixtures/ports.json (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A7. Ports (`express-check.json` `portCases`)

- **Kinds** come from the host profile (the port SDK, #VAPP-313): `{kind, ops: {op: {class, params, result, maxItems?, source?, clearance?}}, types, scope}`. Engine 1 builds in `seq` and `app` only; `files`, `net`, `storage`, `webhook` are Exponential host ports; `system` (this computer's readings, the weather, a colour pick, your agent and your devices; screens only) is arcOS's, for the packages it ships: a team app must not declare it yet, no other host knows the kind; `mail` (the person's own email: inbox, reading, replying, writing, accounts; screens only) is arcOS's too, and only the Email its extension store installed gets it: in any other package its sources stay empty and its calls do nothing; erechner registers `invoice`, `pdf`, `archive` itself.
- **Declared ⊆ granted:** an action uses only ports in its `uses`, `uses` ⊆ the package's `ports`, and a port's ops ⊆ its declared `ops`. At install, consent grants each port (ops ⊆ declared, scope narrower or equal: attenuation only). A required port without a grant refuses the load (`portNotGranted`); an `optional` one disables the actions that use it. An unused declared port is a warning (`unusedPort`; the dataset gate rejects it).
- **`app` ports** (`uses-app "rechnungen" (Invoice, Contact, issue, sendInvoice)`): `{kind: "app", target: {id, major, hash}, imports: {records, actions}}`. The caller may hold and pass `Ref`s of imported kinds; imported actions run inside the caller's transaction against their OWN package's state (its invariants checked at the end, a rollback drops every side), and the commit reports each import's state, roots, outbox and inputs (`express-actions.json` `crossAppCases`). Pinned by hash, so the wiring is acyclic; engine 1 wires one level (an import calling its own imports answers `crossAppUnavailable`).


## Kinds every host knows

Engine kinds (never registered by a host): `app`, `seq`, `ui`. Reserved kind names: `app`, `bind`, `consent`, `engine`, `records`, `seq`, `ui`.

- **`files`** (Files): `list(path = "")` read → `List<Entry>`, `read(path)` read → `File`, `write(path, file)` effect; scope `scope`
- **`net`** (Network): `https.get(url)` read → `Response`, `https.post(url, body = "", contentType = "application/json")` effect; scope `origins` (required), `auth`
- **`webhook`** (Webhooks): no ops (triggers only); scope `path` (required), `hmac`
- **`kv`** (Storage): `get(key)` read → `Text?`, `set(key, value)` reserve, `delete(key)` reserve
- **`vault`** (Secrets): `read(name)` read → `Text?`; scope `keys` (required)
- **`system`** (This computer): `cpu(rows = false)` read → `Reading`, `memory(rows = false)` read → `Reading`, `temperature(sensor = "", rows = false)` read → `Reading`, `gpu(card = "", rows = false)` read → `Reading`, `weather(place, rows = false)` read → `Reading`, `places(query)` read → `List<Place>`, `color(placement)` read → `Reading`, `pickColor()` effect, `agent()` read → `Reading`, `ask()` effect, `devices()` read → `Reading`, `arc()` read → `Reading`
- **`mail`** (Email): `inbox()` read → `Inbox`, `mail(id = "")` read → `Mail`, `draft(out = "")` read → `Draft`, `answer()` read → `Answer`, `sending()` read → `Sending`, `setup(account = "")` read → `Setup`, `servers()` read → `Servers`, `link()` read → `Link`, `mark(id, seen)` effect, `archive(id)` effect, `save(id, index)` effect, `beginAnswer(id)` effect, `keep(from = "", to = "", subject = "", text = "", answer = false)` effect, `send(from, to, subject, text)` effect, `reply(text)` effect, `discard(stay = false)` effect, `find(address, typing = false)` effect, `connect(account, address, password, imap, smtp)` effect, `cancel()` effect, `remove(account)` effect, `check()` effect, `openLink(open)` effect

## Host profiles

- desktop: app, files, kv, mail, net, seq, system, ui, vault, webhook
- phone: app, files, kv, net, seq, ui, vault
- web: app, kv, net, seq, ui
- server: app, kv, net, seq, ui, vault, webhook

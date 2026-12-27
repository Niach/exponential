# The format 7 envelope, signing, uses-app and the limits

> Generated from docs/spec/apps.md Part I (A3, A12) (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A3. The package envelope (`express-package.json`)

```jsonc
{
  "format": "exponential-app", "version": 7,       // a host reads exactly 7 after the flag day (#VAPP-315)
  "kind": "app",                                    // app | catalog | component (reserved) | provider (desktop runtime only); the last two refused `kindNotLoadable`
  "id": "rechnungen", "packageVersion": "1.0.0",   // id ^[a-z][a-z0-9-]{0,63}$, SemVer
  "engine": 1,                                      // the stdlib + semantics version this package was checked against
  "name": "Rechnungen",
  "requires": ["seq", "invoice"],                   // port kinds the host profile must offer, else `missingPortKind`
  "uses": [{ "kind": "app", "id": "rechnungen", "major": 1, "hash": "blake3:…" }],
  "assets": [{ "path": "invoice.typ", "mime": "text/plain", "size": 1834, "hash": "blake3:…" }],
  "body": { … },                                    // by kind: app = A4; catalog = {components, macros?, enums?, defs?, instructions?, theme?} (#VAPP-316)
  "hash": "blake3:<hex>",                           // over JCS(envelope without hash + signature), domain "exp.package.v1"
  "signature": { "alg": "ed25519", "key": "<base64url>", "sig": "<base64url over the 32 hash bytes>" }
}
```

- **Content addressed:** `hash` = `blake3("exp.package.v1" ‖ JCS(envelope minus hash, signature))`; assets are covered by their own `hash` entries (the bytes ship beside the IR). `uses` pins a dependency by `hash`; a different hash is a different package.
- **Kinds:** `app` (records, fns, invariants, ports, actions, screens, tests), `catalog` (macro-only components over core and other installed catalogues + an optional theme; #VAPP-316), `component` (signed native/WASM, reserved; every v1 host refuses it), `provider` (EXP-2784: IMPLEMENTS a port kind with a sandboxed Rhai script; body = `express-provider.json`: `interface` (a port kind in A7's shape, ops `read` or `effect`, results labelled `untrusted:<id>` by default), `feeds`, `runtime: "rhai"` + `entry`, `ports` the script uses with a `why` and a permission group, `tests`; the pure engine and every SDK reader refuse it `kindNotLoadable`, the desktop runtime `apps/desktop/crates/eengine-provider` loads it; docs/spec/app-wrappers.md 3.2). No `pack` kind: country packs are erechner's own ports.
- **Catalogs in an app (#VAPP-316):** an app pins each catalog it renders in `uses` (`{kind: "catalog", id, major, hash}`) and delivers the envelopes in `body.catalogs`; the host view (`hostView`, `resolveCatalogUses`) refuses a pin no delivered catalog answers by id, hash and major, and hands the renderers the macros under `@catalogId` `https://ui.exponential.at/catalogs/packages/<id>/v<major>`. Install refuses a catalog that is not macro-only or not pure (no data reads, host or write functions, own actions, colour literals or URLs; declared events only; at most 200 parts per macro, 4 nested): packages/exponential-ui/docs/package-format.md "Catalogs".
- #VAPP-315 owns the byte-level signing cases (`express-sign.json`) and the format 6 → 7 converter (`express-convert.json`); this part owns the shape and the refusals in `envelopeCases`. The SDK reads 7 with `readEnvelope` (TS `host/envelope.ts`, Rust `host::package7`); `samples/apps/v7/<id>/` holds every template converted and signed by the pinned template key (assets beside `package.json`). Hosts keep serving format 6 until the flag day (#VAPP-197), which also rewrites `app_records.kind` to the PascalCase kind names.
- **The converter is mechanical** (`convertPackage6`, TS + Rust twins): records → typed fields (+ min/max invariants), actions → steps, capabilities / tools / upstreams / `exponential_*` → ports (#VAPP-313 `capabilityPorts`), exposes → actions with `expose`, the app agent's `run` triggers → actions with `on`, `${…}` → `fill()`, `harness_*` → `app_*`, `records:<kind>` → `records:<Kind>`. Surface `set` steps, toasts and navigation become the builtin `ui` port (effects applied after commit), `data.<p>.rows` of a plain `records:<kind>` binding becomes a query, `now()`/`today()`/`me` become action inputs the host passes, upserts and deletes by an id expression become by-id queries, read exposes stay format 6 `exposes`. A list index in an action (`rows[0].n`) is guarded: format 6 read past the end as null, the format 7 engine refuses it (`index`), so it becomes `(size(rows) > 0 ? rows[0].n : null)` with an `indexGuard` warning (#VAPP-360). A patch keeps what its caller left out (format 6's rule, #VAPP-360): a field whose value can be null becomes `orElse(e, target.field)`, and an optional param an app's form emptied ("") clears it, told apart by the param `_cleared: List<Text>?` the host fills. An app WRITTEN in format 7 says this itself: `update r with {b: b}` with a left-out `b: Dec?` stores null. Reviewable rewrites are coded warnings; what still has no format 7 form (other surface reads, expression tests, migrations) is a coded issue; nothing is guessed. The appBody also carries the format 6 UI keys screens need (`catalogId`, `theme`, `sources`, `queries`, `share`) and a record's `title`, `description`, `policy`, unchanged.

## A12. Limits (engine 1)

| | cap | code |
|---|---|---|
| package IR | 4 MiB | `packageTooLarge` |
| kinds / fields per kind | 64 / 128 | `tooManyKinds`, `tooManyFields` |
| CEL source | 4000 characters | `exprTooLong` |
| steps per action body | 1000 | `tooManySteps` |
| `for` depth | 4 | `forTooDeep` |
| list bound, query `limit` | 100 000 | `unboundedList`, `missingLimit` |
| Text value | 1 MiB | `textBound` |
| fuel per action | 10 000 000 | `fuel`, `costBound` |
| blobs per action | 16 MiB | `blobBound` |

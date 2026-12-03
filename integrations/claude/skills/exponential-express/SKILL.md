---
name: exponential-express
description: "Build, test, sign and install an App Express app (format 7): one .express source with records, fn, invariants, ports, actions with steps, tests and genUI screens; the CEL subset with exact decimals; ports as the only permissions (op classes read, reserve, effect; grants; the outbox); the signed, content-addressed package envelope and uses-app; determinism, labels and the transition log; with erechner's invoicing app as the worked example. Use when writing or changing an app (format 7: a .express file or the envelope sent through exponential_apps_write upsert), or registering native ports for one."
---

# App Express

> Generated from docs/spec/apps.md Part I and packages/eengine/fixtures (genUI 0.22.0) — do not edit; regenerate with packages/exponential-ui/scripts/generate-skills.ts.

An app is **one `.express` source**: genUI Express screens (`root = Page(…)`) plus six declaration forms (`app`, `record`, `fn`, `invariant`, `port`, `action`) and `test` blocks. The compiler (a2ui-express, #VAPP-314) lowers it to the **format 7 IR**, a JSON document inside a signed, content-addressed **package envelope** (#VAPP-315). One pure Rust interpreter, **`eengine-core`** (#VAPP-312: `no_std`, no I/O, no floats, no threads), type-checks the IR at load and runs actions on every host: desktop natively, phones through `eengine-ffi`, the web through wasm (#VAPP-317). Expressions are CEL with **Decimal** instead of doubles; actions are a **small total step language**; **ports** are the only authority; every action is **one transaction** over a snapshot with invariant checks, full rollback and an **outbox** for effects; every commit appends a **transition-log entry** carrying BLAKE3 state roots, so any peer holding the package and the recorded inputs can replay it. Nothing app-specific lives upstream: erechner's invoice, pdf and archive ports are registered by erechner through the host port SDK (#VAPP-313).

## Workflow

The workflow every author (a person, a session, a local model) follows; the site's tutorial (exponential.at/docs/sdk/apps/express/tutorial/) walks it on erechner's Rechnungen (`samples/apps/erechner/`, test host `apps/desktop/crates/erechner-sample`).

1. **Know the host.** The port kinds the app may use are the target host's registry (`PortRegistry::port_kinds()`, or `ports.json` `builtins` + `profiles` for Exponential's hosts): their ops, op classes, params in positional order and scope keys. A kind the host lacks is not installable there (`requires`); a domain kind (invoices, mail, archives) is the vendor's own port, registered through the port SDK, never something to ask the Engine for.
2. **Write one `.express` file:** `app` (id, name, version, `requires`), the records with bounds on every list (`@max`), `fn`s, invariants (a `transition(…)` for every status enum), one `port` per authority with a `why`, actions with `uses` listing exactly the ports their steps call, the screens (`root = Page(…)`, data through `port ui: ui(setSurface)` and a `refresh` action on `event("screen.open")` and `record(…)` triggers), and a `test` per action and per rollback path (`port p.op -> JSON` answers each read/reserve call in order).
3. **Compile** with `a2ui_express::app::compile_app(source, &AppOptions { port_kinds, resolved, screens })`: `port_kinds` = the host's kinds (they name positional arguments), `resolved` = each `uses-app` dependency `{id: {major, hash, actionParams}}`, `screens` = a `Compiler` over genUI's core catalog (`eui-core/src/generated/express.catalog.json`) plus the package's catalogs. Errors are `{code, line, column}` (A4's `errorCases`). `decompile_app` is the inverse; `grammar::lark` exports a Lark grammar of the package for constrained generation.
4. **Check and test:** `cargo run -p eengine-gates -- check app.express --profile host.json [--fixtures ports.json] [--spec spec.json]` (A13) compiles, checks and runs the package's tests plus property runs in one call; `--profile` = `{portKinds}` of the target host; exit 0 = nothing failed, the JSON report names every failing gate with `{code, path}`. Fix until gates 1 to 8 pass (gate 9 needs a renderer: `skipped` from the CLI). The same steps as a library: `eengine_core::ir::parse_body`, `eengine_core::check::check(&body, &kinds, &LoadContext)` (kinds = `builtin_kinds()` + `parse_port_kinds(port_kinds)`; `LoadContext.uses`/`installed` for `uses-app`), then `eengine_core::packtest::run_tests(id, &body_json, &body, &kinds)`, as `erechner-sample/tests/package.rs` does (`cargo test -p erechner-sample`); on the web the checker is `expressEngine(wasm).check`.
5. **Sign** the envelope (A3): `hash` = the content address, `signature` = Ed25519 over the 32 hash bytes (TS `signEnvelope(env, seed)`, Rust `envelope_digest` + any Ed25519, e.g. `erechner_sample::sign`); assets get `assetEntry` entries first. The seed never enters the repository, a log or a message; a session without one leaves the package unsigned and says so.
6. **Install** on the desktop with New › App › Install from file… (`crates/ui/src/local_apps.rs`): the envelope checks, the signature (unsigned is refused), the `uses` pins, the checker with the host's kinds, the consent sheet from the ports, then the package's own tests. A host of its own installs through `eengine::express::ExpressApp::load` with the grants `consent_grants` makes of the person's answer.
7. **Publish to a team over MCP** (#VAPP-324): `exponential_apps_write {op: "upsert", slug, package: <envelope>, note}` (tRPC `apps.upsertPackage` / `create`) takes the format 7 envelope `{format: "exponential-app", version: 7, kind: "app", id, packageVersion, engine: 1, name, body}`; an unsigned envelope may omit `hash` (the server stamps the content address; a wrong one is refused). `exponential_apps {op: "get"}` returns the head as format 7. Until the cutover a format 6 package still writes: it converts server-side, its reviewable rewrites come back as `format7Warnings`, and an issue that changes an action refuses the write. Write format 7.

## Checklist

- Every list has a bound: `@max(n)` on fields and params, `limit:` on every query, a literal `limit` on port reads that return lists.
- Time is the action's `now` input (`date(now, 60)` for a local date); there is no `now()`, `today()` or random.
- Numbers are Int or Dec, never floats: `round(x, 2)` for money; Dec values in JSON are strings (`"12.50"`).
- Each port: the fewest ops, the narrowest scope, a `why`. Mark a port optional (`?`) when the app is useful without it.
- Put a status enum under a `transition(…)` invariant; put every business rule that must always hold in an invariant, not only in a `require`.
- `effect` ops (mail, file writes, posts) queue for after commit; never read their result. Use `reserve` ops (`seq.next`, an archive put) for what must undo on rollback.
- `declassify` only in actions a screen event runs; never in triggered, exposed or called actions.
- One test per action and per rollback path; each `port p.op -> JSON` answers one call, in order.
- Done = `eengine-gates check` passes gates 1 to 8 (no unused port, op, use or require; no invariant or contract broken by a property run).
- Nothing app-specific goes upstream: a domain port (invoice, pdf, mail) is the vendor's, registered through the host port SDK (`eengine::ports::Port`).
- Screens are genUI Express over core components (and the package's macro-only catalogs): the `exponential-genui` skill; components via exponential_apps {op: "catalog"}.

## References (read on demand)

- `references/language.md` — The .express language: grammar, types, lowering to the IR.
- `references/values-and-cel.md` — Values, Decimal numbers, typing, totality and the CEL stdlib.
- `references/actions.md` — Actions: the transaction, op classes, the outbox, number ranges, blobs.
- `references/ports.md` — Ports: declared, granted, decided; the built-in and first-party kinds.
- `references/package.md` — The format 7 envelope, signing, uses-app and the limits.
- `references/gates.md` — The whole-app gates (eengine-gates): what a finished app must pass.
- `references/security.md` — The ten decisions, labels, determinism and the transition log.

## Worked examples (complete .express sources from samples/apps/erechner, one per file)

- `examples/rechnungen.md` — **Rechnungen**: 5 records, 9 ports, 12 actions, 12 tests
- `examples/shopify-rechnungen.md` — **Shopify-Bestellungen**: 5 records, 2 ports, 3 actions, 4 tests

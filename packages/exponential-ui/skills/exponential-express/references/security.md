# The ten decisions, labels, determinism and the transition log

> Generated from docs/spec/apps.md Part I (A2, A8, A9, A10) (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A2. The ten decisions (all in engine 1)

| # | Decision | Where it is locked |
|---|---|---|
| 1 | **Determinism contract**: no ambient time, random, floats, locale or iteration order; `now`, `rand` and every port result are logged inputs; Decimal only; records iterate in id order; the package pins `engine: 1` | A9, `express-log.json` `determinism` |
| 2 | **Capabilities only**: ports are declared statically, attenuable, never named dynamically; cross-app calls are `app` ports pinned by hash; bindings per install | A7, `express-check.json` `portCases` |
| 3 | **IFC label hook**: `labels` on kinds and fields, `source`/`clearance` on port ops, `declassify` only in gesture-triggered actions; default label `pkg:<id>`; reserved now, flow enforcement later | A8, `express-check.json` `labelCases` |
| 4 | **Transition-log entry + state root** (BLAKE3 Merkle over records sorted by package, kind, id) | A10, `express-log.json` |
| 5 | **Pure `no_std` interpreter core** (`eengine-core`) | A11 |
| 6 | **Effects only through the outbox**, with idempotency keys; reads are recorded | A6, `express-actions.json` |
| 7 | **Package kinds in one envelope**: `app`, `catalog`, `component` (reserved, refused in v1) | A3, `express-package.json` |
| 8 | **Catalogue extensions are macros only** (kind `catalog`, #VAPP-316) | A3 |
| 9 | **Sync class per record kind**: `local` · `mergeable` · `coordinated` (default `local`) | A5, `express-check.json` `syncCases` |
| 10 | **The checker runs on the IR**, never on the source: generated and hand-written JSON get the same guarantees | A4 |

Danny's calls (2026-12-02): all ten in v1; unsafe components first-party and reviewed only (the `component` kind is reserved and not loadable in v1); Rerusted merges into this stack; number ranges per device (A6.4); nothing erechner-specific goes upstream (no country packs, no `pack` kind, no invoice/transport ports).

## A8. Labels (the hook, `labelCases`)

`labels` on kinds and fields (tags like `finance`, `pii`, `secret:<vault-id>`, `ml:untrusted`); port ops carry `source` (labels their results get) and `clearance` (labels their args may carry). Default label: `pkg:<id>`. `declassify` binds a copy without the named labels; the checker refuses it outside actions reachable only from screen events (`declassifyNeedsGesture`) and the run refuses it unless `origin` is `gesture`; every declassify is listed in the log entry. Engine 1 validates and records labels; flow enforcement (a pc label on `if`/`for`) arrives without a format change.

## A9. Determinism

Same package + same pre state + same invocation (`args`, `now`, `rand`, `origin`, device) + same port results ⇒ the same outcome, post root, outbox and log entry hash. Ids are `hex(blake3("exp.id.v1" ‖ rand ‖ u32 n))[..32]` for the n-th insert. Records iterate in id order, maps in key order (bytewise), `distinct`/`groupBy` keep first occurrence. Text functions are code-point based, ASCII case only. `express-log.json` `determinism` lists the inputs and what may never be read.

## A10. The transition log and the state root (`express-log.json`)

- **Canonical value encoding (CVE):** a tag byte + payload (`null 00 · bool 01 · int 02 i64 BE · dec 03 scale u8 + i128 BE · text 04 u32 len + UTF-8 · date 05 i32 · datetime 06 i64 · enum 07 · ref 08 · list 09 u32 count + items · record 0A u32 count + (name, value) sorted by name, nulls omitted · file 0B hash32 + name + mime + u64 size`).
- **Leaf** = `blake3("exp.leaf.v1" ‖ text(package) ‖ text(kind) ‖ text(id) ‖ CVE(record))`; leaves sorted by (package, kind, id) bytewise; **node** = `blake3("exp.node.v1" ‖ left ‖ right)`, an odd last node is promoted; the empty store's root = `blake3("exp.empty.v1")`.
- **Entry** (one per committed top-level action):
  `{v: 1, seq, prev, author, package: "id@blake3:…", action, origin, args, inputs: [{port, op, hash}], now, rand, pre, post, effects: [{key, port, op, args}], declassify: [], imports?: [{package, pre, post}], hash, sig}` (`imports` only when a cross-app call touched another package); `args` and hashes are `blake3(CVE(value))` hex; `hash` = `blake3("exp.entry.v1" ‖ JCS(entry minus hash, sig))`; `sig` = Ed25519 over the 32 hash bytes by the device key (eNet install key / Rerusted device cert), signed by the host, never by the core.
- Replay (any peer with the package, the entries and the input values) re-derives `post` and `hash`; a mismatch is a signed contradiction (§4.2 of the stack plan).

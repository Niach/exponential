# Actions: the transaction, op classes, the outbox, number ranges, blobs

> Generated from docs/spec/apps.md Part I (A6) (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A6. Actions: one transaction (`express-actions.json`)

### A6.1 The run

1. Snapshot the store (pre root). Bind the params (checked against their types), `now`, `rand`, the `origin` (`gesture` · `trigger` · `agent` · `call`) and the device.
2. `requires` false = **refused** (no transaction, no log entry).
3. Run the steps on a working copy. Any failure (`require`, `overflow`, `divisionByZero`, `dangling`, `null`, `unique`, `listBound`, `fuel`, `portFailed`, `seqExhausted`, `portNotGranted`) = **rolled back**: the working copy, the outbox entries and the blobs are dropped and every `reserve` op is aborted.
4. Transitions are checked **at each write** of their field, so one transaction may walk several edges (insert as `draft`, `call issue`, `call send`): a `set`/`update` from old → new must be an edge or unchanged, an `insert` must hold the field's default; else **rolled back** `transition`, naming the invariant, at the writing step. After the steps, for every touched stored record (inserted or updated, not deleted) in (kind, id) order: the kind's expression invariants in declaration order, then `@unique` over the kind; last the action's `ensures`. The first failure = **rolled back** (`invariant` naming it, `unique`, `ensures`).
5. **Commit:** the post root, the outbox entries (A6.3), the blobs, the reservations to commit and the log entry (A10). A nested `call` runs inside the same transaction: its `requires` is checked at the call, its `ensures` at its end, invariants once at the outer end.

### A6.2 Port op classes (declared by the port kind)

| class | runs | result |
|---|---|---|
| `read` | now, through the host; must not change anything outside | a logged input (`inputs`), replayed from the log |
| `reserve` | now as `prepare`; committed or aborted with the transaction (`seq.next`, an archive put) | a logged input |
| `effect` | after commit, from the outbox, retried by the host (#VAPP-313) | none (using it = `effectResultUsed`) |

### A6.3 The outbox

Every `effect` call appends `{key, port, op, args}` in step order (nested calls included). `key` = the first 16 bytes, hex, of `blake3("exp.outbox.v1" ‖ pre root ‖ args hash ‖ u32 index)`: stable across replays, so the host's retries are idempotent. The host's runner owns retries, backoff and the UI status (#VAPP-313); the core only produces entries.

### A6.4 Number ranges and singletons

`seq` is engine 1's one built-in port kind (still declared, `port seq: seq(next)`): `seq.next(name, prefix = "", width = 1)` returns `prefix + zero-padded counter` from the device's range for `(name, prefix)`; the counter lives in the store as kind `$seq` and moves with the transaction, so a rollback consumes nothing (gap-free per range, GoBD). Ranges are **per device**: an app without a `coordinated` kind gets `[1, 2^63 − 1)` on first use; in an app with one, the host installs each device's ranges (state) and an exhausted or missing one = `seqExhausted`. `singleton(Kind)` reads the kind's one record (id `"singleton"`), inserting it with the defaults on first use.

### A6.5 Blobs

`encode(text, charset)` makes a `File` whose bytes the transaction carries (≤ 16 MiB per action, `blobBound`); they are handed to the host at commit with the outbox. Every other `File` is a handle the host resolves.

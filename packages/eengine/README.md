# @exponential_app/engine

The Engine's contract (#VAPP-259, `docs/spec/apps.md` §13.1). The Engine is the stateful runtime around genUI that runs Apps in every host: Exponential, the softcoded app, eDE and exported apps. The Apps format and its pure logic stay in genUI's host (`@exponential_app/eui/host`, `eui-core/src/host`). Each `fixtures/*.json` is the spec (its `$comment`) plus the cases. `src/` holds the pure TypeScript reference that replays them. It is the web's twin of the Rust crate `eengine`, which replays the same fixtures.

```ts
import { brokerDecide, consentSheet, lifecycleStep } from "@exponential_app/engine"
import fixture from "@exponential_app/engine/fixtures/capabilities.json" with { type: "json" }
```

Inside this monorepo the workspace package is `@exp/eengine` (private, the same entries); every `eengine-v*` tag publishes it to npm (`release/prepare-npm.ts`; Node 18+, Bun, Deno). Swift and Kotlin reach the Rust crate through `eengine-ffi`: SwiftPM `ExponentialEngine`, Maven `at.exponential:engine`.

| fixture | covers |
|---|---|
| `lifecycle.json` | launch, foreground, background, terminate, `online`, deep links (`crossAppTarget`), notification taps; the effects (open, flush, sources, automations, persist, refused) |
| `consent.json` | the sheet's answer, grant writes (only the ConsentUi, only after a gesture), the Vault record, reconciling on a package load, the ask sheet and the Permissions sheet as genUI surfaces |
| `capabilities.json` | the capability catalog (scopes, `ask` vs `picker`, host-only), `<capability>__<tool>` / `<capability>.<tool>` names, the one broker for UI and agent calls, an agent's tool list, the audit row |
| `device-ports.json` | the device ports of an exported app (`device.<capability>`): their kinds, a call's tool and its words, every tool's schemas, the bridge to a native provider (validation, app files, notification ids and taps) and the `print.pdf` layout, byte for byte |
| `providers.json` | the `HostConfig` (required and optional providers; no telemetry, no updates), identity kinds (local = "me"), the network policy |
| `outbox.json` | a `$ref` to `domain-contract` `app-records.json` `outbox` (O1, not copied) plus when it applies (sync provider = queue, none = write through) and the account's queue (`syncedCases`, `SyncedRecordStore`: one outbox per account over the host's `OutboxLog`) |
| `express-package.json` | App Express / format 7 (#VAPP-311, `docs/spec/apps.md` Part I): the envelope, the kinds (`app`, `catalog`, `component` reserved), the IR's JSON Schema, envelope refusals |
| `express-grammar.json` | the `.express` grammar (EBNF), the type grammar, the lowering rules, source → IR pairs |
| `express-values.json` | values and JSON forms, Decimal (HALF_UP, scales), the engine 1 CEL stdlib, expression cases |
| `express-check.json` | the checker on the IR: typing, totality, ports (declared ⊆ granted, `app` ports), labels, sync classes |
| `express-actions.json` | actions as one transaction: requires, steps, invariants, rollback, outbox keys, ids, number ranges, blobs, fuel |
| `express-log.json` | the determinism contract, the canonical value encoding, the BLAKE3 state root, the transition-log entry |
| `express-sign.json` | #VAPP-315: the content address (BLAKE3 over JCS), asset entries, Ed25519 over the hash bytes, verify refusals, `uses` pinned by hash |
| `express-convert.json` | #VAPP-315: the mechanical format 6 → 7 converter (rules in its `$comment`, coded issues for what has no format 7 form) |

The `express-*.json` cases are replayed by the pure Rust core `eengine-core` (#VAPP-312) and, through it, by FFI and wasm; `src/express.test.ts` keeps them well formed. The web runs App Express through wasm, not a TS twin (#VAPP-317): `@exp/eengine/express` types the `eengine-express-wasm` module (`scripts/build-eengine-express-wasm.sh` → `wasm/`), and `bun run test:wasm` replays every case through it (`src/express-replay.ts`) under the 500 KB gzip budget. `express-sign.json`, `express-convert.json` and `express-package.json` `envelopeCases` are replayed by the SDK (exponential-ui `src/host/envelope.ts`, `convert6to7.ts`; `src/express-package.test.ts`) and its Rust core (eui-core `host::package7`, `host::convert`; `tests/express_envelope.rs`); `scripts/generate-express-315.ts` fills their `expect`s.

## Web capabilities

`@exp/eengine/web` is the browser's host side of capabilities v1 (#VAPP-265): `webCapabilities(platform = browserPlatform(), { onTap })` answers the native providers the Engine's bridge calls, each `{ name, call(tool, args) }` returning an MCP call result that matches `capabilities.json` `nativeOutputSchema`. Every browser API sits behind the `WebPlatform` seam (tests use fakes). A capability the browser lacks is left out.

| capability | tools | browser |
|---|---|---|
| `files` | `open`, `save` | `showOpenFilePicker` / `showSaveFilePicker` when present, else a hidden `<input type=file>` (cancel = its `cancel` event) and an `<a download>` blob URL (`saved: true`) |
| `photos` | `pick`, `list`, `get` | the library is the app's OPFS `photos/` dir: `pick` = the image picker, each picked file copied in as `<lastModified>-<name>` (the id; takenAt = lastModified); `list` newest first, cursor = an offset; no OPFS = an empty library |
| `share` | `send` | `navigator.share` (files only when `canShare({files})`); absent without `navigator.share` |
| `print` | `print` | a hidden iframe on a blob URL, `contentWindow.print()`; always `printed: true` (browsers cannot tell) |
| `notifications` | `post`, `cancel` | `Notification` (asks when `default`, `denied` = `failed: notifications blocked`); `tag` = the id; a tap calls `onTap(tap)` + `window.focus()`; absent without `Notification` |

- **User activation:** pickers, the share sheet and print open only inside a user gesture. App UI must call through the broker within the click's task (no awaited round trip first); without one, the call answers `failed: …`.
- **Scheduled notifications** are page timers: one fires only if the page is still open at `at` (no service worker, nothing survives a reload).
- No permission strings: the browser prompts for notifications itself; the others need none.

Licence: Apache-2.0

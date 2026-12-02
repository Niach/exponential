# eengine-express

App Express engine 1 for the bindings (#VAPP-317). [`eengine-core`](../eengine-core) is the pure interpreter; this crate puts one JSON surface over it. The bindings wrap that surface: [`eengine-ffi`](../eengine-ffi) for Swift and Kotlin (`express*` functions, the `ExpressPorts` callback) and [`eengine-express-wasm`](../eengine-express-wasm) for the web (`@exp/eengine/express`). It is `no_std` + `alloc` like the core.

| call | request | answer |
|---|---|---|
| `load` | envelope, host port kind names | `{ok, kind, id}` or `{refused, detail?}` |
| `parse_ir` | body | `{ok}` or `{refused: "ir", detail}` |
| `check` | `{body, portKinds?, uses?, installed?, grants?}` | `{ok, warnings?, disabled?}`, `{errors}` or `{refused}` |
| `run` | `{package, body, portKinds?, state, invocation}` + the host's `PortHost` | `{outcome: "committed", state, preRoot, postRoot, argsHash, outbox, inputs, blobs, declassify}` or `{outcome: "refused" \| "rolledBack", code, message?, path?, invariant?, field?, prepared?}` |
| `eval` | `{records?, expr, env}` | `{value, type}` or `{error}` |
| `decimal` | a, op, b | `{value}` or `{error}` |
| `cve_hex`, `root`, `empty_root`, `entry_hash` | tagged values, records, entries | hex, `{leaves, root}` |
| `host::view` (#VAPP-324) | a format 7 `app` envelope | `{ok, id, hash, actions, view}` (view = the format 6 screens' package) or `{refused}` |
| `host::state` | `{body, rows}` (stored `app_records` rows) | `{Kind: [records]}` |
| `host::changes` | `{app, body, rows, post}` | `{changes: [{op, kind, id, data?}]}` in stored forms |
| `host::kind_name7`, `host::stored_kind` | kinds | the format 7 name, the stored spelling |

The shapes are the ones `packages/eengine/fixtures/express-*.json` use. Every host replays those cases with the same steps: build the request from the case and compare the answer with `expect`.

| host | replayer | runs in |
|---|---|---|
| Rust | `tests/replay.rs`, `tests/host.rs` (express-host.json) | the PR gate |
| wasm (bun) | `packages/eengine/src/express-replay.ts` via `scripts/express-wasm.test.ts` | `release-suite.yml` `eengine-express-wasm` |
| Kotlin (JVM) | `eengine-ffi/tests/kotlin/ExpressTest.kt` | `release-eengine.yml`, `run-binding-tests.sh kotlin` |
| Swift | `eengine-ffi/tests/swift-express/main.swift` | `release-eengine.yml`, `run-binding-tests.sh swift` |

A request the call cannot read is an `Err` (FFI: `EngineError.Invalid`; wasm: a thrown error). Everything the engine decides comes back as an answer.

Licence: Apache-2.0

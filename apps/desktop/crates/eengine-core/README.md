# eengine-core

App Express engine 1 (#VAPP-312): the pure interpreter every host wraps. It reads a format 7 package, checks it and runs an action as one transaction. The spec is `docs/spec/apps.md` Part I. The cases are `packages/eengine/fixtures/express-*.json`, and `tests/fixtures.rs` replays every one of them.

- **Pure:** `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. There are no floats, no I/O, no clock and no threads. Its only dependencies are `serde_json` (alloc) and `blake3` (no std). `tests/dependency_gate.rs` enforces this, and CI builds the crate for `thumbv7em-none-eabihf`, so it compiles unchanged to wasm, UniFFI and a zkVM guest.
- **Surface:**

  | call | what it does | spec |
  |---|---|---|
  | `envelope::load` | envelope refusals | A3 |
  | `ir::parse_body` | the IR | A4 |
  | `check::check` | types, totality, ports, labels, sync classes and grants | A5, A7, A8 |
  | `run::run` | one action as a transaction | A6 |
  | `root::state_root` | the BLAKE3 state root | A10 |
  | `log::entry_hash` | the log entry hash | A10 |

- **Host duties (the `eengine` crate, #VAPP-313):**
  - load the records into a `State`;
  - answer `read`/`reserve` ops through `PortHost`, then commit or abort the prepared reservations;
  - release the outbox after commit;
  - persist blobs;
  - sign log entries with the device key.
- **Kani:** `cargo kani -p eengine-core` runs the harnesses in `src/proofs.rs` and `src/dec.rs`. They cover no panics and no overflow in Int and Decimal arithmetic and in the canonical value encoding.

Not in engine 1 yet:
- Cross-app `call` through an `app` port answers `crossAppUnavailable`. The host's composed install runs it (#VAPP-313).
- Label flows are warnings only.

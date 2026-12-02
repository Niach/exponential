# `eengine-express-wasm`: App Express's engine for the web

The wasm-bindgen facade over [`eengine-express`](../eengine-express) (#VAPP-317). The web runs format 7 actions, the checker, CEL and the log hashes here. There is no TypeScript twin of format 7 actions. JSON strings go in and out:

```js
import * as wasm from "./eengine_express_wasm.js"
import { expressEngine } from "@exp/eengine/express"
wasm.initSync({ module: wasmBytes })
const engine = expressEngine(wasm)
const outcome = engine.run({ package, body, state, invocation }, (port, op, args) => ({ result: answer }))
```

The host's ports are one synchronous callback, `call(port, op, argsJson)`, which answers `{"result": …}` or `{"error": "…"}` as JSON text. A malformed request throws.

## Build

Run `scripts/build-eengine-express-wasm.sh` from the repo root. It writes `packages/eengine/wasm/` (gitignored, `--target web`) with the `motion-wasm` profile (size over speed). Then `cd packages/eengine && bun run test:wasm` replays every `express-*.json` case and checks that the module stays at or under **500 KB gzipped**. `release-suite.yml` runs both as `eengine-express-wasm`. You need the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` at the `wasm-bindgen` version in `apps/desktop/Cargo.lock`.

Licence: Apache-2.0

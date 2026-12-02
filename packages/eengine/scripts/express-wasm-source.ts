// #VAPP-324: the source hash of the COMMITTED engine wasm (packages/eengine/
// wasm/, built by scripts/build-eengine-express-wasm.sh; the web image has no
// Rust toolchain, so the web lazy-loads the committed build). It covers what
// the build compiles: the three crates' Cargo.toml + src/, the wasm-bindgen
// version Cargo.lock pins and the build script. `src/express-wasm-committed
// .test.ts` fails when it drifts from wasm/SOURCE_HASH: rerun the build.
// Run directly, it prints the hash (the build script writes it).
import { createHash } from "node:crypto"
import { readdirSync, readFileSync, statSync } from "node:fs"
import { join, relative } from "node:path"

const CRATES = [`eengine-core`, `eengine-express`, `eengine-express-wasm`]

function files(dir: string): string[] {
  return readdirSync(dir)
    .flatMap((name) => {
      const path = join(dir, name)
      return statSync(path).isDirectory() ? files(path) : [path]
    })
    .sort()
}

/** The hash over the engine wasm's sources, from the repo root. */
export function expressWasmSourceHash(root: string): string {
  const crates = join(root, `apps/desktop/crates`)
  const inputs = [
    ...CRATES.flatMap((c) => [join(crates, c, `Cargo.toml`), ...files(join(crates, c, `src`))]),
    join(root, `scripts/build-eengine-express-wasm.sh`),
  ]
  const hash = createHash(`sha256`)
  for (const path of inputs) {
    hash.update(`${relative(root, path)}\0`)
    hash.update(readFileSync(path))
    hash.update(`\0`)
  }
  const lock = readFileSync(join(root, `apps/desktop/Cargo.lock`), `utf8`)
  const bindgen = /name = "wasm-bindgen"\nversion = "([^"]+)"/.exec(lock)?.[1] ?? `none`
  hash.update(`wasm-bindgen ${bindgen}`)
  return hash.digest(`hex`)
}

if (import.meta.main) console.log(expressWasmSourceHash(join(import.meta.dir, `../../..`)))

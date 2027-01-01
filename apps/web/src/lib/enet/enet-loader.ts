// EXP-1457: loads exponential-net-wasm on demand. scripts/build-enet-wasm.sh
// emits it into public/enet/ (CI builds it before the image), so it is a
// plain static file the bundler never sees: the import below is resolved by
// the browser at runtime, after sign-in, never part of the initial bundle.

import type { SealedFilesWasm } from "./sealed-files-wasm"
import type { EnetModule, EnetNode } from "./web-install"

const ENET_JS = `/enet/exponential_net_wasm.js`

/** The generated wasm-bindgen module (scripts/build-enet-wasm.sh). */
type WasmBindings = SealedFilesWasm & {
  default: () => Promise<unknown>
  WasmNode: { start: (relayUrl: string, secretKey: Uint8Array) => Promise<EnetNode> }
  generateIdentity: () => Uint8Array
  pushPublicKey: (identity: Uint8Array) => Uint8Array
  identitySign: (identity: Uint8Array, message: Uint8Array) => Uint8Array
}

let loading: Promise<WasmBindings> | undefined

function loadWasm(): Promise<WasmBindings> {
  loading ??= (async () => {
    // Absolute: the dev server rewrites a root-relative dynamic import to
    // `?import` and refuses it for a public/ file (EXP-1459 live check).
    const wasm = (await import(/* @vite-ignore */ new URL(ENET_JS, globalThis.location.origin).href)) as WasmBindings
    await wasm.default()
    return wasm
  })()
  // A failed load (no artifact in a dev checkout, offline) may retry later.
  loading.catch(() => {
    loading = undefined
  })
  return loading
}

export async function loadEnet(): Promise<EnetModule> {
  const wasm = await loadWasm()
  return {
    generateIdentity: wasm.generateIdentity,
    pushPublicKey: wasm.pushPublicKey,
    identitySign: wasm.identitySign,
    startNode: (relayUrl, identity) => wasm.WasmNode.start(relayUrl, identity),
  }
}

/** #EXP-2969: what opens messages with files, and the files. */
export const loadSealedFilesWasm = (): Promise<SealedFilesWasm> => loadWasm()

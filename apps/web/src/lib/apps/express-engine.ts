// #VAPP-324: App Express's engine on the web, loaded on the first press of a
// format 7 action: the committed wasm-bindgen build (packages/eengine/wasm,
// SOURCE_HASH-gated) in its own chunk, never on the main bundle path.
import { expressEngine, type ExpressEngine, type ExpressWasm } from "@exp/eengine/express"

let loading: Promise<ExpressEngine> | undefined

export function loadExpressEngine(): Promise<ExpressEngine> {
  loading ??= (async () => {
    const wasm = (await import(`@exp/eengine/wasm/eengine_express_wasm.js`)) as unknown as ExpressWasm & { default: () => Promise<unknown> }
    await wasm.default()
    return expressEngine(wasm)
  })()
  // A failed load (offline) may retry on the next press.
  loading.catch(() => {
    loading = undefined
  })
  return loading
}

const DEVICE_KEY = `exp.express.device`

/** This browser's device name for a run (`invocation.device`: the `seq` ranges are per device). */
export function webDevice(): string {
  try {
    let id = localStorage.getItem(DEVICE_KEY)
    if (!id) {
      id = `web-${crypto.randomUUID()}`
      localStorage.setItem(DEVICE_KEY, id)
    }
    return id
  } catch {
    return `web`
  }
}

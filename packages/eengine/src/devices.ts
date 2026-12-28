// #AOS-3: a format 7 app's device ports on a host of an exported app, the twin
// of crate eengine-runner's `devices.rs` (fixtures/device-ports.json). A
// declared op runs (installing the app allowed it); the system's own prompts
// may still say no, which fails the call with its reason.

import { hostFunctions } from "./express-host"
import type { ExpressApp } from "./express-run"
import { bridgeCall, nativeCaller, type BlobStore, type NativeCapability } from "./tools"

export class Devices {
  /** The functions the app's screens and actions reach here (`photos_pick`). */
  readonly functions: readonly string[]
  private readonly screens: string[]

  constructor(
    private readonly appId: string,
    app: ExpressApp,
    private readonly blobs: BlobStore,
    private readonly capabilities: readonly NativeCapability[],
  ) {
    const others = hostFunctions(app.body)
    this.functions = hostFunctions(app.body, app.devices).filter((f) => !others.includes(f))
    this.screens = (Array.isArray(app.body.screens) ? app.body.screens : []).flatMap((s: { template?: unknown }) => (typeof s?.template === `string` ? [s.template] : []))
  }

  /** Why a call may not run, or null. */
  refusal(name: string): string | null {
    return this.functions.includes(name) ? null : `${name} was not allowed`
  }

  /** One call: the tool's `structuredContent`, or a throw with its reason. It
   *  reaches the native within microtasks: a picker needs the press's activation. */
  async call(name: string, args: Record<string, unknown>): Promise<unknown> {
    const refused = this.refusal(name)
    if (refused) throw new Error(refused)
    const { result } = await bridgeCall({ tool: name, arguments: args, context: { app: this.appId, screens: this.screens }, blobs: this.blobs, native: nativeCaller(this.capabilities) })
    if (result.isError) throw new Error(result.content[0]?.text ?? `failed`)
    return result.structuredContent ?? null
  }
}

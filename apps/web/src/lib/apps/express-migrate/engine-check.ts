// #VAPP-324: the flag-day migration's engine guard. A clean conversion does
// not prove a working app (the converter child's report on #VAPP-324: Text
// params into Date fields, `sortBy` with a format 6 order, by-id queries…),
// so every converted package goes through App Express's engine before it is
// served: #VAPP-340 first every declared port's kind against the kinds EVERY
// synced format 7 host serves (express-host.json `servedKinds`: `ui` and
// `exponential`; `portUnserved at /ports/<name>/kind`: the action would roll
// back on every host), then the checker over its `engineBody` with the port
// kinds a host passes (the built-ins + `exponential`), then each of its
// `tests` (outcome + rollback code, as eengine-core's packtest compares
// them). Any finding holds the app.
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { HOST_PORT_KINDS, HOST_SERVED_KINDS, hostView } from "@exp/eengine/express-host"
import { expressEngine, type ExpressEngine, type ExpressWasm } from "@exp/eengine/express"
import ports from "@exp/eengine/fixtures/ports.json" with { type: "json" }
import checkFixture from "@exp/eengine/fixtures/express-check.json" with { type: "json" }

const ROOT = join(dirname(fileURLToPath(import.meta.url)), `..`, `..`, `..`, `..`, `..`, `..`)
let engine: Promise<ExpressEngine> | null = null

/** The committed wasm build (packages/eengine/wasm), loaded once. */
export function serverEngine(): Promise<ExpressEngine> {
  engine ??= (async () => {
    const dir = join(ROOT, `packages/eengine/wasm`)
    const glue = (await import(join(dir, `eengine_express_wasm.js`))) as ExpressWasm & { initSync: (o: { module: Uint8Array }) => void }
    glue.initSync({ module: readFileSync(join(dir, `eengine_express_wasm_bg.wasm`)) })
    return expressEngine(glue)
  })()
  return engine
}

type Json = Record<string, unknown>
const isObject = (v: unknown): v is Json => !!v && typeof v === `object` && !Array.isArray(v)

type PortDef = { kind: string; ops: ({ name: string; verb?: string; label?: string } & Json)[]; types?: Json; scope?: Json }

/** A registered port (ports.json `builtins`) in the shape the core's checker
 *  reads (`kind_json`: ops keyed by name, `scope` as declared). */
function kindJson(def: PortDef): Json {
  const ops = Object.fromEntries(def.ops.map(({ name, verb: _verb, label: _label, ...op }) => [name, op]))
  return { ops, ...(def.types ? { types: def.types } : {}), scope: def.scope ?? {} }
}

/** The port kinds a format 7 web host offers (ports.json `profiles.web`),
 *  plus the engine 1 built-ins (express-check.json `portKinds`) and (#VAPP-340)
 *  the `exponential` kind every synced host passes (`HOST_PORT_KINDS`). */
export const WEB_PORT_KINDS: Json = {
  ...Object.fromEntries(Object.entries(checkFixture.portKinds as Json).filter(([, k]) => isObject(k) && k.builtin === true)),
  ...Object.fromEntries(
    (ports as unknown as { builtins: PortDef[] }).builtins.filter((k) => (ports.profiles.web as string[]).includes(k.kind)).map((k) => [k.kind, kindJson(k)])
  ),
  ...HOST_PORT_KINDS,
}

/** #VAPP-340: the declared ports whose kind no synced format 7 host serves
 *  (`portUnserved at /ports/<name>/kind`, name order). */
export function unservedPorts(body: Json): string[] {
  const declared = isObject(body.ports) ? body.ports : {}
  return Object.keys(declared)
    .sort()
    .filter((name) => {
      const p = declared[name]
      return !(isObject(p) && typeof p.kind === `string` && HOST_SERVED_KINDS.includes(p.kind))
    })
    .map((name) => `portUnserved at /ports/${name}/kind`)
}

/** What keeps a converted envelope from running: checker findings
 *  (`code at path`) and failing tests (`test "name": why`). Empty = it runs. */
export async function engineFindings(envelope: Json): Promise<string[]> {
  const view = hostView(envelope)
  if (!(`ok` in view)) return [`view: ${view.refused}`]
  const e = await serverEngine()
  const body = view.engineBody
  const unserved = unservedPorts(body)
  if (unserved.length > 0) return unserved
  const verdict = e.check({ body, portKinds: WEB_PORT_KINDS })
  if (`errors` in verdict) return verdict.errors.map((d) => `${d.code} at ${d.path}`)
  if (`refused` in verdict) return verdict.refused.map((d) => `${d.code} at ${d.path}`)
  const out: string[] = []
  const tests = Array.isArray(body.tests) ? (body.tests as Json[]) : []
  for (const t of tests) {
    const name = typeof t.name === `string` ? t.name : `?`
    const given = isObject(t.given) ? t.given : {}
    const run = isObject(t.run) ? t.run : {}
    const expect = isObject(t.expect) ? t.expect : {}
    const inputs = [...(Array.isArray(given.inputs) ? given.inputs : []), ...(Array.isArray(run.inputs) ? run.inputs : [])] as Json[]
    let next = 0
    let mismatch: string | null = null
    try {
      const outcome = e.run(
        {
          package: `${String(envelope.id)}@${String(envelope.hash ?? ``)}`,
          body,
          portKinds: WEB_PORT_KINDS,
          state: isObject(given.state) ? given.state : {},
          invocation: {
            action: String(run.action ?? ``),
            args: isObject(run.args) ? run.args : {},
            origin: (run.origin as never) ?? `gesture`,
            now: typeof run.now === `string` ? run.now : `1970-01-01T00:00:00.000Z`,
            rand: typeof run.rand === `string` ? run.rand : `0`.repeat(64),
            device: typeof run.device === `string` ? run.device : `test`,
          },
        },
        (port, op) => {
          const i = inputs[next++]
          if (!i || i.port !== port || i.op !== op) {
            mismatch ??= `no recorded input for ${port}.${op}`
            return { error: `no recorded input` }
          }
          return i.error !== undefined ? { error: String(i.error) } : { result: i.result ?? null }
        }
      )
      if (mismatch) {
        out.push(`test "${name}": ${mismatch}`)
        continue
      }
      const want = typeof expect.outcome === `string` ? expect.outcome : `committed`
      if (outcome.outcome !== want) out.push(`test "${name}": ${outcome.outcome}${`code` in outcome ? ` (${outcome.code}${outcome.path ? ` at ${outcome.path}` : ``})` : ``}, expected ${want}`)
      else if (`code` in outcome && typeof expect.code === `string` && outcome.code !== expect.code) out.push(`test "${name}": code ${outcome.code}, expected ${expect.code}`)
    } catch (err) {
      out.push(`test "${name}": ${err instanceof Error ? err.message : String(err)}`)
    }
  }
  return out
}

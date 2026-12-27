// #VAPP-324: the flag-day migration's engine guard. A clean conversion does
// not prove a working app (the converter child's report on #VAPP-324: Text
// params into Date fields, `sortBy` with a format 6 order, by-id queries…),
// so every converted package goes through App Express's engine before it is
// served: #VAPP-340 first every declared port's kind against the kinds EVERY
// synced format 7 host serves (express-host.json `servedKinds`: `ui` and
// `exponential`; `portUnserved at /ports/<name>/kind`: the action would roll
// back on every host), then the checker over its `engineBody` with the port
// kinds a host passes (the built-ins + `exponential`), then each of its
// `tests` (outcome, rollback code and, #VAPP-360, the committed records, as
// eengine-core's packtest compares them). Any finding holds the app.
import { existsSync, readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { HOST_PORT_KINDS, HOST_SERVED_KINDS, hostView, screenCalls } from "@exp/eengine/express-host"
import { expressEngine, type ExpressEngine, type ExpressWasm } from "@exp/eengine/express"
import { sealedWrites } from "@exp/domain-contract/app-actions"
import ports from "@exp/eengine/fixtures/ports.json" with { type: "json" }
import checkFixture from "@exp/eengine/fixtures/express-check.json" with { type: "json" }

const ROOT = join(dirname(fileURLToPath(import.meta.url)), `..`, `..`, `..`, `..`, `..`, `..`)
let engine: Promise<ExpressEngine> | null = null

/** Where the committed wasm lives: beside the sources (a checkout, the
 *  scripts), else under the working directory (#VAPP-327: the production
 *  image runs the bundled server from /app, beside its `packages`). */
function wasmDir(): string {
  const candidates = [join(ROOT, `packages/eengine/wasm`), join(process.cwd(), `packages/eengine/wasm`), join(process.cwd(), `../../packages/eengine/wasm`)]
  return candidates.find((dir) => existsSync(join(dir, `eengine_express_wasm_bg.wasm`))) ?? candidates[0]!
}

/** The committed wasm build (packages/eengine/wasm), loaded once. */
export function serverEngine(): Promise<ExpressEngine> {
  engine ??= (async () => {
    const dir = wasmDir()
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

/** #VAPP-327: every port kind a host registers (ports.json `builtins`, all
 *  profiles: the server's `webhook` and `vault` too), the engine 1
 *  built-ins and `exponential`: what a WRITE is checked against (a write is
 *  refused only for what no host could load; which host serves a port is
 *  the flag-day guard's question, `engineFindings`). */
export const WRITE_PORT_KINDS: Json = {
  ...Object.fromEntries(Object.entries(checkFixture.portKinds as Json).filter(([, k]) => isObject(k) && k.builtin === true)),
  ...Object.fromEntries((ports as unknown as { builtins: PortDef[] }).builtins.map((k) => [k.kind, kindJson(k)])),
  ...HOST_PORT_KINDS,
}

/** #VAPP-327: the checker's findings on a format 7 envelope a person or an
 *  agent WRITES (`apps upsert`, create, import): `code at path`, empty =
 *  it checks. An `mcp` port (a team MCP server or a format 6 tool server)
 *  is the host's, never the engine's (no `mcp` kind is registered): it is
 *  checked without it and without the actions that use it. */
export async function writeCheckFindings(envelope: Json): Promise<string[]> {
  const view = hostView(envelope)
  if (!(`ok` in view)) return [`view: ${view.refused}`]
  const ports = isObject(view.engineBody.ports) ? view.engineBody.ports : {}
  const hostOnly = new Set(Object.entries(ports).filter(([, p]) => isObject(p) && p.kind === `mcp`).map(([n]) => n))
  const actions = isObject(view.engineBody.actions) ? view.engineBody.actions : {}
  const brokered = new Set(Object.entries(actions).filter(([, a]) => isObject(a) && Array.isArray(a.uses) && a.uses.some((u) => hostOnly.has(u as string))).map(([name]) => name))
  const body = hostOnly.size
    ? {
        ...view.engineBody,
        ports: Object.fromEntries(Object.entries(ports).filter(([n]) => !hostOnly.has(n))),
        actions: Object.fromEntries(Object.entries(actions).filter(([name]) => !brokered.has(name))),
        ...(Array.isArray(view.engineBody.tests) ? { tests: (view.engineBody.tests as unknown[]).filter((t) => !(isObject(t) && isObject(t.run) && brokered.has(String(t.run.action)))) } : {}),
      }
    : view.engineBody
  const verdict = (await serverEngine()).check({ body, portKinds: WRITE_PORT_KINDS })
  if (`errors` in verdict) return verdict.errors.map((d) => `${d.code} at ${d.path}`)
  if (`refused` in verdict) return verdict.refused.map((d) => `${d.code} at ${d.path}`)
  return []
}

/** #VAPP-340: how a synced format 7 host serves a declared port.
 *  - `served`: its kind is one every host serves (express-host.json
 *    `servedKinds`: `ui`, `exponential`);
 *  - `screenUpstream`: an `mcp` port scoped to a team MCP server
 *    (`{server}`: the converter's form of a format 6 `upstreams` entry) that
 *    no action uses: only the screens read it, through their `upstream:`
 *    bindings, which the host serves outside the engine;
 *  - `exposeUpstream`: such an `mcp` port that only converted `exposes`
 *    (actions carrying `expose`: agent tools) use: until the cutover the
 *    format 6 broker serves exposes from `apps.package`
 *    (docs/spec/apps-flag-day.md §1), never a format 7 host's engine;
 *  - `unserved`: anything else: an action using it rolls back
 *    (`portKindUnknown`) on every host, so the app is held. */
export type PortClass = `served` | `screenUpstream` | `exposeUpstream` | `unserved`

export interface PortLine {
  name: string
  kind: string
  class: PortClass
}

/** Every declared port of `body` (name order) with its class. */
export function portLines(body: Json): PortLine[] {
  const declared = isObject(body.ports) ? body.ports : {}
  const actions = isObject(body.actions) ? Object.values(body.actions) : []
  const users = (name: string) => actions.filter((a): a is Json => isObject(a) && Array.isArray(a.uses) && a.uses.includes(name))
  return Object.keys(declared)
    .sort()
    .map((name) => {
      const p = declared[name]
      const kind = isObject(p) && typeof p.kind === `string` ? p.kind : `?`
      const scope = isObject(p) && isObject(p.scope) ? p.scope : {}
      const upstream = kind === `mcp` && typeof scope.server === `string`
      const by = users(name)
      const cls: PortClass = HOST_SERVED_KINDS.includes(kind)
        ? `served`
        : upstream && by.length === 0
          ? `screenUpstream`
          : upstream && by.every((a) => isObject(a.expose))
            ? `exposeUpstream`
            : `unserved`
      return { name, kind, class: cls }
    })
}

/** The report's status line of the ports (`name: kind served`, …,
 *  `UNSERVED` in capitals), null when none is declared. */
export function portsLine(lines: readonly PortLine[]): string | null {
  if (lines.length === 0) return null
  return lines.map((l) => `${l.name}: ${l.kind} ${l.class === `served` ? `served` : l.class === `screenUpstream` ? `screen upstream` : l.class === `exposeUpstream` ? `expose upstream (broker)` : `UNSERVED`}`).join(`, `)
}

/** #VAPP-340: the declared ports no synced format 7 host serves
 *  (`portUnserved at /ports/<name>/kind (<kind>)`, name order). */
export function unservedPorts(body: Json): string[] {
  return portLines(body)
    .filter((l) => l.class === `unserved`)
    .map((l) => `portUnserved at /ports/${l.name}/kind (${l.kind})`)
}

/** #VAPP-340: the screens' direct host calls as a status line
 *  (`name served`, …, `name UNSERVED`), null when there is none. */
export function screenCallsLine(body: Json): string | null {
  const calls = screenCalls(body)
  return calls.length ? calls.map((c) => `${c.name} ${c.served ? `served` : `UNSERVED`}`).join(`, `) : null
}

/** #VAPP-342 (app-actions.json `sealedWrites`): the writes into a session
 *  an app makes (its screens' calls and its `exponential` ports' ops) as a
 *  status line (`name sealed`: every host seals it like the composer's send;
 *  `name UNSEALED`: refused in an end-to-end encrypted chat), null when none. */
export function sealedWritesLine(body: Json): string | null {
  const writes = bodySealedWrites(body)
  return writes.length ? writes.map((w) => `${w.name} ${w.sealed ? `sealed` : `UNSEALED`}`).join(`, `) : null
}

/** #VAPP-342: the writes into a session no host seals: the gate holds the
 *  app (`sealedWriteUnsealed <name>`), sorted. */
export function unsealedWrites(body: Json): string[] {
  return bodySealedWrites(body)
    .filter((w) => !w.sealed)
    .map((w) => `sealedWriteUnsealed ${w.name}`)
}

function bodySealedWrites(body: Json) {
  const ports = isObject(body.ports) ? Object.values(body.ports) : []
  const ops = ports.flatMap((p) => (isObject(p) && p.kind === `exponential` && Array.isArray(p.ops) ? p.ops.filter((o): o is string => typeof o === `string`) : []))
  return sealedWrites(screenCalls(body).map((c) => c.name), ops)
}

/** #VAPP-340: the screens' host calls no format 7 view runs (a press would
 *  do nothing): `screenCallUnserved <name>`, sorted. */
export function unservedScreenCalls(body: Json): string[] {
  return screenCalls(body)
    .filter((c) => !c.served)
    .map((c) => `screenCallUnserved ${c.name}`)
}

/** #VAPP-360: the fields an action writes from a bare optional param (one
 *  entry per write), so a call that leaves it out writes null over the
 *  stored value (what the converter wrote before it kept them; in a
 *  hand-written app it may be meant). */
export function leftOutFields(body: Json): string[] {
  const fields = (steps: unknown, optional: ReadonlySet<string>): string[] =>
    (Array.isArray(steps) ? steps : []).filter(isObject).flatMap((s) => {
      const writes = s.op === `update` && isObject(s.fields) ? Object.entries(s.fields) : s.op === `set` && typeof s.field === `string` ? [[s.field, s.expr] as const] : []
      const own = writes.filter(([, e]) => typeof e === `string` && optional.has(e.trim())).map(([f]) => f)
      return [...own, ...fields(s.steps, optional), ...fields(s.then, optional), ...fields(s.else, optional)]
    })
  return Object.values(isObject(body.actions) ? body.actions : {})
    .filter(isObject)
    .flatMap((a) => {
      const params = (Array.isArray(a.params) ? a.params : []).filter(isObject)
      return fields(a.steps, new Set(params.filter((p) => String(p.type).endsWith(`?`)).map((p) => String(p.name))))
    })
}

/** packtest's `partial_eq`: the wanted fields only, an absent one = null. */
function partialEqual(want: unknown, got: unknown): boolean {
  if (isObject(want) && isObject(got)) return Object.entries(want).every(([k, v]) => (Object.prototype.hasOwnProperty.call(got, k) ? partialEqual(v, got[k]) : v === null))
  if (Array.isArray(want) && Array.isArray(got)) return want.length === got.length && want.every((v, i) => partialEqual(v, got[i]))
  return want === got
}

/** packtest's `records` rule: as many rows as wanted, each wanted one a distinct row. */
function sameRows(want: readonly unknown[], rows: readonly unknown[]): boolean {
  const left = [...rows]
  return (
    want.length === rows.length &&
    want.every((w) => {
      const i = left.findIndex((r) => partialEqual(w, r))
      if (i >= 0) left.splice(i, 1)
      return i >= 0
    })
  )
}

/** What keeps a converted envelope from running: checker findings
 *  (`code at path`) and failing tests (`test "name": why`). Empty = it runs. */
export async function engineFindings(envelope: Json): Promise<string[]> {
  const view = hostView(envelope)
  if (!(`ok` in view)) return [`view: ${view.refused}`]
  const e = await serverEngine()
  const unserved = [...unservedPorts(view.engineBody), ...unservedScreenCalls(envelope.body as Json), ...unsealedWrites(envelope.body as Json)]
  if (unserved.length > 0) return unserved
  // An upstream the screens or the broker serve is the host's, not the
  // engine's: checked without it and without the exposes that use it.
  const hostOnly = new Set(portLines(view.engineBody).filter((l) => l.class === `screenUpstream` || l.class === `exposeUpstream`).map((l) => l.name))
  const ports = isObject(view.engineBody.ports) ? view.engineBody.ports : {}
  const actions = isObject(view.engineBody.actions) ? view.engineBody.actions : {}
  const brokered = new Set(Object.entries(actions).filter(([, a]) => isObject(a) && Array.isArray(a.uses) && a.uses.some((u) => hostOnly.has(u as string))).map(([name]) => name))
  const body = hostOnly.size
    ? {
        ...view.engineBody,
        ports: Object.fromEntries(Object.entries(ports).filter(([n]) => !hostOnly.has(n))),
        actions: Object.fromEntries(Object.entries(actions).filter(([name]) => !brokered.has(name))),
        ...(Array.isArray(view.engineBody.tests) ? { tests: (view.engineBody.tests as unknown[]).filter((t) => !(isObject(t) && isObject(t.run) && brokered.has(String(t.run.action)))) } : {}),
      }
    : view.engineBody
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
      else if (outcome.outcome === `committed` && isObject(expect.records))
        for (const [kind, rows] of Object.entries(expect.records)) if (!sameRows(Array.isArray(rows) ? rows : [], outcome.state[kind] ?? [])) out.push(`test "${name}": records.${kind} differ`)
    } catch (err) {
      out.push(`test "${name}": ${err instanceof Error ? err.message : String(err)}`)
    }
  }
  return out
}

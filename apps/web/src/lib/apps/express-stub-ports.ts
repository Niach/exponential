// #VAPP-337: the submit check's STUB PORTS (docs/spec/apps-flag-day.md §3a,
// `--submit`). The check presses an app's port action as a member who
// holds no real grant, and must never reach mail, a device or the network:
// every declared port whose kind is REGISTERED (express-check.json's engine
// built-ins, ports.json `builtins` and its capability snapshot) gets its real
// kind (so the engine type-checks the steps as on a host that has it), and
// each read or reserve call gets a placeholder answer of the op's declared
// result type (`stubAnswer`). Effects are recorded by the runner, never sent.
// A port of an unregistered kind = the phase is a note (`missing`).
import ports from "@exp/eengine/fixtures/ports.json" with { type: "json" }
import checkFixture from "@exp/eengine/fixtures/express-check.json" with { type: "json" }
import type { PortAnswer } from "@exp/eengine/express"
import { HOST_PORT_KINDS } from "@exp/eengine/express-host"

type Json = Record<string, unknown>
const isObject = (v: unknown): v is Json => !!v && typeof v === `object` && !Array.isArray(v)

type PortDef = { kind: string; ops: ({ name: string; verb?: string; label?: string } & Json)[]; types?: Json; scope?: Json }

/** A registered port (ports.json `builtins`) in the core checker's shape. */
function kindJson(def: PortDef): Json {
  const ops = Object.fromEntries(def.ops.map(({ name, verb: _verb, label: _label, ...op }) => [name, op]))
  return { ops, ...(def.types ? { types: def.types } : {}), scope: def.scope ?? {} }
}

/** Every port kind the stub can stand in for, by kind. */
export const REGISTERED_PORT_KINDS: Json = {
  ...Object.fromEntries(Object.entries(checkFixture.portKinds as Json).filter(([, k]) => isObject(k) && k.builtin === true)),
  ...Object.fromEntries((ports as unknown as { builtins: PortDef[] }).builtins.map((k) => [k.kind, kindJson(k)])),
  ...(() => {
    const snap = (ports as unknown as { capabilityPorts: { kinds: Record<string, string>; snapshot: { capability: string; portKind: Json } } }).capabilityPorts
    return { [snap.kinds[snap.snapshot.capability]!]: snap.snapshot.portKind }
  })(),
  // #VAPP-340: the `exponential` kind every synced host serves.
  ...HOST_PORT_KINDS,
}

/** The stub's kinds for `body`'s ports (`portKinds` of the run) and the
 *  declared kinds it cannot stand in for. */
export function stubPortKinds(body: unknown): { portKinds: Json; missing: string[] } {
  const declared = isObject(body) && isObject(body.ports) ? body.ports : {}
  const portKinds: Json = {}
  const missing: string[] = []
  for (const p of Object.values(declared)) {
    const kind = isObject(p) && typeof p.kind === `string` ? p.kind : null
    if (!kind) continue
    if (REGISTERED_PORT_KINDS[kind] !== undefined) portKinds[kind] = REGISTERED_PORT_KINDS[kind]
    else if (!missing.includes(kind)) missing.push(kind)
  }
  return { portKinds, missing: missing.sort() }
}

/** A placeholder value of `type` (a kind's `types` for named shapes): the
 *  empty or first value of each form, null where optional. */
export function placeholder(type: string, types: Json = {}, depth = 0): unknown {
  const t = type.trim()
  if (t.endsWith(`?`) || depth > 8) return null
  if (t === `Int`) return 0
  if (t === `Dec` || t === `Money`) return `0`
  if (t === `Text`) return ``
  if (t === `Bool`) return false
  if (t === `Date`) return `2026-12-01`
  if (t === `DateTime`) return `2026-12-01T09:00:00.000Z`
  if (t === `File`) return { hash: `blake3:${`0`.repeat(64)}`, name: `stub`, mime: `application/octet-stream`, size: 0 }
  if (t.startsWith(`List<`)) return []
  const en = /^enum\((.*)\)$/.exec(t)
  if (en) return en[1]!.split(`,`)[0]!.trim()
  const shape = types[t]
  if (isObject(shape) && isObject(shape.fields))
    return Object.fromEntries(Object.entries(shape.fields).map(([name, f]) => [name, isObject(f) && typeof f.type === `string` ? placeholder(f.type, types, depth + 1) : null]))
  return null
}

/** The stub's answer to a read or reserve call of `port`'s `op` (the port
 *  as `body` declares it): a placeholder of the op's result type. */
export function stubAnswer(body: unknown, port: string, op: string): PortAnswer {
  const declared = isObject(body) && isObject(body.ports) ? body.ports[port] : undefined
  const kind = isObject(declared) && typeof declared.kind === `string` ? REGISTERED_PORT_KINDS[declared.kind] : undefined
  const sig = isObject(kind) && isObject(kind.ops) ? kind.ops[op] : undefined
  if (!isObject(sig)) return { error: `portUnavailable` }
  const types = isObject(kind) && isObject(kind.types) ? kind.types : {}
  return { result: typeof sig.result === `string` ? placeholder(sig.result, types) : null }
}

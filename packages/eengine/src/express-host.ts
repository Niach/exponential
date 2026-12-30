// #VAPP-324: the format 7 flag day's HOST BOUNDARY (fixtures/express-host.json).
// A synced app's records live in `app_records` in their format 6 JSON forms
// (lowercase `kind`, uuid ids, Dec as JSON numbers) until the cutover
// (docs/spec/apps-flag-day.md); a host that reads format 7 maps them here:
//
// - `hostView(envelope)`: the screens' package (the format 6 shape every
//   renderer already paints: templates, sources, queries, catalogId, theme,
//   share, record schemas) projected from a format 7 `app` body. It carries
//   no actions: an `Event("name")` runs the body's action `name` through the
//   engine (`@exp/eengine/express`, eengine-ffi, `eengine::express`).
// - `hostState({body, rows})`: stored rows → the engine's state.
// - `hostChanges({app, body, rows, post})`: a committed run's state → the
//   record writes (`apps.records.commit`, stored forms).
//
// Pure and deterministic; the Rust twin in crate eengine-express replays the
// same fixture for desktop, iOS and Android.

import { blake3, kindName7, resolveCatalogUses, toHex } from "@exponential_app/eui/host/package7"
import exponentialPort from "../fixtures/exponential-port.json" with { type: "json" }
import type { ExpressPorts, PortAnswer } from "./express"

export { kindName7 }

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)
const own = (o: Record<string, unknown>, k: string) => Object.prototype.hasOwnProperty.call(o, k)

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const HEX32 = /^[0-9a-f]{32}$/

/** A stored id (uuid) → an engine `Ref` (32 lowercase hex); anything else unchanged. */
export const refOf = (id: string): string => (UUID.test(id) ? id.replace(/-/g, ``).toLowerCase() : id)
/** An engine `Ref` → the stored id (uuid); anything else unchanged. */
export const uuidOf = (ref: string): string =>
  HEX32.test(ref) ? `${ref.slice(0, 8)}-${ref.slice(8, 12)}-${ref.slice(12, 16)}-${ref.slice(16, 20)}-${ref.slice(20)}` : ref

/** The stored id of a `singleton` kind's record created by a run: stable per app and kind. */
export const singletonId = (app: string, kind: string): string =>
  uuidOf(toHex(blake3(new TextEncoder().encode(`exp.singleton.v1\u0000${app}\u0000${kind}`))).slice(0, 32))

/** A JSON number as Dec text: plain digits, no exponent (`1e-7` → `0.0000001`). */
export function decText(n: number): string {
  if (!Number.isFinite(n)) throw new Error(`not a finite number: ${n}`)
  const s = String(n)
  if (!/e/i.test(s)) return s
  const [mant, expPart] = s.toLowerCase().split(`e`) as [string, string]
  const neg = mant.startsWith(`-`)
  const [int, frac = ``] = (neg ? mant.slice(1) : mant).split(`.`) as [string, string?]
  const digits = int + frac
  const point = int.length + Number(expPart)
  let out: string
  if (point <= 0) out = `0.${`0`.repeat(-point)}${digits}`
  else if (point >= digits.length) out = digits + `0`.repeat(point - digits.length)
  else out = `${digits.slice(0, point)}.${digits.slice(point)}`
  out = out.replace(/^0+(?=\d)/, ``)
  if (out.includes(`.`)) out = out.replace(/0+$/, ``).replace(/\.$/, ``)
  return neg && out !== `0` ? `-${out}` : out
}

/** A field type without its `?`. */
const bare = (type: string) => type.replace(/\?$/, ``)

/** Stored JSON → the engine's JSON form of `type` (express-values.json `jsonForms`). */
function toEngine(type: string, v: unknown): unknown {
  if (v === null || v === undefined) return null
  const t = bare(type)
  if (t === `Dec` || t === `Money`) return typeof v === `number` ? decText(v) : v
  if (t === `DateTime` && typeof v === `string`) {
    const ms = Date.parse(v)
    return Number.isNaN(ms) ? v : new Date(ms).toISOString()
  }
  if (t.startsWith(`Ref<`) && typeof v === `string`) return refOf(v)
  if (t.startsWith(`List<`) && Array.isArray(v)) {
    const item = t.slice(5, -1)
    return v.map((x) => toEngine(item, x))
  }
  return v
}

/** The engine's JSON form → the stored format 6 JSON (Dec as a number, Ref as a uuid). */
function toStored(type: string, v: unknown): unknown {
  if (v === null || v === undefined) return null
  const t = bare(type)
  if ((t === `Dec` || t === `Money`) && typeof v === `string`) return Number(v)
  if (t.startsWith(`Ref<`) && typeof v === `string`) return uuidOf(v)
  if (t.startsWith(`List<`) && Array.isArray(v)) {
    const item = t.slice(5, -1)
    return v.map((x) => toStored(item, x))
  }
  return v
}

/** #VAPP-331: the catalog of a view whose body names none (a compiled `.express` body). */
export const DEFAULT_CATALOG_ID = `https://ui.exponential.at/catalogs/core/v1`

/** A format 7 field type → its format 6 record schema field. #VAPP-331: a
 *  File or a kind the body declares (an embedded record) is an `object`,
 *  which a marked view's renderers accept. */
function schemaField(type: string, kinds: ReadonlySet<string> = new Set()): Record<string, unknown> {
  const t = bare(type)
  if (kinds.has(t)) return { type: `object` }
  if (t === `Int`) return { type: `integer` }
  if (t === `Dec` || t === `Money`) return { type: `number` }
  if (t === `Bool`) return { type: `boolean` }
  if (t === `Date`) return { type: `string`, format: `date` }
  if (t === `DateTime`) return { type: `string`, format: `date-time` }
  const en = /^enum\((.*)\)$/.exec(t)
  if (en) return { type: `string`, enum: en[1]!.split(`,`).map((s) => s.trim()) }
  if (t.startsWith(`List<`)) return { type: `array`, items: schemaField(t.slice(5, -1), kinds) }
  if (t === `File`) return { type: `object` }
  return { type: `string` }
}

type Fields = Record<string, { type: string; computed?: string; max?: number; default?: unknown }>
type Kinds = Record<string, { fields?: Fields; singleton?: boolean; title?: string; description?: string; policy?: unknown }>

const kindsOf = (body: unknown): Kinds => (isObject(body) && isObject(body.records) ? (body.records as Kinds) : {})
const storedFields = (k: Kinds[string]): [string, { type: string }][] =>
  Object.entries(k.fields ?? {}).filter(([, f]) => isObject(f) && typeof f.type === `string` && f.computed === undefined)
/** #VAPP-328: the HOST-FILLED field: a kind's `authorId: Text?` is the row's
 *  author (`authorId`, else `createdBy`; a format 6 row key the converter
 *  declares where an action reads it). Never written back, never in the view's schema. */
export const AUTHOR_FIELD = `authorId`
const isAuthorField = (name: string, f: { type: string }) => name === AUTHOR_FIELD && f.type === `Text?`
const writtenFields = (k: Kinds[string]) => storedFields(k).filter(([name, f]) => !isAuthorField(name, f))

/** A format 7 kind → its format 6 record kind (schema, computed, title, description, policy). */
function recordKind6(k: Kinds[string], kinds: ReadonlySet<string>): Record<string, unknown> {
  const properties: Record<string, unknown> = {}
  const required: string[] = []
  const computed: Record<string, string> = {}
  for (const [name, f] of Object.entries(k.fields ?? {})) {
    if (!isObject(f) || typeof f.type !== `string`) continue
    if (typeof f.computed === `string`) {
      computed[name] = f.computed
      continue
    }
    if (isAuthorField(name, f)) continue
    const field = schemaField(f.type, kinds)
    if (f.max !== undefined && field.type === `array`) field.maxLength = f.max
    if (f.default !== undefined) field.default = toStored(f.type, f.default)
    properties[name] = field
    if (!f.type.endsWith(`?`) && f.default === undefined) required.push(name)
  }
  const out: Record<string, unknown> = { schema: { type: `object`, properties, ...(required.length ? { required } : {}) } }
  if (Object.keys(computed).length) out.computed = computed
  for (const key of [`title`, `description`, `policy`] as const) if (k[key] !== undefined) out[key] = k[key]
  return out
}

/** The body keys the screens read, copied unchanged into the view. */
export const VIEW_KEYS = [`catalogId`, `templates`, `screens`, `sources`, `queries`, `theme`, `share`, `exposes`, `upstreams`, `extensions`] as const

/** The body keys engine 1 parses (eengine-core `ir::parse_body`); a format 6
 *  key the converter keeps for the hosts (`exposes`, `upstreams`,
 *  `extensions`) is refused there, so a host hands the engine `engineBody`. */
export const ENGINE_BODY_KEYS = [`records`, `fns`, `invariants`, `ports`, `actions`, `screens`, `templates`, `tests`, `queryTests`, `catalogId`, `theme`, `sources`, `queries`, `share`] as const

export type HostView = { ok: true; id: string; hash: string | null; actions: string[]; view: Record<string, unknown>; engineBody: Record<string, unknown> } | { refused: string }

/** The screens' package of a format 7 `app` envelope (refused: anything but `{format: "exponential-app", version: 7, kind: "app"}` with a body). */
export function hostView(envelope: unknown): HostView {
  if (!isObject(envelope) || envelope.format !== `exponential-app`) return { refused: `format` }
  if (envelope.version !== 7) return { refused: `version` }
  if (envelope.kind !== `app`) return { refused: `kind` }
  if (!isObject(envelope.body) || typeof envelope.id !== `string`) return { refused: `body` }
  const body = envelope.body
  // #VAPP-316: the catalogs the app pins in `uses`, delivered in
  // `body.catalogs` (catalog envelopes): checked by hash and major, then
  // carried as the view's `catalogs` with their `extensions` pins (the
  // renderers register them and expand their macros into core components).
  const resolved = resolveCatalogUses(envelope, Array.isArray(body.catalogs) ? body.catalogs : [])
  if (`refused` in resolved) return { refused: resolved.refused }
  const view: Record<string, unknown> = {
    formatVersion: 6,
    id: envelope.id,
    name: typeof envelope.name === `string` ? envelope.name : envelope.id,
    version: typeof envelope.packageVersion === `string` ? envelope.packageVersion : `0.0.0`,
  }
  for (const key of [`description`, `icon`] as const) if (envelope[key] !== undefined) view[key] = envelope[key]
  for (const key of VIEW_KEYS) if (body[key] !== undefined) view[key] = body[key]
  if (typeof view.catalogId !== `string` || !view.catalogId) view.catalogId = DEFAULT_CATALOG_ID
  if (resolved.catalogs.length > 0) {
    view.catalogs = resolved.catalogs
    view.extensions = [...(Array.isArray(view.extensions) ? view.extensions : []), ...resolved.extensions]
    if (view.theme === undefined && resolved.theme !== undefined) view.theme = resolved.theme
  }
  if (view.templates === undefined) view.templates = {}
  if (view.sources === undefined) view.sources = []
  // A screen's own record writes (format 6 `records_upsert` / `records_delete`
  // / `records_batch` presses the converter leaves in templates) keep running
  // through the host's records functions, i.e. the server's records service
  // (schema, policy, quota); every other press is an engine action.
  view.functions = [`records_*`]
  const kinds = new Set(Object.keys(kindsOf(body)))
  view.records = Object.fromEntries(Object.entries(kindsOf(body)).map(([kind, k]) => [kind, recordKind6(k, kinds)]))
  const actions = isObject(body.actions) ? Object.keys(body.actions).sort() : []
  // The marker the renderers' package check reads: PascalCase kinds are
  // fine, and a press names one of these engine actions (no format 6 args).
  view.express = { actions }
  const engineBody = Object.fromEntries(ENGINE_BODY_KEYS.filter((k) => body[k] !== undefined).map((k) => [k, body[k]]))
  return { ok: true, id: envelope.id, hash: typeof envelope.hash === `string` ? envelope.hash : null, actions, view, engineBody }
}

/** An action's args from a screen (format 6 JSON: a NumberField's Dec is a
 *  JSON number) → the engine's JSON forms: each declared param by its type,
 *  with the same rules as `hostState` (a Ref uuid → its 32 hex, always);
 *  #VAPP-337: a Text param (or a List<Text> item) holding a uuid becomes its
 *  32 hex ONLY when it names a stored row of `rows` (a converted
 *  `id == (param)` query compares engine ids), never otherwise (a member id
 *  that is a uuid stays as it is); an optional param holding "" → null
 *  (format 6's VAPP-206 rule); undeclared args and an unknown action pass
 *  unchanged (the engine refuses them). */
export function hostArgs(request: { body: unknown; action: string; args: Record<string, unknown>; inputs?: HostInputs; rows?: readonly StoredRow[] }): Record<string, unknown> {
  const body = isObject(request.body) ? request.body : {}
  const action = isObject(body.actions) && isObject(body.actions[request.action]) ? (body.actions[request.action] as Record<string, unknown>) : null
  const params = action && Array.isArray(action.params) ? (action.params as { name?: unknown; type?: unknown }[]) : []
  const out: Record<string, unknown> = { ...request.args }
  const ids = storedIds(request.body, request.rows ?? [])
  // A stored row's id (any spelling of its uuid) → the engine's id; anything else unchanged.
  const rowRef = (v: unknown): unknown => (typeof v === `string` && UUID.test(v) && ids.has(refOf(v)) ? refOf(v) : v)
  for (const p of params) {
    if (typeof p.name !== `string` || typeof p.type !== `string` || !own(out, p.name)) continue
    const v = out[p.name]
    // An optional param left "" (an unpicked Select, an emptied Input) is no
    // value, as format 6 passed it (VAPP-206): never a stored "".
    if (v === `` && p.type.endsWith(`?`)) {
      out[p.name] = null
      continue
    }
    // A Text param holding a stored record's id (a format 6 screen passes the
    // row's uuid; a Table's select a list of them): the engine's ids are 32
    // hex, so `id == (param)` matches. Any other uuid (a member id) is text.
    const t = bare(p.type)
    out[p.name] = t === `Text` ? rowRef(v) : t === `List<Text>` && Array.isArray(v) ? v.map(rowRef) : toEngine(p.type, v)
  }
  // #VAPP-360: `_cleared: List<Text>?` (the converter declares it) = the
  // optional params passed as "": an emptied field, not one left out.
  if (params.some((p) => p.name === `_cleared` && p.type === `List<Text>?`) && !own(out, `_cleared`)) {
    const emptied = params.filter((p) => typeof p.name === `string` && typeof p.type === `string` && p.type.endsWith(`?`) && request.args[p.name] === ``).map((p) => p.name)
    if (emptied.length) out._cleared = emptied
  }
  // #VAPP-328: the action INPUTS the converter declares (`now: DateTime`,
  // `today: Date`, `me: Text`, named `_<input>` when a param has the name):
  // the host's, unless the press passed one.
  for (const [input, type] of Object.entries(INPUT_TYPES) as [keyof HostInputs, string][]) {
    const v = request.inputs?.[input]
    if (typeof v !== `string`) continue
    const p = [`_${input}`, input].map((n) => params.find((x) => x.name === n && x.type === type)).find(Boolean)
    if (p && typeof p.name === `string` && !own(out, p.name)) out[p.name] = type === `DateTime` ? toEngine(type, v) : v
  }
  return out
}

/** The engine ids (32 hex) of the stored rows `hostState` keeps as records
 *  with their own id: declared kinds, not singletons. */
function storedIds(body: unknown, rows: readonly StoredRow[]): Set<string> {
  const kinds = kindsOf(body)
  const ids = new Set<string>()
  for (const row of rows) {
    const k = kinds[kindName7(row.kind)]
    if (k && !k.singleton && UUID.test(row.id)) ids.add(refOf(row.id))
  }
  return ids
}

/** The action inputs a host passes (`now` an ISO instant, `today` the team's
 *  date, `me` the member's id). */
export type HostInputs = { now?: string; today?: string; me?: string }
const INPUT_TYPES = { now: `DateTime`, today: `Date`, me: `Text` } as const

/** One stored record (an `app_records` row: `kind` as stored, lowercase or PascalCase). */
export type StoredRow = { id: string; kind: string; data: Record<string, unknown>; authorId?: string | null; createdBy?: string | null }
/** The engine's state: `{Kind: [{id, ...fields}]}`, ids ascending. */
export type EngineState = Record<string, Record<string, unknown>[]>

/** Stored rows → the engine state of `body`: kinds normalised (`kindName7`),
 *  only declared kinds and stored (non-computed) fields, values in their
 *  engine JSON forms, a `singleton` kind's first row as id `singleton`. */
export function hostState(request: { body: unknown; rows: readonly StoredRow[] }): EngineState {
  const kinds = kindsOf(request.body)
  const state: EngineState = {}
  for (const row of request.rows) {
    const kind = kindName7(row.kind)
    const k = kinds[kind]
    if (!k) continue
    const list = (state[kind] ??= [])
    const id = k.singleton ? (list.length ? null : `singleton`) : refOf(row.id)
    if (id === null) continue
    const rec: Record<string, unknown> = { id }
    for (const [name, f] of storedFields(k)) rec[name] = isAuthorField(name, f) ? (row.authorId ?? row.createdBy ?? null) : toEngine(f.type, own(row.data, name) ? row.data[name] : null)
    list.push(rec)
  }
  for (const list of Object.values(state)) list.sort((a, b) => (String(a.id) < String(b.id) ? -1 : String(a.id) > String(b.id) ? 1 : 0))
  return state
}

/** One record write in stored forms (`kind` PascalCase: the server stores it
 *  under the app's stored spelling). `insert` carries every stored field,
 *  `update` only the changed ones (null clears). */
export type HostChange =
  | { op: `insert`; kind: string; id: string; data: Record<string, unknown> }
  | { op: `update`; kind: string; id: string; data: Record<string, unknown> }
  | { op: `delete`; kind: string; id: string }

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b)

/** A post-state field value as it is written: an OPTIONAL field's "" is no
 *  value (null), as format 6's records_upsert stored it (VAPP-206): an
 *  insert leaves it out, an update clears it; a required field keeps "". */
const written = (type: string, v: unknown): unknown => (v === undefined || (v === `` && type.trim().endsWith(`?`)) ? null : v)

/** A committed run's post state against the stored rows it ran on → the
 *  writes, by kind (sorted), then id (sorted): deletes, updates, inserts. */
export function hostChanges(request: { app: string; body: unknown; rows: readonly StoredRow[]; post: EngineState }): { changes: HostChange[] } {
  const kinds = kindsOf(request.body)
  const pre = hostState(request)
  // A singleton's stored id: its existing row, else a stable new one.
  const storedSingleton: Record<string, string> = {}
  for (const row of request.rows) {
    const kind = kindName7(row.kind)
    if (kinds[kind]?.singleton && !storedSingleton[kind]) storedSingleton[kind] = row.id
  }
  const storedId = (kind: string, id: string) => (id === `singleton` ? (storedSingleton[kind] ?? singletonId(request.app, kind)) : uuidOf(id))
  const changes: HostChange[] = []
  for (const kind of [...new Set([...Object.keys(pre), ...Object.keys(request.post ?? {})])].sort()) {
    const k = kinds[kind]
    if (!k) continue
    const fields = writtenFields(k)
    const before = new Map((pre[kind] ?? []).map((r) => [String(r.id), r]))
    const after = new Map((request.post[kind] ?? []).map((r) => [String(r.id), r]))
    const ids = [...new Set([...before.keys(), ...after.keys()])].sort()
    const deletes: HostChange[] = []
    const updates: HostChange[] = []
    const inserts: HostChange[] = []
    for (const id of ids) {
      const a = before.get(id)
      const b = after.get(id)
      if (a && !b) deletes.push({ op: `delete`, kind, id: storedId(kind, id) })
      else if (!a && b) {
        const data: Record<string, unknown> = {}
        for (const [name, f] of fields) {
          const v = written(f.type, b[name])
          if (v !== null) data[name] = toStored(f.type, v)
        }
        inserts.push({ op: `insert`, kind, id: storedId(kind, id), data })
      } else if (a && b) {
        const data: Record<string, unknown> = {}
        for (const [name, f] of fields) {
          const v = written(f.type, b[name])
          if (!same(a[name] ?? null, v)) data[name] = toStored(f.type, v)
        }
        if (Object.keys(data).length) updates.push({ op: `update`, kind, id: storedId(kind, id), data })
      }
    }
    changes.push(...deletes, ...updates, ...inserts)
  }
  return { changes }
}

/** The stored spelling of a format 7 kind: a stored (format 6) kind whose
 *  `kindName7` is `kind` (the first in `stored` order), else `kind` itself. */
export function storedKind(kind: string, stored: readonly string[]): string {
  return stored.find((s) => kindName7(s) === kind) ?? kind
}

// ---------------------------------------------------------------- ports (#VAPP-340)

/** The port kinds a synced format 7 host passes to every engine run
 *  (`portKinds`) beside the engine's built-ins: `exponential`
 *  (fixtures/exponential-port.json, generated from the MCP operations). */
export const HOST_PORT_KINDS: PortKinds = exponentialPort.portKinds as never
/** Port kinds as the engine's checker reads them (express-check.json `portKinds`). */
export type PortKinds = Record<string, { ops: Record<string, { class: string; params: { name: string; type: string; default?: unknown }[]; result: string | null }>; scope: Record<string, unknown> }>
/** The port kinds EVERY synced format 7 host serves (web, desktop, iOS,
 *  Android): a package declaring any other kind cannot run there (the
 *  flag-day guard holds it: express-host.json `servedKinds`). */
export const HOST_SERVED_KINDS: readonly string[] = [`exponential`, `ui`]
/** The words of an action that draws a `seq` number (express-host.json `seqRefused`). */
export const SEQ_REFUSED = `This app can't give out numbers yet.`

const EXP_PREFIX = `exponential_`
/** `exponential_issues_update_status` → `issues.update_status` (the converter's op name). */
export function exponentialOp(fn: string): string {
  const rest = fn.startsWith(EXP_PREFIX) ? fn.slice(EXP_PREFIX.length) : fn
  const u = rest.indexOf(`_`)
  return u > 0 ? `${rest.slice(0, u)}.${rest.slice(u + 1)}` : rest
}
/** `issues.update_status` → `exponential_issues_update_status`. */
export const exponentialFunction = (op: string): string => `${EXP_PREFIX}${op.replace(`.`, `_`)}`

/** The function of a device port's `op` (`device.photos`, `pick` → `photos_pick`). */
const deviceFunction = (kind: string, op: string): string => `${kind.slice(`device.`.length)}_${op}`
/** `v` without its nulls, at every depth (the tools' schemas want absent). */
const withoutNulls = (v: unknown): unknown =>
  Array.isArray(v) ? v.map(withoutNulls) : isObject(v) ? Object.fromEntries(Object.entries(v).flatMap(([k, x]) => (x === null || x === undefined ? [] : [[k, withoutNulls(x)]]))) : v

/** A port call as the host runs it: format 6's typed function and its args in stored forms. */
export type HostCall = { function: string; args: Record<string, unknown> }

const portKindOf = (body: unknown, port: string): string | null => {
  const ports = isObject(body) && isObject(body.ports) ? body.ports : {}
  const p = ports[port]
  return isObject(p) && typeof p.kind === `string` ? p.kind : null
}

/** A call of `port.op` with the engine's JSON args → the function the host
 *  runs (express-host.json `portCallCases`): the port must be declared with
 *  kind `exponential` (else `portUnavailable`), the op one of the kind's
 *  (else `opUnknown`); each arg to its stored form by the op's param type
 *  (Dec text → a number, per item in a list), a null arg left out.
 *  #AOS-3: `devices` = the device kinds the host serves (device-ports.json
 *  `callCases`; none = none): their declared ops name the capability's tool. */
export function hostPortCall(request: { body: unknown; devices?: PortKinds; port: string; op: string; args: unknown }): HostCall | { error: string } {
  const kind = portKindOf(request.body, request.port)
  const device = kind !== null && request.devices && own(request.devices, kind) ? request.devices[kind]! : null
  if (kind && device) {
    if (!own(device.ops, request.op)) return { error: `opUnknown` }
    const ports = (request.body as { ports: Record<string, { ops?: unknown }> }).ports
    const ops = ports[request.port]!.ops
    if (!Array.isArray(ops) || !ops.includes(request.op)) return { error: `opNotDeclared` }
    return { function: deviceFunction(kind, request.op), args: withoutNulls(request.args ?? {}) as Record<string, unknown> }
  }
  if (kind !== `exponential`) return { error: `portUnavailable` }
  const sig = HOST_PORT_KINDS.exponential?.ops[request.op]
  if (!sig) return { error: `opUnknown` }
  const args: Record<string, unknown> = {}
  for (const [name, v] of Object.entries(isObject(request.args) ? request.args : {})) {
    if (v === null || v === undefined) continue
    const type = sig.params.find((p) => p.name === name)?.type ?? `Any`
    args[name] = toStored(type, v)
  }
  return { function: exponentialFunction(request.op), args }
}

export type OutboxEntry = { port: string; op: string; args: unknown; key?: string; screenArgs?: unknown }
export type HostOutbox = { ui: { op: string; args: Record<string, unknown> }[]; calls: (HostCall & { key: string })[] } | { error: string; port: string }

/** A committed run's outbox → what the host releases (express-host.json
 *  `outboxCases`), in step order: `ui` effects (applied on this device
 *  right after the commit) and the ports' calls (gated BEFORE the
 *  commit, run after it); any other port = `portUnavailable` (the action
 *  lands nothing). An entry's `screenArgs` (#VAPP-337, stored forms) win
 *  over its engine `args` for both. */
export function hostOutbox(request: { body: unknown; devices?: PortKinds; outbox: readonly OutboxEntry[] }): HostOutbox {
  const ui: { op: string; args: Record<string, unknown> }[] = []
  const calls: (HostCall & { key: string })[] = []
  for (const e of request.outbox) {
    const kind = portKindOf(request.body, e.port)
    const args = e.screenArgs ?? e.args
    if (kind === `ui`) {
      ui.push({ op: e.op, args: isObject(args) ? args : {} })
      continue
    }
    const call = hostPortCall({ body: request.body, devices: request.devices, port: e.port, op: e.op, args })
    if (`error` in call) return { error: call.error, port: e.port }
    calls.push({ ...call, key: e.key ?? `` })
  }
  return { ui, calls }
}

/** The engine's ports for one run that REPLAYS answered reads: the i-th
 *  `read` call answers `answers[i]`; the first call past them is recorded
 *  as `pending()` (the host gates and runs it, then runs the action again
 *  with the same `now`, `rand` and one more answer) and answers an error, so
 *  that run rolls back. A call `hostPortCall` refuses answers its error. */
export function replayPorts(body: unknown, answers: readonly PortAnswer[], devices?: PortKinds): { ports: ExpressPorts; pending: () => HostCall | null } {
  let next = 0
  let pending: HostCall | null = null
  const ports: ExpressPorts = (port, op, args) => {
    const i = next++
    if (i < answers.length) return answers[i]!
    const call = hostPortCall({ body, devices, port, op, args })
    if (`error` in call) return call
    pending ??= call
    return { error: `pending` }
  }
  return { ports, pending: () => pending }
}

// ---------------------------------------------------------------- screen calls (#VAPP-340)

/** The name prefixes of HOST calls a template's `functionCall` can make
 *  (eui-core `HOST_FUNCTION_PREFIXES`); a catalog function (`set`,
 *  `formatDate`…) is the renderer's own. */
export const HOST_CALL_PREFIXES: readonly string[] = [`actions_`, `harness_`, `exponential_`, `tools_`, `upstream_`, `camera_`, `clipboard_`, `files_`, `http_`, `location_`, `notifications_`, `photos_`, `print_`, `share_`, `app_`]
/** The host functions every host serves to any screen (eui `HOST_FUNCTION_NAMES`' host-side ones). */
const SCREEN_BUILTINS: readonly string[] = [`app_navigate`, `app_toast`]

/** The format 6 functions a format 7 view lets its SCREENS call
 *  (express-host.json `functionCases`): `records_*` (the screens' own
 *  record writes), then `exponential_<noun>_<op>` for every op the body
 *  declares on a port of kind `exponential` (sorted): a press of one runs
 *  as format 6 ran it, the app's grants else the consent card; and every
 *  tool of a served device port's ops (device-ports.json `functionCases`).
 *  A host adds these to `hostView`'s `view.functions`. */
export function hostFunctions(body: unknown, devices: PortKinds = {}): string[] {
  const ports = isObject(body) && isObject(body.ports) ? Object.values(body.ports) : []
  const fns = ports.flatMap((p) => {
    if (!isObject(p) || typeof p.kind !== `string` || !Array.isArray(p.ops)) return []
    const kind = p.kind
    const ops = p.ops.filter((o): o is string => typeof o === `string`)
    if (kind === `exponential`) return ops.map(exponentialFunction)
    return own(devices, kind) ? ops.filter((op) => own(devices[kind]!.ops, op)).map((op) => deviceFunction(kind, op)) : []
  })
  return [`records_*`, ...[...new Set(fns)].sort()]
}

/** Every host call a template's action makes (`functionCall` `@call` names
 *  with a host prefix or `records_`, anywhere in `templates`), sorted, each `served` when
 *  a format 7 view runs it: an engine action (`actions_<name>`), a records
 *  write, `app_navigate`/`app_toast`, or one of `hostFunctions` (express-host.json
 *  `screenCallCases`). An unserved one does nothing on format 7: the
 *  flag-day gate holds the app (`screenCallUnserved`). */
export function screenCalls(body: unknown, devices: PortKinds = {}): { name: string; served: boolean }[] {
  const names = new Set<string>()
  const walk = (v: unknown): void => {
    if (Array.isArray(v)) return v.forEach(walk)
    if (!isObject(v)) return
    if (isObject(v.functionCall) && typeof v.functionCall[`@call`] === `string`) {
      const name = v.functionCall[`@call`] as string
      if (name.startsWith(`records_`) || HOST_CALL_PREFIXES.some((p) => name.startsWith(p))) names.add(name)
    }
    Object.values(v).forEach(walk)
  }
  walk(isObject(body) ? body.templates : undefined)
  const actions = isObject(body) && isObject(body.actions) ? body.actions : {}
  const fns = hostFunctions(body, devices)
  return [...names].sort().map((name) => ({
    name,
    served:
      (name.startsWith(`actions_`) && own(actions, name.slice(`actions_`.length))) ||
      name.startsWith(`records_`) ||
      SCREEN_BUILTINS.includes(name) ||
      fns.includes(name),
  }))
}

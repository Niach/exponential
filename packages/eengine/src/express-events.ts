// #VAPP-347 (event core P4, plan #VAPP-346; docs/spec/apps.md §7,
// fixtures/express-events.json): an app LISTENS and EMITS on the team event
// log (@exp/emcp fixtures/events.json). Two body keys of a format 7 app, read
// by the hosts and the server, never by the engine (they are not in
// `ENGINE_BODY_KEYS`, so an older host ignores them):
//
// - `events: [{name, payloadSchema?}]`: what the app emits. An action's
//   `exponential` port call `events.emit(name, payload)` lands on the log as
//   `app.<slug>.<name>` (`emitName`); its record writes as
//   `app.<slug>.record.<op>`, its webhook deliveries as `hook.<slug>.<hook>`.
// - `on: [{event, args?, run?}]`: what it listens to. `event` is a name
//   pattern, `args` filters on the event's fields, `$params.<p>` binds an open
//   screen's param, `run` names an action. A handler without `$params` and
//   with `run` is an APP handler: the server runs the action once per event
//   seq (origin `trigger`, no agent). One with `$params` is a SCREEN handler:
//   a view with those params re-reads its bindings on a match (an MCP Apps
//   host through `events_poll`), and a host that runs actions runs `run`.
//
// Pure and deterministic; the Rust twin is crate eengine `events`, replayed
// by Swift and Kotlin through eengine-ffi `expressEvents`.

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)
const own = (o: Record<string, unknown>, k: string) => Object.prototype.hasOwnProperty.call(o, k)

export const EVENTS_LIMITS = { events: 32, handlers: 16, nameMax: 64, patternMax: 128, schemaDepth: 8 } as const

/** A declared name: 1 to 4 dot-separated lowercase segments, ≤ 64 characters. */
const EVENT_NAME = /^[a-z][a-z0-9_]{0,47}(\.[a-z][a-z0-9_]{0,47}){0,3}$/
/** A pattern segment: a literal (slugs and free names carry `-`), `*` or `$app`. */
const SEGMENT = /^(\*|\$app|[a-z0-9][a-z0-9_-]{0,63})$/
const IDENT = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/
const PARAM_REF = /^\$params\.([A-Za-z_][A-Za-z0-9_]{0,63})$/
/** The first segments only the host writes (`app.<slug>.record.<op>`, `hook.<slug>.<hook>`). */
const RESERVED = new Set([`record`, `hook`])
const SCHEMA_TYPES = new Set([`object`, `string`, `number`, `integer`, `boolean`, `array`, `null`])
const SCHEMA_KEYS = new Set([`type`, `properties`, `required`, `items`, `enum`, `additionalProperties`, `maxLength`, `maxItems`, `title`, `description`])

export type Diag = { code: string; path: string }
export type DeclResult = { ok: true } | { errors: Diag[] }

/** A payload schema: the JSON Schema subset `checkPayload` evaluates
 *  (anything else is refused, so a declared schema always means what it says). */
function schemaErrors(schema: unknown, path: string, depth: number, out: Diag[]): void {
  if (!isObject(schema) || depth > EVENTS_LIMITS.schemaDepth) {
    out.push({ code: `badPayloadSchema`, path })
    return
  }
  for (const key of Object.keys(schema).sort()) {
    const at = `${path}/${key}`
    const v = schema[key]
    if (!SCHEMA_KEYS.has(key)) out.push({ code: `badPayloadSchema`, path: at })
    else if (key === `type` && !(typeof v === `string` && SCHEMA_TYPES.has(v))) out.push({ code: `badPayloadSchema`, path: at })
    else if (key === `properties`) {
      if (!isObject(v)) out.push({ code: `badPayloadSchema`, path: at })
      else for (const p of Object.keys(v).sort()) schemaErrors(v[p], `${at}/${p}`, depth + 1, out)
    } else if (key === `items`) schemaErrors(v, at, depth + 1, out)
    else if (key === `required` && !(Array.isArray(v) && v.every((s) => typeof s === `string`))) out.push({ code: `badPayloadSchema`, path: at })
    else if (key === `enum` && !Array.isArray(v)) out.push({ code: `badPayloadSchema`, path: at })
    else if (key === `additionalProperties` && typeof v !== `boolean`) out.push({ code: `badPayloadSchema`, path: at })
    else if ((key === `maxLength` || key === `maxItems`) && !(Number.isInteger(v) && (v as number) >= 0)) out.push({ code: `badPayloadSchema`, path: at })
    else if ((key === `title` || key === `description`) && typeof v !== `string`) out.push({ code: `badPayloadSchema`, path: at })
  }
}

/** An `on` pattern: ≤ 128 characters of segments; `$app` only right after `app` or `hook`. */
export function patternValid(pattern: unknown): boolean {
  if (typeof pattern !== `string` || pattern.length === 0 || pattern.length > EVENTS_LIMITS.patternMax) return false
  const segments = pattern.split(`.`)
  return segments.every((s, i) => SEGMENT.test(s) && (s !== `$app` || (i === 1 && (segments[0] === `app` || segments[0] === `hook`))))
}

/** The `$params` a handler's args bind, in key order. */
export function handlerParams(handler: { args?: unknown }): string[] {
  const args = isObject(handler.args) ? handler.args : {}
  return Object.keys(args)
    .sort()
    .flatMap((k) => {
      const m = typeof args[k] === `string` ? PARAM_REF.exec(args[k] as string) : null
      return m ? [m[1]!] : []
    })
}

/** The body's `events` and `on`, checked (fixtures `declareCases`). Errors
 *  in document order, each `{code, path}` (a pointer into the body). */
export function eventDecls(body: Record<string, unknown>): DeclResult {
  const errors: Diag[] = []
  if (own(body, `events`)) {
    const events = body.events
    if (!Array.isArray(events)) errors.push({ code: `badEvents`, path: `/events` })
    else {
      if (events.length > EVENTS_LIMITS.events) errors.push({ code: `tooManyEvents`, path: `/events` })
      const seen = new Set<string>()
      events.forEach((e, i) => {
        const at = `/events/${i}`
        if (!isObject(e) || Object.keys(e).some((k) => k !== `name` && k !== `payloadSchema`)) return void errors.push({ code: `badEvent`, path: at })
        const name = e.name
        if (typeof name !== `string` || !EVENT_NAME.test(name) || name.length > EVENTS_LIMITS.nameMax) errors.push({ code: `badEventName`, path: `${at}/name` })
        else if (RESERVED.has(name.split(`.`)[0]!)) errors.push({ code: `reservedEventName`, path: `${at}/name` })
        else if (seen.has(name)) errors.push({ code: `duplicateEvent`, path: `${at}/name` })
        else seen.add(name)
        if (own(e, `payloadSchema`)) {
          const schema = e.payloadSchema
          if (!isObject(schema) || schema.type !== `object`) errors.push({ code: `badPayloadSchema`, path: `${at}/payloadSchema` })
          else schemaErrors(schema, `${at}/payloadSchema`, 0, errors)
        }
      })
    }
  }
  if (own(body, `on`)) {
    const on = body.on
    const actions = isObject(body.actions) ? body.actions : {}
    if (!Array.isArray(on)) errors.push({ code: `badHandlers`, path: `/on` })
    else {
      if (on.length > EVENTS_LIMITS.handlers) errors.push({ code: `tooManyHandlers`, path: `/on` })
      on.forEach((h, i) => {
        const at = `/on/${i}`
        if (!isObject(h) || Object.keys(h).some((k) => k !== `event` && k !== `args` && k !== `run`)) return void errors.push({ code: `badHandler`, path: at })
        if (!patternValid(h.event)) errors.push({ code: `badEventPattern`, path: `${at}/event` })
        if (own(h, `args`)) {
          if (!isObject(h.args)) errors.push({ code: `badHandlerArg`, path: `${at}/args` })
          else
            for (const k of Object.keys(h.args).sort()) {
              const v = h.args[k]
              const scalar = v === null || typeof v === `boolean` || typeof v === `number` || typeof v === `string`
              if (!IDENT.test(k) || !scalar || (typeof v === `string` && v.startsWith(`$`) && !PARAM_REF.test(v))) errors.push({ code: `badHandlerArg`, path: `${at}/args/${k}` })
            }
        }
        if (own(h, `run`) && !(typeof h.run === `string` && own(actions, h.run))) errors.push({ code: `unknownAction`, path: `${at}/run` })
      })
    }
  }
  return errors.length ? { errors } : { ok: true }
}

// ── Emit ───────────────────────────────────────────────────────────────────

export const appEventName = (slug: string, name: string) => `app.${slug}.${name}`
export type RecordOp = `create` | `update` | `delete`
export const recordEventName = (slug: string, op: RecordOp) => `app.${slug}.record.${op}`
export const hookEventName = (slug: string, hook: string) => `hook.${slug}.${hook}`

const deepEqual = (a: unknown, b: unknown): boolean => {
  if (a === b) return true
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((v, i) => deepEqual(v, b[i]))
  if (isObject(a) && isObject(b)) {
    const ka = Object.keys(a).sort()
    const kb = Object.keys(b).sort()
    return deepEqual(ka, kb) && ka.every((k) => deepEqual(a[k], b[k]))
  }
  return false
}

const typeOk = (type: string, v: unknown): boolean =>
  type === `object` ? isObject(v) : type === `array` ? Array.isArray(v) : type === `null` ? v === null : type === `integer` ? Number.isInteger(v) : type === `number` ? typeof v === `number` && Number.isFinite(v) : typeof v === type

/** The first pointer at which `value` breaks `schema` (null = it holds).
 *  Keys in order: type, enum, maxLength, maxItems, required, properties
 *  (sorted), additionalProperties, items. */
export function payloadError(schema: Record<string, unknown>, value: unknown, path = ``): string | null {
  if (typeof schema.type === `string` && !typeOk(schema.type, value)) return path
  if (Array.isArray(schema.enum) && !schema.enum.some((e) => deepEqual(e, value))) return path
  if (typeof value === `string` && typeof schema.maxLength === `number` && [...value].length > schema.maxLength) return path
  if (Array.isArray(value) && typeof schema.maxItems === `number` && value.length > schema.maxItems) return path
  if (isObject(value)) {
    const props = isObject(schema.properties) ? schema.properties : {}
    if (Array.isArray(schema.required)) for (const r of schema.required) if (typeof r === `string` && !own(value, r)) return `${path}/${r}`
    for (const k of Object.keys(props).sort()) {
      if (!own(value, k) || !isObject(props[k])) continue
      const bad = payloadError(props[k] as Record<string, unknown>, value[k], `${path}/${k}`)
      if (bad !== null) return bad
    }
    if (schema.additionalProperties === false) for (const k of Object.keys(value).sort()) if (!own(props, k)) return `${path}/${k}`
  }
  if (Array.isArray(value) && isObject(schema.items)) {
    for (let i = 0; i < value.length; i++) {
      const bad = payloadError(schema.items, value[i], `${path}/${i}`)
      if (bad !== null) return bad
    }
  }
  return null
}

export type EmitResult = { name: string } | { error: `undeclaredEvent` } | { error: `badPayload`; path: string }

/** What an app's `events.emit(name, payload)` writes to the log (fixtures
 *  `emitCases`): a body declaring no `events` emits the name as given (an
 *  older app's free name); otherwise a declared name becomes
 *  `app.<slug>.<name>` once its payload holds the schema, and any other name
 *  is refused `undeclaredEvent`. */
export function emitName(args: { slug: string; body: Record<string, unknown>; name: string; payload: unknown }): EmitResult {
  if (!Array.isArray(args.body.events)) return { name: args.name }
  const decl = args.body.events.find((e) => isObject(e) && e.name === args.name) as Record<string, unknown> | undefined
  if (!decl) return { error: `undeclaredEvent` }
  if (isObject(decl.payloadSchema)) {
    const bad = payloadError(decl.payloadSchema, args.payload ?? {})
    if (bad !== null) return { error: `badPayload`, path: bad }
  }
  return { name: appEventName(args.slug, args.name) }
}

/** The names an app adds to the team's event list (`events/list`, fixtures
 *  `descriptorCases`): its declared events, then its record ops when it
 *  declares records, then its webhooks (each webhook port's binding). */
export function appEventDescriptors(args: { slug: string; body: Record<string, unknown> }): Array<{ name: string; payloadSchema?: Record<string, unknown> }> {
  const out: Array<{ name: string; payloadSchema?: Record<string, unknown> }> = []
  for (const e of Array.isArray(args.body.events) ? args.body.events : []) {
    if (!isObject(e) || typeof e.name !== `string`) continue
    out.push({ name: appEventName(args.slug, e.name), ...(isObject(e.payloadSchema) ? { payloadSchema: e.payloadSchema } : {}) })
  }
  if (isObject(args.body.records) && Object.keys(args.body.records).length > 0)
    for (const op of [`create`, `update`, `delete`] as const) out.push({ name: recordEventName(args.slug, op), payloadSchema: RECORD_EVENT_SCHEMA })
  const ports = isObject(args.body.ports) ? args.body.ports : {}
  for (const p of Object.keys(ports).sort()) if (isObject(ports[p]) && (ports[p] as Record<string, unknown>).kind === `webhook`) out.push({ name: hookEventName(args.slug, p), payloadSchema: HOOK_EVENT_SCHEMA })
  return out
}

/** A record event's payload: ids only (the row is read under its policy). */
export const RECORD_EVENT_SCHEMA = {
  type: `object`,
  required: [`appId`, `kind`, `recordId`],
  properties: { appId: { type: `string` }, kind: { type: `string` }, recordId: { type: `string` } },
}
/** A webhook delivery's payload: which hook (the body stays with the delivery). */
export const HOOK_EVENT_SCHEMA = { type: `object`, required: [`appId`, `hook`], properties: { appId: { type: `string` }, hook: { type: `string` } } }

// ── Listen ─────────────────────────────────────────────────────────────────

/** One committed log row as a handler sees it. */
export interface LogEvent {
  seq: number
  name: string
  boardId?: string | null
  subject?: string | null
  /** `app:<id>` · `upstream:<id>` · `run:<appId>` (written by a handler or trigger run) · null. */
  origin?: string | null
  payload?: Record<string, unknown> | null
}

export interface Handler {
  event: string
  args?: Record<string, unknown>
  run?: string
}

export interface Fire {
  /** The handler's index in `on`. */
  handler: number
  /** The action to run here (null = a view only re-reads). */
  run: string | null
  /** The action's args: each declared param from the payload by name; `eventName` / `eventSeq` when declared. */
  args: Record<string, unknown>
}

/** The origin a handler's or trigger's run stamps on what it writes: the
 *  loop guard (nothing such a run causes runs anything). */
export const runOrigin = (appId: string) => `run:${appId}`

/** Does `name` match `pattern` (`$app` = the app's slug)? `*` is one
 *  segment, a trailing `*` one or more. */
export function patternMatches(pattern: string, name: string, slug: string): boolean {
  const p = pattern.split(`.`).map((s) => (s === `$app` ? slug : s))
  const n = name.split(`.`)
  for (let i = 0; i < p.length; i++) {
    if (p[i] === `*` && i === p.length - 1) return n.length >= p.length
    if (i >= n.length) return false
    if (p[i] !== `*` && p[i] !== n[i]) return false
  }
  return n.length === p.length
}

/** The field a handler arg filters on: `boardId` and `subject` are the
 *  row's columns, anything else the payload's top-level field. */
const eventField = (event: LogEvent, key: string): unknown =>
  key === `boardId` ? (event.boardId ?? null) : key === `subject` ? (event.subject ?? null) : isObject(event.payload) && own(event.payload, key) ? event.payload[key] : undefined

/** The run's args: each param the action declares, from the payload by name. */
function runArgs(body: Record<string, unknown>, run: string, event: LogEvent): Record<string, unknown> {
  const actions = isObject(body.actions) ? body.actions : {}
  const action = isObject(actions[run]) ? (actions[run] as Record<string, unknown>) : {}
  const out: Record<string, unknown> = {}
  for (const p of Array.isArray(action.params) ? action.params : []) {
    if (!isObject(p) || typeof p.name !== `string`) continue
    if (p.name === `eventName`) out.eventName = event.name
    else if (p.name === `eventSeq`) out.eventSeq = event.seq
    else if (isObject(event.payload) && own(event.payload, p.name)) out[p.name] = event.payload[p.name]
  }
  return out
}

/** The handlers one event fires (fixtures `matchCases`), in `on` order.
 *  `params` null = the SERVER: only app handlers (no `$params`, a `run`),
 *  never for an event a run wrote (origin `run:`, the loop guard). `params`
 *  an object = a VIEW with those screen params: every handler whose
 *  `$params` it binds (a null or missing one = inactive); `run` only for
 *  screen handlers (the server runs the others). */
export function matchHandlers(args: { app: { slug: string }; body: Record<string, unknown>; event: LogEvent; params: Record<string, unknown> | null }): Fire[] {
  const on = Array.isArray(args.body.on) ? (args.body.on as unknown[]) : []
  const server = args.params === null
  if (server && typeof args.event.origin === `string` && args.event.origin.startsWith(`run:`)) return []
  const fires: Fire[] = []
  on.forEach((raw, i) => {
    if (!isObject(raw) || typeof raw.event !== `string`) return
    const h = raw as unknown as Handler
    const bound = handlerParams(h)
    if (server && (bound.length > 0 || typeof h.run !== `string`)) return
    if (!patternMatches(h.event, args.event.name, args.app.slug)) return
    const filters = isObject(h.args) ? h.args : {}
    for (const k of Object.keys(filters).sort()) {
      let want = filters[k]
      const ref = typeof want === `string` ? PARAM_REF.exec(want) : null
      if (ref) {
        want = args.params?.[ref[1]!]
        if (want === undefined || want === null) return
      }
      if (!deepEqual(eventField(args.event, k), want)) return
    }
    const run = typeof h.run === `string` && (server || bound.length > 0) ? h.run : null
    fires.push({ handler: i, run, args: run ? runArgs(args.body, run, args.event) : {} })
  })
  return fires
}

/** The server's replay of a batch (fixtures `replayCases`): the events in
 *  seq order, each seq once, none at or below `cursor`; the fires carry their
 *  seq, and the cursor moves to the highest seq seen (fired or not). */
export function replayHandlers(args: { app: { slug: string }; body: Record<string, unknown>; cursor: number; events: LogEvent[] }): { fires: Array<Fire & { seq: number }>; cursor: number } {
  const seen = new Set<number>()
  const fires: Array<Fire & { seq: number }> = []
  let cursor = args.cursor
  for (const event of [...args.events].sort((a, b) => a.seq - b.seq)) {
    if (event.seq <= args.cursor || seen.has(event.seq)) continue
    seen.add(event.seq)
    cursor = Math.max(cursor, event.seq)
    for (const fire of matchHandlers({ app: args.app, body: args.body, event, params: null })) fires.push({ seq: event.seq, ...fire })
  }
  return { fires, cursor }
}

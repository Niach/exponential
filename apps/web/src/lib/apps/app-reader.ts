// #VAPP-327 (docs/spec/apps-flag-day.md §1 + §5): what the server's own
// readers of an app read (automations, the apps broker's exposes, share
// links, upstream reads, the agent hand-off, grants). Before #VAPP-327 they
// read the frozen format 6 `apps.package`, which an app edited only in
// format 7 never moves. Now they read `apps.express` (the published format 7
// envelope; `express_draft` for the head) whenever the app has one, and the
// format 6 package only while it has none (an app the flag day held, or one
// no migration reached) until the cutover NULLs it (#3852).
//
// A reader gets ONE format 6-shaped package either way (`pkg`): the stored
// one, or `hostView`'s projection of the envelope with every kind in its
// STORED spelling (`storedKind`: a kind the format 6 package declares keeps
// its lowercase name in `app_records` until the cutover), so the records
// service, `validateExposes` and the share links read what they read before.
// The format 7 parts that have no format 6 form come beside it: the
// envelope's exposed actions (`actionTools`, run through the engine by the
// broker) and its upstreams (`mcp` ports scoped to a team server).
import type { Expose, ToolAccess } from "@exp/emcp/exposes"
import { hostFunctions, storedKind } from "@exp/eengine/express-host"
import { exposeNameDestructive } from "@exponential_app/eui/host"
import type { App } from "@/db/schema"
import { expressApp, type ExpressApp } from "@exp/eengine/express-run"
import { expressUpstreams } from "@/lib/apps/express"

export { expressUpstreams }
import { mergeKind } from "@/lib/apps/records-service"

type Json = Record<string, unknown>
const isObject = (v: unknown): v is Json => !!v && typeof v === `object` && !Array.isArray(v)

/** The app columns a reader needs (any may be missing: a narrow select). */
export type ReaderRow = Partial<Pick<App, `package` | `draftPackage` | `express` | `expressDraft`>>

export interface AppReader {
  format: 6 | 7
  /** The format 6-shaped package (stored kinds). */
  pkg: Json
  /** The format 7 app (null on format 6). */
  express: ExpressApp | null
}

const recordsOf = (pkg: unknown): Json => (isObject(pkg) && isObject(pkg.records) ? pkg.records : {})
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((s): s is string => typeof s === `string`) : [])

/** The format 6 kinds whose stored spelling a format 7 kind keeps. */
const storedKinds = (app: ReaderRow): string[] => [...Object.keys(recordsOf(app.package)), ...Object.keys(recordsOf(app.draftPackage))]

/** A format 7 field type that points at a record (`Ref<K>`, `List<Ref<K>>`, optional or not). */
const refTarget = (type: unknown): string | null => (typeof type === `string` ? (/^(?:List<)?Ref<([A-Za-z0-9_]+)>>?\??$/.exec(type)?.[1] ?? null) : null)

/** Every `records:<Kind>…` string and RecordForm/RecordTable `kind` below
 *  `v` with the kind in its stored spelling. */
function storedSources(v: unknown, kind: (k: unknown) => unknown): unknown {
  if (typeof v === `string`) {
    const m = /^records:([A-Za-z][A-Za-z0-9_]*)(.*)$/s.exec(v)
    return m ? `records:${kind(m[1])}${m[2]}` : v
  }
  if (Array.isArray(v)) return v.map((x) => storedSources(x, kind))
  if (!isObject(v)) return v
  const macro = v.component === `RecordForm` || v.component === `RecordTable`
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, macro && k === `kind` ? kind(x) : storedSources(x, kind)]))
}

/** The reader over a format 7 envelope, or null when `hostView` refuses it. */
function expressReader(app: ReaderRow, envelope: unknown): AppReader | null {
  const express = expressApp(envelope)
  if (!express) return null
  const stored = storedKinds(app)
  const six = { ...recordsOf(app.draftPackage), ...recordsOf(app.package) }
  const kind = (k: unknown) => (typeof k === `string` ? storedKind(k, stored) : k)
  const body = express.body
  const bodyKinds = isObject(body.records) ? body.records : {}
  const records: Json = {}
  for (const [name, k] of Object.entries(recordsOf(express.view))) {
    const at = kind(name) as string
    // The format 6 kind's refs and field constraints (as the records service
    // merges them), and a `Ref` field of a kind new in format 7 as a ref.
    const merged = mergeKind(k, six[at]) as Json
    const fields = isObject(bodyKinds[name]) && isObject((bodyKinds[name] as Json).fields) ? ((bodyKinds[name] as Json).fields as Json) : {}
    const refs = Object.fromEntries(Object.entries(fields).flatMap(([f, def]) => (isObject(def) && refTarget(def.type) ? [[f, kind(refTarget(def.type))]] : [])))
    records[at] = Object.keys(refs).length > 0 ? { ...merged, refs: { ...refs, ...(isObject(merged.refs) ? merged.refs : {}) } } : merged
  }
  const view = express.view
  const pkg: Json = {
    ...view,
    records,
    functions: hostFunctions(body),
    upstreams: expressUpstreams(body),
  }
  // `hostView` gives the screens `sources: []` when the body lists none; a
  // format 6 package without `sources` limits no source.
  if (body.sources === undefined) delete pkg.sources
  if (Array.isArray(view.share)) {
    pkg.share = view.share.map((s) => (isObject(s) ? { ...s, kind: kind(s.kind) } : s))
    // A view link's template reads `records:<Kind>`: the link's kind as stored.
    pkg.templates = storedSources(view.templates, kind)
  }
  if (isObject(view.queries)) pkg.queries = Object.fromEntries(Object.entries(view.queries).map(([n, q]) => [n, isObject(q) && typeof q.from === `string` ? { ...q, from: kind(q.from) } : q]))
  if (Array.isArray(view.exposes))
    pkg.exposes = view.exposes.map((e) => {
      if (!isObject(e) || !isObject(e.run) || !isObject(e.run.records)) return e
      return { ...e, run: { ...e.run, records: { ...e.run.records, kind: kind(e.run.records.kind) } } }
    })
  return { format: 7, pkg, express }
}

/** What members, the broker, automations and share links run: the
 *  published envelope (`apps.express`), else the format 6 `apps.package`. */
export function publishedReader(app: ReaderRow): AppReader | null {
  const seven = app.express ? expressReader(app, app.express) : null
  if (seven) return seven
  return isObject(app.package) ? { format: 6, pkg: app.package, express: null } : null
}

/** The head (an editor's draft preview): the draft envelope, else the
 *  published one, else the format 6 draft or package. */
export function headReader(app: ReaderRow): AppReader | null {
  const envelope = app.expressDraft ?? app.express
  const seven = envelope ? expressReader(app, envelope) : null
  if (seven) return seven
  const pkg = app.draftPackage ?? app.package
  return isObject(pkg) ? { format: 6, pkg, express: null } : null
}

/** A reader's package, `{}` when there is none. */
export const readerPackage = (reader: AppReader | null): Json => reader?.pkg ?? {}

/** The team MCP servers a reader's package declares. */
export const readerUpstreams = (reader: AppReader | null): string[] => strings(reader?.pkg.upstreams)

/** The format 6 `exposes` of a reader (format 7: the records READ exposes
 *  the converter keeps in `body.exposes`, kinds as stored). */
export const readerExposes = (reader: AppReader | null): Expose[] => (Array.isArray(reader?.pkg.exposes) ? (reader!.pkg.exposes as Expose[]) : [])

/** #VAPP-327: the app as the server's engine runs it: without its `mcp`
 *  ports (a team MCP server's tools are the host's: no engine registers the
 *  kind) and the actions that use them (the broker serves those itself). */
export function engineRunnable(express: ExpressApp): ExpressApp {
  const body = express.engineBody
  const ports = isObject(body.ports) ? body.ports : {}
  const hostOnly = new Set(Object.entries(ports).filter(([, p]) => isObject(p) && p.kind === `mcp`).map(([n]) => n))
  if (hostOnly.size === 0) return express
  const actions = isObject(body.actions) ? body.actions : {}
  const kept = Object.fromEntries(Object.entries(actions).filter(([, a]) => !(isObject(a) && strings(a.uses).some((u) => hostOnly.has(u)))))
  const tests = Array.isArray(body.tests) ? { tests: body.tests.filter((t) => !(isObject(t) && isObject(t.run) && !Object.hasOwn(kept, String(t.run.action)))) } : {}
  return {
    ...express,
    engineBody: { ...body, ports: Object.fromEntries(Object.entries(ports).filter(([n]) => !hostOnly.has(n))), actions: kept, ...tests },
    actions: express.actions.filter((a) => Object.hasOwn(kept, a)),
  }
}

// ── the envelope's exposed actions (agent tools) ───────────────────────────

/** An exposed format 7 action as the broker lists and runs it. */
export interface ActionTool {
  /** The listing's binding (name, title, words, input schema, access); its
   *  `run` names the action (`actions_<name>`), for provenance only. */
  expose: Expose
  /** The engine action. */
  action: string
  /** An action that is ONE call of an `mcp` port scoped to a team server
   *  (the converter's form of a format 6 upstream expose): no engine serves
   *  that kind, so the broker runs the tool itself, each arg a CEL
   *  expression over the params (evaluated by the engine). */
  upstream?: { server: string; tool: string; args: Record<string, string> }
}

/** The action inputs a host fills (express-host `hostArgs`): never asked of a caller. */
const HOST_INPUTS: Record<string, string> = { now: `DateTime`, today: `Date`, me: `Text`, _now: `DateTime`, _today: `Date`, _me: `Text`, _cleared: `List<Text>?` }
/** A binding name (exposes.json `limits.namePattern`, at most `nameMax`). */
const TOOL_NAME = /^[a-z][a-z0-9_]{0,39}$/

/** A format 7 param type → its JSON Schema (format 6 JSON forms: a Dec is a number). */
export function paramSchema(type: string): Json {
  const t = type.replace(/\?$/, ``)
  if (t === `Int`) return { type: `integer` }
  if (t === `Dec` || t === `Money`) return { type: `number` }
  if (t === `Bool`) return { type: `boolean` }
  if (t === `Date`) return { type: `string`, format: `date` }
  if (t === `DateTime`) return { type: `string`, format: `date-time` }
  const en = /^enum\((.*)\)$/.exec(t)
  if (en) return { type: `string`, enum: en[1]!.split(`,`).map((s) => s.trim()) }
  if (t.startsWith(`List<`) && t.endsWith(`>`)) return { type: `array`, items: paramSchema(t.slice(5, -1)) }
  if (t.startsWith(`Ref<`)) return { type: `string`, format: `uuid` }
  return { type: `string` }
}

type Param = { name: string; type: string; max?: number }

/** The params a caller passes: every declared one but the host's inputs. */
const callerParams = (params: unknown): Param[] =>
  (Array.isArray(params) ? params : []).filter((p): p is Param => isObject(p) && typeof p.name === `string` && typeof p.type === `string` && HOST_INPUTS[p.name] !== p.type)

/** The input schema of an action's caller params. */
export function actionInputSchema(params: unknown): Expose[`input`] {
  const list = callerParams(params)
  const properties = Object.fromEntries(list.map((p) => [p.name, { ...paramSchema(p.type), ...(typeof p.max === `number` && p.type.replace(/\?$/, ``).startsWith(`List<`) ? { maxItems: p.max } : {}) }]))
  const required = list.filter((p) => !p.type.endsWith(`?`)).map((p) => p.name)
  return { type: `object`, properties, ...(required.length ? { required } : {}) }
}

/** The kinds of the ports an engine run of an action may use on the
 *  server: `exponential` (as the caller, behind the app's grants) and `ui`
 *  (its effects are a screen's: nothing to apply). */
const SERVED = new Set([`exponential`, `ui`])

/** The envelope's exposed actions the broker can serve, in name order. */
export function actionTools(reader: AppReader | null): ActionTool[] {
  if (!reader?.express) return []
  const body = reader.express.engineBody
  const actions = isObject(body.actions) ? body.actions : {}
  const ports = isObject(body.ports) ? body.ports : {}
  const out: ActionTool[] = []
  for (const name of Object.keys(actions).sort()) {
    const a = actions[name]
    if (!isObject(a) || !isObject(a.expose) || !TOOL_NAME.test(name) || exposeNameDestructive(name)) continue
    const uses = strings(a.uses)
    const kinds = uses.map((u) => (isObject(ports[u]) && typeof (ports[u] as Json).kind === `string` ? ((ports[u] as Json).kind as string) : `?`))
    const description = typeof a.expose.description === `string` && a.expose.description.trim() ? a.expose.description : name
    const access: ToolAccess = a.expose.access === `read` ? `read` : `write`
    const tool = (run: Expose[`run`], upstream?: ActionTool[`upstream`]): ActionTool => ({
      expose: { name, title: name, description, input: actionInputSchema(a.params), access, run },
      action: name,
      ...(upstream ? { upstream } : {}),
    })
    if (kinds.every((k) => SERVED.has(k))) {
      out.push(tool({ action: `actions_${name}` }))
      continue
    }
    // The converter's upstream expose: one `port` step of the one `mcp` port it uses.
    const steps = Array.isArray(a.steps) ? a.steps : []
    const step = steps.length === 1 && isObject(steps[0]) ? (steps[0] as Json) : null
    const port = uses.length === 1 ? (ports[uses[0]!] as Json | undefined) : undefined
    if (!step || step.op !== `port` || step.port !== uses[0] || typeof step.call !== `string` || !isObject(port) || port.kind !== `mcp` || !isObject(port.scope) || typeof port.scope.server !== `string`) continue
    const args = isObject(step.args) ? (Object.fromEntries(Object.entries(step.args).filter(([, v]) => typeof v === `string`)) as Record<string, string>) : {}
    out.push(tool({ upstream: port.scope.server, tool: step.call }, { server: port.scope.server, tool: step.call, args }))
  }
  return out
}

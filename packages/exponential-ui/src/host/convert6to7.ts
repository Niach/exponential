// VAPP-315 (epic VAPP-310, docs/spec/apps.md Part I): THE MECHANICAL
// CONVERTER FROM FORMAT 6 TO FORMAT 7. Rule by rule, never a guess: what has
// a format 7 form is rewritten (a rewrite a reviewer should know about is a
// coded WARNING), everything else is left out and reported as a coded ISSUE,
// both at their JSON pointer in the INPUT. The rules and their codes
// are packages/eengine/fixtures/express-convert.json (its `$comment` IS the
// spec); the Rust core mirrors this file (`host/convert.rs`) and replays the
// same cases. The output is unsigned: a publisher signs it (`signEnvelope`).

import { canonicalJson } from "./signature"
import { recordRowType } from "./expressions"
import { isOptional } from "../cel"
import type { ExprType } from "../cel"
import { BUILTIN_PORT_KINDS, assetEntry, envelopeHash } from "./envelope"
import { blake3, toHex } from "./blake3"

export interface ConvertIssue {
  path: string
  code: string
  detail?: string
}

export interface ConvertResult {
  /** The format 7 envelope, unsigned. */
  envelope: Record<string, unknown>
  /** The asset bytes beside it, by path (UTF-8 text). */
  assets: Record<string, string>
  /** What was left out (no format 7 form). */
  issues: ConvertIssue[]
  /** What was rewritten in a way worth reviewing. */
  warnings: ConvertIssue[]
}

/** express-convert.json `listMax`: the bound given to a format 6 list without `maxLength`. */
export const CONVERT_LIST_MAX = 1000
/** host.json `records.query`: the format 6 binding defaults a surface query keeps. */
const QUERY_LIMIT_DEFAULT = 100
const QUERY_LIMIT_MAX = 500

/** #VAPP-313 ports.json `capabilityPorts.kinds`: a format 6 capability → its port kind. */
export const CAPABILITY_PORT_KINDS: Readonly<Record<string, string>> = {
  files: `device.files`,
  focus: `device.focus`,
  http: `net`,
  launch: `device.launch`,
  notifications: `device.notifications`,
  photos: `device.photos`,
  print: `device.print`,
  share: `device.share`,
  windows: `device.windows`,
}
/** #VAPP-313 ports.json `capabilityPorts.unmapped`: capabilities with no port in engine 1. */
export const CAPABILITY_UNMAPPED: Readonly<Record<string, string>> = {
  camera: `no v1 tool definition`,
  clipboard: `no v1 tool definition`,
  location: `no v1 tool definition`,
  shell: `host only`,
}
/** capabilities.json: a scope id → its tools (a device port's ops). */
export const CAPABILITY_SCOPE_TOOLS: Readonly<Record<string, readonly string[]>> = {
  "camera.capture": [`capture`],
  "clipboard.read": [`read`],
  "clipboard.write": [`write`],
  "files.read": [`open`],
  "files.write": [`save`],
  "focus.window": [`window`],
  "http.fetch": [`fetch`],
  "launch.app": [`app`],
  "location.read": [`current`],
  "notifications.post": [`cancel`, `post`],
  "photos.read": [`get`, `list`, `pick`],
  "print.pdf": [`pdf`, `print`],
  "share.send": [`send`],
  "shell.edit": [`edit`],
  "windows.read": [`list`],
}
const NET_OPS = [`https.get`, `https.post`]
const NET_ARGS: Record<string, readonly string[]> = { "https.get": [`url`], "https.post": [`url`, `body`, `contentType`] }

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)
const escape = (key: string) => key.replace(/~/g, `~0`).replace(/\//g, `~1`)
const IDENT = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/
const OP = /^[a-z][A-Za-z0-9_.]*$/
const SEMVER = /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$/
const own = (o: Record<string, unknown>, k: string) => Object.prototype.hasOwnProperty.call(o, k)

/** `entry` → `Entry`, `time_entry` → `TimeEntry`. */
export function kindName7(kind: string): string {
  return kind
    .split(`_`)
    .filter(Boolean)
    .map((p) => p[0].toUpperCase() + p.slice(1))
    .join(``)
}

/** A format 6 id (`exponential.time-tracker`) → a format 7 id (`exponential-time-tracker`). */
export function packageId7(id: string): string {
  let out = id
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, `-`)
    .replace(/-+/g, `-`)
    .replace(/^-+|-+$/g, ``)
  if (!/^[a-z]/.test(out)) out = `app-${out}`
  return out.slice(0, 64).replace(/-+$/, ``)
}

/** A port or action name from a free name: every run outside [A-Za-z0-9_] → `_`. */
const ident = (name: string): string => {
  const out = name.replace(/[^A-Za-z0-9_]+/g, `_`)
  return /^[A-Za-z_]/.test(out) ? out.slice(0, 64) : `_${out}`.slice(0, 64)
}

/** A JSON number as format 7 CEL source (and the Dec JSON form): ECMAScript's text. */
const numberText = (n: number): string => String(n)
const celString = (s: string): string => JSON.stringify(s)

/** A JSON literal as CEL source: strings quoted, maps `{"k": v}`, lists `[a, b]`. */
function jsonCel(v: unknown): string {
  if (typeof v === `string`) return celString(v)
  if (typeof v === `number`) return numberText(v)
  if (typeof v === `boolean` || v === null) return String(v)
  if (Array.isArray(v)) return `[${v.map(jsonCel).join(`, `)}]`
  if (isObject(v)) return `{${Object.entries(v).map(([k, x]) => `${celString(k)}: ${jsonCel(x)}`).join(`, `)}}`
  return `null`
}

// ---- CEL rewriting (outside string literals) ----

interface Rewrite {
  expr: string
  /** Format 6 names it reads that have no format 7 form (`data` outside a mapped binding), in first order. */
  vars: string[]
  /** Functions it calls that engine 1's stdlib has not (express-values.json `stdlib`), in first order. */
  fns: string[]
  /** Functions renamed (`string` → `text`), in first order. */
  renamed: string[]
  /** Surface bindings read as `data.<p>.rows` and mapped onto a query (`_d_<p>`), in first order. */
  surface: string[]
  /** Action inputs it reads (`now`, `today`, `me`), in first order. */
  inputs: string[]
}

/** express-values.json `stdlib` names (+ CEL's `has` macro). */
export const STDLIB_FUNCTIONS: readonly string[] = ["abs", "all", "ceil", "coalesce", "contains", "date", "dateAdd", "dateDiff", "day", "dec", "distinct", "encode", "endsWith", "exists", "exists_one", "fill", "filter", "floor", "fold", "formatDate", "groupBy", "int", "isoWeek", "join", "lower", "map", "max", "min", "money", "month", "orElse", "replace", "round", "size", "sortBy", "split", "startsWith", "streak", "sum", "text", "trim", "upper", "weekday", "year"]
/** Format 6 functions engine 1 dropped, added to the body's `fns` when a converted expression calls them (`fnAdded`). */
export const ADDED_FNS: Readonly<Record<string, Record<string, unknown>>> = {
  formatDuration: {
    params: [
      { name: `hours`, type: `Dec` },
      { name: `format`, type: `Text` },
    ],
    result: `Text`,
    expr: `(hours < 0 && int(round(abs(hours) * 60, 0)) > 0 ? "-" : "") + (format == "hh:mm" && int(round(abs(hours) * 60, 0)) / 60 < 10 ? "0" : "") + text(int(floor(int(round(abs(hours) * 60, 0)) / 60))) + ":" + (int(round(abs(hours) * 60, 0)) % 60 < 10 ? "0" : "") + text(int(round(abs(hours) * 60, 0)) % 60)`,
  },
}
/** Format 6 functions with a format 7 twin of another name. */
const RENAMED_FUNCTIONS: Readonly<Record<string, string>> = { string: `text` }
/** The action inputs the converter turns format 6 ambient names into, with their types. */
export const ACTION_INPUTS: Readonly<Record<string, string>> = { now: `DateTime`, today: `Date`, me: `Text` }

const push = (list: string[], v: string) => {
  if (!list.includes(v)) list.push(v)
}

/** Format 6 action CEL → format 7: `has(params.x)` → `(x != null)`,
 *  `params.x` / `results.x` → `x`, `now()` / `today()` → the inputs `now` /
 *  `today` (`me` stays the input `me`), `string(` → `text(`, and
 *  `data.<p>.rows` → `_d_<p>` for each `p` in `surface`. */
export function rewriteCel(src: string, surface: readonly string[] = [], inputNames: Readonly<Record<string, string>> = {}): Rewrite {
  let out = ``
  const r: Rewrite = { expr: ``, vars: [], fns: [], renamed: [], surface: [], inputs: [] }
  let last = ``
  let i = 0
  const isStart = (c: string) => /[A-Za-z_]/.test(c)
  const isPart = (c: string) => /[A-Za-z0-9_]/.test(c)
  const readIdent = (at: number) => {
    let j = at
    while (j < src.length && isPart(src[j])) j++
    return src.slice(at, j)
  }
  while (i < src.length) {
    const c = src[i]
    if (c === `"` || c === `'`) {
      let j = i + 1
      while (j < src.length && src[j] !== c) j += src[j] === `\\` ? 2 : 1
      out += src.slice(i, j + 1)
      i = j + 1
      last = c
      continue
    }
    if (/[0-9]/.test(c)) {
      let j = i
      while (j < src.length && /[0-9A-Za-z_.]/.test(src[j]) && !(src[j] === `.` && !/[0-9]/.test(src[j + 1] ?? ``))) j++
      out += src.slice(i, j)
      i = j
      last = `0`
      continue
    }
    if (isStart(c)) {
      const name = readIdent(i)
      const next = i + name.length
      if (last !== `.`) {
        if (name === `has` && src.startsWith(`(params.`, next)) {
          const field = readIdent(next + 8)
          if (field && src[next + 8 + field.length] === `)`) {
            out += `(${field} != null)`
            i = next + 8 + field.length + 1
            last = `)`
            continue
          }
        }
        if ((name === `params` || name === `results`) && src[next] === `.` && isStart(src[next + 1] ?? ``)) {
          const field = readIdent(next + 1)
          out += field
          i = next + 1 + field.length
          last = `a`
          continue
        }
        if ((name === `now` || name === `today`) && src.startsWith(`()`, next)) {
          out += inputNames[name] ?? name
          push(r.inputs, name)
          i = next + 2
          last = `)`
          continue
        }
        if (name === `data` && src[next] === `.` && isStart(src[next + 1] ?? ``)) {
          const p = readIdent(next + 1)
          const after = next + 1 + p.length
          if (surface.includes(p) && src.startsWith(`.rows`, after) && !isPart(src[after + 5] ?? ``)) {
            out += `_d_${p}`
            push(r.surface, p)
            i = after + 5
            last = `a`
            continue
          }
        }
        if (name === `me` && src[next] !== `(`) {
          push(r.inputs, `me`)
          out += inputNames.me ?? `me`
          i = next
          last = `a`
          continue
        }
        if (name === `data` || ((name === `now` || name === `today`) && src[next] === `(`)) push(r.vars, name)
        if (src[next] === `(` && own(RENAMED_FUNCTIONS, name)) {
          out += RENAMED_FUNCTIONS[name]
          push(r.renamed, name)
          i = next
          last = `a`
          continue
        }
      }
      if (src[next] === `(` && name !== `has` && name !== `now` && name !== `today` && !STDLIB_FUNCTIONS.includes(name)) push(r.fns, name)
      out += name
      i = next
      last = `a`
      continue
    }
    out += c
    if (c !== ` ` && c !== `\t` && c !== `\n`) last = c
    i++
  }
  r.expr = out
  return r
}

// ---- types ----

interface FieldOut {
  type?: string
  max?: number
  issue?: string
  warn?: string
  /** Enum values that are no identifiers: kept as an invariant over a Text field. */
  values?: string[]
}

function baseType(s: Record<string, unknown>): FieldOut {
  const types = Array.isArray(s.type) ? s.type.filter((t) => t !== `null`) : [s.type]
  const type = types.length === 1 ? types[0] : undefined
  if (type === `integer`) return { type: `Int` }
  if (type === `number`) return { type: `Dec` }
  if (type === `boolean`) return { type: `Bool` }
  if (type === `string`) {
    if (Array.isArray(s.enum)) {
      if (s.enum.length && s.enum.every((e) => typeof e === `string` && IDENT.test(e))) return { type: `enum(${(s.enum as string[]).join(`, `)})` }
      if (s.enum.length && s.enum.every((e) => typeof e === `string`)) return { type: `Text`, warn: `enumValue`, values: s.enum as string[] }
      return { type: `Text`, issue: `enumValue` }
    }
    if (s.format === `date`) return { type: `Date` }
    if (s.format === `date-time`) return { type: `DateTime` }
    if (s.format === `attachment`) return { type: `Text`, issue: `attachment` }
    return { type: `Text` }
  }
  if (type === `array`) {
    const item = isObject(s.items) ? baseType(s.items) : { issue: `fieldType` }
    if (!item.type || item.type.startsWith(`List<`)) return { issue: item.issue ?? `fieldType` }
    if (typeof s.maxLength !== `number`) return { type: `List<${item.type}>`, max: CONVERT_LIST_MAX, warn: `listBound`, ...(item.issue ? { issue: item.issue } : {}) }
    return { type: `List<${item.type}>`, max: s.maxLength, ...(item.issue ? { issue: item.issue } : {}) }
  }
  return { issue: `fieldType` }
}

/** A format 6 expression type → a format 7 type, or null. */
function exprType7(t: ExprType): string | null {
  if (isOptional(t)) {
    const inner = exprType7(t[`?`])
    return inner && !inner.endsWith(`?`) ? `${inner}?` : null
  }
  const map: Record<string, string> = { number: `Dec`, string: `Text`, bool: `Bool`, date: `Date`, timestamp: `DateTime` }
  return typeof t === `string` && own(map, t) ? map[t] : null
}

/** A literal in a field's JSON form: Dec numbers as text. */
function jsonForm(type: string, v: unknown): unknown {
  const t = type.replace(/\?$/, ``)
  if (typeof v === `number` && t === `Dec`) return numberText(v)
  if (Array.isArray(v) && t === `List<Dec>`) return v.map((x) => (typeof x === `number` ? numberText(x) : x))
  return v
}

// ---- the converter ----

/** `max`: a list param's bound (express-convert.json: params take the field rule, #VAPP-338). */
type Param = { name: string; type: string; max?: number }
type Step = Record<string, unknown>

/** A surface binding an action may read: `/p` bound to `records:<kind>` with
 *  at most sort, order, limit, or to a named query of that kind with at most
 *  sort, limit and a current-month window (#VAPP-328). */
interface SurfaceQuery {
  kind: string
  orderBy: { field: string; desc: boolean }[]
  limit: number
  /** The month view's date field: the rows of the current month only. */
  month: string | null
}

/** What one action being converted collects. */
interface ActionScope {
  surface: string[]
  inputs: string[]
  /** An input's name in this action: itself, or `_<name>` when a param has its name. */
  names: Record<string, string>
}

interface Ctx {
  issues: ConvertIssue[]
  warnings: ConvertIssue[]
  kinds: Record<string, string>
  /** Fields per format 6 kind (for a surface query's sort). */
  fields: Record<string, string[]>
  ports: Record<string, { kind: string; ops: string[]; scope?: Record<string, unknown>; why?: string }>
  portOrder: string[]
  surface: Record<string, SurfaceQuery>
  scope: ActionScope | null
  /** Dropped format 6 functions the converted expressions call (`ADDED_FNS`), in first order. */
  addedFns: string[]
  /** The surface paths the last CEL slot read. */
  lastSurface: string[]
  /** Format 6 kinds whose surface rows an action reads `.authorId` of (#VAPP-328). */
  authorKinds: string[]
  /** The optional fields per format 6 kind (a month window's null guard). */
  optional: Record<string, string[]>
  counter: number
}

const issue = (ctx: Ctx, path: string, code: string, detail?: string) => ctx.issues.push({ path, code, ...(detail !== undefined ? { detail } : {}) })
const warn = (ctx: Ctx, path: string, code: string, detail?: string) => ctx.warnings.push({ path, code, ...(detail !== undefined ? { detail } : {}) })

function addPort(ctx: Ctx, name: string, kind: string, ops: readonly string[], extra: { scope?: Record<string, unknown>; why?: string } = {}) {
  if (!ctx.ports[name]) {
    ctx.ports[name] = { kind, ops: [], ...extra }
    ctx.portOrder.push(name)
  }
  for (const op of ops) if (!ctx.ports[name].ops.includes(op)) ctx.ports[name].ops.push(op)
}

/** A record schema's fields as format 7 fields (+ min/max invariants). */
function fields7(ctx: Ctx, schema: Record<string, unknown>, at: string, kind7: string | null, invariants: unknown[]): Record<string, Record<string, unknown>> {
  const props = isObject(schema.properties) ? schema.properties : {}
  const required = Array.isArray(schema.required) ? (schema.required as string[]) : []
  const out: Record<string, Record<string, unknown>> = {}
  for (const [name, raw] of Object.entries(props)) {
    const p = `${at}/properties/${escape(name)}`
    if (!IDENT.test(name)) {
      issue(ctx, p, `fieldName`)
      continue
    }
    const s = isObject(raw) ? raw : {}
    const f = baseType(s)
    if (f.issue) issue(ctx, p, f.issue)
    if (f.warn) warn(ctx, p, f.warn, f.values ? f.values.join(`, `) : String(f.max))
    if (!f.type) continue
    const optional = !required.includes(name)
    const type = optional ? `${f.type}?` : f.type
    const field: Record<string, unknown> = { type }
    if (f.max !== undefined) field.max = f.max
    if (`default` in s) field.default = jsonForm(type, s.default)
    out[name] = field
    if (kind7 && f.values) {
      const cond = `${name} in [${f.values.map(celString).join(`, `)}]`
      invariants.push({ name: `${kind7}.${name}_enum`, kind: kind7, expr: optional ? `${name} == null || ${cond}` : cond })
    }
    if (kind7 && (f.type === `Int` || f.type === `Dec`))
      for (const [key, op, suffix] of [
        [`minimum`, `>=`, `min`],
        [`maximum`, `<=`, `max`],
      ] as const)
        if (typeof s[key] === `number`) {
          const cond = `${name} ${op} ${numberText(s[key] as number)}`
          invariants.push({ name: `${kind7}.${name}_${suffix}`, kind: kind7, expr: optional ? `${name} == null || ${cond}` : cond })
        }
  }
  return out
}

function params7(ctx: Ctx, schema: unknown, at: string): Param[] {
  if (!isObject(schema)) return []
  const fields = fields7(ctx, schema, at, null, [])
  return Object.entries(fields).map(([name, f]) => ({ name, type: f.type as string, ...(typeof f.max === `number` ? { max: f.max } : {}) }))
}

/** A format 6 literal or CEL slot → format 7 CEL, or null (reported). */
function celSlot(ctx: Ctx, v: unknown, at: string): string | null {
  ctx.lastSurface = []
  if (typeof v === `string`) {
    const r = rewriteCel(v, ctx.scope ? Object.keys(ctx.surface) : [], ctx.scope?.names ?? {})
    for (const name of r.vars) issue(ctx, at, name === `data` ? `surfaceVar` : `clock`, name)
    for (const name of r.fns)
      if (own(ADDED_FNS, name)) push(ctx.addedFns, name)
      else issue(ctx, at, `celFunction`, name)
    for (const name of r.renamed) warn(ctx, at, `celRenamed`, `${name} → ${RENAMED_FUNCTIONS[name]}`)
    if (ctx.scope) {
      for (const p of r.surface) push(ctx.scope.surface, p)
      for (const name of r.inputs) push(ctx.scope.inputs, name)
    } else for (const name of r.inputs) issue(ctx, at, name === `me` ? `actorVar` : `clock`, name)
    ctx.lastSurface = r.surface
    const guarded = guardIndexes(r.expr)
    if (guarded !== r.expr) warn(ctx, at, `indexGuard`)
    return guarded
  }
  if (typeof v === `number`) return numberText(v)
  if (typeof v === `boolean` || v === null) return String(v)
  issue(ctx, at, `literal`)
  return null
}

/** A `${…}` template string → CEL (one placeholder alone = its path, none =
 *  a Text literal, else `fill`). `roots` maps a template root to its format 7
 *  prefix (`input` → ``, `record` → `record.`); `${firedAt}` is the input
 *  `now`; any other root is reported. */
function template7(ctx: Ctx, v: unknown, at: string, roots: Record<string, string>): string | null {
  if (typeof v !== `string`) return celSlot(ctx, v, at)
  const re = /\$\{([^}]*)\}/g
  const parts: { lit: string; path: string | null }[] = []
  let lastIndex = 0
  let m: RegExpExecArray | null
  let bad = false
  while ((m = re.exec(v))) {
    const raw = m[1].trim()
    const dot = raw.indexOf(`.`)
    const root = dot < 0 ? raw : raw.slice(0, dot)
    let path: string | null = null
    if (own(roots, root) && dot > 0 && /^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*$/.test(raw.slice(dot + 1))) path = roots[root] + raw.slice(dot + 1)
    else if (raw === `firedAt` && ctx.scope) {
      path = `text(${ctx.scope.names.now})`
      push(ctx.scope.inputs, `now`)
    } else {
      issue(ctx, at, `templateVar`, raw)
      bad = true
    }
    parts.push({ lit: v.slice(lastIndex, m.index), path })
    lastIndex = re.lastIndex
  }
  if (bad) return null
  const tail = v.slice(lastIndex)
  if (!parts.length) return celString(v)
  if (parts.length === 1 && parts[0].lit === `` && tail === ``) return parts[0].path
  const esc = (s: string) => s.replace(/\{/g, `{{`).replace(/\}/g, `}}`)
  let text = ``
  const args: string[] = []
  parts.forEach((p, i) => {
    text += `${esc(p.lit)}{p${i}}`
    args.push(`p${i}: ${p.path}`)
  })
  return `fill(${celString(text + esc(tail))}, {${args.join(`, `)}})`
}

type Slot = (v: unknown, at: string) => string | null

function celMap(data: unknown, at: string, slot: Slot): Record<string, string> {
  const out: Record<string, string> = {}
  if (!isObject(data)) return out
  for (const [k, v] of Object.entries(data)) {
    const e = slot(v, `${at}/${escape(k)}`)
    if (e !== null) out[k] = e
  }
  return out
}

/** `params.x` alone (or `${input.x}`) → `x`. */
const paramRef = (v: unknown, template: boolean): string | null => {
  if (typeof v !== `string`) return null
  const m = template ? /^\$\{input\.([A-Za-z_][A-Za-z0-9_]*)\}$/.exec(v.trim()) : /^params\.([A-Za-z_][A-Za-z0-9_]*)$/.exec(v.trim())
  return m ? m[1] : null
}

const UI_CALLS: Readonly<Record<string, string>> = { harness_toast: `toast`, app_toast: `toast`, harness_navigate: `navigate`, app_navigate: `navigate` }

/** A `ui` port step (the builtin `ui` kind: toast, navigate, setSurface). */
function uiStep(ctx: Ctx, op: string, args: Record<string, string>): Step {
  addPort(ctx, `ui`, `ui`, [op], { scope: {} })
  return { op: `port`, port: `ui`, call: op, args }
}

/** One host or capability call → a port step, or null (reported). */
function callStep(ctx: Ctx, name: string, args: unknown, at: string, slot: Slot, result?: string): Step | null {
  const port = (portName: string, call: string, mapped: Record<string, string>) => ({ op: `port`, port: portName, call, args: mapped, ...(result ? { let: result } : {}) })
  if (own(UI_CALLS, name)) {
    const a = isObject(args) ? args : {}
    if (UI_CALLS[name] === `toast`) return uiStep(ctx, `toast`, celMap(a.message === undefined ? {} : { message: a.message }, `${at}/args`, slot))
    const mapped = celMap(a.screen === undefined ? {} : { screen: a.screen }, `${at}/args`, slot)
    if (isObject(a.params)) {
      const entries = celMap(a.params, `${at}/args/params`, slot)
      mapped.params = `{${Object.entries(entries).map(([k, e]) => `${celString(k)}: ${e}`).join(`, `)}}`
    } else if (a.params !== undefined) {
      const e = slot(a.params, `${at}/args/params`)
      if (e !== null) mapped.params = e
    }
    return uiStep(ctx, `navigate`, mapped)
  }
  if (name.startsWith(`harness_`) || name.startsWith(`app_`) || name === `set` || name === `openUrl` || name === `bind`) {
    issue(ctx, at, `uiStep`, name)
    return null
  }
  if (name.startsWith(`exponential_`)) {
    const rest = name.slice(`exponential_`.length)
    const u = rest.indexOf(`_`)
    const op = u > 0 ? `${rest.slice(0, u)}.${rest.slice(u + 1)}` : rest
    if (!OP.test(op)) {
      issue(ctx, at, `opName`, name)
      return null
    }
    addPort(ctx, `exponential`, `exponential`, [op])
    return port(`exponential`, op, celMap(args, `${at}/args`, slot))
  }
  if (name.startsWith(`tools_`) && name.includes(`__`)) {
    const sep = name.indexOf(`__`)
    const tool = name.slice(sep + 2)
    const id = ident(name.slice(`tools_`.length, sep))
    if (!OP.test(tool)) {
      issue(ctx, at, `opName`, name)
      return null
    }
    addPort(ctx, id, `mcp`, [tool])
    return port(id, tool, celMap(args, `${at}/args`, slot))
  }
  const u = name.indexOf(`_`)
  const cap = u > 0 ? name.slice(0, u) : ``
  const tool = name.slice(u + 1)
  if (own(CAPABILITY_UNMAPPED, cap)) {
    issue(ctx, at, `unmappedCapability`, cap)
    return null
  }
  if (cap === `http` && tool === `fetch`) {
    const a = isObject(args) ? args : {}
    const method = typeof a.method === `string` ? a.method.trim().replace(/^['"]|['"]$/g, ``).toUpperCase() : `GET`
    if (!(method === `GET` || method === `POST`)) issue(ctx, `${at}/args/method`, `httpMethod`)
    const op = method === `POST` ? `https.post` : `https.get`
    const kept: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(a))
      if (NET_ARGS[op].includes(k)) kept[k] = v
      else if (k !== `method`) issue(ctx, `${at}/args/${escape(k)}`, `httpArg`)
    addPort(ctx, `http`, `net`, NET_OPS, { scope: { origins: [] } })
    return port(`http`, op, celMap(kept, `${at}/args`, slot))
  }
  if (own(CAPABILITY_PORT_KINDS, cap)) {
    addPort(ctx, cap, CAPABILITY_PORT_KINDS[cap], [tool], { scope: {} })
    return port(cap, tool, celMap(args, `${at}/args`, slot))
  }
  issue(ctx, at, `unknownCall`, name)
  return null
}

interface Action7 {
  params: Param[]
  uses: string[]
  on?: unknown[]
  expose?: Record<string, unknown>
  steps: Step[]
}

/** The ports a list of steps uses (nested ones too), in first order. */
function usesOf(steps: Step[], out: string[] = []): string[] {
  for (const s of steps) {
    if (s.op === `port`) push(out, s.port as string)
    for (const key of [`steps`, `then`, `else`]) if (Array.isArray(s[key])) usesOf(s[key] as Step[], out)
  }
  return out
}

/** Upgrade `name` to `Ref<K>` in the params (a param used as a record id). */
function refParam(params: Param[], name: string, kind7: string): boolean {
  const p = params.find((x) => x.name === name)
  if (!p) return false
  p.type = p.type.endsWith(`?`) ? `Ref<${kind7}>?` : `Ref<${kind7}>`
  return true
}

/** The query of the one record whose id is `expr`, and the loop var over it. */
function byIdQuery(ctx: Ctx, kind7: string, expr: string): { name: string; each: string; step: Step } {
  const n = ctx.counter++
  return { name: `_u${n}`, each: `_r${n}`, step: { op: `let`, name: `_u${n}`, query: { kind: kind7, where: `id == (${expr})`, limit: 1 } } }
}

/** A records write (`records_upsert` data/id/kind, or an expose's `run.records`) → its steps. */
function writeSteps(ctx: Ctx, up: Record<string, unknown>, at: string, params: Param[], slot: Slot, template: boolean): Step[] | null {
  const kind = typeof up.kind === `string` ? up.kind : ``
  if (!own(ctx.kinds, kind)) {
    issue(ctx, `${at}/kind`, `unknownKind`, kind)
    return null
  }
  const kind7 = ctx.kinds[kind]
  const fields = celMap(up.data, `${at}/data`, slot)
  if (up.id === undefined) return [{ op: `insert`, kind: kind7, fields }]
  const target = paramRef(up.id, template)
  if (target && refParam(params, target, kind7)) {
    // #VAPP-334: an OPTIONAL id param creates when it is left out or "" (VAPP-206), patches when it names a row.
    if (params.find((x) => x.name === target)!.type.endsWith(`?`)) return [{ op: `if`, cond: `${target} != null`, then: [{ op: `update`, target, fields }], else: [{ op: `insert`, kind: kind7, fields }] }]
    return [{ op: `update`, target, fields }]
  }
  // Any other id: patch the record with that id, else insert (format 6 upsert).
  const id = slot(up.id, `${at}/id`)
  if (id === null) return null
  const q = byIdQuery(ctx, kind7, id)
  warn(ctx, `${at}/id`, `upsertQuery`)
  return [q.step, { op: `if`, cond: `size(${q.name}) > 0`, then: [{ op: `for`, var: q.each, in: q.name, steps: [{ op: `update`, target: q.each, fields }] }], else: [{ op: `insert`, kind: kind7, fields }] }]
}

/** The kind a delete names when the format 6 step does not: the id param's
 *  name (`entry` → Entry), the one kind the id expression's surface reads,
 *  or the package's only kind. */
function deleteKind(ctx: Ctx, param: string | null, surface: readonly string[]): string | null {
  if (param !== null && own(ctx.kinds, param)) return ctx.kinds[param]
  const kinds = [...new Set(surface.map((p) => ctx.surface[p].kind))]
  if (kinds.length === 1) return ctx.kinds[kinds[0]]
  const all = Object.values(ctx.kinds)
  return all.length === 1 ? all[0] : null
}

function convertSteps(ctx: Ctx, steps: unknown, at: string, params: Param[]): Step[] {
  const out: Step[] = []
  if (!Array.isArray(steps)) return out
  const slot: Slot = (v, p) => celSlot(ctx, v, p)
  const deletes: { i: number; at: string; target: string }[] = []
  steps.forEach((step, i) => {
    const p = `${at}/${i}`
    if (!isObject(step)) return issue(ctx, p, `step`)
    if (own(step, `require`)) {
      const expr = slot(step.require, `${p}/require`)
      if (expr === null) return
      out.push({ op: `require`, expr, ...(typeof step.message === `string` ? { else: celString(step.message) } : {}) })
    } else if (isObject(step.records_upsert)) {
      const s = writeSteps(ctx, step.records_upsert, `${p}/records_upsert`, params, slot, false)
      if (s) out.push(...s)
    } else if (isObject(step.records_delete)) {
      const idAt = `${p}/records_delete/id`
      const target = paramRef(step.records_delete.id, false)
      if (target) {
        deletes.push({ i: out.length, at: idAt, target })
        out.push({ op: `delete`, target })
        return
      }
      const id = slot(step.records_delete.id, idAt)
      if (id === null) return
      const kind7 = deleteKind(ctx, null, ctx.lastSurface)
      if (!kind7) return issue(ctx, idAt, `deleteKind`)
      const q = byIdQuery(ctx, kind7, id)
      warn(ctx, idAt, `deleteQuery`, kind7)
      out.push(q.step, { op: `for`, var: q.each, in: q.name, steps: [{ op: `delete`, target: q.each }] })
    } else if (isObject(step.set)) {
      const s = step.set
      if (typeof s.path !== `string`) return issue(ctx, p, `step`)
      const value = typeof s.value === `string` ? slot(s.value, `${p}/set/value`) : jsonCel(s.value)
      if (value === null) return
      out.push(uiStep(ctx, `setSurface`, { path: celString(s.path), value }))
    } else if (typeof step.call === `string`) {
      const s = callStep(ctx, step.call, step.args ?? {}, p, slot, typeof step.result === `string` ? step.result : undefined)
      if (s) out.push(s)
    } else issue(ctx, p, `step`)
  })
  // A delete's target must be a Ref param: a write typed it, or its name or the package names the kind.
  for (const d of deletes.reverse()) {
    if (/^Ref</.test(params.find((x) => x.name === d.target)?.type ?? ``)) continue
    const kind7 = params.some((x) => x.name === d.target) ? deleteKind(ctx, d.target, []) : null
    if (kind7) {
      refParam(params, d.target, kind7)
      warn(ctx, d.at, `deleteKind`, kind7)
    } else {
      issue(ctx, d.at, `deleteKind`)
      out.splice(d.i, 1)
    }
  }
  return out
}

/** Run `convert` as one action: the surface queries it read come first, the inputs it read become params. */
function inAction(ctx: Ctx, at: string, params: Param[], convert: () => Step[] | null): Step[] | null {
  const names: Record<string, string> = {}
  for (const name of Object.keys(ACTION_INPUTS)) names[name] = params.some((x) => x.name === name) ? `_${name}` : name
  ctx.scope = { surface: [], inputs: [], names }
  const steps = convert()
  const scope = ctx.scope
  ctx.scope = null
  if (!steps) return null
  const lets: Step[] = []
  const reads = JSON.stringify(steps)
  for (const p of scope.surface) {
    const q = ctx.surface[p]
    const fields = ctx.fields[q.kind] ?? []
    const orderBy = q.orderBy.filter((o) => fields.includes(o.field))
    if (orderBy.length < q.orderBy.length) warn(ctx, at, `surfaceOrder`, p)
    // The month view: the rows whose field starts with this month (`${month}` = the host's today).
    let where: string | undefined
    if (q.month) {
      push(scope.inputs, `today`)
      // `self.` so an action param of the field's name does not shadow it.
      const f = `self.${q.month}`
      where = `startsWith(text(${f}), formatDate(${scope.names.today}, "yyyy-MM"))`
      if (ctx.optional[q.kind]?.includes(q.month)) where = `${f} != null && ${where}`
    }
    lets.push({ op: `let`, name: `_d_${p}`, query: { kind: ctx.kinds[q.kind], ...(where ? { where } : {}), ...(orderBy.length ? { orderBy } : {}), limit: q.limit } })
    warn(ctx, at, `surfaceQuery`, p)
    // A row's author (a format 6 row key): the host fills the kind's `authorId` (#VAPP-328).
    if (/\.authorId\b/.test(reads)) push(ctx.authorKinds, q.kind)
  }
  for (const name of scope.inputs) {
    params.push({ name: names[name], type: ACTION_INPUTS[name] })
    warn(ctx, at, `inputParam`, names[name])
  }
  return [...lets, ...steps]
}

/** A binding run (an expose's or a trigger's) → the steps of its action, or
 *  null (reported); a records read of an expose = `read` (kept as is). */
function runSteps(ctx: Ctx, run: unknown, at: string, params: Param[], roots: Record<string, string>): Step[] | `read` | null {
  const slot: Slot = (v, p) => template7(ctx, v, p, roots)
  if (!isObject(run)) {
    issue(ctx, at, `run`)
    return null
  }
  if (isObject(run.records)) {
    const r = run.records
    if (r.op !== `upsert`) {
      if (own(roots, `input`) && (r.op === `list` || r.op === `get`)) return `read`
      issue(ctx, `${at}/records`, `exposeRead`, String(r.op))
      return null
    }
    return writeSteps(ctx, r, `${at}/records`, params, slot, true)
  }
  if (typeof run.action === `string`) {
    const s = callStep(ctx, run.action, run.args ?? {}, `${at}/action`, slot)
    return s ? [s] : null
  }
  if (typeof run.upstream === `string` && typeof run.tool === `string`) {
    const name = ident(run.upstream)
    if (!OP.test(run.tool)) {
      issue(ctx, `${at}/tool`, `opName`, run.tool)
      return null
    }
    addPort(ctx, name, `mcp`, [run.tool], { scope: { server: run.upstream } })
    return [{ op: `port`, port: name, call: run.tool, args: celMap(run.args, `${at}/args`, slot) }]
  }
  if (typeof run.agent === `string`) {
    issue(ctx, `${at}/agent`, `agentHandoff`, run.agent)
    return null
  }
  issue(ctx, at, `run`)
  return null
}

/** Every string of a template tree: `records:<kind>` → `records:<Kind>`;
 *  every `@call` name `harness_x` → `app_x`; a RecordForm's or RecordTable's
 *  `kind` naming a kind → its format 7 name (the view's records are keyed so). */
function rewriteUi(ctx: Ctx, v: unknown): unknown {
  if (typeof v === `string`) return recordsSource(ctx, v)
  if (Array.isArray(v)) return v.map((x) => rewriteUi(ctx, x))
  if (isObject(v)) {
    const out: Record<string, unknown> = {}
    const macro = v.component === `RecordForm` || v.component === `RecordTable`
    for (const [k, x] of Object.entries(v))
      out[k] =
        k === `@call` && typeof x === `string` && x.startsWith(`harness_`)
          ? `app_${x.slice(8)}`
          : macro && k === `kind` && typeof x === `string` && own(ctx.kinds, x)
            ? ctx.kinds[x]
            : rewriteUi(ctx, x)
    return out
  }
  return v
}

function recordsSource(ctx: Ctx, s: string): string {
  const m = /^records:([a-z][a-z0-9_]*)(.*)$/s.exec(s)
  return m && own(ctx.kinds, m[1]) ? `records:${ctx.kinds[m[1]]}${m[2]}` : s
}

/** Upstream tools the templates read (`upstream:<server>/<tool>…`). */
function upstreamTools(v: unknown, out: Record<string, string[]>) {
  if (typeof v === `string`) {
    const m = /^upstream:([^/?]+)\/([^?]+)/.exec(v)
    if (m) (out[m[1]] ??= []).includes(m[2]) || out[m[1]].push(m[2])
  } else if (Array.isArray(v)) v.forEach((x) => upstreamTools(x, out))
  else if (isObject(v)) Object.values(v).forEach((x) => upstreamTools(x, out))
}

/** The surface bindings an action may read as a query: a one-segment path
 *  bound, in every template that binds it, to the same `records:<kind>` source
 *  with at most `sort`, `order`, `limit`, or with only `query=<name>` naming a
 *  query of that kind with at most `sort`, `limit` and `month: {field, key?}`
 *  whose key is absent or `${month}` (the current month, #VAPP-328). */
function surfaceQueries(ctx: Ctx, templates: unknown, queries: unknown): Record<string, SurfaceQuery> {
  const seen: Record<string, string | null> = {}
  if (isObject(templates))
    for (const t of Object.values(templates)) {
      const bindings = isObject(t) && Array.isArray(t.bindings) ? t.bindings : []
      for (const b of bindings) {
        if (!isObject(b) || typeof b.path !== `string` || typeof b.source !== `string`) continue
        const m = /^\/([A-Za-z_][A-Za-z0-9_]*)$/.exec(b.path)
        if (!m) continue
        seen[m[1]] = own(seen, m[1]) && seen[m[1]] !== b.source ? null : b.source
      }
    }
  const out: Record<string, SurfaceQuery> = {}
  for (const [p, source] of Object.entries(seen)) {
    const m = source && /^records:([a-z][a-z0-9_]*)(?:\?(.*))?$/s.exec(source)
    if (!m || !own(ctx.kinds, m[1])) continue
    const params = new URLSearchParams(m[2] ?? ``)
    const keys = [...params.keys()]
    if (keys.length === 1 && keys[0] === `query`) {
      const q = namedQuery(ctx, m[1], isObject(queries) ? queries[params.get(`query`)!] : undefined)
      if (q) out[p] = q
      continue
    }
    if (keys.some((k) => k !== `sort` && k !== `order` && k !== `limit`)) continue
    const limit = Number(params.get(`limit`) ?? QUERY_LIMIT_DEFAULT)
    out[p] = {
      kind: m[1],
      orderBy: [{ field: params.get(`sort`) ?? `createdAt`, desc: (params.get(`order`) ?? `desc`) !== `asc` }],
      limit: Number.isInteger(limit) && limit >= 1 ? Math.min(limit, QUERY_LIMIT_MAX) : QUERY_LIMIT_DEFAULT,
      month: null,
    }
  }
  return out
}

/** A named format 6 query (`queries.<name>`) a surface query keeps, or null. */
function namedQuery(ctx: Ctx, kind: string, q: unknown): SurfaceQuery | null {
  if (!isObject(q) || q.from !== kind || Object.keys(q).some((k) => ![`from`, `sort`, `limit`, `month`].includes(k))) return null
  const orderBy: { field: string; desc: boolean }[] = []
  if (q.sort !== undefined) {
    const list = typeof q.sort === `string` ? [q.sort] : Array.isArray(q.sort) ? q.sort : null
    if (!list) return null
    for (const e of list) {
      const [field, order] = typeof e === `string` ? [e, `asc`] : Array.isArray(e) && e.length <= 2 ? [e[0], e.length > 1 ? e[1] : `asc`] : [null, null]
      if (typeof field !== `string` || (order !== `asc` && order !== `desc`)) return null
      orderBy.push({ field, desc: order === `desc` })
    }
  } else orderBy.push({ field: `createdAt`, desc: true })
  let limit = QUERY_LIMIT_DEFAULT
  if (q.limit !== undefined) {
    if (typeof q.limit !== `number` || !Number.isInteger(q.limit) || q.limit < 1) return null
    limit = Math.min(q.limit, QUERY_LIMIT_MAX)
  }
  let month: string | null = null
  if (q.month !== undefined) {
    const v = q.month
    if (!isObject(v) || Object.keys(v).some((k) => k !== `field` && k !== `key`) || typeof v.field !== `string` || !(ctx.fields[kind] ?? []).includes(v.field)) return null
    if (v.key !== undefined && v.key !== `\${month}`) return null
    month = v.field
  }
  return { kind, orderBy, limit, month }
}

/** A format 6 test row id → a format 7 record id (32 hex). */
export const testRecordId = (id: string): string => toHex(blake3(new TextEncoder().encode(`exp.test.id.v1${id}`))).slice(0, 32)
/** The fixed clock and member a format 6 test runs at when it names none (tests.ts `PACKAGE_TEST_DEFAULTS`). */
const TEST_NOW = `2026-01-01T00:00:00.000Z`
const TEST_AS = `member`

/** The port and op a format 6 capability or tool call becomes (callStep's mapping), or null. */
function portOf(name: string): { port: string; op: string } | null {
  if (name.startsWith(`tools_`) && name.includes(`__`)) return { port: ident(name.slice(`tools_`.length, name.indexOf(`__`))), op: name.slice(name.indexOf(`__`) + 2) }
  if (name.startsWith(`exponential_`)) {
    const rest = name.slice(`exponential_`.length)
    const u = rest.indexOf(`_`)
    return u > 0 ? { port: `exponential`, op: `${rest.slice(0, u)}.${rest.slice(u + 1)}` } : null
  }
  const u = name.indexOf(`_`)
  const cap = u > 0 ? name.slice(0, u) : ``
  return own(CAPABILITY_PORT_KINDS, cap) && cap !== `http` ? { port: cap, op: name.slice(u + 1) } : null
}

/** A format 6 row → its format 7 JSON form: ids mapped, Dec as text, keys the kind lacks dropped. */
function testRow(row: Record<string, unknown>, fields: Record<string, { type: string }>, ids: Record<string, string>, partial: boolean): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(row)) {
    if (k === `id`) {
      if (typeof v === `string` && own(ids, v)) out.id = ids[v]
      continue
    }
    if (!own(fields, k) || (fields[k] as Record<string, unknown>).computed !== undefined) continue
    out[k] = mapIds(jsonForm(fields[k].type, v), ids)
  }
  if (!partial && out.id === undefined && typeof row.id === `string`) out.id = testRecordId(row.id)
  return out
}

/** Every string equal to a given format 6 id → its format 7 id. */
function mapIds(v: unknown, ids: Record<string, string>): unknown {
  if (typeof v === `string`) return own(ids, v) ? ids[v] : v
  if (Array.isArray(v)) return v.map((x) => mapIds(x, ids))
  if (isObject(v)) return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, mapIds(x, ids)]))
  return v
}

/** Format 6 action tests → format 7 `tests` ({name, given: {state}, run, expect}); expression and query tests stay issues. */
function convertTests(ctx: Ctx, tests: unknown[], pkg: Record<string, unknown>, records: Record<string, unknown>, actions: Record<string, Action7>, queryTests: unknown[]): unknown[] {
  const out: unknown[] = []
  const actions6 = isObject(pkg.actions) ? pkg.actions : {}
  const fieldsOf = (kind7: string) => ((records[kind7] as { fields?: Record<string, { type: string }> } | undefined)?.fields ?? {})
  tests.forEach((raw, i) => {
    const at = `/tests/${i}`
    const t = isObject(raw) ? raw : {}
    if (t.expr !== undefined || t.query !== undefined) {
      // An expression or query test checks the format 6 UI side (queries, computed fields, policies): kept as is, kinds renamed.
      const kept = rewriteUi(ctx, t) as Record<string, unknown>
      if (isObject(kept.records)) kept.records = Object.fromEntries(Object.entries(kept.records).map(([k, v]) => [own(ctx.kinds, k) ? ctx.kinds[k] : k, v]))
      queryTests.push(kept)
      return warn(ctx, at, `queryTest`)
    }
    const run = isObject(t.action) ? t.action : null
    const name = run && typeof run.name === `string` ? run.name : ``
    if (!run || !own(actions, name)) return issue(ctx, at, `test`)
    if (t.as !== undefined || t.role !== undefined) return issue(ctx, at, `testAccess`)
    // Port answers: each `results.<name>` is the answer of the call step that names it, in step order.
    const inputs: Record<string, unknown>[] = []
    if (run.results !== undefined) {
      const steps6 = isObject(actions6[name]) && Array.isArray((actions6[name] as Record<string, unknown>).steps) ? ((actions6[name] as Record<string, unknown>).steps as unknown[]) : []
      const results = isObject(run.results) ? run.results : {}
      for (const s of steps6) {
        if (!isObject(s) || typeof s.call !== `string` || typeof s.result !== `string` || !own(results, s.result)) continue
        const port = portOf(s.call)
        if (!port) return issue(ctx, `${at}/action/results/${escape(s.result)}`, `testPortResult`)
        inputs.push({ ...port, result: results[s.result] })
      }
      if (inputs.length !== Object.keys(results).length) return issue(ctx, `${at}/action/results`, `testPortResult`)
    }
    // Given: the seeded rows and the surface rows the action reads, ids mapped.
    const ids: Record<string, string> = {}
    const state: Record<string, Record<string, unknown>[]> = {}
    const seed = isObject(t.records) ? t.records : {}
    for (const rows of Object.values(seed)) if (Array.isArray(rows)) for (const r of rows) if (isObject(r) && typeof r.id === `string`) ids[r.id] = testRecordId(r.id)
    const data = isObject(run.data) ? run.data : {}
    for (const [kind, rows] of Object.entries(seed)) {
      if (!own(ctx.kinds, kind) || !Array.isArray(rows)) return issue(ctx, `${at}/records/${escape(kind)}`, `test`)
      const kind7 = ctx.kinds[kind]
      const policy = (records[kind7] as { policy?: unknown }).policy
      const authorOnly = isObject(policy) && policy.read === `author`
      rows.forEach((r, j) => {
        // A row the test's member could not read (format 6 filtered it by the kind's read policy) is not in the state.
        if (!isObject(r) || (authorOnly && typeof r.author === `string` && r.author !== TEST_AS)) return
        const row = testRow(r, fieldsOf(kind7), ids, false)
        if (row.id === undefined) row.id = testRecordId(`${kind}/${j}`)
        ;(state[kind7] ??= []).push(row)
      })
    }
    for (const [p, v] of Object.entries(data)) {
      const q = ctx.surface[p]
      const rows = isObject(v) && Array.isArray(v.rows) ? v.rows : null
      if (!q || !rows || Object.keys(v as object).length !== 1) return issue(ctx, `${at}/action/data/${escape(p)}`, `testSurface`)
      const kind7 = ctx.kinds[q.kind]
      rows.forEach((r, j) => {
        if (!isObject(r)) return
        const row = testRow(r, fieldsOf(kind7), ids, true)
        // A surface row is a view of a seeded record: one with its id, or the first whose fields it all equals.
        const seeded = state[kind7] ?? []
        if (row.id !== undefined ? seeded.some((x) => x.id === row.id) : seeded.some((x) => Object.entries(row).every(([k, v]) => own(x, k) && canonicalJson(x[k]) === canonicalJson(v)))) return
        if (row.id === undefined) row.id = testRecordId(typeof r.id === `string` ? r.id : `${p}/${j}`)
        ;(state[kind7] ??= []).push(row)
      })
    }
    if (ctx.issues.some((x) => x.path.startsWith(`${at}/`) || x.path === at)) return
    for (const rows of Object.values(state)) rows.sort((a, b) => ((a.id as string) < (b.id as string) ? -1 : (a.id as string) > (b.id as string) ? 1 : 0))
    // Run: the action with its params (and the inputs the host passes).
    const now = typeof t.now === `string` ? t.now : TEST_NOW
    const params = isObject(run.params) ? run.params : {}
    const args: Record<string, unknown> = {}
    for (const p of actions[name].params) {
      const base = p.name.replace(/^_/, ``)
      if (own(ACTION_INPUTS, base) && !own(params, p.name) && (p.name === base || p.name === `_${base}`) && ACTION_INPUTS[base] === p.type) args[p.name] = base === `now` ? now : base === `today` ? now.slice(0, 10) : TEST_AS
      else if (p.name === CLEARED_INPUT.name && p.type === CLEARED_INPUT.type) {
        const emptied = actions[name].params.filter((x) => x.type.endsWith(`?`) && params[x.name] === ``).map((x) => x.name)
        if (emptied.length) args[p.name] = emptied
      } else if (own(params, p.name) && params[p.name] === `` && p.type.endsWith(`?`)) args[p.name] = null
      else if (own(params, p.name)) args[p.name] = mapIds(jsonForm(p.type, params[p.name]), ids)
    }
    // Expect: an error = the require that raised it; records and effects match as format 6 did, per kind as multisets.
    const e = isObject(t.expect) ? t.expect : {}
    const expect: Record<string, unknown> = {}
    if (typeof e.error === `string`) {
      const steps6 = isObject(actions6[name]) && Array.isArray((actions6[name] as Record<string, unknown>).steps) ? ((actions6[name] as Record<string, unknown>).steps as unknown[]) : []
      if (!steps6.some((s) => isObject(s) && s.message === e.error)) return issue(ctx, `${at}/expect/error`, `testError`)
      Object.assign(expect, { outcome: `rolledBack`, code: `require`, message: e.error })
    } else {
      expect.outcome = `committed`
      if (isObject(e.records)) {
        const recs: Record<string, unknown[]> = {}
        for (const [kind, rows] of Object.entries(e.records)) {
          if (!own(ctx.kinds, kind) || !Array.isArray(rows)) return issue(ctx, `${at}/expect/records/${escape(kind)}`, `test`)
          const kind7 = ctx.kinds[kind]
          recs[kind7] = rows.map((r) => (isObject(r) ? testRow(r, fieldsOf(kind7), ids, true) : r))
        }
        expect.records = recs
      }
      const effects: unknown[] = []
      if (Array.isArray(e.sets)) for (const s of e.sets) if (isObject(s)) effects.push({ port: `ui`, op: `setSurface`, args: { path: s.path, value: mapIds(s.value, ids) } })
      if (Array.isArray(e.calls))
        for (const c of e.calls)
          if (isObject(c)) {
            const op = typeof c.name === `string` ? UI_CALLS[c.name] : `toast`
            if (!op) return issue(ctx, `${at}/expect/calls`, `testError`)
            effects.push({ port: `ui`, op, args: mapIds(c.args ?? {}, ids) })
          }
      if (effects.length) expect.effects = effects
      if (Array.isArray(e.calls) && !e.calls.length) warn(ctx, `${at}/expect/calls`, `testNoCalls`)
    }
    if (ctx.issues.some((x) => x.path.startsWith(`${at}/`))) return
    out.push({ name: typeof t.name === `string` ? t.name : `test ${i}`, given: { state, ...(inputs.length ? { inputs: inputs.map((x) => ({ ...x, result: mapIds(x.result, ids) })) } : {}) }, run: { action: name, args, origin: `gesture`, now, rand: `0`.repeat(64), device: `test` }, expect })
  })
  return out
}

/** #VAPP-316: a bundled catalog's format 6 id that has a format 7 name. */
const CATALOG_URL = /^https:\/\/ui\.exponential\.at\/catalogs\/packages\/([a-z][a-z0-9-]{0,63})\/v(0|[1-9][0-9]*)$/

const HANDLED = new Set([
  `formatVersion`,
  `id`,
  `name`,
  `version`,
  `catalogId`,
  `templates`,
  `functions`,
  `sources`,
  `theme`,
  `icon`,
  `description`,
  `records`,
  `tools`,
  `extensions`,
  `catalogs`,
  `exposes`,
  `upstreams`,
  `queries`,
  `migrations`,
  `actions`,
  `tests`,
  `screens`,
  `share`,
  `capabilities`,
])

// ---- typed rewrites (VAPP-324) ----
// Format 6 values were loose (a date was a string, an enum a string), engine 1
// types them. After an action (or a computed field) is converted, its CEL is
// rewritten where the format 7 types make the format 6 meaning certain and
// the expression could only fail the checker as written (`celTyped`):
// an operand of a string `+` that is a Date, DateTime or enum (or an Int,
// Dec, Bool beside a Text operand) → `text(x)`; a Text literal compared with
// an enum → its bare name; a Text operand compared with a Date or DateTime →
// `text(date)`; in a slot that expects an enum (a field of that type) a Text
// literal value → the bare name, in a Text slot (a Text field, a toast) a
// Date, DateTime, enum, Int, Dec or Bool value → `text(x)`; `round(x)` →
// `round(x, 0)`. Operands are names or `name.field` chains; a type is the
// param's, the input's or the field's (a chain on a loop variable: the
// field's type when every kind with that field agrees).

type Tok = { t: `str` | `num` | `id` | `op`; s: number; e: number; text: string }

const OPS2 = [`==`, `!=`, `<=`, `>=`, `&&`, `||`, `??`]

function tokenize(src: string): Tok[] {
  const out: Tok[] = []
  let i = 0
  while (i < src.length) {
    const c = src[i]
    if (c === ` ` || c === `\t` || c === `\n` || c === `\r`) {
      i++
      continue
    }
    let j = i + 1
    let t: Tok[`t`] = `op`
    if (c === `"` || c === `'`) {
      while (j < src.length && src[j] !== c) j += src[j] === `\\` ? 2 : 1
      j = Math.min(j + 1, src.length)
      t = `str`
    } else if (/[0-9]/.test(c)) {
      while (j < src.length && /[0-9A-Za-z_.]/.test(src[j]) && !(src[j] === `.` && !/[0-9]/.test(src[j + 1] ?? ``))) j++
      t = `num`
    } else if (/[A-Za-z_]/.test(c)) {
      while (j < src.length && /[A-Za-z0-9_]/.test(src[j])) j++
      t = `id`
    } else if (OPS2.includes(src.slice(i, i + 2))) j = i + 2
    out.push({ t, s: i, e: j, text: src.slice(i, j) })
    i = j
  }
  return out
}

const KEYWORDS = [`in`, `true`, `false`, `null`]

// ---- index guards (VAPP-360) ----
// Format 6 read a list index past either end as null, and a field of that
// null as null; engine 1 refuses both (`index`, `null`), which rolls the
// action back. A converted `L[i].f` says it: `(size(L) > i ? L[i].f : null)`.

const LIST_CALLS = [`filter`, `map`, `sortBy`, `split`, `distinct`]
const MACROS = [`all`, `exists`, `exists_one`, `filter`, `fold`, `groupBy`, `map`, `sortBy`]
/** `list` (its tokens joined) is known to be longer than `index`. */
type SizeFact = { list: string; index: number }

/** `src` with every list index that may be past the end guarded; one its
 *  author already guarded (`size(L) > n ? … L[n] … : …`) stays as it is. */
export function guardIndexes(src: string): string {
  const toks = tokenize(src)
  if (!toks.some((t, i) => t.text === `[` && i > 0)) return src
  const text = (i: number) => (toks[i]?.t === `str` ? `` : (toks[i]?.text ?? ``))
  const joined = (a: number, b: number) => toks.slice(a, b).map((t) => t.text).join(` `)
  const gap = (i: number) => (i > 0 ? src.slice(toks[i - 1].e, toks[i].s) : src.slice(0, toks[i].s))
  const close = (a: number): number => {
    let depth = 0
    for (let k = a; k < toks.length; k++) {
      const x = text(k)
      if (x === `(` || x === `[` || x === `{`) depth++
      else if (x === `)` || x === `]` || x === `}`) {
        depth--
        if (depth === 0) return k
      }
    }
    return toks.length
  }
  /** The tokens in [a, b) outside brackets with one of these texts. */
  const tops = (a: number, b: number, ...what: string[]): number[] => {
    const out: number[] = []
    for (let k = a; k < b; k++) {
      const x = text(k)
      if (what.includes(x)) out.push(k)
      if (x === `(` || x === `[` || x === `{`) k = close(k)
    }
    return out
  }
  const factsOf = (a: number, b: number): SizeFact[] => {
    if (tops(a, b, `||`).length) return []
    const cuts = [a - 1, ...tops(a, b, `&&`), b]
    return cuts.slice(1).flatMap((end, i) => {
      const at = cuts[i] + 1
      const c = at + 1 < end && text(at) === `size` && text(at + 1) === `(` ? close(at + 1) : -1
      return c > 0 && end === c + 3 && text(c + 1) === `>` && /^\d+$/.test(text(c + 2)) ? [{ list: joined(at + 2, c), index: Number(text(c + 2)) }] : []
    })
  }
  /** [a, b) with its guards, without the space before it. */
  const emit = (a: number, b: number, facts: SizeFact[]): string => {
    if (a >= b) return ``
    const comma = tops(a, b, `,`)[0]
    if (comma !== undefined) return `${emit(a, comma, facts)}${gap(comma)},${comma + 1 < b ? gap(comma + 1) : ``}${emit(comma + 1, b, facts)}`
    const q = tops(a, b, `?`)[0]
    if (q !== undefined) {
      const from = (tops(a, q, `:`).pop() ?? a - 1) + 1
      let nested = 0
      const colon = tops(q + 1, b, `?`, `:`).find((k) => (text(k) === `?` ? (nested++, false) : nested-- === 0))
      if (colon !== undefined && colon + 1 < b && q + 1 < colon) {
        const then = emit(q + 1, colon, [...facts, ...factsOf(from, q)])
        return `${emit(a, q, facts)}${gap(q)}?${gap(q + 1)}${then}${gap(colon)}:${gap(colon + 1)}${emit(colon + 1, b, facts)}`
      }
    }
    let out = ``
    for (let k = a; k < b; ) {
      if (k > a) out += gap(k)
      const primary = toks[k].t === `str` || (toks[k].t === `id` && !KEYWORDS.includes(toks[k].text)) || text(k) === `(` || text(k) === `[`
      if (!primary) {
        out += toks[k++].text
        continue
      }
      const [chain, next] = chainAt(k, b, facts)
      out += chain
      k = next
    }
    return out
  }
  const group = (open: number, facts: SizeFact[]): string => {
    const c = Math.min(close(open), toks.length - 1)
    return open + 1 < c ? `${toks[open].text}${gap(open + 1)}${emit(open + 1, c, facts)}${gap(c)}${toks[c].text}` : `${toks[open].text}${gap(c)}${toks[c].text}`
  }
  const call = (name: number, facts: SizeFact[]): string => {
    // A macro's variable hides what was known about a list of that name.
    const own1 = MACROS.includes(toks[name].text) ? facts.filter((f) => !f.list.split(` `).includes(text(name + 2))) : facts
    return `${toks[name].text}${gap(name + 1)}${group(name + 1, own1)}`
  }
  /** The operand starting at `start` with everything read off it, and the token after it. */
  const chainAt = (start: number, b: number, facts: SizeFact[]): [string, number] => {
    let out: string
    let k: number
    let isList = false
    if (toks[start].t === `id` && text(start + 1) === `(`) {
      out = call(start, facts)
      k = close(start + 1) + 1
      isList = LIST_CALLS.includes(toks[start].text) || (toks[start].text === `orElse` && text(k - 2) === `]` && text(k - 3) === `[`)
    } else if (toks[start].t !== `str` && toks[start].t !== `id`) {
      out = group(start, facts)
      k = close(start) + 1
      isList = text(start) === `[`
    } else {
      out = toks[start].text
      k = start + 1
      isList = out.startsWith(`_d_`)
    }
    while (k < b) {
      if (text(k) === `.` && toks[k + 1]?.t === `id`) {
        if (text(k + 2) === `(`) {
          out += `${gap(k)}.${gap(k + 1)}${call(k + 1, facts)}`
          isList = LIST_CALLS.includes(toks[k + 1].text)
          k = close(k + 2) + 1
        } else {
          out += `${gap(k)}.${gap(k + 1)}${toks[k + 1].text}`
          isList = false
          k += 2
        }
        continue
      }
      if (text(k) !== `[`) break
      const c = close(k)
      const index = group(k, facts)
      const literal = c === k + 2 && /^\d+$/.test(text(k + 1)) ? Number(text(k + 1)) : null
      let end = c + 1
      let fields = ``
      while (text(end) === `.` && toks[end + 1]?.t === `id` && text(end + 2) !== `(`) {
        fields += `.${toks[end + 1].text}`
        end += 2
      }
      const list = joined(start, k)
      if (toks[k + 1]?.t === `str` || c >= b || (literal !== null && facts.some((f) => f.list === list && f.index >= literal))) {
        out += `${gap(k)}${index}${end > c + 1 ? src.slice(toks[c].e, toks[end - 1].e) : ``}`
      } else {
        const of = isList ? out : `orElse(${out}, [])`
        const i = index.slice(1, -1).trim()
        out = `(${literal !== null ? `size(${of}) > ${i}` : `(${i}) >= 0 && size(${of}) > (${i})`} ? ${of}[${i}]${fields} : null)`
      }
      isList = false
      k = end
    }
    return [out, k]
  }
  return `${gap(0)}${emit(0, toks.length, [])}${src.slice(toks[toks.length - 1].e)}`
}

// ---- left-out values of a patch (VAPP-360) ----

/** The host-filled param naming the optional params a screen passed as ""
 *  (express-host.json): what tells an emptied field from one left out. */
export const CLEARED_INPUT = { name: `_cleared`, type: `List<Text>?` } as const

/** Format 6's patch rule (VAPP-206) for a converted action's `update`s: an
 *  expression that is null leaves the stored value, an optional param passed
 *  as "" clears it, a literal null clears it. */
function keepStored(ctx: Ctx, at: string, a: Action7) {
  const optional = new Set(a.params.filter((p) => p.type.endsWith(`?`)).map((p) => p.name))
  let kept = false
  let cleared = false
  const keep = (expr: string, stored: string): string => {
    const toks = tokenize(expr)
    if (toks.length === 1 && optional.has(toks[0].text)) {
      cleared = kept = true
      return `"${toks[0].text}" in orElse(${CLEARED_INPUT.name}, []) ? ${toks[0].text} : orElse(${toks[0].text}, ${stored})`
    }
    if (toks.length < 2 || !toks.some((t) => t.t !== `str` && (optional.has(t.text) || [`null`, `.`, `[`, `coalesce`].includes(t.text)))) return expr
    kept = true
    return `orElse(${expr}, ${stored})`
  }
  const walk = (steps: Step[]) => {
    for (const s of steps) {
      if (s.op === `update` && isObject(s.fields)) s.fields = Object.fromEntries(Object.entries(s.fields).map(([f, v]) => [f, typeof v === `string` ? keep(v, `${String(s.target)}.${f}`) : v]))
      for (const key of [`steps`, `then`, `else`]) if (Array.isArray(s[key])) walk(s[key] as Step[])
    }
  }
  walk(a.steps)
  if (cleared) a.params.push({ ...CLEARED_INPUT })
  if (kept) warn(ctx, at, `keepStored`)
}

const HIGH = [`+`, `-`, `*`, `/`, `%`]
const MUL = [`*`, `/`, `%`]
const CMP = [`==`, `!=`, `<`, `<=`, `>`, `>=`]
const base7 = (t: string) => t.replace(/\?$/, ``)
const enumValues = (t: string): string[] | null => (/^enum\(.*\)$/.test(t) ? t.slice(5, -1).split(`,`).map((v) => v.trim()) : null)
const isTextual = (t: string | null) => t !== null && (t === `Date` || t === `DateTime` || enumValues(t) !== null)
const isScalar = (t: string | null) => t === `Int` || t === `Dec` || t === `Bool`
/** A Text literal's value when it has no escapes. */
const litValue = (tok: Tok): string | null => (tok.t === `str` && !tok.text.slice(1, -1).includes(`\\`) ? tok.text.slice(1, -1) : null)

interface TypeEnv {
  vars: Record<string, string>
  /** Fields per format 7 kind (type strings). */
  kinds: Record<string, Record<string, string>>
}

function chainType(env: TypeEnv, toks: Tok[], a: number, b: number): string | null {
  if (a === b) return own(env.vars, toks[a].text) ? base7(env.vars[toks[a].text]) : null
  if (b !== a + 2) return null
  const head = toks[a].text
  const field = toks[b].text
  if (own(env.vars, head)) {
    const m = /^(?:Ref<)?([A-Za-z_][A-Za-z0-9_]*)>?\??$/.exec(env.vars[head])
    const f = m && own(env.kinds, m[1]) ? env.kinds[m[1]][field] : undefined
    return f !== undefined ? base7(f) : null
  }
  const seen = new Set<string>()
  for (const fields of Object.values(env.kinds)) if (own(fields, field)) seen.add(base7(fields[field]))
  return seen.size === 1 ? [...seen][0] : null
}

/** The simple operand starting at `i` (a literal, or a name chain that is not called or indexed): its last token, else -1. */
function operandEnd(toks: Tok[], i: number): number {
  const tok = toks[i]
  if (tok.t === `str`) return i
  if (tok.t !== `id` || KEYWORDS.includes(tok.text) || toks[i - 1]?.text === `.`) return -1
  let j = i
  while (toks[j + 1]?.text === `.` && toks[j + 2]?.t === `id`) j += 2
  const n = toks[j + 1]?.text
  return n === `(` || n === `[` || n === `.` ? -1 : j
}

/** The simple operand ending at `j`: its first token, else -1. */
function operandStart(toks: Tok[], j: number): number {
  if (j < 0) return -1
  if (toks[j].t === `str`) return toks[j - 1]?.text === `.` ? -1 : j
  if (toks[j].t !== `id`) return -1
  let i = j
  while (toks[i - 1]?.text === `.` && toks[i - 2]?.t === `id`) i -= 2
  return toks[i - 1]?.text === `.` || operandEnd(toks, i) !== j ? -1 : i
}

function operandType(env: TypeEnv, toks: Tok[], a: number, b: number): string | null {
  return toks[a].t === `str` ? `Text` : chainType(env, toks, a, b)
}

/** `src` with the typed rewrites for a slot expecting `expected` (null = any); `notes` gets `old → new` per rewrite. */
export function typeFix(src: string, env: TypeEnv, expected: string | null, notes: string[]): string {
  const toks = tokenize(src)
  const pre: string[] = toks.map(() => ``)
  const post: string[] = toks.map(() => ``)
  const repl: (string | null)[] = toks.map(() => null)
  const span = (a: number, b: number) => src.slice(toks[a].s, toks[b].e)
  const wrap = (a: number, b: number, fn: string) => {
    if (pre[a].endsWith(`(`) && post[b].startsWith(`)`)) return
    pre[a] = `${fn}(${pre[a]}`
    post[b] = `${post[b]})`
    notes.push(`${span(a, b)} → ${fn}(${span(a, b)})`)
  }
  const name = (i: number, v: string) => {
    if (repl[i] !== null) return
    repl[i] = v
    notes.push(`${toks[i].text} → ${v}`)
  }
  // A bare name that a variable shadows would read the variable: such a literal stays.
  const enumName = (t: string | null, tok: Tok): string | null => {
    const vals = t ? enumValues(t) : null
    const v = litValue(tok)
    return vals && v !== null && vals.includes(v) && IDENT.test(v) && !own(env.vars, v) ? v : null
  }
  for (let i = 0; i < toks.length; i++) {
    const tok = toks[i]
    if (tok.t === `id` && tok.text === `round` && toks[i - 1]?.text !== `.` && toks[i + 1]?.text === `(`) {
      let depth = 0
      let commas = 0
      let k = i + 1
      for (; k < toks.length; k++) {
        const x = toks[k].text
        if (x === `(` || x === `[` || x === `{`) depth++
        else if (x === `)` || x === `]` || x === `}`) {
          depth--
          if (depth === 0) break
        } else if (x === `,` && depth === 1) commas++
      }
      if (k < toks.length && commas === 0 && k > i + 2) {
        pre[k] = `, 0${pre[k]}`
        notes.push(`round(…) → round(…, 0)`)
      }
    }
    const j = operandEnd(toks, i)
    if (j < 0) continue
    const ty = operandType(env, toks, i, j)
    const p = toks[i - 1]?.text ?? ``
    const n = toks[j + 1]?.text ?? ``
    // A string `+`.
    const plusLeft = p === `+` && !MUL.includes(n)
    const plusRight = n === `+` && !MUL.includes(p) && p !== `-` && p !== `!` && p !== `+`
    if (tok.t === `id` && (plusLeft || plusRight)) {
      if (isTextual(ty)) wrap(i, j, `text`)
      else if (isScalar(ty)) {
        let partner: string | null = null
        if (plusLeft) {
          const a = operandStart(toks, i - 2)
          if (a >= 0) partner = operandType(env, toks, a, i - 2)
        }
        if (partner !== `Text` && plusRight) {
          const b = j + 2 < toks.length ? operandEnd(toks, j + 2) : -1
          if (b >= 0 && !MUL.includes(toks[b + 1]?.text ?? ``)) partner = operandType(env, toks, j + 2, b)
        }
        if (partner === `Text`) wrap(i, j, `text`)
      }
    }
    // A comparison.
    if (CMP.includes(n) && !HIGH.includes(p) && p !== `!` && p !== `.`) {
      const r = j + 2
      const rEnd = r < toks.length ? operandEnd(toks, r) : -1
      const after = rEnd >= 0 ? (toks[rEnd + 1]?.text ?? ``) : ``
      if (rEnd >= 0 && !HIGH.includes(after) && after !== `.` && after !== `(` && after !== `[`) {
        const rt = operandType(env, toks, r, rEnd)
        const ln = toks[i].t === `str` ? enumName(rt, toks[i]) : null
        const rn = toks[r].t === `str` ? enumName(ty, toks[r]) : null
        if (ln !== null) name(i, ln)
        else if (rn !== null) name(r, rn)
        else if (ty === `Text` && (rt === `Date` || rt === `DateTime`) && toks[r].t === `id`) wrap(r, rEnd, `text`)
        else if (rt === `Text` && (ty === `Date` || ty === `DateTime`) && tok.t === `id`) wrap(i, j, `text`)
      }
    }
    i = j
  }
  // The slot's value positions.
  const want = expected === null ? null : base7(expected)
  if (want !== null && toks.length) {
    const close = (a: number): number => {
      let depth = 0
      for (let k = a; k < toks.length; k++) {
        const x = toks[k].text
        if (x === `(` || x === `[` || x === `{`) depth++
        else if (x === `)` || x === `]` || x === `}`) {
          depth--
          if (depth === 0) return k
        }
      }
      return -1
    }
    const top = (a: number, b: number, what: string, from = a): number => {
      let depth = 0
      for (let k = from; k < b; k++) {
        const x = toks[k].text
        if (x === `(` || x === `[` || x === `{`) depth++
        else if (x === `)` || x === `]` || x === `}`) depth--
        else if (depth === 0 && x === what) return k
      }
      return -1
    }
    const value = (a: number, b: number) => {
      if (a >= b) return
      if (toks[a].text === `(` && close(a) === b - 1) return value(a + 1, b - 1)
      const q = top(a, b, `?`)
      if (q >= 0) {
        let depth = 0
        let nested = 0
        for (let k = q + 1; k < b; k++) {
          const x = toks[k].text
          if (x === `(` || x === `[` || x === `{`) depth++
          else if (x === `)` || x === `]` || x === `}`) depth--
          else if (depth === 0 && x === `?`) nested++
          else if (depth === 0 && x === `:`) {
            if (nested === 0) {
              value(q + 1, k)
              value(k + 1, b)
              return
            }
            nested--
          }
        }
        return
      }
      if (toks[a].text === `orElse` && toks[a + 1]?.text === `(` && close(a + 1) === b - 1) {
        const c = top(a + 2, b - 1, `,`)
        if (c >= 0 && top(a + 2, b - 1, `,`, c + 1) < 0) {
          const before = notes.length
          value(a + 2, c)
          value(c + 1, b - 1)
          // A bare enum name needs the expected type, which `orElse`'s arguments never get: `orElse(x, d)` → `(x ?? d)`.
          if (notes.length > before && enumValues(want) !== null) {
            repl[a] = ``
            repl[c] = ` ??`
            notes.push(`orElse(…) → (… ?? …)`)
          }
        }
        return
      }
      if (operandEnd(toks, a) !== b - 1) return
      const ty = operandType(env, toks, a, b - 1)
      const en = toks[a].t === `str` ? enumName(want, toks[a]) : null
      if (en !== null) name(a, en)
      else if (want === `Text` && toks[a].t === `id` && (isTextual(ty) || isScalar(ty))) wrap(a, b - 1, `text`)
      else if (want === `Text` && a === b - 1 && own(env.vars, toks[a].text) && /^Ref<[^>]*>$/.test(env.vars[toks[a].text])) {
        // A record id kept in a Text field: the Ref's own.
        post[a] = `.id${post[a]}`
        notes.push(`${toks[a].text} → ${toks[a].text}.id`)
      }
    }
    value(0, toks.length)
  }
  if (!pre.some(Boolean) && !post.some(Boolean) && !repl.some((x) => x !== null)) return src
  let out = ``
  let last = 0
  toks.forEach((tok, k) => {
    out += src.slice(last, tok.s) + pre[k] + (repl[k] ?? tok.text) + post[k]
    last = tok.e
  })
  return out + src.slice(last)
}

/** #VAPP-328: a Text param (a format 6 string without a format) that an
 *  insert or update writes into a Date or DateTime field, as the whole value
 *  or a `?:` branch, takes that field's type (its `?` kept): engine 1 has no
 *  Text -> Date. Its empty-string checks (`x == ''`, `x != ''`) become null
 *  checks: a host passes an empty optional Date as null (express-host.json
 *  `hostArgs`). `paramRetyped`, detail `x: Text? → Date?`. */
function retypeDateParams(ctx: Ctx, at: string, a: Action7, kinds: Record<string, Record<string, string>>) {
  const param = (name: string) => a.params.find((p) => p.name === name && (p.type === `Text` || p.type === `Text?`))
  const retyped = new Map<string, string>()
  const kindOfTarget = (t: unknown) => {
    const p = typeof t === `string` ? a.params.find((x) => x.name === t) : undefined
    const m = p && /^Ref<([A-Za-z_][A-Za-z0-9_]*)>\??$/.exec(p.type)
    return m ? m[1] : null
  }
  const visit = (steps: Step[]) => {
    for (const s of steps) {
      const kind = s.op === `insert` && typeof s.kind === `string` ? s.kind : s.op === `update` ? kindOfTarget(s.target) : null
      if (kind && own(kinds, kind) && isObject(s.fields))
        for (const [field, v] of Object.entries(s.fields)) {
          const want = (kinds[kind][field] ?? ``).replace(/\?$/, ``)
          if ((want !== `Date` && want !== `DateTime`) || typeof v !== `string`) continue
          const m = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*$/.exec(v) ?? /\?\s*([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([A-Za-z_][A-Za-z0-9_]*)\s*$/.exec(v)
          for (const name of m ? m.slice(1).filter(Boolean) : []) {
            const p = param(name)
            if (p && !retyped.has(name)) retyped.set(name, `${p.type} → ${want}${p.type.endsWith(`?`) ? `?` : ``}`)
          }
        }
      for (const key of [`steps`, `then`, `else`]) if (Array.isArray(s[key])) visit(s[key] as Step[])
    }
  }
  visit(a.steps)
  if (!retyped.size) return
  for (const p of a.params) if (retyped.has(p.name)) p.type = retyped.get(p.name)!.split(` → `)[1]
  const names = [...retyped.keys()].join(`|`)
  const empty = new RegExp(`\\b(${names})\\s*(==|!=)\\s*(''|"")|(''|"")\\s*(==|!=)\\s*\\b(${names})\\b`, `g`)
  const fixText = (v: unknown) => (typeof v === `string` ? v.replace(empty, (_m, a1, op1, _e1, _e2, op2, a2) => (a1 ? `${a1} ${op1} null` : `null ${op2} ${a2}`)) : v)
  const walk = (steps: Step[]) => {
    for (const s of steps) {
      for (const key of [`expr`, `cond`, `in`]) if (typeof s[key] === `string`) s[key] = fixText(s[key])
      for (const key of [`fields`, `args`]) if (isObject(s[key])) for (const [k, v] of Object.entries(s[key] as Record<string, unknown>)) (s[key] as Record<string, unknown>)[k] = fixText(v)
      if (isObject(s.query) && typeof s.query.where === `string`) s.query.where = fixText(s.query.where)
      for (const key of [`steps`, `then`, `else`]) if (Array.isArray(s[key])) walk(s[key] as Step[])
    }
  }
  walk(a.steps)
  warn(ctx, at, `paramRetyped`, [...retyped].map(([n, d]) => `${n}: ${d}`).join(`, `))
}

/** The typed rewrites over a converted action's steps (`celTyped` at `at`). */
function typeFixAction(ctx: Ctx, at: string, a: Action7, kinds: Record<string, Record<string, string>>) {
  retypeDateParams(ctx, at, a, kinds)
  const notes: string[] = []
  const vars: Record<string, string> = {}
  for (const p of a.params) vars[p.name] = p.type
  const lists: Record<string, string> = {}
  const fix = (v: unknown, expected: string | null): unknown => (typeof v === `string` ? typeFix(v, { vars, kinds }, expected, notes) : v)
  const kindOf = (name: unknown): string | null => {
    if (typeof name !== `string` || !own(vars, name)) return null
    const m = /^(?:Ref<)?([A-Za-z_][A-Za-z0-9_]*)>?\??$/.exec(vars[name])
    return m && own(kinds, m[1]) ? m[1] : null
  }
  const fields = (s: Step, kind: string | null) => {
    if (!isObject(s.fields)) return
    for (const [k, v] of Object.entries(s.fields)) s.fields[k] = fix(v, kind !== null && own(kinds[kind], k) ? kinds[kind][k] : null)
  }
  const walk = (steps: Step[]) => {
    for (const s of steps) {
      if (s.op === `require`) s.expr = fix(s.expr, `Bool`)
      else if (s.op === `insert`) fields(s, typeof s.kind === `string` && own(kinds, s.kind) ? s.kind : null)
      else if (s.op === `update`) fields(s, kindOf(s.target))
      else if (s.op === `let`) {
        if (isObject(s.query) && typeof s.query.kind === `string` && typeof s.name === `string`) lists[s.name] = s.query.kind
        else if (s.expr !== undefined) s.expr = fix(s.expr, null)
      } else if (s.op === `port` && isObject(s.args)) {
        const textArgs = s.port === `ui` ? [`message`, `screen`] : []
        for (const [k, v] of Object.entries(s.args)) s.args[k] = fix(v, textArgs.includes(k) ? `Text` : null)
      } else if (s.op === `if`) s.cond = fix(s.cond, `Bool`)
      else if (s.op === `for` && typeof s.var === `string` && typeof s.in === `string` && own(lists, s.in)) vars[s.var] = lists[s.in]
      for (const key of [`steps`, `then`, `else`]) if (Array.isArray(s[key])) walk(s[key] as Step[])
    }
  }
  walk(a.steps)
  if (notes.length) warn(ctx, at, `celTyped`, notes.join(`, `))
}


/** #VAPP-328: a kind's format 6 `transitions` ({field, from, initial?, who?},
 *  record-transitions.json) -> the invariant `<Kind>.<field>_transition`
 *  {transition: {field, edges: [[from, to]] in key order}} on an enum field
 *  holding every state. Engine 1 starts a record at the field's default: with
 *  a default, format 6's initial states (`initial`, else the from-states no
 *  edge enters, else every from-state) must be exactly it, else the issue
 *  `transitions` (`initial`). What engine 1 has no form for and the records
 *  service keeps enforcing from the format 6 kind until the cutover (initial
 *  states without a default, `who`) = the warning `transitionsKept` (detail:
 *  those keys). Any other shape = the issue `transitions`. */
const byCodeUnit = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)

function transitions7(ctx: Ctx, t: unknown, fields: Record<string, Record<string, unknown>>, kind7: string, at: string, invariants: unknown[]) {
  if (!isObject(t) || typeof t.field !== `string` || !isObject(t.from) || Object.keys(t).some((k) => ![`field`, `from`, `initial`, `who`].includes(k))) return issue(ctx, at, `transitions`)
  const f = fields[t.field]
  const states = f && typeof f.type === `string` ? /^enum\((.*)\)\??$/.exec(f.type)?.[1].split(`, `) : undefined
  if (!states) return issue(ctx, at, `transitions`, `field`)
  const from = t.from as Record<string, unknown>
  const edges: [string, string][] = []
  for (const a of Object.keys(from).sort(byCodeUnit)) {
    const next = from[a]
    if (!Array.isArray(next) || !states.includes(a) || next.some((b) => typeof b !== `string` || !states.includes(b))) return issue(ctx, at, `transitions`, `states`)
    for (const b of next as string[]) edges.push([a, b])
  }
  if (t.initial !== undefined && (!Array.isArray(t.initial) || !t.initial.length || t.initial.some((s) => typeof s !== `string` || !states.includes(s)))) return issue(ctx, at, `transitions`, `states`)
  const entered = new Set(edges.map(([, b]) => b))
  const fromStates = Object.keys(from).sort(byCodeUnit)
  const initial = Array.isArray(t.initial) ? [...new Set(t.initial as string[])].sort(byCodeUnit) : fromStates.filter((s) => !entered.has(s)).length ? fromStates.filter((s) => !entered.has(s)) : fromStates
  const kept: string[] = []
  if (typeof f.default === `string`) {
    if (initial.length !== 1 || initial[0] !== f.default) return issue(ctx, at, `transitions`, `initial`)
  } else kept.push(`initial`)
  if (t.who !== undefined) kept.push(`who`)
  invariants.push({ name: `${kind7}.${t.field}_transition`, kind: kind7, transition: { field: t.field, edges } })
  if (kept.length) warn(ctx, at, `transitionsKept`, kept.join(`, `))
}

/** Convert a format 6 package file (`{format: "exponential-app/1", app,
 *  package, records}`) or a bare format 6 package, with the app agent's
 *  `triggers` (agents.triggers, §7.1), to an unsigned format 7 envelope. */
export function convertPackage6(input: { file?: unknown; package?: unknown; triggers?: unknown }): ConvertResult {
  const ctx: Ctx = { issues: [], warnings: [], kinds: {}, fields: {}, ports: {}, portOrder: [], surface: {}, scope: null, lastSurface: [], authorKinds: [], optional: {}, counter: 0, addedFns: [] }
  const file = isObject(input.file) ? input.file : null
  const pkg = isObject(file?.package) ? (file!.package as Record<string, unknown>) : isObject(input.package) ? input.package : {}
  const app = isObject(file?.app) ? (file!.app as Record<string, unknown>) : {}
  if (pkg.formatVersion !== 6) issue(ctx, `/formatVersion`, `formatVersion`, String(pkg.formatVersion))
  for (const key of Object.keys(pkg)) if (!HANDLED.has(key)) issue(ctx, `/${escape(key)}`, `unknownKey`)

  // Records.
  const records6 = isObject(pkg.records) ? pkg.records : {}
  for (const kind of Object.keys(records6)) ctx.kinds[kind] = kindName7(kind)
  const records: Record<string, unknown> = {}
  const invariants: unknown[] = []
  for (const [kind, raw] of Object.entries(records6)) {
    const at = `/records/${escape(kind)}`
    const k = isObject(raw) ? raw : {}
    const kind7 = ctx.kinds[kind]
    const fields = fields7(ctx, isObject(k.schema) ? k.schema : {}, `${at}/schema`, kind7, invariants)
    if (isObject(k.computed)) {
      const row = recordRowType(k) as Record<string, ExprType>
      for (const [name, expr] of Object.entries(k.computed)) {
        const t = exprType7(row[name])
        if (!t || typeof expr !== `string`) {
          issue(ctx, `${at}/computed/${escape(name)}`, `computedType`)
          continue
        }
        fields[name] = { type: t, computed: expr }
      }
    }
    ctx.fields[kind] = Object.keys(fields)
    ctx.optional[kind] = Object.entries(fields).filter(([, f]) => String(f.type).endsWith(`?`)).map(([n]) => n)
    const rec: Record<string, unknown> = { fields }
    for (const key of [`title`, `description`, `policy`]) if (k[key] !== undefined) rec[key] = k[key]
    if (k.transitions !== undefined) transitions7(ctx, k.transitions, fields, kind7, `${at}/transitions`, invariants)
    records[kind7] = rec
  }
  ctx.surface = surfaceQueries(ctx, pkg.templates, pkg.queries)

  // Ports from the capability manifest.
  if (Array.isArray(pkg.capabilities))
    pkg.capabilities.forEach((c, i) => {
      const at = `/capabilities/${i}`
      const id = isObject(c) && typeof c.id === `string` ? c.id : ``
      const cap = id.split(`.`)[0]
      const why = isObject(c) && typeof c.why === `string` ? { why: c.why } : {}
      if (own(CAPABILITY_UNMAPPED, cap) || !own(CAPABILITY_SCOPE_TOOLS, id)) return issue(ctx, at, `unmappedCapability`, id)
      if (cap === `http`) return addPort(ctx, `http`, `net`, NET_OPS, { scope: { origins: isObject(c) && Array.isArray(c.origins) ? c.origins : [] }, ...why })
      addPort(ctx, cap, CAPABILITY_PORT_KINDS[cap], CAPABILITY_SCOPE_TOOLS[id], { scope: {}, ...why })
    })
  // MCP servers: tools, upstreams.
  const functions = Array.isArray(pkg.functions) ? (pkg.functions as unknown[]).filter((f): f is string => typeof f === `string`) : []
  if (isObject(pkg.tools))
    for (const [id, tool] of Object.entries(pkg.tools)) {
      const name = ident(id)
      const ops = functions.filter((f) => f.startsWith(`tools_${id}__`) && !f.endsWith(`*`)).map((f) => f.slice(`tools_${id}__`.length))
      addPort(ctx, name, `mcp`, ops.filter((o) => OP.test(o)), { scope: isObject(tool) && typeof tool.url === `string` ? { url: tool.url } : {} })
    }
  const upstreamOps: Record<string, string[]> = {}
  upstreamTools(pkg.templates, upstreamOps)
  if (Array.isArray(pkg.upstreams))
    for (const u of pkg.upstreams)
      if (typeof u === `string`) {
        const ops = (upstreamOps[u] ?? []).filter((o) => OP.test(o))
        addPort(ctx, ident(u), `mcp`, ops, { scope: { server: u } })
      }
  for (const f of functions)
    if (f.startsWith(`exponential_`) && !f.includes(`*`)) {
      const rest = f.slice(`exponential_`.length)
      const u = rest.indexOf(`_`)
      if (u > 0) addPort(ctx, `exponential`, `exponential`, [`${rest.slice(0, u)}.${rest.slice(u + 1)}`])
    }

  // Actions.
  const actions: Record<string, Action7> = {}
  const actionAt: Record<string, string> = {}
  if (isObject(pkg.actions))
    for (const [name, raw] of Object.entries(pkg.actions)) {
      const at = `/actions/${escape(name)}`
      const a = isObject(raw) ? raw : {}
      const params = params7(ctx, a.params, `${at}/params`)
      const steps = inAction(ctx, at, params, () => convertSteps(ctx, a.steps, `${at}/steps`, params)) ?? []
      actions[name] = { params, uses: usesOf(steps), steps }
      actionAt[name] = at
    }
  const addAction = (base: string, at: string, action: Action7) => {
    let name = ident(base)
    if (own(actions, name)) {
      issue(ctx, at, `nameClash`, name)
      name = `${name}_mcp`
    }
    actions[name] = action
    actionAt[name] = at
  }
  // Exposes → exposed actions; a records read stays a format 6 expose.
  const readExposes: unknown[] = []
  if (Array.isArray(pkg.exposes))
    pkg.exposes.forEach((raw, i) => {
      const at = `/exposes/${i}`
      const e = isObject(raw) ? raw : {}
      const params = params7(ctx, e.input, `${at}/input`)
      let read = false
      const steps = inAction(ctx, at, params, () => {
        const s = runSteps(ctx, e.run, `${at}/run`, params, { input: `` })
        if (s === `read`) read = true
        return s === `read` ? null : s
      })
      if (read) {
        const r = (e.run as Record<string, Record<string, unknown>>).records
        readExposes.push({ ...e, run: { ...(e.run as Record<string, unknown>), records: { ...r, ...(typeof r.kind === `string` && own(ctx.kinds, r.kind) ? { kind: ctx.kinds[r.kind] } : {}) } } })
        return warn(ctx, `${at}/run/records`, `exposeRecords`, String(r.op))
      }
      if (!steps) return
      const expose: Record<string, unknown> = {}
      if (typeof e.description === `string`) expose.description = e.description
      if (e.access === `read` || e.access === `write`) expose.access = e.access
      addAction(typeof e.name === `string` ? e.name : `expose_${i}`, at, { params, uses: usesOf(steps), expose, steps })
    })
  // The app agent's triggers with a `run` → actions with `on`; one without stays the agent's.
  if (Array.isArray(input.triggers))
    input.triggers.forEach((raw, i) => {
      const at = `/triggers/${i}`
      const t = isObject(raw) ? raw : {}
      if (t.run === undefined || t.run === null) return warn(ctx, at, `agentTrigger`)
      const params: Param[] = []
      let on: Record<string, unknown> | null = null
      const roots: Record<string, string> = {}
      if (t.kind === `schedule` && typeof t.cron === `string`) {
        on = { schedule: t.cron }
        if (typeof t.tz === `string` && t.tz !== `UTC`) issue(ctx, `${at}/tz`, `scheduleTz`, t.tz)
      } else if (t.kind === `event` && typeof t.name === `string`) on = { event: t.name }
      else if (t.kind === `record` && typeof t.record === `string` && own(ctx.kinds, t.record)) {
        const change = t.op === `create` ? `insert` : t.op
        if (change === `insert` || change === `update` || change === `delete`) {
          on = { record: { kind: ctx.kinds[t.record], change } }
          params.push({ name: `record`, type: `Ref<${ctx.kinds[t.record]}>` })
          roots.record = `record.`
        }
      } else if (t.kind === `webhook` && typeof t.name === `string`) {
        on = { webhook: ident(t.name) }
        addPort(ctx, ident(t.name), `webhook`, [`receive`], { scope: {} })
      }
      if (!on) return issue(ctx, at, `trigger`)
      const steps = inAction(ctx, at, params, () => {
        const s = runSteps(ctx, t.run, `${at}/run`, params, roots)
        return s === `read` ? null : s
      })
      if (!steps) return
      addAction(typeof t.name === `string` && t.kind !== `event` && t.kind !== `webhook` ? t.name : `on_${i}`, at, { params, uses: usesOf(steps), on: [on], steps })
    })

  // #VAPP-328: a kind whose surface rows an action reads `.authorId` of gets
  // the host-filled field `authorId: Text?` (express-host.json: the row's
  // author; never written back, never in the view's schema).
  for (const kind of ctx.authorKinds) {
    const rec = records[ctx.kinds[kind]] as { fields: Record<string, unknown> }
    if (own(rec.fields, `authorId`)) continue
    rec.fields.authorId = { type: `Text?` }
    warn(ctx, `/records/${escape(kind)}`, `authorField`)
  }

  // The typed rewrites: computed fields over their kind's fields, then the actions.
  const kindTypes: Record<string, Record<string, string>> = {}
  for (const [kind7, rec] of Object.entries(records)) kindTypes[kind7] = Object.fromEntries(Object.entries((rec as { fields: Record<string, { type: string }> }).fields).map(([k, f]) => [k, f.type]))
  for (const [kind, kind7] of Object.entries(ctx.kinds)) {
    const fields = (records[kind7] as { fields: Record<string, { type: string; computed?: unknown }> }).fields
    for (const [name, f] of Object.entries(fields)) {
      if (typeof f.computed !== `string`) continue
      const notes: string[] = []
      f.computed = typeFix(f.computed, { vars: kindTypes[kind7], kinds: kindTypes }, f.type, notes)
      if (notes.length) warn(ctx, `/records/${escape(kind)}/computed/${escape(name)}`, `celTyped`, notes.join(`, `))
    }
  }
  for (const [name, a] of Object.entries(actions)) {
    typeFixAction(ctx, actionAt[name], a, kindTypes)
    keepStored(ctx, actionAt[name], a)
  }

  // Reported, not converted.
  if (pkg.migrations !== undefined) issue(ctx, `/migrations`, `migrations`)
  const queryTests: unknown[] = []
  const tests = Array.isArray(pkg.tests) ? convertTests(ctx, pkg.tests, pkg, records, actions, queryTests) : []
  // #VAPP-316: bundled catalogs → catalog envelopes (kind `catalog`) in
  // `body.catalogs`, in order, each pinning the earlier ones it `uses`; an
  // `extensions` entry naming one becomes the app's `uses` pin. A catalog
  // id that is not `https://ui.exponential.at/catalogs/packages/<id>/v<major>`
  // has no format 7 name (`catalogId`); any other extension stays an issue.
  const catalogEnvs: Record<string, unknown>[] = []
  const catalogPins = new Map<string, { kind: `catalog`; id: string; major: number; hash: string }>()
  if (Array.isArray(pkg.catalogs))
    pkg.catalogs.forEach((c, i) => {
      const m = isObject(c) && typeof c.id === `string` ? CATALOG_URL.exec(c.id) : null
      if (!m || !isObject(c)) return issue(ctx, `/catalogs/${i}`, `catalogId`)
      const cenv: Record<string, unknown> = { format: `exponential-app`, version: 7, kind: `catalog`, id: m[1]!, packageVersion: typeof c.version === `string` ? c.version : `0.0.0`, engine: 1, name: typeof c.name === `string` && c.name ? c.name : m[1]! }
      const uses = Array.isArray(c.uses) ? c.uses.flatMap((u) => (isObject(u) && typeof u.id === `string` && catalogPins.has(u.id) ? [catalogPins.get(u.id)!] : [])) : []
      if (uses.length) cenv.uses = uses
      const cbody: Record<string, unknown> = {}
      for (const key of [`components`, `macros`, `enums`, `defs`, `instructions`]) if (c[key] !== undefined) cbody[key] = c[key]
      cenv.body = cbody
      cenv.hash = envelopeHash(cenv)
      catalogEnvs.push(cenv)
      catalogPins.set(c.id as string, { kind: `catalog`, id: m[1]!, major: Number(m[2]), hash: cenv.hash as string })
    })
  const appUses: { kind: `catalog`; id: string; major: number; hash: string }[] = []
  if (Array.isArray(pkg.extensions))
    pkg.extensions.forEach((e, i) => {
      const pin = isObject(e) && typeof e.id === `string` ? catalogPins.get(e.id) : undefined
      if (!pin) return issue(ctx, `/extensions/${i}`, `extension`)
      if (!appUses.some((u) => u.id === pin.id)) appUses.push(pin)
    })
  for (const name of ctx.portOrder) if (!ctx.ports[name].ops.length) issue(ctx, `/ports/${name}`, `noOps`)

  // The body.
  const body: Record<string, unknown> = {}
  if (Object.keys(records).length) body.records = records
  if (ctx.addedFns.length) {
    const fns: Record<string, unknown> = {}
    for (const name of ctx.addedFns) {
      fns[name] = ADDED_FNS[name]
      warn(ctx, `/fns/${name}`, `fnAdded`, name)
    }
    body.fns = fns
  }
  if (invariants.length) body.invariants = invariants
  if (ctx.portOrder.length) {
    const ports: Record<string, unknown> = {}
    for (const name of ctx.portOrder) {
      const p = ctx.ports[name]
      ports[name] = { kind: p.kind, ops: p.ops, ...(p.scope ? { scope: p.scope } : {}), ...(p.why ? { why: p.why } : {}) }
    }
    body.ports = ports
  }
  if (Object.keys(actions).length) {
    const out: Record<string, unknown> = {}
    for (const [name, a] of Object.entries(actions)) out[name] = { params: a.params, uses: a.uses, ...(a.on ? { on: a.on } : {}), ...(a.expose ? { expose: a.expose } : {}), steps: a.steps }
    body.actions = out
  }
  if (Array.isArray(pkg.screens)) body.screens = rewriteUi(ctx, pkg.screens)
  if (isObject(pkg.templates)) body.templates = rewriteUi(ctx, pkg.templates)
  if (typeof pkg.catalogId === `string`) body.catalogId = pkg.catalogId
  if (pkg.theme !== undefined) body.theme = pkg.theme
  if (Array.isArray(pkg.sources)) body.sources = pkg.sources.map((s) => (typeof s === `string` ? recordsSource(ctx, s) : s))
  if (isObject(pkg.queries)) {
    const q: Record<string, unknown> = {}
    for (const [name, v] of Object.entries(pkg.queries)) q[name] = isObject(v) && typeof v.from === `string` && own(ctx.kinds, v.from) ? { ...v, from: ctx.kinds[v.from] } : v
    body.queries = q
  }
  if (Array.isArray(pkg.share)) body.share = pkg.share.map((s) => (isObject(s) && typeof s.kind === `string` && own(ctx.kinds, s.kind) ? { ...s, kind: ctx.kinds[s.kind] } : s))
  if (readExposes.length) body.exposes = readExposes
  if (tests.length) body.tests = tests
  if (queryTests.length) body.queryTests = queryTests
  if (catalogEnvs.length) body.catalogs = catalogEnvs

  // Seed records → the `seed.json` asset.
  const assets: Record<string, string> = {}
  const assetEntries: unknown[] = []
  if (Array.isArray(file?.records) && (file!.records as unknown[]).length) {
    const seed: unknown[] = []
    ;(file!.records as unknown[]).forEach((r, i) => {
      const kind = isObject(r) && typeof r.kind === `string` ? r.kind : ``
      if (!own(ctx.kinds, kind) || !isObject((r as Record<string, unknown>).data)) return issue(ctx, `/file/records/${i}`, `seedRecord`)
      const kind7 = ctx.kinds[kind]
      const fields = (records[kind7] as { fields: Record<string, { type: string }> }).fields
      const data: Record<string, unknown> = {}
      for (const [k, v] of Object.entries((r as Record<string, unknown>).data as Record<string, unknown>)) data[k] = own(fields, k) ? jsonForm(fields[k].type, v) : v
      seed.push({ kind: kind7, data })
    })
    if (seed.length) {
      const text = canonicalJson(seed)
      assets[`seed.json`] = text
      assetEntries.push(assetEntry(`seed.json`, `application/json`, new TextEncoder().encode(text)))
    }
  }

  // The envelope.
  const id6 = typeof pkg.id === `string` ? pkg.id : ``
  let version = typeof pkg.version === `string` ? pkg.version : ``
  if (!SEMVER.test(version)) {
    const m = /^(0|[1-9][0-9]*)(?:\.(0|[1-9][0-9]*))?$/.exec(version)
    if (m) {
      const coerced = `${m[1]}.${m[2] ?? `0`}.0`
      warn(ctx, `/version`, `packageVersion`, `${version} → ${coerced}`)
      version = coerced
    } else issue(ctx, `/version`, `packageVersion`, version)
  }
  const env: Record<string, unknown> = {
    format: `exponential-app`,
    version: 7,
    kind: `app`,
    id: packageId7(id6),
    packageVersion: version,
    engine: 1,
    name: typeof pkg.name === `string` ? pkg.name : typeof app.name === `string` ? app.name : ``,
  }
  const description = typeof pkg.description === `string` ? pkg.description : typeof app.description === `string` ? app.description : undefined
  if (description !== undefined) env.description = description
  if (isObject(pkg.icon)) env.icon = pkg.icon
  else if (typeof app.icon === `string`) env.icon = { glyph: app.icon, ...(typeof app.color === `string` ? { color: app.color } : {}) }
  const requires = [...new Set(ctx.portOrder.map((n) => ctx.ports[n].kind))].filter((k) => !BUILTIN_PORT_KINDS.includes(k)).sort()
  if (requires.length) env.requires = requires
  if (appUses.length) env.uses = appUses
  if (assetEntries.length) env.assets = assetEntries
  env.body = body
  return { envelope: env, assets, issues: ctx.issues, warnings: ctx.warnings }
}


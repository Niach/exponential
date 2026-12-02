// VAPP-315 (epic VAPP-310, docs/spec/apps.md Part I): THE MECHANICAL
// CONVERTER FROM FORMAT 6 TO FORMAT 7. Rule by rule, never a guess: what has
// a format 7 form is rewritten, everything else is left out and reported as
// a coded issue at its JSON pointer in the INPUT. The rules and their codes
// are packages/eengine/fixtures/express-convert.json (its `$comment` IS the
// spec); the Rust core mirrors this file (`host/convert.rs`) and replays the
// same cases. The output is unsigned: a publisher signs it (`signEnvelope`).

import { canonicalJson } from "./signature"
import { recordRowType } from "./expressions"
import { isOptional } from "../cel"
import type { ExprType } from "../cel"
import { assetEntry } from "./envelope"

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
  issues: ConvertIssue[]
}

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

// ---- CEL rewriting (outside string literals) ----

interface Rewrite {
  expr: string
  vars: string[]
  /** Functions it calls that engine 1's stdlib has not (express-values.json `stdlib`), in first order. */
  fns: string[]
}

/** express-values.json `stdlib` names (+ CEL's `has` macro). */
export const STDLIB_FUNCTIONS: readonly string[] = ["abs", "all", "ceil", "contains", "date", "dateAdd", "dateDiff", "day", "dec", "distinct", "encode", "endsWith", "exists", "exists_one", "fill", "filter", "floor", "fold", "formatDate", "groupBy", "int", "isoWeek", "join", "lower", "map", "max", "min", "money", "month", "replace", "round", "size", "sortBy", "split", "startsWith", "sum", "text", "trim", "upper", "weekday", "year"]

/** Format 6 action CEL → format 7: `has(params.x)` → `(x != null)`,
 *  `params.x` / `results.x` → `x`; `vars` = the format 6 names it reads
 *  that format 7 has not (`data`, `me`, `now`, `today`), in first order. */
export function rewriteCel(src: string): Rewrite {
  let out = ``
  const vars: string[] = []
  const fns: string[] = []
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
      let next = i + name.length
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
        if ((name === `data` || name === `me` || ((name === `now` || name === `today`) && src[next] === `(`)) && !vars.includes(name)) vars.push(name)
      }
      if (src[next] === `(` && name !== `has` && name !== `now` && name !== `today` && !STDLIB_FUNCTIONS.includes(name) && !fns.includes(name)) fns.push(name)
      out += name
      i = next
      last = `a`
      continue
    }
    out += c
    if (c !== ` ` && c !== `\t` && c !== `\n`) last = c
    i++
  }
  return { expr: out, vars, fns }
}

// ---- types ----

interface FieldOut {
  type?: string
  max?: number
  issue?: string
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
    if (typeof s.maxLength !== `number`) return { type: `List<${item.type}>`, issue: `listBound` }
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

interface Ctx {
  issues: ConvertIssue[]
  kinds: Record<string, string>
  ports: Record<string, { kind: string; ops: string[]; scope?: Record<string, unknown>; why?: string }>
  portOrder: string[]
}

const issue = (ctx: Ctx, path: string, code: string, detail?: string) => ctx.issues.push({ path, code, ...(detail !== undefined ? { detail } : {}) })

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
    if (!f.type) continue
    const optional = !required.includes(name)
    const type = optional ? `${f.type}?` : f.type
    const field: Record<string, unknown> = { type }
    if (f.max !== undefined) field.max = f.max
    if (`default` in s) field.default = jsonForm(type, s.default)
    out[name] = field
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

function params7(ctx: Ctx, schema: unknown, at: string): { name: string; type: string }[] {
  if (!isObject(schema)) return []
  const fields = fields7(ctx, schema, at, null, [])
  return Object.entries(fields).map(([name, f]) => ({ name, type: f.type as string }))
}

/** A format 6 literal or CEL slot → format 7 CEL, or null (reported). */
function celSlot(ctx: Ctx, v: unknown, at: string): string | null {
  if (typeof v === `string`) {
    const r = rewriteCel(v)
    for (const name of r.vars) issue(ctx, at, name === `now` || name === `today` ? `clock` : name === `me` ? `actorVar` : `surfaceVar`, name)
    for (const name of r.fns) issue(ctx, at, `celFunction`, name)
    return r.expr
  }
  if (typeof v === `number`) return numberText(v)
  if (typeof v === `boolean` || v === null) return String(v)
  issue(ctx, at, `literal`)
  return null
}

/** A `${…}` template string → CEL (one placeholder alone = its path, none =
 *  a Text literal, else `fill`). `roots` maps a template root to its format 7
 *  prefix (`input` → ``, `record` → `record.`); any other root is reported. */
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
    else {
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

function celMap(_ctx: Ctx, data: unknown, at: string, slot: Slot): Record<string, string> {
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

/** One host or capability call → a port step, or null (reported). */
function callStep(ctx: Ctx, name: string, args: unknown, at: string, slot: Slot, result?: string): Record<string, unknown> | null {
  const port = (portName: string, call: string, mapped: Record<string, string>) => ({ op: `port`, port: portName, call, args: mapped, ...(result ? { let: result } : {}) })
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
    return port(`exponential`, op, celMap(ctx, args, `${at}/args`, slot))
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
    return port(id, tool, celMap(ctx, args, `${at}/args`, slot))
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
    return port(`http`, op, celMap(ctx, kept, `${at}/args`, slot))
  }
  if (own(CAPABILITY_PORT_KINDS, cap)) {
    addPort(ctx, cap, CAPABILITY_PORT_KINDS[cap], [tool], { scope: {} })
    return port(cap, tool, celMap(ctx, args, `${at}/args`, slot))
  }
  issue(ctx, at, `unknownCall`, name)
  return null
}

interface Action7 {
  params: { name: string; type: string }[]
  uses: string[]
  on?: unknown[]
  expose?: Record<string, unknown>
  steps: Record<string, unknown>[]
}

/** The ports a list of steps uses, in first order. */
function usesOf(steps: Record<string, unknown>[]): string[] {
  const out: string[] = []
  for (const s of steps) if (s.op === `port` && !out.includes(s.port as string)) out.push(s.port as string)
  return out
}

/** Upgrade `name` to `Ref<K>` in the params (a param used as a record id). */
function refParam(params: { name: string; type: string }[], name: string, kind7: string): boolean {
  const p = params.find((x) => x.name === name)
  if (!p) return false
  p.type = p.type.endsWith(`?`) ? `Ref<${kind7}>?` : `Ref<${kind7}>`
  return true
}

/** A records write (`records_upsert` data/id/kind, or an expose's `run.records`) → an insert or update step. */
function writeStep(ctx: Ctx, up: Record<string, unknown>, at: string, params: { name: string; type: string }[], slot: Slot, template: boolean): Record<string, unknown> | null {
  const kind = typeof up.kind === `string` ? up.kind : ``
  if (!own(ctx.kinds, kind)) {
    issue(ctx, `${at}/kind`, `unknownKind`, kind)
    return null
  }
  const kind7 = ctx.kinds[kind]
  const fields = celMap(ctx, up.data, `${at}/data`, slot)
  if (up.id === undefined) return { op: `insert`, kind: kind7, fields }
  const target = paramRef(up.id, template)
  if (!target || !refParam(params, target, kind7)) {
    issue(ctx, `${at}/id`, `upsertId`)
    return null
  }
  return { op: `update`, target, fields }
}

function convertSteps(ctx: Ctx, steps: unknown, at: string, params: { name: string; type: string }[]): Record<string, unknown>[] {
  const out: Record<string, unknown>[] = []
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
      const s = writeStep(ctx, step.records_upsert, `${p}/records_upsert`, params, slot, false)
      if (s) out.push(s)
    } else if (isObject(step.records_delete)) {
      const target = paramRef(step.records_delete.id, false)
      if (!target) issue(ctx, `${p}/records_delete/id`, `deleteKind`)
      else {
        deletes.push({ i: out.length, at: `${p}/records_delete/id`, target })
        out.push({ op: `delete`, target })
      }
    } else if (isObject(step.set)) issue(ctx, p, `uiStep`, `set`)
    else if (typeof step.call === `string`) {
      const s = callStep(ctx, step.call, step.args ?? {}, p, slot, typeof step.result === `string` ? step.result : undefined)
      if (s) out.push(s)
    } else issue(ctx, p, `step`)
  })
  // A delete's target must be a Ref param some write in the action typed.
  for (const d of deletes.reverse())
    if (!/^Ref</.test(params.find((x) => x.name === d.target)?.type ?? ``)) {
      issue(ctx, d.at, `deleteKind`)
      out.splice(d.i, 1)
    }
  return out
}

/** A binding run (an expose's or a trigger's) → the steps of its action, or null (reported). */
function runSteps(ctx: Ctx, run: unknown, at: string, params: { name: string; type: string }[], roots: Record<string, string>): Record<string, unknown>[] | null {
  const slot: Slot = (v, p) => template7(ctx, v, p, roots)
  if (!isObject(run)) {
    issue(ctx, at, `run`)
    return null
  }
  if (isObject(run.records)) {
    const r = run.records
    if (r.op !== `upsert`) {
      issue(ctx, `${at}/records`, `exposeRead`, String(r.op))
      return null
    }
    const s = writeStep(ctx, r, `${at}/records`, params, slot, true)
    return s ? [s] : null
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
    return [{ op: `port`, port: name, call: run.tool, args: celMap(ctx, run.args, `${at}/args`, slot) }]
  }
  if (typeof run.agent === `string`) {
    issue(ctx, `${at}/agent`, `agentHandoff`, run.agent)
    return null
  }
  issue(ctx, at, `run`)
  return null
}

/** Every string of a template tree: `records:<kind>` → `records:<Kind>`;
 *  every `@call` name `harness_x` → `app_x`. */
function rewriteUi(ctx: Ctx, v: unknown): unknown {
  if (typeof v === `string`) return recordsSource(ctx, v)
  if (Array.isArray(v)) return v.map((x) => rewriteUi(ctx, x))
  if (isObject(v)) {
    const out: Record<string, unknown> = {}
    for (const [k, x] of Object.entries(v)) out[k] = k === `@call` && typeof x === `string` && x.startsWith(`harness_`) ? `app_${x.slice(8)}` : rewriteUi(ctx, x)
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

/** Convert a format 6 package file (`{format: "exponential-app/1", app,
 *  package, records}`) or a bare format 6 package, with the app agent's
 *  `triggers` (agents.triggers, §7.1), to an unsigned format 7 envelope. */
export function convertPackage6(input: { file?: unknown; package?: unknown; triggers?: unknown }): ConvertResult {
  const ctx: Ctx = { issues: [], kinds: {}, ports: {}, portOrder: [] }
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
    const rec: Record<string, unknown> = { fields }
    for (const key of [`title`, `description`, `policy`]) if (k[key] !== undefined) rec[key] = k[key]
    if (k.transitions !== undefined) issue(ctx, `${at}/transitions`, `transitions`)
    records[kind7] = rec
  }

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
  if (isObject(pkg.actions))
    for (const [name, raw] of Object.entries(pkg.actions)) {
      const at = `/actions/${escape(name)}`
      const a = isObject(raw) ? raw : {}
      const params = params7(ctx, a.params, `${at}/params`)
      const steps = convertSteps(ctx, a.steps, `${at}/steps`, params)
      actions[name] = { params, uses: usesOf(steps), steps }
    }
  const addAction = (base: string, at: string, action: Action7) => {
    let name = ident(base)
    if (own(actions, name)) {
      issue(ctx, at, `nameClash`, name)
      name = `${name}_mcp`
    }
    actions[name] = action
  }
  // Exposes → exposed actions.
  if (Array.isArray(pkg.exposes))
    pkg.exposes.forEach((raw, i) => {
      const at = `/exposes/${i}`
      const e = isObject(raw) ? raw : {}
      const params = params7(ctx, e.input, `${at}/input`)
      const steps = runSteps(ctx, e.run, `${at}/run`, params, { input: `` })
      if (!steps) return
      const expose: Record<string, unknown> = {}
      if (typeof e.description === `string`) expose.description = e.description
      if (e.access === `read` || e.access === `write`) expose.access = e.access
      addAction(typeof e.name === `string` ? e.name : `expose_${i}`, at, { params, uses: usesOf(steps), expose, steps })
    })
  // The app agent's triggers with a `run` → actions with `on`.
  if (Array.isArray(input.triggers))
    input.triggers.forEach((raw, i) => {
      const at = `/triggers/${i}`
      const t = isObject(raw) ? raw : {}
      if (t.run === undefined || t.run === null) return issue(ctx, at, `agentWake`)
      const params: { name: string; type: string }[] = []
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
      const steps = runSteps(ctx, t.run, `${at}/run`, params, roots)
      if (!steps) return
      addAction(typeof t.name === `string` && t.kind !== `event` && t.kind !== `webhook` ? t.name : `on_${i}`, at, { params, uses: usesOf(steps), on: [on], steps })
    })

  // Reported, not converted.
  if (pkg.migrations !== undefined) issue(ctx, `/migrations`, `migrations`)
  if (Array.isArray(pkg.tests) && pkg.tests.length) issue(ctx, `/tests`, `tests`, String(pkg.tests.length))
  if (Array.isArray(pkg.extensions)) pkg.extensions.forEach((_, i) => issue(ctx, `/extensions/${i}`, `extension`))
  for (const name of ctx.portOrder) if (!ctx.ports[name].ops.length) issue(ctx, `/ports/${name}`, `noOps`)

  // The body.
  const body: Record<string, unknown> = {}
  if (Object.keys(records).length) body.records = records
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
  const version = typeof pkg.version === `string` ? pkg.version : ``
  if (!SEMVER.test(version)) issue(ctx, `/version`, `packageVersion`, version)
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
  const requires = [...new Set(ctx.portOrder.map((n) => ctx.ports[n].kind))].filter((k) => k !== `app` && k !== `seq`).sort()
  if (requires.length) env.requires = requires
  if (assetEntries.length) env.assets = assetEntries
  env.body = body
  return { envelope: env, assets, issues: ctx.issues }
}

// #VAPP-328 (docs/spec/apps-flag-day.md §3a, `--submit`): SUBMIT PARITY of
// format 7 against format 6. The browser check's submit pass presses an
// app's main create action and main edit action once with the same inputs
// through both runners (format 7: the engine via `runExpressAction`; format
// 6: eUI's `runAction`, what every client older than the cutover runs on
// `apps.package`), each committing through `apps.records.batch` as a plain
// member, then reads the stored rows back. This module is the pure part:
// which actions are "main", the deterministic inputs, and the field-by-field
// diff of two stored rows.

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

export interface ParamSpec {
  name: string
  type: string
}

/** An envelope body's actions with their params and the kinds they write. */
interface ActionShape {
  name: string
  params: ParamSpec[]
  inserts: string[]
  /** The params an `update` step targets. */
  updates: string[]
}

/** Steps with the ones nested in `if` branches and loops, in order. */
const deep = (steps: Record<string, unknown>[]): Record<string, unknown>[] =>
  steps.flatMap((s) => [s, ...[`then`, `else`, `steps`].flatMap((k) => (Array.isArray(s[k]) ? deep((s[k] as unknown[]).filter(isObject)) : []))])

function shapes(body: unknown): ActionShape[] {
  const actions = isObject(body) && isObject(body.actions) ? body.actions : {}
  return Object.entries(actions).flatMap(([name, a]) => {
    if (!isObject(a)) return []
    const params = (Array.isArray(a.params) ? a.params : []).filter((p): p is ParamSpec => isObject(p) && typeof p.name === `string` && typeof p.type === `string`)
    const steps = Array.isArray(a.steps) ? a.steps.filter(isObject) : []
    return [
      {
        name,
        params,
        // #VAPP-334: a create-or-patch action inserts in an `if` branch (the time tracker's log).
        inserts: deep(steps).filter((s) => s.op === `insert` && typeof s.kind === `string`).map((s) => s.kind as string),
        updates: steps.filter((s) => s.op === `update` && typeof s.target === `string`).map((s) => s.target as string),
      },
    ]
  })
}

const bare = (type: string) => type.replace(/\?$/, ``).trim()
const optional = (type: string) => type.trim().endsWith(`?`)
const refKind = (type: string) => /^Ref<([A-Za-z_][A-Za-z0-9_]*)>$/.exec(bare(type))?.[1] ?? null
const enumValues = (type: string) =>
  /^enum\((.*)\)$/
    .exec(bare(type))?.[1]
    ?.split(`,`)
    .map((s) => s.trim())
    .filter(Boolean) ?? null

const SCALARS = new Set([`Text`, `Dec`, `Int`, `Money`, `Bool`, `Date`, `DateTime`, `List<Text>`])

/** A param the check can fill (a scalar, an enum, a Ref to a kind with a row, any optional). */
function fillable(p: ParamSpec, refs: Record<string, string>): boolean {
  if (optional(p.type)) return true
  const b = bare(p.type)
  if (SCALARS.has(b) || enumValues(p.type)) return true
  const k = refKind(p.type)
  return k !== null && refs[k] !== undefined
}

const kindPolicy = (body: unknown, kind: string, op: string): unknown => {
  const records = isObject(body) && isObject(body.records) ? body.records : {}
  const k = records[kind]
  return isObject(k) && isObject(k.policy) ? k.policy[op] : undefined
}

export interface MainActions {
  /** The first action that inserts a kind a member may create and whose params the check can fill. */
  create: { action: string; kind: string } | null
  /** The first action that updates a `Ref<kind>` param of the created kind. */
  edit: { action: string; target: string } | null
}

/** The app's main create and edit actions (declaration order). */
export function mainActions(body: unknown): MainActions {
  const all = shapes(body)
  const creates = all.filter((a) => a.inserts.length > 0 && a.params.every((p) => fillable(p, {})))
  const memberMay = (a: ActionShape) => kindPolicy(body, a.inserts[0]!, `create`) !== `owners`
  const c = creates.find(memberMay) ?? creates[0] ?? null
  const create = c ? { action: c.name, kind: c.inserts[0]! } : null
  let edit: MainActions[`edit`] = null
  if (create) {
    for (const a of all) {
      const target = a.updates.find((t) => a.params.some((p) => p.name === t && refKind(p.type) === create.kind))
      if (target && a.params.every((p) => p.name === target || fillable(p, {}))) {
        edit = { action: a.name, target }
        break
      }
    }
  }
  return { create, edit }
}

/** The params of `action` in `body`. */
export function actionParams(body: unknown, action: string): ParamSpec[] {
  return shapes(body).find((a) => a.name === action)?.params ?? []
}

/** The fixed clock both runners get (fields stamped from `now` stay equal). */
export const PARITY_NOW = `2026-12-01T09:00:00.000Z`

/** #VAPP-337: a uuid-shaped Text value (a member id: some Better Auth ids
 *  are uuids). The host must leave it as text; a row id it is not. */
export const PARITY_UUID = `7c9e6679-7425-40de-944b-e07fc1f90ae7`

/** The action inputs a converted action declares (`now`, `today`, `me`, or `_<input>`; #VAPP-360 `_cleared`). */
const HOST_INPUTS: Record<string, string> = { now: `DateTime`, today: `Date`, me: `Text`, cleared: `List<Text>?` }

/** A param that names a row by id (`id`, `entry`, `userId`, `ids`,
 *  `selected`…): the port phase passes the created row's stored id there. */
const ID_NAME = /^(id|ids|selected|selection|row|rows)$|(Id|Ids|_id|_ids)$/
/** A Text param that holds a person (`userId`, `member`, `who`…): a uuid-shaped member id. */
const PERSON_NAME = /^(user|member|owner|assignee|author|person|who|me)(Id|_id)?$/i

/** Deterministic inputs, as a form submits them, REALISTIC where the
 *  converters could slip (#VAPP-337): a decimal with cents, dates at month
 *  ends, a uuid-shaped Text (`PARITY_UUID`) for every person param and for
 *  every plain Text of an edit. `create`: every optional left empty (a Text
 *  field's "", a number's null, a Switch's false), so the empty-value paths
 *  are compared, but an optional Date holds the run's day (a date field's
 *  default; `opts.emptyDates` leaves it "", the submit pass's separate
 *  empty-date phase); a choice (an enum, or a Text whose
 *  format 6 param lists an `enum`) takes its first value, as a Select with
 *  its default does. `edit`: every param filled, other values than the
 *  create's. `port` (an action that calls a port, `portAction`): as `edit`,
 *  with an id-named Text or List<Text> param (`ids`, `entry`, `userId`…
 *  not a person) holding the created row's stored id (`refs.row`), as a
 *  Table's select passes it. `refs` = a row id per kind (the edit's target
 *  among them); `six` = the format 6 action's params schema (its `enum`s).
 *  The host's inputs (`now`, `today`, `me`, `_<input>` of their types) stay
 *  unset: the host fills them. */
export function parityArgs(params: readonly ParamSpec[], phase: `create` | `edit` | `port`, refs: Record<string, string> = {}, six?: unknown, opts: { emptyDates?: boolean } = {}): Record<string, unknown> {
  const edit = phase !== `create`
  const props = isObject(six) && isObject(six.properties) ? six.properties : {}
  const out: Record<string, unknown> = {}
  for (const p of params) {
    const b = bare(p.type)
    // The host's action inputs (`hostArgs` fills them: the clock, the member): never pressed.
    if (HOST_INPUTS[p.name.replace(/^_/, ``)] === p.type.trim()) continue
    const hinted = isObject(props[p.name]) && Array.isArray((props[p.name] as Record<string, unknown>).enum) ? ((props[p.name] as Record<string, unknown>).enum as unknown[]).map(String) : null
    const values = enumValues(p.type) ?? (b === `Text` ? hinted : null)
    const ref = refKind(p.type)
    const person = PERSON_NAME.test(p.name)
    const rowId = phase === `port` && !person && refs.row !== undefined && (ID_NAME.test(p.name) || Object.keys(refs).some((k) => k.toLowerCase() === p.name.toLowerCase())) ? refs.row : undefined
    // (b) An optional Date is the run's day, as a date field defaults to it
    // (`emptyDates` leaves it "", the empty-form case of a separate phase).
    if (!edit && optional(p.type) && b === `Date` && !opts.emptyDates) {
      out[p.name] = PARITY_NOW.slice(0, 10)
      continue
    }
    if (!edit && optional(p.type) && !ref && !values && !person) {
      out[p.name] = b === `Dec` || b === `Int` || b === `Money` ? null : b === `Bool` ? false : b.startsWith(`List<`) ? [] : ``
      continue
    }
    if (ref) out[p.name] = refs[ref] ?? ``
    else if (values) out[p.name] = values[edit && values.length > 1 ? 1 : 0]
    else if (b === `Text`) out[p.name] = rowId ?? (person || edit ? PARITY_UUID : `Parity ${p.name}`)
    else if (b === `Dec` || b === `Money`) out[p.name] = edit ? 0.1 : 7.25
    else if (b === `Int`) out[p.name] = edit ? 4 : 3
    else if (b === `Bool`) out[p.name] = true
    else if (b === `Date`) out[p.name] = edit ? `2026-12-31` : `2026-02-28`
    else if (b === `DateTime`) out[p.name] = edit ? `2026-12-31T23:30:00.250Z` : `2026-02-28T09:30:00.000Z`
    else if (b === `List<Text>`) out[p.name] = rowId !== undefined ? [rowId] : edit ? [PARITY_UUID] : [`Parity ${p.name} 1`]
    else out[p.name] = null
  }
  return out
}

/** #VAPP-337: the first action besides the main create and edit that
 *  inserts nothing and whose steps call a port (a `ui` effect, a device or network port) and whose params
 *  the check can fill (a Ref only to the created kind): `pick`, `open_edit`,
 *  `refresh`… The submit pass presses it on the row each path created. */
export function portAction(body: unknown, main: MainActions): { action: string } | null {
  if (!main.create) return null
  const kind = main.create.kind
  const actions = isObject(body) && isObject(body.actions) ? body.actions : {}
  for (const a of shapes(body)) {
    if (a.name === main.create.action || a.name === main.edit?.action) continue
    const def = actions[a.name]
    const steps = isObject(def) && Array.isArray(def.steps) ? def.steps : []
    if (!steps.some((s) => isObject(s) && s.op === `port`)) continue
    // Not a second create: both paths write into the same app, so a create's
    // uniqueness check would see the other path's row.
    if (a.inserts.length > 0) continue
    if (a.params.every((p) => refKind(p.type) === kind || fillable(p, {}))) return { action: a.name }
  }
  return null
}

/** One screen write (`set` in format 6, `ui.setSurface` in format 7). */
export interface ScreenSet {
  path: string
  value: unknown
}

/** #VAPP-337: every difference between the screen writes of the two paths,
 *  one line each: the count, each write's path, and its value with its JSON
 *  type (a Dec as text where format 6 wrote a number; an engine id where
 *  format 6 wrote the stored uuid). `rows6`/`rows7` = the ids each path's
 *  own rows have (the same row on both sides): the same in place. */
export function screenDiff(six: readonly ScreenSet[], seven: readonly ScreenSet[], rows6: readonly string[] = [], rows7: readonly string[] = []): string[] {
  const out: string[] = []
  const norm = (v: unknown, ids: readonly string[]): unknown => {
    if (typeof v === `string`) {
      const i = ids.indexOf(v)
      return i >= 0 ? `(row ${i + 1})` : v
    }
    if (Array.isArray(v)) return v.map((x) => norm(x, ids))
    if (isObject(v)) return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, norm(x, ids)]))
    return v
  }
  if (six.length !== seven.length) out.push(`screen writes: format 6 ${six.length} ≠ format 7 ${seven.length}`)
  for (const [i, a] of six.entries()) {
    const b = seven[i]
    if (!b) break
    if (a.path !== b.path) out.push(`screen write ${i + 1}: path format 6 ${show(a.path)} ≠ format 7 ${show(b.path)}`)
    const va = norm(a.value, rows6)
    const vb = norm(b.value, rows7)
    if (!sameJson(va, vb)) out.push(`screen ${a.path}: format 6 ${show(va)} ≠ format 7 ${show(vb)}`)
  }
  return out
}

/** Whether `params` have an optional Date (the submit pass's empty-date phase runs then). */
export const hasOptionalDate = (params: readonly ParamSpec[]): boolean => params.some((p) => optional(p.type) && bare(p.type) === `Date`)

/** A difference the flag day accepts: shown in the report as a named note,
 *  never a failure. Matched by app id (any spelling: `exponential.standup`
 *  = `exponential-standup`), action, the phase it shows in and a field the
 *  difference line names. */
export interface KnownDifference {
  app: string
  action: string
  phase: `create` | `create-empty` | `edit` | `port`
  field: string
  reason: string
}

export const KNOWN_DIFFERENCES: readonly KnownDifference[] = [
  {
    app: `exponential.standup`,
    action: `post`,
    phase: `create-empty`,
    field: `date`,
    reason: `standup post: format 6 refuses an empty optional date; format 7 applies the app's own \`_today\` fallback`,
  },
]

const sameAppId = (a: string, b: string) => a.toLowerCase().replace(/[^a-z0-9]+/g, `-`) === b.toLowerCase().replace(/[^a-z0-9]+/g, `-`)

/** The known difference a diff line of `app`'s `action` in `phase` is, else null. */
export function knownDifference(app: string, action: string, phase: KnownDifference[`phase`], line: string, known: readonly KnownDifference[] = KNOWN_DIFFERENCES): KnownDifference | null {
  return known.find((k) => sameAppId(k.app, app) && k.action === action && k.phase === phase && new RegExp(`(^|[^A-Za-z0-9_])${k.field}([^A-Za-z0-9_]|$)`).test(line)) ?? null
}

/** One stored row as `apps.records.list` returns it (computed fields in `data`). */
export interface ReadRow {
  id: string
  kind: string
  data: Record<string, unknown>
  createdBy: string | null
  authorId: string | null
}

const typeOf = (v: unknown) => (v === null ? `null` : Array.isArray(v) ? `array` : typeof v)
const show = (v: unknown) => (v === undefined ? `(absent)` : `${JSON.stringify(v)} (${typeOf(v)})`)

/** The id's shape (a uuid, the engine's 32 hex, else other). */
export const idShape = (id: string) => (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id) ? `uuid` : /^[0-9a-f]{32}$/i.test(id) ? `hex32` : `other`)

const sameJson = (a: unknown, b: unknown): boolean => {
  if (typeOf(a) !== typeOf(b)) return false
  if (Array.isArray(a)) return a.length === (b as unknown[]).length && a.every((x, i) => sameJson(x, (b as unknown[])[i]))
  if (isObject(a)) {
    const keys = new Set([...Object.keys(a), ...Object.keys(b as object)])
    return [...keys].every((k) => Object.hasOwn(a, k) === Object.hasOwn(b as object, k) && sameJson(a[k], (b as Record<string, unknown>)[k]))
  }
  return a === b
}

/** Every difference between what format 6 and format 7 stored, one line
 *  each (`field: format 6 … ≠ format 7 …`): the kind, the id's shape, the
 *  author, and each data field: absent vs null vs "", the JSON type
 *  (a number vs a Decimal string), the value. `ignore` = fields that hold a
 *  per-row value (the other row's id). */
export function rowDiff(six: ReadRow, seven: ReadRow, ignore: readonly string[] = []): string[] {
  const out: string[] = []
  if (six.kind !== seven.kind) out.push(`kind: format 6 ${show(six.kind)} ≠ format 7 ${show(seven.kind)}`)
  if (idShape(six.id) !== idShape(seven.id)) out.push(`id: format 6 ${idShape(six.id)} (${six.id}) ≠ format 7 ${idShape(seven.id)} (${seven.id})`)
  if (six.authorId !== seven.authorId) out.push(`authorId: format 6 ${show(six.authorId)} ≠ format 7 ${show(seven.authorId)}`)
  if (six.createdBy !== seven.createdBy) out.push(`createdBy: format 6 ${show(six.createdBy)} ≠ format 7 ${show(seven.createdBy)}`)
  const keys = [...new Set([...Object.keys(six.data), ...Object.keys(seven.data)])].sort()
  for (const k of keys) {
    if (ignore.includes(k)) continue
    const a = Object.hasOwn(six.data, k) ? six.data[k] : undefined
    const b = Object.hasOwn(seven.data, k) ? seven.data[k] : undefined
    if (a === undefined && b === undefined) continue
    if (a === undefined || b === undefined || !sameJson(a, b)) out.push(`data.${k}: format 6 ${show(a)} ≠ format 7 ${show(b)}`)
  }
  return out
}

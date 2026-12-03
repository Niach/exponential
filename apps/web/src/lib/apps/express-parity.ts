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
        inserts: steps.filter((s) => s.op === `insert` && typeof s.kind === `string`).map((s) => s.kind as string),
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

/** Deterministic inputs, as a form submits them. `create`: every optional
 *  left empty (a Text or Date field's "", a number's null, a Switch's
 *  false), so the empty-value paths are compared; a choice (an enum, or a
 *  Text whose format 6 param lists an `enum`) takes its first value, as a
 *  Select with its default does. `edit`: every param filled, other values
 *  than the create's. `refs` = a row id per kind (the edit's target among
 *  them); `six` = the format 6 action's params schema (its `enum`s). */
export function parityArgs(params: readonly ParamSpec[], phase: `create` | `edit`, refs: Record<string, string> = {}, six?: unknown): Record<string, unknown> {
  const edit = phase === `edit`
  const props = isObject(six) && isObject(six.properties) ? six.properties : {}
  const out: Record<string, unknown> = {}
  for (const p of params) {
    const b = bare(p.type)
    const hinted = isObject(props[p.name]) && Array.isArray((props[p.name] as Record<string, unknown>).enum) ? ((props[p.name] as Record<string, unknown>).enum as unknown[]).map(String) : null
    const values = enumValues(p.type) ?? (b === `Text` ? hinted : null)
    const ref = refKind(p.type)
    if (!edit && optional(p.type) && !ref && !values) {
      out[p.name] = b === `Dec` || b === `Int` || b === `Money` ? null : b === `Bool` ? false : b.startsWith(`List<`) ? [] : ``
      continue
    }
    if (ref) out[p.name] = refs[ref] ?? ``
    else if (values) out[p.name] = values[edit && values.length > 1 ? 1 : 0]
    else if (b === `Text`) out[p.name] = `Parity ${p.name}${edit ? ` edited` : ``}`
    else if (b === `Dec` || b === `Money`) out[p.name] = edit ? 3.75 : 2.5
    else if (b === `Int`) out[p.name] = edit ? 4 : 3
    else if (b === `Bool`) out[p.name] = true
    else if (b === `Date`) out[p.name] = edit ? `2026-12-02` : `2026-12-01`
    else if (b === `DateTime`) out[p.name] = edit ? `2026-12-02T10:30:00.000Z` : `2026-12-01T09:30:00.000Z`
    else if (b === `List<Text>`) out[p.name] = [`Parity ${p.name} 1`]
    else out[p.name] = null
  }
  return out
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

// ─── port actions (#VAPP-340) ───────────────────────────────────────────────

/** The id the port-action pass passes for a Text param: a uuid, as a screen
 *  passes a device, member or issue id (the value format 6 sends on as is). */
export const PARITY_UUID = `4b3c2d1e-0f9a-4b8c-8d7e-6f5a4b3c2d1e`

/** The actions whose steps call a port that is neither `ui` nor `seq`
 *  (declaration order), with their params, when the check can fill them. */
export function portActions(body: unknown): { action: string; params: ParamSpec[] }[] {
  const ports = isObject(body) && isObject(body.ports) ? body.ports : {}
  const outside = (name: unknown) => typeof name === `string` && isObject(ports[name]) && ![`ui`, `seq`].includes(String((ports[name] as Record<string, unknown>).kind))
  const actions = isObject(body) && isObject(body.actions) ? body.actions : {}
  return shapes(body)
    .filter((a) => {
      const raw = actions[a.name]
      return isObject(raw) && Array.isArray(raw.uses) && raw.uses.some(outside) && a.params.every((p) => fillable(p, {}))
    })
    .map((a) => ({ action: a.name, params: a.params }))
}

/** A port action's inputs: every param filled as the edit fills it, a Text
 *  one with `PARITY_UUID` (an id a screen passes through to the call). */
export function portArgs(params: readonly ParamSpec[], six?: unknown): Record<string, unknown> {
  const out = parityArgs(params, `edit`, {}, six)
  for (const p of params) if (bare(p.type) === `Text` && typeof out[p.name] === `string` && out[p.name]!.toString().startsWith(`Parity `)) out[p.name] = PARITY_UUID
  return out
}

/** One call a runner made or planned: the function and its args. */
export type ParityCall = { name: string; args: Record<string, unknown> }

/** Every difference between the Exponential calls format 6 planned and
 *  format 7 released, one line each (count, then per call the function and
 *  each arg: absent vs null, the JSON type, the value). */
export function callDiff(six: readonly ParityCall[], seven: readonly ParityCall[]): string[] {
  const out: string[] = []
  if (six.length !== seven.length) out.push(`calls: format 6 ${six.map((c) => c.name).join(`, `) || `none`} ≠ format 7 ${seven.map((c) => c.name).join(`, `) || `none`}`)
  for (const [i, a] of six.entries()) {
    const b = seven[i]
    if (!b) break
    if (a.name !== b.name) out.push(`call ${i + 1}: format 6 ${a.name} ≠ format 7 ${b.name}`)
    for (const k of [...new Set([...Object.keys(a.args), ...Object.keys(b.args)])].sort()) {
      const x = Object.hasOwn(a.args, k) ? a.args[k] : undefined
      const y = Object.hasOwn(b.args, k) ? b.args[k] : undefined
      if (!(x === undefined && y === undefined) && (x === undefined || y === undefined || !sameJson(x, y))) out.push(`call ${i + 1} ${a.name}.${k}: format 6 ${show(x)} ≠ format 7 ${show(y)}`)
    }
  }
  return out
}

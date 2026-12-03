/**
 * #VAPP-328: the browser check's `--submit` pass (docs/spec/apps-flag-day.md
 * §3a): SUBMIT PARITY of format 7 against format 6 as a PLAIN MEMBER.
 *
 * Each app is imported the way the flag day leaves a migrated app: v1 = its
 * format 6 package (the server converts it; `apps.package` keeps the format 6
 * source old clients run), then, when the package to check is another
 * envelope (a signed v7 template, a prod export's stored `express`), that
 * envelope published as v2 (`apps.package` stays format 6). Then, as a member
 * (never the owner), with the same deterministic inputs and the same clock:
 *   - format 6: eUI's `runAction` on `apps.package` (what every client older
 *     than the cutover runs), its plan's writes as ONE `apps.records.batch`;
 *   - format 7: `runExpressAction` (the web host's runner: `hostArgs`, the
 *     committed engine wasm, `hostChanges`) on `apps.express`, its writes as
 *     ONE `apps.records.batch`;
 * for the app's main create action, then its main edit action on the row
 * each created. The stored rows are read back (`apps.records.list`, computed
 * fields included) and compared field by field (`rowDiff`). Nothing else
 * runs: no `call` step (MCP, toasts), and a format 7 port other than `ui`
 * answers `portUnavailable` there: no mail, no network.
 *
 * #VAPP-340: first, every action that calls a port (`portActions`) is
 * PLANNED on both paths (`portParity`: a Text param gets a uuid, nothing is
 * committed and nothing is called) and the Exponential calls are compared
 * (`callDiff`): a call one path makes and the other cannot (an unserved
 * port), or an arg it maps differently, is a parity finding.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import type { Page } from "@playwright/test"
import { runAction } from "@exponential_app/eui/host"
import { expressEngine, type ExpressEngine, type ExpressWasm } from "@exp/eengine/express"
import { kindName7 } from "@exp/eengine/express-host"
import { expressApp, runExpressAction, type CommitWrite } from "@/lib/apps/express-run"
import { PARITY_NOW, actionParams, mainActions, parityArgs, portActions, portArgs, rowDiff, type ReadRow } from "@/lib/apps/express-parity"
import { portParity, type PortPhase } from "@/lib/apps/express-port-parity"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

export type Api = <T>(page: Page, proc: string, input: unknown, method?: `query` | `mutation`) => Promise<T>

let engine: ExpressEngine | undefined
async function loadEngine(): Promise<ExpressEngine> {
  if (engine) return engine
  const wasm = (await import(`@exp/eengine/wasm/eengine_express_wasm.js`)) as unknown as ExpressWasm & { initSync: (o: { module: Uint8Array }) => unknown }
  wasm.initSync({ module: readFileSync(resolve(import.meta.dir, `../../../packages/eengine/wasm/eengine_express_wasm_bg.wasm`)) })
  engine = expressEngine(wasm)
  return engine
}

/** One phase (create or edit) of one app: what each path did and stored. */
export interface SubmitPhase {
  action: string
  args: Record<string, unknown>
  six: { ok: boolean; error?: string; ids: string[]; rows: ReadRow[] }
  seven: { ok: boolean; error?: string; ids: string[]; rows: ReadRow[] }
  diff: string[]
}

export interface SubmitResult {
  /** Why the pass did not run (no format 6 source, no create action…): a note, not a failure. */
  skipped?: string
  create?: SubmitPhase
  edit?: SubmitPhase
  /** #VAPP-340: each port action's planned calls on both paths. */
  ports?: PortPhase[]
  notes: string[]
}

async function rowsOf(api: Api, page: Page, appId: string): Promise<ReadRow[]> {
  const { records } = await api<{ records: ReadRow[] }>(page, `apps.records.list`, { id: appId, limit: 500 }, `query`)
  return records.map((r) => ({ id: r.id, kind: r.kind, data: isObject(r.data) ? r.data : {}, createdBy: r.createdBy ?? null, authorId: r.authorId ?? null }))
}

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error)).split(`\n`)[0]!.slice(0, 400)

/** The rows a batch wrote, in write order (an upsert's id; a delete is skipped). */
const writtenRows = (writes: readonly { op: string }[], ids: readonly string[], rows: readonly ReadRow[]): ReadRow[] =>
  writes.flatMap((w, i) => (w.op === `upsert` && ids[i] ? [rows.find((r) => r.id === ids[i]) ?? { id: ids[i]!, kind: `(not readable)`, data: {}, createdBy: null, authorId: null }] : []))

/** Run one phase on both paths and compare what they stored. */
async function phase(api: Api, page: Page, appId: string, pkg6: Record<string, unknown>, app7: NonNullable<ReturnType<typeof expressApp>>, me: string, action: string, args6: Record<string, unknown>, args7: Record<string, unknown>): Promise<SubmitPhase> {
  const out: SubmitPhase = { action, args: args7, six: { ok: false, ids: [], rows: [] }, seven: { ok: false, ids: [], rows: [] }, diff: [] }
  let writes6: { op: string }[] = []
  // Format 6: eUI's runner over one snapshot, the writes as ONE batch (the web host's `records_batch`).
  const planned = runAction(pkg6, action, args6, { data: {}, me, now: Date.parse(PARITY_NOW) })
  if (`error` in planned) out.six.error = planned.error
  else if (`pending` in planned) out.six.error = `the action needs the answer of ${planned.pending.name} first (a call step's result): not run`
  else if (planned.plan.writes.length === 0) out.six.ok = true
  else {
    try {
      writes6 = planned.plan.writes
      const r = await api<{ ids: string[] }>(page, `apps.records.batch`, { id: appId, writes: planned.plan.writes })
      out.six = { ok: true, ids: r.ids, rows: [] }
    } catch (error) {
      out.six.error = errorText(error)
    }
  }
  // Format 7: the web host's runner (rows = what the member reads).
  let writes7: CommitWrite[] = []
  const rows = await rowsOf(api, page, appId)
  const ran = await runExpressAction(app7, appId, action, args7, {
    engine: await loadEngine(),
    rows,
    commit: async (writes, writeId) => {
      writes7 = writes
      const r = await api<{ ids: string[] }>(page, `apps.records.batch`, { id: appId, writes, writeId })
      out.seven.ids = r.ids
    },
    ui: () => undefined,
    failed: () => undefined,
    device: `express-check`,
    now: () => new Date(PARITY_NOW),
  })
  if (`error` in ran) out.seven.error = ran.error
  else out.seven.ok = true
  const after = await rowsOf(api, page, appId)
  out.six.rows = writtenRows(writes6, out.six.ids, after)
  out.seven.rows = writtenRows(writes7, out.seven.ids, after)
  if (out.six.ok !== out.seven.ok) out.diff.push(`outcome: format 6 ${out.six.ok ? `committed` : `refused (${out.six.error})`} ≠ format 7 ${out.seven.ok ? `committed` : `refused (${out.seven.error})`}`)
  if (out.six.ok && out.seven.ok) {
    if (out.six.rows.length !== out.seven.rows.length) out.diff.push(`rows written: format 6 ${out.six.rows.length} ≠ format 7 ${out.seven.rows.length}`)
    for (const [i, six] of out.six.rows.entries()) {
      const seven = out.seven.rows[i]
      if (seven) out.diff.push(...rowDiff(six, seven).map((d) => `row ${i + 1} (${six.kind}): ${d}`))
    }
  }
  return out
}

/** The submit pass of one imported app (`appId`), as the member on `page`. */
export async function submitParity(api: Api, page: Page, appId: string, me: string): Promise<SubmitResult> {
  const notes: string[] = []
  const { app } = await api<{ app: { package: unknown; express: unknown; expressHash?: string | null } }>(page, `apps.get`, { id: appId }, `query`)
  if (!isObject(app.package)) return { skipped: `no format 6 package (apps.package is empty): no client older than the cutover can run this app, nothing to compare`, notes }
  const pkg6 = app.package
  const app7 = expressApp(app.express, app.expressHash ?? null)
  if (!app7) return { skipped: `apps.express does not load (hostView refuses it)`, notes }
  const actions6 = isObject(pkg6.actions) ? pkg6.actions : {}
  const ports: PortPhase[] = []
  for (const { action, params } of portActions(app7.body)) {
    if (!Object.hasOwn(actions6, action)) {
      notes.push(`port action ${action}: format 6 has no such action`)
      continue
    }
    ports.push(await portParity(await loadEngine(), pkg6, app7, appId, me, action, portArgs(params)))
  }
  const main = mainActions(app7.body)
  if (!main.create) return { skipped: `no create action the check can fill (an insert whose params are scalars, enums or optional)`, ...(ports.length ? { ports } : {}), notes }
  const result: SubmitResult = { notes, ...(ports.length ? { ports } : {}) }
  const missing = (action: string) => (Object.hasOwn(actions6, action) ? null : `format 6 has no action "${action}" (format 7 does)`)
  const createMissing = missing(main.create.action)
  if (createMissing) {
    result.create = { action: main.create.action, args: {}, six: { ok: false, error: createMissing, ids: [], rows: [] }, seven: { ok: false, ids: [], rows: [] }, diff: [createMissing] }
    return result
  }
  // The format 6 params' `enum`s, else the one of a format 6 record field of the same name (where the value lands).
  const fieldEnums: Record<string, unknown> = {}
  for (const k of Object.values(isObject(pkg6.records) ? pkg6.records : {}))
    if (isObject(k) && isObject(k.schema) && isObject(k.schema.properties))
      for (const [name, f] of Object.entries(k.schema.properties)) if (isObject(f) && Array.isArray(f.enum)) fieldEnums[name] ??= { enum: f.enum }
  const six = (action: string) => {
    const params = isObject(actions6[action]) ? (actions6[action] as Record<string, unknown>).params : undefined
    const props = isObject(params) && isObject(params.properties) ? params.properties : {}
    return { properties: { ...fieldEnums, ...Object.fromEntries(Object.entries(props).filter(([, v]) => isObject(v) && Array.isArray(v.enum))) } }
  }
  const args = parityArgs(actionParams(app7.body, main.create.action), `create`, {}, six(main.create.action))
  result.create = await phase(api, page, appId, pkg6, app7, me, main.create.action, args, args)
  const refused = (p: SubmitPhase) => (!p.six.ok && !p.seven.ok ? `${p.action}: refused on both paths (nothing stored, nothing compared): format 6 "${p.six.error}", format 7 "${p.seven.error}"` : null)
  if (refused(result.create)) notes.push(refused(result.create)!)
  if (!main.edit) {
    notes.push(`no edit action (an update of a Ref<${main.create.kind}> param)`)
    return result
  }
  const editMissing = missing(main.edit.action)
  if (editMissing) {
    result.edit = { action: main.edit.action, args: {}, six: { ok: false, error: editMissing, ids: [], rows: [] }, seven: { ok: false, ids: [], rows: [] }, diff: [editMissing] }
    return result
  }
  const created = (p: SubmitPhase[`six`]) => p.rows.find((r) => kindName7(r.kind) === kindName7(main.create!.kind))?.id
  const id6 = created(result.create.six)
  const id7 = created(result.create.seven)
  if (!id6 || !id7) {
    notes.push(`edit ${main.edit.action} not run: the create left no ${main.create.kind} row on ${!id6 && !id7 ? `either path` : !id6 ? `format 6` : `format 7`}`)
    return result
  }
  const params = actionParams(app7.body, main.edit.action)
  const args6 = parityArgs(params, `edit`, { [main.create.kind]: id6 }, six(main.edit.action))
  const args7 = parityArgs(params, `edit`, { [main.create.kind]: id7 }, six(main.edit.action))
  const edit = await phase(api, page, appId, pkg6, app7, me, main.edit.action, args6, args7)
  // The edit compares the TARGET rows as stored after it (an update writes no new id).
  const after = await rowsOf(api, page, appId)
  const t6 = after.find((r) => r.id === id6)
  const t7 = after.find((r) => r.id === id7)
  if (edit.six.ok && edit.seven.ok && t6 && t7) {
    edit.six.rows = [t6]
    edit.seven.rows = [t7]
    edit.diff = rowDiff(t6, t7).map((d) => `edited ${t6.kind}: ${d}`)
  }
  edit.args = { ...args7, [main.edit.target]: `(the row each path created)` }
  result.edit = edit
  if (refused(edit)) notes.push(refused(edit)!)
  return result
}

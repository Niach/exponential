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
 * each created, then (#VAPP-337) its first PORT action (`portAction`: a
 * `pick`, an `open_edit`, a device or network call) on that row, an id
 * param holding the row's stored id as a Table's select passes it. The
 * inputs are realistic where a host could slip (`parityArgs`: a
 * uuid-shaped Text, decimals with cents, month-end dates). The stored rows
 * are read back (`apps.records.list`, computed fields included) and
 * compared field by field (`rowDiff`), and the SCREEN WRITES too (format 6
 * `set` vs format 7 `ui.setSurface`, `screenDiff`: a Dec as text, an
 * engine id). Nothing else runs: no `call` step (MCP, toasts); a format 7
 * port other than `ui` is a STUB (express-stub-ports.ts: the check holds no
 * real grant): its registered kind, a read answered with a placeholder of
 * its result type, its effects recorded and never sent (a kind with no
 * stub, or a format 6 call waiting for its answer, makes the phase a note,
 * not a finding): no mail, no device, no network.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import type { Page } from "@playwright/test"
import { runAction } from "@exponential_app/eui/host"
import { expressEngine, type ExpressEngine, type ExpressWasm } from "@exp/eengine/express"
import { kindName7 } from "@exp/eengine/express-host"
import { expressApp, runExpressAction, type CommitWrite } from "@exp/eengine/express-run"
import { stubAnswer, stubPortKinds } from "@/lib/apps/express-stub-ports"
import { PARITY_NOW, actionParams, hasOptionalDate, knownDifference, mainActions, parityArgs, portAction, rowDiff, screenDiff, type ReadRow, type ScreenSet } from "@/lib/apps/express-parity"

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
  six: { ok: boolean; error?: string; ids: string[]; rows: ReadRow[]; sets?: ScreenSet[] }
  seven: { ok: boolean; error?: string; ids: string[]; rows: ReadRow[]; sets?: ScreenSet[]; effects?: { port: string; op: string }[] }
  diff: string[]
  /** Differences the flag day accepts (`KNOWN_DIFFERENCES`): reported, never a failure. */
  known?: string[]
  /** Why a phase compared nothing (a port answer it needs): a note, not a finding. */
  note?: string
}

export interface SubmitResult {
  /** Why the pass did not run (no format 6 source, no create action…): a note, not a failure. */
  skipped?: string
  create?: SubmitPhase
  /** The create with every optional Date left "" (an empty date field). */
  createEmpty?: SubmitPhase
  edit?: SubmitPhase
  /** The app's id (`KNOWN_DIFFERENCES` match it). */
  app?: string
  /** #VAPP-337: the first port action, on the created row. */
  port?: SubmitPhase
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

/** The rows format 6 wrote in this app, by app id: format 7 never reads them. */
const sixWritten = new Map<string, Set<string>>()
const sixRows = (appId: string) => sixWritten.get(appId) ?? sixWritten.set(appId, new Set()).get(appId)!

/** Run one phase on both paths and compare what they stored. */
async function phase(
  api: Api,
  page: Page,
  appId: string,
  pkg6: Record<string, unknown>,
  app7: NonNullable<ReturnType<typeof expressApp>>,
  me: string,
  action: string,
  args6: Record<string, unknown>,
  args7: Record<string, unknown>,
  known: { six: string[]; seven: string[] } = { six: [], seven: [] },
  today: string = PARITY_NOW.slice(0, 10)
): Promise<SubmitPhase> {
  const out: SubmitPhase = { action, args: args7, six: { ok: false, ids: [], rows: [], sets: [] }, seven: { ok: false, ids: [], rows: [], sets: [], effects: [] }, diff: [] }
  let writes6: { op: string }[] = []
  // Format 6: eUI's runner over one snapshot, the writes as ONE batch (the web host's `records_batch`).
  const planned = runAction(pkg6, action, args6, { data: {}, me, now: Date.parse(PARITY_NOW) })
  if (`error` in planned) out.six.error = planned.error
  else if (`pending` in planned) out.six.error = `the action needs the answer of ${planned.pending.name} first (a call step's result): not run`
  else if (planned.plan.writes.length === 0) {
    out.six.ok = true
    out.six.sets = planned.plan.sets
  } else {
    try {
      writes6 = planned.plan.writes
      const r = await api<{ ids: string[] }>(page, `apps.records.batch`, { id: appId, writes: planned.plan.writes })
      out.six = { ok: true, ids: r.ids, rows: [], sets: planned.plan.sets }
      for (const id of r.ids) if (id) sixRows(appId).add(id)
    } catch (error) {
      out.six.error = errorText(error)
    }
  }
  // Format 7: the web host's runner (rows = what the member reads).
  let writes7: CommitWrite[] = []
  // Format 6 runs on `data: {}` and sees no rows; format 7 sees the app's
  // rows but never the ones format 6 wrote (both paths share one app: a
  // one-per-day rule would see the other path's row).
  const rows = (await rowsOf(api, page, appId)).filter((r) => !sixRows(appId).has(r.id))
  const ran = await runExpressAction(app7, appId, action, args7, {
    engine: await loadEngine(),
    rows,
    commit: async (writes, writeId) => {
      writes7 = writes
      const r = await api<{ ids: string[] }>(page, `apps.records.batch`, { id: appId, writes, writeId })
      out.seven.ids = r.ids
    },
    ui: (effect) => {
      if (effect.op === `setSurface`) out.seven.sets!.push({ path: String(effect.args.path ?? `/`), value: effect.args.value ?? null })
    },
    // The STUB of every port the check holds no grant for: the registered
    // kind, a read answered with a placeholder of its result type, an
    // effect recorded and never sent.
    portKinds: stubPortKinds(app7.body).portKinds,
    ports: (port, op) => stubAnswer(app7.body, port, op),
    effect: (entry) => out.seven.effects!.push({ port: entry.port, op: entry.op }),
    failed: () => undefined,
    device: `express-check`,
    now: () => new Date(PARITY_NOW),
    // The host's action inputs, as format 6's `me` and clock: the member, the run's day.
    inputs: () => ({ today, me }),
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
    out.diff.push(...screenDiff(out.six.sets ?? [], out.seven.sets ?? [], [...known.six, ...out.six.ids], [...known.seven, ...out.seven.ids]))
  }
  return out
}

/** The submit pass of one imported app (`appId`), as the member on `page`:
 *  a difference `KNOWN_DIFFERENCES` names moves to the phase's `known` and
 *  the notes (reported, never a failure). */
export async function submitParity(api: Api, page: Page, appId: string, me: string): Promise<SubmitResult> {
  const result = await submitPhases(api, page, appId, me)
  const app = result.app
  if (!app) return result
  const phases = [[`create`, result.create], [`create-empty`, result.createEmpty], [`edit`, result.edit], [`port`, result.port]] as const
  for (const [name, p] of phases) {
    if (!p) continue
    const keep: string[] = []
    for (const line of p.diff) {
      const k = knownDifference(app, p.action, name, line)
      if (!k) keep.push(line)
      else {
        ;(p.known ??= []).push(line)
        result.notes.push(`known difference (${k.reason}): ${line}`)
      }
    }
    p.diff = keep
  }
  return result
}

async function submitPhases(api: Api, page: Page, appId: string, me: string): Promise<SubmitResult> {
  const notes: string[] = []
  const { app } = await api<{ app: { package: unknown; express: unknown; expressHash?: string | null } }>(page, `apps.get`, { id: appId }, `query`)
  if (!isObject(app.package)) return { skipped: `no format 6 package (apps.package is empty): no client older than the cutover can run this app, nothing to compare`, notes }
  const pkg6 = app.package
  const app7 = expressApp(app.express, app.expressHash ?? null)
  if (!app7) return { skipped: `apps.express does not load (hostView refuses it)`, notes }
  const main = mainActions(app7.body)
  if (!main.create) return { skipped: `no create action the check can fill (an insert whose params are scalars, enums or optional)`, notes }
  const actions6 = isObject(pkg6.actions) ? pkg6.actions : {}
  const result: SubmitResult = { notes, app: app7.id }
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
  // The empty date field: every optional Date "" (the host's `today` is the
  // next day, so an app's one-per-day rule doesn't see the create above).
  const createParams = actionParams(app7.body, main.create.action)
  if (hasOptionalDate(createParams)) {
    const empty = parityArgs(createParams, `create`, {}, six(main.create.action), { emptyDates: true })
    const next = new Date(Date.parse(PARITY_NOW) + 86_400_000).toISOString().slice(0, 10)
    result.createEmpty = await phase(api, page, appId, pkg6, app7, me, main.create.action, empty, empty, { six: [], seven: [] }, next)
    if (refused(result.createEmpty)) notes.push(`empty dates: ${refused(result.createEmpty)!}`)
  }
  const created = (p: SubmitPhase[`six`]) => p.rows.find((r) => kindName7(r.kind) === kindName7(main.create!.kind))?.id
  const id6 = created(result.create.six)
  const id7 = created(result.create.seven)
  if (!main.edit) {
    notes.push(`no edit action (an update of a Ref<${main.create.kind}> param)`)
    if (id6 && id7) await portPhase(api, page, appId, pkg6, app7, me, result, main, id6, id7, six)
    return result
  }
  const editMissing = missing(main.edit.action)
  if (editMissing) {
    result.edit = { action: main.edit.action, args: {}, six: { ok: false, error: editMissing, ids: [], rows: [] }, seven: { ok: false, ids: [], rows: [] }, diff: [editMissing] }
    return result
  }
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
  await portPhase(api, page, appId, pkg6, app7, me, result, main, id6, id7, six)
  return result
}

/** #VAPP-337: the first port action on the row each path created (an id
 *  param holds that row's stored id, as a Table's select passes it). */
async function portPhase(
  api: Api,
  page: Page,
  appId: string,
  pkg6: Record<string, unknown>,
  app7: NonNullable<ReturnType<typeof expressApp>>,
  me: string,
  result: SubmitResult,
  main: ReturnType<typeof mainActions>,
  id6: string,
  id7: string,
  six: (action: string) => unknown
): Promise<void> {
  const port = portAction(app7.body, main)
  if (!port || !main.create) {
    result.notes.push(`no port action (an action calling a port whose params the check can fill)`)
    return
  }
  const actions6 = isObject(pkg6.actions) ? pkg6.actions : {}
  if (!Object.hasOwn(actions6, port.action)) {
    const d = `format 6 has no action "${port.action}" (format 7 does)`
    result.port = { action: port.action, args: {}, six: { ok: false, error: d, ids: [], rows: [] }, seven: { ok: false, ids: [], rows: [] }, diff: [d] }
    return
  }
  const params = actionParams(app7.body, port.action)
  const kind = main.create.kind
  const args6 = parityArgs(params, `port`, { [kind]: id6, row: id6 }, six(port.action))
  const args7 = parityArgs(params, `port`, { [kind]: id7, row: id7 }, six(port.action))
  const p = await phase(api, page, appId, pkg6, app7, me, port.action, args6, args7, { six: [id6], seven: [id7] })
  const missing = stubPortKinds(app7.body).missing
  p.args = Object.fromEntries(Object.entries(args7).map(([k, v]) => [k, v === id7 ? `(the row each path created)` : Array.isArray(v) && v.includes(id7) ? [`(the row each path created)`] : v]))
  // A read port the stub cannot answer (format 7 `portUnavailable`, format 6
  // a call waiting for its answer): nothing to compare, a note.
  const needsAnswer = (!p.seven.ok && /portUnavailable|portFailed|portKind/.test(p.seven.error ?? ``)) || /needs the answer/.test(p.six.error ?? ``)
  if (needsAnswer) {
    p.note = `${port.action}: needs a port answer the stub has not${missing.length ? ` (no stub for ${missing.join(`, `)})` : ``} (format 6 "${p.six.error ?? `committed`}", format 7 "${p.seven.error ?? `committed`}"): not compared`
    p.diff = []
    result.notes.push(p.note)
  } else if (!p.six.ok && !p.seven.ok) result.notes.push(`${port.action}: refused on both paths: format 6 "${p.six.error}", format 7 "${p.seven.error}"`)
  if (p.seven.effects?.length) result.notes.push(`${port.action}: stub port effects (not sent): ${p.seven.effects.map((e) => `${e.port}.${e.op}`).join(`, `)}`)
  result.port = p
}

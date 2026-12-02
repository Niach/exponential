// #VAPP-324 (docs/spec/apps.md A6, packages/eengine/fixtures/express-host.json):
// the web runs a format 7 app. The screens paint `hostView(envelope).view`
// through the existing app host; an `actions_<name>` press whose name is
// one of the envelope's actions runs the ENGINE (`@exp/eengine/express`,
// the committed wasm, lazy-loaded): the stored rows → `hostState`, one
// `run` with origin `gesture`, then a committed run's `hostChanges` go to
// `apps.records.commit` as ONE batch, and only then the `ui` port's effects
// apply (desktop `UiHost`: setSurface, toast, navigate). A rollback or a
// refusal = the failed-action toast with the package's message. Ports other
// than `ui` and `seq` answer `portUnavailable` on the web.
//
// Pure apart from the injected deps (engine, rows, commit, ui), so the run
// path is unit-tested against the time tracker's v7 envelope.
import { decText, hostChanges, hostState, hostView, refOf, type HostChange, type StoredRow } from "@exp/eengine/express-host"
import type { ExpressEngine, Invocation, PortAnswer, RunOutcome } from "@exp/eengine/express"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** A format 7 app as the web runs it: the envelope, its body, its action
 *  names and the screens' package (marked `express` for the host). */
export interface ExpressApp {
  envelope: Record<string, unknown>
  id: string
  /** `<id>@<hash>`: the engine's package name. */
  packageRef: string
  body: Record<string, unknown>
  actions: string[]
  view: Record<string, unknown> & { express: { actions: string[] } }
}

/** The envelope's app, or null (no envelope, or `hostView` refuses it). */
export function expressApp(envelope: unknown, hash?: string | null): ExpressApp | null {
  if (!isObject(envelope)) return null
  const projected = hostView(envelope)
  if (!(`ok` in projected)) return null
  const id = projected.id
  const contentHash = projected.hash ?? hash ?? ``
  return {
    envelope,
    id,
    packageRef: `${id}@${contentHash}`,
    body: envelope.body as Record<string, unknown>,
    actions: projected.actions,
    view: { ...projected.view, express: { actions: projected.actions } },
  }
}

type Param = { name: string; type: string }

/** The action's params (`body.actions.<name>.params`). */
function paramsOf(body: Record<string, unknown>, action: string): Param[] {
  const actions = isObject(body.actions) ? body.actions : {}
  const a = actions[action]
  if (!isObject(a) || !Array.isArray(a.params)) return []
  return a.params.filter((p): p is Param => isObject(p) && typeof p.name === `string` && typeof p.type === `string`)
}

/** One press arg → the engine's JSON form of the param's type (a Dec as
 *  decimal text, a Ref as its 32 hex, `""` for an optional non-text = null). */
function argValue(type: string, v: unknown): unknown {
  if (v === undefined || v === null) return null
  const optional = type.endsWith(`?`)
  const t = type.replace(/\?$/, ``)
  if (v === `` && optional && t !== `Text`) return null
  if (t === `Dec` || t === `Money`) {
    if (typeof v === `number`) return decText(v)
    if (typeof v === `string` && /^-?\d+(\.\d+)?$/.test(v.trim())) return v.trim()
    return v
  }
  if (t === `Int`) return typeof v === `string` && /^-?\d+$/.test(v.trim()) ? Number(v.trim()) : v
  if (t.startsWith(`Ref<`) && typeof v === `string`) return refOf(v)
  if (t === `DateTime` && typeof v === `string`) {
    const ms = Date.parse(v)
    return Number.isNaN(ms) ? v : new Date(ms).toISOString()
  }
  if (t.startsWith(`List<`) && Array.isArray(v)) return v.map((x) => argValue(t.slice(5, -1), x))
  return v
}

/** A press's args (the resolved event context) → the action's args: only
 *  its params, each in the engine's JSON form; a missing one is null. */
export function engineArgs(body: Record<string, unknown>, action: string, args: Record<string, unknown>): Record<string, unknown> {
  return Object.fromEntries(paramsOf(body, action).map((p) => [p.name, argValue(p.type, args[p.name])]))
}

/** 64 hex from the platform CSPRNG (the run's `rand`). */
export function randHex(): string {
  const bytes = new Uint8Array(32)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => b.toString(16).padStart(2, `0`)).join(``)
}

/** One write of `apps.records.commit` (`RecordBatchWrite`). */
export type CommitWrite = { op: `upsert`; kind: string; data: Record<string, unknown>; id?: string; newId?: string } | { op: `delete`; id: string }

/** The boundary's changes → the commit's writes: insert = an upsert with
 *  `newId`, update = an upsert of `id`, delete = a delete of `id`. */
export function commitWrites(changes: readonly HostChange[]): CommitWrite[] {
  return changes.map((c) =>
    c.op === `insert` ? { op: `upsert`, kind: c.kind, data: c.data, newId: c.id } : c.op === `update` ? { op: `upsert`, kind: c.kind, id: c.id, data: c.data } : { op: `delete`, id: c.id }
  )
}

/** The declared port's kind (`body.ports.<port>.kind`). */
const portKind = (body: Record<string, unknown>, port: string): string | null => {
  const ports = isObject(body.ports) ? body.ports : {}
  const p = ports[port]
  return isObject(p) && typeof p.kind === `string` ? p.kind : null
}

/** The web answers no host port (no `read`/`reserve` port lives here yet). */
export const webPorts = (): PortAnswer => ({ error: `portUnavailable` })

export type UiEffect = { op: string; args: Record<string, unknown> }

export interface ExpressRunDeps {
  engine: ExpressEngine
  /** The app's stored rows (`app_records`, the viewer's synced ones). */
  rows: readonly StoredRow[]
  /** `apps.records.commit` with the writes, in ONE call. */
  commit: (writes: CommitWrite[], writeId: string) => Promise<void>
  /** A `ui` effect, right after the commit. */
  ui: (effect: UiEffect) => void
  /** The failed-action toast (the package's message, else the code). */
  failed: (message: string) => void
  device: string
  now?: () => Date
  rand?: () => string
  writeId?: () => string
}

export type ExpressRunResult = { ok: true; writes: CommitWrite[] } | { error: string }

const sameJson = (a: unknown, b: unknown) => JSON.stringify(a ?? []) === JSON.stringify(b ?? [])

/** Run one press of `action` (origin `gesture`) to the end: engine, commit, ui. */
export async function runExpressAction(app: ExpressApp, appId: string, action: string, args: Record<string, unknown>, deps: ExpressRunDeps): Promise<ExpressRunResult> {
  const fail = (message: string): ExpressRunResult => {
    deps.failed(message)
    return { error: message }
  }
  const state = hostState({ body: app.body, rows: deps.rows })
  const invocation: Invocation = {
    action,
    args: engineArgs(app.body, action, args),
    origin: `gesture`,
    now: (deps.now?.() ?? new Date()).toISOString(),
    rand: deps.rand?.() ?? randHex(),
    device: deps.device,
  }
  let outcome: RunOutcome
  try {
    outcome = deps.engine.run({ package: app.packageRef, body: app.body, state, invocation }, webPorts)
  } catch (error) {
    return fail(error instanceof Error ? error.message : String(error))
  }
  if (outcome.outcome !== `committed`) return fail(outcome.message ?? outcome.code)
  // `seq` lives in the engine state (`$seq`), which the web does not store
  // yet: a number drawn here would be drawn again next time.
  if (!sameJson(state[`$seq`], outcome.state[`$seq`])) return fail(`portUnavailable`)
  const ui: UiEffect[] = []
  for (const entry of outcome.outbox) {
    if (portKind(app.body, entry.port) !== `ui`) return fail(`portUnavailable`)
    ui.push({ op: entry.op, args: isObject(entry.args) ? entry.args : {} })
  }
  const writes = commitWrites(hostChanges({ app: appId, body: app.body, rows: deps.rows, post: outcome.state }).changes)
  if (writes.length) {
    try {
      await deps.commit(writes, deps.writeId?.() ?? crypto.randomUUID())
    } catch (error) {
      return fail(error instanceof Error ? error.message : String(error))
    }
  }
  for (const effect of ui) deps.ui(effect)
  return { ok: true, writes }
}

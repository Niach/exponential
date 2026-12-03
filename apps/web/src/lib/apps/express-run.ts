// #VAPP-324 (docs/spec/apps.md A6, packages/eengine/fixtures/express-host.json):
// the web runs a format 7 app. The screens paint `hostView(envelope).view`
// through the existing app host; an `actions_<name>` press whose name is
// one of the envelope's actions runs the ENGINE (`@exp/eengine/express`,
// the committed wasm, lazy-loaded): the stored rows → `hostState`, the press's args → `hostArgs`, one
// `run` with origin `gesture`, then a committed run's `hostChanges` go to
// `apps.records.batch` as ONE transaction (PascalCase kinds: the server maps them), and only then the `ui` port's effects
// apply (desktop `UiHost`: setSurface, toast, navigate). A rollback or a
// refusal = the failed-action toast with the package's message. Ports other
// than `ui` and `seq` answer `portUnavailable` on the web.
//
// Pure apart from the injected deps (engine, rows, commit, ui), so the run
// path is unit-tested against the time tracker's v7 envelope.
import { hostArgs, hostChanges, hostState, hostView, type HostChange, type StoredRow } from "@exp/eengine/express-host"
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
  /** `hostView`'s `engineBody`: the keys engine 1 parses. */
  engineBody: Record<string, unknown>
  actions: string[]
  /** `hostView`'s view (marked `express: {actions}` for the host's validator). */
  view: Record<string, unknown>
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
    engineBody: projected.engineBody,
    actions: projected.actions,
    view: projected.view,
  }
}

/** 64 hex from the platform CSPRNG (the run's `rand`). */
export function randHex(): string {
  const bytes = new Uint8Array(32)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => b.toString(16).padStart(2, `0`)).join(``)
}

/** One write of `apps.records.batch` (`commitRecordBatch`'s `RecordBatchWrite`). */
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
  /** `apps.records.batch` with the writes, in ONE call. */
  commit: (writes: CommitWrite[], writeId: string) => Promise<void>
  /** A `ui` effect, right after the commit. */
  ui: (effect: UiEffect) => void
  /** The failed-action toast (the package's message, else the code). */
  failed: (message: string) => void
  device: string
  /** The port kinds beyond the engine's built-ins (none on the web yet; a check's stub). */
  portKinds?: Record<string, unknown>
  /** The `read`/`reserve` ports' answers (default `webPorts`: none on the web). */
  ports?: (port: string, op: string, args: unknown, pkg: string) => PortAnswer
  /** An effect of a port other than `ui` (default: none on the web, the run
   *  fails `portUnavailable`); a check's stub records it, after the commit. */
  effect?: (entry: { port: string; op: string; args: unknown }) => void
  /** #VAPP-328: the action inputs at `now` (`hostArgs`): the team's today, the member. */
  inputs?: (now: Date) => { today?: string; me?: string }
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
  const now = deps.now?.() ?? new Date()
  const invocation: Invocation = {
    action,
    args: hostArgs({ body: app.body, action, args, rows: deps.rows, inputs: { now: now.toISOString(), ...deps.inputs?.(now) } }),
    origin: `gesture`,
    now: now.toISOString(),
    rand: deps.rand?.() ?? randHex(),
    device: deps.device,
  }
  let outcome: RunOutcome
  try {
    outcome = deps.engine.run({ package: app.packageRef, body: app.engineBody, ...(deps.portKinds ? { portKinds: deps.portKinds } : {}), state, invocation, screenForms: true }, deps.ports ?? webPorts)
  } catch (error) {
    return fail(error instanceof Error ? error.message : String(error))
  }
  if (outcome.outcome !== `committed`) return fail(outcome.message ?? outcome.code)
  // `seq` lives in the engine state (`$seq`), which the web does not store
  // yet: a number drawn here would be drawn again next time.
  if (!sameJson(state[`$seq`], outcome.state[`$seq`])) return fail(`portUnavailable`)
  const ui: UiEffect[] = []
  const other: { port: string; op: string; args: unknown }[] = []
  for (const entry of outcome.outbox) {
    if (portKind(app.body, entry.port) !== `ui`) {
      if (!deps.effect) return fail(`portUnavailable`)
      other.push({ port: entry.port, op: entry.op, args: entry.args })
      continue
    }
    // #VAPP-337: the screens' JSON forms (a Dec a number, a Ref the stored uuid).
    const args = entry.screenArgs ?? entry.args
    ui.push({ op: entry.op, args: isObject(args) ? args : {} })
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
  for (const entry of other) deps.effect?.(entry)
  return { ok: true, writes }
}

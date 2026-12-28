// #VAPP-324 (docs/spec/apps.md A6, fixtures/express-host.json): one action of
// a FORMAT 7 app over its stored records, the one way every TypeScript host
// runs it (the web app, its server's agents, the exported web app), as crate
// eengine-plan is for the Rust hosts. The screens paint `hostView(envelope).view`;
// an `actions_<name>` press whose name is one of the envelope's actions runs
// the ENGINE (`./express`, the committed wasm): the stored rows → `hostState`,
// the press's args → `hostArgs`, one `run`, then a committed run's
// `hostChanges` land as ONE batch and only then the `ui` port's effects apply
// (setSurface, toast, navigate; a host with devices sets
// before the calls, as their dialogs may be closed). A dialog the person closed ends the action without
// a message: a read's lands nothing, an effect's keeps the commit. A rollback or a refusal = the failed-action
// toast with the package's message. The ports a host answers beside `ui`:
// `exponential` (#VAPP-340, express-host.json `portCallCases`/`outboxCases`)
// and the device kinds it serves (#AOS-3, device-ports.json): each call is one
// host function behind the host's `gate`: a `read` op during the run (the run
// replays with the answers it has, `replayPorts`), an effect gated before the
// commit and run after it, before the `ui` effects. Any other port
// answers `portUnavailable`, and an action that draws a `seq` number is refused
// (`SEQ_REFUSED`: no host stores the numbers yet).
//
// Pure apart from the injected deps (engine, rows, commit, ui).
import { HOST_PORT_KINDS, SEQ_REFUSED, hostArgs, hostFunctions, hostChanges, hostPortCall, hostState, hostView, replayPorts, type HostCall, type HostChange, type PortKinds, type StoredRow } from "./express-host"
import type { ExpressEngine, Invocation, PortAnswer, RunOutcome } from "./express"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** A format 7 app as a host runs it: the envelope, its body, its action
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
  /** #AOS-3: the device port kinds the host serves. */
  devices: PortKinds
}

/** The envelope's app, or null (no envelope, or `hostView` refuses it);
 *  `devices` = the device port kinds the host serves (`deviceKinds`). */
export function expressApp(envelope: unknown, hash?: string | null, devices: PortKinds = {}): ExpressApp | null {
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
    // #VAPP-340: the screens' direct `exponential_*` calls the body declares
    // run as format 6 ran them (`hostFunctions`: grants, else the consent card).
    view: { ...projected.view, functions: hostFunctions(envelope.body, devices) },
    devices,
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

const same = (a: unknown, b: unknown): boolean => a === b || JSON.stringify(a) === JSON.stringify(b)

/** The declared port's kind (`body.ports.<port>.kind`). */
const portKind = (body: Record<string, unknown>, port: string): string | null => {
  const ports = isObject(body.ports) ? body.ports : {}
  const p = ports[port]
  return isObject(p) && typeof p.kind === `string` ? p.kind : null
}

/** A host without a `gate` and a `call` answers no `read`/`reserve` port. */
export const webPorts = (): PortAnswer => ({ error: `portUnavailable` })

/** #VAPP-340: past this many `read` answers a run stops (a loop that never settles). */
export const MAX_PORT_READS = 32

export type UiEffect = { op: string; args: Record<string, unknown> }

export interface ExpressRunDeps {
  engine: ExpressEngine
  /** The app's stored rows (`app_records`, the viewer's synced ones). */
  rows: readonly StoredRow[]
  /** The rows as they are now: a run is planned over them before it lands (default: `rows` stand). */
  reload?: () => Promise<readonly StoredRow[]>
  /** One landing (the last plan and its commit) at a time, never a dialog. */
  exclusive?: <T>(landing: () => Promise<T>) => Promise<T>
  /** `apps.records.batch` with the writes, in ONE call. */
  commit: (writes: CommitWrite[], writeId: string) => Promise<void>
  /** A `ui` effect, right after the commit. */
  ui: (effect: UiEffect) => void
  /** The failed-action toast (the package's message, else the code). */
  failed: (message: string) => void
  device: string
  /** #VAPP-340: a port call's gate (for `exponential` the app's grants, else
   *  the consent card): null = allowed, else why not. Absent = the port is
   *  unavailable (nothing reaches Exponential). */
  gate?: (call: HostCall) => Promise<string | null>
  /** #VAPP-340: run an allowed call (`exponential`: a tools/call as the viewer; a device's tool); its answer, or a throw. */
  call?: (call: HostCall) => Promise<unknown>
  /** A host with devices: did the person close that call's dialog (`cancelled` of ./tools)? */
  cancelled?: (name: string, answer: unknown) => boolean
  /** The port kinds beyond the engine's built-ins (the host's are `HOST_PORT_KINDS`; a check's stub adds its own). */
  portKinds?: Record<string, unknown>
  /** The `read`/`reserve` ports' answers (a check's stub; default: the `exponential` replay, else `webPorts`). */
  ports?: (port: string, op: string, args: unknown, pkg: string) => PortAnswer
  /** An effect of a port other than `ui` (default: none on the web, the run
   *  fails `portUnavailable`); a check's stub records it, after the commit. */
  effect?: (entry: { port: string; op: string; args: unknown }) => void
  /** #VAPP-328: the action inputs at `now` (`hostArgs`): the team's today, the member. */
  inputs?: (now: Date) => { today?: string; me?: string }
  now?: () => Date
  rand?: () => string
  writeId?: () => string
  /** #VAPP-347: the run's origin (default `gesture`: a press; an app
   *  handler the server runs on an event is `trigger`). */
  origin?: Invocation[`origin`]
}

export type ExpressRunResult = { ok: true; writes: CommitWrite[]; calls: HostCall[] } | { error: string }

/** Run one press of `action` (origin `gesture`, or `deps.origin`) to the end: engine, commit, ui. */
export async function runExpressAction(app: ExpressApp, appId: string, action: string, args: Record<string, unknown>, deps: ExpressRunDeps): Promise<ExpressRunResult> {
  const fail = (message: string): ExpressRunResult => {
    deps.failed(message)
    return { error: message }
  }
  const now = deps.now?.() ?? new Date()
  const rand = deps.rand?.() ?? randHex()
  const serves = !!deps.gate && !!deps.call
  /** One engine run over `rows` with the reads answered so far: its outcome, or the read it waits for. */
  const step = (rows: readonly StoredRow[], answers: readonly PortAnswer[]): { outcome: RunOutcome; pending: HostCall | null } => {
    const replay = replayPorts(app.body, answers, app.devices)
    const invocation: Invocation = {
      action,
      args: hostArgs({ body: app.body, action, args, rows, inputs: { now: now.toISOString(), ...deps.inputs?.(now) } }),
      origin: deps.origin ?? `gesture`,
      now: now.toISOString(),
      rand,
      device: deps.device,
    }
    const outcome = deps.engine.run(
      { package: app.packageRef, body: app.engineBody, portKinds: { ...HOST_PORT_KINDS, ...app.devices, ...deps.portKinds }, state: hostState({ body: app.body, rows }), invocation, screenForms: true },
      deps.ports ?? (serves ? replay.ports : webPorts)
    )
    return { outcome, pending: deps.ports ? null : replay.pending() }
  }
  let rows = deps.rows
  const asked: HostCall[] = []
  const answers: PortAnswer[] = []
  let outcome: RunOutcome
  try {
    for (;;) {
      const next = step(rows, answers)
      outcome = next.outcome
      if (!next.pending) break
      // A `read` of a port this host serves: gate it, run it, run again with its answer.
      if (answers.length >= MAX_PORT_READS) return fail(`portFailed`)
      const refused = await deps.gate!(next.pending)
      if (refused !== null) return fail(refused)
      const result = (await deps.call!(next.pending)) ?? null
      if (deps.cancelled?.(next.pending.function, result)) return { ok: true, writes: [], calls: [] }
      asked.push(next.pending)
      answers.push({ result })
    }
  } catch (error) {
    return fail(error instanceof Error ? error.message : String(error))
  }
  /** What the run lands, planned over the records as they are now (a dialog,
   *  another action) if it still asks for the same; throws why nothing lands. */
  const land = async () => {
    const fresh = deps.reload ? await deps.reload() : rows
    if (!same(fresh, rows)) {
      rows = fresh
      if (asked.some((call, i) => !same(step(rows, answers.slice(0, i)).pending, call))) throw new Error(`failed`)
      const again = step(rows, answers)
      if (again.pending) throw new Error(`failed`)
      outcome = again.outcome
    }
    if (outcome.outcome !== `committed`) throw new Error(outcome.message ?? outcome.code)
    // `seq` lives in the engine state (`$seq`), which no host stores
    // yet: a number drawn here would be drawn again next time.
    if (Array.isArray(outcome.state[`$seq`]) && outcome.state[`$seq`].length) throw new Error(SEQ_REFUSED)
    // The outbox (express-host.json `outboxCases`): `ui` effects in the
    // screens' JSON forms (#VAPP-337 `screenArgs`), the served ports' calls
    // (`hostPortCall`), anything else `portUnavailable` (a check's stub
    // records it through `effect`).
    const ui: UiEffect[] = []
    const calls: HostCall[] = []
    const other: { port: string; op: string; args: unknown }[] = []
    for (const entry of outcome.outbox) {
      const kind = portKind(app.body, entry.port)
      const shown = entry.screenArgs ?? entry.args
      if (kind === `ui`) {
        ui.push({ op: entry.op, args: isObject(shown) ? shown : {} })
        continue
      }
      if (serves && kind !== null && (kind === `exponential` || Object.hasOwn(app.devices, kind))) {
        const c = hostPortCall({ body: app.body, devices: app.devices, port: entry.port, op: entry.op, args: shown })
        if (`error` in c) throw new Error(c.error)
        calls.push(c)
        continue
      }
      if (!deps.effect) throw new Error(`portUnavailable`)
      other.push({ port: entry.port, op: entry.op, args: entry.args })
    }
    // Every call is allowed BEFORE anything lands, as format 6 gated its calls.
    for (const c of calls) {
      const refused = await deps.gate!(c)
      if (refused !== null) throw new Error(refused)
    }
    const writes = commitWrites(hostChanges({ app: appId, body: app.body, rows, post: outcome.state }).changes)
    if (writes.length) await deps.commit(writes, deps.writeId?.() ?? crypto.randomUUID())
    return { writes, calls, ui, other }
  }
  let landed: Awaited<ReturnType<typeof land>>
  try {
    landed = await (deps.exclusive ? deps.exclusive(land) : land())
  } catch (error) {
    return fail(error instanceof Error ? error.message : String(error))
  }
  const { writes, calls, ui, other } = landed
  const first = deps.cancelled ? ui.filter((e) => e.op === `setSurface`) : []
  for (const effect of first) deps.ui(effect)
  for (const c of calls) {
    try {
      const answer = await deps.call!(c)
      if (deps.cancelled?.(c.function, answer)) return { ok: true, writes, calls }
    } catch (error) {
      return fail(error instanceof Error ? error.message : String(error))
    }
  }
  for (const effect of ui) if (!first.includes(effect)) deps.ui(effect)
  for (const entry of other) deps.effect?.(entry)
  return { ok: true, writes, calls }
}

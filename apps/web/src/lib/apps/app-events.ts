// #VAPP-347 (event core P4, plan #VAPP-346; docs/spec/apps.md §7.0;
// @exp/eengine fixtures/express-events.json): the ONE subscribe → run of an
// app on the team event log. Every committed event reaches `onEventCommitted`
// (emitEventInTx schedules it; it waits until the row is visible, so a
// rolled-back event runs nothing), and the watchdog's `catchUpAppEvents`
// re-reads each app's log from its cursor (a restart, a crash between commit
// and dispatch). For each app of the event's team:
//   - its record triggers (#EXP-1829 `agents.triggers` kind `record`) fire
//     from its own `app.<slug>.record.<op>` events (the row read by id,
//     deleted ones included): a record write no longer calls them directly;
//   - its `on` APP handlers (no `$params`, a `run`) run their action on the
//     server (`matchHandlers` with `params: null`): the engine over the
//     app's rows as its owner (the sponsor every app trigger runs as), origin
//     `trigger`, its `exponential` calls behind the app's grants (a call no
//     owner granted is refused, like an automation's), audited
//     `automation:on_<index>` and counted in the app's 30 a minute.
// Each (app, seq, handler) is claimed once (`app_event_runs`), so the
// post-commit path, the catch-up and a second process never run one twice.
// The loop guard: whatever a run writes or emits is stamped `run:<appId>`
// (`runInAutomation`), and such an event runs nothing here.
// Webhook deliveries (`hook.<slug>.<hook>`) are dispatched by the delivery
// itself (`dispatchHookEvent`): the body is the run's input and never lands
// on the log, so the catch-up skips them.
import { and, asc, desc, eq, inArray, isNull, lt, sql } from "drizzle-orm"
import { appEventDescriptors, matchHandlers, type Fire, type LogEvent } from "@exp/eengine/express-events"
import { rateAllows } from "@exp/emcp/automations"
import { grantAllows, parseActionName } from "@exp/domain-contract/app-actions"
import { nounCall } from "@exp/mcp-apps/tool-names"
import type { StoredRow } from "@exp/eengine/express-host"
import { db } from "@/db/connection"
import { agents, appEventCursors, appEventRuns, apps, events, teams, users, type Event } from "@/db/schema"
import { runInAutomation, type RecordTriggerOp } from "@/lib/apps/automation-scope"
import { expressApp, runExpressAction, type ExpressRunResult } from "@/lib/apps/express-run"
import { appBaseUrl } from "@/lib/notification-email-policy"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** An app the dispatcher reads for a team: its published body's `on`, and
 *  whether its agent has record triggers. */
export interface ListeningApp {
  id: string
  slug: string
  teamId: string
  /** The published format 7 envelope (`apps.express`), null = none. */
  envelope: Record<string, unknown> | null
  body: Record<string, unknown>
  recordTriggers: boolean
}

const RECORD_EVENT = /^app\.([a-z0-9-]+)\.record\.(create|update|delete)$/
/** Per-team cache of the listening apps (a publish or a trigger edit shows
 *  within this window). */
const CACHE_MS = 5_000
const cache = new Map<string, { at: number; apps: Promise<ListeningApp[]> }>()

/** The apps of `teamId` with an `on` handler or a record trigger. */
export function listeningApps(teamId: string, now = Date.now()): Promise<ListeningApp[]> {
  const hit = cache.get(teamId)
  if (hit && now - hit.at < CACHE_MS) return hit.apps
  const load = (async () => {
    const rows = await db
      .select({ id: apps.id, slug: apps.slug, teamId: apps.teamId, express: apps.express, triggers: agents.triggers })
      .from(apps)
      .leftJoin(agents, eq(agents.id, apps.agentId))
      .where(and(eq(apps.teamId, teamId), isNull(apps.deletedAt)))
    return rows.flatMap((r) => {
      const envelope = isObject(r.express) ? r.express : null
      const body = envelope && isObject(envelope.body) ? envelope.body : {}
      const handlers = Array.isArray(body.on) && body.on.length > 0
      const recordTriggers = (r.triggers ?? []).some((t) => t?.kind === `record` && t.enabled !== false)
      return handlers || recordTriggers ? [{ id: r.id, slug: r.slug, teamId: r.teamId, envelope, body, recordTriggers }] : []
    })
  })()
  load.catch(() => cache.delete(teamId))
  cache.set(teamId, { at: now, apps: load })
  return load
}

/** Tests: drop the cache. */
export function forgetListeningApps(): void {
  cache.clear()
}

/** A log row as the handlers read it. */
export function logEvent(row: Pick<Event, `seq` | `name` | `boardId` | `subject` | `origin` | `payload`>): LogEvent {
  return { seq: row.seq, name: row.name, boardId: row.boardId, subject: row.subject, origin: row.origin, payload: row.payload ?? {} }
}

/** Claims one (app, seq, handler): true = this caller runs it. */
async function claim(appId: string, seq: number, handler: string): Promise<boolean> {
  const [row] = await db.insert(appEventRuns).values({ appId, seq, handler }).onConflictDoNothing().returning({ seq: appEventRuns.seq })
  return !!row
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

/** The post-commit dispatch of one emitted row (`emitEventInTx`). */
export async function onEventCommitted(row: Event): Promise<void> {
  if (row.name.startsWith(`hook.`) || row.origin?.startsWith(`run:`)) return
  const listening = await listeningApps(row.teamId)
  if (listening.length === 0) return
  // Visible = committed; a rolled-back event runs nothing.
  for (let attempt = 0; ; attempt++) {
    const [seen] = await db.select({ id: events.id }).from(events).where(eq(events.id, row.id)).limit(1)
    if (seen) break
    if (attempt >= 20) return
    await sleep(250)
  }
  await dispatchEvent(row, listening)
}

export interface HandlerRun {
  app: string
  handler: string
  status: string
}

/** One committed event into every listening app of its team. */
export async function dispatchEvent(row: Event, listening: readonly ListeningApp[], extra?: Record<string, unknown>): Promise<HandlerRun[]> {
  if (row.origin?.startsWith(`run:`)) return []
  const ran: HandlerRun[] = []
  const record = RECORD_EVENT.exec(row.name)
  const payload = (row.payload ?? {}) as Record<string, unknown>
  for (const app of listening) {
    if (record && app.recordTriggers && record[1] === app.slug && payload.appId === app.id && (await claim(app.id, row.seq, `triggers`))) {
      ran.push({ app: app.slug, handler: `triggers`, status: await fireRecordTriggers(app, record[2] as RecordTriggerOp, payload, row.sessionId) })
    }
    const event = logEvent(row)
    for (const fire of matchHandlers({ app: { slug: app.slug }, body: app.body, event, params: null })) {
      if (!fire.run || !(await claim(app.id, row.seq, `on:${fire.handler}`))) continue
      ran.push({ app: app.slug, handler: `on:${fire.handler}`, status: await runHandler(app, fire, row, extra) })
    }
  }
  return ran
}

/** The record triggers of an app's own record event: the row as it is now
 *  (a delete's last data), the event's session for the agent loop guard. */
async function fireRecordTriggers(app: ListeningApp, op: RecordTriggerOp, payload: Record<string, unknown>, sessionId: string | null): Promise<string> {
  if (typeof payload.recordId !== `string` || typeof payload.kind !== `string`) return `skipped`
  const { recordForEvent } = await import(`@/lib/apps/records-service`)
  const data = await recordForEvent(app, payload.recordId)
  const { fireRecordAutomations } = await import(`@/lib/apps/automations`)
  const n = await fireRecordAutomations(app.id, payload.kind, op, { ...(data ?? {}), id: payload.recordId }, sessionId)
  return n > 0 ? `ok` : `skipped`
}

/** The engine runs an action with origin `trigger` only when it has an `on`
 *  (eengine-core `run`); a body handler's `run` IS its trigger, so the
 *  engine body the server hands it carries one (the handler's event). */
export function triggerRunnable<T extends { engineBody: Record<string, unknown> }>(app: T | null, action: string | null): T | null {
  if (!app || !action) return app
  const actions = isObject(app.engineBody.actions) ? app.engineBody.actions : {}
  const target = actions[action]
  if (!isObject(target) || (Array.isArray(target.on) && target.on.length > 0)) return app
  return { ...app, engineBody: { ...app.engineBody, actions: { ...actions, [action]: { ...target, on: [{ event: `on` }] } } } }
}

/** The app's rows the run reads, as its owner may read them (the engine's
 *  state; at most this many). */
const RUN_ROWS_MAX = 5_000

/** One app handler: the engine runs `fire.run` (origin `trigger`) as the
 *  app's owner; its writes and calls carry `run:<appId>`. */
export async function runHandler(app: ListeningApp, fire: Fire, row: Event, extra?: Record<string, unknown>): Promise<string> {
  const { loadAutomationApp, sponsorOf, runsLastMinute, auditFiring } = await import(`@/lib/apps/automations`)
  const full = await loadAutomationApp(app.id)
  if (!full) return `skipped`
  const name = `on_${fire.handler}`
  const tool = `action:${fire.run}`
  const startedAt = Date.now()
  const input = { event: row.name, seq: row.seq }
  if (!rateAllows(await runsLastMinute(app.id))) {
    await auditFiring(full, name, tool, full.ownerId, `denied`, `rateLimited`, startedAt, input)
    return `denied`
  }
  const sponsor = await sponsorOf(full)
  if (`paused` in sponsor) {
    await auditFiring(full, name, tool, full.ownerId, `denied`, sponsor.paused, startedAt, input)
    return `denied`
  }
  const express = triggerRunnable(expressApp(app.envelope), fire.run)
  const [user] = await db.select().from(users).where(eq(users.id, sponsor.userId)).limit(1)
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, app.teamId)).limit(1)
  if (!express || !user || !team || !fire.run) {
    await auditFiring(full, name, tool, sponsor.userId, `failed`, `notRunnable`, startedAt, input)
    return `failed`
  }
  const [{ serverEngine }, { listRecords, commitRecordBatch, teamToday }, { callExponentialTool }] = await Promise.all([
    import(`@/lib/apps/express-migrate/engine-check`),
    import(`@/lib/apps/records-service`),
    import(`@/lib/emcp/apps-broker`),
  ])
  const ctx = { user, request: new Request(`${appBaseUrl()}/api/mcp/apps`), teamId: app.teamId, teamSlug: team.slug }
  let error: string | null = null
  const result: ExpressRunResult = await runInAutomation({ appId: app.id, name }, async () => {
    const listed = await listRecords(sponsor.userId, { id: app.id }, { limit: RUN_ROWS_MAX, offset: 0 })
    const rows = listed.records as unknown as StoredRow[]
    const today = await teamToday(app.teamId)
    return runExpressAction(express, app.id, fire.run!, { ...fire.args, ...(extra ?? {}) }, {
      engine: await serverEngine(),
      rows,
      origin: `trigger`,
      device: `server`,
      commit: async (writes, writeId) => {
        await commitRecordBatch(sponsor.userId, { id: app.id }, writes, db, writeId, `action`, app.id)
      },
      ui: () => {},
      failed: (message) => {
        error = message
      },
      // An automation's rule: only what an owner granted the app runs.
      gate: async (call) => (grantAllows(full.grantedTools, call.function, call.args) ? null : `notGranted`),
      call: async (call) => {
        const target = parseActionName(call.function)
        if (!target) throw new Error(`unknown function ${call.function}`)
        const routed = nounCall(target.tool, target.op ? { ...call.args, op: target.op } : call.args)
        const answer = await callExponentialTool(ctx, app.id, routed.name, routed.args)
        if (answer.isError) throw new Error(String((answer.content as Array<{ text?: string }> | undefined)?.[0]?.text ?? `the call failed`).slice(0, 500))
        const text = (answer.content as Array<{ type: string; text?: string }> | undefined)?.find((c) => c.type === `text`)?.text
        try {
          return answer.structuredContent ?? (text ? JSON.parse(text) : null)
        } catch {
          return text ?? null
        }
      },
      inputs: () => ({ ...(today ? { today } : {}), me: sponsor.userId }),
    })
  }).catch((e: unknown) => ({ error: e instanceof Error ? e.message : String(e) }))
  const status = `ok` in result ? `ok` : `failed`
  await auditFiring(full, name, tool, sponsor.userId, status, `ok` in result ? null : (error ?? result.error).slice(0, 128), startedAt, input)
  return status
}

/** A verified webhook delivery's event, dispatched now with its body (the
 *  run's `body` arg; never on the log). */
export async function dispatchHookEvent(row: Event, body: unknown): Promise<HandlerRun[]> {
  const listening = (await listeningApps(row.teamId)).filter((a) => a.id === (row.payload as { appId?: unknown } | null)?.appId)
  return dispatchEvent(row, listening, { body })
}

const CATCH_UP_BATCH = 500

/** The watchdog's catch-up: each listening app's log after its cursor, in
 *  the log's reading order (express-events.json `replayHandlers`; P1's
 *  (tx_id, seq): only rows of transactions older than every running one, so
 *  a row that commits after a higher seq is never stepped over), the claims
 *  deduping what the post-commit path ran; the cursor moves to the last row
 *  read. */
export async function catchUpAppEvents(now = new Date()): Promise<number> {
  const teamRows = await db.selectDistinct({ teamId: apps.teamId }).from(apps).where(isNull(apps.deletedAt))
  let ran = 0
  for (const { teamId } of teamRows) {
    const listening = await listeningApps(teamId, now.getTime())
    if (listening.length === 0) continue
    const cursors = await db.select().from(appEventCursors).where(inArray(appEventCursors.appId, listening.map((a) => a.id)))
    const byApp = new Map(cursors.map((c) => [c.appId, c]))
    for (const app of listening) {
      const cursor = byApp.get(app.id)
      if (!cursor) {
        // A new listener starts at the log's head: it hears what comes after it.
        const [head] = await db
          .select({ txId: events.txId, seq: events.seq })
          .from(events)
          .where(and(eq(events.teamId, teamId), sql`${events.txId} < pg_snapshot_xmin(pg_current_snapshot())`))
          .orderBy(desc(events.txId), desc(events.seq))
          .limit(1)
        await db.insert(appEventCursors).values({ appId: app.id, txId: head?.txId ?? `0`, seq: head?.seq ?? 0 }).onConflictDoNothing()
        continue
      }
      const batch = await db
        .select()
        .from(events)
        .where(and(eq(events.teamId, teamId), sql`${events.txId} < pg_snapshot_xmin(pg_current_snapshot())`, sql`(${events.txId}, ${events.seq}) > (${cursor.txId}::xid8, ${cursor.seq})`))
        .orderBy(asc(events.txId), asc(events.seq))
        .limit(CATCH_UP_BATCH)
      for (const row of batch) if (!row.name.startsWith(`hook.`)) ran += (await dispatchEvent(row, [app])).length
      const last = batch.at(-1)
      if (last) await db.update(appEventCursors).set({ txId: last.txId, seq: last.seq, updatedAt: now }).where(eq(appEventCursors.appId, app.id))
    }
  }
  return ran
}

/** Claims older than the event retention (the watchdog). */
export async function pruneAppEventRuns(before: Date): Promise<number> {
  const gone = await db.delete(appEventRuns).where(lt(appEventRuns.createdAt, before)).returning({ seq: appEventRuns.seq })
  return gone.length
}

/** The events the team's apps add to `events/list` (SEP-3415 `### Listing
 *  Available Events`, express-events.json `descriptorCases`): each live
 *  app's published declarations, by slug. */
export async function teamAppEventDescriptors(teamId: string): Promise<Array<{ name: string; payloadSchema?: Record<string, unknown> }>> {
  const rows = await db
    .select({ slug: apps.slug, express: apps.express })
    .from(apps)
    .where(and(eq(apps.teamId, teamId), isNull(apps.deletedAt)))
    .orderBy(asc(apps.slug))
  return rows.flatMap((r) => (isObject(r.express) && isObject(r.express.body) ? appEventDescriptors({ slug: r.slug, body: r.express.body }) : []))
}

// @vitest-environment node
// #VAPP-347 (event core P4, @exp/eengine fixtures/express-events.json)
// against the REAL migrated Postgres: a record write is one
// `app.<slug>.record.<op>` event (ids only); an `issue.created` runs the
// app's `on` handler on the server (the engine as the app's owner, origin
// `trigger`), whose record write and declared event land stamped
// `run:<appId>` and run nothing (the loop guard); a handler runs once per
// seq however often the event is dispatched; the catch-up starts a new
// listener at the log's head and then replays from its cursor.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { appEventCursors, appEventRuns, appRecords, apps, devices, events, mcpCalls, teamMembers, teams } from "@/db/schema"
import { eventsVisible, probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/integrations/notifications`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/integrations/notifications")>()
  return { ...real, notifyAutomationPaused: async () => {} }
})
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'app_event_runs') AS ok
`)
if (!ready.ok) console.info(`[app-events.real-db] skipped: ${ready.reason}`)

const { upsertRecord } = await import(`@/lib/apps/records-service`)
const { emitEventInTx } = await import(`@/lib/events`)
const { dispatchEvent, listeningApps, forgetListeningApps, catchUpAppEvents } = await import(`@/lib/apps/app-events`)
const { ensureAppAgentInTx } = await import(`@/lib/apps/app-agent`)
// What a handler's run loads lazily, loaded before the first test: cold, on a
// busy machine, it took longer than `until` waits (#VAPP-361).
await import(`@/lib/apps/automations`)
await import(`@/lib/emcp/apps-broker`)
await (await import(`@/lib/apps/express-migrate/engine-check`)).serverEngine()
const { envelopeHash } = await import(`@exponential_app/eui/host/package7`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `app-events-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@app-events.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

/** A format 7 app: a `Seen` per created issue, through an `on` handler that
 *  also emits its declared `noted` event; a second handler on its own record
 *  creates would loop without the guard. */
const BODY = {
  records: { Seen: { fields: { issue: { type: `Text` }, via: { type: `Text` } } } },
  ports: { exp: { kind: `exponential`, ops: [`events.emit`] } },
  events: [{ name: `noted`, payloadSchema: { type: `object`, required: [`issueId`], properties: { issueId: { type: `string` } } } }],
  actions: {
    note: {
      params: [
        { name: `issueId`, type: `Text?` },
        { name: `eventName`, type: `Text` },
      ],
      uses: [`exp`],
      steps: [
        { op: `insert`, kind: `Seen`, fields: { issue: `issueId ?? "none"`, via: `eventName` } },
        { op: `port`, port: `exp`, call: `events.emit`, args: { name: `"noted"`, payload: `{"issueId": issueId ?? "none"}` } },
      ],
    },
  },
  on: [
    { event: `issue.created`, run: `note` },
    { event: `app.$app.record.create`, run: `note` },
  ],
}

async function addApp(teamId: string, owner: string) {
  const slug = `seen-${id8()}`
  const unsigned = { format: `exponential-app`, version: 7, kind: `app`, id: `seen`, packageVersion: `1.0.0`, engine: 1, name: `Seen`, body: BODY }
  const envelope = { ...unsigned, hash: envelopeHash(unsigned) }
  const [app] = await db
    .insert(apps)
    .values({ teamId, slug, name: `Seen`, headVersion: 1, publishedVersion: 1, publishedBy: owner, createdBy: owner, express: envelope as never, expressHash: envelope.hash, grantedTools: [`exponential_events_emit`] })
    .returning({ id: apps.id })
  await db.transaction((tx) => ensureAppAgentInTx(tx, app!.id))
  forgetListeningApps()
  return { appId: app!.id, slug }
}

async function world() {
  const owner = await user()
  const [row] = await db.insert(teams).values({ name: `App events`, slug: `appev-${id8()}` }).returning({ id: teams.id })
  const teamId = row!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  await db.insert(devices).values({ userId: owner, deviceId: `dev-${id8()}`, label: `box`, kind: `desktop`, lastSeenAt: new Date(), isDefault: true, sharedTeamIds: [teamId] })
  return { owner, teamId, ...(await addApp(teamId, owner)) }
}

const seen = (appId: string) => db.select({ data: appRecords.data, authorId: appRecords.authorId }).from(appRecords).where(and(eq(appRecords.appId, appId), eq(appRecords.kind, `Seen`)))
const named = (teamId: string, name: string) => db.select().from(events).where(and(eq(events.teamId, teamId), eq(events.name, name)))

async function until<T>(read: () => Promise<T[]>, count: number): Promise<T[]> {
  for (let i = 0; i < 200; i++) {
    const rows = await read()
    if (rows.length >= count) return rows
    await new Promise((r) => setTimeout(r, 50))
  }
  return read()
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM mcp_calls WHERE team_id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`app events (real db)`, () => {
  it(`a record write is one app.<slug>.record.<op> event, ids only`, async () => {
    const w = await world()
    const out = await upsertRecord(w.owner, { id: w.appId }, { kind: `Seen`, data: { issue: `x`, via: `hand` } })
    const [event] = await until(() => named(w.teamId, `app.${w.slug}.record.create`), 1)
    expect(event?.payload).toEqual({ appId: w.appId, kind: `Seen`, recordId: out.id })
    expect(event?.userId).toBe(w.owner)
    expect(event?.origin).toBeNull()
  })

  it(`issue.created runs the handler as the owner; what it writes and emits runs nothing`, async () => {
    const w = await world()
    const issueId = crypto.randomUUID()
    await db.transaction((tx) => emitEventInTx(tx, { teamId: w.teamId, name: `issue.created`, payload: { issueId }, emittedBy: { server: true } }))
    const rows = await until(() => seen(w.appId), 1)
    expect(rows.map((r) => r.data)).toEqual([{ issue: issueId, via: `issue.created` }])
    expect(rows[0]!.authorId).toBe(w.owner)
    // Its declared event, namespaced, and its record write: both a run's.
    const [noted] = await until(() => named(w.teamId, `app.${w.slug}.noted`), 1)
    expect(noted?.payload).toEqual({ issueId })
    expect(noted?.origin).toBe(`run:${w.appId}`)
    const [created] = await until(() => named(w.teamId, `app.${w.slug}.record.create`), 1)
    expect(created?.origin).toBe(`run:${w.appId}`)
    // The loop guard: the record handler never ran on the run's own write.
    await new Promise((r) => setTimeout(r, 600))
    expect(await seen(w.appId)).toHaveLength(1)
    const audit = await db.select({ clientId: mcpCalls.clientId, tool: mcpCalls.tool, status: mcpCalls.status, userId: mcpCalls.userId }).from(mcpCalls).where(and(eq(mcpCalls.appId, w.appId), eq(mcpCalls.clientId, `automation:on_0`)))
    expect(audit).toEqual([{ clientId: `automation:on_0`, tool: `action:note`, status: `ok`, userId: w.owner }])
  })

  it(`a member's record create runs the record handler (an app: origin is no run)`, async () => {
    const w = await world()
    await upsertRecord(w.owner, { id: w.appId }, { kind: `Seen`, data: { issue: `by-hand`, via: `hand` } })
    const rows = await until(() => seen(w.appId), 2)
    expect(rows.map((r) => r.data.via).sort()).toEqual([`app.${w.slug}.record.create`, `hand`])
  })

  it(`a handler runs once per seq, however often the event is dispatched`, async () => {
    const w = await world()
    const row = await db.transaction((tx) => emitEventInTx(tx, { teamId: w.teamId, name: `issue.created`, payload: { issueId: `twice` }, emittedBy: { server: true } }))
    await until(() => seen(w.appId), 1)
    const again = await dispatchEvent(row, await listeningApps(w.teamId))
    expect(again).toEqual([])
    const claims = await db.select().from(appEventRuns).where(and(eq(appEventRuns.appId, w.appId), eq(appEventRuns.seq, row.seq)))
    expect(claims.map((c) => c.handler)).toEqual([`on:0`])
    expect(await seen(w.appId)).toHaveLength(1)
  })

  it(`the catch-up starts a new listener at the head, then replays past its cursor`, { timeout: 30_000 }, async () => {
    const w = await world()
    await db.transaction((tx) => emitEventInTx(tx, { teamId: w.teamId, name: `pr.merged`, payload: {}, emittedBy: { server: true } }))
    await catchUpAppEvents()
    const [cursor] = await db.select().from(appEventCursors).where(eq(appEventCursors.appId, w.appId))
    const [head] = await named(w.teamId, `pr.merged`)
    // The head below the horizon: this team's last row, or an earlier one while another transaction is open.
    expect(cursor!.seq).toBeLessThanOrEqual(head!.seq)
    // An event whose post-commit dispatch never happened (a crash): the catch-up runs it.
    const lost = await db.transaction(async (tx) => {
      const [r] = await tx.insert(events).values({ teamId: w.teamId, name: `issue.created`, payload: { issueId: `lost` }, emittedBy: `server` }).returning()
      return r!
    })
    // The catch-up reads below the visibility horizon: a transaction another
    // suite holds open keeps the row back until it ends, so read again.
    const rows = await until(async () => {
      await catchUpAppEvents()
      return (await seen(w.appId)).filter((r) => r.data.issue === `lost`)
    }, 1)
    expect(rows.map((r) => r.data.issue)).toContain(`lost`)
    const [moved] = await db.select().from(appEventCursors).where(eq(appEventCursors.appId, w.appId))
    expect(moved!.seq).toBeGreaterThanOrEqual(lost.seq)
  })

  // #VAPP-369: the pass reads a team's apps, then writes for each of them.
  it(`an app deleted after the list was read is skipped; the team's other apps go on`, async () => {
    const gone = await world()
    const live = await addApp(gone.teamId, gone.owner)
    // Kept for 5 s: the pass below reads this list, the deleted app first.
    const listed = await listeningApps(gone.teamId)
    listed.sort((a) => (a.id === gone.appId ? -1 : 1))
    expect(listed.map((app) => app.id)).toEqual([gone.appId, live.appId])
    await db.delete(apps).where(eq(apps.id, gone.appId))
    await catchUpAppEvents()
    const cursors = await db.select({ appId: appEventCursors.appId }).from(appEventCursors).where(inArray(appEventCursors.appId, [gone.appId, live.appId]))
    expect(cursors).toEqual([{ appId: live.appId }])

    // The same for a single event: its claim is the deleted app's first write.
    const row = await db.transaction(async (tx) => (await tx.insert(events).values({ teamId: gone.teamId, name: `issue.created`, payload: { issueId: `after` }, emittedBy: `server` }).returning())[0]!)
    expect(await dispatchEvent(row, listed)).toEqual([{ app: live.slug, handler: `on:0`, status: `ok` }])
    expect((await seen(live.appId)).map((r) => r.data.issue)).toEqual([`after`])
  })

  it(`events_poll: an app view's events for its open screen, through the feed's cursor`, async () => {
    const w = await world()
    const { appEventsPoll } = await import(`@/lib/emcp/app-events-poll`)
    const { buildMcpAccess } = await import(`@/lib/emcp/scope`)
    const access = buildMcpAccess({ allTeams: true, teamIds: [], boardIds: [] }, new Map())
    // A kanban-like body: a screen handler pinned to its board.
    const board = crypto.randomUUID()
    const other = crypto.randomUUID()
    const body = { ...BODY, on: [{ event: `issue.*`, args: { boardId: `$params.board` } }] }
    await db.update(apps).set({ express: { format: `exponential-app`, version: 7, kind: `app`, id: `seen`, packageVersion: `1.0.0`, engine: 1, name: `Seen`, body } as never }).where(eq(apps.id, w.appId))
    const args = { slug: w.slug, teamId: w.teamId, params: { board } }
    const start = await appEventsPoll(w.owner, access, { ...args, cursor: null })
    expect(start.events).toEqual([])
    expect(typeof start.cursor).toBe(`string`)
    const emitted = [
      await db.transaction((tx) => emitEventInTx(tx, { teamId: w.teamId, name: `issue.updated`, payload: { issueId: crypto.randomUUID(), boardId: board }, emittedBy: { server: true } })),
      await db.transaction((tx) => emitEventInTx(tx, { teamId: w.teamId, name: `issue.updated`, payload: { issueId: crypto.randomUUID(), boardId: other }, emittedBy: { server: true } })),
      await db.transaction((tx) => emitEventInTx(tx, { teamId: w.teamId, name: `pr.merged`, payload: {}, emittedBy: { server: true } })),
    ]
    // #VAPP-351: a neighbour file's open transaction holds the horizon below
    // these rows; the feed returns them only once it ends.
    await eventsVisible(emitted.map((row) => row.txId))
    const next = await appEventsPoll(w.owner, access, { ...args, cursor: start.cursor })
    expect(next.events.map((e) => [e.name, e.data.boardId])).toEqual([[`issue.updated`, board]])
    expect(next.hasMore).toBe(false)
    // Nothing new after the returned cursor.
    expect((await appEventsPoll(w.owner, access, { ...args, cursor: next.cursor })).events).toEqual([])
    // A screen without the param listens to nothing.
    const idle = await appEventsPoll(w.owner, access, { slug: w.slug, teamId: w.teamId, params: {}, cursor: start.cursor })
    expect(idle.events).toEqual([])
  })
})

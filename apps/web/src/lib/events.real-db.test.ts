// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { and, asc, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, events, issues, labels, teamMembers, teams, users } from "@/db/schema"
import { inRollback, probeRealDb, type RealDbTx } from "@/test/real-db"
import { registerNounTools } from "./emcp/nouns"
import { FULL_ACCESS } from "./emcp/scope"
import { emitEventInTx } from "./events"
import { recordIssueEvent } from "./integrations/activity"
import { appOrigin, runWithEventOrigin } from "./event-origin-scope"

// #EXP-2677 (event log v2, @exp/emcp fixtures/events.json) against the REAL
// migrated Postgres (migration 0340), inside a rolled-back transaction:
// the seq order, the derived subject + board, the ambient origin, the
// idempotency key, and the label + issue.updated builtins.

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'uniq_events_idempotency') AS ok
`)
if (!ready.ok) console.info(`[events.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)

async function world(tx: RealDbTx) {
  const userId = `events-test-${id8()}`
  await tx.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@events.test`}, true, false, now(), now())
  `)
  const [team] = await tx.insert(teams).values({ name: `Events`, slug: `events-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  await tx.insert(teamMembers).values({ teamId, userId, role: `owner` })
  const [board] = await tx
    .insert(boards)
    .values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `EV` })
    .returning({ id: boards.id })
  const [issue] = await tx
    .insert(issues)
    .values({ boardId: board!.id, teamId, title: `One`, creatorId: userId })
    .returning({ id: issues.id, identifier: issues.identifier })
  const [label] = await tx.insert(labels).values({ teamId, name: `bug-${id8()}` }).returning({ id: labels.id })
  return { userId, teamId, boardId: board!.id, issue: issue!, labelId: label!.id }
}

const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of made.users) await db.delete(users).where(eq(users.id, id))
})

const rows = (tx: RealDbTx, teamId: string) =>
  tx.select().from(events).where(eq(events.teamId, teamId)).orderBy(asc(events.seq))

describe.skipIf(!ready.ok)(`event log v2 (real db)`, () => {
  it(`orders by seq, derives subject and board, and stamps the ambient origin`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const a = await emitEventInTx(tx, {
        teamId: w.teamId,
        name: `app.kanban.card_moved`,
        payload: { issueId: w.issue.id, boardId: w.boardId },
        emittedBy: { userId: w.userId },
      })
      const b = await runWithEventOrigin(appOrigin(`00000000-0000-4000-8000-000000000001`), () =>
        emitEventInTx(tx, { teamId: w.teamId, name: `ui-changed`, payload: {}, emittedBy: { server: true } })
      )
      expect(b.seq).toBeGreaterThan(a.seq)
      expect(a.subject).toBe(`exp://issues/${w.issue.id}`)
      expect(a.boardId).toBe(w.boardId)
      expect(a.origin).toBeNull()
      expect(b.origin).toBe(`app:00000000-0000-4000-8000-000000000001`)
      expect(b.subject).toBeNull()
      // Both carry the writing transaction (the reader's commit-order guard).
      const [{ xid }] = (await tx.execute(sql`SELECT pg_current_xact_id()::text AS xid`)).rows as Array<{ xid: string }>
      expect([String(a.txId), String(b.txId)]).toEqual([xid, xid])
    })
  })

  it(`events list: newest first by seq among one transaction's events, which share created_at (#EXP-2926)`, async () => {
    const userId = `events-list-${id8()}`
    await db.insert(users).values({ id: userId, name: `Tester`, email: `${userId}@events.test` })
    made.users.push(userId)
    const [team] = await db.insert(teams).values({ name: `Events`, slug: `events-${id8()}` }).returning({ id: teams.id })
    made.teams.push(team!.id)
    await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
    const ids = await db.transaction(async (tx) => {
      const out: string[] = []
      for (const name of [`first`, `second`, `third`]) {
        out.push((await emitEventInTx(tx, { teamId: team!.id, name, payload: {}, emittedBy: { server: true } })).id)
      }
      // Their place in the table and its index is not their order: rewrite the
      // first one with a changed index key and back, and it lies last.
      const first = eq(events.id, out[0]!)
      const [{ at }] = (await tx.select({ at: sql<string>`${events.createdAt}::text` }).from(events).where(first)) as [{ at: string }]
      await tx.update(events).set({ createdAt: new Date(0) }).where(first)
      await tx.update(events).set({ createdAt: sql`${at}::timestamptz` }).where(first)
      return out
    })
    let list: ((args: Record<string, unknown>, extra?: unknown) => Promise<{ content: Array<{ text?: string }> }>) | undefined
    const server = { registerTool: (name: string, _def: unknown, handler: typeof list) => void (name === `exponential_events` && (list = handler)) }
    registerNounTools(server as never, { id: userId } as never, new Request(`https://x.test/api/mcp`), FULL_ACCESS)
    const page = async (offset: number) =>
      (JSON.parse((await list!({ op: `list`, teamId: team!.id, limit: 1, offset }, {})).content[0]!.text!) as { events: Array<{ id: string }> }).events.map((e) => e.id)
    expect([...(await page(0)), ...(await page(1)), ...(await page(2))]).toEqual([...ids].reverse())
  })

  it(`a repeated idempotency key is one row and fires nothing again`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const emit = () =>
        emitEventInTx(tx, {
          teamId: w.teamId,
          name: `upstream.linear.issue_updated`,
          payload: { id: `LIN-1` },
          emittedBy: { server: true },
          origin: `upstream:linear`,
          idempotencyKey: `upstream:linear:evt_1`,
        })
      const first = await emit()
      const again = await emit()
      expect(again.id).toBe(first.id)
      const stored = await tx
        .select({ id: events.id })
        .from(events)
        .where(and(eq(events.teamId, w.teamId), eq(events.name, `upstream.linear.issue_updated`)))
      expect(stored).toHaveLength(1)
    })
  })

  it(`label moves and a recorded field change are team events`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const origin = { viaMcp: false, sessionId: null, agentId: null }
      await recordIssueEvent(tx, { issueId: w.issue.id, teamId: w.teamId, actorUserId: w.userId, origin, type: `label_added`, payload: { labelId: w.labelId } })
      await recordIssueEvent(tx, { issueId: w.issue.id, teamId: w.teamId, actorUserId: w.userId, origin, type: `priority_changed`, payload: { from: `low`, to: `high` } })
      // A write that emits its own combined issue.updated defers this one.
      await recordIssueEvent(tx, { issueId: w.issue.id, teamId: w.teamId, actorUserId: w.userId, origin, type: `title_changed`, payload: { from: `One`, to: `Two` }, deferUpdated: true })
      const named = (await rows(tx, w.teamId)).map((row) => ({ name: row.name, payload: row.payload, boardId: row.boardId }))
      expect(named).toEqual([
        { name: `label.added`, boardId: w.boardId, payload: expect.objectContaining({ issueId: w.issue.id, identifier: w.issue.identifier, labelId: w.labelId }) },
        {
          name: `issue.updated`,
          boardId: w.boardId,
          payload: expect.objectContaining({ issueId: w.issue.id, fields: [`priority`], changes: { priority: { from: `low`, to: `high` } } }),
        },
      ])
    })
  })
})

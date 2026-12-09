// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, messages, pullRequests, repositories, sessions, sessionWatches, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2581 (packages/eagent fixtures/tree.json PARK + NOTE), against the
// REAL migrated Postgres: a session's own End with its PR open parks it
// (live, watching CI and the close, its parent told once); a merge lets the
// next End end it; a person's End always ends. Another session's message to
// an ended child is a note there unless `resume: true`.

process.env.BETTER_AUTH_SECRET ||= `park-test-secret-0123456789abcdef`

vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'conversations') AS ok`)
if (!ready.ok) console.info(`[park.real-db] skipped: ${ready.reason}`)

const { sendSession, ENDED_NOTE } = await import(`@/lib/sessions/send`)
const { endSession } = await import(`@/lib/sessions/lifecycle`)
const { PARK_COPY } = await import(`@/lib/sessions/park`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function world() {
  const owner = `park-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@park.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const [team] = await db.insert(teams).values({ name: `Park`, slug: `park-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const root = await sendSession({ userId: owner, input: { teamId, deviceId, text: `Coordinate.` } })
  const child = await sendSession({ userId: owner, input: { parentId: root.sessionId, text: `Do part one.` } })
  await db.update(sessions).set({ status: `running`, busy: true }).where(eq(sessions.id, child.sessionId))
  const [repo] = await db
    .insert(repositories)
    .values({ teamId, fullName: `o/park-${id8()}`, defaultBranch: `main` })
    .returning({ id: repositories.id })
  const pr = async (number: number) => {
    const [row] = await db
      .insert(pullRequests)
      .values({
        teamId,
        rootSessionId: root.sessionId,
        sessionId: child.sessionId,
        repositoryId: repo!.id,
        number,
        url: `https://example.test/pull/${number}`,
        head: `exp/session-${id8()}`,
        base: `main`,
      })
      .returning({ id: pullRequests.id })
    return row!.id
  }
  const row = async (id: string) => (await db.select().from(sessions).where(eq(sessions.id, id)).limit(1))[0]!
  const lines = async (id: string) =>
    db.select().from(messages).where(eq(messages.sessionId, id)).orderBy(messages.createdAt, messages.id)
  const selfEnd = (summary: string) =>
    endSession({ userId: owner, sessionId: child.sessionId, summary, endedBy: { kind: `session`, id: child.sessionId, title: null } })
  const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
  const host = sessionsRouter.createCaller({
    session: { user: { id: owner } },
    db,
    request: new Request(`http://x.test`),
  } as never)
  return { owner, teamId, deviceId, root, child, pr, row, lines, selfEnd, host }
}

describe.skipIf(!ready.ok)(`#EXP-2581 parked sessions`, () => {
  it(`its own End with its PR open parks it; after the merge its End ends it`, async () => {
    const w = await world()
    const prId = await w.pr(42)
    const parked = await w.selfEnd(`PR #42 is open.`)
    expect(parked.endedIds).toEqual([])
    expect(parked.parked).toEqual({ numbers: [42], warning: PARK_COPY.parkedSelf(`#42`) })
    const row = await w.row(w.child.sessionId)
    expect(row.status).not.toBe(`ended`)
    const watches = await db.select().from(sessionWatches).where(eq(sessionWatches.sessionId, w.child.sessionId))
    expect(watches.map((watch) => [watch.kind, watch.subjectId, watch.label]).sort()).toEqual([
      [`pr_checks`, prId, `CI #42`],
      [`pr_closed`, prId, `#42`],
    ])
    const parentLines = await w.lines(w.root.sessionId)
    const line = parentLines.find((m) => m.body?.includes(`parked`))
    expect(line?.authorKind).toBe(`system`)
    expect(line?.consumedAt).toBeNull()
    // Its closing words stay in its own chat.
    expect((await w.lines(w.child.sessionId)).some((m) => m.authorKind === `agent` && m.body === `PR #42 is open.`)).toBe(true)

    await db.update(pullRequests).set({ state: `merged`, mergedAt: new Date() }).where(eq(pullRequests.id, prId))
    const ended = await w.selfEnd(`Merged.`)
    expect(ended.parked).toBeUndefined()
    expect(ended.endedIds).toContain(w.child.sessionId)
    expect((await w.row(w.child.sessionId)).status).toBe(`ended`)
  })

  it(`a person's End ends it even with its PR open`, async () => {
    const w = await world()
    await w.pr(43)
    const ended = await endSession({ userId: w.owner, sessionId: w.child.sessionId })
    expect(ended.parked).toBeUndefined()
    expect((await w.row(w.child.sessionId)).status).toBe(`ended`)
  })

  it(`a session's message to an ended child is a note there; resume: true continues it`, async () => {
    const w = await world()
    await endSession({ userId: w.owner, sessionId: w.child.sessionId })
    const count = async () =>
      (await db.select({ id: sessions.id }).from(sessions).where(and(eq(sessions.rootId, w.root.sessionId)))).length
    const before = await count()
    const note = await sendSession({
      userId: w.owner,
      callerSessionId: w.root.sessionId,
      viaMcp: true,
      input: { sessionId: w.child.sessionId, text: `FYI: merged, thanks.` },
    })
    expect(note.sessionId).toBe(w.child.sessionId)
    expect(note.warning).toContain(ENDED_NOTE(w.child.sessionId))
    expect(await count()).toBe(before)
    const kept = (await w.lines(w.child.sessionId)).find((m) => m.id === note.messageId)
    expect(kept?.consumedAt).not.toBeNull()
    expect((await w.row(w.child.sessionId)).status).toBe(`ended`)

    // The parent reads the child's end report first (#EXP-2437 refuses a resume over an unread one).
    await db.execute(sql`
      UPDATE messages SET consumed_at = now()
      WHERE author_session_id = ${w.child.sessionId} AND card->>'kind' = 'report'
    `)
    const resumed = await sendSession({
      userId: w.owner,
      callerSessionId: w.root.sessionId,
      viaMcp: true,
      input: { sessionId: w.child.sessionId, text: `The PR conflicts: fix it.`, resume: true },
    })
    expect(resumed.sessionId).not.toBe(w.child.sessionId)
    expect((await w.row(resumed.sessionId)).continuedFromId).toBe(w.child.sessionId)
  })

  // #FEED-359 (tree.json): an older device (<= 0.14.197) tears a parked run
  // down, or drops a row it briefly could not see, and reports `ended`: a
  // child holding work idles instead, resumable in place.
  it(`a parked child's \`ended\` report leaves it idle; a message wakes it in place, never a note`, async () => {
    const w = await world()
    await w.pr(44)
    const parked = await w.selfEnd(`PR #44 is open.`)
    expect(parked.endedIds).toEqual([])
    await db.update(sessions).set({ deviceId: w.deviceId }).where(eq(sessions.id, w.child.sessionId))
    expect(await w.host.report({ sessionId: w.child.sessionId, status: `ended` })).toMatchObject({ status: `idle` })
    const row = await w.row(w.child.sessionId)
    expect(row).toMatchObject({ status: `idle`, busy: false, endedAt: null })
    expect(row.blocked?.kind).toBe(`restarted`)
    expect((await w.lines(w.child.sessionId)).some((m) => m.body?.startsWith(`Ended:`))).toBe(false)
    expect((await w.lines(w.root.sessionId)).some((m) => m.card?.kind === `report`)).toBe(false)
    const sent = await sendSession({
      userId: w.owner,
      callerSessionId: w.root.sessionId,
      viaMcp: true,
      input: { sessionId: w.child.sessionId, text: `CI is red on #44.` },
    })
    expect(sent.sessionId).toBe(w.child.sessionId)
    expect(sent.warning ?? ``).not.toContain(ENDED_NOTE(w.child.sessionId))
    const pending = (await w.lines(w.child.sessionId)).find((m) => m.id === sent.messageId)
    expect(pending?.consumedAt).toBeNull()
  })

  it(`a child with a live child of its own idles on an \`ended\` report; one holding nothing still ends`, async () => {
    const w = await world()
    await db.update(sessions).set({ deviceId: w.deviceId }).where(eq(sessions.id, w.child.sessionId))
    const grandchild = await sendSession({ userId: w.owner, input: { parentId: w.child.sessionId, text: `Part 1a.` } })
    expect(await w.host.report({ sessionId: w.child.sessionId, status: `ended` })).toMatchObject({ status: `idle` })
    expect((await w.row(w.child.sessionId)).status).toBe(`idle`)
    await endSession({ userId: w.owner, sessionId: grandchild.sessionId })
    expect(await w.host.report({ sessionId: w.child.sessionId, status: `ended` })).toMatchObject({ status: `ended` })
  })
})

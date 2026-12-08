// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { rules } from "@exp/eagent/copy"

// #EXP-2437 (packages/eagent/fixtures/tree.json CONTINUATION): an ended
// child is continued ONCE: a send while its continuation is live goes to
// that continuation (two quick sends from outside the tree, even at once,
// never make two live siblings on one branch and worktree); its parent
// hears the continuation once; a sender still holding the child's unread
// end report is refused. #EXP-2581: a session continues it only with
// `resume: true` (else a note). Against the REAL migrated Postgres.

process.env.BETTER_AUTH_SECRET ||= `continuation-test-secret-0123456789abcdef`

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
if (!ready.ok) console.info(`[send-continuation.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { endSession } = await import(`@/lib/sessions/lifecycle`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function world() {
  const owner = `cont-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@cont.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const [team] = await db.insert(teams).values({ name: `Cont`, slug: `cont-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const root = await sendSession({ userId: owner, input: { teamId, deviceId, text: `Coordinate.` } })
  const child = await sendSession({ userId: owner, input: { parentId: root.sessionId, text: `Do part one.` } })
  const outside = await sendSession({ userId: owner, input: { teamId, deviceId, text: `Review things.` } })
  await endSession({ userId: owner, sessionId: child.sessionId, summary: `Part one done.` })
  const continuations = async () =>
    db
      .select({ id: sessions.id, status: sessions.status })
      .from(sessions)
      .where(eq(sessions.continuedFromId, child.sessionId))
  const linesOn = async (sessionId: string) =>
    (
      await db.execute(sql`
        SELECT m.body FROM messages m JOIN conversations c ON c.id = m.conversation_id
        WHERE c.session_id = ${sessionId} AND m.author_kind = 'system' AND m.body LIKE '%continues it as%'
      `)
    ).rows as Array<{ body: string }>
  return { owner, root, child, outside, continuations, linesOn }
}

describe.skipIf(!ready.ok)(`#EXP-2437 a send to an ended child`, () => {
  it(`twice from outside the tree: one continuation, the second send reaches it; the parent hears it once`, async () => {
    const w = await world()
    const first = await sendSession({
      userId: w.owner,
      callerSessionId: w.outside.sessionId,
      viaMcp: true,
      input: { sessionId: w.child.sessionId, text: `One more finding.`, resume: true },
    })
    expect(first.sessionId).not.toBe(w.child.sessionId)
    const second = await sendSession({
      userId: w.owner,
      callerSessionId: w.outside.sessionId,
      viaMcp: true,
      input: { sessionId: w.child.sessionId, text: `And another.`, resume: true },
    })
    expect(second.sessionId).toBe(first.sessionId)
    expect(second.warning).toContain(`its live continuation`)
    expect(await w.continuations()).toHaveLength(1)
    const lines = await w.linesOn(w.root.sessionId)
    expect(lines).toHaveLength(1)
    expect(lines[0]!.body).toContain(w.outside.sessionId.slice(0, 8))
    // The second text is pending input of the one continuation.
    const [{ count }] = (
      await db.execute(sql`
        SELECT count(*)::int AS count FROM messages m JOIN conversations c ON c.id = m.conversation_id
        WHERE c.session_id = ${first.sessionId} AND m.author_session_id = ${w.outside.sessionId} AND m.consumed_at IS NULL
      `)
    ).rows as Array<{ count: number }>
    expect(count).toBe(2)
  })

  it(`twice at once: still one continuation`, async () => {
    const w = await world()
    const send = (text: string) =>
      sendSession({
        userId: w.owner,
        callerSessionId: w.outside.sessionId,
        viaMcp: true,
        input: { sessionId: w.child.sessionId, text, resume: true },
      })
    const [a, b] = await Promise.all([send(`First.`), send(`Second.`)])
    expect(a.sessionId).toBe(b.sessionId)
    expect(await w.continuations()).toHaveLength(1)
    expect(await w.linesOn(w.root.sessionId)).toHaveLength(1)
  })

  it(`from its parent with the end report unread: refused; once read, it continues (no line: the parent sent it)`, async () => {
    const w = await world()
    const send = () =>
      sendSession({
        userId: w.owner,
        callerSessionId: w.root.sessionId,
        viaMcp: true,
        input: { sessionId: w.child.sessionId, text: `You are a duplicate: stop.`, resume: true },
      })
    await expect(send()).rejects.toThrow(rules.copy.endedReportUnread)
    expect(await w.continuations()).toHaveLength(0)
    await db.execute(sql`
      UPDATE messages SET consumed_at = now()
      WHERE author_session_id = ${w.child.sessionId} AND card->>'kind' = 'report'
    `)
    const continued = await send()
    expect(continued.sessionId).not.toBe(w.child.sessionId)
    expect(await w.continuations()).toHaveLength(1)
    expect(await w.linesOn(w.root.sessionId)).toHaveLength(0)
  })

  it(`its continuation ended too: the next send continues it once more`, async () => {
    const w = await world()
    const first = await sendSession({ userId: w.owner, input: { sessionId: w.child.sessionId, text: `Again.` } })
    await endSession({ userId: w.owner, sessionId: first.sessionId!, summary: `Done again.` })
    const next = await sendSession({ userId: w.owner, input: { sessionId: w.child.sessionId, text: `Once more.` } })
    expect(next.sessionId).not.toBe(first.sessionId)
    const live = (await w.continuations()).filter((row) => row.status !== `ended`)
    expect(live.map((row) => row.id)).toEqual([next.sessionId])
    // A person continuing it: the parent's line names them.
    const said = (await w.linesOn(w.root.sessionId)).map((row) => row.body).find((body) => body.includes(next.sessionId!.slice(0, 8)))
    expect(said).toContain(`a message from Tester continues it as`)
    expect(said).toContain(w.child.sessionId.slice(0, 8))
  })
})

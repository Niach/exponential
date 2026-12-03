// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { Pool } from "pg"
import { db } from "@/db/connection"
import { boards, devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #ERR-39 (prod 2026-11-18 → 11-23, GlitchTip WEB-SERVER-7/8/9, `deadlock
// detected` on `sessions`): the heartbeat's batched `last_activity_at`
// UPDATE … FROM (VALUES …) row-locked a device's sessions in the beat's
// order, while every multi-session write (`lockSessionRows`, #ERR-5) takes
// them ancestors first (depth, then id). A beat listing a child before its
// parent held the child and waited on the parent a reply held, which then
// asked for the child: Postgres killed one of them.
// The rule now: a sign of life never waits on a row lock (SKIP LOCKED: a
// held session is skipped, the next beat or touch stamps it).
//
// The interleaving is forced: the "reply" holds the parent (the first row
// of its ordered lock), the beat runs, then the reply asks for the child.

vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'mirror_conversation_digest') AS ok
`)
if (!ready.ok) console.info(`[heartbeat-lock.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
const { recordSessionActivityInTx, touchSessionActivity } = await import(`@/lib/sessions/watchdog`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

// The "reply"'s own connection: it holds its row locks across statements.
const pool = ready.ok ? new Pool({ connectionString: process.env.DATABASE_URL, max: 3 }) : null

afterAll(async () => {
  if (!ready.ok) return
  await pool?.end()
  if (made.teams.length) {
    await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
  }
  if (made.users.length) {
    await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`))
  }
})

async function world() {
  const owner = `heartbeat-lock-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@lock.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const [team] = await db.insert(teams).values({ name: `Beat`, slug: `beat-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  await db.insert(boards).values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `HB` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const host = sessionsRouter.createCaller({ session: { user: { id: owner } }, db, request: new Request(`http://x.test`) } as never)
  const parentId = (await sendSession({ userId: owner, input: { teamId, deviceId, text: `parent` } })).sessionId
  const childId = (await sendSession({ userId: owner, input: { parentId, text: `child` } })).sessionId
  for (const id of [parentId, childId]) await host.claim({ sessionId: id, deviceId })
  return { owner, deviceId, parentId, childId }
}

const deadlocked = (e: unknown) => {
  const err = e as { code?: string; cause?: { code?: string; cause?: { code?: string } } }
  return (err.code ?? err.cause?.code ?? err.cause?.cause?.code) === `40P01` || /deadlock detected/.test(String(e))
}

async function until(check: () => Promise<boolean>, what: string) {
  for (let i = 0; i < 400; i++) {
    if (await check()) return
    await new Promise((resolve) => setTimeout(resolve, 25))
  }
  throw new Error(`timed out waiting for ${what}`)
}

const activityOf = async (ids: string[]) =>
  new Map(
    (await db.select({ id: sessions.id, at: sessions.lastActivityAt }).from(sessions).where(inArray(sessions.id, ids))).map((row) => [
      row.id,
      row.at?.getTime() ?? 0,
    ])
  )

describe.skipIf(!ready.ok)(`#ERR-39: a sign of life never waits on a session row lock`, () => {
  it(`a beat listing a child before its parent never deadlocks with a reply locking parent then child`, async () => {
    const w = await world()
    // The beat's UPDATE walks the device's live rows by `(device_id, status)`
    // (idx_sessions_device_live): a running child before its idle parent,
    // the order that deadlocked.
    await db.execute(sql`UPDATE sessions SET status = 'running' WHERE id = ${w.childId}`)
    await db.execute(sql`UPDATE sessions SET status = 'idle' WHERE id = ${w.parentId}`)
    const before = await activityOf([w.parentId, w.childId])
    const reply = await pool!.connect()
    let beatSettled = false
    try {
      await reply.query(`BEGIN`)
      const pid = (await reply.query(`SELECT pg_backend_pid() AS pid`)).rows[0]!.pid as number
      // `lockSessionRows` (depth, id): the parent first …
      await reply.query(`SELECT id FROM sessions WHERE id = $1 FOR NO KEY UPDATE`, [w.parentId])
      const now = new Date(Date.now() + 60_000)
      const beat = db.transaction((tx) =>
        recordSessionActivityInTx(
          tx,
          {
            deviceId: w.deviceId,
            userId: w.owner,
            activity: [
              { sessionId: w.childId, at: now.toISOString() },
              { sessionId: w.parentId, at: now.toISOString() },
            ],
          },
          now
        )
      )
      beat.then(
        () => (beatSettled = true),
        () => (beatSettled = true)
      )
      // The beat either settled or waits on the reply's parent row.
      await until(async () => {
        if (beatSettled) return true
        const { rows } = await pool!.query(
          `SELECT 1 FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND $1 = ANY(pg_blocking_pids(pid))`,
          [pid]
        )
        return rows.length > 0
      }, `the beat to settle or wait on the reply`)
      // … then the child (the rest of the ordered lock).
      const rest = reply.query(`SELECT id FROM sessions WHERE id IN ($1, $2) ORDER BY depth, id FOR NO KEY UPDATE`, [
        w.parentId,
        w.childId,
      ])
      const [locked] = await Promise.allSettled([rest])
      await reply.query(locked!.status === `fulfilled` ? `COMMIT` : `ROLLBACK`)
      const settled = [locked!, ...(await Promise.allSettled([beat]))]
      const failures = settled.flatMap((s) => (s.status === `rejected` ? [s.reason] : []))
      expect(failures.filter(deadlocked)).toEqual([])
      expect(failures).toEqual([])
      // The child was stamped; the held parent was skipped (its next sign of life stamps it).
      const after = await activityOf([w.parentId, w.childId])
      expect(after.get(w.childId)).toBe(now.getTime())
      expect(after.get(w.parentId)).toBe(before.get(w.parentId))
    } finally {
      await reply.query(`ROLLBACK`).catch(() => {})
      reply.release()
    }
  }, 30_000)

  it(`a server-seen sign of life skips a held session instead of waiting on it`, async () => {
    const w = await world()
    const before = await activityOf([w.parentId, w.childId])
    const holder = await pool!.connect()
    try {
      await holder.query(`BEGIN`)
      await holder.query(`SELECT id FROM sessions WHERE id = $1 FOR NO KEY UPDATE`, [w.childId])
      const now = new Date(Date.now() + 120_000)
      const touched = await Promise.race([
        touchSessionActivity(inArray(sessions.id, [w.parentId, w.childId]), now).then(() => `done`),
        new Promise((resolve) => setTimeout(() => resolve(`waited`), 3_000)),
      ])
      await holder.query(`COMMIT`)
      expect(touched).toBe(`done`)
      const after = await activityOf([w.parentId, w.childId])
      expect(after.get(w.parentId)).toBe(now.getTime())
      expect(after.get(w.childId)).toBe(before.get(w.childId))
    } finally {
      await holder.query(`ROLLBACK`).catch(() => {})
      holder.release()
    }
  }, 30_000)

  it(`with nothing held both stamp every listed session`, async () => {
    const w = await world()
    const now = new Date(Date.now() + 180_000)
    await db.transaction((tx) =>
      recordSessionActivityInTx(tx, { deviceId: w.deviceId, userId: w.owner, activity: [{ sessionId: w.childId, at: now.toISOString() }] }, now)
    )
    await touchSessionActivity(eq(sessions.id, w.parentId), now)
    const after = await activityOf([w.parentId, w.childId])
    expect(after.get(w.childId)).toBe(now.getTime())
    expect(after.get(w.parentId)).toBe(now.getTime())
  }, 30_000)
})

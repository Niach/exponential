// @vitest-environment node
// #EXP-2335 (eagent tree.json END) against the REAL migrated Postgres: an
// End never ends a WORKING descendant (nor the chain above one): it keeps
// running and gets a waking server line telling it to finish, push and end
// itself. Every row the End does end says who ended it and why (a server
// line its report carries too); the relay kill carries a short reason.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, asc, eq, isNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, devices, messages, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { inSession } from "@/lib/sessions/messages"

const kills = vi.hoisted(() => [] as Array<{ sessionId: string; reason?: string }>)
// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/auth/device-sign-ins`, async (original) => ({ ...(await original<object>()), tieKeyToSignIn: async () => true }))
vi.mock(`@/lib/steer`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/steer")>()
  return {
    ...real,
    getSteerRelayConfig: () => ({ url: `http://relay.test`, secret: `s` }),
    relayPostNudge: async () => ({ delivered: false }),
    relayPostKill: async (_config: unknown, sessionId: string, _device: unknown, _fetch: unknown, reason?: string) => {
      kills.push({ sessionId, reason })
      return { delivered: true }
    },
    relayPostInterrupt: async () => ({ delivered: true }),
  }
})
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
  fireAndForgetCommentNotify: () => {},
  fireAndForgetStatusChangeNotify: () => {},
  fireAndForgetReporterResolution: () => {},
  fireAndForgetPrNotify: () => {},
}))
vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors') AS ok
`)
if (!ready.ok) console.info(`[end-spares-working.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
const { usersRouter } = await import(`@/lib/trpc/users`)
const { Route } = await import(`@/routes/api/mcp`)
const post = (Route.options.server as { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } }).handlers.POST

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

/** A person's app request (tRPC sessions router). */
const app = (userId: string) =>
  sessionsRouter.createCaller({
    session: { user: { id: userId, name: `Tester`, email: `${userId}@end.test` }, session: { id: `cookie-${id8()}`, userId } },
    db,
    request: new Request(`http://x.test`),
  } as never)

async function world() {
  const owner = `end-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@end.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const [team] = await db.insert(teams).values({ name: `End`, slug: `end-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  await db.insert(boards).values({ teamId: team!.id, name: `Core`, slug: `core-${id8()}`, prefix: `EN` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const root = (await sendSession({ userId: owner, input: { teamId: team!.id, deviceId, text: `Coordinate the release` } as never }))
    .sessionId
  const child = async (parentId: string, state: `busy` | `idle`, branch?: string) => {
    const { sessionId } = await sendSession({ userId: owner, input: { parentId, text: `work ${id8()}` } })
    await db
      .update(sessions)
      .set({
        status: state === `busy` ? `running` : `idle`,
        busy: state === `busy`,
        startedAt: new Date(),
        ...(branch ? { branch } : {}),
      })
      .where(eq(sessions.id, sessionId))
    return sessionId
  }
  await db.update(sessions).set({ title: `Coordinate the release` }).where(eq(sessions.id, root))
  const label = `"Coordinate the release" (${root.slice(0, 8)})`
  return { owner, deviceId, root, child, label }
}

const row = async (id: string) => (await db.select().from(sessions).where(eq(sessions.id, id)).limit(1))[0]!
const lines = (sessionId: string) =>
  db
    .select()
    .from(messages)
    .where(and(inSession(sessionId), eq(messages.authorKind, `system`), isNull(messages.card)))
    .orderBy(asc(messages.createdAt), asc(messages.id))
const reportsFrom = (sessionId: string, from: string) =>
  db
    .select()
    .from(messages)
    .where(and(inSession(sessionId), eq(messages.authorSessionId, from)))
    .orderBy(asc(messages.createdAt), asc(messages.id))
const reportOf = async (parent: string, child: string) =>
  (await reportsFrom(parent, child)).find((m) => (m.card as { kind?: string } | null)?.kind === `report`)

describe.skipIf(!ready.ok)(`#EXP-2335: an End spares working sessions and says why`, () => {
  it(`a person's root End: the idle child ends with the cascade line, the busy child stays live and is told`, async () => {
    const w = await world()
    const busy = await w.child(w.root, `busy`)
    const idle = await w.child(w.root, `idle`, `exp/session-${id8()}`)
    kills.length = 0

    await app(w.owner).end({ sessionId: w.root })

    expect((await row(w.root)).status).toBe(`ended`)
    expect((await row(idle)).status).toBe(`ended`)
    expect(await row(busy)).toMatchObject({ status: `running`, busy: true })

    // The idle child: who ended it, why, where its work is; its report says the same.
    const idleRow = await row(idle)
    const cascade = `Ended along with ${w.label}, which Tester ended: no summary given. Its work is on branch ${idleRow.branch}; uncommitted work is saved by its device as exp/leftover-${idle.slice(0, 8)} when its run is killed.`
    expect((await lines(idle)).map((m) => m.body)).toContain(cascade)
    expect((await reportOf(w.root, idle))?.body).toBe(cascade)
    // The named root: the person.
    expect((await lines(w.root)).map((m) => m.body)).toContain(`Ended by Tester.`)

    // The busy child: ONE waking server line, nothing ended, no kill.
    const told = (await lines(busy)).filter((m) => m.body.includes(`was ended by Tester`))
    expect(told).toHaveLength(1)
    expect(told[0]!.body).toBe(
      `${w.label} was ended by Tester: no summary given. You were working, so you keep running: finish this turn, commit and push your work, then end yourself with exponential_sessions_write {op: "end", summary} naming what you did.`
    )
    expect(told[0]!.consumedAt).toBeNull()

    // The kills carry their reason; the working child gets none.
    expect(kills).toEqual(
      expect.arrayContaining([
        { sessionId: w.root, reason: `ended` },
        { sessionId: idle, reason: `ended-with-${w.root.slice(0, 8)}` },
      ])
    )
    expect(kills.map((kill) => kill.sessionId)).not.toContain(busy)
  })

  it(`a busy grandchild keeps its idle parent alive; both are told`, async () => {
    const w = await world()
    const parent = await w.child(w.root, `idle`)
    const grandchild = await w.child(parent, `busy`)

    await app(w.owner).end({ sessionId: w.root })

    expect((await row(w.root)).status).toBe(`ended`)
    expect((await row(parent)).status).toBe(`idle`)
    expect(await row(grandchild)).toMatchObject({ status: `running`, busy: true })
    const parentLine = (await lines(parent)).find((m) => m.body.includes(`was ended by Tester`))
    expect(parentLine?.body).toContain(`Sessions below you are still working, so you keep running`)
    expect(parentLine?.consumedAt).toBeNull()
    const grandchildLine = (await lines(grandchild)).find((m) => m.body.includes(`was ended by Tester`))
    expect(grandchildLine?.body).toContain(`You were working, so you keep running`)
  })

  it(`an MCP end without a summary names the calling session as the actor`, async () => {
    const w = await world()
    const target = await w.child(w.root, `idle`)
    const { key } = await usersRouter
      .createCaller({
        db,
        request: new Request(`http://x.test`),
        session: { user: { id: w.owner }, session: { id: `cookie-${id8()}`, userId: w.owner } },
      } as never)
      .mintPersonalApiKey({ purpose: `agent`, sessionId: w.root })

    const response = await post({
      request: new Request(`http://localhost/api/mcp`, {
        method: `POST`,
        headers: {
          authorization: `Bearer ${key}`,
          "content-type": `application/json`,
          accept: `application/json, text/event-stream`,
          "x-exp-session-id": w.root,
        },
        body: JSON.stringify({
          jsonrpc: `2.0`,
          id: 1,
          method: `tools/call`,
          params: { name: `exponential_sessions_write`, arguments: { op: `end`, id: target } },
        }),
      }),
    })
    expect(response.status).toBe(200)
    const body = (await response.json()) as { result: { isError?: boolean; content: Array<{ text: string }> } }
    expect(body.result.isError, body.result.content[0]?.text).toBeFalsy()

    expect((await row(target)).status).toBe(`ended`)
    const line = `Ended by ${w.label} without a summary.`
    expect((await lines(target)).map((m) => m.body)).toContain(line)
    // The coordinator reads who ended it, never a bare "Ended without a summary."
    expect((await reportOf(w.root, target))?.body).toBe(line)
  })
})

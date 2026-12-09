// @vitest-environment node
//
// Team-shared agent memory (part of #EXP-2584; fixtures/agent-memory.json)
// through the routers against the REAL migrated Postgres: `memories.upsert`
// (scopes, last writer wins, archive + revive, import dedup, a shared
// device's host never touching `user` memories) and the launch list on
// `sessions.brief {withMemories}`.
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agentMemories, devices, repositories, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { renderMemoryIndex } from "@exp/domain-contract/agent-memory"

process.env.BETTER_AUTH_SECRET ||= `agent-memory-test-secret-0123456789abcdef`

vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))

const ready = await probeRealDb(`SELECT to_regclass('agent_memories') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[memories.real-db] skipped: ${ready.reason}`)

const { memoriesRouter } = await import(`@/lib/trpc/memories`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
const ctx = (userId: string) => ({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) }) as never
const memories = (userId: string) => memoriesRouter.createCaller(ctx(userId))
const sessionsOf = (userId: string) => sessionsRouter.createCaller(ctx(userId))

async function user(): Promise<string> {
  const id = `mem-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@memory.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

/** A team with two members (me, mate), a repository and a device each. */
async function world() {
  const me = await user()
  const mate = await user()
  const [team] = await db.insert(teams).values({ name: `Memory`, slug: `memory-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([
    { teamId, userId: me, role: `owner` },
    { teamId, userId: mate, role: `member` },
  ])
  const [repo] = await db.insert(repositories).values({ teamId, fullName: `org/mem-${id8()}` }).returning()
  const myDevice = `dev-${id8()}`
  await db.insert(devices).values({ userId: me, deviceId: myDevice, label: `box`, kind: `desktop` })
  const run = async (opts: { userId?: string; repositoryId?: string | null; deviceId?: string } = {}) => {
    const id = crypto.randomUUID()
    await db.insert(sessions).values({
      id,
      rootId: id,
      teamId,
      userId: opts.userId ?? me,
      deviceId: opts.deviceId ?? myDevice,
      repositoryId: opts.repositoryId === undefined ? repo!.id : opts.repositoryId,
      status: `running`,
      shared: true,
      title: `Run`,
    } as never)
    return id
  }
  return { me, mate, teamId, repoId: repo!.id, myDevice, run }
}

const at = (day: number) => `2026-12-0${day}T10:00:00.000Z`
const write = (name: string, day: number, over: Record<string, string> = {}) => ({
  name,
  description: `About ${name}`,
  type: `project` as const,
  body: `${name} body`,
  writtenAt: at(day),
  ...over,
})
const rowsOf = async (teamId: string) =>
  (await db.select().from(agentMemories).where(eq(agentMemories.teamId, teamId))).sort((a, b) => (a.name < b.name ? -1 : 1))

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`memories.upsert`, () => {
  it(`lands each write at its scope: repo for a repo run, team-wide without one, private for user memories`, async () => {
    const w = await world()
    const repoRun = await w.run()
    const chat = await w.run({ repositoryId: null })
    expect(
      await memories(w.me).upsert({ sessionId: repoRun, writes: [write(`ci`, 1), write(`me`, 1, { type: `user` })] })
    ).toEqual({ results: [{ name: `ci`, outcome: `created` }, { name: `me`, outcome: `created` }] })
    await memories(w.me).upsert({ sessionId: chat, writes: [write(`team-rule`, 1, { type: `feedback` })] })
    const rows = await rowsOf(w.teamId)
    expect(rows.map((row) => [row.name, row.repositoryId, row.userId, row.type, row.createdBySessionId])).toEqual([
      [`ci`, w.repoId, null, `project`, repoRun],
      [`me`, null, w.me, `user`, repoRun],
      [`team-rule`, null, null, `feedback`, chat],
    ])
    expect(rows[0]!.updatedAt.toISOString()).toBe(at(1))
  })

  it(`last writer wins; identical content is unchanged; a future time is clamped to now`, async () => {
    const w = await world()
    const sessionId = await w.run()
    await memories(w.me).upsert({ sessionId, writes: [write(`ci`, 3)] })
    const results = await memories(w.me).upsert({
      sessionId,
      writes: [write(`ci`, 2, { body: `older` }), write(`ci`, 4), write(`ci`, 5, { body: `newer` })],
    })
    expect(results.results.map((r) => r.outcome)).toEqual([`stale`, `unchanged`, `updated`])
    const future = new Date(Date.now() + 86_400_000).toISOString()
    await memories(w.me).upsert({ sessionId, writes: [{ ...write(`ci`, 6, { body: `latest` }), writtenAt: future }] })
    const [row] = await rowsOf(w.teamId)
    expect(row!.body).toBe(`latest`)
    expect(row!.updatedAt.getTime()).toBeLessThanOrEqual(Date.now())
  })

  it(`a deleted file archives the row; a newer write revives it; the launch list drops archived rows`, async () => {
    const w = await world()
    const sessionId = await w.run()
    await memories(w.me).upsert({ sessionId, writes: [write(`ci`, 1), write(`stack`, 2)] })
    expect(
      (await memories(w.me).upsert({ sessionId, archives: [{ name: `ci`, writtenAt: at(3) }, { name: `nope`, writtenAt: at(3) }] }))
        .results
    ).toEqual([
      { name: `ci`, outcome: `archived` },
      { name: `nope`, outcome: `missing` },
    ])
    const brief = await sessionsOf(w.me).brief({ sessionId, withMemories: true })
    expect(brief.memories!.map((m) => m.name)).toEqual([`stack`])
    await memories(w.me).upsert({ sessionId, writes: [write(`ci`, 4, { body: `back` })] })
    const [ci] = await rowsOf(w.teamId)
    expect([ci!.archivedAt, ci!.body]).toEqual([null, `back`])
  })

  it(`import skips a name the run already has in any scope and inserts the rest`, async () => {
    const w = await world()
    const sessionId = await w.run()
    await memories(w.me).upsert({ sessionId, writes: [write(`stack`, 1, { type: `user` })] })
    const { results } = await memories(w.me).upsert({
      sessionId,
      mode: `import`,
      writes: [write(`stack`, 5, { body: `device copy` }), write(`fresh`, 5)],
    })
    expect(results).toEqual([
      { name: `stack`, outcome: `skipped` },
      { name: `fresh`, outcome: `created` },
    ])
  })

  it(`private memories reach only their member: the brief of a mate's run never carries mine`, async () => {
    const w = await world()
    const mine = await w.run()
    await memories(w.me).upsert({ sessionId: mine, writes: [write(`me`, 1, { type: `user` }), write(`ci`, 2)] })
    const mateDevice = `dev-${id8()}`
    await db.insert(devices).values({ userId: w.mate, deviceId: mateDevice, label: `mate box`, kind: `desktop` })
    const theirs = await w.run({ userId: w.mate, deviceId: mateDevice })
    const brief = await sessionsOf(w.mate).brief({ sessionId: theirs, withMemories: true })
    expect(brief.memories!.map((m) => m.name)).toEqual([`ci`])
    const own = await sessionsOf(w.me).brief({ sessionId: mine, withMemories: true })
    expect(own.memories!.map((m) => m.name)).toEqual([`ci`, `me`])
    expect(renderMemoryIndex(own.memories!)).toBe(`- [ci](ci.md) — About ci\n- [me](me.md) — About me\n`)
    // An older launcher never asks: no memories on its brief.
    expect((await sessionsOf(w.me).brief({ sessionId: mine })).memories).toBeNull()
  })

  it(`a shared device's host never writes the member's user memories, and only the device host may sync`, async () => {
    const w = await world()
    // mate's run on MY device (shared with the team): I am its host.
    await db.update(devices).set({ sharedTeamIds: [w.teamId] }).where(eq(devices.deviceId, w.myDevice))
    const theirs = await w.run({ userId: w.mate })
    const { results } = await memories(w.me).upsert({
      sessionId: theirs,
      writes: [write(`about-mate`, 1, { type: `user` }), write(`ci`, 1)],
    })
    expect(results.map((r) => r.outcome)).toEqual([`refused`, `created`])
    await expect(memories(w.mate).upsert({ sessionId: theirs, writes: [write(`x`, 1)] })).rejects.toMatchObject({
      code: `FORBIDDEN`,
    })
  })

  it(`refuses a name off the pattern and a body over the cap`, async () => {
    const w = await world()
    const sessionId = await w.run()
    await expect(memories(w.me).upsert({ sessionId, writes: [write(`Bad_Name`, 1)] })).rejects.toMatchObject({
      code: `BAD_REQUEST`,
    })
    await expect(
      memories(w.me).upsert({ sessionId, writes: [write(`big`, 1, { body: `x`.repeat(65537) })] })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })
})

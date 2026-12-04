// @vitest-environment node
// #EXP-2341 (sessions-history.json, THE ROUND TRIP step 3) against the real
// Postgres: of a device's `reach` the server keeps the caller's own
// sessions and teammates' SHARED ones in the tree's teams, never a
// teammate's unshared session or another team's; and it finds its own clear
// rows (issues, comments, PRs, session titles) in those teams only.
import { afterAll, describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { comments, devices, issues, pullRequests, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { createTestBoard, ensureTestRepository } from "@/test/factories"
import { historyTeams, keptSessions, serverHistoryHits } from "./history-server"

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'sessions') AS ok`)
if (!ready.ok) console.info(`[history-server.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `hist-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, ${`Tester`}, ${`${id}@hist.test`}, true, false, now(), now())`)
  made.users.push(id)
  return id
}

async function team(...members: string[]): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `Hist`, slug: `hist-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values(members.map((userId) => ({ teamId: row!.id, userId, role: `owner` as const })))
  return row!.id
}

async function session(teamId: string, userId: string, shared: boolean, title: string): Promise<string> {
  const id = crypto.randomUUID()
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId, deviceId, label: `mac`, kind: `desktop` })
  await db.insert(sessions).values({ id, rootId: id, depth: 0, status: `idle`, shared, title, teamId, userId, deviceId })
  return id
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`history: the server's half (real db, #EXP-2341)`, () => {
  it(`keeps own and shared sessions of the reach's teams, finds only those teams' rows`, async () => {
    const me = await user()
    const mate = await user()
    const outsider = await user()
    const teamA = await team(me, mate)
    const teamB = await team(outsider)
    const mine = await session(teamA, me, false, `My backoff chat`)
    const shared = await session(teamA, mate, true, `Shared backoff chat`)
    const privateMate = await session(teamA, mate, false, `Private backoff chat`)
    const elsewhere = await session(teamB, outsider, true, `Other team backoff chat`)

    const caller = { userId: me, rootId: null, grantedTeamIds: null }
    const teamIds = await historyTeams(caller)
    expect(teamIds).toEqual([teamA])
    const reach = [elsewhere, privateMate, shared, mine]
    expect(await keptSessions(caller, teamIds, { mode: `search`, reach }, null)).toEqual([shared, mine])
    expect(await keptSessions(caller, teamIds, { mode: `search`, reach, sessionId: shared }, null)).toEqual([shared])
    expect(await keptSessions(caller, teamIds, { mode: `search`, reach, rootId: mine }, null)).toEqual([mine])
    // A credential granted another team only keeps nothing.
    const confined = { ...caller, grantedTeamIds: new Set([teamB]) }
    expect(await historyTeams(confined)).toEqual([])
    // A calling session's tree reach: a plain chat in A = A.
    expect(await historyTeams({ ...caller, rootId: mine })).toEqual([teamA])

    const boardA = await createTestBoard({ teamId: teamA, prefix: `HSA` })
    const boardB = await createTestBoard({ teamId: teamB, prefix: `HSB` })
    const [issueA] = await db
      .insert(issues)
      .values({ boardId: boardA.id, teamId: teamA, title: `Relay backoff never resets`, creatorId: me })
      .returning({ id: issues.id, identifier: issues.identifier })
    const [issueB] = await db
      .insert(issues)
      .values({ boardId: boardB.id, teamId: teamB, title: `Other backoff issue`, creatorId: outsider })
      .returning({ id: issues.id, identifier: issues.identifier })
    await db.insert(comments).values({ issueId: issueA!.id, teamId: teamA, boardId: boardA.id, authorId: me, body: `The backoff stays at 30 s.` })
    await db.insert(comments).values({ issueId: issueB!.id, teamId: teamB, boardId: boardB.id, authorId: outsider, body: `Other backoff comment` })
    const repoA = await ensureTestRepository(teamA, { fullName: `hist-org/a-${id8()}` })
    await db.insert(pullRequests).values({
      teamId: teamA,
      repositoryId: repoA,
      number: 3905,
      url: `https://github.com/hist-org/a/pull/3905`,
      title: `Reset the backoff after a success`,
      head: `exp/session-hist`,
      base: `master`,
    } as never)

    const hits = await serverHistoryHits(caller, teamIds, { mode: `search`, query: `backoff` })
    const refs = hits.map((hit) => `${hit.source}:${hit.ref}`).sort()
    expect(refs).toEqual(
      [`comment:${issueA!.identifier}`, `issue:${issueA!.identifier}`, `pr:#3905`, `session:${mine}`, `session:${shared}`].sort()
    )
    expect(JSON.stringify(hits)).not.toContain(issueB!.identifier)
    expect(JSON.stringify(hits)).not.toContain(privateMate)
    for (const hit of hits) expect(hit.quote.toLowerCase()).toContain(`«backoff»`)
  })
})

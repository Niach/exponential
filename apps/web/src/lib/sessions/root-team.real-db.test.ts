// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, devices, issues, prompts, repositories, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #FEED-341 (eagent tree.json, emcp elicitation.json `teamPick.implied`): a
// new root sent without `teamId` takes the one team its repository, issues
// and prompt name (over the caller's default), and several teams are
// refused naming them, never with the issue rule's copy. Against the REAL
// migrated Postgres.

process.env.BETTER_AUTH_SECRET ||= `root-team-test-secret-0123456789abcdef`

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
if (!ready.ok) console.info(`[root-team.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { namedRootTeams } = await import(`@/lib/sessions/root-team`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function world() {
  const owner = `rt-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@root-team.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const team = async (name: string) => {
    const [row] = await db.insert(teams).values({ name, slug: `rt-${id8()}` }).returning({ id: teams.id })
    made.teams.push(row!.id)
    await db.insert(teamMembers).values({ teamId: row!.id, userId: owner, role: `owner` })
    const [board] = await db
      .insert(boards)
      .values({ teamId: row!.id, name: `Core`, slug: `core-${id8()}`, prefix: `R${id8().slice(0, 3).toUpperCase()}` })
      .returning({ id: boards.id })
    const [repo] = await db
      .insert(repositories)
      .values({ teamId: row!.id, fullName: `o/${name.toLowerCase()}-${id8()}` })
      .returning({ id: repositories.id })
    const [issue] = await db
      .insert(issues)
      .values({ boardId: board!.id, teamId: row!.id, title: `${name} issue`, creatorId: owner })
      .returning({ id: issues.id })
    const [prompt] = await db
      .insert(prompts)
      .values({ teamId: row!.id, name: `Triage`, body: `Triage.` })
      .returning({ id: prompts.id })
    return { id: row!.id, repo: repo!.id, issue: issue!.id, prompt: prompt!.id }
  }
  const mobile = await team(`Mobile`)
  const website = await team(`Website`)
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  // A caller session in Mobile: its team is the old default.
  const caller = await sendSession({ userId: owner, input: { teamId: mobile.id, deviceId, text: `Coordinate.` } })
  const teamOf = async (id: string) =>
    (await db.select({ teamId: sessions.teamId }).from(sessions).where(eq(sessions.id, id)).limit(1))[0]?.teamId
  // An outside MCP client (no caller session), as in the report.
  const start = (input: Record<string, unknown>) => sendSession({ userId: owner, viaMcp: true, input: { deviceId, text: `Go.`, ...input } })
  const startFromCaller = (input: Record<string, unknown>) =>
    sendSession({ userId: owner, callerSessionId: caller.sessionId, viaMcp: true, input: { deviceId, text: `Go.`, ...input } })
  return { owner, mobile, website, deviceId, caller, teamOf, start, startFromCaller }
}

describe.skipIf(!ready.ok)(`#FEED-341 a new root without teamId`, () => {
  it(`repository only: its team, not the caller's`, async () => {
    const w = await world()
    const started = await w.start({ repositoryId: w.website.repo })
    expect(await w.teamOf(started.sessionId!)).toBe(w.website.id)
  })

  it(`issues only: their team, never "Every issue must belong to the session's team"`, async () => {
    const w = await world()
    const started = await w.start({ issueIds: [w.website.issue] })
    expect(await w.teamOf(started.sessionId!)).toBe(w.website.id)
  })

  it(`repository, issues and prompt agreeing: that team`, async () => {
    const w = await world()
    const started = await w.start({ repositoryId: w.website.repo, issueIds: [w.website.issue], promptId: w.website.prompt })
    expect(await w.teamOf(started.sessionId!)).toBe(w.website.id)
  })

  it(`repository and issues of different teams: refused naming both teams`, async () => {
    const w = await world()
    const attempt = w.start({ repositoryId: w.mobile.repo, issueIds: [w.website.issue] })
    await expect(attempt).rejects.toThrow(
      `The repository, issues and prompt belong to different teams (Mobile, Website): pass teamId`
    )
  })

  it(`nothing named: the caller's team, as before; an explicit teamId still rules`, async () => {
    const w = await world()
    const plain = await w.startFromCaller({})
    expect(await w.teamOf(plain.sessionId!)).toBe(w.mobile.id)
    const same = await w.startFromCaller({ issueIds: [w.mobile.issue] })
    expect(await w.teamOf(same.sessionId!)).toBe(w.mobile.id)
    await expect(w.start({ teamId: w.mobile.id, issueIds: [w.website.issue] })).rejects.toThrow(
      `Every issue must belong to the session's team`
    )
  })

  it(`a calling session's tree outside the named team: the tree rule, not the issue rule`, async () => {
    const w = await world()
    await expect(w.startFromCaller({ issueIds: [w.website.issue] })).rejects.toThrow(
      `This chat doesn't work in that team: only in the teams picked for it`
    )
  })

  it(`a row of a team the caller is not in names no team`, async () => {
    const w = await world()
    const other = await world()
    expect(await namedRootTeams(w.owner, { repositoryId: other.website.repo, issueIds: [other.mobile.issue] })).toEqual([])
    expect(await namedRootTeams(w.owner, { repositoryId: w.website.repo, issueIds: [w.website.issue] })).toEqual([w.website.id])
  })
})

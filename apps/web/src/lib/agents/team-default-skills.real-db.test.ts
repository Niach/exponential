// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, sessions, skills, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #FEED-368 (skills.json `THE PICK`): a session nobody picked skills for
// (NULL: a start over MCP, an agent's run, a child of such a root) launches
// with its team's `enabledByDefault` skills; an explicit pick, and an
// explicit EMPTY pick (`[]`, a cleared + menu), launch exactly that. The
// device's between-turn check reads the same answer (`sessions.skillPicks`).

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'skills' AND column_name = 'enabled_by_default') AS ok
`)
if (!ready.ok) console.info(`[team-default-skills.real-db] skipped: ${ready.reason}`)

vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
}))

const { sessionLaunchSkillIds, teamDefaultSkillIds } = await import(`./team-picks`)
const { sendSession } = await import(`@/lib/sessions/send`)
const { configureSession } = await import(`@/lib/sessions/configure`)

const made: string[] = []
const users: string[] = []
async function team(): Promise<string> {
  const [row] = await db
    .insert(teams)
    .values({ name: `Default skills`, slug: `default-skills-${crypto.randomUUID().slice(0, 8)}` })
    .returning({ id: teams.id })
  made.push(row!.id)
  return row!.id
}
async function skill(teamId: string, name: string, enabledByDefault: boolean): Promise<string> {
  const [row] = await db
    .insert(skills)
    .values({ teamId, name, description: `${name} rules`, body: `# ${name}`, enabledByDefault })
    .returning({ id: skills.id })
  return row!.id
}

afterAll(async () => {
  if (made.length) await db.delete(teams).where(inArray(teams.id, made))
  if (users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${users.join(`','`)}')`)}`)
})

/** A member who owns the team and a device to start on. */
async function member(teamId: string) {
  const userId = `skills-test-${crypto.randomUUID().slice(0, 8)}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@skills.test`}, true, false, now(), now())
  `)
  users.push(userId)
  await db.insert(teamMembers).values({ teamId, userId, role: `owner` })
  const deviceId = `dev-${crypto.randomUUID().slice(0, 8)}`
  await db.insert(devices).values({ userId, deviceId, label: `box`, kind: `server` })
  return { userId, deviceId }
}
const launchOf = async (id: string) => {
  const [row] = await db
    .select({ teamId: sessions.teamId, rootId: sessions.rootId, skillIds: sessions.skillIds, appId: sessions.appId })
    .from(sessions)
    .where(eq(sessions.id, id))
    .limit(1)
  return { stored: row!.skillIds, launch: await sessionLaunchSkillIds(db, row!) }
}

describe.skipIf(!ready.ok)(`a session's launch skills without a pick (real db)`, () => {
  it(`NULL = the team's default-on skills by name; a pick or [] = exactly that`, async () => {
    const teamId = await team()
    const ops = await skill(teamId, `exp-ops`, true)
    const mac = await skill(teamId, `exp-mac`, true)
    const review = await skill(teamId, `review`, false)
    // Another team's default never leaks in.
    await skill(await team(), `elsewhere`, true)

    expect(await teamDefaultSkillIds(db, teamId)).toEqual([mac, ops])
    const session = { teamId, rootId: null, appId: null }
    expect(await sessionLaunchSkillIds(db, { ...session, skillIds: null })).toEqual([mac, ops])
    expect(await sessionLaunchSkillIds(db, { ...session, skillIds: [review] })).toEqual([review])
    expect(await sessionLaunchSkillIds(db, { ...session, skillIds: [] })).toEqual([])
  })

  it(`a team without default-on skills launches none`, async () => {
    const teamId = await team()
    await skill(teamId, `review`, false)
    expect(await sessionLaunchSkillIds(db, { teamId, rootId: null, appId: null, skillIds: null })).toEqual([])
  })

  it(`a root started over MCP and its child launch with the defaults; a cleared pick stays cleared`, async () => {
    const teamId = await team()
    const ops = await skill(teamId, `exp-ops`, true)
    const review = await skill(teamId, `review`, false)
    const { userId, deviceId } = await member(teamId)
    const { sessionId: root } = await sendSession({
      userId,
      input: { teamId, deviceId, text: `go` } as never,
      viaMcp: true,
      callerSessionId: null,
    })
    expect(await launchOf(root)).toEqual({ stored: null, launch: [ops] })
    const { sessionId: child } = await sendSession({
      userId,
      input: { parentId: root, deviceId, text: `part` } as never,
      viaMcp: true,
      callerSessionId: root,
    })
    expect((await launchOf(child)).launch).toEqual([ops])
    await configureSession(userId, { sessionId: child, skillIds: [review] })
    expect(await launchOf(child)).toEqual({ stored: [review], launch: [review] })
    await configureSession(userId, { sessionId: child, skillIds: [] })
    expect(await launchOf(child)).toEqual({ stored: [], launch: [] })
  })
})

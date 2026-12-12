// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, mcpServers, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2686 (#FEED-368's rule, for MCP servers): a session nobody picked
// servers for (NULL: a start over MCP, an agent's run, a child of such a
// root) launches with its team's `enabledByDefault` servers; an explicit
// pick, and an explicit EMPTY pick (`[]`, a cleared + menu), launch exactly
// that. `mcpServers.resolveForLaunch` and `sessions.mcpPicks` read the same.

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'mcp_servers' AND column_name = 'enabled_by_default') AS ok
`)
if (!ready.ok) console.info(`[team-default-mcp-servers.real-db] skipped: ${ready.reason}`)

vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
}))

const { sessionLaunchMcpServerIds, teamDefaultMcpServerIds } = await import(`./team-picks`)
const { sendSession } = await import(`@/lib/sessions/send`)
const { configureSession } = await import(`@/lib/sessions/configure`)

const made: string[] = []
const users: string[] = []
async function team(): Promise<string> {
  const [row] = await db
    .insert(teams)
    .values({ name: `Default MCP`, slug: `default-mcp-${crypto.randomUUID().slice(0, 8)}` })
    .returning({ id: teams.id })
  made.push(row!.id)
  return row!.id
}
async function server(teamId: string, name: string, enabledByDefault: boolean): Promise<string> {
  const [row] = await db
    .insert(mcpServers)
    .values({ teamId, name, url: `https://${name}.example.test/mcp`, enabledByDefault })
    .returning({ id: mcpServers.id })
  return row!.id
}

afterAll(async () => {
  if (made.length) await db.delete(teams).where(inArray(teams.id, made))
  if (users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${users.join(`','`)}')`)}`)
})

/** A member who owns the team and a device to start on. */
async function member(teamId: string) {
  const userId = `mcp-test-${crypto.randomUUID().slice(0, 8)}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@mcp.test`}, true, false, now(), now())
  `)
  users.push(userId)
  await db.insert(teamMembers).values({ teamId, userId, role: `owner` })
  const deviceId = `dev-${crypto.randomUUID().slice(0, 8)}`
  await db.insert(devices).values({ userId, deviceId, label: `box`, kind: `server` })
  return { userId, deviceId }
}
const launchOf = async (id: string) => {
  const [row] = await db
    .select({ teamId: sessions.teamId, rootId: sessions.rootId, mcpServerIds: sessions.mcpServerIds })
    .from(sessions)
    .where(eq(sessions.id, id))
    .limit(1)
  return { stored: row!.mcpServerIds, launch: await sessionLaunchMcpServerIds(db, row!) }
}

describe.skipIf(!ready.ok)(`a session's launch MCP servers without a pick (real db)`, () => {
  it(`NULL = the team's default-on servers by name; a pick or [] = exactly that`, async () => {
    const teamId = await team()
    const sentry = await server(teamId, `sentry`, true)
    const linear = await server(teamId, `linear`, true)
    const figma = await server(teamId, `figma`, false)
    // Another team's default never leaks in.
    await server(await team(), `elsewhere`, true)

    expect(await teamDefaultMcpServerIds(db, teamId)).toEqual([linear, sentry])
    const session = { teamId, rootId: null }
    expect(await sessionLaunchMcpServerIds(db, { ...session, mcpServerIds: null })).toEqual([linear, sentry])
    expect(await sessionLaunchMcpServerIds(db, { ...session, mcpServerIds: [figma] })).toEqual([figma])
    expect(await sessionLaunchMcpServerIds(db, { ...session, mcpServerIds: [] })).toEqual([])
  })

  it(`a team without default-on servers launches none`, async () => {
    const teamId = await team()
    await server(teamId, `figma`, false)
    expect(await sessionLaunchMcpServerIds(db, { teamId, rootId: null, mcpServerIds: null })).toEqual([])
  })

  it(`a root started over MCP and its child launch with the defaults; a cleared pick stays cleared`, async () => {
    const teamId = await team()
    const sentry = await server(teamId, `sentry`, true)
    const figma = await server(teamId, `figma`, false)
    const { userId, deviceId } = await member(teamId)
    const { sessionId: root } = await sendSession({
      userId,
      input: { teamId, deviceId, text: `go` } as never,
      viaMcp: true,
      callerSessionId: null,
    })
    expect(await launchOf(root)).toEqual({ stored: null, launch: [sentry] })
    const { sessionId: child } = await sendSession({
      userId,
      input: { parentId: root, deviceId, text: `part` } as never,
      viaMcp: true,
      callerSessionId: root,
    })
    expect((await launchOf(child)).launch).toEqual([sentry])
    await configureSession(userId, { sessionId: child, mcpServerIds: [figma] })
    expect(await launchOf(child)).toEqual({ stored: [figma], launch: [figma] })
    await configureSession(userId, { sessionId: child, mcpServerIds: [] })
    expect(await launchOf(child)).toEqual({ stored: [], launch: [] })
  })
})

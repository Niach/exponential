// #EXP-2583 (emcp fixtures/issue-origin.json): createdVia + createdBySessionId
// derived from the `created` event's session and the creating agent's role,
// against the real migrated Postgres.
import { afterAll, describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, boards, issueEvents, issues, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'issue_events') AS ok`)
if (!ready.ok) console.info(`[issue-origin.real-db] skipped: ${ready.reason}`)

const { loadIssueOrigins } = await import(`@/lib/issue-origin`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`issue origins (#EXP-2583)`, () => {
  it(`reads user, assistant, session, agent and widget`, async () => {
    const owner = `origin-${id8()}`
    await db.execute(sql`
      INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
      VALUES (${owner}, 'Tester', ${`${owner}@origin.test`}, true, false, now(), now())
    `)
    made.users.push(owner)
    const [team] = await db.insert(teams).values({ name: `Origin`, slug: `origin-${id8()}` }).returning({ id: teams.id })
    const teamId = team!.id
    made.teams.push(teamId)
    await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
    const [board] = await db.insert(boards).values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `OR` }).returning({ id: boards.id })
    const agent = async (role: `agent` | `assistant`) =>
      (await db.insert(agents).values({ teamId, name: role, defaults: { deviceId: `dev`, cli: null, account: null, model: null }, ownerId: owner, role, triggers: [] }).returning())[0]!
    const assistant = await agent(`assistant`)
    const teamAgent = await agent(`agent`)
    const session = async (values: { agentId?: string | null; rootId?: string; parentId?: string | null }) => {
      const id = crypto.randomUUID()
      await db.insert(sessions).values({
        id,
        rootId: values.rootId ?? id,
        parentId: values.parentId ?? null,
        depth: values.parentId ? 1 : 0,
        teamId,
        userId: owner,
        kind: `thread`,
        deviceId: `dev`,
        agentId: values.agentId ?? null,
      } as never)
      return id
    }
    const assistantRoot = await session({ agentId: assistant.id })
    const assistantChild = await session({ rootId: assistantRoot, parentId: assistantRoot })
    const agentRoot = await session({ agentId: teamAgent.id })
    const issue = async (sessionId: string | null, creatorAgentId: string | null, source: `user` | `widget` = `user`) => {
      const [row] = await db
        .insert(issues)
        .values({ boardId: board!.id, teamId, title: `I`, creatorId: owner, creatorAgentId, source })
        .returning({ id: issues.id })
      await db.insert(issueEvents).values({ issueId: row!.id, teamId, boardId: board!.id, actorUserId: owner, sessionId, viaMcp: !!sessionId, type: `created` })
      return row!.id
    }
    const byPerson = await issue(null, null)
    const byAssistant = await issue(assistantRoot, assistant.id)
    const byAssistantChild = await issue(assistantChild, assistant.id)
    const byAgent = await issue(agentRoot, teamAgent.id)
    const byWidget = await issue(null, null, `widget`)
    const origins = await loadIssueOrigins([byPerson, byAssistant, byAssistantChild, byAgent, byWidget])
    expect(origins.get(byPerson)).toEqual({ createdVia: `user`, createdBySessionId: null })
    expect(origins.get(byAssistant)).toEqual({ createdVia: `assistant`, createdBySessionId: assistantRoot })
    expect(origins.get(byAssistantChild)).toEqual({ createdVia: `session`, createdBySessionId: assistantChild })
    expect(origins.get(byAgent)).toEqual({ createdVia: `agent`, createdBySessionId: agentRoot })
    expect(origins.get(byWidget)).toEqual({ createdVia: `widget`, createdBySessionId: null })
  })
})

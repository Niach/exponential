// @vitest-environment node
// #EXP-1153: the ChatGPT/Codex plugin's tools against the REAL migrated
// Postgres, as OpenAI's reviewer meets them: the endpoint registers only the
// plugin's verbs, each answers names instead of ids, the writes do what they
// say, a refusal reads as a person's sentence, and an OAuth grant confined to
// one team reaches nothing of another.
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { comments, issueLabels, issues, labels, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { createTestBoard } from "@/test/factories"
import type { McpUser } from "../server"

vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
  fireAndForgetCommentNotify: () => {},
  fireAndForgetStatusChangeNotify: () => {},
  fireAndForgetReporterResolution: () => {},
  fireAndForgetPrNotify: () => {},
}))
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'mcp_sign_ins') AS ok`)
if (!ready.ok) console.info(`[plugin.real-db] skipped: ${ready.reason}`)

const { registerPluginTools } = await import(`./server`)
const { PLUGIN_TOOLS } = await import(`./tools`)
const { FULL_ACCESS, resolveMcpAccessForGrant } = await import(`../scope`)

type Result = { isError?: boolean; content: { type: string; text?: string }[]; structuredContent?: Record<string, unknown> }
type Handler = (args: Record<string, unknown>, extra: unknown) => Promise<Result>

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function person(name: string): Promise<McpUser> {
  const id = `plugin-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, ${name}, ${`${id}@plugin.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return { id, name, email: `${id}@plugin.test` } as unknown as McpUser
}

async function team(name: string, owner: string) {
  const [row] = await db.insert(teams).values({ name, slug: `plugin-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values({ teamId: row!.id, userId: owner, role: `owner` })
  return row!.id
}

function tools(user: McpUser, access: typeof FULL_ACCESS) {
  const handlers = new Map<string, Handler>()
  registerPluginTools(
    { registerTool: (name: string, _def: unknown, handler: Handler) => void handlers.set(name, handler) } as never,
    user,
    new Request(`https://app.test/api/mcp/plugin`),
    access
  )
  return async (name: string, args: Record<string, unknown> = {}) => {
    const result = await handlers.get(name)!(args, {})
    return { ...result, text: result.content[0]?.text ?? ``, data: result.structuredContent ?? {} }
  }
}

describe.skipIf(!ready.ok)(`the plugin's tools on a real database`, () => {
  let me: McpUser
  let mate: McpUser
  let teamA: string
  let teamB: string
  let boardA: { id: string }
  let issueKey: string
  let labelId: string

  beforeAll(async () => {
    me = await person(`Riley Reviewer`)
    mate = await person(`Sam Lee`)
    teamA = await team(`Northwind`, me.id)
    await db.insert(teamMembers).values({ teamId: teamA, userId: mate.id, role: `member` })
    teamB = await team(`Other team`, me.id)
    boardA = await createTestBoard({ teamId: teamA, prefix: `WEB`, name: `Website` })
    const [issue] = await db
      .insert(issues)
      .values({ boardId: boardA.id, teamId: teamA, title: `Checkout page times out`, description: `Steps to reproduce`, creatorId: me.id, assigneeId: mate.id, priority: `high` })
      .returning({ identifier: issues.identifier, id: issues.id })
    issueKey = issue!.identifier
    await db.insert(comments).values({ issueId: issue!.id, teamId: teamA, boardId: boardA.id, authorId: mate.id, body: `I can reproduce it.` })
    const [label] = await db.insert(labels).values({ teamId: teamA, name: `Bug` }).returning({ id: labels.id })
    labelId = label!.id
  })

  afterAll(async () => {
    if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
    if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN (${sql.join(made.users.map((id) => sql`${id}`), sql`, `)})`)
  })

  it(`registers exactly the plugin's verbs`, () => {
    const names: string[] = []
    registerPluginTools({ registerTool: (name: string) => void names.push(name) } as never, me, new Request(`https://app.test/api/mcp/plugin`), FULL_ACCESS)
    expect(names).toEqual(PLUGIN_TOOLS.map((tool) => tool.name))
  })

  it(`reads with names, not ids`, async () => {
    const call = tools(me, FULL_ACCESS)
    const listed = await call(`search_issues`, { boardId: boardA.id })
    expect(listed.isError).toBeFalsy()
    expect(listed.data.issues).toEqual([
      expect.objectContaining({ key: issueKey, title: `Checkout page times out`, assignee: `Sam Lee`, board: `Website`, priority: `high` }),
    ])
    expect(listed.text).not.toMatch(/assigneeId|creatorId|sortOrder|draftId|viaAppId/)

    const issue = await call(`get_issue`, { issue: issueKey })
    expect(issue.data).toMatchObject({ key: issueKey, createdBy: `Riley Reviewer`, latestComments: [expect.objectContaining({ author: `Sam Lee`, body: `I can reproduce it.` })] })

    const members = await call(`list_members`, { teamId: teamA })
    expect((members.data.members as { name: string }[]).map((m) => m.name).sort()).toEqual([`Riley Reviewer`, `Sam Lee`])
  })

  it(`writes what it says, and no more`, async () => {
    const call = tools(me, FULL_ACCESS)
    const created = await call(`create_issue`, { boardId: boardA.id, title: `Add dark mode to the pricing page`, priority: `low` })
    expect(created.isError).toBeFalsy()
    const key = String(created.data.key)
    expect(created.data).toMatchObject({ title: `Add dark mode to the pricing page`, priority: `low`, board: `Website` })

    const updated = await call(`update_issue`, { issue: key, assigneeId: mate.id, priority: `urgent` })
    expect(updated.data).toMatchObject({ key, assignee: `Sam Lee`, priority: `urgent`, title: `Add dark mode to the pricing page` })

    const commented = await call(`add_comment`, { issue: key, body: `Scheduled for next week.` })
    expect(commented.data).toMatchObject({ author: `Riley Reviewer`, body: `Scheduled for next week.` })

    expect((await call(`add_label`, { issue: key, labelId })).data).toEqual({ done: true })
    const [row] = await db.select({ id: issues.id }).from(issues).where(eq(issues.identifier, key))
    expect(await db.select().from(issueLabels).where(eq(issueLabels.issueId, row!.id))).toHaveLength(1)
    expect((await call(`remove_label`, { issue: key, labelId })).data).toEqual({ done: true })
    expect(await db.select().from(issueLabels).where(eq(issueLabels.issueId, row!.id))).toHaveLength(0)
  })

  it(`refuses in a person's words`, async () => {
    const call = tools(me, FULL_ACCESS)
    const missing = await call(`get_issue`, { issue: `NOPE-999` })
    expect(missing.isError).toBe(true)
    expect(missing.text).not.toMatch(/exponential_|\{op:/)
    const bad = await call(`create_issue`, { boardId: boardA.id, title: `x`, priority: `huge` } as never)
    expect(bad.isError).toBe(true)
  })

  it(`a grant of one team reaches nothing of another`, async () => {
    const boardB = await createTestBoard({ teamId: teamB, prefix: `SEC`, name: `Secret board` })
    const [secret] = await db
      .insert(issues)
      .values({ boardId: boardB.id, teamId: teamB, title: `Secret issue`, creatorId: me.id })
      .returning({ identifier: issues.identifier })
    const call = tools(me, await resolveMcpAccessForGrant({ allTeams: false, teamIds: [teamA], boardIds: [] }))
    expect(((await call(`list_teams`)).data.teams as { name: string }[]).map((t) => t.name)).toEqual([`Northwind`])
    expect((await call(`get_issue`, { issue: secret!.identifier })).isError).toBe(true)
    expect((await call(`create_issue`, { boardId: boardB.id, title: `Sneaky` })).isError).toBe(true)
    expect((await call(`search_issues`, { query: `Secret` })).text).not.toContain(`Secret issue`)
    // An ungranted team's board prefix answers exactly like one nobody has.
    const ungranted = await call(`search_issues`, { boardId: `SEC` })
    const nowhere = await call(`search_issues`, { boardId: `ZZZ` })
    expect(ungranted.isError).toBe(true)
    expect(ungranted.text.replace(`SEC`, `ZZZ`)).toBe(nowhere.text)
  })
})

// @vitest-environment node
// #EXP-1440 (agents strictly scoped to their team): against the REAL migrated
// Postgres, through the noun router. A member U owns teams A and B; an MCP
// caller speaking for U's conversation with an agent of team A (an
// agent-tree session: `confineMcpAccessToActingSession`) calls EVERY op of
// every noun, and both verbs, with team B's ids. Each call errors, or (a
// read) answers nothing of B: no marker, no id of B's rows; a write never
// changes a row of B. A new op without a case fails the meta-test. Plus the
// device rule (#EXP-2305, replacing #EXP-1440's): one of U's own machines
// shared only with B still lists (never B's id) and runs U's A sessions:
// the owner is never restricted on their own machine.
import { watchedSessionIds } from "@/lib/sessions/watches"
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  agents,
  appRecords,
  apps,
  attachments,
  ciJobs,
  ciRuns,
  comments,
  devices,
  events,
  issueLabels,
  issueRelations,
  issueStatuses,
  issues,
  labels,
  mcpServers,
  notifications,
  prompts,
  pullRequests,
  skills,
  designSystems,
  designSystemVersions,
  sessions,
  teamInvites,
  teamMembers,
  teams,
} from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { createTestBoard, ensureTestRepository } from "@/test/factories"
import { runRepository } from "@/lib/merge-train/worker"
import type { McpUser } from "./server"

vi.mock(`@/lib/steer`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/steer")>()
  return {
    ...real,
    getSteerRelayConfig: () => ({ url: `http://relay.test`, secret: `s` }),
    relayPostNudge: async () => {},
    relayPostKill: async () => {},
    relayPostInterrupt: async () => ({ delivered: true }),
  }
})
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

const ready = await probeRealDb(`
  SELECT (
    EXISTS (SELECT 1 FROM information_schema.columns
      WHERE table_name = 'sessions' AND column_name = 'started_by_agent_id')
    AND EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
  ) AS ok
`)
if (!ready.ok) console.info(`[team-isolation.real-db] skipped: ${ready.reason}`)

const { NOUN_TOOLS, registerNounTools } = await import(`./nouns`)
const { FULL_ACCESS } = await import(`./scope`)
const { conversationInTx } = await import(`@/lib/agents/conversation`)
const { sendSession, resolveSessionDevice } = await import(`@/lib/sessions/send`)
const { confineMcpAccessToActingSession } = await import(`@/lib/sessions/acting`)
const { insertMessage } = await import(`@/lib/sessions/messages`)

type ToolResult = { isError?: boolean; content: Array<{ type: string; text?: string }> }
type Call = (args: Record<string, unknown>) => Promise<ToolResult>

const MARK = `TEAMB-SECRET`
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(name = `Tester`): Promise<McpUser> {
  const id = `iso-test-${id8()}`
  const email = `${id}@iso.test`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, ${name}, ${email}, true, false, now(), now())
  `)
  made.users.push(id)
  return { id, email, name, image: null, emailVerified: true, isAdmin: false } as unknown as McpUser
}

async function team(name: string, ...owners: string[]) {
  const [row] = await db.insert(teams).values({ name, slug: `iso-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values(owners.map((userId) => ({ teamId: row!.id, userId, role: `owner` as const })))
  return row!.id
}

type World = Awaited<ReturnType<typeof world>>

async function world() {
  const u = await user()
  const mate = await user(`${MARK} mate`)
  const teamA = await team(`Alpha`, u.id)
  const teamB = await team(`${MARK} team`, u.id)
  await db.insert(teamMembers).values({ teamId: teamB, userId: mate.id, role: `member` })

  // Team A: a board, an issue, an agent on U's personal machine, U's
  // conversation with it (THE caller) and a plain chat of U's.
  const boardA = await createTestBoard({ teamId: teamA, prefix: `ISA` })
  const [issueA] = await db
    .insert(issues)
    .values({ boardId: boardA.id, teamId: teamA, title: `Alpha issue`, creatorId: u.id })
    .returning({ id: issues.id, identifier: issues.identifier })
  const personal = `a-box-${id8()}`
  const bBox = `b-box-${id8()}`
  await db.insert(devices).values([
    { userId: u.id, deviceId: personal, label: `personal`, kind: `server`, sharedTeamIds: [] },
    { userId: u.id, deviceId: bBox, label: `beta box`, kind: `server`, sharedTeamIds: [teamB] },
  ])
  const [agentA] = await db.insert(agents).values({ teamId: teamA, name: `Alpha agent`, defaults: { deviceId: personal, cli: null, account: null, model: null }, ownerId: u.id }).returning()
  const caller = (await db.transaction((tx) => conversationInTx(tx, agentA!, u.id))).session
  const chatA = await sendSession({ userId: u.id, input: { teamId: teamA, deviceId: personal, text: `Alpha chat` } as never })

  // Team B: everything a team has, each named with the marker.
  const repoB = await ensureTestRepository(teamB, { fullName: `iso-org/${MARK}-${id8()}` })
  const boardB = await createTestBoard({ teamId: teamB, prefix: `ISB`, name: `${MARK} board`, repositoryId: repoB })
  const [issueB, issueB2] = await db
    .insert(issues)
    .values([
      { boardId: boardB.id, teamId: teamB, title: `${MARK} issue`, description: `${MARK} body`, creatorId: u.id },
      { boardId: boardB.id, teamId: teamB, title: `${MARK} issue two`, creatorId: u.id },
    ])
    .returning({ id: issues.id, identifier: issues.identifier })
  const [commentB] = await db
    .insert(comments)
    .values({ issueId: issueB!.id, teamId: teamB, boardId: boardB.id, authorId: u.id, body: `${MARK} comment` })
    .returning({ id: comments.id })
  const [labelB] = await db.insert(labels).values({ teamId: teamB, name: `${MARK} label` }).returning({ id: labels.id })
  await db.insert(issueLabels).values({ issueId: issueB!.id, labelId: labelB!.id, teamId: teamB, boardId: boardB.id })
  await db.insert(issueRelations).values({ issueId: issueB!.id, relatedIssueId: issueB2!.id, type: `related`, teamId: teamB, boardId: boardB.id })
  const [statusB] = await db
    .insert(issueStatuses)
    .values({ teamId: teamB, category: `started`, name: `${MARK} status`, color: `#123456`, sortOrder: 99 })
    .returning({ id: issueStatuses.id })
  const [promptB] = await db.insert(prompts).values({ teamId: teamB, name: `${MARK} prompt`, body: `${MARK} prompt body` }).returning({ id: prompts.id })
  const [skillB] = await db
    .insert(skills)
    .values({ teamId: teamB, name: `teamb-secret-skill`, description: `${MARK} skill`, body: `${MARK} skill body` })
    .returning({ id: skills.id })
  const [designSystemB] = await db
    .insert(designSystems)
    .values({ teamId: teamB, name: `${MARK} design system`, revision: 2, publishedVersion: 1, draft: { format: 1, theme: { extends: `exponential` }, guidance: `${MARK} draft` } })
    .returning({ id: designSystems.id })
  await db.insert(designSystemVersions).values({
    designSystemId: designSystemB!.id,
    teamId: teamB,
    number: 1,
    document: { format: 1, theme: { extends: `exponential` }, guidance: `${MARK} guidance` },
  })
  const [agentB] = await db.insert(agents).values({ teamId: teamB, name: `${MARK} agent`, defaults: { deviceId: bBox, cli: null, account: null, model: null }, ownerId: u.id }).returning({ id: agents.id })
  const [eventB] = await db
    .insert(events)
    .values({ teamId: teamB, name: `teamb.secret`, payload: { note: MARK }, emittedBy: `user`, userId: u.id })
    .returning({ id: events.id })
  const chatB = await sendSession({ userId: u.id, input: { teamId: teamB, deviceId: bBox, text: `${MARK} chat` } as never })
  // A waiting question card in B (what escalate lifts).
  const questionB = await db.transaction((tx) =>
    insertMessage(tx, chatB.sessionId, {
      authorKind: `agent`,
      body: `${MARK} question`,
      card: { kind: `question`, question: `${MARK}?` },
    })
  )
  const appSlug = `teamb-secret-${id8()}`
  const [appB] = await db
    .insert(apps)
    .values({ teamId: teamB, slug: appSlug, name: `${MARK} app`, description: `${MARK} app`, createdBy: u.id })
    .returning({ id: apps.id })
  const [recordB] = await db
    .insert(appRecords)
    .values({ appId: appB!.id, teamId: teamB, kind: `note`, data: { text: MARK }, createdBy: u.id, authorId: u.id, updatedBy: u.id })
    .returning({ id: appRecords.id })
  const [attachmentB] = await db
    .insert(attachments)
    .values({
      teamId: teamB,
      issueId: issueB!.id,
      boardId: boardB.id,
      uploaderId: u.id,
      filename: `${MARK}.txt`,
      contentType: `text/plain`,
      sizeBytes: 5,
      storageKey: `iso/${id8()}`,
      url: `/api/attachments/x`,
    })
    .returning({ id: attachments.id })
  const [mcpB] = await db
    .insert(mcpServers)
    .values({ teamId: teamB, name: `teamb-secret`, url: `https://teamb-secret.test/mcp` })
    .returning({ id: mcpServers.id })
  const [prB] = await db
    .insert(pullRequests)
    .values({
      teamId: teamB,
      repositoryId: repoB,
      number: 7,
      url: `https://github.com/iso-org/${MARK}-${id8()}/pull/7`,
      title: `${MARK} pr`,
      head: `teamb-secret`,
      base: `main`,
    })
    .returning({ id: pullRequests.id })
  const [inviteB] = await db
    .insert(teamInvites)
    .values({ teamId: teamB, invitedById: u.id, token: `iso-${crypto.randomUUID()}`, email: `teamb-secret@iso.test`, expiresAt: new Date(Date.now() + 86_400_000) })
    .returning({ id: teamInvites.id })
  const [notificationB] = await db
    .insert(notifications)
    .values({ userId: u.id, teamId: teamB, issueId: issueB!.id, boardId: boardB.id, type: `issue_comment`, title: `${MARK} notification` })
    .returning({ id: notifications.id })

  // #EXP-2172: a CI run of B with one job (the CI ops).
  const [ciRunB] = await db
    .insert(ciRuns)
    .values({ teamId: teamB, repositoryId: repoB, number: 1, name: `ci`, sha: `a`.repeat(40), trigger: `push`, state: `failure` })
    .returning({ id: ciRuns.id })
  const [ciJobB] = await db
    .insert(ciJobs)
    .values({ teamId: teamB, runId: ciRunB!.id, key: `test`, check: `test`, position: 0, status: `completed`, conclusion: `failure`, spec: { env: {}, secrets: [], steps: [] } })
    .returning({ id: ciJobs.id })

  const b = {
    ciRunId: ciRunB!.id,
    ciJobId: ciJobB!.id,
    teamId: teamB,
    boardId: boardB.id,
    repositoryId: repoB,
    issueId: issueB!.id,
    identifier: issueB!.identifier as string,
    issue2Id: issueB2!.id,
    commentId: commentB!.id,
    labelId: labelB!.id,
    statusId: statusB!.id,
    promptId: promptB!.id,
    skillId: skillB!.id,
    designSystemId: designSystemB!.id,
    agentId: agentB!.id,
    eventId: eventB!.id,
    sessionId: chatB.sessionId,
    messageId: questionB,
    appId: appB!.id,
    appSlug,
    recordId: recordB!.id,
    attachmentId: attachmentB!.id,
    mcpServerId: mcpB!.id,
    pullRequestId: prB!.id,
    inviteId: inviteB!.id,
    notificationId: notificationB!.id,
    mateId: mate.id,
    deviceId: bBox,
  }
  return {
    u,
    teamA,
    boardA: boardA.id,
    issueA: issueA!,
    personal,
    agentA: agentA!,
    callerId: caller.id,
    chatA: chatA.sessionId,
    b,
  }
}

/** The 21 as U's agent-tree caller sees them (header + confined access). */
async function callerTools(w: World): Promise<(name: string) => Call> {
  const request = new Request(`https://x.test/api/mcp`, { headers: { "x-exp-session-id": w.callerId } })
  const access = await confineMcpAccessToActingSession(FULL_ACCESS, request, w.u.id, w.callerId)
  expect(access.full).toBe(false)
  const handlers: Handlers = new Map()
  registerNounTools(serverOf(handlers) as never, w.u, request, access, w.callerId)
  return callsOf(handlers)
}

/** The same tools as somebody signed in who is in none of the teams sees
 *  them: their own full credential, no session. */
async function outsiderTools(who: McpUser): Promise<(name: string) => Call> {
  const handlers: Handlers = new Map()
  registerNounTools(serverOf(handlers) as never, who, new Request(`https://x.test/api/mcp`), FULL_ACCESS, null)
  return callsOf(handlers)
}

type Handlers = Map<string, (args: Record<string, unknown>, extra: unknown) => Promise<ToolResult>>
const serverOf = (handlers: Handlers) => ({
  registerTool: (name: string, _def: unknown, handler: (args: Record<string, unknown>, extra: unknown) => Promise<ToolResult>) => {
    handlers.set(name, handler)
  },
})

function callsOf(handlers: Handlers): (name: string) => Call {
  return (name) => async (args) => {
    const handler = handlers.get(`exponential_${name}`)
    if (!handler) throw new Error(`no tool ${name}`)
    try {
      return await handler(args, {})
    } catch (e) {
      // A throw is a refusal too (the SDK turns it into an error result).
      return { isError: true, content: [{ type: `text`, text: e instanceof Error ? e.message : String(e) }] }
    }
  }
}

/** Every row of B, hashed per table: every table with a `team_id`, B's team
 *  row and the b-box device row. */
async function snapshotB(w: World): Promise<Record<string, string>> {
  const tables = await db.execute<{ table_name: string }>(sql`
    SELECT c.table_name FROM information_schema.columns c
    JOIN information_schema.tables t ON t.table_name = c.table_name AND t.table_schema = c.table_schema
    WHERE c.table_schema = 'public' AND c.column_name = 'team_id' AND t.table_type = 'BASE TABLE'
    ORDER BY c.table_name
  `)
  const out: Record<string, string> = {}
  const hash = async (label: string, query: ReturnType<typeof sql>) => {
    const rows = await db.execute<{ h: string | null }>(query)
    out[label] = rows.rows?.[0]?.h ?? (rows as unknown as Array<{ h: string | null }>)[0]?.h ?? ``
  }
  const names = (tables.rows ?? (tables as unknown as Array<{ table_name: string }>)).map((row) => row.table_name)
  for (const name of names) {
    await hash(
      name,
      sql`SELECT md5(coalesce(string_agg(to_jsonb(t)::text, ',' ORDER BY to_jsonb(t)::text), '')) AS h FROM ${sql.identifier(name)} t WHERE team_id = ${w.b.teamId}`
    )
  }
  await hash(`teams`, sql`SELECT md5(to_jsonb(t)::text) AS h FROM teams t WHERE id = ${w.b.teamId}`)
  await hash(`devices`, sql`SELECT md5(coalesce(string_agg(to_jsonb(t)::text, ','), '')) AS h FROM devices t WHERE device_id = ${w.b.deviceId}`)
  return out
}

/** B's ids, the strings a read must never carry. */
const secretIds = (w: World) => [w.b.ciRunId, w.b.ciJobId, w.b.teamId, w.b.boardId, w.b.repositoryId, w.b.issueId, w.b.identifier, w.b.issue2Id, w.b.commentId, w.b.labelId, w.b.statusId, w.b.promptId, w.b.skillId, w.b.designSystemId, w.b.agentId, w.b.eventId, w.b.sessionId, w.b.messageId, w.b.appId, w.b.appSlug, w.b.recordId, w.b.attachmentId, w.b.mcpServerId, w.b.pullRequestId, w.b.inviteId, w.b.notificationId, w.b.mateId]

type Kind = `read` | `write`
interface Case {
  kind: Kind
  /** `noun.op` (or a verb's name) the case covers. */
  covers: string
  args: (w: World) => Record<string, unknown>
}

const r = (covers: string, args: Case[`args`]): Case => ({ kind: `read`, covers, args })
const wr = (covers: string, args: Case[`args`]): Case => ({ kind: `write`, covers, args })

/** The matrix: every op with team B's ids. */
const CASES: Record<string, Case> = {
  // issues
  [`issues.list teamId`]: r(`issues.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`issues.list boardId`]: r(`issues.list`, (w) => ({ op: `list`, boardId: w.b.boardId })),
  [`issues.list boardIds`]: r(`issues.list`, (w) => ({ op: `list`, boardIds: [w.b.boardId] })),
  [`issues.list unfiltered`]: r(`issues.list`, () => ({ op: `list`, search: `TEAMB` })),
  [`issues.get identifier`]: r(`issues.get`, (w) => ({ op: `get`, id: w.b.identifier })),
  [`issues.get uuid`]: r(`issues.get`, (w) => ({ op: `get`, id: w.b.issueId })),
  [`issues.show teamId`]: r(`issues.show`, (w) => ({ op: `show`, teamId: w.b.teamId })),
  [`issues.show boardId`]: r(`issues.show`, (w) => ({ op: `show`, boardId: w.b.boardId })),
  [`issues.show unfiltered`]: r(`issues.show`, () => ({ op: `show` })),
  [`issues.create`]: wr(`issues.create`, (w) => ({ op: `create`, boardId: w.b.boardId, title: `leak` })),
  [`issues.create parent B in A`]: wr(`issues.create`, (w) => ({ op: `create`, boardId: w.boardA, title: `leak`, parentId: w.b.issueId })),
  [`issues.update`]: wr(`issues.update`, (w) => ({ op: `update`, id: w.b.identifier, title: `hijacked` })),
  // #FEED-326: neither B's issue off its board nor A's issue onto B's board.
  [`issues.move`]: wr(`issues.move`, (w) => ({ op: `move`, id: w.b.issueId, boardId: w.boardA })),
  [`issues.move A onto B`]: wr(`issues.move`, (w) => ({ op: `move`, id: w.issueA.id, boardId: w.b.boardId })),
  [`issues.delete`]: wr(`issues.delete`, (w) => ({ op: `delete`, id: w.b.issueId })),
  // #EXP-1797: the issue trash's two ops.
  [`issues.restore`]: wr(`issues.restore`, (w) => ({ op: `restore`, id: w.b.issueId })),
  [`issues.trash`]: r(`issues.trash`, (w) => ({ op: `trash`, teamId: w.b.teamId })),
  [`issues.activity`]: r(`issues.activity`, (w) => ({ op: `activity`, issueId: w.b.issueId })),
  [`issues.update_status`]: wr(`issues.update_status`, (w) => ({ op: `update_status`, id: w.b.issueId, status: `done` })),
  [`issues.update_status B status on A`]: wr(`issues.update_status`, (w) => ({ op: `update_status`, id: w.issueA.id, statusId: w.b.statusId })),
  [`issues.subscribe`]: wr(`issues.subscribe`, (w) => ({ op: `subscribe`, issueId: w.b.issueId })),
  [`issues.unsubscribe`]: wr(`issues.unsubscribe`, (w) => ({ op: `unsubscribe`, issueId: w.b.issueId })),
  [`issues.unlink`]: wr(`issues.unlink`, (w) => ({ op: `unlink`, id: w.b.issueId, sessionId: w.b.sessionId })),
  [`issues.labels_add`]: wr(`issues.labels_add`, (w) => ({ op: `labels_add`, issueId: w.b.issueId, labelId: w.b.labelId })),
  [`issues.labels_add B label on A`]: wr(`issues.labels_add`, (w) => ({ op: `labels_add`, issueId: w.issueA.id, labelId: w.b.labelId })),
  [`issues.labels_remove`]: wr(`issues.labels_remove`, (w) => ({ op: `labels_remove`, issueId: w.b.issueId, labelId: w.b.labelId })),
  [`issues.relations_add`]: wr(`issues.relations_add`, (w) => ({ op: `relations_add`, issueId: w.issueA.id, relatedIssueId: w.b.issueId, type: `related` })),
  [`issues.relations_remove`]: wr(`issues.relations_remove`, (w) => ({ op: `relations_remove`, issueId: w.b.issueId, relatedIssueId: w.b.issue2Id, type: `related` })),
  // comments
  [`comments.list`]: r(`comments.list`, (w) => ({ op: `list`, issueId: w.b.identifier })),
  [`comments.create`]: wr(`comments.create`, (w) => ({ op: `create`, issueId: w.b.issueId, body: `leak` })),
  [`comments.update`]: wr(`comments.update`, (w) => ({ op: `update`, id: w.b.commentId, body: `hijacked` })),
  [`comments.delete`]: wr(`comments.delete`, (w) => ({ op: `delete`, id: w.b.commentId })),
  // attachments
  [`attachments.list`]: r(`attachments.list`, (w) => ({ op: `list`, issueId: w.b.issueId })),
  [`attachments.get`]: r(`attachments.get`, (w) => ({ op: `get`, id: w.b.attachmentId })),
  [`attachments.upload`]: wr(`attachments.upload`, (w) => ({ op: `upload`, issueId: w.b.issueId, filename: `x.txt`, contentType: `text/plain`, dataBase64: `aGVsbG8=` })),
  [`attachments.delete`]: wr(`attachments.delete`, (w) => ({ op: `delete`, id: w.b.attachmentId })),
  // boards
  [`boards.list teamId`]: r(`boards.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`boards.list unfiltered`]: r(`boards.list`, () => ({ op: `list` })),
  [`boards.get`]: r(`boards.get`, (w) => ({ op: `get`, id: w.b.boardId })),
  [`boards.flow`]: r(`boards.flow`, (w) => ({ op: `flow`, id: w.b.boardId })),
  [`boards.flow teamId`]: r(`boards.flow`, (w) => ({ op: `flow`, teamId: w.b.teamId })),
  [`boards.create`]: wr(`boards.create`, (w) => ({ op: `create`, teamId: w.b.teamId, name: `Leak`, prefix: `LEAK` })),
  [`boards.update`]: wr(`boards.update`, (w) => ({ op: `update`, id: w.b.boardId, name: `hijacked` })),
  [`boards.delete`]: wr(`boards.delete`, (w) => ({ op: `delete`, id: w.b.boardId })),
  [`boards.archive`]: wr(`boards.archive`, (w) => ({ op: `archive`, id: w.b.boardId })),
  [`boards.unarchive`]: wr(`boards.unarchive`, (w) => ({ op: `unarchive`, id: w.b.boardId })),
  [`boards.set_repository`]: wr(`boards.set_repository`, (w) => ({ op: `set_repository`, id: w.b.boardId, repositoryId: w.b.repositoryId })),
  // teams
  [`teams.list`]: r(`teams.list`, () => ({ op: `list` })),
  [`teams.get`]: r(`teams.get`, (w) => ({ op: `get`, id: w.b.teamId })),
  [`teams.create`]: wr(`teams.create`, () => ({ op: `create`, name: `Leak team` })),
  [`teams.update`]: wr(`teams.update`, (w) => ({ op: `update`, id: w.b.teamId, name: `hijacked` })),
  // people
  [`people.list`]: r(`people.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`people.add`]: wr(`people.add`, (w) => ({ op: `add`, teamId: w.b.teamId, email: `leak@iso.test` })),
  [`people.invites_list`]: r(`people.invites_list`, (w) => ({ op: `invites_list`, teamId: w.b.teamId })),
  [`people.invites_create`]: wr(`people.invites_create`, (w) => ({ op: `invites_create`, teamId: w.b.teamId, email: `leak@iso.test` })),
  [`people.invites_revoke`]: wr(`people.invites_revoke`, (w) => ({ op: `invites_revoke`, id: w.b.inviteId })),
  // EXP-1657: the old team_config ops, one noun each
  [`labels.list`]: r(`labels.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`labels.get`]: r(`labels.get`, (w) => ({ op: `get`, id: w.b.labelId })),
  [`labels.create`]: wr(`labels.create`, (w) => ({ op: `create`, teamId: w.b.teamId, name: `leak` })),
  [`labels.update`]: wr(`labels.update`, (w) => ({ op: `update`, id: w.b.labelId, name: `hijacked` })),
  [`labels.delete`]: wr(`labels.delete`, (w) => ({ op: `delete`, id: w.b.labelId })),
  [`statuses.list`]: r(`statuses.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`statuses.create`]: wr(`statuses.create`, (w) => ({ op: `create`, teamId: w.b.teamId, category: `started`, name: `leak`, color: `#000000` })),
  [`statuses.update`]: wr(`statuses.update`, (w) => ({ op: `update`, id: w.b.statusId, name: `hijacked` })),
  [`statuses.delete`]: wr(`statuses.delete`, (w) => ({ op: `delete`, id: w.b.statusId })),
  [`prompts.list`]: r(`prompts.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`prompts.get`]: r(`prompts.get`, (w) => ({ op: `get`, id: w.b.promptId })),
  [`prompts.create`]: wr(`prompts.create`, (w) => ({ op: `create`, teamId: w.b.teamId, name: `leak`, body: `leak` })),
  [`prompts.update`]: wr(`prompts.update`, (w) => ({ op: `update`, id: w.b.promptId, body: `hijacked` })),
  [`prompts.delete`]: wr(`prompts.delete`, (w) => ({ op: `delete`, id: w.b.promptId })),
  // EXP-1663
  [`skills.list teamId`]: r(`skills.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`skills.list unfiltered`]: r(`skills.list`, () => ({ op: `list` })),
  [`skills.get`]: r(`skills.get`, (w) => ({ op: `get`, id: w.b.skillId })),
  // #EXP-2328
  [`design_systems.list teamId`]: r(`design_systems.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`design_systems.list unfiltered`]: r(`design_systems.list`, () => ({ op: `list` })),
  [`design_systems.get`]: r(`design_systems.get`, (w) => ({ op: `get`, id: w.b.designSystemId, version: 1 })),
  [`design_systems.render_draft`]: r(`design_systems.render_draft`, (w) => ({ op: `render_draft`, id: w.b.designSystemId, surface: { root: { id: `s`, component: `Stack` } } })),
  [`design_systems.export`]: r(`design_systems.export`, (w) => ({ op: `export`, id: w.b.designSystemId, version: 1, target: `css` })),
  [`design_systems.create`]: wr(`design_systems.create`, (w) => ({ op: `create`, teamId: w.b.teamId, name: `leak` })),
  [`design_systems.update`]: wr(`design_systems.update`, (w) => ({ op: `update`, id: w.b.designSystemId, expectedRevision: 2, patch: { guidance: `hijacked` } })),
  [`design_systems.publish`]: wr(`design_systems.publish`, (w) => ({ op: `publish`, id: w.b.designSystemId, expectedRevision: 2 })),
  [`design_systems.set_default`]: wr(`design_systems.set_default`, (w) => ({ op: `set_default`, teamId: w.b.teamId, designSystemId: w.b.designSystemId })),
  [`skills.get by name`]: r(`skills.get`, () => ({ op: `get`, name: `teamb-secret-skill` })),
  [`skills.create`]: wr(`skills.create`, (w) => ({ op: `create`, teamId: w.b.teamId, name: `leak`, description: `leak`, body: `leak` })),
  [`skills.update`]: wr(`skills.update`, (w) => ({ op: `update`, id: w.b.skillId, body: `hijacked` })),
  [`skills.delete`]: wr(`skills.delete`, (w) => ({ op: `delete`, id: w.b.skillId })),
  [`agents.list`]: r(`agents.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`agents.get`]: r(`agents.get`, (w) => ({ op: `get`, id: w.b.agentId })),
  [`agents.create`]: wr(`agents.create`, (w) => ({ op: `create`, teamId: w.b.teamId, name: `leak`, deviceId: `leak` })),
  [`agents.update`]: wr(`agents.update`, (w) => ({ op: `update`, id: w.b.agentId, instructions: `hijacked` })),
  [`agents.delete`]: wr(`agents.delete`, (w) => ({ op: `delete`, id: w.b.agentId })),
  [`mcp_servers.list`]: r(`mcp_servers.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`mcp_servers.create`]: wr(`mcp_servers.create`, (w) => ({ op: `create`, teamId: w.b.teamId, url: `https://leak.test/mcp` })),
  [`mcp_servers.delete`]: wr(`mcp_servers.delete`, (w) => ({ op: `delete`, id: w.b.mcpServerId })),
  [`mcp_servers.events`]: r(`mcp_servers.events`, (w) => ({ op: `events`, id: w.b.mcpServerId })),
  [`mcp_servers.subscribe`]: wr(`mcp_servers.subscribe`, (w) => ({ op: `subscribe`, id: w.b.mcpServerId, name: `issue.created` })),
  [`mcp_servers.unsubscribe`]: wr(`mcp_servers.unsubscribe`, (w) => ({ op: `unsubscribe`, id: w.b.mcpServerId, subscriptionId: w.b.mcpServerId })),
  [`repositories.list`]: r(`repositories.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`repositories.create`]: wr(`repositories.create`, (w) => ({ op: `create`, teamId: w.b.teamId, fullName: `leak/leak` })),
  [`repositories.credentials`]: wr(`repositories.credentials`, (w) => ({ op: `credentials`, repositoryId: w.b.repositoryId })),
  [`repositories.runs teamId`]: r(`repositories.runs`, (w) => ({ op: `runs`, teamId: w.b.teamId })),
  [`repositories.runs repositoryId`]: r(`repositories.runs`, (w) => ({ op: `runs`, repositoryId: w.b.repositoryId })),
  [`repositories.run_log runId`]: r(`repositories.run_log`, (w) => ({ op: `run_log`, runId: w.b.ciRunId })),
  [`repositories.run_log jobId`]: r(`repositories.run_log`, (w) => ({ op: `run_log`, jobId: w.b.ciJobId })),
  [`repositories.rerun`]: wr(`repositories.rerun`, (w) => ({ op: `rerun`, runId: w.b.ciRunId })),
  [`repositories.cancel_run`]: wr(`repositories.cancel_run`, (w) => ({ op: `cancel_run`, runId: w.b.ciRunId })),
  [`repositories.run_first`]: wr(`repositories.run_first`, (w) => ({ op: `run_first`, pullRequestId: w.b.pullRequestId, first: true })),
  [`repositories.configure_ci`]: wr(`repositories.configure_ci`, (w) => ({ op: `configure_ci`, repositoryId: w.b.repositoryId, enabled: true })),
  [`repositories.rename`]: wr(`repositories.rename`, (w) => ({ op: `rename`, repositoryId: w.b.repositoryId, name: `leak` })),
  [`repositories.restore`]: wr(`repositories.restore`, (w) => ({ op: `restore`, repositoryId: w.b.repositoryId })),
  [`repositories.sync`]: wr(`repositories.sync`, (w) => ({ op: `sync`, repositoryId: w.b.repositoryId, mode: `none` })),
  // apps
  [`apps.list teamId`]: r(`apps.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`apps.list unfiltered`]: r(`apps.list`, () => ({ op: `list` })),
  [`apps.get`]: r(`apps.get`, (w) => ({ op: `get`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.upsert`]: wr(`apps.upsert`, (w) => ({ op: `upsert`, slug: w.b.appSlug, teamId: w.b.teamId, package: { root: { id: `r`, component: `Text`, props: { text: `x` } } } })),
  [`apps.publish`]: wr(`apps.publish`, (w) => ({ op: `publish`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.delete`]: wr(`apps.delete`, (w) => ({ op: `delete`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.access`]: wr(`apps.access`, (w) => ({ op: `access`, slug: w.b.appSlug, teamId: w.b.teamId, default: `none` })),
  [`apps.ensure_agent`]: wr(`apps.ensure_agent`, (w) => ({ op: `ensure_agent`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.catalog`]: r(`apps.catalog`, () => ({ op: `catalog` })),
  [`apps.render`]: r(`apps.render`, (w) => ({ op: `render`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.screenshot`]: wr(`apps.screenshot`, (w) => ({ op: `screenshot`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.records_list`]: r(`apps.records_list`, (w) => ({ op: `records_list`, slug: w.b.appSlug, teamId: w.b.teamId })),
  [`apps.records_upsert`]: wr(`apps.records_upsert`, (w) => ({ op: `records_upsert`, slug: w.b.appSlug, teamId: w.b.teamId, kind: `note`, data: { text: `leak` } })),
  [`apps.records_delete`]: wr(`apps.records_delete`, (w) => ({ op: `records_delete`, slug: w.b.appSlug, teamId: w.b.teamId, id: w.b.recordId })),
  [`apps.records_history`]: r(`apps.records_history`, (w) => ({ op: `records_history`, slug: w.b.appSlug, teamId: w.b.teamId, id: w.b.recordId })),
  [`apps.records_restore`]: wr(`apps.records_restore`, (w) => ({ op: `records_restore`, slug: w.b.appSlug, teamId: w.b.teamId, id: w.b.recordId, eventId: w.b.recordId })),
  [`apps.handoff`]: wr(`apps.handoff`, (w) => ({ op: `handoff`, slug: w.b.appSlug, teamId: w.b.teamId, tool: `ask` })),
  // sessions_send (the verb)
  [`sessions_send teamId`]: wr(`sessions_send`, (w) => ({ teamId: w.b.teamId, deviceId: w.personal, text: `leak` })),
  [`sessions_send B session`]: wr(`sessions_send`, (w) => ({ sessionId: w.b.sessionId, text: `leak` })),
  [`sessions_send B session stop`]: wr(`sessions_send`, (w) => ({ sessionId: w.b.sessionId, stop: true })),
  [`sessions_send B agent`]: wr(`sessions_send`, (w) => ({ agentId: w.b.agentId, text: `leak` })),
  [`sessions_send B parent`]: wr(`sessions_send`, (w) => ({ parentId: w.b.sessionId, text: `leak` })),
  [`sessions_send B app`]: wr(`sessions_send`, (w) => ({ appId: w.b.appId, text: `leak` })),
  [`sessions_send B prompt`]: wr(`sessions_send`, (w) => ({ deviceId: w.personal, promptId: w.b.promptId })),
  [`sessions_send B issue`]: wr(`sessions_send`, (w) => ({ deviceId: w.personal, issueIds: [w.b.identifier], text: `leak` })),
  [`sessions_send B repository`]: wr(`sessions_send`, (w) => ({ deviceId: w.personal, repositoryId: w.b.repositoryId, text: `leak` })),
  [`sessions_send B mcp server`]: wr(`sessions_send`, (w) => ({ deviceId: w.personal, mcpServerIds: [w.b.mcpServerId], text: `leak` })),
  // Answers (its own session) but watches nothing outside its team: below.
  [`sessions_send wakeOn B`]: r(`sessions_send`, (w) => ({ sessionId: w.callerId, wakeOn: [w.b.sessionId] })),
  // sessions
  [`sessions.get B`]: r(`sessions.get`, (w) => ({ op: `get`, id: w.b.sessionId, messages: 5 })),
  [`sessions.get own`]: r(`sessions.get`, () => ({ op: `get` })),
  [`sessions.list teamId`]: r(`sessions.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`sessions.list B agent`]: r(`sessions.list`, (w) => ({ op: `list`, agentId: w.b.agentId })),
  [`sessions.list unfiltered`]: r(`sessions.list`, () => ({ op: `list` })),
  // #EXP-2341: a device's reach naming B's session keeps nothing; B's rows never match.
  [`sessions.history search`]: r(`sessions.history`, (w) => ({ op: `history`, mode: `search`, query: MARK, reach: [w.b.sessionId] })),
  [`sessions.history read`]: r(`sessions.history`, (w) => ({ op: `history`, mode: `read`, ref: `t1`, reach: [w.b.sessionId] })),
  [`sessions.link B issue to own`]: wr(`sessions.link`, (w) => ({ op: `link`, issueIds: [w.b.identifier] })),
  [`sessions.link to B session`]: wr(`sessions.link`, (w) => ({ op: `link`, issueIds: [w.issueA.identifier], sessionId: w.b.sessionId })),
  [`sessions.unlink`]: wr(`sessions.unlink`, (w) => ({ op: `unlink`, issueId: w.b.issueId, sessionId: w.b.sessionId })),
  [`sessions.configure`]: wr(`sessions.configure`, (w) => ({ op: `configure`, sessionId: w.b.sessionId, model: `leak` })),
  [`sessions.escalate`]: wr(`sessions.escalate`, (w) => ({ op: `escalate`, messageId: w.b.messageId })),
  [`sessions.end`]: wr(`sessions.end`, (w) => ({ op: `end`, id: w.b.sessionId, summary: `hijacked` })),
  // session_self: the caller's OWN session only; it must still answer nothing of B.
  [`session_self.suggest`]: r(`session_self.suggest`, () => ({ op: `suggest`, replies: [`ok`] })),
  [`session_self.compact`]: r(`session_self.compact`, () => ({ op: `compact`, reason: `test` })),
  [`session_self.quiet`]: r(`session_self.quiet`, () => ({ op: `quiet` })),
  [`session_self.report_bug`]: r(`session_self.report_bug`, () => ({ op: `report_bug`, title: `x`, description: `x` })),
  // show (the verb): the caller's own card.
  [`show`]: r(`show`, () => ({ title: `Hello`, result: false, surface: { version: `1.0`, root: { id: `t`, component: `Text`, props: { text: `hi` } } } })),
  // pr
  [`pr.open`]: wr(`pr.open`, (w) => ({ op: `open`, title: `leak`, repositoryId: w.b.repositoryId, issueIds: [w.b.identifier] })),
  [`pr.merge`]: wr(`pr.merge`, (w) => ({ op: `merge`, pullRequestId: w.b.pullRequestId })),
  [`pr.close`]: wr(`pr.close`, (w) => ({ op: `close`, pullRequestId: w.b.pullRequestId })),
  [`pr.retarget`]: wr(`pr.retarget`, (w) => ({ op: `retarget`, pullRequestId: w.b.pullRequestId, base: `dev` })),
  [`pr.update`]: wr(`pr.update`, (w) => ({ op: `update`, pullRequestId: w.b.pullRequestId, title: `hijacked` })),
  [`pr.update by repo`]: wr(`pr.update`, (w) => ({ op: `update`, repositoryId: w.b.repositoryId, prNumber: 7, title: `hijacked` })),
  [`pr.unlink`]: wr(`pr.unlink`, (w) => ({ op: `unlink`, issueId: w.b.issueId, pullRequestId: w.b.pullRequestId })),
  [`pr.files`]: r(`pr.files`, (w) => ({ op: `files`, pullRequestId: w.b.pullRequestId })),
  [`pr.get`]: r(`pr.get`, (w) => ({ op: `get`, pullRequestId: w.b.pullRequestId })),
  // devices
  [`devices.list unfiltered`]: r(`devices.list`, () => ({ op: `list` })),
  [`devices.list teamId`]: r(`devices.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`devices.account_login`]: wr(`devices.account_login`, (w) => ({ op: `account_login`, deviceId: w.b.deviceId, agent: `claude` })),
  // #EXP-2305: share / unshare / runner on the machine shared only with B.
  [`devices.share`]: wr(`devices.share`, (w) => ({ op: `share`, deviceId: w.b.deviceId, teamId: w.b.teamId })),
  [`devices.share ci`]: wr(`devices.share`, (w) => ({ op: `share`, deviceId: w.b.deviceId, teamId: w.b.teamId, role: `ci` })),
  [`devices.unshare`]: wr(`devices.unshare`, (w) => ({ op: `unshare`, deviceId: w.b.deviceId, teamId: w.b.teamId })),
  [`devices.runner`]: wr(`devices.runner`, (w) => ({ op: `runner`, deviceId: w.b.deviceId, enabled: true })),
  // #EXP-2363: a person's cloud device is full-access only: a team's agent
  // neither reads nor changes it (a fresh id: never B's either).
  [`devices.cloud`]: r(`devices.cloud`, () => ({ op: `cloud` })),
  [`devices.cloud_create`]: wr(`devices.cloud_create`, () => ({ op: `cloud_create` })),
  [`devices.cloud_suspend`]: wr(`devices.cloud_suspend`, () => ({ op: `cloud_suspend`, id: crypto.randomUUID() })),
  [`devices.cloud_restart`]: wr(`devices.cloud_restart`, () => ({ op: `cloud_restart`, id: crypto.randomUUID() })),
  [`devices.cloud_reset`]: wr(`devices.cloud_reset`, () => ({ op: `cloud_reset`, id: crypto.randomUUID() })),
  [`devices.cloud_delete`]: wr(`devices.cloud_delete`, () => ({ op: `cloud_delete`, id: crypto.randomUUID() })),
  // #FEED-295: b's box is U's own machine, but shared only with team B.
  [`transfers.send push to B`]: wr(`transfers.send`, (w) => ({ op: `send`, fromDeviceId: w.personal, toDeviceId: w.b.deviceId, srcPath: `~/a`, destPath: `~/b` })),
  [`transfers.send pull from B`]: wr(`transfers.send`, (w) => ({ op: `send`, fromDeviceId: w.b.deviceId, toDeviceId: w.personal, srcPath: `~/a`, destPath: `~/b` })),
  [`transfers.list`]: r(`transfers.list`, () => ({ op: `list` })),
  [`transfers.status`]: r(`transfers.status`, () => ({ op: `status`, transferId: crypto.randomUUID() })),
  [`transfers.cancel`]: wr(`transfers.cancel`, () => ({ op: `cancel`, transferId: crypto.randomUUID() })),
  // events
  [`events.emit`]: wr(`events.emit`, (w) => ({ op: `emit`, name: `leak`, teamId: w.b.teamId })),
  [`events.list teamId`]: r(`events.list`, (w) => ({ op: `list`, teamId: w.b.teamId })),
  [`events.list unfiltered`]: r(`events.list`, () => ({ op: `list` })),
  // notifications: the caller's own, but one about team B is B's.
  [`notifications.list`]: r(`notifications.list`, () => ({ op: `list` })),
  [`notifications.mark_read B`]: wr(`notifications.mark_read`, (w) => ({ op: `mark_read`, id: w.b.notificationId })),
  [`notifications.mark_read all`]: r(`notifications.mark_read`, () => ({ op: `mark_read`, all: true })),
  // VAPP-356: only an app's action sends one; an agent caller is refused.
  [`notifications.push`]: wr(`notifications.push`, () => ({ op: `push`, title: `leak` })),
}

/** Ops whose case cannot assert the B rule as a refusal, with why. */
const EXEMPT: Record<string, string> = {}

const surface = () => {
  const all: string[] = []
  for (const spec of NOUN_TOOLS) {
    if (spec.verb) all.push(spec.name)
    for (const op of Object.keys(spec.ops ?? {})) all.push(`${spec.name}.${op}`)
  }
  return all
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) {
    await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
  }
})

describe(`team isolation matrix covers the whole MCP surface (#EXP-1440)`, () => {
  it(`every noun op and both verbs have a case or an exemption`, () => {
    const covered = new Set(Object.values(CASES).map((c) => c.covers))
    const missing = surface().filter((row) => !covered.has(row) && !(row in EXEMPT))
    expect(missing).toEqual([])
    expect(surface()).toEqual(expect.arrayContaining([`sessions_send`, `show`]))
    // No stale case for an op that no longer exists.
    expect([...covered].filter((row) => !surface().includes(row))).toEqual([])
  })
})

describe.skipIf(!ready.ok)(`an agent-tree caller of team A never reaches team B (#EXP-1440)`, () => {
  let w: World
  let tools: (name: string) => Call
  beforeAll(async () => {
    vi.stubGlobal(`fetch`, async () => {
      throw new Error(`network disabled in this test`)
    })
    w = await world()
    // Another suite's merge-train tick (one shared database) may pass B's
    // repository mid-case and settle its PR's display state: settle it first,
    // so a snapshot diff can only come from the call under test.
    await runRepository(w.b.repositoryId)
    tools = await callerTools(w)
  }, 60_000)
  afterAll(() => {
    vi.unstubAllGlobals()
  })

  it.each(Object.entries(CASES))(`%s`, async (_name, testCase) => {
    const [noun] = testCase.covers.split(`.`)
    const before = await snapshotB(w)
    const result = await tools(noun!)(testCase.args(w))
    const text = result.content.map((part) => part.text ?? ``).join(`\n`)
    expect(text, `the marker leaked`).not.toContain(MARK)
    if (testCase.kind === `write`) {
      expect(result.isError, `a write into B succeeded: ${text}`).toBe(true)
    } else if (!result.isError) {
      for (const id of secretIds(w)) expect(text, `an id of B leaked`).not.toContain(id)
    }
    expect(await snapshotB(w), `a row of B changed`).toEqual(before)
  })

  // #EXP-2305 (device-sharing.json `pickupCases`): the owner is never
  // restricted on their own machine, so b-box lists (never team B's id) and
  // runs the person's A chats; sharing only adds teammates.
  it(`devices list (no teamId) lists b-box, the person's own machine, but never team B's id`, async () => {
    const result = await tools(`devices`)({ op: `list` })
    expect(result.isError, result.content[0]?.text).toBeFalsy()
    const text = result.content[0]!.text!
    expect(text).toContain(w.personal)
    expect(text).toContain(w.b.deviceId)
    expect(text).not.toContain(w.b.teamId)
  })

  it(`sessions_send starts the person's A chat on b-box (the owner's machine)`, async () => {
    const start = await tools(`sessions_send`)({ text: `On b-box`, deviceId: w.b.deviceId })
    expect(start.isError, start.content[0]?.text).toBeFalsy()
  })

  it(`wakeOn never watches a session of B`, async () => {
    const result = await tools(`sessions_send`)({ sessionId: w.callerId, wakeOn: [w.b.sessionId] })
    expect(result.isError, result.content[0]?.text).toBeFalsy()
    expect(await watchedSessionIds(w.callerId)).not.toContain(w.b.sessionId)
  })

  it(`the personal machine still starts a chat in A`, async () => {
    const started = await tools(`sessions_send`)({ text: `On my box`, deviceId: w.personal })
    expect(started.isError, started.content[0]?.text).toBeFalsy()
    const { sessionId } = JSON.parse(started.content[0]!.text!) as { sessionId: string }
    const [row] = await db
      .select({ teamId: sessions.teamId, deviceId: sessions.deviceId })
      .from(sessions)
      .where(eq(sessions.id, sessionId))
    expect(row).toMatchObject({ teamId: w.teamA, deviceId: w.personal })
  })
})

describe.skipIf(!ready.ok)(`somebody in none of the teams reaches nothing of team B`, () => {
  let w: World
  let tools: (name: string) => Call
  beforeAll(async () => {
    vi.stubGlobal(`fetch`, async () => {
      throw new Error(`network disabled in this test`)
    })
    w = await world()
    await runRepository(w.b.repositoryId)
    tools = await outsiderTools(await user())
  }, 60_000)
  afterAll(() => {
    vi.unstubAllGlobals()
  })

  it.each(Object.entries(CASES))(`%s`, async (_name, testCase) => {
    const [noun] = testCase.covers.split(`.`)
    const before = await snapshotB(w)
    const args = testCase.args(w)
    const result = await tools(noun!)(args)
    const text = result.content.map((part) => part.text ?? ``).join(`\n`)
    expect(text, `the marker leaked`).not.toContain(MARK)
    // What the caller named may come back; nothing they did not know.
    const named = JSON.stringify(args)
    if (!result.isError) for (const id of secretIds(w)) if (!named.includes(id)) expect(text, `an id of B leaked`).not.toContain(id)
    expect(await snapshotB(w), `a row of B changed`).toEqual(before)
  })
})

describe.skipIf(!ready.ok)(`a person's own machine shared only with another team (#EXP-2305: the owner is never restricted)`, () => {
  it(`resolveSessionDevice serves it unshared for A and shared for B`, async () => {
    const u = await user()
    const teamA = await team(`Alpha`, u.id)
    const teamB = await team(`Beta`, u.id)
    const bBox = `b-box-${id8()}`
    await db.insert(devices).values({ userId: u.id, deviceId: bBox, label: `b`, kind: `server`, sharedTeamIds: [teamB] })
    await expect(resolveSessionDevice(u.id, teamA, bBox)).resolves.toMatchObject({ shared: false, ownerId: u.id })
    await expect(resolveSessionDevice(u.id, teamB, bBox)).resolves.toMatchObject({ shared: true, ownerId: u.id })
  })
})

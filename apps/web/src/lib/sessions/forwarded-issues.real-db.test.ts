// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import fixture from "@exp/domain-contract/fixtures/session-brief.json"
import { db } from "@/db/connection"
import { agents, boards, devices, issues, messages, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// session-brief.json FORWARDED ISSUES: a message keeps the ids of the issues
// it forwards; their section is composed when it is read, and the stored
// text goes in the update that consumes the message, on every path. Against
// the REAL migrated Postgres.

process.env.BETTER_AUTH_SECRET ||= `forwarded-issues-test-secret-0123456789abcdef`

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

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'messages' AND column_name = 'forwarded_issue_ids')
    AND EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'clear_issue_brief') AS ok
`)
if (!ready.ok) console.info(`[forwarded-issues.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)

const GONE = fixture.unavailableIssues.one
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

const caller = (userId: string) =>
  sessionsRouter.createCaller({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) } as never)
const message = async (id: string) => (await db.select().from(messages).where(eq(messages.id, id)).limit(1))[0]!

async function user() {
  const id = `fwi-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@fwi.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function teamOf(owner: string) {
  const [team] = await db.insert(teams).values({ name: `Fwi`, slug: `fwi-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  const [board] = await db
    .insert(boards)
    .values({ teamId: team!.id, name: `Core`, slug: `core-${id8()}`, prefix: `FW` })
    .returning({ id: boards.id })
  return { teamId: team!.id, boardId: board!.id }
}

async function world() {
  const owner = await user()
  const { teamId, boardId } = await teamOf(owner)
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const [agent] = await db
    .insert(agents)
    .values({ teamId, name: `Agent`, defaults: { deviceId, cli: null, account: null, model: null }, ownerId: owner })
    .returning({ id: agents.id })
  const issue = async (title: string, description = `About ${title}.`) =>
    (await db.insert(issues).values({ boardId, teamId, title, description, creatorId: owner }).returning())[0]!
  /** An agent conversation already under way. */
  const running = async () => {
    const first = await sendSession({ userId: owner, input: { agentId: agent!.id, text: `Hi.` } })
    await db.update(sessions).set({ status: `idle`, startedAt: new Date() }).where(eq(sessions.id, first.sessionId))
    await db.update(messages).set({ consumedAt: new Date() }).where(eq(messages.id, first.messageId!))
    return first.sessionId
  }
  const forward = async (sessionId: string, issueIds: string[]) =>
    (await sendSession({ userId: owner, input: { sessionId, text: `Please look.`, issueIds } })).messageId!
  return { owner, teamId, boardId, deviceId, agentId: agent!.id, issue, running, forward }
}

describe.skipIf(!ready.ok)(`forwarded issues are read at pick-up`, () => {
  it(`a forward keeps the ids in order, their count, and the text until it is consumed`, async () => {
    const w = await world()
    const [a, b] = [await w.issue(`Alpha`), await w.issue(`Beta`)]
    const row = await message(await w.forward(await w.running(), [b.id, a.id, b.id]))
    expect(row.forwardedIssueIds).toEqual([b.id, a.id])
    expect(row.forwardedIssueCount).toBe(2)
    expect(row.issueBrief).toContain(`About Beta.`)
    const plain = await sendSession({ userId: w.owner, input: { sessionId: row.sessionId!, text: `No issue.` } })
    expect(await message(plain.messageId!)).toMatchObject({ forwardedIssueIds: null, forwardedIssueCount: null, issueBrief: null })
  })

  it(`sessions.consume clears the text and keeps the ids`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sessionId = await w.running()
    const id = await w.forward(sessionId, [a.id])
    await caller(w.owner).consume({ sessionId, messageIds: [id] })
    const row = await message(id)
    expect(row.consumedAt).not.toBeNull()
    expect(row.issueBrief).toBeNull()
    expect(row.forwardedIssueIds).toEqual([a.id])
  })

  it(`a new conversation: claim clears the text, a relaunch's brief still has the issues`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sent = await sendSession({ userId: w.owner, input: { agentId: w.agentId, text: `Please look.`, issueIds: [a.id] } })
    const before = await caller(w.owner).brief({ sessionId: sent.sessionId, deviceId: w.deviceId })
    await caller(w.owner).claim({ sessionId: sent.sessionId, deviceId: w.deviceId })
    const row = await message(sent.messageId!)
    expect(row.consumedAt).not.toBeNull()
    expect(row.issueBrief).toBeNull()
    // An older device names no device.
    const after = await caller(w.owner).brief({ sessionId: sent.sessionId })
    expect(after.brief).toBe(before.brief)
    expect(after.brief).toContain(`### ${a.identifier}\n\nAbout Alpha.`)
  })

  it(`every write that leaves a consumed row clears it, an insert too`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sessionId = await w.running()
    const id = await w.forward(sessionId, [a.id])
    // The ended space's sweep and any later path: a plain UPDATE.
    await db.execute(sql`UPDATE messages SET consumed_at = now() WHERE id = ${id}`)
    expect((await message(id)).issueBrief).toBeNull()
    await db.update(messages).set({ issueBrief: `again` }).where(eq(messages.id, id))
    expect((await message(id)).issueBrief).toBeNull()
    const source = await message(id)
    const copy = crypto.randomUUID()
    await db.insert(messages).values({ ...source, id: copy, clientMessageId: null, issueBrief: `text`, consumedAt: new Date() })
    expect((await message(copy)).issueBrief).toBeNull()
  })

  it(`a message without ids keeps its text when it is consumed, and its brief`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sent = await sendSession({ userId: w.owner, input: { agentId: w.agentId, text: `Old.`, issueIds: [a.id] } })
    await db.update(messages).set({ forwardedIssueIds: null, forwardedIssueCount: null }).where(eq(messages.id, sent.messageId!))
    await caller(w.owner).claim({ sessionId: sent.sessionId, deviceId: w.deviceId })
    const row = await message(sent.messageId!)
    expect(row.consumedAt).not.toBeNull()
    expect(row.issueBrief).toContain(`About Alpha.`)
    expect((await caller(w.owner).brief({ sessionId: sent.sessionId })).brief).toContain(`About Alpha.`)
  })

  it(`sessions.forwardedIssues answers with the issues as they are now`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sessionId = await w.running()
    const id = await w.forward(sessionId, [a.id])
    const plain = await sendSession({ userId: w.owner, input: { sessionId, text: `No issue.` } })
    await db.update(issues).set({ description: `Changed since.` }).where(eq(issues.id, a.id))
    const ask = () => caller(w.owner).forwardedIssues({ sessionId, deviceId: w.deviceId, messageIds: [id, plain.messageId!] })
    const expected = [{ messageId: id, issueBrief: `## Issues\n\n- ${a.identifier} Alpha\n\n### ${a.identifier}\n\nChanged since.` }]
    expect(await ask()).toEqual(expected)
    await caller(w.owner).consume({ sessionId, messageIds: [id] })
    expect(await ask()).toEqual(expected)
  })

  it(`an issue in the trash, on an archived or a trashed board, purged or in a team that is out of reach is said to be gone`, async () => {
    const w = await world()
    const sessionId = await w.running()
    const ask = async (id: string) =>
      (await caller(w.owner).forwardedIssues({ sessionId, deviceId: w.deviceId, messageIds: [id] }))[0]!.issueBrief
    const [kept, gone] = [await w.issue(`Kept`), await w.issue(`Gone`)]
    const both = await w.forward(sessionId, [gone.id, kept.id])

    await db.update(issues).set({ deletedAt: new Date() }).where(eq(issues.id, gone.id))
    const partly = `## Issues\n\n- ${kept.identifier} Kept\n\n${GONE}\n\n### ${kept.identifier}\n\nAbout Kept.`
    expect(await ask(both)).toBe(partly)
    await db.delete(issues).where(eq(issues.id, gone.id))
    expect(await ask(both)).toBe(partly)

    const one = await w.forward(sessionId, [kept.id])
    await db.update(boards).set({ archivedAt: new Date() }).where(eq(boards.id, w.boardId))
    expect(await ask(one)).toBe(`## Issues\n\n${GONE}`)
    await db.update(boards).set({ archivedAt: null, deletedAt: new Date() }).where(eq(boards.id, w.boardId))
    expect(await ask(one)).toBe(`## Issues\n\n${GONE}`)
    await db.update(boards).set({ deletedAt: null }).where(eq(boards.id, w.boardId))
    expect(await ask(one)).toContain(`About Kept.`)

    // Ids stay ids: one of a team outside the tree gives nothing away.
    const other = await teamOf(w.owner)
    const [foreign] = await db
      .insert(issues)
      .values({ boardId: other.boardId, teamId: other.teamId, title: `Foreign`, creatorId: w.owner })
      .returning()
    await db.update(messages).set({ forwardedIssueIds: [foreign!.id] }).where(eq(messages.id, one))
    expect(await ask(one)).toBe(`## Issues\n\n${GONE}`)
  })

  it(`a first prompt whose issue is gone says so`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sent = await sendSession({ userId: w.owner, input: { agentId: w.agentId, text: `Please look.`, issueIds: [a.id] } })
    await db.update(issues).set({ deletedAt: new Date() }).where(eq(issues.id, a.id))
    expect((await caller(w.owner).brief({ sessionId: sent.sessionId })).brief).toBe(`## Request\n\nPlease look.\n\n## Issues\n\n${GONE}`)
  })

  it(`only the session's device, only its own messages`, async () => {
    const w = await world()
    const a = await w.issue(`Alpha`)
    const sessionId = await w.running()
    const id = await w.forward(sessionId, [a.id])
    const chat = await sendSession({ userId: w.owner, input: { teamId: w.teamId, deviceId: w.deviceId, text: `Another chat.` } })
    expect(await caller(w.owner).forwardedIssues({ sessionId: chat.sessionId, deviceId: w.deviceId, messageIds: [id] })).toEqual([])
    await expect(caller(w.owner).forwardedIssues({ sessionId, deviceId: `dev-other`, messageIds: [id] })).rejects.toMatchObject({ code: `CONFLICT` })
    await expect(caller(w.owner).brief({ sessionId, deviceId: `dev-other` })).rejects.toMatchObject({ code: `CONFLICT` })
    const mate = await user()
    await db.insert(teamMembers).values({ teamId: w.teamId, userId: mate, role: `member` })
    await expect(caller(mate).forwardedIssues({ sessionId, deviceId: w.deviceId, messageIds: [id] })).rejects.toThrow()
    expect(await caller(w.owner).forwardedIssues({ sessionId: crypto.randomUUID(), deviceId: w.deviceId, messageIds: [id] })).toEqual([])
    // Moved to a teammate's computer: the old device hears that too, not that it may not ask.
    const theirs = `dev-${id8()}`
    await db.insert(devices).values({ userId: mate, deviceId: theirs, label: `their box`, kind: `server`, sharedTeamIds: [w.teamId] })
    await db.update(sessions).set({ deviceId: theirs }).where(eq(sessions.id, sessionId))
    await expect(caller(w.owner).brief({ sessionId, deviceId: w.deviceId })).rejects.toMatchObject({ code: `CONFLICT` })
    await expect(caller(w.owner).brief({ sessionId, deviceId: theirs })).rejects.toMatchObject({ code: `FORBIDDEN` })
    await expect(caller(w.owner).brief({ sessionId })).rejects.toMatchObject({ code: `FORBIDDEN` })
  })
})

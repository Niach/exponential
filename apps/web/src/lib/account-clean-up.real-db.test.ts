// @vitest-environment node
// A whole account goes through the real routers on the real migrated
// Postgres: a person who used everything in a shared team, with a team of
// their own. Their rows go or lose their name as the keys say, a teammate's
// stay as they were.
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  agents,
  appRecords,
  apps,
  appVersions,
  comments,
  conversionEvents,
  designSystemDefaults,
  designSystems,
  designSystemVersions,
  devices,
  emailDeliveries,
  issueEvents,
  issues,
  messages,
  sessionIssues,
  sessions,
  teamInvites,
  teamMembers,
  teams,
  users,
  widgetSubmissions,
} from "@/db/schema"
import { inRollback, probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/steer`, async (original) => ({ ...(await original<object>()), getSteerRelayConfig: () => null }))
vi.mock(`@/lib/cloud/scheduler`, async (original) => ({ ...(await original<object>()), kickCloudScheduler: () => {} }))
vi.mock(`@/lib/storage`, async (original) => ({ ...(await original<object>()), deleteObject: async () => {} }))

const ready = await probeRealDb(`
  SELECT NOT EXISTS (SELECT 1 FROM pg_constraint WHERE contype = 'f' AND NOT condeferrable AND connamespace = 'public'::regnamespace)
    AND EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'design_system_versions_immutable') AS ok
`)
if (!ready.ok) console.info(`[account-clean-up.real-db] skipped: ${ready.reason}`)

const { FORMER_MEMBER_ID } = await import(`@/lib/account-deletion`)
const { usersRouter } = await import(`@/lib/trpc/users`)
const { adminRouter } = await import(`@/lib/trpc/admin`)
const { purgeBoardInTx } = await import(`@/lib/board-trash`)
const { teamsRouter } = await import(`@/lib/trpc/teams`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { users: [] as string[], teams: [] as string[] }
const ctx = (id: string, isAdmin = false) =>
  ({ session: { user: { id, isAdmin }, session: { id: `s-${id}` } }, db, request: new Request(`http://x.test`) }) as never

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(conversionEvents).where(inArray(sql`${conversionEvents.properties} ->> 'teamId'`, made.teams))
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  if (made.users.length) await db.delete(users).where(inArray(users.id, made.users))
})

async function person(isAdmin = false): Promise<string> {
  const id = `clean-${crypto.randomUUID()}`
  const now = new Date()
  await db.insert(users).values({ id, name: `Tester`, email: `${id}@clean.test`, emailVerified: true, isAdmin, createdAt: now, updatedAt: now })
  made.users.push(id)
  return id
}

async function teamOf(...owners: string[]): Promise<string> {
  const [team] = await db.insert(teams).values({ name: `Clean`, slug: `clean-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values(owners.map((userId) => ({ teamId: team!.id, userId, role: `owner` as const })))
  return team!.id
}

async function design(teamId: string, by: string) {
  const [system] = await db.insert(designSystems).values({ teamId, name: `System ${id8()}`, createdById: by, updatedById: by, publishedVersion: 1 }).returning()
  const [version] = await db
    .insert(designSystemVersions)
    .values({ teamId, designSystemId: system!.id, number: 1, document: { tokens: { a: 1 } } as never, note: `First`, publishedById: by })
    .returning()
  return { system: system!, version: version! }
}

async function chat(teamId: string, userId: string, deviceId: string, more: Partial<typeof sessions.$inferInsert> = {}): Promise<string> {
  const id = crypto.randomUUID()
  await db.insert(sessions).values({ id, rootId: id, teamId, userId, deviceId, status: `ended`, shared: true, title: `Chat`, ...more })
  return id
}

/** What `userId` leaves in a shared team, and what `mate` has beside it. */
async function everything(userId: string, mate: string, teamId: string) {
  const boardId = crypto.randomUUID()
  await db.execute(sql`INSERT INTO boards (id, team_id, name, slug, prefix) VALUES (${boardId}, ${teamId}, 'Board', ${`b-${id8()}`}, ${`C${id8().slice(0, 3).toUpperCase()}`})`)
  const [mine, theirs] = [`dev-${id8()}`, `dev-${id8()}`]
  await db.insert(devices).values([
    { userId, deviceId: mine, label: mine, kind: `desktop` },
    { userId: mate, deviceId: theirs, label: theirs, kind: `desktop`, sharedTeamIds: [teamId] },
  ])
  const agent = async (ownerId: string) => (await db.insert(agents).values({ teamId, name: `Agent ${id8()}`, ownerId }).returning({ id: agents.id }))[0]!.id
  const [myAgent, mateAgent] = [await agent(userId), await agent(mate)]
  const email = `${userId}@clean.test`
  const issue = async (by: string, byAgent: string, number: number, description: string) =>
    (
      await db
        .insert(issues)
        .values({ teamId, boardId, number, identifier: `C${id8()}-${number}`, title: `Issue ${number}`, description, creatorId: by, creatorAgentId: byAgent, assigneeId: userId, deletedBy: by })
        .returning({ id: issues.id })
    )[0]!.id
  const myIssue = await issue(userId, myAgent, 1, `For @${email}`)
  const mateIssue = await issue(mate, mateAgent, 2, `Plain`)
  await db.insert(comments).values([
    { teamId, boardId, issueId: myIssue, authorId: userId, body: `Mine` },
    { teamId, boardId, issueId: myIssue, authorId: mate, body: `Theirs, @${email}` },
    { teamId, boardId, issueId: mateIssue, authorId: userId, body: `Mine too` },
  ])

  // One chat on the person's own machine, one on the teammate's (it is
  // handed over), one of the teammate's; the first wrote into the others.
  const own = await chat(teamId, userId, mine)
  const handed = await chat(teamId, userId, theirs, { startedBySessionId: own, startedByAgentId: myAgent, continuedFromId: own })
  const mates = await chat(teamId, mate, theirs, { startedBySessionId: own, startedByAgentId: myAgent, continuedFromId: own })
  await db.insert(sessionIssues).values(
    [own, handed, mates].map((sessionId) => ({
      sessionId,
      issueId: myIssue,
      teamId,
      boardId,
      ownerId: sessionId === mates ? mate : userId,
      source: `agent` as const,
      addedBy: userId,
      addedBySessionId: own,
    }))
  )
  for (const rootId of [own, handed, mates]) {
    await db.execute(sql`
      INSERT INTO messages (id, conversation_id, root_id, session_id, team_id, owner_id, author_kind, body, author_id, author_session_id)
      SELECT gen_random_uuid(), c.id, ${rootId}, ${rootId}, ${teamId}, ${rootId === mates ? mate : userId}, 'user', 'Hello', ${userId}, ${own}
      FROM conversations c WHERE c.session_id = ${rootId}`)
  }

  const [app] = await db
    .insert(apps)
    .values({ teamId, slug: `app-${id8()}`, name: `App`, createdBy: userId, publishedBy: userId, agentId: myAgent })
    .returning({ id: apps.id })
  await db.execute(sql`
    INSERT INTO app_versions (app_id, team_id, number, package, created_by, migration_by, session_id)
    VALUES (${app!.id}, ${teamId}, 1, '{}'::jsonb, ${userId}, ${userId}, ${own})`)
  const [record] = await db
    .insert(appRecords)
    .values({ appId: app!.id, teamId, kind: `entry`, data: { a: 1 } as never, authorId: userId, createdBy: userId, updatedBy: userId })
    .returning({ id: appRecords.id })
  const shared = await design(teamId, userId)
  await db.insert(designSystemDefaults).values({ teamId, designSystemId: shared.system.id, versionId: shared.version.id, state: `pinned`, setById: userId })
  return { myIssue, mateIssue, own, handed, mates, mateAgent, app: app!.id, record: record!.id, shared }
}

const one = async <T>(rows: Promise<T[]>) => (await rows)[0]

describe.skipIf(!ready.ok)(`an account's clean-up (real db)`, () => {
  const ways = {
    "by themselves": (me: string, _admin: string) => usersRouter.createCaller(ctx(me)).deleteAccount({ confirm: true }),
    "by an admin": (me: string, admin: string) => adminRouter.createCaller(ctx(admin, true)).deleteUser({ userId: me }),
  }
  it.each(Object.keys(ways) as Array<keyof typeof ways>)(`everything of a person goes, the team's stays: %s`, async (way) => {
    const [me, mate, admin] = [await person(), await person(), await person(true)]
    const team = await teamOf(me, mate)
    const solo = await teamOf(me)
    const w = await everything(me, mate, team)
    const gone = await design(solo, me)
    const before = {
      issue: await one(db.select().from(issues).where(eq(issues.id, w.mateIssue))),
      chat: await one(db.select().from(sessions).where(eq(sessions.id, w.mates))),
      agent: await one(db.select().from(agents).where(eq(agents.id, w.mateAgent))),
      record: await one(db.select().from(appRecords).where(eq(appRecords.id, w.record))),
    }

    await ways[way](me, admin)

    expect(await db.select().from(users).where(eq(users.id, me))).toEqual([])
    expect(await db.select().from(teams).where(eq(teams.id, solo))).toEqual([])
    expect(await db.select().from(designSystems).where(eq(designSystems.id, gone.system.id))).toEqual([])
    expect(await db.select().from(designSystemVersions).where(eq(designSystemVersions.id, gone.version.id))).toEqual([])
    expect(await db.select().from(sessions).where(eq(sessions.id, w.own))).toEqual([])

    // The team's version is the same, without its publisher.
    expect(await one(db.select().from(designSystemVersions).where(eq(designSystemVersions.id, w.shared.version.id)))).toEqual({ ...w.shared.version, publishedById: null })
    expect(await one(db.select().from(designSystems).where(eq(designSystems.id, w.shared.system.id)))).toMatchObject({ createdById: null, updatedById: null, publishedVersion: 1 })
    expect(await one(db.select().from(designSystemDefaults).where(eq(designSystemDefaults.teamId, team)))).toMatchObject({ versionId: w.shared.version.id, setById: null })
    expect(await one(db.select().from(issues).where(eq(issues.id, w.myIssue)))).toMatchObject({ creatorId: null, creatorAgentId: null, assigneeId: null, deletedBy: null })
    expect((await db.select({ body: comments.body }).from(comments).where(eq(comments.issueId, w.myIssue))).map((c) => c.body)).toEqual([expect.stringMatching(/^Theirs, /)])
    expect(await one(db.select().from(apps).where(eq(apps.id, w.app)))).toMatchObject({ createdBy: null, publishedBy: null, agentId: null })
    expect(await one(db.select().from(appVersions).where(eq(appVersions.appId, w.app)))).toMatchObject({ createdBy: null, migrationBy: null, sessionId: null })

    // The handed-over chat is the host's, links and messages included.
    expect(await one(db.select().from(sessions).where(eq(sessions.id, w.handed)))).toMatchObject({ userId: mate, startedBySessionId: null, continuedFromId: null })
    const links = await db.select().from(sessionIssues).where(inArray(sessionIssues.sessionId, [w.own, w.handed, w.mates]))
    expect(links.map((l) => l.sessionId).sort()).toEqual([w.handed, w.mates].sort())
    for (const link of links) expect(link).toMatchObject({ ownerId: mate, addedBy: null, addedBySessionId: null })
    for (const rootId of [w.handed, w.mates]) {
      expect(await db.select().from(messages).where(eq(messages.rootId, rootId))).toContainEqual(expect.objectContaining({ body: `Hello`, ownerId: mate, authorId: null, authorSessionId: null }))
    }

    // The teammate's own rows: nothing but the references to the person.
    const now = { updatedAt: expect.any(Date) }
    expect(await one(db.select().from(issues).where(eq(issues.id, w.mateIssue)))).toEqual({ ...before.issue, assigneeId: null, ...now })
    expect(await one(db.select().from(sessions).where(eq(sessions.id, w.mates)))).toEqual({ ...before.chat, startedBySessionId: null, startedByAgentId: null, continuedFromId: null, digest: expect.anything(), ...now })
    expect(await one(db.select().from(agents).where(eq(agents.id, w.mateAgent)))).toEqual(before.agent)
    expect(await one(db.select().from(appRecords).where(eq(appRecords.id, w.record)))).toEqual({ ...before.record, authorId: null, createdBy: null, updatedBy: null, ...now })
    expect((await db.select().from(teamMembers).where(eq(teamMembers.teamId, team))).map((m) => m.userId)).toEqual([mate])
  })

  it.each(Object.keys(ways) as Array<keyof typeof ways>)(`their address goes from accepted invitations, a teammate's stay: %s`, async (way) => {
    const [me, mate, admin] = [await person(), await person(), await person(true)]
    const team = await teamOf(mate, me)
    const invite = async (email: string | null, acceptedBy: string | null) => {
      const acceptedAt = acceptedBy ? new Date() : null
      const [row] = await db
        .insert(teamInvites)
        .values({ teamId: team, invitedById: mate, role: `member`, token: `${id8()}${id8()}`, email, acceptedAt, sentAt: new Date(), expiresAt: new Date(Date.now() + 86_400_000) })
        .returning()
      if (acceptedBy) await db.insert(conversionEvents).values({ name: `invite_accepted`, userId: acceptedBy, properties: { teamId: team, inviteId: row!.id } })
      return row!
    }
    const read = (id: string) => one(db.select().from(teamInvites).where(eq(teamInvites.id, id)))
    const mine = await invite(`${me.toUpperCase()}@clean.test`, me)
    const elsewhere = await invite(`${me}@other.test`, me)
    const unlogged = await invite(`${me}@clean.test`, null)
    await db.update(teamInvites).set({ acceptedAt: new Date() }).where(eq(teamInvites.id, unlogged.id))
    const open = await invite(`${me}@clean.test`, null)
    const theirs = [await invite(`${mate}@clean.test`, mate), await invite(`${mate}@other.test`, mate), await invite(`x-${me}@clean.test`, null), await invite(null, mate)]

    await ways[way](me, admin)

    for (const row of [mine, elsewhere]) expect(await read(row.id)).toEqual({ ...row, email: null, updatedAt: expect.any(Date) })
    expect(await read(unlogged.id)).toMatchObject({ email: null, acceptedAt: expect.any(Date) })
    expect(await read(open.id)).toBeUndefined()
    for (const row of theirs) expect(await read(row.id)).toEqual(row)
  })

  it.each(Object.keys(ways) as Array<keyof typeof ways>)(`the issue history stays, without their id: %s`, async (way) => {
    const [me, mate, admin] = [await person(), await person(), await person(true)]
    const team = await teamOf(mate, me)
    const w = await everything(me, mate, team)
    const entry = async (type: `assignee_changed` | `board_moved` | `title_changed`, actorUserId: string, payload: Record<string, unknown>) => {
      const { boardId } = (await one(db.select({ boardId: issues.boardId }).from(issues).where(eq(issues.id, w.mateIssue))))!
      return (await db.insert(issueEvents).values({ issueId: w.mateIssue, teamId: team, boardId, actorUserId, type, payload }).returning())[0]!
    }
    const none = { fromAgentId: null, toAgentId: null }
    const changed = [
      [await entry(`assignee_changed`, mate, { from: null, to: me, ...none }), { from: null, to: FORMER_MEMBER_ID, ...none }],
      [await entry(`assignee_changed`, me, { from: me, to: mate, ...none }), { from: FORMER_MEMBER_ID, to: mate, ...none }],
      [await entry(`assignee_changed`, me, { from: me, to: null, fromAgentId: null, toAgentId: w.mateAgent }), { from: FORMER_MEMBER_ID, to: null, fromAgentId: null, toAgentId: w.mateAgent }],
      [await entry(`board_moved`, mate, { fromIdentifier: `A-1`, people: { [me]: `Tester`, [mate]: `Mate` } }), { fromIdentifier: `A-1`, people: { [mate]: `Mate` } }],
    ] as const
    const same = [
      await entry(`assignee_changed`, mate, { from: null, to: mate, ...none }),
      await entry(`assignee_changed`, mate, { from: mate, to: null, ...none }),
      await entry(`assignee_changed`, mate, { from: `x-${me}`, to: `${me}-x`, ...none }),
      await entry(`board_moved`, mate, { fromIdentifier: `A-1`, people: { [mate]: `Mate` } }),
      await entry(`board_moved`, mate, { fromIdentifier: `A-1` }),
      await entry(`title_changed`, mate, { from: me, to: `New` }),
    ]

    await ways[way](me, admin)

    const read = (id: string) => one(db.select().from(issueEvents).where(eq(issueEvents.id, id)))
    for (const [row, payload] of changed) {
      expect(await read(row.id)).toEqual({ ...row, payload, actorUserId: row.actorUserId === me ? null : mate, updatedAt: expect.any(Date) })
    }
    for (const row of same) expect(await read(row.id)).toEqual(row)
  })

  it.each(Object.keys(ways) as Array<keyof typeof ways>)(`the record of account and invitation mails to them goes: %s`, async (way) => {
    const [me, mate, admin] = [await person(), await person(), await person(true)]
    await teamOf(mate, me)
    const mail = async (toEmail: string, kind: string, userId: string | null = null) =>
      (await db.insert(emailDeliveries).values({ toEmail, kind, userId, status: `sent`, sentAt: new Date() }).returning())[0]!
    const [mine, theirs] = [`${me}@clean.test`, `${mate}@clean.test`]
    const gone = [
      await mail(mine, `team_invite`),
      await mail(mine.toUpperCase(), `sign_in_code`),
      await mail(mine, `email_change_code`),
      await mail(mine, `password_changed`, me),
    ]
    const kept = [
      await mail(mine, `reporter_reply`),
      await mail(mine, `reporter_confirmation`),
      await mail(mine, `widget_resolution`),
      await mail(theirs, `team_invite`),
      await mail(theirs, `sign_in_code`),
      await mail(theirs, `digest`, mate),
      await mail(`x-${mine}`, `sign_in_code`),
    ]
    try {
      await ways[way](me, admin)
      const left = await db.select().from(emailDeliveries).where(inArray(emailDeliveries.id, [...gone, ...kept].map((row) => row.id)))
      expect(left).toHaveLength(kept.length)
      expect(left).toEqual(expect.arrayContaining(kept))
    } finally {
      await db.delete(emailDeliveries).where(inArray(emailDeliveries.id, kept.map((row) => row.id)))
    }
  })

  it.each(Object.keys(ways) as Array<keyof typeof ways>)(`reports they sent stay, without their id: %s`, async (way) => {
    const [me, mate, admin] = [await person(), await person(), await person(true)]
    const team = await teamOf(mate, me)
    const w = await everything(me, mate, team)
    const report = async (issueId: string, reporterExternalId: string | null, who: string) =>
      (await db.insert(widgetSubmissions).values({ issueId, reporterExternalId, reporterName: `Given`, reporterEmail: `${who}@clean.test`, customData: { app: `web` } }).returning())[0]!
    const mine = await report(w.myIssue, me, me)
    const theirs = await report(w.mateIssue, mate, mate)

    await ways[way](me, admin)

    const read = (id: string) => one(db.select().from(widgetSubmissions).where(eq(widgetSubmissions.id, id)))
    expect(await read(mine.id)).toEqual({ ...mine, reporterExternalId: null, updatedAt: expect.any(Date) })
    expect(await read(theirs.id)).toEqual(theirs)
  })

  it(`a team goes with everything in it, its people stay`, async () => {
    const [me, mate] = [await person(), await person()]
    const [team, other] = [await teamOf(me, mate), await teamOf(mate)]
    const w = await everything(me, mate, team)
    const kept = await design(other, me)
    await teamsRouter.createCaller(ctx(me)).delete({ teamId: team })
    expect(await db.select().from(teams).where(eq(teams.id, team))).toEqual([])
    expect(await db.select().from(sessions).where(inArray(sessions.id, [w.own, w.handed, w.mates]))).toEqual([])
    expect(await db.select().from(designSystemVersions).where(eq(designSystemVersions.id, w.shared.version.id))).toEqual([])
    expect(await one(db.select().from(designSystemVersions).where(eq(designSystemVersions.id, kept.version.id)))).toEqual(kept.version)
    expect(await db.select().from(users).where(inArray(users.id, [me, mate]))).toHaveLength(2)
  })

  it(`a board goes with issues that have several comments`, async () => {
    const [me, mate] = [await person(), await person()]
    const team = await teamOf(me, mate)
    const w = await everything(me, mate, team)
    const { boardId } = (await one(db.select({ boardId: issues.boardId }).from(issues).where(eq(issues.id, w.myIssue))))!
    await db.execute(sql`UPDATE boards SET deleted_at = now() - interval '9 days' WHERE id = ${boardId}`)
    expect(await db.transaction((tx) => purgeBoardInTx(tx as never, boardId, new Date()))).toMatchObject({ purged: true })
    expect(await db.select().from(issues).where(eq(issues.boardId, boardId))).toEqual([])
    expect(await db.select().from(sessions).where(inArray(sessions.id, [w.own, w.handed, w.mates]))).toHaveLength(3)
  })

  it(`a published version changes for nobody else`, async () => {
    const [me, mate] = [await person(), await person()]
    const { version } = await design(await teamOf(me), me)
    for (const change of [{ publishedById: null }, { publishedById: mate }, { note: `Other` }, { document: {} as never }, { publishedById: null, note: `Other` }]) {
      await inRollback(async (tx) => {
        await expect(tx.transaction((sp) => sp.update(designSystemVersions).set(change).where(eq(designSystemVersions.id, version.id)))).rejects.toMatchObject({
          cause: { message: expect.stringContaining(`immutable once published`) },
        })
      })
    }
  })

  it(`every foreign key can be checked at the end of a delete`, async () => {
    const { rows } = await db.execute(sql`SELECT conname FROM pg_constraint WHERE contype = 'f' AND connamespace = 'public'::regnamespace AND (NOT condeferrable OR condeferred)`)
    expect(rows).toEqual([])
  })
})

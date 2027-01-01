// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { and, eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { apikeys, users } from "@/db/auth-schema"
import { deviceCommands, devices, events, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2860 against the real Postgres, through the git routes: in a hosted
// repository whose owner protects the default branch `git push` never changes
// it, the server's own merge and an import do, and the setting is an owner's,
// in the web app.

// The sign-in itself stands (#383); what this file tests comes after it.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))
vi.mock(`@/lib/storage`, () => ({
  headObject: async () => ({ sizeBytes: 10, contentType: null }),
  presignGet: async (key: string) => key,
  presignPut: async (key: string) => key,
  deleteObject: async () => {},
}))
vi.mock(`@/lib/ecode/code/object-store`, () => ({ indexAfterPush: async () => {} }))
vi.mock(`@/lib/ecode/ecode-host`, async (original) => {
  const real = await original<typeof import("@/lib/ecode/ecode-host")>()
  return { ...real, pgEcodeHost: { ...real.pgEcodeHost, publish: async () => {} } }
})

const ready = await probeRealDb(`SELECT to_regclass('public.repo_refs') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[protected-branch.real-db] skipped: ${ready.reason}`)

process.env.BETTER_AUTH_SECRET ??= `test-secret`
const { handleGitRequest } = await import(`@/lib/ecode/git-routes`)
const { mintRepoToken } = await import(`@/lib/ecode/repo-token`)
const { pgEcodeHost } = await import(`@/lib/ecode/ecode-host`)
const { queueJob } = await import(`@/lib/ecode/jobs`)
const { JobOver, compareAndSwapRefs, listRefs, recordPush, replaceRepository } = await import(`@/lib/ecode/git-store`)
const { DEFAULT_BRANCH_PROTECTION_EVENT, PROTECTED_BRANCH_MESSAGE, PROTECTED_SETTINGS_MESSAGE, PROTECTED_TEAM_MESSAGE, REQUIRED_CHECKS_EVENT } = await import(`@/lib/ecode/protected-branch`)
const { recordSyncOutcome, withdrawRefJobsInTx } = await import(`@/lib/ecode/sync`)
const { ciRouter } = await import(`@/lib/trpc/ci`)
const { repositoriesRouter } = await import(`@/lib/trpc/repositories`)

const A = `a`.repeat(40)
const B = `b`.repeat(40)
const C = `c`.repeat(40)
const MAIN = `refs/heads/main`

const madeTeams: string[] = []
const madeUsers: string[] = []
afterAll(async () => {
  if (!ready.ok) return
  for (const id of madeTeams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of madeUsers) await db.delete(users).where(eq(users.id, id))
})

let teamId = ``
let userId = ``
let repositoryId = ``

async function repo(protectedDefaultBranch: boolean, refs: Record<string, string> = { [MAIN]: A }): Promise<string> {
  const name = `r-${crypto.randomUUID().slice(0, 8)}`
  const [row] = await db
    .insert(repositories)
    .values({ teamId, provider: `ecode`, fullName: `t/${name}`, remoteUrl: `exp://t/${name}`, ciConfig: { protectedDefaultBranch } })
    .returning({ id: repositories.id })
  await compareAndSwapRefs(row!.id, Object.entries(refs).map(([ref, sha]) => ({ ref, old: null, new: sha })))
  return row!.id
}

const memberToken = (id = repositoryId) => mintRepoToken({ repositoryId: id, userId }).token

async function git(op: string, token: string, body: unknown) {
  const res = await handleGitRequest(
    new Request(`https://app.test/api/ecode/git/${op}`, { method: `POST`, headers: { authorization: `Bearer ${token}` }, body: JSON.stringify(body) }),
    op
  )
  return { status: res.status, body: (await res.json()) as { error?: string } }
}
const push = (updates: Array<{ ref: string; old: string | null; new: string | null }>, token = memberToken()) => git(`push`, token, { updates })

/** A signed-in browser; `null` takes a header away. */
const web = (headers: Record<string, string | null> = {}) => ({
  session: { user: { id: userId }, session: { id: `s`, token: `t` } },
  db,
  request: new Request(`http://localhost/`, {
    headers: Object.entries({ cookie: `session=x`, ...headers }).filter((h): h is [string, string] => h[1] !== null),
  }),
})

describe.skipIf(!ready.ok)(`a protected default branch (#EXP-2860)`, () => {
  beforeEach(async () => {
    const slug = `pb-${crypto.randomUUID().slice(0, 8)}`
    userId = `u-${slug}`
    await db.insert(users).values({ id: userId, name: `Person`, email: `${slug}@example.test`, emailVerified: true })
    const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
    teamId = team!.id
    madeTeams.push(teamId)
    madeUsers.push(userId)
    await db.insert(teamMembers).values({ teamId, userId, role: `owner` }).onConflictDoNothing()
    repositoryId = await repo(true)
  })

  it(`git push never changes it: plain, forced, deleted, or beside other refs (nothing of that push lands)`, async () => {
    for (const updates of [
      [{ ref: MAIN, old: A, new: B }],
      [{ ref: MAIN, old: null, new: B }],
      [{ ref: `refs/heads/topic`, old: null, new: B }, { ref: MAIN, old: A, new: B }, { ref: `refs/tags/v1`, old: null, new: B }],
    ]) {
      expect(await push(updates)).toEqual({ status: 403, body: { error: PROTECTED_BRANCH_MESSAGE } })
    }
    expect((await push([{ ref: MAIN, old: A, new: null }])).status).toBe(403)
    expect(await listRefs(repositoryId)).toEqual({ [MAIN]: A })
  })

  it(`a merge's commit is refused by the server only here, and only where the server enforces (#EXP-2866)`, async () => {
    const modes = async (id: string) => {
      const target = { id, fullName: `t/x`, provider: `ecode` as const }
      return [await pgEcodeHost.landingCheck!(target, `landing`), await pgEcodeHost.landingCheck!(target, `compose`)]
    }
    const open = await repo(false)
    try {
      expect(await modes(repositoryId)).toEqual([`log`, `log`])
      vi.stubEnv(`ECODE_LANDING_CHECK`, `enforce`)
      expect(await modes(repositoryId)).toEqual([`enforce`, `log`])
      expect(await modes(open)).toEqual([`log`, `log`])
      vi.stubEnv(`ECODE_LANDING_CHECK`, `off`)
      vi.stubEnv(`ECODE_COMPOSE_CHECK`, `on`)
      const warn = vi.spyOn(console, `warn`).mockImplementation(() => {})
      expect(await modes(repositoryId)).toEqual([`off`, `log`])
      expect(warn).toHaveBeenCalledOnce()
      warn.mockRestore()
    } finally {
      vi.unstubAllEnvs()
    }
  })

  it(`a check's event says what the check waited for (#EXP-2866)`, async () => {
    const waits = { storage: { ms: 12, n: 3, max: 7 } }
    const target = { id: repositoryId, fullName: `t/x`, provider: `ecode` as const }
    const note = { base: A, device: null, ms: 20, waits }
    await pgEcodeHost.noteCompose!(target, { ...note, trainId: `t1`, head: B, check: { ok: true, commits: 1, both: [], generated: [] } })
    await pgEcodeHost.noteLanding!(target, { ...note, number: 1, method: `squash`, sha: B, check: { ok: true, upToDate: true, both: [] } })
    const rows = await db.select({ name: events.name, payload: events.payload }).from(events).where(eq(events.teamId, teamId)).orderBy(events.seq)
    expect(rows).toEqual([`repository.compose_check`, `repository.landing_check`].map((name) => ({ name, payload: expect.objectContaining({ ms: 20, waits }) })))
  })

  it(`every other branch, tag and snapshot is pushed as before`, async () => {
    const updates = [`refs/heads/topic`, `refs/heads/Main`, `refs/tags/main`, `refs/exp-wip/topic`].map((ref) => ({ ref, old: null, new: B }))
    expect((await push(updates)).status).toBe(200)
    expect(Object.keys(await listRefs(repositoryId))).toHaveLength(5)
  })

  it(`follows the default branch when it is changed or overridden`, async () => {
    await push([{ ref: `refs/heads/next`, old: null, new: A }])
    await db.update(repositories).set({ defaultBranchOverride: `next` }).where(eq(repositories.id, repositoryId))
    expect((await push([{ ref: `refs/heads/next`, old: A, new: B }])).status).toBe(403)
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(200)
    await db.update(repositories).set({ defaultBranch: `main`, defaultBranchOverride: null }).where(eq(repositories.id, repositoryId))
    expect((await push([{ ref: MAIN, old: B, new: C }])).status).toBe(403)
  })

  it(`a push waits for a change of the setting in flight, and reads the new one`, async () => {
    repositoryId = await repo(false)
    let pending: ReturnType<typeof push> | undefined
    await db.transaction(async (tx) => {
      await tx.update(repositories).set({ ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, repositoryId))
      pending = push([{ ref: MAIN, old: A, new: B }])
      await new Promise((resolve) => setTimeout(resolve, 300))
      expect((await listRefs(repositoryId))[MAIN]).toBe(A)
    })
    expect((await pending!).status).toBe(403)
    expect((await listRefs(repositoryId))[MAIN]).toBe(A)
  })

  it(`a repository without the setting is pushed as before`, async () => {
    repositoryId = await repo(false)
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(200)
    expect((await listRefs(repositoryId))[MAIN]).toBe(B)
  })

  it(`a new repository's first push creates the default branch, the next one is refused`, async () => {
    repositoryId = await repo(true, {})
    expect((await push([{ ref: MAIN, old: null, new: A }, { ref: `refs/heads/topic`, old: null, new: A }])).status).toBe(200)
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(403)
  })

  it(`the server's own merge moves it`, async () => {
    expect(await pgEcodeHost.moveBranches({ id: repositoryId, fullName: `t/r`, provider: `ecode` }, [{ branch: `main`, expected: A, sha: B }])).toBe(true)
    expect((await listRefs(repositoryId))[MAIN]).toBe(B)
  })

  it(`#EXP-2866: a branch moves to a full commit id only`, async () => {
    const at = { id: repositoryId, fullName: `t/r`, provider: `ecode` as const }
    for (const sha of [``, `main`, B.slice(1), undefined as unknown as string]) {
      await expect(pgEcodeHost.moveBranches(at, [{ branch: `main`, expected: A, sha }])).rejects.toThrow(`only move to a commit`)
    }
    expect((await listRefs(repositoryId))[MAIN]).toBe(A)
  })

  it(`#EXP-2866: a device's work moves it only when it began under the rule in force, a switch in flight included`, async () => {
    const at = { id: repositoryId, fullName: `t/r`, provider: `ecode` as const }
    const move = (madeAt: Date) => pgEcodeHost.moveBranches(at, [{ branch: `main`, expected: A, sha: B }], madeAt)
    const began = new Date()
    let moving: Promise<boolean> | undefined
    await db.transaction(async (tx) => {
      await tx.update(repositories).set({ ciConfig: { protectedDefaultBranch: true, protectedSince: new Date(began.getTime() + 1).toISOString() } }).where(eq(repositories.id, repositoryId))
      moving = move(began)
      await new Promise((resolve) => setTimeout(resolve, 150))
    })
    expect(await moving).toBe(false)
    expect((await listRefs(repositoryId))[MAIN]).toBe(A)
    expect((await pgEcodeHost.ownersSince!(at))!.getTime()).toBe(began.getTime() + 1)
    expect(await move(new Date(began.getTime() + 1))).toBe(true)
  })

  it(`#EXP-2866: a job queued while the switch is in flight ends with it`, async () => {
    const other = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: other, name: `O`, email: `${other}@x.at` })
    await db.insert(teamMembers).values({ teamId, userId: other, role: `member` })
    const [device] = await db.insert(devices).values({ userId: other, deviceId: `d-${crypto.randomUUID()}`, label: `box`, kind: `server`, platform: `linux` }).returning({ id: devices.id, deviceId: devices.deviceId })
    await db.update(repositories).set({ ciConfig: {} }).where(eq(repositories.id, repositoryId))
    let queued: Promise<string> | undefined
    await db.transaction(async (tx) => {
      await tx.update(repositories).set({ ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, repositoryId))
      queued = queueJob({ id: repositoryId, teamId }, { rowId: device!.id, deviceId: device!.deviceId, ownerId: other }, { op: `backup` })
      await new Promise((resolve) => setTimeout(resolve, 150))
    })
    const [row] = await db.select({ status: deviceCommands.status }).from(deviceCommands).where(eq(deviceCommands.id, await queued!))
    expect(row!.status).toBe(`failed`)
  })

  it(`an import's job moves refs and a restore's replaces them while the job runs; no other repository's, none after it`, async () => {
    const [device] = await db.insert(devices).values({ userId, deviceId: `d-${crypto.randomUUID()}`, label: `box`, kind: `server`, platform: `linux` }).returning({ id: devices.id, deviceId: devices.deviceId })
    const start = async (job: Parameters<typeof queueJob>[2]) => {
      const id = await queueJob({ id: repositoryId, teamId }, { rowId: device!.id, deviceId: device!.deviceId, ownerId: userId }, job)
      const [row] = await db.select({ payload: deviceCommands.payload }).from(deviceCommands).where(eq(deviceCommands.id, id))
      return { id, token: String(row!.payload.token) }
    }
    const end = (id: string) => db.update(deviceCommands).set({ status: `done` }).where(eq(deviceCommands.id, id))
    const pack = `ecode/${teamId}/${repositoryId}/packs/${crypto.randomUUID()}.pack`

    const squash = await start({ op: `squash`, base: A, head: B, message: `m` })
    expect((await push([], squash.token)).status).toBe(200)
    expect((await push([{ ref: MAIN, old: A, new: B }], squash.token)).status).toBe(403)

    const imported = await start({ op: `import`, url: `https://git.example/x.git` })
    expect((await push([{ ref: MAIN, old: A, new: B }], imported.token)).status).toBe(200)
    expect((await git(`restore`, imported.token, { pack, refs: { [MAIN]: C } })).status).toBe(403)
    await end(imported.id)
    expect((await push([{ ref: MAIN, old: B, new: C }], imported.token)).status).toBe(401)

    const restore = await start({ op: `restore`, bundle: `b` })
    const foreign = mintRepoToken({ repositoryId: await repo(true), userId, scope: `job`, job: { commandId: restore.id, op: `restore` } }).token
    expect((await git(`restore`, foreign, { pack, refs: {} })).status).toBe(401)
    expect((await git(`restore`, restore.token, { pack, refs: { [MAIN]: C } })).status).toBe(200)
    expect(await listRefs(repositoryId)).toEqual({ [MAIN]: C })
    await end(restore.id)
    expect((await git(`restore`, restore.token, { pack, refs: {} })).status).toBe(401)
  })

  it(`an owner switches it in the web app: off opens the branch, on closes it, and the team sees who did`, async () => {
    const mine = repositoriesRouter.createCaller(web() as never)
    await mine.setDefaultBranchProtection({ repositoryId, protected: false })
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(200)
    await mine.setDefaultBranchProtection({ repositoryId, protected: true })
    await mine.setDefaultBranchProtection({ repositoryId, protected: true })
    expect((await push([{ ref: MAIN, old: B, new: C }])).status).toBe(403)
    const rows = await db.select({ payload: events.payload, by: events.userId }).from(events).where(and(eq(events.teamId, teamId), eq(events.name, DEFAULT_BRANCH_PROTECTION_EVENT))).orderBy(events.seq)
    expect(rows).toEqual([false, true].map((enabled) => ({ payload: { repositoryId, enabled }, by: userId })))
  })

  it(`#EXP-2866: switched on, it ends the repository's jobs on devices that are no owner's and says since when`, async () => {
    const other = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: other, name: `O`, email: `${other}@x.at` })
    await db.insert(teamMembers).values({ teamId, userId: other, role: `member` })
    const mine = repositoriesRouter.createCaller(web() as never)
    await mine.setDefaultBranchProtection({ repositoryId, protected: false })
    const start = async (ownerId: string) => {
      const [device] = await db.insert(devices).values({ userId: ownerId, deviceId: `d-${crypto.randomUUID()}`, label: `box`, kind: `server`, platform: `linux` }).returning({ id: devices.id, deviceId: devices.deviceId })
      return queueJob({ id: repositoryId, teamId }, { rowId: device!.id, deviceId: device!.deviceId, ownerId }, { op: `backup` })
    }
    const [theirs, owners] = [await start(other), await start(userId)]
    const status = async (id: string) => (await db.select({ status: deviceCommands.status }).from(deviceCommands).where(eq(deviceCommands.id, id)))[0]!.status
    expect([await status(theirs), await status(owners)]).toEqual([`pending`, `pending`])
    const before = Date.now()
    await mine.setDefaultBranchProtection({ repositoryId, protected: true })
    expect([await status(theirs), await status(owners)]).toEqual([`failed`, `pending`])
    const [row] = await db.select({ config: repositories.ciConfig }).from(repositories).where(eq(repositories.id, repositoryId))
    expect(Date.parse(row!.config!.protectedSince!)).toBeGreaterThanOrEqual(before)
  })

  it(`nothing but an owner's web session switches it, or changes the default branch or restores a backup under it`, async () => {
    await push([{ ref: `refs/heads/next`, old: null, new: A }])
    const refused = { code: `FORBIDDEN`, message: PROTECTED_SETTINGS_MESSAGE }
    const bearer = { authorization: `Bearer x` }
    // A key's session beside a cookie (its id is the key row's).
    const key = crypto.randomUUID()
    await db.insert(apikeys).values({ id: key, configId: `default`, referenceId: userId, key, createdAt: new Date(), updatedAt: new Date() } as typeof apikeys.$inferInsert)
    const keyed = { ...web(), session: { user: { id: userId }, session: { id: key, token: `t` } } }
    for (const ctx of [web({ cookie: null }), web(bearer), web({ "x-api-key": `expu_x` }), { ...web(), viaMcp: true }, { ...web(), viaAppId: `app` }, keyed]) {
      const repos = repositoriesRouter.createCaller(ctx as never)
      await expect(repos.setDefaultBranchProtection({ repositoryId, protected: false })).rejects.toMatchObject(refused)
      await expect(repos.setDefaultBranch({ repositoryId, branch: `next` })).rejects.toMatchObject(refused)
      await expect(repos.restore({ repositoryId, backupId: crypto.randomUUID() })).rejects.toMatchObject(refused)
      await expect(repos.rename({ repositoryId, name: `other` })).rejects.toMatchObject(refused)
      await expect(repos.setSync({ repositoryId, mode: `none` })).rejects.toMatchObject(refused)
      await expect(repos.import({ repositoryId, url: `https://git.example/x.git` })).rejects.toMatchObject(refused)
      await expect(repos.setMirror({ repositoryId, mirrorUrl: null, enabled: false })).rejects.toMatchObject(refused)
      await expect(repos.remove({ repositoryId })).rejects.toMatchObject(refused)
      await expect(ciRouter.createCaller(ctx as never).setRepoConfig({ repositoryId, requiredChecks: [] })).rejects.toMatchObject(refused)
    }
    // The other ways in say nothing about it, and drop what they don't know.
    const ci = ciRouter.createCaller({ ...web(), viaMcp: true } as never)
    await ci.setRepoConfig({ repositoryId, maxRunning: 2, protectedDefaultBranch: false } as never)
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(403)

    // A member, and the member who shared the repository, are no owners.
    await db.update(teamMembers).set({ role: `member` }).where(eq(teamMembers.teamId, teamId))
    await db.update(repositories).set({ sharedByUserId: userId }).where(eq(repositories.id, repositoryId))
    await expect(repositoriesRouter.createCaller(web() as never).setDefaultBranchProtection({ repositoryId, protected: false })).rejects.toMatchObject(refused)
    await expect(ciRouter.createCaller(web() as never).setRepoConfig({ repositoryId, requiredChecks: [] })).rejects.toMatchObject(refused)
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(403)
  })

  it(`an owner changes its required checks in the web app, and the team sees the old and the new names`, async () => {
    const ci = ciRouter.createCaller(web() as never)
    await ci.setRepoConfig({ repositoryId, requiredChecks: [`build`] })
    await ci.setRepoConfig({ repositoryId, requiredChecks: [`build`] })
    await ci.setRepoConfig({ repositoryId, requiredChecks: [`build`, `test`] })
    const rows = await db.select({ payload: events.payload, by: events.userId }).from(events).where(and(eq(events.teamId, teamId), eq(events.name, REQUIRED_CHECKS_EVENT))).orderBy(events.seq)
    expect(rows).toEqual([
      { payload: { repositoryId, before: [], after: [`build`] }, by: userId },
      { payload: { repositoryId, before: [`build`], after: [`build`, `test`] }, by: userId },
    ])
  })

  it(`an owner renames and removes it in the web app`, async () => {
    const repos = repositoriesRouter.createCaller(web() as never)
    expect((await repos.rename({ repositoryId, name: `renamed` })).repository.fullName).toMatch(/\/renamed$/)
    await repos.remove({ repositoryId })
    expect(await db.select({ id: repositories.id }).from(repositories).where(eq(repositories.id, repositoryId))).toEqual([])
  })

  it(`a team that has one changes its owners, its merge mode and its existence in the web app only`, async () => {
    const { teamInvitesRouter } = await import(`@/lib/trpc/team-invites`)
    const { teamsRouter } = await import(`@/lib/trpc/teams`)
    const { teamMembersRouter } = await import(`@/lib/trpc/team-members`)
    const other = `u-${crypto.randomUUID()}`
    madeUsers.push(other)
    await db.insert(users).values({ id: other, name: `Other`, email: `${other}@example.test`, emailVerified: true })
    const [member] = await db.insert(teamMembers).values({ teamId, userId: other, role: `member` }).returning({ id: teamMembers.id })
    const refused = { code: `FORBIDDEN`, message: PROTECTED_TEAM_MESSAGE }
    const away = { ...web(), viaMcp: true } as never
    const invites = teamInvitesRouter.createCaller(away)
    const members = teamMembersRouter.createCaller(away)
    await expect(invites.create({ teamId, role: `owner` })).rejects.toMatchObject(refused)
    await expect(members.updateRole({ memberId: member!.id, role: `owner` })).rejects.toMatchObject(refused)
    await expect(teamsRouter.createCaller(away).update({ teamId, mergeMode: `auto` })).rejects.toMatchObject(refused)
    await expect(teamsRouter.createCaller(away).delete({ teamId })).rejects.toMatchObject(refused)
    await invites.create({ teamId, role: `member` })
    await teamsRouter.createCaller(away).update({ teamId, timeZone: `Europe/Vienna` })
    await teamMembersRouter.createCaller(web() as never).updateRole({ memberId: member!.id, role: `owner` })
    await teamInvitesRouter.createCaller(web() as never).create({ teamId, role: `owner` })
    await members.updateRole({ memberId: member!.id, role: `member` })
    // Without a protected repository both work from anywhere.
    await repositoriesRouter.createCaller(web() as never).setDefaultBranchProtection({ repositoryId, protected: false })
    await members.updateRole({ memberId: member!.id, role: `owner` })
    await invites.create({ teamId, role: `owner` })
  })

  it(`switching it on stops an import that has not finished; an import names only a branch it brought`, async () => {
    const [device] = await db.insert(devices).values({ userId, deviceId: `d-${crypto.randomUUID()}`, label: `box`, kind: `server`, platform: `linux` }).returning({ id: devices.id, deviceId: devices.deviceId })
    repositoryId = await repo(false)
    const url = `https://git.example/x.git`
    const importing = () => db.update(repositories).set({ sync: { mode: `import`, url } }).where(eq(repositories.id, repositoryId))
    const start = async () => {
      const id = await queueJob({ id: repositoryId, teamId }, { rowId: device!.id, deviceId: device!.deviceId, ownerId: userId }, { op: `import`, url })
      return (await db.select().from(deviceCommands).where(eq(deviceCommands.id, id)))[0]!
    }
    const state = async () => (await db.select().from(repositories).where(eq(repositories.id, repositoryId)))[0]!
    const answered = (command: typeof deviceCommands.$inferSelect, head: string) =>
      recordSyncOutcome({ ...command, status: `done`, result: JSON.stringify({ result: { head } }), payload: command.payload as Record<string, unknown> })

    await importing()
    await answered(await start(), `gone`)
    expect((await state()).defaultBranch).toBe(`main`)
    await compareAndSwapRefs(repositoryId, [{ ref: `refs/heads/next`, old: null, new: A }])
    await answered(await start(), `next`)
    expect((await state()).defaultBranch).toBe(`next`)

    await db.update(deviceCommands).set({ status: `done` }).where(eq(deviceCommands.userId, userId))
    const running = await start()
    const token = String((running.payload as { token: string }).token)
    await repositoriesRouter.createCaller(web() as never).setDefaultBranchProtection({ repositoryId, protected: true })
    expect((await push([{ ref: `refs/heads/next`, old: A, new: B }], token)).status).toBe(401)
    const [command] = await db.select().from(deviceCommands).where(eq(deviceCommands.id, running.id))
    expect(command!.status).toBe(`failed`)
    expect((await state()).sync.lastError).toMatch(/default branch is protected/)
  })

  it(`switching it on stops a restore too, and a job already past the door moves no ref behind it`, async () => {
    const [device] = await db.insert(devices).values({ userId, deviceId: `d-${crypto.randomUUID()}`, label: `box`, kind: `server`, platform: `linux` }).returning({ id: devices.id, deviceId: devices.deviceId })
    const start = (op: `import` | `restore`) =>
      queueJob({ id: repositoryId, teamId }, { rowId: device!.id, deviceId: device!.deviceId, ownerId: userId }, op === `import` ? { op, url: `https://git.example/x.git` } : { op, bundle: `b` })
    for (const op of [`import`, `restore`] as const) {
      repositoryId = await repo(false)
      const commandId = await start(op)
      const job = { commandId, op, repositoryId, userId }
      let late: Promise<unknown> | undefined
      await db.transaction(async (tx) => {
        await tx.update(repositories).set({ ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, repositoryId))
        const done = await withdrawRefJobsInTx(tx, repositoryId)
        late = (
          op === `import`
            ? recordPush({ teamId, repositoryId, pack: null, updates: [{ ref: MAIN, old: A, new: B }], importJob: job })
            : replaceRepository({ teamId, repositoryId, pack: { key: `t/${commandId}.pack`, bytes: 1 }, refs: { [MAIN]: B }, job })
        ).then(() => `landed`, (err: unknown) => err)
        await new Promise((resolve) => setTimeout(resolve, 200))
        await done
      })
      expect(await late).toBeInstanceOf(JobOver)
      expect(await listRefs(repositoryId)).toEqual({ [MAIN]: A })
      expect((await db.select().from(deviceCommands).where(eq(deviceCommands.id, commandId)))[0]!.status).toBe(`failed`)
    }
  })

  it(`an owner changes the default branch in the web app, and the rule follows`, async () => {
    await push([{ ref: `refs/heads/next`, old: null, new: A }])
    await repositoriesRouter.createCaller(web() as never).setDefaultBranch({ repositoryId, branch: `next` })
    expect((await push([{ ref: `refs/heads/next`, old: A, new: B }])).status).toBe(403)
    expect((await push([{ ref: MAIN, old: A, new: B }])).status).toBe(200)
  })

  it(`an unprotected repository's default branch changes from anywhere, as before`, async () => {
    repositoryId = await repo(false, { [MAIN]: A, "refs/heads/next": A })
    await repositoriesRouter.createCaller({ ...web(), viaMcp: true } as never).setDefaultBranch({ repositoryId, branch: `next` })
    const settings = await repositoriesRouter.createCaller(web() as never).settings({ repositoryId })
    expect(settings).toMatchObject({ defaultBranch: `next`, defaultBranchProtected: false })
  })

  it(`a CI setting saved at the same time keeps it`, async () => {
    repositoryId = await repo(false)
    await Promise.all([
      repositoriesRouter.createCaller(web() as never).setDefaultBranchProtection({ repositoryId, protected: true }),
      ciRouter.createCaller(web() as never).setRepoConfig({ repositoryId, requiredChecks: [`build`] }),
      ciRouter.createCaller(web() as never).setRepoConfig({ repositoryId, maxRunning: 2 }),
    ])
    const [row] = await db.select({ config: repositories.ciConfig }).from(repositories).where(eq(repositories.id, repositoryId))
    expect(row!.config).toEqual({ protectedDefaultBranch: true, protectedSince: expect.any(String), requiredChecks: [`build`], maxRunning: 2 })
  })
})

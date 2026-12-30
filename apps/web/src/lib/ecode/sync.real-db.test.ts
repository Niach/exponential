// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { deviceCommands, devices, events, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2176: GitHub sync of a hosted repository against the migrated
// Postgres: every ref change queues ONE mirror job (a burst coalesces), the
// device's answer is the repository's sync status, a new failure is an
// event, a change made while the job ran queues the next one, the watchdog
// re-queues what no device took, and import only goes into an empty repo.

// Whether anybody can read a remote is public-remote.test.ts's.
vi.mock(`@/lib/ecode/public-remote`, () => ({ remoteReach: async () => `public` }))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
}))
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  resolveRepoInstallationTokenInfo: async (fullName: string) => (fullName === `acme/covered` ? { token: `ghs_installation`, installationId: 7 } : null),
}))

const ready = await probeRealDb(`
  SELECT (EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'repositories' AND column_name = 'sync_token_ciphertext')
    AND to_regclass('public.repo_refs') IS NOT NULL) AS ok
`)
if (!ready.ok) console.info(`[ecode sync.real-db] skipped: ${ready.reason}`)

const sync = await import(`@/lib/ecode/sync`)
const { compareAndSwapRefs } = await import(`@/lib/ecode/git-store`)

const SHA_A = `38a7a3cc6f355b432c849d83a60cde1554aef526`
const SHA_B = `f1df2ddfe3955ebcfd2cbdc49ed3a6591c48fa42`
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`))
})

async function world() {
  const owner = `syn-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@sync.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const slug = `syn-${id8()}`
  const [team] = await db.insert(teams).values({ name: `Sync`, slug }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  const [device] = await db
    .insert(devices)
    .values({
      userId: owner,
      deviceId: `dev-${id8()}`,
      label: `box`,
      kind: `server`,
      caps: [`ecode-jobs`],
      runner: { enabled: true, labels: [], slots: 1, timeoutMin: 30 },
      runnerTeamIds: [team!.id],
      lastSeenAt: new Date(),
    })
    .returning({ id: devices.id })
  const [repo] = await db
    .insert(repositories)
    .values({ teamId: team!.id, provider: `ecode`, fullName: `${slug}/app`, remoteUrl: `exp://${slug}/app`, defaultBranch: `main`, private: true })
    .returning({ id: repositories.id })
  return { owner, teamId: team!.id, repoId: repo!.id, deviceRowId: device!.id }
}

/** The team connected a GitHub repository (`connectRepositoryInTx`'s row). */
const connect = (teamId: string) =>
  db.insert(repositories).values({ teamId, provider: `github`, fullName: `acme/covered`, defaultBranch: `main`, private: true, providerConfig: { installationId: 7 } })

const pendingJobs = (repoId: string, op: string) =>
  db
    .select({ id: deviceCommands.id, payload: deviceCommands.payload, createdAt: deviceCommands.createdAt })
    .from(deviceCommands)
    .where(
      and(
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'repositoryId' = ${repoId}`,
        sql`${deviceCommands.payload}->>'op' = ${op}`
      )
    )

const syncOf = async (repoId: string) => (await db.select({ sync: repositories.sync }).from(repositories).where(eq(repositories.id, repoId)))[0]!.sync

const eventsNamed = (teamId: string, name: string) =>
  db.select({ payload: events.payload }).from(events).where(and(eq(events.teamId, teamId), eq(events.name, name)))

/** A device answers the job like `devices.completeCommand`. */
async function answer(id: string, ok: boolean, result: unknown) {
  const [row] = await db
    .update(deviceCommands)
    .set({ status: ok ? `done` : `failed`, result: JSON.stringify(result), completedAt: new Date() })
    .where(eq(deviceCommands.id, id))
    .returning()
  await sync.recordSyncOutcome({ ...row!, payload: row!.payload as Record<string, unknown> })
}

describe.skipIf(!ready.ok)(`#EXP-2176: GitHub sync`, () => {
  it(`mirror: one job per burst, the outcome in sync, a new failure an event, the token sealed and stripped`, async () => {
    const w = await world()
    await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/main`, old: null, new: SHA_A }])
    const view = await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com/acme/app`, token: `bob:s3cret` })
    expect(view).toEqual({ mode: `mirror`, url: `https://git.example.com/acme/app`, lastSyncedAt: null, lastError: null, hasToken: true, prune: true })
    const [stored] = await db.select({ sealed: repositories.syncTokenCiphertext }).from(repositories).where(eq(repositories.id, w.repoId))
    expect(stored!.sealed).toMatch(/^ev1\./)
    expect((await eventsNamed(w.teamId, sync.SYNC_CHANGED_EVENT))[0]!.payload).toEqual({ repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com/acme/app`, prune: true })

    // A burst of ref changes: still the one pending job, with the deploy token.
    await sync.noteRefChange(w.repoId, [`refs/heads/topic`])
    await sync.noteRefChange(w.repoId, [`refs/tags/v1`])
    let jobs = await pendingJobs(w.repoId, `mirror`)
    expect(jobs).toHaveLength(1)
    expect(JSON.parse(String(jobs[0]!.payload.args))).toEqual({ op: `mirror`, url: `https://git.example.com/acme/app`, username: `bob`, token: `s3cret` })

    // It fails: lastError + one event; the row keeps no credential.
    await answer(jobs[0]!.id, false, { ok: false, message: `remote: Permission denied` })
    let state = await syncOf(w.repoId)
    expect(state.lastError).toBe(`remote: Permission denied`)
    expect(state.failedAt).toBeTruthy()
    expect(await eventsNamed(w.teamId, sync.SYNC_FAILED_EVENT)).toHaveLength(1)
    const [stripped] = await db.select({ payload: deviceCommands.payload }).from(deviceCommands).where(eq(deviceCommands.id, jobs[0]!.id))
    expect(JSON.stringify(stripped!.payload)).not.toContain(`s3cret`)
    expect(stripped!.payload.token).toBeUndefined()

    // The same failure again is no second event.
    await sync.noteRefChange(w.repoId, [`refs/heads/main`])
    jobs = await pendingJobs(w.repoId, `mirror`)
    await answer(jobs[0]!.id, false, { ok: false, message: `remote: Permission denied` })
    expect(await eventsNamed(w.teamId, sync.SYNC_FAILED_EVENT)).toHaveLength(1)

    // A green push clears the error and carries every change before it.
    await sync.noteRefChange(w.repoId, [`refs/heads/main`])
    jobs = await pendingJobs(w.repoId, `mirror`)
    await db.update(repositories).set({ sync: sql`jsonb_set(${repositories.sync}, '{changedAt}', to_jsonb(${new Date(jobs[0]!.createdAt.getTime() - 1000).toISOString()}::text))` }).where(eq(repositories.id, w.repoId))
    await answer(jobs[0]!.id, true, { ok: true, result: { pushed: 1 } })
    state = await syncOf(w.repoId)
    expect(state).toMatchObject({ mode: `mirror`, lastError: null, failedAt: null, changedAt: null })
    expect(state.lastSyncedAt).toBeTruthy()
    expect(await pendingJobs(w.repoId, `mirror`)).toHaveLength(0)
  })

  // #EXP-2534: a hand-over keeps GitHub-only branches: prune off rides the
  // job, survives a settings change that leaves it unset, and turns back on.
  it(`prune: default on, off rides the mirror job, unset keeps it, on again drops it`, async () => {
    const w = await world()
    await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/main`, old: null, new: SHA_A }])
    const url = `https://github.com/acme/covered.git`
    await connect(w.teamId)
    let view = await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url, prune: false })
    expect(view.prune).toBe(false)
    expect((await syncOf(w.repoId)).prune).toBe(false)
    let jobs = await pendingJobs(w.repoId, `mirror`)
    expect(JSON.parse(String(jobs[0]!.payload.args))).toEqual({ op: `mirror`, url, username: `x-access-token`, token: `ghs_installation`, prune: false })
    await answer(jobs[0]!.id, true, { ok: true, result: { pushed: 1 } })
    // A change without `prune` keeps it off.
    view = await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url })
    expect(view.prune).toBe(false)
    jobs = await pendingJobs(w.repoId, `mirror`)
    expect(JSON.parse(String(jobs[0]!.payload.args)).prune).toBe(false)
    view = await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url, prune: true })
    expect(view.prune).toBe(true)
    expect((await syncOf(w.repoId)).prune).toBeUndefined()
    jobs = await pendingJobs(w.repoId, `mirror`)
    expect(JSON.parse(String(jobs[0]!.payload.args))).not.toHaveProperty(`prune`)
  })

  it(`a change while the job runs queues the next; the train's refs never; the watchdog re-queues`, async () => {
    const w = await world()
    await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/main`, old: null, new: SHA_A }])
    await connect(w.teamId)
    await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://github.com/acme/covered` })
    let [job] = await pendingJobs(w.repoId, `mirror`)
    // github.com covered by the App: the installation token, never a sealed one.
    expect(JSON.parse(String(job!.payload.args))).toMatchObject({ url: `https://github.com/acme/covered.git`, username: `x-access-token`, token: `ghs_installation` })
    await new Promise((r) => setTimeout(r, 5))
    await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/main`, old: SHA_A, new: SHA_B }])
    await sync.noteRefChange(w.repoId, [`refs/heads/main`])
    await answer(job!.id, true, { ok: true, result: { pushed: 1 } })
    const next = await pendingJobs(w.repoId, `mirror`)
    expect(next).toHaveLength(1)
    expect(next[0]!.id).not.toBe(job!.id)
    await answer(next[0]!.id, true, { ok: true, result: { pushed: 1 } })
    expect((await syncOf(w.repoId)).changedAt).toBeNull()

    // The merge train's ref is not mirrored.
    await sync.noteRefChange(w.repoId, [`refs/heads/exp-train/t1`])
    expect(await pendingJobs(w.repoId, `mirror`)).toHaveLength(0)

    // A device that goes offline with the job: withdrawn, then queued again
    // once a device is back (the watchdog's minute).
    await sync.noteRefChange(w.repoId, [`refs/heads/main`])
    ;[job] = await pendingJobs(w.repoId, `mirror`)
    await db.update(devices).set({ lastSeenAt: new Date(Date.now() - 10 * 60_000) }).where(eq(devices.id, w.deviceRowId))
    await sync.sweepSync()
    expect(await pendingJobs(w.repoId, `mirror`)).toHaveLength(0)
    await db.update(devices).set({ lastSeenAt: new Date() }).where(eq(devices.id, w.deviceRowId))
    await sync.sweepSync()
    expect(await pendingJobs(w.repoId, `mirror`)).toHaveLength(1)
  })

  it(`import: only into an empty repository; its default branch comes along`, async () => {
    const w = await world()
    await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `import`, url: `https://example.org/acme/old` })
    const [job] = await pendingJobs(w.repoId, `import`)
    expect(JSON.parse(String(job!.payload.args))).toEqual({ op: `import`, url: `https://example.org/acme/old` })
    await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/master`, old: null, new: SHA_A }])
    await answer(job!.id, true, { ok: true, result: { head: `master`, refs: 3 } })
    const [row] = await db.select({ sync: repositories.sync, defaultBranch: repositories.defaultBranch }).from(repositories).where(eq(repositories.id, w.repoId))
    expect(row!.defaultBranch).toBe(`master`)
    expect(row!.sync).toMatchObject({ mode: `import`, url: `https://example.org/acme/old`, lastError: null })
    expect(row!.sync.lastSyncedAt).toBeTruthy()

    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `import`, url: `https://example.org/acme/old` })).rejects.toThrow(/empty/)
    // An import's ref changes queue no mirror.
    await sync.noteRefChange(w.repoId, [`refs/heads/master`])
    expect(await pendingJobs(w.repoId, `mirror`)).toHaveLength(0)
  })
})

describe(`#EXP-2176: sync helpers`, () => {
  it(`mirrors branches and tags, never the train's, a leftover or a wip ref`, () => {
    expect(sync.isMirroredRef(`refs/heads/main`)).toBe(true)
    expect(sync.isMirroredRef(`refs/tags/v1`)).toBe(true)
    expect(sync.isMirroredRef(`refs/heads/exp-train/abc`)).toBe(false)
    expect(sync.isMirroredRef(`refs/heads/exp/EXP-1`)).toBe(true)
    expect(sync.isMirroredRef(`refs/heads/exp/leftover-1a2b3c4d`)).toBe(false)
    expect(sync.isMirroredRef(`refs/exp-wip/exp/EXP-1`)).toBe(false)
  })
  it(`reads user:token or a bare token`, () => {
    expect(sync.splitSyncToken(`bob:glpat-x`)).toEqual({ username: `bob`, token: `glpat-x` })
    expect(sync.splitSyncToken(`ghp_abc`)).toEqual({ username: `x-access-token`, token: `ghp_abc` })
  })
  it(`#FEED-402: a change made while a mirror ran goes next at once, also after a failed run`, () => {
    const queuedAt = `2026-12-16T01:44:30.000Z`
    const at = `2026-12-16T01:45:30.000Z`
    const during = { mode: `mirror` as const, changedAt: `2026-12-16T01:45:00.000Z` }
    const before = { mode: `mirror` as const, changedAt: `2026-12-16T01:44:00.000Z` }
    const failed = { op: `mirror` as const, ok: false, error: `GH013: Cannot create ref`, queuedAt, at }
    const done = { op: `mirror` as const, ok: true, error: null, queuedAt, at }
    // A push during a run that one rejected tag failed: not 10 minutes behind.
    expect(sync.syncAfterOutcome(during, failed)).toEqual({ next: { ...during, lastError: failed.error, failedAt: at }, requeue: true })
    // A failure that missed nothing waits for the watchdog's pause.
    expect(sync.syncAfterOutcome(before, failed).requeue).toBe(false)
    expect(sync.syncAfterOutcome(during, done)).toEqual({ next: { ...during, lastSyncedAt: at, lastError: null, failedAt: null }, requeue: true })
    expect(sync.syncAfterOutcome(before, done)).toEqual({ next: { ...before, changedAt: null, lastSyncedAt: at, lastError: null, failedAt: null }, requeue: false })
    expect(sync.syncAfterOutcome({ mode: `import` }, { ...failed, op: `import` }).requeue).toBe(false)
  })
  it(`a failed answer's message, capped`, () => {
    expect(sync.syncErrorMessage(JSON.stringify({ ok: false, message: `denied` }))).toBe(`denied`)
    expect(sync.syncErrorMessage(`timed out`)).toBe(`timed out`)
    expect(sync.syncErrorMessage(`x`.repeat(900))).toHaveLength(sync.SYNC_ERROR_MAX)
  })
})

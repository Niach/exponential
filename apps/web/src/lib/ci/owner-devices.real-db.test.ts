// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { asc, eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciRuns, deviceCommands, devices, pullRequests, repositories, repoRefs, teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { ForgeError, partialForgeForTests, setForgeForTests } from "@/lib/ecode/forge"

// #EXP-2866: a repository with CI secrets has its repository jobs and its
// jobs with secrets run on a team owner's own devices only.

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'devices' AND column_name = 'runner_paused_team_ids') AS ok`)
if (!ready.ok) console.info(`[owner-devices.real-db] skipped: ${ready.reason}`)

const runs = await import(`@/lib/ci/runs`)
const { deleteSecret, setSecret, takeJobSecrets } = await import(`@/lib/ci/secrets`)
const { jobRuns, noDeviceText, pickJobDevice, queueJob } = await import(`@/lib/ecode/jobs`)
const { repositoryStanding } = await import(`@/lib/ci/standing`)

const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  setForgeForTests(null)
  if (!ready.ok) return
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of made.users) await db.delete(users).where(eq(users.id, id))
})

const FILE = JSON.stringify({
  version: 1,
  name: `gate`,
  on: { push: { branches: [`main`] }, pull_request: {} },
  jobs: {
    deploy: { runsOn: [`linux`], secrets: [`KEY`], steps: [{ name: `deploy`, run: `make deploy` }] },
    lint: { runsOn: [`linux`], steps: [{ name: `lint`, run: `make lint` }] },
  },
})

let world: { teamId: string; id: string }
/** What happens while the file is read; the other files of the commit. */
let during: (() => Promise<unknown>) | null
let fork: boolean | undefined
beforeEach(() => {
  during = null
  fork = undefined
  // The file as a device of the repository's reads it.
  setForgeForTests(() =>
    partialForgeForTests({
      kind: `ecode`,
      requiredChecks: async () => [],
      reportStatus: async () => {},
      readBranch: async () => null,
      readPullRequest: async () => ({ fork }) as never,
      files: async () => [],
      listFiles: async () => null,
      readFile: async () => {
        if (!(await pickJobDevice(world.teamId, new Date(), world.id))) throw new ForgeError(503, `No CI runner`, `runner`)
        await during?.()
        return FILE
      },
    })
  )
})

const ago = (ms: number) => new Date(Date.now() - ms)

async function fixture() {
  const slug = `own-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  const [repo] = await db
    .insert(repositories)
    .values({ teamId, fullName: `org/${slug}`, provider: `ecode`, defaultBranch: `main`, ciConfig: { enabled: true, protectedDefaultBranch: true } })
    .returning({ id: repositories.id })
  const repositoryId = repo!.id
  world = { teamId, id: repositoryId }
  const person = async (role: `owner` | `member`) => {
    const userId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: userId, name: role, email: `${userId}@example.com` })
    made.users.push(userId)
    await db.insert(teamMembers).values({ teamId, userId, role })
    const deviceId = `dev-${userId}`
    const [device] = await db
      .insert(devices)
      .values({
        userId,
        deviceId,
        label: role,
        kind: `server`,
        platform: `linux`,
        caps: [runs.CI_RUNNER_CAP, `ecode-jobs`],
        lastSeenAt: new Date(),
        runner: { enabled: true, labels: [], slots: 2, timeoutMin: 60 },
        runnerTeamIds: [teamId],
      })
      .returning({ id: devices.id })
    const rowId = device!.id
    return {
      userId,
      deviceId,
      rowId,
      seen: (at: Date) => db.update(devices).set({ lastSeenAt: at }).where(eq(devices.id, rowId)),
      claim: (jobId: string) => runs.claimJob({ userId, deviceId, jobId }),
      offered: async () => (await db.select({ payload: deviceCommands.payload }).from(deviceCommands).where(eq(deviceCommands.deviceRowId, rowId))).map((c) => c.payload.jobId),
    }
  }
  const owner = await person(`owner`)
  const member = await person(`member`)
  const secret = () => setSecret({ teamId, repositoryId, name: `KEY`, value: `v-1`, userId: owner.userId })
  const push = async (sha: string) => (await runs.startRun({ repositoryId, sha: sha.repeat(40), trigger: `push`, ref: `main` })) as { runId: string }
  const take = (jobId: string, token: string) => takeJobSecrets({ jobId, token, repositoryId })
  const role = (userId: string, to: `owner` | `member`) => db.update(teamMembers).set({ role: to }).where(eq(teamMembers.userId, userId))
  return { teamId, repositoryId, owner, member, secret, push, take, role }
}

const jobsOf = async (runId: string) => {
  const rows = await db.select().from(ciJobs).where(eq(ciJobs.runId, runId)).orderBy(asc(ciJobs.position))
  return { rows, deploy: rows.find((job) => job.check === `deploy`)!, lint: rows.find((job) => job.check === `lint`)! }
}

describe.skipIf(!ready.ok)(`#EXP-2866: secrets on owners' devices`, { timeout: 30_000 }, () => {
  it(`offers and gives a job with secrets to an owner's device only; the other jobs go to any runner`, async () => {
    const w = await fixture()
    await w.secret()
    await w.owner.seen(new Date())
    const { runId } = await w.push(`a`)
    const { deploy, lint } = await jobsOf(runId)
    expect(await w.member.offered()).not.toContain(deploy.id)
    expect(await w.owner.offered()).toContain(deploy.id)
    // Nor with the member's runner alone there, whatever the order.
    await w.owner.seen(ago(3_600_000))
    await db.update(ciJobs).set({ dispatchedAt: null, dispatchedDeviceId: null }).where(eq(ciJobs.runId, runId))
    await runs.dispatchQueued({ teamId: w.teamId })
    expect(await w.member.offered()).toEqual([lint.id])
    await w.owner.seen(new Date())
    expect(await w.member.claim(deploy.id)).toBeNull()
    expect(await w.member.claim(lint.id)).not.toBeNull()
    const claimed = await w.owner.claim(deploy.id)
    expect(await w.take(deploy.id, claimed!.token)).toEqual({ values: { KEY: `v-1` }, withheld: [], notice: null })
  })

  it(`the repository's own jobs go to an owner's device while it keeps secrets, to any runner otherwise`, async () => {
    const w = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true } }).where(eq(repositories.id, w.repositoryId))
    await w.owner.seen(ago(60_000))
    const pick = async () => (await pickJobDevice(w.teamId, new Date(), w.repositoryId))?.rowId ?? null
    expect(await pick()).toBe(w.member.rowId)
    await w.secret()
    expect(await pick()).toBe(w.owner.rowId)
    await w.owner.seen(ago(3_600_000))
    expect(await pick()).toBeNull()
    expect((await repositoryStanding({ id: w.repositoryId, teamId: w.teamId })).state).toBe(`away`)
    expect((await pickJobDevice(w.teamId))?.rowId).toBe(w.member.rowId)
    await deleteSecret({ teamId: w.teamId, repositoryId: w.repositoryId, name: `KEY`, userId: w.owner.userId })
    expect(await pick()).toBe(w.member.rowId)
    expect((await repositoryStanding({ id: w.repositoryId, teamId: w.teamId })).state).toBe(`online`)
  })

  it(`a stored deploy token counts like a secret: the repository's jobs go to an owner's device`, async () => {
    const w = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true } }).where(eq(repositories.id, w.repositoryId))
    await w.owner.seen(ago(60_000))
    const repo = { id: w.repositoryId, teamId: w.teamId }
    const pick = async () => (await pickJobDevice(w.teamId, new Date(), w.repositoryId))?.rowId ?? null
    const stored = (syncTokenCiphertext: string | null) => db.update(repositories).set({ syncTokenCiphertext }).where(eq(repositories.id, w.repositoryId))
    expect(await pick()).toBe(w.member.rowId)
    await stored(`sealed`)
    expect(await pick()).toBe(w.owner.rowId)
    await w.owner.seen(ago(3_600_000))
    expect(await pick()).toBeNull()
    // The trains wait for an owner's device too.
    expect(await repositoryStanding(repo)).toMatchObject({ state: `away`, owner: true })
    await stored(null)
    expect(await pick()).toBe(w.member.rowId)
    expect((await repositoryStanding(repo)).state).toBe(`online`)
  })

  it(`with no owner's device online the job says it waits, and starts when one is back`, async () => {
    const w = await fixture()
    await w.secret()
    const { runId } = await w.push(`b`)
    await w.owner.seen(ago(3_600_000))
    await runs.ciTick(new Date(), { teamId: w.teamId })
    let jobs = await jobsOf(runId)
    expect([jobs.deploy.heldReason, jobs.lint.heldReason]).toEqual([`owner`, null])
    await w.owner.seen(new Date())
    await runs.ciTick(new Date(), { teamId: w.teamId })
    jobs = await jobsOf(runId)
    expect(jobs.deploy.heldReason).toBeNull()

    // A commit pushed meanwhile waits whole: its file is read by an owner's device.
    await w.owner.seen(ago(3_600_000))
    const next = await w.push(`c`)
    expect((await jobsOf(next.runId)).rows.map((job) => [job.check, job.heldReason])).toEqual([[`pipeline`, `owner`]])
    // The whole team away is the plain wait, and back again.
    await w.member.seen(ago(3_600_000))
    await runs.ciTick(new Date(), { teamId: w.teamId })
    expect((await jobsOf(next.runId)).rows[0]!.heldReason).toBe(`offline`)
    await w.member.seen(new Date())
    await runs.ciTick(new Date(), { teamId: w.teamId })
    expect((await jobsOf(next.runId)).rows[0]!.heldReason).toBe(`owner`)
    expect(await runs.planWaitingRuns({ teamId: w.teamId })).toBe(0)
    await w.owner.seen(new Date())
    await vi.waitFor(async () => {
      await runs.planWaitingRuns({ teamId: w.teamId })
      expect((await jobsOf(next.runId)).rows.map((job) => job.check)).toEqual([`deploy`, `lint`])
    })
  })

  it(`the owner's role counts at the next claim and at the fetch`, async () => {
    const w = await fixture()
    await w.secret()
    const first = await jobsOf((await w.push(`d`)).runId)
    const claimed = await w.owner.claim(first.deploy.id)
    await w.role(w.member.userId, `owner`)
    await w.role(w.owner.userId, `member`)
    const got = await w.take(first.deploy.id, claimed!.token)
    expect([got!.values, got!.withheld]).toEqual([{}, [`KEY`]])
    expect(got!.notice).toContain(`owner`)
    expect(got!.notice).not.toContain(`v-1`)
    const second = await jobsOf((await w.push(`e`)).runId)
    expect(await w.owner.claim(second.deploy.id)).toBeNull()
    const other = await w.member.claim(second.deploy.id)
    expect((await w.take(second.deploy.id, other!.token))?.values).toEqual({ KEY: `v-1` })
  })

  it(`a job planned before the repository had secrets gets none; run again, its file is read again`, async () => {
    const w = await fixture()
    const { runId } = await w.push(`f`)
    const before = await jobsOf(runId)
    expect(before.deploy.spec.ownerRead).toBeUndefined()
    await w.secret()
    const claimed = await w.owner.claim(before.deploy.id)
    const got = await w.take(before.deploy.id, claimed!.token)
    expect([got!.values, got!.withheld]).toEqual([{}, [`KEY`]])
    await runs.finishJob({ jobId: before.deploy.id, token: claimed!.token, conclusion: `failure` })

    await db.insert(repoRefs).values({ repositoryId: w.repositoryId, ref: `refs/heads/main`, sha: `f`.repeat(40) })
    const again = await runs.rerunRun({ runId, failedOnly: true, userId: w.owner.userId })
    const after = await jobsOf(again)
    expect(after.deploy.spec.ownerRead).toBe(true)
    expect((await db.select({ of: ciRuns.rerunOf }).from(ciRuns).where(eq(ciRuns.id, again)))[0]!.of).toBe(runId)
    const token = (await w.owner.claim(after.deploy.id))!.token
    expect((await w.take(after.deploy.id, token))?.values).toEqual({ KEY: `v-1` })
  })

  it(`the first secret ends the repository's jobs on other devices; an owner's go on`, async () => {
    const w = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true } }).where(eq(repositories.id, w.repositoryId))
    const repo = { id: w.repositoryId, teamId: w.teamId }
    const queue = async (who: { rowId: string; deviceId: string; userId: string }, op: `backup` | `repack`) => {
      const commandId = await queueJob(repo, { rowId: who.rowId, deviceId: who.deviceId, ownerId: who.userId }, { op })
      return () => jobRuns({ commandId, op, repositoryId: w.repositoryId, userId: who.userId })
    }
    const [theirs, owners] = [await queue(w.member, `backup`), await queue(w.owner, `repack`)]
    expect([await theirs(), await owners()]).toEqual([true, true])
    await w.secret()
    expect([await theirs(), await owners()]).toEqual([false, true])
    // Picked just before it, queued just after.
    expect(await (await queue(w.member, `backup`))()).toBe(false)
  })

  it(`only a branch's newest commit waits for an owner's device`, async () => {
    const w = await fixture()
    await w.owner.seen(ago(3_600_000))
    const [older, newer] = [await w.push(`8`), await w.push(`9`)]
    expect((await jobsOf(older.runId)).rows.map((job) => job.conclusion)).toEqual([`cancelled`])
    expect((await jobsOf(newer.runId)).rows.map((job) => [job.status, job.heldReason])).toEqual([[`queued`, `owner`]])
  })

  it(`a protected hosted repository's own jobs run on an owner's device, with no secret at all`, async () => {
    const w = await fixture()
    const repo = { id: w.repositoryId, teamId: w.teamId }
    const protect = (on: boolean) => db.update(repositories).set({ ciConfig: { enabled: true, protectedDefaultBranch: on } }).where(eq(repositories.id, w.repositoryId))
    const pick = async () => (await pickJobDevice(w.teamId, new Date(), w.repositoryId))?.rowId ?? null
    await w.owner.seen(ago(60_000))
    await protect(false)
    expect(await pick()).toBe(w.member.rowId)
    await protect(true)
    expect(await pick()).toBe(w.owner.rowId)
    await w.owner.seen(ago(3_600_000))
    expect(await pick()).toBeNull()
    expect(await repositoryStanding(repo)).toMatchObject({ state: `away`, owner: true })
    expect(await noDeviceText(repo)).toBe(`No CI runner of a team owner is online`)
    // Its pipeline's jobs, without secrets, stay any runner's.
    await w.owner.seen(new Date())
    const { lint } = await jobsOf((await w.push(`8`)).runId)
    expect(await w.member.claim(lint.id)).not.toBeNull()
    // A member's device gets none queued either.
    const commandId = await queueJob(repo, { rowId: w.member.rowId, deviceId: w.member.deviceId, ownerId: w.member.userId }, { op: `backup` })
    expect(await jobRuns({ commandId, op: `backup`, repositoryId: w.repositoryId, userId: w.member.userId })).toBe(false)
    await w.member.seen(ago(3_600_000))
    await w.owner.seen(ago(3_600_000))
    expect(await noDeviceText(repo)).toBe(`No CI runner of the team is online`)
    await w.member.seen(new Date())
    await protect(false)
    expect(await pick()).toBe(w.member.rowId)
    // The setting means nothing off a hosted repository.
    await protect(true)
    await db.update(repositories).set({ provider: `github` }).where(eq(repositories.id, w.repositoryId))
    expect(await pick()).toBe(w.member.rowId)
  })

  it(`a file read while the only secret was replaced gives its jobs none`, async () => {
    const w = await fixture()
    await w.secret()
    during = async () => {
      await deleteSecret({ teamId: w.teamId, repositoryId: w.repositoryId, name: `KEY`, userId: w.owner.userId })
      await w.secret()
    }
    const { runId } = await w.push(`1`)
    expect((await jobsOf(runId)).deploy.spec.ownerRead).toBeUndefined()
  })

  it(`a pull request run from a fork, run again, stays planned and never runs`, async () => {
    const w = await fixture()
    await db.update(repositories).set({ provider: `github`, ciConfig: { enabled: true, pullRequestSecrets: true } }).where(eq(repositories.id, w.repositoryId))
    await w.secret()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: w.teamId, repositoryId: w.repositoryId, number: 1, url: `https://x/${w.repositoryId}/1`, title: `PR`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const start = async (sha: string, of: boolean) =>
      ((await runs.startRun({ repositoryId: w.repositoryId, sha: sha.repeat(40), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: of })) as { runId: string }).runId
    const again = async (runId: string) => (await jobsOf(await runs.rerunRun({ runId, failedOnly: false, userId: w.owner.userId }))).deploy
    /** As planned before the rule. */
    const older = async (runId: string) => {
      const { deploy } = await jobsOf(runId)
      await db.update(ciJobs).set({ spec: { ...deploy.spec, ownerRead: undefined } }).where(eq(ciJobs.id, deploy.id))
      return runId
    }
    fork = false
    expect((await again(await older(await start(`2`, true)))).reason).toBe(`fork`)
    // A run that failed to plan says nothing of it: the forge does, and no answer = a fork.
    for (const [sha, answer, reason] of [[`3`, true, `fork`], [`4`, undefined, `fork`], [`5`, false, null]] as const) {
      const runId = await start(sha, true)
      await db.delete(ciJobs).where(eq(ciJobs.runId, runId))
      await db.update(ciRuns).set({ error: `unreadable`, state: `failure` }).where(eq(ciRuns.id, runId))
      fork = answer
      expect((await again(runId)).reason).toBe(reason)
    }
  })

  it(`a file that cannot be read again is a failed run of the same name, never a missing one`, async () => {
    const w = await fixture()
    const { runId } = await w.push(`7`)
    await w.secret()
    during = async () => {
      throw new Error(`the read broke`)
    }
    const again = await runs.rerunRun({ runId, failedOnly: false, userId: w.owner.userId })
    const [row] = await db.select().from(ciRuns).where(eq(ciRuns.id, again))
    expect([row!.name, row!.state, row!.rerunOf]).toEqual([`gate`, `failure`, runId])
    expect(row!.error).toContain(`the read broke`)
  })

  it(`a run whose file is read again starts only its own pipeline, also when it waits for a runner first`, async () => {
    for (const waits of [false, true]) {
      const w = await fixture()
      const { runId } = await w.push(`6`)
      await db.update(ciRuns).set({ name: `other`, state: `failure` }).where(eq(ciRuns.id, runId))
      await w.secret()
      if (waits) await w.owner.seen(ago(3_600_000))
      const again = runs.rerunRun({ runId, failedOnly: false, userId: w.owner.userId })
      // The commit's one file is `gate`: nothing of the name `other` is there.
      if (!waits) await expect(again).rejects.toThrow(/gone/)
      else {
        const next = await again
        expect((await jobsOf(next)).rows[0]!.spec.plan).toMatchObject({ only: `other` })
        await w.owner.seen(new Date())
        await vi.waitFor(async () => {
          await runs.planWaitingRuns({ teamId: w.teamId })
          expect((await jobsOf(next)).rows).toEqual([])
        })
      }
      expect((await db.select().from(ciRuns).where(eq(ciRuns.repositoryId, w.repositoryId))).map((run) => run.name)).toEqual([`other`])
    }
  })
})

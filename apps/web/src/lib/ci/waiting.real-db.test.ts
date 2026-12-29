// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { and, asc, eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciRuns, commitChecks, deviceCommands, devices, pullRequestChecks, pullRequests, repositories, teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { ForgeError, partialForgeForTests, setForgeForTests } from "@/lib/ecode/forge"

vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

// #EXP-2942 (pr-checks.json HELD, NO RUNNER ONLINE): a run waits for a CI
// runner that is set up but away or switched off, instead of failing.

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'devices' AND column_name = 'runner_paused_team_ids') AS ok`)
if (!ready.ok) console.info(`[waiting.real-db] skipped: ${ready.reason}`)

const runs = await import(`@/lib/ci/runs`)
const { ciRouter } = await import(`@/lib/trpc/ci`)
// What planning loads on first use: loaded here, a busy machine does not count
// it against the first case's wait (#EXP-2964).
for (const load of [() => import(`@/lib/ecode/jobs`), () => import(`@/lib/trpc/devices`), () => import(`@/lib/ci/secrets`), () => import(`@/lib/merge-train/worker`)]) await load()

const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  setForgeForTests(null)
  if (!ready.ok) return
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of made.users) await db.delete(users).where(eq(users.id, id))
})

const PIPELINE = {
  version: 1,
  name: `gate`,
  on: { push: { branches: [`main`] }, pull_request: {} },
  jobs: {
    build: { runsOn: [`linux`], steps: [{ name: `build`, run: `make` }] },
    lint: { runsOn: [`linux`], steps: [{ name: `lint`, run: `make lint` }] },
  },
}

/** The hosted repository's file as the runner reads it; null = none answers. */
let file: string | null | undefined
/** The branch tip the forge names; null = unknown. */
let tip: string | null = null
let required = [`build`]
beforeEach(() => {
  file = undefined
  tip = null
  required = [`build`]
  setForgeForTests(() =>
    partialForgeForTests({
      kind: `ecode`,
      requiredChecks: async () => required,
      reportStatus: async () => {},
      readBranch: async () => tip,
      readPullRequest: async () => null,
      files: async () => [],
      listFiles: async () => null,
      readFile: async () => {
        if (file === undefined) throw new ForgeError(503, `No CI runner of the team is online to run read_file`, `runner`)
        return file
      },
    })
  )
})

const ago = (ms: number) => new Date(Date.now() - ms)

async function world(runner: `online` | `away` | `off` | `never`) {
  const slug = `wait-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  made.teams.push(team!.id)
  const userId = `u-${crypto.randomUUID()}`
  await db.insert(users).values({ id: userId, name: slug, email: `${slug}@example.com` })
  made.users.push(userId)
  await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
  const [repo] = await db.insert(repositories).values({ teamId: team!.id, fullName: `org/${slug}`, provider: `ecode` }).returning({ id: repositories.id })
  const [device] = await db
    .insert(devices)
    .values({
      userId,
      deviceId: `dev-${slug}`,
      label: `mint`,
      kind: `server`,
      platform: `linux`,
      caps: [runs.CI_RUNNER_CAP, `ecode-jobs`],
      lastSeenAt: runner === `away` ? ago(3 * 3_600_000) : new Date(),
      runner: { enabled: runner !== `never`, labels: [], slots: 1, timeoutMin: 60 },
      runnerTeamIds: runner === `never` ? [] : [team!.id],
    })
    .returning({ id: devices.id })
  const caller = ciRouter.createCaller({ db, session: { user: { id: userId } } } as never)
  const setTeams = (teamIds: string[], paused?: boolean) => caller.setRunnerTeams({ deviceId: `dev-${slug}`, teamIds, ...(paused ? { paused } : {}) })
  if (runner === `off`) await setTeams([], true)
  const pr = async (number: number) =>
    (await db
      .insert(pullRequests)
      .values({ teamId: team!.id, repositoryId: repo!.id, number, url: `https://x/${slug}/${number}`, title: `PR ${number}`, head: `feat-${number}`, base: `main` })
      .returning({ id: pullRequests.id }))[0]!.id
  const push = (sha: string, ref = `main`) => runs.startRun({ repositoryId: repo!.id, sha: sha.repeat(40), trigger: `push`, ref })
  const prPush = (id: string, sha: string) => runs.startRun({ repositoryId: repo!.id, sha: sha.repeat(40), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: id })
  const all = () => db.select().from(ciRuns).where(eq(ciRuns.repositoryId, repo!.id)).orderBy(asc(ciRuns.number))
  const seen = (at: Date) => db.update(devices).set({ lastSeenAt: at }).where(eq(devices.id, device!.id))
  return { teamId: team!.id, repoId: repo!.id, deviceRowId: device!.id, setTeams, pr, push, prPush, all, seen }
}

const jobsOf = (runId: string) => db.select().from(ciJobs).where(eq(ciJobs.runId, runId)).orderBy(asc(ciJobs.position))
const idOf = (result: Awaited<ReturnType<typeof runs.startRun>>) => (result as { runId: string }).runId
/** Queued `ms` ago: the clock ticks at the real time, as other tests' runs share it. */
const aged = (runId: string, ms: number) => db.update(ciJobs).set({ queuedAt: ago(ms) }).where(eq(ciJobs.runId, runId))
const checkNames = async (id: string) => (await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, id))).map((row) => row.name).sort()
const checksState = async (id: string) => (await db.select({ s: pullRequests.checksState }).from(pullRequests).where(eq(pullRequests.id, id)))[0]!.s

describe.skipIf(!ready.ok)(`#EXP-2942: runs wait for a CI runner`, { timeout: 30_000 }, () => {
  it(`a team that never had a runner plans nothing, and neither does one whose runner was taken away`, async () => {
    const never = await world(`never`)
    expect(await never.push(`1`)).toEqual({ started: false, reason: `no_runner` })
    const w = await world(`online`)
    await w.setTeams([])
    expect(await w.push(`1`)).toEqual({ started: false, reason: `no_runner` })
    expect(await w.all()).toEqual([])
  })

  it.each([`away`, `off`] as const)(`runner %s: the run waits, its PR is pending, and it is planned in place when the runner is back`, async (how) => {
    const w = await world(how)
    const pr = await w.pr(1)
    const runId = idOf(await w.prPush(pr, `a`))
    const [job, ...rest] = await jobsOf(runId)
    expect(rest).toEqual([])
    expect([job!.check, job!.status, job!.heldReason, job!.heldBy]).toEqual([`pipeline`, `queued`, `offline`, null])
    expect((await w.all())[0]).toMatchObject({ state: `pending`, conclusion: null, error: null, title: `PR 1` })
    expect(await checksState(pr)).toBe(`pending`)

    // Still away: nothing is dispatched, claimed or planned.
    expect(await runs.planWaitingRuns({ teamId: w.teamId })).toBe(0)
    expect(await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, w.deviceRowId))).toEqual([])

    file = JSON.stringify(PIPELINE)
    await w.seen(new Date())
    if (how === `off`) await w.setTeams([w.teamId])
    await vi.waitFor(async () => {
      await runs.planWaitingRuns({ teamId: w.teamId })
      expect((await jobsOf(runId)).map((row) => row.check)).toEqual([`build`, `lint`])
      // #EXP-2964: switched on, the runner's own background pass may be the one
      // that plans: it writes the checks after the jobs, `pipeline` going last.
      expect(await checkNames(pr)).toEqual([`build`, `lint`])
    }, 10_000)
    expect((await w.all()).map((run) => [run.id, run.name, run.state])).toEqual([[runId, `gate`, `pending`]])
    expect(await db.select().from(commitChecks).where(and(eq(commitChecks.repositoryId, w.repoId), eq(commitChecks.name, `pipeline`)))).toEqual([])
    expect(await checksState(pr)).toBe(`pending`)
    expect((await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, w.deviceRowId))).length).toBeGreaterThan(0)
  })

  it(`a runner that vanishes during the read leaves the run waiting`, async () => {
    const w = await world(`online`)
    const runId = idOf(await w.push(`1`))
    expect(await runs.planWaitingRuns({ teamId: w.teamId })).toBe(0)
    expect((await jobsOf(runId)).map((job) => [job.check, job.status])).toEqual([[`pipeline`, `queued`]])
  })

  it(`only the newest commit of a branch or pull request waits`, async () => {
    const w = await world(`away`)
    const [one, two] = [await w.pr(1), await w.pr(2)]
    await w.push(`1`)
    await w.push(`2`, `other`)
    await w.push(`3`)
    await w.prPush(one, `4`)
    await w.prPush(two, `5`)
    await w.prPush(one, `6`)
    // The same delivery twice adds nothing.
    expect(await w.prPush(one, `6`)).toEqual({ started: false, reason: `exists` })
    expect((await w.all()).map((run) => [run.sha[0], run.conclusion ?? run.state])).toEqual([
      [`1`, `cancelled`],
      [`2`, `pending`],
      [`3`, `pending`],
      [`4`, `cancelled`],
      [`5`, `pending`],
      [`6`, `pending`],
    ])
    expect(await checksState(one)).toBe(`pending`)
    expect((await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, w.repoId))).map((row) => row.sha[0]).sort()).toEqual([`2`, `3`, `5`, `6`])
  })

  it(`a planned run whose runner goes away says so, and older ones of its branch give way`, async () => {
    const w = await world(`online`)
    file = JSON.stringify(PIPELINE)
    const old = idOf(await w.push(`1`))
    expect((await jobsOf(old)).map((job) => job.heldReason)).toEqual([null, null])
    await w.seen(ago(3_600_000))
    await runs.ciTick(new Date(), { teamId: w.teamId })
    expect((await jobsOf(old)).map((job) => job.heldReason)).toEqual([`offline`, `offline`])
    file = undefined
    const next = idOf(await w.push(`2`))
    expect((await w.all()).map((run) => run.conclusion ?? run.state)).toEqual([`cancelled`, `pending`])
    await w.seen(new Date())
    file = JSON.stringify(PIPELINE)
    await runs.planWaitingRuns({ teamId: w.teamId })
    expect((await jobsOf(next)).map((job) => [job.check, job.heldReason])).toEqual([[`build`, null], [`lint`, null]])
  })

  it(`a commit without a pipeline, or one that fires on another trigger, leaves no run behind`, async () => {
    const w = await world(`away`)
    const pr = await w.pr(1)
    await w.push(`1`, `side`)
    await w.prPush(pr, `2`)
    await w.seen(new Date())
    file = JSON.stringify({ ...PIPELINE, on: { push: { branches: [`main`] } } })
    await runs.planWaitingRuns({ teamId: w.teamId })
    expect(await w.all()).toEqual([])
    expect(await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr))).toEqual([])
    expect(await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, w.repoId))).toEqual([])
  })

  // #EXP-2964, #EXP-2962: the real-DB files share one database, and a tick for
  // every team planned the other files' runs from its own file.
  it(`a tick or a runner switched on for one team leaves another team's runs alone`, async () => {
    const [mine, other] = [await world(`away`), await world(`away`)]
    const runId = idOf(await other.push(`1`))
    await other.seen(new Date())
    const own = idOf(await mine.push(`1`))
    file = JSON.stringify(PIPELINE)
    await mine.seen(new Date())
    await runs.ciTick(new Date(), { teamId: mine.teamId })
    await runs.runnerBack([mine.teamId])
    await vi.waitFor(async () => expect((await jobsOf(own)).map((job) => job.check)).toEqual([`build`, `lint`]))
    expect((await jobsOf(runId)).map((job) => job.check)).toEqual([`pipeline`])
  })

  it(`a re-run of an older commit leaves the newest one waiting`, async () => {
    const w = await world(`away`)
    const one = await w.pr(1)
    const old = idOf(await w.prPush(one, `1`))
    const newest = idOf(await w.prPush(one, `2`))
    await runs.rerunRun({ runId: old, failedOnly: false, userId: null })
    await runs.ciTick(new Date(), { teamId: w.teamId })
    expect((await jobsOf(newest)).map((job) => job.status)).toEqual([`queued`])
  })

  it(`a branch set back to an older commit runs it again; a late delivery of it does not`, async () => {
    const w = await world(`away`)
    await w.push(`1`)
    const newer = idOf(await w.push(`2`))
    tip = `2`.repeat(40)
    expect(await w.push(`1`)).toEqual({ started: false, reason: `exists` })
    expect((await jobsOf(newer))[0]!.status).toBe(`queued`)
    tip = `1`.repeat(40)
    const back = idOf(await w.push(`1`))
    await w.seen(new Date())
    // The file's own name is the one a waiting run carries.
    file = JSON.stringify({ ...PIPELINE, name: `ci` })
    await runs.planWaitingRuns({ teamId: w.teamId })
    expect((await jobsOf(back)).map((job) => job.check)).toEqual([`build`, `lint`])
  })

  it(`a commit pushed over while its file was read does not wait in the newest one's place`, async () => {
    const w = await world(`away`)
    const newest = idOf(await w.push(`2`))
    tip = `2`.repeat(40)
    expect(await w.push(`1`)).toEqual({ started: false, reason: `exists` })
    expect((await jobsOf(newest))[0]!.status).toBe(`queued`)
  })

  it(`a planned pull request is not passed while a required check has not reported`, async () => {
    const w = await world(`away`)
    const pr = await w.pr(1)
    required = [`build`, `github test`]
    await w.prPush(pr, `1`)
    await w.seen(new Date())
    // The one own job is skipped: off for pull requests by its paths.
    file = JSON.stringify({ ...PIPELINE, jobs: { build: { ...PIPELINE.jobs.build, paths: [`src/**`] } } })
    await runs.planWaitingRuns({ teamId: w.teamId })
    expect((await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr))).map((row) => [row.name, row.conclusion])).toEqual([[`build`, `skipped`]])
    expect(await checksState(pr)).toBe(`pending`)
  })

  it(`two branches at one commit: the one the pipeline fires on is planned`, async () => {
    const w = await world(`away`)
    const main = idOf(await w.push(`1`))
    await w.push(`1`, `side`)
    await w.seen(new Date())
    file = JSON.stringify({ ...PIPELINE, name: `ci` })
    await runs.planWaitingRuns({ teamId: w.teamId })
    expect((await w.all()).map((run) => run.id)).toEqual([main])
    expect((await jobsOf(main)).map((job) => job.check)).toEqual([`build`, `lint`])
  })

  it(`the commit is never green while a waiting run is being planned`, async () => {
    const w = await world(`away`)
    const runId = idOf(await w.push(`1`))
    await w.seen(new Date())
    // Every job skipped by its paths: finished rows from the start.
    file = JSON.stringify({ ...PIPELINE, jobs: { build: { ...PIPELINE.jobs.build, paths: [`src/**`] }, lint: PIPELINE.jobs.lint } })
    const seen: string[][] = []
    const checks = await import(`@/lib/merge-train/commit-checks`)
    const write = checks.writeCommitCheck
    const spy = vi.spyOn(checks, `writeCommitCheck`).mockImplementation(async (args) => {
      const written = await write(args)
      seen.push((await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, w.repoId))).filter((row) => row.status !== `completed`).map((row) => row.name))
      return written
    })
    await runs.planWaitingRuns({ teamId: w.teamId })
    spy.mockRestore()
    expect((await jobsOf(runId)).length).toBe(2)
    expect(seen.length).toBe(2)
    for (const open of seen) expect(open).toContain(`pipeline`)
    expect((await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, w.repoId))).map((row) => row.name).sort()).toEqual([`build`, `lint`])
  })

  // #EXP-2964: planning commits the jobs first and ends the `pipeline` row last.
  it(`a planning stopped before its checks were written leaves no pull request pending for good`, async () => {
    const w = await world(`away`)
    const pr = await w.pr(1)
    const runId = idOf(await w.prPush(pr, `1`))
    await w.seen(new Date())
    file = JSON.stringify(PIPELINE)
    // What a restart right after the jobs' commit leaves: the first write after it fails.
    const checks = await import(`@/lib/merge-train/commit-checks`)
    const dying = vi.spyOn(checks, `writeCommitCheck`).mockImplementation(() => {
      throw new Error(`stopped`)
    })
    await runs.planWaitingRuns({ teamId: w.teamId })
    dying.mockRestore()
    expect((await jobsOf(runId)).map((job) => job.check)).toEqual([`build`, `lint`])
    expect(await checkNames(pr)).toEqual([`pipeline`])
    expect(await runs.planWaitingRuns({ teamId: w.teamId })).toBe(0)
    expect(await checkNames(pr)).toEqual([`pipeline`])

    // Not while it may still be planning; a run that really waits is left alone.
    expect(await runs.endLostWaits({ teamId: w.teamId })).toBe(0)
    file = undefined
    const other = await world(`away`)
    const waits = await other.pr(1)
    await other.prPush(waits, `1`)
    const later = new Date(Date.now() + 6 * 60_000)
    expect(await runs.endLostWaits({ teamId: other.teamId }, later)).toBe(0)
    expect(await checkNames(waits)).toEqual([`pipeline`])

    expect(await runs.endLostWaits({ teamId: w.teamId }, later)).toBe(1)
    expect(await checkNames(pr)).toEqual([`build`, `lint`])
    expect((await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, w.repoId))).map((row) => row.name).sort()).toEqual([`build`, `lint`])
    expect(await checksState(pr)).toBe(`pending`)
    await db.update(ciJobs).set({ status: `completed`, conclusion: `success`, completedAt: new Date() }).where(eq(ciJobs.runId, runId))
    await runs.reportRun(runId, { jobIds: (await jobsOf(runId)).map((job) => job.id) })
    expect(await checksState(pr)).toBe(`success`)
  })

  it(`an old wait that ended says nothing once a newer run was planned`, async () => {
    const w = await world(`away`)
    const pr = await w.pr(1)
    const runId = idOf(await w.prPush(pr, `1`))
    await aged(runId, 8 * 24 * 3_600_000)
    await runs.ciTick(new Date(), { teamId: w.teamId })
    await runs.rerunRun({ runId, failedOnly: true, userId: null })
    await w.seen(new Date())
    file = JSON.stringify(PIPELINE)
    await runs.planWaitingRuns({ teamId: w.teamId })
    const { ownPullRequestChecks } = await import(`@/lib/ci/own-checks`)
    expect((await ownPullRequestChecks(pr, `1`.repeat(40))).map((check) => check.name).sort()).toEqual([`build`, `lint`])
    expect(await checksState(pr)).toBe(`pending`)
  })

  it(`ends after 7 days, never as passed; Re-run waits again`, async () => {
    const w = await world(`away`)
    const pr = await w.pr(1)
    const runId = idOf(await w.prPush(pr, `1`))
    const day = 24 * 3_600_000
    // Another file's tick runs an hour ahead.
    await aged(runId, 7 * day - 2 * 3_600_000)
    await runs.ciTick(new Date(), { teamId: w.teamId })
    expect((await jobsOf(runId))[0]!.status).toBe(`queued`)
    await aged(runId, 7 * day + 60_000)
    await runs.ciTick(new Date(), { teamId: w.teamId })
    const [job] = await jobsOf(runId)
    expect([job!.status, job!.conclusion, job!.reason]).toEqual([`completed`, `timed_out`, `unclaimed`])
    expect((await w.all())[0]).toMatchObject({ state: `failure`, conclusion: `failure` })
    expect(await checksState(pr)).toBe(`failure`)
    const again = await runs.rerunRun({ runId, failedOnly: true, userId: null })
    expect((await jobsOf(again)).map((row) => [row.check, row.status, row.heldReason])).toEqual([[`pipeline`, `queued`, `offline`]])
    expect(await checksState(pr)).toBe(`pending`)
  })
})

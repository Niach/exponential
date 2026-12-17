import { describe, expect, it, vi } from "vitest"
import type { TrainChecksMode, TrainPipelineInputs, TrainPipelineOutcome, TrainUnitOutcome } from "@exp/domain-contract/merge-train"
import type { BranchMove, EcodeHost, EcodeJob } from "@/lib/ecode/forge-ecode"

// #EXP-1617: the ecode merge train composes with ONE device job (`compose`,
// the train engine's port: resolver rules included) and starts our
// `merge_train` run on the head when the engine dispatched
// (lib/ci/train.ts). The host is faked: it answers the compose job with the
// outcome the engine would.

vi.mock(`@/db/connection`, () => ({ db: {} }))
const startRun = vi.fn(
  async (_args: unknown): Promise<{ started: true; runId: string } | { started: false; reason: string }> => ({ started: true, runId: `run-1` })
)
vi.mock(`@/lib/ci/runs`, () => ({ startRun }))
// #EXP-2534: the GitHub mirror half (lib/ci/train-bridge.ts), faked: no mirror by default.
const startBridge = vi.fn(async (_host: unknown, _repo: unknown, _run: unknown): Promise<{ target: string; runIds: string[] } | null> => null)
const mirrorTargetOf = vi.fn(async (_id: string): Promise<string | null> => null)
vi.mock(`@/lib/ci/train-bridge`, () => ({ startBridge, mirrorTargetOf }))

// #EXP-2866: the server's chain check (compose-check.ts, tested on real git there), faked here.
const checkCompose = vi.fn(async (_reader: unknown, _input: unknown): Promise<unknown> => ({ ok: true, commits: 1, both: [], generated: [] }))
vi.mock(`@/lib/ecode/compose-check`, () => ({ checkCompose }))

const { compose, dispatchEcodeTrain, readEcodeTrain, releaseEcodeTrains } = await import(`@/lib/ci/train`)

const BASE = `b`.repeat(40)
const HEAD = `h`.repeat(40)
const repo = { id: `repo-1`, fullName: `team/app`, provider: `ecode` as const }

type Answer = { ok: true; result: { outcome: TrainPipelineOutcome; dispatch: string[] } } | { ok: false; reason: string; message: string }

function host(opts: { pipeline?: string | null; answer?: (job: Extract<EcodeJob, { op: `compose` }>) => Answer } = {}) {
  const jobs: EcodeJob[] = []
  const moves: BranchMove[][] = []
  const fake = {
    async job(_repo: unknown, job: EcodeJob) {
      jobs.push(job)
      if (job.op === `read_file`) return { ok: true, result: { text: opts.pipeline ?? null } }
      if (job.op === `compose`) return opts.answer!(job)
      throw new Error(`unexpected ${job.op}`)
    },
    async moveBranches(_repo: unknown, list: BranchMove[]) {
      moves.push(list)
      return true
    },
  } as unknown as EcodeHost
  return { fake, jobs, moves }
}

const inputs = (units: unknown, mode: `test` | `untested` = `test`): TrainPipelineInputs => ({
  train_id: `t1`,
  base: `main`,
  base_sha: BASE,
  mode,
  units: JSON.stringify(units),
})

const pr = (number: number) => ({ number, head_sha: `head-${number}`, title: `PR ${number}`, ...(number === 1 ? { author: `Ada <ada@example.com>` } : {}) })

const engine = (checks: TrainChecksMode, units: TrainUnitOutcome[], head: string | null = HEAD) => (): Answer => ({
  ok: true,
  result: {
    outcome: { train: `t1`, base_sha: BASE, head, checks, units, error: null },
    dispatch: checks === `dispatched` ? [`ci.json`] : [],
  },
})

const COMPOSED: TrainUnitOutcome[] = [
  { prs: [1, 2], outcome: `composed`, files: [], resolved: [`changelog`] },
  // It composes clean on the base alone: only the batch is in the way.
  { prs: [3], outcome: `conflict`, files: [`a.txt`], resolved: [], against: `batch` },
]

describe(`the ecode merge train`, () => {
  it(`composes with one engine job, publishes the head and starts our run when the engine dispatched`, async () => {
    startRun.mockClear()
    const { fake, jobs, moves } = host({ answer: engine(`dispatched`, COMPOSED) })
    const units = [{ prs: [pr(1), pr(2)] }, { prs: [pr(3)] }]
    const outcome = await compose(fake, repo, inputs(units), [`.exponential/ci.json`])
    // The units ride whole (the PR's author included) to the device's engine.
    expect(jobs).toEqual([{ op: `compose`, train_id: `t1`, base_sha: BASE, mode: `test`, units, workflows: [`.exponential/ci.json`] }])
    expect(outcome).toEqual({ train: `t1`, base_sha: BASE, head: HEAD, checks: `dispatched`, units: COMPOSED, error: null })
    expect(moves).toEqual([[{ branch: `exp-train/t1`, expected: null, sha: HEAD }]])
    expect(startRun).toHaveBeenCalledWith({ repositoryId: `repo-1`, sha: HEAD, trigger: `merge_train`, ref: `exp-train/t1` })
  })

  // #FEED-340: a dispatched tree lands only once its run is green; no runner
  // online is no proof (it used to read `none` = green = landed untested).
  it(`no CI runner online errors the attempt instead of landing it untested; not triggered stays none`, async () => {
    startRun.mockClear()
    startRun.mockResolvedValueOnce({ started: false, reason: `no_runner` })
    const { fake } = host({ answer: engine(`dispatched`, COMPOSED) })
    const units = [{ prs: [pr(1), pr(2)] }, { prs: [pr(3)] }]
    const errored = await compose(fake, repo, inputs(units), [`.exponential/ci.json`])
    expect(errored.error).toBe(`no CI runner online for the merge_train run on exp-train/t1`)
    expect(errored.checks).toBe(`dispatched`)
    startRun.mockResolvedValueOnce({ started: false, reason: `not_triggered` })
    const skipped = await compose(host({ answer: engine(`dispatched`, COMPOSED) }).fake, repo, inputs(units), [`.exponential/ci.json`])
    expect([skipped.error, skipped.checks]).toEqual([null, `none`])
  })

  it(`keeps the engine's mode: a clean Merge now is skipped, a proven unit needs no run`, async () => {
    for (const checks of [`skipped`, `proven`] as const) {
      startRun.mockClear()
      const { fake, moves } = host({ answer: engine(checks, [COMPOSED[0]!]) })
      const outcome = await compose(fake, repo, inputs([{ prs: [pr(1)] }], checks === `skipped` ? `untested` : `test`))
      expect(outcome.checks).toBe(checks)
      expect(moves).toEqual([[{ branch: `exp-train/t1`, expected: null, sha: HEAD }]])
      expect(startRun).not.toHaveBeenCalled()
    }
  })

  it(`nothing composed moves no ref and starts no run`, async () => {
    startRun.mockClear()
    const { fake, moves } = host({ answer: engine(`none`, [COMPOSED[1]!]) })
    const outcome = await compose(fake, repo, inputs([{ prs: [pr(3)] }]))
    expect(outcome.units).toEqual([COMPOSED[1]])
    expect(moves).toEqual([])
    expect(startRun).not.toHaveBeenCalled()
  })

  it(`a failed job is the outcome's error`, async () => {
    const { fake, moves } = host({ answer: () => ({ ok: false, reason: `invalid`, message: `no device` }) })
    const outcome = await compose(fake, repo, inputs([{ prs: [pr(1)] }]))
    expect(outcome).toEqual({ train: `t1`, base_sha: BASE, head: null, checks: `none`, units: [], error: `no device` })
    expect(moves).toEqual([])
  })

  it(`dispatch hands the engine our pipeline when it fires on merge_train`, async () => {
    const quiet = vi.spyOn(console, `error`).mockImplementation(() => {})
    const fires = JSON.stringify({ version: 1, on: { merge_train: {} }, jobs: {} })
    const { fake, jobs } = host({ pipeline: fires, answer: engine(`none`, []) })
    expect(await dispatchEcodeTrain(fake, repo, inputs([{ prs: [pr(1)] }]))).toEqual({ ok: true, runRef: `ecode:composing` })
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(jobs.find((j) => j.op === `compose`)).toMatchObject({ workflows: [`.exponential/ci.json`] })
    quiet.mockRestore()
  })

  it(`is missing without a pipeline that has a merge_train trigger`, async () => {
    expect(await dispatchEcodeTrain(host({ pipeline: null }).fake, repo, inputs([]))).toMatchObject({ ok: false, missing: true })
    const pushOnly = JSON.stringify({ version: 1, on: { push: {} }, jobs: {} })
    expect(await dispatchEcodeTrain(host({ pipeline: pushOnly }).fake, repo, inputs([]))).toMatchObject({ ok: false, missing: true })
  })

  // #EXP-2192: three landings left three `exp-train/<id>` refs on dogfood.
  it(`releases every train ref but the live trains', with no event (no CI, no mirror push)`, async () => {
    const branches: Record<string, string> = { main: BASE, "exp/DOG-1": HEAD, "exp-train/done": HEAD, "exp-train/red": BASE, "exp-train/live": HEAD }
    const moves: BranchMove[][] = []
    const publish = vi.fn()
    const fake = {
      branches: async () => ({ ...branches }),
      async moveBranches(_repo: unknown, list: BranchMove[]) {
        moves.push(list)
        for (const move of list) delete branches[move.branch]
        return true
      },
      publish,
    } as unknown as EcodeHost
    expect(await releaseEcodeTrains(fake, repo, [`live`])).toEqual([`exp-train/done`, `exp-train/red`])
    expect(moves).toEqual([[{ branch: `exp-train/done`, expected: HEAD, sha: null }], [{ branch: `exp-train/red`, expected: BASE, sha: null }]])
    expect(Object.keys(branches)).toEqual([`main`, `exp/DOG-1`, `exp-train/live`])
    expect(publish).not.toHaveBeenCalled()
    // Nothing left to release: no ref moves.
    expect(await releaseEcodeTrains(fake, repo, [`live`])).toEqual([])
    expect(moves).toHaveLength(2)
  })

  it(`reads the outcome off the train row once composed`, () => {
    expect(readEcodeTrain(null)).toEqual({ outcome: null, finished: false })
    expect(readEcodeTrain(`ecode:composing`)).toEqual({ outcome: null, finished: false })
    const outcome = { train: `t1`, base_sha: BASE, head: `h`, checks: `dispatched`, units: [], error: null }
    expect(readEcodeTrain(`ecode:${JSON.stringify(outcome)}`)).toEqual({ outcome, finished: true })
    // #EXP-2534: the bridged mirror rides the record, never the outcome.
    expect(readEcodeTrain(`ecode:${JSON.stringify({ ...outcome, bridge: `Niach/app`, bridgeRuns: [`7`] })}`)).toEqual({ outcome, finished: true, bridge: `Niach/app`, bridgeRuns: [`7`] })
  })

  // #EXP-2534 (merge-train.json `pipeline.mirrorBridge`)
  it(`a mirrored repo's train also runs on GitHub: compose's dispatch goes to the bridge, the record names it`, async () => {
    startRun.mockClear()
    startBridge.mockClear()
    startBridge.mockResolvedValueOnce({ target: `Niach/app`, runIds: [`7`] })
    const { fake } = host({
      answer: () => ({
        ok: true,
        result: { outcome: { train: `t1`, base_sha: BASE, head: HEAD, checks: `dispatched`, units: [COMPOSED[0]!], error: null }, dispatch: [`test.yml`] },
      }),
    })
    const outcome = await compose(fake, repo, inputs([{ prs: [pr(1), pr(2)] }]), [`.exponential/ci.json`])
    expect(startBridge).toHaveBeenCalledWith(fake, repo, { trainId: `t1`, head: HEAD, baseSha: BASE, dispatch: [`test.yml`] })
    expect(outcome).toMatchObject({ checks: `dispatched`, error: null, bridge: `Niach/app`, bridgeRuns: [`7`] })
    // Our own pipeline not firing on merge_train never turns a bridged run green.
    startBridge.mockResolvedValueOnce({ target: `Niach/app`, runIds: [] })
    startRun.mockResolvedValueOnce({ started: false, reason: `not_triggered` })
    const githubOnly = await compose(host({ answer: engine(`dispatched`, [COMPOSED[0]!]) }).fake, repo, inputs([{ prs: [pr(1)] }]))
    expect([githubOnly.checks, githubOnly.bridge, githubOnly.bridgeRuns]).toEqual([`dispatched`, `Niach/app`, undefined])
  })

  it(`a failed push or dispatch on the mirror errors the attempt; a mirror makes a repo without our pipeline no "missing"`, async () => {
    startBridge.mockRejectedValueOnce(new Error(`pushing exp-train/t1 to Niach/app failed: denied`))
    const outcome = await compose(host({ answer: engine(`dispatched`, [COMPOSED[0]!]) }).fake, repo, inputs([{ prs: [pr(1)] }]))
    expect(outcome.error).toBe(`pushing exp-train/t1 to Niach/app failed: denied`)
    const quiet = vi.spyOn(console, `error`).mockImplementation(() => {})
    mirrorTargetOf.mockResolvedValueOnce(`Niach/app`)
    expect(await dispatchEcodeTrain(host({ pipeline: null, answer: engine(`none`, []) }).fake, repo, inputs([]))).toEqual({ ok: true, runRef: `ecode:composing` })
    await new Promise((resolve) => setTimeout(resolve, 0))
    quiet.mockRestore()
  })

  it(`#EXP-2866: the composed chain is checked; logged, and in enforce a failure is the run's error`, async () => {
    const notes: unknown[] = []
    const checked = (mode: `off` | `log` | `enforce`) => {
      const h = host({ answer: engine(`skipped`, COMPOSED) })
      Object.assign(h.fake, {
        landingCheck: async () => mode,
        objects: async () => ({ read: async () => null, stat: async () => null, expand: async () => [] }),
        noteCompose: async (_repo: unknown, note: unknown) => void notes.push(note),
      })
      return h
    }
    const units = [{ prs: [pr(1), pr(2)] }, { prs: [pr(3)] }]
    checkCompose.mockClear()
    checkCompose.mockResolvedValue({ ok: false, reason: `#2: 1 path(s) are neither the pull request's nor the train's`, paths: [`x`] })
    const off = checked(`off`)
    expect((await compose(off.fake, repo, inputs(units))).error).toBeNull()
    expect(checkCompose).not.toHaveBeenCalled()
    const log = checked(`log`)
    expect((await compose(log.fake, repo, inputs(units))).error).toBeNull()
    expect(log.moves).toHaveLength(1)
    // The base's policy is read at the dispatched base (none here: null).
    expect(checkCompose).toHaveBeenLastCalledWith(expect.anything(), { baseSha: BASE, head: HEAD, units, outcome: COMPOSED, policy: null })
    expect(notes).toEqual([expect.objectContaining({ trainId: `t1`, head: HEAD, base: BASE, device: null, ms: expect.any(Number), check: expect.objectContaining({ ok: false }) })])
    const enforce = checked(`enforce`)
    const refused = await compose(enforce.fake, repo, inputs(units))
    expect(refused.error).toContain(`the composed train is not the queue on main`)
    expect(enforce.moves).toEqual([])
    checkCompose.mockResolvedValue({ ok: true, commits: 2, both: [], generated: [] })
    notes.length = 0
    expect((await compose(checked(`enforce`).fake, repo, inputs(units))).error).toBeNull()
    // A passed check is logged too: a clean day is provable.
    expect(notes).toEqual([expect.objectContaining({ check: expect.objectContaining({ ok: true }) })])
  })
})

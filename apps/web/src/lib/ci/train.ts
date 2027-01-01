// #EXP-1617: the merge train's pipeline on an eCode repository (merge-train.json
// `pipeline`, the provider-neutral contract GitHub runs as train.yml). The
// batch is COMPOSED by ONE device job, `compose`: the same train engine as
// GitHub's (scripts/merge-train/compose.ts, ported to `ecode::compose`), so
// each PR of each unit is squashed onto the train tip with its author, the
// generated-file resolver rules of the base's `.exponential/merge-train.json`
// apply (prepend-union, renumber, regenerate, json-union, json-sum, take-later), and
// the engine picks the checks mode (dispatched, proven, skipped, none). The
// composed head is published as `exp-train/<train_id>` (the server's ref
// CAS) and, when the engine dispatched, our CI plans its `merge_train` run
// there. The outcome is the contract's `TrainPipelineOutcome`; the worker
// reads our check rows at its head (`commit_checks`) and gates on the repo's
// required checks, exactly like a GitHub train.
//
// #EXP-2534 (`pipeline.mirrorBridge`, lib/ci/train-bridge.ts): a repo that
// mirrors to GitHub and whose base names GitHub workflows (`ci.workflows`)
// also runs them there on the train ref; the record names the target
// (`bridge`) and the worker gates on its required checks too.
//
// Composing takes minutes, so dispatch answers at once and composes in the
// background; the outcome is kept on the train row (`merge_trains.run_ref` =
// `ecode:` + its JSON, server-only, display-only otherwise) where
// `readPipeline` finds it, also after a restart.

import { redactUrlQueries } from "@/lib/ecode/redact-urls"
import { and, eq, isNull } from "drizzle-orm"
import { PIPELINE_FILE } from "@exp/ecode"
import type { TrainPipelineInputs, TrainPipelineOutcome, TrainPipelineUnit } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { mergeTrains } from "@/db/schema"
import type { ForgePipelineResult, ForgeRepo } from "@/lib/ecode/forge"
import type { EcodeHost, EcodeJobOutcome } from "@/lib/ecode/forge-ecode"
import { TRAIN_REF_PREFIX } from "@/lib/merge-train/commit-checks"
import { checkCompose, type ComposeCheck, type ComposePolicy } from "@/lib/ecode/compose-check"
import { ReadMeter } from "@/lib/ecode/code/read-meter"
import { checkBudgetMs, withinBudget, type Unfinished } from "@/lib/ecode/landing-check"
import { PackTooLarge } from "@/lib/ecode/code/object-store"
import { entryAtCommit } from "@/lib/ecode/code/object-reader"
import type { ObjectReader } from "@/lib/ecode/code/object-reader"

/** The base's train policy (generated files, lockfiles). */
const TRAIN_CONFIG_FILE = `.exponential/merge-train.json`

async function blobAtCommit(reader: ObjectReader, commit: string, path: string): Promise<string | null> {
  const entry = await entryAtCommit(reader, commit, path)
  if (!entry) return null
  const object = await reader.read(entry.sha)
  return object && object.type === `blob` ? new TextDecoder().decode(object.data) : null
}

const COMMIT_SHA = /^[0-9a-f]{40}([0-9a-f]{24})?$/

/** `ecode:composing:<ms>`: composing here, `<ms>` = its process's last beat. */
const PENDING = `ecode:composing`
/** #EXP-2795: the compose lives in the web process; a restart took it along
 *  and the train waited 30 min for a report nobody would write. */
const BEAT_MS = 20_000
export const COMPOSE_LOST_MS = 2 * 60_000
const PREFIX = `ecode:`
/** How long the background compose waits for the worker to record the dispatch. */
const RECORD_WAIT_MS = 30_000

type Dispatch = { ok: true; runRef: string | null } | { ok: false; missing: boolean; message: string }

/** A composed train as its row keeps it: the outcome + the GitHub mirror
 *  its workflows also run on (#EXP-2534) and their run ids, when bridged. */
export type EcodeTrainRecord = TrainPipelineOutcome & { bridge?: string; bridgeRuns?: string[] }

function pipelineFires(text: string | null): boolean {
  if (text === null) return false
  try {
    const file = JSON.parse(text) as { on?: Record<string, unknown> }
    return !!file.on && typeof file.on === `object` && `merge_train` in file.on
  } catch {
    return false
  }
}

async function hasBridgeTarget(repositoryId: string): Promise<boolean> {
  const { mirrorTargetOf } = await import(`@/lib/ci/train-bridge`)
  return (await mirrorTargetOf(repositoryId)) !== null
}

/** `dispatchPipeline` of the ecode forge. `missing` = no pipeline with a
 *  `merge_train` trigger at the base (the train lands directly, untested). */
export async function dispatchEcodeTrain(host: EcodeHost, repo: ForgeRepo, inputs: TrainPipelineInputs): Promise<Dispatch> {
  let text: string | null
  try {
    const read = await host.job(repo, { op: `read_file`, sha: inputs.base_sha, path: PIPELINE_FILE })
    if (!read.ok) return { ok: false, missing: false, message: read.message }
    text = read.result.text
  } catch (err) {
    return { ok: false, missing: false, message: err instanceof Error ? err.message : String(err) }
  }
  // #EXP-2534: a GitHub mirror's workflows may be the train's only CI.
  if (inputs.mode === `test` && !pipelineFires(text) && !(await hasBridgeTarget(repo.id))) {
    return { ok: false, missing: true, message: `no ${PIPELINE_FILE} with an on.merge_train trigger at ${inputs.base}` }
  }
  const runRef = beatRef()
  drive(inputs.train_id, runRef, (ours) => compose(host, repo, inputs, pipelineFires(text) ? [PIPELINE_FILE] : [], { ours }))
  return { ok: true, runRef }
}

const beatRef = () => `${PENDING}:${Date.now()}`

/** Runs `work` in the background and beats on the train's row until it is
 *  done, then records its outcome there. The row's `run_ref` is the claim:
 *  every write expects the value this process wrote last, so a train taken
 *  over (`resumeEcodeTrain`) or over is left alone. `ours` = still so. */
function drive(trainId: string, claimed: string, work: (ours: () => Promise<boolean>) => Promise<EcodeTrainRecord>): void {
  let mine = claimed
  let last: Promise<boolean> = Promise.resolve(true)
  const beatOnce = async (): Promise<boolean> => {
    const next = beatRef()
    const moved = await db
      .update(mergeTrains)
      .set({ runRef: next })
      .where(and(eq(mergeTrains.id, trainId), eq(mergeTrains.runRef, mine), isNull(mergeTrains.finishedAt)))
      .returning({ id: mergeTrains.id })
    if (moved.length > 0) {
      mine = next
      return true
    }
    // Not recorded yet: the worker writes `run_ref` right after the dispatch.
    const [row] = await db.select({ runRef: mergeTrains.runRef, finishedAt: mergeTrains.finishedAt }).from(mergeTrains).where(eq(mergeTrains.id, trainId)).limit(1)
    return row !== undefined && row.finishedAt === null && (row.runRef === null || row.runRef === mine)
  }
  // One write at a time; a failed one (the database is away) is no verdict.
  const beat = () => (last = last.then(beatOnce, beatOnce))
  const timer = setInterval(() => void beat().catch(() => {}), BEAT_MS)
  timer.unref?.()
  void work(beat)
    .finally(() => clearInterval(timer))
    .then(async (outcome) => {
      await last.catch(() => {})
      await record(trainId, mine, outcome)
    })
    .catch((err: unknown) => console.error(`[ci] train ${trainId} compose failed`, err))
}

/** #EXP-2795: the train's compose was lost with its process. Its device job
 *  is a row of its own, so this process claims the train, takes the job's
 *  answer and goes on from there: nothing is composed twice. false = no such
 *  job (the worker requeues the batch). */
export async function resumeEcodeTrain(host: EcodeHost, repo: ForgeRepo, trainId: string, runRef: string | null): Promise<boolean> {
  if (!runRef) return false
  const queued = await host.composeJob?.(repo, trainId)
  if (!queued) return false
  const claim = beatRef()
  const claimed = await db
    .update(mergeTrains)
    .set({ runRef: claim })
    .where(and(eq(mergeTrains.id, trainId), eq(mergeTrains.runRef, runRef)))
    .returning({ id: mergeTrains.id })
  // Beaten or recorded since it was read: someone has it.
  if (claimed.length === 0) return true
  console.warn(`[ci] train ${trainId}: its compose was lost with its process; going on from its device job`)
  const { train_id, base_sha, mode, units } = queued.job
  drive(trainId, claim, (ours) => compose(host, repo, { train_id, base: ``, base_sha, mode, units: JSON.stringify(units) }, queued.job.workflows ?? [], { ours, answer: queued.answer }))
  return true
}

/** Compose the batch (one device job) and start our run on it. Never
 *  throws: a failure is the outcome's `error`. `workflows` = our pipeline
 *  when it fires on `merge_train`: the engine's CI when the repo's
 *  `.exponential/merge-train.json` names none. */
export async function compose(
  host: EcodeHost,
  repo: ForgeRepo,
  inputs: TrainPipelineInputs,
  workflows: string[] = [],
  /** `answer` = a job already queued (none is asked); `ours` = the train is
   *  still this process's, asked before anything is published. */
  opts: { answer?: () => Promise<EcodeJobOutcome<`compose`>>; ours?: () => Promise<boolean> } = {}
): Promise<EcodeTrainRecord> {
  let outcome: EcodeTrainRecord = {
    train: inputs.train_id,
    base_sha: inputs.base_sha,
    head: null,
    checks: `none`,
    units: [],
    error: null,
  }
  try {
    const units = JSON.parse(inputs.units) as TrainPipelineUnit[]
    const job = await (opts.answer?.() ?? host.job(repo, {
      op: `compose`,
      train_id: inputs.train_id,
      base_sha: inputs.base_sha,
      mode: inputs.mode,
      units,
      ...(workflows.length > 0 ? { workflows } : {}),
    }))
    if (!job.ok) throw new Error(job.message)
    outcome = job.result.outcome
    const dispatch = job.result.dispatch ?? []
    if (outcome.error) outcome = { ...outcome, error: redactUrlQueries(outcome.error) }
    if (outcome.error || !outcome.units.some((unit) => unit.outcome === `composed`)) return outcome
    // Composed = a commit: the base moves to nothing else.
    if (typeof outcome.head !== `string` || !COMMIT_SHA.test(outcome.head)) return { ...outcome, head: null, error: `the compose named no commit` }
    // #EXP-2866: the chain must be the dispatched queue on the base.
    const refused = await checkChain(host, repo, inputs, units, outcome, job.device ?? null)
    if (refused) return { ...outcome, error: refused }
    const untested = await missingCi(host, repo, inputs, workflows, outcome.checks, dispatch)
    if (untested) return { ...outcome, error: untested }
    const branch = `${TRAIN_REF_PREFIX}${inputs.train_id}`
    if (opts.ours && !(await opts.ours())) throw new Error(`the train was over before its compose`)
    // At the head already: the lost process got this far.
    if (!(await host.moveBranches(repo, [{ branch, expected: null, sha: outcome.head }])) && (await host.branches(repo))[branch] !== outcome.head) {
      throw new Error(`the train ref ${branch} already exists`)
    }
    // The engine's mode stands (skipped / proven / none); dispatched = our run.
    if (outcome.checks !== `dispatched`) return outcome
    // #EXP-2534: the GitHub mirror's workflows on the same tree (throws = error).
    const { startBridge } = await import(`@/lib/ci/train-bridge`)
    const head = outcome.head
    const bridge = await startBridge(host, repo, { trainId: inputs.train_id, head, baseSha: inputs.base_sha, dispatch })
    if (bridge && bridge.runIds.length === 0) console.warn(`[ci] train ${inputs.train_id}: ${bridge.target} did not name the runs it started`)
    if (bridge) outcome = { ...outcome, bridge: bridge.target, ...(bridge.runIds.length > 0 ? { bridgeRuns: bridge.runIds } : {}) }
    const { startRun } = await import(`@/lib/ci/runs`)
    const run = await startRun({ repositoryId: repo.id, sha: head, trigger: `merge_train`, ref: branch })
    // #FEED-340: a dispatched tree lands only once its run is green. No
    // runner online is no proof: the attempt errors (backed off, re-composed
    // later) instead of landing the tree untested.
    if (!run.started && run.reason === `no_runner`) return { ...outcome, error: `no CI runner online for the merge_train run on ${branch}` }
    // Bridged: the mirror's checks still gate (never `none` = green).
    if (!run.started && run.reason !== `exists` && !bridge) outcome.checks = `none`
    return outcome
  } catch (err) {
    return { ...outcome, error: redactUrlQueries(err instanceof Error ? err.message : String(err)) }
  }
}

/** #EXP-2866: whether a train gets CI is the server's to say, not the
 *  device's: the workflows are the ones the base's own train policy names,
 *  else `workflows` (as the engine reads them, `exp_jobs.rs`). A device that
 *  answers `none`, leaves one out or names no known mode is refused. Where neither names any, a
 *  train has no CI and `none` is right. → the error. */
async function missingCi(host: EcodeHost, repo: ForgeRepo, inputs: TrainPipelineInputs, workflows: string[], checks: TrainPipelineOutcome[`checks`], dispatch: readonly string[]): Promise<string | null> {
  if (checks === `proven` || checks === `skipped`) return null
  if (checks !== `none` && checks !== `dispatched`) return `the device named no checks mode the server knows`
  let expected = workflows
  if (host.objects) {
    // A read that fails is an error, like every other read a train rests on.
    // Only a repo too large for the server to read, which no retry changes,
    // goes by `workflows`: `none` needs them empty, `dispatched` needs a name.
    let config: string | null
    try {
      config = await blobAtCommit(await host.objects(repo), inputs.base_sha, TRAIN_CONFIG_FILE)
    } catch (err) {
      if (!(err instanceof PackTooLarge)) throw err
      console.warn(`[ci] train ${inputs.train_id}: ${repo.fullName} is too large to read its train policy; going by the pipeline sent`)
      if (checks === `dispatched`) return dispatch.length > 0 ? null : `the device dispatched no CI`
      return workflows.length === 0 ? null : `the device started no CI for ${workflows.join(`, `)}`
    }
    const ci = config === null ? undefined : (JSON.parse(config) as { ci?: { workflows?: string[] } | null }).ci
    if (ci) expected = ci.workflows ?? []
  }
  const missing = checks === `none` ? expected : expected.filter((name) => !dispatch.includes(name))
  return missing.length === 0 ? null : `the device started no CI for ${missing.join(`, `)}, which the base's trains run`
}

/** #EXP-2866 (`compose-check.ts`): the composed chain checked against the
 *  dispatch, the base's own policy and the objects, within a time budget;
 *  every check is logged, and in `enforce` a failure is the run's error (it
 *  never tests or lands). → the error. */
async function checkChain(
  host: EcodeHost,
  repo: ForgeRepo,
  inputs: TrainPipelineInputs,
  units: TrainPipelineUnit[],
  outcome: TrainPipelineOutcome,
  device: string | null
): Promise<string | null> {
  const mode = (await host.landingCheck?.(repo, `compose`)) ?? `off`
  if (mode === `off` || !host.objects || !outcome.head) return null
  const head = outcome.head
  const started = Date.now()
  const meter = new ReadMeter()
  const check: ComposeCheck | Unfinished = await meter.run(() => withinBudget<ComposeCheck>(async (bind) => {
    const reader = bind(await host.objects!(repo))
    const config = await blobAtCommit(reader, inputs.base_sha, TRAIN_CONFIG_FILE)
    let policy: ComposePolicy | null = null
    if (config !== null) {
      try {
        policy = JSON.parse(config) as ComposePolicy
      } catch {
        policy = null
      }
    }
    return checkCompose(reader, { baseSha: inputs.base_sha, head, units, outcome: outcome.units, policy })
  }, checkBudgetMs(mode)))
  await host.noteCompose?.(repo, { trainId: inputs.train_id, head, base: inputs.base_sha, device, ms: Date.now() - started, waits: meter.report(), check }).catch(() => {})
  return !check.ok && mode === `enforce` ? `the composed train is not the queue on ${inputs.base || inputs.base_sha}: ${check.reason}` : null
}

async function record(trainId: string, mine: string, outcome: EcodeTrainRecord): Promise<void> {
  const deadline = Date.now() + RECORD_WAIT_MS
  // The worker records the dispatch (`run_ref` = `mine`) right after we
  // answered; never overwrite anything else.
  while (Date.now() < deadline) {
    const moved = await db
      .update(mergeTrains)
      .set({ runRef: redactUrlQueries(`${PREFIX}${JSON.stringify(outcome)}`) })
      .where(and(eq(mergeTrains.id, trainId), eq(mergeTrains.runRef, mine)))
      .returning({ id: mergeTrains.id })
    if (moved.length > 0) return
    await new Promise((resolve) => setTimeout(resolve, 500))
  }
  console.error(`[ci] train ${trainId}: its row is not this compose's (never recorded, taken over or over); the outcome is dropped`)
}

/** #EXP-2192: `releasePipelines` of the ecode forge: every train ref
 *  (`exp-train/<id>`) of a train no longer live is deleted. A bare ref
 *  delete, no `branch_deleted` event: nothing plans CI on it, and the next
 *  landing's mirror push prunes it there. → the branches deleted. */
export async function releaseEcodeTrains(host: EcodeHost, repo: ForgeRepo, live: readonly string[]): Promise<string[]> {
  const keep = new Set(live.map((id) => `${TRAIN_REF_PREFIX}${id}`))
  const dropped: string[] = []
  for (const [branch, sha] of Object.entries(await host.branches(repo))) {
    if (!branch.startsWith(TRAIN_REF_PREFIX) || keep.has(branch)) continue
    if (await host.moveBranches(repo, [{ branch, expected: sha, sha: null }])) dropped.push(branch)
  }
  return dropped
}

/** `readPipeline` of the ecode forge: the outcome on the row, once composed
 *  (+ its GitHub mirror, #EXP-2534). */
export function readEcodeTrain(runRef: string | null, now: number = Date.now()): ForgePipelineResult {
  if (!runRef || runRef === PENDING || !runRef.startsWith(PREFIX)) return { outcome: null, finished: false }
  if (runRef.startsWith(`${PENDING}:`)) {
    const beat = Number(runRef.slice(PENDING.length + 1))
    return { outcome: null, finished: false, composing: now - beat > COMPOSE_LOST_MS ? `lost` : `alive` }
  }
  try {
    const { bridge, bridgeRuns, ...outcome } = JSON.parse(runRef.slice(PREFIX.length)) as EcodeTrainRecord
    return { outcome, finished: true, ...(bridge ? { bridge } : {}), ...(bridgeRuns ? { bridgeRuns } : {}) }
  } catch {
    return { outcome: null, finished: true }
  }
}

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
import { and, eq } from "drizzle-orm"
import { PIPELINE_FILE } from "@exp/ecode"
import type { TrainPipelineInputs, TrainPipelineOutcome, TrainPipelineUnit } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { mergeTrains } from "@/db/schema"
import type { ForgePipelineResult, ForgeRepo } from "@/lib/ecode/forge"
import type { EcodeHost } from "@/lib/ecode/forge-ecode"
import { TRAIN_REF_PREFIX } from "@/lib/merge-train/commit-checks"
import { checkCompose, type ComposeCheck, type ComposePolicy } from "@/lib/ecode/compose-check"
import { checkBudgetMs, withinBudget } from "@/lib/ecode/landing-check"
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

const PENDING = `ecode:composing`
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
  void compose(host, repo, inputs, pipelineFires(text) ? [PIPELINE_FILE] : [])
    .then((outcome) => record(inputs.train_id, outcome))
    .catch((err: unknown) => console.error(`[ci] train ${inputs.train_id} compose failed`, err))
  return { ok: true, runRef: PENDING }
}

/** Compose the batch (one device job) and start our run on it. Never
 *  throws: a failure is the outcome's `error`. `workflows` = our pipeline
 *  when it fires on `merge_train`: the engine's CI when the repo's
 *  `.exponential/merge-train.json` names none. */
export async function compose(host: EcodeHost, repo: ForgeRepo, inputs: TrainPipelineInputs, workflows: string[] = []): Promise<EcodeTrainRecord> {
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
    const job = await host.job(repo, {
      op: `compose`,
      train_id: inputs.train_id,
      base_sha: inputs.base_sha,
      mode: inputs.mode,
      units,
      ...(workflows.length > 0 ? { workflows } : {}),
    })
    if (!job.ok) throw new Error(job.message)
    outcome = job.result.outcome
    const dispatch = job.result.dispatch ?? []
    if (outcome.error) outcome = { ...outcome, error: redactUrlQueries(outcome.error) }
    if (outcome.error || !outcome.head || !outcome.units.some((unit) => unit.outcome === `composed`)) return outcome
    // #EXP-2866: the chain must be the dispatched queue on the base.
    const refused = await checkChain(host, repo, inputs, units, outcome, job.device ?? null)
    if (refused) return { ...outcome, error: refused }
    const branch = `${TRAIN_REF_PREFIX}${inputs.train_id}`
    if (!(await host.moveBranches(repo, [{ branch, expected: null, sha: outcome.head }]))) {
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
  const check: ComposeCheck = await withinBudget<ComposeCheck>(async () => {
    const reader = await host.objects!(repo)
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
  }, checkBudgetMs(mode))
  await host.noteCompose?.(repo, { trainId: inputs.train_id, head, base: inputs.base_sha, device, ms: Date.now() - started, check }).catch(() => {})
  return !check.ok && mode === `enforce` ? `the composed train is not the queue on ${inputs.base}: ${check.reason}` : null
}

async function record(trainId: string, outcome: EcodeTrainRecord): Promise<void> {
  const deadline = Date.now() + RECORD_WAIT_MS
  // The worker records the dispatch (`run_ref` = PENDING) right after we
  // answered; never overwrite anything else.
  while (Date.now() < deadline) {
    const moved = await db
      .update(mergeTrains)
      .set({ runRef: redactUrlQueries(`${PREFIX}${JSON.stringify(outcome)}`) })
      .where(and(eq(mergeTrains.id, trainId), eq(mergeTrains.runRef, PENDING)))
      .returning({ id: mergeTrains.id })
    if (moved.length > 0) return
    await new Promise((resolve) => setTimeout(resolve, 500))
  }
  console.error(`[ci] train ${trainId}: its row never recorded the dispatch; the outcome is dropped`)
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
export function readEcodeTrain(runRef: string | null): ForgePipelineResult {
  if (!runRef || runRef === PENDING || !runRef.startsWith(PREFIX)) return { outcome: null, finished: false }
  try {
    const { bridge, bridgeRuns, ...outcome } = JSON.parse(runRef.slice(PREFIX.length)) as EcodeTrainRecord
    return { outcome, finished: true, ...(bridge ? { bridge } : {}), ...(bridgeRuns ? { bridgeRuns } : {}) }
  } catch {
    return { outcome: null, finished: true }
  }
}

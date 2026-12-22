// #EXP-2534 (merge-train.json `pipeline.mirrorBridge`): a HOSTED repo whose
// sync mirrors to GitHub runs its merge train on both sides. After compose
// published `exp-train/<id>` (our CAS), a device job pushes that one ref to
// the mirror target and the base's `ci.workflows` start there with
// `base_sha` (as train.yml starts test.yml); the worker then gates on the
// hosted repo's required checks + the target's (`gate`), read at the head,
// and deletes the target's train ref once the run is over.
import { eq } from "drizzle-orm"
import { PIPELINE_FILE } from "@exp/ecode"
import { mirrorBridge, mirrorTarget, trainRef } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { repositories, type RepositorySync } from "@/db/schema"
import { ForgeError, forgeFor, type ForgeRepo } from "@/lib/ecode/forge"
import type { EcodeHost } from "@/lib/ecode/forge-ecode"

interface SyncFacts {
  teamId: string
  sync: RepositorySync
  syncTokenCiphertext: string | null
}

async function syncFacts(repositoryId: string): Promise<SyncFacts | null> {
  const [row] = await db
    .select({ teamId: repositories.teamId, sync: repositories.sync, syncTokenCiphertext: repositories.syncTokenCiphertext })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  return row ?? null
}

/** The GitHub repository the hosted repo mirrors to, null = none. */
export async function mirrorTargetOf(repositoryId: string): Promise<string | null> {
  const facts = await syncFacts(repositoryId)
  return facts ? mirrorTarget(facts.sync) : null
}

/** The mirror target as a GitHub forge repo, keyed by the HOSTED row's id
 *  (its commit_checks rows), acting with the mirror's own credentials or
 *  none (`token: null`). */
export async function bridgeTarget(repositoryId: string, target: string, facts?: SyncFacts | null): Promise<ForgeRepo> {
  const row = facts === undefined ? await syncFacts(repositoryId) : facts
  const { syncCredentials } = await import(`@/lib/ecode/sync`)
  const credentials = row ? await syncCredentials({ id: repositoryId, teamId: row.teamId, syncTokenCiphertext: row.syncTokenCiphertext }, `https://github.com/${target}.git`, `server`) : null
  return { id: repositoryId, fullName: target, provider: `github`, token: credentials?.token ?? null }
}

const PUSH_ATTEMPTS = 3

/** #EXP-2802: `job`, asked again when no device answered it in time (a
 *  `mirror` push of the same repository held the device's lane for 12
 *  minutes): the composed batch is kept, the push is the same forced ref. */
export async function answered<T>(attempts: number, job: () => Promise<T>): Promise<T> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await job()
    } catch (err) {
      if (attempt >= attempts || !(err instanceof ForgeError) || err.status !== 503) throw err
      console.warn(`[ci] train push: ${err.message}; asking again (${attempt + 1} of ${attempts})`)
    }
  }
}

/** After compose published the train ref: push it to the GitHub mirror and
 *  start the base's GitHub workflows there. → the target (`owner/name`) and
 *  the started runs' ids (empty when GitHub did not name every one), null =
 *  no bridge. Throws when the push or a dispatch fails (the run
 *  errors; it never lands without the target's checks). */
export async function startBridge(
  host: EcodeHost,
  repo: ForgeRepo,
  run: { trainId: string; head: string; baseSha: string; dispatch: readonly string[] }
): Promise<{ target: string; runIds: string[] } | null> {
  const facts = await syncFacts(repo.id)
  if (!facts) return null
  const bridge = mirrorBridge({ sync: facts.sync, dispatch: run.dispatch, pipelineFile: PIPELINE_FILE })
  if (!bridge) return null
  const { syncCredentials, syncRefusal } = await import(`@/lib/ecode/sync`)
  const url = `https://github.com/${bridge.target}.git`
  const branch = trainRef(run.trainId)
  const pushed = await answered(PUSH_ATTEMPTS, async () => {
    const credentials = await syncCredentials({ id: repo.id, teamId: facts.teamId, syncTokenCiphertext: facts.syncTokenCiphertext }, url, `push`)
    if (!credentials.token) throw new Error(`${bridge.target}: ${await syncRefusal(facts, url)}`)
    return host.job(repo, { op: `push_train`, ...credentials, branch, sha: run.head })
  })
  if (!pushed.ok) throw new Error(`pushing ${branch} to ${bridge.target} failed: ${pushed.message}`)
  // The workflow runs start with the server's own token (#EXP-2863: the
  // device's push token carries no Actions rights).
  const target = await bridgeTarget(repo.id, bridge.target, facts)
  if (!target.token) throw new Error(`${bridge.target}: ${await syncRefusal(facts, url)}`)
  const forge = await forgeFor(target)
  const started: Array<string | null> = []
  for (const workflow of bridge.workflows) {
    started.push((await forge.dispatchWorkflow!(target, { workflow, ref: branch, inputs: { base_sha: run.baseSha } })).runId)
  }
  const runIds = started.filter((id): id is string => id !== null)
  return { target: bridge.target, runIds: runIds.length === started.length ? runIds : [] }
}

/** The run is over: the target's `exp-train/<id>` goes (gone = fine). Best
 *  effort, like a GitHub train's ref. */
export async function releaseBridge(repo: ForgeRepo, trainId: string): Promise<void> {
  const facts = await syncFacts(repo.id)
  const target = facts ? mirrorTarget(facts.sync) : null
  if (!target) return
  const github = await bridgeTarget(repo.id, target, facts)
  if (!github.token) return
  const forge = await forgeFor(github)
  await forge.deleteBranch(github, trainRef(trainId))
}

/** #EXP-2719: the standing sweep of the mirror's `exp-train/*` refs: what a
 *  run's own release left behind (a failed delete, a restart between the
 *  finish and its pass's end). Hourly per repository, never a live run's
 *  ref, never one younger than 24 h (a staging train on the same mirror),
 *  at most 100 a sweep. Best effort. → the refs deleted. */
export async function sweepBridge(repo: ForgeRepo, live: readonly string[], now: Date = new Date()): Promise<string[]> {
  const { listGithubTrainRefs, sweepDue, sweepTrainRefs } = await import(`@/lib/merge-train/sweep-train-refs`)
  if (!sweepDue(repo.id, now)) return []
  const facts = await syncFacts(repo.id)
  const target = facts ? mirrorTarget(facts.sync) : null
  if (!target) return []
  const github = await bridgeTarget(repo.id, target, facts)
  if (!github.token) return []
  const forge = await forgeFor({ id: repo.id, fullName: target, provider: `github` })
  return sweepTrainRefs({
    list: () => listGithubTrainRefs(target, github.token!),
    remove: (branch) => forge.deleteBranch(github, branch),
    live: new Set(live),
    now,
  })
}

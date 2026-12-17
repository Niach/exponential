// EXP-1709: `commit_checks`, CI per COMMIT, provider-neutral. The forge's
// webhooks write it (GitHub: check_run and status deliveries on a train ref
// `exp-train/<train_id>`), eCode's own CI later; the merge train reads the
// composed commit's checks here first and falls back to the forge
// (`readCommitChecks`) when no delivery arrived.
import { and, eq, lt } from "drizzle-orm"
import type { TrainCheck } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { commitChecks, mergeTrains } from "@/db/schema"
import { WORKFLOW_CHECK_PREFIX } from "@/lib/ci/check-names"
import type { DispatchedRuns, Forge, ForgeRepo } from "@/lib/ecode/forge"

export interface CommitCheckInput {
  name: string
  status: `queued` | `in_progress` | `completed`
  conclusion: string | null
  detailsUrl?: string | null
  startedAt?: Date | null
  completedAt?: Date | null
}

/** The branch prefix of every train ref (merge-train.json `pipeline.ref`). */
export const TRAIN_REF_PREFIX = `exp-train/`

/** Whether a delivery's branch is a train ref (only those are kept). */
export function isTrainBranch(branch: string | null | undefined): boolean {
  return !!branch && branch.startsWith(TRAIN_REF_PREFIX)
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

/** #EXP-2214: the merge queue run a train ref names (`exp-train/<id>`),
 *  null for any other ref. */
export function trainIdOfRef(ref: string | null | undefined): string | null {
  if (!isTrainBranch(ref)) return null
  const id = ref!.slice(TRAIN_REF_PREFIX.length)
  return UUID.test(id) ? id.toLowerCase() : null
}

/** #EXP-2214: `ci_runs.merge_train_id` for a run of `ref` in `repositoryId`:
 *  the train row its ref names when that row exists (a stale ref = null). */
export async function linkedTrainId(repositoryId: string, ref: string | null | undefined): Promise<string | null> {
  const id = trainIdOfRef(ref)
  if (!id) return null
  const [row] = await db
    .select({ id: mergeTrains.id })
    .from(mergeTrains)
    .where(and(eq(mergeTrains.id, id), eq(mergeTrains.repositoryId, repositoryId)))
    .limit(1)
  return row?.id ?? null
}

/** Upsert one check at `sha` for each of these repository rows (a GitHub
 *  delivery's: `deliveredRepositories` + `deliveredMirrors`). A completed
 *  row is never downgraded by a late queued/in_progress delivery, and what a
 *  write does not name (a read-back knows no link or times) stays. */
export async function writeCommitCheck(args: {
  repositoryIds: readonly string[]
  sha: string
  check: CommitCheckInput
  /** The check as it is now, not a delivery that may be late: it replaces a
   *  completed row too (a re-run's). */
  current?: boolean
}): Promise<number> {
  const now = new Date()
  const values = {
    sha: args.sha,
    name: args.check.name.slice(0, 255),
    status: args.check.status,
    conclusion: args.check.conclusion as (typeof commitChecks.$inferInsert)[`conclusion`],
    detailsUrl: args.check.detailsUrl ?? null,
    startedAt: args.check.startedAt ?? null,
    completedAt: args.check.completedAt ?? null,
  }
  for (const repositoryId of args.repositoryIds) {
    const [existing] = await db
      .select({ id: commitChecks.id, status: commitChecks.status })
      .from(commitChecks)
      .where(
        and(eq(commitChecks.repositoryId, repositoryId), eq(commitChecks.sha, args.sha), eq(commitChecks.name, values.name))
      )
      .limit(1)
    if (!existing) {
      await db.insert(commitChecks).values({ repositoryId, ...values }).onConflictDoNothing()
      continue
    }
    if (!args.current && existing.status === `completed` && values.status !== `completed`) continue
    // Drizzle leaves an undefined column alone.
    const { detailsUrl, startedAt, completedAt } = args.check
    await db.update(commitChecks).set({ ...values, detailsUrl, startedAt, completedAt, updatedAt: now }).where(eq(commitChecks.id, existing.id))
  }
  return args.repositoryIds.length
}

/** The checks at `sha`: the webhook-written rows, else (none yet) the
 *  forge's own read, written back so the next read is local. Null =
 *  unreadable. A bridged run reads `readBridgedChecks`. */
export async function readCommitChecks(
  forge: Forge,
  repo: ForgeRepo,
  sha: string
): Promise<TrainCheck[] | null> {
  const rows = await db
    .select({ name: commitChecks.name, status: commitChecks.status, conclusion: commitChecks.conclusion })
    .from(commitChecks)
    .where(and(eq(commitChecks.repositoryId, repo.id), eq(commitChecks.sha, sha)))
  const local: TrainCheck[] = rows.map((r) => ({ name: r.name, status: r.status, conclusion: r.conclusion }))
  const pending = local.length === 0 || local.some((c) => c.status !== `completed`)
  if (!pending) return local
  // A lost delivery never strands a run: re-read while anything is open.
  const remote = await forge.checksAt(repo, sha)
  if (!remote) return local.length > 0 ? local : null
  for (const check of remote) {
    await writeCommitCheck({ repositoryIds: [repo.id], sha, check })
  }
  // #EXP-2377: our own CI's rows (`ecode …`) are not the forge's: keep them.
  const names = new Set(remote.map((c) => c.name))
  return [...remote, ...local.filter((c) => !names.has(c.name))]
}

/** #EXP-2866 (merge-train.json `pipeline.mirrorBridge`): a bridged run's
 *  checks at `sha`. The mirror's are read every time, from the runs the train
 *  started (`only`), and kept on the hosted row for its views. The rows add
 *  our own CI's, except under a name the mirror requires (`want`) or reports;
 *  a name starting with `ecode ` is our own CI's alone. Null = unreadable: no
 *  verdict. */
export async function readBridgedChecks(
  forge: Forge,
  repo: ForgeRepo,
  sha: string,
  opts: { want: readonly string[]; only: DispatchedRuns }
): Promise<TrainCheck[] | null> {
  // A lost connection or a rate limit is unreadable too: the pass goes on.
  const read = await forge.checksAt(repo, sha, opts.only).catch((err: unknown) => {
    console.warn(`[merge-train] the checks of ${repo.fullName}@${sha} were unreadable`, err)
    return null
  })
  if (!read) return null
  const remote = read.filter((c) => !c.name.startsWith(WORKFLOW_CHECK_PREFIX))
  const theirs = new Set([...opts.want, ...remote.map((c) => c.name)].filter((name) => !name.startsWith(WORKFLOW_CHECK_PREFIX)))
  const rows = await db
    .select({ name: commitChecks.name, status: commitChecks.status, conclusion: commitChecks.conclusion })
    .from(commitChecks)
    .where(and(eq(commitChecks.repositoryId, repo.id), eq(commitChecks.sha, sha)))
  for (const check of remote) await writeCommitCheck({ repositoryIds: [repo.id], sha, check, current: true })
  return [...remote, ...rows.filter((row) => !theirs.has(row.name))]
}

/** The watchdog's prune: a train commit's checks matter for days, not weeks. */
export const COMMIT_CHECKS_KEEP_MS = 14 * 24 * 60 * 60_000

export async function pruneCommitChecks(now: Date = new Date()): Promise<void> {
  await db.delete(commitChecks).where(lt(commitChecks.updatedAt, new Date(now.getTime() - COMMIT_CHECKS_KEEP_MS)))
}

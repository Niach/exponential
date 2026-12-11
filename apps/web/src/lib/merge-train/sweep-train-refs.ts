// #EXP-2334: the backlog sweep of GitHub train refs. Until the worker
// dropped each finished run's `exp-train/<id>` (`releasePipeline`), every
// train left its branch behind (1,622 on Niach/exponential, 2026-12-02).
// Which of them may go is decided HERE, purely: never a live train's (the
// target database's `dispatching`/`testing` runs, plus any id named), never
// one younger than the age guard (a run is over by RUN_TIMEOUT_MS, 6 h: a
// ref older than 4× that is no running train's, whatever database started
// it, e.g. staging's on the same repo), never one without a date, at most
// `limit` per run, oldest first. scripts/sweep-train-refs.ts lists, and
// deletes only with --apply.

import { trainRef } from "@exp/domain-contract/merge-train"

/** `exp-train/` (merge-train.json `pipeline.ref`). */
const TRAIN_REF_PREFIX = trainRef(``)

export interface TrainRefEntry {
  /** The branch name, `exp-train/<train id>`. */
  name: string
  /** When its head was committed (the run composed it); null = unknown. */
  committedAt: Date | null
}

export type KeptReason = `live` | `young` | `undated` | `not_a_train`

/** 4 × the worker's RUN_TIMEOUT_MS (6 h). */
export const SWEEP_MIN_AGE_MS = 24 * 3_600_000
/** The sweep refuses a shorter guard than this (a run's own timeout, doubled). */
export const SWEEP_MIN_AGE_FLOOR_MS = 12 * 3_600_000
export const SWEEP_DEFAULT_LIMIT = 100
export const SWEEP_MAX_LIMIT = 500

export interface SweepPlan {
  /** The refs this run deletes, oldest first (at most `limit`). */
  remove: TrainRefEntry[]
  /** Refs that stay, and why. */
  kept: Array<{ ref: TrainRefEntry; reason: KeptReason }>
  /** Deletable refs past the limit (the next run's), oldest first. */
  later: TrainRefEntry[]
  more: number
}

export function planTrainRefSweep(
  refs: readonly TrainRefEntry[],
  opts: { now: Date; live: ReadonlySet<string>; minAgeMs?: number; limit?: number }
): SweepPlan {
  const minAgeMs = opts.minAgeMs ?? SWEEP_MIN_AGE_MS
  if (!(minAgeMs >= SWEEP_MIN_AGE_FLOOR_MS)) throw new Error(`the age guard must be at least ${SWEEP_MIN_AGE_FLOOR_MS / 3_600_000} h`)
  const limit = Math.min(Math.max(Math.floor(opts.limit ?? SWEEP_DEFAULT_LIMIT), 0), SWEEP_MAX_LIMIT)
  const kept: SweepPlan[`kept`] = []
  const stale: TrainRefEntry[] = []
  for (const ref of refs) {
    const id = ref.name.startsWith(TRAIN_REF_PREFIX) ? ref.name.slice(TRAIN_REF_PREFIX.length) : null
    if (!id || id.includes(`/`)) kept.push({ ref, reason: `not_a_train` })
    else if (opts.live.has(id)) kept.push({ ref, reason: `live` })
    else if (!ref.committedAt || !Number.isFinite(ref.committedAt.getTime())) kept.push({ ref, reason: `undated` })
    else if (opts.now.getTime() - ref.committedAt.getTime() < minAgeMs) kept.push({ ref, reason: `young` })
    else stale.push(ref)
  }
  stale.sort((a, b) => a.committedAt!.getTime() - b.committedAt!.getTime() || a.name.localeCompare(b.name))
  const later = stale.slice(limit)
  return { remove: stale.slice(0, limit), kept, later, more: later.length }
}

// ── #EXP-2719: the standing sweep of a hosted repo's GitHub mirror ──────────
// The worker drops each finished run's ref in the pass it finished in
// (`releaseFinished`, an in-memory list): a delete that failed, or a run that
// finished right before a restart, left its ref for good. The ecode forge's
// per-pass release now also runs this sweep on the mirror, at most once an
// hour per repository, with the same plan (live runs, the 24 h guard, the
// limit), so the backlog clears and nothing stays behind.

const GITHUB_API = `https://api.github.com`

function githubHeaders(token: string): Record<string, string> {
  return { Authorization: `Bearer ${token}`, Accept: `application/vnd.github+json`, "X-GitHub-Api-Version": `2022-11-28` }
}

/** Every `exp-train/*` branch of a GitHub repo with its head's commit date
 *  (GraphQL, 100 a page). */
export async function listGithubTrainRefs(repo: string, token: string, fetchImpl: typeof fetch = fetch): Promise<TrainRefEntry[]> {
  const [owner, name] = repo.split(`/`)
  const query = `query($owner: String!, $name: String!, $after: String) {
    repository(owner: $owner, name: $name) {
      refs(refPrefix: "refs/heads/${TRAIN_REF_PREFIX}", first: 100, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes { name target { ... on Commit { committedDate } } }
      }
    }
  }`
  const out: TrainRefEntry[] = []
  let after: string | null = null
  for (;;) {
    const res = await fetchImpl(`${GITHUB_API}/graphql`, {
      method: `POST`,
      headers: githubHeaders(token),
      body: JSON.stringify({ query, variables: { owner, name, after } }),
    })
    if (!res.ok) throw new Error(`GitHub GraphQL returned ${res.status}: ${await res.text()}`)
    const body = (await res.json()) as {
      errors?: unknown
      data?: { repository?: { refs: { pageInfo: { hasNextPage: boolean; endCursor: string | null }; nodes: Array<{ name: string; target?: { committedDate?: string } }> } } }
    }
    const refs = body.data?.repository?.refs
    if (body.errors || !refs) throw new Error(`GitHub GraphQL: ${JSON.stringify(body.errors ?? body)}`)
    for (const node of refs.nodes) {
      out.push({ name: `${TRAIN_REF_PREFIX}${node.name}`, committedAt: node.target?.committedDate ? new Date(node.target.committedDate) : null })
    }
    if (!refs.pageInfo.hasNextPage) return out
    after = refs.pageInfo.endCursor
  }
}

/** One sweep: list, plan, delete what the plan names (one failure never
 *  stops the rest). → the refs it deleted. */
export async function sweepTrainRefs(opts: {
  list: () => Promise<TrainRefEntry[]>
  remove: (branch: string) => Promise<unknown>
  live: ReadonlySet<string>
  now: Date
  limit?: number
}): Promise<string[]> {
  const plan = planTrainRefSweep(await opts.list(), { now: opts.now, live: opts.live, ...(opts.limit !== undefined ? { limit: opts.limit } : {}) })
  const deleted: string[] = []
  for (const ref of plan.remove) {
    try {
      await opts.remove(ref.name)
      deleted.push(ref.name)
    } catch (error) {
      console.error(`[merge-train] sweeping ${ref.name} failed`, error)
    }
  }
  return deleted
}

/** At most one sweep per key every `everyMs`. */
export const BRIDGE_SWEEP_EVERY_MS = 3_600_000
const lastSweep = new Map<string, number>()

export function sweepDue(key: string, now: Date, everyMs: number = BRIDGE_SWEEP_EVERY_MS): boolean {
  const last = lastSweep.get(key)
  if (last !== undefined && now.getTime() - last < everyMs) return false
  lastSweep.set(key, now.getTime())
  return true
}

export function resetSweepsForTests(): void {
  lastSweep.clear()
}

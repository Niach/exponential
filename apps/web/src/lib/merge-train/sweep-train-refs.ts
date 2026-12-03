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

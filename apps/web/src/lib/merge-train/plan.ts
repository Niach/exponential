// EXP-1709 (merge-train.json): the worker's pure half on top of the
// contract's reference (`@exp/domain-contract/merge-train`): units from the
// repo's live PRs, the opener-subtree readiness input, and the run sequence
// a verdict leads to (bisect by units, or #EXP-2787 the rest before the
// suspects, in order on the base as it is then). `trainRun` in the contract is the oracle the
// tests replay this sequence against.
import { subtreeHolders, type HolderSession, type TrainVerdict } from "@exp/domain-contract/merge-train"

export interface PlanPr {
  id: string
  number: number
  basePullRequestId: string | null
  createdAt: Date
}

/** The repo's live PRs as units: a lone PR, or a whole stack (every PR
 *  reachable through `base_pull_request_id` from a bottom whose base is not
 *  a live PR), parents before children, ties oldest first. */
export function buildUnits<T extends PlanPr>(prs: readonly T[]): T[][] {
  const byId = new Map(prs.map((pr) => [pr.id, pr]))
  const children = new Map<string, T[]>()
  const bottoms: T[] = []
  for (const pr of prs) {
    const parent = pr.basePullRequestId ? byId.get(pr.basePullRequestId) : undefined
    if (parent) children.set(parent.id, [...(children.get(parent.id) ?? []), pr])
    else bottoms.push(pr)
  }
  const byAge = (a: T, b: T) => a.createdAt.getTime() - b.createdAt.getTime() || a.number - b.number
  const units: T[][] = []
  const placed = new Set<string>()
  for (const bottom of [...bottoms].sort(byAge)) {
    const unit: T[] = []
    let frontier = [bottom]
    while (frontier.length > 0) {
      const next: T[] = []
      for (const pr of [...frontier].sort(byAge)) {
        if (placed.has(pr.id)) continue
        placed.add(pr.id)
        unit.push(pr)
        next.push(...(children.get(pr.id) ?? []))
      }
      frontier = next
    }
    units.push(unit)
  }
  // A cycle (never written): each leftover PR alone.
  for (const pr of [...prs].sort(byAge)) if (!placed.has(pr.id)) units.push([pr])
  return units
}

export interface PlanSession extends HolderSession {}

/** merge-train.json READINESS: nothing of the opener's subtree holds the PR
 *  (`subtreeHolders`). No opener (a PR opened outside a session) or an
 *  opener that is gone = idle. */
export function subtreeIdle(
  openerId: string | null,
  head: string | null,
  sessions: readonly PlanSession[],
  closeWatchers: readonly string[] = [],
  prBases: Readonly<Record<string, string>> = {}
): boolean {
  return subtreeWorking(openerId, head, sessions, closeWatchers, prBases).length === 0
}

/** #FEED-348: the sessions of the opener's subtree that hold its PR (the
 *  opener while it works, a working descendant feeding `head`; option C:
 *  `holders`), opener first, then by depth: what `session` waits on.
 *  #FEED-388: `closeWatchers` (waiting on this PR's close, e.g. parked by
 *  their own End) never hold it. #FEED-400: `prBases` (the repo's other
 *  live PRs, head → base): a descendant delivering through its own PR into
 *  a base that does not feed `head` never holds it. */
export function subtreeWorking<T extends PlanSession>(
  openerId: string | null,
  head: string | null,
  sessions: readonly T[],
  closeWatchers: readonly string[] = [],
  prBases: Readonly<Record<string, string>> = {}
): T[] {
  return subtreeHolders({ openerId, head, sessions, closeWatchers, prBases })
}

/** One run as the worker keeps it: units of PR keys (ids in the worker,
 *  numbers in the replay), `attempt` 1 = a follow-up run, 2 =
 *  one whose plan no longer joins (`JOINED`), `bisect` = a half
 *  or an isolation run (#EXP-2787),
 *  `pending` = the halves still to test after it. */
export interface PlanRun<K> {
  units: K[][]
  attempt: number
  bisect: boolean
  pending: K[][][]
}

export interface RunDecision<K> {
  land: K[][]
  conflicts: Array<{ unit: K[]; files: string[]; against?: `base` | `batch` }>
  failing: K[][]
  /** Back to the queue (an error, or nothing decided). */
  requeue: K[][]
  next: PlanRun<K> | null
}

/** #EXP-2377: the `attempt` of a plan that joined its pending halves once, or
 *  split on drift: it goes on half by half. Joining after every culprit
 *  would cost more runs than the halves when several are bad. */
const JOINED = 2

function popPending<K>(run: Pick<PlanRun<K>, `attempt` | `pending`>): PlanRun<K> | null {
  if (run.pending.length === 0) return null
  return { units: run.pending[0]!, attempt: Math.max(1, run.attempt), bisect: true, pending: run.pending.slice(1) }
}

/** #EXP-2377 (merge-train.json `bisect`): the split found its first culprit
 *  (a lone unit, red): what is still to test goes on as ONE run instead of
 *  half by half. Never an earlier composition: each red run before held the
 *  culprit. */
function joinPending<K>(run: PlanRun<K>): PlanRun<K> | null {
  if (run.attempt >= JOINED || run.pending.length < 2) return popPending(run)
  return { units: run.pending.flat(), attempt: JOINED, bisect: true, pending: [] }
}

/** What a settled verdict of `run` leads to. `unitOf` maps the verdict's
 *  PR-number units back to the run's units. A pending verdict decides
 *  nothing (null). #EXP-2787: a red run never runs its units as the same
 *  composition again (its same-head retry, `pipeline.retry`, came before);
 *  `suspects` (`trainSuspects`, mapped to the run's units) = the units its
 *  red checks point at: some but not all of them = the rest run first, then
 *  the suspects; else it bisects. #EXP-2377: a lone unit's red (not drift)
 *  names the first culprit: every pending half joins one next run, once. */
export function decideRun<K>(
  run: PlanRun<K>,
  verdict: Pick<TrainVerdict, `state` | `composed` | `conflicts`>,
  unitOf: (numbers: number[]) => K[] | null,
  /** #EXP-2580 (merge-train.json `pipeline.drift`): red on drift alone. */
  drift = false,
  suspects: readonly K[][] | null = null
): RunDecision<K> | null {
  const empty: RunDecision<K> = { land: [], conflicts: [], failing: [], requeue: [], next: null }
  if (verdict.state === `pending`) return null
  if (verdict.state === `error`) {
    return { ...empty, requeue: [...run.units, ...run.pending.flat()] }
  }
  const conflicts = verdict.conflicts.flatMap((c) => {
    const unit = unitOf(c.prs)
    return unit ? [{ unit, files: c.files, ...(c.against ? { against: c.against } : {}) }] : []
  })
  const composed = verdict.composed.flatMap((prs) => {
    const unit = unitOf(prs)
    return unit ? [unit] : []
  })
  if (verdict.state === `conflict`) return { ...empty, conflicts, next: popPending(run) }
  if (verdict.state === `green`) return { ...empty, land: composed, conflicts, next: popPending(run) }
  // red
  if (composed.length === 0) return { ...empty, conflicts, next: popPending(run) }
  // Drift is deterministic: no re-run; one unit per run, in queue order.
  if (drift && composed.length > 1) {
    return { ...empty, conflicts, next: { units: [composed[0]!], attempt: JOINED, bisect: true, pending: [...composed.slice(1).map((u) => [u]), ...run.pending] } }
  }
  if (drift) return { ...empty, conflicts, failing: composed, next: popPending(run) }
  if (composed.length === 1) return { ...empty, conflicts, failing: composed, next: joinPending(run) }
  const attempt = Math.max(1, run.attempt)
  const same = (a: readonly K[], b: readonly K[]) => a.length === b.length && a.every((key, i) => key === b[i])
  const suspect = suspects ? composed.filter((unit) => suspects.some((s) => same(s, unit))) : []
  if (suspect.length > 0 && suspect.length < composed.length) {
    const rest = composed.filter((unit) => !suspect.includes(unit))
    return { ...empty, conflicts, next: { units: rest, attempt, bisect: true, pending: [suspect, ...run.pending] } }
  }
  const half = Math.ceil(composed.length / 2)
  return {
    ...empty,
    conflicts,
    next: { units: composed.slice(0, half), attempt, bisect: true, pending: [composed.slice(half), ...run.pending] },
  }
}

/** The 1-based queue place per PR key: every member of a unit shares it. */
export function queuePositions<K>(queue: readonly K[][]): Map<K, number> {
  const positions = new Map<K, number>()
  queue.forEach((unit, i) => {
    for (const key of unit) positions.set(key, i + 1)
  })
  return positions
}

/** The clock of one repository pass. A caller's clock (the watchdog's
 *  tick) holds for the pass it started; a rerun (an edge marked the
 *  running pass dirty) is as much later as the loop has run. Pinned, it
 *  never moved: edges kept one loop going past 15:00 on 2026-12-15 and
 *  the 10-minute backoff from a 14:54 pipeline error never ran out, so no
 *  train composed. */
export function passClock(given: Date | undefined, loopStartedMs: number, wallMs: number): Date {
  return given ? new Date(given.getTime() + Math.max(0, wallMs - loopStartedMs)) : new Date(wallMs)
}

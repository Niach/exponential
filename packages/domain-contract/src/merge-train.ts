import contract from "../contract.json" with { type: "json" }
import fixture from "../fixtures-runtime/merge-train.json" with { type: "json" }
import { ciHeldText, type CiHeld } from "./pr-checks"

// EXP-1707 (fixtures/merge-train.json, epic #EXP-1704): the merge train's
// pure half. Readiness, the per-PR state machine, batching + bisect, the
// generated-file resolver policy, the `pr_merge` texts and their routing,
// the Needs you row, the status pill and the `…` menu. The server worker
// (#EXP-1709) and the train pipeline (#EXP-1708) apply it; the clients
// (#EXP-1710) replay the UI cases ×4.

/** contract prMergeState (the replay test pins the two lists together). */
export type PrMergeState = `draft` | `checks` | `queued` | `testing` | `merged` | `conflict` | `failing` | `held`
/** contract teamMergeMode. */
export type TeamMergeMode = `auto` | `approval`
export const PR_MERGE_STATES: readonly string[] = contract.prMergeState.values
export const TEAM_MERGE_MODES: readonly string[] = contract.teamMergeMode.values
export type HoldReason = `person` | `bounces` | `timeout` | `no_checks` | `conflict`
export type MergeOutcome = `merged` | `conflict` | `failing` | `held`

export const MERGE_TRAIN_LIMITS = fixture.limits
export const MERGE_TRAIN_COPY = fixture.copy
export const MERGE_TRAIN_TEST_IDS = fixture.testIds
export const MERGE_NOW_PROMPT = fixture.mergeNowPrompt

const HOUR = 3_600_000

// ── READINESS ──────────────────────────────────────────────────────────────

/** `forge` (#FEED-314): never readiness's; the worker's, on a queued PR the
 *  forge refused to land. */
export type MergeWait = `draft` | `failing` | `checks` | `session` | `pictures` | `approval` | `stack` | `forge`

export interface ReadinessInput {
  draft: boolean
  /** contract prChecksState of the PR's own head. */
  checksState: string | null
  /** Nothing of the opener's subtree holds it (`subtreeHolders`). */
  subtreeIdle: boolean
  mode: TeamMergeMode
  /** A person pressed Needs approval (approval mode only). */
  approved: boolean
  /** #FEED-307: its base is a live PR's branch. */
  stacked?: boolean
  /** #FEED-307: its stack was asked for (`stack: true`). */
  withStack?: boolean
  /** #EXP-2631: the UI platforms its diff touches without a result picture. */
  missingPictures?: readonly string[]
}

/** What a PR still waits for, first blocker wins; null = ready. */
export function mergeWait(input: ReadinessInput): MergeWait | null {
  if (input.draft) return `draft`
  if (input.checksState === `failure`) return `failing`
  if (input.checksState === `pending`) return `checks`
  if (!input.subtreeIdle) return `session`
  if ((input.missingPictures?.length ?? 0) > 0) return `pictures`
  if (input.mode === `approval` && !input.approved) return `approval`
  if (input.stacked && !input.withStack) return `stack`
  return null
}

export interface HolderSession {
  id: string
  parentId: string | null
  status: string
  busy: boolean
  branch: string | null
  /** #FEED-348: the branch its device cut the worktree from; null = not
   *  recorded (queued, or a client below the floor). */
  baseBranch: string | null
}

/** merge-train.json `holders` (#FEED-348 option C): the sessions of the
 *  opener's subtree that hold a PR whose head is `head` at `session`,
 *  opener first, then by depth. A descendant holds only when it works and
 *  feeds the head (its recorded base or its own branch is a feeding
 *  branch); an unrecorded base holds and feeds, as before. #FEED-388: a
 *  session waiting on this PR's close (`closeWatchers`: its own End parked
 *  it, #EXP-2581, or it waits on `pr:N:closed`) waits for the merge, so it
 *  never holds it, busy or queued. */
export function subtreeHolders<T extends HolderSession>(input: {
  openerId: string | null
  head: string | null
  sessions: readonly T[]
  /** #FEED-388: the sessions with a `pr_closed` watch on this PR. */
  closeWatchers?: readonly string[]
}): T[] {
  const { openerId, head, sessions } = input
  const waitsForMerge = new Set(input.closeWatchers ?? [])
  if (!openerId) return []
  const opener = sessions.find((s) => s.id === openerId)
  if (!opener) return []
  const kids = new Map<string, T[]>()
  for (const s of sessions) if (s.parentId) kids.set(s.parentId, [...(kids.get(s.parentId) ?? []), s])
  const order: T[] = []
  const seen = new Set<string>()
  let frontier = [opener]
  while (frontier.length > 0) {
    const next: T[] = []
    for (const s of frontier) {
      if (seen.has(s.id)) continue
      seen.add(s.id)
      order.push(s)
      next.push(...(kids.get(s.id) ?? []))
    }
    frontier = next
  }
  const descendants = order.slice(1)
  const feeding = new Set<string>(head ? [head] : [])
  let grew = true
  while (grew) {
    grew = false
    for (const s of descendants) {
      if (!s.branch || feeding.has(s.branch)) continue
      if (s.baseBranch === null || feeding.has(s.baseBranch)) {
        feeding.add(s.branch)
        grew = true
      }
    }
  }
  const works = (s: T) => s.status === `queued` || (s.status !== `ended` && s.busy)
  const feeds = (s: T) =>
    head === null ||
    s.baseBranch === null ||
    feeding.has(s.baseBranch) ||
    (s.branch !== null && feeding.has(s.branch))
  return order.filter((s) => works(s) && !waitsForMerge.has(s.id) && (s === opener || feeds(s)))
}

/** The pre-train state a readiness verdict maps to. */
export function preTrainState(wait: MergeWait | null): PrMergeState {
  if (wait === null) return `queued`
  if (wait === `draft`) return `draft`
  if (wait === `failing`) return `failing`
  return `checks`
}

/** #FEED-307 (merge-train.json `baseChecks`): the check rows that say
 *  something about the PR's base as it is now. After a base change a
 *  REQUIRED check counts only when its run started after it; `reported` =
 *  CI ran since (false = a head without CI). */
export function baseChecks<T extends { name: string; startedAt: string | null }>(input: {
  required: Iterable<string>
  baseChangedAt: string | null
  checks: readonly T[]
}): { counted: T[]; reported: boolean } {
  const names = new Set(input.required)
  if (input.baseChangedAt === null || names.size === 0) {
    return { counted: [...input.checks], reported: input.checks.length > 0 }
  }
  const changed = Date.parse(input.baseChangedAt)
  const fresh = (check: T) => check.startedAt !== null && Date.parse(check.startedAt) >= changed
  return {
    counted: input.checks.filter((check) => !names.has(check.name) || fresh(check)),
    reported: input.checks.some(fresh),
  }
}

// ── THE STATE MACHINE ──────────────────────────────────────────────────────

export interface MergePr {
  state: PrMergeState
  /** Train bounces (conflict or failing found by the train). */
  attempts: number
  /** When the PR first entered `queued` (the 24 h clock), ISO or null. */
  queuedSince: string | null
  holdReason: HoldReason | null
  /** An owner's Merge now: next, alone, untested. */
  mergeNow: boolean
}

export type MergeEvent =
  | { type: `readiness`; wait: MergeWait | null; at: string }
  | { type: `push` }
  | { type: `train_start` }
  | { type: `train_landed` }
  | { type: `train_requeued` }
  | { type: `train_unlanded` }
  | { type: `train_conflict` }
  | { type: `train_failing` }
  | { type: `tick`; now: string }
  | { type: `hold` }
  | { type: `resume` }
  | { type: `merge_now`; at: string }
  | { type: `forge_hold`; reason: `no_checks` | `conflict` }
  | { type: `checks_appeared` }
  | { type: `landed_earlier` }

export interface MergeStepResult {
  pr: MergePr
  /** The `pr_merge` outcome to post, or null. */
  post: MergeOutcome | null
}

const FROZEN: ReadonlySet<PrMergeState> = new Set([`testing`, `merged`, `held`])
/** The holds a new head answers (its agent is back; CI can run again). */
const PUSH_REVIVES: ReadonlySet<HoldReason | null> = new Set<HoldReason | null>([`bounces`, `no_checks`, `conflict`])

function bounce(pr: MergePr, outcome: `conflict` | `failing`): MergeStepResult {
  const attempts = pr.attempts + 1
  if (attempts >= MERGE_TRAIN_LIMITS.bounces) {
    return { pr: { ...pr, state: `held`, attempts, holdReason: `bounces`, mergeNow: false }, post: `held` }
  }
  return { pr: { ...pr, state: outcome, attempts, mergeNow: false }, post: outcome }
}

/** One edge of a PR's merge state. Pure: the worker persists `pr` and
 *  posts `post`. */
export function mergeStep(pr: MergePr, event: MergeEvent): MergeStepResult {
  const same = { pr, post: null }
  if (pr.state === `merged`) return same
  switch (event.type) {
    case `readiness`: {
      if (FROZEN.has(pr.state)) return same
      // #FEED-221: the opener's work gates the entry only: a queued PR keeps
      // its place through a wake (a push still pulls it out).
      if (pr.state === `queued` && event.wait === `session`) return same
      // A Merge now waits for nothing but a non-draft head.
      if (pr.mergeNow && event.wait !== `draft`) return { pr: { ...pr, state: `queued` }, post: null }
      const state = preTrainState(event.wait)
      const queuedSince = state === `queued` ? (pr.queuedSince ?? event.at) : pr.queuedSince
      return { pr: { ...pr, state, queuedSince }, post: null }
    }
    case `push`:
      // #EXP-1711 (Danny 2026-11-08): a new head resets the bounces; it
      // revives a bounces hold (the agent is back), never a person's or the
      // 24 h one, and the clock keeps running from the first queue.
      if (pr.state === `held` && !PUSH_REVIVES.has(pr.holdReason)) return same
      return { pr: { ...pr, state: `checks`, attempts: 0, holdReason: null }, post: null }
    case `train_start`:
      return pr.state === `queued` ? { pr: { ...pr, state: `testing` }, post: null } : same
    case `train_landed`:
      return pr.state === `testing`
        ? { pr: { ...pr, state: `merged`, mergeNow: false }, post: `merged` }
        : same
    case `train_requeued`:
      return pr.state === `testing` ? { pr: { ...pr, state: `queued` }, post: null } : same
    case `train_unlanded`: {
      // #FEED-212: a landing the forge never confirmed: back to the queue
      // (never closed, never merged), the attempt counted; the limit holds.
      if (pr.state !== `testing`) return same
      const attempts = pr.attempts + 1
      if (attempts >= MERGE_TRAIN_LIMITS.bounces) {
        return { pr: { ...pr, state: `held`, attempts, holdReason: `bounces`, mergeNow: false }, post: `held` }
      }
      return { pr: { ...pr, state: `queued`, attempts }, post: null }
    }
    case `train_conflict`:
      return pr.state === `testing` ? bounce(pr, `conflict`) : same
    case `train_failing`:
      return pr.state === `testing` ? bounce(pr, `failing`) : same
    case `tick`: {
      if (pr.state === `held` || pr.state === `testing` || pr.state === `draft`) return same
      if (pr.queuedSince === null || pr.mergeNow) return same
      const age = Date.parse(event.now) - Date.parse(pr.queuedSince)
      if (age < MERGE_TRAIN_LIMITS.hours * HOUR) return same
      return { pr: { ...pr, state: `held`, holdReason: `timeout` }, post: `held` }
    }
    case `hold`:
      if (pr.state === `draft` || pr.state === `held`) return same
      return { pr: { ...pr, state: `held`, holdReason: `person`, mergeNow: false }, post: `held` }
    case `resume`:
      if (pr.state !== `held`) return same
      return {
        pr: { ...pr, state: `checks`, attempts: 0, queuedSince: null, holdReason: null },
        post: null,
      }
    case `merge_now`:
      if (pr.state === `draft`) return same
      return {
        // #FEED-233: a fresh clock, or its first bounce (which clears
        // mergeNow) is re-held for `timeout` by the same pass's tick.
        pr: { ...pr, state: pr.state === `testing` ? `testing` : `queued`, holdReason: null, mergeNow: true, queuedSince: event.at },
        post: null,
      }
    case `forge_hold`:
      if (FROZEN.has(pr.state) || pr.state === `draft` || pr.mergeNow) return same
      return { pr: { ...pr, state: `held`, holdReason: event.reason, mergeNow: false }, post: `held` }
    case `landed_earlier`:
      // #FEED-222: an earlier unconfirmed run already put its head on the base.
      return { pr: { ...pr, state: `merged`, holdReason: null, mergeNow: false }, post: `merged` }
    case `checks_appeared`:
      if (pr.state !== `held` || (pr.holdReason !== `no_checks` && pr.holdReason !== `conflict`)) return same
      return { pr: { ...pr, state: `checks`, holdReason: null }, post: null }
  }
}

/** #FEED-221 (merge-train.json `noChecks`): how long a head may show no
 *  check runs before it is held (a push's runs appear within seconds). */
export const NO_CHECKS_GRACE_MS = 5 * 60_000

/** A live PR with NO check rows at its head, where the base names required
 *  checks (`expected`): null = not this rule's (a repo without CI lands
 *  untested); `wait` = its runs may still appear; else the hold reason.
 *  #FEED-282: a base naming none still waits out the grace when the repo
 *  reports CI on its PRs (`ciSeen`): a PR opened seconds ago has no runs
 *  YET; past the grace it lands as before (never held: a paths filter may
 *  run nothing). #EXP-2090: a repo whose CI is new has no such PR, so the
 *  forge's check runs at this very head (`headRuns`) count the same. */
export function noChecksVerdict(input: {
  expected: boolean
  /** The repo's other PRs report check runs (it has CI). */
  ciSeen?: boolean
  /** The forge shows check runs at this head (no row of them arrived yet). */
  headRuns?: boolean
  /** The forge's mergeability (false = conflicts), null = not computed. */
  mergeable: boolean | null
  /** Since the forge last updated the PR. */
  ageMs: number
}): `wait` | `no_checks` | `conflict` | null {
  if (!input.expected) return (input.ciSeen === true || input.headRuns === true) && input.ageMs < NO_CHECKS_GRACE_MS ? `wait` : null
  if (input.mergeable === false) return `conflict`
  return input.ageMs >= NO_CHECKS_GRACE_MS ? `no_checks` : `wait`
}

/** #FEED-212 (merge-train.json `landing`): a landing is confirmed only when
 *  the base moved off its old sha to a commit that holds the landed one
 *  (`contains` = the forge's read of the base AFTER the push: it points at
 *  or contains `landed`; null = unreadable). Anything else = unlanded. */
export function landingConfirmed(input: { from: string | null; landed: string | null; contains: boolean | null }): boolean {
  return input.landed !== null && input.landed !== input.from && input.contains === true
}

// ── BATCHING + BISECT ──────────────────────────────────────────────────────

export interface TrainMember {
  number: number
  ready: boolean
  readyAt: string | null
  /** The member it is based on (a tree-shaped stack); none = the one before. */
  parent?: number
}

export interface TrainUnit {
  /** A lone PR, or a stack bottom first. */
  members: TrainMember[]
  mergeNow?: boolean
}

function unitReadyAt(unit: TrainUnit): string {
  return unit.members.reduce((latest, m) => ((m.readyAt ?? ``) > latest ? (m.readyAt ?? ``) : latest), ``)
}

/** #EXP-1711: a stack's READY PREFIX: every ready member whose parent
 *  (`parent`; none = the member before it) is in the prefix too. A lone PR
 *  is its own prefix when ready. Members keep their bottom-first order. */
export function readyPrefix(unit: TrainUnit): TrainUnit {
  const numbers = new Set(unit.members.map((m) => m.number))
  const inPrefix = new Set<number>()
  const members: TrainMember[] = []
  unit.members.forEach((m, i) => {
    const parent = m.parent ?? (i > 0 ? unit.members[i - 1]!.number : undefined)
    const rooted = parent === undefined || !numbers.has(parent) || inPrefix.has(parent)
    if (m.ready && rooted) {
      inPrefix.add(m.number)
      members.push(m)
    }
  })
  return { ...unit, members }
}

/** The queue in train order: a unit's eligible part is its ready prefix
 *  (none = not eligible); Merge now units first; then by when the prefix
 *  became ready (its latest member), ties by the lowest PR number. */
export function trainQueue(units: readonly TrainUnit[]): TrainUnit[] {
  return units
    .map(readyPrefix)
    .filter((unit) => unit.members.length > 0)
    .map((unit) => ({ unit, at: unitReadyAt(unit), first: Math.min(...unit.members.map((m) => m.number)) }))
    .sort((a, b) => {
      const now = Number(Boolean(b.unit.mergeNow)) - Number(Boolean(a.unit.mergeNow))
      if (now !== 0) return now
      if (a.at !== b.at) return a.at < b.at ? -1 : 1
      return a.first - b.first
    })
    .map(({ unit }) => unit)
}

/** The next batch, as PR numbers per unit: whole units in queue order while
 *  the PR count stays within `batchMax`; a unit never splits (an oversized
 *  one rides alone); the first unit that does not fit ends the batch (no
 *  skipping ahead); a Merge now unit always rides alone. */
export function composeBatch(units: readonly TrainUnit[], batchMax: number = MERGE_TRAIN_LIMITS.batchMax): number[][] {
  // #EXP-1711: an instance may cap batches lower (never above the limit).
  const cap = Math.max(1, Math.min(MERGE_TRAIN_LIMITS.batchMax, Math.floor(batchMax) || MERGE_TRAIN_LIMITS.batchMax))
  const queue = trainQueue(units)
  const batch: number[][] = []
  let size = 0
  for (const unit of queue) {
    const prs = unit.members.map((m) => m.number)
    if (unit.mergeNow) return batch.length === 0 ? [prs] : batch
    if (batch.length > 0 && size + prs.length > cap) break
    batch.push(prs)
    size += prs.length
    if (size >= cap) break
  }
  return batch
}

export interface TrainRunResult {
  /** Every CI run, as the PR numbers it tested, in order. */
  runs: number[][]
  landed: number[]
  failing: number[]
}

/** One batch through the train against a red oracle: a run is red when it
 *  contains a culprit, or while `flaky` runs are left (a flake). A red batch
 *  is re-run ONCE; still red = bisect by units (left = the first
 *  ceil(n/2) units): each half is tested on the base as it is then (a
 *  landed left half moves it); a green half lands; a red half of one unit
 *  is failing (no re-run); a red half of more units bisects again. A batch
 *  of ONE unit red twice = failing. Units of a half land together.
 *  #EXP-2580: a red on drift alone (`pipeline.drift`) is never re-run: its
 *  units run one per run in queue order, a lone one is failing at once. */
export function trainRun(input: {
  batch: number[][]
  culprits: number[]
  flaky?: number
  /** #EXP-2580 (`pipeline.drift`): [a, b] = b is red on drift with a: in
   *  one run with a, or after a landed (`landedBefore`: landed earlier). */
  drift?: number[]
  landedBefore?: number[]
}): TrainRunResult {
  const runs: number[][] = []
  const landed: number[] = []
  const failing: number[] = []
  let flaky = input.flaky ?? 0
  const culprits = new Set(input.culprits)
  const [early, late] = input.drift ?? []
  const before = new Set(input.landedBefore ?? [])
  const run = (units: number[][]): `green` | `red` | `drift` => {
    const prs = units.flat()
    runs.push(prs)
    if (flaky > 0) {
      flaky -= 1
      return `red`
    }
    if (prs.some((n) => culprits.has(n))) return `red`
    const drifted = late !== undefined && prs.includes(late) && (prs.includes(early!) || landed.includes(early!) || before.has(early!))
    return drifted ? `drift` : `green`
  }
  // Drift: one unit per run, in queue order; red alone = failing.
  const singly = (units: number[][]): void => {
    for (const unit of units) (run([unit]) === `green` ? landed : failing).push(...unit)
  }
  const resolve = (units: number[][]): void => {
    const verdict = run(units)
    if (verdict === `green`) {
      landed.push(...units.flat())
      return
    }
    if (units.length === 1) {
      failing.push(...units[0])
      return
    }
    if (verdict === `drift`) return singly(units)
    split(units)
  }
  const split = (units: number[][]): void => {
    const half = Math.ceil(units.length / 2)
    resolve(units.slice(0, half))
    resolve(units.slice(half))
  }
  if (input.batch.length === 0) return { runs, landed, failing }
  const first = run(input.batch)
  if (first === `green`) {
    landed.push(...input.batch.flat())
  } else if (first === `drift`) {
    if (input.batch.length === 1) failing.push(...input.batch[0])
    else singly(input.batch)
  } else if (run(input.batch) === `green`) {
    landed.push(...input.batch.flat())
  } else if (input.batch.length === 1) {
    failing.push(...input.batch[0])
  } else {
    split(input.batch)
  }
  return { runs, landed, failing }
}

// ── RESOLVER POLICY (generated files) ──────────────────────────────────────

export type ResolveStrategy = `prepend-union` | `renumber` | `regenerate` | `json-union` | `json-sum` | `take-later`

export interface ResolveRule {
  name: string
  paths: string[]
  strategy: ResolveStrategy
  command?: string
  /** #EXP-2580: what the command derives its paths from (a regenerate or
   *  renumber rule's lockfiles, manifests, sources): touching one counts
   *  as touching the rule (`staleRules`). */
  inputs?: string[]
}

export type ResolveVerdict =
  | { ok: true; steps: Array<{ name: string; strategy: ResolveStrategy; paths: string[]; command: string | null }> }
  | { ok: false; files: string[] }

/** A repo glob: `**` = any run of path segments (incl. none), `*` = within
 *  one segment, `?` = one character; anchored at the repo root. */
export function globMatch(glob: string, path: string): boolean {
  let re = ``
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i]
    if (c === `*` && glob[i + 1] === `*`) {
      if (glob[i + 2] === `/`) {
        re += `(?:.*/)?`
        i += 2
      } else {
        re += `.*`
        i += 1
      }
    } else if (c === `*`) re += `[^/]*`
    else if (c === `?`) re += `[^/]`
    else re += c.replace(/[.+^${}()|[\]\\]/g, `\\$&`)
  }
  return new RegExp(`^${re}$`).test(path)
}

/** #EXP-2580 (`staleRules`): the regenerate/renumber rules BOTH the train
 *  (`ours`) and the unit (`theirs`) touched since their merge base, in
 *  policy order: a side touches a rule by changing a path the rule claims
 *  (first rule wins) or one of its `inputs`. Each output is stale on the
 *  composed tree even when git merged everything cleanly. */
export function staleRules(policy: readonly ResolveRule[], ours: readonly string[], theirs: readonly string[]): string[] {
  const claim = (path: string) => policy.find((rule) => rule.paths.some((glob) => globMatch(glob, path)))
  const touches = (rule: ResolveRule, changes: readonly string[]) =>
    changes.some((path) => claim(path) === rule || (rule.inputs ?? []).some((glob) => globMatch(glob, path)))
  return policy
    .filter((rule) => (rule.strategy === `regenerate` || rule.strategy === `renumber`) && touches(rule, ours) && touches(rule, theirs))
    .map((rule) => rule.name)
}

/** The conflicted paths of one unit against the train under the repo's
 *  policy: every path matched (first rule wins) = resolved, one step per
 *  rule in policy order with its paths in input order; ANY unmatched path
 *  = `conflict`, naming only the unmatched files (the unit bounces).
 *  `rules` (#EXP-2580, `staleRules`) run too, with no path of their own. */
export function resolveConflicts(paths: readonly string[], policy: readonly ResolveRule[], rules: readonly string[] = []): ResolveVerdict {
  const unmatched: string[] = []
  const byRule = new Map<number, string[]>()
  for (const path of paths) {
    const index = policy.findIndex((rule) => rule.paths.some((glob) => globMatch(glob, path)))
    if (index < 0) unmatched.push(path)
    else byRule.set(index, [...(byRule.get(index) ?? []), path])
  }
  if (unmatched.length > 0) return { ok: false, files: unmatched }
  return {
    ok: true,
    steps: policy.flatMap((rule, index) =>
      byRule.has(index) || rules.includes(rule.name)
        ? [{ name: rule.name, strategy: rule.strategy, paths: byRule.get(index) ?? [], command: rule.command ?? null }]
        : []
    ),
  }
}

// ── THE TRAIN PIPELINE (#EXP-1708, `pipeline`) ─────────────────────────────

/** The repo's `.exponential/merge-train.json`. */
export interface TrainRepoConfig {
  /** Runs once before the first resolver command (installs the tools). */
  setup?: string
  /** What the pipeline starts on the composed ref with input `base_sha`
   *  (GitHub: workflow file names). Empty = no CI. */
  ci?: { workflows: string[] }
  generated: Array<ResolveRule & { verify?: string[] }>
  /** #LOGS-2 (`repoPolicy.lockfiles`): a Merge now runs CI when a lock the
   *  unit touches composes to a blob other than its head's, or a manifest
   *  it changed sits under a paired lock (`lock` = the file name, in the
   *  manifest's dir or an ancestor) the train moved. */
  lockfiles?: { paths: string[]; manifests?: Array<{ paths: string[]; lock: string }> }
  /** #EXP-2580 (`pipeline.drift`): the checks comparing a committed output
   *  the compose cannot regenerate (rendered goldens); server-only. */
  drift?: TrainDriftPolicy
}

/** #EXP-2580 (`pipeline.drift`): one drift check: its check name, how a
 *  bounce names it, the paths that change what it compares, the command
 *  that re-records it. */
export interface TrainDriftCheck {
  check: string
  label: string
  paths: string[]
  command: string
}

export interface TrainDriftPolicy {
  /** Checks that only roll others up (a `gate` job): never a reason. */
  aggregates?: string[]
  checks: TrainDriftCheck[]
}

export const TRAIN_PIPELINE_CHECK = fixture.pipeline.check
export const trainRef = (trainId: string): string => fixture.pipeline.ref.replace(`<train_id>`, trainId)

export interface TrainPipelinePr {
  number: number
  head_sha: string
  /** The final squash title; committed once as `{title} (#{number})`. */
  title: string
  /** `Name <email>`. */
  author?: string
}

export interface TrainPipelineUnit {
  prs: TrainPipelinePr[]
  /** A commit whose REQUIRED checks were seen green (a lone unit only). */
  tested_sha?: string
}

/** The dispatch inputs; `units` travels JSON-encoded (`JSON.stringify`). */
export interface TrainPipelineInputs {
  train_id: string
  base: string
  base_sha: string
  mode: `test` | `untested`
  units: string
}

export type TrainChecksMode = `dispatched` | `proven` | `skipped` | `none`

export interface TrainUnitOutcome {
  prs: number[]
  outcome: `composed` | `conflict`
  files: string[]
  /** The resolver rule names applied to this unit. */
  resolved: string[]
  /** #EXP-1711, a conflict only: `batch` = it composes clean on the base
   *  alone, so only an earlier unit of this batch (not landed) is in the
   *  way: no bounce. Absent = `base`. */
  against?: `base` | `batch`
  /** #LOGS-2, composed only: the lockfiles that drifted from the unit's
   *  head (`repoPolicy.lockfiles`). Absent = none. */
  drifted?: string[]
}

/** The `exp-train` result's JSON. */
export interface TrainPipelineOutcome {
  train: string
  base_sha: string
  head: string | null
  checks: TrainChecksMode
  units: TrainUnitOutcome[]
  error: string | null
}

export interface TrainCheck {
  name: string
  status: `queued` | `in_progress` | `completed`
  conclusion: string | null
}

export interface TrainVerdict {
  state: `pending` | `green` | `red` | `conflict` | `error`
  head: string | null
  /** The units that ride (green: land; red: re-run, then bisect). */
  composed: number[][]
  /** The units that bounce, whatever the state. */
  conflicts: Array<{ prs: number[]; files: string[]; against?: `base` | `batch` }>
}

const PASSING = new Set([`success`, `neutral`, `skipped`])

/** COMPOSE's CI mode (`pipeline.checksModes`). A Merge now is untested
 *  only when nothing was resolved, no lockfile drifted from its unit's head
 *  and no PR is behind the base: any of them = the tree is one nobody
 *  tested, so CI runs (#LOGS-2; behind: #2590 onto #2597, 2026-11-10). */
export function trainChecksMode(input: {
  mode: `test` | `untested`
  composed: boolean
  /** Any composed unit's `resolved` non-empty. */
  resolved: boolean
  /** Any composed unit's `drifted` non-empty (`repoPolicy.lockfiles`). */
  drifted: boolean
  /** A lone unit whose composed tree is its tested_sha's. */
  proven: boolean
  /** Any composed PR whose head does not contain base_sha: its own checks
   *  ran on an older base. */
  behind: boolean
  workflows: readonly string[]
}): TrainChecksMode {
  if (!input.composed) return `none`
  if (input.mode === `untested` && !input.resolved && !input.drifted && !input.behind) return `skipped`
  if (input.proven) return `proven`
  return input.workflows.length > 0 ? `dispatched` : `none`
}


/** The pipeline's result + the forge's checks at its head (oldest first:
 *  the newest per name wins) + the base branch's required check names. */
export function trainVerdict(input: {
  outcome: TrainPipelineOutcome | null
  checks: readonly TrainCheck[]
  required: readonly string[]
}): TrainVerdict {
  const o = input.outcome
  if (!o) return { state: `pending`, head: null, composed: [], conflicts: [] }
  const composed = o.units.filter((u) => u.outcome === `composed`).map((u) => u.prs)
  const conflicts = o.units
    .filter((u) => u.outcome === `conflict`)
    .map((u) => ({ prs: u.prs, files: u.files, ...(u.against ? { against: u.against } : {}) }))
  const base = { head: o.head, composed, conflicts }
  if (o.error) return { state: `error`, head: o.head, composed: [], conflicts: [] }
  if (composed.length === 0) return { state: `conflict`, ...base }
  if (o.checks !== `dispatched`) return { state: `green`, ...base }
  const latest = new Map<string, TrainCheck>()
  for (const c of input.checks) latest.set(c.name, c)
  // #FEED-340: a dispatched run IS the test of the composed tree. No
  // required names (an unprotected base, an eCode repo whose CI settings
  // name none) = every check at the head gates but the pipeline's own
  // result, and nothing reported yet = pending, never "lands untested"
  // (erechner #4 landed with its train run's `test` red, `desktop` queued).
  const gates = input.required.length > 0 ? input.required : [...latest.keys()].filter((name) => name !== TRAIN_PIPELINE_CHECK)
  if (gates.length === 0) return { state: `pending`, ...base }
  let pending = false
  for (const name of gates) {
    const c = latest.get(name)
    if (!c || c.status !== `completed`) pending = true
    else if (!PASSING.has(c.conclusion ?? ``)) return { state: `red`, ...base }
  }
  return { state: pending ? `pending` : `green`, ...base }
}

/** #EXP-2580 (`pipeline.retry`): how long after a same-head retry a red
 *  verdict still waits for the forge to report the new attempt. */
export const TRAIN_RETRY_SETTLE_MS: number = fixture.pipeline.retry.settleMs

/** #EXP-2580 (`pipeline.retry`): a red dispatched run retries its failed
 *  jobs once on the same head; right after, red waits; else decide. */
export function trainRetry(input: {
  verdict: TrainVerdict[`state`]
  checks: TrainChecksMode
  /** When the run retried (ms), null = not yet. */
  retriedAt: number | null
  now: number
  /** #EXP-2580 (`pipeline.drift`): red on drift alone (`trainDriftRed`). */
  drift?: boolean
}): `retry` | `wait` | `decide` {
  if (input.verdict !== `red` || input.checks !== `dispatched` || input.drift) return `decide`
  if (input.retriedAt === null) return `retry`
  return input.now - input.retriedAt < TRAIN_RETRY_SETTLE_MS ? `wait` : `decide`
}

/** #EXP-2580 (`pipeline.drift`): a red run's failing check names (every
 *  completed check at the head, newest per name, not passing) → the drift
 *  checks they are when every one but the aggregates and the pipeline's own
 *  result is one; null = a real red (or no policy). */
export function trainDriftRed(failing: readonly string[], policy: TrainDriftPolicy | null | undefined): TrainDriftCheck[] | null {
  if (!policy) return null
  const skip = new Set([...(policy.aggregates ?? []), TRAIN_PIPELINE_CHECK])
  const named = [...new Set(failing)].filter((name) => !skip.has(name))
  if (named.length === 0) return null
  const checks = named.map((name) => policy.checks.find((c) => c.check === name))
  return checks.every((c) => c !== undefined) ? (checks as TrainDriftCheck[]) : null
}

/** #EXP-2580 (`pipeline.drift.culprits`): the landed PRs (landing order)
 *  that changed a path of any of these drift checks. */
export function driftCulprits(drift: readonly TrainDriftCheck[], landed: ReadonlyArray<{ number: number; files: readonly string[] }>): number[] {
  const globs = drift.flatMap((c) => c.paths)
  return landed.filter((pr) => pr.files.some((path) => globs.some((glob) => globMatch(glob, path)))).map((pr) => pr.number)
}

/** #EXP-2580 (`pipeline.retry.flakes`): the checks that were red before the
 *  retry and pass now (the newest run per name): one flake each. */
export function passedOnRetry(failing: readonly string[], checks: readonly TrainCheck[]): string[] {
  const latest = new Map<string, TrainCheck>()
  for (const c of checks) latest.set(c.name, c)
  return failing.filter((name) => {
    const c = latest.get(name)
    return c?.status === `completed` && PASSING.has(c.conclusion ?? ``)
  })
}

/** #EXP-2595 (`pipeline.landGuard`): the landing invariant, the last read
 *  before a fast-forward: never land without a green run on the composed
 *  head. Null = it may land, else why not. */
export function landRefusal(input: {
  verdict: TrainVerdict[`state`]
  verdictHead: string | null
  head: string
  checks: TrainChecksMode
  mode: `test` | `untested`
  /** The worker proved the lone unit's head (its required checks green). */
  proven: boolean
}): string | null {
  if (input.verdict !== `green`) return `the run is ${input.verdict}, not green`
  if (input.verdictHead !== input.head) return `the verdict is for ${input.verdictHead ?? `no head`}, not ${input.head}`
  if (input.checks === `proven` && !input.proven) return `the pipeline said proven, nothing proves ${input.head}`
  if (input.checks === `skipped` && input.mode !== `untested`) return `a test run skipped CI`
  return null
}

// ── the GitHub mirror bridge (#EXP-2534, `pipeline.mirrorBridge`) ─────────

const GITHUB_REPO_URL = /^https:\/\/github\.com\/([A-Za-z0-9._-]+)\/([A-Za-z0-9._-]+?)(?:\.git)?\/?$/i

/** The GitHub repository a hosted repo mirrors to (`owner/name`), null = none. */
export function mirrorTarget(sync: { mode: string; url?: string | null }): string | null {
  if (sync.mode !== `mirror` || !sync.url) return null
  const m = GITHUB_REPO_URL.exec(sync.url.trim())
  return m ? `${m[1]}/${m[2]}` : null
}

/** A hosted train's GitHub half: the mirror target + the workflows of
 *  compose's `dispatch` that are GitHub's (all but our own pipeline file).
 *  Null = the train runs on our CI only. */
export function mirrorBridge(input: {
  sync: { mode: string; url?: string | null }
  dispatch: readonly string[]
  pipelineFile: string
}): { target: string; workflows: string[] } | null {
  const target = mirrorTarget(input.sync)
  const workflows = input.dispatch.filter((w) => w !== input.pipelineFile)
  return target && workflows.length > 0 ? { target, workflows } : null
}

/** A bridged run's required names: the hosted repo's, then the target's. */
export function bridgeRequired(own: readonly string[], target: readonly string[]): string[] {
  return [...new Set([...own, ...target])]
}

// ── pr_merge TEXTS ─────────────────────────────────────────────────────────

function list(items: readonly string[]): string {
  const shown = items.slice(0, 5).join(`, `)
  return items.length > 5 ? `${shown} +${items.length - 5}` : shown
}

function prs(numbers: readonly number[]): string {
  return numbers.map((n) => `#${n}`).join(`, `)
}

/** The merged line: the PR's session (no issues) and the Assistant's one
 *  line per landed batch (with its issues, deduplicated in PR order). */
export function mergedText(numbers: readonly number[], base: string, issues: readonly string[] = []): string {
  const unique = [...new Set(issues)]
  const tail = unique.length > 0 ? ` (issues: ${list(unique)})` : ``
  return `Merged ${prs(numbers)} into ${base}${tail}.`
}

/** #EXP-2385: the merged line of a PR that landed on a side branch: a base
 *  that is not one of the repo's development branches and that no live PR
 *  takes anywhere, so the change is not on `target` (the repo's branch). */
export function mergedSideText(numbers: readonly number[], base: string, target: string): string {
  return `Merged ${prs(numbers)} into ${base}. No open pull request takes ${base} to ${target}, so this change is not on ${target} yet: open one, or retarget your next PR to ${target}.`
}

export function conflictText(number: number, base: string, files: readonly string[], attempts: number): string {
  return `Auto-merge of #${number} hit a conflict with ${base} in ${list(files)}. Rebase onto ${base}, resolve and push: it re-queues by itself (bounce ${attempts} of ${MERGE_TRAIN_LIMITS.bounces}).`
}

export function failingText(
  number: number,
  failing: ReadonlyArray<{ name: string; detailsUrl?: string | null }>,
  attempts: number
): string {
  const named = list(failing.map((c) => (c.detailsUrl ? `${c.name} (${c.detailsUrl})` : c.name)))
  return `Auto-merge of #${number} failed in the merge train: ${named}. Fix and push: it re-queues by itself (bounce ${attempts} of ${MERGE_TRAIN_LIMITS.bounces}).`
}

/** #EXP-2580 (`pipeline.drift`, texts `drift`): a unit red on drift alone:
 *  what drifted, the landed PRs that change it, the re-record command. */
export function driftText(number: number, base: string, drift: readonly string[], command: string, culprits: readonly number[], attempts: number): string {
  const what = list(drift)
  const by =
    culprits.length === 0
      ? `drift with what landed on ${base} since this branch`
      : `drift with ${prs(culprits)}, which landed first and ${culprits.length === 1 ? `changes` : `change`} them`
  return `Auto-merge of #${number} failed in the merge train on ${what} only: ${by}. Merge ${base}, re-record them with \`${command}\` and push: it re-queues by itself (bounce ${attempts} of ${MERGE_TRAIN_LIMITS.bounces}).`
}

export function heldText(number: number, reason: HoldReason): string {
  if (reason === `person`) return `A person put #${number} on hold. It does not merge until they resume it.`
  if (reason === `no_checks`) return `Auto-merge of #${number} is held: no CI ran on its head. Push a commit to trigger it: it re-queues by itself.`
  if (reason === `conflict`) return `Auto-merge of #${number} is held: it conflicts with its base, so no CI ran. Rebase, resolve and push: it re-queues by itself.`
  const why =
    reason === `bounces`
      ? ` after ${MERGE_TRAIN_LIMITS.bounces} bounces`
      : `: not merged within ${MERGE_TRAIN_LIMITS.hours} hours`
  return `Auto-merge of #${number} stopped${why}. It waits for a person (Needs you); do not retry.`
}

/** #EXP-2631 (`texts` pictures): the waking line of a PR entering the
 *  `pictures` wait, naming the platforms and the call that releases it. */
export function picturesText(number: number, missing: readonly string[]): string {
  const labels = missing.map((platform) => `{label: '${platform}-<screen>'}`).join(`, `)
  return `Auto-merge of #${number} waits for pictures: it changes UI on ${missing.join(`, `)} and no result shows them. Capture each screen, then exponential_show {surface, pictures: [${labels}]} and run the returned curl: it queues by itself once every platform has one.`
}

/** #FEED-293: the PR's merged line for a Merge now: who forced it and the
 *  gated checks that were red when they did. */
export function mergedNowText(number: number, base: string, by: string, red: readonly string[]): string {
  const past = red.length > 0 ? `, past red checks: ${list(red)}` : ``
  return `Merged #${number} into ${base} by Merge now (${by})${past}.`
}

/** #FEED-293: what `pr merge {force}` says it does (the reply's `note`). */
export function mergeNowQueuedText(number: number, red: readonly string[], behind: readonly number[]): string {
  const past = red.length > 0 ? `, past red checks: ${list(red)}` : ``
  const after = behind.length > 0 ? `, once the live run of ${prs(behind)} finishes` : ``
  return `Merge now: #${number} lands next, untested${past}${after}.`
}

/** #FEED-293 (merge-train.json `mergeNowRules.refusals`): a force the train
 *  must not take, as the reply's `refused` text (the stack's first blocker,
 *  draft first); null = it queues, red checks or not. */
export function mergeNowRefusal(input: { number: number; draft: boolean; personHold: boolean; stackedOn?: number | null }): string | null {
  if (input.draft) return `Can't merge #${input.number} now: it is a draft. Mark it ready for review first.`
  if (input.personHold) return `Can't merge #${input.number} now: a person put it on hold. Only their Resume lifts it.`
  // #FEED-307: a force without `stack` is that one PR's.
  if (input.stackedOn != null) return `Can't merge #${input.number} now: it is stacked on #${input.stackedOn}. Merge #${input.stackedOn} first, or pass stack: true to land the whole stack.`
  return null
}

/** #FEED-293 (merge-train.json `mergeNowRules.followUps`): what a finished
 *  run starts next. A queued Merge now goes before the run's re-run or next
 *  bisect half (their units re-queue); a Merge now run's own re-run goes on. */
export function mergeNowFollowUp(input: {
  followUp: boolean
  mergeNowQueued: boolean
  runIsMergeNow: boolean
}): `follow_up` | `merge_now` | `queue` {
  if (!input.followUp) return `queue`
  return input.mergeNowQueued && !input.runIsMergeNow ? `merge_now` : `follow_up`
}

/** The Assistant's held line (person holds never reach it). */
export function stuckText(number: number, reason: Exclude<HoldReason, `person`>): string {
  const why = {
    bounces: `${MERGE_TRAIN_LIMITS.bounces} bounces`,
    timeout: `${MERGE_TRAIN_LIMITS.hours} hours`,
    no_checks: `no CI ran`,
    conflict: `merge conflict`,
  }[reason]
  return `Auto-merge stuck on #${number} (${why}).`
}

// ── ROUTING ────────────────────────────────────────────────────────────────

export interface RouteInput {
  outcome: MergeOutcome
  holdReason?: HoldReason | null
  opener: { id: string; live: boolean }
  root: { id: string; ended: boolean }
  /** The root starter's Assistant conversation (agent-settings.json role
   *  `assistant`), null when they have none (never created for this). */
  assistant: string | null
}

export interface RouteTarget {
  sessionId: string
  /** `pr` = the PR's own line; `assistant` = the batch line. */
  line: `pr` | `assistant`
  wakes: boolean
}

/** Where one PR's `pr_merge` goes: the opener while live, else the root (an
 *  ended root keeps it for display only, never woken); `merged` and a
 *  non-person `held` ALSO reach the root starter's Assistant, unless that
 *  conversation already is the target. */
export function prMergeRoute(input: RouteInput): RouteTarget[] {
  const own: RouteTarget = input.opener.live
    ? { sessionId: input.opener.id, line: `pr`, wakes: true }
    : { sessionId: input.root.id, line: `pr`, wakes: !input.root.ended }
  const tellsAssistant =
    input.outcome === `merged` || (input.outcome === `held` && input.holdReason !== `person`)
  if (!tellsAssistant || input.assistant === null || input.assistant === own.sessionId) return [own]
  return [own, { sessionId: input.assistant, line: `assistant`, wakes: true }]
}

export interface LandedPr {
  number: number
  /** The root starter's Assistant conversation, or null. */
  assistant: string | null
  issues: string[]
}

/** ONE merged line per Assistant per landed batch: its PRs in landing
 *  order, their issues deduplicated; Assistants in first-PR order. */
export function assistantBatchLines(
  landed: readonly LandedPr[],
  base: string
): Array<{ sessionId: string; text: string }> {
  const groups = new Map<string, LandedPr[]>()
  for (const pr of landed) {
    if (pr.assistant === null) continue
    groups.set(pr.assistant, [...(groups.get(pr.assistant) ?? []), pr])
  }
  return [...groups].map(([sessionId, rows]) => ({
    sessionId,
    text: mergedText(
      rows.map((r) => r.number),
      base,
      rows.flatMap((r) => r.issues)
    ),
  }))
}

// ── NEEDS YOU ──────────────────────────────────────────────────────────────

export interface StuckInput {
  number: number
  state: PrMergeState
  holdReason: HoldReason | null
  /** When the opener's device went offline (ISO), null while online. */
  deviceOfflineSince: string | null
  now: string
  owner: boolean
}

export interface OfflineSinceInput {
  /** The PR has an opener (its `sessionId` session, else its root) with a device. */
  opener: boolean
  /** The opener's device row: presence + last heartbeat; null = none synced. */
  device: { online: boolean; lastSeenAt: string | null } | null
  /** The PR's `updatedAt`: its last write, the move to conflict/failing included. */
  updatedAt: string
}

/** `stuckRow`'s `deviceOfflineSince`: null while the opener's device is
 *  online (or there is none); else its last heartbeat, and an UNKNOWN
 *  last-seen = offline since the PR went conflict/failing. */
export function offlineSince(input: OfflineSinceInput): string | null {
  if (!input.opener || input.device?.online) return null
  return input.device?.lastSeenAt ?? input.updatedAt
}

export interface StuckRow {
  title: string
  meta: string
  actions: Array<`retry` | `resume` | `merge-now` | `close-pr`>
}

/** The Needs you row of a stuck PR, or null: `held` by the limits, or a
 *  `conflict`/`failing` whose opener's device is offline 2 h+. Actions:
 *  Retry (= Resume), Merge now (owners), Close PR. #EXP-2739: a person's
 *  Hold waits for a person: `Waiting for you on #N`, Resume first. */
export function stuckRow(input: StuckInput): StuckRow | null {
  const copy = MERGE_TRAIN_COPY.needsYou
  if (input.state === `held` && input.holdReason === `person`)
    return {
      title: copy.heldTitle.replace(`{number}`, String(input.number)),
      meta: copy.held,
      actions: input.owner ? [`resume`, `merge-now`, `close-pr`] : [`resume`, `close-pr`],
    }
  let meta: string | null = null
  if (input.state === `held` && input.holdReason === `bounces`)
    meta = copy.bounces.replace(`{count}`, String(MERGE_TRAIN_LIMITS.bounces))
  else if (input.state === `held` && input.holdReason === `timeout`) meta = copy.timeout
  else if (
    (input.state === `conflict` || input.state === `failing`) &&
    input.deviceOfflineSince !== null &&
    Date.parse(input.now) - Date.parse(input.deviceOfflineSince) >= MERGE_TRAIN_LIMITS.offlineHours * HOUR
  )
    meta = copy.offline
  if (meta === null) return null
  return {
    title: copy.title.replace(`{number}`, String(input.number)),
    meta,
    actions: input.owner ? [`retry`, `merge-now`, `close-pr`] : [`retry`, `close-pr`],
  }
}

// ── THE STATUS PILL ────────────────────────────────────────────────────────

export type PillGlyph = `spinner` | `pr-draft` | `ci-queued` | `pr-merged` | `pr-conflict` | `ci-failed` | `pr-hold`
export type PillTone = `muted` | `red`

export interface StatusPillInput {
  state: PrMergeState
  wait: MergeWait | null
  position?: number | null
  /** PRs in the testing batch, this one included. */
  batchSize?: number | null
  holdReason?: HoldReason | null
  stack: boolean
  /** The PR's check rows (a status pill with none is readonly). */
  checks: number
  /** #EXP-2512: a runner declined its waiting job (pr-checks.json `prHeld`). */
  held?: CiHeld | null
}

export interface StatusPillView {
  label: string
  glyph: PillGlyph
  tone: PillTone
  primary: boolean
  /** approve = the merge confirm, then the queue; checks = the Checks
   *  submenu; null = readonly. */
  tap: `approve` | `checks` | null
  confirm?: `merge` | `stack`
}

export function ordinal(n: number): string {
  const rem100 = n % 100
  if (rem100 >= 11 && rem100 <= 13) return `${n}th`
  const suffix = ({ 1: `st`, 2: `nd`, 3: `rd` } as Record<number, string>)[n % 10] ?? `th`
  return `${n}${suffix}`
}

export function statusPill(input: StatusPillInput): StatusPillView {
  const copy = MERGE_TRAIN_COPY.pill
  const status = (label: string, glyph: PillGlyph, tone: PillTone = `muted`): StatusPillView => ({
    label,
    glyph,
    tone,
    primary: false,
    tap: input.checks > 0 ? `checks` : null,
  })
  switch (input.state) {
    case `draft`:
      return status(copy.draft, `pr-draft`)
    case `checks`:
      if (input.wait === `approval`)
        return {
          label: copy.needsApproval,
          glyph: `pr-merged`,
          tone: `muted`,
          primary: true,
          tap: `approve`,
          confirm: input.stack ? `stack` : `merge`,
        }
      if (input.wait === `session`) return status(copy.sessionWorking, `spinner`)
      if (input.held) return status(ciHeldText(input.held), `ci-queued`)
      return status(copy.checksRunning, `spinner`)
    case `queued`:
      // #FEED-314: the forge refused its landing; the worker retries.
      if (input.wait === `forge`) return status(copy.forgeError, `ci-queued`, `red`)
      return status(
        input.position ? copy.queuedAt.replace(`{position}`, ordinal(input.position)) : copy.queued,
        `ci-queued`
      )
    case `testing`: {
      if (input.held) return status(ciHeldText(input.held), `ci-queued`)
      const others = (input.batchSize ?? 1) - 1
      return status(others > 0 ? copy.testingWith.replace(`{count}`, String(others)) : copy.testing, `spinner`)
    }
    case `merged`:
      return status(copy.merged, `pr-merged`)
    case `conflict`:
      return status(copy.conflict, `pr-conflict`, `red`)
    case `failing`:
      return status(copy.failing, `ci-failed`, `red`)
    case `held`:
      return input.holdReason === `person` ? status(copy.onHold, `pr-hold`) : status(copy.stuck, `pr-hold`, `red`)
  }
}

// ── THE `…` MENU ───────────────────────────────────────────────────────────

export type MenuEntryId = `checks` | `merge-now` | `hold` | `resume` | `close-pr`

export interface MenuInput {
  /** contract prState of the guide PR, null = none. */
  state: string | null
  member: boolean
  owner: boolean
  checks: number
  mergeState: PrMergeState | null
}

/** The header `…` (the chat menu): checks
 *  (any viewer, any PR with rows), Merge now (owners; a live PR not draft,
 *  merged or conflict), Hold | Resume auto-merge (members; a live PR not
 *  draft or merged: Resume while held), Close PR (members, live PR). */
export function mergeMenuEntries(input: MenuInput): MenuEntryId[] {
  if (input.state === null) return []
  const entries: MenuEntryId[] = []
  if (input.checks > 0) entries.push(`checks`)
  const live = input.state === `open` || input.state === `draft`
  if (!live || !input.member) return entries
  const ms = input.mergeState ?? `checks`
  if (input.owner && ms !== `draft` && ms !== `merged` && ms !== `conflict`) entries.push(`merge-now`)
  if (ms !== `draft` && ms !== `merged`) entries.push(ms === `held` ? `resume` : `hold`)
  entries.push(`close-pr`)
  return entries
}

// ── HELD CARD (#EXP-2765) ──────────────────────────────────────────────────
// A PR waiting for a person is a server-posted question card in its owning
// session, never a Needs you PR row. Server-only (TS only, no mirror).

export const HELD_CARD = fixture.heldCard
export const HELD_CARD_COPY = fixture.heldCard.copy

/** Why a PR waits for a person (`stuckRow` non-null): `person`, the limits'
 *  `bounces`/`timeout`, or `conflict`/`failing` with its device offline. */
export type HeldCardReason = `person` | `bounces` | `timeout` | `conflict` | `failing`

export function heldCardReason(input: Omit<StuckInput, `owner`>): HeldCardReason | null {
  if (!stuckRow({ ...input, owner: true })) return null
  if (input.state === `held`) return input.holdReason === `person` || input.holdReason === `bounces` || input.holdReason === `timeout` ? input.holdReason : null
  return input.state === `conflict` || input.state === `failing` ? input.state : null
}

export interface HeldCardInput {
  pullRequestId: string
  number: number
  title: string
  reason: HeldCardReason
  /** The holder's own words (`pr update {hold: true, holdNote}`); a person's hold only. */
  note: string | null
}

export interface HeldCard {
  kind: `question`
  question: string
  text: string
  options: string[]
  optionDescriptions: string[]
  custom: true
  pullRequestId: string
  holdNote: string | null
}

const fill = (text: string, values: Record<string, string | number>): string =>
  text.replace(/\{(\w+)\}/g, (all, key: string) => (key in values ? String(values[key]) : all))

export function heldCard(input: HeldCardInput): HeldCard {
  const copy = HELD_CARD_COPY
  const note = input.reason === `person` ? input.note?.trim() || null : null
  const why =
    input.reason === `person`
      ? note
        ? fill(copy.why.personNote, { note })
        : copy.why.person
      : fill(copy.why[input.reason], {
          count: MERGE_TRAIN_LIMITS.bounces,
          hours: input.reason === `timeout` ? MERGE_TRAIN_LIMITS.hours : MERGE_TRAIN_LIMITS.offlineHours,
        })
  return {
    kind: `question`,
    question: fill(copy.question, { number: input.number, title: input.title.trim() }),
    text: why,
    options: [copy.options.resume, copy.options.mergeNow, copy.options.keep, copy.options.close],
    optionDescriptions: [
      copy.descriptions.resume,
      copy.descriptions.mergeNow,
      fill(copy.descriptions.keep, { days: HELD_CARD.reaskDays }),
      copy.descriptions.close,
    ],
    custom: true,
    pullRequestId: input.pullRequestId,
    holdNote: note,
  }
}

export type HeldCardAction = `resume` | `merge-now` | `keep` | `close-pr` | `text` | `dismissed`

/** What an answer to a held card does to its PR. */
export function heldCardAction(input: { answers?: readonly string[] | null; answer?: string | null; dismissed?: boolean | null }): HeldCardAction {
  if (input.dismissed) return `dismissed`
  const options = HELD_CARD_COPY.options
  const byLabel: Record<string, HeldCardAction> = {
    [options.resume]: `resume`,
    [options.mergeNow]: `merge-now`,
    [options.keep]: `keep`,
    [options.close]: `close-pr`,
  }
  const picked = (input.answers ?? []).map((label) => byLabel[label]).find(Boolean)
  if (picked) return picked
  const text = input.answer?.trim() ?? ``
  if (!text) return `keep`
  return byLabel[text] ?? `text`
}

/** null = allowed; else the `copy.refusals` key. */
export function heldCardVerdict(input: { action: HeldCardAction; owner: boolean; bySession: boolean }): `ownerOnly` | `personOnly` | null {
  if (input.bySession) return `personOnly`
  if (input.action === `merge-now` && !input.owner) return `ownerOnly`
  return null
}

export interface HeldCardLatest {
  waiting: boolean
  /** The session the card sits in ended. */
  sessionEnded: boolean
  answeredAt: string | null
  /** A person answered or dismissed it (the card's `answeredBy`). */
  byPerson: boolean
  action: HeldCardAction | null
}

/** The watchdog's reconcile of one PR over its newest held card. */
export function heldCardDue(input: { needs: boolean; now: string; latest: HeldCardLatest | null }): `none` | `post` | `replace` | `withdraw` {
  const latest = input.latest
  if (!input.needs) return latest?.waiting ? `withdraw` : `none`
  if (!latest) return `post`
  if (latest.waiting) return latest.sessionEnded ? `replace` : `none`
  if (!latest.byPerson || !latest.answeredAt) return `post`
  const age = Date.parse(input.now) - Date.parse(latest.answeredAt)
  const holds = latest.action === `keep` || latest.action === `text` || latest.action === `dismissed`
  const window = holds ? HELD_CARD.reaskDays * 24 * HOUR : HELD_CARD.settleMinutes * 60_000
  return age < window ? `none` : `post`
}

/** The session a held card goes to: the opener while live, else the root
 *  while live, else the root starter's Assistant conversation. */
export function heldCardTarget(input: {
  opener: { id: string; ended: boolean } | null
  root: { id: string; ended: boolean } | null
  assistant: string | null
}): string | null {
  if (input.opener && !input.opener.ended) return input.opener.id
  if (input.root && !input.root.ended) return input.root.id
  return input.assistant
}

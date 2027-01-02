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
export type MergeWait = `draft` | `failing` | `checks` | `session` | `pictures` | `approval` | `stack` | `forge` | `runner` | `owner`

export interface ReadinessInput {
  draft: boolean
  /** contract prChecksState of the PR's own head. */
  checksState: string | null
  /** Nothing of the opener's subtree holds it (`subtreeHolders`). */
  subtreeIdle: boolean
  mode: TeamMergeMode
  /** A person pressed Needs approval for the PR's head (approval mode only,
   *  `approvalStands`). */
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

/** merge-train.json `approval` (#EXP-3000): an approval counts for the commit
 *  it was given for, never for another head. */
export function approvalStands(input: { approvedHead: string | null; head: string | null }): boolean {
  return input.approvedHead !== null && input.approvedHead === input.head
}

/** What this app showed of a PR (`approvalChanges`): the commit of its
 *  changes, and whether its last approval was refused as out of date. */
export interface ApprovalChanges {
  changes: string | null
  refused: boolean
}

export type ApprovalEvent =
  | { type: `loaded`; headSha: string | null; files: number }
  | { type: `shown`; headSha: string | null }
  | { type: `refused` }

export const NO_CHANGES_SEEN: ApprovalChanges = { changes: null, refused: false }

/** The first load counts; later only changes on screen do, and after a
 *  refusal nothing else. */
export function approvalChanges(state: ApprovalChanges, event: ApprovalEvent): ApprovalChanges {
  if (event.type === `refused`) return { changes: null, refused: true }
  if (!event.headSha) return state
  const counts = event.type === `shown` || event.files === 0 || (state.changes === null && !state.refused)
  return counts ? { changes: event.headSha, refused: false } : state
}

export type ApprovalInput = ApprovalChanges & { checks: readonly string[] }

/** The commit an approval names for one PR (`approvalSeen`): the one its
 *  changes showed, else the one commit the check rows are about. `look` =
 *  the person opens the changes first. */
export function approvalSeen(input: ApprovalInput): { headSha: string | null; look: boolean } {
  if (input.changes) return { headSha: input.changes, look: false }
  if (input.refused) return { headSha: null, look: true }
  const [head = null, ...others] = new Set(input.checks)
  return { headSha: others.length === 0 ? head : null, look: false }
}

/** The approve call over the PRs that land, bottom first (`approvalCall`):
 *  the PR to look at first, else the commits it names. */
export function approvalCall(
  prs: readonly (ApprovalInput & { id: string })[],
  stack: boolean
): { look: string | null; headSha: string | null; heads: Record<string, string> | null } {
  const seen = prs.map((pr) => ({ id: pr.id, ...approvalSeen(pr) }))
  const look = seen.find((pr) => pr.look)?.id ?? null
  if (look) return { look, headSha: null, heads: null }
  if (!stack) return { look, headSha: seen[0]?.headSha ?? null, heads: null }
  const named = seen.flatMap((pr) => (pr.headSha ? [[pr.id, pr.headSha] as const] : []))
  return { look, headSha: null, heads: named.length > 0 ? Object.fromEntries(named) : null }
}

/** The PRs a refused approval is about (`approvalRefused`): the one the
 *  server's message names, else all of them. */
export function approvalRefused(message: string, prs: readonly { id: string; number: number }[]): string[] {
  const named = prs.filter((pr) => message.startsWith(`#${pr.number} `))
  return (named.length > 0 ? named : prs).map((pr) => pr.id)
}

/** The approve call named a commit that is no longer the PR's newest. */
export const approvalMovedText = (number: number): string => `#${number} has new commits. Look at them, then approve again.`
export const approvalUnreadText = (number: number): string => `#${number}'s newest commit could not be read. Try again.`

/** An agent's `pr merge` in a team that merges after approval. */
export const approvalAskText = (numbers: readonly number[]): string =>
  `${numbers.map((number) => `#${number}`).join(`, `)} ${numbers.length === 1 ? `waits` : `wait`} for a person's approval: this team merges after approval, and an agent can't approve. A person presses Needs approval in the app; then it merges by itself. Don't call merge again and don't use force: tell the person, then end your turn.`

export interface HolderSession {
  id: string
  parentId: string | null
  status: string
  busy: boolean
  /** Busy only because background tasks still run after its turn ended. */
  background?: boolean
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
 *  never holds it, busy or queued. #FEED-400: a descendant whose own
 *  branch heads another live PR (`prBases`: head branch → base) delivers
 *  through that PR: it feeds only when that PR's base feeds. A session
 *  whose turn is over and that only has background tasks left (`background`)
 *  does not work; a subagent still running is a row of its own and does. */
export function subtreeHolders<T extends HolderSession>(input: {
  openerId: string | null
  head: string | null
  sessions: readonly T[]
  /** #FEED-388: the sessions with a `pr_closed` watch on this PR. */
  closeWatchers?: readonly string[]
  /** #FEED-400: the repo's other live PRs, head branch → base branch. */
  prBases?: Readonly<Record<string, string>>
}): T[] {
  const { openerId, head, sessions } = input
  const waitsForMerge = new Set(input.closeWatchers ?? [])
  const prBases = new Map(Object.entries(input.prBases ?? {}))
  // #FEED-400: the base its own live PR delivers into (none = undefined).
  const ownPrBase = (s: T): string | undefined =>
    s.branch !== null && s.branch !== head ? prBases.get(s.branch) : undefined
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
      const own = ownPrBase(s)
      if (own !== undefined ? feeding.has(own) : s.baseBranch === null || feeding.has(s.baseBranch)) {
        feeding.add(s.branch)
        grew = true
      }
    }
  }
  const works = (s: T) => s.status === `queued` || (s.status !== `ended` && s.busy && !s.background)
  const feeds = (s: T) => {
    if (head === null) return true
    const own = ownPrBase(s)
    if (own !== undefined) return feeding.has(own)
    return s.baseBranch === null || feeding.has(s.baseBranch) || (s.branch !== null && feeding.has(s.branch))
  }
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
      // #FEED-419: a draft is held too (the hold outlives leaving draft), and
      // a limits hold becomes the person's: no push or check lifts it.
      if (pr.state === `held` && pr.holdReason === `person`) return same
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

/** One batch through the train against a red oracle: an attempt is red
 *  when the run contains a culprit, or while `flaky` attempts are left (a
 *  flake). `runs` = every composition CI tested, in order. A red run first
 *  retries its failed jobs ONCE on the same head (`pipeline.retry`; not a
 *  new composition, so not a new entry of `runs`), except on drift and,
 *  with `failFast`, a split run (more than one unit, or any run after the
 *  first). Still red: a lone unit is failing; more units never run as the
 *  same composition again (#EXP-2787): when `suspects` (the units touching
 *  the failing checks' paths) are some but not all of them, the rest run
 *  first, then the suspects; else bisect by units (left = the first
 *  ceil(n/2) units). #EXP-2377: a lone unit red (not on drift) in a split
 *  is the first culprit: every unit still to test joins ONE next run (once
 *  per batch, never after a drift split). Each
 *  follow-up run is tested on the base as it is
 *  then (a landed run moves it); a green run lands its units together; a
 *  red one decides the same way. #EXP-2580: a red on drift alone is never
 *  retried: its units run one per run in queue order, a lone one is
 *  failing at once. */
export function trainRun(input: {
  batch: number[][]
  culprits: number[]
  flaky?: number
  /** #EXP-2580 (`pipeline.drift`): [a, b] = b is red on drift with a: in
   *  one run with a, or after a landed (`landedBefore`: landed earlier). */
  drift?: number[]
  landedBefore?: number[]
  /** #EXP-2787 (`pipeline.failFast`): the base fails fast. */
  failFast?: boolean
  /** #EXP-2787 (`pipeline.failFast.suspects`): the PRs whose diff touches
   *  what the red checks build. */
  suspects?: number[]
}): TrainRunResult {
  const runs: number[][] = []
  const landed: number[] = []
  const failing: number[] = []
  let flaky = input.flaky ?? 0
  const culprits = new Set(input.culprits)
  const suspects = new Set(input.suspects ?? [])
  const [early, late] = input.drift ?? []
  const before = new Set(input.landedBefore ?? [])
  const attempt = (prs: number[]): `green` | `red` | `drift` => {
    if (flaky > 0) {
      flaky -= 1
      return `red`
    }
    if (prs.some((n) => culprits.has(n))) return `red`
    const drifted = late !== undefined && prs.includes(late) && (prs.includes(early!) || landed.includes(early!) || before.has(early!))
    return drifted ? `drift` : `green`
  }
  const run = (units: number[][], followUp: boolean): `green` | `red` | `drift` => {
    const prs = units.flat()
    runs.push(prs)
    const verdict = attempt(prs)
    const split = followUp || units.length > 1
    return verdict === `red` && !(input.failFast && split) ? attempt(prs) : verdict
  }
  let next: number[][] | undefined = input.batch.length > 0 ? input.batch : undefined
  let pending: number[][][] = []
  let joins = true
  for (let followUp = false; next; followUp = true) {
    const units: number[][] = next
    const verdict = run(units, followUp)
    if (verdict === `green`) landed.push(...units.flat())
    else if (units.length === 1) {
      failing.push(...units[0]!)
      // The first culprit is known: the units still waiting go on as ONE group.
      if (joins && verdict === `red` && pending.length > 1) {
        pending = [pending.flat()]
        joins = false
      }
    } else if (verdict === `drift`) {
      // One unit per run, in queue order; red alone = failing.
      joins = false
      pending = [...units.map((unit) => [unit]), ...pending]
    } else {
      const suspect = units.filter((unit) => unit.some((n) => suspects.has(n)))
      const half = Math.ceil(units.length / 2)
      pending =
        suspect.length > 0 && suspect.length < units.length
          ? [units.filter((unit) => !suspect.includes(unit)), suspect, ...pending]
          : [units.slice(0, half), units.slice(half), ...pending]
    }
    next = pending.shift()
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
  /** #FEED-318 (`pipeline.mergeMethods`): how a PR lands on a base (a glob;
   *  the first match wins, none = squash); the worker reads it. */
  merge?: Array<{ base: string; method: TrainMergeMethod }>
  /** #EXP-2787 (`pipeline.failFast`): present = a run is red the moment a
   *  check at its head fails (the worker cancels the rest), and a red names
   *  its suspects by the paths each check covers; server-only. */
  failFast?: TrainFailFastPolicy
}

/** #EXP-2787 (`pipeline.failFast`): the base's fail-fast policy. */
export interface TrainFailFastPolicy {
  /** Checks that only roll others up (a `gate` job): never a suspect key. */
  aggregates?: string[]
  /** Check-name globs whose red never fails a run early (informational
   *  checks); a required one still gates as before. */
  ignore?: string[]
  /** What each check builds and tests (`check` = a name glob): a PR whose
   *  diff touches none of `paths` cannot have made that check red. */
  checks?: Array<{ check: string; paths: string[] }>
}

/** `merge` = a merge commit that keeps the head's own commits on the base. */
export type TrainMergeMethod = `squash` | `merge`

/** #FEED-318: the method `config.merge` names for `base`. Throws on a rule
 *  it does not know: a wrong squash cannot be undone, so nothing lands. */
export function trainMergeMethod(config: { merge?: unknown } | null, base: string): TrainMergeMethod {
  const rules = config?.merge ?? []
  if (!Array.isArray(rules)) throw new Error(`merge: a list of {base, method}`)
  for (const rule of rules as Array<{ base?: unknown; method?: unknown } | null>) {
    if (typeof rule?.base !== `string` || (rule.method !== `squash` && rule.method !== `merge`)) {
      throw new Error(`merge: {base, method: squash | merge}, not ${JSON.stringify(rule)}`)
    }
    if (globMatch(rule.base, base)) return rule.method
  }
  return `squash`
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
  /** The final commit title; committed once as `{title} (#{number})`. */
  title: string
  /** `Name <email>`. */
  author?: string
}

export interface TrainPipelineUnit {
  prs: TrainPipelinePr[]
  /** A commit whose REQUIRED checks were seen green (a lone unit only). */
  tested_sha?: string
  /** #FEED-318: absent = squash. */
  method?: TrainMergeMethod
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
  /** #FEED-318, composed only: the unit's `method` as applied (absent =
   *  squash, also from an engine that does not know the field). */
  method?: TrainMergeMethod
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
  /** #EXP-2787 (`pipeline.failFast`): red while gated checks still run (the
   *  worker cancels them). Absent = not early. */
  early?: true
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
  /** #EXP-2787: the base's `failFast` policy (absent = wait for the gates). */
  failFast?: TrainFailFastPolicy | null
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
  if (!pending) return { state: `green`, ...base }
  // #EXP-2787 (`pipeline.failFast`): one red check is enough; the gates
  // that roll it up (`gate` waits for every job, Android ~25 min) never
  // turn it green again.
  if (input.failFast && failFastRed(input.checks, gates, input.failFast).length > 0) return { state: `red`, early: true, ...base }
  return { state: `pending`, ...base }
}

/** #EXP-2787 (`pipeline.failFast`): the checks at the head (newest per name)
 *  that completed red and fail a run early: a gate, or any check but the
 *  pipeline's own result and the `ignore` globs. */
export function failFastRed(checks: readonly TrainCheck[], gates: readonly string[], policy: TrainFailFastPolicy): string[] {
  const latest = new Map<string, TrainCheck>()
  for (const c of checks) latest.set(c.name, c)
  const ignored = (name: string) => (policy.ignore ?? []).some((glob) => globMatch(glob, name))
  return [...latest.values()]
    .filter((c) => c.status === `completed` && !PASSING.has(c.conclusion ?? ``) && c.name !== TRAIN_PIPELINE_CHECK)
    .filter((c) => gates.includes(c.name) || !ignored(c.name))
    .map((c) => c.name)
}

/** #EXP-2787 (`pipeline.failFast.suspects`): which units of a red run can
 *  have made it red: those whose PRs touch a path of a failing check. Null
 *  = no attribution (a failing check without paths, no unit or every unit
 *  touching them): the run bisects. `failing` = the red check names. */
export function trainSuspects(
  failing: readonly string[],
  policy: TrainFailFastPolicy | null | undefined,
  units: ReadonlyArray<{ prs: number[]; files: readonly string[] }>
): number[][] | null {
  if (!policy?.checks?.length) return null
  const skip = new Set([...(policy.aggregates ?? []), TRAIN_PIPELINE_CHECK])
  const named = [...new Set(failing)].filter((name) => !skip.has(name))
  if (named.length === 0) return null
  const globs: string[] = []
  for (const name of named) {
    const covered = policy.checks.filter((c) => globMatch(c.check, name))
    if (covered.length === 0) return null
    globs.push(...covered.flatMap((c) => c.paths))
  }
  const suspects = units.filter((u) => u.files.some((path) => globs.some((glob) => globMatch(glob, path))))
  if (suspects.length === 0 || suspects.length === units.length) return null
  return suspects.map((u) => u.prs)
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
  /** #EXP-2787 (`pipeline.failFast`): the base fails fast. */
  failFast?: boolean
  /** #EXP-2787: more than one unit, or a bisect or isolation run (its
   *  units were red together already): deciding tests every unit again. */
  split?: boolean
}): `retry` | `wait` | `decide` {
  if (input.verdict !== `red` || input.checks !== `dispatched` || input.drift) return `decide`
  // #EXP-2787: a fail-fast split never re-runs the same head: its next
  // runs test the units again, without the jobs it cancelled.
  if (input.failFast && input.split) return `decide`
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

/** The waking line of a held PR: an agent's to resolve, never a person's
 *  (`heldWake`). `note` = the holder's words. */
export function heldText(number: number, reason: HoldReason, note: string | null = null): string {
  if (reason === `person`) {
    const why = note?.trim() ? `: ${note.trim()}` : ``
    return `#${number} is on hold${why}. It does not merge while held. Yours to resolve: resume it (pr update {hold: false}) once the reason is gone. A hold a person set is theirs to lift: ask them with an ask or plan card in your own words.`
  }
  if (reason === `no_checks`) return `Auto-merge of #${number} is held: no CI ran on its head. Push a commit to trigger it: it re-queues by itself.`
  if (reason === `conflict`) return `Auto-merge of #${number} is held: it conflicts with its base, so no CI ran. Rebase, resolve and push: it re-queues by itself.`
  const why =
    reason === `bounces`
      ? ` after ${MERGE_TRAIN_LIMITS.bounces} bounces`
      : `: not merged within ${MERGE_TRAIN_LIMITS.hours} hours`
  return `Auto-merge of #${number} stopped${why}. Yours to resolve: fix what stopped it, then resume it (pr update {hold: false}). Ask a person with an ask or plan card only for a real decision.`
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

/** #FEED-293: what `pr merge {force}` says it does (the reply's `note`);
 *  `tested` (#EXP-2860) = a session's in a protected repository; `wait`
 *  (#FEED-430) = its `merge_wait`: a CI runner it needs is not there. */
export function mergeNowQueuedText(number: number, red: readonly string[], behind: readonly number[], tested = false, wait: string | null = null): string {
  const past = red.length > 0 ? `, past red checks: ${list(red)}` : ``
  const after = behind.length > 0 ? `, once the live run of ${prs(behind)} finishes` : ``
  const none = wait === `runner` ? `none of the team's is online or switched on` : wait === `owner` ? `only a team owner's may do that here and none is online or switched on` : null
  const runner = none ? ` It is not merged yet: a CI runner has to put it on the base branch${tested ? `` : `, also untested`}, and ${none}. It goes on by itself once one is back.` : ``
  return `Merge now: #${number} ${tested ? `is tested next and alone and lands when green` : `lands next, untested`}${past}${after}.${runner}`
}

/** #FEED-293 (merge-train.json `mergeNowRules.refusals`): a force the train
 *  must not take, as the reply's `refused` text (the stack's first blocker,
 *  draft first); null = it queues, red checks or not. */
export function mergeNowRefusal(input: { number: number; draft: boolean; personHold: boolean; stackedOn?: number | null; notGreen?: boolean; noRequired?: boolean }): string | null {
  if (input.draft) return `Can't merge #${input.number} now: it is a draft. Mark it ready for review first.`
  if (input.personHold) return `Can't merge #${input.number} now: a person put it on hold. Only their Resume lifts it.`
  // #FEED-307: a force without `stack` is that one PR's.
  if (input.stackedOn != null) return `Can't merge #${input.number} now: it is stacked on #${input.stackedOn}. Merge #${input.stackedOn} first, or pass stack: true to land the whole stack.`
  // #EXP-2860: a protected repository's force from a session.
  if (input.noRequired) return `Can't merge #${input.number} now: this repository has no required checks set, so nothing proves it green. An owner sets them in the web app; until then it lands with the queue, or a person merges it in the app.`
  if (input.notGreen) return `Can't merge #${input.number} now: its required checks are not all green. It lands by itself once they are; only a person can merge it before that, in the app.`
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

/** The Assistant's held line while the PR's own session has it too. */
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
 *  ended root keeps it for display only, never woken); `merged`, a held by
 *  the limits and ANY line that wakes nobody ALSO reach the root starter's
 *  Assistant, unless that conversation already is the target. */
export function prMergeRoute(input: RouteInput): RouteTarget[] {
  const own: RouteTarget = input.opener.live
    ? { sessionId: input.opener.id, line: `pr`, wakes: true }
    : { sessionId: input.root.id, line: `pr`, wakes: !input.root.ended }
  const tellsAssistant =
    !own.wakes || input.outcome === `merged` || (input.outcome === `held` && input.holdReason !== `person`)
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
      // #EXP-2942: it needs a CI runner and none is online.
      if (input.wait === `runner`) return status(ciHeldText({ runner: null, reason: `offline` }), `ci-queued`)
      // #EXP-2866: a team owner's.
      if (input.wait === `owner`) return status(ciHeldText({ runner: null, reason: `owner` }), `ci-queued`)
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

export type MenuEntryId = `checks` | `run-first` | `stop-first` | `merge-now` | `hold` | `resume` | `close-pr`

export interface MenuInput {
  /** contract prState of the guide PR, null = none. */
  state: string | null
  member: boolean
  owner: boolean
  checks: number
  mergeState: PrMergeState | null
  /** #EXP-2994 (pr-checks.json FIRST): it goes first / its checks wait on our
   *  own CI, so an owner may put it first. */
  first?: boolean
  waiting?: boolean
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
  if (input.owner && (input.first || input.waiting)) entries.push(input.first ? `stop-first` : `run-first`)
  if (input.owner && ms !== `draft` && ms !== `merged` && ms !== `conflict`) entries.push(`merge-now`)
  if (ms !== `draft` && ms !== `merged`) entries.push(ms === `held` ? `resume` : `hold`)
  entries.push(`close-pr`)
  return entries
}

// ── HELD WAKE ──────────────────────────────────────────────────────────────
// A PR that waits wakes an agent, never a person (the fixture's HELD WAKE).
// Server-only (TS only, no mirror).

export const HELD_WAKE = fixture.heldWake

export type PrWaitReason = `person` | `bounces` | `timeout` | `conflict` | `failing`

/** Why a PR waits for someone to act, or null. */
export function prWaitReason(input: Omit<StuckInput, `owner`>): PrWaitReason | null {
  if (!stuckRow({ ...input, owner: true })) return null
  if (input.state === `held`) return input.holdReason === `person` || input.holdReason === `bounces` || input.holdReason === `timeout` ? input.holdReason : null
  return input.state === `conflict` || input.state === `failing` ? input.state : null
}

/** One of the PR's `pr_merge` lines; `live` = its session has not ended. */
export interface PrMergeLine {
  outcome: string | null
  at: string
  live: boolean
}

/** The watchdog's reconcile of one PR over its lines, newest first. */
export function heldWakeDue(input: { needs: boolean; now: string; lines: readonly PrMergeLine[] }): `none` | `wake` {
  if (!input.needs) return `none`
  const other = input.lines.findIndex((line) => line.outcome !== `held`)
  const held = (other === -1 ? input.lines : input.lines.slice(0, other)).find((line) => line.live)
  if (!held) return `wake`
  return Date.parse(input.now) - Date.parse(held.at) < HELD_WAKE.rewakeDays * 24 * HOUR ? `none` : `wake`
}

export interface HeldWakeSession {
  id: string
  ended: boolean
  /** Its device is online (or it has none). */
  reachable: boolean
}

/** The agent that takes a waiting PR: the opener, its root, the root
 *  starter's Assistant: the first one live on a reachable device. */
export function heldWakeTarget(input: {
  opener: HeldWakeSession | null
  root: HeldWakeSession | null
  assistant: HeldWakeSession | null
}): string | null {
  return [input.opener, input.root, input.assistant].find((s) => s && !s.ended && s.reachable)?.id ?? null
}

export function heldWakeText(number: number, reason: PrWaitReason): string {
  if (reason !== `conflict` && reason !== `failing`) return heldText(number, reason)
  const what = reason === `conflict` ? `conflicts with its base` : `has failing checks`
  return `#${number} ${what}, and its session's device has been offline for ${MERGE_TRAIN_LIMITS.offlineHours} hours. Yours to resolve: take it over, or start a session for it on a device that is online. Ask a person with an ask or plan card only for a real decision.`
}

import contract from "../contract.json" with { type: "json" }
import uiFixture from "../fixtures-runtime/pr-checks.json" with { type: "json" }

// EXP-1610 (fixtures/pr-checks.json): CI on a pull request, provider-neutral.
// The pure half every writer and reader shares: the aggregate state, the
// GitHub status mapping, the merge gate, and the texts an agent reads. The
// server (lib/integrations/pr-checks.ts) writes the rows; the clients
// (#EXP-1611) read the synced rows and replay the same fixture.

export type PrChecksState = `none` | `pending` | `success` | `failure`
export type PrCheckStatus = `queued` | `in_progress` | `completed`

export interface PrCheckLike {
  name: string
  status: string
  conclusion: string | null
  required?: boolean
  detailsUrl?: string | null
}

const FAILING = new Set<string>(contract.prChecks.failingConclusions)

export const PR_CHECKS_QUEUED_FLAG_MINUTES: number = contract.prChecks.queuedFlagMinutes

export function isFailingCheck(check: Pick<PrCheckLike, `status` | `conclusion`>): boolean {
  return check.status === `completed` && check.conclusion !== null && FAILING.has(check.conclusion)
}

/** #FEED-315: not settled = not completed, or `cancelled` (a push or a
 *  person stopped it; its re-run decides, never red). */
export function isPendingCheck(check: Pick<PrCheckLike, `status` | `conclusion`>): boolean {
  return check.status !== `completed` || check.conclusion === `cancelled`
}

/** The aggregate over a PR's checks at its head: none (no rows) · failure
 *  (any completed red one; wins over pending) · pending (any not completed,
 *  or cancelled) · success. */
export function aggregateChecksState(checks: readonly PrCheckLike[]): PrChecksState {
  if (checks.length === 0) return `none`
  if (checks.some(isFailingCheck)) return `failure`
  if (checks.some(isPendingCheck)) return `pending`
  return `success`
}

/** #FEED-199 (`fixture.wake`): the state a `pr_checks` wake reports, or
 *  null = no wake yet. Gated = the base branch's `required` names when it
 *  names any (a required name without a row = not reported), else every
 *  row. A `cancelled` run is no outcome (a push/rebase superseded it).
 *  failure = a gated red other than cancelled (wins) · success = every gated
 *  check completed, none red or cancelled · else null. */
export function checksWakeState<T extends PrCheckLike>(
  checks: readonly T[],
  required: Iterable<string>
): { state: `success` | `failure`; gated: T[] } | null {
  const names = new Set(required)
  const gated = names.size > 0 ? checks.filter((check) => names.has(check.name)) : [...checks]
  if (gated.length === 0) return null
  if (gated.some(isFailingCheck)) return { state: `failure`, gated }
  if (names.size > 0 && [...names].some((name) => !gated.some((check) => check.name === name))) return null
  if (gated.some(isPendingCheck)) return null
  return { state: `success`, gated }
}

/** GitHub's check-run / workflow-run status → contract prCheckStatus. */
export function checkStatusFromGithub(status: string | null | undefined): PrCheckStatus {
  if (status === `completed`) return `completed`
  if (status === `in_progress`) return `in_progress`
  // queued, waiting, requested, pending, unknown
  return `queued`
}

const CONCLUSIONS = new Set<string>(contract.prCheckConclusion.values)

/** GitHub's conclusion → contract prCheckConclusion (null while running,
 *  and for anything outside the contract). */
export function checkConclusionFromGithub(
  status: PrCheckStatus,
  conclusion: string | null | undefined
): string | null {
  if (status !== `completed` || !conclusion) return null
  return CONCLUSIONS.has(conclusion) ? conclusion : `neutral`
}

/** The gated checks (readiness, the wake): the required ones when the base
 *  branch names any, else every check (a repo without branch protection
 *  still has CI worth waiting for). */
export function gatedChecks<T extends PrCheckLike>(checks: readonly T[]): T[] {
  const required = checks.filter((check) => check.required)
  return required.length > 0 ? required : [...checks]
}

/** #EXP-1862 (merge-train.json READINESS `gating`): the train's checks
 *  state. `required` = the base's required names (forge protection + the
 *  repo's own `requiredChecks`); `informational` = our own CI's check names
 *  the repo does NOT mark required: they never hold, bounce or delay a PR,
 *  whatever the base's protection says or fails to say (no names known, a
 *  base without protection, an unreadable read). */
export function trainChecksState(
  checks: readonly PrCheckLike[],
  required: Iterable<string>,
  informational: Iterable<string> = []
): PrChecksState {
  const names = new Set(required)
  const skip = new Set([...informational].filter((name) => !names.has(name)))
  return requiredChecksState(
    checks.filter((check) => !skip.has(check.name)),
    names
  )
}

/** #EXP-1711 (merge-train.json READINESS): the aggregate over the GATED
 *  checks only — what holds a PR before the train; an informational leg
 *  (not required while the base names required ones) never does. */
export function gatedChecksState(checks: readonly PrCheckLike[]): PrChecksState {
  return aggregateChecksState(gatedChecks(checks))
}

/** #FEED-221: the same over the base branch's required NAMES when the forge
 *  answered them, so a row that lost its `required` flag cannot gate; a
 *  required name without a row = not reported yet. No names = the flags. */
export function requiredChecksState(checks: readonly PrCheckLike[], required: Iterable<string>): PrChecksState {
  const names = new Set(required)
  if (names.size === 0) return gatedChecksState(checks)
  const gated = checks.filter((check) => names.has(check.name))
  if (gated.some(isFailingCheck)) return `failure`
  if ([...names].some((name) => !gated.some((check) => check.name === name))) return `pending`
  return aggregateChecksState(gated)
}

const COPY = contract.prChecks

function list(names: readonly string[]): string {
  const shown = names.slice(0, 5).join(`, `)
  return names.length > 5 ? `${shown} +${names.length - 5}` : shown
}

/** The waking line when a PR's CI leaves pending ("CI on #N: …"). */
export function checksWakeText(
  prNumber: number,
  state: `success` | `failure`,
  failing: ReadonlyArray<{ name: string; detailsUrl?: string | null }>
): string {
  if (state === `success`) return `CI on #${prNumber}: success.`
  const named = failing.slice(0, 5).map((check) => (check.detailsUrl ? `${check.name} (${check.detailsUrl})` : check.name))
  const more = failing.length > 5 ? ` +${failing.length - 5} more` : ``
  // #FEED-343: no name known = no empty parentheses.
  if (named.length === 0) return `CI on #${prNumber}: failure.`
  return `CI on #${prNumber}: failure (${named.join(`, `)}${more}).`
}

/** The once-only line for a check queued too long (no runner took it).
 *  #EXP-2512: a runner that declined it (`held`, HELD) = expected, the
 *  line says so and asks for no escalation. #EXP-2994: `busy` = the runners
 *  that could take it are online and run other jobs; `optional` = none of the
 *  named checks is required while the base names required ones. */
export function checksQueuedText(prNumber: number, names: readonly string[], held?: CiHeld | null, busy?: { optional: boolean } | null): string {
  const head = `CI on #${prNumber}: ${list(names)} queued for ${COPY.queuedFlagMinutes}+ minutes`
  if (held) {
    const why = ciHeldText(held)
    const expected = held.reason === `offline` ? ` None is online or switched on right now. That is expected: it starts by itself when one is back, no need to escalate.` : held.reason === `owner` ? ` This repository's jobs run only on a team owner's CI runner, and none is online or switched on right now. That is expected: it starts by itself when one is back, no need to escalate.` : null
    if (expected) return `${head}; ${why.charAt(0).toLowerCase()}${why.slice(1)}.${expected}`
    return `${head}; ${why.charAt(0).toLowerCase()}${why.slice(1)}. That is expected: it starts when the runner frees up, no need to escalate.`
  }
  if (busy) {
    const it = names.length === 1 ? `It is` : `They are`
    const optional = busy.optional ? ` ${it} not required: required checks go first, and the merge does not wait for ${names.length === 1 ? `it` : `them`}.` : ``
    return `${head}; the CI runners are busy with other jobs.${optional} That is expected: ${names.length === 1 ? `it starts` : `they start`} when a runner frees up, no need to escalate.`
  }
  return `${head}; no runner picked ${names.length === 1 ? `it` : `them`} up. Tell a person if it stays queued.`
}

// ── #EXP-2512 HELD: a queued job a runner declined (pr-checks.json `held*`) ──

/** `offline` (#EXP-2942): the server's, no runner declined: none is online.
 *  `owner` (#EXP-2866): the server's too: one is, but none of a team owner's. */
export type CiHeldReason = `game` | `fullscreen` | `update` | `offline` | `owner` | `other`

/** Why a queued job waits: the declining runner's label (null = unknown)
 *  and the reason kind. */
export interface CiHeld {
  runner: string | null
  reason: CiHeldReason
}

const HELD_PREFIXES: ReadonlyArray<[string, CiHeldReason]> = [
  [`Paused: a game is running`, `game`],
  [`Paused: a full-screen app is running`, `fullscreen`],
  [`An update is waiting`, `update`],
  [`Paused:`, `other`],
]

/** A runner's answer to a `ci_job` command (desktop ci-runner `decline`,
 *  old builds' texts included) → the held reason; null = not a decline
 *  (`Claimed.`, `Another runner has this job.`). Any other failure while the
 *  job is still queued = `other`. */
export function ciHeldReason(ok: boolean, message: string | null | undefined): CiHeldReason | null {
  const text = (message ?? ``).trim()
  for (const [prefix, reason] of HELD_PREFIXES) if (text.startsWith(prefix)) return reason
  return ok ? null : `other`
}

/** `Waiting for mint's runner (paused: game)`. */
export function ciHeldText(held: CiHeld): string {
  const copy = uiFixture.copy.held
  if (held.reason === `offline`) return copy.offline
  if (held.reason === `owner`) return copy.owner
  const why = copy.why[held.reason] ?? copy.why.other
  const runner = held.runner?.trim()
  return (runner ? copy.runner.replace(`{runner}`, runner) : copy.anyRunner).replace(`{why}`, why)
}

export interface HeldRunLike {
  id: string
  pullRequestId?: string | null
  mergeTrainId?: string | null
  state: string
}

export interface HeldJobLike {
  runId: string
  status: string
  position?: number | null
  heldBy?: string | null
  heldReason?: string | null
}

const HELD_REASONS = new Set<string>([`game`, `fullscreen`, `update`, `offline`, `owner`, `other`])

/** The PR's held wait (`prHeld` cases): merge state `testing` = the jobs
 *  of its train run's CI runs (`merge_train_id`); `checks` = the jobs of
 *  its own pending runs (`pull_request_id`); any other state = null. The
 *  first queued job (run order, then position) carrying a held reason. */
export function prHeld(
  input: { state: string; pullRequestId: string; mergeTrainId?: string | null },
  runs: readonly HeldRunLike[],
  jobs: readonly HeldJobLike[]
): CiHeld | null {
  const mine =
    input.state === `testing`
      ? runs.filter((run) => input.mergeTrainId && run.mergeTrainId === input.mergeTrainId)
      : input.state === `checks`
        ? runs.filter((run) => run.pullRequestId === input.pullRequestId && run.state === `pending`)
        : []
  for (const run of mine) {
    const held = jobs
      .filter((job) => job.runId === run.id && job.status === `queued` && job.heldReason)
      .sort((a, b) => (a.position ?? 0) - (b.position ?? 0))[0]
    if (held) {
      const reason = HELD_REASONS.has(held.heldReason!) ? (held.heldReason as CiHeldReason) : `other`
      return { runner: held.heldBy ?? null, reason }
    }
  }
  return null
}

export interface PrChecksBrief {
  state: PrChecksState
  total: number
  failing: Array<{ name: string; url: string | null; required: boolean }>
  pending: string[]
  /** #FEED-198: why there are no rows; absent while rows exist or unread. */
  unknown?: PrChecksUnknown
  note?: string
}

export type PrChecksUnknown = keyof typeof uiFixture.unknownText

/** #FEED-392: the state stored as `pull_requests.checks_state`: the
 *  aggregate over every row, except that a required name of the base
 *  without a row yet is not reported, so never `success` (pending; a red
 *  row still wins). No rows = none (no CI known at the head). */
export function headChecksState(checks: readonly PrCheckLike[], required: Iterable<string> = []): PrChecksState {
  const state = aggregateChecksState(checks)
  if (state !== `success`) return state
  return missingRequired(checks, required).length > 0 ? `pending` : state
}

/** The base's required names without a row, in the given order. */
export function missingRequired(checks: readonly PrCheckLike[], required: Iterable<string>): string[] {
  const have = new Set(checks.map((check) => check.name))
  return [...new Set(required)].filter((name) => !have.has(name))
}

/** What `exponential_pr` returns as `checks` on every op. #FEED-392:
 *  `required` = the base's required names; once rows exist, a required name
 *  without a row is listed as pending and counted in `total`, and the state
 *  is never `success` while one is missing. */
export function checksBrief(
  state: PrChecksState,
  checks: readonly PrCheckLike[],
  unknown?: PrChecksUnknown | null,
  required: Iterable<string> = []
): PrChecksBrief {
  const missing = checks.length > 0 ? missingRequired(checks, required) : []
  return {
    state: state === `success` && missing.length > 0 ? `pending` : state,
    total: checks.length + missing.length,
    failing: checks
      .filter(isFailingCheck)
      .map((check) => ({ name: check.name, url: check.detailsUrl ?? null, required: Boolean(check.required) })),
    pending: [...checks.filter(isPendingCheck).map((check) => check.name), ...missing],
    ...(unknown && checks.length === 0 ? { unknown, note: uiFixture.unknownText[unknown] } : {}),
  }
}

// ── #EXP-1611: the UI ×4 (pr-checks.json MERGE PILL / CHECKS LIST) ────────

export const PR_CHECKS_COPY = uiFixture.copy
export const PR_CHECKS_TEST_IDS = uiFixture.testIds

export type CheckGlyph = `ci-queued` | `ci-running` | `ci-passed` | `ci-failed` | `ci-skipped`
export type CheckTone = `muted` | `green` | `red`

export interface PrCheckRowLike extends PrCheckLike {
  startedAt?: string | null
  completedAt?: string | null
}

export interface PrCheckListRow {
  name: string
  glyph: CheckGlyph
  tone: CheckTone
  duration: string | null
  url: string | null
}

/** `42s` · `3m 5s` · `1h 2m` (floored; negative = 0s). */
export function formatCheckDuration(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000))
  if (seconds < 60) return `${seconds}s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes}m ${seconds % 60}s`
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`
}

const msOf = (value: string | null | undefined): number | null => {
  if (!value) return null
  const ms = Date.parse(value)
  return Number.isNaN(ms) ? null : ms
}

/** completed = completedAt - startedAt; in_progress = now - startedAt;
 *  else null (queued, or no start). */
export function checkDuration(check: PrCheckRowLike, now: Date | string): string | null {
  const started = msOf(check.startedAt)
  if (started === null) return null
  if (check.status === `completed`) {
    const completed = msOf(check.completedAt)
    return completed === null ? null : formatCheckDuration(completed - started)
  }
  if (check.status === `in_progress`) {
    const at = typeof now === `string` ? Date.parse(now) : now.getTime()
    return formatCheckDuration(at - started)
  }
  return null
}

export function checkGlyph(check: Pick<PrCheckLike, `status` | `conclusion`>): {
  glyph: CheckGlyph
  tone: CheckTone
} {
  if (check.status === `queued`) return { glyph: `ci-queued`, tone: `muted` }
  if (check.status !== `completed`) return { glyph: `ci-running`, tone: `muted` }
  if (isFailingCheck(check)) return { glyph: `ci-failed`, tone: `red` }
  if (check.conclusion === `success`) return { glyph: `ci-passed`, tone: `green` }
  return { glyph: `ci-skipped`, tone: `muted` }
}

const GLYPH_ORDER: Record<CheckGlyph, number> = {
  "ci-failed": 0,
  "ci-running": 1,
  "ci-queued": 2,
  "ci-passed": 3,
  "ci-skipped": 4,
}

const byCodePoint = (a: string, b: string): number => (a < b ? -1 : a > b ? 1 : 0)

/** The `…` menu's Checks rows: failed, running, queued, passed, skipped;
 *  ties by name (code-point order). */
export function checksList(checks: readonly PrCheckRowLike[], now: Date | string): PrCheckListRow[] {
  return checks
    .map((check) => ({
      name: check.name,
      ...checkGlyph(check),
      duration: checkDuration(check, now),
      url: check.detailsUrl || null,
    }))
    .sort((a, b) => GLYPH_ORDER[a.glyph] - GLYPH_ORDER[b.glyph] || byCodePoint(a.name, b.name))
}

/** The Checks submenu entry's glyph + value; null = no rows (no entry). */
export function checksSummary(
  checks: readonly PrCheckLike[]
): { glyph: CheckGlyph; tone: CheckTone; value: string } | null {
  const state = aggregateChecksState(checks)
  const fill = (template: string, count: number) => template.replace(`{count}`, String(count))
  switch (state) {
    case `none`:
      return null
    case `failure`: {
      // #EXP-2973: the ONE failing check by name, several as a count.
      const failing = checks.filter(isFailingCheck)
      const value =
        failing.length === 1
          ? PR_CHECKS_COPY.summary.failed.replace(`{name}`, () => failing[0]!.name)
          : fill(PR_CHECKS_COPY.summary.failing, failing.length)
      return { glyph: `ci-failed`, tone: `red`, value }
    }
    case `pending`:
      return {
        glyph: `ci-running`,
        tone: `muted`,
        value: fill(PR_CHECKS_COPY.summary.running, checks.filter(isPendingCheck).length),
      }
    case `success`:
      return { glyph: `ci-passed`, tone: `green`, value: fill(PR_CHECKS_COPY.summary.passed, checks.length) }
  }
}

/** #EXP-2994 (FIRST): `First · Ann`, the name when known: the Checks
 *  submenu's leading line, the run page's chip, a waiting run's list meta. */
export function checksFirstText(by: string | null): string {
  return by ? PR_CHECKS_COPY.firstBy.replace(`{name}`, by) : PR_CHECKS_COPY.first
}

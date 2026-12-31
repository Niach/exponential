import { identifierMatch } from "@/lib/identifier-aliases"
import { and, desc, eq, gt, inArray, isNull, lt, lte, ne, or, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { approvalAfterRetarget } from "@/lib/merge-train/approval"
import {
  boards,
  issueEvents,
  issueRelations,
  issues,
  issueStatuses,
  pullRequestIssues,
  pullRequests,
  repositories,
  sessionIssues,
  sessions,
  teams,
} from "@/db/schema"
import {
  CATEGORY_ANCHOR,
  type IssueStatus,
  type IssueStatusCategory,
} from "@/lib/domain"
import { applyStatusDerivations } from "@/lib/status-derivations"
import { branchIdentifier, prLinks } from "@exp/domain-contract/issue-lifecycle"
import { generateTxId } from "@/lib/trpc"
import { recordIssueEvent } from "@/lib/integrations/activity"
import { emitEventInTx } from "@/lib/events"
import type { IssueEventOrigin } from "@/lib/integrations/event-origin"
import { syncDuplicateMirror } from "@/lib/issue-relations"
import { fireAndForgetPrNotify } from "@/lib/integrations/notifications"
import { BUS_COPY, busLine } from "@/lib/sessions/bus"
import { postSystemCard } from "@/lib/sessions/messages"
import type { Tx } from "@/lib/sessions/tx"
import { fireWatches, WATCH_COPY } from "@/lib/sessions/watches"
import { forgeFor, type Forge, type ForgeRepo } from "@/lib/ecode/forge"
import {
  isRepoDefaultBranch,
  LIVE_PR_STATES,
  loadRepoDefaultBranches,
} from "@/lib/pr-merge-guard"

// EXP-1291: the PR model's state writer. ALL PR and branch state lives on
// `pull_requests` (+ `pull_request_issues`, the issues a PR closes); `issues`
// carries none. Every path that learns a PR's state (pr_open, the merge and
// close paths, the GitHub webhook, the GITHUB_POLLING poller) funnels
// through here, so the linked issues get the team's PR automation, the
// pr_opened/pr_merged issue events, the notifications and the chat's
// event card exactly once (each transition is an atomic claim, REV-48).
// Merging NEVER ends a session (EXP-1291 dropped EXP-498's merge sweep).

export type PullRequestRow = typeof pullRequests.$inferSelect

/** #EXP-1614: the forge's clock of the last applied PR state. */
function providerUpdated(at: Date): { providerUpdatedAt: Date } {
  return { providerUpdatedAt: at }
}

/** `owner/repo` out of a GitHub PR URL, or `team/name` out of an eCode one
 *  (`/t/<team>/repos/<name>/pulls/<n>`, #EXP-1616). */
export function repoFromPrUrl(prUrl: string): string | null {
  const match = prUrl.match(/github\.com\/([^/]+\/[^/]+)\/pull\/\d+/)
  if (match) return match[1]!
  const ecode = prUrl.match(/\/t\/([^/]+)\/repos\/([^/]+)\/pulls\/\d+$/)
  return ecode ? `${ecode[1]}/${ecode[2]}` : null
}

// Parse a team issue identifier ("MET-12") out of a PR head-branch name.
// Matches the launcher's `exp/<IDENTIFIER>` convention and any custom prefix
// (e.g. `feature/MET-12`) by anchoring on the trailing `<IDENT>-<number>` tail
// (EXP-1706: the fixture's `links` rule, `branchIdentifier`).
export function parseIssueIdentifierFromBranch(branch: string): string | null {
  return branchIdentifier(branch)
}

// Resolve an issue by (the repo's teams + head branch), for the webhook's
// out-of-band PR linking. The SAME GitHub repo may be registered by several
// teams and board prefixes are not unique, so on ambiguity we REFUSE to link
// (REV-22). EXP-57: a retired identifier (cross-board move) matches through
// its board_moved event, team-scoped.
export async function findIssueIdByBranch(
  teamIds: readonly string[],
  branch: string
): Promise<string | null> {
  const identifier = parseIssueIdentifierFromBranch(branch)
  return identifier ? findIssueIdByIdentifier(teamIds, identifier) : null
}

/** One identifier across the boards of these teams (those of the repo),
 *  unique across those teams (REV-22). #EXP-2171: a board's repository is
 *  only its DEFAULT, so an issue of any board of the team matches. */
export async function findIssueIdByIdentifier(
  teams: readonly string[],
  identifier: string
): Promise<string | null> {
  const teamIds = [...new Set(teams)]
  if (teamIds.length === 0) return null
  // #EXP-2767: a board's previous prefix names its issue too (exact first:
  // a team holding the identifier now beats another's alias).
  const matched = await db
    .select({ id: issues.id, identifier: issues.identifier })
    .from(issues)
    .where(and(inArray(issues.teamId, teamIds), identifierMatch(identifier), isNull(issues.deletedAt)))
    .limit(4)
  const exact = matched.filter((row) => row.identifier === identifier.toUpperCase())
  const issueRows = (exact.length > 0 ? exact : matched).slice(0, 2)
  if (issueRows.length === 1) return issueRows[0]!.id
  if (issueRows.length > 1) {
    console.warn(
      `pr-sync: identifier ${identifier} matches issues in multiple teams — refusing to link`
    )
    return null
  }
  const movedRows = await db
    .selectDistinct({ issueId: issueEvents.issueId })
    .from(issueEvents)
    .where(
      and(
        // #EXP-2255: a cross-team move rewrote the event's team_id to the
        // new team; the payload's fromTeamId keeps the OLD team's repo
        // matching the branch pushed under the old name.
        or(
          inArray(issueEvents.teamId, teamIds),
          inArray(sql`${issueEvents.payload} ->> 'fromTeamId'`, teamIds)
        ),
        eq(issueEvents.type, `board_moved`),
        sql`${issueEvents.payload} ->> 'fromIdentifier' = ${identifier}`
      )
    )
    .limit(2)
  if (movedRows.length > 1) {
    console.warn(
      `pr-sync: retired identifier ${identifier} matches moved issues in multiple teams — refusing to link`
    )
  }
  return movedRows.length === 1 ? movedRows[0]!.issueId : null
}

/**
 * EXP-1706 (issue-lifecycle.json `links`): the issues an out-of-band PR
 * links: its head branch's ident, every ident of its title prefix and its
 * body's closing lines, each resolved on the boards of the repo's teams. They must share
 * one team (the first resolved one's); the others are dropped.
 */
export async function findPrLinkIssueIds(
  teamIds: readonly string[],
  pr: { head: string; title: string | null; body: string | null }
): Promise<{ teamId: string; issueIds: string[] } | null> {
  const { link } = prLinks({
    issueIds: null,
    branch: pr.head,
    title: pr.title ?? ``,
    body: pr.body ?? ``,
    share: [],
    parents: [],
  })
  const ids: string[] = []
  for (const identifier of link) {
    const id = await findIssueIdByIdentifier(teamIds, identifier)
    if (id && !ids.includes(id)) ids.push(id)
  }
  if (ids.length === 0) return null
  const rows = await db
    .select({ id: issues.id, teamId: issues.teamId })
    .from(issues)
    .where(inArray(issues.id, ids))
  const teamId = rows.find((row) => row.id === ids[0])?.teamId
  if (!teamId) return null
  const sameTeam = new Set(rows.filter((row) => row.teamId === teamId).map((row) => row.id))
  return { teamId, issueIds: ids.filter((id) => sameTeam.has(id)) }
}

// Coding-flow status transitions (EXP-120): an opened PR parks its issue in
// the team's PR-open target (default: the builtin In Review); a merged PR
// moves it to the PR-merge target (default: the builtin Done). Targets are
// per-team configurable, including "do nothing" (EXP-319). NEW-1: the
// session side is fixtures/issue-lifecycle.json, applied by
// lib/sessions/issue-lifecycle.ts through these writers: a WORKER taking
// an issue = `started` (backlog) or `resumed` (in review), its last worker
// dropping it = `unlinked` (back to backlog); those three always target
// the builtins (no team toggle). Explicit human resolutions
// (cancelled/duplicate) and already-reached targets are never overridden,
// so every writer stays idempotent.
const STARTED_FROM_STATUSES = new Set([`backlog`])
const RESUMED_FROM_STATUSES = new Set([`in_review`])
const UNLINKED_FROM_STATUSES = new Set([`in_progress`])
const OPENED_FROM_STATUSES = new Set([`backlog`, `in_progress`])
const MERGED_FROM_STATUSES = new Set([`backlog`, `in_progress`, `in_review`])

export type PrAutomationEvent = `opened` | `merged`
/** The PR events plus the session lifecycle's `started`, `resumed` and
 *  `unlinked` (NEW-1). */
export type IssueAutomationEvent = PrAutomationEvent | `started` | `resumed` | `unlinked`

const ELIGIBLE_FROM: Record<IssueAutomationEvent, Set<string>> = {
  started: STARTED_FROM_STATUSES,
  resumed: RESUMED_FROM_STATUSES,
  unlinked: UNLINKED_FROM_STATUSES,
  opened: OPENED_FROM_STATUSES,
  merged: MERGED_FROM_STATUSES,
}

/** The session lifecycle's events: always on, builtin targets. */
const BUILTIN_ONLY_EVENTS = new Set<IssueAutomationEvent>([`started`, `resumed`, `unlinked`])

// The builtin fallback target per event.
export const PR_AUTOMATION_DEFAULT_KEY: Record<
  IssueAutomationEvent,
  `backlog` | `in_progress` | `in_review` | `done`
> = {
  started: `in_progress`,
  resumed: `in_progress`,
  unlinked: `backlog`,
  opened: `in_review`,
  merged: `done`,
}

// Pure decision core of the PR lifecycle automation. `target` = the
// already-resolved issue_statuses row the team points this event at, or null
// when even the builtin row is missing (the write then degrades to the bare
// anchor and the populate_issue_status_id trigger resolves status_id).
export function planPrAutomationTransition(opts: {
  event: IssueAutomationEvent
  automationEnabled: boolean
  current: { status: string; statusId: string | null }
  target: { id: string; builtinKey: string | null; category: IssueStatusCategory } | null
}): { status: IssueStatus; statusId?: string } | null {
  if (!opts.automationEnabled) return null
  if (!ELIGIBLE_FROM[opts.event].has(opts.current.status)) return null
  // Already parked in the exact target row (a custom target whose anchor
  // sits inside the from-set): repeated deliveries must not re-fire events.
  if (opts.target && opts.current.statusId === opts.target.id) return null
  const anchor = opts.target
    ? (opts.target.builtinKey ?? CATEGORY_ANCHOR[opts.target.category])
    : PR_AUTOMATION_DEFAULT_KEY[opts.event]
  return {
    status: anchor as IssueStatus,
    ...(opts.target ? { statusId: opts.target.id } : {}),
  }
}

type AutomationTarget = {
  id: string
  name: string
  builtinKey: string | null
  category: IssueStatusCategory
}

/** A team's resolved automation for one event: the switch and the target
 *  row. Resolved once per event and handed down to every issue it moves. */
export type ResolvedAutomation = { enabled: boolean; target: AutomationTarget | null }

/** The team's switch + target row for an event (EXP-319). The session
 *  lifecycle's events (`started`, `resumed`, `unlinked`) have no team
 *  setting: always on, the builtin row. */
export async function resolveAutomationTarget(
  tx: Tx,
  teamId: string,
  event: IssueAutomationEvent
): Promise<ResolvedAutomation> {
  let enabled = true
  let configuredStatusId: string | null = null
  if (!BUILTIN_ONLY_EVENTS.has(event)) {
    const opened = event !== `merged`
    const [teamConfig] = await tx
      .select({
        prOpenedStatusId: teams.prOpenedStatusId,
        prOpenedAutomation: teams.prOpenedAutomation,
        prMergedStatusId: teams.prMergedStatusId,
        prMergedAutomation: teams.prMergedAutomation,
      })
      .from(teams)
      .where(eq(teams.id, teamId))
      .limit(1)
    enabled = (opened ? teamConfig?.prOpenedAutomation : teamConfig?.prMergedAutomation) ?? true
    configuredStatusId =
      (opened ? teamConfig?.prOpenedStatusId : teamConfig?.prMergedStatusId) ?? null
  }
  if (!enabled) return { enabled, target: null }
  const targetColumns = {
    id: issueStatuses.id,
    name: issueStatuses.name,
    builtinKey: issueStatuses.builtinKey,
    category: issueStatuses.category,
  }
  let target = configuredStatusId
    ? ((
        await tx
          .select(targetColumns)
          .from(issueStatuses)
          .where(and(eq(issueStatuses.id, configuredStatusId), eq(issueStatuses.teamId, teamId)))
          .limit(1)
      )[0] ?? null)
    : null
  if (!target) {
    target =
      (
        await tx
          .select(targetColumns)
          .from(issueStatuses)
          .where(
            and(
              eq(issueStatuses.teamId, teamId),
              eq(issueStatuses.builtinKey, PR_AUTOMATION_DEFAULT_KEY[event])
            )
          )
          .limit(1)
      )[0] ?? null
  }
  return { enabled, target }
}

// In-transaction status writer for the issue lifecycle: the team's configured
// target for the event (EXP-319, "do nothing" = automation false), the
// shared completedAt/duplicate derivations, and the status_changed event
// marked `automation` (FEED-87). Returns whether the issue moved.
export async function applyPrLifecycleStatusInTx(
  tx: Tx,
  opts: {
    issueId: string
    teamId: string
    actorUserId: string | null
    currentStatus: string
    event: IssueAutomationEvent
    origin?: IssueEventOrigin
    /** The event's automation when the caller already resolved it (a batch
     *  moving many issues resolves the team's target once). */
    automation?: ResolvedAutomation
    /** Extra keys on the status_changed payload (EXP-1350: `resumed`'s
     *  event + chat, read back by the re-apply). */
    payloadExtra?: Record<string, unknown>
  }
): Promise<boolean> {
  const { enabled: automationEnabled, target } =
    opts.automation ?? (await resolveAutomationTarget(tx, opts.teamId, opts.event))
  if (!automationEnabled) return false

  const [fromRow] = await tx
    .select({
      statusId: issues.statusId,
      duplicateOfId: issues.duplicateOfId,
      fromName: issueStatuses.name,
    })
    .from(issues)
    .leftJoin(issueStatuses, eq(issueStatuses.id, issues.statusId))
    .where(eq(issues.id, opts.issueId))
    .limit(1)

  const plan = planPrAutomationTransition({
    event: opts.event,
    automationEnabled,
    current: { status: opts.currentStatus, statusId: fromRow?.statusId ?? null },
    target,
  })
  if (!plan) return false

  const setValues: Record<string, unknown> = { ...plan }
  const previousDuplicateOfId = fromRow?.duplicateOfId ?? null
  applyStatusDerivations(setValues, {
    status: opts.currentStatus,
    duplicateOfId: previousDuplicateOfId,
  })
  await tx.update(issues).set(setValues).where(eq(issues.id, opts.issueId))
  await syncDuplicateMirror(tx, {
    issueId: opts.issueId,
    teamId: opts.teamId,
    actorUserId: opts.actorUserId,
    previousDuplicateOfId,
    nextDuplicateOfId:
      setValues.duplicateOfId === undefined
        ? previousDuplicateOfId
        : (setValues.duplicateOfId as string | null),
  })
  await recordIssueEvent(tx, {
    issueId: opts.issueId,
    teamId: opts.teamId,
    actorUserId: opts.actorUserId,
    ...(opts.origin ? { origin: opts.origin } : {}),
    type: `status_changed`,
    payload: {
      fromStatusId: fromRow?.statusId ?? null,
      toStatusId: target?.id ?? null,
      fromName: fromRow?.fromName ?? null,
      toName: target?.name ?? null,
      ...opts.payloadExtra,
      automation: true,
    },
  })
  return true
}

/** NEW-1: the issues among `issueIds` linked to a live (open/draft) PR. */
export async function withLivePrInTx(tx: Tx, issueIds: string[]): Promise<Set<string>> {
  if (issueIds.length === 0) return new Set()
  const rows = await tx
    .selectDistinct({ issueId: pullRequestIssues.issueId })
    .from(pullRequestIssues)
    .innerJoin(pullRequests, eq(pullRequests.id, pullRequestIssues.pullRequestId))
    .where(
      and(
        inArray(pullRequestIssues.issueId, issueIds),
        inArray(pullRequests.state, [...LIVE_PR_STATES]),
        eq(pullRequestIssues.closes, true)
      )
    )
  return new Set(rows.map((row) => row.issueId))
}

// ── the issue tree + the PR tree (EXP-1334) ─────────────────────────────────

// How far an anchor is along the PR lifecycle; a resolution
// (cancelled/duplicate) never holds a parent back.
const STAGE_RANK: Record<string, number> = {
  backlog: 0,
  in_progress: 1,
  in_review: 2,
  done: 3,
  cancelled: 3,
  duplicate: 3,
}
const EVENT_RANK: Record<PrAutomationEvent, number> = { opened: 2, merged: 3 }
const MAX_TREE_WALK = 10

/** Pure: a sub-issue is at least at the event's stage (its anchor, or it
 *  sits in the team's exact target row: a custom target anchors lower). */
export function subIssueReached(
  event: PrAutomationEvent,
  child: { status: string; statusId: string | null },
  targetId: string | null
): boolean {
  if (targetId && child.statusId === targetId) return true
  return (STAGE_RANK[child.status] ?? 0) >= EVENT_RANK[event]
}

type PrChainRow = Pick<PullRequestRow, `id` | `state` | `basePullRequestId` | `base` | `repositoryId` | `teamId`> & {
  mergedAt?: Date | null
}

const chainCols = {
  id: pullRequests.id,
  state: pullRequests.state,
  basePullRequestId: pullRequests.basePullRequestId,
  base: pullRequests.base,
  repositoryId: pullRequests.repositoryId,
  teamId: pullRequests.teamId,
  mergedAt: pullRequests.mergedAt,
}

/** #FEED-249: is `base` a branch the repo is developed on (the repo's
 *  default, the team's pin, a board pin)? An unknown base (an adopted PR
 *  whose base was never read) or a repo without a row keeps the old answer:
 *  yes. */
async function landsOnDefaultInTx(tx: Tx, pr: Pick<PullRequestRow, `base` | `repositoryId`>): Promise<boolean> {
  if (!pr.base) return true
  const [repo] = await tx
    .select({ teamId: repositories.teamId, fullName: repositories.fullName })
    .from(repositories)
    .where(eq(repositories.id, pr.repositoryId))
    .limit(1)
  if (!repo) return true
  const branches = await loadRepoDefaultBranches(tx, { teamId: repo.teamId, repoFullName: repo.fullName })
  return !branches || isRepoDefaultBranch(branches, pr.base)
}

/** A merged PR is IN the default branch when the bottom of its chain merged
 *  into a branch the repo is developed on, and every PR it was stacked on is
 *  merged and in it (a stack landing bottom-up). #FEED-249: a merge into
 *  any other branch with no PR below (a session branch whose own PR is not
 *  open yet) is held, never landed: `heldMergedAboveInTx` releases it when a
 *  PR of that branch lands. #FEED-207: a PR merged into its parent's branch
 *  AFTER the parent landed never reached the default branch (the branch was
 *  already squashed away): not landed. */
async function prLandedInTx(tx: Tx, pr: PrChainRow): Promise<boolean> {
  let current: PrChainRow | undefined = pr
  for (let depth = 0; current && depth <= MAX_TREE_WALK; depth++) {
    if (current.state !== `merged`) return false
    if (!current.basePullRequestId) return landsOnDefaultInTx(tx, current)
    const parentId: string = current.basePullRequestId
    const child: PrChainRow = current
    ;[current] = await tx.select(chainCols).from(pullRequests).where(eq(pullRequests.id, parentId)).limit(1)
    // The PR below is gone: its branch decides.
    if (!current) return landsOnDefaultInTx(tx, child)
    if (current.state === `merged` && child.mergedAt && current.mergedAt && child.mergedAt > current.mergedAt) return false
  }
  return false
}

/** The merged PRs stacked (transitively) on `pullRequestId` that were held
 *  back until it landed. A live PR in between ends the walk. #FEED-249: a
 *  PR merged into this PR's HEAD branch with no PR below it (merged before
 *  this PR existed, or never linked to it) is held by it too, unless an
 *  earlier landing of that branch already carried it. */
async function heldMergedAboveInTx(tx: Tx, pullRequestId: string): Promise<PullRequestRow[]> {
  const found: PullRequestRow[] = []
  const [start] = await tx.select().from(pullRequests).where(eq(pullRequests.id, pullRequestId)).limit(1)
  if (!start) return found
  let frontier: PullRequestRow[] = [start]
  for (let depth = 0; frontier.length > 0 && depth < MAX_TREE_WALK; depth++) {
    const next: PullRequestRow[] = []
    for (const below of frontier) {
      const stacked = await tx
        .select()
        .from(pullRequests)
        .where(and(eq(pullRequests.basePullRequestId, below.id), eq(pullRequests.state, `merged`)))
      next.push(...stacked)
      if (!below.head) continue
      // The branch's previous landing (another PR with the same head)
      // already carried what merged into it before.
      const [previous] = await tx
        .select({ mergedAt: pullRequests.mergedAt })
        .from(pullRequests)
        .where(
          and(
            eq(pullRequests.repositoryId, below.repositoryId),
            eq(pullRequests.head, below.head),
            eq(pullRequests.state, `merged`),
            ne(pullRequests.id, below.id),
            below.mergedAt ? lt(pullRequests.mergedAt, below.mergedAt) : sql`true`
          )
        )
        .orderBy(desc(pullRequests.mergedAt))
        .limit(1)
      const byBranch = await tx
        .select()
        .from(pullRequests)
        .where(
          and(
            eq(pullRequests.repositoryId, below.repositoryId),
            eq(pullRequests.base, below.head),
            isNull(pullRequests.basePullRequestId),
            eq(pullRequests.state, `merged`),
            ...(below.mergedAt ? [lte(pullRequests.mergedAt, below.mergedAt)] : []),
            ...(previous?.mergedAt ? [gt(pullRequests.mergedAt, previous.mergedAt)] : [])
          )
        )
      next.push(...byBranch.filter((row) => row.id !== below.id))
    }
    const seen = new Set(found.map((row) => row.id))
    frontier = next.filter((row, i) => !seen.has(row.id) && next.findIndex((other) => other.id === row.id) === i)
    found.push(...frontier)
  }
  return found
}

/** A merged PR is in the default branch: its issues and those of every
 *  merged PR held above it take the team's merge automation (idempotent:
 *  an issue already at the target never moves or re-fires). */
async function applyLandedInTx(
  tx: Tx,
  pr: Pick<PullRequestRow, `id` | `teamId`>,
  actorUserId: string | null
): Promise<string[]> {
  const held = await heldMergedAboveInTx(tx, pr.id)
  const rows = await tx
    .select({ id: pullRequestIssues.issueId })
    .from(pullRequestIssues)
    .where(
      and(inArray(pullRequestIssues.pullRequestId, [pr.id, ...held.map((row) => row.id)]), eq(pullRequestIssues.closes, true))
    )
  return applyPrEventToIssuesInTx(tx, {
    teamId: pr.teamId,
    issueIds: rows.map((row) => row.id),
    event: `merged`,
    actorUserId,
  })
}

/** The last status a PERSON set on an issue (a status_changed not marked
 *  `automation`), or null. */
async function lastManualStatusAtInTx(tx: Tx, issueId: string): Promise<Date | null> {
  const [row] = await tx
    .select({ at: issueEvents.createdAt })
    .from(issueEvents)
    .where(
      and(
        eq(issueEvents.issueId, issueId),
        eq(issueEvents.type, `status_changed`),
        sql`(${issueEvents.payload} ->> 'automation') IS DISTINCT FROM 'true'`
      )
    )
    .orderBy(desc(issueEvents.createdAt))
    .limit(1)
  return row?.at ?? null
}

/** Pure (#FEED-236): a PR's event still carries a parent only when it is
 *  newer than the last status a person set on it (opened: the link's
 *  write; merged: the landing). A person's move outranks an older PR. */
export function carrierOutranksPerson(
  event: PrAutomationEvent,
  carrier: { linkedAt: Date | null; mergedAt: Date | null },
  manualAt: Date | null
): boolean {
  if (!manualAt) return true
  const at = event === `opened` ? carrier.linkedAt : carrier.mergedAt
  return at != null && at > manualAt
}

/** A PR linking the parent carries the event (live/merged for `opened`,
 *  landed for `merged`) and is newer than a person's last move on it
 *  (#FEED-236): only then may it roll up. */
async function parentCarriedInTx(tx: Tx, parentId: string, event: PrAutomationEvent): Promise<boolean> {
  const prs = await tx
    .select({ ...chainCols, linkedAt: pullRequestIssues.updatedAt })
    .from(pullRequestIssues)
    .innerJoin(pullRequests, eq(pullRequests.id, pullRequestIssues.pullRequestId))
    .where(and(eq(pullRequestIssues.issueId, parentId), eq(pullRequestIssues.closes, true)))
  if (prs.length === 0) return false
  const manualAt = await lastManualStatusAtInTx(tx, parentId)
  for (const pr of prs) {
    if (!carrierOutranksPerson(event, pr, manualAt)) continue
    if (event === `opened` ? pr.state !== `closed` : await prLandedInTx(tx, pr)) return true
  }
  return false
}

/** Sub-issues (canonical `parent` rows read parent → child) per parent. */
async function subIssuesOfInTx(tx: Tx, parentIds: string[]): Promise<Map<string, string[]>> {
  const map = new Map<string, string[]>()
  if (parentIds.length === 0) return map
  const rows = await tx
    .select({ parent: issueRelations.issueId, child: issueRelations.relatedIssueId })
    .from(issueRelations)
    .where(and(eq(issueRelations.type, `parent`), inArray(issueRelations.issueId, parentIds)))
  for (const row of rows) map.set(row.parent, [...(map.get(row.parent) ?? []), row.child])
  return map
}

/**
 * EXP-1334: move a PR event's issues, respecting the issue tree. A plain
 * issue moves at once; a PARENT moves only once every sub-issue linked to the
 * same PR or chat has reached the stage (its sub-issues are never moved for
 * it). Each move then re-checks the mover's own parents (linked to a PR that
 * carries the event), so a parent held back follows its last sub-issue.
 */
export async function applyPrEventToIssuesInTx(
  tx: Tx,
  opts: {
    teamId: string
    issueIds: string[]
    event: PrAutomationEvent
    actorUserId: string | null
    origin?: IssueEventOrigin
  }
): Promise<string[]> {
  if (opts.issueIds.length === 0) return []
  // One resolve per event: a team that switched the automation off moves
  // nothing, so no issue or sub-issue is ever read for it.
  const automation = await resolveAutomationTarget(tx, opts.teamId, opts.event)
  if (!automation.enabled) return []
  const { target } = automation
  const moved: string[] = []
  const tried = new Set<string>()

  const statusOf = async (ids: string[]) =>
    ids.length === 0
      ? []
      : tx
          .select({ id: issues.id, status: issues.status, statusId: issues.statusId })
          .from(issues)
          .where(and(inArray(issues.id, ids), eq(issues.teamId, opts.teamId)))

  const move = async (issue: { id: string; status: string }) => {
    tried.add(issue.id)
    const applied = await applyPrLifecycleStatusInTx(tx, {
      issueId: issue.id,
      teamId: opts.teamId,
      actorUserId: opts.actorUserId,
      currentStatus: issue.status,
      event: opts.event,
      automation,
      ...(opts.origin ? { origin: opts.origin } : {}),
    })
    if (applied) moved.push(issue.id)
    return applied
  }

  /** EXP-1706 (issue-lifecycle.json `links`): an issue with sub-issues is
   *  never a closing link: it moves only once EVERY sub-issue reached the
   *  stage (it rolls up), and only while a PR carrying the event links it. */
  const ready = async (parentId: string, children: string[]): Promise<boolean> => {
    if (!(await parentCarriedInTx(tx, parentId, opts.event))) return false
    const rows = await statusOf(children)
    return rows.every((row) => subIssueReached(opts.event, row, target?.id ?? null))
  }

  // 1. The event's own issues: plain ones first, then parents bottom-up.
  const own = await statusOf([...new Set(opts.issueIds)])
  const childrenOf = await subIssuesOfInTx(
    tx,
    own.map((row) => row.id)
  )
  const pending = own.filter((row) => childrenOf.has(row.id))
  for (const row of own) if (!childrenOf.has(row.id)) await move(row)
  for (let pass = 0; pending.length > 0 && pass <= MAX_TREE_WALK; pass++) {
    let progressed = false
    for (const row of [...pending]) {
      if (!(await ready(row.id, childrenOf.get(row.id)!))) continue
      const [fresh] = await statusOf([row.id])
      if (fresh) await move(fresh)
      pending.splice(pending.indexOf(row), 1)
      progressed = true
    }
    if (!progressed) break
  }

  // 2. Up the tree: the parents of what moved follow when they are ready.
  let frontier = [...moved]
  for (let depth = 0; frontier.length > 0 && depth < MAX_TREE_WALK; depth++) {
    const parentRows = await tx
      .select({ parent: issueRelations.issueId })
      .from(issueRelations)
      .where(and(eq(issueRelations.type, `parent`), inArray(issueRelations.relatedIssueId, frontier)))
    const parents = [...new Set(parentRows.map((row) => row.parent))].filter((id) => !tried.has(id))
    const kids = await subIssuesOfInTx(tx, parents)
    const next: string[] = []
    for (const parentId of parents) {
      if (!(await ready(parentId, kids.get(parentId) ?? []))) continue
      const [fresh] = await statusOf([parentId])
      if (fresh && (await move(fresh))) next.push(parentId)
    }
    frontier = next
  }
  return moved
}

// ── reads ───────────────────────────────────────────────────────────────────

export async function loadPullRequest(id: string): Promise<PullRequestRow | null> {
  const [row] = await db.select().from(pullRequests).where(eq(pullRequests.id, id)).limit(1)
  return row ?? null
}

export async function loadPullRequestByUrl(url: string): Promise<PullRequestRow | null> {
  const [row] = await db.select().from(pullRequests).where(eq(pullRequests.url, url)).limit(1)
  return row ?? null
}

export async function loadPullRequestByNumber(
  repositoryId: string,
  number: number
): Promise<PullRequestRow | null> {
  const [row] = await db
    .select()
    .from(pullRequests)
    .where(and(eq(pullRequests.repositoryId, repositoryId), eq(pullRequests.number, number)))
    .limit(1)
  return row ?? null
}

/** The live PR on `head` in this repository (the idempotent `pr_open`). */
export async function loadLivePullRequestByHead(
  repositoryId: string,
  head: string
): Promise<PullRequestRow | null> {
  const [row] = await db
    .select()
    .from(pullRequests)
    .where(
      and(
        eq(pullRequests.repositoryId, repositoryId),
        eq(pullRequests.head, head),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
    .orderBy(desc(pullRequests.createdAt))
    .limit(1)
  return row ?? null
}

/** Every live PR linked to the issue, newest first, with how many issues
 *  each links and whether the issue's assigned tree session opened it
 *  (FEED-111: a chat-level PR links the root's issues too, so newest-first
 *  alone picks the wrong one; `pickIssuePullRequest` ranks these). */
export async function livePullRequestsForIssue(
  issueId: string
): Promise<{ pr: PullRequestRow; linkedIssues: number; assigned: boolean }[]> {
  const rows = await db
    .select({ pr: pullRequests })
    .from(pullRequestIssues)
    .innerJoin(pullRequests, eq(pullRequests.id, pullRequestIssues.pullRequestId))
    .where(
      and(
        eq(pullRequestIssues.issueId, issueId),
        inArray(pullRequests.state, [...LIVE_PR_STATES]),
        eq(pullRequestIssues.closes, true)
      )
    )
    .orderBy(desc(pullRequests.createdAt))
  if (rows.length === 0) return []
  const counts = await db
    .select({ pullRequestId: pullRequestIssues.pullRequestId, n: sql<number>`count(*)::int` })
    .from(pullRequestIssues)
    .where(and(inArray(pullRequestIssues.pullRequestId, rows.map((row) => row.pr.id)), eq(pullRequestIssues.closes, true)))
    .groupBy(pullRequestIssues.pullRequestId)
  // NEW-48: a session_issues row sits on the session that HOLDS the issue
  // (NEW-1), so the PR that session opened is the issue's own.
  const assignees = await db
    .select({ sessionId: sessionIssues.sessionId })
    .from(sessionIssues)
    .where(eq(sessionIssues.issueId, issueId))
  const linked = new Map(counts.map((row) => [row.pullRequestId, Number(row.n)]))
  const assigned = new Set(assignees.map((row) => row.sessionId))
  return rows.map(({ pr }) => ({
    pr,
    linkedIssues: linked.get(pr.id) ?? 1,
    assigned: pr.sessionId != null && assigned.has(pr.sessionId),
  }))
}

/** A session's newest live PR: one it opened, else its chat's newest. */
export async function newestLivePullRequestForSession(session: {
  id: string
  rootId: string
}): Promise<PullRequestRow | null> {
  const newest = async (where: ReturnType<typeof eq>) => {
    const [row] = await db
      .select()
      .from(pullRequests)
      .where(and(where, inArray(pullRequests.state, [...LIVE_PR_STATES])))
      .orderBy(desc(pullRequests.createdAt))
      .limit(1)
    return row ?? null
  }
  return (
    (await newest(eq(pullRequests.sessionId, session.id))) ??
    (await newest(eq(pullRequests.rootSessionId, session.rootId)))
  )
}

/** The live PRs of one repository (the base inference's candidates). */
export async function livePullRequestsOfRepo(repositoryId: string): Promise<PullRequestRow[]> {
  return db
    .select()
    .from(pullRequests)
    .where(
      and(eq(pullRequests.repositoryId, repositoryId), inArray(pullRequests.state, [...LIVE_PR_STATES]))
    )
}

/** The live PRs of a chat (root), for the PR body sync. */
export async function livePullRequestsOfRoot(rootSessionId: string): Promise<PullRequestRow[]> {
  return db
    .select()
    .from(pullRequests)
    .where(
      and(
        eq(pullRequests.rootSessionId, rootSessionId),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
}

export async function linkedIssueIds(pullRequestId: string): Promise<string[]> {
  const rows = await db
    .select({ issueId: pullRequestIssues.issueId })
    .from(pullRequestIssues)
    .where(and(eq(pullRequestIssues.pullRequestId, pullRequestId), eq(pullRequestIssues.closes, true)))
  return rows.map((row) => row.issueId)
}

/**
 * The live PR (same repository) whose head is `base`: what a PR on that base
 * is stacked on. A branch the repo is developed on is never a stack parent,
 * even while a PR FROM it is open (a `develop → main` release PR).
 */
export async function resolveBasePullRequestId(
  database: Pick<typeof db, `select`>,
  opts: {
    teamId: string
    repositoryId: string
    repoFullName: string
    base: string
    selfId?: string | null
  }
): Promise<string | null> {
  const [parent] = await database
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(
      and(
        eq(pullRequests.repositoryId, opts.repositoryId),
        eq(pullRequests.head, opts.base),
        inArray(pullRequests.state, [...LIVE_PR_STATES]),
        ...(opts.selfId ? [ne(pullRequests.id, opts.selfId)] : [])
      )
    )
    .orderBy(desc(pullRequests.createdAt))
    .limit(1)
  if (!parent) return null
  const defaults = await loadRepoDefaultBranches(database, {
    teamId: opts.teamId,
    repoFullName: opts.repoFullName,
  })
  return isRepoDefaultBranch(defaults, opts.base) ? null : parent.id
}

// ── writes ──────────────────────────────────────────────────────────────────

type IssueLinkRow = { id: string; teamId: string; status: string }

/**
 * Link issues to a PR (`pull_request_issues`, insert-only): every NEWLY
 * linked one records `pr_opened` and takes the team's PR-open automation (a
 * merged PR's newly linked issue takes the merge automation instead, once
 * that PR is in the default branch). EXP-1334: parents wait for their
 * sub-issues (`applyPrEventToIssuesInTx`). Issues of another team are
 * skipped. Returns the newly linked ids.
 */
export async function linkPullRequestIssuesInTx(
  tx: Tx,
  pr: Pick<PullRequestRow, `id` | `teamId` | `url` | `number` | `head` | `state` | `basePullRequestId` | `base` | `repositoryId` | `mergedAt`>,
  issueIds: string[],
  actor: { userId: string | null; origin?: IssueEventOrigin },
  /** EXP-1706: ids the opener NAMED: a reference row (`pr unlink`) among
   *  them closes again. */
  revive: readonly string[] = []
): Promise<string[]> {
  if (issueIds.length === 0) return []
  const rows: IssueLinkRow[] = await tx
    .select({ id: issues.id, teamId: issues.teamId, status: issues.status })
    .from(issues)
    // #EXP-1797: a trashed issue never gains a new PR link.
    .where(and(inArray(issues.id, issueIds), eq(issues.teamId, pr.teamId), isNull(issues.deletedAt)))
  if (rows.length === 0) return []
  const inserted = await tx
    .insert(pullRequestIssues)
    .values(rows.map((row) => ({ pullRequestId: pr.id, issueId: row.id, teamId: pr.teamId })))
    .onConflictDoNothing()
    .returning({ issueId: pullRequestIssues.issueId })
  const named = rows.map((row) => row.id).filter((id) => revive.includes(id))
  const revived = named.length
    ? await tx
        .update(pullRequestIssues)
        .set({ closes: true, updatedAt: new Date() })
        .where(
          and(
            eq(pullRequestIssues.pullRequestId, pr.id),
            inArray(pullRequestIssues.issueId, named),
            eq(pullRequestIssues.closes, false)
          )
        )
        .returning({ issueId: pullRequestIssues.issueId })
    : []
  const fresh = new Set([...inserted, ...revived].map((row) => row.issueId))
  const linked: string[] = []
  for (const row of rows) {
    if (!fresh.has(row.id)) continue
    linked.push(row.id)
    await recordIssueEvent(tx, {
      issueId: row.id,
      teamId: pr.teamId,
      actorUserId: actor.userId,
      ...(actor.origin ? { origin: actor.origin } : {}),
      type: `pr_opened`,
      payload: { prUrl: pr.url, prNumber: pr.number, branch: pr.head },
    })
  }
  const merged = pr.state === `merged`
  // A merged PR still stacked on an unmerged one is not in the default
  // branch yet: its issues wait for the stack's bottom to land.
  if (!merged || (await prLandedInTx(tx, pr))) {
    await applyPrEventToIssuesInTx(tx, {
      teamId: pr.teamId,
      issueIds: linked,
      event: merged ? `merged` : `opened`,
      actorUserId: actor.userId,
      ...(actor.origin ? { origin: actor.origin } : {}),
    })
  }
  return linked
}

export interface RecordOpenedArgs {
  teamId: string
  rootSessionId: string | null
  sessionId: string | null
  repositoryId: string
  repoFullName: string
  number: number
  url: string
  title: string | null
  head: string
  base: string
  draft?: boolean
  issueIds: string[]
  /** EXP-1706: the ids the opener named explicitly (revive references). */
  reviveIssueIds?: string[]
  actorUserId: string | null
  actorViaAgent?: boolean
  githubActorUserId?: string | null
  origin?: IssueEventOrigin
}

/**
 * A PR is open on GitHub: upsert its row (by url; a known row keeps its
 * chat and opener, a closed one reopens), recompute its stack parent, link
 * the issues and, the first time the row exists, post the chat's
 * `pr_opened` card. Notifications fire post-commit for the newly linked
 * issues only, so the pr_open + webhook pair stays single-fire.
 */
/** The payload of the builtin `pr.opened` / `pr.merged` events. */
function prEventPayload(
  pr: Pick<PullRequestRow, `id` | `number` | `url` | `title` | `head` | `base` | `repositoryId` | `sessionId` | `rootSessionId`>,
  issueIds: readonly string[]
) {
  return {
    pullRequestId: pr.id,
    number: pr.number,
    url: pr.url,
    title: pr.title,
    head: pr.head,
    base: pr.base,
    repositoryId: pr.repositoryId,
    sessionId: pr.sessionId,
    rootSessionId: pr.rootSessionId,
    issueIds: [...issueIds],
  }
}

export async function recordPullRequestOpened(
  args: RecordOpenedArgs
): Promise<{ pullRequest: PullRequestRow; created: boolean; linkedIssueIds: string[]; txid: number }> {
  const result = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    const basePullRequestId = await resolveBasePullRequestId(tx, {
      teamId: args.teamId,
      repositoryId: args.repositoryId,
      repoFullName: args.repoFullName,
      base: args.base,
    })
    const state = args.draft ? (`draft` as const) : (`open` as const)
    const [inserted] = await tx
      .insert(pullRequests)
      .values({
        teamId: args.teamId,
        rootSessionId: args.rootSessionId,
        sessionId: args.sessionId,
        repositoryId: args.repositoryId,
        number: args.number,
        url: args.url,
        title: args.title,
        head: args.head,
        base: args.base,
        basePullRequestId,
        state,
      })
      .onConflictDoNothing()
      .returning()
    let pullRequest = inserted
    // The chat whose card announces it: a new row's, or the one this call
    // gives a row the webhook recorded first (it beat pr_open).
    let announceRoot = inserted?.rootSessionId ?? null
    if (!pullRequest) {
      const [existing] = await tx
        .select()
        .from(pullRequests)
        .where(eq(pullRequests.url, args.url))
        .limit(1)
      if (!existing) throw new Error(`pull request ${args.url} vanished mid-write`)
      const [updated] = await tx
        .update(pullRequests)
        .set({
          ...(args.title ? { title: args.title } : {}),
          base: args.base,
          basePullRequestId: basePullRequestId === existing.id ? null : basePullRequestId,
          ...(await baseChanged(tx, existing, args.base)),
          // A known row keeps its chat; a row the webhook created first
          // (it beat pr_open) learns it here.
          rootSessionId: existing.rootSessionId ?? args.rootSessionId,
          sessionId: existing.sessionId ?? args.sessionId,
          ...(existing.state === `closed` ? { state, ...providerUpdated(new Date()) } : {}),
          updatedAt: new Date(),
        })
        .where(eq(pullRequests.id, existing.id))
        .returning()
      pullRequest = updated ?? existing
      if (!existing.rootSessionId) announceRoot = pullRequest.rootSessionId
    }
    const linked = await linkPullRequestIssuesInTx(
      tx,
      pullRequest,
      args.issueIds,
      { userId: args.actorUserId, ...(args.origin ? { origin: args.origin } : {}) },
      args.reviveIssueIds ?? []
    )
    if (inserted) {
      // NEW-2: the builtin `pr.opened` event, once per PR row.
      await emitEventInTx(tx, {
        teamId: pullRequest.teamId,
        name: `pr.opened`,
        payload: prEventPayload(pullRequest, args.issueIds),
        emittedBy: pullRequest.sessionId
          ? { sessionId: pullRequest.sessionId }
          : args.actorUserId
            ? { userId: args.actorUserId }
            : { server: true },
      })
    }
    if (announceRoot) {
      await postSystemCard(tx, announceRoot, {
        kind: `event`,
        event: `pr_opened`,
        pullRequestId: pullRequest.id,
      })
      // NEW-1: the opener's parent and watchers wake on it (the bus).
      const opener = pullRequest.sessionId
        ? (
            await tx
              .select({ id: sessions.id, parentId: sessions.parentId })
              .from(sessions)
              .where(eq(sessions.id, pullRequest.sessionId))
              .limit(1)
          )[0]
        : undefined
      if (opener) {
        await busLine(
          tx,
          opener,
          `pr_opened`,
          BUS_COPY.pr_opened(pullRequest.number, pullRequest.url),
          { waking: true, pullRequestId: pullRequest.id }
        )
      }
    }
    return { pullRequest, created: Boolean(inserted), linkedIssueIds: linked, txid }
  })
  for (const issueId of result.linkedIssueIds) {
    fireAndForgetPrNotify({
      issueId,
      type: `pr_opened`,
      actorUserId: args.actorUserId,
      actorViaAgent: args.actorViaAgent,
      githubActorUserId: args.githubActorUserId ?? null,
    })
  }
  if (result.created || result.linkedIssueIds.length > 0) invalidateOpenPullsLazy(args.teamId)
  return result
}

/** EXP-1244: a linked PR leaves the team's "unlinked" Reviews list. Lazy:
 *  the router module is never this module's load-time dependency. */
function invalidateOpenPullsLazy(teamId: string): void {
  void import(`@/lib/trpc/repositories`)
    .then((mod) => mod.invalidateOpenPulls(teamId))
    .catch(() => {})
}

/**
 * The PR merged (any path: the merge call, the webhook, the poller). The
 * `state <> 'merged'` UPDATE is the claim (REV-48): only its winner records
 * `pr_merged` on every linked issue, applies the team's merge automation,
 * posts the chat's card, notifies and retargets the PRs stacked on it.
 * EXP-1334: a PR merged into ANOTHER PR's branch (stacked) leaves its issues
 * alone; once the stack's bottom lands in the default branch, every merged
 * PR stacked on it takes the merge automation too. `base` = the base the
 * caller saw at merge time (the webhook's `pr.base.ref`, the poller's read):
 * written BEFORE the landed check, so a PR retargeted onto the default
 * branch whose `edited` delivery is late or lost is not held by the stale
 * stack parent it still points at. Never ends a session.
 */
export async function applyPullRequestMerged(opts: {
  pullRequestId: string
  mergedAt?: Date | null
  base?: string | null
  actorUserId?: string | null
  actorViaAgent?: boolean
  githubActorUserId?: string | null
  /** NEW-5: our own merge — delete the head whatever its name, with the
   *  merge's token. Omitted = only an `exp/` head goes (a merge made
   *  outside Exponential, seen by the webhook or the poller). */
  deleteHead?: { token: string; anyBranch: boolean }
  /** The merge train's own landing: its `train_landed` step moves
   *  `merge_state` (and clears the run). Any other merge = `merged` here. */
  trainLanding?: boolean
}): Promise<{ applied: boolean; txid: number | null }> {
  const result = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    const [claimed] = await tx
      .update(pullRequests)
      .set({
        state: `merged`,
        // #EXP-3000: what the train composed once says nothing about a merge elsewhere.
        ...(opts.trainLanding ? {} : { mergeState: `merged` as const, mergeHeadSha: null }),
        mergedAt: opts.mergedAt ?? new Date(),
        updatedAt: new Date(),
      })
      .where(and(eq(pullRequests.id, opts.pullRequestId), ne(pullRequests.state, `merged`)))
      .returning()
    if (!claimed) return { applied: false as const, issueIds: [] as string[], txid: null, pr: null }
    if (opts.base && opts.base !== claimed.base) {
      claimed.basePullRequestId = await writeBaseInTx(tx, claimed, opts.base)
      claimed.base = opts.base
    }
    const linked = await tx
      .select({ id: issues.id })
      .from(pullRequestIssues)
      .innerJoin(issues, eq(issues.id, pullRequestIssues.issueId))
      .where(and(eq(pullRequestIssues.pullRequestId, claimed.id), eq(pullRequestIssues.closes, true)))
    for (const issue of linked) {
      await recordIssueEvent(tx, {
        issueId: issue.id,
        teamId: claimed.teamId,
        actorUserId: opts.actorUserId ?? null,
        type: `pr_merged`,
        payload: { prUrl: claimed.url },
      })
    }
    if (await prLandedInTx(tx, claimed)) {
      await applyLandedInTx(tx, claimed, opts.actorUserId ?? null)
    }
    if (claimed.rootSessionId) {
      await postSystemCard(tx, claimed.rootSessionId, {
        kind: `event`,
        event: `pr_merged`,
        pullRequestId: claimed.id,
      })
    }
    // NEW-2: the builtin `pr.merged` event.
    await emitEventInTx(tx, {
      teamId: claimed.teamId,
      name: `pr.merged`,
      payload: prEventPayload(claimed, linked.map((issue) => issue.id)),
      emittedBy: opts.actorUserId ? { userId: opts.actorUserId } : { server: true },
    })
    return { applied: true as const, issueIds: linked.map((issue) => issue.id), txid, pr: claimed }
  })
  if (!result.applied || !result.pr) return { applied: false, txid: null }
  for (const issueId of result.issueIds) {
    fireAndForgetPrNotify({
      issueId,
      type: `pr_merged`,
      actorUserId: opts.actorUserId ?? null,
      actorViaAgent: opts.actorViaAgent,
      githubActorUserId: opts.githubActorUserId ?? null,
    })
  }
  invalidateOpenPullsLazy(result.pr.teamId)
  // EXP-1397: the merging session's untagged topics went out with this PR:
  // stamped with its URL, they leave the chat's still-open bodies.
  const rootId = result.pr.rootSessionId
  if (rootId) {
    try {
      const { tagGuideForMergedPullRequest } = await import(`@/lib/sessions/guide`)
      if (await tagGuideForMergedPullRequest(result.pr)) {
        const { syncPullRequestBodies } = await import(`@/lib/pull-requests`)
        void syncPullRequestBodies(rootId).catch((error: unknown) =>
          console.warn(`[pr-sync] body sync after a merge failed`, error)
        )
      }
    } catch (error) {
      console.warn(`[pr-sync] tagging the Guide after a merge failed`, error)
    }
  }
  // EXP-324: the PRs based on the merged head move onto the default branch,
  // THEN (NEW-5) the head branch itself goes: any branch when the merge was
  // ours (`deleteHead`), only `exp/` ones when it happened outside (webhook,
  // poller). Fire-and-forget: never blocks the webhook or the merge caller.
  void deleteMergedHeadBranch({
    pullRequestId: result.pr.id,
    token: opts.deleteHead?.token ?? null,
    anyBranch: opts.deleteHead?.anyBranch ?? false,
    trainLanding: opts.trainLanding === true,
  })
  return { applied: true, txid: result.txid }
}

/** NEW-5: whether a merged PR's head branch may be deleted on GitHub. Never
 *  a default branch; only `exp/` branches unless `anyBranch` (our own
 *  merge); never while a live PR still sits on it or reuses it as its head
 *  (a native-stack child GitHub restacks itself, a reopened PR). */
export function mergedHeadDeletable(opts: {
  head: string
  anyBranch: boolean
  isDefaultBranch: boolean
  openChildren: number
  liveOnSameHead: boolean
}): boolean {
  const head = opts.head.trim()
  if (!head || opts.isDefaultBranch) return false
  if (!opts.anyBranch && !head.startsWith(`exp/`)) return false
  return opts.openChildren === 0 && !opts.liveOnSameHead
}

/**
 * NEW-5: delete a merged PR's head branch on GitHub, after its children were
 * retargeted (EXP-324) so nothing still rests on it. Best effort: every
 * failure logs and nothing throws — a merge never fails over its branch.
 * `token` = the installation token the merge used; resolved when omitted.
 */
export async function deleteMergedHeadBranch(opts: {
  pullRequestId: string
  token?: string | null
  anyBranch?: boolean
  /** #EXP-1711: the train landed it (see `retargetChildrenOfMergedPr`). */
  trainLanding?: boolean
}): Promise<`deleted` | `gone` | `kept` | `failed`> {
  try {
    await retargetChildrenOfMergedPr(opts.pullRequestId, { trainLanding: opts.trainLanding === true })
  } catch (err) {
    console.error(`retargetChildrenOfMergedPr failed:`, err)
  }
  try {
    const merged = await loadPullRequest(opts.pullRequestId)
    if (!merged || merged.state !== `merged` || !merged.head) return `kept`
    const repo = repoFromPrUrl(merged.url)
    if (!repo) return `kept`
    if (!opts.anyBranch && !merged.head.startsWith(`exp/`)) return `kept`
    const defaults = await loadRepoDefaultBranches(db, { teamId: merged.teamId, repoFullName: repo })
    const { forge, at } = await forgeOfPr(merged.repositoryId, repo, opts.token)
    const forgeDefault = await forge.defaultBranch(at).catch(() => null)
    if (at.token == null) return `kept`
    const [children, sameHead] = await Promise.all([
      forge.listOpenByBase(at, merged.head),
      loadLivePullRequestByHead(merged.repositoryId, merged.head),
    ])
    const deletable = mergedHeadDeletable({
      head: merged.head,
      anyBranch: opts.anyBranch ?? false,
      isDefaultBranch: isRepoDefaultBranch(defaults, merged.head) || merged.head === forgeDefault,
      openChildren: children.length,
      liveOnSameHead: sameHead != null && sameHead.id !== merged.id,
    })
    if (!deletable) return `kept`
    return await forge.deleteBranch(at, merged.head)
  } catch (err) {
    console.error(`deleting the merged head of ${opts.pullRequestId} failed:`, err)
    return `failed`
  }
}

/** Closed without merging (live → closed). Posts the chat's card. */
export async function applyPullRequestClosed(opts: {
  pullRequestId: string
}): Promise<{ applied: boolean; txid: number | null }> {
  const closed = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    const [claimed] = await tx
      .update(pullRequests)
      .set({ state: `closed`, updatedAt: new Date() })
      .where(
        and(
          eq(pullRequests.id, opts.pullRequestId),
          inArray(pullRequests.state, [...LIVE_PR_STATES])
        )
      )
      .returning()
    if (!claimed) return { applied: false, txid: null }
    if (claimed.rootSessionId) {
      await postSystemCard(tx, claimed.rootSessionId, {
        kind: `event`,
        event: `pr_closed`,
        pullRequestId: claimed.id,
      })
    }
    // #NEW-49: every watch on the PR fires (its CI can no longer settle).
    await fireWatches(tx, { kind: `pr_closed`, subjectId: claimed.id, text: WATCH_COPY.prClosed(claimed.number) })
    return { applied: true, txid }
  })
  // Nobody waits for its checks any more; the clock's sweep catches the rest.
  if (closed.applied) {
    await import(`@/lib/ci/runs`)
      .then((ci) => ci.cancelStaleJobs(new Date(), { pullRequestId: opts.pullRequestId }))
      .catch((err) => console.error(`[ci] stopping the runs of closed pull request ${opts.pullRequestId} failed`, err))
  }
  return closed
}

/** Reopened on GitHub (closed → open/draft), with its live base. */
export async function applyPullRequestReopened(opts: {
  pullRequestId: string
  base?: string | null
  draft?: boolean
  /** The delivery's `updated_at` (the forge's clock); omitted = now. */
  providerUpdatedAt?: Date
}): Promise<void> {
  await db.transaction(async (tx) => {
    await generateTxId(tx)
    const [row] = await tx
      .update(pullRequests)
      .set({
        state: opts.draft ? `draft` : `open`,
        ...providerUpdated(opts.providerUpdatedAt ?? new Date()),
        updatedAt: new Date(),
      })
      .where(and(eq(pullRequests.id, opts.pullRequestId), eq(pullRequests.state, `closed`)))
      .returning()
    if (row && opts.base) await writeBaseInTx(tx, row, opts.base)
  })
}

/** GitHub's draft flag (live rows only). EXP-1418: written only when it
 *  differs (every pull_request delivery carries it); returns the flipped
 *  row's root, or null when nothing changed. */
export async function applyPullRequestDraft(opts: {
  pullRequestId: string
  draft: boolean
  /** The forge's `updated_at` of this state, stored as `provider_updated_at`
   *  (omitted = now: our own flip). */
  providerUpdatedAt?: Date
  /** A generic delivery's `updated_at`: the row flips only when its last
   *  applied PR state (`provider_updated_at`, never the row's `updated_at`,
   *  which any write moves) is no newer (an older delivery never wins). */
  notBefore?: Date
}): Promise<{ rootSessionId: string | null } | null> {
  const [row] = await db
    .update(pullRequests)
    .set({
      state: opts.draft ? `draft` : `open`,
      ...providerUpdated(opts.providerUpdatedAt ?? opts.notBefore ?? new Date()),
      updatedAt: new Date(),
    })
    .where(
      and(
        eq(pullRequests.id, opts.pullRequestId),
        eq(pullRequests.state, opts.draft ? `open` : `draft`),
        opts.notBefore
          ? or(isNull(pullRequests.providerUpdatedAt), lte(pullRequests.providerUpdatedAt, opts.notBefore))
          : undefined
      )
    )
    .returning({ rootSessionId: pullRequests.rootSessionId })
  return row ?? null
}

/** #FEED-307 (merge-train.json READINESS): a new base voids the stack ask and
 *  every required check that started before it, and the approval
 *  (`approvalAfterRetarget`). */
async function baseChanged(tx: Tx, pr: Pick<PullRequestRow, `id` | `base`>, to: string): Promise<Partial<PullRequestRow>> {
  return pr.base === to ? {} : { mergeBaseChangedAt: new Date(), mergeWithStack: false, ...(await approvalAfterRetarget(tx, pr.id, to)) }
}

/** Stores `base` and the live PR it sits on; returns that stack parent. */
async function writeBaseInTx(
  tx: Tx,
  row: Pick<PullRequestRow, `id` | `teamId` | `repositoryId` | `url` | `base`>,
  base: string
): Promise<string | null> {
  const repoFullName = repoFromPrUrl(row.url) ?? ``
  const basePullRequestId = await resolveBasePullRequestId(tx, {
    teamId: row.teamId,
    repositoryId: row.repositoryId,
    repoFullName,
    base,
    selfId: row.id,
  })
  await tx
    .update(pullRequests)
    .set({ base, basePullRequestId, ...(await baseChanged(tx, row, base)), updatedAt: new Date() })
    .where(eq(pullRequests.id, row.id))
  return basePullRequestId
}

/** A PR's base changed (our retarget, github.com, GitHub's own restack):
 *  store it and the open PR it now sits on. A MERGED PR whose corrected base
 *  lands it in the default branch (the `edited` delivery arrived after
 *  `closed`, or the merge was recorded off a stale base) releases the
 *  issues its merge held back, its own and those held above it. */
export async function applyPullRequestBase(opts: {
  pullRequestId: string
  base: string
}): Promise<{ txid: number }> {
  const result = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    const [row] = await tx
      .select()
      .from(pullRequests)
      .where(eq(pullRequests.id, opts.pullRequestId))
      .limit(1)
    if (!row || row.base === opts.base) return { txid, changed: false }
    const basePullRequestId = await writeBaseInTx(tx, row, opts.base)
    if (row.state === `merged` && (await prLandedInTx(tx, { ...row, base: opts.base, basePullRequestId }))) {
      await applyLandedInTx(tx, row, null)
    }
    return { txid, changed: true }
  })
  // #FEED-307: the runs before the retarget no longer count; plan them again.
  if (result.changed) {
    const { onPullRequestRetargeted } = await import(`@/lib/ci/triggers`)
    onPullRequestRetargeted({ pullRequestId: opts.pullRequestId })
  }
  return { txid: result.txid }
}

/**
 * Retarget every live PR based on a just-merged PR's head onto the branch
 * the team develops on (EXP-324). Best-effort and idempotent: every bail-out
 * is silent, one failed child never blocks the rest. EXP-1248: a child
 * GitHub holds in a native stack is skipped (GitHub restacks it itself, and
 * our PATCH could unstack it); its new base arrives as an `edited` webhook.
 * #EXP-1711 (`trainLanding`): the train CLOSES a landed PR, so GitHub never
 * restacks and refuses a member's new base: the child is unstacked first.
 */
export async function retargetChildrenOfMergedPr(
  pullRequestId: string,
  /** #FEED-252: only these PR numbers (the ones its landing stranded). */
  opts: { trainLanding?: boolean; only?: ReadonlySet<number> } = {}
): Promise<void> {
  const merged = await loadPullRequest(pullRequestId)
  if (!merged) return
  const repo = repoFromPrUrl(merged.url)
  if (!repo || !merged.head) return
  const [repoRow] = await db
    .select({
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
    })
    .from(repositories)
    .where(eq(repositories.id, merged.repositoryId))
    .limit(1)
  // EXP-712: the merged PR's (first) linked issue's board may pin its own.
  const [boardPin] = await db
    .select({ defaultBranch: boards.defaultBranch })
    .from(pullRequestIssues)
    .innerJoin(issues, eq(issues.id, pullRequestIssues.issueId))
    .innerJoin(boards, eq(boards.id, issues.boardId))
    .where(eq(pullRequestIssues.pullRequestId, merged.id))
    .limit(1)
  const defaults = await loadRepoDefaultBranches(db, { teamId: merged.teamId, repoFullName: repo })
  // Load-bearing guard: a default-based PR's "children" would be every other
  // default-based PR in the repo (a merged `develop → main` promotion too).
  if (isRepoDefaultBranch(defaults, merged.head)) return
  if (repoRow && merged.head === repoRow.defaultBranch) return
  const { forge, at } = await forgeOfPr(merged.repositoryId, repo)
  if (at.token == null) return
  const target =
    boardPin?.defaultBranch ??
    repoRow?.defaultBranchOverride ??
    repoRow?.defaultBranch ??
    (await forge.defaultBranch(at))
  if (!target || target === merged.head) return
  const children = await forge.listOpenByBase(at, merged.head)
  for (const child of children) {
    if (opts.only && !opts.only.has(child.number)) continue
    try {
      if (opts.trainLanding) await forge.leaveNativeStack(at, child.number)
      else if (await inNativeStack(forge, at, child.number)) continue
      await forge.retarget(at, { number: child.number, base: target })
      const row = await loadPullRequestByUrl(child.url)
      if (row) await applyPullRequestBase({ pullRequestId: row.id, base: target })
    } catch (err) {
      console.error(`retarget of ${repo}#${child.number} onto ${target} failed:`, err)
    }
  }
}

/** #EXP-1614: a merged PR's repo on its forge, with a credential: the one
 *  the caller holds, else the forge's own (null token = the forge cannot
 *  act there: no App, no access). */
async function forgeOfPr(
  repositoryId: string,
  fullName: string,
  token?: string | null
): Promise<{ forge: Forge; at: ForgeRepo }> {
  // #EXP-2170: the repo's provider picks the forge (a hosted repo's children
  // retarget on eCode's, not GitHub's).
  const [row] = await db.select({ provider: repositories.provider }).from(repositories).where(eq(repositories.id, repositoryId)).limit(1)
  const bare: ForgeRepo = { id: repositoryId, fullName, ...(row?.provider ? { provider: row.provider } : {}) }
  const forge = await forgeFor(bare)
  // #EXP-2199: eCode's own forge needs no credential: an empty token, never
  // the null that means "no access" (callers skip the repo on null).
  const resolved = token ?? (await forge.credentials(bare))?.token ?? (row?.provider === `ecode` ? `` : null)
  return { forge, at: { ...bare, token: resolved } }
}

/** Read live (the webhook's `stack` is not stored). An unreadable PR counts
 *  as plain: the retarget is the pre-stacks behaviour. */
async function inNativeStack(forge: Forge, at: ForgeRepo, prNumber: number): Promise<boolean> {
  try {
    return await forge.inNativeStack(at, prNumber)
  } catch (err) {
    console.error(`stack read of ${at.fullName}#${prNumber} failed:`, err)
    return false
  }
}

/**
 * The webhook's `opened` for a PR nobody recorded (an agent's `gh`, the
 * compare view): link it when its head, title prefix or closing body lines
 * name issues (EXP-1706, `findPrLinkIssueIds`), in their team, on the
 * team's repo row. A known url only learns its base.
 */
export async function adoptOutOfBandPullRequest(opts: {
  /** The rows the delivery is about (`deliveredRepositories`). */
  repositories: ReadonlyArray<{ id: string; teamId: string }>
  repoFullName: string
  url: string
  number: number
  title: string | null
  /** EXP-1706: its `Fixes #IDENT` lines link too. */
  body?: string | null
  head: string
  base: string
  draft?: boolean
  actorUserId: string | null
  actorViaAgent?: boolean
  githubActorUserId?: string | null
}): Promise<void> {
  const known = await loadPullRequestByUrl(opts.url)
  if (known) {
    if (known.base !== opts.base && opts.repositories.some((row) => row.id === known.repositoryId)) await applyPullRequestBase({ pullRequestId: known.id, base: opts.base })
    return
  }
  const links = await findPrLinkIssueIds(opts.repositories.map((row) => row.teamId), {
    head: opts.head,
    title: opts.title,
    body: opts.body ?? null,
  })
  if (!links) return
  const issue = { teamId: links.teamId }
  const repo = opts.repositories.find((row) => row.teamId === issue.teamId)
  if (!repo) return
  await recordPullRequestOpened({
    teamId: issue.teamId,
    rootSessionId: null,
    sessionId: null,
    repositoryId: repo.id,
    repoFullName: opts.repoFullName,
    number: opts.number,
    url: opts.url,
    title: opts.title,
    head: opts.head,
    base: opts.base,
    ...(opts.draft ? { draft: true } : {}),
    issueIds: links.issueIds,
    actorUserId: opts.actorUserId,
    ...(opts.actorViaAgent !== undefined ? { actorViaAgent: opts.actorViaAgent } : {}),
    githubActorUserId: opts.githubActorUserId ?? null,
  })
}

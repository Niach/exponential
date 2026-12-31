// #EXP-2407: Pull requests: open, merge, close, retarget, update, unlink,
// files. Moved verbatim out of tools.ts's registerExponentialTools, which
// composes the groups in registration order.
import { approvalAskText, mergeNowQueuedText } from "@exp/domain-contract/merge-train"
import { pullRequestChecksBrief } from "@/lib/integrations/pr-checks"
import { z } from "zod"
import { and, eq, inArray, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { pullRequests, repositories, sessions } from "@/db/schema"
import { getIssueTeamContext, getTeamMember } from "@/lib/team-membership"
import { noteAgentIssueActivity } from "@/lib/integrations/pr-actor-claims"
import { loadRepositoryForTeam } from "@/lib/trpc/repositories"
import { PR_GET_KEYS } from "@exp/emcp/pr-get"
import { pullRequestFailingLogs } from "@/lib/integrations/github-pr-logs"
import { closePullRequestTx, openPullRequest, pullRequestFiles, resolvePullRequest, retargetPullRequest, unlinkPullRequestIssue, updatePullRequest } from "@/lib/pull-requests"
import { err, ok } from "../helpers"
import { ALWAYS_LOAD_META } from "../always-load"
import { trainEdge } from "@/lib/merge-train/edge"
import { missingPicturesMessage } from "@/lib/pr-ui-guard"
import { storageWarningNote } from "@/lib/billing"
import { assertBoardGranted, assertTeamFullyGranted } from "../scope"
import { isRecord, READ_ONLY, resolveIssueId, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerPullRequestTools(scope: ToolScope) {
  const { server, user, access, loadCallerSession, resolveTeamIssues } = scope

  // -----------------------------------------------------------------------
  // Pull requests (EXP-1291: `pull_requests` rows; lib/pull-requests.ts)
  // -----------------------------------------------------------------------
  // Every PR tool names its PR the same way: pullRequestId, issueId (the
  // issue's open PR, `pickIssuePullRequest`: several = refused, FEED-111) or
  // repositoryId + prNumber; none = the caller session's newest open PR. The
  // PR's team must be fully granted.

  const prSelector = {
    pullRequestId: uuidString.optional(),
    issueId: z.string().min(1).optional(),
    repositoryId: uuidString.optional(),
    prNumber: z.number().int().positive().optional(),
  }

  /** #EXP-1711: `pr merge {force}` = Merge now for a team owner, their agents
   *  included; a session also needs its own member to be one (a teammate's
   *  session on an owner's computer calls with the owner's key). */
  async function mayMergeNow(teamId: string): Promise<boolean> {
    const own = await loadCallerSession()
    const people = new Set([user.id, ...(own ? [own.userId] : [])])
    for (const id of people) {
      const member = await getTeamMember(id, teamId).catch(() => null)
      if (member?.role !== `owner`) return false
    }
    return true
  }

  async function selectPr(args: {
    pullRequestId?: string
    issueId?: string
    repositoryId?: string
    prNumber?: number
  }) {
    const own = await loadCallerSession()
    if (args.prNumber !== undefined && !args.repositoryId) {
      // #EXP-2579: inferred: the session's (or its root's) repository, else
      // the team's only one.
      const repositoryId = own ? await inferRepositoryId(own.id, own.rootId, own.teamId) : null
      if (!repositoryId) throw new Error(`prNumber needs repositoryId (a UUID or owner/name): your session names no repository and its team has several.`)
      args = { ...args, repositoryId }
    }
    const issueId = args.issueId
      ? await resolveIssueId(args.issueId, user.id, access)
      : undefined
    const pr = await resolvePullRequest({
      userId: user.id,
      ...(args.pullRequestId ? { pullRequestId: args.pullRequestId } : {}),
      ...(issueId ? { issueId } : {}),
      ...(args.repositoryId ? { repositoryId: args.repositoryId } : {}),
      ...(args.prNumber !== undefined ? { number: args.prNumber } : {}),
      callerSessionId: own?.id ?? null,
    })
    if (!access.full) assertTeamFullyGranted(access, pr.teamId)
    return { pr, callerSessionId: own?.id ?? null }
  }

  async function inferRepositoryId(id: string, rootId: string, teamId: string): Promise<string | null> {
    const rows = await db
      .select({ id: sessions.id, repositoryId: sessions.repositoryId })
      .from(sessions)
      .where(inArray(sessions.id, [id, rootId]))
    const named = rows.find((row) => row.id === id)?.repositoryId ?? rows.find((row) => row.id === rootId)?.repositoryId
    if (named) return named
    const repos = await db
      .select({ id: repositories.id })
      .from(repositories)
      .where(and(eq(repositories.teamId, teamId), isNull(repositories.archivedAt)))
      .limit(2)
    return repos.length === 1 ? repos[0]!.id : null
  }

  /** #EXP-2742 (inline-refs.json): the PR's in-app link, what to write in
   *  chat (`~/repos/<slug>/pulls/<n>`), next to its `url`. */
  async function prLink(pullRequestId: string): Promise<string | null> {
    const [row] = await db
      .select({ slug: repositories.slug, number: pullRequests.number })
      .from(pullRequests)
      .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
      .where(eq(pullRequests.id, pullRequestId))
      .limit(1)
    return row?.slug ? `~/repos/${row.slug}/pulls/${row.number}` : null
  }

  /** #EXP-2785: past 80 % of the team's storage, the session that pushed
   *  reads it before the next push is refused. */
  async function storageNote(pullRequestId: string): Promise<{ storage?: string }> {
    // Never fails the op.
    try {
      const [row] = await db.select({ teamId: pullRequests.teamId }).from(pullRequests).where(eq(pullRequests.id, pullRequestId)).limit(1)
      const note = row ? await storageWarningNote(row.teamId) : null
      return note ? { storage: note } : {}
    } catch {
      return {}
    }
  }

  const prRef = (pr: { id: string; number: number; url: string }) => ({
    pullRequestId: pr.id,
    number: pr.number,
    url: pr.url,
  })

  // EXP-1610: every `pr` op reports the PR's CI (fixtures/pr-checks.json
  // `brief`); an unsettled one is re-read first (throttled), so a lost
  // webhook heals on the next op. Never fails the op.
  const prChecks = (pullRequestId: string, repair = true) =>
    pullRequestChecksBrief(pullRequestId, { repair }).catch((e: unknown) => {
      console.error(`[mcp] checks of ${pullRequestId}`, e)
      return { state: `none` as const, total: 0, failing: [], pending: [] }
    })

  server.registerTool(
    `exponential_pr_open`,
    {
      description: `Open a GitHub PR (via the GitHub App, never 'gh') from head (default your session's branch) into base (default: the open PR below head, else the default branch; a PR on another open PR's branch stacks on it). issueIds (UUIDs or identifiers) = the issues it closes; [] = none (a PR needs no issue, never file one for it). Omitted = your session's SHARE of the tree, not the root's whole list: the issues your session or its children linked plus the root issues your start message names as #IDENT (the root's own PR takes them all; no share links none; issues a merged PR closed are left out). repositoryId when there are none. Body = a server summary + your result pictures. A UI diff merges only with a result picture per touched platform (exponential_show pictures, label starts web/web-mobile/ios/android/desktop): without one it opens with a warning and the merge train holds it; notRun only notes a screen in the body. Linked issues (the result's issues) take the team's PR-open status.`,
      _meta: ALWAYS_LOAD_META,
      inputSchema: strictInput({
        title: z.string().min(1).max(255),
        body: z.string().max(60_000).optional(),
        head: z.string().min(1).max(255).optional(),
        base: z.string().min(1).max(255).optional(),
        draft: z.boolean().optional(),
        repositoryId: uuidString.optional(),
        issueIds: z.array(z.string().min(1)).max(30).optional(),
        notRun: z.string().trim().min(1).max(300).optional(),
      }),
    },
    async ({ issueIds: refs, ...rest }) => {
      try {
        const own = await loadCallerSession()
        const issueIds: string[] = []
        // #EXP-2579: every issueId that fails, in ONE refusal (not one per call).
        const refused: string[] = []
        for (const ref of refs ?? []) {
          try {
            const id = await resolveIssueId(ref, user.id, access)
            if (!access.full) {
              const ctxIssue = await getIssueTeamContext(id)
              assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
            }
            if (!issueIds.includes(id)) issueIds.push(id)
          } catch (e) {
            refused.push(`${ref} (${e instanceof Error ? e.message : String(e)})`)
          }
        }
        if (refused.length > 0) throw new Error(`issueIds: ${refused.join(`; `)}. Fix them all, then call again.`)
        if (!access.full && issueIds.length === 0) {
          const teamId = rest.repositoryId
            ? (await loadRepositoryForTeam(rest.repositoryId)).teamId
            : own?.teamId
          if (!teamId) throw new Error(`Pass issueIds or repositoryId.`)
          assertTeamFullyGranted(access, teamId)
        }
        const result = await openPullRequest({
          userId: user.id,
          callerSessionId: own?.id ?? null,
          ...rest,
          // #FEED-358: an explicit [] links none; omitted = the session's share.
          ...(refs !== undefined ? { issueIds } : {}),
        })
        for (const id of issueIds) noteAgentIssueActivity(id, user.id)
        // EXP-1709: `pr_open` is a merge-train edge (readiness waits while
        // the opener works).
        trainEdge(own?.rootId)
        // #EXP-2580: a stacked PR is warned that it lands after the PR below
        // and that CI gated on PRs into the default branch may not run yet.
        const { stackedOn, missingPictures, ...opened } = result
        const stackNote = stackedOn
          ? { stacked: `Stacked on #${stackedOn.number}: it lands only after #${stackedOn.number}, then is retargeted onto ${stackedOn.defaultBranch}. CI that runs only on PRs into ${stackedOn.defaultBranch} may not run on it before then; open it against ${stackedOn.defaultBranch} (base) to get CI now.` }
          : {}
        // #EXP-2631: a UI diff without its pictures opens; the train holds it.
        const pictureNote = missingPictures ? { warning: missingPicturesMessage(missingPictures) } : {}
        return ok({ ...opened, link: await prLink(result.pullRequestId), ...stackNote, ...pictureNote, ...(await storageNote(result.pullRequestId)), checks: await prChecks(result.pullRequestId) })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_pr_merge`,
    {
      description: `Queue an open PR in the merge train now and report where it stands (mergeQueue: state, position, testingWith, error = why its last run did not land it). It lands by itself once tested and its landing wakes you, so end your turn; never poll. Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR. Queues that PR only; stack: true = its whole stack. It lands as a squash unless the base's .exponential/merge-train.json says otherwise: {"merge": [{"base": "main", "method": "merge"}]} = a merge commit. Where the team merges after approval, only a person approves, in the app: the reply says so (needsApproval), never retry. Merging your own PR never ends your session. force: true from a team owner = Merge now: next, alone, untested, past any session wait (only when a person says so).`,
      _meta: ALWAYS_LOAD_META,
      inputSchema: strictInput({
        ...prSelector,
        stack: z.boolean().optional(),
        force: z.boolean().optional(),
      }),
    },
    async ({ stack, force, ...selector }) => {
      try {
        const { pr } = await selectPr(selector)
        const checks = await prChecks(pr.id)
        // EXP-1709: the merge train (the only merge) queues it (#FEED-307:
        // its stack only on `stack: true`) and reports the position.
        const train = await import(`@/lib/merge-train/worker`)
        // #EXP-1711 (merge-train.json `merge_now`): force from a team owner
        // = Merge now: next, alone, past any session wait.
        // #FEED-293: past its own red checks, recorded (who, which red); a
        // draft or a person's Hold is refused with its reason, never queued.
        if (force && (await mayMergeNow(pr.teamId))) {
          const now = await train.mergeNowPullRequest(pr.id, { keepPersonHolds: true, by: user.id, stack: stack === true })
          if (now.refused) {
            return ok({ ...prRef(pr), merged: false, queued: false, mergeNow: false, refused: now.refused, mergeQueue: await train.queueReport(pr.id), checks })
          }
          await train.runRepository(pr.repositoryId)
          const mergeQueue = await train.queueReport(pr.id)
          const note = mergeNowQueuedText(pr.number, now.red, mergeQueue?.behind ?? [], now.tested, mergeQueue?.wait ?? null)
          return ok({ ...prRef(pr), merged: false, queued: true, mergeNow: true, note, mergeQueue, checks })
        }
        const asks = await train.queuePullRequest(pr.id, { stack: stack === true })
        await train.runRepository(pr.repositoryId)
        // #EXP-3000: only a person approves.
        if (asks.length > 0) {
          return ok({ ...prRef(pr), merged: false, queued: false, needsApproval: asks, note: approvalAskText(asks), mergeQueue: await train.queueReport(pr.id), checks })
        }
        const note = force ? { note: `Only a team owner can use Merge now, so #${pr.number} is queued normally.` } : {}
        return ok({ ...prRef(pr), merged: false, queued: true, ...note, mergeQueue: await train.queueReport(pr.id), checks })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_pr_close`,
    {
      description: `Close an open PR without merging (via the GitHub App), e.g. one superseded by another PR. Its issues keep their status. Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR. Only when a person asks.`,
      inputSchema: strictInput({ ...prSelector }),
    },
    async (selector) => {
      try {
        const { pr } = await selectPr(selector)
        await closePullRequestTx({ userId: user.id, pullRequestId: pr.id })
        return ok({ ...prRef(pr), closed: true, checks: await prChecks(pr.id, false) })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_pr_retarget`,
    {
      description: `Change an open PR's base branch (omitted = the repo's default branch), e.g. when its base PR merged. Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR. Then merge the new base in and push (never rebase).`,
      inputSchema: strictInput({
        ...prSelector,
        base: z.string().min(1).max(255).optional(),
      }),
    },
    async ({ base, ...selector }) => {
      try {
        const { pr } = await selectPr(selector)
        const result = await retargetPullRequest({
          userId: user.id,
          pullRequestId: pr.id,
          ...(base ? { base } : {}),
        })
        return ok({ ...prRef(pr), ...result, checks: await prChecks(pr.id) })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_pr_update`,
    {
      description: `Rewrite an open PR's title or body, flip draft, or hold auto-merge (hold: true, note: why and until when; false resumes it once the reason is gone, a person's own hold only when they say so). Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR.`,
      inputSchema: strictInput({
        ...prSelector,
        title: z.string().min(1).max(255).optional(),
        body: z.string().max(60_000).optional(),
        draft: z.boolean().optional(),
        hold: z.boolean().optional(),
        note: z.string().max(500).optional(),
      }),
    },
    async ({ title, body, draft, hold, note, ...selector }) => {
      try {
        if (title === undefined && body === undefined && draft === undefined && hold === undefined) {
          throw new Error(`Pass title, body, draft or hold`)
        }
        const { pr } = await selectPr(selector)
        // EXP-1709: hold / resume auto-merge (merge-train.json `hold`, `resume`).
        // #FEED-371: the answer always carries the queue state a hold left,
        // also beside a title/body edit (a hold:false racing another
        // session's re-hold answered only `checks`, so nobody saw it).
        const train = hold !== undefined ? await import(`@/lib/merge-train/worker`) : null
        if (train) {
          if (hold) {
            // #FEED-419: the hold comes first and must have taken: else the
            // rest (leaving draft above all) would free the PR to merge.
            const held = await train.holdPullRequest(pr.id, note?.trim() || null)
            if (held?.state !== `held` || held.holdReason !== `person`) {
              throw new Error(`Could not put #${pr.number} on hold (its merge state is ${held?.state ?? `unknown`}). Nothing was changed.`)
            }
          } else await train.resumePullRequest(pr.id)
          if (title === undefined && body === undefined && draft === undefined) {
            return ok({ ...prRef(pr), mergeQueue: await train.queueReport(pr.id), checks: await prChecks(pr.id) })
          }
        }
        const result = await updatePullRequest({
          userId: user.id,
          pullRequestId: pr.id,
          ...(title !== undefined ? { title } : {}),
          ...(body !== undefined ? { body } : {}),
          ...(draft !== undefined ? { draft } : {}),
        })
        return ok({
          ...prRef(pr),
          ...(isRecord(result) ? result : {}),
          ...(train ? { mergeQueue: await train.queueReport(pr.id) } : {}),
          checks: await prChecks(pr.id),
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2994 (pr-checks.json FIRST): an op of the `repositories` noun, beside
  // the run ops it belongs to.
  server.registerTool(
    `exponential_repositories_run_first`,
    {
      description: `Put a PR's checks first in the CI queue: its waiting jobs start before all others, merge trains too, until they pass (running jobs go on); first: false ends it. Team owners, and only when a person says so. Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR.`,
      inputSchema: strictInput({ ...prSelector, first: z.boolean().optional() }),
    },
    async ({ first, ...selector }) => {
      try {
        const { pr } = await selectPr(selector)
        if (!(await mayMergeNow(pr.teamId))) throw new Error(`Only a team owner decides which checks go first. Nothing was changed.`)
        const { checksFirst, setChecksFirst } = await import(`@/lib/ci/first`)
        const { refused } = await setChecksFirst(pr.id, first ?? true, user.id)
        if (refused) throw new Error(`${refused} Nothing was changed.`)
        return ok({ ...prRef(pr), checksFirst: await checksFirst(pr.id), checks: await prChecks(pr.id) })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_pr_unlink`,
    {
      description: `Unlink one issue (UUID or identifier) from a PR: it stays only a reference, the PR never moves it; its status stays as is (already: true = it was unlinked before; errors when the PR never linked it). A later open naming it in issueIds links it again. Name the PR by pullRequestId or repositoryId + prNumber; default = your session's newest open PR.`,
      inputSchema: strictInput({
        pullRequestId: prSelector.pullRequestId,
        repositoryId: prSelector.repositoryId,
        prNumber: prSelector.prNumber,
        issueId: z.string().min(1),
      }),
    },
    async ({ issueId: ref, ...selector }) => {
      try {
        const { pr } = await selectPr(selector)
        const [issueId] = await resolveTeamIssues([ref], pr.teamId)
        const result = await unlinkPullRequestIssue({
          userId: user.id,
          pullRequestId: pr.id,
          issueId: issueId!,
        })
        return ok({ ...prRef(pr), issueId, ...result, checks: await prChecks(pr.id, false) })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_pr_files`,
    {
      annotations: READ_ONLY,
      description: `List a PR's changed files with patches and add/delete counts. Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR.`,
      inputSchema: strictInput({ ...prSelector }),
    },
    async (selector) => {
      try {
        const { pr } = await selectPr(selector)
        const { files } = await pullRequestFiles({ userId: user.id, pullRequestId: pr.id })
        return ok({ ...prRef(pr), files, checks: await prChecks(pr.id) })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2579 (emcp pr-get.json): the PR, its checks and its failing jobs'
  // log excerpts, so an agent never reads CI with gh.
  server.registerTool(
    `exponential_pr_get`,
    {
      annotations: READ_ONLY,
      description: `Read a PR: its state, merge queue place, checks and the failing jobs' log excerpts. Name it by pullRequestId, issueId or repositoryId + prNumber; default = your session's newest open PR.`,
      inputSchema: strictInput({ ...prSelector }),
    },
    async (selector) => {
      try {
        const { pr } = await selectPr(selector)
        const checks = await prChecks(pr.id)
        const row: Record<string, unknown> = { ...pr, pullRequestId: pr.id, link: await prLink(pr.id) }
        const out: Record<string, unknown> = {}
        for (const key of PR_GET_KEYS) if (key in row) out[key] = row[key]
        // #FEED-400: why a live PR waits (`wait`, `waitingOn`, `missingPictures`).
        const live = pr.state !== `closed` && pr.state !== `merged`
        const mergeQueue = live ? await (await import(`@/lib/merge-train/worker`)).queueReport(pr.id) : null
        // #EXP-2994: who put its checks first, while somebody did.
        const first = live ? await (await import(`@/lib/ci/first`)).checksFirst(pr.id) : null
        return ok({ ...out, ...(mergeQueue ? { mergeQueue } : {}), ...(first ? { checksFirst: first } : {}), checks, logs: await pullRequestFailingLogs(pr, checks.failing) })
      } catch (e) {
        return err(e)
      }
    }
  )
}

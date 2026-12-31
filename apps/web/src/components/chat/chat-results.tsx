import type { ActionEvent } from "@exp/domain-contract/chat-express"
import { useEffect, useMemo, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import { RESULTS_TAB, type Result } from "@exp/domain-contract/results-tab"
import { cardSurface } from "@exp/domain-contract/session-tree"
import {
  conceptIcon,
  GlassSectionHeader,
  GuideChangesRow,
  SkeletonRows,
  ResultsTab,
  StackRail,
  useIsMobile,
} from "@exp/ui"
import { StackMergeConfirmDialog } from "@/components/stack-merge-choice-dialog"
import { changeCounts, ChangesReview, PullRequestReview } from "@/components/pull-request-review"
import { usePullRequestFiles } from "@/hooks/use-review-files"
import { usePullRequestStackConfirm, usePullRequestStackView } from "@/hooks/use-stack-merge-choice"
import type { ResultsTabState } from "@/hooks/use-results-tab"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { pullRequestCollection } from "@/lib/collections"
import { mergeFailure } from "@/lib/merge-failure"
import type { PullRequestRow } from "@/lib/session-tree"
import { approvalHeads } from "@/lib/approval-head"
import { approvalRefusedAsOld, askForChanges } from "@/lib/seen-head"
import { trpc } from "@/lib/trpc-client"

// #FEED-191 RESULTS TAB ×web (results-tab.json): the session screen's last
// tab. Top: the PR block while the chat has its ONE pull request
// (`guidePullRequest`): the Stack band + THE StackRail when it sits in a
// linear open stack, then ONE Changes row opening THE review pane (the
// complete diff as a page, `?tab=results&section=all&file=`, back row
// `‹ Results`). Then the results (`resultsTab()`) inline.

const PrStackIcon = conceptIcon(`pr-stack`)

/** The base row's label when the bottom PR's base is unknown: never an
 *  assumed `main` (default branches resolve live). */
const STACK_BASE_FALLBACK = `default branch`

/** Merge through a stack member: the ONE stack confirm in `through` mode. */
function MergeThroughConfirm({
  pr,
  onLook,
  onDone,
}: {
  pr: PullRequestRow | null
  onLook: (pullRequestId: string) => void
  onDone: () => void
}) {
  const stack = usePullRequestStackConfirm(pr, `through`)
  const [merging, setMerging] = useState(false)
  const asked = pr && stack.confirm ? pr.id : null
  // The commits seen when the confirm opened.
  const [call, setCall] = useState<({ asked: string; lands: string } & ReturnType<typeof approvalHeads>) | null>(null)
  const lands = stack.landing.map(({ id }) => id).join()
  if (asked === null ? call !== null : call?.asked !== asked) {
    setCall(asked === null ? null : { asked, lands, ...approvalHeads(stack.landing, true) })
  }
  const look = call?.look ?? null
  const moved = call !== null && !merging && call.lands !== lands
  const gone = pr !== null && stack.ready && !stack.confirm && !merging
  // A PR joined or left the stack, or it came apart: the next press asks anew.
  useEffect(() => {
    if (moved || gone) onDone()
  }, [moved, gone])
  useEffect(() => {
    if (!look) return
    askForChanges(look)
    onDone()
    onLook(look)
    // Once per press: the callbacks are the caller's, new every render.
  }, [look])
  const merge = async (pullRequestId: string) => {
    setMerging(true)
    try {
      const result = await trpc.pullRequests.merge.mutate({ pullRequestId, stack: true, ...call?.seen }, SKIP_ERROR_TOAST)
      if (result.error) {
        failedAction(`merge`, `the stack`, result.error)
      } else if (result.txid !== undefined) {
        await pullRequestCollection.utils.awaitTxId(result.txid).catch(() => undefined)
      }
    } catch (error) {
      // EXP-1391: every refusal offers Retry.
      // EXP-3000: but not over a commit nobody looked at yet.
      const message = mergeFailure(error, `The pull request could not be merged`).message
      if (approvalRefusedAsOld(stack.landing, error)) failedAction(`merge`, `the stack`, message)
      else failedAction(`merge`, `the stack`, message, { retry: () => void merge(pullRequestId) })
    } finally {
      setMerging(false)
      onDone()
    }
  }
  return (
    <StackMergeConfirmDialog
      confirm={call && !look && !moved ? stack.confirm : null}
      busy={merging}
      onCancel={onDone}
      onConfirm={(input) => void merge(input.issueId)}
    />
  )
}

/** The Stack band + THE StackRail (the Guide's): a row opens that PR's
 *  chat on its Results tab, a hovered row merges through it. */
function ResultsStackCard({
  pr,
  teamSlug,
  canMerge,
  onLook,
}: {
  pr: PullRequestRow
  teamSlug: string
  canMerge: boolean
  onLook: (pullRequestId: string) => void
}) {
  const navigate = useNavigate()
  const view = usePullRequestStackView(pr)
  const [through, setThrough] = useState<PullRequestRow | null>(null)
  if (!view) return null
  const members = view.rows.map((row) => ({
    key: row.issueId,
    identifier: row.identifier,
    title: row.title,
    current: row.isCurrent,
  }))
  return (
    <div className="flex flex-col" data-testid={RESULTS_TAB.testIds.stack}>
      <GlassSectionHeader
        label={RESULTS_TAB.copy.stack}
        leading={<PrStackIcon className="size-3.5 shrink-0 text-muted-foreground" />}
      />
      <StackRail
        members={members}
        baseBranch={view.baseBranch ?? STACK_BASE_FALLBACK}
        onOpen={(member) => {
          if (member.current) return
          const rootId = pullRequestCollection.get(member.key)?.rootSessionId
          if (!rootId) return
          void navigate({
            to: `/t/$teamSlug/sessions/$sessionId`,
            params: { teamSlug, sessionId: rootId },
            search: { tab: `results` },
          })
        }}
        onMergeThrough={canMerge ? (member) => setThrough(pullRequestCollection.get(member.key) ?? null) : undefined}
      />
      <MergeThroughConfirm pr={through} onLook={onLook} onDone={() => setThrough(null)} />
    </div>
  )
}

export function ChatResults({
  tab,
  teamSlug,
  pullRequest,
  canMerge,
  review,
  reviewPr,
  file,
  onReview,
  onLook,
  onSurfaceAction,
}: {
  /** `useResultsTab` of the root. */
  tab: ResultsTabState
  teamSlug: string
  /** `chatGuidePullRequest` of the root's PRs. */
  pullRequest: PullRequestRow | null
  canMerge: boolean
  /** The review pane is open (`?section=all`). */
  review: boolean
  /** The pane's pull request when it is not the chat's own. */
  reviewPr: string | null
  file: string | null
  onReview: (open: boolean, file?: string | null) => void
  /** Opens a PR's changes in the pane, before it can be approved. */
  onLook: (pullRequestId: string) => void
  /** #EXP-2067: an inline surface's action event (THE chat's), posted to the result's session. */
  onSurfaceAction?: (result: Result, event: ActionEvent) => void
}) {
  const isMobile = useIsMobile()
  const files = usePullRequestFiles(
    pullRequest?.id ?? null,
    pullRequest ? `${pullRequest.base} ${pullRequest.state} ${pullRequest.checksState}` : ``
  )
  const diff = files.state.kind === `files` ? files.state.files : null
  const counts = useMemo(() => (diff ? changeCounts(diff) : null), [diff])

  const otherId = review && reviewPr !== pullRequest?.id ? reviewPr : null
  const failed = review && !otherId && files.state.kind === `error` ? files.state : null
  // The person opened the pane: a load that failed says so.
  useEffect(() => {
    if (failed) failedAction(`load`, `the changes`, failed.message, { retry: files.reload })
  }, [failed])

  const paneProps = {
    backLabel: RESULTS_TAB.copy.label,
    selected: file,
    onSelect: (path: string) => onReview(true, path),
    onBack: () => onReview(false),
  }
  if (otherId) return <PullRequestReview key={otherId} pullRequestId={otherId} {...paneProps} />
  if (review && pullRequest && files.state.kind === `files`) {
    return (
      <ChangesReview
        pullRequestId={pullRequest.id}
        headSha={files.state.headSha}
        files={files.state.files}
        viewed={files.viewed}
        onOpen={files.reload}
        {...paneProps}
      />
    )
  }

  const lead = pullRequest ? (
    <div className="flex flex-col gap-3">
      <ResultsStackCard pr={pullRequest} teamSlug={teamSlug} canMerge={canMerge} onLook={onLook} />
      {counts && counts.fileCount > 0 && (
        <div data-testid={RESULTS_TAB.testIds.changes}>
          <GuideChangesRow changes={counts} label={RESULTS_TAB.copy.changes} onOpen={() => onReview(true)} />
        </div>
      )}
    </div>
  ) : null

  if (tab.loading && tab.results.length === 0) return <SkeletonRows />
  return (
    <ResultsTab
      results={tab.results}
      size={isMobile ? `phone` : `wide`}
      lead={lead}
      surfaceFor={(result) => cardSurface((tab.cardFor(result) as { surface?: unknown } | null)?.surface)}
      onSurfaceAction={onSurfaceAction}
    />
  )
}

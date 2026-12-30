import type { ActionEvent } from "@exp/domain-contract/chat-express"
import { useEffect, useMemo, useRef, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import { additionsLabel, deletionsLabel, type DiffFile } from "@exp/domain-contract/diff"
import { RESULTS_TAB, type Result } from "@exp/domain-contract/results-tab"
import { cardSurface } from "@exp/domain-contract/session-tree"
import {
  Button,
  conceptIcon,
  DiffCounts,
  FileDiffList,
  FileDiffTree,
  GlassSectionHeader,
  GuideChangesRow,
  guideFileCountLabel,
  SkeletonRows,
  ResultsTab,
  StackRail,
  useIsMobile,
} from "@exp/ui"
import { StackMergeConfirmDialog } from "@/components/stack-merge-choice-dialog"
import { usePullRequestFiles, type ReviewViewed } from "@/hooks/use-review-files"
import { usePullRequestStackConfirm, usePullRequestStackView } from "@/hooks/use-stack-merge-choice"
import type { ResultsTabState } from "@/hooks/use-results-tab"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { pullRequestCollection } from "@/lib/collections"
import { emptyStateCopy } from "@/lib/empty-states"
import { mergeFailure } from "@/lib/merge-failure"
import type { PullRequestRow } from "@/lib/session-tree"
import { trpc } from "@/lib/trpc-client"

// #FEED-191 RESULTS TAB ×web (results-tab.json): the session screen's last
// tab. Top: the PR block while the chat has its ONE pull request
// (`guidePullRequest`): the Stack band + THE StackRail when it sits in a
// linear open stack, then ONE Changes row opening THE review pane (the
// complete diff as a page, `?tab=results&section=all&file=`, back row
// `‹ Results`). Then the results (`resultsTab()`) inline.

const PrStackIcon = conceptIcon(`pr-stack`)
const UiBackIcon = conceptIcon(`ui-back`)
const AllViewedIcon = conceptIcon(`ui-success`)

/** The base row's label when the bottom PR's base is unknown: never an
 *  assumed `main` (default branches resolve live). */
const STACK_BASE_FALLBACK = `default branch`

/** The md+ tree column, the IDE's `FILE_LIST_WIDTH`. */
const REVIEW_TREE_WIDTH = 216

/** Merge through a stack member: the ONE stack confirm in `through` mode. */
function MergeThroughConfirm({ pr, onDone }: { pr: PullRequestRow | null; onDone: () => void }) {
  const stack = usePullRequestStackConfirm(pr, `through`)
  const [merging, setMerging] = useState(false)
  const merge = async (pullRequestId: string) => {
    setMerging(true)
    try {
      const result = await trpc.pullRequests.merge.mutate({ pullRequestId, stack: true }, SKIP_ERROR_TOAST)
      if (result.error) {
        failedAction(`merge`, `the stack`, result.error)
      } else if (result.txid !== undefined) {
        await pullRequestCollection.utils.awaitTxId(result.txid).catch(() => undefined)
      }
    } catch (error) {
      // EXP-1391: every refusal offers Retry.
      failedAction(`merge`, `the stack`, mergeFailure(error, `The pull request could not be merged`).message, {
        retry: () => void merge(pullRequestId),
      })
    } finally {
      setMerging(false)
      onDone()
    }
  }
  return (
    <StackMergeConfirmDialog
      confirm={pr ? stack.confirm : null}
      busy={merging}
      onCancel={onDone}
      onConfirm={(input) => void merge(input.issueId)}
    />
  )
}

/** The Stack band + THE StackRail (the Guide's): a row opens that PR's
 *  chat on its Results tab, a hovered row merges through it. */
function ResultsStackCard({ pr, teamSlug, canMerge }: { pr: PullRequestRow; teamSlug: string; canMerge: boolean }) {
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
      <MergeThroughConfirm pr={through} onDone={() => setThrough(null)} />
    </div>
  )
}

const sum = (files: DiffFile[]) => ({
  files,
  fileCount: files.length,
  additions: files.reduce((total, file) => total + file.additions, 0),
  deletions: files.reduce((total, file) => total + file.deletions, 0),
})

/** THE review pane: the PR's complete diff as a page under the tab. md+ the
 *  file tree beside the file cards, phones the cards alone. */
function ResultsReview({
  files,
  viewed,
  onOpen,
  selected,
  onSelect,
  onBack,
}: {
  files: DiffFile[]
  viewed: ReviewViewed | null
  /** The page opened, or the reader came back to it: read the files again. */
  onOpen: () => void
  selected: string | null
  onSelect: (path: string) => void
  onBack: () => void
}) {
  const isMobile = useIsMobile()
  const counts = sum(files)
  const showTree = !isMobile && files.length > 1
  const openRef = useRef(onOpen)
  openRef.current = onOpen
  useEffect(() => {
    openRef.current()
    const back = () => {
      if (document.visibilityState === `visible`) openRef.current()
    }
    document.addEventListener(`visibilitychange`, back)
    return () => document.removeEventListener(`visibilitychange`, back)
  }, [])
  return (
    <div className="flex flex-col" data-testid="chat-results-review">
      <div className="flex min-w-0 items-center gap-2 px-4 pt-4 pb-2 md:px-5">
        <Button
          variant="ghost"
          size="sm"
          className="shrink-0 gap-1.5 px-2 font-normal"
          onClick={onBack}
          data-testid="chat-results-review-back"
        >
          <UiBackIcon className="size-4" />
          {RESULTS_TAB.copy.label}
        </Button>
        <span aria-hidden className="h-4 w-px shrink-0 bg-glass-stroke" />
        <span className="min-w-0 flex-1 truncate text-sm font-medium">{RESULTS_TAB.copy.changes}</span>
        {/* The tree column says the totals itself. */}
        {!showTree && (
          <span
            className="flex shrink-0 items-center gap-1 text-xs text-muted-foreground tabular-nums"
            title={`${additionsLabel(counts.additions)} ${deletionsLabel(counts.deletions)} · ${guideFileCountLabel(counts.fileCount)}`}
          >
            <DiffCounts additions={counts.additions} deletions={counts.deletions} className="text-xs" />
            {!viewed && <span>{`· ${guideFileCountLabel(counts.fileCount)}`}</span>}
          </span>
        )}
        {viewed && (
          <span
            className="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground tabular-nums"
            data-testid="review-viewed-progress"
          >
            {viewed.all && <AllViewedIcon className="size-3.5 text-diff-add-fg" />}
            {viewed.label}
          </span>
        )}
      </div>
      <div className="flex min-w-0 gap-3 md:px-5">
        {showTree && (
          <aside className="sticky top-0 hidden shrink-0 self-start md:block" style={{ width: REVIEW_TREE_WIDTH }}>
            <FileDiffTree files={files} viewed={viewed?.viewed} selected={selected} onSelect={onSelect} />
          </aside>
        )}
        <FileDiffList
          files={files}
          nav="none"
          focusPath={selected}
          onSelect={onSelect}
          review={viewed ?? undefined}
          emptyLabel={emptyStateCopy(`changed-files`).title}
          className="min-w-0 flex-1 md:px-0"
        />
      </div>
    </div>
  )
}

export function ChatResults({
  tab,
  teamSlug,
  pullRequest,
  canMerge,
  review,
  file,
  onReview,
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
  file: string | null
  onReview: (open: boolean, file?: string | null) => void
  /** #EXP-2067: an inline surface's action event (THE chat's), posted to the result's session. */
  onSurfaceAction?: (result: Result, event: ActionEvent) => void
}) {
  const isMobile = useIsMobile()
  const files = usePullRequestFiles(
    pullRequest?.id ?? null,
    pullRequest ? `${pullRequest.base} ${pullRequest.state} ${pullRequest.checksState}` : ``
  )
  const diff = files.state.kind === `files` ? files.state.files : null
  const counts = useMemo(() => (diff ? sum(diff) : null), [diff])

  if (review && diff) {
    return (
      <ResultsReview
        files={diff}
        viewed={files.viewed}
        onOpen={files.reload}
        selected={file}
        onSelect={(path) => onReview(true, path)}
        onBack={() => onReview(false)}
      />
    )
  }

  const lead = pullRequest ? (
    <div className="flex flex-col gap-3">
      <ResultsStackCard pr={pullRequest} teamSlug={teamSlug} canMerge={canMerge} />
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

import { useEffect, useRef } from "react"
import { additionsLabel, deletionsLabel, type DiffFile } from "@exp/domain-contract/diff"
import { RESULTS_TAB } from "@exp/domain-contract/results-tab"
import { Button, conceptIcon, DiffCounts, FileDiffList, FileDiffTree, guideFileCountLabel, SkeletonRows, useIsMobile } from "@exp/ui"
import { usePullRequestFiles, type ReviewViewed } from "@/hooks/use-review-files"
import { failedAction } from "@/lib/action-error"
import { emptyStateCopy } from "@/lib/empty-states"
import { noteChangesShown } from "@/lib/seen-head"

const UiBackIcon = conceptIcon(`ui-back`)
const AllViewedIcon = conceptIcon(`ui-success`)

/** The md+ tree column, the IDE's `FILE_LIST_WIDTH`. */
const REVIEW_TREE_WIDTH = 216

export const changeCounts = (files: DiffFile[]) => ({
  files,
  fileCount: files.length,
  additions: files.reduce((total, file) => total + file.additions, 0),
  deletions: files.reduce((total, file) => total + file.deletions, 0),
})

/** THE review pane: the PR's complete diff as a page. md+ the
 *  file tree beside the file cards, phones the cards alone. */
export function ChangesReview({
  pullRequestId,
  headSha,
  files,
  viewed,
  onOpen,
  backLabel,
  selected,
  onSelect,
  onBack,
}: {
  pullRequestId: string
  /** The commit `files` are of. */
  headSha: string | null
  files: DiffFile[]
  viewed: ReviewViewed | null
  /** The page opened, or the reader came back to it: read the files again. */
  onOpen: () => void
  /** The page it goes back to. */
  backLabel: string
  selected: string | null
  onSelect: (path: string) => void
  onBack: () => void
}) {
  const isMobile = useIsMobile()
  useEffect(() => noteChangesShown(pullRequestId, headSha), [pullRequestId, headSha])
  const counts = changeCounts(files)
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
          {backLabel}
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

/** The pane over any pull request (one of the chat's stack, a row of the
 *  repo page): it loads the changes itself. */
export function PullRequestReview({
  pullRequestId,
  onBack,
  ...pane
}: {
  pullRequestId: string
  backLabel: string
  selected: string | null
  onSelect: (path: string) => void
  onBack: () => void
}) {
  const { state, viewed, reload } = usePullRequestFiles(pullRequestId)
  const failed = state.kind === `error` ? state : null
  useEffect(() => {
    if (!failed) return
    failedAction(`load`, `the changes`, failed.message)
    onBack()
  }, [failed])
  if (state.kind === `loading` || state.kind === `error`) return <SkeletonRows />
  const loaded = state.kind === `files` ? state : { files: [], headSha: null }
  return (
    <ChangesReview
      pullRequestId={pullRequestId}
      headSha={loaded.headSha}
      files={loaded.files}
      viewed={viewed}
      onOpen={reload}
      onBack={onBack}
      {...pane}
    />
  )
}

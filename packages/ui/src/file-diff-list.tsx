import { useEffect, useMemo, useRef, useState } from "react"
import { contract } from "@exp/domain-contract"
import type { DiffFile } from "@exp/domain-contract/diff"
import { filePosition, nextUnread, resumeFile } from "@exp/domain-contract/diff-viewed"

import { Button } from "./button"
import { cn } from "./cn"
import { ListEmpty } from "./empty-state"
import { diffOpensByDefault, FileDiffCard, type DiffDensity } from "./file-diff-card"
import { FileDiffTree } from "./file-diff-tree"
import { conceptIcon } from "./icons.generated"

const CheckGlyph = conceptIcon(`ui-check`)
const ArrowDownGlyph = conceptIcon(`ui-arrow-down`)

/** #EXP-2975 (fixtures/diff/viewed.json): the reader's private viewed marks,
 *  one entry per file. */
export interface FileDiffReview {
  viewed: readonly boolean[]
  /** False = the file has no key to mark. */
  markable: readonly boolean[]
  onViewedChange: (index: number, viewed: boolean) => void
}

// EXP-895 — the ONE diff view. `DiffFile[]` in, the file column beside the
// cards, nothing else: the review page, the run's Changes face, an issue's
// Changes face and a single tool call's patch are all THIS, differing only in
// `nav`, `density` and whether the cards start collapsed.
//
// The aside is md-and-up only. On a phone the file list is a SHEET off the work
// bar's leading slot (apps/web `changes-file-sheet.tsx`), because a 64-wide
// column beside a diff leaves neither readable.
//
// EXP-916: the aside is the file TREE and it does not fold — a diff HAS a file
// column, and a chevron that takes it away was one control over a surface
// whose whole job is the list beside the cards.

/** EXP-786: the note under a publisher-CUT diff — the lines it dropped. */
export function truncatedLinesNote(lines: number): string {
  return `${lines} more line${lines === 1 ? `` : `s`} truncated`
}

export function FileDiffList({
  files,
  nav = `auto`,
  defaultCollapsed = false,
  density = `comfortable`,
  focusPath = null,
  onSelect,
  review,
  truncatedLines,
  emptyLabel,
  className,
}: {
  files: readonly DiffFile[]
  /** `auto` = the md+ file column; `none` = cards only (a sheet, a top bar or
   *  a tool card owns the list instead). */
  nav?: `auto` | `none`
  /** Every card starts closed, whatever its size. */
  defaultCollapsed?: boolean
  density?: DiffDensity
  /** Open this file and scroll to it — whatever the reader picked (a nav row, a
   *  turn's file card). A CHANGE scrolls; re-picking the file in view is a
   *  no-op. */
  focusPath?: string | null
  /** A pick in the file COLUMN, reported up so a caller holding the selection
   *  (the run's Changes face) stays in step. The list always jumps on its own;
   *  this is notification, not permission. */
  onSelect?: (path: string) => void
  /** The reader's viewed marks: a viewed card starts folded, an unread one
   *  ends in `Viewed & next`, and the list opens at the first unread file. */
  review?: FileDiffReview
  /** The publisher's own dropped-line count (`Diff.truncatedLines`). */
  truncatedLines?: number | null
  /** What an EMPTY file set says. Absent = nothing is drawn. */
  emptyLabel?: string
  className?: string
}) {
  // Sparse user overrides on top of the size-based defaults, keyed by path — a
  // refresh replaces `files` without discarding the reader's toggles.
  const [overrides, setOverrides] = useState<Record<string, boolean>>({})
  const sectionRefs = useRef(new Map<string, HTMLDivElement>())
  // ONE matchMedia subscription for the whole list — the path labels below only
  // need the answer (EXP-698).

  const defaults = useMemo(() => {
    const map = new Map<string, boolean>()
    files.forEach((file, index) => {
      map.set(
        file.path,
        !review?.viewed[index] && diffOpensByDefault(file, defaultCollapsed)
      )
    })
    return map
  }, [files, defaultCollapsed, review?.viewed])

  const jumpTo = (path: string) => {
    setOverrides((prev) => ({ ...prev, [path]: true }))
    // Scroll on the next frame so a just-expanded section has laid out.
    requestAnimationFrame(() => {
      sectionRefs.current
        .get(path)
        ?.scrollIntoView({ behavior: `smooth`, block: `start` })
    })
  }

  // The caller's own selection: the same jump, driven from outside.
  const jumpRef = useRef(jumpTo)
  jumpRef.current = jumpTo
  useEffect(() => {
    if (!focusPath) return
    jumpRef.current(focusPath)
  }, [focusPath])

  // Coming back to a review: the first unread file, once, on opening.
  const [resume] = useState(() => (review && !focusPath ? resumeFile(review.viewed) : null))
  useEffect(() => {
    const path = resume === null ? undefined : files[resume]?.path
    if (path) jumpRef.current(path)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  /** A mark changes the card's default, so the reader's fold gives way. */
  const mark = (index: number, viewed: boolean) => {
    const path = files[index]!.path
    setOverrides(({ [path]: _, ...rest }) => rest)
    review?.onViewedChange(index, viewed)
  }
  const markAndMoveOn = (index: number) => {
    const next = nextUnread(review?.viewed ?? [], index)
    mark(index, true)
    if (next === null) return
    const path = files[next]!.path
    jumpTo(path)
    onSelect?.(path)
  }

  const showNav = nav === `auto` && files.length > 1

  return (
    <div
      className={cn(`flex min-w-0 gap-3 p-3`, className)}
      data-testid="file-diff-list"
    >
      {showNav && (
        <aside className="hidden w-64 shrink-0 flex-col gap-2 md:flex">
          <FileDiffTree
            files={files}
            selected={focusPath}
            viewed={review?.viewed}
            onSelect={(path) => {
              jumpTo(path)
              onSelect?.(path)
            }}
          />
        </aside>
      )}
      <div className="min-w-0 flex-1 space-y-2">
        {files.length === 0 && emptyLabel ? (
          <ListEmpty>{emptyLabel}</ListEmpty>
        ) : null}
        {files.map((file, index) => (
          <div
            key={file.path}
            ref={(el) => {
              if (el) sectionRefs.current.set(file.path, el)
              else sectionRefs.current.delete(file.path)
            }}
            className="scroll-mt-[calc(var(--work-sticky-top,0px)+0.5rem)]"
          >
            <FileDiffCard
              file={file}
              density={density}
              open={overrides[file.path] ?? defaults.get(file.path) ?? true}
              onOpenChange={(open) =>
                setOverrides((prev) => ({ ...prev, [file.path]: open }))
              }
              viewed={review?.viewed[index]}
              onMarkUnread={() => mark(index, false)}
              footer={
                review && review.markable[index] && !review.viewed[index] ? (
                  <div className="flex items-center justify-between border-t border-glass-stroke px-3 py-2">
                    <span className="text-xs text-muted-foreground tabular-nums">
                      {filePosition(index, files.length)}
                    </span>
                    <ViewedButton
                      moves={nextUnread(review.viewed, index) !== null}
                      onClick={() => markAndMoveOn(index)}
                    />
                  </div>
                ) : null
              }
            />
          </div>
        ))}
        {truncatedLines != null && truncatedLines > 0 && (
          <p
            className="px-1 text-caption text-muted-foreground"
            data-testid="diff-truncation-note"
          >
            {truncatedLinesNote(truncatedLines)}
          </p>
        )}
      </div>
    </div>
  )
}

function ViewedButton({ moves, onClick }: { moves: boolean; onClick: () => void }) {
  return (
    <Button variant="secondary" size="sm" onClick={onClick} data-testid="file-diff-mark-viewed">
      <CheckGlyph className="size-3.5" />
      {moves ? contract.diffUi.viewedNext : contract.diffUi.viewed}
      {moves && <ArrowDownGlyph className="size-3.5" />}
    </Button>
  )
}

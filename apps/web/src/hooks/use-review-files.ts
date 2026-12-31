import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { fromPullFile, type DiffFile } from "@exp/domain-contract/diff"
import { allViewed, resolveViewed, viewedLabel, type ViewedFile } from "@exp/domain-contract/diff-viewed"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { noteChangesLoaded, onSeenChanges, seenChanges } from "@/lib/seen-head"
import { trpc } from "@/lib/trpc-client"

// EXP-706 / EXP-1293: a pull request's changed files, fetched by the caller
// (the Guide's Changes rows count them before the diff renders). ONE hook
// keyed by the `pull_requests` row: `pullRequests.files`. GitHub's file
// shape stops at the transport boundary (`fromPullFile` parses the patch
// into hunks, EXP-895).

export type ReviewFilesState =
  | { kind: `loading` }
  | { kind: `files`; files: DiffFile[]; rows: ViewedFile[]; complete: boolean; headSha: string | null }
  | { kind: `none` }
  | { kind: `error`; message: string }

/** #EXP-2975 (fixtures/diff/viewed.json): the reader's viewed marks over the
 *  loaded files. */
export interface ReviewViewed {
  viewed: boolean[]
  markable: boolean[]
  label: string
  all: boolean
  onViewedChange: (index: number, viewed: boolean) => void
}

/** A mark on its way (`settled` false) or answered since the last read. */
type Mark = { viewed: boolean; settled: boolean }

const NO_MARKS: Record<string, Mark> = {}

/** `revision`: any change re-reads the files, keeping the ones on show (a
 *  push moves the PR's checks). */
export function usePullRequestFiles(
  pullRequestId: string | null | undefined,
  revision = ``
): { state: ReviewFilesState; viewed: ReviewViewed | null; reload: () => void } {
  const key = pullRequestId ?? null
  const [state, setState] = useState<ReviewFilesState>({ kind: `loading` })
  const [marks, setMarks] = useState(NO_MARKS)
  // EXP-1154: another PR's files never outlive a key change. Reset during
  // render, before anyone reads them.
  const [stateFor, setStateFor] = useState(key)
  if (stateFor !== key) {
    setStateFor(key)
    setState({ kind: `loading` })
    setMarks(NO_MARKS)
  }
  const marksRef = useRef(marks)
  marksRef.current = marks

  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    if (!key) return
    let cancelled = false
    // A mark answered before this read is in its rows; a later one is not.
    const known = Object.entries(marksRef.current).filter(([, mark]) => mark.settled)
    trpc.pullRequests.files
      .query({ pullRequestId: key })
      .then((res) => {
        if (cancelled) return
        const headSha = res.headSha ?? null
        noteChangesLoaded(key, headSha, res.files.length)
        const files = res.files.map((file) =>
          fromPullFile({
            filename: file.path,
            status: `modified`,
            additions: file.additions,
            deletions: file.deletions,
            patch: file.patch,
          })
        )
        const rows = res.files.map((file) => ({ key: file.viewKey, viewed: file.viewed }))
        setMarks((prev) => {
          const next = { ...prev }
          for (const [viewKey, mark] of known) if (next[viewKey] === mark) delete next[viewKey]
          return next
        })
        setState((prev) => {
          if (files.length === 0) return { kind: `none` }
          // An unchanged patch keeps its object: its card stays as it is.
          const before = new Map(
            prev.kind === `files` ? prev.files.map((file, index) => [prev.rows[index]?.key, file]) : []
          )
          return {
            kind: `files`,
            files: files.map((file, index) => (rows[index]?.key && before.get(rows[index].key)) || file),
            rows,
            complete: res.complete,
            headSha,
          }
        })
      })
      .catch((err: unknown) => {
        if (cancelled) return
        // A failed re-read keeps the files on show.
        setState((prev) =>
          prev.kind === `files`
            ? prev
            : { kind: `error`, message: err instanceof Error ? err.message : `Failed to load changes` }
        )
      })
    return () => {
      cancelled = true
    }
  }, [key, attempt, revision])

  const reload = useCallback(() => {
    setState((prev) => (prev.kind === `error` ? { kind: `loading` } : prev))
    setAttempt((value) => value + 1)
  }, [])
  const latest = useRef(state)
  latest.current = state
  // Old by now (an approval was refused, another view showed another
  // commit), or asked for again after a failed load.
  useEffect(
    () =>
      onSeenChanges((id, change) => {
        if (id !== key) return
        const shown = latest.current
        // A refused commit's files don't stay on show until the answer.
        if (change === `refused`) setState({ kind: `loading` })
        const old =
          change === `refused` ||
          (change === `look` && shown.kind === `error`) ||
          (change === `shown` && shown.kind === `files` && shown.headSha !== null && shown.headSha !== seenChanges(id).changes)
        if (old) reload()
      }),
    [key, reload]
  )

  // One write at a time, so a mark and its undo land in the order pressed.
  const writes = useRef<Promise<void>>(Promise.resolve())
  const setViewed = useCallback(
    (viewKey: string, viewed: boolean) => {
      if (!key) return
      const mark: Mark = { viewed, settled: false }
      const settle = (next: Mark | null) =>
        setMarks((prev) => {
          if (prev[viewKey] !== mark) return prev
          const { [viewKey]: _, ...rest } = prev
          return next ? { ...rest, [viewKey]: next } : rest
        })
      setMarks((prev) => ({ ...prev, [viewKey]: mark }))
      writes.current = writes.current.then(async () => {
        try {
          await trpc.pullRequests.setFileViewed.mutate({ pullRequestId: key, viewKey, viewed }, SKIP_ERROR_TOAST)
          settle({ viewed, settled: true })
        } catch (error) {
          settle(null)
          failedAction(`mark`, viewed ? `the file as viewed` : `the file as unread`, error, {
            retry: () => setViewed(viewKey, viewed),
          })
        }
      })
    },
    [key]
  )

  const viewed = useMemo<ReviewViewed | null>(() => {
    if (state.kind !== `files`) return null
    const { rows, complete } = state
    if (!rows.some((row) => row.key)) return null
    const now = resolveViewed(
      rows,
      Object.fromEntries(Object.entries(marks).map(([viewKey, mark]) => [viewKey, mark.viewed]))
    )
    return {
      viewed: now,
      markable: rows.map((row) => row.key !== null),
      label: viewedLabel(now, complete),
      all: allViewed(now, complete),
      onViewedChange: (index, next) => {
        const viewKey = rows[index]?.key
        if (viewKey) setViewed(viewKey, next)
      },
    }
  }, [state, marks, setViewed])

  return { state, viewed, reload }
}

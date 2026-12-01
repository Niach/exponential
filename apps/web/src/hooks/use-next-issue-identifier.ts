import { useMemo } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { issueCollection } from "@/lib/collections"

/** #EXP-2249: the identifier a new issue on `board` gets next, a preview:
 *  the highest synced number + 1 (the server counts for real). */
export function useNextIssueIdentifier(board: { id: string; prefix: string } | undefined): string | null {
  const id = board?.id
  const { data, isReady } = useLiveQuery(
    (query) =>
      id
        ? query
            .from({ issues: issueCollection })
            .where(({ issues }) => eq(issues.boardId, id))
            .select(({ issues }) => ({ id: issues.id, number: issues.number }))
        : undefined
  )
  return useMemo(() => {
    if (!board || !isReady) return null
    const last = (data ?? []).reduce((max, row) => Math.max(max, row.number), 0)
    return `${board.prefix}-${last + 1}`
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data, isReady, board?.prefix])
}

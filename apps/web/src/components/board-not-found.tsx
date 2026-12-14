import { useEffect } from "react"
import { Link, useLocation, useRouter } from "@tanstack/react-router"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { boardForSlug } from "@exp/domain-contract/renames"
import { boardCollection } from "@/lib/collections"
import { useTeamBySlug } from "@/hooks/use-team-data"
import type { Board } from "@/db/schema"

// Dead end for a board slug that matches no synced board (REV2-59): trashed
// boards drop out of the boards shape and slug renames orphan old links, so a
// stale bookmark has to say so instead of spinning forever. `/t/$teamSlug`
// auto-picks a live board. #EXP-2767 (renames.json `boardForSlug`): a slug the
// board went by before replaces itself with the current one first (the
// server 301s a cold load; this covers in-app navigation).
export function BoardNotFound({
  boardSlug,
  teamSlug,
}: {
  boardSlug: string
  teamSlug: string
}) {
  const team = useTeamBySlug(teamSlug)
  const teamId = team?.id
  const location = useLocation()
  const { data: boards } = useLiveQuery(
    (query) =>
      teamId
        ? query.from({ boards: boardCollection }).where(({ boards }) => eq(boards.teamId, teamId))
        : undefined
  )
  const router = useRouter()
  const renamed = boards ? boardForSlug(boardSlug, boards as readonly Board[]) : null
  const from = `/boards/${encodeURIComponent(boardSlug)}`
  const at = location.pathname.indexOf(from)
  const href =
    renamed && renamed.slug !== boardSlug && at >= 0
      ? `${location.pathname.slice(0, at)}/boards/${encodeURIComponent(renamed.slug)}${location.pathname.slice(at + from.length)}${location.searchStr ?? ``}`
      : null
  useEffect(() => {
    if (href) void router.navigate({ href, replace: true })
  }, [href, router])
  if (href) return null
  return (
    <div className="flex flex-col items-start gap-3 p-6 text-sm">
      <div className="text-muted-foreground">
        Board <span className="font-mono">{boardSlug}</span> not found. It may
        have been deleted or renamed.
      </div>
      <Link
        to="/t/$teamSlug"
        params={{ teamSlug }}
        className="text-foreground underline-offset-2 hover:underline"
      >
        ← Back to team
      </Link>
    </div>
  )
}

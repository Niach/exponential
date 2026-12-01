import { useEffect, useState, type ReactNode } from "react"
import { Navigate } from "@tanstack/react-router"
import { SkeletonRows } from "@exp/ui"
import type { ResolvedIssueLink } from "@/lib/issue-resolver"
import { trpc } from "@/lib/trpc-client"

/** #EXP-2270 (issue-move.json OLD LINKS): an issue link whose row is not where
 *  it says. Opens the issue's current URL, else shows `fallback` (not found). */
export function MovedIssueRedirect({
  teamSlug,
  boardSlug,
  identifier,
  search,
  fallback,
}: {
  teamSlug: string
  /** Absent on the identifier-only route. */
  boardSlug?: string
  identifier: string
  search?: { from?: string; comment?: string }
  fallback: ReactNode
}) {
  const key = `${teamSlug}/${identifier}`
  const [answer, setAnswer] = useState<{ key: string; link: ResolvedIssueLink | null } | null>(null)

  useEffect(() => {
    let live = true
    trpc.issues.resolveLink
      .query({ teamSlug, identifier })
      .catch(() => null)
      .then((link) => {
        if (live) setAnswer({ key, link })
      })
    return () => {
      live = false
    }
  }, [key, teamSlug, identifier])

  if (answer?.key !== key) {
    return (
      <div className="p-6">
        <SkeletonRows />
      </div>
    )
  }
  const { link } = answer
  const here =
    link && link.teamSlug === teamSlug && link.boardSlug === boardSlug && link.identifier === identifier
  if (!link || here) return fallback
  return (
    <Navigate
      replace
      to="/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier"
      params={{ teamSlug: link.teamSlug, boardSlug: link.boardSlug, issueIdentifier: link.identifier }}
      search={search ?? {}}
    />
  )
}

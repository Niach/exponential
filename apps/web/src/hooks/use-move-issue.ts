import { useCallback } from "react"
import { useNavigate } from "@tanstack/react-router"
import { issueCollection, teamCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"

/** `issues.move` (EXP-57, #EXP-2269 across teams), then the issue's new
 *  canonical URL: the identifier, the board slug and the team change. */
export function useMoveIssue(): (issueId: string, boardId: string) => Promise<void> {
  const navigate = useNavigate()
  return useCallback(
    async (issueId, boardId) => {
      const { txId, issue, boardSlug, teamId } = await trpc.issues.move.mutate({ id: issueId, boardId })
      await issueCollection.utils.awaitTxId(txId)
      const teamSlug = teamCollection.get(teamId)?.slug
      if (!teamSlug) return
      void navigate({
        to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier`,
        params: { teamSlug, boardSlug, issueIdentifier: issue.identifier },
      })
    },
    [navigate]
  )
}

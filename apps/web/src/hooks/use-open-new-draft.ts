import { useCallback } from "react"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { draftOriginFrom, newDraftNavigation } from "@/lib/issue-draft-page"
import { isFallbackStatusOption, type StatusRowOption } from "@/lib/team-statuses"
import { openNewComposer } from "@/lib/launch-dialog-store"

/**
 * EXP-1170 → #EXP-2696 (new-composer.json): every "New issue" opener (a
 * board's row menu, a group header's "+") opens THE New composer on its
 * Issue tab, the board (and the group's status) seeded. A chat's New issue
 * still files through the draft page (it links the issue into the chat).
 */
export function useOpenNewDraft(teamSlug: string) {
  const navigate = useNavigate()
  const router = useRouter()
  return useCallback(
    (
      options: { boardId?: string; status?: StatusRowOption; chatId?: string } = {}
    ) => {
      if (!options.chatId) {
        openNewComposer({
          tab: `issue`,
          ...(options.boardId ? { boardId: options.boardId } : {}),
          ...(options.status && !isFallbackStatusOption(options.status) ? { statusId: options.status.id } : {}),
        })
        return
      }
      const location = router.state.location
      const fromParam = (location.search as { from?: unknown }).from
      const from = draftOriginFrom(
        location.pathname,
        typeof fromParam === `string` ? fromParam : undefined
      )
      void navigate(newDraftNavigation({ teamSlug, ...options, from }))
    },
    [navigate, router, teamSlug]
  )
}

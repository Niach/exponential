import { useCallback } from "react"
import { isFallbackStatusOption, type StatusRowOption } from "@/lib/team-statuses"
import { openNewComposer } from "@/lib/launch-dialog-store"

/**
 * EXP-1170 → #EXP-2696 (new-composer.json): every "New issue" opener (a
 * board's row menu, a group header's "+", a chat's New issue) opens THE New
 * composer on its Issue tab, the board (and the group's status) seeded; a
 * chat's files into that chat. The draft page only reopens existing drafts.
 */
export function useOpenNewDraft(_teamSlug?: string) {
  return useCallback(
    (
      options: { boardId?: string; status?: StatusRowOption; chatId?: string } = {}
    ) => {
      openNewComposer({
        tab: `issue`,
        ...(options.boardId ? { boardId: options.boardId } : {}),
        ...(options.status && !isFallbackStatusOption(options.status) ? { statusId: options.status.id } : {}),
        ...(options.chatId ? { chatId: options.chatId } : {}),
      })
    },
    []
  )
}

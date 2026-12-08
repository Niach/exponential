import { useEffect } from "react"
import { useNavigate } from "@tanstack/react-router"
import { useTeamBoardsWithReady } from "@/hooks/use-team-data"
import { BoardSettingsPage } from "@/components/team/boards-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// EXP-862: one board's settings PAGE (the desktop IDE's EXP-288 pane). Fed
// the LIVE Electric row, so every write reflects via sync and a board
// trashed out from under the page simply stops rendering.
export function SettingsBoard({ teamSlug, sub }: SettingsPageProps) {
  const boardId = sub ?? ``
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const { boards, boardsReady } = useTeamBoardsWithReady(team?.id)
  const board = boards.find((row) => row.id === boardId) ?? null
  const navigate = useNavigate()

  // A board id that resolves to nothing once the snapshot is in (a stale
  // link, a board trashed meanwhile) lands on the index, which picks the
  // first board or the create prompt; never a blank page.
  useEffect(() => {
    if (!boardsReady || board) return
    void navigate({
      to: `/t/$teamSlug/settings/boards`,
      params: { teamSlug },
      replace: true,
    })
  }, [board, boardsReady, navigate, teamSlug])

  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isOwner}>
      {team && board && <BoardSettingsPage board={board} team={team} />}
    </SettingsSectionGuard>
  )
}

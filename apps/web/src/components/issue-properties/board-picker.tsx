import { useState, type ReactNode } from "react"
import { Pill, BoardGlyph, BOARD_FALLBACK_COLOR } from "@exp/ui"
import { MoveBoardConfirmDialog } from "@/components/issue-properties/move-board-confirm"
import { ScopePicker } from "@/components/scope-picker"
import { SCOPE_SELECT_COPY } from "@exp/domain-contract/scope-picker"
import { useMoveTargets } from "@/hooks/use-move-targets"
import type { Board } from "@/db/schema"

interface BoardPickerProps {
  disabled?: boolean
  teamId: string
  selectedBoardId: string
  issueId: string
  // Named in the confirmation copy; absent reads as "this issue".
  issueIdentifier?: string | null
  onSelect: (boardId: string) => void | Promise<void>
  // Controlled mode (EXP-687): the mobile issue-detail `…` menu opens the
  // picker from a menu item, so it owns the open state and renders no trigger
  // of its own. The MoveBoardConfirmDialog stays here either way.
  open?: boolean
  onOpenChange?: (open: boolean) => void
  hideTrigger?: boolean
  // Replaces the default chip (the mobile properties sheet renders the picker
  // as a full-width property row) — same contract as `AssigneePicker`.
  trigger?: ReactNode
}

// Move-to-board picker for the issue detail view (EXP-57): THE ScopePicker in
// team › board mode over every member team's boards (#EXP-2269); picking the
// current board is a no-op. The server renumbers the issue in the target board
// (EXP-42 → ABC-17), which is why the pick lands in the shared
// MoveBoardConfirmDialog first (EXP-426): the LIST never calls `onSelect`, it
// only stages a pending board.
export function BoardPicker({
  disabled,
  teamId,
  selectedBoardId,
  issueId,
  issueIdentifier,
  onSelect,
  open,
  onOpenChange,
  hideTrigger,
  trigger,
}: BoardPickerProps) {
  const [pendingBoard, setPendingBoard] = useState<Board | null>(null)
  const { teams, boards } = useMoveTargets()
  const selectedBoard = boards.find((board) => board.id === selectedBoardId) ?? null

  return (
    <>
      <ScopePicker
        mode="teamBoard"
        teams={teams}
        boards={boards}
        value={{ teamId, boardId: selectedBoardId, teamIds: null }}
        onPick={(option) => {
          const board = boards.find((row) => row.id === option.board)
          if (board && board.id !== selectedBoardId) setPendingBoard(board)
        }}
        disabled={disabled}
        open={disabled ? false : open}
        onOpenChange={onOpenChange}
        hideTrigger={hideTrigger}
        title={SCOPE_SELECT_COPY.moveTitle}
        trigger={
          hideTrigger ? undefined : trigger ?? (
            <Pill mode="action" disabled={disabled}>
              <BoardGlyph
                board={selectedBoard ?? { color: BOARD_FALLBACK_COLOR }}
                className="size-3.5"
              />
              {selectedBoard ? (
                <span className="max-w-[7.5rem] truncate">
                  {selectedBoard.name}
                </span>
              ) : (
                `Board`
              )}
            </Pill>
          )
        }
      />

      <MoveBoardConfirmDialog
        board={pendingBoard}
        issueId={issueId}
        teamId={teamId}
        issueIdentifier={issueIdentifier}
        onCancel={() => setPendingBoard(null)}
        onConfirm={(board) => onSelect(board.id)}
      />
    </>
  )
}

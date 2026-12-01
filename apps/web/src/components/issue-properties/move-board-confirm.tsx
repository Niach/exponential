import { useEffect, useState } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { conceptIcon, Prompt, SkeletonRows } from "@exp/ui"
import { moveIssuePrompt, promptActions } from "@/lib/prompts"
import { teamCollection, userCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { trpcErrorMessage } from "@/lib/trpc-error"
import { ISSUE_MOVE_DIALOG, issueMoveRows, type IssueMovePreview } from "@/lib/issue-move-dialog"
import { useAgentRow } from "@/hooks/use-agent-row"
import type { Board } from "@/db/schema"

const UiWarningIcon = conceptIcon(`ui-warning`)

interface MoveBoardConfirmDialogProps {
  // The picked target board; null keeps the dialog closed.
  board: Board | null
  issueId: string
  /** The issue's team: a board of another one opens the cross-team dialog. */
  teamId: string
  // Named in the confirmation copy; absent reads as "this issue".
  issueIdentifier?: string | null
  onCancel: () => void
  onConfirm: (board: Board) => void | Promise<void>
}

// The ONE web copy of the move-to-board confirmation (EXP-426/EXP-428):
// the server renumbers the issue in the target board (EXP-42 → ABC-17), so
// every move surface (detail sidebar picker, issue row context menu) lands
// here first. EXP-1215: one question (`Move X to "Board"?`) + the renumber
// fact as the body. #EXP-2269: a board of another team opens the move dialog
// instead (issue-move.json).
export function MoveBoardConfirmDialog(props: MoveBoardConfirmDialogProps) {
  const { board, teamId, issueIdentifier, onCancel, onConfirm } = props
  const crosses = board !== null && board.teamId !== teamId
  const copy = moveIssuePrompt(
    issueIdentifier ?? `this issue`,
    board?.name ?? ``
  )

  return (
    <>
      <Prompt
        open={board !== null && !crosses}
        onOpenChange={(o) => {
          if (!o) onCancel()
        }}
        data-testid="issue-move-board-confirm"
        title={copy.title}
        body={copy.body}
        actions={promptActions(copy, {
          move: {
            onSelect: () => {
              if (board) void onConfirm(board)
              // The callers close on `onCancel` (the old dialog's close path).
              onCancel()
            },
          },
        })}
      />
      {board && crosses && <MoveTeamDialog key={board.id} {...props} board={board} />}
    </>
  )
}

/** The cross-team move (#EXP-2269), fed by `issues.movePreview`: To, the
 *  "What changes" rows (skeletons while it loads), the server's refusal
 *  inline with the submit disabled. The move's own failure is the mutation
 *  link's toast. */
function MoveTeamDialog({
  board,
  issueId,
  issueIdentifier,
  onCancel,
  onConfirm,
}: MoveBoardConfirmDialogProps & { board: Board }) {
  const [preview, setPreview] = useState<IssueMovePreview | null>(null)
  const [failure, setFailure] = useState<string | null>(null)

  useEffect(() => {
    let live = true
    trpc.issues.movePreview.query({ id: issueId, boardId: board.id }).then(
      (next) => live && setPreview(next),
      (error: unknown) => live && setFailure(trpcErrorMessage(error, `Couldn't load what changes`))
    )
    return () => {
      live = false
    }
  }, [issueId, board.id])

  const { data: teamRows } = useLiveQuery((query) =>
    query.from({ teams: teamCollection }).where(({ teams }) => eq(teams.id, board.teamId))
  )
  const userId = preview?.assignee.userId
  const { data: userRows } = useLiveQuery((query) =>
    userId ? query.from({ users: userCollection }).where(({ users }) => eq(users.id, userId)) : undefined
  )
  const user = (userRows as { name: string | null; email: string }[] | undefined)?.[0]
  const { agent } = useAgentRow(preview?.agent.agentId)
  const team = (teamRows as { name: string }[] | undefined)?.[0]?.name ?? board.name
  const refusal = preview?.message ?? failure

  return (
    <Prompt
      open
      onOpenChange={(next) => {
        if (!next) onCancel()
      }}
      data-testid="issue-move-team-dialog"
      title={ISSUE_MOVE_DIALOG.title(issueIdentifier ?? `issue`)}
      actions={[
        { label: ISSUE_MOVE_DIALOG.cancel, role: `cancel` },
        {
          label: ISSUE_MOVE_DIALOG.submit(team),
          role: `primary`,
          disabled: preview?.allowed !== true,
          testId: `issue-move-submit`,
          onSelect: async () => {
            try {
              await onConfirm(board)
            } finally {
              onCancel()
            }
          },
        },
      ]}
    >
      <div className="flex flex-col gap-4">
        <MoveRow label={ISSUE_MOVE_DIALOG.to} value={`${team} › ${board.name}`} testId="issue-move-to" />
        <div className="flex flex-col gap-2">
          <p className="text-xs text-muted-foreground">{ISSUE_MOVE_DIALOG.whatChanges}</p>
          {preview
            ? issueMoveRows(preview, { user: user?.name || user?.email, agent: agent?.name }).map((row) => (
                <MoveRow key={row.id} label={row.label} value={row.value} testId={`issue-move-row-${row.id}`} />
              ))
            : refusal === null && <SkeletonRows rows={4} rowHeight={22} dot={false} className="-mx-3" />}
        </div>
        {refusal !== null && (
          <div className="flex items-start gap-2 text-sm text-yellow-400" data-testid="issue-move-refusal">
            <UiWarningIcon aria-hidden className="mt-0.5 size-4 shrink-0" />
            <span className="min-w-0">{refusal}</span>
          </div>
        )}
      </div>
    </Prompt>
  )
}

function MoveRow({ label, value, testId }: { label: string; value: string; testId: string }) {
  return (
    <div className="flex items-baseline gap-3 text-sm" data-testid={testId}>
      <span className="shrink-0 text-muted-foreground">{label}</span>
      <span className="ml-auto line-clamp-2 min-w-0 text-right">{value}</span>
    </div>
  )
}

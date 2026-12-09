import { useEffect, useMemo, useState } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import type { Board, Issue, IssueLabel, Team } from "@/db/schema"
import { formatDateForMutation, type IssueEstimation } from "@/lib/domain"
import { issueCollection, issueLabelCollection } from "@/lib/collections"
import { assigneeWrite } from "@/lib/issue-assignee"
import { useAgentRows } from "@/hooks/use-agent-row"
import { useSession } from "@/hooks/use-session"
import { trpc } from "@/lib/trpc-client"
import { deleteIssuePrompt, promptActions } from "@/lib/prompts"
import {
  useTeamLabels,
  useTeamUsers,
} from "@/hooks/use-team-data"
import { useMoveIssue } from "@/hooks/use-move-issue"
import { useMoveTargets } from "@/hooks/use-move-targets"
import { useTeamStatusesContext } from "@/hooks/use-team-statuses"
import { useDuplicateInterception } from "@/hooks/use-duplicate-interception"
import { statusUpdatePayload } from "@/lib/team-statuses"
import { useIssueRefs } from "@/components/issue-ref-provider"
import { MoveBoardConfirmDialog } from "@/components/issue-properties/move-board-confirm"
import { ScopePicker } from "@/components/scope-picker"
import {
  EstimateSelect,
  PrioritySelect,
  StatusSelect,
} from "@/components/issue-properties/property-select"
import { SCOPE_SELECT_COPY } from "@exp/domain-contract/scope-picker"
import {
  RELATION_SIDES,
  pickLabel,
  useAddRelation,
} from "@/components/issue-relations-card"
import {
  Menu,
  Prompt,
  issueMenuEntries,
  type IssueMenuCondition,
  type MenuTarget,
  conceptIcon,
} from "@exp/ui"
import type { IssueMenuSelection } from "./selection"
import { dueDateSlot } from "./due-date-presets"
import {
  assigneeSlot,
  boardSlot,
  estimateSlot,
  labelsSlot,
  prioritySlot,
  statusSlot,
} from "./submenus"

const ListTodo = conceptIcon(`ui-move-to-backlog`)

// The rows, their order and their glyphs are `@exp/ui` ISSUE_MENU_LAYOUT's:
// this session only fills each row's slot (the verb, the current value, the
// picker body) from the live issue, and `Menu` draws them — at the pointer
// on a pointer device, as a bottom sheet on a phone.

const NO_ISSUE_LABELS: IssueLabel[] = []

type MenuPicker = `status` | `priority` | `estimate` | `move`

export function IssueMenuSession({
  target,
  team,
  open,
  onOpenChange,
  selection,
}: {
  target: MenuTarget
  team: Team | null
  open: boolean
  onOpenChange: (open: boolean) => void
  /** The list the row belongs to, when it takes a selection (phones). */
  selection?: IssueMenuSelection
}) {
  const issueId = target.id
  const { data: issueRows, isReady: issueReady } = useLiveQuery(
    (query) =>
      query
        .from({ issues: issueCollection })
        .where(({ issues }) => eq(issues.id, issueId))
  )
  const issue = (issueRows?.[0] ?? null) as Issue | null
  const { data: issueLabelRows } = useLiveQuery(
    (query) =>
      query
        .from({ issueLabels: issueLabelCollection })
        .where(({ issueLabels }) => eq(issueLabels.issueId, issueId))
  )
  const labels = useTeamLabels(team?.id)
  const issueLabels = useMemo(() => {
    const ids = new Set(
      ((issueLabelRows ?? NO_ISSUE_LABELS) as IssueLabel[]).map(
        (row) => row.labelId
      )
    )
    return labels.filter((label) => ids.has(label.id))
  }, [issueLabelRows, labels])
  const { teams, boards } = useMoveTargets()
  const moveIssue = useMoveIssue()
  const { users, userMap } = useTeamUsers(team?.id)
  // #EXP-1383: the team's agents follow the members in the assignee rows.
  const agents = useAgentRows(team?.id)
  const { data: authSession } = useSession()
  const { resolve: resolveStatus, options: statusOptions } =
    useTeamStatusesContext()
  const issueRefs = useIssueRefs()
  const estimation = (team?.estimationType ?? `none`) as IssueEstimation

  // The issue left the synced set under the menu (deleted, moved out of
  // reach): nothing to act on.
  useEffect(() => {
    if (open && issueReady && !issue) onOpenChange(false)
  }, [open, issueReady, issue, onOpenChange])

  const updateIssue = async (updates: {
    assigneeId?: Issue[`assigneeId`]
    assigneeAgentId?: Issue[`assigneeAgentId`]
    dueDate?: Issue[`dueDate`]
    duplicateOfId?: Issue[`duplicateOfId`]
    estimate?: Issue[`estimate`]
    priority?: Issue[`priority`]
    status?: Issue[`status`]
    statusId?: string
  }) => {
    await trpc.issues.update.mutate({ id: issueId, ...updates })
  }

  const { handleStatusChange, duplicatePicker } = useDuplicateInterception({
    issueId,
    onStatusChange: (next) => updateIssue(statusUpdatePayload(next)),
  })

  // EXP-760: the same six sides the issue header's `…` offers, from the one
  // hook that owns the picker and the duplicate dual-write.
  const addRelation = useAddRelation(issueId)

  // The pick lands in the shared confirmation dialog first, because the
  // server renumbers the issue in the target board (EXP-428 — same flow as
  // the detail sidebar's BoardPicker).
  const [pendingBoard, setPendingBoard] = useState<Board | null>(null)
  // #EXP-2628: Status, Priority, Estimate and "Move to board" open THE genUI
  // Select at the menu's anchor (the ScopePicker for the move).
  const [picker, setPicker] = useState<MenuPicker | null>(null)
  // The closing menu leaves the focus to the picker (a restore dismisses it).
  const [handoff, setHandoff] = useState(false)
  // Deferred past the menu close + focus restore so the popup's focus does
  // not fight Radix.
  const openPicker = (kind: MenuPicker) => () => {
    setHandoff(true)
    setTimeout(() => setPicker(kind), 0)
  }
  const pickerOpen = (kind: MenuPicker) => ({
    open: picker === kind,
    onOpenChange: (next: boolean) => {
      if (!next) setPicker((current) => (current === kind ? null : current))
    },
  })
  // EXP-1215: Delete confirms in the shared `delete-issue` prompt, the card
  // the header's `…` menu and the phone menu raise too.
  const [deleteOpen, setDeleteOpen] = useState(false)
  const deleteCopy = deleteIssuePrompt(issue?.identifier ?? ``)

  const toggleLabel = async (labelId: string) => {
    const has = issueLabels.some((label) => label.id === labelId)
    if (has) {
      await trpc.issueLabels.remove.mutate({ issueId, labelId })
      return
    }
    await trpc.issueLabels.add.mutate({ issueId, labelId })
  }

  const copyText = async (value: string) => {
    if (typeof navigator === `undefined` || !navigator.clipboard) return
    await navigator.clipboard.writeText(value)
  }

  const statusOption = issue ? resolveStatus(issue) : null
  const isCompleted = statusOption?.category === `completed`
  const selectedAssignee =
    issue?.assigneeId ? (userMap.get(issue.assigneeId) ?? null) : null
  const orderedUsers = useMemo(
    () =>
      [...users].sort((left, right) => {
        if (left.id === issue?.assigneeId) return -1
        if (right.id === issue?.assigneeId) return 1
        return left.name.localeCompare(right.name)
      }),
    [users, issue?.assigneeId]
  )

  const conditions = new Set<IssueMenuCondition>()
  if (selection) conditions.add(`phone`)
  if (issue?.duplicateOfId) conditions.add(`duplicate`)
  if (estimation !== `none`) conditions.add(`estimation`)
  if (boards.length > 1) conditions.add(`boards`)

  const entries =
    issue && statusOption
      ? issueMenuEntries({
          header: { identifier: issue.identifier, title: issue.title },
          conditions,
          slots: {
            open: {
              onSelect: () =>
                issueRefs?.open(issue.identifier, { from: target.from }),
            },
            // Convenience toggle — deliberately an ENUM write (EXP-314): it
            // lands on the team's builtin Done / Backlog rows via the anchor
            // derivation, like the native swipe actions. The LABEL keys off
            // the resolved category, so a custom completed status still reads
            // "Move to backlog".
            "toggle-done": {
              ...(isCompleted
                ? { label: `Move to backlog`, icon: ListTodo }
                : {}),
              onSelect: () => {
                void updateIssue({ status: isCompleted ? `backlog` : `done` })
              },
            },
            "copy-id": { onSelect: () => void copyText(issue.identifier) },
            // Mobile multi-select entry (FEED-12): the long-press already
            // opens this menu, so selection mode starts from a row; md+
            // selects via the row checkboxes.
            ...(selection
              ? {
                  select: {
                    label: selection.isSelected(issue.id) ? `Deselect` : `Select`,
                    phoneOnly: true,
                    onSelect: () => selection.toggle(issue.id),
                  },
                }
              : {}),
            // Server restores 'backlog' and clears the link atomically.
            "unmark-duplicate": {
              onSelect: () => void updateIssue({ duplicateOfId: null }),
            },
            status: statusSlot({ status: statusOption, onOpen: openPicker(`status`) }),
            assignee: assigneeSlot({
              assigneeId: issue.assigneeId,
              assigneeAgentId: issue.assigneeAgentId,
              orderedUsers,
              agents,
              me: authSession?.user?.id ?? null,
              selectedAssignee,
              onSelect: (next) => void updateIssue(assigneeWrite(next)),
            }),
            priority: prioritySlot({ priority: issue.priority, onOpen: openPicker(`priority`) }),
            labels: labelsSlot({
              labels,
              selectedLabelIds: new Set(issueLabels.map((label) => label.id)),
              onToggle: (labelId) => void toggleLabel(labelId),
            }),
            estimate: estimateSlot({
              estimate: issue.estimate,
              estimation,
              onOpen: openPicker(`estimate`),
            }),
            "due-date": dueDateSlot({
              dueDate: issue.dueDate,
              onApplyDueDate: (date) =>
                void updateIssue({ dueDate: formatDateForMutation(date) }),
            }),
            "move-board": boardSlot({ onOpen: openPicker(`move`) }),
            // EXP-760: the same six sides the issue header's `…` offers.
            "add-relation": {
              contentClassName: `w-[12rem]`,
              entries: RELATION_SIDES.filter((entry) => entry.pickable).map(
                (entry) => ({
                  kind: `item` as const,
                  id: entry.side,
                  label: pickLabel(entry.type, entry.direction),
                  icon: entry.icon,
                  onSelect: () => addRelation.pick(entry),
                })
              ),
            },
            // EXP-1215: confirms in the shared prompt, opened deferred past
            // the menu close + focus restore, like the move confirm.
            delete: { onSelect: () => setTimeout(() => setDeleteOpen(true), 0) },
          },
        })
      : []

  return (
    <>
      <Menu
        mode="pointer"
        anchor={target.anchor}
        open={open && issue !== null && statusOption !== null}
        onOpenChange={onOpenChange}
        entries={entries}
        aria-label="Issue actions"
        title={issue?.identifier}
        contentClassName="w-(--menu-max-width)"
        returnFocus={handoff ? null : target.origin}
        data-testid="issue-context-menu"
      />

      {duplicatePicker}

      {issue && statusOption && (
        <>
          <StatusSelect
            statuses={statusOptions}
            value={statusOption.id}
            onPick={handleStatusChange}
            anchor={target.anchor}
            {...pickerOpen(`status`)}
          />
          <PrioritySelect
            value={issue.priority}
            onPick={(priority) => void updateIssue({ priority })}
            anchor={target.anchor}
            {...pickerOpen(`priority`)}
          />
          <EstimateSelect
            value={issue.estimate}
            estimation={estimation}
            onPick={(estimate) => void updateIssue({ estimate })}
            anchor={target.anchor}
            {...pickerOpen(`estimate`)}
          />
        </>
      )}
      {issue && (
        <ScopePicker
          mode="teamBoard"
          teams={teams}
          boards={boards}
          value={{ teamId: issue.teamId, boardId: issue.boardId, teamIds: null }}
          onPick={(option) => {
            const board = boards.find((row) => row.id === option.board)
            // The pick lands in the confirmation first (the server renumbers).
            if (board && board.id !== issue.boardId) setPendingBoard(board)
          }}
          hideTrigger
          anchor={target.anchor}
          title={SCOPE_SELECT_COPY.moveTitle}
          {...pickerOpen(`move`)}
        />
      )}
      {addRelation.dialog}

      <MoveBoardConfirmDialog
        board={pendingBoard}
        issueId={issueId}
        teamId={issue?.teamId ?? ``}
        issueIdentifier={issue?.identifier ?? ``}
        onCancel={() => setPendingBoard(null)}
        onConfirm={(board) => {
          if (board.id === issue?.boardId) return
          // Another team's issue leaves this list: follow it (#EXP-2269).
          if (board.teamId !== issue?.teamId) return moveIssue(issueId, board.id)
          void trpc.issues.move.mutate({ id: issueId, boardId: board.id })
        }}
      />

      <Prompt
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        data-testid="issue-delete-confirm"
        title={deleteCopy.title}
        body={deleteCopy.body}
        actions={promptActions(deleteCopy, {
          delete: {
            onSelect: async () => {
              await trpc.issues.delete.mutate({ id: issueId })
              setDeleteOpen(false)
            },
          },
        })}
      />
    </>
  )
}

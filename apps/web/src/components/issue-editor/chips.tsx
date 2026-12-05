import type { ReactNode } from "react"
import type { User } from "@/db/schema"
import type { IssuePriority } from "@/lib/domain"
import { useTeamStatusesContext } from "@/hooks/use-team-statuses"
import {
  creatableStatusOptions,
  type StatusRowOption,
} from "@/lib/team-statuses"
import { useAgentRows } from "@/hooks/use-agent-row"
import type { IssueAssignee } from "@/lib/issue-assignee"
import { AssigneePicker } from "@/components/issue-properties/assignee-picker"
import { LabelPicker } from "@/components/issue-properties/label-picker"
import {
  getPriorityConfig,
  priorities,
  PriorityIcon,
} from "@/components/issue-properties/priority-dropdown"
import {
  toStatusMenuOption,
  toStatusPickerStatuses,
} from "@/components/issue-properties/status-dropdown"
import {
  PriorityPicker,
  StatusPicker,
  Button,
  conceptIcon,
  DatePicker,
  Pill,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@exp/ui"

const Ellipsis = conceptIcon(`ui-more`)

const DueDateGlyph = conceptIcon(`ui-due-date`)

export interface IssueEditorChipsProps {
  // EXP-314: the RESOLVED team status row (never a bare enum) so a custom
  // status survives a round-trip through the editor.
  status: StatusRowOption
  priority: IssuePriority
  assigneeId: string | null
  /** #EXP-1383: an agent assignee (exclusive with `assigneeId`). */
  assigneeAgentId?: string | null
  selectedLabelIds: string[]
  teamId: string
  users: User[]
  /** `YYYY-MM-DD`, or null for "no due date" (REV2-49: no time of day). */
  dueDate: string | null
  hideAssignee?: boolean
  hideDueDateChip?: boolean
  disableStatus?: boolean
  disabled?: boolean
  chipRowExtras?: ReactNode
  overflowMenuItems?: ReactNode
  onStatusChange: (status: StatusRowOption) => void | Promise<void>
  onPriorityChange: (priority: IssuePriority) => void | Promise<void>
  /** The pick as both columns (`assigneeWrite`), the cleared one null. */
  onAssigneeChange: (assignee: IssueAssignee) => void | Promise<void>
  onToggleLabel: (labelId: string) => void | Promise<void>
  onDueDateSelect: (date: string | null) => void | Promise<void>
}

export function IssueEditorChips({
  status,
  priority,
  assigneeId,
  assigneeAgentId = null,
  selectedLabelIds,
  teamId,
  users,
  dueDate,
  hideAssignee,
  hideDueDateChip,
  disableStatus,
  disabled,
  chipRowExtras,
  overflowMenuItems,
  onStatusChange,
  onPriorityChange,
  onAssigneeChange,
  onToggleLabel,
  onDueDateSelect,
}: IssueEditorChipsProps) {
  const { options, byId } = useTeamStatusesContext()
  // #EXP-1383: the team's agents follow the members in the picker.
  const agents = useAgentRows(teamId)
  const statusOptions = creatableStatusOptions(options)
  // EXP-958: both chips draw the RESOLVED property the editor holds, never
  // the picker's matched option — a duplicate-status issue is not in
  // `creatableStatusOptions` and an unknown priority is not in the table, so
  // a match would be empty where the resolver already falls back (REV2-85).
  const statusTrigger = toStatusMenuOption(status)
  const StatusTriggerIcon = statusTrigger.icon
  const priorityTrigger = getPriorityConfig(priority)

  return (
    <>
      <StatusPicker
        statuses={toStatusPickerStatuses(statusOptions)}
        value={status.id}
        disabled={disabled || disableStatus}
        width="sm"
        onChange={(id) => {
          const picked = byId.get(id)
          if (picked) void onStatusChange(picked)
        }}
        mobileTitle="Status"
        trigger={
          <Pill
            mode="action"
            disabled={disabled || disableStatus}
            leading={
              <StatusTriggerIcon
                className={`!h-3 !w-3 ${statusTrigger.color}`}
                style={
                  statusTrigger.colorHex
                    ? { color: statusTrigger.colorHex }
                    : undefined
                }
              />
            }
          >
            {statusTrigger.label}
          </Pill>
        }
      />

      <PriorityPicker
        options={priorities}
        value={priority}
        disabled={disabled}
        width="sm"
        onChange={(next) => void onPriorityChange(next as IssuePriority)}
        mobileTitle="Priority"
        trigger={
          <Pill
            mode="action"
            disabled={disabled}
            leading={
              <PriorityIcon
                priority={priorityTrigger.value}
                className="!h-3 !w-3"
              />
            }
          >
            {priorityTrigger.label}
          </Pill>
        }
      />

      {!hideAssignee && (
        <AssigneePicker
          disabled={disabled}
          users={users}
          agents={agents}
          selectedUserId={assigneeId}
          selectedAgentId={assigneeAgentId}
          onSelect={(next) => void onAssigneeChange(next)}
        />
      )}

      <LabelPicker
        disabled={disabled}
        teamId={teamId}
        selectedLabelIds={selectedLabelIds}
        onToggle={onToggleLabel}
      />

      {!hideDueDateChip && (
        <DatePicker
          value={dueDate}
          onChange={(date) => {
            void onDueDateSelect(date)
          }}
          disabled={disabled}
          align="start"
          renderTrigger={({ label }) => (
            <Pill
              mode="action"
              disabled={disabled}
              leading={<DueDateGlyph className="size-3" />}
            >
              {label}
            </Pill>
          )}
        />
      )}

      {chipRowExtras}

      {overflowMenuItems && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="More options"
              disabled={disabled}
              className="text-muted-foreground shrink-0"
            >
              <Ellipsis className="size-3" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            {overflowMenuItems}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </>
  )
}

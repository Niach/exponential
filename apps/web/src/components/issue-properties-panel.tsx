import type { ReactNode } from "react"
import { conceptIcon, Pill, DatePicker, BoardGlyph, useInk } from "@exp/ui"
import type { User } from "@/db/schema"
import type { IssueEstimation, IssuePriority, IssueSource } from "@/lib/domain"
import { useTeamStatusesContext } from "@/hooks/use-team-statuses"
import {
  creatableStatusOptions,
  type StatusRowOption,
} from "@/lib/team-statuses"
import { cn } from "@/lib/utils"
import { dueDateTone, dueDateToneClass } from "@/lib/issue-due-date"
import { estimateShortLabel } from "@/lib/issue-estimate"
import {
  getPriorityConfig,
  PriorityIcon,
} from "@/components/issue-properties/priority-dropdown"
import { toStatusMenuOption } from "@/components/issue-properties/status-dropdown"
import {
  EstimateSelect,
  PrioritySelect,
  StatusSelect,
} from "@/components/issue-properties/property-select"
import { AssigneePicker } from "@/components/issue-properties/assignee-picker"
import { useAgentRows } from "@/hooks/use-agent-row"
import type { IssueAssignee } from "@/lib/issue-assignee"
import { LabelPicker } from "@/components/issue-properties/label-picker"
import { BoardPicker } from "@/components/issue-properties/board-picker"
import { SubtleTrigger } from "@/components/issue-properties/subtle-trigger"

const Megaphone = conceptIcon(`ui-widget`)

export interface IssuePropertiesPanelProps {
  // EXP-314: the RESOLVED team status row. The duplicate-category row stays in
  // the menu (the picker intercepts it), matching the pre-EXP-314 control.
  status: StatusRowOption
  onStatusChange: (status: StatusRowOption) => void | Promise<void>
  priority: IssuePriority
  onPriorityChange: (priority: IssuePriority) => void | Promise<void>
  assigneeId: string | null
  /** #EXP-1383: an agent assignee (exclusive with `assigneeId`). */
  assigneeAgentId?: string | null
  /** The pick as both columns (`assigneeWrite`), the cleared one null. */
  onAssigneeChange: (assignee: IssueAssignee) => void | Promise<void>
  users: User[]
  teamId: string
  selectedLabelIds: string[]
  onToggleLabel: (labelId: string) => void | Promise<void>
  /** `YYYY-MM-DD`, or null for "no due date" — the wire format, never a
   *  `Date` (REV2-49: a due date has no time of day). */
  dueDate: string | null
  onDueDateSelect: (date: string | null) => void | Promise<void>
  /** EXP-630: story points on the team's scale. The chip renders only when
   *  a handler is given (the create form has none) and the team uses
   *  estimates (`estimation` other than `none`). */
  estimate?: number | null
  estimation?: IssueEstimation
  onEstimateChange?: (estimate: number | null) => void | Promise<void>
  // Where the issue came from. Only `widget` renders anything (a muted
  // "Feedback widget" pill); `user` (the default) shows nothing.
  source?: IssueSource
  boardColor: string
  boardPrefix: string
  /** The read-only board chip's label ×4 (board NAME); falls back to the
   *  prefix. */
  boardName?: string
  // Board glyph inputs for the read-only chip (EXP-449: icon+color instead
  // of the anonymous dot).
  boardIcon?: string | null
  boardRepositoryId?: string | null
  // Move-to-board control (EXP-57). Optional: when boardId +
  // onBoardChange are provided the read-only board chip becomes a picker
  // (detail view); surfaces without a move affordance simply omit them.
  boardId?: string
  /** The issue to move; only read alongside a picker. */
  issueId?: string
  onBoardChange?: (boardId: string) => void | Promise<void>
  // Names the issue in the move confirmation; only read alongside a picker.
  issueIdentifier?: string | null
  disabled?: boolean
  /** EXP-1170 (the New issue page): only creatable statuses (no duplicate
   *  category — a new issue has nothing to duplicate). */
  creatableOnly?: boolean
  /** #EXP-2696 (new-composer.json `bottomRow.issue`): the New composer's
   *  row has no due date. */
  hideDueDate?: boolean
  /** EXP-1170: no board chip at all (New issue: #EXP-2249 the scope pill is its first line). */
  hideBoard?: boolean
  /** #EXP-2668: chips before Status (New issue's board chip). */
  leading?: ReactNode
  /** #EXP-2696: `subtle` = the New composer's row under the box: every
   *  value is THE genUI Select's `subtle` trigger (icon + text + chevron, no
   *  border or fill, muted), like the composer's agent/device values.
   *  Default `chips` (the issue page, the New issue page). */
  variant?: `chips` | `subtle`
  /** Extra classes for the chip row's own container, so hosts can drop it
   *  into their own card without fighting a baked-in border. */
  className?: string
}

/** The Select's `.xui-container` has no intrinsic width (#EXP-2663): lift
 *  it so the subtle trigger hugs its text (the composer's `HUG`). */
const SUBTLE_HUG = `shrink-0 [&_.xui-container]:w-max! [&_.xui-container]:[container-type:normal]!`

const DueDateGlyph = conceptIcon(`ui-due-date`)
const EstimateGlyph = conceptIcon(`ui-estimate`)

// EXP-630: story points as a chip + THE Select (#EXP-2628).
function EstimateControl({
  disabled,
  estimate,
  estimation,
  onEstimateChange,
}: {
  disabled?: boolean
  estimate: number | null
  estimation: IssueEstimation
  onEstimateChange: (estimate: number | null) => void | Promise<void>
}) {
  return (
    <EstimateSelect
      value={estimate}
      estimation={estimation}
      disabled={disabled}
      onPick={(next) => void onEstimateChange(next)}
      trigger={
        <Pill mode="action" disabled={disabled}>
          <EstimateGlyph className="size-3" />
          {estimate === null ? `Estimate` : estimateShortLabel(estimate, estimation)}
        </Pill>
      }
    />
  )
}

function DueDateControl({
  disabled,
  dueDate,
  onDueDateSelect,
}: Pick<
  IssuePropertiesPanelProps,
  `disabled` | `dueDate` | `onDueDateSelect`
>) {
  return (
    <DatePicker
      value={dueDate}
      onChange={(date) => void onDueDateSelect(date)}
      disabled={disabled}
      align="start"
      renderTrigger={({ label }) => (
        <Pill mode="action" disabled={disabled}>
          {/* Urgency tints the GLYPH only ×4 (overdue red, today orange). */}
          <DueDateGlyph
            className={cn(
              `size-3`,
              dueDate &&
                dueDateTone(dueDate) !== `upcoming` &&
                dueDateToneClass(dueDate)
            )}
          />
          {label}
        </Pill>
      )}
    />
  )
}

function BoardChip({
  boardColor,
  boardPrefix,
  boardName,
  boardIcon,
  boardRepositoryId,
}: Pick<
  IssuePropertiesPanelProps,
  `boardColor` | `boardPrefix` | `boardName` | `boardIcon` | `boardRepositoryId`
>) {
  return (
    <div className="inline-flex shrink-0 items-center gap-1.5 rounded-md bg-accent/50 px-2 py-0.5 text-xs font-medium text-foreground">
      <BoardGlyph
        board={{
          icon: boardIcon,
          repositoryId: boardRepositoryId,
          color: boardColor,
        }}
        className="size-3.5"
      />
      {boardName || boardPrefix}
    </div>
  )
}

const AgentSourceIcon = conceptIcon(`ui-agent-source`)

// Muted origin pill shown only for issues without a user creator: feedback
// that came in through the embeddable widget, or a bug report filed by a
// coding agent via the MCP `exponential_report_bug` tool (EXP-496).
function SourceChip({ source }: { source: string }) {
  const Icon = source === `agent` ? AgentSourceIcon : Megaphone
  return (
    <Pill
      className="font-normal text-muted-foreground"
      leading={<Icon className="size-3" />}
    >
      {source === `agent` ? `Agent` : `Feedback widget`}
    </Pill>
  )
}

export function IssuePropertiesPanel(props: IssuePropertiesPanelProps) {
  const ink = useInk()
  const {
    status,
    onStatusChange,
    priority,
    onPriorityChange,
    assigneeId,
    assigneeAgentId = null,
    onAssigneeChange,
    users,
    teamId,
    selectedLabelIds,
    onToggleLabel,
    disabled,
  } = props

  // Solo team (exactly one human member): hide the assignee control
  // entirely — nobody else to assign to. `users` is the bot-excluded member
  // list; length 0 means still loading (never a genuine empty), so multi-member
  // teams never briefly read as solo.
  // #EXP-1383: the team's agents are someone to assign to as well.
  const agents = useAgentRows(teamId)
  const isSolo = users.length === 1 && agents.length === 0 && !assigneeAgentId
  const { options: teamStatusOptions } = useTeamStatusesContext()

  // EXP-958: both chips draw the RESOLVED property the panel was handed,
  // never the picker's matched option — the resolvers already fall back for a
  // value the table does not carry (REV2-85), where a match would be empty.
  const subtle = props.variant === `subtle`
  const statusTrigger = toStatusMenuOption(status)
  const StatusTriggerIcon = statusTrigger.icon
  const priorityTrigger = getPriorityConfig(priority)

  const statusControl = (
    <StatusSelect
      statuses={
        props.creatableOnly
          ? creatableStatusOptions(teamStatusOptions)
          : teamStatusOptions
      }
      value={status.id}
      disabled={disabled}
      onPick={(picked) => void onStatusChange(picked)}
      subtle={subtle}
      className={subtle ? SUBTLE_HUG : undefined}
      trigger={subtle ? undefined : 
        <Pill mode="action" disabled={disabled}>
          <StatusTriggerIcon
            className={`!h-3 !w-3 ${statusTrigger.color}`}
            style={
              statusTrigger.colorHex
                ? { color: statusTrigger.colorHex }
                : undefined
            }
          />
          {statusTrigger.label}
        </Pill>
      }
    />
  )

  const priorityControl = (
    <PrioritySelect
      value={priority}
      disabled={disabled}
      onPick={(next) => void onPriorityChange(next)}
      subtle={subtle}
      className={subtle ? SUBTLE_HUG : undefined}
      trigger={subtle ? undefined : 
        <Pill mode="action" disabled={disabled}>
          <PriorityIcon priority={priorityTrigger.value} className="!h-3 !w-3" />
          {priorityTrigger.label}
        </Pill>
      }
    />
  )

  const assigneeControl = (
    <AssigneePicker
      disabled={disabled}
      users={users}
      agents={agents}
      selectedUserId={assigneeId}
      selectedAgentId={assigneeAgentId}
      onSelect={(next) => void onAssigneeChange(next)}
      subtle={subtle}
    />
  )

  const labelControl = (
    <LabelPicker
      disabled={disabled}
      teamId={teamId}
      selectedLabelIds={selectedLabelIds}
      onToggle={onToggleLabel}
      renderTrigger={
        subtle
          ? (selected) => (
              <SubtleTrigger disabled={disabled} data-testid="labels-subtle-trigger">
                {selected.length > 0 && (
                  <span className="flex items-center -space-x-0.5">
                    {selected.slice(0, 3).map((label) => (
                      <span
                        key={label.id}
                        className="h-2 w-2 shrink-0 rounded-full ring-1 ring-background"
                        style={{ backgroundColor: ink(label.color) }}
                      />
                    ))}
                  </span>
                )}
                <span className="truncate">
                  {selected.length > 0
                    ? selected.map((label) => label.name).join(`, `)
                    : `Labels`}
                </span>
              </SubtleTrigger>
            )
          : undefined
      }
    />
  )

  const dueDateControl = (
    <DueDateControl
      disabled={disabled}
      dueDate={props.dueDate}
      onDueDateSelect={props.onDueDateSelect}
    />
  )

  const estimateControl =
    props.onEstimateChange && props.estimation && props.estimation !== `none` ? (
      <EstimateControl
        disabled={disabled}
        estimate={props.estimate ?? null}
        estimation={props.estimation}
        onEstimateChange={props.onEstimateChange}
      />
    ) : null

  const boardChip = props.hideBoard ? null : props.boardId &&
    props.issueId &&
    props.onBoardChange ? (
      <BoardPicker
        disabled={disabled}
        teamId={teamId}
        selectedBoardId={props.boardId}
        issueId={props.issueId}
        issueIdentifier={props.issueIdentifier}
        onSelect={props.onBoardChange}
      />
    ) : (
      <BoardChip
        boardColor={props.boardColor}
        boardPrefix={props.boardPrefix}
        boardName={props.boardName}
        boardIcon={props.boardIcon}
        boardRepositoryId={props.boardRepositoryId}
      />
    )

  const source = props.source
  const sourceChip =
    source === `widget` || source === `agent` ? (
      <SourceChip source={source} />
    ) : null

  // EXP-568: ONE layout. The properties moved to the top of the reading
  // column on every viewport (the desktop sidebar is gone), so the row owns no
  // chrome of its own — the host wraps it in the glass card that separates it
  // from the title above and the description below.
  return (
    <div
      className={cn(
        `flex flex-wrap items-center px-3 py-2`,
        subtle ? `gap-1` : `gap-1.5`,
        props.className
      )}
    >
      {props.leading}
      {statusControl}
      {priorityControl}
      {!isSolo && assigneeControl}
      {labelControl}
      {!props.hideDueDate && dueDateControl}
      {estimateControl}
      {boardChip}
      {sourceChip}
    </div>
  )
}

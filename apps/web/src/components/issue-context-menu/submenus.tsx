import type { Issue, Label, User } from "@/db/schema"
import { getIssuePriorityConfig } from "@/lib/domain"
import type { StatusRowOption } from "@/lib/team-statuses"
import { StatusIcon } from "@/components/issue-properties/status-dropdown"
import {
  assigneeFromPickerValue,
  assigneePickerItems,
  assigneePickerValue,
  assigneeAgentValue,
  conceptIcon,
  labelPickerItems,
  PickerItemBody,
  PickerMenuRows,
  UserAvatar,
  type IssueMenuSlot,
} from "@exp/ui"
import { displayUserName } from "@/lib/user-display"
import type { IssueAssignee } from "@/lib/issue-assignee"
import type { SyncedAgent } from "@/components/team/agents-section"
import { visibleAgent } from "@exp/domain-contract/agent-settings"
import type { IssueEstimation } from "@/lib/domain"
import { estimateShortLabel } from "@/lib/issue-estimate"

// EXP-957 → the UI cleanup batch — every submenu here is a SLOT of the shared
// issue menu layout (`@exp/ui` `issueMenuEntries`): the row's glyph and
// current value (it mirrors the ROW, EXP-59), and a body of the typed
// pickers' own rows through `PickerMenuRows` — so a board row, a label row,
// a member row and a status row are built in exactly ONE place, and the
// selection language is the picker's (single = check, multi = highlight) in
// the dropdown and in the phone sheet alike.

const UnassignedIcon = conceptIcon(`ui-unassigned`)

// #EXP-2628: Status, Priority and Estimate are ITEMS opening THE genUI
// Select at the menu's anchor (`IssueMenuSession` mounts it); the item keeps
// the current value beside its label.
export function statusSlot({
  status,
  onOpen,
}: {
  /** The RESOLVED team status row of this issue (EXP-314). */
  status: StatusRowOption
  onOpen: () => void
}): IssueMenuSlot {
  // The CURRENT status, not a generic glyph (EXP-59).
  return { icon: <StatusIcon option={status} />, value: status.name, onSelect: onOpen }
}

export function assigneeSlot({
  assigneeId,
  assigneeAgentId = null,
  orderedUsers,
  agents = [],
  me = null,
  selectedAssignee,
  onSelect,
}: {
  assigneeId: Issue[`assigneeId`]
  /** #EXP-1383: an agent assignee (exclusive with `assigneeId`). */
  assigneeAgentId?: Issue[`assigneeAgentId`]
  orderedUsers: User[]
  /** #EXP-1383: the team's agents, after the members. */
  agents?: readonly SyncedAgent[]
  /** S-3: the viewer; another member's Assistant is never a row. */
  me?: string | null
  selectedAssignee: User | null
  onSelect: (assignee: IssueAssignee) => void
}): IssueMenuSlot {
  // Literally the `AssigneePicker`'s rows (EXP-1021), with its avatar.
  const members = orderedUsers.map((user) => ({
    id: user.id,
    name: displayUserName(user, user.id),
    email: user.email,
    image: user.image,
  }))
  const membersById = new Map(members.map((member) => [member.id, member]))
  const agentsByValue = new Map(agents.map((agent) => [assigneeAgentValue(agent.id), agent]))
  const selectedAgent = assigneeAgentId
    ? agents.find((agent) => agent.id === assigneeAgentId)
    : undefined
  return {
    // The current assignee's avatar (#EXP-1383: an agent's mark); the
    // person placeholder when unassigned.
    icon: selectedAgent ? (
      <UserAvatar size={16} user={null} agent={selectedAgent} />
    ) : selectedAssignee ? (
      <UserAvatar
        size={16}
        user={{
          id: selectedAssignee.id,
          name: displayUserName(selectedAssignee, selectedAssignee.id),
          image: selectedAssignee.image,
        }}
      />
    ) : (
      UnassignedIcon
    ),
    value: selectedAgent
      ? selectedAgent.name
      : selectedAssignee
        ? displayUserName(selectedAssignee, selectedAssignee.id)
        : `Unassigned`,
    contentClassName: `w-[15rem]`,
    body: (
      <PickerMenuRows
        mode="single"
        items={assigneePickerItems(members, agents.filter((agent) => visibleAgent(agent, me)))}
        value={assigneePickerValue({ assigneeId, assigneeAgentId })}
        onChange={(value) => onSelect(assigneeFromPickerValue(value))}
        noneLabel="Unassigned"
        onNone={() => onSelect(assigneeFromPickerValue(null))}
        emptyText="No team members yet"
        renderItem={(item) => (
          <>
            <UserAvatar
              size={20}
              user={membersById.get(item.value)}
              agent={agentsByValue.get(item.value) ?? null}
            />
            <PickerItemBody item={item} />
          </>
        )}
      />
    ),
  }
}

export function prioritySlot({
  priority,
  onOpen,
}: {
  priority: Issue[`priority`]
  onOpen: () => void
}): IssueMenuSlot {
  const config = getIssuePriorityConfig(priority)
  const PriorityIcon = config.icon
  return {
    icon: <PriorityIcon aria-hidden className={config.color} />,
    value: config.label,
    onSelect: onOpen,
  }
}

// EXP-57: move the issue to another board; it is renumbered there server-side.
// #EXP-2628: an item opening THE ScopePicker (the genUI Select) at the menu's
// anchor (`IssueMenuSession` mounts it).
export function boardSlot({ onOpen }: { onOpen: () => void }): IssueMenuSlot {
  return { onSelect: onOpen }
}

export function labelsSlot({
  labels,
  selectedLabelIds,
  onToggle,
}: {
  labels: Label[]
  selectedLabelIds: Set<string>
  onToggle: (labelId: string) => void
}): IssueMenuSlot {
  return {
    value:
      selectedLabelIds.size > 0 ? `${selectedLabelIds.size} selected` : `None`,
    contentClassName: `w-[15rem]`,
    body: (
      <PickerMenuRows
        mode="multi"
        items={labelPickerItems(labels)}
        value={[...selectedLabelIds]}
        onChange={(next) => {
          // The host toggles ONE label at a time (add and remove are two
          // calls), so read the single changed id back off the array.
          const added = next.find((id) => !selectedLabelIds.has(id))
          if (added !== undefined) {
            onToggle(added)
            return
          }
          const nextIds = new Set(next)
          const removed = [...selectedLabelIds].find((id) => !nextIds.has(id))
          if (removed !== undefined) onToggle(removed)
        }}
        emptyText="No labels yet"
      />
    ),
  }
}

// EXP-1074: story points on the team's scale (EXP-630). A team that does
// not estimate gets no row (the layout's `estimation` condition).
export function estimateSlot({
  estimate,
  estimation,
  onOpen,
}: {
  estimate: Issue[`estimate`]
  estimation: IssueEstimation
  onOpen: () => void
}): IssueMenuSlot {
  return {
    value: estimate === null ? `None` : estimateShortLabel(estimate, estimation),
    onSelect: onOpen,
  }
}

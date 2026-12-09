import type { ReactNode } from "react"
import type { MenuAnchor } from "@exp/ui"
import {
  estimateSelectChange,
  estimateSelectProps,
  prioritySelectProps,
  statusSelectProps,
} from "@exp/domain-contract/issue-property-select"
import { GenuiSelectAt } from "@/components/genui-select"
import type { IssueEstimation, IssuePriority } from "@/lib/domain"
import type { StatusRowOption } from "@/lib/team-statuses"

// #EXP-2628 (issue-property-select.json): an issue's Status, Priority and
// Estimate are picked through THE genUI Select ×4. Each host keeps its own
// trigger (a chip, a row, an icon button) or none (a menu item: `open` at
// `anchor`); the Select mounts only while it shows.

interface HostProps {
  disabled?: boolean
  trigger?: ReactNode
  anchor?: MenuAnchor
  open?: boolean
  onOpenChange?: (open: boolean) => void
  /** The phone sheet's title (default: the property's name). */
  title?: string
  className?: string
}

const asProps = (props: object) => props as unknown as Record<string, unknown>
const single = (raw: string | string[]) => (Array.isArray(raw) ? (raw[0] ?? ``) : raw)

export function StatusSelect({
  statuses,
  value,
  onPick,
  none,
  onNone,
  title,
  ...host
}: HostProps & {
  /** The team's RESOLVED rows this surface offers, in display order. */
  statuses: readonly StatusRowOption[]
  value: string | null
  onPick: (status: StatusRowOption) => void
  /** The PR automation rows: a trailing "Do nothing". */
  none?: boolean
  onNone?: () => void
}) {
  const props = statusSelectProps({
    statuses: statuses.map((row) => ({ id: row.id, name: row.name, icon: row.icon, color: row.colorHex, builtinKey: row.builtinKey })),
    value,
    none,
    title,
  })
  return (
    <GenuiSelectAt
      {...host}
      surfaceId="issue-status-select"
      props={asProps(props)}
      onChange={(raw) => {
        const id = single(raw)
        if (none && id === `none`) return onNone?.()
        const picked = statuses.find((row) => row.id === id)
        if (picked) onPick(picked)
      }}
    />
  )
}

export function PrioritySelect({
  value,
  onPick,
  title,
  ...host
}: HostProps & { value: IssuePriority | null; onPick: (priority: IssuePriority) => void }) {
  return (
    <GenuiSelectAt
      {...host}
      surfaceId="issue-priority-select"
      props={asProps(prioritySelectProps({ value, title }))}
      onChange={(raw) => {
        const next = single(raw)
        if (next) onPick(next as IssuePriority)
      }}
    />
  )
}

export function EstimateSelect({
  value,
  estimation,
  onPick,
  title,
  ...host
}: HostProps & { value: number | null; estimation: IssueEstimation; onPick: (estimate: number | null) => void }) {
  return (
    <GenuiSelectAt
      {...host}
      surfaceId="issue-estimate-select"
      props={asProps(estimateSelectProps({ scale: estimation, value, title }))}
      onChange={(raw) => onPick(estimateSelectChange(single(raw)))}
    />
  )
}

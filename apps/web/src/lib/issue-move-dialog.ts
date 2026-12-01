import type { issueMovePreview } from "@/lib/issue-move"
import { getIssueStatusConfig } from "@/lib/domain"

// #EXP-2269 (issue-move.json): the cross-team move dialog's words and its
// "What changes" rows, the twin of iOS `IssueMove`: the same rows in the same
// order, a row with nothing to say left out.

export type IssueMovePreview = Omit<ReturnType<typeof issueMovePreview>, `message`> & {
  message: string | null
}

export interface IssueMoveRow {
  id: string
  label: string
  value: string
}

const ARROW = `→`

export const ISSUE_MOVE_DIALOG = {
  title: (identifier: string) => `Move ${identifier}`,
  submit: (team: string) => `Move to ${team}`,
  cancel: `Cancel`,
  to: `To`,
  whatChanges: `What changes`,
  unassigned: `Unassigned`,
}

function keep(
  id: string,
  label: string,
  who: string | null | undefined,
  change: `kept` | `cleared` | `none`
): IssueMoveRow[] {
  if (change === `kept`) return [{ id, label, value: who ?? `Kept` }]
  if (change === `cleared`) {
    return [{ id, label, value: who ? `${who} ${ARROW} ${ISSUE_MOVE_DIALOG.unassigned}` : `Cleared` }]
  }
  return []
}

export function issueMoveRows(
  preview: IssueMovePreview,
  names: { user?: string | null; agent?: string | null } = {}
): IssueMoveRow[] {
  const anchor = getIssueStatusConfig(preview.status.anchor).label
  const from = preview.status.from?.name ?? anchor
  const to = preview.status.to?.name ?? anchor
  const labels = [
    ...preview.labels.kept.map((label) => label.name),
    ...preview.labels.created.map((label) => `${label.name} (new)`),
  ]
  const subscribers = preview.droppedSubscribers.length
  const relations =
    preview.droppedRelations.length + (preview.clearsDuplicateOf ? 1 : 0) + preview.clearedDuplicates.length
  return [
    { id: `identifier`, label: `Identifier`, value: `${preview.fromIdentifier} ${ARROW} ${preview.identifier}` },
    { id: `status`, label: `Status`, value: from === to ? from : `${from} ${ARROW} ${to}` },
    ...(labels.length > 0 ? [{ id: `labels`, label: `Labels`, value: labels.join(`, `) }] : []),
    ...keep(`assignee`, `Assignee`, names.user, preview.assignee.change),
    ...keep(`agent`, `Agent`, names.agent, preview.agent.change),
    ...(subscribers > 0 ? [{ id: `subscribers`, label: `Subscribers`, value: `${subscribers} dropped` }] : []),
    ...(relations > 0 ? [{ id: `relations`, label: `Relations`, value: `${relations} dropped` }] : []),
  ]
}

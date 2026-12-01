// #EXP-2255 (#EXP-2249 phase 4a): moving an issue to another board, within
// its team or across teams. fixtures/issue-move.json holds the spec + cases;
// the server (`issues.move`, `issues.movePreview`) applies this plan, elocal
// replays the same-team cases.

import fixture from "../fixtures/issue-move.json" with { type: "json" }

export type IssueMoveRefusal = keyof typeof fixture.refusals

export const ISSUE_MOVE_REFUSALS = fixture.refusals as Record<IssueMoveRefusal, string>

export interface IssueMoveLabel {
  id: string
  name: string
  color?: string
}

export interface IssueMoveInput {
  issue: {
    boardId: string
    teamId: string
    /** The anchor status (contract issueStatus). */
    status: string
    statusId: string | null
    /** The issue's status row is a builtin one (else custom or missing). */
    statusBuiltin: boolean
    assigneeId: string | null
    assigneeAgentId: string | null
    duplicateOfId: string | null
    labels: IssueMoveLabel[]
    subscriberIds: string[]
    /** Every issue_relations row on either side. */
    relationIds: string[]
    /** Issues whose duplicate_of is this one. */
    duplicateIds: string[]
    /** Linked sessions that have not ended. */
    liveSessions: number
    /** Linked PRs that are open or draft. */
    openPrs: number
  }
  target: {
    boardId: string
    teamId: string
    prefix: string
    nextNumber: number
    statuses: { id: string; builtinKey: string | null }[]
    labels: IssueMoveLabel[]
    memberIds: string[]
    agentIds: string[]
  }
}

export type IssueMoveKeep = `kept` | `cleared` | `none`

export interface IssueMovePlan {
  refusal: IssueMoveRefusal | null
  crossTeam: boolean
  identifier: string
  statusId: string | null
  statusMapped: `kept` | `builtin` | `anchor`
  labelsKept: { fromId: string; toId: string }[]
  labelsCreated: { name: string; color: string }[]
  assignee: IssueMoveKeep
  agent: IssueMoveKeep
  droppedSubscriberIds: string[]
  droppedRelationIds: string[]
  clearsDuplicateOf: boolean
  clearedDuplicateIds: string[]
}

const keep = (id: string | null, allowed: string[]): IssueMoveKeep =>
  id === null ? `none` : allowed.includes(id) ? `kept` : `cleared`

export function issueMovePlan({ issue, target }: IssueMoveInput): IssueMovePlan {
  const crossTeam = issue.teamId !== target.teamId
  const identifier = `${target.prefix}-${target.nextNumber}`
  let refusal: IssueMoveRefusal | null = null
  if (issue.boardId === target.boardId) refusal = `sameBoard`
  else if (crossTeam && issue.liveSessions > 0) refusal = `liveSession`
  else if (crossTeam && issue.openPrs > 0) refusal = `openPr`

  if (!crossTeam) {
    return {
      refusal,
      crossTeam,
      identifier,
      statusId: issue.statusId,
      statusMapped: `kept`,
      labelsKept: issue.labels.map((label) => ({ fromId: label.id, toId: label.id })),
      labelsCreated: [],
      assignee: issue.assigneeId === null ? `none` : `kept`,
      agent: issue.assigneeAgentId === null ? `none` : `kept`,
      droppedSubscriberIds: [],
      droppedRelationIds: [],
      clearsDuplicateOf: false,
      clearedDuplicateIds: [],
    }
  }

  const statusId =
    target.statuses.find((status) => status.builtinKey === issue.status)?.id ?? null
  const byName = new Map(target.labels.map((label) => [label.name.toLowerCase(), label.id]))
  const labelsKept: IssueMovePlan[`labelsKept`] = []
  const labelsCreated: IssueMovePlan[`labelsCreated`] = []
  for (const label of issue.labels) {
    const toId = byName.get(label.name.toLowerCase())
    if (toId) labelsKept.push({ fromId: label.id, toId })
    else labelsCreated.push({ name: label.name, color: label.color ?? `#6366f1` })
  }
  return {
    refusal,
    crossTeam,
    identifier,
    statusId,
    statusMapped: issue.statusBuiltin ? `builtin` : `anchor`,
    labelsKept,
    labelsCreated,
    assignee: keep(issue.assigneeId, target.memberIds),
    agent: keep(issue.assigneeAgentId, target.agentIds),
    droppedSubscriberIds: issue.subscriberIds.filter((id) => !target.memberIds.includes(id)),
    droppedRelationIds: [...issue.relationIds],
    clearsDuplicateOf: issue.duplicateOfId !== null,
    clearedDuplicateIds: [...issue.duplicateIds],
  }
}

export const ISSUE_MOVE_CASES = fixture.cases as {
  name: string
  input: IssueMoveInput
  expected: IssueMovePlan
}[]

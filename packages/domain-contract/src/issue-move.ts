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

/** One `board_moved` event of an issue the viewer sees. */
export interface IssueMoveRow {
  issueId: string
  teamId: string
  createdAt: string
  payload: Record<string, unknown> | null
}

const sameText = (a: unknown, b: string): boolean =>
  typeof a === `string` && a.toLowerCase() === b.toLowerCase()

/** #EXP-2270 (issue-move.json OLD LINKS): the issue an old link still names.
 *  `teamId` = the id of the link's team, null when the viewer can't know it. */
export function movedIssueId(input: {
  teamSlug: string
  teamId: string | null
  identifier: string
  moves: readonly IssueMoveRow[]
}): string | null {
  let newest: IssueMoveRow | null = null
  for (const move of input.moves) {
    const payload = move.payload ?? {}
    if (!sameText(payload.fromIdentifier, input.identifier)) continue
    const here = input.teamId
      ? (payload.fromTeamId ?? move.teamId) === input.teamId
      : sameText(payload.fromTeamSlug, input.teamSlug)
    if (here && (!newest || move.createdAt > newest.createdAt)) newest = move
  }
  return newest?.issueId ?? null
}

/** #EXP-2270 (issue-move.json PEOPLE): the names an issue's moves snapshot. */
export function movedPeople(
  events: readonly { type: string; createdAt: string; payload: unknown }[]
): Record<string, string> {
  const names: Record<string, string> = {}
  const moves = events
    .filter((event) => event.type === `board_moved`)
    .sort((a, b) => (a.createdAt < b.createdAt ? -1 : a.createdAt > b.createdAt ? 1 : 0))
  for (const move of moves) {
    const people = (move.payload as { people?: unknown } | null)?.people
    if (!people || typeof people !== `object`) continue
    for (const [userId, name] of Object.entries(people)) {
      if (typeof name === `string` && name.trim()) names[userId] = name
    }
  }
  return names
}

export const ISSUE_MOVE_LINK_CASES = fixture.links as (Parameters<typeof movedIssueId>[0] & {
  name: string
  expected: string | null
})[]

export const ISSUE_MOVE_PEOPLE_CASES = fixture.people as unknown as {
  name: string
  events: { type: string; createdAt: string; payload: unknown }[]
  expected: Record<string, string>
}[]

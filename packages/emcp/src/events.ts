// #EXP-2677 (fixtures/events.json): the event log v2's pure rules: the
// subject + board an event is about, the one `issue.updated` diff, and which
// session ends emit `session.ended`. The fixture is the contract; the server
// (apps/web/src/lib/events.ts) calls these.

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

const uuid = (value: unknown): string | null => (typeof value === `string` && UUID.test(value) ? value.toLowerCase() : null)

export interface EventAbout {
  subject: string | null
  boardId: string | null
}

/** The resource URI and board an event is about, derived from its name and
 *  payload (a writer may name its own subject instead). */
export function eventAbout(name: string, payload: Record<string, unknown> | null | undefined): EventAbout {
  const p = payload ?? {}
  const boardId = uuid(p.boardId)
  const issue = uuid(p.issueId)
  if (name.startsWith(`comment.`)) {
    const comment = uuid(p.commentId)
    if (comment) return { subject: `exp://comments/${comment}`, boardId }
  }
  if (name.startsWith(`session.`)) {
    const session = uuid(p.sessionId)
    if (session) return { subject: `exp://sessions/${session}`, boardId: null }
  }
  if (name.startsWith(`pr.`)) {
    const pr = uuid(p.pullRequestId)
    if (pr) return { subject: `exp://pull-requests/${pr}`, boardId: null }
  }
  return { subject: issue ? `exp://issues/${issue}` : null, boardId }
}

/** The issue columns an `issue.updated` reports (anything else, e.g.
 *  updatedAt or a derived column, never counts as a change). */
export const ISSUE_UPDATED_FIELDS = [
  `title`,
  `description`,
  `status`,
  `statusId`,
  `priority`,
  `assigneeId`,
  `assigneeAgentId`,
  `estimate`,
  `dueDate`,
  `boardId`,
  `sortOrder`,
  `duplicateOfId`,
] as const

/** Named in `fields` only, never carried as a value (too large; read the issue). */
const NAMED_ONLY = new Set<string>([`description`])

const norm = (value: unknown): unknown => (value instanceof Date ? value.toISOString() : (value ?? null))

export interface IssueUpdatedDiff {
  fields: string[]
  changes: Record<string, { from: unknown; to: unknown }>
}

/** The one `issue.updated` of a write, or null when nothing tracked changed. */
export function issueUpdatedDiff(before: Record<string, unknown>, after: Record<string, unknown>): IssueUpdatedDiff | null {
  const fields: string[] = []
  const changes: IssueUpdatedDiff[`changes`] = {}
  for (const field of [...ISSUE_UPDATED_FIELDS].sort()) {
    if (!(field in before) && !(field in after)) continue
    const from = norm(before[field])
    const to = norm(after[field])
    if (from === to) continue
    fields.push(field)
    if (!NAMED_ONLY.has(field)) changes[field] = { from, to }
  }
  return fields.length ? { fields, changes } : null
}

/** #EXP-2671: a mirrored subagent row (subagent_key set) emits no `session.ended`. */
export function emitsSessionEnded(row: { subagentKey: string | null }): boolean {
  return row.subagentKey === null
}

// session-brief.json FORWARDED ISSUES: the Issues section of a message that
// forwards issues, composed when it is READ (`sessions.brief`, a device's
// `sessions.forwardedIssues`) from the ids the message keeps. Reach is
// checked on every read, with the send's own rule (`assertIssuesInTree`) as
// it stands NOW: an issue since deleted, archived away or outside the tree's
// teams is said to be unavailable, never an error.

import { composeIssueBrief } from "@exp/domain-contract/session-brief"
import { and, asc, eq, inArray, isNotNull } from "drizzle-orm"
import { boards, issues, messages, type Session } from "@/db/schema"
import { boardVisible, issueVisible } from "@/lib/board-visibility"
import { inSession } from "@/lib/sessions/messages"
import { treeTeams } from "@/lib/sessions/tree-teams"
import type { Db } from "@/lib/sessions/tx"

type Reader = Pick<Db, `select`>

async function readableIssues(database: Reader, rootId: string, issueIds: readonly string[]) {
  const teamIds = await treeTeams(rootId, database)
  if (teamIds.length === 0 || issueIds.length === 0) return new Map<string, never>()
  const rows = await database
    .select({ id: issues.id, identifier: issues.identifier, title: issues.title, description: issues.description })
    .from(issues)
    .innerJoin(boards, eq(boards.id, issues.boardId))
    .where(and(inArray(issues.id, [...new Set(issueIds)]), inArray(boards.teamId, teamIds), boardVisible(), issueVisible()))
  return new Map(rows.map((row) => [row.id, row]))
}

/** The Issues section of each of `rows` (messages of the tree `rootId`). */
export async function composeForwardedIssues(
  database: Reader,
  rootId: string,
  rows: readonly { id: string; forwardedIssueIds: string[] | null }[]
): Promise<{ messageId: string; issueBrief: string }[]> {
  const forwards = rows.filter((row) => row.forwardedIssueIds?.length)
  if (forwards.length === 0) return []
  const readable = await readableIssues(database, rootId, forwards.flatMap((row) => row.forwardedIssueIds!))
  return forwards.map((row) => {
    const found = row.forwardedIssueIds!.flatMap((id) => readable.get(id) ?? [])
    return { messageId: row.id, issueBrief: composeIssueBrief(found, row.forwardedIssueIds!.length - found.length)! }
  })
}

/** `sessions.forwardedIssues`: those of `messageIds` that are `session`'s own
 *  messages and forward issues. The ids come from the stored rows alone. */
export async function forwardedIssuesOf(
  database: Reader,
  session: Pick<Session, `id` | `rootId`>,
  messageIds: readonly string[]
): Promise<{ messageId: string; issueBrief: string }[]> {
  const rows = await database
    .select({ id: messages.id, forwardedIssueIds: messages.forwardedIssueIds })
    .from(messages)
    .where(and(inSession(session.id), inArray(messages.id, [...messageIds]), isNotNull(messages.forwardedIssueIds)))
    .orderBy(asc(messages.createdAt), asc(messages.id))
  return composeForwardedIssues(database, session.rootId, rows)
}

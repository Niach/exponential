import { and, eq, inArray, sql } from "drizzle-orm"
import { issueCreatedVia, type IssueCreatedVia } from "@exp/emcp/issue-origin"
import { db } from "@/db/connection"
import { agents, issueEvents, issues, sessions } from "@/db/schema"

// #EXP-2583 (emcp fixtures/issue-origin.json): who created each issue,
// derived on read for the MCP issue rows (never stored, never synced):
// the session of its `created` event + the creating agent's role.

export interface IssueOrigin {
  createdVia: IssueCreatedVia
  createdBySessionId: string | null
}

/** One query for a page of issues; ids without a row read `user`. */
export async function loadIssueOrigins(issueIds: readonly string[]): Promise<Map<string, IssueOrigin>> {
  const out = new Map<string, IssueOrigin>()
  if (issueIds.length === 0) return out
  const created = db
    .select({
      issueId: issueEvents.issueId,
      sessionId: sql<string | null>`(array_agg(${issueEvents.sessionId} ORDER BY ${issueEvents.createdAt}))[1]`.as(`created_session_id`),
    })
    .from(issueEvents)
    .where(and(inArray(issueEvents.issueId, [...issueIds]), eq(issueEvents.type, `created`)))
    .groupBy(issueEvents.issueId)
    .as(`created`)
  const rows = await db
    .select({
      id: issues.id,
      source: issues.source,
      sessionId: created.sessionId,
      role: agents.role,
      sessionAgentId: sessions.agentId,
      sessionRootId: sessions.rootId,
      creatorAgentId: issues.creatorAgentId,
    })
    .from(issues)
    .leftJoin(created, eq(created.issueId, issues.id))
    .leftJoin(agents, eq(agents.id, issues.creatorAgentId))
    .leftJoin(sessions, eq(sessions.id, created.sessionId))
    .where(inArray(issues.id, [...issueIds]))
  for (const row of rows) {
    out.set(row.id, {
      createdVia: issueCreatedVia({
        source: row.source,
        sessionId: row.sessionId ?? null,
        creatorAgentRole: row.role === `assistant` || row.role === `agent` ? row.role : null,
        sessionIsAgentRoot:
          !!row.sessionId && row.sessionRootId === row.sessionId && !!row.creatorAgentId && row.sessionAgentId === row.creatorAgentId,
      }),
      createdBySessionId: row.sessionId ?? null,
    })
  }
  return out
}

// #EXP-2407: the per-request state every tool group closes over: the caller,
// its grant, its session, and the helpers more than one group uses. Moved
// verbatim out of tools.ts's registerExponentialTools, which composes the
// groups in registration order.
import { TRPCError } from "@trpc/server"
import type { McpServer } from "@modelcontextprotocol/server"
import { eq } from "drizzle-orm"
import { alias } from "drizzle-orm/pg-core"
import { db } from "@/db/connection"
import { forwardMessageFiles } from "@/lib/sessions/forward-attachments"
import { sessions, teams } from "@/db/schema"
import { getIssueTeamContext, resolveTeamAccess } from "@/lib/team-membership"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { findIssueForReporter, type ResolvedReporterIssue } from "@/lib/reporter/service"
import { isSessionPrincipal } from "@/lib/sessions/access"
import { mcpAppToolMeta, type McpAppView } from "../apps"
import { ALL_MCP_TOOL_GATES, type McpToolGates, watchedByLiveSession } from "../gates"
import type { McpUser } from "../server"
import { assertBoardGranted, type McpAccess, reporterFallbackAllowed } from "../scope"
import { type CallerSession, resolveIssueId } from "./shared"

// NEW-19 (FEED-144): the member gate of an issue read or comment, with the
// REPORTER fallback. A member (grant + team access) gets the issue as
// always. Only when that gate fails does the caller's own report count:
// an issue whose widget_submissions reporter email is their VERIFIED
// account email (lib/reporter/service.ts) opens in the reporter view.
// Anyone else gets the member gate's own error ("Issue not found", "Not a
// member of this team"), so a report's existence never leaks.
// NEW-85: the fallback reads and writes OUTSIDE the grant's team/board
// selection, so it needs the person's own full-access credential and an
// attended session (reporterFallbackAllowed); a confined grant, a scoped
// key, an agent or an unattended run gets the member error, unlooked-up.
export type IssueTarget =
  | {
      kind: `member`
      issueId: string
      ctxIssue: Awaited<ReturnType<typeof getIssueTeamContext>>
    }
  | { kind: `reporter`; reporter: ResolvedReporterIssue }

export function createToolScope(
  server: McpServer,
  user: McpUser,
  request: Request,
  access: McpAccess,
  // EXP-637: the `sessions` row this MCP request runs inside, parsed
  // from the launcher-injected X-Exp-Session-Id header. Null for every caller
  // that is not a launched agent.
  sessionId: string | null = null,
  // EXP-660: which conditional tool families register for this caller
  // (resolved per request by the route). Defaults to everything so tests and
  // the context budget see the whole surface.
  gates: McpToolGates = ALL_MCP_TOOL_GATES
) {
  // EXP-1212: a coding run gets no MCP Apps binding (server.ts registers no
  // `ui://` resource for it either); the tools answer with their JSON.
  const appMeta = (view: McpAppView) =>
    sessionId ? undefined : mcpAppToolMeta(view)
  // EXP-637 → EXP-1291: the header names a `sessions` row. It counts only
  // when it is really THIS caller's session — its starter, or the device
  // owner hosting a teammate's start (EXP-432: the hosting daemon's key
  // authenticates the agent). A foreign or vanished id resolves to null and
  // every tool degrades to its header-less behaviour; the header is an
  // identifier, never a credential.
  /** #EXP-1674: a team page's absolute URL for a reply (null when the team is gone). */
  async function teamPageUrl(teamId: string, page: string): Promise<string | null> {
    const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, teamId)).limit(1)
    if (!team) return null
    const origin = process.env.BETTER_AUTH_URL ? appBaseUrl() : new URL(request.url).origin
    return `${origin}/t/${encodeURIComponent(team.slug)}/${page}`
  }

  async function loadCallerSession(): Promise<CallerSession | null> {
    if (!sessionId) return null
    const root = alias(sessions, `root`)
    const [row] = await db
      .select({
        id: sessions.id,
        teamId: sessions.teamId,
        rootId: sessions.rootId,
        parentId: sessions.parentId,
        userId: sessions.userId,
        deviceId: sessions.deviceId,
        rootAgentId: root.agentId,
        // NEW-1: a live session watches this one (its spawner); the gates' own
        // definition (#FEED-290: `sessions.wake_on` is dead since #NEW-49).
        watched: watchedByLiveSession,
      })
      .from(sessions)
      .leftJoin(root, eq(root.id, sessions.rootId))
      .where(eq(sessions.id, sessionId))
      .limit(1)
    if (!row) return null
    if (!(await isSessionPrincipal(user.id, row))) return null
    return {
      id: row.id,
      teamId: row.teamId,
      rootId: row.rootId,
      userId: row.userId,
      rootAgentId: row.rootAgentId ?? null,
      unattended: row.parentId !== null || row.watched === true,
      deviceId: row.deviceId ?? null,
    }
  }
  /** #EXP-1682: `ids` with every readable message file copied onto the
   *  issue (its new id in place); the rest pass through unchanged. */
  async function forwardIntoIssue(ids: string[], issueId: string, teamId: string): Promise<string[]> {
    const own = await loadCallerSession()
    const readerIds = [...new Set([user.id, ...(own?.userId ? [own.userId] : [])])]
    const forwarded = await db.transaction((tx) =>
      forwardMessageFiles(tx, { ids, teamId, readerIds, uploaderId: user.id, owner: { kind: `issue`, issueId } })
    )
    return ids.map((id) => forwarded.get(id) ?? id)
  }

  async function resolveIssueTarget(idInput: string): Promise<IssueTarget> {
    let memberError: unknown
    try {
      const issueId = await resolveIssueId(idInput, user.id, access)
      const ctxIssue = await getIssueTeamContext(issueId)
      assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
      await resolveTeamAccess(user.id, ctxIssue.teamId)
      return { kind: `member`, issueId, ctxIssue }
    } catch (e) {
      memberError = e
    }
    if (!reporterFallbackAllowed(access, await loadCallerSession())) {
      throw memberError
    }
    const reporter = await findIssueForReporter(user, idInput)
    if (!reporter) throw memberError
    return { kind: `reporter`, reporter }
  }

  /** Issue refs (UUID or identifier) → ids, grant-checked and confined to
   * one team. */
  async function resolveTeamIssues(
    refs: readonly string[],
    teamId: string
  ): Promise<string[]> {
    const ids: string[] = []
    for (const ref of refs) {
      const id = await resolveIssueId(ref, user.id, access)
      const ctxIssue = await getIssueTeamContext(id)
      assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
      if (ctxIssue.teamId !== teamId) {
        throw new Error(`Issue ${ref} is not in this session's team`)
      }
      if (!ids.includes(id)) ids.push(id)
    }
    return ids
  }

  /** The router's owner refusal, in the words an agent can act on. */
  const ownerOnly = (e: unknown, noun = `skills`) =>
    e instanceof TRPCError && e.code === `FORBIDDEN` && e.message.startsWith(`Insufficient role`)
      ? new Error(`Only team owners can create, edit or delete ${noun}`)
      : e
  return { server, user, request, access, sessionId, gates, appMeta, teamPageUrl, loadCallerSession, forwardIntoIssue, resolveIssueTarget, resolveTeamIssues, ownerOnly }
}

export type ToolScope = ReturnType<typeof createToolScope>

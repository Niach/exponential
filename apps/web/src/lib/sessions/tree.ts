import { and, asc, desc, eq, inArray, isNotNull, isNull, lt, ne, or, sql } from "drizzle-orm"
import { isResultCard } from "@exp/domain-contract/results-tab"
import { alias } from "drizzle-orm/pg-core"
import { db } from "@/db/connection"
import {
  devices,
  issues,
  messages,
  pullRequests,
  sessionIssues,
  sessions,
  type DeviceAgentHealth,
  type Session,
} from "@/db/schema"
import { getUserTeamIds } from "@/lib/auth/membership"
import { loadSessionForUser } from "@/lib/sessions/access"
import { spaceOf } from "@/lib/spaces/context"
import { spaceReachCondition } from "@/lib/spaces/grant"
import { deriveSessionTitles } from "@/lib/sessions/title"
import { SHARING_ORDER } from "@/lib/sessions/host"
import { messageSessionId } from "@/lib/sessions/messages"

// EXP-1291/NEW-1/NEW-2: the session tree as one read (MCP `sessions_get`)
// and the chat list (MCP `sessions_list`: chat roots; an agent's
// conversation sessions are listed through `agents_list`). Same visibility
// rule as the shapes; the server-only facets (`mcp_server_ids`, `skill_ids`)
// never leave here. A root's issues = the UNION over its tree's rows (each
// row names the session holding it).

export type PublicSession = Omit<Session, `mcpServerIds` | `skillIds`>

export function publicSession(session: Session): PublicSession {
  const { mcpServerIds: _mcp, skillIds: _skills, ...rest } = session
  return rest
}

/** #FEED-84: the login a session runs on, as its HOST device reports it
 *  (`devices.agent_accounts.<agent>.profiles[]`, the rows devices_list
 *  returns): `accountEmail` + `accountHealth`, null when unknown. */
export interface SessionAccountView {
  accountEmail: string | null
  accountHealth: DeviceAgentHealth | null
}

type AccountKey = Pick<Session, `deviceId` | `userId` | `teamId` | `cli` | `account`>

export async function resolveSessionAccounts(
  rows: readonly (AccountKey & { id: string })[]
): Promise<Map<string, SessionAccountView>> {
  const out = new Map<string, SessionAccountView>()
  const wanted = rows.filter((row) => row.account)
  const deviceIds = [...new Set(wanted.map((row) => row.deviceId))]
  const deviceRows = deviceIds.length
    ? await db
        .select({
          deviceId: devices.deviceId,
          userId: devices.userId,
          sharedTeamIds: devices.sharedTeamIds,
          agentAccounts: devices.agentAccounts,
          launchDefaults: devices.launchDefaults,
        })
        .from(devices)
        .where(inArray(devices.deviceId, deviceIds))
        .orderBy(...SHARING_ORDER)
    : []
  for (const row of rows) {
    // NEW-1: the host = the starter's own row, else a row sharing the team
    // (the same rule as `lib/sessions/host.ts`).
    const machine = deviceRows.filter((entry) => entry.deviceId === row.deviceId)
    const device =
      machine.find((entry) => entry.userId === row.userId) ??
      machine.find((entry) => (entry.sharedTeamIds ?? []).includes(row.teamId))
    const agent = row.cli ?? device?.launchDefaults?.defaultAgent ?? null
    const accounts = device?.agentAccounts ?? {}
    const agents = agent ? [agent] : Object.keys(accounts)
    const profile = row.account
      ? agents
          .flatMap((key) => accounts[key]?.profiles ?? [])
          .find((entry) => entry?.id === row.account)
      : undefined
    out.set(row.id, {
      accountEmail: profile?.email || null,
      accountHealth: profile
        ? (profile.health ?? (profile.signedIn ? `ok` : `signed_out`))
        : null,
    })
  }
  return out
}

/** #FEED-406: how many of a tree's cards the Results tab shows
 *  (`isResultCard`; a sealed card through its clear part). */
export function countResultCards(cards: readonly unknown[]): number {
  return cards.filter((card) => isResultCard(card)).length
}

const DEFAULT_TREE_MESSAGES = 20
const MAX_TREE_MESSAGES = 200

export async function getSessionTree(
  userId: string,
  rootId: string,
  opts: { messages?: number; before?: string } = {}
) {
  // Any session of the tree resolves to its root.
  const named = await loadSessionForUser(userId, rootId)
  const root =
    named.rootId === named.id ? named : await loadSessionForUser(userId, named.rootId)

  const limit = Math.min(Math.max(opts.messages ?? DEFAULT_TREE_MESSAGES, 0), MAX_TREE_MESSAGES)
  const [issueRows, prRows, childRows, messageRows, cardRows] = await Promise.all([
    // The union over the tree: each row names the session holding it.
    db
      .select({
        issueId: sessionIssues.issueId,
        identifier: issues.identifier,
        title: issues.title,
        status: issues.status,
        source: sessionIssues.source,
        sessionId: sessionIssues.sessionId,
        addedBySessionId: sessionIssues.addedBySessionId,
      })
      .from(sessionIssues)
      .innerJoin(issues, eq(issues.id, sessionIssues.issueId))
      .innerJoin(sessions, eq(sessions.id, sessionIssues.sessionId))
      .where(
        and(
          eq(sessions.rootId, root.id),
          isNull(sessionIssues.boardDeletedAt),
          isNull(sessionIssues.boardArchivedAt)
        )
      )
      .orderBy(asc(sessions.depth), asc(sessionIssues.sortOrder), asc(sessionIssues.createdAt)),
    db
      .select()
      .from(pullRequests)
      .where(eq(pullRequests.rootSessionId, root.id))
      .orderBy(asc(pullRequests.createdAt)),
    db
      .select()
      .from(sessions)
      .where(and(eq(sessions.rootId, root.id), ne(sessions.id, root.id)))
      .orderBy(asc(sessions.depth), asc(sessions.createdAt)),
    limit === 0
      ? Promise.resolve([])
      : db
          .select({
            id: messages.id,
            sessionId: messageSessionId(),
            authorKind: messages.authorKind,
            authorId: messages.authorId,
            authorSessionId: messages.authorSessionId,
            attachmentIds: messages.attachmentIds,
            body: messages.body,
            card: messages.card,
            answeredAt: messages.answeredAt,
            consumedAt: messages.consumedAt,
            createdAt: messages.createdAt,
          })
          .from(messages)
          .where(
            and(
              eq(messages.rootId, root.id),
              // #EXP-2588: a page of messages older than `before` (a message of this tree).
              opts.before
                ? lt(
                    messages.createdAt,
                    db
                      .select({ at: messages.createdAt })
                      .from(messages)
                      .where(and(eq(messages.id, opts.before), eq(messages.rootId, root.id)))
                  )
                : undefined
            )
          )
          .orderBy(desc(messages.createdAt))
          .limit(limit),
    // #FEED-406: the Results tab's cards (a session's own surface cards),
    // so `results` counts a shown picture, not only the Guide.
    db
      .select({ card: messages.card })
      .from(messages)
      .where(
        and(
          eq(messages.rootId, root.id),
          sql`${messages.authorSessionId} = ${messageSessionId()}`,
          sql`${messages.card}->>'kind' = 'surface'`
        )
      ),
  ])

  const titles = await deriveSessionTitles([root, ...childRows])
  const accounts = await resolveSessionAccounts([root, ...childRows])
  return {
    root: { ...publicSession(root), displayTitle: titles.get(root.id)!, ...accounts.get(root.id)! },
    issues: issueRows,
    pullRequests: prRows,
    guide: root.guide ?? [],
    resultCards: countResultCards(cardRows.map((row) => row.card)),
    children: childRows.map((child) => ({
      ...publicSession(child),
      displayTitle: titles.get(child.id)!,
      ...accounts.get(child.id)!,
    })),
    // Oldest first, the last `limit` of the whole tree.
    messages: messageRows.reverse(),
  }
}

export interface SessionListRow {
  id: string
  teamId: string
  /** #NEW-18: null = a root; `children: true` lists children too. */
  parentId: string | null
  rootId: string
  depth: number
  /** NEW-2: the agent this is a conversation of (null = a chat). */
  agentId: string | null
  title: string
  status: Session[`status`]
  busy: boolean
  needsInput: boolean
  deviceId: string
  userId: string
  shared: boolean
  // #FEED-84: the runner and its login (`accountEmail`/`accountHealth` off
  // the host device's report), and the usage wall.
  cli: string | null
  account: string | null
  accountEmail: string | null
  accountHealth: DeviceAgentHealth | null
  blocked: Session[`blocked`]
  /** #EXP-2583: the saved prompt it was started with. */
  promptId: Session[`promptId`]
  /** #EXP-2583: why it ended (null = live). */
  endReason: Session[`endReason`]
  createdAt: Date
  updatedAt: Date
}

/** Roots the caller may see, most recently active first: chats, or with
 *  `agentId` the conversations with that agent the caller may see (theirs
 *  and teammates' shared ones, #NEW-18). `children` = also every visible
 *  child session (#FEED-112), of chats and of agent conversations alike, or
 *  with `agentId` of those conversations' trees. `live` = not ended. */
export async function listSessions(
  userId: string,
  args: { teamId?: string; agentId?: string; live?: boolean; children?: boolean; limit: number; offset: number }
): Promise<SessionListRow[]> {
  const memberTeams = await getUserTeamIds(userId)
  const teamIds = args.teamId
    ? memberTeams.filter((id) => id === args.teamId)
    : memberTeams
  if (teamIds.length === 0) return []

  const root = alias(sessions, `list_root`)
  const space = spaceOf(userId)
  const roots = and(
    isNull(sessions.parentId),
    args.agentId ? eq(sessions.agentId, args.agentId) : isNull(sessions.agentId)
  )
  const children = args.children
    ? and(isNotNull(sessions.parentId), ...(args.agentId ? [eq(root.agentId, args.agentId)] : []))
    : undefined
  const rows = await db
    .select({
      id: sessions.id,
      teamId: sessions.teamId,
      agentId: sessions.agentId,
      parentId: sessions.parentId,
      rootId: sessions.rootId,
      depth: sessions.depth,
      title: sessions.title,
      status: sessions.status,
      busy: sessions.busy,
      needsInput: sessions.needsInput,
      deviceId: sessions.deviceId,
      userId: sessions.userId,
      shared: sessions.shared,
      cli: sessions.cli,
      account: sessions.account,
      blocked: sessions.blocked,
      promptId: sessions.promptId,
      endReason: sessions.endReason,
      createdAt: sessions.createdAt,
      updatedAt: sessions.updatedAt,
    })
    .from(sessions)
    .innerJoin(root, eq(root.id, sessions.rootId))
    .where(
      and(
        inArray(sessions.teamId, teamIds),
        children ? or(roots, children) : roots,
        // THE visibility rule (lib/sessions/access.ts), on the row and its root.
        or(eq(sessions.shared, true), eq(sessions.userId, userId)),
        or(eq(root.shared, true), eq(root.userId, userId)),
        // #EXP-2161: a member space lists its own trees and what it started.
        ...(space ? [spaceReachCondition(space)] : []),
        ...(args.live ? [ne(sessions.status, `ended`)] : [])
      )
    )
    .orderBy(desc(sessions.updatedAt))
    .limit(args.limit)
    .offset(args.offset)
  // EXP-1341: THE title chain (session-title.json), never a SQL copy.
  const titles = await deriveSessionTitles(rows)
  const accounts = await resolveSessionAccounts(rows)
  return rows.map((row) => ({
    ...row,
    title: titles.get(row.id)!,
    ...accounts.get(row.id)!,
  }))
}

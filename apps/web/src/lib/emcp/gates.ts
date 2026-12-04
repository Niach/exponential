// EXP-660: per-request tool gates. The MCP server is rebuilt on every POST
// (stateless transport), so what a client sees in tools/list can depend on
// the caller — and a tool an agent can never use is pure context noise once
// it has searched for it. Registration stays context hygiene, NOT the
// security boundary — lib/sessions/** and the routers hold visibility and
// ownership.
//
// EXP-1291: ONE header gate, `inSession` — the X-Exp-Session-Id row exists
// and is the caller's own (its starter or the device owner hosting it). It
// registers the tools that act on the caller's OWN session
// (`exponential_show`, `exponential_sessions_compact`). `unattended`
// and `agent` only pick the instructions' wording: an unattended session (a
// child, or a root another live session watches: its spawner) closes out with
// `exponential_sessions_end` LAST, an attended one only when asked, and a
// team agent's conversation (its root carries `agent_id`) never ends.
import { eq, sql } from "drizzle-orm"
import { alias } from "drizzle-orm/pg-core"
import { db } from "@/db/connection"
import { sessions } from "@/db/schema"
import { isSessionPrincipal } from "@/lib/sessions/host"
import type { McpAccess } from "./scope"

export interface McpToolGates {
  /** The caller runs INSIDE a session of its own (starter or host). */
  inSession: boolean
  /** That session is a child or a root another session spawned: nobody is
   * watching. Wording only, never a registration gate. */
  unattended: boolean
  /** That session's root is a team agent's conversation (it never ends).
   * Wording only. */
  agent: boolean
  /** #EXP-2341 (`sessions-history.json` `surface`): the caller's device
   * gateway reports a history index (`X-Exp-History-Index: on`), so
   * `exponential_sessions` lists `history`. Absent = off. */
  deviceHistory?: boolean
}

/** #EXP-2341: the header the device gateway sends while its host keeps a
 * history index, and its one value. */
export const DEVICE_HISTORY_HEADER = `x-exp-history-index`
export const DEVICE_HISTORY_ON = `on`

/** Does this request come through a gateway whose device keeps the index? */
export function deviceHistoryOn(request: Request): boolean {
  return request.headers.get(DEVICE_HISTORY_HEADER) === DEVICE_HISTORY_ON
}

/** The worst-case surface — the default `registerExponentialTools` takes, so
 * the tests and the context budget measure EVERY tool. The route passes the
 * resolved value; nothing else should. */
export const ALL_MCP_TOOL_GATES: McpToolGates = {
  inSession: true,
  unattended: true,
  agent: false,
  deviceHistory: true,
}

const CLOSED: McpToolGates = { inSession: false, unattended: false, agent: false }

/**
 * NEW-1: a live session watches this one (its spawner), so nobody is watching
 * in person. Watches live in `session_watches` since #NEW-49; the old
 * `sessions.wake_on` is written by nothing (#FEED-290). The ONE definition of
 * "watched" for the gates and for the tools' caller session.
 */
export const watchedByLiveSession = sql<boolean>`EXISTS (SELECT 1 FROM session_watches sw JOIN sessions w ON w.id = sw.session_id WHERE w.status <> 'ended' AND sw.kind = 'session' AND sw.subject_id = ${sessions.id})`

/** One indexed lookup (the row + its root): the header's session must exist
 * and belong to the caller. */
export async function resolveMcpToolGates(
  userId: string,
  // The OAuth grant — no gate reads it since SLOP-4; kept so the route's
  // call shape and a future grant-scoped gate stay put.
  _access: McpAccess,
  sessionId: string | null = null
): Promise<McpToolGates> {
  if (!sessionId) return CLOSED
  const root = alias(sessions, `root`)
  const [row] = await db
    .select({
      userId: sessions.userId,
      teamId: sessions.teamId,
      deviceId: sessions.deviceId,
      parentId: sessions.parentId,
      rootAgentId: root.agentId,
      watched: watchedByLiveSession,
    })
    .from(sessions)
    .leftJoin(root, eq(root.id, sessions.rootId))
    .where(eq(sessions.id, sessionId))
    .limit(1)
  if (!row) return CLOSED
  if (!(await isSessionPrincipal(userId, row))) return CLOSED
  return {
    inSession: true,
    unattended: row.parentId !== null || row.watched === true,
    agent: row.rootAgentId !== null,
  }
}

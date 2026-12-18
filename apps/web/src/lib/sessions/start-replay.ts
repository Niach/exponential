import { createHash } from "node:crypto"
import { sql } from "drizzle-orm"
import {
  startReplay,
  startReplayKey,
  startReplayOf,
  startReplayWarning,
  type StartReplayCandidate,
  type StartReplayInput,
} from "@exp/eagent/start-replay"
import type { Db } from "@/lib/sessions/tx"

// #FEED-386 (packages/eagent/fixtures/start-replay.json): a new root a
// calling SESSION starts again (a retried tool call whose first answer never
// reached the agent) returns the root it already made instead of a second
// row. `startRoot` stamps every root a session starts with that session
// (`started_by_session_id`) and its start's digest (`start_digest`); the
// lookup reads only those (`idx_sessions_started_by_session`), the rule is
// the reference's.

/** The digest a root stores (sha256 hex of `startReplayKey`); null = a
 *  sealed start without the gateway's `startDigest`: never replayed. */
export function startReplayDigest(input: StartReplayInput): string | null {
  const key = startReplayKey(input)
  return key === null ? null : createHash(`sha256`).update(key).digest(`hex`)
}

export interface StartReplayHit {
  id: string
  status: string
  messageId: string | null
  warning: string
}

export async function findStartReplay(
  executor: Pick<Db, `execute`>,
  args: {
    callerId: string | null | undefined
    /** The requesting user (the effective starter, the root's `user_id`). */
    userId: string
    teamId: string
    digest: string | null
    /** The start is sealed (the warning says its brief keeps the first key). */
    sealed: boolean
    now?: Date
  }
): Promise<StartReplayHit | null> {
  if (!args.callerId || !args.digest) return null
  const now = args.now ?? new Date()
  const since = new Date(now.getTime() - startReplay.windowMinutes * 60_000)
  // The starting message shares its root's transaction (`created_at` = the
  // same now()).
  const result = await executor.execute(sql`
    SELECT s.id, s.user_id AS "userId", s.started_by_session_id AS "startedBySessionId",
      s.start_digest AS "digest", s.status, s.created_at AS "createdAt",
      (SELECT m.id FROM messages m WHERE m.session_id = s.id AND m.created_at = s.created_at
        ORDER BY m.id LIMIT 1) AS "messageId"
    FROM sessions s
    WHERE s.started_by_session_id = ${args.callerId} AND s.created_at > ${since}
      AND s.parent_id IS NULL AND s.team_id = ${args.teamId} AND s.id <> ${args.callerId}
  `)
  const rows = result.rows as Array<{
    id: string
    userId: string
    startedBySessionId: string | null
    digest: string | null
    status: string
    createdAt: string | Date
    messageId: string | null
  }>
  if (rows.length === 0) return null
  const candidates: StartReplayCandidate[] = rows.map((row) => ({
    id: row.id,
    startedBySessionId: row.startedBySessionId,
    userId: row.userId,
    key: row.digest,
    status: row.status,
    createdAt: new Date(row.createdAt).getTime(),
  }))
  const id = startReplayOf({ callerId: args.callerId, userId: args.userId, key: args.digest }, candidates, now.getTime())
  if (!id) return null
  const hit = rows.find((row) => row.id === id)!
  return {
    id,
    status: hit.status,
    messageId: hit.messageId,
    warning: startReplayWarning(id, new Date(hit.createdAt).getTime(), now.getTime(), args.sealed),
  }
}

import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { sessions } from "@/db/schema"
import { resolveSessionHost } from "@/lib/sessions/host"
import { fireLaneGrant } from "@/lib/sessions/watches"
import { getSteerRelayConfig, relayPostNudge } from "@/lib/steer"

// #EXP-2582 (packages/eagent fixtures/lanes.json WAKE ON GRANT): a machine's
// job queue granted a waiting session's job a lane; the session's `lane`
// watch on that class fires (`wakeOn: ["lane:heavy"]`, wakeups.json). Only
// the session's own host may say so: a grant for a session another member's
// machine hosts is dropped silently, like an unknown or ended one.

export const LANE_CLASSES = [`ios`, `android`, `heavy`, `light`] as const
export type LaneClass = (typeof LANE_CLASSES)[number]

/** Fires the reported grants; returns the woken session ids (each host nudged once, after the commit). */
export async function reportLaneGrants(userId: string, grants: readonly { sessionId: string; lane: LaneClass }[]): Promise<string[]> {
  const woken: Array<{ id: string; userId: string; teamId: string; deviceId: string | null }> = []
  for (const grant of grants) {
    const [row] = await db
      .select({ id: sessions.id, userId: sessions.userId, teamId: sessions.teamId, deviceId: sessions.deviceId })
      .from(sessions)
      .where(eq(sessions.id, grant.sessionId))
      .limit(1)
    if (!row?.deviceId) continue
    const host = await resolveSessionHost({ userId: row.userId, teamId: row.teamId, deviceId: row.deviceId })
    if (host !== userId) continue
    if (await db.transaction((tx) => fireLaneGrant(tx, row.id, grant.lane))) woken.push(row)
  }
  const config = getSteerRelayConfig()
  if (config) {
    for (const deviceId of new Set(woken.map((row) => row.deviceId!))) {
      void relayPostNudge(config, userId, deviceId).catch(() => {})
    }
  }
  return woken.map((row) => row.id)
}

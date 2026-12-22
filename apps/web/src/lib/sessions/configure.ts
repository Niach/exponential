import { TRPCError } from "@trpc/server"
import { getPersonalTeamId, getUserTeamIds } from "@/lib/auth/membership"
import { and, eq, inArray } from "drizzle-orm"
import type { SessionsConfigureInput } from "@exp/db-schema/domain"
import { db } from "@/db/connection"
import { mcpServers, sessions } from "@/db/schema"
import { generateTxId } from "@/lib/trpc"
import { assertSkillsInTeam } from "@/lib/skills-guard"
import { mergedAgentPick } from "@/lib/agents/team-picks"
import { assertCanSteer, loadSessionForUser, sessionDeviceOwner } from "@/lib/sessions/access"
import { gatedComputerUse } from "@/lib/sessions/computer-use"
import { assertSandboxComputerUse } from "@/lib/sessions/sandbox"
import { assertAgentStays, assertRunnerVocabulary, effectiveCli, liftWallInTx, runnerPicks } from "@/lib/sessions/send"
import { getSteerRelayConfig, relayPostNudge } from "@/lib/steer"
import { foldRetiredModel } from "@/lib/coding-launch-prefs"

// EXP-1334 — `sessions.configure`: a live session's launch options change
// MID-SESSION (plan mode, effort, computer use, MCP picks). The
// DB is the bus again: the row moves, the host device sees it on the
// sessions shape and applies it — plan mode and the model at once (live
// switches), the rest between turns by resuming the SAME run with the new
// flags (`coding::pickup` Switch). The MCP pick stays SERVER-ONLY: the
// device reads it back through `sessions.mcpPicks` at the next turn.

export async function configureSession(
  userId: string,
  picked: SessionsConfigureInput
): Promise<{ txid: number }> {
  // Owner 2026-12-21: a retired model (`sonnet`) is picked as its replacement.
  const input = picked.model ? { ...picked, model: foldRetiredModel(picked.model) } : picked
  const target = await loadSessionForUser(userId, input.sessionId)
  await assertCanSteer(userId, target)
  if (target.status === `ended`) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `This session has ended: start a new one to change its options`,
    })
  }
  const effort = input.effort === undefined ? undefined : input.effort?.trim() || null
  // The agent the session runs (#FEED-342: never re-read off the device's
  // default); a pick of another agent's model refuses, saying so.
  const cli = await effectiveCli(target)
  assertAgentStays(cli, { model: input.model })
  assertRunnerVocabulary({
    cli,
    model: input.model,
    effort: effort ?? undefined,
  })
  // #EXP-1984: the Assistant's conversation (its member's personal team)
  // picks among the rows of every team of theirs.
  const personal =
    (input.mcpServerIds !== undefined || input.skillIds !== undefined) && target.teamId === (await getPersonalTeamId(userId))
  const pickTeams = personal ? await getUserTeamIds(userId) : [target.teamId]
  // #EXP-1988 (agent-settings.json `assistant.teamPicks`): there a write
  // replaces the picks of the teams it names and keeps another team's.
  const merged = async (kind: `skills` | `mcp`, existing: string[] | null, written: string[] | null) => {
    if (!personal) return written
    const next = await mergedAgentPick(db, kind, { existing, written: written ?? [], pickTeamId: null, agentTeamId: target.teamId })
    return next.length > 0 ? next : null
  }
  // #EXP-2686: a cleared pick is stored `[]`, never NULL (NULL = nobody
  // picked = the team's default-on servers).
  const mcpServerIds =
    input.mcpServerIds === undefined
      ? undefined
      : ((await merged(`mcp`, target.mcpServerIds, await assertMcpServers(pickTeams, input.mcpServerIds))) ?? [])
  // #EXP-1656: the skill pick, server-only like the MCP pick (the device
  // reads it back through `sessions.skillPicks` / `skills.resolveForLaunch`).
  // #FEED-368: a cleared pick is stored `[]`, never NULL: NULL = nobody
  // picked, which launches the team's default skills.
  const skillIds =
    input.skillIds === undefined
      ? undefined
      : ((await merged(`skills`, target.skillIds, await assertSkillsInTeam(db, pickTeams, input.skillIds))) ?? [])

  // #EXP-2231: computer use never turns on in the sandbox (refused, any caller).
  assertSandboxComputerUse({ sandboxed: target.sandboxed, pick: input.computerUse, viaMcp: true })
  const picks = runnerPicks(input)
  // #EXP-1899: a person's pick (tRPC only), clamped for a build without the gate.
  if (picks.computerUse) {
    picks.computerUse = await gatedComputerUse(db, true, target.deviceId, await sessionDeviceOwner(target), target.sandboxed)
  }
  const result = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    // EXP-1376: a model pick on a walled session lifts a model wall at once
    // (the queued messages run on it) or refuses, never a silent success;
    // read under the row lock.
    await liftWallInTx(tx, target.id, { switching: false, model: picks.model })
    const set: Partial<typeof sessions.$inferInsert> = picks
    if (mcpServerIds !== undefined) set.mcpServerIds = mcpServerIds
    if (skillIds !== undefined) set.skillIds = skillIds
    await tx
      .update(sessions)
      .set({ ...set, updatedAt: new Date() })
      .where(eq(sessions.id, target.id))
    return { txid }
  })
  // The host device acts on the row at its next pass; a relay nudge kills
  // the latency (best-effort, like a send).
  const config = getSteerRelayConfig()
  if (config) void relayPostNudge(config, await sessionDeviceOwner(target), target.deviceId)
  return result
}

/** The picked team MCP servers (deduped, pick order), refusing any outside
 *  the session's team. An empty pick = none (stored NULL). */
async function assertMcpServers(teamIds: string[], ids: string[]): Promise<string[] | null> {
  const unique = [...new Set(ids)]
  if (unique.length === 0) return null
  const rows = await db
    .select({ id: mcpServers.id })
    .from(mcpServers)
    .where(and(inArray(mcpServers.teamId, teamIds), inArray(mcpServers.id, unique)))
  if (rows.length !== unique.length) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `Unknown MCP server for this team` })
  }
  return unique
}

/** The device's read-back of a session's server-only MCP pick (sorted ids,
 *  `[]` = none), compared against what its run launched with. */
export function mcpPicks(session: { mcpServerIds: string[] | null }): string[] {
  return [...new Set(session.mcpServerIds ?? [])].sort()
}

/** #EXP-1656: the session's server-only skill pick, read back the same way. */
export function skillPicks(session: { skillIds: string[] | null }): string[] {
  return [...new Set(session.skillIds ?? [])].sort()
}

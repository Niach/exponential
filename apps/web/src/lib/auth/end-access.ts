// What stands for a person besides their password: sign-ins, API keys, MCP
// connections, their computers' installs, open links and codes, webhooks and
// phones. All of it ends together
// - after a password reset, by link or by code (`onPasswordReset`);
// - with a password change that ends the other sign-ins, and with
//   `/revoke-sessions` and `/revoke-other-sessions` (end-access-plugin.ts). The
//   sign-in that asked stays where the endpoint keeps it;
// - with a change of the account's email, all but the sign-in that asked.
// It is due before the new password or email is written, and retried until it went
// through (access-ends.ts, end-access-retry.ts).
// A plain password change ends nothing. Passkeys and linked providers are
// ways to sign in, not something signed in: not ended here. Removing one
// computer is lib/auth/device-sign-ins.ts.
//
// Whatever a sign-in makes (a key, an install, an install link, an MCP
// connection, a webhook, a phone) holds that sign-in's row while it is
// written (`holdSignInInTx`), so it is either there to be ended or never
// handed out. What a request signs in or links by itself is taken back when
// the request began before the end (`endedSince`); a git token is refused
// when it is older (lib/ecode/git-routes.ts).
import { and, eq, gt, isNull, like, ne, or, sql } from "drizzle-orm"
import type { db as Database } from "@/db/connection"
import {
  apikeys,
  authSessions,
  deviceCodes,
  legacyOauthAccessTokens,
  legacyOauthConsents,
  oauthAccessTokens,
  oauthConsents,
  oauthRefreshTokens,
  verifications,
} from "@/db/auth-schema"
import { cliInstallTokens, devices, deviceSignIns, fcmTokens, installs, mcpGrants, mcpSignIns } from "@/db/schema"
import { lockRemovals, noteAccessEndedInTx } from "@/lib/auth/access-ends"
import { revokeInstallsInTx } from "@/lib/auth/device-sign-ins"
import { invalidateSessionCache } from "@/lib/auth/resolve-bearer"
import { notifyComputerSignedOut } from "@/lib/integrations/notifications"
import { lockSignIns } from "@/lib/emcp/revoke"
import { terminateWebhooksInTx } from "@/lib/events-webhooks"
import { KILL_REASONS } from "@/lib/sessions/end-reasons"
import type { KillTarget } from "@/lib/sessions/lifecycle"
import type { Tx } from "@/lib/sessions/tx"
import { endSpacesInTx, finishEndedSpaces, spaceIdsOf, type EndedSpace } from "@/lib/spaces/end"

type Db = typeof Database

interface TeamComputer {
  deviceLabel: string
  teamIds: string[]
}

/** Not the computer of the sign-in that stays. */
const notOn = (userId: string, signInId: string) =>
  sql`NOT EXISTS (SELECT 1 FROM ${deviceSignIns} d WHERE d.user_id = ${userId} AND d.device_id = ${devices.deviceId} AND d.sign_in_id = ${signInId})
    AND NOT EXISTS (SELECT 1 FROM ${installs} i WHERE i.device_id = ${devices.id} AND i.sign_in_id = ${signInId} AND i.revoked_at IS NULL)`

/** The computers seen this week that work for a team (shared chats and
 *  agents, CI), but the one of the sign-in that stays. */
async function teamComputers(tx: Tx, userId: string, keepSignInId: string | null, now: Date): Promise<TeamComputer[]> {
  const rows = await tx
    .select({ label: devices.label, shared: devices.sharedTeamIds, runner: devices.runnerTeamIds, paused: devices.runnerPausedTeamIds })
    .from(devices)
    .where(
      and(
        eq(devices.userId, userId),
        isNull(devices.spaceHostId),
        gt(devices.lastSeenAt, new Date(now.getTime() - 7 * 86_400_000)),
        keepSignInId ? notOn(userId, keepSignInId) : undefined
      )
    )
  return rows.flatMap((row) => {
    const ci = (row.runner ?? []).filter((id) => !(row.paused ?? []).includes(id))
    const teamIds = [...new Set([...(row.shared ?? []), ...ci])]
    return teamIds.length > 0 ? [{ deviceLabel: row.label, teamIds }] : []
  })
}

async function endAccessInTx(tx: Tx, userId: string, keepSignInId: string | null): Promise<{ spaces: EndedSpace[]; computers: TeamComputer[]; running: KillTarget[] }> {
  const { signedOutKillTargets } = await import(`@/lib/sessions/lifecycle`)
  await lockRemovals(tx, userId)
  await lockSignIns(tx, userId)
  const now = new Date()
  const computers = await teamComputers(tx, userId, keepSignInId, now)
  const running = await signedOutKillTargets(tx, userId, keepSignInId)
  // The sign-ins first: what is being made on one waits for this, or is seen.
  await tx.delete(authSessions).where(and(eq(authSessions.userId, userId), keepSignInId ? ne(authSessions.id, keepSignInId) : undefined))
  // Their Assistant's place on a team-mate's machine runs on their key.
  const spaces = await endSpacesInTx(tx, await spaceIdsOf(tx, eq(devices.userId, userId)), `removed`)
  await tx.delete(apikeys).where(eq(apikeys.referenceId, userId))
  await revokeInstallsInTx(
    tx,
    and(eq(installs.userId, userId), keepSignInId ? or(isNull(installs.signInId), ne(installs.signInId, keepSignInId)) : undefined)
  )
  await tx
    .update(devices)
    .set({ signedOut: true })
    .where(and(eq(devices.userId, userId), isNull(devices.spaceHostId), keepSignInId ? notOn(userId, keepSignInId) : undefined))
  await tx.delete(deviceSignIns).where(and(eq(deviceSignIns.userId, userId), keepSignInId ? ne(deviceSignIns.signInId, keepSignInId) : undefined))
  for (const table of [mcpSignIns, mcpGrants, oauthAccessTokens, oauthRefreshTokens, oauthConsents, legacyOauthAccessTokens, legacyOauthConsents]) {
    await tx.delete(table).where(eq(table.userId, userId))
  }
  await terminateWebhooksInTx(tx, userId, now)
  await tx.update(cliInstallTokens).set({ expiresAt: now }).where(and(eq(cliInstallTokens.userId, userId), gt(cliInstallTokens.expiresAt, now)))
  await tx.delete(deviceCodes).where(eq(deviceCodes.userId, userId))
  await tx.delete(verifications).where(and(eq(verifications.value, userId), like(verifications.identifier, `reset-password:%`)))
  // A phone registers again when it signs in.
  await tx.delete(fcmTokens).where(eq(fcmTokens.userId, userId))
  // Its time comes last: what used up a code before it went here is older.
  await noteAccessEndedInTx(tx, userId, new Date())
  return { spaces, computers, running }
}

/** Postgres ended one of two transactions that waited for each other. */
const deadlocked = (err: unknown): boolean => {
  for (let e = err; e instanceof Error; e = e.cause) if ((e as { code?: unknown }).code === `40P01`) return true
  return false
}

/** Ends everything that stands for `userId`, all or nothing. `keepSignInId`
 *  = the sign-in that asked, where it stays. */
export async function endAccess(db: Db, userId: string, keepSignInId: string | null = null): Promise<void> {
  const run = () => db.transaction((tx) => endAccessInTx(tx, userId, keepSignInId))
  const again = (err: unknown) => {
    if (!deadlocked(err)) throw err
    return run()
  }
  const { spaces, computers, running } = await run().catch(again).catch(again)
  invalidateSessionCache()
  // All has ended: what follows only tells others.
  try {
    // A computer that isn't updated goes on with what runs, and takes input
    // for it: stopped there. Nobody waits for the relay.
    const { relayKillTargets } = await import(`@/lib/sessions/lifecycle`)
    const { relayDisconnect } = await import(`@/lib/steer`)
    void relayKillTargets(running, KILL_REASONS.hostSignedOut)
      .catch((err) => console.error(`[end-access] stopping what runs failed:`, err))
      // After the kills, which go down these sockets. Who stays signed in redials.
      .then(() => relayDisconnect(userId))
    await finishEndedSpaces(spaces)
    for (const computer of computers) await notifyComputerSignedOut({ memberId: userId, ...computer })
  } catch (err) {
    console.error(`[end-access] telling others failed:`, err)
  }
}

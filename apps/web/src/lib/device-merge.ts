import { createPublicKey, verify } from "node:crypto"
import { TRPCError } from "@trpc/server"
import { and, eq, inArray, isNull, ne, sql } from "drizzle-orm"
import { DESKTOP_APP_CAP } from "@exp/domain-contract/desktop-app"
import { agents, deviceKeys, devices, installs, mcpServers, sessions } from "@/db/schema"
import { agentOnDevice } from "@/lib/agents/runner-sql"
import { DEVICE_KEY_PROOF_SKEW_MS } from "@/lib/device-keys"
import { firstSharerTeams, hostedByCondition, lockDeviceShares } from "@/lib/sessions/host"
import type { Tx } from "@/lib/sessions/tx"
import { deviceRowIsOnline } from "@/lib/steer-devices"

// #EXP-2919: one computer = one device. A computer whose desktop app and
// background service each registered (two ids since EXP-403) keeps the
// SERVICE's device; `devices.merge` moves what the app's device held onto
// it. The app calls it on its own once it no longer is a device.
//
// - PROOF: one message signed by BOTH installs' keys, so one process holds
//   both: the service's machine key (pinned for `into`, FEED-154) and the
//   desktop app's install key (its `installs` row names `from`). The
//   service also has to have seen the app in its own data dir (the cap).
// - ACCESS never widens: shares and runner teams of `from` are never
//   written to `into`; what would only work through a share `into` lacks
//   stays where it is. All of it is named in `leftOut`.
// - NOTHING is deleted: `from` stays as an empty device, its owner removes
//   it. A second call finds nothing to move.
// - UNDO: the answer lists every id that moved (the app saves the dry run's
//   list on the computer before it lets the merge run).

export type DeviceMergeInput = {
  from: string
  into: string
  signedAt: string
  /** The service's machine key and its signature (both hex). */
  machine: { publicKey: string; signature: string }
  /** The desktop install's endpoint id and its signature (both hex). */
  install: { endpointId: string; signature: string }
  dryRun?: boolean
}

export type DeviceMergePlan = {
  sessions: string[]
  agents: string[]
  mcpServers: string[]
  isDefault: boolean
}

/** What stays on `from`, for its owner to decide. */
export type DeviceMergeLeftOut = {
  sharedTeamIds: string[]
  runnerTeamIds: string[]
  sessions: string[]
  agents: string[]
}

export type DeviceMergeResult =
  /** `from` is no device of the caller's (any more). */
  | { status: `nothing` }
  /** Ask again later: `busy` = `from` still reports; `target` = the service
   *  has not registered as this computer's device yet. */
  | { status: `waiting`; reason: `busy` | `target` }
  | { status: `planned` | `merged`; moved: DeviceMergePlan; leftOut: DeviceMergeLeftOut }

const HEX_KEY = /^[0-9a-f]{64}$/
const HEX_SIGNATURE = /^[0-9a-f]{128}$/

/** The bytes both keys sign: bound to the account, the direction, and each
 *  other (Rust `api::devices::merge_message`). */
export function deviceMergeMessage(
  userId: string,
  input: Pick<DeviceMergeInput, `from` | `into` | `signedAt`> & {
    machine: { publicKey: string }
    install: { endpointId: string }
  }
): string {
  return `exponential-device-merge:v1\n${userId}\n${input.from}\n${input.into}\n${input.machine.publicKey}\n${input.install.endpointId}\n${input.signedAt}`
}

function signed(publicKey: string, message: string, signature: string): boolean {
  if (!HEX_KEY.test(publicKey) || !HEX_SIGNATURE.test(signature)) return false
  try {
    const key = createPublicKey({
      key: { kty: `OKP`, crv: `Ed25519`, x: Buffer.from(publicKey, `hex`).toString(`base64url`) },
      format: `jwk`,
    })
    return verify(null, Buffer.from(message), key, Buffer.from(signature, `hex`))
  } catch {
    return false
  }
}

const unproven = () =>
  new TRPCError({ code: `FORBIDDEN`, message: `Both devices must be proven to be the same computer` })

/** Both signatures over a fresh message, or FORBIDDEN. Whose keys they are
 *  is read under the lock ({@link mergeDevicesInTx}). */
export function assertMergeSigned(userId: string, input: DeviceMergeInput, now: Date): void {
  const at = Date.parse(input.signedAt)
  if (!Number.isFinite(at) || Math.abs(at - now.getTime()) > DEVICE_KEY_PROOF_SKEW_MS) throw unproven()
  const message = deviceMergeMessage(userId, input)
  if (!signed(input.machine.publicKey, message, input.machine.signature)) throw unproven()
  if (!signed(input.install.endpointId, message, input.install.signature)) throw unproven()
}

const without = (teams: string[] | null, kept: string[] | null) =>
  (teams ?? []).filter((teamId) => !(kept ?? []).includes(teamId))

/** Moves `from`'s rows to `into` (or only names them: `dryRun`). The caller
 *  checked the signatures ({@link assertMergeSigned}). */
export async function mergeDevicesInTx(
  tx: Tx,
  userId: string,
  input: DeviceMergeInput,
  now: Date
): Promise<DeviceMergeResult> {
  // One order for every caller: two merges never wait on each other.
  for (const deviceId of [input.from, input.into].sort()) await lockDeviceShares(tx, deviceId)
  const rows = await tx
    .select()
    .from(devices)
    .where(and(eq(devices.userId, userId), inArray(devices.deviceId, [input.from, input.into])))
    .orderBy(devices.id)
    .for(`update`)
  const from = rows.find((row) => row.deviceId === input.from)
  const into = rows.find((row) => row.deviceId === input.into)
  if (!from) return { status: `nothing` }
  if (!into) return { status: `waiting`, reason: `target` }
  if (from.kind !== `desktop` || into.kind !== `server` || from.spaceHostId || into.spaceHostId) {
    throw new TRPCError({ code: `FORBIDDEN`, message: `Only a desktop app's device merges, into its computer's service` })
  }

  const [pin] = await tx
    .select({ publicKey: deviceKeys.publicKey })
    .from(deviceKeys)
    .where(eq(deviceKeys.deviceId, input.into))
    .limit(1)
  const [install] = await tx
    .select({ id: installs.id })
    .from(installs)
    .where(
      and(
        eq(installs.endpointId, input.install.endpointId),
        eq(installs.userId, userId),
        eq(installs.kind, `desktop`),
        eq(installs.deviceId, from.id),
        isNull(installs.revokedAt)
      )
    )
    .limit(1)
  const key = input.machine.publicKey
  if (pin?.publicKey !== key || into.publicKey !== key || !install) throw unproven()

  if (!into.caps.includes(DESKTOP_APP_CAP)) return { status: `waiting`, reason: `target` }
  // Its app is still a device somewhere: nothing moves under a running one.
  if (deviceRowIsOnline(from.lastSeenAt, now)) return { status: `waiting`, reason: `busy` }

  // Sessions this account hosts on `from`. A teammate's came through a
  // share: it needs the same share on `into`.
  const hosted = await tx
    .select({ id: sessions.id, userId: sessions.userId, teamId: sessions.teamId })
    .from(sessions)
    .where(and(eq(sessions.deviceId, input.from), hostedByCondition(userId)))
  const intoShares = into.sharedTeamIds ?? []
  const fromShares = from.sharedTeamIds ?? []
  const sessionMoves = (row: { userId: string; teamId: string }) =>
    row.userId === userId || intoShares.includes(row.teamId)

  // Agents: the caller's own (`owner_id`: whose conversation they wake),
  // and a team's that `from` hosts as its first sharer. The id alone proves
  // nothing: anyone can register it (FEED-148).
  const placed = await tx
    .select({ id: agents.id, ownerId: agents.ownerId, teamId: agents.teamId, role: agents.role })
    .from(agents)
    .where(agentOnDevice(input.from))
    .for(`update`)
  const runs = new Set(await firstSharerTeams(tx, { id: from.id, deviceId: from.deviceId }, fromShares))
  const mine = placed.filter((agent) => agent.ownerId === userId || runs.has(agent.teamId))
  // A team that reached its agent through a share needs one on `into`; one
  // `from` was never shared with has the same reach on either device. The
  // Assistant is its member's alone.
  const agentMoves = (agent: { role: string; teamId: string }) =>
    agent.role === `assistant` || intoShares.includes(agent.teamId) || !fromShares.includes(agent.teamId)

  const servers = await tx
    .select({ id: mcpServers.id })
    .from(mcpServers)
    .where(eq(mcpServers.deviceId, from.id))

  const moved: DeviceMergePlan = {
    sessions: hosted.filter(sessionMoves).map((row) => row.id),
    agents: mine.filter(agentMoves).map((row) => row.id),
    mcpServers: servers.map((row) => row.id),
    isDefault: from.isDefault,
  }
  const leftOut: DeviceMergeLeftOut = {
    sharedTeamIds: without(from.sharedTeamIds, into.sharedTeamIds),
    runnerTeamIds: without(from.runnerTeamIds, into.runnerTeamIds),
    sessions: hosted.filter((row) => !sessionMoves(row)).map((row) => row.id),
    agents: mine.filter((row) => !agentMoves(row)).map((row) => row.id),
  }
  if (input.dryRun) return { status: `planned`, moved, leftOut }

  if (moved.sessions.length > 0) {
    await tx
      .update(sessions)
      .set({ deviceId: input.into })
      .where(and(eq(sessions.deviceId, input.from), inArray(sessions.id, moved.sessions)))
  }
  if (moved.agents.length > 0) {
    // The logins are the computer's: the account and the model stay.
    await tx
      .update(agents)
      .set({ defaults: sql`jsonb_set(${agents.defaults}, '{deviceId}', to_jsonb(${input.into}::text))` })
      .where(inArray(agents.id, moved.agents))
  }
  if (moved.mcpServers.length > 0) {
    await tx.update(mcpServers).set({ deviceId: into.id }).where(inArray(mcpServers.id, moved.mcpServers))
  }
  if (from.isDefault) {
    await tx
      .update(devices)
      .set({ isDefault: false, updatedAt: now })
      .where(and(eq(devices.userId, userId), ne(devices.id, into.id), eq(devices.isDefault, true)))
    await tx.update(devices).set({ isDefault: true, updatedAt: now }).where(eq(devices.id, into.id))
  }
  return { status: `merged`, moved, leftOut }
}

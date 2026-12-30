import { createPublicKey, verify } from "node:crypto"
import { TRPCError } from "@trpc/server"
import { and, eq, inArray, isNull, ne, sql } from "drizzle-orm"
import { APP_SERVICE_CAP, DESKTOP_APP_CAP } from "@exp/domain-contract/desktop-app"
import { afterShare } from "@exp/domain-contract/device-sandbox"
import { authSessions } from "@/db/auth-schema"
import { agents, deviceKeys, devices, deviceSignIns, installApprovals, installs, mcpServers, sessions, teamMembers } from "@/db/schema"
import { agentOnDevice } from "@/lib/agents/runner-sql"
import { DEVICE_KEY_PROOF_SKEW_MS } from "@/lib/device-keys"
import { firstSharerTeams, hostedByCondition, lockDeviceShares, otherShareRows } from "@/lib/sessions/host"
import { dropReaderKeysInTx, lockTreeKeysMany, rootsHeldBy } from "@/lib/sessions/tree-keys"
import type { Tx } from "@/lib/sessions/tx"
import type { Context } from "@/lib/trpc"
import { deviceRowIsOnline } from "@/lib/steer-devices"

// #EXP-2919: one computer = one device. A computer whose desktop app and
// background service each registered (two ids since EXP-403) keeps the
// SERVICE's device; `devices.merge` moves what the app's device held onto
// it. The app calls it on its own once it no longer is a device.
//
// - PROOF: one message signed by BOTH installs' keys, so one process holds
//   both: the service's machine key (pinned for `into`, FEED-154) and the
//   desktop app's install key (its `installs` row names `from`, and it is
//   approved where the account approves its installs, #EXP-1950: a sign-in
//   token alone brings no such install). The service also has to have seen
//   the app in its own data dir (the cap).
// - SHARES follow only to a service the APP BROUGHT (#EXP-2956,
//   `carriedShares`): then `into` is the same computer under a new name, and
//   its owner never had it unshared. The owner's decision about the sandbox
//   goes along.
// - NAME and ICON follow to a service the app brought, unless its owner named
//   it or gave it one (`carriedLook`). The two SWAP names: nobody sees two
//   devices of one name, and nothing is left to carry a second time.
// - ACCESS never widens otherwise: what would only work through a share
//   `into` lacks stays where it is: a shared session (its team may steer it), a team's
//   agent with its conversations, an MCP server of a team the caller does
//   not own. All of it is named in `leftOut`.
//   A runner team stays out although its owner could set it on `into`: the
//   app's runner hides the owner's home and sign-ins from a job, the
//   service's does not (`ci_runner::Runner::desktop`), so that is the
//   owner's to choose; `notifyMergeLeftTeams` tells them (#EXP-2945).
// - ONE of the two is shared: a team `into` has goes from `from`. The app may
//   be a device again one day, and a copied data dir may bring a second
//   service: neither finds a share its owner withdrew here.
// - LEFT BEHIND by a merge that went through: the app never asks again, so
//   the server moves it once the owner shares `into` with that team
//   (`settleMergedInTx`).
// - NOTHING is deleted: `from` stays as an empty device, its owner removes
//   it. A second call finds nothing to move.
// - UNDO: the answer lists every id that moved (the app saves the dry run's
//   list on the computer before it lets the merge run).

type Db = Context[`db`]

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
  /** The teams `into` is shared with from now on, as `from` was. */
  sharedTeamIds: string[]
  sessions: string[]
  agents: string[]
  mcpServers: string[]
  isDefault: boolean
  /** The name `into` takes over, and the one it had (`from` has that now). */
  label?: { was: string; now: string }
  /** The icon it takes over; it had none. */
  icon?: string
}

/** What stays on `from`, for its owner to decide. */
export type DeviceMergeLeftOut = {
  sharedTeamIds: string[]
  runnerTeamIds: string[]
  sessions: string[]
  agents: string[]
  mcpServers: string[]
}

export type DeviceMergeResult =
  /** `from` is no device of the caller's (any more). */
  | { status: `nothing` }
  /** Ask again later: `busy` = `from` still reports; `target` = the service
   *  has not registered as this computer's device yet; `install` = the app's
   *  install has not registered, or waits for its approval. */
  | { status: `waiting`; reason: `busy` | `target` | `install` }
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

/** #EXP-1950: an account whose installs are approved ones vouches only with
 *  an approved one; an account that approves none has no such rule yet. */
async function installStands(tx: Tx, userId: string, installId: string): Promise<boolean> {
  const approved = await tx
    .selectDistinct({ id: installs.id })
    .from(installApprovals)
    .innerJoin(installs, eq(installs.id, installApprovals.subjectInstallId))
    .where(and(eq(installs.userId, userId), isNull(installs.revokedAt), inArray(installApprovals.kind, [`root`, `approve`])))
  return approved.length === 0 || approved.some((row) => row.id === installId)
}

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
    .select()
    .from(installs)
    .where(eq(installs.endpointId, input.install.endpointId))
    .limit(1)
  // Not there YET is no refusal: both register on their own.
  if (!pin || !into.publicKey) return { status: `waiting`, reason: `target` }
  if (!install) return { status: `waiting`, reason: `install` }
  const key = input.machine.publicKey
  const isApp = install.userId === userId && install.kind === `desktop` && install.deviceId === from.id && !install.revokedAt
  if (pin.publicKey !== key || into.publicKey !== key || !isApp) throw unproven()
  if (!(await installStands(tx, userId, install.id))) return { status: `waiting`, reason: `install` }
  if (!into.caps.includes(DESKTOP_APP_CAP)) return { status: `waiting`, reason: `target` }
  // Its app is still a device somewhere: nothing moves under a running one.
  if (deviceRowIsOnline(from.lastSeenAt, now)) return { status: `waiting`, reason: `busy` }

  // The names this computer gives itself: the service's install and the app's.
  const own = await tx
    .select({ label: installs.label })
    .from(installs)
    .where(and(eq(installs.userId, userId), eq(installs.deviceId, into.id), eq(installs.kind, `daemon`), isNull(installs.revokedAt)))
  const look = carriedLook(from, into, [install.label, ...own.map((row) => row.label)])
  const result = await movePlannedInTx(tx, userId, from, into, await carriedShares(tx, from, into), { now, dryRun: input.dryRun })
  if (!input.dryRun) await moveLookInTx(tx, from, into, look, now)
  return { ...result, moved: { ...result.moved, ...look } }
}

type DeviceRow = typeof devices.$inferSelect

/** The app brought the service, and was no device beside it since: `into` is
 *  the same computer under a new name. */
const broughtByApp = (from: DeviceRow, into: DeviceRow) => into.caps.includes(APP_SERVICE_CAP) && into.createdAt > from.lastSeenAt

type DeviceLook = Pick<DeviceMergePlan, `label` | `icon`>

/** An install's label is cut at 64 characters. */
const installLabel = (label: string) => [...label].slice(0, 64).join(``)

/** #EXP-2956: the name and the icon `into` takes over from `from`. It still
 *  has the name it registered with when that is one of `machineNames`; any
 *  other is its owner's choice and stays. */
function carriedLook(from: DeviceRow, into: DeviceRow, machineNames: readonly (string | null)[]): DeviceLook {
  if (!broughtByApp(from, into)) return {}
  const unnamed = machineNames.some((name) => name !== null && installLabel(name) === installLabel(into.label))
  return {
    ...(unnamed && from.label !== into.label ? { label: { was: into.label, now: from.label } } : {}),
    ...(from.icon && !into.icon ? { icon: from.icon } : {}),
  }
}

async function moveLookInTx(tx: Tx, from: DeviceRow, into: DeviceRow, { label, icon }: DeviceLook, now: Date): Promise<void> {
  if (!label && !icon) return
  await tx
    .update(devices)
    .set({ ...(label ? { label: label.now } : {}), ...(icon ? { icon } : {}), updatedAt: now })
    .where(eq(devices.id, into.id))
  await tx
    .update(devices)
    .set({ ...(label ? { label: label.was } : {}), ...(icon ? { icon: null } : {}), updatedAt: now })
    .where(eq(devices.id, from.id))
  // The spaces a device hosts read as it (`devices.rename`).
  if (label) await tx.update(devices).set({ label: label.now, updatedAt: now }).where(eq(devices.spaceHostId, into.id))
}

/**
 * #EXP-2956: a service the app brought registers as `machineName`: the name
 * and the icon follow that a merge from before this rule left on the app's
 * former device. It must have merged (its app's install stands under no
 * device any more), else the merge itself takes them.
 */
export async function followLookInTx(tx: Tx, userId: string, intoDeviceId: string, machineName: string, now: Date): Promise<DeviceLook & { from: string } | null> {
  const former = await formerDevice(tx, userId, intoDeviceId, { shared: false })
  if (!former) return null
  for (const deviceId of [former.deviceId, intoDeviceId].sort()) await lockDeviceShares(tx, deviceId)
  const rows = await tx
    .select()
    .from(devices)
    .where(and(eq(devices.userId, userId), inArray(devices.deviceId, [former.deviceId, intoDeviceId])))
    .orderBy(devices.id)
    .for(`update`)
  const from = rows.find((row) => row.deviceId === former.deviceId)
  const into = rows.find((row) => row.deviceId === intoDeviceId)
  if (!from || !into || into.kind !== `server` || into.spaceHostId || deviceRowIsOnline(from.lastSeenAt, now)) return null
  if (await appStandsUnder(tx, from.id)) return null
  const look = carriedLook(from, into, [machineName])
  await moveLookInTx(tx, from, into, look, now)
  return look.label || look.icon ? { from: from.deviceId, ...look } : null
}

/** Whether a desktop app's install still stands under that device's row:
 *  once it merged, its app registers under none. */
export async function appStandsUnder(tx: Tx | Db, deviceRowId: string): Promise<boolean> {
  const [app] = await tx
    .select({ id: installs.id })
    .from(installs)
    .where(and(eq(installs.deviceId, deviceRowId), eq(installs.kind, `desktop`), isNull(installs.revokedAt)))
    .limit(1)
  return !!app
}

/**
 * #EXP-2956: the teams whose share of `from` goes to `into`: only where the
 * app brought the service ({@link broughtByApp}), and nobody ever decided about sharing it (the first share
 * stamps `sandbox_decided_at`, also this one).
 */
async function carriedShares(tx: Tx, from: DeviceRow, into: DeviceRow): Promise<string[]> {
  const shares = from.sharedTeamIds ?? []
  if (shares.length === 0 || !broughtByApp(from, into)) return []
  if (into.sandboxDecidedAt || (into.sharedTeamIds ?? []).length > 0) return []
  // `devices.setShared`'s own rules: a team of the owner's, that no other
  // account shares this machine with.
  const member = await tx
    .select({ teamId: teamMembers.teamId })
    .from(teamMembers)
    .where(and(eq(teamMembers.userId, into.userId), inArray(teamMembers.teamId, shares)))
  const teamIds = member.map((row) => row.teamId)
  const others = await otherShareRows(tx, into, teamIds)
  return teamIds.filter((teamId) => !others.some((row) => row.sharedTeamIds?.includes(teamId))).sort()
}

const movesAnything = (moved: DeviceMergePlan) =>
  moved.isDefault || [moved.sharedTeamIds, moved.sessions, moved.agents, moved.mcpServers].some((ids) => ids.length > 0)

/**
 * #EXP-2956: the app's former device of the computer whose service is
 * `intoDeviceId`; `shared` = only while it still holds shares. There is no signature here:
 * the two are one computer when both used one SIGN-IN that stands (a session
 * lives in one data dir; an API key can be put on many computers and proves
 * nothing).
 */
export async function formerDevice(tx: Tx | Db, userId: string, intoDeviceId: string, { shared }: { shared: boolean }): Promise<{ id: string; deviceId: string; lastSeenAt: Date; sharedTeamIds: string[] } | null> {
  const mine = await tx
    .select({ signInId: deviceSignIns.signInId })
    .from(deviceSignIns)
    .innerJoin(authSessions, and(eq(authSessions.id, deviceSignIns.signInId), eq(authSessions.userId, userId)))
    .where(and(eq(deviceSignIns.userId, userId), eq(deviceSignIns.deviceId, intoDeviceId)))
  if (mine.length === 0) return null
  const pairs = await tx
    .selectDistinct({ id: devices.id, deviceId: devices.deviceId, lastSeenAt: devices.lastSeenAt, sharedTeamIds: devices.sharedTeamIds })
    .from(devices)
    .innerJoin(deviceSignIns, and(eq(deviceSignIns.userId, devices.userId), eq(deviceSignIns.deviceId, devices.deviceId)))
    .where(
      and(
        eq(devices.userId, userId),
        eq(devices.kind, `desktop`),
        isNull(devices.spaceHostId),
        shared ? sql`cardinality(${devices.sharedTeamIds}) > 0` : undefined,
        inArray(deviceSignIns.signInId, mine.map((row) => row.signInId))
      )
    )
  // Two former devices would be a guess.
  const [pair] = pairs
  return pair && pairs.length === 1 ? { ...pair, sharedTeamIds: pair.sharedTeamIds ?? [] } : null
}

/**
 * #EXP-2956: the owner just shared `into` with `added`: the chats and agents
 * of those teams follow that an earlier merge left on the app's former
 * device. `into` has proven its pinned key and has an install that stands
 * (`installStands`, the merge's own bar).
 */
export async function settleMergedInTx(
  tx: Tx,
  userId: string,
  intoDeviceId: string,
  added: readonly string[],
  now: Date
): Promise<{ from: string; moved: DeviceMergePlan; leftOut: DeviceMergeLeftOut } | null> {
  const former = await formerDevice(tx, userId, intoDeviceId, { shared: true })
  if (!former) return null
  const fromDeviceId = former.deviceId
  for (const deviceId of [fromDeviceId, intoDeviceId].sort()) await lockDeviceShares(tx, deviceId)
  const rows = await tx
    .select()
    .from(devices)
    .where(and(eq(devices.userId, userId), inArray(devices.deviceId, [fromDeviceId, intoDeviceId])))
    .orderBy(devices.id)
    .for(`update`)
  const from = rows.find((row) => row.deviceId === fromDeviceId)
  const into = rows.find((row) => row.deviceId === intoDeviceId)
  if (!from || !into || into.kind !== `server` || into.spaceHostId) return null
  if (!into.caps.includes(DESKTOP_APP_CAP) || deviceRowIsOnline(from.lastSeenAt, now)) return null
  const [pin] = await tx.select({ publicKey: deviceKeys.publicKey }).from(deviceKeys).where(eq(deviceKeys.deviceId, intoDeviceId)).limit(1)
  if (!pin || pin.publicKey !== into.publicKey) return null
  const own = await tx
    .select({ id: installs.id })
    .from(installs)
    .where(and(eq(installs.userId, userId), eq(installs.deviceId, into.id), eq(installs.kind, `daemon`), isNull(installs.revokedAt)))
  let stands = false
  for (const install of own) stands ||= await installStands(tx, userId, install.id)
  if (!stands) return null

  // Something moves without the new shares too: the app's own merge, with the
  // undo list it writes on the computer, is yet to come.
  const unshared = { ...into, sharedTeamIds: without(into.sharedTeamIds, [...added]) }
  const before = await movePlannedInTx(tx, userId, from, unshared, [], { now, dryRun: true })
  if (movesAnything(before.moved)) return null
  const { moved, leftOut } = await movePlannedInTx(tx, userId, from, into, [], { now })
  return movesAnything(moved) ? { from: fromDeviceId, moved, leftOut } : null
}

/** Names what goes from `from` to `into` once that is also shared with
 *  `carried`, and moves it unless `dryRun`. The caller holds both rows. */
async function movePlannedInTx(
  tx: Tx,
  userId: string,
  from: DeviceRow,
  into: DeviceRow,
  carried: readonly string[],
  { now, dryRun }: { now: Date; dryRun?: boolean }
): Promise<{ status: `planned` | `merged`; moved: DeviceMergePlan; leftOut: DeviceMergeLeftOut }> {
  // Agents: the caller's own (`owner_id`: whose conversation they wake),
  // and a team's that `from` hosts as its first sharer. The id alone proves
  // nothing: anyone can register it (FEED-148).
  const intoShares = [...(into.sharedTeamIds ?? []), ...carried]
  const fromShares = from.sharedTeamIds ?? []
  const placed = await tx
    .select({ id: agents.id, ownerId: agents.ownerId, teamId: agents.teamId, role: agents.role })
    .from(agents)
    .where(agentOnDevice(from.deviceId))
    .for(`update`)
  const runs = new Set(await firstSharerTeams(tx, { id: from.id, deviceId: from.deviceId }, fromShares))
  const mine = placed.filter((agent) => agent.ownerId === userId || runs.has(agent.teamId))
  // A team that reached its agent through a share needs one on `into`; one
  // `from` was never shared with has the same reach on either device. The
  // Assistant is its member's alone.
  const agentMoves = (agent: { role: string; teamId: string }) =>
    agent.role === `assistant` || intoShares.includes(agent.teamId) || !fromShares.includes(agent.teamId)

  const agentsLeft = new Set(mine.filter((agent) => !agentMoves(agent)).map((agent) => agent.id))

  // Sessions this account hosts on `from`. A shared one is steered by its
  // team, a teammate's came through a share: both need the share on `into`
  // (`visibilityMove`'s rule). An agent's conversation stays with its agent,
  // and a tree stays in one piece.
  const hosted = await tx
    .select({
      id: sessions.id,
      rootId: sessions.rootId,
      userId: sessions.userId,
      teamId: sessions.teamId,
      shared: sessions.shared,
      agentId: sessions.agentId,
    })
    .from(sessions)
    .where(and(eq(sessions.deviceId, from.deviceId), hostedByCondition(userId)))
  const treesLeft = new Set(
    hosted
      .filter(
        (row) =>
          ((row.shared || row.userId !== userId) && !intoShares.includes(row.teamId)) ||
          (row.agentId !== null && agentsLeft.has(row.agentId))
      )
      .map((row) => row.rootId)
  )
  const sessionMoves = (row: { rootId: string }) => !treesLeft.has(row.rootId)

  // An MCP server's device is its team's owner's to set (`setDevice`).
  const servers = await tx
    .select({ id: mcpServers.id, owned: teamMembers.userId })
    .from(mcpServers)
    .leftJoin(
      teamMembers,
      and(eq(teamMembers.teamId, mcpServers.teamId), eq(teamMembers.userId, userId), eq(teamMembers.role, `owner`))
    )
    .where(eq(mcpServers.deviceId, from.id))

  const moved: DeviceMergePlan = {
    sharedTeamIds: [...carried],
    sessions: hosted.filter(sessionMoves).map((row) => row.id),
    agents: mine.filter((row) => !agentsLeft.has(row.id)).map((row) => row.id),
    mcpServers: servers.filter((row) => row.owned !== null).map((row) => row.id),
    isDefault: from.isDefault,
  }
  const leftOut: DeviceMergeLeftOut = {
    sharedTeamIds: without(from.sharedTeamIds, intoShares),
    runnerTeamIds: without(from.runnerTeamIds, into.runnerTeamIds),
    sessions: hosted.filter((row) => !sessionMoves(row)).map((row) => row.id),
    agents: [...agentsLeft],
    mcpServers: servers.filter((row) => row.owned === null).map((row) => row.id),
  }
  if (dryRun) return { status: `planned`, moved, leftOut }

  const shared = (from.sharedTeamIds ?? []).filter((teamId) => intoShares.includes(teamId))
  // Before the sessions' rows, as every write of a tree's key takes them.
  if (shared.length > 0) await lockTreeKeysMany(tx, (await rootsHeldBy(tx, { deviceRowIds: [from.id] }, shared)).sort())
  if (carried.length > 0) {
    // The same computer: what its owner decided about the sandbox stands;
    // undecided, the first share turns it on.
    const sandbox = from.sandboxDecidedAt
      ? { sandbox: from.sandbox, sandboxHosts: from.sandboxHosts }
      : { sandbox: afterShare({ decided: false, sandbox: into.sandbox, adds: true }).sandbox }
    await tx
      .update(devices)
      .set({ sharedTeamIds: [...carried], ...sandbox, sandboxDecidedAt: now, updatedAt: now })
      .where(eq(devices.id, into.id))
  }
  if (moved.sessions.length > 0) {
    await tx
      .update(sessions)
      .set({ deviceId: into.deviceId })
      .where(and(eq(sessions.deviceId, from.deviceId), inArray(sessions.id, moved.sessions)))
  }
  if (moved.agents.length > 0) {
    // The logins are the computer's: the account and the model stay.
    await tx
      .update(agents)
      .set({ defaults: sql`jsonb_set(${agents.defaults}, '{deviceId}', to_jsonb(${into.deviceId}::text))` })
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
  if (shared.length > 0) {
    await tx.update(devices).set({ sharedTeamIds: leftOut.sharedTeamIds, updatedAt: now }).where(eq(devices.id, from.id))
    await dropReaderKeysInTx(tx, { deviceRowIds: [from.id] }, shared)
  }
  return { status: `merged`, moved, leftOut }
}

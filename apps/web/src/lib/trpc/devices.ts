// EXP-403 registered devices: desktops and headless `exponential` daemon
// servers register themselves per user and heartbeat `last_seen_at`.
// Since EXP-481 the registry is SERVER-AUTHORITATIVE device state and an
// Electric shape (devices + device_worktrees; see routes/api/shapes/):
// `launch_defaults` is the canonical copy of a machine's agent defaults (its
// local settings.json converges), `device_worktrees` mirrors its worktree
// inventory, and `device_commands` queues owner→device work (worktree
// remove/prune) delivered on the heartbeat plus a best-effort relay
// `check_in` nudge. Clients read the shapes and derive online-ness from
// last_seen_at freshness (EXP-639 retired the `list` procedure). Since
// EXP-485 `register` is the SOLE agents/caps/unauthedAgents/acpAgents writer
// (the relay online frame no longer advertises them).
// EXP-432 bends the per-user rule exactly once: a server device may be SHARED
// with teams (`shared_team_ids`, owner-toggled via `setShared`; FEED-33 made
// it a set) so their members can remote-start on it.
import { APP_SERVICE_CAP, DESKTOP_APP_CAP } from "@exp/domain-contract/desktop-app"
import { DEVICE_MODEL_COMMANDS, DEVICE_MODELS_CAP } from "@exp/domain-contract/device-models"
import { clampGenuiSettings, GENUI_MODEL_LOCAL_PREFIX } from "@exp/domain-contract/genui-model"
import {
  cleanLiveSessionIds,
  clearLiveStuckInTx,
  flagDeadSessionsInTx,
  recordSessionActivityInTx,
  restoreDeviceSessionsInTx,
} from "@/lib/sessions/watchdog"
import { z } from "zod"
import { MEMBER_SPACE, mayOptIn } from "@exp/domain-contract/member-space"
import {
  afterShare,
  DEVICE_SANDBOX_COPY,
  mayToggleSandbox,
  SANDBOX_MAX_HOSTS,
  validHost,
  type SandboxCaller,
} from "@exp/domain-contract/device-sandbox"
import { assertNotAgentApiKeySession, assertSignedIn, isAgentApiKeySession } from "@/lib/auth/api-key-kind"
import { logSignInEvent } from "@/lib/auth/sign-in-log"
import { assertOutsideSpace, spaceOf } from "@/lib/spaces/context"
import { endInvalidSpacesInTx, endSpacesInTx, finishEndedSpaces, spaceIdsOf, spacesOnHosts, type EndedSpace } from "@/lib/spaces/end"
import { isSpaceDeviceId } from "@/lib/spaces/grant"
import { TRPCError } from "@trpc/server"
import {
  and,
  arrayContains,
  asc,
  desc,
  eq,
  inArray,
  isNull,
  ne,
  sql,
} from "drizzle-orm"
import { contract } from "@exp/domain-contract"
import { deviceIconSchema, deviceKindValues } from "@exp/db-schema/domain"
import { CLOUD_KIND_REFUSAL, cloudDeviceOfSession, linkCloudDevice, registerKind } from "@/lib/cloud/devices"
import { cloudDeviceCloned, cloudDeviceRegistered } from "@/lib/cloud/starter"
import {
  router,
  authedProcedure,
  generateTxId,
  type Context,
  standingProcedure,
} from "@/lib/trpc"
import {
  deviceAgentAccountsSchema,
  deviceAgentHealthValues,
  deviceAgentUsageSchema,
  deviceCodes,
  deviceCommands,
  deviceDoctorSchema,
  deviceModelsSchema,
  splitDeviceModels,
  deviceKeys,
  deviceFirstSeen,
  deviceRemovals,
  deviceLaunchDefaultsSchema,
  devices,
  deviceWorktrees,
  MAX_AGENT_PROFILES,
  teamMembers,
  userVoiceSettings,
  users,
  type DeviceAgentAccount,
  type DeviceDoctor,
  type DeviceAgentAccounts,
  type DeviceAgentHealth,
  type DeviceAgentLaunchDefaults,
  type DeviceAgentProfileEntry,
  type DeviceAgentUsage,
  type DeviceAgentUsageMap,
  type DeviceLaunchDefaults,
  type DeviceModels,
  type DeviceUsageWindow,
} from "@/db/schema"
import { deviceClientName } from "@/lib/auth/device-clients"
import {
  cancelTransfer,
  getTransfer,
  listTransfers,
  modelTransferPath,
  reportTransfer,
  startTransfer,
  transferView,
  TRANSFER_PATH_MAX,
} from "@/lib/device-transfers"
import { assertTeamMember, assertTeamOwner, getTeamMember, getUserTeamIds } from "@/lib/team-membership"
import { storedModelJobs } from "@/lib/trpc/model-jobs"
import { stopMeetingUnlessPrivate, voiceSettingsOf } from "@/lib/trpc/voice"
import { CLIENT_VERSION_HEADER, parseClientVersionHeader, parseVersionTuple, versionPayload } from "@/lib/client-version"
import { endHostedSessions, foreignHostedSessionIds, pauseDeviceAgents } from "@/lib/sessions/lifecycle"
import { dropNonReaderKeysInTx, dropReaderKeysInTx, rootsHeldBy } from "@/lib/sessions/tree-keys"
import { firstSharerTeams, lockDeviceShares, otherShareRows } from "@/lib/sessions/host"
import { COMPUTER_USE_SWITCH_CAP, dropComputerUseOnDevice } from "@/lib/sessions/computer-use"
import { checkDeviceKeyProof, deviceKeyRejectionLog, pinDeviceKeyInTx, shareKeyRefusal, type SquatRow } from "@/lib/device-keys"
import { hostedIds, withdrawShareInTx, type HostedByTeam } from "@/lib/device-shares"
import { notifyAgentSignOuts, notifyDeviceShareRemoved, notifyMergeLeftTeams } from "@/lib/integrations/notifications"
import { detectAgentSignOuts, type AgentSignOut } from "@/lib/agent-sign-out"
import { reconcileDeviceUsage, type DeviceUsageState } from "@/lib/usage-reconcile"
import { agentEffortValues, agentModelValues, foldRetiredModel } from "@/lib/coding-launch-prefs"
import { getSteerRelayConfig, relayDisconnect, relayPostNudge } from "@/lib/steer"
import { admitDeviceInTx, alsoSignedOut, cutOffDeviceInTx, holdSignInInTx, lockRemovals, noteDeviceSignIn, noteMergedSignInInTx, noteSignedInAgain, signedOutText } from "@/lib/auth/device-sign-ins"
import { wayOfSignIn } from "@/lib/auth/signed-in-with"
import { invalidateSessionCache } from "@/lib/auth/resolve-bearer"
import { deviceRowIsOnline } from "@/lib/steer-devices"
import { appStandsUnder, assertMergeSigned, followLookInTx, formerDevice, mergeDevicesInTx, settleMergedInTx, type DeviceMergeLeftOut, type DeviceMergePlan } from "@/lib/device-merge"
import { syncVoiceMirror } from "@/lib/agents/assistant"
import { LANE_CLASSES, reportLaneGrants } from "@/lib/sessions/lane-grants"
import {
  createInstallToken,
  installTokenMintLimiter,
} from "@/lib/auth/cli-install-token"

// Mirrors the relay's online-frame bounds (steer-relay protocol.ts): the
// relay is a dumb pipe and the same strings land here via `register`. Caps
// are free strings the executor names (coding doctor.rs DEVICE_CAPS +
// RUN_CAPS); this router gates on none of them (every daemon at the client
// floor advertises every build cap). The ceiling sits at 24, with headroom
// for older builds' longer lists.
const agentsInput = z.array(z.string().min(1).max(32)).max(16)
const capsInput = z.array(z.string().min(1).max(32)).max(24)

/** EXP-765: the longest `agent_login_code` a requester may hand a machine.
 * claude's authorization codes are ~80 chars of `code#state`; the cap only
 * has to keep a paste of the wrong thing from becoming a 2000-char payload. */
const AGENT_LOGIN_CODE_MAX = 512
/** EXP-1600: a long-lived login for any agent but claude (byte-identical to
 *  the device's `agent_login::LONG_LIVED_CLAUDE_ONLY`). */
export const AGENT_LONG_LIVED_CLAUDE_ONLY = `A long-lived login is Claude only.`
const deviceIdInput = z.string().min(1).max(128)
/** EXP-1626: a cancelled sign-in's row result (byte-identical to the
 *  device's `agent_login::LOGIN_CANCELLED`). */
export const AGENT_LOGIN_CANCELLED = `The sign-in was cancelled.`
const codingAgentValues = contract.codingAgent.values as [string, ...string[]]

// Heartbeats deliver at most this many pending commands per cycle — rows stay
// `pending` until completeCommand, so a missed cycle redelivers for free.
const COMMANDS_PER_HEARTBEAT = 32

// Owner 2026-12-21: an old client's or device's RETIRED claude pick
// (`sonnet`) in any model key saves as its replacement (`opus` = Opus 5.6),
// never dropped; migration 0358 did the same to the stored rows.
function foldRetiredLaunchDefaults(
  input: z.infer<typeof deviceLaunchDefaultsSchema>
): z.infer<typeof deviceLaunchDefaultsSchema> {
  return {
    ...input,
    computerUseModel: foldRetiredModel(input.computerUseModel),
    genuiModel: foldRetiredModel(input.genuiModel),
    genuiFallback: foldRetiredModel(input.genuiFallback),
    ...(input.agents
      ? {
          agents: Object.fromEntries(
            Object.entries(input.agents).map(([agent, d]) => [agent, d && typeof d.model === `string` ? { ...d, model: foldRetiredModel(d.model) } : d])
          ),
        }
      : {}),
  }
}

// EXP-481: field-wise vocabulary clamp for launch defaults. ALWAYS clamps
// (never rejects) so version skew — a device or client with a newer/older
// model vocabulary — degrades a single field instead of failing the whole
// write; UI clients pre-clamp via agentSeed anyway. Unknown agents, invalid
// models/efforts, and capability-masked toggles are dropped. A save REPLACES
// the whole object: an absent key is a clear, like an explicit null (every
// client at the floors sends every key it knows) — except `defaultAgent`
// (EXP-1158) and `computerUseDisplayId` (NEW-59), which `setLaunchDefaults`
// carries forward.
function clampLaunchDefaults(
  sent: z.infer<typeof deviceLaunchDefaultsSchema>
): DeviceLaunchDefaults {
  const input = foldRetiredLaunchDefaults(sent)
  const agentIds = contract.codingAgent.values as readonly string[]
  const out: DeviceLaunchDefaults = {}
  if (input.defaultAgent && agentIds.includes(input.defaultAgent)) {
    out.defaultAgent = input.defaultAgent
  }
  // EXP-1196: a boolean passes, null (= off) is dropped like every toggle.
  if (typeof input.computerUse === `boolean`) {
    out.computerUse = input.computerUse
  }
  // EXP-1236: the screen-driving subagents' model, from the closed contract
  // vocabulary; an unknown alias (version skew) is dropped, never an error.
  if (
    typeof input.computerUseModel === `string` &&
    (contract.codingModel.values as readonly string[]).includes(input.computerUseModel)
  ) {
    out.computerUseModel = input.computerUseModel
  }
  // NEW-59 / #FEED-161: the work screen's stable display id (the schema
  // bounds it 1..128 code points, #FEED-164); null (= Auto) is dropped like every cleared field.
  if (typeof input.computerUseDisplayId === `string` && input.computerUseDisplayId.length > 0) {
    out.computerUseDisplayId = input.computerUseDisplayId
  }
  // #EXP-2524: the genUI model + fallback (genui-model.json `clampCases`):
  // a hosted alias or `local:<id>`; anything else (and Off) is dropped.
  Object.assign(out, clampGenuiSettings(input))
  if (input.agents) {
    const agents: Record<string, DeviceAgentLaunchDefaults> = {}
    for (const [agent, d] of Object.entries(input.agents)) {
      if (!agentIds.includes(agent) || !d) continue
      const entry: DeviceAgentLaunchDefaults = {}
      // Every model is explicit: a blank ("CLI default") is dropped and
      // reads as the contract default.
      if (typeof d.model === `string` && agentModelValues(agent).includes(d.model)) {
        entry.model = d.model
      }
      if (
        typeof d.effort === `string` &&
        (d.effort === `` || agentEffortValues(agent).includes(d.effort))
      ) {
        entry.effort = d.effort
      }
      // #EXP-1734: old devices may still send subagentModel/threadModel:
      // the settings are gone (opus everywhere), the schema strips them
      // (and an old stored ultracode, #EXP-2306).
      // `typeof === boolean`, not `!== undefined`: the nullish schema lets
      // explicit-null toggles through (EXP-495) and stored jsonb must stay
      // null-free (native clients parse it off the devices shape).
      // EXP-1082 §6: a boolean passes, anything else is dropped.
      if (typeof d.autoRotateAccounts === `boolean`) {
        entry.autoRotateAccounts = d.autoRotateAccounts
      }
      if (Object.keys(entry).length > 0) agents[agent] = entry
    }
    if (Object.keys(agents).length > 0) out.agents = agents
  }
  return out
}

// EXP-849: the three agent-ID LISTS `register` writes, under the same
// ALWAYS-CLAMP contract as the launch defaults above: an id outside contract
// `codingAgent` is dropped, the registration still lands. Register is the
// sole writer of `agents`/`acp_agents`/`unauthed_agents`, so this is the one
// place that keeps every picker, chip and tab on the four clients
// contract-clean; the stored jsonb never carries a name a client has no
// vocabulary for.
function clampAgentIds(input: readonly string[] | undefined): string[] {
  // #EXP-2746: a phone advertises the `local` agent.
  const agentIds = [...contract.codingAgent.values, ...contract.localAgent.values] as readonly string[]
  return (input ?? []).filter((agent) => agentIds.includes(agent))
}

// EXP-484 bounds: the device reports at most one entry per contract agent,
// and a window list a bar can actually render.
const MAX_STATUS_AGENTS = 3
const MAX_USAGE_WINDOWS = 10
const MAX_USAGE_KEY = 64
const MAX_USAGE_LABEL = 32
const MAX_ACCOUNT_EMAIL = 320
const MAX_ACCOUNT_PLAN = 64
/** The install's CLI version line (`2.1.281`) — the doctor's bare triple,
 * with room for a prerelease suffix. */
const MAX_AGENT_VERSION = 64
const MAX_PROFILE_ID = 64

// ISO-normalize a device-reported timestamp; anything unparsable degrades to
// null (the presentation layer treats a missing stamp as unknown, never as
// "now").
function isoStampOrNull(value: unknown): string | null {
  if (typeof value !== `string` || value.length === 0) return null
  const at = new Date(value)
  return Number.isNaN(at.getTime()) ? null : at.toISOString()
}

// EXP-1196: the stored readiness report is null-free. Vocabulary stays
// lenient (unknown keys/states survive as strings; clients skip what they
// cannot name) — only the shape is normalised.
export function clampDoctor(
  input: z.infer<typeof deviceDoctorSchema>
): DeviceDoctor {
  return {
    checkedAt: isoStampOrNull(input.checkedAt) ?? input.checkedAt,
    items: input.items.map((item) => ({
      key: item.key,
      group: item.group,
      ...(item.parent ? { parent: item.parent } : {}),
      ...(item.label ? { label: item.label } : {}),
      state: item.state,
      ...(item.detail ? { detail: item.detail } : {}),
      ...(item.action ? { action: item.action } : {}),
    })),
    // NEW-59: the device's displays; absent / null = not reported.
    ...(input.displays
      ? {
          displays: input.displays.map((display) => ({
            id: display.id,
            number: display.number,
            width: display.width,
            height: display.height,
            primary: display.primary,
          })),
        }
      : {}),
    // NEW-57: what desktop audio the voice device can capture, and the apps
    // playing audio now; absent / null = not reported (`none`, `[]`).
    ...(input.desktopAudio
      ? {
          desktopAudio: {
            capability: input.desktopAudio.capability,
            apps: input.desktopAudio.apps.map((app) => ({ id: app.id, name: app.name })),
          },
        }
      : {}),
  }
}

/** #EXP-1534: before a register / heartbeat stores `next`, compare it with
 *  the stored report under the row lock and move the device's
 *  `agent_sign_out_notified` keys; the logins that just signed out come back
 *  (with the row), the caller notifies after its write. No row yet = nothing
 *  to compare. */
export async function settleAgentSignOuts(
  database: Context[`db`],
  userId: string,
  deviceId: string,
  next: DeviceAgentAccounts
): Promise<{ id: string; label: string; signOuts: AgentSignOut[] } | null> {
  return database.transaction(async (tx) => {
    const [row] = await tx
      .select({
        id: devices.id,
        label: devices.label,
        agentAccounts: devices.agentAccounts,
        notified: devices.agentSignOutNotified,
      })
      .from(devices)
      .where(and(eq(devices.userId, userId), eq(devices.deviceId, deviceId)))
      .limit(1)
      .for(`update`)
    if (!row) return null
    const { signOuts, notified } = detectAgentSignOuts(row.agentAccounts, next, row.notified ?? [])
    if (JSON.stringify(notified) !== JSON.stringify([...(row.notified ?? [])].sort())) {
      await tx.update(devices).set({ agentSignOutNotified: notified }).where(eq(devices.id, row.id))
    }
    return { id: row.id, label: row.label, signOuts }
  })
}

/** #FEED-304: one account has one set of limits, so before a register /
 *  heartbeat stores this device's report, every device row of its owner is
 *  brought to the newest read of each account and aged
 *  (`reconcileDeviceUsage`, lib/usage-reconcile.ts): the other rows are
 *  written here under their row locks (taken in id order), this device's two
 *  columns come back for the caller's own write. `incoming` = what the
 *  device sent (null = unchanged, the stored column stands in). Never fails a
 *  beat: on an error the report is stored as sent. */
export async function settleSharedUsage(
  database: Context[`db`],
  userId: string,
  deviceId: string,
  incoming: DeviceUsageState,
  now: Date
): Promise<DeviceUsageState> {
  try {
    return await database.transaction(async (tx) => {
      const rows: Array<DeviceUsageState & { id: string | null; deviceId: string }> = await tx
        .select({
          id: devices.id,
          deviceId: devices.deviceId,
          agentAccounts: devices.agentAccounts,
          agentUsage: devices.agentUsage,
        })
        .from(devices)
        .where(eq(devices.userId, userId))
        .orderBy(devices.id)
        .for(`update`)
      const states = rows.map((row) =>
        row.deviceId === deviceId
          ? {
              ...row,
              agentAccounts: incoming.agentAccounts ?? row.agentAccounts,
              agentUsage: incoming.agentUsage ?? row.agentUsage,
            }
          : row
      )
      // A first register has no row yet.
      if (!states.some((row) => row.deviceId === deviceId)) {
        states.push({ id: null, deviceId, ...incoming })
      }
      let own = incoming
      for (const next of reconcileDeviceUsage(states, now)) {
        if (next.row.deviceId === deviceId) {
          own = { agentAccounts: next.agentAccounts, agentUsage: next.agentUsage }
        } else if (next.changed && next.row.id) {
          await tx
            .update(devices)
            .set({ agentAccounts: next.agentAccounts, agentUsage: next.agentUsage })
            .where(eq(devices.id, next.row.id))
        }
      }
      return own
    })
  } catch (error) {
    console.warn(`[devices] shared usage not settled for ${deviceId}`, error)
    return incoming
  }
}

async function notifySettled(
  userId: string,
  settled: { id: string; label: string; signOuts: AgentSignOut[] } | null
): Promise<void> {
  if (!settled || settled.signOuts.length === 0) return
  await notifyAgentSignOuts({
    ownerId: userId,
    deviceId: settled.id,
    deviceLabel: settled.label,
    signOuts: settled.signOuts,
  })
}


// EXP-484: same contract as clampLaunchDefaults — ALWAYS clamp, never reject.
// A machine whose agent vocabulary drifts (or whose nullish fields arrive as
// explicit null, EXP-495) must lose a field, not its whole heartbeat. Agents
// outside contract `codingAgent` are dropped; stored copies are null-free.
export function clampAgentAccounts(
  input: z.infer<typeof deviceAgentAccountsSchema>
): DeviceAgentAccounts {
  const agentIds = contract.codingAgent.values as readonly string[]
  const out: DeviceAgentAccounts = {}
  for (const [agent, account] of Object.entries(input)) {
    if (!agentIds.includes(agent) || !account) continue
    if (Object.keys(out).length >= MAX_STATUS_AGENTS) break
    const entry: DeviceAgentAccount = { signedIn: account.signedIn === true }
    if (typeof account.email === `string` && account.email.length > 0) {
      entry.email = account.email.slice(0, MAX_ACCOUNT_EMAIL)
    }
    if (typeof account.plan === `string` && account.plan.length > 0) {
      entry.plan = account.plan.slice(0, MAX_ACCOUNT_PLAN)
    }
    const checkedAt = isoStampOrNull(account.checkedAt)
    if (checkedAt) entry.checkedAt = checkedAt
    const health = clampAgentHealth(account.health)
    if (health) entry.health = health
    if (typeof account.version === `string` && account.version.length > 0) {
      entry.version = account.version.slice(0, MAX_AGENT_VERSION)
    }
    // EXP-792 (EXP-747 B5): the device's profiles for this agent,
    // ≤`MAX_AGENT_PROFILES`. A profile without an id is dropped (nothing
    // could address it); the top-level fields above stay the ACTIVE profile.
    const profiles: DeviceAgentProfileEntry[] = []
    for (const profile of account.profiles ?? []) {
      if (!profile || typeof profile.id !== `string` || !profile.id) continue
      if (profiles.length >= MAX_AGENT_PROFILES) break
      const item: DeviceAgentProfileEntry = {
        id: profile.id.slice(0, MAX_PROFILE_ID),
        signedIn: profile.signedIn === true,
      }
      if (typeof profile.email === `string` && profile.email.length > 0) {
        item.email = profile.email.slice(0, MAX_ACCOUNT_EMAIL)
      }
      if (typeof profile.plan === `string` && profile.plan.length > 0) {
        item.plan = profile.plan.slice(0, MAX_ACCOUNT_PLAN)
      }
      if (profile.active === true) item.active = true
      const profileCheckedAt = isoStampOrNull(profile.checkedAt)
      if (profileCheckedAt) item.checkedAt = profileCheckedAt
      const lastLoginAt = isoStampOrNull(profile.lastLoginAt)
      if (lastLoginAt) item.lastLoginAt = lastLoginAt
      const profileHealth = clampAgentHealth(profile.health)
      if (profileHealth) item.health = profileHealth
      // EXP-849: the device collects no usage numbers for this login (past
      // its own probe cap). Kept so the clients can caption the row instead
      // of rendering its absent bars as zero; false is simply absent.
      if (profile.unmonitored === true) item.unmonitored = true
      // EXP-1533: the long-lived claude login's expiry (ISO or dropped).
      const tokenExpiresAt = isoStampOrNull(profile.tokenExpiresAt)
      if (tokenExpiresAt) item.tokenExpiresAt = tokenExpiresAt
      // EXP-1626: the usage came from the persisted token (the browser
      // login's refresh grant is dead); anything else is the browser login.
      if (profile.usageSource === `token`) item.usageSource = `token`
      if (profile.usage) {
        item.usage = clampUsageEntry(profile.usage, new Date())
      }
      profiles.push(item)
    }
    if (profiles.length > 0) entry.profiles = profiles
    out[agent] = entry
  }
  return out
}

// EXP-849: the account/profile health vocabulary — one of the four values or
// nothing at all. A value this build has no name for is DROPPED (the clients
// then fall back to deriving health from `signedIn`), never a rejection: the
// whole point of the clamp is that a newer device keeps its heartbeat.
function clampAgentHealth(value: unknown): DeviceAgentHealth | null {
  return typeof value === `string` &&
    (deviceAgentHealthValues as readonly string[]).includes(value)
    ? (value as DeviceAgentHealth)
    : null
}

// EXP-484: as above for the usage windows. `percent` rounds and clamps to
// 0-100 (a bar can't render 137%), key/label truncate, `resetsAt` is ISO or
// null, and a window without a key or label is dropped. `fetchedAt` falls
// back to `now` — the device is reporting what it just read, and the
// presentation layer's freshness rule keys on it.
export function clampAgentUsage(
  input: z.infer<typeof deviceAgentUsageSchema>,
  now: Date
): DeviceAgentUsageMap {
  const agentIds = contract.codingAgent.values as readonly string[]
  const out: DeviceAgentUsageMap = {}
  for (const [agent, usage] of Object.entries(input)) {
    if (!agentIds.includes(agent) || !usage) continue
    if (Object.keys(out).length >= MAX_STATUS_AGENTS) break
    out[agent] = clampUsageEntry(usage, now)
  }
  return out
}

// One agent's usage read, the same bounds whether it rides the top-level
// `agent_usage` map or a profile entry (EXP-792).
function clampUsageEntry(
  usage: NonNullable<z.infer<typeof deviceAgentUsageSchema>[string]>,
  now: Date
): DeviceAgentUsage {
  const windows: DeviceUsageWindow[] = []
  for (const window of usage.windows ?? []) {
    if (!window) continue
    if (windows.length >= MAX_USAGE_WINDOWS) break
    const key =
      typeof window.key === `string` ? window.key.slice(0, MAX_USAGE_KEY) : ``
    const label =
      typeof window.label === `string`
        ? window.label.slice(0, MAX_USAGE_LABEL)
        : ``
    if (key.length === 0 || label.length === 0) continue
    const raw = typeof window.percent === `number` ? window.percent : 0
    const percent = Number.isFinite(raw)
      ? Math.min(100, Math.max(0, Math.round(raw)))
      : 0
    windows.push({
      key,
      label,
      percent,
      resetsAt: isoStampOrNull(window.resetsAt),
    })
  }
  return {
    fetchedAt: isoStampOrNull(usage.fetchedAt) ?? now.toISOString(),
    stale: usage.stale === true,
    windows,
  }
}

// Best-effort, fire-and-forget: persisted state is the durable path, the
// nudge only kills heartbeat-pickup latency for online devices.
export function nudgeDevice(ownerId: string, deviceId: string): void {
  const config = getSteerRelayConfig()
  if (!config) return
  void relayPostNudge(config, ownerId, deviceId).catch(() => {})
}

/** The caps a device may claim: {@link APP_SERVICE_CAP} is the server's word. */
const claimedCaps = (caps: readonly string[] | undefined) => (caps ?? []).filter((cap) => cap !== APP_SERVICE_CAP)

type MergeOutcome = { from: string; moved: DeviceMergePlan; leftOut: DeviceMergeLeftOut }

/** What follows a merge that is committed; `tell` its owner what stayed. */
async function afterMerge(db: Context[`db`], userId: string, into: string, { from, moved, leftOut }: MergeOutcome, tell = true): Promise<void> {
  // The Assistant's device is the voice device: the mirror follows it.
  await syncVoiceMirror(db, userId)
  // NEW-57: a share can make the voice agent's machine team-visible.
  if (moved.sharedTeamIds.length > 0) await stopMeetingUnlessPrivate(db, userId)
  console.info(
    `[devices.merge] ${from} -> ${into}: ${moved.sessions.length} sessions, ${moved.agents.length} agents, ${moved.mcpServers.length} MCP servers, ${moved.sharedTeamIds.length} shares; left out ${leftOut.sessions.length} sessions, ${leftOut.agents.length} agents, ${leftOut.sharedTeamIds.length} shares, ${leftOut.runnerTeamIds.length} CI teams`
  )
  if (tell && leftOut.runnerTeamIds.length + leftOut.sharedTeamIds.length > 0) {
    const [kept] = await db
      .select({ label: devices.label })
      .from(devices)
      .where(and(eq(devices.userId, userId), eq(devices.deviceId, into)))
      .limit(1)
    if (kept) {
      void notifyMergeLeftTeams({ what: `ci`, ownerId: userId, deviceLabel: kept.label, teamIds: leftOut.runnerTeamIds })
      void notifyMergeLeftTeams({ what: `share`, ownerId: userId, deviceLabel: kept.label, teamIds: leftOut.sharedTeamIds })
    }
  }
  nudgeDevice(userId, into)
}

/** #EXP-2956: {@link settleMergedInTx} after a share, which it never fails. */
async function settleMerged(db: Context[`db`], session: NonNullable<Context[`session`]>, into: string, added: string[]): Promise<void> {
  const userId = session.user.id
  try {
    // `merge` refuses an agent's key too.
    if (await isAgentApiKeySession(db, session)) return
    const settled = await db.transaction((tx) => settleMergedInTx(tx, userId, into, added, new Date()))
    if (settled) await afterMerge(db, userId, into, settled, false)
  } catch (err) {
    console.error(`[devices.merge] what ${into} was left failed:`, err)
  }
}

/** #EXP-2956: a service that isn't shared registers: were shares left on the
 *  app's former device, its owner hears it (once per team). Never carried
 *  here: whether the app brought a service from before the cap is unknown. */
async function tellLeftShares(db: Context[`db`], userId: string, into: string, label: string): Promise<void> {
  try {
    const former = await formerDevice(db, userId, into, { shared: true })
    if (!former || deviceRowIsOnline(former.lastSeenAt, new Date())) return
    if (!(await appStandsUnder(db, former.id))) await notifyMergeLeftTeams({ what: `share`, ownerId: userId, deviceLabel: label, teamIds: former.sharedTeamIds })
  } catch (err) {
    console.error(`[devices.merge] what ${into} was left failed:`, err)
  }
}

/** #EXP-2956: {@link followLookInTx} at a register, which it never fails. */
async function followLook(db: Context[`db`], userId: string, into: string, machineName: string): Promise<void> {
  try {
    const look = await db.transaction((tx) => followLookInTx(tx, userId, into, machineName, new Date()))
    if (look) console.info(`[devices.merge] ${look.from} -> ${into}: ${[look.label && `name`, look.icon && `icon`].filter(Boolean).join(` and `)} followed`)
  } catch (err) {
    console.error(`[devices.merge] the name of ${into} did not follow:`, err)
  }
}

/** EXP-862: command kinds whose queued row is a WISH, not an act — asking
 * twice asks for the same end state, so a duplicate reuses the pending row
 * instead of failing the mutation with "That command is already queued". */
const IDEMPOTENT_COMMAND_KINDS: ReadonlySet<string> = new Set([
  `agent_usage_refresh`,
  `agent_profile_remove`,
  // EXP-1137: signing a login out twice is one wish.
  `agent_profile_sign_out`,
  // "Update claude here" twice is one wish: the machine's updater is
  // idempotent, and a second click while the first is queued reuses it.
  `agent_update`,
  // EXP-1626: cancelling the same sign-in twice is one wish.
  `agent_login_cancel`,
])

/** EXP-862: whether the device's last heartbeat reported `profileId` as one of
 * `agent`'s logins. A removal is destructive on the machine, so its target has
 * to be a row the requester could actually see. */
function deviceReportsProfile(
  accounts: DeviceAgentAccounts | null,
  agent: string,
  profileId: string
): boolean {
  return (accounts?.[agent]?.profiles ?? []).some(
    (profile) => profile.id === profileId
  )
}

/**
 * The ONE owner→device enqueue (EXP-481): one pending command per (device,
 * kind, payload) — a double-click must not queue the same prune twice — then
 * the insert and the relay nudge. `createCommand` surfaces a duplicate as
 * CONFLICT; `requestUpdate({endSessions})` reuses the pending row instead
 * (FEED-36: a second "Update now" click is the same wish, not an error).
 */
export async function queueDeviceCommand(
  db: Pick<Context[`db`], `select` | `insert`>,
  args: {
    deviceRowId: string
    userId: string
    deviceId: string
    kind: string
    payload: Record<string, string | number | boolean>
    onDuplicate: `conflict` | `reuse`
    /** false = inside a transaction: the caller nudges once it is committed. */
    nudge?: boolean
  }
): Promise<{ id: string }> {
  const [dup] = await db
    .select({ id: deviceCommands.id })
    .from(deviceCommands)
    .where(
      and(
        eq(deviceCommands.deviceRowId, args.deviceRowId),
        eq(deviceCommands.kind, args.kind),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload} = ${JSON.stringify(args.payload)}::jsonb`
      )
    )
    .limit(1)
  if (dup) {
    if (args.onDuplicate === `reuse`) return { id: dup.id }
    throw new TRPCError({
      code: `CONFLICT`,
      message: `That command is already queued`,
    })
  }

  const [command] = await db
    .insert(deviceCommands)
    .values({
      deviceRowId: args.deviceRowId,
      userId: args.userId,
      kind: args.kind,
      payload: args.payload,
    })
    .returning({ id: deviceCommands.id })
  if (args.nudge !== false) nudgeDevice(args.userId, args.deviceId)
  return { id: command.id }
}

/** #EXP-1628: the daemon cap that answers an Update click (`update_check`). */
export const UPDATE_CHECK_CAP = `update-check`
/** How long the click waits for that answer (a nudge + one release list). */
export const UPDATE_CHECK_WAIT_MS = 15_000
const UPDATE_CHECK_STEP_MS = 500
/** #FEED-363: how long a login removal or sign-out waits for the machine's
 *  answer (a nudge, then a local delete or the CLI's own sign-out). */
const ACCOUNT_COMMAND_WAIT_MS = 15_000
/** A device seen this recently is online enough to wait for. */
const UPDATE_CHECK_ONLINE_MS = 2 * 60_000

/** A queued command's terminal outcome, or null when it is still pending
 *  at the deadline. */
export async function awaitDeviceCommand(
  db: Context[`db`],
  commandId: string,
  timeoutMs: number,
  sleep: (ms: number) => Promise<void> = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
): Promise<{ status: string; result: string | null } | null> {
  const deadline = Date.now() + timeoutMs
  for (;;) {
    const [command] = await db
      .select({ status: deviceCommands.status, result: deviceCommands.result })
      .from(deviceCommands)
      .where(eq(deviceCommands.id, commandId))
      .limit(1)
    if (command && command.status !== `pending`) return command
    if (Date.now() + UPDATE_CHECK_STEP_MS > deadline) return null
    await sleep(UPDATE_CHECK_STEP_MS)
  }
}

// ISO-or-null of a nullable timestamp — the CAS stamp wire form (equality
// compare on the echoed string; never `>`, no clock-skew semantics).
function stampOf(value: Date | null): string | null {
  return value ? value.toISOString() : null
}

// #EXP-2302 (device-models.json STORAGE): a models report as written. Every
// `ui` item moves to the server-only `models_private`, the rest stays in the
// synced `models`; stored as split, never re-derived on read. Absent = the
// report did not change: both columns stay.
export function modelsColumns(report: DeviceModels | null | undefined) {
  if (!report) return {}
  return splitDeviceModels(report)
}

/** #EXP-2302: a device row as any list may hand out. `models_private` never
 *  leaves the server this way (the owner reads it through
 *  `devices.privateModels`), and a teammate's row carries no `ui` item. */
export function withoutPrivateModels<T extends { userId: string; models: DeviceModels | null; modelsPrivate?: unknown }>(
  row: T,
  viewerId: string
): T {
  const models =
    row.userId === viewerId || !row.models
      ? row.models
      : { ...row.models, items: (row.models.items ?? []).filter((item) => item.kind !== `ui`) }
  return { ...row, models, modelsPrivate: null }
}

/** #EXP-2302: a peer row's Download (device-models.json PRIVATE UI MODELS):
 *  both devices the caller's own, the target capable and without the model,
 *  the source still reporting it installed with a sha256 in its STORED
 *  `models_private`. The manifest comes from that stored copy, never from a
 *  hash a device sends; `startTransfer` then checks `file-transfer` + live
 *  installs on both and queues `file_send` / `file_receive` in model mode. */
export const PEER_MODEL_COPY = {
  downloadOnly: `Only a download pulls a model from another device.`,
  sameDevice: `The model is already on this device.`,
  notFound: `Device not found`,
  noCap: `Update the device to manage its models`,
  present: `The device already has this model.`,
  notOnSource: `The other device no longer has this model installed.`,
} as const

async function peerModelDownload(
  db: Context[`db`],
  userId: string,
  input: { deviceId: string; fromDeviceId: string; action: string; modelId: string }
) {
  if (input.action !== `download`) throw new TRPCError({ code: `BAD_REQUEST`, message: PEER_MODEL_COPY.downloadOnly })
  if (input.fromDeviceId === input.deviceId) throw new TRPCError({ code: `BAD_REQUEST`, message: PEER_MODEL_COPY.sameDevice })
  const rows = await db
    .select({ deviceId: devices.deviceId, caps: devices.caps, models: devices.models, modelsPrivate: devices.modelsPrivate })
    .from(devices)
    .where(and(eq(devices.userId, userId), inArray(devices.deviceId, [input.deviceId, input.fromDeviceId])))
  const target = rows.find((row) => row.deviceId === input.deviceId)
  const source = rows.find((row) => row.deviceId === input.fromDeviceId)
  if (!target || !source) throw new TRPCError({ code: `NOT_FOUND`, message: PEER_MODEL_COPY.notFound })
  if (!(target.caps ?? []).includes(DEVICE_MODELS_CAP)) {
    throw new TRPCError({ code: `PRECONDITION_FAILED`, message: PEER_MODEL_COPY.noCap })
  }
  // Absent on the target: a failed (or absent) row may pull again, anything
  // it holds or is already fetching may not.
  const held = [...(target.models?.items ?? []), ...(target.modelsPrivate?.items ?? [])].find(
    (item) => item.id === input.modelId
  )
  if (held && held.state !== `absent` && held.state !== `failed`) {
    throw new TRPCError({ code: `CONFLICT`, message: PEER_MODEL_COPY.present })
  }
  const item = (source.modelsPrivate?.items ?? []).find(
    (entry) => entry.id === input.modelId && entry.kind === `ui` && entry.state === `installed` && !!entry.sha256
  )
  if (!item?.sha256) throw new TRPCError({ code: `NOT_FOUND`, message: PEER_MODEL_COPY.notOnSource })
  const path = modelTransferPath(item.id)
  const transfer = await startTransfer(
    db,
    {
      userId,
      fromDeviceId: input.fromDeviceId,
      toDeviceId: input.deviceId,
      srcPath: path,
      destPath: path,
      model: { id: item.id, sha256: item.sha256, name: item.name, version: item.version, quant: item.quant, bytes: item.bytes },
    },
    nudgeDevice
  )
  return { transferId: transfer.transferId }
}

// EXP-639: the ONE "which device rows may this user see" read — their own
// registrations (any kind), plus the SERVER devices teammates shared with
// `teamId` (EXP-432). The team_members join drops ghost shares whose owner has
// since left the team: `shared_team_ids` survives membership changes, but an
// ex-member's box must neither list nor run. Owner names ride along for the
// shared rows only — own rows never render one.
export async function visibleDeviceRows(
  db: Context[`db`],
  userId: string,
  teamId?: string
): Promise<{
  rows: Array<typeof devices.$inferSelect>
  ownerNames: Map<string, { id: string; name: string }>
}> {
  // #EXP-2161: a member space is never listed as a device.
  // Through a space the member's own machines are none of its targets.
  const own = spaceOf(userId)
    ? []
    : await db.select().from(devices).where(and(eq(devices.userId, userId), isNull(devices.spaceHostId)))
  if (!teamId) return { rows: own.map((row) => withoutPrivateModels(row, userId)), ownerNames: new Map() }
  const shared = await db
    .select({ device: devices, ownerName: users.name })
    .from(devices)
    .innerJoin(users, eq(users.id, devices.userId))
    .innerJoin(
      teamMembers,
      and(
        eq(teamMembers.userId, devices.userId),
        eq(teamMembers.teamId, teamId)
      )
    )
    .where(
      and(
        arrayContains(devices.sharedTeamIds, [teamId]),
        ne(devices.userId, userId)
      )
    )
  return {
    rows: [...own, ...shared.map((row) => row.device)].map((row) => withoutPrivateModels(row, userId)),
    ownerNames: new Map(
      shared.map((row) => [
        row.device.userId,
        { id: row.device.userId, name: row.ownerName },
      ])
    ),
  }
}

/** FEED-33: the share set after a `devices.setShared` call — sorted + deduped
 * (the array is shape data, so a stable order keeps a no-op write a no-op).
 * `shared` moves ONE team in or out of the set; `teamId: null` with
 * `shared: false` clears it. */
export function nextSharedTeamIds(
  current: readonly string[],
  input: { teamId: string | null; shared: boolean }
): string[] {
  let next: string[]
  if (input.shared) {
    next = input.teamId ? [...current, input.teamId] : [...current]
  } else {
    next = input.teamId
      ? current.filter((teamId) => teamId !== input.teamId)
      : []
  }
  return [...new Set(next)].sort()
}

/** FEED-149: the CONFLICT of a share another account already holds. A team
 *  owner reads who holds it (they can drop that share, `devices.dropShare`);
 *  anyone else gets no name. */
async function shareConflict(
  tx: Pick<Context[`db`], `select`>,
  userId: string,
  teamId: string,
  holderId: string
): Promise<TRPCError> {
  const generic = `Another account already shares this machine with that team`
  const member = await getTeamMember(userId, teamId)
  if (member?.role !== `owner`) return new TRPCError({ code: `CONFLICT`, message: generic })
  const [holder] = await tx
    .select({ name: users.name, email: users.email })
    .from(users)
    .where(eq(users.id, holderId))
    .limit(1)
  const name = holder?.name || holder?.email
  return new TRPCError({
    code: `CONFLICT`,
    message: name ? `${name} already shares this machine with that team` : generic,
  })
}

/**
 * FEED-149/FEED-154: drop one row's share of its machine from a team for
 * another account (a team owner's `devices.dropShare`, an instance admin's
 * `admin.dropDeviceShare`; the caller checked the right). Its hosted runs
 * end with the reason, its first-sharer agents disarm, and the device owner
 * is notified.
 */
export async function dropDeviceShare(
  db: Context[`db`],
  input: { id: string; teamId: string; actorId: string }
): Promise<{ ok: true; txid: number }> {
  const spaces: EndedSpace[] = []
  const { txid, target, hosted } = await db.transaction(async (tx) => {
    const id = await generateTxId(tx)
    const [target] = await tx
      .select({ id: devices.id, userId: devices.userId, deviceId: devices.deviceId, label: devices.label })
      .from(devices)
      .where(and(eq(devices.id, input.id), arrayContains(devices.sharedTeamIds, [input.teamId])))
      .limit(1)
    if (!target) {
      throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
    }
    await lockDeviceShares(tx, target.deviceId)
    const hosted = await withdrawShareInTx(tx, target, [input.teamId], spaces)
    return { txid: id, target, hosted }
  })
  await finishEndedSpaces(spaces)
  const ended = await endHostedSessions(hostedIds(hosted), {
    actorId: input.actorId,
    deviceLabel: target.label,
    cause: `dropped`,
  })
  await notifyDeviceShareRemoved({
    ownerId: target.userId,
    actorId: input.actorId,
    teamId: input.teamId,
    deviceLabel: target.label,
    endedCount: ended.length,
    cause: `dropped`,
  })
  return { ok: true, txid }
}

/** FEED-154: after the key holder's register committed, end the runs each
 *  squat hosted and tell its owner why their share went (`key`). FEED-159:
 *  an instance admin's key reset settles every withdrawn row the same way
 *  (`dropped`: the admin removed it). */
async function settleSquats(
  actorId: string,
  squats: readonly SquatRow[],
  ending: ReadonlyMap<string, HostedByTeam>,
  cause: `key` | `dropped` | `admin` = `key`
): Promise<void> {
  for (const squat of squats) {
    const hosted = ending.get(squat.id) ?? []
    const ended = await endHostedSessions(hostedIds(hosted), {
      actorId,
      deviceLabel: squat.label,
      cause: cause === `admin` ? `admin` : `dropped`,
    })
    for (const { teamId, ids } of hosted) {
      await notifyDeviceShareRemoved({
        ownerId: squat.userId,
        actorId,
        teamId,
        deviceLabel: squat.label,
        endedCount: ids.filter((id) => ended.includes(id)).length,
        cause,
      })
    }
  }
}

/**
 * FEED-154/FEED-159: an instance admin clears a machine id's pinned key (a
 * squat that pinned first, or a box whose key file was lost). Under the
 * machine's lock, like pinning: the pin goes, and so does every row's share
 * of the id, since no row holds a pinned key any more (`withdrawShareInTx`:
 * the runs those shares hosted for teammates end after commit, first-sharer
 * agents disarm, each row's owner is told). The next proven register of the
 * id's first-seen account pins again (`pinDeviceKeyInTx`); until then nobody
 * can share it. `pinTo` settles a dispute: that account (it must have a row
 * for the id) becomes the first-seen one, so only its proof pins.
 */
export async function clearDeviceKey(
  db: Context[`db`],
  input: { deviceId: string; actorId: string; pinTo?: string }
): Promise<{ ok: true; txid: number }> {
  const spaces: EndedSpace[] = []
  const { txid, withdrawn, ending } = await db.transaction(async (tx) => {
    const id = await generateTxId(tx)
    await lockDeviceShares(tx, input.deviceId)
    if (input.pinTo) {
      const [row] = await tx
        .select({ id: devices.id })
        .from(devices)
        .where(and(eq(devices.userId, input.pinTo), eq(devices.deviceId, input.deviceId)))
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `That account has not registered that machine` })
      }
      await tx
        .insert(deviceFirstSeen)
        .values({ deviceId: input.deviceId, userId: input.pinTo })
        .onConflictDoUpdate({ target: deviceFirstSeen.deviceId, set: { userId: input.pinTo, firstSeenAt: new Date() } })
    }
    const cleared = await tx
      .delete(deviceKeys)
      .where(eq(deviceKeys.deviceId, input.deviceId))
      .returning({ deviceId: deviceKeys.deviceId })
    if (cleared.length === 0 && !input.pinTo) {
      throw new TRPCError({ code: `NOT_FOUND`, message: `No key is pinned for that machine` })
    }
    const rows = await tx
      .select({
        id: devices.id,
        userId: devices.userId,
        deviceId: devices.deviceId,
        label: devices.label,
        sharedTeamIds: devices.sharedTeamIds,
      })
      .from(devices)
      .where(and(eq(devices.deviceId, input.deviceId), sql`cardinality(${devices.sharedTeamIds}) > 0`))
    const withdrawn: SquatRow[] = rows.map((row) => ({ ...row, sharedTeamIds: row.sharedTeamIds ?? [] }))
    const ending = new Map<string, HostedByTeam>()
    for (const row of withdrawn) {
      ending.set(row.id, await withdrawShareInTx(tx, row, row.sharedTeamIds, spaces))
    }
    return { txid: id, withdrawn, ending }
  })
  await finishEndedSpaces(spaces)
  // FEED-159: an instance admin is no teammate: the owners and the ended
  // runs read a neutral line, never the admin's name.
  await settleSquats(input.actorId, withdrawn, ending, `admin`)
  return { ok: true, txid }
}

/** #EXP-2161: one team in or out of a device's opt-in (sorted, distinct). */
async function writeAssistantTeam(tx: Pick<Context[`db`], `update`>, rowId: string, teamId: string, allowed: boolean): Promise<void> {
  await tx
    .update(devices)
    .set({
      assistantTeamIds: allowed
        ? sql`ARRAY(SELECT DISTINCT t FROM unnest(array_append(${devices.assistantTeamIds}, ${teamId}::uuid)) AS t ORDER BY 1)`
        : sql`array_remove(${devices.assistantTeamIds}, ${teamId}::uuid)`,
      updatedAt: new Date(),
    })
    .where(eq(devices.id, rowId))
}

/** #EXP-2231 (`hostCases`): the `sandbox_hosts` to store: each entry
 *  `validHost`-normalised (an invalid one = BAD_REQUEST `copy.hostInvalid`),
 *  deduplicated in input order, at most `maxHosts` (BAD_REQUEST). */
export function normalizedSandboxHosts(entries: readonly string[]): string[] {
  const hosts: string[] = []
  for (const entry of entries) {
    const host = validHost(entry)
    if (!host) throw new TRPCError({ code: `BAD_REQUEST`, message: DEVICE_SANDBOX_COPY.hostInvalid })
    if (!hosts.includes(host)) hosts.push(host)
  }
  if (hosts.length > SANDBOX_MAX_HOSTS) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `At most ${SANDBOX_MAX_HOSTS} allowed hosts` })
  }
  return hosts
}

/** #EXP-2231: the row `devices.setSandbox` changes, locked, and who asks:
 *  the caller's own row of the machine (its owner), else a sharing row of a
 *  team the caller is in (a team owner of one of those teams, else a
 *  member). A row the caller cannot see is NOT_FOUND. */
async function sandboxTarget(
  tx: Pick<Context[`db`], `select`>,
  userId: string,
  input: { deviceId: string; id?: string }
): Promise<{ id: string; caller: SandboxCaller }> {
  const rows = await tx
    .select({ id: devices.id, userId: devices.userId, sharedTeamIds: devices.sharedTeamIds })
    .from(devices)
    .where(
      and(
        eq(devices.deviceId, input.deviceId),
        isNull(devices.spaceHostId),
        ...(input.id ? [eq(devices.id, input.id)] : [])
      )
    )
    .for(`update`)
  const own = rows.find((row) => row.userId === userId)
  if (own) return { id: own.id, caller: `deviceOwner` }
  const teams = await getUserTeamIds(userId)
  const visible = rows.filter((row) => (row.sharedTeamIds ?? []).some((teamId) => teams.includes(teamId)))
  if (visible.length === 0) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
  const owned: string[] = []
  for (const row of visible) {
    for (const teamId of row.sharedTeamIds ?? []) {
      if (!teams.includes(teamId) || owned.includes(row.id)) continue
      if ((await getTeamMember(userId, teamId))?.role === `owner`) owned.push(row.id)
    }
  }
  if (owned.length > 1) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `Several accounts share this machine: pass the row's id` })
  }
  return owned.length === 1 ? { id: owned[0]!, caller: `teamOwner` } : { id: visible[0]!.id, caller: `member` }
}

/** #EXP-2161: a member space is no device of the lists: the device procedures
 *  that act on a machine by its id never name one, nor run through one. */
function assertNotSpace(deviceId: string): void {
  assertOutsideSpace()
  if (isSpaceDeviceId(deviceId)) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
}

export const devicesRouter = router({
  // Upsert on (user, deviceId): control-channel start (desktop) and daemon
  // start (CLI) both call this, refreshing kind/platform/agents/caps. The
  // `label` only SEEDS the row — a re-register must not stomp a user's
  // rename with the hostname default (explicit renames, incl. the daemon's
  // `--label`, go through `rename`).
  register: standingProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        label: z.string().min(1).max(255),
        // #EXP-2363: `cloud` only from a cloud device's guest (registerKind).
        kind: z.enum(deviceKindValues),
        platform: z.string().min(1).max(64).optional(),
        agents: agentsInput.optional(),
        caps: capsInput.optional(),
        // EXP-481: persisted since the shapes landed (the Rust clients sent
        // it all along; the old zod silently stripped it).
        unauthedAgents: agentsInput.optional(),
        // EXP-749: the subset of `agents` this build can drive over ACP.
        // ABSENT WRITES NULL on purpose — register is the sole writer, so a
        // register without it returns the row to "unknown" (every runnable
        // agent assumed ACP-ready) rather than keep a stale list.
        acpAgents: agentsInput.optional(),
        // EXP-481: the device's local defaults, applied ONLY as a first-ever
        // seed (row column NULL) — after that the server copy is
        // authoritative and the setLaunchDefaults CAS decides.
        launchDefaults: deviceLaunchDefaultsSchema.optional(),
        // EXP-484: the machine's per-agent sign-in status from its doctor
        // probe. ABSENT means the probe resolved no agent CLI at all (no
        // install, or a probe that failed open), never "signed out" — so it
        // leaves the column untouched on conflict rather than blanking a
        // good answer on one flaky pass.
        agentAccounts: deviceAgentAccountsSchema.optional(),
        version: z.string().min(1).max(32).optional(),
        // EXP-1196: the device's readiness report (devices.doctor), sent on
        // every register; it overwrites the stored one.
        doctor: deviceDoctorSchema,
        // #EXP-2248: the device's local models (devices.models,
        // device-models.json); absent = an older build: the column stays.
        models: deviceModelsSchema.nullish(),
        // EXP-1417: the first register of a fresh LAUNCH of the build (not
        // a heartbeat-miss recovery, a re-dial or an advertisement refresh).
        // Only a launch brings back a machine its owner removed.
        launch: z.boolean().optional(),
        // FEED-154: proof the caller holds the machine's ed25519 key (the
        // CLI daemon's `cli-device-key`): a signature of
        // `deviceKeyMessage(userId, deviceId, publicKey, signedAt)`. A
        // missing or failed proof still registers; the row then cannot
        // share.
        key: z
          .object({
            publicKey: z.string().max(64),
            signedAt: z.string().max(64),
            signature: z.string().max(128),
          })
          .optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const now = new Date()
      const userId = ctx.session.user.id
      // #EXP-2161: a space's key refreshes its own row, never creates one and
      // never its kind, label, icon or sharing; nobody else registers its id.
      if (ctx.space) {
        const accounts = input.agentAccounts ? clampAgentAccounts(input.agentAccounts) : null
        const [row] = await ctx.db
          .update(devices)
          .set({
            platform: input.platform ?? null,
            agents: clampAgentIds(input.agents),
            caps: claimedCaps(input.caps),
            unauthedAgents: clampAgentIds(input.unauthedAgents),
            acpAgents: input.acpAgents ? clampAgentIds(input.acpAgents) : null,
            ...(accounts ? { agentAccounts: accounts } : {}),
            doctor: clampDoctor(input.doctor),
            ...modelsColumns(input.models),
            version: input.version ?? null,
            updateRequestedAt: null,
            lastSeenAt: now,
            updatedAt: now,
          })
          .where(eq(devices.id, ctx.space.spaceId))
          .returning({ launchDefaults: devices.launchDefaults, launchDefaultsUpdatedAt: devices.launchDefaultsUpdatedAt })
        return {
          ok: !!row,
          removed: !row,
          keyAccepted: false,
          launchDefaults: row?.launchDefaults ?? null,
          launchDefaultsUpdatedAt: stampOf(row?.launchDefaultsUpdatedAt ?? null),
        }
      }
      if (isSpaceDeviceId(input.deviceId)) {
        throw new TRPCError({ code: `FORBIDDEN`, message: `This device id is a member space's` })
      }
      // #EXP-2363: the kind is the server's call. A session redeemed from a
      // cloud device's install token registers `cloud` whatever it claims;
      // nothing else may claim `cloud`.
      const cloudDeviceId = await cloudDeviceOfSession(ctx.db, userId, ctx.session.session?.id)
      const kind = registerKind(input.kind, cloudDeviceId)
      if (kind === null) throw new TRPCError({ code: `FORBIDDEN`, message: CLOUD_KIND_REFUSAL })
      const caps = claimedCaps(input.caps)
      const byApp = kind === `server` && parseClientVersionHeader(ctx.request.headers.get(CLIENT_VERSION_HEADER))?.platform === `desktop`
      // EXP-1417: Remove sticks. A removed machine's still-running build
      // re-registered it on the next heartbeat miss or re-dial; while the
      // removal stands only a fresh launch brings it back.
      // #EXP-2934: after a Remove only with a sign-in newer than it, and the
      // older one ends here.
      const signInId = ctx.session.session?.id
      const admission = await ctx.db.transaction(async (tx) => {
        await lockRemovals(tx, userId)
        await lockDeviceShares(tx, input.deviceId)
        return admitDeviceInTx(tx, { userId, deviceId: input.deviceId }, signInId, input.launch ?? false)
      })
      if (admission.ended) invalidateSessionCache()
      if (!admission.admitted) {
        return { ok: false, removed: true, keyAccepted: false, launchDefaults: null, launchDefaultsUpdatedAt: null }
      }
      const proof = input.key ? checkDeviceKeyProof({ userId, deviceId: input.deviceId, proof: input.key }, now) : null
      const publicKey = input.key && proof?.ok ? input.key.publicKey : null
      if (proof && !proof.ok) {
        // FEED-159: a stale/future `signedAt` logs how far the clock is off.
        console.warn(deviceKeyRejectionLog(input.deviceId, proof))
      }
      const accounts = input.agentAccounts ? clampAgentAccounts(input.agentAccounts) : null
      const settled = accounts ? await settleAgentSignOuts(ctx.db, userId, input.deviceId, accounts) : null
      // #FEED-304: each account's newest read, on every device of the owner.
      const shared = accounts
        ? await settleSharedUsage(ctx.db, userId, input.deviceId, { agentAccounts: accounts, agentUsage: null }, now)
        : null
      // #EXP-2956 ({@link APP_SERVICE_CAP}): given at the id's first register
      // ever, kept while only the app's program registers it.
      const [seen] = byApp
        ? await ctx.db.select({ id: deviceFirstSeen.deviceId }).from(deviceFirstSeen).where(eq(deviceFirstSeen.deviceId, input.deviceId)).limit(1)
        : []
      const withService = [...caps, APP_SERVICE_CAP]
      const [row] = await ctx.db
        .insert(devices)
        .values({
          userId: ctx.session.user.id,
          deviceId: input.deviceId,
          label: input.label,
          kind,
          platform: input.platform ?? null,
          agents: clampAgentIds(input.agents),
          caps: byApp && !seen ? withService : caps,
          unauthedAgents: clampAgentIds(input.unauthedAgents),
          acpAgents: input.acpAgents ? clampAgentIds(input.acpAgents) : null,
          launchDefaults: input.launchDefaults
            ? clampLaunchDefaults(input.launchDefaults)
            : null,
          launchDefaultsUpdatedAt: input.launchDefaults ? now : null,
          agentAccounts: shared?.agentAccounts ?? accounts,
          version: input.version ?? null,
          doctor: clampDoctor(input.doctor),
          ...modelsColumns(input.models),
          publicKey,
          lastSeenAt: now,
        })
        .onConflictDoUpdate({
          target: [devices.userId, devices.deviceId],
          set: {
            kind,
            platform: input.platform ?? null,
            agents: clampAgentIds(input.agents),
            caps: byApp
              ? sql`CASE WHEN ${devices.caps} @> ${JSON.stringify([APP_SERVICE_CAP])}::jsonb THEN ${JSON.stringify(withService)}::jsonb ELSE ${JSON.stringify(caps)}::jsonb END`
              : caps,
            unauthedAgents: clampAgentIds(input.unauthedAgents),
            acpAgents: input.acpAgents ? clampAgentIds(input.acpAgents) : null,
            // Seed-only-when-NULL: a re-register must never stomp
            // server-side edits (the device converges via heartbeat instead).
            ...(input.launchDefaults
              ? {
                  launchDefaults: sql`COALESCE(${devices.launchDefaults}, ${JSON.stringify(clampLaunchDefaults(input.launchDefaults))}::jsonb)`,
                  launchDefaultsUpdatedAt: sql`COALESCE(${devices.launchDefaultsUpdatedAt}, ${now.toISOString()}::timestamptz)`,
                }
              : {}),
            // Absent = the probe had nothing to say (see the input doc):
            // keep whatever the last reporting register wrote.
            ...(accounts ? { agentAccounts: shared?.agentAccounts ?? accounts } : {}),
            ...(shared?.agentUsage ? { agentUsage: shared.agentUsage } : {}),
            doctor: clampDoctor(input.doctor),
            ...modelsColumns(input.models),
            version: input.version ?? null,
            // FEED-154: the key THIS register proved; no proof = NULL, so a
            // stale proof never outlives the build that made it.
            publicKey,
            // Registering CONSUMES a pending Update click: the daemon
            // re-registers after acting on the request (whether or not a
            // newer build actually existed). `active_sessions` stays
            // heartbeat-owned — a doctor-driven re-register can fire while
            // sessions are live, and zeroing it here would lie (EXP-411).
            updateRequestedAt: null,
            lastSeenAt: now,
            updatedAt: now,
          },
        })
        .returning({
          id: devices.id,
          label: devices.label,
          icon: devices.icon,
          launchDefaults: devices.launchDefaults,
          launchDefaultsUpdatedAt: devices.launchDefaultsUpdatedAt,
          caps: devices.caps,
          sharedTeamIds: devices.sharedTeamIds,
          sandboxDecidedAt: devices.sandboxDecidedAt,
          signedOut: devices.signedOut,
        })
      if (row?.signedOut) await noteSignedInAgain(ctx.db, { userId, deviceId: input.deviceId }, ctx.session.session?.id)
      // #EXP-2363: the guest's row IS the cloud device's machine.
      if (cloudDeviceId && row) {
        await linkCloudDevice(ctx.db, cloudDeviceId, row.id)
        // #EXP-2372: signed in = the starter repository (or ready).
        await cloudDeviceRegistered(ctx.db, cloudDeviceId, { rowId: row.id, deviceId: input.deviceId }).catch(
          (err: unknown) => console.error(`[cloud] starter repository for ${cloudDeviceId} failed`, err)
        )
      }
      await notifySettled(userId, settled)
      // FEED-159: the first account to register the id is its owner for
      // pinning; Remove never clears it (deleting that ACCOUNT does: the FK
      // cascades, and the next account to register the id takes it).
      // FEED-165: during a rolling deploy, pods older than 0206 register
      // without this write; such an id gets its row on its first register
      // through a new pod (whichever account comes first). A short window;
      // 0213 recomputes every row that existed when it ran.
      await ctx.db
        .insert(deviceFirstSeen)
        .values({ deviceId: input.deviceId, userId })
        .onConflictDoNothing()
      // FEED-154: a proven key pins the machine (the first-seen account's)
      // and clears the shares other accounts hold of it without the key.
      let keyAccepted = false
      if (publicKey) {
        const spaces: EndedSpace[] = []
        const { pinned, squats, ending } = await ctx.db.transaction(async (tx) => {
          await lockDeviceShares(tx, input.deviceId)
          const pin = await pinDeviceKeyInTx(tx, { userId, deviceId: input.deviceId, publicKey })
          const ending = new Map<string, HostedByTeam>()
          for (const squat of pin.squats) {
            ending.set(squat.id, await withdrawShareInTx(tx, squat, squat.sharedTeamIds, spaces))
          }
          return { ...pin, ending }
        })
        keyAccepted = pinned
        await finishEndedSpaces(spaces)
        await settleSquats(userId, squats, ending)
      }
      // One the app brought gets them with the merge.
      if (kind === `server` && keyAccepted && caps.includes(DESKTOP_APP_CAP) && row && !row.sandboxDecidedAt && !row.sharedTeamIds?.length && !row.caps.includes(APP_SERVICE_CAP)) {
        await tellLeftShares(ctx.db, userId, input.deviceId, row.label)
      }
      // Its owner neither named it nor gave it an icon.
      if (kind === `server` && keyAccepted && caps.includes(DESKTOP_APP_CAP) && row?.caps.includes(APP_SERVICE_CAP) && row.label === input.label && !row.icon) {
        await followLook(ctx.db, userId, input.deviceId, input.label)
      }
      // Return the (post-seed) server copy so the device converges
      // immediately instead of waiting a heartbeat.
      return {
        ok: true,
        removed: false,
        keyAccepted,
        launchDefaults: row?.launchDefaults ?? null,
        launchDefaultsUpdatedAt: stampOf(row?.launchDefaultsUpdatedAt ?? null),
      }
    }),

  // Liveness bump. `ok: false` means the row is gone — the caller should
  // re-register, unless `removed: true` (EXP-1417: its owner removed it; a
  // register before the next launch is refused).
  // `updateRequested` piggybacks the web "Update" button to the daemon: it
  // checks for a new release, updates + restarts when one exists, and its
  // next register consumes the flag either way. While sessions are live the
  // daemon defers the update and reports the count back here
  // (`activeSessions`, EXP-411) so `list` can say "queued" instead of
  // letting the spinner run forever.
  // EXP-481: the heartbeat is also the device's WORK PULL — one round trip
  // carries pending commands and (when the device's converged stamp differs)
  // the authoritative launch defaults. A relay `check_in` nudge just means
  // "heartbeat now". Both fields are REQUIRED (EXP-485).
  // #EXP-2582 (eagent lanes.json WAKE ON GRANT): a machine's job queue
  // granted waiting sessions their lanes; each one's `lane` watch on that
  // class fires. Only the session's own host is heard (lane-grants.ts).
  laneGrants: authedProcedure
    .input(
      z.object({
        grants: z
          .array(z.object({ sessionId: z.string().uuid(), lane: z.enum(LANE_CLASSES) }))
          .max(50),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const woken = await reportLaneGrants(ctx.session.user.id, input.grants)
      return { woken }
    }),

  heartbeat: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        activeSessions: z.number().int().min(0).max(1000),
        // The launch-defaults stamp the device last converged to (null =
        // never).
        defaultsSyncedAt: z.string().datetime().nullable(),
        // EXP-484: the collector's latest read, sent only when it CHANGED
        // (the device compares against what it last shipped) — so absent
        // means UNCHANGED and leaves the columns alone; it can never mean
        // "cleared". `agent_usage_at` moves with `agent_usage` only, and is
        // deliberately not a convergence trigger for anything.
        agentAccounts: deviceAgentAccountsSchema.optional(),
        agentUsage: deviceAgentUsageSchema.optional(),
        // EXP-1196: the readiness report, sent when it changed; absent =
        // unchanged.
        doctor: deviceDoctorSchema.nullish(),
        // #EXP-2248: the models report, sent when it changed; absent =
        // unchanged.
        models: deviceModelsSchema.nullish(),
        // NEW-5: the session ids this host process runs right now. Present =
        // a busy session on this device missing from it has a dead process
        // (flagged `stuck`), a listed one is alive (FEED-145: never `stuck`
        // for a long turn); absent = no claim. FEED-146: a malformed entry
        // is dropped (`cleanLiveSessionIds`), never a failed beat.
        // FEED-148: each entry is capped at 128 characters again (the
        // relay's id bound): a longer one, like any non-string, is null
        // here and dropped below, never a failed beat.
        liveSessionIds: z.array(z.string().max(128).nullable().catch(null)).max(1000).optional(),
        // EXP-1374: each live session's latest engine activity (a tool
        // call, terminal output), its sign of life for the stuck rule. A
        // malformed entry is dropped, never a failed beat.
        sessionActivity: z
          .array(
            z
              .object({ sessionId: z.string().max(128), at: z.string().max(64) })
              .nullable()
              .catch(null)
          )
          .max(1000)
          .optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const now = new Date()
      let liveSessionIds: string[] | null = null
      if (input.liveSessionIds) {
        const clean = cleanLiveSessionIds(input.liveSessionIds)
        if (clean.dropped > 0) {
          console.warn(`[devices.heartbeat] dropped ${clean.dropped} invalid liveSessionIds from ${input.deviceId}`)
        }
        liveSessionIds = clean.ids
      }
      const accounts = input.agentAccounts ? clampAgentAccounts(input.agentAccounts) : null
      // #EXP-2161: a space reports the HOST's logins: no notice to its member,
      // and no other device's usage moves.
      const settled = accounts && !ctx.space
        ? await settleAgentSignOuts(ctx.db, ctx.session.user.id, input.deviceId, accounts)
        : null
      // #FEED-304: each account's newest read, on every device of the owner.
      const usage = input.agentUsage ? clampAgentUsage(input.agentUsage, now) : null
      const shared = ctx.space
        ? { agentAccounts: accounts, agentUsage: usage }
        : accounts || usage
          ? await settleSharedUsage(
              ctx.db,
              ctx.session.user.id,
              input.deviceId,
              { agentAccounts: accounts, agentUsage: usage },
              now
            )
          : null
      const updated = await ctx.db
        .update(devices)
        .set({
          lastSeenAt: now,
          updatedAt: now,
          activeSessions: input.activeSessions,
          // FEED-145: the listed sessions are vouched for (no `stuck` flag
          // for a long turn). FEED-146: sent every beat, so absent (the
          // device is past its cap) = NULL, never the last list standing.
          liveSessionIds,
          ...(shared?.agentAccounts ? { agentAccounts: shared.agentAccounts } : {}),
          ...(shared?.agentUsage ? { agentUsage: shared.agentUsage } : {}),
          // "When the device last reported": moved by its own report alone.
          ...(usage ? { agentUsageAt: now } : {}),
          ...(input.doctor ? { doctor: clampDoctor(input.doctor) } : {}),
          ...modelsColumns(input.models),
        })
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .returning({
          id: devices.id,
          updateRequestedAt: devices.updateRequestedAt,
          launchDefaults: devices.launchDefaults,
          launchDefaultsUpdatedAt: devices.launchDefaultsUpdatedAt,
          signedOut: devices.signedOut,
        })
      const row = updated[0]
      if (row?.signedOut) await noteSignedInAgain(ctx.db, { userId: ctx.session.user.id, deviceId: input.deviceId }, ctx.session.session?.id)
      if (row) await notifySettled(ctx.session.user.id, settled)
      if (!row) {
        // EXP-1417: removed by its owner: the device stops re-registering
        // until its next launch (only a launch register brings it back).
        const admission = await ctx.db.transaction(async (tx) => {
          await lockRemovals(tx, ctx.session.user.id)
          await lockDeviceShares(tx, input.deviceId)
          return admitDeviceInTx(tx, { userId: ctx.session.user.id, deviceId: input.deviceId }, ctx.session.session?.id, null)
        })
        if (admission.ended) invalidateSessionCache()
        return admission.admitted
          ? { ok: false, updateRequested: false }
          : { ok: false, updateRequested: false, removed: true }
      }
      // #EXP-2934: a machine that has been running since before the links.
      if (!ctx.space) {
        await noteDeviceSignIn(ctx.db, { userId: ctx.session.user.id, deviceId: input.deviceId }, ctx.session.session?.id)
      }

      // NEW-1: the device is back: its sessions the watchdog parked as
      // `device_offline` read live again (the device re-claims them).
      // NEW-5: a busy session the host no longer runs is a dead process.
      // FEED-147: every move is scoped to the sessions this sender hosts.
      const beating = { deviceId: input.deviceId, userId: ctx.session.user.id }
      await ctx.db.transaction(async (tx) => {
        // EXP-1374: a listed session survived the absence; an unlisted
        // mid-turn one waits for its device to continue it.
        await restoreDeviceSessionsInTx(tx, { ...beating, liveSessionIds }, now)
        if (input.sessionActivity) {
          const activity = input.sessionActivity.filter((entry) => entry !== null)
          await recordSessionActivityInTx(tx, { ...beating, activity }, now)
        }
        if (liveSessionIds) {
          await flagDeadSessionsInTx(tx, { ...beating, liveSessionIds }, now)
          // FEED-145: a listed session is alive: a `stuck` flag on it goes.
          await clearLiveStuckInTx(tx, { ...beating, liveSessionIds })
        }
      })

      const pending = await ctx.db
        .select({
          id: deviceCommands.id,
          kind: deviceCommands.kind,
          payload: deviceCommands.payload,
        })
        .from(deviceCommands)
        .where(
          and(
            eq(deviceCommands.deviceRowId, row.id),
            eq(deviceCommands.status, `pending`)
          )
        )
        .orderBy(asc(deviceCommands.createdAt))
        .limit(COMMANDS_PER_HEARTBEAT)

      const serverStamp = stampOf(row.launchDefaultsUpdatedAt)
      const wantsDefaults = input.defaultsSyncedAt !== serverStamp
      // NEW-67: the member's voice settings ride every beat (one small row);
      // the device speaks and listens only while it is the voice device.
      const voice = ctx.space ? undefined : await voiceSettingsOf(ctx.db, ctx.session.user.id)
      // #AOS-4: so do the member's models per job (model-jobs.json STORAGE):
      // null = no row yet, the device may send what it chose before.
      const modelJobs = ctx.space ? undefined : await storedModelJobs(ctx.db, ctx.session.user.id)
      return {
        ok: true,
        updateRequested: Boolean(row.updateRequestedAt),
        commands: pending,
        ...(voice ? { voice } : {}),
        ...(modelJobs !== undefined ? { modelJobs } : {}),
        ...(wantsDefaults
          ? {
              launchDefaults: row.launchDefaults,
              launchDefaultsUpdatedAt: serverStamp,
            }
          : {}),
      }
    }),

  // The web "Update" button (EXP-403): flag the device; its next heartbeat
  // picks the request up. Own-user only via the where clause. FEED-36: a
  // queued update waits for the machine's live sessions (the daemon ends
  // idle ones after 2h); `endSessions: true` additionally queues an
  // `update_now` command, which ends EVERY live session there and restarts
  // on the new version.
  // #EXP-2248: an owner's Models action on another client (device-models.json):
  // download / retry / remove / activate one model the device reported. The
  // device runs it, re-reports `models` and completes the row (failed + its
  // sentence on refusal). The device itself acts in-process, never here.
  modelCommand: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        action: z.enum([`download`, `retry`, `remove`, `activate`]),
        modelId: z.string().min(1).max(64),
        // #EXP-2302: a peer row's Download: pull the private `ui` model from
        // this other device of the caller's (a transfer in MODEL MODE).
        fromDeviceId: deviceIdInput.optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const userId = ctx.session.user.id
      if (input.fromDeviceId !== undefined) {
        assertNotSpace(input.fromDeviceId)
        return peerModelDownload(ctx.db, userId, { ...input, fromDeviceId: input.fromDeviceId })
      }
      const [row] = await ctx.db
        .select({
          id: devices.id,
          caps: devices.caps,
          models: devices.models,
          modelsPrivate: devices.modelsPrivate,
          launchDefaults: devices.launchDefaults,
        })
        .from(devices)
        .where(and(eq(devices.userId, userId), eq(devices.deviceId, input.deviceId)))
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }
      if (!(row.caps ?? []).includes(DEVICE_MODELS_CAP)) {
        throw new TRPCError({ code: `PRECONDITION_FAILED`, message: `Update the device to manage its models` })
      }
      // #EXP-2302: an imported `ui` model lives in `models_private`.
      const items = [...(row.models?.items ?? []), ...(row.modelsPrivate?.items ?? [])]
      if (!items.some((item) => item.id === input.modelId)) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `The device has no such model` })
      }
      // #EXP-2302: Make active on a `ui` row = pick it as the device's genUI
      // model (device-models.json THE UI RUNTIME: `active` = that pick). No
      // device command: the same save + convergence as the genUI picker
      // (clamped, the stored fallback kept, the stamp the device converges on).
      const uiItem = items.find((item) => item.id === input.modelId && item.kind === `ui`)
      if (input.action === `activate` && uiItem) {
        const installed = (row.modelsPrivate?.items ?? []).some(
          (item) => item.id === input.modelId && item.kind === `ui` && item.state === `installed`
        )
        if (!installed) {
          throw new TRPCError({ code: `PRECONDITION_FAILED`, message: `The model is not installed on the device` })
        }
        const stored = row.launchDefaults ?? {}
        const genui = clampGenuiSettings({
          genuiModel: `${GENUI_MODEL_LOCAL_PREFIX}${input.modelId}`,
          genuiFallback: stored.genuiFallback,
        })
        if (!genui.genuiModel) {
          throw new TRPCError({ code: `BAD_REQUEST`, message: `This model id cannot be the genUI model` })
        }
        const { genuiModel: _model, genuiFallback: _fallback, ...rest } = stored
        const next: DeviceLaunchDefaults = { ...rest, ...genui }
        const now = new Date()
        await ctx.db.transaction(async (tx) => {
          await generateTxId(tx)
          await tx
            .update(devices)
            .set({ launchDefaults: next, launchDefaultsUpdatedAt: now, updatedAt: now })
            .where(eq(devices.id, row.id))
        })
        nudgeDevice(userId, input.deviceId)
        return { commandId: null }
      }
      const command = await queueDeviceCommand(ctx.db, {
        deviceRowId: row.id,
        userId,
        deviceId: input.deviceId,
        kind: DEVICE_MODEL_COMMANDS[input.action],
        payload: { modelId: input.modelId },
        onDuplicate: `reuse`,
      })
      return { commandId: command.id }
    }),

  // #EXP-2302 (device-models.json STORAGE): the owner's private `ui` models,
  // the CALLER's own devices only (a teammate's never: `models_private` is
  // server-only and outside the devices shape). Owner clients merge each
  // device's items back into its report and build the peer rows from it.
  privateModels: authedProcedure.query(async ({ ctx }) => {
    const rows = await ctx.db
      .select({ deviceId: devices.deviceId, modelsPrivate: devices.modelsPrivate })
      .from(devices)
      .where(and(eq(devices.userId, ctx.session.user.id), isNull(devices.spaceHostId)))
    return {
      devices: rows
        .filter((row) => (row.modelsPrivate?.items ?? []).length > 0)
        .map((row) => ({ deviceId: row.deviceId, items: row.modelsPrivate?.items ?? [] })),
    }
  }),

  // #AOS-2: the caller's own computers, for arcOS's join screen (which
  // logins and computers Exponential already has). Own rows only; no
  // tokens, no other key material, no team data.
  mine: authedProcedure.query(async ({ ctx }) => {
    const rows = await ctx.db
      .select({
        deviceId: devices.deviceId,
        label: devices.label,
        kind: devices.kind,
        publicKey: devices.publicKey,
        agentAccounts: devices.agentAccounts,
      })
      .from(devices)
      .where(and(eq(devices.userId, ctx.session.user.id), isNull(devices.spaceHostId)))
      .orderBy(asc(devices.label))
    return rows.map((row) => ({
      deviceId: row.deviceId,
      label: row.label,
      kind: row.kind,
      publicKey: row.publicKey ?? null,
      agentAccounts: row.agentAccounts ?? {},
    }))
  }),

  requestUpdate: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        endSessions: z.boolean().default(false),
      })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const ownRow = and(
        eq(devices.userId, ctx.session.user.id),
        eq(devices.deviceId, input.deviceId)
      )
      // #FEED-186: every click answers. An unknown row and a device that
      // already runs the latest known build fail (the clients' error toast)
      // instead of flagging a request the daemon could only drop silently.
      const [row] = await ctx.db
        .select({
          id: devices.id,
          kind: devices.kind,
          version: devices.version,
          caps: devices.caps,
          lastSeenAt: devices.lastSeenAt,
        })
        .from(devices)
        .where(ownRow)
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }
      const latest = latestVersionOf(row.kind)
      if (row.version && latest && !versionBelow(row.version, latest)) {
        throw new TRPCError({
          code: `PRECONDITION_FAILED`,
          message: `Already up to date: ${row.version} is the latest`,
        })
      }
      const now = new Date()
      const updated = await ctx.db
        .update(devices)
        .set({ updateRequestedAt: now, updatedAt: now })
        .where(ownRow)
        .returning({ id: devices.id })
      if (updated.length === 0) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }
      if (input.endSessions) {
        await queueDeviceCommand(ctx.db, {
          deviceRowId: row.id,
          userId: ctx.session.user.id,
          deviceId: input.deviceId,
          kind: `update_now`,
          payload: {},
          onDuplicate: `reuse`,
        })
      }
      // #EXP-1628: a daemon that can say so answers the click itself. Its
      // `update_check` resolves the newest installable build; "nothing to
      // install" (no published build for this machine, already newest, a
      // failed check) comes back as the clients' existing error toast and
      // the flag is withdrawn, instead of a spinner that silently stops.
      // An older daemon, an offline one or no answer in time = the flag
      // alone, as before.
      const online =
        row.lastSeenAt != null && now.getTime() - row.lastSeenAt.getTime() < UPDATE_CHECK_ONLINE_MS
      if (online && (row.caps ?? []).includes(UPDATE_CHECK_CAP)) {
        const command = await queueDeviceCommand(ctx.db, {
          deviceRowId: row.id,
          userId: ctx.session.user.id,
          deviceId: input.deviceId,
          kind: `update_check`,
          payload: {},
          onDuplicate: `reuse`,
        })
        const outcome = await awaitDeviceCommand(ctx.db, command.id, UPDATE_CHECK_WAIT_MS)
        if (outcome?.status === `failed`) {
          await ctx.db
            .update(devices)
            .set({ updateRequestedAt: null, updatedAt: new Date() })
            .where(and(ownRow, eq(devices.updateRequestedAt, now)))
          throw new TRPCError({
            code: `PRECONDITION_FAILED`,
            message: outcome.result || `This machine found no update to install`,
          })
        }
      }
      return { ok: true }
    }),

  // EXP-481: edit a device's server-authoritative launch defaults. Owner-only
  // by construction (own-row where clause). Two caller classes:
  //  - UI edits (web/mobile/IDE settings) OMIT `expectedUpdatedAt` —
  //    unconditional last-write-wins between humans, offline device included
  //    (it converges on its next heartbeat).
  //  - DEVICE pushes (local settings.json edits) ALWAYS send
  //    `expectedUpdatedAt` (the stamp they last converged to; null = "server
  //    has none") — a stale stamp gets `conflict: true` plus the current
  //    server copy to adopt. Server wins offline-concurrent races,
  //    deterministically.
  setLaunchDefaults: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        launchDefaults: deviceLaunchDefaultsSchema,
        expectedUpdatedAt: z.string().datetime().nullable().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const [row] = await ctx.db
        .select({
          id: devices.id,
          caps: devices.caps,
          launchDefaults: devices.launchDefaults,
          launchDefaultsUpdatedAt: devices.launchDefaultsUpdatedAt,
        })
        .from(devices)
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }
      const serverStamp = stampOf(row.launchDefaultsUpdatedAt)
      if (
        input.expectedUpdatedAt !== undefined &&
        (input.expectedUpdatedAt ?? null) !== serverStamp
      ) {
        return {
          ok: false as const,
          conflict: true as const,
          launchDefaults: row.launchDefaults,
          launchDefaultsUpdatedAt: serverStamp,
          txid: null,
        }
      }
      const clamped = clampLaunchDefaults(input.launchDefaults)
      // EXP-1158: `defaultAgent` = the LAST USED agent, written only by the
      // device. Clients stop sending it, so a save that omits it keeps the
      // stored one — a whole-object UI save can never revert it.
      const storedAgent = row.launchDefaults?.defaultAgent
      if (
        !clamped.defaultAgent &&
        storedAgent &&
        (contract.codingAgent.values as readonly string[]).includes(storedAgent)
      ) {
        clamped.defaultAgent = storedAgent
      }
      // NEW-59 / #FEED-161: the work screen carries forward too: a save
      // WITHOUT the key (a client that predates it) keeps the stored display, an explicit
      // null clears it to Auto.
      const storedDisplay = row.launchDefaults?.computerUseDisplayId
      if (
        input.launchDefaults.computerUseDisplayId === undefined &&
        typeof storedDisplay === `string` &&
        storedDisplay.length > 0
      ) {
        clamped.computerUseDisplayId = storedDisplay
      }
      const now = new Date()
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        await tx
          .update(devices)
          .set({
            launchDefaults: clamped,
            launchDefaultsUpdatedAt: now,
            updatedAt: now,
          })
          .where(eq(devices.id, row.id))
        // #EXP-1899: a build without the gate lets a session's row win over
        // its switch, so switching off clears its live sessions.
        if (clamped.computerUse === false && !(row.caps ?? []).includes(COMPUTER_USE_SWITCH_CAP)) {
          await dropComputerUseOnDevice(tx, input.deviceId)
        }
        return id
      })
      nudgeDevice(ctx.session.user.id, input.deviceId)
      return {
        ok: true as const,
        launchDefaults: clamped,
        launchDefaultsUpdatedAt: now.toISOString(),
        txid,
      }
    }),

  // EXP-481: the device reports its FULL current worktree inventory;
  // diff-upserted so unchanged rows produce NO Electric op (a device may
  // re-report every heartbeat and stay sync-quiet at steady state).
  reportWorktrees: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        worktrees: z
          .array(
            z.object({
              repoFullName: z.string().min(1).max(255),
              branch: z.string().min(1).max(255),
              issueIdentifier: z.string().min(1).max(64).optional(),
              agents: agentsInput.optional(),
              // Unknown future vocabulary degrades to `unknown`, never a
              // failed report.
              dirty: z
                .enum([`clean`, `untracked`, `tracked`, `unknown`])
                .catch(`unknown`),
              busy: z.boolean(),
            })
          )
          .max(256),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const [row] = await ctx.db
        .select({ id: devices.id })
        .from(devices)
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }

      // Dedupe by (repo, branch) then sort — deterministic upsert/lock order.
      // The key separator is a NUL, written as an ESCAPE: a literal control
      // byte in the source makes the whole file binary to grep/diff.
      const byKey = new Map<string, (typeof input.worktrees)[number]>()
      for (const wt of input.worktrees) {
        byKey.set(`${wt.repoFullName}\u0000${wt.branch}`, wt)
      }
      const reported = [...byKey.entries()]
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([, wt]) => wt)

      const now = new Date()
      await ctx.db.transaction(async (tx) => {
        for (const wt of reported) {
          // EXP-849: the same ALWAYS-CLAMP contract as `register`'s agent
          // lists — a worktree reported by a machine below the version floor
          // must not park a RETIRED id in the synced row (the clients have no
          // name or icon for one). Absent stays NULL; a list that clamps
          // empty stays an empty list, like `clampAgentIds` everywhere else.
          const agents = wt.agents ? clampAgentIds(wt.agents) : null
          await tx
            .insert(deviceWorktrees)
            .values({
              deviceRowId: row.id,
              // user_id/shared_team_ids are trigger-populated; the schema
              // marks user_id NOT NULL so satisfy the type with the caller
              // (the BEFORE INSERT trigger overwrites from the devices row).
              userId: ctx.session.user.id,
              repoFullName: wt.repoFullName,
              branch: wt.branch,
              issueIdentifier: wt.issueIdentifier ?? null,
              agents,
              dirty: wt.dirty,
              busy: wt.busy,
              reportedAt: now,
            })
            .onConflictDoUpdate({
              target: [
                deviceWorktrees.deviceRowId,
                deviceWorktrees.repoFullName,
                deviceWorktrees.branch,
              ],
              set: {
                issueIdentifier: wt.issueIdentifier ?? null,
                agents,
                dirty: wt.dirty,
                busy: wt.busy,
                reportedAt: now,
              },
              // The change guard: an identical re-report must not touch the
              // row (no Electric op, no reported_at churn).
              setWhere: sql`${deviceWorktrees.issueIdentifier} IS DISTINCT FROM ${wt.issueIdentifier ?? null} OR ${deviceWorktrees.agents} IS DISTINCT FROM ${agents === null ? null : JSON.stringify(agents)}::jsonb OR ${deviceWorktrees.dirty} IS DISTINCT FROM ${wt.dirty} OR ${deviceWorktrees.busy} IS DISTINCT FROM ${wt.busy}`,
            })
        }
        if (reported.length === 0) {
          await tx
            .delete(deviceWorktrees)
            .where(eq(deviceWorktrees.deviceRowId, row.id))
        } else {
          await tx
            .delete(deviceWorktrees)
            .where(
              and(
                eq(deviceWorktrees.deviceRowId, row.id),
                sql`(${deviceWorktrees.repoFullName}, ${deviceWorktrees.branch}) NOT IN (${sql.join(
                  reported.map((wt) => sql`(${wt.repoFullName}, ${wt.branch})`),
                  sql`, `
                )})`
              )
            )
        }
      })
      return { ok: true }
    }),

  // EXP-481: queue owner→device work. The device picks it up on its next
  // heartbeat (nudged immediately when online); an offline device runs it on
  // return — deliberately durable. EXP-484 adds `agent_login`: the device
  // drives the agent CLI's own login flow and completes the row EARLY with
  // the sign-in URL, which the requester polls for via `getCommand`. EXP-765
  // adds `agent_login_code`: claude's link hands the browser an authorization
  // code the CLI on the machine is still waiting for, and this is how the
  // requester hands it back — the device types it into that login PTY.
  // EXP-747 C4 adds `agent_usage_refresh`: force one profile's usage
  // collection past the shared TTL (never past the rate-limit floor).
  // FEED-36 adds `update_now` (payload {}): end every live session on the
  // machine and restart on the queued update.
  // `agent_update` (payload {agent}): run that agent CLI's own self-updater
  // on the machine (`claude update` / `codex update`); the completion names
  // the version move (no cap: the release min-version gate covers it).
  createCommand: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        kind: z.enum([
          `agent_login`,
          `agent_login_code`,
          `agent_usage_refresh`,
          // EXP-862: delete THIS machine's copy of an agent login (its
          // profile dir and its index row). The ACCOUNT is untouched: the
          // device never runs `codex logout` (that revokes the account
          // server-wide), it only forgets the credential it holds.
          `agent_profile_remove`,
          // EXP-1137: sign ONE login out on the machine and keep its row —
          // claude's own `auth logout` inside that profile's config dir, or
          // codex's credential file deleted (never `codex logout`).
          `agent_profile_sign_out`,
          `update_now`,
          `agent_update`,
          // EXP-1626: the requester closed its sign-in dialog before the
          // login landed — the machine stops that run (payload {agent,
          // loginCommandId}); a still-pending login row is failed here.
          `agent_login_cancel`,
        ]),
        // EXP-484 `agent_login` inputs (ignored by the other kinds): which
        // agent CLI to sign in, and whether to sign the current account out
        // first (Switch account).
        agent: z.enum(codingAgentValues).optional(),
        switch: z.boolean().optional(),
        // EXP-765 `agent_login_code`: the code the browser showed. Trimmed;
        // the cap is generous because it is opaque to us, and one line
        // because it is typed into a PTY as one line.
        code: z.string().trim().min(1).max(AGENT_LOGIN_CODE_MAX).optional(),
        // EXP-747 C4 `agent_usage_refresh`: which profile to re-read. On
        // `agent_login` it names the INTENDED profile (Sign in on a row) and
        // only feeds the device's duplicate check — the login lands on the
        // profile whose email it signed in as; absent = Add account.
        profileId: z.string().min(1).max(64).optional(),
        // EXP-1533 `agent_login`: mint a one-year `claude setup-token` login
        // instead of a browser login (claude only). EXP-1626: current
        // clients send it only WITH a `profileId` (Persist login on an
        // existing login). #EXP-2464: a long-lived Add (no profileId) still
        // queues, and the machine refuses it (`LONG_LIVED_NEEDS_PROFILE`).
        // (An older client's `name` is stripped by the parse.)
        longLived: z.boolean().optional(),
        // EXP-1626 `agent_login_cancel`: the `agent_login` row to stop.
        loginCommandId: z.string().uuid().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const [row] = await ctx.db
        .select({
          id: devices.id,
          // EXP-862: `agent_profile_remove` is destructive on the device, so
          // its target must be a login the machine actually reported.
          agentAccounts: devices.agentAccounts,
          kind: devices.kind,
          // #FEED-363: an online machine's answer to a login removal or
          // sign-out is waited for (`awaitDeviceCommand`).
          lastSeenAt: devices.lastSeenAt,
        })
        .from(devices)
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }

      let payload: Record<string, string> = {}
      if (input.kind === `agent_login`) {
        if (!input.agent) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_login needs an agent`,
          })
        }
        if (input.longLived === true && input.agent !== `claude`) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: AGENT_LONG_LIVED_CLAUDE_ONLY,
          })
        }
        payload = {
          agent: input.agent,
          switch: input.switch === true ? `true` : `false`,
          ...(input.profileId ? { profileId: input.profileId } : {}),
          ...(input.longLived === true ? { longLived: `true` } : {}),
        }
      }

      // #EXP-2372 (cloud-device.json `accountLogin`): a sign-in on the
      // owner's suspended cloud device wakes it (refusals as a send's); the
      // command waits in the device queue until the guest is back.
      if (input.kind === `agent_login` && row.kind === `cloud`) {
        const { wakeCloudDeviceForSend } = await import(`@/lib/cloud/wake`)
        await wakeCloudDeviceForSend(ctx.session.user.id, input.deviceId, new Date(), false)
      }

      // EXP-1626: stop a sign-in the requester walked away from. A row the
      // machine never picked up is failed here (so it never starts); the
      // command itself reaches a machine that already runs it.
      if (input.kind === `agent_login_cancel`) {
        if (!input.agent || !input.loginCommandId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_login_cancel needs an agent and a loginCommandId`,
          })
        }
        await ctx.db
          .update(deviceCommands)
          .set({
            status: `failed`,
            result: AGENT_LOGIN_CANCELLED,
            completedAt: new Date(),
          })
          .where(
            and(
              eq(deviceCommands.id, input.loginCommandId),
              eq(deviceCommands.userId, ctx.session.user.id),
              eq(deviceCommands.kind, `agent_login`),
              eq(deviceCommands.status, `pending`)
            )
          )
        payload = { agent: input.agent, loginCommandId: input.loginCommandId }
      }

      if (input.kind === `agent_login_code`) {
        if (!input.agent || !input.code) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_login_code needs an agent and a code`,
          })
        }
        // The device types this verbatim into a waiting PTY, so ANY control
        // byte is refused, not just newlines: `\x03`/`\x1b[A` would kill or
        // confuse the login while the command still reports CODE_ENTERED, and
        // a NUL additionally breaks the jsonb dedupe query below.
        if (/[\x00-\x1f\x7f]/.test(input.code)) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `The code must be a single line of printable characters`,
          })
        }
        payload = { agent: input.agent, code: input.code }
      }

      // EXP-862: "Remove account" — the machine deletes its own copy of that
      // login. Gate: a login the machine actually reported.
      if (input.kind === `agent_profile_remove`) {
        if (!input.agent || !input.profileId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_profile_remove needs an agent and a profileId`,
          })
        }
        if (
          !deviceReportsProfile(row.agentAccounts, input.agent, input.profileId)
        ) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `That account is no longer reported by the device`,
          })
        }
        payload = { agent: input.agent, profileId: input.profileId }
      }

      // EXP-1137: "Sign out" — the machine signs ONE login out and keeps its
      // row (it stays listed for a later sign-in). Gate: a login the machine
      // actually reported.
      if (input.kind === `agent_profile_sign_out`) {
        if (!input.agent || !input.profileId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_profile_sign_out needs an agent and a profileId`,
          })
        }
        if (
          !deviceReportsProfile(row.agentAccounts, input.agent, input.profileId)
        ) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `That account is no longer reported by the device`,
          })
        }
        payload = { agent: input.agent, profileId: input.profileId }
      }

      if (input.kind === `agent_usage_refresh`) {
        if (!input.agent || !input.profileId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_usage_refresh needs an agent and a profileId`,
          })
        }
        payload = { agent: input.agent, profileId: input.profileId }
      }

      if (input.kind === `agent_update`) {
        if (!input.agent) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `agent_update needs an agent`,
          })
        }
        payload = { agent: input.agent }
      }

      const command = await queueDeviceCommand(ctx.db, {
        deviceRowId: row.id,
        userId: ctx.session.user.id,
        deviceId: input.deviceId,
        kind: input.kind,
        payload,
        // EXP-862: a second click on an IDEMPOTENT command is the same wish,
        // not an error — the queued row is reused instead of surfacing "That
        // command is already queued" as a failed mutation. A sign-in and a code
        // hand-off keep the CONFLICT: those are acts,
        // and a repeat says something the requester needs to hear.
        onDuplicate: IDEMPOTENT_COMMAND_KINDS.has(input.kind)
          ? `reuse`
          : `conflict`,
      })

      // #FEED-363: a login removal or sign-out the machine REFUSES (a live
      // session still on that login, a directory it could not delete) used
      // to read as "will remove this login" and then nothing. An online
      // machine answers within seconds (the queue nudges it): its refusal
      // comes back as the clients' error toast, in the machine's own words.
      // An offline machine, or no answer in time = queued, as before.
      if (
        (input.kind === `agent_profile_remove` ||
          input.kind === `agent_profile_sign_out`) &&
        row.lastSeenAt != null &&
        Date.now() - row.lastSeenAt.getTime() < UPDATE_CHECK_ONLINE_MS
      ) {
        const outcome = await awaitDeviceCommand(
          ctx.db,
          command.id,
          ACCOUNT_COMMAND_WAIT_MS
        )
        if (outcome?.status === `failed`) {
          throw new TRPCError({
            code: `PRECONDITION_FAILED`,
            message: outcome.result || `The device refused the change`,
          })
        }
      }
      return command
    }),

  // #FEED-295: a file or directory copied between two of the caller's own
  // machines over eNet (lib/device-transfers.ts). No prompt: both machines
  // are the caller's; they refuse unsafe paths themselves.
  startTransfer: authedProcedure
    .input(
      z.object({
        fromDeviceId: deviceIdInput,
        toDeviceId: deviceIdInput,
        srcPath: z.string().min(1).max(TRANSFER_PATH_MAX),
        destPath: z.string().min(1).max(TRANSFER_PATH_MAX),
        sessionId: z.string().uuid().nullish(),
        teamId: z.string().uuid().nullish(),
      })
    )
    .mutation(({ ctx, input }) => {
      // A member space's key never moves its owner's files.
      assertOutsideSpace()
      return startTransfer(ctx.db, { userId: ctx.session.user.id, ...input }, nudgeDevice)
    }),

  transfer: authedProcedure
    .input(z.object({ transferId: z.string().uuid() }))
    .query(async ({ ctx, input }) => transferView(await getTransfer(ctx.db, ctx.session.user.id, input.transferId))),

  transfers: authedProcedure
    .input(z.object({ limit: z.number().int().min(1).max(50).default(20) }))
    .query(async ({ ctx, input }) => (await listTransfers(ctx.db, ctx.session.user.id, input.limit)).map(transferView)),

  cancelTransfer: authedProcedure
    .input(z.object({ transferId: z.string().uuid() }))
    .mutation(({ ctx, input }) => cancelTransfer(ctx.db, ctx.session.user.id, input.transferId)),

  // The machines' progress and outcome (the destination's counters; either
  // side's failure). Answers the transfer's status: an ended one stops them.
  reportTransfer: authedProcedure
    .input(
      z.object({
        transferId: z.string().uuid(),
        role: z.enum([`send`, `receive`]),
        status: z.enum([`running`, `done`, `failed`]),
        files: z.number().int().min(0).optional(),
        filesDone: z.number().int().min(0).optional(),
        bytes: z.number().int().min(0).optional(),
        bytesDone: z.number().int().min(0).optional(),
        skipped: z.array(z.string().max(4096)).max(10_000).optional(),
        error: z.string().max(4000).optional(),
      })
    )
    .mutation(({ ctx, input }) => reportTransfer(ctx.db, ctx.session.user.id, input)),

  // EXP-481: the device reports a command's outcome. Only pending rows
  // transition; a duplicate complete (heartbeat redelivery races the first
  // completion) is tolerated with ok:false rather than an error.
  completeCommand: authedProcedure
    .input(
      z.object({
        commandId: z.string().uuid(),
        ok: z.boolean(),
        // #EXP-1616: an `ecode_job` answers JSON (a PR's file list).
        message: z.string().max(256_000).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const updated = await ctx.db
        .update(deviceCommands)
        .set({
          status: input.ok ? `done` : `failed`,
          result: input.message ?? null,
          completedAt: new Date(),
        })
        .where(
          and(
            eq(deviceCommands.id, input.commandId),
            eq(deviceCommands.userId, ctx.session.user.id),
            eq(deviceCommands.status, `pending`)
          )
        )
        .returning({
          id: deviceCommands.id,
          deviceRowId: deviceCommands.deviceRowId,
          kind: deviceCommands.kind,
          status: deviceCommands.status,
          result: deviceCommands.result,
          payload: deviceCommands.payload,
          createdAt: deviceCommands.createdAt,
        })
      // #EXP-2176: a mirror or import job's outcome is the repository's sync status.
      const [done] = updated
      // #EXP-2372: the guest's starter clone, done or failed, ends the create.
      if (done?.kind === `repo_clone`) {
        await cloudDeviceCloned(ctx.db, input.commandId, input.ok, input.message ?? null).catch((err: unknown) =>
          console.error(`[cloud] recording the starter clone failed`, err)
        )
      }
      // #EXP-2512: a runner that declined its job says why the job waits.
      if (done?.kind === `ci_job`) {
        const { recordJobDecline } = await import(`@/lib/ci/runs`)
        await recordJobDecline({
          deviceRowId: done.deviceRowId,
          payload: (done.payload ?? {}) as Record<string, unknown>,
          ok: input.ok,
          message: input.message ?? null,
        }).catch((err: unknown) => console.error(`[ci] recording a runner's decline failed`, err))
      }
      if (done?.kind === `ecode_job`) {
        const { recordSyncOutcome } = await import(`@/lib/ecode/sync`)
        await recordSyncOutcome({ ...done, payload: (done.payload ?? {}) as Record<string, unknown> }).catch((err: unknown) =>
          console.error(`[ecode] recording the sync outcome failed`, err)
        )
      }
      return { ok: updated.length > 0 }
    }),

  // EXP-481: the issuing UI's poll target while a command is in flight (the
  // material outcome additionally arrives via the device_worktrees shape when
  // the device re-reports).
  getCommand: authedProcedure
    .input(z.object({ commandId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const [command] = await ctx.db
        .select({
          id: deviceCommands.id,
          kind: deviceCommands.kind,
          payload: deviceCommands.payload,
          status: deviceCommands.status,
          result: deviceCommands.result,
          completedAt: deviceCommands.completedAt,
          createdAt: deviceCommands.createdAt,
        })
        .from(deviceCommands)
        .where(
          and(
            eq(deviceCommands.id, input.commandId),
            eq(deviceCommands.userId, ctx.session.user.id)
          )
        )
        .limit(1)
      if (!command) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Command not found` })
      }
      return command
    }),

  // EXP-481: recent command history for the device-settings view — keeps the
  // UI honest about failed prunes.
  listCommands: authedProcedure
    .input(
      z.object({
        deviceId: deviceIdInput,
        limit: z.number().int().min(1).max(50).default(20),
      })
    )
    .query(async ({ ctx, input }) => {
      const [row] = await ctx.db
        .select({ id: devices.id })
        .from(devices)
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .limit(1)
      if (!row) return { commands: [] }
      const commands = await ctx.db
        .select({
          id: deviceCommands.id,
          kind: deviceCommands.kind,
          payload: deviceCommands.payload,
          status: deviceCommands.status,
          result: deviceCommands.result,
          completedAt: deviceCommands.completedAt,
          createdAt: deviceCommands.createdAt,
        })
        .from(deviceCommands)
        .where(eq(deviceCommands.deviceRowId, row.id))
        .orderBy(desc(deviceCommands.createdAt))
        .limit(input.limit)
      return { commands }
    }),

  // EXP-485: the informational CLIENT_LATEST_VERSION_* hint on its own, so a
  // client wanting the "update available" nudge no longer pays for the whole
  // registry (the devices shape delivers the rows). Same {desktop, cli}
  // shape as `list`'s envelope field, so every client reuses its decoder.
  latestVersions: authedProcedure.query(
    (): { desktop: string | null; cli: string | null } => {
      const payload = versionPayload() as Record<
        string,
        { latest: string | null }
      >
      return {
        desktop: payload.desktop?.latest ?? null,
        cli: payload.cli?.latest ?? null,
      }
    }
  ),

  // EXP-432: share/unshare one of the caller's SERVER devices with teams
  // they belong to. Sharing is the consent that lets teammates remote-start
  // on the box — the resulting sessions run under the owner's daemon but
  // belong to the requesting teammate (coding-sessions
  // `resolveStartAttribution`). FEED-33: the share is a SET of teams and
  // `shared` moves ONE team in or out of it — what every client's per-team
  // switch sends. `{teamId: null, shared: false}` clears the whole set.
  setShared: standingProcedure
    .input(
      z
        .object({
          deviceId: deviceIdInput,
          teamId: z.string().uuid().nullable(),
          shared: z.boolean(),
        })
        .refine((v) => v.shared === false || v.teamId !== null, {
          message: `teamId is required to add a share`,
        })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const [row] = await ctx.db
        .select({
          id: devices.id,
          kind: devices.kind,
          label: devices.label,
          sharedTeamIds: devices.sharedTeamIds,
          publicKey: devices.publicKey,
          // #EXP-2231: the first share decides the sandbox (`afterShare`).
          sandbox: devices.sandbox,
          sandboxDecidedAt: devices.sandboxDecidedAt,
          // FEED-154: the key pinned for this machine id (any account's).
          pinnedKey: deviceKeys.publicKey,
        })
        .from(devices)
        .leftJoin(deviceKeys, eq(deviceKeys.deviceId, devices.deviceId))
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }
      // #EXP-2305 (Danny 2026-12-02): a desktop app shares like a server
      // daemon; teammates' sessions on it run in the sandbox (#EXP-2231).
      const current = row.sharedTeamIds ?? []
      const next = nextSharedTeamIds(current, input)
      const added = next.filter((teamId) => !current.includes(teamId))
      const revoked = current.filter((teamId) => !next.includes(teamId))
      for (const teamId of added) {
        await assertTeamMember(ctx.session.user.id, teamId)
      }
      // FEED-154: proof of possession. A share needs this row's last
      // register to have proven the machine's PINNED key: an account that
      // only read the box's id from a team-visible session lacks the
      // private key, so it can never share the box (or block its owner's
      // share with CONFLICT). Withdrawing needs no proof.
      const refusal = added.length > 0 ? shareKeyRefusal(row) : null
      if (refusal) {
        throw new TRPCError({ code: `PRECONDITION_FAILED`, message: refusal })
      }
      // EXP-530 follow-up / EXP-1291: an agent a REVOKED team's owner put
      // on this device keeps firing its triggers on the device owner's
      // credentials once the share is withdrawn (there is no server
      // scheduler — the device self-selects agents off Electric), and agent
      // settings are owner-only, so the machine's owner cannot stop it.
      // Withdrawing the share disarms those agents in the same transaction
      // as the column write. Skipped when the device owner is an OWNER of
      // that team: then the agents are plausibly their own, and they keep
      // the settings to undo it.
      const disarm: string[] = []
      for (const teamId of revoked) {
        const member = await getTeamMember(ctx.session.user.id, teamId)
        if (member?.role !== `owner`) disarm.push(teamId)
      }
      const { txid, ending, spaces } = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        // FEED-148: a machine id is unique per account only, so anyone can
        // register a box's id. One sharing row per (machine, team): a
        // second account's share into a team the box is already shared
        // with is refused (it would compete for the host of teammates'
        // starts), and only the row that IS the host disarms the team's
        // agents on revoke (a decoy's unshare pauses nothing).
        // FEED-149: refused whatever the rows' ages. Age proves nothing (the
        // box owner's Remove re-registers it YOUNGER than a teammate's squat
        // of its id), so no share ever displaces another: a team owner
        // settles a contest with `dropShare`.
        await lockDeviceShares(tx, input.deviceId)
        // Everything above was read before the lock; a merge or another share
        // in between would be overwritten.
        const [held] = await tx.select({ sharedTeamIds: devices.sharedTeamIds }).from(devices).where(eq(devices.id, row.id)).limit(1).for(`update`)
        if (JSON.stringify(held?.sharedTeamIds ?? []) !== JSON.stringify(current)) {
          throw new TRPCError({ code: `CONFLICT`, message: `This device's teams just changed. Try again.` })
        }
        const self = { userId: ctx.session.user.id, deviceId: input.deviceId }
        const [holder] = await otherShareRows(tx, self, added)
        if (holder) {
          const teamId = added.find((entry) => holder.sharedTeamIds?.includes(entry))!
          throw await shareConflict(tx, ctx.session.user.id, teamId, holder.userId)
        }
        // EXP-445: withdrawing a share ends the runs it was the consent for
        // (else a teammate's agent keeps working on this machine with no
        // client able to reach it). FEED-149: the set is read HERE, under
        // the machine's lock and before the write, so another account's
        // share cannot change who hosts them in between; it ends after
        // commit. Device-scoped (EXP-560): the owner's other same-team
        // shares keep theirs.
        const ending: string[] = []
        for (const teamId of revoked) {
          ending.push(...(await foreignHostedSessionIds(tx, ctx.session.user.id, teamId, [input.deviceId])))
        }
        const pause = await firstSharerTeams(tx, { id: row.id, deviceId: input.deviceId }, disarm)
        // #EXP-2231 (device-sandbox.json `firstShareCases`): the first share
        // turns the sandbox on and stamps it; a later one leaves it be.
        const decided = row.sandboxDecidedAt !== null
        const sandbox = afterShare({ decided, sandbox: row.sandbox, adds: added.length > 0 })
        const now = new Date()
        await tx
          .update(devices)
          .set({
            sharedTeamIds: next,
            ...(sandbox.decided && !decided ? { sandbox: sandbox.sandbox, sandboxDecidedAt: now } : {}),
            updatedAt: now,
          })
          .where(eq(devices.id, row.id))
        // #EXP-1951: its installs no longer read the revoked teams' trees
        // as the device: their wraps go, the trees are due for rotation.
        await dropReaderKeysInTx(tx, { deviceRowIds: [row.id] }, revoked)
        // #EXP-2161: the opt-in went with the share (trigger): the spaces
        // that live on it end.
        const spaces = revoked.length > 0 ? await endInvalidSpacesInTx(tx, spacesOnHosts([row.id]), `unshared`) : []
        if (pause.length > 0) {
          await pauseDeviceAgents(tx, pause, input.deviceId)
        }
        return { txid: id, ending, spaces }
      })
      await finishEndedSpaces(spaces)
      await endHostedSessions(ending, { actorId: ctx.session.user.id, deviceLabel: row.label, cause: `unshared` })
      // NEW-57: a share can make the voice agent's machine team-visible.
      if (added.length > 0) {
        await stopMeetingUnlessPrivate(ctx.db, ctx.session.user.id)
        // #EXP-2956: what a merge left for want of this share.
        await settleMerged(ctx.db, ctx.session, input.deviceId, added)
      }
      return { ok: true, txid }
    }),

  // FEED-149: a team OWNER drops one member's share of a machine from the
  // team: a duplicate row left from before FEED-148, a squat (the only way to
  // settle a contested share), or a box the
  // team should not run on. Same consequences as the member's own unshare:
  // the runs it hosted for teammates end and, when it was the machine's
  // first sharer, the team's agents on it are disarmed.
  dropShare: authedProcedure
    .input(z.object({ id: z.string().uuid(), teamId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      assertOutsideSpace()
      await assertTeamOwner(ctx.session.user.id, input.teamId)
      return dropDeviceShare(ctx.db, { ...input, actorId: ctx.session.user.id })
    }),

  // #EXP-2161 (member-space.json, THE OPT-IN): the device's OWNER lets the
  // members of one team it is shared with run their Assistant here.
  setAssistantTeam: authedProcedure
    .input(z.object({ deviceId: deviceIdInput, teamId: z.string().uuid(), allowed: z.boolean() }))
    .mutation(async ({ ctx, input }) => {
      assertOutsideSpace()
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `An agent's key cannot change who runs on a device`)
      const userId = ctx.session.user.id
      if (input.allowed) await assertTeamMember(userId, input.teamId)
      const spaces: EndedSpace[] = []
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        await lockDeviceShares(tx, input.deviceId)
        const [row] = await tx
          .select({ id: devices.id, kind: devices.kind, sharedTeamIds: devices.sharedTeamIds, doctor: devices.doctor })
          .from(devices)
          .where(and(eq(devices.userId, userId), eq(devices.deviceId, input.deviceId), isNull(devices.spaceHostId)))
          .limit(1)
          .for(`update`)
        if (!row) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
        const item = row.doctor?.items.find((entry) => entry.key === MEMBER_SPACE.doctorKey)
        const may = mayOptIn({
          caller: `deviceOwner`,
          allowed: input.allowed,
          kind: row.kind,
          shared: (row.sharedTeamIds ?? []).includes(input.teamId),
          doctor: item?.state ?? null,
        })
        if (!may) {
          throw new TRPCError({ code: `PRECONDITION_FAILED`, message: item?.detail || `This device cannot run members' Assistants` })
        }
        await writeAssistantTeam(tx, row.id, input.teamId, input.allowed)
        if (!input.allowed) spaces.push(...(await endInvalidSpacesInTx(tx, spacesOnHosts([row.id]), `optedOut`)))
        return id
      })
      await finishEndedSpaces(spaces)
      return { ok: true, txid }
    }),

  // #EXP-2161: an OWNER of that team switches it off on a device they do not own.
  dropAssistantTeam: authedProcedure
    .input(z.object({ id: z.string().uuid(), teamId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      assertOutsideSpace()
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `An agent's key cannot change who runs on a device`)
      await assertTeamOwner(ctx.session.user.id, input.teamId)
      const spaces: EndedSpace[] = []
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        const [found] = await tx
          .select({ deviceId: devices.deviceId })
          .from(devices)
          .where(and(eq(devices.id, input.id), arrayContains(devices.sharedTeamIds, [input.teamId])))
          .limit(1)
        if (!found) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
        await lockDeviceShares(tx, found.deviceId)
        await writeAssistantTeam(tx, input.id, input.teamId, false)
        spaces.push(...(await endInvalidSpacesInTx(tx, spacesOnHosts([input.id]), `optedOut`)))
        return id
      })
      await finishEndedSpaces(spaces)
      return { ok: true, txid }
    }),

  // #EXP-2231 (device-sandbox.json `toggleCases`): THE sandbox of a device.
  // Input `{deviceId, sandbox, id?}`: the device's OWNER names their machine
  // by `deviceId` (their row) and turns it on or off; an OWNER of a team the
  // device is shared with may only turn it ON, addressing another account's
  // row by `deviceId` (the machine's one sharing row for their team) or,
  // like `dropShare`, by its row `id` when several accounts' rows share that
  // machine with teams they own. Anyone else: NOT_FOUND (not visible) or
  // FORBIDDEN (a member); never an agent's key. Stamps `sandbox_decided_at`.
  setSandbox: authedProcedure
    .input(z.object({ deviceId: deviceIdInput, sandbox: z.boolean(), id: z.string().uuid().optional() }))
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `An agent's key cannot change a device's sandbox`)
      const userId = ctx.session.user.id
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        const row = await sandboxTarget(tx, userId, input)
        if (!mayToggleSandbox(row.caller, input.sandbox)) {
          throw new TRPCError({ code: `FORBIDDEN`, message: `Only the device's owner can change its sandbox` })
        }
        const now = new Date()
        await tx
          .update(devices)
          .set({ sandbox: input.sandbox, sandboxDecidedAt: now, updatedAt: now })
          .where(eq(devices.id, row.id))
        return id
      })
      return { ok: true, txid }
    }),

  // #EXP-2231 (`hostCases`): the owner's allowlist of LAN `host:port`
  // entries the sandbox may reach. Input `{deviceId, hosts}`; the owner only.
  // Each entry passes `validHost` (else BAD_REQUEST `copy.hostInvalid`),
  // stored normalised and deduplicated in input order, at most `maxHosts`.
  setSandboxHosts: authedProcedure
    .input(z.object({ deviceId: deviceIdInput, hosts: z.array(z.string().max(300)).max(256) }))
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `An agent's key cannot change a device's sandbox`)
      const hosts = normalizedSandboxHosts(input.hosts)
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        const updated = await tx
          .update(devices)
          .set({ sandboxHosts: hosts, updatedAt: new Date() })
          .where(and(eq(devices.userId, ctx.session.user.id), eq(devices.deviceId, input.deviceId), isNull(devices.spaceHostId)))
          .returning({ id: devices.id })
        if (updated.length === 0) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
        return id
      })
      return { ok: true, txid }
    }),

  rename: authedProcedure
    .input(
      z.object({ deviceId: deviceIdInput, label: z.string().min(1).max(255) })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        await tx
          .update(devices)
          .set({ label: input.label, updatedAt: new Date() })
          .where(
            and(
              eq(devices.userId, ctx.session.user.id),
              eq(devices.deviceId, input.deviceId)
            )
          )
        // #EXP-2161: the spaces it hosts read as it.
        await tx
          .update(devices)
          .set({ label: input.label, updatedAt: new Date() })
          .where(
            sql`${devices.spaceHostId} IN (SELECT h.id FROM devices h WHERE h.user_id = ${ctx.session.user.id} AND h.device_id = ${input.deviceId})`
          )
        return id
      })
      return { ok: true, txid }
    }),

  // EXP-924: the owner-picked display icon, from the device set (contract
  // `deviceIcon`). NULL resets to the kind default every client derives.
  setIcon: authedProcedure
    .input(
      z.object({ deviceId: deviceIdInput, icon: deviceIconSchema.nullable() })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        await tx
          .update(devices)
          .set({ icon: input.icon, updatedAt: new Date() })
          .where(
            and(
              eq(devices.userId, ctx.session.user.id),
              eq(devices.deviceId, input.deviceId)
            )
          )
        return id
      })
      return { ok: true, txid }
    }),

  // EXP-622: mark one of the caller's OWN machines as their default — the
  // row every device picker prefills once several machines are candidates
  // (start coding, action runs, the automations "Runs on" binding). At most
  // one true row per user: setting one clears the rest in the same
  // transaction, so no client ever has to break a tie. A teammate's shared
  // server can never be the caller's default (the flag lives on the row and
  // belongs to its owner) — which is also why every client reads it only on
  // rows whose `user_id` is theirs.
  setDefault: authedProcedure
    .input(z.object({ deviceId: deviceIdInput, isDefault: z.boolean() }))
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.deviceId)
      const [row] = await ctx.db
        .select({ id: devices.id })
        .from(devices)
        .where(
          and(
            eq(devices.userId, ctx.session.user.id),
            eq(devices.deviceId, input.deviceId)
          )
        )
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      }
      const txid = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        const now = new Date()
        if (input.isDefault) {
          // Already-false rows stay untouched — no needless Electric op
          // (the setShared idiom).
          await tx
            .update(devices)
            .set({ isDefault: false, updatedAt: now })
            .where(
              and(
                eq(devices.userId, ctx.session.user.id),
                ne(devices.id, row.id),
                eq(devices.isDefault, true)
              )
            )
        }
        await tx
          .update(devices)
          .set({ isDefault: input.isDefault, updatedAt: now })
          .where(eq(devices.id, row.id))
        return id
      })
      return { ok: true, txid }
    }),

  // #EXP-2919: one computer = one device: moves what the desktop app's own
  // device held onto its computer's service (`lib/device-merge.ts`: the
  // proof, what moves, what is left out). Never deletes `from`; a repeat
  // changes nothing. `dryRun` only names what would move.
  merge: standingProcedure
    .input(
      z
        .object({
          from: deviceIdInput,
          into: deviceIdInput,
          signedAt: z.string().max(64),
          machine: z.object({ publicKey: z.string().max(64), signature: z.string().max(128) }),
          install: z.object({ endpointId: z.string().max(64), signature: z.string().max(128) }),
          dryRun: z.boolean().optional(),
        })
        .refine((v) => v.from !== v.into, { message: `A device does not merge into itself` })
    )
    .mutation(async ({ ctx, input }) => {
      assertNotSpace(input.from)
      assertNotSpace(input.into)
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `Agent keys cannot merge devices`)
      const userId = ctx.session.user.id
      const now = new Date()
      assertMergeSigned(userId, input, now)
      const result = await ctx.db.transaction(async (tx) => {
        const merged = await mergeDevicesInTx(tx, userId, input, now)
        // #EXP-2934: the caller is the app, a viewer from now on: its sign-in
        // ends with the computer, and stays when the app removes the leftover.
        if (merged.status === `merged`) {
          await noteMergedSignInInTx(tx, userId, [input.from, input.into], ctx.session.session?.id)
        }
        return merged
      })
      if (result.status !== `merged`) return result
      await afterMerge(ctx.db, userId, input.into, { from: input.from, ...result })
      return result
    }),

  /** What the Remove confirm adds (prompts.json `remove-device`): the other
   *  listed devices this Remove signs out, in words; null = none. */
  removeSignsOut: authedProcedure
    .input(z.object({ deviceId: deviceIdInput }))
    .query(async ({ ctx, input }): Promise<{ devices: string | null }> => {
      const userId = ctx.session.user.id
      assertOutsideSpace()
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `An agent's key cannot remove a device`)
      const [row] = await ctx.db
        .select({ label: devices.label, spaceHostId: devices.spaceHostId, lastSeenAt: devices.lastSeenAt })
        .from(devices)
        .where(and(eq(devices.userId, userId), eq(devices.deviceId, input.deviceId)))
        .limit(1)
      if (!row || row.spaceHostId) return { devices: null }
      const labels = await alsoSignedOut(ctx.db, { userId, deviceId: input.deviceId, lastSeenAt: row.lastSeenAt }, ctx.session.session?.id ?? null)
      return { devices: signedOutText(row.label, labels) }
    }),

  // Drops the registry row; worktrees + queued commands go with it (FK
  // cascade). FEED-155: Remove is an UNSHARE first: the runs the row
  // hosted for teammates end (read under the machine's lock, before the
  // delete, ended after commit) and the teams' agents on it disarm (the
  // setShared rule: not for a team the owner owns). Else a teammate who
  // registered the box's id and shared it before the owner re-shared would
  // inherit the still-live runs and agents. EXP-1417: the removal is
  // recorded, so the machine's still-running build no longer re-creates the
  // row on its next heartbeat miss or re-dial. #EXP-2934: its sign-ins and
  // the keys they made end too, so it comes back only after a new sign-in
  // there (lib/auth/device-sign-ins.ts). An unknown device is NOT_FOUND, never a
  // silent success.
  remove: authedProcedure
    .input(z.object({ deviceId: deviceIdInput }))
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      assertOutsideSpace()
      await assertNotAgentApiKeySession(ctx.db, ctx.session, `An agent's key cannot remove a device`)
      const { txid, ending, label, spaces } = await ctx.db.transaction(async (tx) => {
        const id = await generateTxId(tx)
        await lockRemovals(tx, userId)
        await lockDeviceShares(tx, input.deviceId)
        // FEED-159: the shares (and so which teams disarm) are read HERE,
        // locked, never from a probe before the transaction: a team shared
        // in between would keep its agents armed on a removed machine.
        const [row] = await tx
          .select({ id: devices.id, label: devices.label, sharedTeamIds: devices.sharedTeamIds, spaceHostId: devices.spaceHostId, lastSeenAt: devices.lastSeenAt })
          .from(devices)
          .where(and(eq(devices.userId, userId), eq(devices.deviceId, input.deviceId)))
          .limit(1)
          .for(`update`)
        if (!row) {
          throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
        }
        // #EXP-2161: an older client lists a space as a device: its member's
        // Remove ends it. A host's takes its spaces along.
        if (row.spaceHostId) {
          return { txid: id, ending: [] as string[], label: row.label, spaces: await endSpacesInTx(tx, [row.id], `picked`) }
        }
        const spaces = await endSpacesInTx(tx, await spaceIdsOf(tx, spacesOnHosts([row.id])), `deviceRemoved`)
        const shared = row.sharedTeamIds ?? []
        const disarmable: string[] = []
        for (const teamId of shared) {
          const member = await getTeamMember(userId, teamId)
          if (member?.role !== `owner`) disarmable.push(teamId)
        }
        const ending: string[] = []
        for (const teamId of shared) {
          ending.push(...(await foreignHostedSessionIds(tx, userId, teamId, [input.deviceId])))
        }
        const pause = await firstSharerTeams(
          tx,
          { id: row.id, deviceId: input.deviceId },
          disarmable
        )
        if (pause.length > 0) {
          await pauseDeviceAgents(tx, pause, input.deviceId)
        }
        // #EXP-1951: the trees its installs read as the device (the row's
        // delete unbinds them), flagged once the row is gone.
        const read = await rootsHeldBy(tx, { deviceRowIds: [row.id] })
        // #EXP-2934: its sign-ins, keys and installs end with it.
        await cutOffDeviceInTx(tx, { userId, deviceId: input.deviceId, rowId: row.id, lastSeenAt: row.lastSeenAt }, ctx.session.session?.id ?? null)
        await tx.delete(devices).where(eq(devices.id, row.id))
        await dropNonReaderKeysInTx(tx, read)
        await tx
          .insert(deviceRemovals)
          .values({ userId, deviceId: input.deviceId, removedAt: new Date(), signInRequired: true, lastSeenAt: row.lastSeenAt })
          .onConflictDoUpdate({
            target: [deviceRemovals.userId, deviceRemovals.deviceId],
            set: { removedAt: new Date(), signInRequired: true, lastSeenAt: row.lastSeenAt },
          })
        // #NEW-71: `voice_device_id` has no FK; a removed voice device reads
        // as None (`clearOnNone`), so a re-registration never listens again
        // (S-3: a bound push-to-talk key stays bound).
        await tx
          .update(userVoiceSettings)
          // NEW-57: and stops a running meeting.
          .set({
            voiceDeviceId: null,
            wakeWord: false,
            meetingStartedAt: null,
            updatedAt: new Date(),
          })
          .where(
            and(
              eq(userVoiceSettings.userId, userId),
              eq(userVoiceSettings.voiceDeviceId, input.deviceId)
            )
          )
        return { txid: id, ending, label: row.label, spaces }
      })
      // The ended sign-ins and keys stop resolving in this process at once.
      invalidateSessionCache()
      await finishEndedSpaces(spaces)
      await endHostedSessions(ending, { actorId: userId, deviceLabel: label, cause: `removed` })
      // After the kills, which go down its socket. The others redial.
      void relayDisconnect(userId)
      return { ok: true, txid }
    }),

  // GHSA-q84f-53jg-9ppm: who is asking on /auth/device, read SERVER-side
  // from the `device_codes` row (never from the URL). Only a code the
  // caller's own session claimed (GET /api/auth/device binds `user_id`),
  // still pending and unexpired; the client's name comes from the
  // allow-list, null for an id outside it (the page refuses to approve).
  pendingLogin: authedProcedure
    .input(z.object({ userCode: z.string().min(1).max(32) }))
    .query(async ({ ctx, input }) => {
      const [row] = await ctx.db
        .select({
          userCode: deviceCodes.userCode,
          clientId: deviceCodes.clientId,
          status: deviceCodes.status,
          expiresAt: deviceCodes.expiresAt,
        })
        .from(deviceCodes)
        .where(
          and(
            eq(deviceCodes.userCode, input.userCode.replace(/-/g, ``)),
            eq(deviceCodes.userId, ctx.session.user.id)
          )
        )
        .limit(1)
      if (!row || row.status !== `pending` || row.expiresAt < new Date()) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Device code not found` })
      }
      return { clientName: deviceClientName(row.clientId) }
    }),

  // EXP-1111: a one-time `expi_` token for the Add device dialog's install
  // one-liner (EXP_INSTALL_TOKEN). The new daemon redeems it ONCE at the
  // anonymous POST /api/cli/install-token/redeem for a session token of the
  // caller — no device-code round trip. 15-minute TTL; only the sha256 is
  // stored (lib/auth/cli-install-token.ts).
  createInstallToken: standingProcedure.mutation(async ({ ctx }) => {
    assertOutsideSpace()
    await assertSignedIn(ctx.db, ctx.session, `devices.createInstallToken`)
    const userId = ctx.session.user.id
    const limit = installTokenMintLimiter.tryTake(userId)
    if (!limit.ok) {
      throw new TRPCError({
        code: `TOO_MANY_REQUESTS`,
        message: `Too many install commands. Try again in ${limit.retryAfterSeconds}s.`,
      })
    }
    const { token, expiresAt } = await ctx.db.transaction(async (tx) => {
      if (!(await holdSignInInTx(tx, userId, ctx.session.session.id))) throw new TRPCError({ code: `UNAUTHORIZED` })
      return createInstallToken(tx, userId, await wayOfSignIn(tx, ctx.session.session.id))
    })
    logSignInEvent({ kind: `install-token-created`, userId, bySessionId: ctx.session.session?.id ?? null })
    return { token, expiresAt: expiresAt.toISOString() }
  }),
})

/** #FEED-186: the CLIENT_LATEST_VERSION_* the device's kind updates to
 *  (a server and a cloud device run the CLI, a desktop the desktop app). */
function latestVersionOf(kind: string | null | undefined): string | null {
  const payload = versionPayload() as Record<string, { latest: string | null } | undefined>
  return (kind === `server` || kind === `cloud` ? payload.cli?.latest : payload.desktop?.latest) ?? null
}

/** `have` compares below `want`; unparsable on either side = below (never refuse without evidence). */
function versionBelow(have: string, want: string): boolean {
  const a = parseVersionTuple(have)
  const b = parseVersionTuple(want)
  if (!a || !b) return true
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i]! < b[i]!
  return false
}

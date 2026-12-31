import { contract } from "@exp/domain-contract"
import { LOCAL_AGENT, PHONE_KIND } from "@exp/domain-contract/phone-runner"

import type {
  Device,
  DeviceAgentAccounts,
  DeviceAgentProfileEntry,
  DeviceAgentUsageMap,
  DeviceDoctor,
  SyncedDeviceWorktree,
  User,
} from "@/db/schema"
import { parseVersionTuple } from "./client-version"
import {
  parseAgentUsage,
  parseAgentUsageMap,
  usageIsFresh,
} from "./agent-usage"
import type { DeviceAgentUsage } from "@/db/schema"
import type { AgentLaunchDefaults } from "./coding-launch-prefs"

// The caller's machines (EXP-403). The ONE source is the synced `devices`
// shape: `steerDeviceFromRow`/`composeDeviceList` below turn its rows into
// this shape, and online-ness derives from `last_seen_at` freshness against
// the contract window — never from relay presence (EXP-639 retired the
// `devices.list` merge and the relay-presence rows it also had to fit).

export interface SteerDevice {
  /** EXP-481: the synced devices row id — joins `device_worktrees` rows. */
  rowId?: string
  deviceId: string
  deviceLabel: string
  /** EXP-201/EXP-409: the RUNNABLE agent CLIs on the device (installed AND
   * signed in) — empty means the machine can run nothing right now. */
  agents?: string[]
  /** EXP-409: agents installed but signed out on the machine — never
   * offered in pickers; shown with a "sign in" hint instead. */
  unauthedAgents?: string[]
  /** EXP-749: the subset of `agents` the machine's ACP engine can drive.
   * `null`/absent = the build never reported (pre-EXP-749): assume every
   * runnable agent is ACP-ready, the old behaviour. EXP-773 deleted the PTY
   * fallback, so an agent MISSING from a reported list cannot start there at
   * all — pickers say so and block the start. */
  acpAgents?: string[] | null
  /** EXP-253: launch capabilities beyond issue coding (e.g. `actions`);
   * absent = none. */
  caps?: string[]
  /** EXP-403 registry fields. #EXP-2746: `phone` = a phone that runs
   *  sessions on its on-device model (agent `local`). */
  kind?: `desktop` | `server` | `phone`
  /** EXP-924: the owner-picked icon; null = the kind default. */
  icon?: string | null
  /** The machine's OS as of its last register; null for old builds. */
  platform?: string | null
  online?: boolean
  /** #EXP-2873 (devices-list.json `signedOut`): its sign-in was ended. */
  signedOut?: boolean
  /** ISO timestamp of the last register/heartbeat; null for relay-only rows. */
  lastSeenAt?: string | null
  registered?: boolean
  /** Marketing version as of the last register; null for old builds. */
  version?: string | null
  /** A web "Update" click is pending on the device. */
  updateRequested?: boolean
  /** EXP-411: the pending update is parked behind live coding sessions —
   * the daemon applies it once they close. */
  updateBlocked?: boolean
  /** EXP-432/FEED-33: the teams this device is shared with (empty/absent =
   * private). */
  sharedTeamIds?: string[]
  /** #EXP-2161: the teams whose members may run their Assistant here
   *  (absent = none). */
  assistantTeamIds?: string[]
  /** #EXP-2231 (device-sandbox.json): teammates' sessions run sandboxed
   *  here, and the owner's LAN allowlist. */
  sandbox?: boolean
  sandboxHosts?: string[]
  /** EXP-432: set only on teammates' shared rows — the device owner. Absent
   * on the caller's own rows. */
  owner?: { id: string; name: string }
  /** EXP-437: the machine's per-agent launch defaults from its live
   * presence — the launch composer seeds its options from the selected
   * device. Absent = old desktop build (or offline row); seed statically. */
  launchDefaults?: DeviceLaunchDefaults
  /** EXP-622: the caller's default machine — pickers prefill it over the
   * first candidate. Set only on the caller's OWN rows: the flag lives on
   * the device row and is its owner's preference, so a teammate's shared
   * server never prefills off it. */
  isDefault?: boolean
  /** EXP-484: the machine's read-only per-agent sign-in status as it last
   * probed it. Absent = not reported yet (render no Agents section rather
   * than claiming "signed out"). */
  agentAccounts?: DeviceAgentAccounts
  /** EXP-484: the machine's per-agent usage windows as it last fetched them;
   * absent = never reported. Freshness comes from each entry's `fetchedAt`
   * (lib/agent-usage.ts), not from this row. */
  agentUsage?: DeviceAgentUsageMap
  /** EXP-484: when the device last wrote `agentUsage` — the offline "as of"
   * fallback when an entry carries no `fetchedAt`. */
  agentUsageAt?: string | null
  /** EXP-1196: the device's readiness report (`device-doctor.json`); null /
   * absent = not reported yet, render no readiness block. */
  doctor?: DeviceDoctor | null
  /** #EXP-2746: the device's models report (device-models.json); a phone's
   *  `llm.<id>` items say which local models it holds. */
  models?: DeviceModelsReport | null
}

/** The slice of `devices.models` the launch composer reads. */
export interface DeviceModelsReport {
  items?: readonly { id: string; state?: string | null; active?: boolean | null }[] | null
}

/** EXP-437: a device's launch-defaults advertisement — `agents` keyed by
 * contract `codingAgent` id, covering only the machine's RUNNABLE agents. */
export interface DeviceLaunchDefaults {
  defaultAgent?: string
  /** EXP-1196: device-level computer-use switch; absent = off. */
  computerUse?: boolean | null
  /** EXP-1236: the screen-driving subagents' model alias (contract
   * `codingModel`, THE model vocabulary); absent = `deviceComputerUseDefaults.model`. */
  computerUseModel?: string | null
  /** NEW-59 / #FEED-161: the work screen's stable display id; absent/null = Auto. */
  computerUseDisplayId?: string | null
  /** #EXP-2524 (genui-model.json): absent = Off / the default fallback. */
  genuiModel?: string | null
  genuiFallback?: string | null
  agents?: Record<string, AgentLaunchDefaults>
}

/** EXP-437: the device's configured default agent, clamped to what it can
 * actually run — `null` when it advertises none or the
 * configured default is not runnable there. */
export function deviceDefaultAgent(
  device: SteerDevice | undefined
): string | null {
  const candidate = device?.launchDefaults?.defaultAgent
  if (!candidate) return null
  return deviceAgentIds(device).includes(candidate) ? candidate : null
}

/** EXP-437: the device's advertised defaults for one agent — `null` when it
 * advertises none (the caller seeds statically via `agentSeed(agent, null)`). */
export function deviceAgentLaunchDefaults(
  device: SteerDevice | undefined,
  agent: string
): AgentLaunchDefaults | null {
  return device?.launchDefaults?.agents?.[agent] ?? null
}

/** EXP-622: the caller's default machine among `devices`, or `null` when
 * none of them is flagged. Callers pass an already capability-filtered
 * CANDIDATE list, so an offline or incapable default simply drops out and
 * the caller falls back to its first candidate. */
export function defaultDeviceId(devices: SteerDevice[]): string | null {
  return devices.find((device) => device.isDefault === true)?.deviceId ?? null
}

/** EXP-432: whether the row is one of the caller's own machines (teammates'
 * shared rows carry `owner`; own rows never do). */
export function deviceIsMine(device: SteerDevice): boolean {
  return !device.owner
}

/** Whether the device is startable right now (`steerDeviceFromRow` stamps
 * `online` from `last_seen_at` freshness). */
export function deviceIsOnline(device: SteerDevice): boolean {
  return device.online !== false
}

/** EXP-849: drop every id outside contract `codingAgent`: no client has a
 * name, icon or launcher for an unknown id. */
function contractAgents(list: readonly string[] | null | undefined): string[] {
  return (list ?? []).filter((a) => contract.codingAgent.values.includes(a))
}

/** #EXP-2746: a phone runs only `localAgent` (phone-runner.json), never a
 *  coding agent; a desktop or server never runs it. */
function kindAgents(kind: string | null | undefined, list: readonly string[] | null | undefined): string[] {
  if (kind === PHONE_KIND) return (list ?? []).filter((a) => contract.localAgent.values.includes(a))
  return contractAgents(list)
}

/** #EXP-2746: a phone (devices.kind `phone`, phone-runner.json). */
export function deviceIsPhone(device: { kind?: string | null } | undefined | null): boolean {
  return device?.kind === PHONE_KIND
}

/** #EXP-2746: `agent` is a phone's on-device agent (no login, effort, MCP,
 *  skills or computer use). */
export function isLocalAgent(agent: string | null | undefined): boolean {
  return agent === LOCAL_AGENT
}

/** Agents the device can run — empty means the machine can run nothing right
 * now (EXP-409: every installed agent is installed but signed out). */
export function deviceAgentIds(device: SteerDevice | undefined): string[] {
  return kindAgents(device?.kind, device?.agents)
}

/** EXP-749: the agents the device drives over ACP, contract-filtered like
 * `deviceAgentIds`. `null` = the machine has not reported yet:
 * callers assume every runnable agent is ACP-ready. An EMPTY array is a real
 * answer — that machine can start nothing right now (EXP-773). */
export function deviceAcpAgentIds(
  device: SteerDevice | undefined
): string[] | null {
  const reported = device?.acpAgents
  if (reported === undefined || reported === null) return null
  return contractAgents(reported)
}

/** EXP-773/1196: `agent` cannot start on this device. With a doctor report
 * the report decides (device-doctor.json: Git not ok, or the agent's row not
 * ok; `deviceReadinessRunnable` in `@exp/ui` is the same rule). Without one
 * (not reported yet) the ACP fallback: the machine reported an ACP set and the
 * agent is outside it; unknown = false, assume the ACP path. */
export function deviceAgentNotReady(
  device: SteerDevice | undefined,
  agent: string
): boolean {
  if (!agent) return false
  // #EXP-2746: a phone runs `local` once it advertises it (it holds a
  // model); its doctor item only says the status.
  if (isLocalAgent(agent)) return !deviceAgentIds(device).includes(agent)
  const doctor = device?.doctor
  if (doctor) return !doctorAgentRunnable(doctor, agent)
  const acp = deviceAcpAgentIds(device)
  if (acp === null) return false
  return !acp.includes(agent)
}

/** The fixture's runnable rule for one agent: Git ok and the agent's row ok. */
function doctorAgentRunnable(doctor: DeviceDoctor, agent: string): boolean {
  const state = (key: string) =>
    doctor.items.find((item) => item.key === key)?.state
  return state(`git`) === `ok` && state(agent) === `ok`
}

/** EXP-409: agents installed but signed out on the device. */
export function deviceUnauthedAgentIds(device: SteerDevice | undefined): string[] {
  return contractAgents(device?.unauthedAgents)
}

/** EXP-409: online but with nothing runnable — every installed agent is
 * signed out. Such a machine renders greyed out with a "sign in on that
 * machine" reason instead of an agent picker. */
export function deviceHasRunnableAgent(device: SteerDevice): boolean {
  return deviceAgentIds(device).length > 0
}

/** EXP-1196: the device can start a run at all — with a doctor report, Git
 * ok plus at least one coding agent ok (device-doctor.json `runnable`);
 * without one (not reported yet), EXP-409's runnable-agent rule. Drives the
 * device rows' "not ready" dimming. */
export function deviceReadyForRuns(device: SteerDevice): boolean {
  // #EXP-2746: a phone is ready while it advertises `local` and its doctor
  // item (phone-runner.json `doctor`) is not held.
  if (deviceIsPhone(device)) {
    const item = device.doctor?.items.find((entry) => entry.key === `local`)
    return deviceHasRunnableAgent(device) && (!item || item.state === `ok`)
  }
  const doctor = device.doctor
  if (!doctor) return deviceHasRunnableAgent(device)
  return contract.codingAgent.values.some((agent) =>
    doctorAgentRunnable(doctor, agent)
  )
}

/** A launch/trigger/run `account` that pins nothing: absent, blank or the
 * retired `system` id (the ambient login, never used any more). The device
 * reads all three as its last used profile. */
export function isUnpinnedAccount(account: string | null | undefined): boolean {
  const trimmed = (account ?? ``).trim()
  return trimmed === `` || trimmed === `system`
}

/** FEED-36 / EXP-1075: the line under a machine whose queued update is
 * parked behind live sessions. ONE dumb sentence: a machine serves every
 * team the caller is in, so any count or name here would either leak
 * another team's runs or lie about the number. */
export const UPDATE_QUEUED_LINE = `Update queued: restarts within 10 minutes.`

/** The two synced usage slots, as either a `SteerDevice` (absent = undefined)
 * or a raw `devices` ROW (absent = null) — the start path reads the row
 * directly, every UI surface reads the composed shape. */
type UsageReporting = {
  agentUsage?: DeviceAgentUsageMap | null
  agentAccounts?: DeviceAgentAccounts | null
}

/** EXP-804: the usage report that governs starting `agent` on this machine
 * under `account` (a profile id, or undefined for the machine's active one).
 *
 * The lookup order mirrors what the usage surfaces already do: a profile's
 * OWN `usage` wins, and the ACTIVE (last used) one falls back to the
 * top-level slot, which mirrors it. A profile the device does not have is UNKNOWN, not spent — `null`, which
 * every caller must fail open on.
 */
export function deviceProfileUsage(
  device: UsageReporting,
  agent: string,
  account: string | undefined
): DeviceAgentUsage | null {
  const usageMap = parseAgentUsageMap(device.agentUsage ?? {})
  const profiles = (device.agentAccounts ?? {})[agent]?.profiles ?? []
  const profile = isUnpinnedAccount(account)
    ? profiles.find((entry) => entry?.active)
    : profiles.find((entry) => entry?.id === account)
  if (profile) {
    return (
      parseAgentUsage(profile.usage) ??
      (profile.active ? (usageMap[agent] ?? null) : null)
    )
  }
  return isUnpinnedAccount(account) ? (usageMap[agent] ?? null) : null
}

/** EXP-804: when the machine's agent can work again, or `null` when nothing
 * says it cannot work now. This is the START-time half of the usage wall:
 * `devices.agent_usage` rides the heartbeat, so the server already knows a
 * machine is out of credit, and launching into that produces a run that goes
 * silent the second it starts.
 *
 * FAILS OPEN on everything ambiguous, because a refused start is worse than
 * a run that parks:
 *   - stale or absent numbers — a machine that stopped reporting is not a
 *     machine that is out of credit;
 *   - a window under 100% — that run will finish;
 *   - a spent window with no reset, or one already past — nothing to wait for.
 * Among the spent windows the one that resets LAST binds: that is when the
 * agent can actually work again.
 *
 * EXP-869: a per-MODEL window (`model:<name>`, e.g. claude's "Fable only")
 * walls only a start on THAT model — a spent Fable window leaves Opus
 * startable. An unknown `model` (the machine picks its default) fails open.
 */
export function deviceUsageWallAt(
  device: UsageReporting,
  agent: string,
  account: string | undefined,
  model: string | undefined,
  now: Date
): Date | null {
  const usage = deviceProfileUsage(device, agent, account)
  if (!usageIsFresh(usage, now)) return null
  const modelKey = model ? `model:${model.trim().toLowerCase()}` : undefined
  let wallAt = 0
  for (const window of usage?.windows ?? []) {
    if (window.percent < 100) continue
    if (window.key.startsWith(`model:`) && window.key !== modelKey) continue
    const at = window.resetsAt ? new Date(window.resetsAt).getTime() : NaN
    if (!Number.isFinite(at) || at <= now.getTime()) continue
    if (at > wallAt) wallAt = at
  }
  return wallAt === 0 ? null : new Date(wallAt)
}

/** EXP-1138 gate split: which login a start with NO `account` lands on.
 *
 * The device advertises `agent` as runnable when ANY of its profiles is
 * signed in, and a frame without `account` lands on the machine's LAST USED
 * profile (EXP-1158: the agent's `active` one). Runs only ever use profiles,
 * never the CLI's ambient login, so the server fills the gap:
 *   - `last_used`: the last used profile is signed in: send the frame as is;
 *   - `profile`: it is not (or there is none) and another profile is signed
 *     in: name the first one in the reported order;
 *   - `none`: no profile is signed in: refuse the start.
 * A build that does not report the agent's accounts at all, or reports no
 * profiles but a signed-in account (pre-profile), keeps its own resolution.
 */
export function resolveStartAccount(
  device: Pick<UsageReporting, `agentAccounts`>,
  agent: string
):
  | { kind: `last_used` }
  | { kind: `profile`; account: string }
  | { kind: `none` } {
  const account = device.agentAccounts?.[agent]
  // Not reported at all: the device decides.
  if (!account) return { kind: `last_used` }
  const profiles = (account.profiles ?? []).filter(
    (entry): entry is DeviceAgentProfileEntry =>
      Boolean(entry) && typeof entry.id === `string` && entry.id.length > 0
  )
  if (profiles.length === 0) {
    return account.signedIn === true ? { kind: `last_used` } : { kind: `none` }
  }
  const lastUsed = profiles.find((entry) => entry.active)
  if (lastUsed?.signedIn === true) return { kind: `last_used` }
  const signedIn = profiles.find((entry) => entry.signedIn === true)
  if (!signedIn) return { kind: `none` }
  return { kind: `profile`, account: signedIn.id }
}

/** EXP-481: whether a devices row reads "online" — `last_seen_at` within the
 * contract window of `now` (devices heartbeat ~30s; the window is three
 * missed beats). A negative age (server stamp ahead of the client clock)
 * clamps to online — skew must never mark a beating machine offline. */
export function deviceRowIsOnline(
  lastSeenAt: Date | string,
  now: Date
): boolean {
  const seen =
    typeof lastSeenAt === `string` ? new Date(lastSeenAt) : lastSeenAt
  const age = now.getTime() - seen.getTime()
  if (Number.isNaN(age)) return false
  return age <= contract.device.onlineWindowSeconds * 1000
}

/** #EXP-2873 (devices-list.json `signedOut`): online, and still signed in. */
export function deviceIsReachable(row: { lastSeenAt: Date | string; signedOut?: boolean | null }, now: Date): boolean {
  return !row.signedOut && deviceRowIsOnline(row.lastSeenAt, now)
}

/** EXP-481: a synced devices row → the shared `SteerDevice` shape every
 * picker/list consumer already speaks. `online` is stamped from
 * `last_seen_at` freshness; `owner` is set iff the row belongs to someone
 * else (a teammate's shared server). */
export function steerDeviceFromRow(
  row: Device,
  opts: { now: Date; currentUserId: string; ownerName?: string }
): SteerDevice {
  const updateRequested = row.updateRequestedAt !== null
  return {
    rowId: row.id,
    deviceId: row.deviceId,
    deviceLabel: row.label,
    // #EXP-2362: a cloud device is headless like a server (its own badge is #EXP-2369's).
    // #EXP-2746: a phone keeps its own kind (icon, no coding agents).
    kind: row.kind === `desktop` ? `desktop` : row.kind === PHONE_KIND ? `phone` : `server`,
    icon: row.icon,
    platform: row.platform,
    // EXP-849: contract-filtered HERE, not just in the picker helpers — the
    // composed shape is also what `exponential_devices_list` serialises, so a
    // stale row must not hand a retired agent id to an MCP client either.
    agents: kindAgents(row.kind, row.agents),
    unauthedAgents: contractAgents(row.unauthedAgents),
    acpAgents: row.acpAgents === null ? null : contractAgents(row.acpAgents),
    caps: row.caps,
    launchDefaults: row.launchDefaults ?? undefined,
    agentAccounts: row.agentAccounts ?? undefined,
    agentUsage: row.agentUsage ?? undefined,
    agentUsageAt: row.agentUsageAt
      ? new Date(row.agentUsageAt).toISOString()
      : null,
    doctor: row.doctor ?? null,
    ...(row.kind === PHONE_KIND ? { models: (row.models ?? null) as DeviceModelsReport | null } : {}),
    online: deviceIsReachable(row, opts.now),
    signedOut: row.signedOut,
    lastSeenAt: new Date(row.lastSeenAt).toISOString(),
    registered: true,
    version: row.version,
    updateRequested,
    updateBlocked: updateRequested && row.activeSessions > 0,
    sharedTeamIds: row.sharedTeamIds ?? [],
    ...((row.assistantTeamIds ?? []).length > 0 ? { assistantTeamIds: row.assistantTeamIds } : {}),
    sandbox: row.sandbox ?? false,
    sandboxHosts: row.sandboxHosts ?? [],
    // EXP-622: a default belongs to the row's OWNER — never surface a
    // teammate's shared server as the caller's default.
    isDefault: row.userId === opts.currentUserId && row.isDefault,
    ...(row.userId === opts.currentUserId
      ? {}
      : { owner: { id: row.userId, name: opts.ownerName ?? `` } }),
  }
}

/** #EXP-2161 (member-space.json `listed`): THE selector of every device list
 *  and picker. A member space (`space_host_id`) is never a device: a list of
 *  devices drops it; only what RESOLVES a machine id a session or the
 *  Assistant names (presence, its logins) reads the raw rows. */
export function listedDevices<T extends { spaceHostId?: string | null }>(rows: readonly T[]): T[] {
  return rows.filter((row) => !row.spaceHostId)
}

/** EXP-481: compose the device list from synced rows — own rows first, then
 * servers shared with `teamId`. Within
 * each group online machines lead, sorted by label so heartbeats can't
 * reorder them (EXP-623); offline rows don't beat, so last-seen desc is
 * stable there. */
export function composeDeviceList(
  allRows: Device[],
  usersById: Map<string, Pick<User, `id` | `name`>>,
  now: Date,
  currentUserId: string,
  /** Teammates' servers shared into this team — or (EXP-1186, the phone's
   *  Devices) into ANY of these teams; a row shared into several is listed
   *  once. */
  teamId?: string | readonly string[]
): SteerDevice[] {
  const rows = listedDevices(allRows)
  const teams = new Set<string>(
    teamId === undefined ? [] : typeof teamId === `string` ? [teamId] : teamId
  )
  const stableOrder = (a: Device, b: Device) => {
    const aOnline = deviceIsReachable(a, now)
    const bOnline = deviceIsReachable(b, now)
    if (aOnline !== bOnline) return aOnline ? -1 : 1
    if (!aOnline) {
      const byLastSeen =
        new Date(b.lastSeenAt).getTime() - new Date(a.lastSeenAt).getTime()
      if (byLastSeen !== 0) return byLastSeen
    }
    const byLabel = a.label
      .toLocaleLowerCase()
      .localeCompare(b.label.toLocaleLowerCase())
    if (byLabel !== 0) return byLabel
    return a.deviceId.localeCompare(b.deviceId)
  }
  // #EXP-2305 (device-sharing.json): every own machine, whatever it is
  // shared with (the owner is never restricted on their own devices).
  const own = rows.filter((row) => row.userId === currentUserId).sort(stableOrder)
  const shared = teams.size > 0
    ? rows
        .filter(
          (row) =>
            row.userId !== currentUserId &&
            (row.sharedTeamIds ?? []).some((id) => teams.has(id))
        )
        .sort(stableOrder)
    : []
  return [...own, ...shared].map((row) =>
    steerDeviceFromRow(row, {
      now,
      currentUserId,
      ownerName: usersById.get(row.userId)?.name,
    })
  )
}

/** EXP-481: the synced worktree row that makes "Resume previous session"
 * offerable for (device, issue, agent) — same device row, matching issue
 * identifier (case-insensitive), and either no recorded agents (pre-marker
 * worktree: any agent may resume) or the chosen agent among them. */
export function resumeWorktree(
  worktrees: SyncedDeviceWorktree[],
  deviceRowId: string | undefined,
  issueIdentifier: string,
  agent: string
): SyncedDeviceWorktree | null {
  if (!deviceRowId) return null
  const wanted = issueIdentifier.toLowerCase()
  return (
    worktrees.find(
      (worktree) =>
        worktree.deviceRowId === deviceRowId &&
        worktree.issueIdentifier?.toLowerCase() === wanted &&
        (worktree.agents === null ||
          worktree.agents.length === 0 ||
          worktree.agents.includes(agent))
    ) ?? null
  )
}

/** The latest version a device of `kind` updates to: the CLI's for a
 *  server, the desktop app's for a desktop; #EXP-2746 a phone updates
 *  through its store, so none (no update line). */
export function deviceLatestVersion(
  kind: string | null | undefined,
  latestVersions: { desktop: string | null; cli: string | null } | null | undefined
): string | null {
  if (kind === PHONE_KIND) return null
  return (kind === `server` ? latestVersions?.cli : latestVersions?.desktop) ?? null
}

/** The device's reported version compares below the platform's
 * `CLIENT_LATEST_VERSION_*` value. Unknown or unparsable on either side =
 * false (EXP-420: never claim an update exists without evidence). */
export function deviceUpdateAvailable(
  version: string | null | undefined,
  latest: string | null | undefined
): boolean {
  if (!version || !latest) return false
  const have = parseVersionTuple(version)
  const want = parseVersionTuple(latest)
  if (!have || !want) return false
  for (let i = 0; i < 3; i++) {
    if (have[i] !== want[i]) return have[i] < want[i]
  }
  return false
}

/** EXP-420: the machine row's Update button renders only for an online
 * registered server that is actually behind the known latest CLI version —
 * or that has an update already in flight (so "Updating…"/"Queued" stays
 * visible until the re-register carries the new version). Latest unknown
 * (`CLIENT_LATEST_VERSION_CLI` unset) = no button. */
export function showDeviceUpdateButton(
  device: SteerDevice,
  latest: string | null | undefined
): boolean {
  return (
    device.kind === `server` &&
    deviceIsOnline(device) &&
    device.registered === true &&
    (deviceUpdateAvailable(device.version, latest) ||
      device.updateRequested === true)
  )
}

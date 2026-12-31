// #EXP-2407: Devices (incl. cloud devices) and device-to-device transfers.
// Moved verbatim out of tools.ts's registerExponentialTools, which composes
// the groups in registration order.
import { z } from "zod"
import { RUNNER_DEFAULTS, RUNNER_LIMITS, normalizeRunnerLabel } from "@exp/domain-contract/ci-run"
import { and, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices } from "@/db/schema"
import { assertTeamMember } from "@/lib/team-membership"
import { composeDeviceList } from "@/lib/steer-devices"
import { visibleDeviceRows } from "@/lib/trpc/devices"
import { TRANSFER_COPY, TRANSFER_PATH_MAX } from "@/lib/device-transfers"
import { reconcileDeviceUsage } from "@/lib/usage-reconcile"
import { createTransferTask, plannedTaskWatch, type TaskCallSpec } from "@/lib/emcp/tasks"
import type { EmcpToolContext } from "@/lib/emcp/request-context"
import { err, ok } from "../helpers"
import { deviceAccountLogin } from "../handlers/device-account-login"
import { assertFullAccess, assertTeamFullyGranted, assertTransfersAllowed, isTeamFullyGranted } from "../scope"
import { caller, codingAgentValues, page, pageInput, READ_ONLY, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerDeviceTools(scope: ToolScope) {
  const { server, user, request, access, sessionId, appMeta, loadCallerSession } = scope
  const visibleTeams = (ids: readonly string[] | null | undefined) =>
    (ids ?? []).filter((id) => access.full || isTeamFullyGranted(access, id))

  // -----------------------------------------------------------------------
  // Devices (EXP-660: the picker for exponential_sessions_send's deviceId)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_devices_list`,
    {
      annotations: READ_ONLY,
      description: `List the machines teamId (default: your session's team) may use: all your own, plus machines teammates shared with it. sharedTeamIds = the teams whose members may run sessions on it (yours: all; a teammate's: this team); runnerTeamIds = the teams your device runs CI for. Pick an online device whose agents includes the agent you want. agentUsage.<agent> = its last used login: windows[] (percent + resetsAt), fetchedAt = when those numbers were read, stale: true = not current (over 1 h old, past a resetsAt or the refresh failed): never read it as a full account; agentUsageAt = when the device last reported. Each account's own row: agentAccounts.<agent>.profiles[].usage; one email reads its newest fetch on every device. A live session refreshes only the account it runs on, per turn; else it is polled, at least every 30 min. doctor = its readiness report: items[] {key, state ok|action|missing|off|error, detail, action} (null = not reported yet). Its computer_use item ok or action = the Computer use switch is on: exponential_sessions_send {computerUse: true} starts a session with it on your person's own device.`,
      // EXP-1183: the MCP Apps devices view (lib/emcp/apps.ts).
      _meta: appMeta(`devices`),
      inputSchema: strictInput({
        teamId: uuidString.optional(),
        ...pageInput,
      }),
    },
    async ({ teamId: namedTeam, limit, offset }) => {
      try {
        // #EXP-1440: a caller inside a session lists ITS team's machines
        // (own personal ones + those shared with it), never a machine
        // another team owns; a confined caller always names a team.
        const teamId = namedTeam ?? (await loadCallerSession())?.teamId
        if (!access.full && !teamId) {
          throw new Error(`Pass teamId: this connection is confined to chosen teams.`)
        }
        // Shared rows name teammates' machines and agents — team-level
        // operational data, gated like actions_list, and readable only by a
        // member of that team.
        if (teamId) {
          assertTeamFullyGranted(access, teamId)
          await assertTeamMember(user.id, teamId)
        }

        // Own rows plus the team's shared servers — the ONE encoding of
        // that query lives in the devices router (visibleDeviceRows).
        const visible = await visibleDeviceRows(db, user.id, teamId)
        const { ownerNames } = visible
        // #FEED-304: usage as it reads NOW, owner by owner: a row nobody
        // has written for an hour is stale, and an account reads its
        // newest fetch on every device.
        const now = new Date()
        const rows = [...new Set(visible.rows.map((row) => row.userId))].flatMap((owner) =>
          reconcileDeviceUsage(
            visible.rows.filter((row) => row.userId === owner),
            now
          ).map((next) => ({
            ...next.row,
            agentAccounts: next.agentAccounts,
            agentUsage: next.agentUsage,
          }))
        )
        // `online` is last_seen_at freshness (contract onlineWindowSeconds),
        // not relay presence — the same rule every synced client applies.
        const list = composeDeviceList(
          rows,
          ownerNames,
          new Date(),
          user.id,
          teamId
        )

        const runnerTeamsOf = new Map(rows.map((row) => [row.id, row.runnerTeamIds ?? []]))
        return ok(
          page(list, limit, offset).map((device) => ({
            deviceId: device.deviceId,
            label: device.deviceLabel,
            kind: device.kind,
            platform: device.platform ?? null,
            online: device.online,
            lastSeenAt: device.lastSeenAt,
            agents: device.agents,
            unauthedAgents: device.unauthedAgents,
            caps: device.caps,
            version: device.version,
            // #EXP-1440: other teams' ids never leave their team. #EXP-2305:
            // your OWN device lists every team you shared it with (that this
            // connection may see), so share/unshare can be decided here.
            sharedTeamIds: device.owner
              ? (device.sharedTeamIds ?? []).filter((id) => id === teamId)
              : (device.sharedTeamIds ?? []).filter((id) => access.full || isTeamFullyGranted(access, id)),
            // #EXP-2305 (device-sharing.json): the teams your device runs CI for.
            ...(device.owner ? {} : { runnerTeamIds: visibleTeams(runnerTeamsOf.get(device.rowId ?? ``)) }),
            isDefault: device.isDefault,
            // EXP-484: per-agent sign-in status and usage windows as the
            // machine last probed them (absent on builds without the
            // collector).
            agentAccounts: device.agentAccounts ?? null,
            agentUsage: device.agentUsage ?? null,
            agentUsageAt: device.agentUsageAt ?? null,
            // EXP-1196: the readiness report (device-doctor.json).
            doctor: device.doctor ?? null,
            ...(device.owner ? { owner: device.owner } : {}),
          }))
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  // EXP-1199: sign an agent account in on one of YOUR machines — the
  // clients' Add account / Sign in, over the same device commands.
  server.registerTool(
    `exponential_devices_account_login`,
    {
      description: `Sign an agent account in on one of your own machines (exponential_devices_list: online). The machine runs the agent CLI's own browser login; only the sign-in URL and the code you type travel, the credential never leaves the machine. Start: {deviceId, agent} adds an account, or profileId re-signs an existing login (agentAccounts.<agent>.profiles[].id, e.g. one that needs a re-login); the login lands on the profile with its email. longLived + profileId (claude) = Persist login: a 1-year token attached to that signed-in login so its runs survive the browser login expiring. Returns status url + url (+ code for codex: enter it at url). Claude: the browser then shows a code, call again with {deviceId, agent, code}. status pending = the machine has not answered yet, call again with commandId. The login appears in exponential_devices_list after the machine's next heartbeat.`,
      inputSchema: strictInput({
        deviceId: z.string().min(1).max(128),
        agent: z.enum(codingAgentValues),
        profileId: z.string().min(1).max(64).optional(),
        longLived: z.boolean().optional(),
        code: z.string().trim().min(1).max(512).optional(),
        commandId: uuidString.optional(),
      }),
    },
    async (input) => {
      try {
        // A machine's logins sit outside any selectable grant — full access only.
        assertFullAccess(access)
        const trpc = caller(user, request)
        return ok(
          await deviceAccountLogin(input, {
            createCommand: (command) => trpc.devices.createCommand(command),
            getCommand: (commandId) => trpc.devices.getCommand({ commandId }),
          })
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2305 / #FEED-339 (device-sharing.json `tools`): a device's teams
  // for the agent, per setting (`role`): `sessions` = devices.setShared,
  // `ci` = ci.setRunnerTeams; the same procedures, so the same rights: the
  // device's OWNER only, a team they belong to. A confined connection (an
  // agent of one team) changes only a device whose every team it is granted.
  const ownDeviceInGrant = async (deviceId: string) => {
    const [row] = await db
      .select({ sharedTeamIds: devices.sharedTeamIds, runnerTeamIds: devices.runnerTeamIds, runner: devices.runner })
      .from(devices)
      .where(and(eq(devices.userId, user.id), eq(devices.deviceId, deviceId), isNull(devices.spaceHostId)))
      .limit(1)
    if (!row) throw new Error(`Device not found: only your own devices`)
    for (const id of [...(row.sharedTeamIds ?? []), ...(row.runnerTeamIds ?? [])]) assertTeamFullyGranted(access, id)
    return row
  }
  const shareDevice =
    (add: boolean) =>
    async ({ deviceId, teamId, role = `sessions` }: { deviceId: string; teamId: string; role?: `sessions` | `ci` }) => {
      try {
        assertTeamFullyGranted(access, teamId)
        const row = await ownDeviceInGrant(deviceId)
        const trpc = caller(user, request)
        if (role === `ci`) {
          const current = row.runnerTeamIds ?? []
          const teamIds = add ? [...new Set([...current, teamId])] : current.filter((id) => id !== teamId)
          await trpc.ci.setRunnerTeams({ deviceId, teamIds })
        } else {
          await trpc.devices.setShared({ deviceId, teamId, shared: add })
        }
        const [after] = await db
          .select({ sharedTeamIds: devices.sharedTeamIds, runnerTeamIds: devices.runnerTeamIds, sandbox: devices.sandbox })
          .from(devices)
          .where(and(eq(devices.userId, user.id), eq(devices.deviceId, deviceId), isNull(devices.spaceHostId)))
          .limit(1)
        return ok({
          deviceId,
          teamId,
          role,
          sharedTeamIds: visibleTeams(after?.sharedTeamIds),
          runnerTeamIds: visibleTeams(after?.runnerTeamIds),
          sandbox: after?.sandbox ?? false,
        })
      } catch (e) {
        return err(e)
      }
    }
  const shareInput = strictInput({
    deviceId: z.string().min(1).max(128),
    teamId: uuidString,
    role: z.enum([`sessions`, `ci`]).optional(),
  })
  server.registerTool(
    `exponential_devices_share`,
    {
      description: `Add a team you belong to to one of YOUR devices (desktop app or server). role sessions (default) = its members may start sessions there, sandboxed (the first share turns the sandbox on); role ci = the device runs its CI and hosted repository jobs.`,
      inputSchema: shareInput,
    },
    shareDevice(true)
  )
  server.registerTool(
    `exponential_devices_unshare`,
    {
      description: `Remove a team from one of YOUR devices. role sessions (default) ends its members' sessions there; role ci stops running its CI there.`,
      inputSchema: shareInput,
    },
    shareDevice(false)
  )
  server.registerTool(
    `exponential_devices_runner`,
    {
      description: `Set one of YOUR devices' CI runner. enabled true = it serves every team you belong to (unless teams are already picked: exponential_devices_write share role ci), false = none; omitted = the teams stay. It runs their pipelines and GitHub Actions jobs of repos with actionsRunners (runs-on: [self-hosted, exp-actions-runner], or a label of this device). Omitted settings stay. labels = extra runs-on labels; pauseWhenBusy = wait while a game runs; actionsDocker = Actions jobs may use the host's Docker socket (root-equal; off by default); lightSlots = extra places beside slots for a repository's lightChecks (0 = none).`,
      inputSchema: strictInput({
        deviceId: z.string().min(1).max(128),
        enabled: z.boolean().optional(),
        // #FEED-380: the settings the device page edits, here too.
        labels: z.array(z.string()).max(RUNNER_LIMITS.labels).optional(),
        slots: z.number().int().optional(),
        timeoutMin: z.number().int().optional(),
        memoryMaxMb: z.number().int().optional(),
        pauseWhenBusy: z.boolean().optional(),
        actionsDocker: z.boolean().optional(),
        lightSlots: z.number().int().optional(),
      }),
    },
    async ({ deviceId, enabled, labels, ...rest }) => {
      try {
        const row = await ownDeviceInGrant(deviceId)
        const given = Object.fromEntries(Object.entries(rest).filter(([, value]) => value !== undefined))
        const normalized = labels?.map((label) => normalizeRunnerLabel(label))
        const bad = labels?.find((_, i) => normalized?.[i] === null)
        if (bad !== undefined) throw new Error(`Invalid runner label "${bad}": lowercase letters, digits, dots, dashes or underscores`)
        const settings = {
          ...RUNNER_DEFAULTS,
          ...(row.runner ?? {}),
          ...given,
          ...(normalized ? { labels: normalized as string[] } : {}),
          enabled,
        }
        if (enabled === undefined) delete (settings as { enabled?: boolean }).enabled
        const { runner } = await caller(user, request).ci.setRunner({ deviceId, ...settings })
        return ok({ deviceId, runner })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2363 (fixtures/cloud-device.json): the caller's cloud device, the
  // same procedures as the clients (tRPC `cloud.*`), so the same refusals
  // (the fixture's copy). A paid machine of the person: full access only.
  server.registerTool(
    `exponential_devices_cloud`,
    {
      description: `Your cloud device: your plan (tier, null = none), the device (state, tier, queued; null = none) and this period's active hours (periodEnd, hoursUsedUp).`,
      inputSchema: strictInput({}),
      annotations: READ_ONLY,
    },
    async () => {
      try {
        assertFullAccess(access)
        return ok(await caller(user, request).cloud.status())
      } catch (e) {
        return err(e)
      }
    }
  )
  server.registerTool(
    `exponential_devices_cloud_create`,
    {
      description: `Create your cloud device on your plan's tier (one per person). No free host = it waits as Queued.`,
      inputSchema: strictInput({}),
    },
    async () => {
      try {
        assertFullAccess(access)
        const { device, queued } = await caller(user, request).cloud.create()
        return ok({ device, queued })
      } catch (e) {
        return err(e)
      }
    }
  )
  const cloudOps = {
    suspend: `Suspend your cloud device (its hours stop counting; a session sent to it wakes it).`,
    restart: `Restart your cloud device.`,
    reset: `Reset your cloud device to a clean image: a new disk, nothing kept.`,
    delete: `Delete your cloud device, its disk and its backups.`,
  } as const
  for (const [action, description] of Object.entries(cloudOps) as Array<[keyof typeof cloudOps, string]>) {
    server.registerTool(
      `exponential_devices_cloud_${action}`,
      { description, inputSchema: strictInput({ id: uuidString }) },
      async ({ id }: { id: string }) => {
        try {
          assertFullAccess(access)
          const { device } = await caller(user, request).cloud[action]({ id })
          return ok({ device })
        } catch (e) {
          return err(e)
        }
      }
    )
  }

  // -----------------------------------------------------------------------
  // Transfers (#FEED-295): a file or directory copied between two of YOUR
  // machines over eNet (lib/device-transfers.ts), no prompt. Its own noun
  // (deferred, found by tool search): send, list, status, cancel.
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_transfers_send`,
    {
      description: `Copy a file or directory between two of your own machines over P2P: streamed, resumable, no size cap, end-to-end encrypted, every file's checksum verified. Push {toDeviceId} from this session's machine, pull {fromDeviceId} into it, or name both. destPath must not exist yet. Returns transferId; the session wakes when it ends.`,
      inputSchema: strictInput({
        fromDeviceId: z.string().min(1).max(128).optional(),
        toDeviceId: z.string().min(1).max(128).optional(),
        srcPath: z.string().min(1).max(TRANSFER_PATH_MAX),
        destPath: z.string().min(1).max(TRANSFER_PATH_MAX),
      }),
    },
    async ({ fromDeviceId, toDeviceId, srcPath, destPath }, extra?: unknown) => {
      try {
        // A machine's files sit outside any selectable grant: full access, or
        // a person-started chat on the member's own key (#FEED-347).
        assertTransfersAllowed(access)
        const own = await loadCallerSession()
        const from = fromDeviceId ?? own?.deviceId
        const to = toDeviceId ?? own?.deviceId
        if (!from || !to) throw new Error(TRANSFER_COPY.noDevice)
        // An outside host that declared MCP tasks gets the transfer as a task
        // (emcp tasks.json TRANSFERS); our own sessions wake on its end line.
        const ctx = extra as EmcpToolContext | undefined
        const taskSpec: TaskCallSpec | null = ctx?.client
          ? { ctx, tool: `exponential_transfers_write`, args: { op: `send` }, inSession: sessionId !== null, access }
          : null
        const planned = taskSpec ? await plannedTaskWatch(taskSpec) : null
        const started = await caller(user, request).devices.startTransfer({
          fromDeviceId: from,
          toDeviceId: to,
          srcPath,
          destPath,
          sessionId: own?.id ?? null,
          teamId: own?.teamId ?? null,
        })
        if (planned?.kind === `transfer`) return (await createTransferTask(taskSpec!, started.transferId, own?.teamId ?? null)) as never
        return ok(started)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_transfers_list`,
    {
      annotations: READ_ONLY,
      description: `Your device-to-device transfers, newest first (every one is logged).`,
      inputSchema: strictInput({ limit: z.number().int().min(1).max(50).optional() }),
    },
    async ({ limit }) => {
      try {
        assertTransfersAllowed(access)
        return ok(await caller(user, request).devices.transfers({ limit: limit ?? 20 }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_transfers_status`,
    {
      annotations: READ_ONLY,
      description: `One transfer: status queued|running|done|failed|cancelled, files/filesDone, bytes/bytesDone, skipped, error.`,
      inputSchema: strictInput({ transferId: uuidString }),
    },
    async ({ transferId }) => {
      try {
        assertTransfersAllowed(access)
        return ok(await caller(user, request).devices.transfer({ transferId }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_transfers_cancel`,
    {
      description: `Cancel a queued or running transfer (both machines stop; what arrived stays).`,
      inputSchema: strictInput({ transferId: uuidString }),
    },
    async ({ transferId }) => {
      try {
        assertTransfersAllowed(access)
        return ok(await caller(user, request).devices.cancelTransfer({ transferId }))
      } catch (e) {
        return err(e)
      }
    }
  )
}

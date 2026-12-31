// #EXP-2366: the scheduler's reducer. PURE: one snapshot of the fleet in
// (hosts, devices, the unhandled `action` events, what is in flight), the
// writes and the host commands out; `scheduler.ts` loads the snapshot,
// writes the patches and sends the commands. The lifecycle is the spec's
// (fixtures/cloud-device.json): every state change here is a
// `transition(state, event)` of the TS reference, every suspend a
// `suspendDue` verdict.
//
// LEVEL, NOT EDGE: a device's `state` (what the person asked for) is
// converged to its VM's (`vm_state`, the host's last report) on every tick.
// Only what a state cannot say comes from the action events: a restart (the
// state stays `running`), a reset of a placed VM, a delete. create, wake and
// suspend events are marked handled and the level rules do the rest. A
// command `reset` leaves its event open until the host answered: the command
// may be lost, and a reset that never ran must go out again; so does the
// `resume` for the restart of a failed VM (it keeps its disk). One
// command per device at a time (`inflight`); a backup runs beside it.
import {
  CLOUD_DEVICE,
  CLOUD_TIERS,
  periodEnd,
  restoreRetry,
  suspendDue,
  transition,
  type CloudEvent,
  type CloudState,
  type CloudTier,
} from "@exp/domain-contract/cloud-device"
import { CAPACITY_ALERT_FRACTION, firstFit, fleetRam, type PlacedVm, type PlacementHost } from "./placement"
import type { DiskKey } from "./disk-keys"
import type { VmState } from "./protocol"

export type HostView = PlacementHost & {
  status: string
  lastSeenAt: Date | null
  /** Connected to a web process (its commands can be claimed and sent). */
  connected: boolean
}

export type DeviceView = {
  id: string
  userId: string
  tier: CloudTier
  state: CloudState
  queued: boolean
  step: string | null
  /** The guest of its disk has redeemed its install token. */
  signedIn: boolean
  imageVersion: string | null
  hostId: string | null
  vmState: VmState | null
  lastActiveAt: Date | null
  periodStart: Date
  hostPeriodStart: Date | null
  activeSeconds: number
  restorePending: boolean
  /** Failed restores in a row (cloud-device.json `restoreRetry`). */
  restoreFailures: number
  lastBackupAt: Date | null
  backupDeferred: boolean
  /** The last backup failed: no new one before this time. */
  backupRetryAt: Date | null
  /** The stored disk key (disk-keys.ts): only `ok` opens a disk or a backup. */
  diskKey: DiskKey[`kind`]
  /** When its current disk was first used (a session send). */
  firstUseAt: Date | null
  /** Sessions on the device with a running turn, background tasks, or a
   *  start waiting for its claim. */
  busySessions: number
  /** The newest turn or activity of the device's sessions. */
  lastTurnAt: Date | null
  createdAt: Date
}

export type PendingEvent = {
  id: string
  deviceId: string
  name: string
  createdAt: Date
  /** A reset went out for it and its answer was lost. `failed` = one, for a
   *  VM that was failed: once that VM is up, it ran. `unsure` = whether it
   *  ran, or which of several did, cannot be told from the VM. */
  resetLost?: `failed` | `unsure` | null
  /** A resume went out for it and its answer was lost. */
  resumeLost?: boolean
}

export type ReconcileInput = {
  now: Date
  hosts: HostView[]
  devices: DeviceView[]
  /** Unhandled `action` events, oldest first. */
  events: PendingEvent[]
  /** Devices with a command in flight. */
  inflight: ReadonlySet<string>
  /** Devices with a backup in flight. */
  backingUp: ReadonlySet<string>
  /** Devices whose last command failed: nothing new before this time. */
  retryAfter: ReadonlyMap<string, Date>
}

export type DevicePatch = Partial<{
  state: CloudState
  queued: boolean
  step: string | null
  hostId: string | null
  vmState: VmState | null
  lastActiveAt: Date
  periodStart: Date
  activeSeconds: number
  egressBytes: number
  meterSeconds: number
  meterEgressBytes: number
  hostPeriodStart: Date | null
  restorePending: boolean
  restoreFailures: number
  retryAt: Date | null
  /** null = the backups are no longer the device's (a reset). */
  lastBackupAt: null
}>

export type EventRow = {
  deviceId: string
  kind: `system` | `host`
  name: string
  fromState: CloudState | null
  toState: CloudState | null
  detail?: Record<string, unknown>
}

type SimpleCommand = `suspend` | `backup` | `newPeriod`

/** A command to send; the scheduler fills in the secrets (disk key,
 *  install token) and the image. */
export type PlannedCommand =
  | { type: `create`; deviceId: string; hostId: string }
  /** `eventId` = the request it answers: open until the host's result. */
  | { type: `reset`; deviceId: string; hostId: string; eventId: string }
  /** `eventId` = the restart of a failed VM it answers. */
  | { type: `resume`; deviceId: string; hostId: string; eventId?: string }
  | { type: `restoreBackup`; deviceId: string; hostId: string }
  | { type: SimpleCommand; deviceId: string; hostId: string }

export type FailedRestore = { deviceId: string; hostId: string; failures: number; error: string }

export type ReconcileOutput = {
  patches: Map<string, DevicePatch>
  events: EventRow[]
  handled: string[]
  /** Devices their person deleted: recorded with the handled event, and
   *  worked off (repeated until confirmed) by deletions.ts. */
  deletions: string[]
  commands: PlannedCommand[]
  /** Devices whose last restore try failed without a result (an alert). */
  restoresFailed: FailedRestore[]
  /** Devices that wait because their disk key can't be used (an alert). */
  keyless: Array<{ deviceId: string; why: `unreadable` | `missing` }>
  /** Devices whose host was lost before any backup, started on an empty disk
   *  (an alert: the lost host may still have the one with their work). */
  startedEmpty: string[]
  lostHosts: string[]
  fleet: { usedMb: number; totalMb: number; fraction: number; alert: boolean }
}

const MIN = 60_000
/** Nightly backups run in this UTC window (keep 7). */
export const BACKUP_WINDOW_UTC = { fromHour: 2, toHour: 6 }
/** A backup is due once the last one is this old (and the disk was used since). */
export const BACKUP_EVERY_MS = 20 * 60 * MIN

/** The FIRST backup of a disk does not wait for the night: it is due once the
 *  device suspends after its first use, at the latest this long into it. */
export const FIRST_BACKUP_AFTER_MS = 30 * MIN
/** A failed backup is not tried again sooner. */
export const BACKUP_RETRY_MS = 30 * MIN

/** Whether the guest of the device's disk never signed in. There is nothing on
 *  that disk, and a guest booted again has no install token: a restart starts
 *  over with a reset. Every other disk is kept; so is one that was sent work,
 *  whatever else it looks like (only the person's own reset replaces it). */
const neverSignedIn = (d: Pick<DeviceView, `step` | `signedIn` | `firstUseAt`>) =>
  !d.signedIn && d.firstUseAt === null && (d.step === `reserving` || d.step === `booting` || d.step === `signingIn`)

export function inBackupWindow(now: Date): boolean {
  const h = now.getUTCHours()
  return h >= BACKUP_WINDOW_UTC.fromHour && h < BACKUP_WINDOW_UTC.toHour
}

/** A host is lost once it was not heard from for `hostLostMinutes`. */
export function hostLost(host: Pick<HostView, `lastSeenAt`>, now: Date): boolean {
  return !host.lastSeenAt || now.getTime() - host.lastSeenAt.getTime() >= CLOUD_DEVICE.hostLostMinutes * MIN
}

const iso = (d: Date) => d.toISOString().replace(/\.\d{3}Z$/, `Z`)
const latest = (...dates: Array<Date | null>) =>
  dates.reduce<Date | null>((a, b) => (b && (!a || b > a) ? b : a), null)

export function reconcile(input: ReconcileInput): ReconcileOutput {
  const { now } = input
  const out: ReconcileOutput = {
    patches: new Map(),
    events: [],
    handled: [],
    deletions: [],
    commands: [],
    restoresFailed: [],
    keyless: [],
    startedEmpty: [],
    lostHosts: [],
    fleet: { usedMb: 0, totalMb: 0, fraction: 0, alert: false },
  }
  const hosts = new Map(input.hosts.map((h) => [h.id, h]))
  const lost = new Set(input.hosts.filter((h) => hostLost(h, now)).map((h) => h.id))
  // Hosts that take new VMs: active, heard from, connected here.
  const active = input.hosts.filter((h) => h.status === `active` && !lost.has(h.id))
  const open = active.filter((h) => h.connected)
  // The placement view, updated as this tick places.
  const placed: Array<PlacedVm & { id: string }> = input.devices.map((d) => ({
    id: d.id,
    hostId: d.hostId,
    tier: d.tier,
    state: d.state,
  }))
  const firstEvent = new Map<string, PendingEvent>()
  for (const e of input.events) if (!firstEvent.has(e.deviceId)) firstEvent.set(e.deviceId, e)
  const backupsPerHost = new Map<string, number>()
  for (const id of input.backingUp) {
    const h = input.devices.find((d) => d.id === id)?.hostId
    if (h) backupsPerHost.set(h, (backupsPerHost.get(h) ?? 0) + 1)
  }

  for (const device of input.devices) {
    const patch: DevicePatch = {}
    const cur = () => ({ ...device, ...patch }) as DeviceView
    const setPatch = (p: DevicePatch) => {
      Object.assign(patch, p)
      const view = placed.find((v) => v.id === device.id)!
      if (p.hostId !== undefined) view.hostId = p.hostId
      if (p.state !== undefined) view.state = p.state
    }
    const event = (kind: EventRow[`kind`], name: string, toState: CloudState | null, detail?: Record<string, unknown>) =>
      out.events.push({ deviceId: device.id, kind, name, fromState: device.state, toState, ...(detail ? { detail } : {}) })
    const system = (name: CloudEvent, detail?: Record<string, unknown>): boolean => {
      const next = transition(cur().state, name)
      event(`system`, name, next, detail)
      if (next) setPatch({ state: next })
      return next !== null
    }
    let command: PlannedCommand | null = null
    const send = (type: Exclude<PlannedCommand[`type`], `reset`>, hostId: string) => {
      command = { type, deviceId: device.id, hostId }
    }
    const sendReset = (eventId: string, hostId: string) => {
      command = { type: `reset`, deviceId: device.id, hostId, eventId }
    }
    const place = (): PlacementHost | null => firstFit(open, placed, device.tier)
    const fresh = (hostId: string): DevicePatch => ({
      hostId,
      vmState: null,
      queued: false,
      meterSeconds: 0,
      meterEgressBytes: 0,
      hostPeriodStart: cur().periodStart,
    })

    tick: {
      // ── deleted by its person: nothing else counts any more ──────────
      const deleted = input.events.find((e) => e.deviceId === device.id && e.name === `delete`)
      if (deleted) {
        out.deletions.push(device.id)
        out.handled.push(...input.events.filter((e) => e.deviceId === device.id).map((e) => e.id))
        break tick
      }
      // ── its key doesn't open ─────────────────────────────────────────
      // The key is there, the server just can't read it: whatever it did now
      // could cost the disk or the backups. The device stays as it is (a
      // running one runs on: suspended, it could not come back).
      if (device.diskKey === `unreadable`) {
        out.keyless.push({ deviceId: device.id, why: `unreadable` })
        break tick
      }
      // ── the host was lost ────────────────────────────────────────────
      if (device.hostId && lost.has(device.hostId)) {
        if (device.state === `running`) system(`hostLost`, { hostId: device.hostId })
        else if (device.state === `creating` || device.state === `resetting`) system(`failed`, { hostLost: device.hostId })
        else event(`system`, `hostLost`, null, { hostId: device.hostId })
        // Its disk is out of reach with the host: the next wake restores the
        // newest backup elsewhere (a creating/resetting disk had nothing to
        // keep; a crashed one has what was backed up).
        setPatch({
          hostId: null,
          vmState: null,
          restorePending:
            device.state === `running` || device.state === `suspended` || (device.state === `failed` && device.lastBackupAt !== null),
        })
        break tick
      }
      if (input.inflight.has(device.id)) break tick
      // A failed command's backoff; a person's restart or reset does not wait.
      const retry = input.retryAfter.get(device.id)
      const personal = firstEvent.get(device.id)?.name
      if (retry && retry > now && personal !== `restart` && personal !== `reset`) break tick

      // ── a new accounting period ──────────────────────────────────────
      if (Date.parse(periodEnd(iso(device.periodStart))) <= now.getTime()) {
        setPatch({ periodStart: now, activeSeconds: 0, egressBytes: 0 })
        event(`system`, `newPeriod`, null)
      }

      const host = device.hostId ? hosts.get(device.hostId) : undefined
      const connected = !!host?.connected

      // ── a restore whose result never came ────────────────────────────
      // Only `running` says it worked: a restore ends running. `suspended` is
      // an older copy the host kept (it refused the restore), never to be
      // taken for the device.
      if (device.restorePending && connected && device.vmState === `running`) {
        setPatch({ restorePending: false, restoreFailures: 0 })
      }
      const restoreLost = device.restorePending && (device.vmState === `failed` || device.vmState === `suspended`)

      // ── what only an action event can say ────────────────────────────
      const pending = firstEvent.get(device.id)
      if (pending) {
        // A reset takes the disk and the backups away: a running backup ends
        // first (the host would only wait for it, and its result is about the
        // old key).
        const resets = pending.name === `reset` || (pending.name === `restart` && device.vmState !== null && !restoreLost && (device.vmState === `failed` || neverSignedIn(device)))
        if (resets && device.hostId && input.backingUp.has(device.id)) break tick
        // A person's restart or reset starts the restore count over.
        if ((pending.name === `restart` || pending.name === `reset`) && device.restoreFailures > 0) {
          setPatch({ restoreFailures: 0, retryAt: null })
        }
        if (pending.name === `restart` && device.hostId) {
          if (!connected) break tick
          if (restoreLost) {
            // What failed is a restore: the backup is all there is, and a
            // reset would take it. Placed anew, it restores again (below).
            setPatch({ hostId: null, vmState: null })
          } else if (device.vmState === `failed`) {
            // Booted again on its disk. Only a person's reset replaces a disk
            // that was ever used.
            if (neverSignedIn(device)) sendReset(pending.id, device.hostId)
            else if (device.diskKey === `none`) out.keyless.push({ deviceId: device.id, why: `missing` })
            else command = { type: `resume`, deviceId: device.id, hostId: device.hostId, eventId: pending.id }
            break tick
          } else if (pending.resetLost === `unsure` && (device.vmState === `running` || device.vmState === `suspended`)) {
            // None, or any one, of the resets sent may have run, so the disk's
            // key is unknown: once more. Nobody uses that disk (the guest's
            // sign-in would have settled the request).
            sendReset(pending.id, device.hostId)
            break tick
          } else if (pending.resetLost && device.vmState !== null) {
            // No longer failed: that reset runs, or ran. The scheduler takes
            // it as answered once the VM is up (`handleRanResets`).
            break tick
          }
          if (!restoreLost && neverSignedIn(device) && (device.vmState === `running` || device.vmState === `suspended`)) {
            sendReset(pending.id, device.hostId)
            break tick
          }
          out.handled.push(pending.id)
          // Running: suspend, and the level rule resumes it. (Not one that
          // this restart already brought back.)
          if (device.vmState === `running` && !pending.resumeLost) {
            send(`suspend`, device.hostId)
            break tick
          }
        } else if (pending.name === `reset` && device.hostId && device.vmState) {
          if (!connected) break tick
          setPatch({ restorePending: false })
          sendReset(pending.id, device.hostId)
          break tick
        } else {
          // An unplaced reset is a create on a new disk (the level rule). The
          // key stays: a disk on the lost host and the backups still need it.
          if (pending.name === `reset`) setPatch({ restorePending: false, lastBackupAt: null })
          out.handled.push(pending.id)
        }
      }

      // ── level: converge the VM to the state ──────────────────────────
      const d = cur()
      switch (d.state) {
        case `creating`:
        case `resetting`: {
          if (!d.hostId) {
            const target = place()
            if (!target) {
              // Queued = no host anywhere has room (one with room that is
              // connected to another process places it there).
              const queued = firstFit(active, placed, device.tier) === null
              if (d.queued !== queued) setPatch({ queued })
              break tick
            }
            setPatch({ ...fresh(target.id), step: `booting` })
            send(`create`, target.id)
            break tick
          }
          if (!connected) break tick
          // Suspended: it booted, and its VMM ended before the host's answer
          // came. Below, a wake or (never signed in) a failure.
          if (d.vmState === `running` || d.vmState === `suspended`) {
            system(`booted`)
            setPatch({ lastActiveAt: now, ...(d.step === `reserving` || d.step === `booting` ? { step: `signingIn` } : {}) })
          } else if (d.vmState === `failed`) {
            system(`failed`, { vmState: d.vmState })
          } else if (d.vmState === null) {
            send(`create`, d.hostId)
          }
          break tick
        }
        case `running`: {
          if (!d.hostId) {
            if (d.restorePending && d.lastBackupAt && d.diskKey === `none`) {
              out.keyless.push({ deviceId: device.id, why: `missing` })
              break tick
            }
            const target = place()
            if (!target) break tick
            if (d.restorePending && d.lastBackupAt) {
              setPatch({ ...fresh(target.id), lastActiveAt: now })
              send(`restoreBackup`, target.id)
            } else {
              // Nothing to restore (no backup yet): a new disk, under the same
              // key (the lost host may still have the old one).
              event(`system`, `reset`, `resetting`, { reason: `noBackup` })
              if (d.restorePending) out.startedEmpty.push(device.id)
              setPatch({ state: `resetting`, step: `booting`, restorePending: false, lastBackupAt: null, ...fresh(target.id) })
              send(`create`, target.id)
            }
            break tick
          }
          if (!connected) break tick
          if (restoreLost) {
            // A failed restore whose result never came: counted and tried
            // again like one that said so (scheduler.ts `restoreFailed`).
            const failures = d.restoreFailures + 1
            const failed = { hostId: d.hostId, error: `no result`, failures }
            const verdict = restoreRetry(failures)
            setPatch({ hostId: null, vmState: null, restoreFailures: failures })
            if (verdict.verdict === `retry`) {
              const retryAt = new Date(now.getTime() + verdict.afterMinutes * MIN)
              setPatch({ retryAt })
              event(`host`, `restoreBackupFailed`, null, { ...failed, retryAt: retryAt.toISOString() })
            } else {
              setPatch({ retryAt: null })
              event(`host`, `restoreBackupFailed`, null, failed)
              system(`restoreFailed`, failed)
              out.restoresFailed.push({ deviceId: device.id, ...failed })
            }
            break tick
          }
          if (d.vmState === `suspended`) {
            if (d.diskKey === `none`) {
              out.keyless.push({ deviceId: device.id, why: `missing` })
              break tick
            }
            if (neverSignedIn(d)) {
              // Its token went with its memory: it can only start over.
              system(`crashed`)
              break tick
            }
            setPatch({ lastActiveAt: now })
            send(`resume`, d.hostId)
            break tick
          }
          if (d.vmState === `failed`) {
            system(`crashed`)
            break tick
          }
          if (d.vmState === null) {
            // The host lives but no longer has the VM: restore it.
            event(`host`, `vmMissing`, null, { hostId: d.hostId })
            setPatch({ hostId: null, restorePending: true })
            break tick
          }
          if (d.vmState !== `running`) break tick
          if (d.busySessions > 0) setPatch({ lastActiveAt: now })
          const lastActive = latest(patch.lastActiveAt ?? d.lastActiveAt, d.lastTurnAt, d.createdAt)!
          const due = suspendDue({
            state: d.state,
            tier: d.tier,
            busySessions: d.busySessions,
            lastActiveAt: lastActive.toISOString(),
            now: now.toISOString(),
            activeSeconds: d.activeSeconds,
          })
          if (due) {
            system(due)
            send(`suspend`, d.hostId)
          }
          break
        }
        case `suspended`: {
          if (!d.hostId || !connected) break tick
          if (d.vmState === `running`) {
            send(`suspend`, d.hostId)
            break tick
          }
          break
        }
        default:
          break tick
      }

      // ── the host's period, then the backup (the first, the nightly) ──
      const after = cur()
      if (!command && after.hostId && connected && after.vmState && after.vmState !== `failed`) {
        if (after.hostPeriodStart?.getTime() !== after.periodStart.getTime()) {
          send(`newPeriod`, after.hostId)
        }
      }
      if (
        !command &&
        after.hostId &&
        connected &&
        // (an older copy's backup would push out the ones to restore)
        !after.restorePending &&
        !input.backingUp.has(device.id) &&
        !(device.backupRetryAt && device.backupRetryAt > now) &&
        // (a deferred one waits for the suspend)
        !(device.backupDeferred && after.vmState === `running`) &&
        (after.vmState === `running` || after.vmState === `suspended`) &&
        (backupsPerHost.get(after.hostId) ?? 0) === 0
      ) {
        const deferred = device.backupDeferred && after.vmState === `suspended`
        const first =
          !after.lastBackupAt &&
          after.firstUseAt !== null &&
          (after.vmState === `suspended` || now.getTime() - after.firstUseAt.getTime() >= FIRST_BACKUP_AFTER_MS)
        const nightly =
          inBackupWindow(now) &&
          after.lastBackupAt !== null &&
          now.getTime() - after.lastBackupAt.getTime() >= BACKUP_EVERY_MS &&
          (after.lastActiveAt ?? after.createdAt) > after.lastBackupAt
        if (deferred || first || nightly) {
          if (after.diskKey === `none`) {
            out.keyless.push({ deviceId: device.id, why: `missing` })
          } else {
            backupsPerHost.set(after.hostId, 1)
            out.commands.push({ type: `backup`, deviceId: device.id, hostId: after.hostId })
          }
        }
      }
    }

    if (command) out.commands.push(command)
    if (Object.keys(patch).length > 0) out.patches.set(device.id, patch)
  }

  out.lostHosts = [...lost].filter((id) => input.devices.some((d) => d.hostId === id))
  const fleet = fleetRam(active, placed)
  out.fleet = { ...fleet, alert: fleet.totalMb > 0 && fleet.fraction >= CAPACITY_ALERT_FRACTION }
  return out
}

/** The name a VM's guest registers under. */
export const deviceName = (tier: CloudTier) => `Cloud ${CLOUD_TIERS[tier].label}`

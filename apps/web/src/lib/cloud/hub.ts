// #EXP-2366: the hosts' connections, in this process. A host's socket is
// anonymous until its `hello`: the host must be registered (`cloud_hosts`:
// its name and public key, not `disabled`) and the frame signed with that
// key; anything else closes the socket (4401). After the hello every frame
// is verified against the same key (protocol.ts). Commands go out with a
// `cmdId`; the host's `result` settles it. A socket that closes drops its
// pending commands: the reducer is level-based, the next tick re-derives
// what is still to do from the host's next report.
//
// The hub talks to the database through `HubStore` (the SQL one is in
// scheduler.ts) so the protocol is testable over a real socket without one.
import { randomUUID } from "node:crypto"
import {
  PROTOCOL_VERSION,
  freshTs,
  openEnvelope,
  verifyEnvelope,
  type AuditEvent,
  type HelloFrame,
  type HostCommand,
  type HostCommandBody,
  type MeterReport,
  type ResultFrame,
} from "./protocol"

export interface HostSocket {
  send(text: string): void
  close(code?: number, reason?: string): void
}

export type HostRecord = { id: string; publicKey: string; status: string }

/** A command waiting for its result. `meta` = what the store needs to
 *  apply it (the period a `newPeriod` moved to…). */
export type PendingCommand = {
  cmdId: string
  hostId: string
  deviceId: string
  type: HostCommandBody[`type`]
  sentAt: number
  meta?: Record<string, unknown>
}

/** A VM a host reports that is no longer the device's there. */
export type StaleVm = { vmId: string; command: `suspend` | `delete` }

export interface HubStore {
  hostByName(name: string): Promise<HostRecord | null>
  /** The hello: capacity, version, last seen, its VMs' states. */
  hello(hostId: string, frame: HelloFrame, now: Date): Promise<StaleVm[]>
  seen(hostId: string, now: Date): Promise<void>
  meters(hostId: string, reports: MeterReport[], now: Date): Promise<StaleVm[]>
  result(pending: PendingCommand, frame: ResultFrame, now: Date): Promise<void>
  audit(hostId: string, events: AuditEvent[], now: Date): Promise<void>
}

type Conn = {
  socket: HostSocket
  hostId: string | null
  publicKey: string | null
  lastTs: number | null
  /** Serializes this socket's frames (results before the next meters). */
  queue: Promise<void>
}

const CLOSE_UNAUTHORIZED = 4401
const HELLO_TIMEOUT_MS = 15_000
const CLOSE_REPLACED = 4000
/** A command whose result never came is dropped after this long (the
 *  level rule then sends what is still needed). */
export const COMMAND_TIMEOUT_MS = { default: 15 * 60_000, long: 6 * 60 * 60_000 }
const LONG: ReadonlySet<string> = new Set([`backup`, `restoreBackup`, `create`, `reset`])

export class CloudHostHub {
  private readonly conns = new Map<HostSocket, Conn>()
  private readonly byHost = new Map<string, Conn>()
  private readonly pending = new Map<string, PendingCommand>()
  /** The `sessionBusy` each VM last got on its current connection. */
  private readonly busySent = new Map<string, Map<string, boolean>>()
  /** Devices whose last command failed: the reducer waits (retryAfter). */
  readonly retryAfter = new Map<string, Date>()

  constructor(
    private readonly store: HubStore,
    private readonly opts: { now?: () => Date; onChange?: () => void; log?: (msg: string) => void } = {}
  ) {}

  private now(): Date {
    return this.opts.now?.() ?? new Date()
  }

  private log(msg: string) {
    ;(this.opts.log ?? ((m: string) => console.warn(`[cloud-hub] ${m}`)))(msg)
  }

  open(socket: HostSocket): void {
    const conn: Conn = { socket, hostId: null, publicKey: null, lastTs: null, queue: Promise.resolve() }
    this.conns.set(socket, conn)
    // A socket that never says hello does not stay.
    const timer = setTimeout(() => {
      if (this.conns.get(socket) === conn && !conn.hostId) this.reject(conn, `no hello`)
    }, HELLO_TIMEOUT_MS)
    ;(timer as { unref?: () => void }).unref?.()
  }

  /** One text frame; frames of a socket are handled in order. */
  message(socket: HostSocket, text: string): Promise<void> {
    const conn = this.conns.get(socket)
    if (!conn) return Promise.resolve()
    conn.queue = conn.queue.then(() => this.handle(conn, text)).catch((err: unknown) => {
      this.log(`frame failed: ${String(err)}`)
    })
    return conn.queue
  }

  close(socket: HostSocket): void {
    const conn = this.conns.get(socket)
    this.conns.delete(socket)
    if (!conn?.hostId || this.byHost.get(conn.hostId) !== conn) return
    this.byHost.delete(conn.hostId)
    this.busySent.delete(conn.hostId)
    for (const [id, p] of this.pending) if (p.hostId === conn.hostId) this.pending.delete(id)
  }

  connected(hostId: string): boolean {
    return this.byHost.has(hostId)
  }

  connectedHosts(): string[] {
    return [...this.byHost.keys()]
  }

  /** Devices with a command in flight (backups apart), after dropping the
   *  ones past their timeout. */
  inflight(): { commands: Set<string>; backups: Set<string> } {
    const now = this.now().getTime()
    const commands = new Set<string>()
    const backups = new Set<string>()
    for (const [id, p] of this.pending) {
      const limit = LONG.has(p.type) ? COMMAND_TIMEOUT_MS.long : COMMAND_TIMEOUT_MS.default
      if (now - p.sentAt > limit) {
        this.pending.delete(id)
        continue
      }
      if (p.type === `sessionBusy`) continue
      ;(p.type === `backup` ? backups : commands).add(p.deviceId)
    }
    return { commands, backups }
  }

  /** Send a command; false = the host is not connected here. */
  send(hostId: string, deviceId: string, body: HostCommandBody, meta?: Record<string, unknown>): boolean {
    const conn = this.byHost.get(hostId)
    if (!conn) return false
    const cmdId = randomUUID()
    const command = { ...body, cmdId } as HostCommand
    this.pending.set(cmdId, { cmdId, hostId, deviceId, type: body.type, sentAt: this.now().getTime(), meta })
    try {
      conn.socket.send(JSON.stringify(command))
    } catch (err) {
      this.pending.delete(cmdId)
      this.log(`send to ${hostId} failed: ${String(err)}`)
      return false
    }
    return true
  }

  /** Tell the host whether a session of the VM is busy, on a change (and
   *  once after every connect): the miner watchdog's exemption (#EXP-2367). */
  syncBusy(hostId: string, vmId: string, busy: boolean): void {
    const sent = this.busySent.get(hostId)
    if (!sent || sent.get(vmId) === busy) return
    if (this.send(hostId, vmId, { type: `sessionBusy`, vmId, busy })) sent.set(vmId, busy)
  }

  private reject(conn: Conn, reason: string) {
    this.log(`refused a host frame: ${reason}`)
    conn.socket.close(CLOSE_UNAUTHORIZED, reason)
    this.close(conn.socket)
  }

  private async handle(conn: Conn, text: string): Promise<void> {
    const opened = openEnvelope(text)
    if (!opened.ok) return this.reject(conn, opened.reason)
    const { frame, env } = opened
    const now = this.now()
    if (!conn.hostId) {
      if (frame.type !== `hello`) return this.reject(conn, `hello first`)
      if (frame.protocol !== PROTOCOL_VERSION) return this.reject(conn, `protocol ${frame.protocol}`)
      const host = await this.store.hostByName(frame.hostId)
      if (!host || host.status === `disabled`) return this.reject(conn, `unknown host`)
      // The key is the one registered, never the one the frame claims.
      if (host.publicKey.toLowerCase() !== frame.publicKey.toLowerCase()) return this.reject(conn, `wrong key`)
      if (!verifyEnvelope(host.publicKey, env)) return this.reject(conn, `bad signature`)
      if (!freshTs(env.ts, now.getTime(), null)) return this.reject(conn, `stale frame`)
      const previous = this.byHost.get(host.id)
      if (previous && previous !== conn) {
        previous.socket.close(CLOSE_REPLACED, `replaced`)
        this.close(previous.socket)
      }
      conn.hostId = host.id
      conn.publicKey = host.publicKey
      conn.lastTs = env.ts
      // Connected only once the hello is stored: placement reads its capacity.
      const stale = await this.store.hello(host.id, frame, now)
      if (this.conns.get(conn.socket) !== conn) return
      this.byHost.set(host.id, conn)
      this.busySent.set(host.id, new Map())
      this.sendStale(host.id, stale)
      this.opts.onChange?.()
      return
    }
    if (!verifyEnvelope(conn.publicKey!, env)) return this.reject(conn, `bad signature`)
    if (!freshTs(env.ts, now.getTime(), conn.lastTs)) return this.reject(conn, `stale frame`)
    conn.lastTs = env.ts
    const hostId = conn.hostId
    switch (frame.type) {
      case `hello`:
        return this.reject(conn, `second hello`)
      case `result`: {
        await this.store.seen(hostId, now)
        const pending = this.pending.get(frame.cmdId)
        if (!pending || pending.hostId !== hostId) return
        this.pending.delete(frame.cmdId)
        if (pending.type === `sessionBusy`) {
          if (!frame.ok) this.busySent.get(hostId)?.delete(pending.deviceId)
          return
        }
        // A stale copy (a VM that moved away while its host was lost, or a
        // deleted device's): nothing of the device's to write.
        if (pending.meta?.stale) {
          if (!frame.ok) this.log(`stale ${pending.type} of ${pending.deviceId} on ${hostId}: ${frame.error}`)
          return
        }
        if (frame.ok) this.retryAfter.delete(pending.deviceId)
        else if (!frame.error?.startsWith(`deferred:`)) this.retryAfter.set(pending.deviceId, new Date(now.getTime() + 10 * 60_000))
        await this.store.result(pending, frame, now)
        this.opts.onChange?.()
        return
      }
      case `meters`: {
        const stale = await this.store.meters(hostId, frame.reports, now)
        this.sendStale(hostId, stale)
        return
      }
      case `audit`:
        await this.store.seen(hostId, now)
        await this.store.audit(hostId, frame.events, now)
        return
    }
  }

  private sendStale(hostId: string, stale: StaleVm[]) {
    for (const vm of stale) {
      const busy = [...this.pending.values()].some((p) => p.deviceId === vm.vmId && p.type !== `sessionBusy`)
      if (!busy) this.send(hostId, vm.vmId, { type: vm.command, vmId: vm.vmId }, { stale: true })
    }
  }
}

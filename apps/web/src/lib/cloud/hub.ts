// #EXP-2366: the hosts' connections, in this process. A host's socket is
// anonymous until its `hello`: the host must be registered (`cloud_hosts`:
// its name and public key, not `disabled`) and the frame signed with that
// key; anything else closes the socket (4401). After the hello every frame
// is verified against the same key (protocol.ts).
//
// MANY PROCESSES: commands are rows (`cloud_host_commands`), enqueued by
// whichever process reconciles; the process holding the host's socket
// claims them (`HubStore.claim`) on its tick, on `NOTIFY
// cloud_host_commands` (listen.ts) and right after its own enqueue, signs
// each with the server key over the connection's hello nonce and a rising
// `seq`, and sends it. The host's `result` settles the row. A socket that
// closes settles its claimed rows (`disconnected`): the reducer is
// level-based, the next tick re-derives what is still to do.
//
// ONE HELLO OR GOODBYE of a host at a time (`inTurn`, #EXP-3021): both are
// several writes, and `connected_to` names the process, not the connection.
// Interleaved, an old connection's goodbye cleared the mark of the host's
// new connection to the same process.
//
// The hub talks to the database through `HubStore` (the SQL one is in
// scheduler.ts) so the protocol is testable over a real socket without one.
import { randomUUID } from "node:crypto"
import {
  PROTOCOL_VERSION,
  freshTs,
  openEnvelope,
  sealCommand,
  verifyEnvelope,
  type AuditEvent,
  type HelloFrame,
  type HostCommand,
  type HostCommandBody,
  type MeterReport,
  type ResultFrame,
  type ServerSigner,
} from "./protocol"

export interface HostSocket {
  send(text: string): void
  close(code?: number, reason?: string): void
}

export type HostRecord = { id: string; publicKey: string; status: string }

/** An open command row. `meta` = what the store needs to apply its result
 *  (the period a `newPeriod` moved to, a `sessionBusy`'s value…). */
export type PendingCommand = {
  cmdId: string
  hostId: string
  deviceId: string
  type: HostCommandBody[`type`]
  meta?: Record<string, unknown> | null
  stale?: boolean
}

/** A claimed row with its body (secrets filled in) ready to sign and send. */
export type ClaimedCommand = PendingCommand & { body: HostCommandBody }

/** A command to queue for a host. */
export type CommandRequest = {
  hostId: string
  deviceId: string
  type: HostCommandBody[`type`]
  meta?: Record<string, unknown>
  stale?: boolean
}

/** A VM a host reports that is no longer the device's there. */
export type StaleVm = { vmId: string; command: `suspend` }

export interface HubStore {
  hostByName(name: string): Promise<HostRecord | null>
  /** The hello: capacity, version, last seen, its VMs' states; the host is
   *  now this process's (`connected_to`), what an older connection had
   *  claimed is settled, `sessionBusy` is sent anew. */
  hello(hostId: string, frame: HelloFrame, now: Date, processId: string): Promise<StaleVm[]>
  /** The socket closed: this process's claimed rows settle, the host is
   *  nobody's (unless another process took it meanwhile). */
  disconnect(hostId: string, processId: string, now: Date): Promise<void>
  seen(hostId: string, now: Date): Promise<void>
  /** Also takes the host back when it is nobody's: another process's late
   *  goodbye may have cleared this one's mark. */
  meters(hostId: string, processId: string, reports: MeterReport[], now: Date): Promise<StaleVm[]>
  /** Queue commands (a duplicate of an open one is dropped); wakes the
   *  process holding the host (NOTIFY). Returns how many were queued. */
  enqueue(commands: CommandRequest[], now: Date): Promise<number>
  /** Claim the open rows of these hosts for this process, oldest first. */
  claim(hostIds: string[], processId: string, now: Date): Promise<ClaimedCommand[]>
  /** The host's result: settles the row (only one this process claimed)
   *  and applies it; null = no such open row (late, or settled). */
  result(hostId: string, processId: string, frame: ResultFrame, now: Date): Promise<PendingCommand | null>
  audit(hostId: string, events: AuditEvent[], now: Date): Promise<void>
}

type Conn = {
  socket: HostSocket
  hostId: string | null
  publicKey: string | null
  lastTs: number | null
  /** The hello's nonce: every command to this connection is signed over it. */
  nonce: string | null
  seq: number
  /** Serializes this socket's frames (results before the next meters). */
  queue: Promise<void>
}

const CLOSE_UNAUTHORIZED = 4401
const HELLO_TIMEOUT_MS = 15_000
const CLOSE_REPLACED = 4000
/** A claimed command whose result never came is settled after this long
 *  (the level rule then sends what is still needed). */
export const COMMAND_TIMEOUT_MS = { default: 15 * 60_000, long: 6 * 60 * 60_000 }
export const LONG_COMMANDS: ReadonlySet<string> = new Set([`backup`, `restoreBackup`, `create`, `reset`])
/** How often a process with hosts claims their commands without a NOTIFY. */
export const CLAIM_TICK_MS = 5_000

export type HubOptions = {
  now?: () => Date
  onChange?: () => void
  log?: (msg: string) => void
  /** The server's command key; null = hosts cannot be commanded (refused). */
  signer: ServerSigner | null
  /** This process's id in `connected_to` / `claimed_by`. */
  processId?: string
  /** The claim tick (0 = none: tests pump by hand or by NOTIFY). */
  tickMs?: number
  /** Subscribe to the enqueue NOTIFY (a host id per call); returns a stop. */
  listen?: (onHost: (hostId: string) => void) => () => void
}

export class CloudHostHub {
  readonly processId: string
  private readonly conns = new Map<HostSocket, Conn>()
  private readonly byHost = new Map<string, Conn>()
  /** The last hello or goodbye of each host, until it is written. */
  private readonly turns = new Map<string, Promise<void>>()
  private pumping: Promise<void> | null = null
  private pumpAgain = false
  private timer: ReturnType<typeof setInterval> | null = null
  private unlisten: (() => void) | null = null

  constructor(
    private readonly store: HubStore,
    private readonly opts: HubOptions
  ) {
    this.processId = opts.processId ?? randomUUID()
  }

  private now(): Date {
    return this.opts.now?.() ?? new Date()
  }

  private log(msg: string) {
    ;(this.opts.log ?? ((m: string) => console.warn(`[cloud-hub] ${m}`)))(msg)
  }

  /** Start the claim tick and the NOTIFY listener (once, on the first host). */
  private start() {
    if (this.timer || this.unlisten) return
    const tick = this.opts.tickMs ?? CLAIM_TICK_MS
    if (tick > 0) {
      this.timer = setInterval(() => void this.pump(), tick)
      ;(this.timer as { unref?: () => void }).unref?.()
    }
    this.unlisten = this.opts.listen?.((hostId) => {
      if (this.byHost.has(hostId)) void this.pump()
    }) ?? null
  }

  /** Stop the tick and the listener (tests, shutdown). */
  stop(): void {
    if (this.timer) clearInterval(this.timer)
    this.timer = null
    this.unlisten?.()
    this.unlisten = null
  }

  open(socket: HostSocket): void {
    const conn: Conn = { socket, hostId: null, publicKey: null, lastTs: null, nonce: null, seq: 0, queue: Promise.resolve() }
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
    const hostId = conn.hostId
    this.byHost.delete(hostId)
    // After its frames: a result already on the way settles first.
    void conn.queue
      .then(() =>
        this.inTurn(hostId, async () => {
          if (!this.byHost.has(hostId)) await this.store.disconnect(hostId, this.processId, this.now())
        })
      )
      .catch((err: unknown) => this.log(`disconnect of ${hostId} failed: ${String(err)}`))
  }

  /** Run after the host's earlier hellos and goodbyes are written. */
  private inTurn<T>(hostId: string, run: () => Promise<T>): Promise<T> {
    const result = (this.turns.get(hostId) ?? Promise.resolve()).then(run)
    const done = result.then(
      () => {},
      () => {}
    )
    this.turns.set(hostId, done)
    void done.then(() => {
      if (this.turns.get(hostId) === done) this.turns.delete(hostId)
    })
    return result
  }

  connected(hostId: string): boolean {
    return this.byHost.has(hostId)
  }

  connectedHosts(): string[] {
    return [...this.byHost.keys()]
  }

  /** Queue commands (any process); delivered at once when the host is here. */
  async enqueue(commands: CommandRequest[]): Promise<number> {
    if (commands.length === 0) return 0
    const queued = await this.store.enqueue(commands, this.now())
    if (queued > 0 && commands.some((c) => this.byHost.has(c.hostId))) await this.pump()
    return queued
  }

  /** Claim and send the open commands of the hosts connected here;
   *  coalesced (a call during a pass runs one more pass after it). */
  pump(): Promise<void> {
    if (this.pumping) {
      this.pumpAgain = true
      return this.pumping
    }
    this.pumping = (async () => {
      do {
        this.pumpAgain = false
        const hosts = this.connectedHosts()
        if (hosts.length === 0) break
        const claimed = await this.store.claim(hosts, this.processId, this.now())
        for (const cmd of claimed) this.deliver(cmd)
      } while (this.pumpAgain)
    })()
      .catch((err: unknown) => this.log(`claim failed: ${String(err)}`))
      .finally(() => {
        this.pumping = null
      })
    return this.pumping
  }

  private deliver(cmd: ClaimedCommand) {
    const conn = this.byHost.get(cmd.hostId)
    if (!conn?.nonce || !this.opts.signer) return
    conn.seq += 1
    const command = { ...cmd.body, cmdId: cmd.cmdId } as HostCommand
    try {
      conn.socket.send(sealCommand(this.opts.signer, command, conn.nonce, conn.seq, this.now().getTime()))
    } catch (err) {
      // The row stays claimed: the close settles it, else its timeout.
      this.log(`send to ${cmd.hostId} failed: ${String(err)}`)
    }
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
      // Without the server key no command could reach it: refuse, loudly.
      if (!this.opts.signer) return this.reject(conn, `CLOUD_HOST_SIGNING_KEY is not set`)
      const host = await this.store.hostByName(frame.hostId)
      if (!host || host.status === `disabled`) return this.reject(conn, `unknown host`)
      // The key is the one registered, never the one the frame claims.
      if (host.publicKey.toLowerCase() !== frame.publicKey.toLowerCase()) return this.reject(conn, `wrong key`)
      if (!verifyEnvelope(host.publicKey, env)) return this.reject(conn, `bad signature`)
      if (!freshTs(env.ts, now.getTime(), null)) return this.reject(conn, `stale frame`)
      const stale = await this.inTurn(host.id, async () => {
        // Closed while it waited: nothing was written for it.
        if (this.conns.get(conn.socket) !== conn) return null
        const previous = this.byHost.get(host.id)
        if (previous) {
          previous.socket.close(CLOSE_REPLACED, `replaced`)
          this.conns.delete(previous.socket)
          this.byHost.delete(host.id)
        }
        const vms = await this.store.hello(host.id, frame, now, this.processId)
        // Connected only once the hello is written, and only if the socket
        // is still open (it may have closed while the store wrote).
        if (this.conns.get(conn.socket) !== conn) {
          await this.store.disconnect(host.id, this.processId, this.now())
          return null
        }
        conn.hostId = host.id
        conn.publicKey = host.publicKey
        conn.lastTs = env.ts
        conn.nonce = frame.nonce.toLowerCase()
        this.byHost.set(host.id, conn)
        return vms
      })
      if (!stale) return
      this.start()
      await this.enqueueStale(host.id, stale)
      await this.pump()
      this.opts.onChange?.()
      return
    }
    if (!verifyEnvelope(conn.publicKey!, env)) return this.reject(conn, `bad signature`)
    if (!freshTs(env.ts, now.getTime(), conn.lastTs)) return this.reject(conn, `stale frame`)
    conn.lastTs = env.ts
    const hostId = conn.hostId
    // A newer connection's hello said what the host has now; what the old
    // one still had queued is older than that.
    const current = this.byHost.get(hostId)
    if (current && current !== conn) return
    switch (frame.type) {
      case `hello`:
        return this.reject(conn, `second hello`)
      case `result`: {
        await this.store.seen(hostId, now)
        const settled = await this.store.result(hostId, this.processId, frame, now)
        if (!settled) return
        if (settled.stale && !frame.ok) this.log(`stale ${settled.type} of ${settled.deviceId} on ${hostId}: ${frame.error}`)
        if (!settled.stale && settled.type !== `sessionBusy`) this.opts.onChange?.()
        return
      }
      case `meters`: {
        const stale = await this.store.meters(hostId, this.processId, frame.reports, now)
        await this.enqueueStale(hostId, stale)
        return
      }
      case `audit`:
        await this.store.seen(hostId, now)
        await this.store.audit(hostId, frame.events, now)
        return
    }
  }

  private async enqueueStale(hostId: string, stale: StaleVm[]) {
    if (stale.length === 0) return
    await this.enqueue(stale.map((vm) => ({ hostId, deviceId: vm.vmId, type: vm.command, stale: true })))
  }
}

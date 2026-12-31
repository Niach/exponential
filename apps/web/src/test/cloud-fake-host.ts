// #EXP-2366: a fake `exponential-cloud-host` for the scheduler's tests: a
// real WebSocket client that signs every frame like the daemon
// (crates/cloud-host/src/protocol.rs: ed25519 over `payload + "\n" + ts`)
// and a toy VM table that answers the commands like `client.rs::apply`.
// Like the daemon's `CommandGate` it takes only commands signed by the
// server key over its hello's nonce, fresh, with a rising seq; anything
// else lands in `refused`.
// `serveHub` puts a hub behind a real WebSocket server (the `ws` package;
// production binds the same hub to Bun's sockets).
import { generateKeyPairSync, randomBytes, sign, type KeyObject } from "node:crypto"
import { WebSocket, WebSocketServer } from "ws"
import type { CloudHostHub, HostSocket } from "@/lib/cloud/hub"
import { CLOCK_SKEW_MS, PROTOCOL_VERSION, serverSigner, verifyCommand, type HostCommand, type ServerEnvelope, type ServerSigner, type VmState } from "@/lib/cloud/protocol"

/** A server key for tests (a fixed seed: the hub signs, the fake checks). */
export const TEST_SIGNER: ServerSigner = serverSigner(`5e`.repeat(32))

export async function serveHub(hub: CloudHostHub): Promise<{ url: string; close: () => Promise<void> }> {
  const server = new WebSocketServer({ port: 0, host: `127.0.0.1` })
  await new Promise<void>((resolve) => server.once(`listening`, () => resolve()))
  server.on(`connection`, (ws) => {
    const socket: HostSocket = { send: (text) => ws.send(text), close: (code, reason) => ws.close(code, reason) }
    hub.open(socket)
    ws.on(`message`, (data) => void hub.message(socket, data.toString()))
    ws.on(`close`, () => hub.close(socket))
  })
  const { port } = server.address() as { port: number }
  return {
    url: `ws://127.0.0.1:${port}/api/cloud-hosts/ws`,
    close: () =>
      new Promise<void>((resolve) => {
        for (const client of server.clients) client.terminate()
        server.close(() => resolve())
      }),
  }
}

export type FakeVm = { state: VmState; runningSeconds: number; egressBytes: number; diskKey: string; backups: number }

export class FakeHost {
  readonly publicKeyHex: string
  private readonly privateKey: KeyObject
  ws: WebSocket | null = null
  readonly vms = new Map<string, FakeVm>()
  readonly received: HostCommand[] = []
  /** Raw command frames as they came (replay tests). */
  readonly frames: string[] = []
  /** Frames the gate refused, with why. */
  readonly refused: string[] = []
  /** The server key it pins (`serverPublicKey`). */
  serverKey = TEST_SIGNER.publicKeyHex
  nonce = ``
  private lastSeq = 0
  readonly busy = new Map<string, boolean>()
  closedWith: { code: number; reason: string } | null = null
  /** Set to make the next command of this type fail with this error. */
  failNext: Partial<Record<HostCommand[`type`], string>> = {}
  /** false = commands are recorded, not answered (`answer` later). */
  autoAnswer = true
  clock: () => number = () => Date.now()
  private waiters: Array<{ match: (c: HostCommand) => boolean; resolve: (c: HostCommand) => void }> = []

  constructor(readonly name: string) {
    const { publicKey, privateKey } = generateKeyPairSync(`ed25519`)
    this.privateKey = privateKey
    // The raw 32 bytes are the SPKI DER's tail.
    this.publicKeyHex = publicKey.export({ format: `der`, type: `spki` }).subarray(-32).toString(`hex`)
  }

  async connect(url: string, opts: { hello?: boolean; claimKey?: string } = {}): Promise<void> {
    const ws = new WebSocket(url)
    this.ws = ws
    // A fresh nonce and seq per connection, like the daemon.
    this.nonce = randomBytes(32).toString(`hex`)
    this.lastSeq = 0
    ws.on(`message`, (data) => {
      const cmd = this.gate(data.toString())
      if (cmd) this.onCommand(cmd)
    })
    ws.on(`close`, (code, reason) => {
      this.closedWith = { code, reason: reason.toString() }
    })
    await new Promise<void>((resolve, reject) => {
      ws.once(`open`, () => resolve())
      ws.once(`error`, reject)
    })
    if (opts.hello !== false) {
      this.send({
        type: `hello`,
        hostId: this.name,
        protocol: PROTOCOL_VERSION,
        version: `0.1.0`,
        publicKey: opts.claimKey ?? this.publicKeyHex,
        nonce: this.nonce,
        capacity: { vcpu: 16, ramMb: 64 * 1024, diskGb: 1000 },
        vms: [...this.vms].map(([vmId, vm]) => ({ vmId, state: vm.state })),
      })
    }
  }

  /** The daemon's `CommandGate`: signed, fresh, never replayed. */
  gate(text: string): HostCommand | null {
    this.frames.push(text)
    let env: ServerEnvelope
    try {
      env = JSON.parse(text) as ServerEnvelope
    } catch {
      this.refused.push(`not json`)
      return null
    }
    if (typeof env.payload !== `string` || typeof env.seq !== `number` || typeof env.sig !== `string`) {
      this.refused.push(`unsigned`)
      return null
    }
    if (!verifyCommand(this.serverKey, env, this.nonce)) {
      this.refused.push(`bad signature`)
      return null
    }
    if (Math.abs(this.clock() - env.ts) > CLOCK_SKEW_MS) {
      this.refused.push(`stale`)
      return null
    }
    if (env.seq <= this.lastSeq) {
      this.refused.push(`replayed`)
      return null
    }
    this.lastSeq = env.seq
    return JSON.parse(env.payload) as HostCommand
  }

  /** Sign and send a frame (`ts` / `sig` overrides for the refusal tests). */
  send(frame: Record<string, unknown>, opts: { ts?: number; sigFrom?: KeyObject; tamper?: boolean } = {}): void {
    const payload = JSON.stringify(frame)
    const ts = opts.ts ?? this.clock()
    const sig = sign(null, Buffer.from(`${payload}\n${ts}`), opts.sigFrom ?? this.privateKey).toString(`hex`)
    this.ws!.send(JSON.stringify({ payload: opts.tamper ? payload.replace(`}`, `,"x":1}`) : payload, ts, sig }))
  }

  meters(): void {
    this.send({
      type: `meters`,
      reports: [...this.vms].map(([vmId, vm]) => ({
        vmId,
        state: vm.state,
        runningSeconds: vm.runningSeconds,
        egressBytes: vm.egressBytes,
        cpuUsec: null,
        throttled: false,
      })),
    })
  }

  /** The next command (of a type), received or still to come. */
  next(type?: HostCommand[`type`], timeoutMs = 3000): Promise<HostCommand> {
    const match = (c: HostCommand) => !type || c.type === type
    const seen = this.received.find(match)
    if (seen) {
      this.received.splice(this.received.indexOf(seen), 1)
      return Promise.resolve(seen)
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`${this.name}: no ${type ?? `command`} within ${timeoutMs} ms`)), timeoutMs)
      this.waiters.push({
        match,
        resolve: (c) => {
          clearTimeout(timer)
          resolve(c)
        },
      })
    })
  }

  close(): void {
    this.ws?.close()
  }

  private onCommand(cmd: HostCommand) {
    if (cmd.type === `sessionBusy`) this.busy.set(cmd.vmId, cmd.busy)
    const waiter = this.waiters.find((w) => w.match(cmd))
    if (waiter) {
      this.waiters.splice(this.waiters.indexOf(waiter), 1)
      waiter.resolve(cmd)
    } else {
      this.received.push(cmd)
    }
    if (this.autoAnswer) this.answer(cmd)
  }

  /** Apply a command to the toy VM table and send its result. */
  answer(cmd: HostCommand): void {
    const fail = this.failNext[cmd.type]
    if (fail) {
      delete this.failNext[cmd.type]
      this.send({ type: `result`, cmdId: cmd.cmdId, ok: false, error: fail, state: null })
      return
    }
    const vm = this.vms.get(cmd.vmId)
    let state: VmState | null = vm?.state ?? null
    let backup: Record<string, unknown> | undefined
    switch (cmd.type) {
      case `create`:
        // Like the daemon: a disk is never overwritten.
        if (vm) {
          this.send({ type: `result`, cmdId: cmd.cmdId, ok: false, error: `vm ${cmd.vmId} exists`, state: null })
          return
        }
        this.vms.set(cmd.vmId, { state: `running`, runningSeconds: 0, egressBytes: 0, diskKey: cmd.diskKey, backups: 0 })
        state = `running`
        break
      case `restoreBackup`:
        this.vms.set(cmd.vmId, { state: `running`, runningSeconds: 0, egressBytes: 0, diskKey: cmd.diskKey, backups: 1 })
        state = `running`
        break
      case `suspend`:
        if (vm) vm.state = state = `suspended`
        break
      case `resume`:
        if (vm) vm.state = state = `running`
        break
      case `reset`:
        if (vm) Object.assign(vm, { state: `running`, diskKey: cmd.diskKey, backups: 0 })
        state = `running`
        break
      case `delete`:
        this.vms.delete(cmd.vmId)
        state = null
        break
      case `newPeriod`:
        if (vm) Object.assign(vm, { runningSeconds: 0, egressBytes: 0 })
        break
      case `backup`:
        if (vm) vm.backups += 1
        backup = { snapshotId: `snap${vm?.backups ?? 0}`, atMs: this.clock(), dataAdded: 10, totalBytes: 100, keep: 7 }
        break
      default:
        break
    }
    this.send({ type: `result`, cmdId: cmd.cmdId, ok: true, error: null, state, ...(backup ? { backup } : {}) })
  }
}

/** Wait until `check` holds (the socket is asynchronous). */
export async function until(check: () => boolean | Promise<boolean>, timeoutMs = 3000): Promise<void> {
  const end = Date.now() + timeoutMs
  while (!(await check())) {
    if (Date.now() > end) throw new Error(`condition not met within ${timeoutMs} ms`)
    await new Promise((r) => setTimeout(r, 10))
  }
}

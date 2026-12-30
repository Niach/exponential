// @vitest-environment node
// #EXP-2366: the host protocol over a REAL WebSocket, a fake host signing
// its frames like the daemon and checking the server's like its
// `CommandGate`, an in-memory store: who may connect (the registered key, a
// valid signature, a fresh clock), signed commands out (queued, claimed,
// sent) and results back, meters, audit, the stale copies.
import { generateKeyPairSync, randomUUID } from "node:crypto"
import { afterEach, describe, expect, it } from "vitest"
import { FakeHost, serveHub, TEST_SIGNER, until } from "@/test/cloud-fake-host"
import { CloudHostHub, type ClaimedCommand, type CommandRequest, type HubStore, type PendingCommand, type StaleVm } from "./hub"
import {
  openEnvelope,
  sealCommand,
  serverSigner,
  verifyCommand,
  verifyEnvelope,
  type AuditEvent,
  type HostCommandBody,
  type MeterReport,
  type ResultFrame,
  type ServerEnvelope,
} from "./protocol"

type Row = CommandRequest & { cmdId: string; claimedBy: string | null; handled: boolean }

function memoryStore(hosts: Record<string, { id: string; publicKey: string; status?: string }>) {
  const log = {
    hellos: [] as string[],
    disconnects: [] as string[],
    meters: [] as MeterReport[][],
    results: [] as Array<{ pending: PendingCommand; frame: ResultFrame }>,
    audits: [] as AuditEvent[][],
    stale: [] as StaleVm[],
    rows: [] as Row[],
    /** `connected_to` of each host. */
    marks: {} as Record<string, string | null>,
  }
  /** Awaited in the middle of a store write (tests hold it there). */
  const hold: { hello?: () => Promise<void>; disconnect?: () => Promise<void> } = {}
  const body = (r: Row): HostCommandBody =>
    r.type === `create`
      ? { type: `create`, vmId: r.deviceId, tier: `s`, imageVersion: `v1`, deviceName: `Cloud S`, installToken: `expi_x`, diskKey: `00` }
      : ({ type: r.type, vmId: r.deviceId, ...(r.meta ?? {}) } as HostCommandBody)
  const store: HubStore = {
    async hostByName(name) {
      const h = hosts[name]
      return h ? { id: h.id, publicKey: h.publicKey, status: h.status ?? `active` } : null
    },
    async hello(hostId, _frame, _now, processId) {
      log.hellos.push(hostId)
      log.marks[hostId] = processId
      await hold.hello?.()
      return log.stale.splice(0)
    },
    async disconnect(hostId, processId) {
      log.disconnects.push(hostId)
      for (const r of log.rows) if (r.hostId === hostId && r.claimedBy === processId) r.handled = true
      await hold.disconnect?.()
      if (log.marks[hostId] === processId) log.marks[hostId] = null
    },
    async seen() {},
    async meters(_hostId, _processId, reports) {
      log.meters.push(reports)
      return []
    },
    async enqueue(commands) {
      let n = 0
      for (const c of commands) {
        // At most one open command per device (the partial unique index).
        if (log.rows.some((r) => !r.handled && r.deviceId === c.deviceId && r.type !== `sessionBusy` && !r.stale && !c.stale)) continue
        log.rows.push({ ...c, cmdId: randomUUID(), claimedBy: null, handled: false })
        n += 1
      }
      return n
    },
    async claim(hostIds, processId) {
      const out: ClaimedCommand[] = []
      for (const r of log.rows) {
        if (r.handled || r.claimedBy || !hostIds.includes(r.hostId)) continue
        r.claimedBy = processId
        out.push({ cmdId: r.cmdId, hostId: r.hostId, deviceId: r.deviceId, type: r.type, meta: r.meta, stale: r.stale, body: body(r) })
      }
      return out
    },
    async result(hostId, processId, frame) {
      const r = log.rows.find((x) => x.cmdId === frame.cmdId && x.hostId === hostId && x.claimedBy === processId && !x.handled)
      if (!r) return null
      r.handled = true
      const pending: PendingCommand = { cmdId: r.cmdId, hostId, deviceId: r.deviceId, type: r.type, meta: r.meta, stale: r.stale }
      if (!r.stale) log.results.push({ pending, frame })
      return pending
    },
    async audit(_hostId, events) {
      log.audits.push(events)
    },
  }
  const open = () => log.rows.filter((r) => !r.handled)
  return { store, log, open, hold }
}

const cleanups: Array<() => Promise<void> | void> = []
afterEach(async () => {
  for (const c of cleanups.splice(0)) await c()
})

async function setup(opts: { status?: string; signer?: null } = {}) {
  const host = new FakeHost(`hel-1`)
  const { store, log, open, hold } = memoryStore({ "hel-1": { id: `h1`, publicKey: host.publicKeyHex, status: opts.status } })
  const hub = new CloudHostHub(store, { log: () => {}, signer: opts.signer === null ? null : TEST_SIGNER, tickMs: 0 })
  const server = await serveHub(hub)
  cleanups.push(() => host.close(), () => server.close(), () => hub.stop())
  return { host, hub, log, open, hold, url: server.url }
}

describe(`the envelope`, () => {
  it(`verifies the daemon's signature and nothing else`, () => {
    const host = new FakeHost(`x`)
    let sent = ``
    host.ws = { send: (t: string) => (sent = t) } as never
    host.send({ type: `meters`, reports: [] }, { ts: 42 })
    const opened = openEnvelope(sent)
    expect(opened.ok).toBe(true)
    if (!opened.ok) return
    expect(opened.env.payload).toBe(`{"type":"meters","reports":[]}`)
    expect(verifyEnvelope(host.publicKeyHex, opened.env)).toBe(true)
    expect(verifyEnvelope(host.publicKeyHex, { ...opened.env, ts: 43 })).toBe(false)
    expect(verifyEnvelope(new FakeHost(`y`).publicKeyHex, opened.env)).toBe(false)
    expect(openEnvelope(`{"payload":"{}","ts":1,"sig":"00"}`).ok).toBe(false)
  })
})

describe(`a host's connection`, () => {
  it(`a registered host's signed hello connects it`, async () => {
    const { host, hub, log, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    expect(log.hellos).toEqual([`h1`])
  })

  it.each([
    [`an unknown host`, { name: `nope` }],
    [`a key other than the registered one`, { claimKey: `ab`.repeat(32) }],
    [`a signature by another key`, { otherSigner: true }],
    [`a tampered payload`, { tamper: true }],
    [`a clock ten minutes off`, { ts: Date.now() - 10 * 60_000 }],
    [`protocol 1 (unsigned commands)`, { protocol: 1 }],
  ])(`refuses %s (4401)`, async (_name, opts: Record<string, unknown>) => {
    const { host, hub, url } = await setup()
    await host.connect(url, { hello: false })
    const hello = {
      type: `hello`,
      hostId: (opts.name as string) ?? host.name,
      protocol: (opts.protocol as number) ?? 2,
      version: `0.1.0`,
      publicKey: (opts.claimKey as string) ?? host.publicKeyHex,
      nonce: `0`.repeat(64),
      capacity: { vcpu: 1, ramMb: 1, diskGb: 1 },
      vms: [],
    }
    host.send(hello, {
      ts: opts.ts as number | undefined,
      tamper: opts.tamper as boolean | undefined,
      sigFrom: opts.otherSigner ? generateKeyPairSync(`ed25519`).privateKey : undefined,
    })
    await until(() => host.closedWith !== null)
    expect(host.closedWith?.code).toBe(4401)
    expect(hub.connected(`h1`)).toBe(false)
  })

  it(`refuses a disabled host and a first frame that is not a hello`, async () => {
    const disabled = await setup({ status: `disabled` })
    await disabled.host.connect(disabled.url)
    await until(() => disabled.host.closedWith !== null)
    expect(disabled.host.closedWith?.code).toBe(4401)

    const { host, url } = await setup()
    await host.connect(url, { hello: false })
    host.meters()
    await until(() => host.closedWith !== null)
    expect(host.closedWith?.code).toBe(4401)
  })

  it(`refuses a frame older than the one before it, after the hello`, async () => {
    const { host, hub, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    host.send({ type: `meters`, reports: [] }, { ts: Date.now() - 60_000 })
    await until(() => host.closedWith !== null)
    expect(hub.connected(`h1`)).toBe(false)
  })
})

describe(`signed commands`, () => {
  it(`every command is signed over the hello's nonce with a rising seq`, async () => {
    const { host, hub, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    await hub.enqueue([
      { hostId: `h1`, deviceId: `vm1`, type: `suspend` },
      { hostId: `h1`, deviceId: `vm2`, type: `suspend` },
    ])
    await host.next(`suspend`)
    await host.next(`suspend`)
    expect(host.refused).toEqual([])
    const envs = host.frames.map((f) => JSON.parse(f) as ServerEnvelope)
    expect(envs.map((e) => e.seq)).toEqual([1, 2])
    for (const e of envs) expect(verifyCommand(TEST_SIGNER.publicKeyHex, e, host.nonce)).toBe(true)
    // Bound to this connection and this key.
    expect(verifyCommand(TEST_SIGNER.publicKeyHex, envs[0]!, `1`.repeat(64))).toBe(false)
    expect(verifyCommand(serverSigner(`7a`.repeat(32)).publicKeyHex, envs[0]!, host.nonce)).toBe(false)
  })

  it(`the host's gate refuses unsigned, foreign, stale and replayed frames`, () => {
    const host = new FakeHost(`x`)
    host.nonce = `ab`.repeat(32)
    const cmd = { type: `suspend` as const, vmId: `vm1`, cmdId: `c1` }
    expect(host.gate(JSON.stringify(cmd))).toBeNull()
    expect(host.gate(sealCommand(serverSigner(`7a`.repeat(32)), cmd, host.nonce, 1, Date.now()))).toBeNull()
    expect(host.gate(sealCommand(TEST_SIGNER, cmd, `cd`.repeat(32), 1, Date.now()))).toBeNull()
    expect(host.gate(sealCommand(TEST_SIGNER, cmd, host.nonce, 1, Date.now() - 6 * 60_000))).toBeNull()
    const good = sealCommand(TEST_SIGNER, cmd, host.nonce, 1, Date.now())
    expect(host.gate(good)).toEqual(cmd)
    expect(host.gate(good)).toBeNull()
    expect(host.refused).toEqual([`unsigned`, `bad signature`, `bad signature`, `stale`, `replayed`])
  })

  it(`without the server key no host connects`, async () => {
    const { host, hub, url } = await setup({ signer: null })
    await host.connect(url)
    await until(() => host.closedWith !== null)
    expect(host.closedWith).toMatchObject({ code: 4401, reason: `CLOUD_HOST_SIGNING_KEY is not set` })
    expect(hub.connected(`h1`)).toBe(false)
  })

  it(`a malformed server key is refused`, () => {
    expect(() => serverSigner(`xyz`)).toThrow(/64 hex/)
  })
})

describe(`commands and reports`, () => {
  it(`a queued command is claimed, sent with a cmdId and settled by its result`, async () => {
    const { host, hub, log, open, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    expect(await hub.enqueue([{ hostId: `h1`, deviceId: `vm1`, type: `create` }])).toBe(1)
    // One open command per device: a second pass's copy is dropped.
    expect(await hub.enqueue([{ hostId: `h1`, deviceId: `vm1`, type: `create` }])).toBe(0)
    const cmd = await host.next(`create`)
    expect(cmd).toMatchObject({ type: `create`, vmId: `vm1`, tier: `s`, cmdId: expect.any(String) })
    await until(() => log.results.length === 1)
    expect(log.results[0]).toMatchObject({ pending: { cmdId: cmd.cmdId, deviceId: `vm1`, type: `create` }, frame: { ok: true, state: `running` } })
    expect(open()).toEqual([])
  })

  it(`a command for a host connected elsewhere waits for that process's claim`, async () => {
    const { host, hub, log, open, url } = await setup()
    await hub.enqueue([{ hostId: `h1`, deviceId: `vm1`, type: `suspend` }])
    expect(open()).toHaveLength(1)
    host.vms.set(`vm1`, { state: `running`, runningSeconds: 0, egressBytes: 0, diskKey: ``, backups: 0 })
    await host.connect(url)
    // The hello claims what waited.
    expect(await host.next(`suspend`)).toMatchObject({ vmId: `vm1` })
    await until(() => log.results.length === 1)
  })

  it(`a closed socket settles its claimed commands`, async () => {
    const { host, hub, log, open, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    host.autoAnswer = false
    await hub.enqueue([{ hostId: `h1`, deviceId: `vm1`, type: `suspend` }])
    await host.next(`suspend`)
    host.close()
    await until(() => log.disconnects.length === 1)
    expect(open()).toEqual([])
  })

  it(`meters and audit rows reach the store`, async () => {
    const { host, hub, log, url } = await setup()
    host.vms.set(`vm1`, { state: `running`, runningSeconds: 61, egressBytes: 5, diskKey: ``, backups: 0 })
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    host.meters()
    host.send({ type: `audit`, events: [{ vmId: `vm1`, atMs: 5, kind: `miner`, action: `flagged`, detail: `load 900‰` }] })
    await until(() => log.audits.length === 1)
    expect(log.meters[0]).toEqual([{ vmId: `vm1`, state: `running`, runningSeconds: 61, egressBytes: 5, cpuUsec: null, throttled: false }])
    expect(log.audits[0]![0]).toMatchObject({ kind: `miner`, action: `flagged` })
  })

  it(`a stale copy the store names is stopped, its result never written`, async () => {
    const { host, hub, log, url } = await setup()
    log.stale.push({ vmId: `vm9`, command: `suspend` })
    host.vms.set(`vm9`, { state: `running`, runningSeconds: 0, egressBytes: 0, diskKey: ``, backups: 0 })
    await host.connect(url)
    expect(await host.next(`suspend`)).toMatchObject({ vmId: `vm9` })
    await until(() => host.vms.get(`vm9`)?.state === `suspended`)
    await new Promise((r) => setTimeout(r, 50))
    expect(log.results).toEqual([])
    expect(hub.connected(`h1`)).toBe(true)
  })

  it(`a second connection of the host replaces the first`, async () => {
    const { host, hub, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    const first = host.ws!
    let firstClosed = false
    first.on(`close`, () => (firstClosed = true))
    await host.connect(url)
    await until(() => firstClosed)
    expect(hub.connected(`h1`)).toBe(true)
  })
})

describe(`a quick reconnect to the same process`, () => {
  /** A gate the store waits at the first time it gets there. */
  function gate() {
    let open = () => {}
    const passed = new Promise<void>((r) => (open = r))
    const g = { reached: false, open: () => open(), wait: async () => {} }
    g.wait = async () => {
      if (g.reached) return
      g.reached = true
      await passed
    }
    cleanups.push(() => g.open())
    return g
  }
  const pause = () => new Promise((r) => setTimeout(r, 100))

  it(`the old connection's goodbye never clears the new one's mark`, async () => {
    const { host, hub, log, hold, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    const g = gate()
    hold.disconnect = g.wait
    host.close()
    await until(() => g.reached)
    await host.connect(url)
    await pause()
    g.open()
    await until(() => hub.connected(`h1`))
    await pause()
    expect(log.marks.h1).toBe(hub.processId)
  })

  it(`nor does a hello whose socket closed while it was written`, async () => {
    const { host, hub, log, open, hold, url } = await setup()
    const g = gate()
    hold.hello = g.wait
    await host.connect(url)
    await until(() => g.reached)
    host.close()
    await until(() => host.closedWith !== null)
    host.autoAnswer = false
    await host.connect(url)
    await pause()
    await hub.enqueue([{ hostId: `h1`, deviceId: `vm1`, type: `suspend` }])
    g.open()
    await until(() => hub.connected(`h1`))
    await host.next(`suspend`)
    await pause()
    expect(log.marks.h1).toBe(hub.processId)
    // The new connection's command is still its own.
    expect(open()).toHaveLength(1)
  })

  it(`of two hellos at once the later one stays, the earlier socket is closed`, async () => {
    const { host, hub, hold, log, url } = await setup()
    const g = gate()
    hold.hello = g.wait
    await host.connect(url)
    const first = host.ws!
    let code = 0
    first.on(`close`, (c) => (code = c))
    await until(() => g.reached)
    await host.connect(url)
    await pause()
    g.open()
    await until(() => code !== 0)
    expect(code).toBe(4000)
    await until(() => hub.connected(`h1`))
    expect(log.marks.h1).toBe(hub.processId)
    await hub.enqueue([{ hostId: `h1`, deviceId: `vm1`, type: `suspend` }])
    // Signed over the later connection's nonce, so the host takes it.
    expect(await host.next(`suspend`)).toMatchObject({ vmId: `vm1` })
    expect(host.refused).toEqual([])
  })
})

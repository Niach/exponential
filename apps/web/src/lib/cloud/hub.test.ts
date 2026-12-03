// @vitest-environment node
// #EXP-2366: the host protocol over a REAL WebSocket, a fake host signing
// its frames like the daemon, an in-memory store: who may connect (the
// registered key, a valid signature, a fresh clock), commands out and
// results back, meters, audit, the stale copies and `sessionBusy`.
import { generateKeyPairSync } from "node:crypto"
import { afterEach, describe, expect, it } from "vitest"
import { FakeHost, serveHub, until } from "@/test/cloud-fake-host"
import { CloudHostHub, type HubStore, type PendingCommand, type StaleVm } from "./hub"
import { openEnvelope, verifyEnvelope, type AuditEvent, type MeterReport, type ResultFrame } from "./protocol"

function memoryStore(hosts: Record<string, { id: string; publicKey: string; status?: string }>) {
  const log = {
    hellos: [] as string[],
    meters: [] as MeterReport[][],
    results: [] as Array<{ pending: PendingCommand; frame: ResultFrame }>,
    audits: [] as AuditEvent[][],
    stale: [] as StaleVm[],
  }
  const store: HubStore = {
    async hostByName(name) {
      const h = hosts[name]
      return h ? { id: h.id, publicKey: h.publicKey, status: h.status ?? `active` } : null
    },
    async hello(hostId) {
      log.hellos.push(hostId)
      return log.stale.splice(0)
    },
    async seen() {},
    async meters(_hostId, reports) {
      log.meters.push(reports)
      return []
    },
    async result(pending, frame) {
      log.results.push({ pending, frame })
    },
    async audit(_hostId, events) {
      log.audits.push(events)
    },
  }
  return { store, log }
}

const cleanups: Array<() => Promise<void> | void> = []
afterEach(async () => {
  for (const c of cleanups.splice(0)) await c()
})

async function setup(opts: { status?: string } = {}) {
  const host = new FakeHost(`hel-1`)
  const { store, log } = memoryStore({ "hel-1": { id: `h1`, publicKey: host.publicKeyHex, status: opts.status } })
  const hub = new CloudHostHub(store, { log: () => {} })
  const server = await serveHub(hub)
  cleanups.push(() => host.close(), () => server.close())
  return { host, hub, log, url: server.url }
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
  ])(`refuses %s (4401)`, async (_name, opts: Record<string, unknown>) => {
    const { host, hub, url } = await setup()
    await host.connect(url, { hello: false })
    const hello = {
      type: `hello`,
      hostId: (opts.name as string) ?? host.name,
      protocol: 1,
      version: `0.1.0`,
      publicKey: (opts.claimKey as string) ?? host.publicKeyHex,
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

describe(`commands and reports`, () => {
  it(`a command goes out with a cmdId and its result settles it`, async () => {
    const { host, hub, log, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    expect(hub.send(`h1`, `vm1`, { type: `create`, vmId: `vm1`, tier: `s`, imageVersion: `v1`, deviceName: `Cloud S`, installToken: `expi_x`, diskKey: `00` })).toBe(true)
    expect(hub.inflight().commands).toEqual(new Set([`vm1`]))
    const cmd = await host.next(`create`)
    expect(cmd).toMatchObject({ type: `create`, vmId: `vm1`, tier: `s`, cmdId: expect.any(String) })
    await until(() => log.results.length === 1)
    expect(log.results[0]).toMatchObject({ pending: { cmdId: cmd.cmdId, deviceId: `vm1`, type: `create` }, frame: { ok: true, state: `running` } })
    expect(hub.inflight().commands.size).toBe(0)
    expect(hub.send(`h2`, `vm1`, { type: `suspend`, vmId: `vm1` })).toBe(false)
  })

  it(`a failed command holds the device back for a while; a deferred backup does not`, async () => {
    const { host, hub, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    host.failNext.resume = `vm vm1 is Running, not suspended`
    hub.send(`h1`, `vm1`, { type: `resume`, vmId: `vm1`, imageVersion: `v1`, diskKey: `` })
    await until(() => hub.retryAfter.has(`vm1`))
    host.failNext.backup = `deferred: no reflink copy`
    hub.send(`h1`, `vm2`, { type: `backup`, vmId: `vm2`, diskKey: `` })
    expect(hub.inflight().backups).toEqual(new Set([`vm2`]))
    await until(() => hub.inflight().backups.size === 0)
    expect(hub.retryAfter.has(`vm2`)).toBe(false)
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

  it(`sessionBusy goes out on a change and again after a reconnect`, async () => {
    const { host, hub, url } = await setup()
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    hub.syncBusy(`h1`, `vm1`, true)
    hub.syncBusy(`h1`, `vm1`, true)
    hub.syncBusy(`h1`, `vm1`, false)
    await until(() => host.busy.get(`vm1`) === false)
    const sent = [await host.next(`sessionBusy`), await host.next(`sessionBusy`)]
    expect(sent.map((c) => (c as { busy: boolean }).busy)).toEqual([true, false])
    host.close()
    await until(() => !hub.connected(`h1`))
    await host.connect(url)
    await until(() => hub.connected(`h1`))
    hub.syncBusy(`h1`, `vm1`, false)
    expect(await host.next(`sessionBusy`)).toMatchObject({ vmId: `vm1`, busy: false })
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

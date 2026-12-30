// VAPP-269: the AppInstance twin over local providers, case for case with
// the crate's `tests/instance.rs`.

import { describe, expect, test } from "bun:test"

import { AppInstance, createsOf, screenKey, type EngineHostConfig, type SyncTransport } from "./instance"
import { MemoryBlobStore, MemoryRecordStore, MemoryVault, localDeviceId, type EngineRecordStore } from "./stores"

const pkg = () => ({
  formatVersion: 6,
  id: `acme.album`,
  name: `Album`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/core/v1`,
  functions: [`records_*`, `app_navigate`],
  sources: [`records:*`],
  records: { note: { title: `Note`, schema: { type: `object`, properties: { text: { type: `string` } } }, policy: { update: `author`, delete: `owners` } } },
  screens: [
    { template: `albums`, title: `Albums` },
    { template: `page`, title: `Page`, nav: false },
  ],
  templates: {
    albums: { components: [{ id: `root`, component: `Text`, text: `Albums` }] },
    page: { components: [{ id: `root`, component: `Text`, text: `Page` }] },
  },
})

const setup = (opts: { store?: EngineRecordStore; vault?: MemoryVault; sync?: SyncTransport } = {}) => {
  const opened: [string, Record<string, string>][] = []
  const store = opts.store ?? new MemoryRecordStore()
  const vault = opts.vault ?? new MemoryVault()
  const config: EngineHostConfig = {
    host: { kind: `exported`, platform: `web`, formFactor: `desktop`, locale: `en` },
    storage: store,
    blobs: new MemoryBlobStore(),
    identity: { kind: `local`, deviceId: `d-1` },
    vault,
    window: { open: (_app, screen, params) => void opened.push([screen, params]) },
    clock: () => `2026-11-06T10:00:00.000Z`,
    network: `off`,
    sync: opts.sync ?? null,
    capabilities: [],
  }
  return { config, opened, store, vault }
}

describe(`AppInstance`, () => {
  test(`a local instance runs its lifecycle and writes through`, async () => {
    const { config, opened, store, vault } = setup()
    const app = await AppInstance.load(config, pkg())
    const effects = await app.event({ type: `launch` })
    expect(effects).toContainEqual({ effect: `flush` })
    expect(opened.at(-1)![0]).toBe(`albums`)

    expect(await app.call(`records_upsert`, { kind: `note`, data: { text: `hi` } }, [`n1`])).toEqual({ value: { id: `n1` } })
    const rows = await store.rows(`acme.album`)
    expect(rows.length).toBe(1)
    expect(rows[0]!.authorId).toBe(`d-1`) // local identity = me
    expect((await app.recordsValue(`records:note`))!.count).toBe(1)
    // Local identity collapses `owners` to me.
    expect(await app.call(`records_delete`, { id: `n1` })).toEqual({ value: null })
    expect(await store.rows(`acme.album`)).toEqual([])

    // app_navigate opens a declared screen; terminate persists it; a relaunch restores it.
    expect(await app.call(`app_navigate`, { screen: `page` })).toEqual({ value: null })
    await app.event({ type: `terminate` })
    expect(await vault.read(screenKey(`acme.album`))).toContain(`page`)
    const again = await AppInstance.load(config, pkg())
    await again.event({ type: `launch` })
    expect(opened.at(-1)![0]).toBe(`page`)
    // A device call is the host's (devices.ts).
    expect(await again.call(`photos_pick`, {})).toEqual({ refused: { code: `UNKNOWN_TOOL`, message: `unknownTool` } })
  })

  test(`a synced instance queues and flushes`, async () => {
    const pushed: string[] = []
    const { config } = setup({ sync: { push: async (_app, call) => (pushed.push(call), { ok: true }) } })
    const app = await AppInstance.load(config, pkg())
    await app.event({ type: `launch` })
    await app.call(`records_upsert`, { kind: `note`, data: { text: `hi` } }, [`n1`])
    expect(pushed).toEqual([`upsert`])
    // Acked, not yet reflected by the store: it keeps overlaying.
    expect((await app.recordsValue(`records:note`))!.count).toBe(1)
  })

  test(`an invalid package does not load`, async () => {
    const { config } = setup()
    await expect(AppInstance.load(config, { ...pkg(), formatVersion: 4 })).rejects.toThrow(`invalid: /formatVersion`)
  })

  test(`a refused write and an unknown screen answer refusals`, async () => {
    const { config } = setup()
    const app = await AppInstance.load(config, pkg())
    await app.event({ type: `launch` })
    expect(await app.call(`records_delete`, { id: `nope` })).toEqual({ refused: { code: `NOT_FOUND`, message: `no record nope` } })
    expect(await app.call(`app_navigate`, { screen: `nope` })).toEqual({ refused: { code: `BAD_REQUEST`, message: `navigate: nope is not a screen` } })
    expect(await app.recordsValue(`weather:now`)).toBeUndefined()
  })

  test(`the store's changes reach a subscriber`, async () => {
    const { config } = setup()
    const app = await AppInstance.load(config, pkg())
    let changes = 0
    const stop = app.subscribe(() => changes++)
    await app.call(`records_upsert`, { kind: `note`, data: {} }, [`n1`])
    stop()
    await app.call(`records_upsert`, { kind: `note`, data: {} }, [`n2`])
    expect(changes).toBe(1)
  })
})

test(`createsOf counts the client ids a call takes`, () => {
  expect(createsOf(`records_upsert`, { kind: `note`, data: {} })).toBe(1)
  expect(createsOf(`records_upsert`, { id: `n1`, data: {} })).toBe(0)
  expect(createsOf(`records_batch`, { writes: [{ op: `upsert`, kind: `a` }, { op: `delete`, id: `x` }, { op: `upsert`, id: `y` }] })).toBe(1)
})

describe(`the local stores`, () => {
  test(`writeIds dedupe and history is kept`, async () => {
    const store = new MemoryRecordStore()
    const batch = { writeId: `w1`, writes: [{ op: `upsert` as const, id: `r1`, kind: `note`, data: {}, create: true }], at: `2026-11-06T10:00:00.000Z` }
    const first = await store.write(`a`, batch, `d-1`)
    const again = await store.write(`a`, batch, `d-1`)
    expect([first.replayed, again.replayed]).toEqual([false, true])
    expect(again.ids).toEqual([`r1`])
    await store.write(`a`, { writeId: `w2`, writes: [{ op: `upsert`, id: `r1`, kind: `note`, data: { text: `x` }, create: false }], at: `2026-11-06T10:01:00.000Z` }, `d-1`)
    expect((await store.history(`a`, `r1`)).map((e) => e.op)).toEqual([`create`, `update`])
    expect((await store.rows(`a`))[0]!.data.text).toBe(`x`)
    const missing = await store.write(`a`, { writeId: `w3`, writes: [{ op: `delete`, id: `nope` }], at: `2026-11-06T10:02:00.000Z` }, null).catch((e) => e)
    expect(missing.code).toBe(`NOT_FOUND`)
    // All or nothing: the failed batch left the row.
    expect((await store.rows(`a`)).length).toBe(1)
  })

  test(`the device uuid is created once`, async () => {
    const vault = new MemoryVault()
    const id = await localDeviceId(vault, `eengine/runner/device`)
    expect(id).toMatch(/^[0-9a-f-]{36}$/)
    expect(await localDeviceId(vault, `eengine/runner/device`)).toBe(id)
  })
})

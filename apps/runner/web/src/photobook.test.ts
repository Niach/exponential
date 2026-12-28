// #AOS-3: the format 7 Photobook (samples/apps/v7/photobook) on the web
// runner, headless: its actions run on the committed engine, its device ports
// on fake natives, its records and files stay in the runner's stores. No
// permission is asked; the system's own no is a toast. The Rust twin is crate
// eengine-runner's `mod devices`; scripts/flow.ts is the same in a browser.

import { beforeAll, describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { MemoryBlobStore, MemoryRecordStore, MemoryVault, runnerToast, type NativeCapability } from "@exp/eengine"
import { expressEngine, type ExpressEngine, type ExpressWasm } from "@exp/eengine/express"
import devicePorts from "@exp/eengine/fixtures/device-ports.json" with { type: "json" }
import * as wasm from "@exp/eengine/wasm/eengine_express_wasm.js"

import photobook from "../../../../samples/apps/v7/photobook/package.json" with { type: "json" }
import { Runner } from "./runner"

let engine: ExpressEngine
beforeAll(() => {
  wasm.initSync({ module: readFileSync(new URL(`../../../../packages/eengine/wasm/eengine_express_wasm_bg.wasm`, import.meta.url)) })
  engine = expressEngine(wasm as unknown as ExpressWasm)
})

const JPG = (devicePorts.pdfCases as { blobs?: Record<string, string> }[]).find((c) => c.blobs?.jpg1)!.blobs!.jpg1!
const ID = `at.exponential.samples.photobook`
const { hash: _h, signature: _s, ...unsigned } = photobook as unknown as Record<string, unknown>

type Answer = (tool: string, args: Record<string, unknown>) => unknown
async function open(natives: Record<string, Answer> = {}, file: unknown = unsigned) {
  const calls: [string, Record<string, unknown>][] = []
  const picks = [2, 1]
  const answers: Record<string, Answer> = {
    photos: () => ({ structuredContent: { photos: Array.from({ length: picks.shift() ?? 0 }, (_, i) => ({ id: `p${i}`, name: `lake.jpg`, mimeType: `image/jpeg`, takenAt: null, data: JPG })) } }),
    files: () => ({ structuredContent: { saved: true } }),
    print: () => ({ structuredContent: { printed: true } }),
    ...natives,
  }
  const capabilities = Object.entries(answers).map(([name, answer]): NativeCapability => ({ name, call: async (tool, args) => (calls.push([`${name}_${tool}`, args]), answer(tool, args)) }))
  const files: Record<string, string> = { "runner.json": JSON.stringify({ id: ID, name: `Photobook`, version: `1.0.0` }), "package.app.json": JSON.stringify(file) }
  const records = new MemoryRecordStore()
  const blobs = new MemoryBlobStore()
  const runner = new Runner({
    readBundle: async (name) => files[name] ?? null,
    openStorage: async () => ({ records, vault: new MemoryVault(), blobs }),
    capabilities,
    loadEngine: async () => engine,
    formFactor: `wide`,
    setTimeout: () => 0,
    clearTimeout: () => {},
  })
  await runner.start()
  const press = (name: string, args: Record<string, unknown> = {}) => runner.host.callFunction({ surfaceId: runner.surfaceId(`app`), componentId: `x`, name, args })
  const surface = (name: string) => runner.host.surface(runner.surfaceId(name))
  const rows = async (kind: string) => (await records.rows(ID)).filter((r) => r.kind === kind)
  const toast = () => surface(`toast`)?.components.map((c) => ({ ...c })) ?? null
  return { runner, calls, blobs, press, surface, rows, toast }
}

const album = async (t: Awaited<ReturnType<typeof open>>) => {
  expect((await t.press(`actions_newAlbum`, { title: `Summer` })).error).toBeUndefined()
  return (await t.rows(`Album`))[0]!.id
}

describe(`the format 7 Photobook`, () => {
  test(`opens under the bundle's id, with no Permissions entry`, async () => {
    const t = await open()
    expect(t.runner.failure).toBeNull()
    expect(t.runner.instance!.appId).toBe(ID)
    const ids = t.surface(`app`)!.components.map((c) => c.id)
    expect(ids).toContain(`create`)
    expect(ids).not.toContain(`runner_permissions`)
  })

  test(`an album from picked photos, then its PDF, saved: nothing is asked`, async () => {
    const t = await open()
    const id = await album(t)
    expect((await t.press(`actions_addPage`, { album: id, caption: `At the lake` })).error).toBeUndefined()
    expect(t.surface(`consent`)).toBeUndefined()
    const [page] = await t.rows(`Page`)
    expect(page!.data).toMatchObject({ album: id, caption: `At the lake` })
    const photos = page!.data!.photos as string[]
    expect(photos).toHaveLength(2)
    expect((await t.rows(`Album`))[0]!.data!.cover).toBe(photos[0])
    expect((await t.press(`actions_addPhotos`, { page: page!.id })).error).toBeUndefined()
    expect((await t.rows(`Page`))[0]!.data!.photos).toHaveLength(3)
    expect(t.calls.map(([name, args]) => [name, args.limit])).toEqual([[`photos_pick`, 4], [`photos_pick`, 2]])

    const blocks = [{ heading: `Summer` }, ...photos.map((image) => ({ image })), { text: `At the lake` }, { pageBreak: true }]
    expect((await t.press(`actions_exportPdf`, { title: `Summer`, blocks })).error).toBeUndefined()
    const pdf = (t.surface(`app`)!.data as { pdf: { fileId: string; name: string } }).pdf
    expect(pdf.name).toBe(`Summer.pdf`)
    expect(new TextDecoder(`latin1`).decode((await t.blobs.get(ID, pdf.fileId))!.slice(0, 5))).toBe(`%PDF-`)

    // The screen's own call of a declared op.
    expect((await t.press(`files_save`, { fileId: pdf.fileId, name: pdf.name })).error).toBeUndefined()
    expect(t.calls.at(-1)).toMatchObject([`files_save`, { name: `Summer.pdf`, mimeType: `application/pdf` }])
    expect(t.toast()).toBeNull()
  })

  test(`a false require lands nothing and says why`, async () => {
    const t = await open({ photos: () => ({ structuredContent: { photos: [] } }) })
    const id = await album(t)
    expect((await t.press(`actions_addPage`, { album: id })).error).toBe(`No photos picked`)
    expect(t.toast()).toEqual(runnerToast(`No photos picked`) as never)
    expect(await t.rows(`Page`)).toEqual([])
    await t.press(`actions_exportPdf`, { title: `Summer`, blocks: [{ heading: `Summer` }] })
    expect(t.toast()).toEqual(runnerToast(`Add a page first`) as never)
  })

  test(`the system's no and a capability this browser lacks are toasts; the app goes on`, async () => {
    const t = await open({ photos: () => ({ content: [{ type: `text`, text: `failed: photo library access denied` }], isError: true }) })
    const id = await album(t)
    await t.press(`actions_addPage`, { album: id })
    expect(t.toast()![0]).toMatchObject({ title: `You didn't allow that.`, type: `error` })
    expect((await t.press(`share_send`, { text: `Hi` })).error).toBe(`unavailable`)
    expect(t.toast()![0]).toMatchObject({ title: `That isn't available on this device.` })
    expect((await t.press(`actions_newAlbum`, { title: `Autumn` })).error).toBeUndefined()
  })

  test(`a tool its ports do not declare is refused`, async () => {
    const t = await open()
    expect((await t.press(`notifications_post`, { title: `Hi` })).decision).toBe(`deny`)
    expect(t.calls).toEqual([])
  })

  test(`an envelope that is not what its address says does not run; one the engine cannot view is invalid`, async () => {
    expect((await open({}, { ...unsigned, hash: `blake3:${`0`.repeat(64)}` })).runner.failure).toBe(`signature`)
    expect((await open({}, { ...unsigned, version: 8 })).runner.failure).toBe(`invalid`)
  })
})

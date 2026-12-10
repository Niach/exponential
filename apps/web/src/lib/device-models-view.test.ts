import { describe, expect, it } from "vitest"
import type { NestedNode } from "@exponential_app/eui"
import fixture from "@exp/domain-contract/fixtures/device-models.json"
import { deviceModelsView, type DeviceModels, type DeviceModelsContext, type DeviceModelsView } from "@exp/domain-contract/device-models"
import { DEVICE_MODELS_EVENT, deviceModelsEventAction, deviceModelsTree, ownModelPeers, withPrivateModels } from "./device-models-view"
import { WEB_PROMPTS } from "./prompts"

function walk(node: NestedNode, out: NestedNode[] = []): NestedNode[] {
  out.push(node)
  for (const child of (node.children as NestedNode[] | undefined) ?? []) walk(child, out)
  for (const slot of Object.values((node.slots as Record<string, NestedNode> | undefined) ?? {})) walk(slot, out)
  return out
}

const views = fixture.cases
  .filter((c) => c.expect !== null)
  .map((c) => ({ name: c.name, view: deviceModelsView(c.models as DeviceModels, c.ctx as DeviceModelsContext)! }))

describe(`deviceModelsTree (#EXP-2248, device-models.json LAYOUT)`, () => {
  it.each(views)(`$name: top-level Sections: Models (notice, storage row), then one per group`, ({ view }) => {
    const tree = deviceModelsTree(view)
    expect(tree.component).toBe(`Stack`)
    const sections = tree.children as NestedNode[]
    expect(sections.map((c) => c.component)).toEqual([`Section`, ...view.groups.map(() => `Section`)])
    const [models, ...groups] = sections
    expect(models.id).toBe(fixture.testIds.section)
    expect(models.props?.title).toBe(fixture.copy.title)
    expect(models.props?.caption).toBe(view.hardware ?? undefined)
    const rows = (models.children as NestedNode[]).map((c) => c.id)
    expect(rows).toEqual([...(view.notice ? [`device-models-notice`] : []), ...(view.meter ? [`device-models-meter-row`] : [])])
    expect(groups.map((g) => g.props?.title)).toEqual(view.groups.map((g) => g.title))
    // every field a SettingsRow, never a bare Alert or a full-width Meter
    for (const node of walk(models)) {
      expect(node.component).not.toBe(`Alert`)
      if (node.component === `Meter`) expect(models.children as NestedNode[]).not.toContain(node)
    }
    const nodes = walk(tree)
    const ids = nodes.map((n) => n.id)
    expect(new Set(ids).size).toBe(ids.length)
    for (const row of view.groups.flatMap((g) => g.rows)) {
      const node = nodes.find((n) => n.id === fixture.testIds.row.replace(`{id}`, row.id))!
      expect(node.component).toBe(`Row`)
      expect(node.props).toMatchObject({ title: row.title, icon: row.icon })
      expect(nodes.some((n) => n.id === fixture.testIds.menu.replace(`{id}`, row.id))).toBe(row.menu.length > 0)
      expect(nodes.some((n) => n.id === fixture.testIds.button.replace(`{id}`, row.id))).toBe(row.button !== null)
      const kids = ((node.children as NestedNode[] | undefined) ?? []).map((c) => c.component)
      expect(kids).toEqual([...(row.progress ? [`Progress`] : []), ...(row.alert ? [`Alert`] : [])])
    }
  })

  it(`the storage row: size over folder, the meter trailing with every segment and its tone`, () => {
    const view = views.find((v) => v.view.meter)!.view as DeviceModelsView
    const nodes = walk(deviceModelsTree(view))
    const row = nodes.find((n) => n.id === `device-models-meter-row`)!
    expect(row.component).toBe(`SettingsRow`)
    expect(row.props).toMatchObject({ label: view.meter!.label, description: view.meter!.value })
    const meter = (row.children as NestedNode[])[0]
    expect(meter.component).toBe(`Meter`)
    expect(meter.props).toMatchObject({ max: view.meter!.max })
    expect(meter.props?.segments).toEqual(view.meter!.segments.map(({ value, tone, label }) => ({ value, tone, label })))
  })
})

describe(`deviceModelsEventAction`, () => {
  it(`a button press carries its action, a menu pick its value`, () => {
    expect(deviceModelsEventAction({ name: DEVICE_MODELS_EVENT, context: { modelId: `ui.small`, action: `download` } })).toEqual({
      action: `download`,
      modelId: `ui.small`,
    })
    expect(deviceModelsEventAction({ name: DEVICE_MODELS_EVENT, context: { modelId: `ui.small` }, payload: { value: `remove` } })).toEqual({
      action: `remove`,
      modelId: `ui.small`,
    })
  })
  it(`reveal, foreign events and a missing model are no command`, () => {
    expect(deviceModelsEventAction({ name: DEVICE_MODELS_EVENT, context: { modelId: `ui.small` }, payload: { value: `reveal` } })).toBeNull()
    expect(deviceModelsEventAction({ name: `other`, context: { modelId: `ui.small`, action: `download` } })).toBeNull()
    expect(deviceModelsEventAction({ name: DEVICE_MODELS_EVENT, context: { action: `download` } })).toBeNull()
  })
})

describe(`peer rows (#EXP-2302, device-models.json PEERS)`, () => {
  const peerCase = fixture.cases.find((c) => c.name.startsWith(`private UI models on the owner's other devices`))!
  const view = deviceModelsView(peerCase.models as DeviceModels, peerCase.ctx as DeviceModelsContext)!
  it(`a peer row's Download carries its source as fromDeviceId; an own row's does not`, () => {
    const nodes = walk(deviceModelsTree(view))
    const peerRows = view.groups.flatMap((g) => g.rows).filter((row) => row.source && row.button)
    expect(peerRows.length).toBeGreaterThan(0)
    for (const row of peerRows) {
      const button = nodes.find((n) => n.id === fixture.testIds.button.replace(`{id}`, row.id))!
      const event = (button.on as { press: { event: { name: string; context: Record<string, unknown> } } }).press.event
      expect(deviceModelsEventAction(event)).toEqual({ action: `download`, modelId: row.id, fromDeviceId: row.source!.deviceId })
    }
  })
})

describe(`withPrivateModels + ownModelPeers (#EXP-2302 STORAGE)`, () => {
  const report: DeviceModels = { dir: `d`, items: [{ id: `voice.stt`, kind: `voice`, role: `stt`, name: `Whisper`, bytes: 1, state: `installed` }] }
  const ui = { id: `r6-2b`, kind: `ui`, role: `ui`, name: `Express 2B`, bytes: 2, state: `installed`, sha256: `ab`.repeat(32) }
  it(`puts the private items back after the synced ones; a never-reported device stays null`, () => {
    expect(withPrivateModels(report, [ui])?.items.map((i) => i.id)).toEqual([`voice.stt`, `r6-2b`])
    expect(withPrivateModels(report, [])).toBe(report)
    expect(withPrivateModels(null, [ui])).toBeNull()
  })
  it(`peers = the viewer's OTHER own devices with their private items; none for a device the viewer does not own`, () => {
    const now = new Date(`2026-12-08T10:00:00Z`)
    const rows = [
      { deviceId: `self`, label: `mac`, userId: `me`, lastSeenAt: now, models: report },
      { deviceId: `mint`, label: `mint`, userId: `me`, lastSeenAt: now, models: report },
      { deviceId: `old`, label: `laptop`, userId: `me`, lastSeenAt: new Date(0), models: report },
      { deviceId: `space`, label: `space`, userId: `me`, lastSeenAt: now, models: report, spaceHostId: `h` },
      { deviceId: `theirs`, label: `box`, userId: `mate`, lastSeenAt: now, models: report },
    ]
    const answer = { devices: [{ deviceId: `mint`, items: [ui] }] }
    const peers = ownModelPeers(rows, { deviceId: `self`, userId: `me` }, `me`, answer, now)
    expect(peers.map((p) => [p.deviceId, p.online])).toEqual([
      [`old`, false],
      [`mint`, true],
    ])
    expect(peers.find((p) => p.deviceId === `mint`)?.models?.items.map((i) => i.id)).toEqual([`voice.stt`, `r6-2b`])
    expect(ownModelPeers(rows, { deviceId: `theirs`, userId: `mate` }, `me`, answer, now)).toEqual([])
  })
})

describe(`WEB_PROMPTS.removeModel`, () => {
  it(`fills copy.removeConfirm; Cancel focused, Remove destructive`, () => {
    const copy = WEB_PROMPTS.removeModel(`Gemma 3 1B`)
    expect(copy.title).toBe(fixture.copy.removeConfirm.replace(`{name}`, `Gemma 3 1B`))
    expect(copy.actions.map((a) => [a.id, a.role])).toEqual([
      [`cancel`, `cancel`],
      [`remove`, `destructive`],
    ])
  })
})

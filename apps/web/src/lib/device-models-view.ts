import type { NestedNode } from "@exponential_app/eui"
import { deviceIsReachable } from "./steer-devices"
import {
  DEVICE_MODELS_COPY,
  DEVICE_MODELS_TEST_IDS,
  type DeviceModelAction,
  type DeviceModelItem,
  type DeviceModelPeer,
  type DeviceModelRemoteAction,
  type DeviceModels,
  type DeviceModelRow,
  type DeviceModelsView,
} from "@exp/domain-contract/device-models"
import { runnerInlineNotice } from "@/lib/ci-run-view"

// #EXP-2248 (fixtures/device-models.json LAYOUT): the Models section of a
// device's settings as a genUI tree, built from `deviceModelsView`. Web is
// never the device itself, so no reveal: top-level Sections (#EXP-2519): one
// titled copy.title (hardware as its caption) holding the inline notice row
// and the storage SettingsRow (the Meter trailing), then a Section per group
// of Rows (badge or button, then the ⋯ Menu; progress and the failure Alert
// as the row's open children).

/** The one event every row control fires: context {modelId}, plus
 *  {action} on a button; a menu pick carries the action as `value`. */
export const DEVICE_MODELS_EVENT = `device-model-action`

const ids = DEVICE_MODELS_TEST_IDS
const testId = (template: string, id: string) => template.replace(`{id}`, id)

function rowNode(row: DeviceModelRow): NestedNode {
  const trailing: NestedNode[] = []
  if (row.badge) {
    trailing.push({ id: `${row.id}.badge`, component: `Badge`, props: { text: row.badge.text, variant: row.badge.variant } })
  }
  if (row.button) {
    trailing.push({
      id: testId(ids.button, row.id),
      component: `Button`,
      props: { label: row.button.label, icon: row.button.icon, variant: `outline`, size: `sm` },
      on: {
        press: {
          event: {
            name: DEVICE_MODELS_EVENT,
            // #EXP-2302: a peer row's Download pulls from its source device.
            context: { modelId: row.id, action: row.button.action, ...(row.source ? { fromDeviceId: row.source.deviceId } : {}) },
          },
        },
      },
    })
  }
  if (row.menu.length > 0) {
    trailing.push({
      id: testId(ids.menu, row.id),
      component: `Menu`,
      props: {
        align: `end`,
        items: row.menu.map((item) => ({ label: item.label, value: item.action, icon: item.icon, destructive: item.destructive })),
      },
      on: { select: { event: { name: DEVICE_MODELS_EVENT, context: { modelId: row.id } } } },
      children: [{ id: `${testId(ids.menu, row.id)}.button`, component: `Button`, props: { icon: `ellipsis`, variant: `ghost`, size: `icon` } }],
    })
  }
  const children: NestedNode[] = []
  if (row.progress) {
    children.push({ id: `${row.id}.progress`, component: `Progress`, props: { value: row.progress.value, valueText: row.progress.text } })
  }
  if (row.alert) {
    children.push({ id: `${row.id}.alert`, component: `Alert`, props: { type: `error`, title: row.alert.title, message: row.alert.message } })
  }
  return {
    id: testId(ids.row, row.id),
    component: `Row`,
    props: { title: row.title, ...(row.subtitle ? { subtitle: row.subtitle } : {}), icon: row.icon, ...(children.length > 0 ? { open: true } : {}) },
    ...(trailing.length > 0
      ? {
          slots: {
            trailing: { id: `${row.id}.trailing`, component: `Stack`, props: { direction: `horizontal`, gap: `sm`, align: `center` }, children: trailing },
          },
        }
      : {}),
    ...(children.length > 0 ? { children } : {}),
  }
}

/** The storage line (#EXP-2519): a SettingsRow, the size over the folder
 *  on the left, the usage bar as its trailing compact control. */
function meterRow(meter: NonNullable<DeviceModelsView[`meter`]>): NestedNode {
  return {
    id: `device-models-meter-row`,
    component: `SettingsRow`,
    props: { label: meter.label, description: meter.value, stackBelow: `never` },
    children: [
      {
        id: `device-models-meter`,
        component: `Meter`,
        props: { max: meter.max, segments: meter.segments.map((segment) => ({ value: segment.value, tone: segment.tone, label: segment.label })) },
      },
    ],
  }
}

/** The block as top-level Sections (#EXP-2519): Models (hardware as its
 *  caption) holding the notice and the storage row, then one Section per
 *  group (Voice, Runtimes, …), never nested inside Models. */
export function deviceModelsTree(view: DeviceModelsView): NestedNode {
  const rows: NestedNode[] = []
  if (view.notice) rows.push(runnerInlineNotice(`device-models-notice`, view.notice))
  if (view.meter) rows.push(meterRow(view.meter))
  const sections: NestedNode[] = [
    {
      id: ids.section,
      component: `Section`,
      props: { title: DEVICE_MODELS_COPY.title, ...(view.hardware ? { caption: view.hardware } : {}) },
      children: rows,
    },
  ]
  for (const group of view.groups) {
    sections.push({
      id: `device-models-group-${group.kind}`,
      component: `Section`,
      props: { title: group.title, icon: group.icon, count: group.rows.length },
      children: group.rows.map(rowNode),
    })
  }
  return { id: `device-models-sections`, component: `Stack`, props: { direction: `vertical`, gap: `lg`, align: `stretch` }, children: sections }
}

const REMOTE: readonly DeviceModelRemoteAction[] = [`download`, `retry`, `remove`, `activate`]

/** The remote command one surface event asks for; null = not ours, or an
 *  action the web never runs (reveal is the device's own). */
export function deviceModelsEventAction(event: {
  name: string
  context?: Record<string, unknown>
  payload?: Record<string, unknown>
}): { action: DeviceModelRemoteAction; modelId: string; fromDeviceId?: string } | null {
  if (event.name !== DEVICE_MODELS_EVENT) return null
  const modelId = event.context?.modelId
  const raw = (event.context?.action ?? event.payload?.value) as DeviceModelAction | undefined
  if (typeof modelId !== `string` || !raw || !(REMOTE as readonly string[]).includes(raw)) return null
  const from = event.context?.fromDeviceId
  return { action: raw as DeviceModelRemoteAction, modelId, ...(typeof from === `string` ? { fromDeviceId: from } : {}) }
}

// #EXP-2302 (device-models.json STORAGE + PEERS): the owner's private `ui`
// models never sync; the owner's client reads them through
// `devices.privateModels` and puts them back into its OWN devices' reports.

/** `devices.privateModels`' answer: the caller's devices → their `ui` items. */
export interface PrivateModelsAnswer {
  devices: { deviceId: string; items: DeviceModelItem[] }[]
}

/** A report with its private `ui` items put back (after the synced ones; a
 *  never-reported device stays null: no block). */
export function withPrivateModels(models: DeviceModels | null, items: DeviceModelItem[] | null | undefined): DeviceModels | null {
  if (!models || !items || items.length === 0) return models
  const seen = new Set(models.items.map((item) => item.id))
  return { ...models, items: [...models.items, ...items.filter((item) => !seen.has(item.id))] }
}

/** One synced devices row as the peers read it. */
export interface PeerSourceRow {
  deviceId: string
  label: string
  userId: string
  lastSeenAt: Date | string
  signedOut?: boolean | null
  models: DeviceModels | null
  spaceHostId?: string | null
}

/** ctx.peers for `self`: the viewer's OTHER own devices (no member space),
 *  each with its private items merged, by label. A device the viewer does
 *  not own gets none. */
export function ownModelPeers(
  rows: readonly PeerSourceRow[],
  self: { deviceId: string; userId: string },
  viewerId: string,
  privateModels: PrivateModelsAnswer | null,
  now: Date
): DeviceModelPeer[] {
  if (self.userId !== viewerId) return []
  const itemsOf = (deviceId: string) => privateModels?.devices.find((d) => d.deviceId === deviceId)?.items
  return rows
    .filter((row) => row.userId === viewerId && row.deviceId !== self.deviceId && !row.spaceHostId)
    .map((row) => ({
      deviceId: row.deviceId,
      device: row.label || row.deviceId,
      online: deviceIsReachable(row, now),
      models: withPrivateModels(row.models, itemsOf(row.deviceId)),
    }))
    .sort((a, b) => a.device.localeCompare(b.device) || a.deviceId.localeCompare(b.deviceId))
}

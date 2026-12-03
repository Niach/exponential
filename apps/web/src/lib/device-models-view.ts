import type { NestedNode } from "@exponential_app/eui"
import {
  DEVICE_MODELS_COPY,
  DEVICE_MODELS_TEST_IDS,
  type DeviceModelAction,
  type DeviceModelRemoteAction,
  type DeviceModelRow,
  type DeviceModelsView,
} from "@exp/domain-contract/device-models"

// #EXP-2248 (fixtures/device-models.json LAYOUT): the Models section of a
// device's settings as a genUI tree, built from `deviceModelsView`. Web is
// never the device itself, so no reveal Toolbar: a Section titled
// copy.title (hardware as its caption), the notice Alert, the Meter, then a
// Section per group of Rows (badge or button, then the ⋯ Menu; progress and
// the failure Alert as the row's open children).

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
      on: { press: { event: { name: DEVICE_MODELS_EVENT, context: { modelId: row.id, action: row.button.action } } } },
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

export function deviceModelsTree(view: DeviceModelsView): NestedNode {
  const children: NestedNode[] = []
  if (view.notice) {
    children.push({ id: `device-models-notice`, component: `Alert`, props: { type: view.notice.type, title: view.notice.title, message: view.notice.message } })
  }
  if (view.meter) {
    children.push({
      id: `device-models-meter`,
      component: `Meter`,
      props: {
        label: view.meter.label,
        value: view.meter.value,
        max: view.meter.max,
        segments: view.meter.segments.map((segment) => ({ value: segment.value, tone: segment.tone, label: segment.label })),
      },
    })
  }
  for (const group of view.groups) {
    children.push({
      id: `device-models-group-${group.kind}`,
      component: `Section`,
      props: { title: group.title, icon: group.icon, count: group.rows.length },
      children: group.rows.map(rowNode),
    })
  }
  return {
    id: ids.section,
    component: `Section`,
    props: { title: DEVICE_MODELS_COPY.title, ...(view.hardware ? { caption: view.hardware } : {}) },
    children,
  }
}

const REMOTE: readonly DeviceModelRemoteAction[] = [`download`, `retry`, `remove`, `activate`]

/** The remote command one surface event asks for; null = not ours, or an
 *  action the web never runs (reveal is the device's own). */
export function deviceModelsEventAction(event: {
  name: string
  context?: Record<string, unknown>
  payload?: Record<string, unknown>
}): { action: DeviceModelRemoteAction; modelId: string } | null {
  if (event.name !== DEVICE_MODELS_EVENT) return null
  const modelId = event.context?.modelId
  const raw = (event.context?.action ?? event.payload?.value) as DeviceModelAction | undefined
  if (typeof modelId !== `string` || !raw || !(REMOTE as readonly string[]).includes(raw)) return null
  return { action: raw as DeviceModelRemoteAction, modelId }
}

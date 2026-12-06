// Builds the device page's genUI part from the REAL web builders (BEFORE/AFTER share it).
import { runnerSectionTree } from "@/lib/ci-run-view"
import { deviceModelsTree } from "@/lib/device-models-view"
import { deviceModelsView } from "@exp/domain-contract/device-models"
import fx from "../../packages/domain-contract/fixtures/device-models.json"
const c = (fx as any).cases[1]
const models = deviceModelsTree(deviceModelsView(c.models, { ...c.ctx, local: false })!)
const runner = runnerSectionTree({
  client: `web`, caps: [`ci-runner`], kind: `server`, platform: `linux`,
  settings: { enabled: true, labels: [`gpu`, `linux`], slots: 2, timeoutMin: 60, memoryMaxMb: 8192, pauseWhenBusy: true } as any,
  owner: true, refused: false, recent: [],
})
// drop "Recent jobs" (the sibling child removes it)
runner.children = (runner.children as any[]).filter((n) => !String(n.id).includes(`recent`))
const mode = process.argv[2] ?? `before`
// The shell's own rows the device page draws natively today, written in genUI for the draft.
const remove = mode === `before`
  ? { id: `remove`, component: `Button`, props: { label: `Remove device`, icon: `ui-delete`, variant: `ghost` }, style: { justifyContent: `flex-start`, color: `$color.destructive` } }
  : { id: `remove-section`, component: `Section`, props: { title: `Danger zone`, tint: `danger` }, children: [
      { id: `remove-row`, component: `SettingsRow`, props: { label: `Remove this device from your account.`, stackBelow: `never` }, children: [
        { id: `remove`, component: `Button`, props: { label: `Remove device`, icon: `ui-delete`, variant: `destructive`, size: `sm` } } ] } ] }
if (mode === `after`) {
  // BUILDER (draft): every labelled field is a SettingsRow's control (label left, compact control right)
  runner.children = (runner.children as any[]).map((n) => {
    if (![`ChipInput`, `NumberField`, `Select`].includes(n.component)) return n
    const { label, ...rest } = n.props
    return { id: `${n.id}-row`, component: `SettingsRow`, props: { label, ...(n.component === `ChipInput` ? { stackBelow: `sm` } : {}) }, children: [{ ...n, props: { ...rest, label: `` } }] }
  })
  // the storage line = a SettingsRow too; Voice/Runtimes = sibling Sections (no band inside a card)
  const kids = models.children as any[]
  const groups = kids.filter((n) => n.component === `Section`)
  models.children = kids.filter((n) => n.component !== `Section`).map((n) => n.component !== `Meter` ? n : ({
    id: `${n.id}-row`, component: `SettingsRow`, props: { label: n.props.label, description: n.props.value },
    children: [{ ...n, props: { segments: n.props.segments, max: n.props.max } }] }))
  ;(globalThis as any).__groups = groups
}
const tree = { id: `root`, component: `Stack`, props: { direction: `vertical`, gap: `lg`, align: `stretch` }, style: { padding: 16 }, children: [runner, models, ...((globalThis as any).__groups ?? []), remove] }
console.log(JSON.stringify({ tree, data: { labels: [`gpu`, `linux`] } }))

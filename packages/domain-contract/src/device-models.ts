// #EXP-2248: THE Models block of a device (desktop "This device › Models",
// every client's device settings): which local models the machine holds,
// their size, state and the owner's actions. Pure and byte-locked by
// `fixtures/device-models.json` (`cases`), which every mirror replays:
// desktop `ui::device_models`, iOS `ExpCore/Sources/Domain/DeviceModels.swift`,
// Android `domain/DeviceModels.kt`, web `@exp/domain-contract/device-models`.
// The fixture's `$comment` holds the rules; this is the reference.

import fixture from "../fixtures-runtime/device-models.json" with { type: "json" }

export const DEVICE_MODELS_COPY = fixture.copy
export const DEVICE_MODELS_TEST_IDS = fixture.testIds
/** The device cap a build advertises once it runs the model commands. */
export const DEVICE_MODELS_CAP = fixture.cap
/** `device_commands.kind` per action (payload {modelId}). */
export const DEVICE_MODEL_COMMANDS = fixture.commands as Record<DeviceModelRemoteAction, string>

export type DeviceModelKind = `voice` | `ui` | `llm` | `runtime`
export type DeviceModelState = `installed` | `bundled` | `downloading` | `queued` | `failed` | `absent` | `unsupported`
export type DeviceModelAction = `download` | `retry` | `remove` | `activate` | `reveal`
export type DeviceModelRemoteAction = Exclude<DeviceModelAction, `reveal`>

/** One model as the device reports it (`devices.models.items[]`). */
export interface DeviceModelItem {
  id: string
  kind: DeviceModelKind | (string & {})
  role: string
  name: string
  version?: string | null
  quant?: string | null
  bytes: number
  state: DeviceModelState | (string & {})
  received?: number | null
  error?: string | null
  active?: boolean | null
  needs?: { vramMb?: number | null; ramMb?: number | null } | null
  /** #EXP-2302: an imported `ui` model's manifest hash (peer rows need it). */
  sha256?: string | null
}

/** #EXP-2302: where a peer row pulls from (one of the owner's other devices). */
export interface DeviceModelSource {
  deviceId: string
  device: string
}

/** #EXP-2302: one of the viewer's OTHER devices of the same owner. */
export interface DeviceModelPeer {
  deviceId: string
  device: string
  online: boolean
  models: DeviceModels | null
}

/** A report item, or a peer row (state `absent` + its source). */
export type DeviceModelEntry = DeviceModelItem & { source: DeviceModelSource | null; sourceOnline?: boolean }

/** `devices.models`: the device's report (register + heartbeat). */
export interface DeviceModels {
  dir: string
  freeBytes?: number | null
  hardware?: { gpu?: string | null; vramMb?: number | null; ramMb?: number | null } | null
  items: DeviceModelItem[]
}

export interface DeviceModelsContext {
  /** The client IS this device (its own IDE): actions run in-process. */
  local: boolean
  /** The viewer owns the device (a teammate's shared device is read-only). */
  owner: boolean
  online: boolean
  /** The device's caps carry `cap`. */
  capable: boolean
  /** The device's label, for the notices. */
  device: string
  /** #EXP-2302: the owner's other devices (used only when `owner`). */
  peers?: DeviceModelPeer[] | null
}

export interface DeviceModelMenuItem {
  action: DeviceModelAction
  label: string
  icon: string
  destructive: boolean
}

export interface DeviceModelRow {
  id: string
  title: string
  subtitle: string
  icon: string
  badge: { text: string; variant: string } | null
  button: { action: DeviceModelAction; label: string; icon: string } | null
  progress: { value: number; text: string } | null
  alert: { title: string; message: string } | null
  menu: DeviceModelMenuItem[]
  /** #EXP-2302: a peer row's source (Download sends `fromDeviceId`), else null. */
  source: DeviceModelSource | null
}

export interface DeviceModelGroup {
  kind: DeviceModelKind
  title: string
  icon: string
  rows: DeviceModelRow[]
}

export interface DeviceModelsView {
  hardware: string | null
  meter: {
    label: string
    value: string
    max: number
    segments: { kind: DeviceModelKind; label: string; value: number; tone: string }[]
  } | null
  notice: { type: string; title: string; message: string } | null
  groups: DeviceModelGroup[]
}

const KINDS = fixture.kinds as { kind: DeviceModelKind; icon: string; tone: string; managed: boolean }[]
const ROLE_ICONS = fixture.roleIcons as Record<string, string>
const COPY = fixture.copy
const ACTIONS = fixture.actions as Record<DeviceModelAction, { label: string; icon: string; destructive: boolean }>

const GB = 1_000_000_000
const MB = 1_000_000

/** MB below 1 GB, else GB with one decimal; `down` rounds down (voice.json's
 *  download sizes, the same rule). */
export function modelSize(bytes: number, down = false): string {
  const round = down ? Math.floor : Math.round
  if (bytes < GB) return `${round(bytes / MB)} MB`
  const tenths = round(bytes / (GB / 10))
  return `${Math.floor(tenths / 10)}.${tenths % 10} GB`
}

/** Mebibytes as whole GB, or one decimal when not whole (4096 → 4, 1536 → 1.5). */
function gib(mb: number): string {
  const tenths = Math.round((mb / 1024) * 10)
  return tenths % 10 === 0 ? `${tenths / 10}` : `${Math.floor(tenths / 10)}.${tenths % 10}`
}

function needsText(item: DeviceModelItem): string | null {
  if (item.needs?.vramMb) return COPY.needsGpu.replace(`{gb}`, gib(item.needs.vramMb))
  if (item.needs?.ramMb) return COPY.needsRam.replace(`{gb}`, gib(item.needs.ramMb))
  return null
}

function action(name: DeviceModelAction): DeviceModelMenuItem {
  return { action: name, ...ACTIONS[name] }
}

function row(item: DeviceModelEntry, kind: (typeof KINDS)[number], ctx: DeviceModelsContext): DeviceModelRow {
  const roleTitle = (COPY.roles as Record<string, string>)[item.role]
  const title = roleTitle ?? item.name
  const onPeer = item.source ? COPY.onPeer.replace(`{device}`, item.source.device) : null
  const subtitle = [onPeer, roleTitle ? item.name : null, item.version, item.quant, modelSize(item.bytes), needsText(item)]
    .filter((part): part is string => typeof part === `string` && part.length > 0)
    .join(` · `)
  // Remote actions need the owner, an online device and a capable build;
  // the device itself always may.
  const act = ctx.local || (ctx.owner && ctx.online && ctx.capable)
  const out: DeviceModelRow = {
    id: item.id,
    title,
    subtitle,
    icon: ROLE_ICONS[item.role] ?? ROLE_ICONS[kind.kind],
    badge: null,
    button: null,
    progress: null,
    alert: null,
    menu: [],
    source: item.source,
  }
  switch (item.state) {
    case `installed`: {
      // #AOS-4: what a `ui` model is used for is picked in Settings › Models.
      const ui = kind.kind === `ui`
      out.badge = item.active && !ui ? { text: COPY.badges.active, variant: `default` } : { text: COPY.badges.installed, variant: `secondary` }
      if (act && !kind.managed && !ui && !item.active) out.menu.push(action(`activate`))
      if (ctx.local) out.menu.push(action(`reveal`))
      if (act && !kind.managed) out.menu.push(action(`remove`))
      break
    }
    case `bundled`:
      out.badge = { text: COPY.badges.bundled, variant: `outline` }
      break
    case `downloading`: {
      const received = Math.max(0, Math.min(item.received ?? 0, item.bytes))
      out.progress = {
        value: item.bytes > 0 ? Math.floor((received * 100) / item.bytes) : 0,
        text: COPY.progress.replace(`{received}`, modelSize(received, true)).replace(`{total}`, modelSize(item.bytes)),
      }
      break
    }
    case `queued`:
      out.badge = { text: COPY.badges.queued, variant: `secondary` }
      break
    case `failed`:
      out.alert = { title: COPY.failed, message: item.error && item.error.length > 0 ? item.error : COPY.failedUnknown }
      if (act) out.button = { action: `retry`, label: ACTIONS.retry.label, icon: ACTIONS.retry.icon }
      break
    case `absent`:
      if (kind.managed) out.badge = { text: COPY.badges.absent, variant: `ghost` }
      else if (act && (!item.source || item.sourceOnline)) out.button = { action: `download`, label: ACTIONS.download.label, icon: ACTIONS.download.icon }
      else out.badge = { text: COPY.badges.absent, variant: `ghost` }
      break
    case `unsupported`:
      out.badge = { text: item.needs?.vramMb ? COPY.badges.unsupportedGpu : COPY.badges.unsupported, variant: `outline` }
      break
    default:
      out.badge = { text: COPY.badges.unknown, variant: `ghost` }
  }
  return out
}

function hardwareLine(models: DeviceModels): string | null {
  const hw = models.hardware
  if (!hw) return null
  const parts: string[] = []
  if (hw.gpu) parts.push(hw.vramMb ? `${hw.gpu} ${gib(hw.vramMb)} GB` : hw.gpu)
  if (hw.ramMb) parts.push(COPY.ram.replace(`{gb}`, gib(hw.ramMb)))
  return parts.length > 0 ? parts.join(` · `) : null
}

function notice(ctx: DeviceModelsContext): DeviceModelsView[`notice`] {
  if (ctx.local || !ctx.owner) return null
  const fill = (n: { type: string; title: string; message: string }) => ({
    type: n.type,
    title: n.title.replace(`{device}`, ctx.device),
    message: n.message.replace(`{device}`, ctx.device),
  })
  if (!ctx.capable) return fill(COPY.notices.update)
  if (!ctx.online) return fill(COPY.notices.offline)
  return null
}

/** #EXP-2302: the report's items, then (owner only) the peer rows: every
 *  installed `ui` item with a sha256 on the owner's other devices whose id the
 *  report lacks, as `absent` with its source (the first online peer holding
 *  it, else the first). */
export function deviceModelItems(models: DeviceModels | null, ctx: Pick<DeviceModelsContext, `owner` | `peers`> & { local?: boolean }): DeviceModelEntry[] {
  // Private: a non-owner gets no `ui` item at all, not even its name.
  const own: DeviceModelEntry[] = (models?.items ?? [])
    .filter((item) => ctx.owner || ctx.local || item.kind !== `ui`)
    .map((item) => ({ ...item, source: null }))
  if (!ctx.owner || !ctx.peers) return own
  const seen = new Set(own.map((item) => item.id))
  const holds = (peer: DeviceModelPeer, id: string) =>
    (peer.models?.items ?? []).some((i) => i.id === id && i.kind === `ui` && i.state === `installed` && !!i.sha256)
  const out = [...own]
  for (const peer of ctx.peers) {
    for (const item of peer.models?.items ?? []) {
      if (item.kind !== `ui` || item.state !== `installed` || !item.sha256 || seen.has(item.id)) continue
      seen.add(item.id)
      const source = ctx.peers.find((p) => p.online && holds(p, item.id)) ?? peer
      out.push({
        ...item,
        state: `absent`,
        active: false,
        received: null,
        error: null,
        source: { deviceId: source.deviceId, device: source.device },
        sourceOnline: source.online,
      })
    }
  }
  return out
}

/** #EXP-2248: the Models block for one device report; null `models` (never
 *  reported) = no block at all. */
export function deviceModelsView(models: DeviceModels | null, ctx: DeviceModelsContext): DeviceModelsView | null {
  if (!models) return null
  const all = deviceModelItems(models, ctx)
  const groups: DeviceModelGroup[] = []
  for (const kind of KINDS) {
    const items = all.filter((item) => item.kind === kind.kind)
    if (items.length === 0) continue
    groups.push({
      kind: kind.kind,
      title: (COPY.groups as Record<string, string>)[kind.kind],
      icon: kind.icon,
      rows: items.map((item) => row(item, kind, ctx)),
    })
  }
  const segments = KINDS.map((kind) => ({
    kind: kind.kind,
    label: (COPY.groups as Record<string, string>)[kind.kind],
    value: all.filter((item) => item.kind === kind.kind && item.state === `installed`).reduce((sum, item) => sum + item.bytes, 0),
    tone: kind.tone,
  })).filter((segment) => segment.value > 0)
  const used = segments.reduce((sum, segment) => sum + segment.value, 0)
  return {
    hardware: hardwareLine(models),
    meter:
      used > 0
        ? { label: COPY.used.replace(`{size}`, modelSize(used)), value: models.dir, max: used + Math.max(0, models.freeBytes ?? 0), segments }
        : null,
    notice: notice(ctx),
    groups,
  }
}

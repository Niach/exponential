// #EXP-2524: THE genUI model block of a device's settings and the device's
// own pick of the model `generate_ui` runs on. Pure and byte-locked by
// `fixtures/genui-model.json` (`cases`, `effectiveCases`, `clampCases`,
// `signedInCases`), which every mirror replays: desktop
// `domain::genui_model`, iOS `ExpCore/Sources/Domain/GenuiModel.swift`,
// Android `domain/GenuiModel.kt`, web `@exp/domain-contract/genui-model`.
// The fixture's `$comment` holds the rules; this is the reference.

import fixture from "../fixtures-runtime/genui-model.json" with { type: "json" }
import { deviceModelItems, type DeviceModelPeer, type DeviceModels } from "./device-models"

export const GENUI_MODEL_COPY = fixture.copy
export const GENUI_MODEL_TEST_IDS = fixture.testIds
/** The device cap a build advertises once it reads `genuiModel` and serves
 *  `generate_ui`. */
export const GENUI_MODEL_CAP = fixture.cap
export const GENUI_MODEL_OFF = fixture.off
export const GENUI_MODEL_LOCAL_PREFIX = fixture.localPrefix
export const GENUI_FALLBACK_DEFAULT = fixture.fallbackDefault
/** #EXP-2302: the local model `local` / `local:` alone means. */
export const GENUI_LOCAL_DEFAULT = fixture.localDefault
/** #EXP-2717: the local model the default runs as below `belowRamMb` of RAM. */
export const GENUI_LOCAL_LOW_RAM = fixture.localLowRam as { model: string; belowRamMb: number }
export const GENUI_HOSTED = fixture.hosted as { value: string; label: string }[]
/** The `generate_ui` tool the device serves while the setting is on. */
export const GENUI_TOOL = fixture.tool

export type GenuiReason = `noLogin` | `notDownloaded` | `noRuntime`

/** The two `launchDefaults` keys (absent model = Off, absent fallback = haiku). */
export interface GenuiSettings {
  genuiModel?: string | null
  genuiFallback?: string | null
}

export interface GenuiModelContext {
  settings: GenuiSettings
  /** `devices.models` (device-models.json), null = never reported. */
  models: DeviceModels | null
  /** #EXP-2302: the owner's other devices (device-models.json ctx.peers). */
  peers?: DeviceModelPeer[] | null
  /** `claudeSignedIn(devices.agent_accounts)`. */
  claudeSignedIn: boolean
  /** The client IS this device (its own IDE). */
  local: boolean
  owner: boolean
  online: boolean
  /** The device's caps carry `cap`. */
  capable: boolean
  device: string
}

export interface GenuiChoice {
  value: string
  label: string
  disabled: boolean
  description: string | null
}

export interface GenuiModelView {
  title: string
  icon: string
  notice: { type: string; title: string; message: string } | null
  model: { label: string; value: string; disabled: boolean; options: GenuiChoice[] }
  fallback: { title: string; subtitle: string; value: string; disabled: boolean; options: GenuiChoice[] } | null
}

export interface GenuiAvailability {
  claudeSignedIn: boolean
  /** The ids of the `ui` models the device holds (`installed` or `bundled`). */
  installed: string[]
  /** This build carries the UI runtime and `runtime.genui` is installed. */
  localRuntime: boolean
  /** #EXP-2717: the device's total RAM in MiB (absent or null = unknown). */
  ramMb?: number | null
}

export interface GenuiEffective {
  /** The setting is on: runs get `generate_ui` (Off = no tool, no prompt line). */
  on: boolean
  /** The first model the tool tries, `off` when none is usable. */
  model: string
  /** Every usable model in order: the chosen one, then the fallback. */
  chain: string[]
  /** What was passed over and why (never silent). */
  skipped: { model: string; reason: GenuiReason }[]
}

const COPY = fixture.copy
const HOSTED_VALUES = GENUI_HOSTED.map((h) => h.value)
const LOCAL_ID = new RegExp(fixture.localIdPattern)

function isLocal(value: string): boolean {
  return value.startsWith(GENUI_MODEL_LOCAL_PREFIX) && LOCAL_ID.test(value.slice(GENUI_MODEL_LOCAL_PREFIX.length))
}

/** The server's clamp (and every reader's): a model that is not hosted or a
 *  well-formed `local:` id is dropped (= Off, never stored as `off`); a
 *  fallback that is not Off or hosted is dropped (= the default). */
export function clampGenuiSettings(input: GenuiSettings): GenuiSettings {
  const out: GenuiSettings = {}
  let model = input.genuiModel
  if (model === GENUI_MODEL_LOCAL_PREFIX.slice(0, -1) || model === GENUI_MODEL_LOCAL_PREFIX) model = `${GENUI_MODEL_LOCAL_PREFIX}${GENUI_LOCAL_DEFAULT}`
  if (typeof model === `string` && (HOSTED_VALUES.includes(model) || isLocal(model))) out.genuiModel = model
  const fallback = input.genuiFallback
  if (typeof fallback === `string` && (fallback === GENUI_MODEL_OFF || HOSTED_VALUES.includes(fallback))) {
    out.genuiFallback = fallback
  }
  return out
}

/** The stored model, Off when absent or unknown. */
export function genuiModelValue(settings: GenuiSettings): string {
  return clampGenuiSettings(settings).genuiModel ?? GENUI_MODEL_OFF
}

/** The stored fallback, the default when absent or unknown. */
export function genuiFallbackValue(settings: GenuiSettings): string {
  return clampGenuiSettings(settings).genuiFallback ?? GENUI_FALLBACK_DEFAULT
}

/** A device has a signed-in Claude login: `agent_accounts.claude.signedIn`
 *  or any of its profiles signed in. */
export function claudeSignedIn(agentAccounts: unknown): boolean {
  if (!agentAccounts || typeof agentAccounts !== `object`) return false
  const claude = (agentAccounts as Record<string, unknown>).claude as
    | { signedIn?: boolean | null; profiles?: { signedIn?: boolean | null }[] | null }
    | null
    | undefined
  if (!claude || typeof claude !== `object`) return false
  if (claude.signedIn === true) return true
  return (claude.profiles ?? []).some((p) => p?.signedIn === true)
}

const fill = (text: string, device: string) => text.replaceAll(`{device}`, device)

function hostedChoices(ctx: GenuiModelContext): GenuiChoice[] {
  return GENUI_HOSTED.map((h) => ({
    value: h.value,
    label: h.label,
    disabled: !ctx.claudeSignedIn,
    description: ctx.claudeSignedIn ? null : fill(COPY.reasons.noLogin, ctx.device),
  }))
}

function localInstalled(state: string): boolean {
  return state === `installed` || state === `bundled`
}

function notice(ctx: GenuiModelContext): GenuiModelView[`notice`] {
  if (ctx.local) return null
  const n = !ctx.owner
    ? COPY.notices.readOnly
    : !ctx.capable
      ? COPY.notices.update
      : !ctx.online
        ? COPY.notices.offline
        : null
  return n ? { type: n.type, title: fill(n.title, ctx.device), message: fill(n.message, ctx.device) } : null
}

/** #EXP-2524: the genUI block of one device's settings. */
export function genuiModelView(ctx: GenuiModelContext): GenuiModelView {
  const disabled = !ctx.local && (!ctx.owner || !ctx.capable)
  const off: GenuiChoice = { value: GENUI_MODEL_OFF, label: COPY.off, disabled: false, description: null }
  const locals: GenuiChoice[] = deviceModelItems(ctx.models, ctx)
    .filter((item) => item.kind === `ui`)
    .map((item) => {
      const ready = localInstalled(item.state)
      return {
        value: `${GENUI_MODEL_LOCAL_PREFIX}${item.id}`,
        label: COPY.local.replace(`{name}`, item.name),
        disabled: !ready,
        description: ready ? null : COPY.reasons.notDownloaded,
      }
    })
  const options = [off, ...locals, ...hostedChoices(ctx)]
  const stored = genuiModelValue(ctx.settings)
  const value = options.some((o) => o.value === stored) ? stored : GENUI_MODEL_OFF
  return {
    title: COPY.title,
    icon: fixture.icon,
    notice: notice(ctx),
    model: { label: COPY.model, value, disabled, options },
    fallback:
      value === GENUI_MODEL_OFF
        ? null
        : {
            title: COPY.fallback,
            subtitle: COPY.fallbackSubtitle,
            value: genuiFallbackValue(ctx.settings),
            disabled,
            options: [{ ...off }, ...hostedChoices(ctx)],
          },
  }
}

function unavailable(model: string, a: GenuiAvailability): GenuiReason | null {
  if (HOSTED_VALUES.includes(model)) return a.claudeSignedIn ? null : `noLogin`
  const id = model.slice(GENUI_MODEL_LOCAL_PREFIX.length)
  if (!a.installed.includes(id)) return `notDownloaded`
  return a.localRuntime ? null : `noRuntime`
}

/** #EXP-2717: below `localLowRam.belowRamMb` the default local model runs as
 *  the low-RAM one, when that one is installed. */
function lowRamModel(chosen: string, a: GenuiAvailability): string {
  if (chosen !== `${GENUI_MODEL_LOCAL_PREFIX}${GENUI_LOCAL_DEFAULT}`) return chosen
  if (a.ramMb == null || a.ramMb >= GENUI_LOCAL_LOW_RAM.belowRamMb) return chosen
  return a.installed.includes(GENUI_LOCAL_LOW_RAM.model) ? `${GENUI_MODEL_LOCAL_PREFIX}${GENUI_LOCAL_LOW_RAM.model}` : chosen
}

/** #EXP-2524: what the device's `generate_ui` runs on: the chosen model,
 *  else the fallback, else nothing (the tool then answers `copy.errors.unavailable`). */
export function effectiveGenuiModel(settings: GenuiSettings, availability: GenuiAvailability): GenuiEffective {
  const chosen = lowRamModel(genuiModelValue(settings), availability)
  if (chosen === GENUI_MODEL_OFF) return { on: false, model: GENUI_MODEL_OFF, chain: [], skipped: [] }
  const chain: string[] = []
  const skipped: GenuiEffective[`skipped`] = []
  for (const model of [chosen, genuiFallbackValue(settings)]) {
    if (model === GENUI_MODEL_OFF || chain.includes(model) || skipped.some((s) => s.model === model)) continue
    const reason = unavailable(model, availability)
    if (reason) skipped.push({ model, reason })
    else chain.push(model)
  }
  return { on: true, model: chain[0] ?? GENUI_MODEL_OFF, chain, skipped }
}

/** A model's name in sentences (`Claude Haiku`, the local id, `Off`). */
export function genuiModelLabel(model: string): string {
  if (model === GENUI_MODEL_OFF) return COPY.off
  const hosted = GENUI_HOSTED.find((h) => h.value === model)
  if (hosted) return hosted.label
  return model.startsWith(GENUI_MODEL_LOCAL_PREFIX) ? model.slice(GENUI_MODEL_LOCAL_PREFIX.length) : model
}

/** `noAdapter` comes from a job's chain (`model-jobs.json`). */
export type GenuiFailure = GenuiReason | `noAdapter` | `failedChecks` | `failedCall`

/** The tool's error text when no model is usable or every one failed:
 *  `copy.errors.unavailable` over `{label}: {why}` parts joined by `; `
 *  (why = `copy.errors.reasons[reason]`, {message} filled). */
export function genuiUnavailableMessage(parts: { model: string; reason: GenuiFailure; message?: string | null }[]): string {
  const reasons = COPY.errors.reasons as Record<GenuiFailure, string>
  const list = parts
    .map((p) => `${genuiModelLabel(p.model)}: ${reasons[p.reason].replace(`{message}`, p.message ?? ``)}`)
    .join(`; `)
  return COPY.errors.unavailable.replace(`{reasons}`, list.length > 0 ? list : COPY.errors.none)
}

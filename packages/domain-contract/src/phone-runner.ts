// #EXP-2746 (fixtures/phone-runner.json): a phone as a device that runs
// sessions on its on-device model. The phones run the Rust core
// (phone-runner-ffi `hold_reason`); this is the pure TS reference the web
// reads (the agent's and models' labels, what a phone's models report
// holds) and phone-runner.test.ts replays `holdCases` through.
import fixture from "../fixtures-runtime/phone-runner.json"

export const PHONE_RUNNER = fixture
export const PHONE_RUNNER_COPY = fixture.copy

/** The device kind of a phone (contract `deviceKind`). */
export const PHONE_KIND = `phone`
/** The phone's agent (contract `localAgent`). */
export const LOCAL_AGENT = `local`
/** The cap a phone that runs sessions advertises. */
export const LOCAL_MODEL_CAP = `local-model`

/** The `local` agent's display label ("On-device"). */
export const LOCAL_AGENT_LABEL: string = fixture.agentLabel

/** A local model's label (`modelLabels`), the id for one this build does
 *  not know. */
export function localModelLabel(id: string): string {
  return (fixture.modelLabels as Record<string, string>)[id] ?? id
}

/** The `devices.models` item id a phone reports a local model as. */
export function localModelItemId(id: string): string {
  return `llm.${id}`
}

interface ModelsReportLike {
  items?: readonly { id: string; state?: string | null; active?: boolean | null }[] | null
}

/** The local models the phone's models report holds (state `installed`),
 *  by their `localModel` id, in report order. */
export function installedLocalModels(models: ModelsReportLike | null | undefined): string[] {
  return (models?.items ?? [])
    .filter((item) => item.id.startsWith(`llm.`) && item.state === `installed`)
    .map((item) => item.id.slice(4))
}

/** The model a send without a pick runs on: the active installed one, else
 *  the first installed one, else null (no model = no pickup). */
export function activeLocalModel(models: ModelsReportLike | null | undefined): string | null {
  const installed = (models?.items ?? []).filter((item) => item.id.startsWith(`llm.`) && item.state === `installed`)
  const pick = installed.find((item) => item.active) ?? installed[0]
  return pick ? pick.id.slice(4) : null
}

export type Thermal = `nominal` | `fair` | `serious` | `critical`

export interface RunnerLimits {
  enabled: boolean
  onlyWhileCharging: boolean
  /** Hold below this battery level unless charging (0 = never). */
  minBatteryPercent: number
  pauseWhenHot: boolean
}

export interface PhoneConditions {
  charging: boolean
  batteryPercent: number
  lowPower: boolean
  thermal: Thermal
}

export type HoldReason = keyof typeof fixture.statusCopy.holds

/** Whether (and why) the phone holds its work; null = it runs. Heat first
 *  (even while charging; `critical` regardless of the switch), then the
 *  charging rule, then the battery floor (charging lifts it), then the
 *  system's low-power mode (charging lifts it too). */
export function holdReason(limits: RunnerLimits, conditions: PhoneConditions): HoldReason | null {
  if (!limits.enabled) return `off`
  if (conditions.thermal === `critical` || (limits.pauseWhenHot && conditions.thermal === `serious`)) return `tooHot`
  if (limits.onlyWhileCharging && !conditions.charging) return `notCharging`
  if (!conditions.charging && conditions.batteryPercent < limits.minBatteryPercent) return `lowBattery`
  if (conditions.lowPower && !conditions.charging) return `lowPower`
  return null
}

/** A hold's status line (`statusCopy.holds`). */
export function holdStatus(reason: HoldReason): string {
  return fixture.statusCopy.holds[reason]
}

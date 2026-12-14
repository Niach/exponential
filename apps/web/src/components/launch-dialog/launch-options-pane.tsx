import {
  AgentPickerTabs,
  EffortPicker,
  ModelPicker,
  GlassGroup,
  GlassToggleRow,
  type ValueChoice,
} from "@exp/ui"
import {
  agentEffortValues,
  agentModelValues,
  agentSupportsAccountRotation,
} from "@/lib/coding-launch-prefs"

import { contract } from "@exp/domain-contract"
import { installedLocalModels, localModelLabel } from "@exp/domain-contract/phone-runner"
import { deviceAgentNotReady, isLocalAgent, type SteerDevice } from "@/lib/steer-devices"
import { DeviceReadinessNotice } from "@/components/device-readiness-notice"

// The agent options cluster (EXP-257; the launch dialog's right half until
// EXP-825 retired that dialog for the Agent page composer, whose inline
// options line lives in `launch-options-line.tsx`). What remains here is
// shared by the device-settings defaults editor and the trigger editor:
// EXP-481 split the agent strip + model/effort/toggles cluster into
// `AgentOptionsFields` so the device-settings dialog's defaults editor
// renders the identical controls without duplicating them.
// EXP-615 adds the `trigger` variant of that cluster: the exact same
// strip and selects (the agent seeds to the bound device's default launch
// agent; blank model/effort store NULL), minus the run-time toggles — an
// unattended run never parks on plan mode.
// EXP-616 dresses the cluster in the iOS grouped-glass vocabulary: rows of
// label-leading pickers and toggles (`@exp/ui` glass-rows).
// EXP-694 collapses it into ONE card on every client (the Android device-edit
// stack is the reference): the agent strip is the group's EMBEDDED FIRST ROW
// — no "Agent" label above it, no floating capsule — and model, effort, the
// run-time toggles are the rows under it. EXP-862 dropped the account footer
// that used to close the card (accounts live on their own page, never in a
// launcher). The device/"Runs on" picker is NOT part of this card: the caller keeps
// it in its own group ABOVE.


// An empty string is no usable option identity; the blank "CLI default"
// effort rides this sentinel inside the dialog only. Models have NO blank
// (owner 2026-10-15: every model is explicit, codex included).
export const CLI_DEFAULT_EFFORT = `cli-default`

// Display labels derive from the contract values (same rule as the iOS and
// Android sheets), so a new contract value can never render unlabeled; the
// multi-word slugs get explicit labels.
const MODEL_LABELS: Record<string, string> = {
  "gpt-6.3-astra": `GPT-6.3 Astra`,
  "gpt-6.2-sol": `GPT-6.2 Sol`,
  "gpt-6.2-astra": `GPT-6.2 Astra`,
  "gpt-6.1-terra": `GPT-6.1 Terra`,
  "gpt-6.1-sol": `GPT-6.1 Sol`,
  "gpt-6-astra": `GPT-6 Astra`,
  "gpt-6-sol": `GPT-6 Sol`,
  "gpt-6-luna": `GPT-6 Luna`,
  "gpt-5.6-terra": `GPT-5.6 Terra`,
  "gpt-5.6-luna": `GPT-5.6 Luna`,
  "grok-4.5": `Grok 4.5`,
}

export function modelLabel(value: string): string {
  // #EXP-2746: a phone's on-device model by phone-runner.json `modelLabels`.
  if ((contract.localModel.values as readonly string[]).includes(value)) return localModelLabel(value)
  return MODEL_LABELS[value] ?? value.charAt(0).toUpperCase() + value.slice(1)
}

/** THE model choices of `agent` for every model pick (the options line, the
 *  device defaults, the session composer's pin): the contract vocabulary in
 *  its order, no Default row. */
export function modelChoices(agent: string): ValueChoice[] {
  return agentModelValues(agent).map((value) => ({
    value,
    label: modelLabel(value),
  }))
}

/** #EXP-2746 (phone-runner.json): the model choices of `agent` on `device`:
 *  a phone's local models are each disabled until its models report holds
 *  `llm.<id>` installed; every other agent = `modelChoices`. */
export function deviceModelChoices(
  agent: string,
  device: Pick<SteerDevice, `models`> | undefined
): ValueChoice[] {
  const choices = modelChoices(agent)
  if (!isLocalAgent(agent)) return choices
  const installed = installedLocalModels(device?.models)
  return choices.map((choice) => (installed.includes(choice.value) ? choice : { ...choice, disabled: true }))
}

export function effortLabel(value: string): string {
  return value === `xhigh` ? `XHigh` : modelLabel(value)
}

/** The launch variant's run-time switches — never rendered for a trigger,
 * which has nobody to steer a plan. */
interface LaunchToggleProps {
  /** EXP-1005: the device-settings toggle only — absent in the launch
   * composer, which never shows it. Start every run on the login with the
   * most headroom and move a rate-limited run to another one between turns. */
  autoRotateAccounts?: boolean
  onAutoRotateAccountsChange?: (value: boolean) => void
}

type AgentOptionsFieldsProps = {
  idPrefix: string
  /** `` in the trigger variant = device default. */
  agent: string
  availableAgents: string[]
  onAgentChange: (agent: string) => void
  model: string
  onModelChange: (model: string) => void
  effortValue: string
  onEffortChange: (effort: string) => void
  /**
   * EXP-749/EXP-773: the machine the run lands on. Pickers never FILTER on
   * what it can drive over ACP; an agent outside its reported set gets a
   * one-line "not ready" note under the strip instead (and the caller blocks
   * the start). Absent (or a build that never reported) = no note.
   */
  device?: SteerDevice
} & (
  | ({ variant?: `launch` } & LaunchToggleProps)
  | { variant: `trigger` }
)

/** The agent strip + model/effort selects + capability toggles — shared
 * by the trigger editor and the device-settings defaults editor.
 * `idPrefix` keeps element ids unique when both render at once. */
export function AgentOptionsFields(props: AgentOptionsFieldsProps) {
  const {
    idPrefix,
    agent,
    availableAgents,
    onAgentChange,
    model,
    onModelChange,
    effortValue,
    onEffortChange,
    device,
  } = props
  const trigger = props.variant === `trigger`
  const toggles = props.variant === `trigger` ? null : props
  // A model or effort is only meaningful against a pinned agent (the server
  // validates the pair). A trigger's strip seeds to the bound device's
  // default agent, so `` only happens while no device is bound yet.
  const pinned = !trigger || agent !== ``
  const effortSentinel = CLI_DEFAULT_EFFORT
  const sentinelLabel = `CLI default`
  const modelOptions: ValueChoice[] = pinned ? modelChoices(agent) : []
  const effortOptions: ValueChoice[] = [
    { value: effortSentinel, label: sentinelLabel },
    ...(pinned
      ? agentEffortValues(agent).map((value) => ({
          value,
          label: effortLabel(value),
        }))
      : []),
  ]
  return (
    // EXP-694: ONE card — the agent strip is its first row, everything the
    // agent runs with follows underneath.
    <GlassGroup>
      {availableAgents.length > 1 && (
        /* EXP-862: the shared picker's TABS variant — one strip, one set of
           marks and labels, wherever an agent is picked side by side. The
           card's own padding replaces the strip's page padding (EXP-694: the
           strip is the group's first ROW, not a control floating over it). */
        <AgentPickerTabs
          value={agent}
          agents={availableAgents}
          onChange={onAgentChange}
          className="px-2 py-2"
        />
      )}
      {/* EXP-773: with the PTY path gone a not-ready combination cannot
          start at all — the caller disables the start button on the same
          predicate. EXP-1196: the device's failing doctor row says why, with
          its action; the old sentence stays for builds without a doctor. */}
      <DeviceReadinessNotice
        device={device}
        agent={agent}
        notReady={deviceAgentNotReady(device, agent)}
        className="block px-4 py-2 text-caption text-muted-foreground"
      />
      <ModelPicker
        triggerVariant="row"
        width="md"
        value={model === `` ? null : model}
        onChange={onModelChange}
        models={modelOptions}
        disabled={!pinned}
      />
      <EffortPicker
        mobileTitle={agent === `codex` ? `Reasoning` : `Effort`}
        value={effortValue === `` ? effortSentinel : effortValue}
        onChange={(value) =>
          onEffortChange(trigger && value === effortSentinel ? `` : value)
        }
        efforts={effortOptions}
        disabled={trigger && !pinned}
      />
      {/* EXP-694: the run-time switches are rows of the SAME card now — a
          trigger never gets them (nobody is there to steer a plan), and a
          capability the agent lacks simply drops its row. */}
      {toggles &&
        agentSupportsAccountRotation(agent) &&
        toggles.autoRotateAccounts !== undefined &&
        toggles.onAutoRotateAccountsChange && (
          <GlassToggleRow
            id={`${idPrefix}-auto-rotate-accounts`}
            label="Auto-rotate accounts"
            checked={toggles.autoRotateAccounts}
            onCheckedChange={toggles.onAutoRotateAccountsChange}
          />
        )}
    </GlassGroup>
  )
}

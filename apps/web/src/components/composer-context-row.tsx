// #EXP-2668 (composer-context-row.json) → #EXP-2696 plan v4: the reply
// composer's context row UNDER the box, left-aligned: WHERE a message goes
// (the team scope), then WHERE it runs (device · account). Every value
// is THE genUI Select with the quiet `subtle` trigger; a value the composer
// cannot change is the same Select `readOnly` (no chevron, no hover).
import type { ReactNode } from "react"
import { cn, useIsMobile, type AccountPickerOption, type DevicePickerDevice } from "@exp/ui"
import { COMPOSER_CONTEXT_ROW } from "@exp/domain-contract/composer-context-row"
import { GenuiSelect } from "@/components/genui-select"

export const CONTEXT_COPY = COMPOSER_CONTEXT_ROW.copy
const TEST_IDS = COMPOSER_CONTEXT_ROW.testIds

/** One right-hand value: THE Select's props (options, value, …). */
export interface ContextPick {
  id: `device` | `account` | `design`
  options: readonly ContextOption[]
  value: string | null
  placeholder: string
  /** The phone sheet's title. */
  title: string
  readOnly?: boolean
  disabled?: boolean
  onChange?: (value: string) => void
}

export interface ContextOption {
  value: string
  label: string
  icon?: string
  hint?: string
  description?: string
  section?: string
  disabled?: boolean
}

/** #EXP-2772 (composer-context-row.json `design`): a session's design
 *  system, THE Select read-only at the row's start. */
export function designPickOf(designSystem: { id: string; name: string; version: number }): ContextPick {
  return {
    id: `design`,
    title: `${CONTEXT_COPY.designTitle}: ${designSystem.name} v${designSystem.version}`,
    placeholder: designSystem.name,
    value: designSystem.id,
    readOnly: true,
    options: [{ value: designSystem.id, label: designSystem.name, icon: `settings-design-systems` }],
  }
}

/** THE device picker's rows as a context pick. */
export function devicePickOf(binding: {
  value: string | null
  devices: readonly DevicePickerDevice[]
  onChange: (deviceId: string) => void
}): ContextPick {
  return {
    id: `device`,
    title: CONTEXT_COPY.deviceTitle,
    placeholder: binding.devices.length === 0 ? CONTEXT_COPY.noDevice : CONTEXT_COPY.chooseDevice,
    value: binding.value,
    disabled: binding.devices.length === 0,
    options: binding.devices.map((device) => ({
      value: device.id,
      label: device.name,
      icon: device.icon ?? (device.kind === `server` ? `ui-server` : `ui-device`),
      ...(typeof device.description === `string` ? { description: device.description } : {}),
      ...(device.section ? { section: device.section } : {}),
      ...(device.disabled ? { disabled: true } : {}),
    })),
    onChange: binding.onChange,
  }
}

/** THE account picker's rows as a context pick. */
export function accountPickOf(
  binding: { value: string | null; options: readonly AccountPickerOption[]; onChange: (key: string) => void },
  cli: string | null
): ContextPick {
  return {
    id: `account`,
    title: CONTEXT_COPY.accountTitle,
    placeholder: binding.options.length === 0 ? (cli === `codex` ? `Codex` : `Claude`) : CONTEXT_COPY.chooseAccount,
    value: binding.value,
    options: binding.options.map((option) => ({
      value: option.key,
      label: option.email,
      icon: `settings-account`,
      hint: option.agent === `codex` ? `Codex` : `Claude`,
      ...(typeof option.hint === `string` && option.hint ? { description: option.hint } : {}),
    })),
    onChange: binding.onChange,
  }
}

/** The `.xui-container` of a content-sized surface has no intrinsic width
 *  (#EXP-2663): lift it so the trigger hugs its text. */
const HUG = `[&_.xui-container]:w-max! [&_.xui-container]:[container-type:normal]!`

export function ComposerContextRow({ start, picks, className }: { start?: ReactNode; picks: readonly ContextPick[]; className?: string }) {
  const isMobile = useIsMobile()
  if (!start && picks.length === 0) return null
  return (
    // #EXP-2696 plan v4: the quiet row UNDER the box, left-aligned (the
    // scope first, then device · account); each value ellipsizes at its
    // cap, then the row scrolls behind a fade.
    <div
      data-testid={TEST_IDS.row}
      className={cn(
        `flex min-w-0 items-center gap-1 overflow-x-auto px-1 pr-6 [scrollbar-width:none] [mask-image:linear-gradient(to_right,black_calc(100%-24px),transparent)]`,
        className
      )}
    >
      {start && (
        <div data-testid={TEST_IDS.start} className={cn(`flex shrink-0 items-center`, isMobile && `min-h-11`, HUG)}>
          {start}
        </div>
      )}
      {picks.map((pick) => (
        // A value never paints over its neighbour: it keeps its (capped,
        // ellipsized) width; past the caps the row scrolls.
        <span key={pick.id} className={cn(`inline-flex shrink-0`, isMobile && `min-h-11 items-center`, HUG)} data-testid={TEST_IDS[pick.id]}>
          <GenuiSelect
            surfaceId={`context-${pick.id}`}
            disabled={pick.disabled}
            style={{ maxWidth: isMobile ? 132 : 240 }}
            props={{
              name: pick.id,
              label: pick.title,
              triggerVariant: `subtle`,
              placeholder: pick.placeholder,
              title: pick.title,
              align: `start`,
              popupMinWidth: 260,
              searchable: pick.options.length > COMPOSER_CONTEXT_ROW.searchFrom,
              value: pick.value ?? ``,
              options: pick.options.map((option) => ({ ...option })),
              ...(pick.readOnly ? { readOnly: true } : {}),
            }}
            onChange={(value) => pick.onChange?.(Array.isArray(value) ? (value[0] ?? ``) : value)}
          />
        </span>
      ))}
    </div>
  )
}

// #EXP-2668 (composer-context-row.json): the composer's context row UNDER
// the card (like the Claude app's): WHERE a message goes on the left (the
// team scope), WHERE it runs on the right (device · account). Every value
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
  id: `device` | `account`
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
    <div data-testid={TEST_IDS.row} className={cn(`flex min-w-0 items-center gap-2 px-1`, className)}>
      <div
        data-testid={TEST_IDS.start}
        // Phones: the one-line reply leaves the text its room; the scope
        // reads short (it opens the same pick).
        className={cn(`flex shrink-0 items-center`, isMobile && `max-w-24 overflow-hidden [mask-image:linear-gradient(to_right,black_calc(100%-12px),transparent)]`, HUG)}
      >
        {start}
      </div>
      <div className="ml-auto flex min-w-0 items-center gap-0.5">
        {picks.map((pick) => (
          // A value never paints over its neighbour: it keeps its (capped,
          // ellipsized) width.
          <span key={pick.id} className={cn(`inline-flex shrink-0`, isMobile && `min-h-11 items-center`, HUG)} data-testid={TEST_IDS[pick.id]}>
            <GenuiSelect
              surfaceId={`context-${pick.id}`}
              disabled={pick.disabled}
              // Phones: each value ellipsizes short so the row never wraps
              // and the text keeps its line.
              style={isMobile ? { maxWidth: 104 } : { maxWidth: 240 }}
              props={{
                name: pick.id,
                label: pick.title,
                triggerVariant: `subtle`,
                placeholder: pick.placeholder,
                title: pick.title,
                align: `end`,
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
    </div>
  )
}

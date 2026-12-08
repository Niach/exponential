// #EXP-2625 (fixtures/select-picker.json, read its `$comment`): the Select
// as THE shared picker: presets (radio rows over a multiple pick), the
// search field past `SELECT_SEARCH_AFTER` options, the avatar column and
// the phone sheet. Pure rules; the core's twin replays the same fixture.
import { menuPresentsAsSheet } from "./overlay"
import { avatarInitials } from "./web/primitives/avatar-color"

/** A Select's search field shows past this many options (or `searchable`). */
export const SELECT_SEARCH_AFTER = 8

export interface SelectPickerOption {
  value: string
  label?: string
  disabled?: boolean
  image?: string
}

export interface SelectPreset {
  label: string
  /** The option values it sets; none = every enabled option. */
  values?: string[] | null
  disabled?: boolean
  icon?: string
}

/** A preset's set: its `values` that name an option, in option order; no
 *  `values` = every enabled option. */
export function selectPresetSet(preset: SelectPreset, options: readonly SelectPickerOption[]): string[] {
  if (preset.values == null) return options.filter((o) => !o.disabled).map((o) => o.value)
  const wanted = new Set(preset.values)
  return options.filter((o) => wanted.has(o.value)).map((o) => o.value)
}

/** Each preset's state: checked = the chosen values (unknown ones ignored)
 *  equal its non-empty set; only the first matching preset reads checked. */
export function selectPresetStates(presets: readonly SelectPreset[], options: readonly SelectPickerOption[], value: readonly string[]): { checked: boolean; disabled: boolean }[] {
  const known = new Set(options.map((o) => o.value))
  const chosen = new Set(value.filter((v) => known.has(v)))
  let taken = false
  return presets.map((preset) => {
    const set = selectPresetSet(preset, options)
    const match = !taken && set.length > 0 && set.length === chosen.size && set.every((v) => chosen.has(v))
    if (match) taken = true
    return { checked: match, disabled: Boolean(preset.disabled) }
  })
}

/** The value a press on `preset` sets; null = refused (disabled). */
export function selectPresetPress(preset: SelectPreset, options: readonly SelectPickerOption[]): string[] | null {
  return preset.disabled ? null : selectPresetSet(preset, options)
}

/** Whether the popup shows its search field. */
export function selectShowsSearch(searchable: boolean, count: number): boolean {
  return searchable || count > SELECT_SEARCH_AFTER
}

/** The avatar column: when any option carries `image`, every row leads
 *  with the picture, else the label's initials. */
export function selectAvatars(options: readonly SelectPickerOption[]): { avatar: boolean; src: string | null; initials: string | null }[] {
  const column = options.some((o) => o.image !== undefined)
  return options.map((o) => (column ? { avatar: true, src: o.image ? o.image : null, initials: avatarInitials(o.label ?? o.value) } : { avatar: false, src: null, initials: null }))
}

/** A Select's popup is the bottom sheet exactly where a press Menu is. */
export function selectPresentsAsSheet(input: { width: number; hover: boolean; md?: number; formFactor?: `phone` | `wide` | null; hosted?: boolean }): boolean {
  return menuPresentsAsSheet(input)
}

/** The trigger's text when a preset reads checked: its label. */
export function selectCheckedPresetLabel(presets: readonly SelectPreset[], options: readonly SelectPickerOption[], value: readonly string[]): string | null {
  const states = selectPresetStates(presets, options, value)
  const i = states.findIndex((s) => s.checked)
  return i >= 0 ? presets[i]!.label : null
}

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
  /** The trigger's text once chosen. */
  selectedLabel?: string
  disabled?: boolean
  image?: string
  /** #EXP-2628: a mono id leading the label (`EXP-12`); the search matches it. */
  identifier?: string
  /** The row's muted end run; the search matches it. */
  hint?: string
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

/** #EXP-2625 the trigger's text of a multiple Select: a checked preset's
 *  label, else past one pick the `countLabel` template, else one pick's
 *  label (or the joined labels without a `countLabel`); null = nothing
 *  chosen (the placeholder). */
export function selectTriggerText(presets: readonly SelectPreset[], options: readonly SelectPickerOption[], value: readonly string[], countLabel?: string | null): string | null {
  const preset = presets.length ? selectCheckedPresetLabel(presets, options, value) : null
  if (preset !== null) return preset
  const chosen = options.filter((o) => value.includes(o.value))
  if (chosen.length === 0) return null
  if (chosen.length > 1 && countLabel) return countLabel.replace(`{count}`, String(chosen.length))
  return chosen.map((o) => o.selectedLabel ?? o.label ?? o.value).join(`, `)
}

/** #EXP-2628: does `option` show for `query`? The trimmed query empty, or
 *  its label, identifier or hint holding it (case-insensitive substring).
 *  Every renderer's LOCAL filter (inline, unbound options). */
export function selectOptionMatches(option: { label?: string; value?: string; identifier?: string; hint?: string }, query: string): boolean {
  const needle = query.trim().toLowerCase()
  if (!needle) return true
  return [option.label ?? option.value ?? ``, option.identifier ?? ``, option.hint ?? ``].some((field) => field.toLowerCase().includes(needle))
}

/** #EXP-2628: the create row's text: `createLabel` with every `{query}` =
 *  the trimmed query, while that is not empty and no ENABLED option's label
 *  equals it case-insensitively; null = no row. */
export function selectCreateRow(createLabel: string | null | undefined, query: string, options: readonly SelectPickerOption[]): string | null {
  const q = query.trim()
  if (!createLabel || !q) return null
  const lower = q.toLowerCase()
  if (options.some((o) => !o.disabled && (o.label ?? o.value).toLowerCase() === lower)) return null
  return createLabel.split(`{query}`).join(q)
}

/** #EXP-2668 (`readOnlyCases`): a `readOnly` Select's text (what its trigger
 *  would read; nothing chosen = the placeholder) and its accessible name
 *  (`<label>: <text>`, the text alone without a label). */
export function selectReadOnly(input: {
  multiple: boolean
  options: readonly SelectPickerOption[]
  value: readonly string[]
  presets?: readonly SelectPreset[]
  countLabel?: string | null
  placeholder?: string | null
  label?: string | null
}): { text: string; a11yName: string } {
  const { options, value } = input
  const shown = input.multiple
    ? selectTriggerText(input.presets ?? [], options, value, input.countLabel)
    : (() => {
        const o = options.find((x) => x.value === value[0])
        return o ? (o.selectedLabel ?? o.label ?? o.value) : null
      })()
  const text = shown ?? input.placeholder ?? ``
  return { text, a11yName: input.label ? `${input.label}: ${text}` : text }
}

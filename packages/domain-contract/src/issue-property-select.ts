// #EXP-2628: an issue's Status, Priority and Estimate as THE genUI Select's
// props, the TS reference of `fixtures/issue-property-select.json` (its
// `$comment` is the spec). Mirrors: Rust `domain::issue_property_select`,
// Swift ExpCore `IssuePropertySelect`, Kotlin `domain/IssuePropertySelect`.

import fixture from "../fixtures-runtime/issue-property-select.json" with { type: "json" }
import estimate from "../fixtures-runtime/issue-estimate.json" with { type: "json" }

export const ISSUE_PROPERTY_SELECT_COPY = fixture.copy

export interface PropertySelectOption {
  label: string
  value: string
  icon?: string
  iconColor?: string
}

export interface PropertySelectProps {
  triggerVariant: `button`
  name: `status` | `priority` | `estimate`
  label: string
  title: string
  placeholder: string
  value: string
  options: PropertySelectOption[]
}

/** A resolved team status row as a surface offers it. */
export interface PropertySelectStatus {
  id: string
  name: string
  /** The resolved glyph (registry name). */
  icon: string
  /** The row's hex (custom rows paint it). */
  color?: string | null
  /** Null = a custom row. */
  builtinKey?: string | null
}

const base = (name: PropertySelectProps[`name`], title: string | null | undefined) => {
  const label = fixture.copy[name]
  return { triggerVariant: `button` as const, name, label, title: title || label, placeholder: label }
}

export function statusSelectProps(input: {
  statuses: readonly PropertySelectStatus[]
  value: string | null
  /** The PR automation rows: Do nothing trails. */
  none?: boolean
  title?: string | null
}): PropertySelectProps {
  const colors = fixture.builtinColors.status as Record<string, string>
  const options: PropertySelectOption[] = input.statuses.map((status) => ({
    label: status.name,
    value: status.id,
    icon: status.icon,
    iconColor: (status.builtinKey ? colors[status.builtinKey] : null) || status.color || fixture.colors.neutral,
  }))
  if (input.none) options.push({ label: fixture.copy.doNothing, value: `none`, icon: `ban`, iconColor: fixture.colors.neutral })
  return { ...base(`status`, input.title), value: input.value ?? ``, options }
}

export function prioritySelectProps(input: { value: string | null; title?: string | null }): PropertySelectProps {
  const colors = fixture.builtinColors.priority as Record<string, string>
  const options = fixture.priorities.map((row) => ({ label: row.label, value: row.value, icon: row.icon, iconColor: colors[row.value]! }))
  return { ...base(`priority`, input.title), value: input.value ?? ``, options }
}

const SCALES = estimate.scales as Record<string, number[]>

/** issue-estimate.json's full label: `L`, `1 point`, `3 points`. */
function estimateFullLabel(value: number, scale: string): string {
  if (scale === `tshirt`) {
    const index = SCALES.tshirt!.indexOf(value)
    if (index !== -1) return estimate.tshirtLabels[index]!
  }
  return value === 1 ? `1 point` : `${value} points`
}

/** issue-estimate.json `pickers`: the scale's ladder plus an off-ladder current value, in order. */
function estimateLadder(current: number | null, scale: string): number[] {
  const ladder = [...(SCALES[scale] ?? [])]
  if (current !== null && !ladder.includes(current)) ladder.push(current)
  return ladder.sort((a, b) => a - b)
}

export function estimateSelectProps(input: { scale: string; value: number | null; title?: string | null }): PropertySelectProps {
  const options: PropertySelectOption[] = [
    { label: fixture.copy.noEstimate, value: `none` },
    ...estimateLadder(input.value, input.scale).map((points) => ({ label: estimateFullLabel(points, input.scale), value: String(points) })),
  ]
  return { ...base(`estimate`, input.title), value: input.value === null ? `none` : String(input.value), options }
}

/** The Select's `change {value}` as the issue's estimate (null = cleared). */
export function estimateSelectChange(value: string): number | null {
  return /^\d+$/.test(value) ? Number(value) : null
}

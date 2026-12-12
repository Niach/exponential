// #ERR-52: no synced `ci_jobs` row may outgrow a client. One row over 2 MB
// (Android's CursorWindow) crashed the run page with SQLiteBlobTooBigException.
// The shape proxy caps each JSON column of the payload here: a `steps` /
// `needs` / `runs_on` array keeps its leading entries up to
// CI_JOB_SYNC_VALUE_MAX bytes, an oversized `matrix` object reads `{}`. No
// marker: what is left is the same column type every client already decodes
// (fewer steps = log groups without a step status, ci-run.json's fallback).
// The full row stays in Postgres; `ci.jobSteps` reads every step on demand.

import type { CiStepState } from "@exp/db-schema"

/** The most bytes one JSON column of a synced `ci_jobs` row carries. */
export const CI_JOB_SYNC_VALUE_MAX = 64 * 1024

/** A step's longest name (the runner's and GitHub's write caps). */
export const CI_STEP_NAME_MAX = 255
/** The most steps a job keeps (the runner's and GitHub's write caps). */
export const CI_STEPS_MAX = 256

const ARRAY_COLUMNS = [`steps`, `needs`, `runs_on`] as const
const OBJECT_COLUMNS = [`matrix`] as const

/** The planner's steps as stored: at most CI_STEPS_MAX, names cut. */
export function capStoredSteps(steps: CiStepState[]): CiStepState[] {
  return steps.slice(0, CI_STEPS_MAX).map((step) => (step.name.length > CI_STEP_NAME_MAX ? { ...step, name: step.name.slice(0, CI_STEP_NAME_MAX) } : step))
}

const encoder = new TextEncoder()
const byteLength = (text: string) => encoder.encode(text).byteLength

/** The longest leading part of `items` whose JSON fits `max` bytes. */
export function capJsonArray(items: unknown[], max = CI_JOB_SYNC_VALUE_MAX): unknown[] {
  let bytes = 2
  let kept = 0
  for (const item of items) {
    const size = byteLength(JSON.stringify(item) ?? `null`) + (kept > 0 ? 1 : 0)
    if (bytes + size > max) break
    bytes += size
    kept += 1
  }
  return kept === items.length ? items : items.slice(0, kept)
}

/** One column value, capped; `null` = it fits, leave it. Electric sends
 *  jsonb as JSON text; an already-parsed value is handled alike. */
function capValue(value: unknown, kind: `array` | `object`): unknown | null {
  const text = typeof value === `string` ? value : value == null ? null : JSON.stringify(value)
  if (text === null || text.length * 3 <= CI_JOB_SYNC_VALUE_MAX || byteLength(text) <= CI_JOB_SYNC_VALUE_MAX) return null
  let capped: unknown
  if (kind === `object`) {
    capped = {}
  } else {
    let parsed: unknown
    try {
      parsed = typeof value === `string` ? JSON.parse(value) : value
    } catch {
      parsed = null
    }
    capped = Array.isArray(parsed) ? capJsonArray(parsed) : []
  }
  return typeof value === `string` ? JSON.stringify(capped) : capped
}

/** Caps one synced row's JSON columns in place; true when it changed. */
export function capCiJobRow(row: Record<string, unknown>): boolean {
  let changed = false
  for (const column of ARRAY_COLUMNS) {
    const capped = column in row ? capValue(row[column], `array`) : null
    if (capped !== null) {
      row[column] = capped
      changed = true
    }
  }
  for (const column of OBJECT_COLUMNS) {
    const capped = column in row ? capValue(row[column], `object`) : null
    if (capped !== null) {
      row[column] = capped
      changed = true
    }
  }
  return changed
}

/** The ci-jobs shape response with every row's JSON columns capped. A body
 *  no bigger than the cap cannot hold an oversized value and passes as is,
 *  as does anything that is not Electric's message array. */
export function capCiJobsShapeBody(body: ArrayBuffer): ArrayBuffer {
  if (body.byteLength <= CI_JOB_SYNC_VALUE_MAX) return body
  let messages: unknown
  try {
    messages = JSON.parse(new TextDecoder().decode(body))
  } catch {
    return body
  }
  if (!Array.isArray(messages)) return body
  let changed = false
  for (const message of messages) {
    const value = (message as { value?: unknown } | null)?.value
    if (value && typeof value === `object` && capCiJobRow(value as Record<string, unknown>)) changed = true
  }
  if (!changed) return body
  const out = encoder.encode(JSON.stringify(messages))
  return out.buffer.slice(out.byteOffset, out.byteOffset + out.byteLength) as ArrayBuffer
}

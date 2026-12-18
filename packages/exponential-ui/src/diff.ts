// #EDE-358 (docs/diff-graph-contract.md §1): the Diff model, the same in the
// Rust core (`eui-core` `diff_view.rs`), Swift (`DiffModel.swift`) and Kotlin
// (`DiffModel.kt`), all replaying fixtures/diff.json. It reads ONE file's
// hunks-only patch (GitHub's PullFile `patch`: `@@` headers, signed lines,
// `\` notes) by the rules of packages/domain-contract `parsePatch` (the
// app's model ×4, EXP-895), so a genUI Diff and the app's FileDiffCard show
// the same rows. No catalog import (src/tree-key.ts's rule): the geometry is
// style.json `diff`, copied below and gated equal by src/diff.test.ts.

/** style.json `diff` (px). */
export interface DiffGeometry {
  headerHeight: number
  lineHeight: number
  gutterWidth: number
  signWidth: number
  paddingX: number
}

export const DIFF_VIEW: Readonly<DiffGeometry> = {
  headerHeight: 28,
  lineHeight: 18,
  gutterWidth: 40,
  signWidth: 16,
  paddingX: 12,
}

/** Every line number and count saturates here (i32::MAX), as the app's model. */
export const DIFF_LINE_MAX = 2147483647

export const DIFF_STATUSES = [`added`, `removed`, `modified`, `renamed`, `copied`] as const
export type DiffStatus = (typeof DIFF_STATUSES)[number]

/** The header's one-letter status (`A`, `D`, `M`, `R`, `C`). */
export const DIFF_STATUS_LETTER: Readonly<Record<DiffStatus, string>> = {
  added: `A`,
  removed: `D`,
  modified: `M`,
  renamed: `R`,
  copied: `C`,
}

export type DiffRowKind = `gap` | `hunk` | `add` | `del` | `context` | `meta`

export interface DiffRow {
  kind: DiffRowKind
  /** 1-based old-side number (`del`, `context`); else null. */
  old: number | null
  /** 1-based new-side number (`add`, `context`); else null. */
  new: number | null
  /** The line without its sign; a `hunk` row = the verbatim `@@` line; `gap` = "". */
  text: string
  /** `gap`: the unchanged lines it stands for; else 0. */
  count: number
}

export interface DiffModel {
  additions: number
  deletions: number
  binary: boolean
  rows: DiffRow[]
}

/** strings.json ids of the note a Diff without rows shows. */
export type DiffNote = `diffBinary` | `diffEmptyAdded` | `diffRemoved` | `diffRenamed` | `diffCopied` | `diffNoText`

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/

function clampDigits(digits: string): number {
  const n = Number(digits)
  if (!Number.isFinite(n)) return DIFF_LINE_MAX
  if (n <= 0) return 0
  return n > DIFF_LINE_MAX ? DIFF_LINE_MAX : Math.floor(n)
}

function step(n: number): number {
  return n >= DIFF_LINE_MAX ? DIFF_LINE_MAX : n + 1
}

/** An unknown or missing status reads `modified`. */
export function diffStatusOf(value: unknown): DiffStatus {
  return typeof value === `string` && (DIFF_STATUSES as readonly string[]).includes(value) ? (value as DiffStatus) : `modified`
}

/**
 * The patch → its rows. A `gap` row comes before each hunk whose skipped
 * context is > 0 (before the first: newStart − 1; between two: next.newStart
 * − (prev.newStart + prev.newLines)), then the `hunk` row, then its lines,
 * bounded by the header's counts (`\` notes never count). A line past the
 * counts ends the hunk; before any hunk, `Binary files …` / `GIT binary
 * patch` marks the file binary. Anything else is ignored. Not a string = empty.
 */
export function diffModel(patch: unknown): DiffModel {
  const model: DiffModel = { additions: 0, deletions: 0, binary: false, rows: [] }
  if (typeof patch !== `string` || patch === ``) return model
  let inHunk = false
  let hunks = 0
  let prevEnd = 0
  let remOld = 0
  let remNew = 0
  let oldNo = 0
  let newNo = 0
  for (const raw of patch.split(`\n`)) {
    if (raw.startsWith(`@@`)) {
      inHunk = false
      remOld = 0
      remNew = 0
      const m = HUNK_HEADER.exec(raw)
      if (!m) continue
      const oldStart = clampDigits(m[1])
      const oldLines = m[2] === undefined ? 1 : clampDigits(m[2])
      const newStart = clampDigits(m[3])
      const newLines = m[4] === undefined ? 1 : clampDigits(m[4])
      const skipped = Math.max(0, hunks === 0 ? newStart - 1 : newStart - prevEnd)
      if (skipped > 0) model.rows.push({ kind: `gap`, old: null, new: null, text: ``, count: skipped })
      model.rows.push({ kind: `hunk`, old: null, new: null, text: raw, count: 0 })
      hunks += 1
      prevEnd = Math.min(DIFF_LINE_MAX, newStart + newLines)
      inHunk = true
      remOld = oldLines
      remNew = newLines
      oldNo = oldStart
      newNo = newStart
      continue
    }
    if (inHunk && raw.startsWith(`\\`)) {
      model.rows.push({ kind: `meta`, old: null, new: null, text: raw.startsWith(`\\ `) ? raw.slice(2) : raw.slice(1), count: 0 })
      continue
    }
    if (inHunk && (remOld > 0 || remNew > 0)) {
      const sign = raw.charAt(0)
      if (sign === `+`) {
        model.additions += 1
        model.rows.push({ kind: `add`, old: null, new: newNo, text: raw.slice(1), count: 0 })
        newNo = step(newNo)
        remNew -= 1
        continue
      }
      if (sign === `-`) {
        model.deletions += 1
        model.rows.push({ kind: `del`, old: oldNo, new: null, text: raw.slice(1), count: 0 })
        oldNo = step(oldNo)
        remOld -= 1
        continue
      }
      if (sign === ` ` || raw === ``) {
        model.rows.push({ kind: `context`, old: oldNo, new: newNo, text: raw === `` ? `` : raw.slice(1), count: 0 })
        oldNo = step(oldNo)
        newNo = step(newNo)
        remOld -= 1
        remNew -= 1
        continue
      }
      inHunk = false
      remOld = 0
      remNew = 0
    }
    if (hunks === 0 && (raw.startsWith(`Binary files `) || raw.startsWith(`GIT binary patch`))) model.binary = true
  }
  return model
}

/** What a Diff with no rows says (the app's `noHunksNote`). */
export function diffNote(model: DiffModel, status: unknown): DiffNote {
  if (model.binary) return `diffBinary`
  switch (diffStatusOf(status)) {
    case `added`:
      return `diffEmptyAdded`
    case `removed`:
      return `diffRemoved`
    case `renamed`:
      return `diffRenamed`
    case `copied`:
      return `diffCopied`
    default:
      return `diffNoText`
  }
}

/** The header's path halves: the directory (with its trailing `/`, muted) and the basename. */
export function diffPathParts(path: unknown): { dir: string; base: string } {
  const text = typeof path === `string` ? path : ``
  const slash = text.lastIndexOf(`/`)
  return { dir: slash >= 0 ? text.slice(0, slash + 1) : ``, base: text.slice(slash + 1) }
}

/** `+12` and `−3` (U+2212 MINUS SIGN, as the app). */
export function diffCountLabels(model: Pick<DiffModel, `additions` | `deletions`>): { additions: string; deletions: string } {
  return { additions: `+${model.additions}`, deletions: `−${model.deletions}` }
}

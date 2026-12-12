// EXP-1279 (EXP-1259 D13): a code-mode call (`mcp__codemode__exec`, contract
// toolKind `script`) renders as ONE card — "Ran a script · 59 calls · 3.0 s"
// — with the calls it made grouped by tool, the script itself behind a
// "Script" disclosure. Pure model, byte-locked by `fixtures/script-card.json`,
// replayed by desktop `steer::script_card`, iOS `ExpCore ScriptCard.swift`,
// Android `domain/ScriptCard.kt` and this file's test.

import contractJson from "../contract.json" with { type: "json" }
import fixture from "../fixtures-runtime/script-card.json" with { type: "json" }
import { mergeFilesByPath, parseDiff, type Diff, type DiffFile } from "./diff"
import { expToolIndex } from "./exp-tool-group"
import { workDurationShort } from "./work-card"

const tools = (contractJson as unknown as {
  expToolDisplay: { tools: { name: string; done: string }[] }
}).expToolDisplay.tools

export const SCRIPT_CARD_COPY = fixture.copy
/** #EXP-2285: a script's built-ins log as `local.<tool>`. */
export const SCRIPT_LOCAL_SERVER = fixture.localServer
const LOCAL_LABELS: Record<string, string> = fixture.localLabels

/** A built-in's label (`local.edit` → `Edited file`), or null. */
export function scriptLocalLabel(tool: string): string | null {
  const prefix = `${SCRIPT_LOCAL_SERVER}.`
  if (!tool.startsWith(prefix)) return null
  const name = tool.slice(prefix.length)
  return Object.hasOwn(LOCAL_LABELS, name) ? LOCAL_LABELS[name] : null
}
export const SCRIPT_CARD_SEPARATOR = ` · `

/** #EXP-2297: the built-ins whose rows carry the script's patch. */
const EDIT_TOOLS: readonly string[] = fixture.editTools.map((name) => `${SCRIPT_LOCAL_SERVER}.${name}`)

/** The files of a script settle's `diff`, merged by path: what the card's
 *  rows draw (`ScriptCardFile.path` names one). */
export function scriptDiffFiles(diff: string | null | undefined): DiffFile[] {
  return diff ? mergedFiles(parseDiff(diff)) : []
}

function mergedFiles(diff: Diff): DiffFile[] {
  return mergeFilesByPath(diff.files.filter((file) => file.path !== ``))
}

/** One entry of codemode's call log (`_meta["exponential/calls"]`). */
export interface ScriptCall {
  /** `<server>.<tool>` as the script called it. */
  tool: string
  subject?: string | null
  ok: boolean
  ms?: number | null
}

export interface ScriptCardInput {
  running: boolean
  /** Total calls the script made (the log is capped). */
  count?: number | null
  calls?: readonly ScriptCall[] | null
  elapsedMs?: number | null
  /** #EXP-2297: the settle's patch of the script's file changes. */
  diff?: string | null
}

/** #EXP-2297: one changed file under its group's row. */
export interface ScriptCardFile {
  path: string
  additions: number
  deletions: number
}

export interface ScriptCardGroup {
  tool: string
  /** An Exponential tool (draw the brand mark), else the generic tool glyph. */
  exponential: boolean
  label: string
  subject: string | null
  /** `+54`, or null. */
  more: string | null
  /** `×55`, or null; replaced by `failed` when calls failed. */
  count: string | null
  /** `1 failed` (rose), or null. */
  failed: string | null
  /** The files this row changed, in patch order (edit/write rows only). */
  files: ScriptCardFile[]
}

export interface ScriptCard {
  title: string
  meta: string | null
  groups: ScriptCardGroup[]
  /** `12 more calls`: the log's cap cut these off. */
  overflow: string | null
  /** Lines the publisher cut off the patch (0 = whole). */
  truncatedLines: number
}

/** `3.0 s` under a minute (integer tenths, half up), the Work card's coarse
 *  format above. */
export function scriptDuration(ms: number): string {
  if (ms >= 60_000) return workDurationShort(ms)
  // Integer tenths, half up: every mirror prints the same digits (no float
  // formatter rounds .x5 the same way on all four platforms).
  const tenths = Math.floor(Math.max(0, ms) / 100 + 0.5)
  return `${Math.floor(tenths / 10)}.${tenths % 10} s`
}

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`
}

export function scriptCard(input: ScriptCardInput): ScriptCard {
  if (input.running) {
    return { title: fixture.copy.running, meta: null, groups: [], overflow: null, truncatedLines: 0 }
  }
  const calls = input.calls ?? []
  const count = Math.max(input.count ?? calls.length, calls.length)
  const meta: string[] = []
  if (count > 0) meta.push(plural(count, fixture.copy.call, fixture.copy.calls))
  if (typeof input.elapsedMs === `number`) meta.push(scriptDuration(input.elapsedMs))

  const order: string[] = []
  const byTool = new Map<string, ScriptCall[]>()
  for (const call of calls) {
    const key = call.tool.trim()
    if (!byTool.has(key)) {
      byTool.set(key, [])
      order.push(key)
    }
    byTool.get(key)!.push(call)
  }
  const groups = order.map((tool): ScriptCardGroup => {
    const members = byTool.get(tool)!
    const name = tool.slice(tool.lastIndexOf(`.`) + 1)
    const index = expToolIndex(name)
    const subject = members.map((call) => (call.subject ?? ``).trim()).find(Boolean) ?? null
    const failed = members.filter((call) => !call.ok).length
    return {
      tool,
      exponential: index !== null,
      label: index !== null ? tools[index].done : (scriptLocalLabel(tool) ?? tool),
      subject,
      more: subject && members.length > 1 ? `+${members.length - 1}` : null,
      count: failed === 0 && members.length > 1 ? `×${members.length}` : null,
      failed: failed > 0 ? `${failed} ${fixture.copy.failed}` : null,
      files: [],
    }
  })
  // #EXP-2297: each changed file sits under the change row that names it,
  // else under the last change row.
  const patch = input.diff ? parseDiff(input.diff) : null
  const changeRows = order.flatMap((tool, at) => (EDIT_TOOLS.includes(tool) ? [at] : []))
  if (patch && changeRows.length > 0) {
    for (const file of mergedFiles(patch)) {
      const named = changeRows.find((at) =>
        byTool.get(order[at])!.some((call) => (call.subject ?? ``).trim() === file.path)
      )
      groups[named ?? changeRows[changeRows.length - 1]].files.push({
        path: file.path,
        additions: file.additions,
        deletions: file.deletions,
      })
    }
  }
  const cut = count - calls.length
  return {
    title: fixture.copy.done,
    meta: meta.length > 0 ? meta.join(SCRIPT_CARD_SEPARATOR) : null,
    groups,
    overflow: cut > 0 ? `${cut} ${cut === 1 ? fixture.copy.moreCall : fixture.copy.moreCalls}` : null,
    truncatedLines: patch?.truncatedLines ?? 0,
  }
}

// #EXP-2696 (new-composer.json): the web's pure half of THE New composer:
// the placeholder per tab, the inline chips the text carries (`#IDENT`,
// `@<email>`, stored as GFM), Backspace taking a whole chip, the + menu's
// issue toggle, the draft STATE (composer-draft.json `state`) and the
// caret / scroll kept per key on this device. The rules themselves are the
// contract's (`@exp/domain-contract/new-composer`).

import { NEW_COMPOSER, type ComposerFormFactor, type ComposerTab, type TeamFilter } from "@exp/domain-contract/new-composer"
import type { ComposerDraftState } from "@exp/domain-contract/composer-draft"
import { contract } from "@exp/domain-contract"
import { createIssueRefRegExp } from "@/lib/issue-refs"
import { createMentionRegExp } from "@/lib/mention-refs"
import type { PendingAttachment } from "@/lib/pending-images"

export const NEW_COMPOSER_COPY = NEW_COMPOSER.copy
export const NEW_COMPOSER_TEST_IDS = NEW_COMPOSER.testIds
/** new-composer.json TEXT: issues join the text as chips through `+ › Context`
 *  (the composer menu's issue row, named for what it adds here), every tab. */
export const NEW_COMPOSER_CONTEXT_LABEL = `Context`

export function formFactorOf(isMobile: boolean): ComposerFormFactor {
  return isMobile ? `phone` : `wide`
}

/** What the one field asks for, per tab. */
export function newComposerPlaceholder(tab: Pick<ComposerTab, `kind` | `label`> | null): string {
  if (!tab || tab.kind === `issue`) return NEW_COMPOSER_COPY.descriptionPlaceholder
  if (tab.kind === `agent`) return NEW_COMPOSER_COPY.agentPlaceholder.replace(`{name}`, () => tab.label)
  return NEW_COMPOSER_COPY.devicePlaceholder.replace(`{device}`, () => tab.label)
}

/** The selected tab's agent or device id (`agent:<id>` / `device:<id>`). */
export function tabTarget(value: string | null | undefined): { kind: `issue` | `agent` | `device`; id: string | null } {
  if (!value || value === `issue`) return { kind: `issue`, id: null }
  const at = value.indexOf(`:`)
  const kind = value.slice(0, at)
  return { kind: kind === `device` ? `device` : `agent`, id: value.slice(at + 1) }
}

// ── Inline chips ────────────────────────────────────────────────────────────

export interface ChipSpan {
  start: number
  end: number
  kind: `issue` | `mention`
  /** The identifier (`EXP-12`) or the email. */
  value: string
}

/** Every chip in the text, in order (issue refs and mentions). */
export function chipSpans(text: string): ChipSpan[] {
  const spans: ChipSpan[] = []
  for (const match of text.matchAll(createIssueRefRegExp())) {
    const start = match.index ?? 0
    spans.push({ start, end: start + match[0].length, kind: `issue`, value: match[1]!.toUpperCase() })
  }
  for (const match of text.matchAll(createMentionRegExp())) {
    const start = (match.index ?? 0) + match[0].indexOf(`@`)
    spans.push({ start, end: start + 1 + match[1]!.length, kind: `mention`, value: match[1]! })
  }
  return spans.sort((a, b) => a.start - b.start)
}

export interface ChipSegment {
  text: string
  chip?: ChipSpan[`kind`]
}

/** The text cut at its chips; the segments join back to the text. */
export function chipSegments(text: string): ChipSegment[] {
  const out: ChipSegment[] = []
  let at = 0
  for (const span of chipSpans(text)) {
    if (span.start < at) continue
    if (span.start > at) out.push({ text: text.slice(at, span.start) })
    out.push({ text: text.slice(span.start, span.end), chip: span.kind })
    at = span.end
  }
  if (at < text.length) out.push({ text: text.slice(at) })
  return out
}

// ── Chips as the field shows them ──────────────────────────────────────────
// The field is a textarea painted by a mirror behind it, so a chip can only
// be as wide as the characters it holds. A resolved issue chip therefore
// SHOWS as more characters than its GFM `#IDENT`: a glyph slot (two figure
// spaces and a thin one, the status glyph drawn over them), the identifier,
// a space and the title cut to `CHIP_TITLE_MAX` (no-break spaces, so the
// chip wraps whole). The draft keeps the GFM; the field edits
// the display text, and these map between the two (text and offsets).

/** The status glyph's place at the start of an issue chip. */
export const CHIP_GLYPH_SLOT = `\u2007\u2007\u202f`
export const CHIP_TITLE_MAX = 32

/** An issue chip's display text (`resolve` hit). */
export function issueChipDisplay(identifier: string, title: string): string {
  const clean = title.replace(/\s+/g, ` `).trim()
  const cut = clean.length > CHIP_TITLE_MAX ? `${clean.slice(0, CHIP_TITLE_MAX - 1).trimEnd()}\u2026` : clean
  // No-break spaces: the chip wraps as one piece, like the mockup's.
  // and a no-break hyphen keeps `APP-3` from splitting at its dash.
  const shown = cut.replace(/ /g, `\u00a0`).replace(/-/g, `\u2011`)
  const ident = identifier.replace(/-/g, `\u2011`)
  return shown ? `${CHIP_GLYPH_SLOT}${ident}\u00a0${shown}` : `${CHIP_GLYPH_SLOT}${ident}`
}

export interface DisplaySegment {
  /** In the GFM text. */
  gfmStart: number
  gfmEnd: number
  /** In the display text. */
  start: number
  end: number
  text: string
  chip?: ChipSpan[`kind`]
  /** An expanded issue chip (its identifier; the display text holds the title). */
  issue?: string
}

export interface ChipDisplay {
  display: string
  segments: DisplaySegment[]
}

/** The GFM text as the field shows it. An issue chip expands when it
 *  resolves and something follows it (a token still being typed at the very
 *  end stays as typed until a space or more text closes it). */
export function chipDisplay(text: string, resolveTitle: (identifier: string) => string | null): ChipDisplay {
  const segments: DisplaySegment[] = []
  let display = ``
  const push = (gfmStart: number, gfmEnd: number, shown: string, extra: Partial<DisplaySegment> = {}) => {
    segments.push({ gfmStart, gfmEnd, start: display.length, end: display.length + shown.length, text: shown, ...extra })
    display += shown
  }
  let at = 0
  for (const span of chipSpans(text)) {
    if (span.start < at) continue
    if (span.start > at) push(at, span.start, text.slice(at, span.start))
    const title = span.kind === `issue` && span.end < text.length ? resolveTitle(span.value) : null
    if (title !== null) push(span.start, span.end, issueChipDisplay(span.value, title), { chip: `issue`, issue: span.value })
    else push(span.start, span.end, text.slice(span.start, span.end), { chip: span.kind })
    at = span.end
  }
  if (at < text.length) push(at, text.length, text.slice(at))
  return { display, segments }
}

/** The display text back to GFM: every expanded chip the field still holds
 *  whole becomes its `#IDENT` again (an edited one is plain text now). */
export function displayToGfm(display: string, view: ChipDisplay): string {
  const chips = new Map<string, string>()
  for (const segment of view.segments) if (segment.issue) chips.set(segment.text, `#${segment.issue}`)
  let out = display
  for (const shown of [...chips.keys()].sort((a, b) => b.length - a.length)) out = out.split(shown).join(chips.get(shown)!)
  return out
}

/** A display offset in the GFM text (inside an expanded chip = its end). */
export function displayOffsetToGfm(view: ChipDisplay, offset: number): number {
  for (const segment of view.segments) {
    if (offset > segment.end) continue
    if (segment.issue) return offset <= segment.start ? segment.gfmStart : segment.gfmEnd
    return segment.gfmStart + Math.max(0, offset - segment.start)
  }
  return view.segments.at(-1)?.gfmEnd ?? offset
}

/** A GFM offset in the display text (inside a chip = its end). */
export function gfmOffsetToDisplay(view: ChipDisplay, offset: number): number {
  for (const segment of view.segments) {
    if (offset > segment.gfmEnd) continue
    if (segment.issue) return offset <= segment.gfmStart ? segment.start : segment.end
    return segment.start + Math.max(0, offset - segment.gfmStart)
  }
  return view.display.length
}

/** The expanded chip the offset sits strictly inside, if any. */
export function chipAround(view: ChipDisplay, offset: number): DisplaySegment | null {
  return view.segments.find((segment) => segment.chip && offset > segment.start && offset < segment.end) ?? null
}

/** Backspace right behind a shown chip removes it whole (display text). */
export function displayChipBackspace(view: ChipDisplay, caret: number, selectionEnd = caret): { display: string; caret: number } | null {
  if (caret !== selectionEnd) return null
  const segment = view.segments.find((candidate) => candidate.chip && candidate.end === caret)
  if (!segment) return null
  return { display: view.display.slice(0, segment.start) + view.display.slice(segment.end), caret: segment.start }
}

/** Backspace right behind a chip removes the whole chip. null = a plain
 *  Backspace (no chip ends at the caret, or a selection is up). */
export function chipBackspace(text: string, caret: number, selectionEnd = caret): { text: string; caret: number } | null {
  if (caret !== selectionEnd) return null
  const span = chipSpans(text).find((candidate) => candidate.end === caret)
  if (!span) return null
  return { text: text.slice(0, span.start) + text.slice(span.end), caret: span.start }
}

/** The issue identifiers the text chips, uppercase, in order, once. */
export function issueChips(text: string): string[] {
  return [...new Set(chipSpans(text).filter((span) => span.kind === `issue`).map((span) => span.value))]
}

/** + › Context's issue row: a pick inserts the chip at the caret, a second
 *  pick of the same issue removes every chip of it (the menu stays open). */
export function toggleIssueChip(text: string, identifier: string, caret: number): { text: string; caret: number } {
  const id = identifier.toUpperCase()
  const spans = chipSpans(text).filter((span) => span.kind === `issue` && span.value === id)
  if (spans.length > 0) {
    let next = text
    let at = caret
    for (const span of [...spans].reverse()) {
      // A space the chip brought goes with it.
      const end = next[span.end] === ` ` ? span.end + 1 : span.end
      next = next.slice(0, span.start) + next.slice(end)
      if (at > span.start) at = Math.max(span.start, at - (end - span.start))
    }
    return { text: next, caret: at }
  }
  const at = Math.max(0, Math.min(caret, text.length))
  const before = text.slice(0, at)
  const lead = before.length > 0 && !/\s$/.test(before) ? ` ` : ``
  const insert = `${lead}#${id} `
  return { text: before + insert + text.slice(at), caret: at + insert.length }
}

// ── The draft's state (composer-draft.json `state`) ─────────────────────────

const PRIORITIES = contract.issuePriority.values as readonly string[]

/** The issue's priority as the state stores it (the contract's index). */
export function priorityToState(priority: string): number {
  return Math.max(0, PRIORITIES.indexOf(priority))
}

export function priorityFromState(priority: number | null | undefined): string {
  return (priority !== null && priority !== undefined ? PRIORITIES[priority] : undefined) ?? `none`
}

export interface NewComposerIssueFields {
  title: string
  teamId: string | null
  boardId: string | null
  statusId: string | null
  priority: string
  assigneeId: string | null
  labelIds: string[]
}

export function newComposerState(input: {
  tab: string | null
  /** The tab's target's last known name (#EXP-2974). */
  tabName?: string | null
  teams: TeamFilter
  issue: NewComposerIssueFields
  picks: ComposerDraftState[`picks`]
  /** The pending files that landed (eager uploads), in strip order. */
  attachmentIds?: readonly string[]
  expanded: boolean
}): ComposerDraftState {
  return {
    tab: input.tab,
    tabName: input.tab ? (input.tabName ?? null) : null,
    teams: input.teams,
    issue: {
      title: input.issue.title,
      teamId: input.issue.teamId,
      boardId: input.issue.boardId,
      status: input.issue.statusId,
      priority: priorityToState(input.issue.priority),
      assigneeId: input.issue.assigneeId,
      labelIds: input.issue.labelIds,
    },
    picks: input.picks,
    // The files upload as they are picked: a reopen restores them by id.
    attachmentIds: [...(input.attachmentIds ?? [])],
    expanded: input.expanded,
  }
}

// ── Caret and scroll, per key, this device only ─────────────────────────────

const CARET_PREFIX = `exp:new-composer:caret:`

export interface ComposerCaret {
  start: number
  end: number
  scroll: number
}

export function readComposerCaret(key: string): ComposerCaret | null {
  try {
    const raw = globalThis.localStorage?.getItem(CARET_PREFIX + key)
    if (!raw) return null
    const parsed = JSON.parse(raw) as Partial<ComposerCaret>
    if (typeof parsed.start !== `number` || typeof parsed.end !== `number`) return null
    return { start: parsed.start, end: parsed.end, scroll: typeof parsed.scroll === `number` ? parsed.scroll : 0 }
  } catch {
    return null
  }
}

export function writeComposerCaret(key: string, caret: ComposerCaret | null): void {
  try {
    if (caret === null) globalThis.localStorage?.removeItem(CARET_PREFIX + key)
    else globalThis.localStorage?.setItem(CARET_PREFIX + key, JSON.stringify(caret))
  } catch {
    // Private mode: the caret is a nicety.
  }
}

// ── Files: restored by id ───────────────────────────────────────────────────

const UPLOAD_TEAM_KEY = `exp:new-composer:upload-teams`

function readUploadTeams(): Record<string, string> {
  try {
    const raw = globalThis.localStorage?.getItem(UPLOAD_TEAM_KEY)
    const parsed = raw ? (JSON.parse(raw) as unknown) : null
    return parsed && typeof parsed === `object` && !Array.isArray(parsed) ? (parsed as Record<string, string>) : {}
  } catch {
    return {}
  }
}

/** The team an eager upload landed in, remembered on this device so a
 *  reopen here sends it as is (`sessions.send` claims an upload only in its
 *  own team). The newest 50. */
export function rememberUploadTeam(id: string, teamId: string): void {
  try {
    const entries = Object.entries(readUploadTeams()).filter(([key]) => key !== id)
    entries.push([id, teamId])
    globalThis.localStorage?.setItem(UPLOAD_TEAM_KEY, JSON.stringify(Object.fromEntries(entries.slice(-50))))
  } catch {
    // Private mode: the file uploads again at the send.
  }
}

/** `` = not known here (the draft was written on another device). */
export function uploadTeamOf(id: string): string {
  return readUploadTeams()[id] ?? ``
}

/** The filename of a `Content-Disposition` header (RFC 5987 first). */
export function dispositionFilename(header: string | null): string | null {
  if (!header) return null
  const star = /filename\*\s*=\s*(?:UTF-8|utf-8)''([^;]+)/.exec(header)
  if (star) {
    try {
      return decodeURIComponent(star[1]!.trim())
    } catch {
      // Fall through to the plain parameter.
    }
  }
  const plain = /filename\s*=\s*"?([^";]+)"?/.exec(header)
  return plain ? plain[1]!.trim() : null
}

/** The answers that say a file is gone; after any other one it may well
 *  still be there. */
const GONE_STATUSES = new Set([403, 404, 410])

/** A draft's file back from its id: its bytes (`/api/attachments/{id}`) as
 *  a pending attachment that already landed. null = gone (swept, deleted)
 *  or refused; `later` = no such answer now, the file is still there. */
export async function restoreDraftAttachment(
  id: string,
  {
    fetcher = fetch,
    classify,
    createUrl = (file: File) => URL.createObjectURL(file),
  }: {
    fetcher?: typeof fetch
    classify: (file: File) => PendingAttachment[`kind`] | null
    createUrl?: (file: File) => string
  }
): Promise<PendingAttachment | `later` | null> {
  try {
    const response = await fetcher(`/api/attachments/${id}`, { credentials: `same-origin` })
    if (GONE_STATUSES.has(response.status)) return null
    if (!response.ok) return `later`
    const blob = await response.blob()
    const name = dispositionFilename(response.headers.get(`Content-Disposition`)) ?? `file`
    const file = new File([blob], name, { type: response.headers.get(`Content-Type`) ?? blob.type })
    const kind = classify(file)
    if (!kind) return null
    return { kind, file, url: createUrl(file), uploadedId: id, uploadedName: name, uploadTeamId: uploadTeamOf(id) }
  } catch {
    return `later`
  }
}

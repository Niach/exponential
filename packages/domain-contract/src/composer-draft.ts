// #FEED-219: every composer's synced DRAFT. Pure and locked by
// `fixtures/composer-draft.json` (`keys`, `unparsable`, `writes`, `fields`),
// which every client replays; the fixture's `$comment` holds the rules.

import { composerTarget } from "./new-composer"

export const COMPOSER_DRAFT_KINDS = [
  `comment`,
  `reply`,
  `session`,
  `agent`,
  `app`,
  `newChat`,
  `new`,
] as const

export type ComposerDraftKind = (typeof COMPOSER_DRAFT_KINDS)[number]

/** The target a composer writes to. */
export interface ComposerDraftTarget {
  kind: ComposerDraftKind
  id: string
}

/** The fixture's debounce after the last keystroke. */
export const COMPOSER_DRAFT_DEBOUNCE_MS = 800

/** The longest key a row may carry (`kind:` + a uuid fits easily). */
export const COMPOSER_DRAFT_KEY_MAX = 80

export function composerDraftKey(target: ComposerDraftTarget): string {
  return `${target.kind}:${target.id}`
}

export function parseComposerDraftKey(key: string): ComposerDraftTarget | null {
  const at = key.indexOf(`:`)
  if (at <= 0) return null
  const kind = key.slice(0, at)
  const id = key.slice(at + 1)
  if (id.length === 0) return null
  if (!(COMPOSER_DRAFT_KINDS as readonly string[]).includes(kind)) return null
  return { kind: kind as ComposerDraftKind, id }
}

export type ComposerDraftWrite = { op: `upsert`; text: string } | { op: `delete` }

/** What writing the field's text does to the row. */
export function composerDraftWrite(text: string): ComposerDraftWrite {
  return text.trim().length === 0 ? { op: `delete` } : { op: `upsert`, text }
}

export interface ComposerDraftFieldInput {
  /** The field's text right now. */
  field: string
  /** The person edited the field since the composer opened. */
  edited: boolean
  /** This client's own write, not yet echoed back by the shape. */
  local: string | null
  /** The synced row's text (null = no row). */
  synced: string | null
}

/** What the field shows. */
export function composerDraftField(input: ComposerDraftFieldInput): string {
  if (input.edited) return input.field
  return input.local ?? input.synced ?? ``
}

/** #EXP-2696: what a `new` row restores besides its text. */
export interface ComposerDraftState {
  tab: string | null
  /** The tab's target's name when written (older rows: null). */
  tabName: string | null
  teams: `all` | string[]
  issue: {
    title: string
    teamId: string | null
    boardId: string | null
    status: string | null
    priority: number | null
    assigneeId: string | null
    labelIds: string[]
  } | null
  picks: { deviceId?: string; account?: string; model?: string; effort?: string; repositoryId?: string }
  attachmentIds: string[]
  expanded: boolean
}

export interface ComposerDraftAvailable {
  teamIds: readonly string[]
  deviceIds: readonly string[]
  repositoryIds: readonly string[]
}

export function emptyComposerDraftState(): ComposerDraftState {
  return { tab: null, tabName: null, teams: `all`, issue: null, picks: {}, attachmentIds: [], expanded: false }
}

const isRecord = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === `object` && !Array.isArray(v)
const str = (v: unknown): string | undefined => (typeof v === `string` && v.length > 0 ? v : undefined)

/** A synced state clamped to what the viewer has now (`restoreCases`). */
export function restoreComposerState(raw: unknown, available: ComposerDraftAvailable): ComposerDraftState {
  if (!isRecord(raw)) return emptyComposerDraftState()
  const tab = composerTarget(str(raw.tab)) ? str(raw.tab)! : null
  const teams = Array.isArray(raw.teams) ? raw.teams.filter((id): id is string => available.teamIds.includes(id as string)) : []
  const picks: ComposerDraftState[`picks`] = {}
  const p = isRecord(raw.picks) ? raw.picks : {}
  const deviceId = str(p.deviceId)
  if (deviceId && available.deviceIds.includes(deviceId)) picks.deviceId = deviceId
  for (const key of [`account`, `model`, `effort`] as const) {
    const value = str(p[key])
    if (value) picks[key] = value
  }
  const repositoryId = str(p.repositoryId)
  if (repositoryId && available.repositoryIds.includes(repositoryId)) picks.repositoryId = repositoryId
  let issue: ComposerDraftState[`issue`] = null
  if (isRecord(raw.issue)) {
    const i = raw.issue
    issue = {
      title: typeof i.title === `string` ? i.title : ``,
      teamId: str(i.teamId) ?? null,
      boardId: str(i.boardId) ?? null,
      status: str(i.status) ?? null,
      priority: typeof i.priority === `number` ? i.priority : null,
      assigneeId: str(i.assigneeId) ?? null,
      labelIds: Array.isArray(i.labelIds) ? i.labelIds.filter((id): id is string => typeof id === `string`) : [],
    }
  }
  return {
    // Never clamped (#EXP-2974): `composerTabs` says whether it is there.
    tab,
    tabName: tab ? (str(raw.tabName) ?? null) : null,
    teams: teams.length === 0 ? `all` : teams,
    issue,
    picks,
    attachmentIds: Array.isArray(raw.attachmentIds)
      ? raw.attachmentIds.filter((id): id is string => typeof id === `string`)
      : [],
    expanded: raw.expanded === true,
  }
}

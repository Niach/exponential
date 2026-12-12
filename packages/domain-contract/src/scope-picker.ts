// #EXP-2249 / #EXP-2254: THE ScopePicker's pure model, the TS reference of
// `fixtures/scope-picker.json` (its `$comment` is the spec). Mirrors: iOS
// ExpCore `ScopePicker.swift`, Android `domain/ScopePicker.kt`, desktop
// `domain::scope_picker`; every one replays the fixture's `*Cases`.

import fixture from "../fixtures-runtime/scope-picker.json" with { type: "json" }

export type ScopeMode = `team` | `teamBoard`
export type ScopeSurface = `chat` | `issue` | `share`
export type ScopeReason =
  | `context`
  | `cue:issue`
  | `cue:repo`
  | `cue:url`
  | `recent`
  | `activity`
  | `only`
  | `all`

export interface ScopeTeam {
  id: string
  name: string
  /** The viewer's latest activity in the team, ISO-8601 UTC; null = none. */
  lastActivityAt?: string | null
}

export interface ScopeBoard {
  id: string
  teamId: string
  name: string
  prefix: string
  sortOrder: number
  icon?: string | null
  repositoryId?: string | null
  /** #EXP-2628: the board's colour (hex), its glyph's tint in the Select. */
  color?: string | null
}

export interface ScopeRepository {
  id: string
  teamId: string
  /** `owner/repo`. */
  fullName: string
}

export interface ScopeIssue {
  identifier: string
  boardId: string
}

/** One stored use: a team (team mode) or a team › board. */
export interface ScopeEntry {
  teamId: string
  boardId?: string | null
}

export interface ScopeValue {
  teamId: string | null
  boardId: string | null
  /** Multi (the Assistant) only; null = every team. */
  teamIds: string[] | null
}

export interface ScopeDefault extends ScopeValue {
  reason: ScopeReason | null
}

export interface ScopeWorld {
  /** The viewer's teams in sidebar order. */
  teams: ScopeTeam[]
  boards: ScopeBoard[]
  repositories?: ScopeRepository[]
  issues?: ScopeIssue[]
}

export interface ScopeResolveInput extends ScopeWorld {
  mode: ScopeMode
  surface?: ScopeSurface
  multi?: boolean
  context?: { boardId?: string | null; teamId?: string | null; teamIds?: string[] | null }
  cues?: { issueRefs?: string[]; repositoryId?: string | null; url?: string | null }
  /** The surface's recents for this account, newest first. */
  recents?: ScopeEntry[]
}

export interface ScopeOption {
  id: string
  team: string
  board: string | null
  label: string
  prefix: string | null
  icon: string | null
  hint: string | null
}

export interface ScopeSection {
  id: string
  title: string
  options: ScopeOption[]
}

export const SCOPE_PICKER_COPY = fixture.copy
export const SCOPE_REASON_HINTS = fixture.reasonHints as Record<ScopeReason, string | null>
export const SCOPE_RECENT_MAX = fixture.recentMax
export const SCOPE_PICKER_TEST_IDS = fixture.testIds

/** The storage key of a surface's recents for one account. */
export const scopeRecentKey = (account: string, surface: ScopeSurface): string =>
  fixture.storage.key.replace(`{account}`, account).replace(`{surface}`, surface)

interface Index {
  teams: ScopeTeam[]
  teamById: Map<string, ScopeTeam>
  /** Visible boards per team, in sortOrder. */
  boardsByTeam: Map<string, ScopeBoard[]>
  boardById: Map<string, ScopeBoard>
}

const index = (world: ScopeWorld): Index => {
  const teamById = new Map(world.teams.map((team) => [team.id, team]))
  const boardsByTeam = new Map<string, ScopeBoard[]>()
  const boardById = new Map<string, ScopeBoard>()
  for (const board of world.boards) {
    if (!teamById.has(board.teamId)) continue
    boardById.set(board.id, board)
    boardsByTeam.set(board.teamId, [...(boardsByTeam.get(board.teamId) ?? []), board])
  }
  for (const boards of boardsByTeam.values()) boards.sort((a, b) => a.sortOrder - b.sortOrder)
  return { teams: world.teams, teamById, boardsByTeam, boardById }
}

/** Boards in sidebar team order, then sortOrder. */
const orderedBoards = (ix: Index): ScopeBoard[] =>
  ix.teams.flatMap((team) => ix.boardsByTeam.get(team.id) ?? [])

const githubRepo = (url: string): string | null => {
  const rest = url.trim().replace(/^https?:\/\//i, ``)
  const [hostPart, ...path] = rest.split(/[?#]/)[0]!.split(`/`)
  const host = hostPart!.toLowerCase().replace(/^www\./, ``)
  if (host !== `github.com` || path.length < 2 || !path[0] || !path[1]) return null
  return `${path[0]}/${path[1].replace(/\.git$/i, ``)}`.toLowerCase()
}

export function resolveScopeDefault(input: ScopeResolveInput): ScopeDefault {
  const ix = index(input)
  const none: ScopeDefault = { teamId: null, boardId: null, teamIds: null, reason: null }

  if (input.multi) {
    const stored = new Set(input.context?.teamIds ?? [])
    const picked = ix.teams.filter((team) => stored.has(team.id)).map((team) => team.id)
    if (picked.length === 0 || picked.length === ix.teams.length) return { ...none, reason: `all` }
    return { ...none, teamIds: picked, reason: `context` }
  }

  const boardMode = input.mode === `teamBoard`
  const recents = input.recents ?? []
  const usable = (teamId: string): boolean =>
    ix.teamById.has(teamId) && (!boardMode || (ix.boardsByTeam.get(teamId)?.length ?? 0) > 0)
  const boardIn = (teamId: string): string | null => {
    if (!boardMode) return null
    const recent = recents.find(
      (entry) => entry.teamId === teamId && entry.boardId && ix.boardById.get(entry.boardId)?.teamId === teamId
    )
    return recent?.boardId ?? ix.boardsByTeam.get(teamId)?.[0]?.id ?? null
  }
  const atBoard = (board: ScopeBoard, reason: ScopeReason): ScopeDefault => ({
    teamId: board.teamId,
    boardId: boardMode ? board.id : null,
    teamIds: null,
    reason,
  })
  const atTeam = (teamId: string, reason: ScopeReason): ScopeDefault => ({
    teamId,
    boardId: boardIn(teamId),
    teamIds: null,
    reason,
  })
  const viaRepo = (repositoryId: string, reason: ScopeReason): ScopeDefault | null => {
    const board = orderedBoards(ix).find((b) => b.repositoryId === repositoryId)
    if (board) return atBoard(board, reason)
    const repo = input.repositories?.find((r) => r.id === repositoryId)
    return repo && usable(repo.teamId) ? atTeam(repo.teamId, reason) : null
  }

  // 1 context
  const ctx = input.context
  const ctxBoard = ctx?.boardId ? ix.boardById.get(ctx.boardId) : undefined
  if (ctxBoard) return atBoard(ctxBoard, `context`)
  if (ctx?.teamId && usable(ctx.teamId)) return atTeam(ctx.teamId, `context`)

  // 2 cue:issue
  for (const ref of input.cues?.issueRefs ?? []) {
    const wanted = ref.trim().toUpperCase()
    const synced = input.issues?.find((issue) => issue.identifier.toUpperCase() === wanted)
    const syncedBoard = synced ? ix.boardById.get(synced.boardId) : undefined
    if (syncedBoard) return atBoard(syncedBoard, `cue:issue`)
    const dash = wanted.lastIndexOf(`-`)
    if (dash <= 0) continue
    const prefix = wanted.slice(0, dash)
    const matches = orderedBoards(ix).filter((board) => board.prefix.toUpperCase() === prefix)
    if (matches.length === 1) return atBoard(matches[0]!, `cue:issue`)
  }

  // 3 cue:repo
  if (input.cues?.repositoryId) {
    const hit = viaRepo(input.cues.repositoryId, `cue:repo`)
    if (hit) return hit
  }

  // 4 cue:url
  const linked = input.cues?.url ? githubRepo(input.cues.url) : null
  if (linked) {
    const repo = input.repositories?.find((r) => r.fullName.toLowerCase() === linked)
    const hit = repo ? viaRepo(repo.id, `cue:url`) : null
    if (hit) return hit
  }

  // 5 recent
  for (const entry of recents) {
    if (!usable(entry.teamId)) continue
    const board = entry.boardId ? ix.boardById.get(entry.boardId) : undefined
    if (board && board.teamId === entry.teamId) return atBoard(board, `recent`)
    return atTeam(entry.teamId, `recent`)
  }

  // 6 activity
  let active: ScopeTeam | null = null
  for (const team of ix.teams) {
    if (!usable(team.id) || !team.lastActivityAt) continue
    if (!active || team.lastActivityAt > active.lastActivityAt!) active = team
  }
  if (active) return atTeam(active.id, `activity`)

  // 7 only
  const candidates = ix.teams.filter((team) => usable(team.id))
  if (candidates.length === 1) return atTeam(candidates[0]!.id, `only`)

  return none
}

export interface ScopeOptionsInput extends ScopeWorld {
  mode: ScopeMode
  multi?: boolean
  /** The surface's recents, newest first. */
  recents?: ScopeEntry[]
  /** The resolved default; a `context` or `cue:*` one leads Suggested. */
  resolved?: ScopeDefault | null
  query?: string
}

export function scopeOptions(input: ScopeOptionsInput): ScopeSection[] {
  const ix = index(input)
  const boardMode = input.mode === `teamBoard`
  const teamOption = (team: ScopeTeam): ScopeOption => ({
    id: team.id,
    team: team.id,
    board: null,
    label: team.name,
    prefix: null,
    icon: null,
    hint: null,
  })
  const boardOption = (board: ScopeBoard, hint: string | null): ScopeOption => ({
    id: board.id,
    team: board.teamId,
    board: board.id,
    label: board.name,
    prefix: board.prefix,
    icon: board.icon ?? null,
    hint,
  })
  const query = (input.query ?? ``).trim().toLowerCase()
  const sections: ScopeSection[] = []

  if (!query && !input.multi) {
    const entries: ScopeEntry[] = []
    const lead = input.resolved
    if (lead?.teamId && (lead.reason === `context` || lead.reason?.startsWith(`cue:`)))
      entries.push({ teamId: lead.teamId, boardId: lead.boardId })
    entries.push(...(input.recents ?? []))
    const seen = new Set<string>()
    const options: ScopeOption[] = []
    for (const entry of entries) {
      if (options.length >= SCOPE_RECENT_MAX) break
      const team = ix.teamById.get(entry.teamId)
      if (!team) continue
      let option: ScopeOption
      if (boardMode) {
        const board = entry.boardId ? ix.boardById.get(entry.boardId) : undefined
        if (!board || board.teamId !== team.id) continue
        option = boardOption(board, team.name)
      } else {
        option = teamOption(team)
      }
      if (seen.has(option.id)) continue
      seen.add(option.id)
      options.push(option)
    }
    if (options.length > 0)
      sections.push({ id: `suggested`, title: SCOPE_PICKER_COPY.suggested, options })
  }

  const hit = (text: string) => !query || text.toLowerCase().includes(query)
  if (boardMode) {
    for (const team of ix.teams) {
      const teamHit = hit(team.name)
      const options = (ix.boardsByTeam.get(team.id) ?? [])
        .filter((board) => teamHit || hit(board.name) || hit(board.prefix))
        .map((board) => boardOption(board, null))
      if (options.length > 0) sections.push({ id: team.id, title: team.name, options })
    }
  } else {
    const options = ix.teams.filter((team) => hit(team.name)).map(teamOption)
    if (options.length > 0) sections.push({ id: `teams`, title: SCOPE_PICKER_COPY.teams, options })
  }
  return sections
}

export interface ScopePillInput extends ScopeWorld {
  mode: ScopeMode
  multi?: boolean
  value: ScopeValue
}

export function scopePillLabel(input: ScopePillInput): string {
  const ix = index(input)
  const copy = SCOPE_PICKER_COPY
  if (input.multi) {
    const picked = new Set(input.value.teamIds ?? [])
    const teams = ix.teams.filter((team) => picked.has(team.id))
    if (teams.length === 0 || teams.length === ix.teams.length) return copy.all
    if (teams.length === 1) return teams[0]!.name
    return copy.more.replace(`{name}`, teams[0]!.name).replace(`{n}`, String(teams.length - 1))
  }
  if (input.mode === `teamBoard`) {
    const board = input.value.boardId ? ix.boardById.get(input.value.boardId) : undefined
    if (!board) return copy.chooseBoard
    return copy.pair.replace(`{team}`, ix.teamById.get(board.teamId)!.name).replace(`{board}`, board.name)
  }
  const team = input.value.teamId ? ix.teamById.get(input.value.teamId) : undefined
  return team ? team.name : copy.chooseTeam
}

/** #EXP-2668 (`chip`): New issue's first property chip: Team › Board, the
 *  board alone while one team can host an issue. */
export const SCOPE_CHIP_TEST_ID = fixture.chip.testId

export function scopeChipLabel(input: ScopeWorld & { value: ScopeValue }): string {
  const ix = index(input)
  const board = input.value.boardId ? ix.boardById.get(input.value.boardId) : undefined
  if (!board) return SCOPE_PICKER_COPY.chooseBoard
  if (ix.boardsByTeam.size <= 1) return board.name
  return SCOPE_PICKER_COPY.pair.replace(`{team}`, ix.teamById.get(board.teamId)!.name).replace(`{board}`, board.name)
}

/** A successful create's destination leads the surface's recents. */
export function recordScopeUse(recents: ScopeEntry[], entry: ScopeEntry): ScopeEntry[] {
  const next: ScopeEntry = { teamId: entry.teamId, boardId: entry.boardId ?? null }
  const same = (e: ScopeEntry) => e.teamId === next.teamId && (e.boardId ?? null) === next.boardId
  return [next, ...recents.filter((e) => !same(e)).map((e) => ({ teamId: e.teamId, boardId: e.boardId ?? null }))].slice(
    0,
    SCOPE_RECENT_MAX
  )
}

// ── Live cues (#EXP-2273) ───────────────────────────────────────────────────

/** The chord that opens the focused surface's picker; none on a phone layout. */
export const SCOPE_SHORTCUT = fixture.shortcut
/** How long the pill flashes when a cue moved it. */
export const SCOPE_FLASH_MS = fixture.flash.durationMs

export interface ScopeTextCues {
  issueRefs: string[]
  url: string | null
}

/** What a text says about where it goes. */
export function scopeTextCues(text: string): ScopeTextCues {
  const issueRefs: string[] = []
  const refs = /(?:(?<![A-Za-z0-9_#])#|\/issues\/)([A-Za-z][A-Za-z0-9]*-[0-9]+)(?![A-Za-z0-9_-])/g
  for (const match of text.matchAll(refs)) {
    const ref = match[1]!
    if (!issueRefs.some((seen) => seen.toUpperCase() === ref.toUpperCase())) issueRefs.push(ref)
  }
  const link = text.match(/https?:\/\/(?:www\.)?github\.com\/[^\s<>()[\]"'`]*/i)?.[0]
  return { issueRefs, url: link ? link.replace(/[.,;:!?]+$/, ``) : null }
}

/** A new chat's `cues.repositoryId`. */
export function scopeRepositoryCue(input: {
  /** The repository picked by hand. */
  picked?: string | null
  /** The `owner/repo` of every worktree on the device picked by hand. */
  deviceRepositories: readonly string[]
  repositories: readonly ScopeRepository[]
}): string | null {
  if (input.picked) return input.picked
  const names = new Set(input.deviceRepositories.map((name) => name.toLowerCase()))
  if (names.size !== 1) return null
  return input.repositories.find((repo) => names.has(repo.fullName.toLowerCase()))?.id ?? null
}

/** What the pill shows after a fresh resolve. */
export function scopeFollow(input: {
  /** What the surface opened with. */
  opened: ScopeDefault
  /** What is on show. */
  held: ScopeDefault
  fresh: ScopeDefault
  /** A hand pick, a picked subject or a send in flight. */
  picked: boolean
}): { scope: ScopeDefault; flash: boolean } {
  const { opened, held, fresh, picked } = input
  if (picked) return { scope: held, flash: false }
  if (fresh.reason?.startsWith(`cue:`))
    return { scope: fresh, flash: fresh.teamId !== held.teamId || fresh.boardId !== held.boardId }
  return { scope: opened.teamId === null ? held : opened, flash: false }
}

// ── The multi arm (#EXP-2321, `multiPick`) ──────────────────────────────────

export const SCOPE_MULTI_COPY = fixture.multiPick.copy
export const SCOPE_MULTI_TEST_IDS = fixture.multiPick.testIds

/** The checked teams, sidebar order; null (or none left) = every team. */
function checkedTeams(teams: readonly ScopeTeam[], teamIds: readonly string[] | null): ScopeTeam[] {
  const kept = teams.filter((team) => teamIds?.includes(team.id))
  return teamIds === null || kept.length === 0 ? [...teams] : kept
}

/** A row press: the new checked set (null = every team). */
export function scopeMultiToggle(input: {
  teams: readonly ScopeTeam[]
  teamIds: readonly string[] | null
  toggle: string
  /** A team that never unchecks (a plain chat's own). */
  locked?: string | null
}): string[] | null {
  const checked = new Set(checkedTeams(input.teams, input.teamIds).map((team) => team.id))
  if (checked.has(input.toggle)) {
    if (checked.size > 1 && input.toggle !== input.locked) checked.delete(input.toggle)
  } else if (input.teams.some((team) => team.id === input.toggle)) checked.add(input.toggle)
  const next = input.teams.filter((team) => checked.has(team.id)).map((team) => team.id)
  return next.length === input.teams.length ? null : next
}

export interface ScopeMultiShortcut {
  id: `all` | `only`
  label: string
  enabled: boolean
  active: boolean
  /** What a press sets (null = every team; a disabled one sets nothing). */
  teamIds: string[] | null
}

/** The two chips over the rows: All teams, Only this team. */
export function scopeMultiShortcuts(input: {
  teams: readonly ScopeTeam[]
  teamIds: readonly string[] | null
  /** The surface's team; null = none. */
  current: string | null
}): ScopeMultiShortcut[] {
  const checked = checkedTeams(input.teams, input.teamIds)
  const every = checked.length === input.teams.length
  const current = input.teams.find((team) => team.id === input.current)
  return [
    { id: `all`, label: SCOPE_MULTI_COPY.all, enabled: true, active: every, teamIds: null },
    {
      id: `only`,
      label: SCOPE_MULTI_COPY.only,
      enabled: current !== undefined,
      active: current !== undefined && !every && checked.length === 1 && checked[0]!.id === current.id,
      teamIds: current ? [current.id] : null,
    },
  ]
}

export type ScopeMultiKeyAction = `toggle` | `toggleClear` | `close`

/** A key in the open multi picker's search field. */
export function scopeMultiKey(input: { key: string; query: string }): ScopeMultiKeyAction | null {
  const typed = input.query.length > 0
  if (input.key === ` `) return typed ? null : `toggle`
  if (input.key === `Enter`) return typed ? `toggleClear` : `close`
  if (input.key === `Escape`) return `close`
  return null
}

/** The checked teams' names, sidebar order (the pill's tooltip). */
export function scopeMultiNames(input: { teams: readonly ScopeTeam[]; teamIds: readonly string[] | null }): string[] {
  return checkedTeams(input.teams, input.teamIds).map((team) => team.name)
}

// ── The popup as THE genUI Select (#EXP-2625, `select`) ─────────────────────

export const SCOPE_SELECT_COPY = fixture.select.copy

export interface ScopeSelectInput extends ScopeWorld {
  mode: ScopeMode
  multi?: boolean
  value: ScopeValue
  /** Multi: the team Only targets (null = none: the preset is disabled). */
  current?: string | null
  /** Team pictures by team id (null / missing = initials). */
  images?: Record<string, string | null | undefined>
  /** The resolved default's reason: its hint is the picked option's description. */
  reason?: ScopeReason | null
  /** #EXP-2628: the phone sheet's title (`select.copy.moveTitle` / `createTitle`). */
  title?: string | null
}

type SelectOption = { label: string; selectedLabel?: string; value: string; description?: string; image?: string; icon?: string; iconColor?: string; hint?: string; section: string }
type SelectPreset = { label: string; values?: string[]; disabled?: boolean }
export interface ScopeSelectProps {
  triggerVariant: `button`
  name: `scope`
  label: string
  placeholder: string
  title?: string
  value: string
  options: SelectOption[]
  multiple?: true
  presets?: SelectPreset[]
  countLabel?: string
}

/** The picked option carries the default's reason hint as its description. */
function described(options: SelectOption[], picked: string | null, reason: ScopeReason | null | undefined): SelectOption[] {
  const hint = reason ? SCOPE_REASON_HINTS[reason] : null
  if (!hint || !picked) return options
  return options.map((option) => (option.value === picked ? { ...option, description: hint } : option))
}

/** The genUI Select node's props every surface mounts for the scope pick. */
export function scopeSelectProps(input: ScopeSelectInput): ScopeSelectProps {
  const props = scopeSelectBody(input)
  return input.title ? { ...props, title: input.title } : props
}

function scopeSelectBody(input: ScopeSelectInput): ScopeSelectProps {
  const ix = index(input)
  const copy = SCOPE_PICKER_COPY
  if (input.mode === `teamBoard`) {
    const options: SelectOption[] = []
    for (const team of ix.teams)
      for (const board of ix.boardsByTeam.get(team.id) ?? [])
        options.push({ label: board.name, selectedLabel: copy.pair.replace(`{team}`, team.name).replace(`{board}`, board.name), value: board.id, icon: board.icon || (board.repositoryId ? `code` : `square-kanban`), ...(board.color ? { iconColor: board.color } : {}), hint: board.prefix, section: team.name })
    return { triggerVariant: `button`, name: `scope`, label: SCOPE_SELECT_COPY.board, placeholder: copy.chooseBoard, value: input.value.boardId ?? ``, options: described(options, input.value.boardId, input.reason) }
  }
  const options: SelectOption[] = ix.teams.map((team) => ({ label: team.name, value: team.id, image: input.images?.[team.id] ?? ``, section: copy.teams }))
  const base = { triggerVariant: `button` as const, name: `scope` as const, label: copy.teams, placeholder: copy.chooseTeam }
  if (!input.multi) return { ...base, value: input.value.teamId ?? ``, options: described(options, input.value.teamId, input.reason) }
  const checked = checkedTeams(ix.teams, input.value.teamIds).map((team) => team.id)
  const current = ix.teams.find((team) => team.id === input.current)
  const only: SelectPreset = current ? { label: SCOPE_SELECT_COPY.onlyTeam.replace(`{team}`, current.name), values: [current.id] } : { label: SCOPE_SELECT_COPY.onlyThis, values: [], disabled: true }
  return { ...base, multiple: true, value: checked.join(`,`), presets: [{ label: copy.all }, only], countLabel: SCOPE_SELECT_COPY.count, options }
}

/** The Select's `change {value}` as the scope value. */
export function scopeSelectChange(input: ScopeWorld & { mode: ScopeMode; multi?: boolean; value: string; locked?: string | null }): ScopeValue {
  const ix = index(input)
  if (input.mode === `teamBoard`) {
    const board = ix.boardById.get(input.value)
    return { teamId: board?.teamId ?? null, boardId: board ? board.id : null, teamIds: null }
  }
  if (!input.multi) return { teamId: input.value || null, boardId: null, teamIds: null }
  const picked = new Set(input.value.split(`,`).filter(Boolean))
  if (input.locked) picked.add(input.locked)
  const ids = ix.teams.filter((team) => picked.has(team.id)).map((team) => team.id)
  return { teamId: null, boardId: null, teamIds: ids.length === 0 || ids.length === ix.teams.length ? null : ids }
}

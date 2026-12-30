// #EXP-1732: THE session screen ×4 (a chat, an agent's or the Assistant's
// conversation, an app's editor session): the header tabs per kind, the
// `…` menu (#FEED-239: no gear) and the layout (#EXP-2295: no right sidebar,
// only an app's Preview keeps the chat beside it). fixtures/session-screen.json (its
// `$comment` is the spec); mirrors: desktop `domain::session_screen`, iOS
// ExpCore `SessionScreen.swift`, Android `domain/SessionScreen.kt`.

import fixture from "../fixtures-runtime/session-screen.json" with { type: "json" }
import { chatWallText, sessionWall } from "./session-tree"

export const SESSION_SCREEN_COPY = fixture.copy
export const SESSION_SCREEN_TEST_IDS = fixture.testIds
export const SESSION_SCREEN_BESIDE = fixture.beside
export const SESSION_SCREEN_MENU_COPY = fixture.copy.menu
export const SESSION_SCREEN_MENU_ICONS = fixture.menuIcons
export const SESSION_SCREEN_MENU_SENDS = fixture.menuSends
export const SESSION_SCREEN_DETAILS_COPY = fixture.copy.details

export type SessionScreenKind = `session` | `agent` | `assistant` | `app`
export type SessionScreenTab = `chat` | `issues` | `sessions` | `results` | `preview` | `data` | `events` | `versions`
export type SessionScreenOpen = `issue` | `session` | `plan` | `settings` | `details`
export type SessionScreenLayout = `chat` | `beside` | `tab` | `item`

export interface SessionScreenTabEntry {
  id: SessionScreenTab
  label: string
  /** A muted number after the label; null = none (0 included). */
  count: number | null
  /** #EXP-1834: an empty counted tab: muted, never opened. */
  disabled: boolean
}

export interface SessionScreenCounts {
  issues: number
  sessions: number
  results: number
}

export interface SessionScreenInput {
  kind: string
  /** Web ≥ `SESSION_SCREEN_BESIDE.breakpoint` and the IDE. */
  wide: boolean
  /** The route's `?tab=` (legacy values included). */
  requested: string | null | undefined
  /** The item opened over the tab (an issue, a session, a plan, settings, details). */
  open: string | null | undefined
  counts: SessionScreenCounts
  /** #EXP-2999: an app with no version yet (nothing to preview): its wide
   *  Preview is the chat alone. */
  blank?: boolean
}

export interface SessionScreen {
  tabs: SessionScreenTabEntry[]
  active: SessionScreenTab
  /** The kind has a settings item (the `…`'s settings entry opens it). */
  settings: boolean
  /** #EXP-2295: the kind has the session details page (`open: details`). */
  details: boolean
  open: SessionScreenOpen | null
  /** #EXP-2295: `beside` = an app's Preview on wide only. */
  layout: SessionScreenLayout
}

type KindSpec = {
  tabs: string[]
  settings: boolean
  details: boolean
  wideChatTab: boolean
  wideDefault: string
  besideTab: string | null
}
const KINDS = fixture.kinds as Record<string, KindSpec>
const LEGACY = fixture.legacyTabs as Record<string, string>
const COUNTED = fixture.counted as string[]
const OPENS: readonly string[] = [`issue`, `session`, `plan`, `settings`, `details`]

/** The screen's kind from its ROOT session (an app wins over its agent). */
export function sessionScreenKind(input: {
  agentId: string | null | undefined
  appId: string | null | undefined
  assistant: boolean
}): SessionScreenKind {
  if (input.appId) return `app`
  if (input.agentId) return input.assistant ? `assistant` : `agent`
  return `session`
}

/** The header's subtitle: `status · device · trigger`, blanks dropped. */
export function sessionScreenSubtitle(input: {
  status: string | null | undefined
  device: string | null | undefined
  trigger: string | null | undefined
}): string {
  return [input.status, input.device, input.trigger]
    .map((part) => (part ?? ``).trim())
    .filter((part) => part.length > 0)
    .join(fixture.copy.separator)
}

/** The kind's tabs (no counts), e.g. for a skeleton header. */
export function sessionScreenTabs(kind: string): SessionScreenTab[] {
  return (KINDS[kind] ?? KINDS.session).tabs as SessionScreenTab[]
}

/** Whether the kind has a settings item (`open: settings`). */
export function sessionScreenHasSettings(kind: string): boolean {
  return (KINDS[kind] ?? KINDS.session).settings
}

export function sessionScreen(input: SessionScreenInput): SessionScreen {
  const spec = KINDS[input.kind] ?? KINDS.session
  const labels = fixture.copy.tabs as Record<string, string>
  const counts = input.counts as unknown as Record<string, number>
  const empty = (id: string) => COUNTED.includes(id) && !((counts[id] ?? 0) > 0)
  // #FEED-271: a kind with ONE tab (an agent, the Assistant) shows no strip.
  const shown =
    spec.tabs.length <= 1 ? [] : input.wide && !spec.wideChatTab ? spec.tabs.filter((id) => id !== `chat`) : spec.tabs
  const tabs = shown.map((id) => {
    const value = COUNTED.includes(id) ? (counts[id] ?? 0) : 0
    return { id: id as SessionScreenTab, label: labels[id] ?? id, count: value > 0 ? value : null, disabled: empty(id) }
  })
  const requested = input.requested ?? null
  const req = requested !== null ? (LEGACY[requested] ?? requested) : null
  let open: SessionScreenOpen | null = input.open && OPENS.includes(input.open) ? (input.open as SessionScreenOpen) : null
  if (open === null && req === `settings`) open = `settings`
  if (open === `settings` && !spec.settings) open = null
  if (open === `details` && !spec.details) open = null
  const follows = open === `session` ? `sessions` : open === `issue` ? `issues` : null
  const active = (
    follows !== null && spec.tabs.includes(follows)
      ? follows
      : req !== null && spec.tabs.includes(req) && !empty(req)
        ? req
        : input.wide
          ? spec.wideDefault
          : `chat`
  ) as SessionScreenTab
  // #EXP-2295: ONE pane at every width; an app's Preview on wide is the one beside.
  const layout: SessionScreenLayout =
    open !== null ? `item` : active === `chat` ? `chat` : input.wide && active === spec.besideTab ? (input.blank ? `chat` : `beside`) : `tab`
  return { tabs, active, settings: spec.settings, details: spec.details, open, layout }
}

/** #EXP-2295: whether the kind has the session details page. */
export function sessionScreenHasDetails(kind: string): boolean {
  return (KINDS[kind] ?? KINDS.session).details
}

export interface SessionDetailsInput {
  device: string | null | undefined
  model: string | null | undefined
  effort: string | null | undefined
  account: string | null | undefined
  branch: string | null | undefined
  /** The root's newest pull request; `state` = its state word (absent = none). */
  pullRequest: { number: number; state?: string | null } | null | undefined
}

export type SessionDetailsRowId = `device` | `model` | `account` | `branch` | `pullRequest`

export interface SessionDetailsRow {
  id: SessionDetailsRowId
  label: string
  value: string
}

/** #EXP-2295 (`detailsCases`): THE session details page's Session band:
 *  device always, then model (· effort), account, branch and the pull
 *  request when set. */
export function sessionDetailsRows(input: SessionDetailsInput): SessionDetailsRow[] {
  const copy = fixture.copy.details
  const sep = fixture.copy.separator
  const trim = (value: string | null | undefined) => (value ?? ``).trim()
  const rows: SessionDetailsRow[] = [{ id: `device`, label: copy.device, value: trim(input.device) || copy.noDevice }]
  const model = trim(input.model)
  if (model) {
    const effort = trim(input.effort)
    rows.push({ id: `model`, label: copy.model, value: effort ? `${model}${sep}${effort}` : model })
  }
  const account = trim(input.account)
  if (account) rows.push({ id: `account`, label: copy.account, value: account })
  const branch = trim(input.branch)
  if (branch) rows.push({ id: `branch`, label: copy.branch, value: branch })
  if (input.pullRequest) {
    const state = trim(input.pullRequest.state)
    rows.push({
      id: `pullRequest`,
      label: copy.pullRequest,
      value: state ? `#${input.pullRequest.number}${sep}${state}` : `#${input.pullRequest.number}`,
    })
  }
  return rows
}

export interface SessionScreenStatusInput {
  /** #FEED-257: the session's id (absent = ``). */
  id?: string
  status: string
  busy: boolean
  needsInput: boolean
  /** #FEED-257: its `blocked.kind` (a wall or a watchdog flag; absent = none). */
  blocked?: string | null
  /** #FEED-263: its `blocked.resumeSince` is set (its device came back; absent = false). */
  resumed?: boolean | null
  /** #FEED-263: its device's name (a wall's `{device}`; absent = none). */
  device?: string | null
  /** The tree's root. */
  root: boolean
}

/** #FEED-263: the chat-list.json wall of one status input (`sessionWall`). */
function inputWall(session: Omit<SessionScreenStatusInput, `busy`>): string | null {
  return sessionWall({
    status: session.status,
    needsInput: session.needsInput,
    blocked: session.blocked
      ? { kind: session.blocked, resumeSince: session.resumed ? `resumed` : null }
      : null,
  })
}

/** #FEED-263 (`wallStatusCases`): the first walled session (a child first,
 *  then the root, like the waiting item) and its words; null = none. */
export function sessionScreenWall(
  sessions: readonly Omit<SessionScreenStatusInput, `busy`>[]
): { id: string; kind: string; text: string } | null {
  const walled = sessions.filter((session) => inputWall(session) !== null)
  const session = walled.find((s) => !s.root) ?? walled.find((s) => s.root)
  if (!session) return null
  const kind = inputWall(session)!
  return { id: session.id ?? ``, kind, text: chatWallText(kind, session.device ?? null) ?? kind }
}

/** #FEED-257: one waiting card of the chat (`chatPendingAsks`, Conversation order). */
export interface SessionScreenAsk {
  id: string
  sessionId: string
  kind: `plan` | `question`
}

/** #FEED-257: what the needs-input line opens. */
export interface SessionScreenWaiting {
  open: `plan` | `card` | `session` | `chat`
  id: string
}

/** #FEED-257 (`waitingCases`): THE waiting item: the first ask, else the
 *  first flagged non-root session that waits, else the root's own flag,
 *  else null (a stale `needsInput` with nothing to open is nothing).
 *  #FEED-263: a WALL (`sessionWall`, chat-list.json `copy.walls`) never
 *  waits: no answer in the chat lifts it. */
export function sessionScreenWaiting(
  sessions: readonly Omit<SessionScreenStatusInput, `busy`>[],
  asks: readonly SessionScreenAsk[] = []
): SessionScreenWaiting | null {
  const ask = asks[0]
  if (ask) return { open: ask.kind === `plan` ? `plan` : `card`, id: ask.id }
  const flagged = sessions.filter(
    (session) => session.status !== `ended` && session.needsInput && !!session.blocked && inputWall(session) === null
  )
  const child = flagged.find((session) => !session.root)
  if (child) return { open: `session`, id: child.id ?? `` }
  const root = flagged.find((session) => session.root)
  return root ? { open: `chat`, id: root.id ?? `` } : null
}

/** THE tree's status word (`statusCases`): needs input (#FEED-257: only
 *  while something waits, `sessionScreenWaiting`) > working > the wall's
 *  words (#FEED-263 `sessionScreenWall`) > queued (the root) > done (the
 *  root ended) > waiting on … > idle. */
export function sessionScreenStatus(
  sessions: readonly SessionScreenStatusInput[],
  asks: readonly SessionScreenAsk[] = [],
  /** #NEW-49: the root's `sessionWaiting` (session-card.json); an idle tree reads "waiting on …". */
  waiting: string | null = null
): string {
  const words = fixture.copy.status
  const live = sessions.filter((session) => session.status !== `ended`)
  const root = sessions.find((session) => session.root) ?? null
  if (sessionScreenWaiting(sessions, asks)) return words.needsInput
  if (live.some((session) => session.busy)) return words.working
  const wall = sessionScreenWall(sessions)
  if (wall) return wall.text
  if (root?.status === `queued`) return words.queued
  if (root?.status === `ended`) return words.done
  if (waiting) return fixture.copy.waiting.replace(`{labels}`, () => waiting)
  return words.idle
}

/** TONE ×4: the subtitle wears apps.json `editorHeader`'s tones: `attention`
 *  (the needs-input amber) while the word is needs input (an app also while
 *  its device part is `noDeviceOnline`), `active` while working or queued,
 *  else `muted`. */
export function sessionScreenTone(status: string, offline = false): `attention` | `active` | `muted` {
  const words = fixture.copy.status
  if (status === words.needsInput || offline) return `attention`
  if (status === words.working || status === words.queued) return `active`
  return `muted`
}

export type SessionScreenMenuEntry =
  | `linkIssue`
  | `publish`
  | `compact`
  | `newConversation`
  | `details`
  | `settings`
  | `export`
  | `delete`
  | `separator`

export interface SessionScreenMenuInput {
  kind: string
  /** Phones (web-mobile too): an app's Publish moves into the menu. */
  phone: boolean
  /** The viewer may steer the conversation (Compact / New conversation). */
  member: boolean
  /** #EXP-1834: the viewer may link issues (a member; never an app). */
  linkIssue: boolean
  /** The viewer may open the kind's settings. */
  settings: boolean
  /** An app the viewer may publish. */
  publish: boolean
  /** An app with a version. */
  export: boolean
  /** A chat the viewer may delete / an app the viewer manages. */
  delete: boolean
}

/** #FEED-239: THE `…` of every kind (`menuCases`): groups in order, a
 *  `separator` between non-empty ones: link an issue (not an app) · publish (an app on a phone) ·
 *  compact + new conversation (not a chat) · details (#EXP-2295) + settings · export + delete. */
export function sessionScreenMenu(input: SessionScreenMenuInput): SessionScreenMenuEntry[] {
  const spec = KINDS[input.kind] ?? KINDS.session
  const app = input.kind === `app`
  const conversation = input.kind !== `session` && input.kind in KINDS
  const links = input.kind === `session` || input.kind === `agent` || input.kind === `assistant`
  const groups: SessionScreenMenuEntry[][] = [
    links && input.linkIssue ? [`linkIssue`] : [],
    app && input.phone && input.publish ? [`publish`] : [],
    conversation && input.member ? [`compact`, `newConversation`] : [],
    [...(spec.details ? ([`details`] as const) : []), ...(spec.settings && input.settings ? ([`settings`] as const) : [])],
    [...(app && input.export ? ([`export`] as const) : []), ...(input.delete ? ([`delete`] as const) : [])],
  ]
  const out: SessionScreenMenuEntry[] = []
  for (const group of groups) {
    if (group.length === 0) continue
    if (out.length > 0) out.push(`separator`)
    out.push(...group)
  }
  return out
}

/** A menu entry's label for the kind (settings and delete read by kind). */
export function sessionScreenMenuLabel(kind: string, entry: Exclude<SessionScreenMenuEntry, `separator`>): string {
  const copy = fixture.copy.menu
  if (entry === `settings`) return (copy.settings as Record<string, string>)[kind] ?? copy.settings.agent
  if (entry === `delete`) return (copy.delete as Record<string, string>)[kind] ?? copy.delete.session
  return copy[entry]
}

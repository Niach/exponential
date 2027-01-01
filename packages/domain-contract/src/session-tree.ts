// EXP-1291: the session tree's view models, ONE reference ×4.
// Pure and byte-locked by the fixtures every mirror replays:
//   fixtures/session-card.json   → sessionCard()
//   fixtures/session-chat.json → buildSessionChat()
//   fixtures/chat-list.json   → partitionChats() + listAgents()
// Mirrors: desktop `domain::session_tree`, iOS ExpCore `SessionTree.swift`,
// Android `domain/SessionTree.kt`. The fixtures' `$comment`s hold the rules;
// this file is the reference.

import cardFixture from "../fixtures-runtime/session-card.json" with { type: "json" }
import chatFixture from "../fixtures-runtime/session-chat.json" with { type: "json" }
import listFixture from "../fixtures-runtime/chat-list.json" with { type: "json" }
import chats from "../fixtures-runtime/chats.json" with { type: "json" }
import mergeTrainFixture from "../fixtures-runtime/merge-train.json" with { type: "json" }
import { sessionTitles, titleIndex } from "./session-title"
import { cardDesignSystem, pictureFor, planMarkdown, planPages, planQuestions as cardPlanQuestions, type CardDesignSystem, type CardSurface, type PlanCardPicture } from "./plan-card"
import { chatTimeLabel, commandDivider } from "./chats"
import type { LockedReason } from "./sealed-content"
import type { ElicitationSidecar } from "./elicitation-card"
import { readAnnotations, type Annotation } from "./annotation"
import { crossSessionInput, isBlankText } from "./transcript-grouping"
import { agentChatOf } from "./agent-settings"

export interface TreeSession {
  id: string
  teamId: string
  parentId: string | null
  rootId: string
  userId: string
  /** The logical `devices.device_id` that runs it (null/absent = unset). */
  deviceId?: string | null
  status: string
  busy: boolean
  /** EXP-1374: busy only because background tasks still run after the
   *  turn (absent = false). */
  background?: boolean | null
  needsInput: boolean
  blocked: {
    kind?: string | null
    window?: string | null
    resetsAt?: string | null
    resume?: boolean | null
    /** EXP-1374: since when its device could continue it (absent = never back). */
    resumeSince?: string | null
  } | null
  shared: boolean
  title: string | null
  guide: { text?: string | null; label?: string | null }[] | null
  /** NEW-2: the agent this root is a conversation of (absent = null). */
  agentId?: string | null
  /** NEW-2: the agent whose conversation started this root (absent = null);
   *  S-3: names the root's `origin` (Started by <that conversation>). */
  startedByAgentId?: string | null
  /** VAPP-110: the app this root is a member's editor session of (absent = null). */
  appId?: string | null
  /** #NEW-49: what it waits on (`sessions.watching`, absent = nothing). */
  watching?: readonly SessionWatching[] | null
  /** #EXP-1943: a call session's call (`sessions.voice_call`, absent = not a call). */
  voiceCall?: TreeVoiceCall | null
  startedAt: string | null
  endedAt: string | null
  createdAt: string
  updatedAt: string
}

/** #NEW-49: one entry of `sessions.watching` (eagent wakeups.json WATCH EVENTS). */
export interface SessionWatching {
  id: string
  kind: string
  subjectId: string | null
  label: string
  at?: string | null
}

/** #NEW-49 (session-card.json `waitingCases`): what an IDLE session waits
 *  on, as one label list: its live children's names (tree order), then its
 *  watches' labels (a watched session that is also a listed child once),
 *  each label once, the first `waitingMax` shown and ` +N` for the rest.
 *  null = nothing. */
export function sessionWaiting(
  watching: readonly SessionWatching[] | null | undefined,
  children: readonly { id: string; name: string }[] = []
): string | null {
  const childIds = new Set(children.map((child) => child.id))
  const labels: string[] = []
  for (const child of children) labels.push(child.name)
  for (const watch of watching ?? []) {
    if (watch.kind === `session` && watch.subjectId && childIds.has(watch.subjectId)) continue
    labels.push(watch.label)
  }
  const unique: string[] = []
  for (const label of labels) {
    const trimmed = label.trim()
    if (trimmed && !unique.includes(trimmed)) unique.push(trimmed)
  }
  if (unique.length === 0) return null
  const shown = unique.slice(0, cardFixture.waitingMax)
  const more = unique.length - shown.length
  return shown.join(`, `) + (more > 0 ? cardFixture.copy.waitingMore.replace(`{count}`, String(more)) : ``)
}

/** EXP-1323: the viewer's read marks (`session_reads`, already user-scoped). */
export interface TreeSessionRead {
  sessionId: string
  readAt: string
  /** #EXP-1388: the viewer archived the chat (absent / null = not). */
  archivedAt?: string | null
}

export interface TreeSessionIssue {
  /** NEW-1: the session that HOLDS the issue (the row sits on it). */
  sessionId: string
  issueId: string
  sortOrder: number
}

export interface TreeIssue {
  id: string
  identifier: string
  title: string
  /** EXP-1334: the issue's parent (`issue_relations` kind parent; absent =
   *  null): a linked sub-issue folds under its nearest LINKED ancestor. */
  parentId?: string | null
}

export interface TreeMessage {
  id: string
  /** NEW-8: the session its conversation belongs to, keyed through the
   *  `conversations` shape (`keyMessagesBySession`), never the row's own
   *  legacy `session_id`. */
  sessionId: string
  authorKind: string
  authorId: string | null
  body: string
  card: Record<string, unknown> | null
  answeredAt: string | null
  consumedAt: string | null
  createdAt: string
  /** EXP-1323: the session that posted it (absent = null). */
  authorSessionId?: string | null
  /** EXP-1459: sealed content this install cannot open (yet); `body` is
   *  empty and `card` its clear part (sealed-content.json `placeholder`). */
  locked?: LockedReason | null
  /** #EXP-1682: the files the message carries in the clear
   *  (`messages.attachment_ids`; absent = none). */
  attachmentIds?: readonly string[] | null
  /** #EXP-2969 (sealed-file.json SHOWING): the files INSIDE an opened sealed
   *  message, in its order; `attachmentIds` is then empty. */
  files?: readonly ChatFile[]
  /** #EXP-2969: it has files and they cannot be opened (`copy.filesRefused`). */
  filesRefused?: true
}

/** #EXP-2969 (sealed-file.json): a file inside a sealed message as a chat
 *  shows it: the cleaned name, how its type may be shown, and whether the
 *  row no longer names it. */
export interface ChatFile {
  id: string
  name: string
  display: `picture` | `video` | `audio` | `download`
  gone: boolean
  width?: number
  height?: number
}

type RowFiles = Pick<TreeMessage, `files` | `filesRefused`>

/** Whether a message shows files, or the line that they cannot be opened. */
export const showsFiles = (message: RowFiles): boolean => (message.files?.length ?? 0) > 0 || message.filesRefused === true

/** The row fields of `TreeMessage.files` / `filesRefused`, only when set. */
function filesFields(message: RowFiles): RowFiles {
  return {
    ...(message.files && message.files.length > 0 ? { files: message.files } : {}),
    ...(message.filesRefused ? { filesRefused: true as const } : {}),
  }
}

const refusedField = (message: RowFiles): { filesRefused?: true } => (message.filesRefused ? { filesRefused: true } : {})

/** #EXP-1682 (session-chat.json `$comment`, "ATTACHMENTS"): a message's
 *  row body = its body, then a blank line and one
 *  `![image](/api/attachments/<id>)` line per `attachmentIds` entry the body
 *  does not already name (the steer image block, the shape the device
 *  embeds for the agent). A sealed or main-composer message keeps its files
 *  ONLY in `attachment_ids`, so without this its pictures never showed. */
export function messageRowBody(body: string, attachmentIds: readonly string[] | null | undefined): string {
  const missing = [...new Set(attachmentIds ?? [])].filter(
    (id) => id !== `` && !body.includes(`/api/attachments/${id}`)
  )
  if (missing.length === 0) return body
  const embeds = missing.map((id) => `![image](/api/attachments/${id})`).join(`\n`)
  const text = body.trim()
  return text ? `${text}\n\n${embeds}` : embeds
}

export interface TreePullRequest {
  id: string
  number: number
  /** NEW-1: `treeState` reads it (`merged` = landed); absent = unknown. */
  state?: string
}

export const SESSION_CARD_COPY = cardFixture.copy
export const SESSION_CARD_ICONS = cardFixture.icons
export const CHAT_COPY = chatFixture.copy
export const CHAT_TEST_IDS = chatFixture.testIds
export const CHATS_LIST_COPY = listFixture.copy
/** #FEED-263: the walls a chat row names (`copy.walls`, `{device}` = the
 *  walled session's device name, else `copy.wallDevice`). */
export const CHAT_WALLS: Readonly<Record<string, string>> = listFixture.copy.walls

const ms = (iso: string | null | undefined): number | null => {
  if (!iso) return null
  const value = Date.parse(iso)
  return Number.isNaN(value) ? null : value
}

/** The work card's elapsed ladder: `37s`, `2m 04s`, `1h 03m`. */
export function formatElapsed(durationMs: number): string {
  const total = Math.max(0, Math.floor(durationMs / 1000))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const seconds = total % 60
  const pad = (value: number) => String(value).padStart(2, `0`)
  if (hours > 0) return `${hours}h ${pad(minutes)}m`
  if (minutes > 0) return `${minutes}m ${pad(seconds)}s`
  return `${seconds}s`
}

/** S-3 (owner 2026-10-28): the FOUR display states ×4, nothing else (no
 *  running, paused, interrupted or stale in the UI). `working` = queued or
 *  busy (background tasks included); `needs_you` = needsInput (a card, a
 *  usage wall, an unclaimed/stuck flag); `done` = ended; `idle` = the rest
 *  (a started session between turns, an interruption: device_offline and
 *  restarted are invisible). */
export type SessionState = `working` | `needs_you` | `idle` | `done`

/** One state per session, the card's kind word and tone. */
export function sessionState(
  session: Pick<TreeSession, `status` | `needsInput` | `busy`>
): SessionState {
  if (session.status === `ended`) return `done`
  if (session.needsInput) return `needs_you`
  if (session.status === `queued` || session.busy) return `working`
  return `idle`
}

/** S-3: a NESTED session (a child row, a strip chip) shows while it works or
 *  needs you, or while its last activity (ended: endedAt, else updatedAt) is
 *  within `chat-list.json` `recentChildMinutes` of `now` (null = never). */
export function visibleChild(
  session: Pick<TreeSession, `status` | `needsInput` | `busy` | `endedAt` | `updatedAt`>,
  now: string | null | undefined
): boolean {
  const state = sessionState(session)
  if (state === `working` || state === `needs_you`) return true
  const at = ms(now)
  const last = state === `done` ? ms(session.endedAt) ?? ms(session.updatedAt) : ms(session.updatedAt)
  return at !== null && last !== null && at - last <= listFixture.recentChildMinutes * 60 * 1000
}

/** S-3: the ids of a tree's sessions that show nested: `visibleChild` or an
 *  ancestor of one (a working grandchild keeps its idle parent). */
export function visibleTree(tree: readonly TreeSession[], now: string | null | undefined): Set<string> {
  const byId = new Map(tree.map((s) => [s.id, s]))
  const out = new Set<string>()
  for (const session of tree) {
    if (!visibleChild(session, now)) continue
    let at: TreeSession | undefined = session
    const seen = new Set<string>()
    while (at && !seen.has(at.id)) {
      seen.add(at.id)
      out.add(at.id)
      at = at.parentId ? byId.get(at.parentId) : undefined
    }
  }
  return out
}

/** Sessions of one tree in creation order (ties by id). */
export function treeOrder(sessions: readonly TreeSession[]): TreeSession[] {
  return [...sessions].sort(
    (a, b) =>
      (ms(a.createdAt) ?? 0) - (ms(b.createdAt) ?? 0) ||
      (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
  )
}

export interface SessionCard {
  sessionId: string
  icon: string
  name: string
  kindWord: string
  state: SessionState
  tone: string
  elapsed: string | null
  running: boolean
  testId: string
  /** #EXP-1943: a call card's muted second line (its summary); only call
   *  cards carry the key. */
  caption?: string | null
}

/** NEW-1: the card's state word; a session that needs you because of a
 *  flag names WHY (`copy.blockedKinds[blocked.kind]`). */
export function sessionKindWord(session: Pick<TreeSession, `blocked`>, state: SessionState): string {
  if (state === `needs_you`) {
    const kind = session.blocked?.kind
    // #EXP-1703: `device_offline` names it only while the device is away.
    if (kind === `device_offline` && session.blocked?.resumeSince) return SESSION_CARD_COPY.states[state]
    const word = kind ? (SESSION_CARD_COPY.blockedKinds as Record<string, string>)[kind] : undefined
    if (word) return word
  }
  return SESSION_CARD_COPY.states[state]
}

/**
 * THE session card = the Work card's header row (EXP-1240): icon, name,
 * the muted state word, trailing elapsed (working and done only), a spinner
 * while `running` (= working). Tapping it opens that session's raw view.
 * `title` = its `sessionTitle` (EXP-1341, fixtures/session-title.json).
 */
export function sessionCard(
  session: TreeSession,
  title: string,
  now: string,
  /** #NEW-49: `sessionWaiting` of it; an idle card reads "Waiting on …". */
  waiting: string | null = null
): SessionCard {
  const state = sessionState(session)
  const start = ms(session.startedAt)
  const end =
    state === `done`
      ? ms(session.endedAt) ?? ms(session.updatedAt)
      : state === `working` && session.status !== `queued`
        ? ms(now)
        : null
  const elapsed = start !== null && end !== null ? formatElapsed(end - start) : null
  return {
    sessionId: session.id,
    icon: SESSION_CARD_ICONS[state],
    name: title,
    kindWord:
      state === `idle` && waiting ? cardFixture.copy.waiting.replace(`{labels}`, () => waiting) : sessionKindWord(session, state),
    state,
    tone: cardFixture.tones[state],
    elapsed,
    running: state === `working`,
    testId: cardFixture.testIds.card,
  }
}

// ── #EXP-1943 (session-card.json `call`): a call in the chat ─────────────

/** The fields of `sessions.voice_call` the UI reads (etalk voice-call.json
 *  `callSession`). */
export interface TreeVoiceCall {
  startedAt: string
  segmentStartedAt: string
  /** null = the call is running. */
  endedAt: string | null
  /** The ended segments' total (a resume adds one). */
  durationMs: number
}

export const CALL_COPY = cardFixture.call

/** A call session (a non-null `voiceCall`). */
export function isCallSession(session: Pick<TreeSession, `voiceCall`> | null | undefined): boolean {
  return !!session?.voiceCall
}

/** The call is running: not ended, its segment open. */
export function callRunning(session: Pick<TreeSession, `status` | `voiceCall`>): boolean {
  return session.status !== `ended` && !!session.voiceCall && session.voiceCall.endedAt === null
}

/** The call's length so far: the ended segments + the running one. */
export function callTotalMs(session: Pick<TreeSession, `status` | `voiceCall`>, now: string): number {
  const call = session.voiceCall
  if (!call) return 0
  if (!callRunning(session)) return call.durationMs
  const since = ms(call.segmentStartedAt)
  const at = ms(now)
  return call.durationMs + (since !== null && at !== null ? Math.max(0, at - since) : 0)
}

/** The live timer: `02:14`, `1:02:14` past an hour (the call surface's). */
export function callClock(durationMs: number): string {
  const total = Math.max(0, Math.floor(durationMs / 1000))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const seconds = total % 60
  const pad = (n: number) => String(n).padStart(2, `0`)
  return hours > 0 ? `${hours}:${pad(minutes)}:${pad(seconds)}` : `${pad(minutes)}:${pad(seconds)}`
}

/** An ended call's length: `42 sec`, `4 min`, `1 h 5 min`. */
export function callLength(durationMs: number): string {
  const copy = cardFixture.call
  const safe = Math.max(0, durationMs)
  if (safe < 60_000) return copy.seconds.replace(`{count}`, String(Math.floor(safe / 1000)))
  const minutes = Math.max(1, Math.round(safe / 60_000))
  if (minutes < 60) return copy.minutes.replace(`{count}`, String(minutes))
  return copy.hours.replace(`{hours}`, String(Math.floor(minutes / 60))).replace(`{minutes}`, String(minutes % 60))
}

/** THE session card of a call session (`callCases`). */
export function callCard(session: TreeSession, summary: string | null, now: string): SessionCard {
  const copy = cardFixture.call
  const running = callRunning(session)
  const total = callTotalMs(session, now)
  const caption = !running && summary && summary.trim() ? summary.trim() : null
  return {
    sessionId: session.id,
    icon: copy.icon,
    name: running
      ? copy.running.replace(`{timer}`, callClock(total))
      : copy.ended.replace(`{duration}`, callLength(total)),
    kindWord: ``,
    state: running ? `working` : `done`,
    tone: copy.tone,
    elapsed: null,
    running: false,
    testId: cardFixture.testIds.card,
    caption,
  }
}

/** Which of `call.prompts` (the server's lines in a call session) a body
 *  is, else null: ONE {placeholder} each, matched by the text around it. */
export function callPrompt(body: string): `request` | `resume` | `ended` | null {
  const text = body.trim()
  for (const [key, template] of Object.entries(cardFixture.call.prompts)) {
    const open = template.indexOf(`{`)
    const close = template.indexOf(`}`, open)
    if (open < 0 || close < 0) continue
    const before = template.slice(0, open)
    const after = template.slice(close + 1)
    if (text.length > before.length + after.length && text.startsWith(before) && text.endsWith(after)) {
      return key as `request` | `resume` | `ended`
    }
  }
  return null
}

/** The live feed (`feedCases`): the call session whose REPORT this device
 *  input relays (`Report from <name> (session <id>): …`), else null. */
export function feedCallSession(text: string, callIds: ReadonlySet<string> | readonly string[]): string | null {
  const input = crossSessionInput(text)
  if (!input || input.kind !== `report`) return null
  const ids = callIds instanceof Set ? callIds : new Set(callIds as readonly string[])
  return ids.has(input.sessionId) ? input.sessionId : null
}

export interface CallView {
  sessionId: string
  title: string
  subtitle: string
  running: boolean
  /** The newest summary, null = none yet (no band). */
  summary: string | null
  summaryLabel: string
  /** The spoken turns: `message` and `locked` rows. */
  rows: SessionChatRow[]
}

const hhmm = (iso: string, utcOffsetMinutes: number): string => {
  const local = new Date((ms(iso) ?? 0) + utcOffsetMinutes * 60_000)
  const pad = (n: number) => String(n).padStart(2, `0`)
  return `${pad(local.getUTCHours())}:${pad(local.getUTCMinutes())}`
}

/** THE call view (`callViewCases`): the call session's own screen. */
export function callView(input: {
  session: TreeSession
  messages: readonly TreeMessage[]
  agentName: string
  now: string
  utcOffsetMinutes: number
}): CallView {
  const { session, now, utcOffsetMinutes } = input
  const copy = cardFixture.call
  const running = callRunning(session)
  const total = callTotalMs(session, now)
  const call = session.voiceCall
  const startedAt = call?.startedAt ?? session.createdAt
  const localDay = (iso: string) => Math.floor(((ms(iso) ?? 0) + utcOffsetMinutes * 60_000) / 86_400_000)
  const day = localDay(startedAt) >= localDay(now) ? copy.today : chatTimeLabel(startedAt, now, utcOffsetMinutes)
  const when =
    running || !call?.endedAt
      ? copy.whenRunning.replace(`{day}`, day).replace(`{start}`, hhmm(startedAt, utcOffsetMinutes))
      : copy.when
          .replace(`{day}`, day)
          .replace(`{start}`, hhmm(startedAt, utcOffsetMinutes))
          .replace(`{end}`, hhmm(call.endedAt, utcOffsetMinutes))
  const own = input.messages
    .filter((m) => m.sessionId === session.id)
    .sort(
      (a, b) =>
        (ms(a.createdAt) ?? 0) - (ms(b.createdAt) ?? 0) ||
        (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
    )
  const rows: SessionChatRow[] = []
  let summary: string | null = null
  let afterEnded = false
  for (const message of own) {
    if (message.card) continue
    if (message.authorSessionId && message.authorSessionId !== session.id) continue
    const author = message.authorKind === `user` || message.authorKind === `agent` ? message.authorKind : `system`
    if (author === `system`) continue
    if (author === `user` && !message.locked) {
      const prompt = callPrompt(message.body)
      if (prompt) {
        afterEnded = prompt === `ended`
        continue
      }
    }
    if (author === `agent` && afterEnded) {
      afterEnded = false
      if (!message.locked && !isBlankText(message.body)) summary = message.body.trim()
      continue
    }
    if (message.locked) {
      rows.push({ type: `locked`, id: message.id, reason: message.locked, author })
      continue
    }
    const body = messageRowBody(message.body, message.attachmentIds)
    if (isBlankText(body) && !showsFiles(message)) continue
    rows.push({
      type: `message`,
      id: message.id,
      author,
      authorId: message.authorId,
      body,
      ...filesFields(message),
      queued: false,
      authorSessionId: message.authorSessionId ?? null,
      xref: null,
    })
  }
  return {
    sessionId: session.id,
    title: running
      ? copy.viewRunning.replace(`{timer}`, callClock(total))
      : copy.viewTitle.replace(`{duration}`, callLength(total)),
    subtitle: copy.subtitle.replace(`{when}`, when).replace(`{agent}`, input.agentName),
    running,
    summary,
    summaryLabel: copy.summary,
    rows,
  }
}

/** #EXP-1703: on a person because its device stayed away (#EXP-1675): it
 *  needs you, its flag is `device_offline` and its device never came back. */
export function sessionOffline(
  session: Pick<TreeSession, `status` | `needsInput` | `blocked`>
): boolean {
  return (
    session.status !== `ended` &&
    session.needsInput &&
    session.blocked?.kind === `device_offline` &&
    !session.blocked.resumeSince
  )
}

/** #FEED-263 (chat-list.json `copy.walls`): the WALL a live session sits
 *  behind that no answer in the chat can lift: its `needsInput` is set and
 *  its `blocked.kind` is a key of `copy.walls` (`device_offline` only while
 *  its device stays away, no `blocked.resumeSince`). Null otherwise. */
export function sessionWall(
  session: Pick<TreeSession, `status` | `needsInput` | `blocked`>
): string | null {
  if (session.status === `ended` || !session.needsInput) return null
  const kind = session.blocked?.kind
  if (!kind || !(kind in CHAT_WALLS)) return null
  if (kind === `device_offline` && session.blocked?.resumeSince) return null
  return kind
}

/** #FEED-263: a live session ASKS a person (needs input ×4): its
 *  `needsInput` is set and it sits behind no wall (`sessionWall`). */
export function sessionAsks(
  session: Pick<TreeSession, `status` | `needsInput` | `blocked`>
): boolean {
  return session.status !== `ended` && session.needsInput && sessionWall(session) === null
}

/** EXP-1374: the Dock card of a background session, (#EXP-1405) of a
 *  queued one waiting for its device and (#EXP-1703) of one whose device
 *  stayed away (a dock.json `banner` source without its `kind`), null
 *  otherwise. S-3: a plain interruption has no card. */
export interface SessionBanner {
  id: `background` | `queued` | `offline`
  icon: string
  label: string
  text: string
  tone: `muted` | `warning`
  /** #EXP-1703: `Move` opens the device-move picker. */
  action: string | null
}

export function sessionBanner(
  session: Pick<TreeSession, `status` | `needsInput` | `busy` | `background` | `blocked`>,
  deviceName: string | null = null
): SessionBanner | null {
  if (sessionOffline(session)) {
    return {
      id: `offline`,
      icon: cardFixture.bannerIcons.offline,
      label: cardFixture.bannerLabels.offline,
      text: cardFixture.banner.offline.replace(`{device}`, deviceName || cardFixture.bannerDevice),
      tone: `warning`,
      action: cardFixture.bannerActions.offline,
    }
  }
  if (session.status === `ended` || session.needsInput) return null
  const id = session.status === `queued` ? `queued` : session.busy && session.background ? `background` : null
  if (!id) return null
  return {
    id,
    icon: cardFixture.bannerIcons[id],
    label: cardFixture.bannerLabels[id],
    text: cardFixture.banner[id],
    tone: `muted`,
    action: null,
  }
}

/** NEW-1: a chat's issues = the UNION over its tree's rows: the sessions
 *  in tree order (the root first, then creation order), each one's rows by
 *  sortOrder, every issue once. */
export function treeIssues(
  tree: readonly Pick<TreeSession, `id`>[],
  sessionIssues: readonly TreeSessionIssue[],
  issues: readonly TreeIssue[]
): TreeIssue[] {
  const byId = new Map(issues.map((issue) => [issue.id, issue]))
  const seen = new Set<string>()
  const out: TreeIssue[] = []
  for (const session of tree) {
    const rows = sessionIssues
      .filter((link) => link.sessionId === session.id)
      .sort(
        (a, b) =>
          a.sortOrder - b.sortOrder || (a.issueId < b.issueId ? -1 : a.issueId > b.issueId ? 1 : 0)
      )
    for (const link of rows) {
      const issue = byId.get(link.issueId)
      if (!issue || seen.has(issue.id)) continue
      seen.add(issue.id)
      out.push(issue)
    }
  }
  return out
}

/** A session chip's lead ×4: THAT session's display state (S-3). */
export type SessionTabMarkState = SessionState

export function sessionTabMarkState(
  session: Pick<TreeSession, `status` | `busy` | `needsInput`>
): SessionTabMarkState {
  return sessionState(session)
}

/** EXP-1334: one row of a folded chip's subtree (the chip's dropdown =
 *  the chip itself, then these, THE tree rows with their guides). `depth`
 *  is relative to the chip (its children = 1). */
export interface ChatTabNestedIssue {
  issueId: string
  identifier: string
  depth: number
}
export interface ChatTabNestedSession {
  sessionId: string
  name: string
  markState: SessionTabMarkState
  depth: number
}

export type ChatTab =
  | { kind: `add` }
  | { kind: `conversation` }
  | { kind: `issue`; issueId: string; identifier: string; nested: ChatTabNestedIssue[] }
  | {
      kind: `session`
      sessionId: string
      name: string
      markState: SessionTabMarkState
      nested: ChatTabNestedSession[]
    }

/** EXP-1322: a question row's option, label + description like the session
 *  view's card (an undescribed card option → description null). */
export interface ChatQuestionOption {
  label: string
  description: string | null
  /** EXP-1280: the option's picture (plan-card.json `pictureFor`); null = a text option. */
  attachmentId: string | null
}

/** EXP-1280: one choice question of a plan card in the row form. */
export interface ChatPlanQuestion {
  id: string
  prompt: string
  multi: boolean
  custom: boolean
  options: ChatQuestionOption[]
}

/** A synced card option (a plain label) in the row form; anything else =
 *  null (dropped). The sidecar description (see `questionOptions`) is zipped
 *  in by the caller. */
export function questionOption(raw: unknown): ChatQuestionOption | null {
  return typeof raw === `string` ? { label: raw, description: null, attachmentId: null } : null
}

/** The question card's options in the row form. `card.options` carries plain
 *  label strings; the descriptions ride the parallel `card.optionDescriptions`
 *  sidecar (same length, null / "" = none; the key is omitted when no option
 *  has one): option i = `{label: options[i], description: optionDescriptions?.[i] || null}`.
 *  Zipped by index BEFORE dropping non-string options. */
export function questionOptions(card: {
  options?: unknown
  optionDescriptions?: unknown
  optionPictures?: unknown
  pictures?: unknown
}): ChatQuestionOption[] {
  if (!Array.isArray(card.options)) return []
  const descriptions = Array.isArray(card.optionDescriptions) ? card.optionDescriptions : []
  const pictureLabels = Array.isArray(card.optionPictures) ? card.optionPictures : []
  const rows: ChatQuestionOption[] = []
  card.options.forEach((raw, index) => {
    const option = questionOption(raw)
    if (!option) return
    const sidecar: unknown = descriptions[index]
    const picture: unknown = pictureLabels[index]
    rows.push({
      label: option.label,
      description: typeof sidecar === `string` && sidecar !== `` ? sidecar : null,
      attachmentId: pictureFor(cardPictures(card.pictures), typeof picture === `string` ? picture : null),
    })
  })
  return rows
}

/** EXP-1280: a card's `pictures` (the upload namespace) in a tolerant read. */
export function cardPictures(raw: unknown): PlanCardPicture[] {
  if (!Array.isArray(raw)) return []
  return raw.flatMap((entry) => {
    if (!entry || typeof entry !== `object`) return []
    const picture = entry as Record<string, unknown>
    if (typeof picture.label !== `string`) return []
    return [
      {
        label: picture.label,
        attachmentId: typeof picture.attachmentId === `string` ? picture.attachmentId : null,
        width: typeof picture.width === `number` ? picture.width : null,
        height: typeof picture.height === `number` ? picture.height : null,
      },
    ]
  })
}

/** EXP-1280: a plan card's questions in the row form: `planQuestions` of
 *  plan-card.ts (its pages' questions in page order, #EXP-2296), each
 *  option's picture resolved. */
export function planQuestions(card: Record<string, unknown>): ChatPlanQuestion[] {
  const pictures = cardPictures(card.pictures)
  return cardPlanQuestions({ ...card, kind: `plan` } as never).map((question) => ({
    id: question.id,
    prompt: question.prompt,
    multi: question.multi,
    custom: question.custom,
    options: question.options.map((option) => ({
      label: option.label,
      description: option.description,
      attachmentId: pictureFor(pictures, option.picture),
    })),
  }))
}

/** EXP-1280: a card's inline surface (tolerant read; an object with a `root` object, else null). */
export function cardSurface(raw: unknown): CardSurface | null {
  if (!raw || typeof raw !== `object`) return null
  const surface = raw as Record<string, unknown>
  if (!surface.root || typeof surface.root !== `object`) return null
  const data = surface.data && typeof surface.data === `object` && !Array.isArray(surface.data) ? (surface.data as Record<string, unknown>) : null
  return { ...(typeof surface.version === `string` ? { version: surface.version } : {}), root: surface.root, data }
}

/** EXP-1280: a plan card's `answers` (question id → labels), strings only. */
export function planAnswers(raw: unknown): Record<string, string[]> | null {
  if (!raw || typeof raw !== `object` || Array.isArray(raw)) return null
  const answers: Record<string, string[]> = {}
  for (const [id, labels] of Object.entries(raw as Record<string, unknown>)) {
    if (!Array.isArray(labels)) continue
    answers[id] = labels.filter((label): label is string => typeof label === `string`)
  }
  return answers
}

/** EXP-1280: a JSON object (the surface's data model), else null. */
function dataRecord(raw: unknown): Record<string, unknown> | null {
  return raw && typeof raw === `object` && !Array.isArray(raw) ? (raw as Record<string, unknown>) : null
}

function stringList(raw: unknown): string[] | null {
  if (!Array.isArray(raw)) return null
  return raw.filter((entry): entry is string => typeof entry === `string`)
}

/** S-3 inter-session links: a compact header naming ANOTHER session (the
 *  lead `copy.xref[kind]`, the agent's mark, the session's name, `›`); a
 *  tap opens that session on the back stack. */
export interface SessionXref {
  kind: `message` | `report` | `started` | `reported`
  sessionId: string
  name: string
  /** The agent whose tree the session belongs to (its mark), else null. */
  agentId: string | null
}

export type SessionChatRow =
  | {
      type: `message`
      id: string
      author: `user` | `agent` | `system`
      authorId: string | null
      body: string
      /** #EXP-2969: present only when set (`TreeMessage`). */
      files?: readonly ChatFile[]
      filesRefused?: true
      queued: boolean
      /** EXP-1323: the session that posted it (a child asking its parent). */
      authorSessionId: string | null
      /** S-3: posted by ANOTHER (synced) session = its `message` link. */
      xref: SessionXref | null
      /** #EXP-2067 (chat-express.json): a press on a genUI surface (an
       *  `action` card): the body when it has one, else THE inline marker. */
      action?: { name: string }
    }
  | { type: `session`; id: string; card: SessionCard }
  | { type: `report`; id: string; sessionId: string; text: string; summary: string; xref: SessionXref; files?: readonly ChatFile[]; filesRefused?: true }
  | {
      type: `suggestions`
      id: string
      /** The session that posted the card (Do it here messages it). */
      sessionId: string
      header: string
      startAll: boolean
      items: SuggestionRow[]
    }
  | {
      type: `question`
      id: string
      /** EXP-1334: the session whose card it is (the root, or a child whose
       *  own question surfaces in the Conversation). */
      sessionId: string
      question: string
      options: ChatQuestionOption[]
      custom: boolean
      /** EXP-1280: several picks allowed. */
      multi: boolean
      /** EXP-1280: the inline Exponential UI surface, if any. */
      surface: CardSurface | null
      answer: string | null
      /** EXP-1280: the picked labels (null on a legacy card = `answer` alone). */
      answers: string[] | null
      /** EXP-1280: the surface's data model as the person answered it (null = unanswered / none). */
      surfaceData: Record<string, unknown> | null
      answered: boolean
      /** #EXP-1561 (waiting-cards.json): a person dismissed it; present only when true. */
      dismissed?: true
      /** #FEED-344 (waiting-cards.json WITHDRAW): its session withdrew it
       *  (+ the reason); present only when set. `dismissedLine` reads them. */
      withdrawn?: true
      withdrawnReason?: string
      /** #NEW-146 (elicitation-card.json): a third-party MCP server's
       *  elicitation; present only on such a card. */
      elicitation?: ElicitationSidecar
      /** #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): the answer's
       *  pictures and files; present only when it carried some. */
      answerAttachments?: ChatAnswerAttachment[]
      /** #EXP-2740 (annotation.json): the answer's annotated pictures; present only when some. */
      answerAnnotations?: Annotation[]
      /** #EXP-2331 (plan-card.json `designSystem`): the version its surface paints with; present only when pinned. */
      designSystem?: CardDesignSystem
      /** #EXP-2969: its files cannot be opened; present only when so. */
      filesRefused?: true
    }
  | {
      type: `plan`
      id: string
      sessionId: string
      /** #EXP-2296: `planMarkdown(card)` (previews, a fresh approval). */
      plan: string
      /** EXP-1280: the choice questions, the inline surface. */
      questions: ChatPlanQuestion[]
      surface: CardSurface | null
      decision: string | null
      /** An approval that started in a fresh context (ask-dock.json). */
      fresh: boolean
      /** EXP-1280: the picked labels per question, the note. */
      answers: Record<string, string[]> | null
      feedback: string | null
      surfaceData: Record<string, unknown> | null
      /** #EXP-2294/#EXP-2293: the card's pages (planPages), its pictures
       *  resolved; #EXP-2296: always set (`plan` = planMarkdown, a preview). */
      pages: ChatPlanPage[]
      /** The card's title. */
      title: string | null
      /** #EXP-2324: the answer's pictures and files (present only when some). */
      answerAttachments?: ChatAnswerAttachment[]
      /** #EXP-2740: the answer's annotated pictures (present only when some). */
      answerAnnotations?: Annotation[]
      /** #FEED-344: withdrawn by its session (+ the reason); present only when set. */
      withdrawn?: true
      withdrawnReason?: string
      /** #EXP-2331: the version its surfaces paint with; present only when pinned. */
      designSystem?: CardDesignSystem
      /** #EXP-2969: its files cannot be opened; present only when so. */
      filesRefused?: true
    }
  | { type: `subagent`; id: string; title: string; status: string }
  | {
      type: `picture`
      id: string
      attachmentId: string
      width: number | null
      height: number | null
      caption: string | null
    }
  /** #EXP-1464: `sessionId` = the synced session the line is about (its
   *  card's `sessionId`), else null; chat-row-action.json opens it. */
  | { type: `event`; id: string; event: string; text: string; sessionId: string | null }
  /** Chat 58cb32df (chats.json): a person's `/new` or `/compact` line. */
  | { type: `divider`; id: string; kind: `new` | `compact`; at: string }
  /** EXP-1459 (sealed-content.json `placeholder`): content this install
   *  cannot open (yet), whatever its kind: THE transcript pill. */
  | { type: `locked`; id: string; reason: LockedReason; author: `user` | `agent` | `system` }
  /** Chat 58cb32df (chats.json): an agent's inline Exponential UI preview. */
  | { type: `surface`; id: string; sessionId: string; title: string | null; surface: CardSurface; filesRefused?: true }

/** #EXP-1464: a `question` / `plan` message as THE card's row (an expanded
 *  session row's waiting card, chat-row-action.json), else null. */
export function chatAskRow(message: TreeMessage): Extract<SessionChatRow, { type: `question` | `plan` }> | null {
  const card = message.card
  return card && (card.kind === `question` || card.kind === `plan`) ? askRow(message, card) : null
}

/** A `question` / `plan` card's Conversation row (its own chat, or an
 *  escalated card read from its origin message). */
function askRow(
  message: TreeMessage,
  card: NonNullable<TreeMessage[`card`]>
): Extract<SessionChatRow, { type: `question` | `plan` }> {
  if (card.kind === `question`) {
    return {
      type: `question`,
      id: message.id,
      sessionId: message.sessionId,
      question: String(card.question ?? ``),
      options: questionOptions(card),
      custom: card.custom !== false,
      multi: card.multi === true,
      surface: cardSurface(card.surface),
      answer: typeof card.answer === `string` ? card.answer : null,
      answers: stringList(card.answers),
      surfaceData: dataRecord(card.surfaceData),
      answered: message.answeredAt !== null,
      ...(card.dismissed === true ? { dismissed: true as const } : {}),
      ...withdrawnFields(card),
      ...elicitationField(card.elicitation),
      ...answerAttachmentsField(card.answerAttachments),
      ...answerAnnotationsField(card.answerAnnotations),
      ...designSystemField(card),
      ...refusedField(message),
    }
  }
  return {
    type: `plan`,
    id: message.id,
    sessionId: message.sessionId,
    plan: planMarkdown({ ...card, kind: `plan` } as never),
    questions: planQuestions(card),
    surface: cardSurface(card.surface),
    decision: typeof card.decision === `string` ? card.decision : null,
    fresh: card.fresh === true,
    answers: planAnswers(card.answers),
    feedback: typeof card.feedback === `string` && card.feedback !== `` ? card.feedback : null,
    surfaceData: dataRecord(card.surfaceData),
    ...pagedFields(card),
    ...answerAttachmentsField(card.answerAttachments),
      ...answerAnnotationsField(card.answerAnnotations),
    ...withdrawnFields(card),
    ...designSystemField(card),
    ...refusedField(message),
  }
}

/** #EXP-2331: the card's pinned design system, only when set. */
function designSystemField(card: Record<string, unknown>): { designSystem?: CardDesignSystem } {
  const pin = cardDesignSystem(card)
  return pin ? { designSystem: pin } : {}
}

/** #FEED-344: a withdrawn card's flag + reason, only when set. */
function withdrawnFields(card: Record<string, unknown>): { withdrawn?: true; withdrawnReason?: string } {
  if (card.withdrawn !== true) return {}
  const reason = typeof card.withdrawnReason === `string` && card.withdrawnReason !== `` ? card.withdrawnReason : null
  return reason ? { withdrawn: true, withdrawnReason: reason } : { withdrawn: true }
}

/** #EXP-2324: one picture or file an answer carries. */
export interface ChatAnswerAttachment {
  id: string
  name: string
  image: boolean
}

/** #EXP-2324: the card's `answerAttachments` (well-formed entries only),
 *  as a field present only when there are some. */
function answerAttachmentsField(value: unknown): { answerAttachments?: ChatAnswerAttachment[] } {
  if (!Array.isArray(value)) return {}
  const list = value.flatMap((entry) => {
    if (!entry || typeof entry !== `object`) return []
    const { id, name, image } = entry as Record<string, unknown>
    return typeof id === `string` && id !== `` ? [{ id, name: typeof name === `string` ? name : ``, image: image === true }] : []
  })
  return list.length > 0 ? { answerAttachments: list } : {}
}

/** #EXP-2740: the card's `answerAnnotations` (read tolerantly), present only when some. */
function answerAnnotationsField(value: unknown): { answerAnnotations?: Annotation[] } {
  const list = readAnnotations(value).filter((annotation) => annotation.marks.length > 0)
  return list.length > 0 ? { answerAnnotations: list } : {}
}

/** #EXP-2293: one page of a paged plan in the row form. */
export interface ChatPlanPage {
  title: string | null
  text: string | null
  /** The page's pictures (their labels resolved; an unresolved one = null). */
  pictures: { label: string; attachmentId: string | null }[]
  /** #EXP-2374: the page's own genUI view (plan-card.json `pages`), else null. */
  surface: CardSurface | null
  /** The id of the page's question (in the row's `questions`), else null. */
  questionId: string | null
}

/** #EXP-2294 + #EXP-2374: the row's pages = `planPages(card)`, its pictures
 *  resolved (#EXP-2296: always set; a sealed card from before pages splits
 *  here, the one fallback, so no client splits `plan`). */
function pagedFields(card: Record<string, unknown>): { pages: ChatPlanPage[]; title: string | null } {
  const pictures = Array.isArray(card.pictures) ? (card.pictures as PlanCardPicture[]) : null
  const pages = planPages({ ...card, kind: `plan` } as never).map((page) => ({
    title: page.title,
    text: page.text,
    pictures: page.pictures.map((label) => ({ label, attachmentId: pictureFor(pictures, label) })),
    surface: page.surface ? cardSurface(page.surface) : null,
    questionId: page.question?.id ?? null,
  }))
  return { pages, title: typeof card.title === `string` && card.title.trim() ? card.title.trim() : null }
}

/** #NEW-146: the card's elicitation sidecar, when it is a well-formed one. */
function elicitationField(value: unknown): { elicitation?: ElicitationSidecar } {
  if (!value || typeof value !== `object`) return {}
  const v = value as Record<string, unknown>
  if (typeof v.server !== `string` || (v.mode !== `form` && v.mode !== `url`)) return {}
  return {
    elicitation: {
      server: v.server,
      mode: v.mode,
      required: Array.isArray(v.required) ? v.required.filter((r): r is string => typeof r === `string`) : [],
      url: typeof v.url === `string` ? v.url : null,
    },
  }
}

/** EXP-1323: one suggested task: `open` (× · Options · Do it here ·
 *  Start), `started` (the child's card once synced), `here` (sent to the
 *  posting session), `filed` (the issue it became). Dismissed items drop. */
export interface SuggestionRow {
  id: string
  title: string
  text: string
  state: `open` | `started` | `here` | `filed`
  card: SessionCard | null
  issueId: string | null
  identifier: string | null
}

export const SUGGESTIONS_COPY = chatFixture.copy.suggestions

function suggestionsRow(
  message: TreeMessage,
  card: Record<string, unknown>,
  byId: ReadonlyMap<string, TreeSession>,
  titles: ReadonlyMap<string, string>,
  issues: ReadonlyMap<string, TreeIssue>,
  now: string
): SessionChatRow | null {
  if (!Array.isArray(card.items)) return null
  const items: SuggestionRow[] = []
  for (const raw of card.items as Record<string, unknown>[]) {
    if (!raw || typeof raw !== `object` || typeof raw.id !== `string`) continue
    if (raw.dismissed === true) continue
    const sessionId = typeof raw.sessionId === `string` ? raw.sessionId : null
    const issueId = typeof raw.issueId === `string` ? raw.issueId : null
    const target = sessionId ? byId.get(sessionId) : undefined
    const state: SuggestionRow[`state`] = sessionId
      ? `started`
      : raw.here === true
        ? `here`
        : issueId
          ? `filed`
          : `open`
    items.push({
      id: raw.id,
      title: String(raw.title ?? ``),
      text: String(raw.text ?? ``),
      state,
      card: target ? sessionCard(target, titles.get(target.id) ?? ``, now) : null,
      issueId,
      identifier: issueId ? issues.get(issueId)?.identifier ?? null : null,
    })
  }
  if (items.length === 0) return null
  const started = items.filter((item) => item.state === `started`).length
  const count =
    items.length === 1
      ? SUGGESTIONS_COPY.one
      : SUGGESTIONS_COPY.many.replace(`{count}`, String(items.length))
  return {
    type: `suggestions`,
    id: message.id,
    sessionId: message.sessionId,
    header:
      started > 0
        ? `${count} · ${SUGGESTIONS_COPY.started.replace(`{count}`, String(started))}`
        : count,
    startAll: items.filter((item) => item.state === `open`).length > 1,
    items,
  }
}

export interface SessionChatView {
  rootId: string
  title: string
  private: boolean
  focusId: string | null
  tabs: ChatTab[]
  rows: SessionChatRow[]
  composer: { sessionId: string; placeholder: string }
  live: boolean
  /** EXP-1323: the live tail (THE Queue, task-queue.json, + the status line) reads this
   *  session's relay state; null once the root ended. */
  liveSessionId: string | null
  busy: boolean
  needsYou: boolean
  /** NEW-6 (N-1): a chat with ONE session (the root alone, no child yet)
   *  shows that session's raw work as the main thing: its id, and the
   *  strip carries no Conversation tab. Null once a second session exists
   *  (the Conversation tab appears, the chips name the children). */
  mainSessionId: string | null
  /** S-3: who started the viewed session (the focus, else the root): its
   *  parent, else the agent conversation that started the root; `reported`
   *  once the viewed session ended. Null = a person started it. */
  origin: SessionXref | null
}

/** #EXP-1710: the `pr_merge` lines by outcome (merged | conflict | failing | held). */
const MERGE_TRAIN_EVENTS = mergeTrainFixture.copy.events

function eventText(
  card: Record<string, unknown>,
  issues: ReadonlyMap<string, TreeIssue>,
  prs: ReadonlyMap<string, TreePullRequest>,
  sessionName: (id: string) => string | null = () => null,
  body = ``
): string | null {
  const event = String(card.event ?? ``)
  // #EXP-1710: a `pr_merge` line reads by its `mergeOutcome`
  // (merge-train.json copy.events); an unknown outcome keeps the fallback.
  const outcome = event === `pr_merge` && typeof card.mergeOutcome === `string` ? card.mergeOutcome : null
  const template =
    (outcome ? (MERGE_TRAIN_EVENTS as Record<string, string>)[outcome] : undefined) ??
    (CHAT_COPY.events as Record<string, string>)[event]
  if (!template) return null
  const issue = typeof card.issueId === `string` ? issues.get(card.issueId) : undefined
  const pr = typeof card.pullRequestId === `string` ? prs.get(card.pullRequestId) : undefined
  let text = template
  if (text.includes(`{issue}`)) {
    if (!issue) return null
    text = text.replace(`{issue}`, () => issue.identifier)
  }
  if (text.includes(`{pr}`)) {
    if (!pr) return null
    text = text.replace(`{pr}`, () => `#${pr.number}`)
  }
  if (text.includes(`{session}`)) {
    // NEW-1: a bus line about a session of the tree; an unsynced one drops.
    const name = typeof card.sessionId === `string` ? sessionName(card.sessionId) : null
    if (!name) return null
    text = text.replace(`{session}`, () => name)
  }
  if (text.includes(`{body}`)) {
    // #NEW-49: a fired watch reads its own line ('CI on #1130: success.').
    const said = body.trim()
    if (!said) return null
    text = text.replace(`{body}`, () => said)
  }
  if (text.includes(`{name}`)) {
    // NEW-2: a trigger line names its event (an event trigger) and nothing
    // else; a schedule firing has no name and draws no line (its body
    // speaks).
    const name = typeof card.name === `string` && card.name.trim() ? card.name : null
    if (!name) return null
    text = text.replace(`{name}`, () => name)
  }
  return text
}

export interface GuidePullRequestLike {
  id: string
  number: number
  state: string
  createdAt: string
}

/** EXP-1306: the ONE pull request the chat's Guide speaks for (its stack
 *  rail + the bottom Merge capsule): the newest open one, else the newest
 *  merged one (createdAt, ties by the higher number); a closed PR never counts. */
export function guidePullRequest<T extends GuidePullRequestLike>(
  pullRequests: readonly T[]
): T | null {
  const newest = (state: string) =>
    pullRequests
      .filter((pr) => pr.state === state)
      .reduce<T | null>((best, pr) => {
        if (!best) return pr
        const diff = (ms(pr.createdAt) ?? 0) - (ms(best.createdAt) ?? 0)
        return diff > 0 || (diff === 0 && pr.number > best.number) ? pr : best
      }, null)
  return newest(`open`) ?? newest(`merged`)
}

export const REPLIES_COPY = chatFixture.copy.replies

export interface ComposerReplies {
  messageId: string
  items: { id: string; text: string }[]
}

/** EXP-1211: the quick replies above a session's composer = its NEWEST
 *  `replies` card (createdAt, then id) minus the sent items; null = none. */
export function composerReplies(input: {
  sessionId: string
  messages: readonly TreeMessage[]
}): ComposerReplies | null {
  let newest: TreeMessage | null = null
  for (const message of input.messages) {
    if (message.sessionId !== input.sessionId || message.card?.kind !== `replies`) continue
    if (
      !newest ||
      (ms(message.createdAt) ?? 0) > (ms(newest.createdAt) ?? 0) ||
      ((ms(message.createdAt) ?? 0) === (ms(newest.createdAt) ?? 0) && message.id > newest.id)
    ) {
      newest = message
    }
  }
  if (!newest || !Array.isArray(newest.card?.items)) return null
  const items: ComposerReplies[`items`] = []
  for (const raw of newest.card.items as Record<string, unknown>[]) {
    if (!raw || typeof raw !== `object` || typeof raw.id !== `string`) continue
    if (raw.sent === true || typeof raw.text !== `string` || !raw.text.trim()) continue
    items.push({ id: raw.id, text: raw.text })
  }
  return items.length > 0 ? { messageId: newest.id, items } : null
}

/** Depth-first walk of a forest given each node's FOLD parent (null = a
 *  top-level node), children in the given order. */
function foldForest<T>(
  items: readonly T[],
  id: (item: T) => string,
  foldParent: (item: T) => string | null
): { top: T; nested: { item: T; depth: number }[] }[] {
  const children = new Map<string | null, T[]>()
  for (const item of items) {
    const parent = foldParent(item)
    const list = children.get(parent) ?? []
    list.push(item)
    children.set(parent, list)
  }
  const seen = new Set<string>()
  const fold = (top: T) => {
    const nested: { item: T; depth: number }[] = []
    seen.add(id(top))
    const walk = (parentId: string, depth: number) => {
      for (const child of children.get(parentId) ?? []) {
        if (seen.has(id(child))) continue
        seen.add(id(child))
        nested.push({ item: child, depth })
        walk(id(child), depth + 1)
      }
    }
    walk(id(top), 1)
    return { top, nested }
  }
  const out = (children.get(null) ?? []).map(fold)
  // A fold-parent cycle (a ↔ b) reaches no top: its first unreached item
  // (input order) becomes a top-level chip, the rest fold under it.
  for (const item of items) if (!seen.has(id(item))) out.push(fold(item))
  return out
}

/** EXP-1334: a linked issue's fold parent = its nearest LINKED ancestor
 *  (an unlinked parent is skipped; a cycle or none = top-level). */
function issueFoldParent(
  issue: TreeIssue,
  linked: ReadonlySet<string>,
  all: ReadonlyMap<string, TreeIssue>
): string | null {
  const seen = new Set([issue.id])
  let parent = issue.parentId ?? null
  while (parent && !seen.has(parent)) {
    if (linked.has(parent)) return parent
    seen.add(parent)
    parent = all.get(parent)?.parentId ?? null
  }
  return null
}

/**
 * The chat screen (EXP-1334): the header strip (`+` · Conversation · one
 * chip per TOP-LEVEL linked issue, its linked sub-issues folded under it ·
 * one chip per DIRECT child of the dispatcher, every deeper session folded
 * under its top-level ancestor · Guide), the dispatcher's conversation as
 * rows (no card of its own: its messages oldest first, a
 * `session`/`thread_started` card becoming that session's card, a child's
 * open question/plan card surfacing here) and the composer target (the root:
 * a message to an ended chat continues it server-side). `focus` = the
 * session open in place (`focusId`); the chips stay the dispatcher's.
 */
export function buildSessionChat(input: {
  root: TreeSession
  sessions: readonly TreeSession[]
  sessionIssues: readonly TreeSessionIssue[]
  issues: readonly TreeIssue[]
  messages: readonly TreeMessage[]
  pullRequests: readonly TreePullRequest[]
  now: string
}, options: {
  focus?: string | null
  /** #EXP-1380 (web): the sessions' titles when `messages` is only the
   *  newest of the tree (a first prompt may be older); absent = from them. */
  titles?: ReadonlyMap<string, string>
} = {}): SessionChatView {
  const { root, now } = input
  const tree = treeOrder(input.sessions.filter((s) => s.rootId === root.id || s.id === root.id))
  if (!tree.some((s) => s.id === root.id)) tree.unshift(root)
  const byId = new Map(input.sessions.map((s) => [s.id, s]))
  byId.set(root.id, root)
  const titles =
    options.titles ?? sessionTitles([...byId.values()], input.sessionIssues, input.issues, input.messages)
  const issues = treeIssues(tree, input.sessionIssues, input.issues)
  const issueMap = new Map(input.issues.map((issue) => [issue.id, issue]))
  const prMap = new Map(input.pullRequests.map((pr) => [pr.id, pr]))
  // S-3: a link to another session = its name + its agent's mark; an
  // unsynced session (the viewer may not see it) never links.
  const agentOf = (s: TreeSession): string | null => {
    const top = byId.get(s.rootId) ?? s
    return s.agentId ?? top.agentId ?? top.startedByAgentId ?? null
  }
  const xref = (kind: SessionXref[`kind`], id: string | null | undefined): SessionXref | null => {
    const target = id ? byId.get(id) : undefined
    if (!target) return null
    return { kind, sessionId: target.id, name: sessionCard(target, titles.get(target.id) ?? ``, now).name, agentId: agentOf(target) }
  }
  const own = input.messages
    .filter((m) => m.sessionId === root.id)
    .sort(
      (a, b) =>
        (ms(a.createdAt) ?? 0) - (ms(b.createdAt) ?? 0) ||
        (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
    )
  const title = titles.get(root.id)!
  const focus = options.focus ? tree.find((s) => s.id === options.focus) ?? null : null
  // EXP-1334: the conversation IS the dispatcher (no chip of its own); the
  // chips = its DIRECT children, every deeper session folded under its
  // top-level ancestor (the chip's dropdown).
  const nameOf = (s: TreeSession) => sessionCard(s, titles.get(s.id) ?? ``, now).name
  const treeIds = new Set(tree.map((s) => s.id))
  // S-3: only the VISIBLE sessions get chips (`visibleTree`), the focused
  // one always; the rest stay reachable through their cards.
  const shown = visibleTree(tree.filter((s) => s.id !== root.id), now)
  const sessionTabs: ChatTab[] = foldForest(
    tree.filter((s) => s.id !== root.id && (shown.has(s.id) || s.id === focus?.id)),
    (s) => s.id,
    (s) => (s.parentId === root.id || !s.parentId || !treeIds.has(s.parentId) ? null : s.parentId)
  ).map(({ top, nested }) => ({
    kind: `session` as const,
    sessionId: top.id,
    name: nameOf(top),
    markState: sessionTabMarkState(top),
    nested: nested.map(({ item, depth }) => ({
      sessionId: item.id,
      name: nameOf(item),
      markState: sessionTabMarkState(item),
      depth,
    })),
  }))
  const linkedIds = new Set(issues.map((issue) => issue.id))
  const issueTabs: ChatTab[] = foldForest(
    issues,
    (issue) => issue.id,
    (issue) => issueFoldParent(issue, linkedIds, issueMap)
  ).map(({ top, nested }) => ({
    kind: `issue` as const,
    issueId: top.id,
    identifier: top.identifier,
    nested: nested.map(({ item, depth }) => ({
      issueId: item.id,
      identifier: item.identifier,
      depth,
    })),
  }))

  // EXP-1334: no root card; a CHILD's own question / plan card surfaces in
  // the Conversation (answered here, straight back to that child).
  const asks = input.messages.filter(
    (m) =>
      m.sessionId !== root.id &&
      treeIds.has(m.sessionId) &&
      (m.card?.kind === `question` || m.card?.kind === `plan`)
  )
  const conversation = [...own, ...asks].sort(
    (a, b) =>
      (ms(a.createdAt) ?? 0) - (ms(b.createdAt) ?? 0) ||
      (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
  )
  // #EXP-1943 (session-card.json `call`): a call's reports fold into its
  // ONE card as the caption (the newest summary); they draw no row.
  const callOf = (card: Record<string, unknown> | null): TreeSession | null => {
    const target = card && typeof card.sessionId === `string` ? byId.get(card.sessionId) : undefined
    return target && isCallSession(target) ? target : null
  }
  const callSummaries = new Map<string, string>()
  for (const message of conversation) {
    if (message.card?.kind !== `report`) continue
    const call = callOf(message.card)
    if (!call) continue
    const summary =
      typeof message.card.summary === `string` && message.card.summary.trim()
        ? message.card.summary
        : message.locked
          ? ``
          : message.body
    if (summary.trim()) callSummaries.set(call.id, summary)
  }
  const rows: SessionChatRow[] = []
  const messagesById = new Map(input.messages.map((m) => [m.id, m]))
  const escalated = new Set<string>()
  const fires = new Set<string>()
  for (const message of conversation) {
    const card = message.card
    if (message.locked) {
      // #EXP-1943: a call's locked report is folded into its card too.
      if ((card?.kind === `report` || card?.kind === `event`) && callOf(card)) continue
      const author =
        message.authorKind === `user` || message.authorKind === `agent` ? message.authorKind : `system`
      rows.push({ type: `locked`, id: message.id, reason: message.locked, author })
      continue
    }
    if (!card) {
      const author =
        message.authorKind === `user` || message.authorKind === `agent`
          ? message.authorKind
          : `system`
      const body = messageRowBody(message.body, message.attachmentIds)
      // #FEED-256 (transcript-grouping.json `blank`): a blank body (a lone U+200B) draws nothing.
      if (isBlankText(body) && !showsFiles(message)) continue
      const divider = author === `user` ? commandDivider(message.body) : null
      if (divider) {
        rows.push({ type: `divider`, id: message.id, kind: divider, at: message.createdAt })
        continue
      }
      rows.push({
        type: `message`,
        id: message.id,
        author,
        authorId: message.authorId,
        body,
        ...filesFields(message),
        queued: author === `user` && message.consumedAt === null,
        authorSessionId: message.authorSessionId ?? null,
        xref:
          message.authorSessionId && message.authorSessionId !== root.id
            ? xref(`message`, message.authorSessionId)
            : null,
      })
      continue
    }
    switch (card.kind) {
      case `session`:
      case `thread_started`: {
        const target = typeof card.sessionId === `string` ? byId.get(card.sessionId) : undefined
        if (!target) break
        rows.push({
          type: `session`,
          id: message.id,
          card: isCallSession(target)
            ? callCard(target, callSummaries.get(target.id) ?? null, now)
            : sessionCard(target, titles.get(target.id) ?? ``, now),
        })
        break
      }
      case `question`:
      case `plan`:
        rows.push(askRow(message, card))
        break
      case `surface`: {
        const surface = cardSurface(card.surface)
        if (!surface) break
        rows.push({
          type: `surface`,
          id: message.id,
          sessionId: message.sessionId,
          title: typeof card.title === `string` && card.title.trim() ? card.title.trim() : null,
          surface,
          ...refusedField(message),
        })
        break
      }
      case `action`: {
        // #EXP-2067 (chat-express.json ACTIONS): the author's bubble with
        // the body, else THE inline marker (`actionMarker`).
        if (typeof card.name !== `string`) break
        const author = message.authorKind === `user` || message.authorKind === `agent` ? message.authorKind : `system`
        rows.push({
          type: `message`,
          id: message.id,
          author,
          authorId: message.authorId,
          body: isBlankText(message.body) ? `` : message.body,
          ...filesFields(message),
          queued: author === `user` && message.consumedAt === null,
          authorSessionId: message.authorSessionId ?? null,
          xref: null,
          action: { name: card.name },
        })
        break
      }
      case `subagent`:
        rows.push({
          type: `subagent`,
          id: message.id,
          title: String(card.title ?? ``),
          status: String(card.status ?? ``),
        })
        break
      case `picture`:
        if (typeof card.attachmentId !== `string`) {
          // #EXP-2969: a sealed picture card whose file cannot be opened.
          if (!message.filesRefused) break
          rows.push({
            type: `message`,
            id: message.id,
            author: message.authorKind === `user` || message.authorKind === `agent` ? message.authorKind : `system`,
            authorId: message.authorId,
            body: typeof card.caption === `string` ? card.caption : ``,
            filesRefused: true,
            queued: false,
            authorSessionId: message.authorSessionId ?? null,
            xref: null,
          })
          break
        }
        rows.push({
          type: `picture`,
          id: message.id,
          attachmentId: card.attachmentId,
          width: typeof card.width === `number` ? card.width : null,
          height: typeof card.height === `number` ? card.height : null,
          caption: typeof card.caption === `string` ? card.caption : null,
        })
        break
      case `report`: {
        const target = typeof card.sessionId === `string` ? byId.get(card.sessionId) : undefined
        if (!target || isCallSession(target)) break
        rows.push({
          type: `report`,
          id: message.id,
          sessionId: target.id,
          text: CHAT_COPY.report.replace(
            `{session}`,
            sessionCard(target, titles.get(target.id) ?? ``, now).name
          ),
          summary: typeof card.summary === `string` ? card.summary : message.body,
          xref: xref(`report`, target.id)!,
          ...filesFields(message),
        })
        break
      }
      case `suggestions`: {
        const row = suggestionsRow(message, card, byId, titles, issueMap, now)
        if (row) rows.push(row)
        break
      }
      case `event`: {
        // #EXP-1943: a line about a call session draws nothing (its card speaks).
        if (callOf(card)) break
        // #EXP-1772: a firing draws nothing of its own; one the agent
        // answered is THE marker above that reply (`fires`, below).
        if (card.event === `trigger_fired`) {
          const named = typeof card.name === `string` && card.name.trim() !== ``
          const text = named ? eventText(card, issueMap, prMap) : CHAT_COPY.events.trigger_schedule
          if (!text) break
          fires.add(message.id)
          rows.push({ type: `event`, id: message.id, event: `trigger_fired`, text, sessionId: null })
          break
        }
        const text = eventText(
          card,
          issueMap,
          prMap,
          (id) => {
            const target = byId.get(id)
            return target ? sessionCard(target, titles.get(target.id) ?? ``, now).name : null
          },
          message.body
        )
        if (!text) break
        const about = typeof card.sessionId === `string` && byId.has(card.sessionId) ? card.sessionId : null
        rows.push({ type: `event`, id: message.id, event: String(card.event), text, sessionId: about })
        break
      }
      // NEW-1: a child's ask mirrored into its parent (`ask`): the child's
      // own card already surfaces in the Conversation (`asks`), so the
      // mirror draws nothing here. #EXP-1399: a mirror from ANOTHER tree
      // (an agent's conversation watching a chat, `escalate`) = the
      // origin's session card + THE origin card, read from its message.
      case `ask`: {
        const target = typeof card.sessionId === `string` ? byId.get(card.sessionId) : undefined
        const origin = typeof card.messageId === `string` ? messagesById.get(card.messageId) : undefined
        if (!target || treeIds.has(target.id) || !origin || origin.sessionId !== target.id) break
        // #EXP-1399 review: only the origin session's own mirror draws it.
        if (message.authorSessionId !== target.id) break
        if (origin.card?.kind !== `question` && origin.card?.kind !== `plan`) break
        if (escalated.has(origin.id)) break
        escalated.add(origin.id)
        rows.push({ type: `session`, id: message.id, card: sessionCard(target, titles.get(target.id) ?? ``, now) })
        rows.push(askRow(origin, origin.card))
        break
      }
      default:
        break
    }
  }

  // #EXP-1772: a firing stays only right above the chat's own agent reply.
  if (fires.size > 0) {
    const kept = rows.filter((row, index) => {
      if (!fires.has(row.id)) return true
      const next = rows[index + 1]
      return next?.type === `message` && next.author === `agent` && next.xref === null
    })
    rows.length = 0
    rows.push(...kept)
  }

  const live = tree.filter((s) => s.status !== `ended`)
  // NEW-6 (N-1): the root alone = the chat IS that session: the
  // Conversation tab opens its raw work in place (`mainSessionId`); a
  // second session turns the tab into the dispatcher's conversation and
  // brings the chips. NEW-46: the tab itself is ALWAYS in the strip.
  const single = tree.every((s) => s.id === root.id)
  const viewed = focus ?? root
  const starter =
    viewed.parentId ??
    (viewed.id === root.id && root.startedByAgentId
      ? [...byId.values()].find(
          (s) => s.agentId === root.startedByAgentId && s.id === s.rootId && s.userId === root.userId
        )?.id
      : null)
  const origin = xref(viewed.status === `ended` ? `reported` : `started`, starter)
  return {
    rootId: root.id,
    title,
    private: !root.shared,
    focusId: focus?.id ?? null,
    // EXP-1686 (chats.json AGENT CHAT): an agent's chat is the conversation only.
    tabs:
      chatMode(root) === `bubbles`
        ? [{ kind: `conversation` as const }]
        : [{ kind: `add` }, { kind: `conversation` as const }, ...issueTabs, ...sessionTabs],
    rows,
    composer: { sessionId: root.id, placeholder: CHAT_COPY.placeholder },
    live: live.length > 0,
    liveSessionId: root.status === `ended` ? null : root.id,
    busy: live.some((s) => s.busy),
    needsYou: live.some(sessionAsks),
    mainSessionId: single ? root.id : null,
    origin,
  }
}

export interface ChatsListRow {
  sessionId: string
  teamId: string
  /** EXP-1323: 0 = the chat (opens the chat), >0 = a nested child
   *  (opens that session); `parentId` null on a root. */
  depth: number
  parentId: string | null
  rootId: string
  title: string
  /** EXP-1318: the ROOT's device (the row's trailing device icon);
   *  `partitionChats` always sets it, hand-built rows may omit it (= null). */
  deviceId?: string | null
  busy: boolean
  needsYou: boolean
  /** EXP-1323: bold title (the root's newest agent message is newer than
   *  the viewer's read of the root). */
  unread: boolean
  activityAt: string
  /** #FEED-263: `treeWall` (set only when nothing asks and a wall holds;
   *  absent = none). */
  wall?: TreeWall
}

/** #FEED-263: the wall a chat row names: its kind and the walled session's
 *  device (the row word's `{device}`). */
export interface TreeWall {
  sessionId: string
  kind: string
  deviceId: string | null
}

/** EXP-1312: a chat row's lead outside the Chats tab (home Running band,
 *  rail Running rows, work tabs) ×4: needs you beats working, else the bare
 *  mark (`chat-list.json` `markCases`). */
export function chatRowMarkState(row: {
  needsYou: boolean
  busy: boolean
}): `needs_you` | `working` | `waiting` {
  if (row.needsYou) return `needs_you`
  if (row.busy) return `working`
  return `waiting`
}

/** NEW-41 ×4: the PR glyph a chat row leads with once chatRowMarkState
 *  is `waiting`, off the ROOT's PR states (never the word, so a stacked open
 *  PR still leads emerald): any open → `open`, else any merged → `merged`,
 *  else none (`chat-list.json` `leadCases`). */
export function chatRowLeadPr(prStates: readonly string[]): `open` | `merged` | null {
  if (prStates.includes(`open`)) return `open`
  if (prStates.includes(`merged`)) return `merged`
  return null
}

export interface ChatsListGroup {
  key: `needs_you` | `running` | `recent`
  title: string
  rows: ChatsListRow[]
}

/** S-3: a tree's display state = the session's four (`SessionState`). */
export type TreeState = SessionState

/**
 * NEW-1 / S-3: a tree's derived state. `needs_you` = a live session waits on
 * a person (`needsInput`, a usage wall or a watchdog flag included);
 * `working` = any live session queued or busy; `done` = every session ended,
 * or every PR of the chat merged (none = never done this way); else
 * `idle`. `now` is kept for the signature (no stale state any more).
 */
export function treeState(
  tree: readonly TreeSession[],
  pullRequests: readonly Pick<TreePullRequest, `id` | `state`>[],
  _now: string
): TreeState {
  const live = tree.filter((s) => s.status !== `ended`)
  if (live.some(sessionAsks)) return `needs_you`
  if (live.some((s) => s.status === `queued` || s.busy)) return `working`
  if (live.length === 0) return `done`
  if (pullRequests.length > 0 && pullRequests.every((pr) => pr.state === `merged`)) return `done`
  return `idle`
}

/**
 * The Chats page/rail list: roots of kind `thread` in scope (`teamId` =
 * the ACTIVE team; null = every team, phones band rows per team), grouped
 * Needs you (a live session of the tree waits on a person) · Running (any
 * session queued or running) · Recent (the rest), each by the tree's newest
 * `updatedAt` desc. Empty groups are omitted.
 */
export function partitionChats(input: {
  sessions: readonly TreeSession[]
  sessionIssues: readonly TreeSessionIssue[]
  issues: readonly TreeIssue[]
  messages: readonly TreeMessage[]
  teamId: string | null
  /** EXP-1323: the viewer's `session_reads` (absent = none read). */
  reads?: readonly TreeSessionRead[]
  /** NEW-1: the clock for Recent's window (absent = no window: every
   *  recent tree, up to `recent.max`). */
  now?: string | null
}): ChatsListGroup[] {
  const readAt = new Map((input.reads ?? []).map((read) => [read.sessionId, ms(read.readAt) ?? 0]))
  // Exactly chats.json `unreadCount` > 0: the Chats badge never counts a row
  // that shows none.
  const newestAgent = new Map<string, number>()
  for (const message of input.messages) {
    if (message.authorKind !== `agent` || message.card?.kind === `event`) continue
    const at = ms(message.createdAt) ?? 0
    newestAgent.set(message.sessionId, Math.max(newestAgent.get(message.sessionId) ?? 0, at))
  }
  const unreadAt = (newest: number | undefined, sessionId: string) =>
    newest !== undefined && newest > (readAt.get(sessionId) ?? -1)
  const roots = input.sessions.filter(
    (s) =>
      s.parentId === null &&
      // NEW-2: an agent's conversation (a root with `agentId`) is no chat;
      // VAPP-110: neither is an app's editor session (`appId`).
      !s.agentId &&
      !s.appId &&
      (input.teamId === null || s.teamId === input.teamId)
  )
  const byRoot = new Map<string, TreeSession[]>()
  for (const session of input.sessions) {
    const list = byRoot.get(session.rootId) ?? []
    list.push(session)
    byRoot.set(session.rootId, list)
  }
  const buckets: Record<ChatsListGroup[`key`], ChatsListRow[]> = {
    needs_you: [],
    running: [],
    recent: [],
  }
  // #PERF-26: titles from one index, activity parsed once per row.
  const titles = titleIndex(input.sessionIssues, input.issues, input.messages)
  const activityMs = new Map<string, number>()
  for (const root of roots) {
    const tree = byRoot.get(root.id) ?? [root]
    const live = tree.filter((s) => s.status !== `ended`)
    const needsYou = live.some(sessionAsks)
    const running = live.some((s) => s.status === `queued` || s.busy)
    const wall = treeWall(tree)
    let activity = root.updatedAt
    let activityAt = ms(activity) ?? 0
    for (const s of tree) {
      const at = ms(s.updatedAt) ?? 0
      if (at > activityAt) {
        activity = s.updatedAt
        activityAt = at
      }
    }
    const title = titles.title(root)
    const row: ChatsListRow = {
      sessionId: root.id,
      teamId: root.teamId,
      depth: 0,
      parentId: null,
      rootId: root.id,
      title,
      deviceId: root.deviceId ?? null,
      busy: live.some((s) => s.busy),
      needsYou,
      unread: unreadAt(newestAgent.get(root.id), root.id),
      activityAt: activity,
      ...(wall ? { wall } : {}),
    }
    // #EXP-1461 (owner 2026-10-30: 'we don't wanna see all the nested
    // child sessions, only the root ones'): a row is a ROOT, never a child;
    // the tree's state (needs you, working, unread) rolls up into it.
    buckets[needsYou ? `needs_you` : running ? `running` : `recent`].push(row)
    activityMs.set(root.id, activityAt)
  }
  const sorted = (rows: ChatsListRow[]) =>
    rows.sort(
      (a, b) =>
        activityMs.get(b.sessionId)! - activityMs.get(a.sessionId)! || (a.sessionId < b.sessionId ? -1 : 1)
    )
  // NEW-1: Recent = every tree active in the last `recent.hours`, filled
  // up to the last `recent.max` by activity. Ended trees stay openable.
  const recentRules = listFixture.recent
  const at = ms(input.now ?? null)
  const recent = sorted(buckets.recent).filter(
    (row, index) =>
      index < recentRules.max ||
      (at !== null && at - activityMs.get(row.sessionId)! <= recentRules.hours * 60 * 60 * 1000)
  )
  return (Object.keys(buckets) as ChatsListGroup[`key`][])
    .map((key) => ({
      key,
      title: CHATS_LIST_COPY.groups[key],
      rows: key === `recent` ? recent : sorted(buckets[key]),
    }))
    .filter((group) => group.rows.length > 0)
}

/** EXP-1323: the Chats nav dot = any chat row is unread. */
export function chatsListUnread(groups: readonly ChatsListGroup[]): boolean {
  return groups.some((group) => group.rows.some((row) => row.depth === 0 && row.unread))
}

export interface AgentRow {
  agentId: string
  teamId: string
  name: string
  icon: string
  color: string
  busy: boolean
  needsYou: boolean
  /** S-3: the viewer's own Assistant (agents.role assistant): the brand
   *  mark instead of icon/color, always first. */
  assistant: boolean
  /** #EXP-1990 (agent-settings.json `groupChat`): a team agent's group chat
   *  root; absent while it has none. */
  groupChatId?: string
}

/** NEW-2: an `agents` definition row as the list needs it. */
export interface AgentLike {
  id: string
  teamId: string
  name: string
  icon: string | null
  color: string | null
  sortOrder: number
  /** S-3: contract `agentRole` (absent = `agent`). */
  role?: string | null
  /** S-3: who owns it (an Assistant shows to its owner only). */
  ownerId?: string | null
  /** #EXP-1990: `agents.group_chat_id`. */
  groupChatId?: string | null
}

/**
 * The rail's Agents section (above Boards): one row per `agents` definition
 * of the team (NEW-2), icon + color like boards, by `sortOrder` then name
 * then id. The spinner / needs-you dot read the agent's chat for the viewer
 * (`agentChatOf`, #EXP-1990: a team agent's group chat, else the root with
 * `agentId` and `userId == me`); a member without one sees a quiet row.
 */
export function listAgents(
  agents: readonly AgentLike[],
  sessions: readonly TreeSession[],
  teamId: string | null,
  me: string | null
): AgentRow[] {
  const assistant = (a: AgentLike) => a.role === `assistant`
  return agents
    .filter((a) => teamId === null || a.teamId === teamId)
    // S-3: another member's Assistant is never listed (agent-settings.json
    // `assistant.visibleCases`); the viewer's own comes first.
    .filter((a) => !assistant(a) || a.ownerId === me)
    .slice()
    .sort(
      (a, b) =>
        Number(!assistant(a)) - Number(!assistant(b)) ||
        a.sortOrder - b.sortOrder ||
        a.name.localeCompare(b.name) ||
        (a.id < b.id ? -1 : 1)
    )
    .map((a) => {
      const conversation = agentChatOf({ agent: { agentId: a.id, groupChatId: a.groupChatId }, sessions, me })
      return {
        agentId: a.id,
        teamId: a.teamId,
        name: a.name,
        icon: a.icon ?? listFixture.agentDefaults.icon,
        color: a.color ?? listFixture.agentDefaults.color,
        busy: conversation?.busy === true && conversation.status !== `ended`,
        needsYou: conversation != null && sessionAsks(conversation),
        assistant: assistant(a),
        ...(a.groupChatId ? { groupChatId: a.groupChatId } : {}),
      }
    })
}

/** EXP-1309/1318: the ONE quiet trailing word of a chat row ×4. Keys;
 *  `CHAT_ROW_WORDS` = the copy (EXP-1339: `merged` has none, it only
 *  turns the lead violet). */
export type ChatRowWord = `stack` | `readyToMerge` | `merged` | `question` | `wall` | `waiting`

export const CHAT_ROW_WORDS: Partial<Record<ChatRowWord | `needsInput`, string>> =
  listFixture.copy.words

export interface StackPr {
  id: string
  state: string
  basePullRequestId: string | null
}

/** An open PR of the chat sits in an open stack: based on another open
 *  PR, or another open PR is based on it. `teamPrs` = the team's PRs (a
 *  stack edge may cross chats). */
export function chatInStack(
  pullRequests: readonly StackPr[],
  teamPrs: readonly StackPr[] = pullRequests
): boolean {
  const openIds = new Set(teamPrs.filter((pr) => pr.state === `open`).map((pr) => pr.id))
  return pullRequests
    .filter((pr) => pr.state === `open`)
    .some(
      (pr) =>
        (pr.basePullRequestId !== null && openIds.has(pr.basePullRequestId)) ||
        teamPrs.some((other) => other.state === `open` && other.basePullRequestId === pr.id)
    )
}

/** Word order: an open PR in a stack → `stack`; an open PR while nothing
 *  works → `readyToMerge` (working = no word); no open PR but a merged one
 *  → `merged`; else waiting on a person → `question`; else (#FEED-263) a
 *  wall → `wall`; else (#NEW-49) waiting on something while the row
 *  is not busy → `waiting`; else none. */
export function chatRowWord(input: {
  pullRequests: readonly { state: string }[]
  busy: boolean
  needsYou: boolean
  inStack: boolean
  /** #FEED-263: the row's `wall` holds (absent = false). */
  wall?: boolean
  /** #NEW-49: the root's `sessionWaiting` while it is idle (absent = null). */
  waiting?: string | null
}): ChatRowWord | null {
  if (input.pullRequests.some((pr) => pr.state === `open`)) {
    if (input.inStack) return `stack`
    return input.busy ? null : `readyToMerge`
  }
  if (input.pullRequests.some((pr) => pr.state === `merged`)) return `merged`
  if (input.needsYou) return `question`
  if (input.wall) return `wall`
  // #EXP-2556: a working row (any session of its tree) never waits.
  if (input.waiting && !input.busy) return `waiting`
  return null
}

/** #NEW-49: a row word's text (`copy.words`; `waiting` names what it
 *  waits on; #FEED-263 `wall` = `chatWallText(wall)`); null = the word
 *  draws no text (`merged`) or none. */
export function chatRowWordText(
  word: ChatRowWord | null,
  waiting: string | null = null,
  wall: { kind: string; device: string | null } | null = null
): string | null {
  if (!word) return null
  if (word === `wall`) return wall ? chatWallText(wall.kind, wall.device) : null
  const text = (CHAT_ROW_WORDS as Record<string, string | undefined>)[word] ?? null
  if (word === `waiting`) return waiting && text ? text.replace(`{labels}`, () => waiting) : null
  return text
}

/** #FEED-263 (`wallTextCases`): a wall's words (`copy.walls[kind]`,
 *  `{device}` = the device's name, else `copy.wallDevice`); null = no wall. */
export function chatWallText(kind: string, device: string | null = null): string | null {
  const text = CHAT_WALLS[kind]
  if (!text) return null
  return text.replace(`{device}`, () => (device && device.trim()) || listFixture.copy.wallDevice)
}

/** #FEED-263 (`wallCases`): the wall a tree's row names: null while any
 *  live session ASKS (`sessionAsks`: needs input wins), else the first
 *  walled session (`sessionWall`) in tree order (the root first, then
 *  creation order), else null. */
export function treeWall(
  tree: readonly Pick<TreeSession, `id` | `parentId` | `deviceId` | `status` | `needsInput` | `blocked` | `createdAt`>[]
): TreeWall | null {
  if (tree.some(sessionAsks)) return null
  const ordered = [...tree].sort(
    (a, b) =>
      Number(a.parentId !== null) - Number(b.parentId !== null) ||
      (ms(a.createdAt) ?? 0) - (ms(b.createdAt) ?? 0) ||
      (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
  )
  for (const session of ordered) {
    const kind = sessionWall(session)
    if (kind) return { sessionId: session.id, kind, deviceId: session.deviceId ?? null }
  }
  return null
}

/** The rail's Active band ×web+IDE (`copy.rail`): every Needs you row, every
 *  Running row, then the Recent rows whose word still asks for a merge
 *  (`readyToMerge` or `stack`) or (#FEED-263) names a wall, in group order. */
export function railChats(
  groups: readonly ChatsListGroup[],
  wordOf: (row: ChatsListRow) => ChatRowWord | null
): ChatsListRow[] {
  return groups.flatMap((group) =>
    group.key === `recent`
      ? group.rows.filter((row) => {
          const word = wordOf(row)
          return word === `readyToMerge` || word === `stack` || word === `wall`
        })
      : group.rows
  )
}

// ── EXP-1334: the chat strip never scrolls ─────────────────────────────────

/**
 * Which chips get drawn, in order; the rest collapse into one "+N". A port
 * of the desktop's `partition_tabs` (EXP-288/326/343), same vectors: chips
 * pack in order until the next would not fit; the overflow chip's width is
 * reserved only once something overflows; the ACTIVE chip's width is
 * committed first so it is always visible; one chip always survives.
 */
export function partitionTabs(
  widths: readonly number[],
  available: number,
  gap: number,
  overflowW: number,
  activeIndex: number | null
): number[] {
  const count = widths.length
  const room = Math.max(available, 0)
  const total = widths.reduce((sum, width) => sum + width, 0) + gap * Math.max(count - 1, 0)
  if (total <= room) return widths.map((_, index) => index)

  const budget = Math.max(room - overflowW - gap, 0)
  const visible: number[] = []
  let used = activeIndex === null ? 0 : widths[activeIndex]
  let chips = activeIndex === null ? 0 : 1
  for (let index = 0; index < count; index++) {
    if (index === activeIndex) {
      visible.push(index)
      continue
    }
    const next = used + widths[index] + (chips > 0 ? gap : 0)
    if (next > budget && chips > 0) break
    visible.push(index)
    used = next
    chips += 1
  }
  if (activeIndex !== null && !visible.includes(activeIndex)) visible.push(activeIndex)
  if (visible.length === 0 && count > 0) visible.push(0)
  return visible
}

/** EXP-1686 (chats.json `agentChat`): the line under an agent's name on a
 *  phone header (`modelLabel` = the model's display name). */
export function agentChatSubtitle(modelLabel: string | null | undefined): string {
  const { subtitle, subtitleModelSeparator } = chats.agentChat
  return modelLabel ? `${subtitle}${subtitleModelSeparator}${modelLabel}` : subtitle
}

/** S-3 (session-chat.json `chatModeCases`): THE chat screen's mode: an
 *  agent conversation paints chat bubbles, a chat its transcript. */
export type ChatMode = `bubbles` | `transcript`
export function chatMode(root: { agentId?: string | null }): ChatMode {
  return root.agentId ? `bubbles` : `transcript`
}

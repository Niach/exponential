// #EXP-1736: ONE transcript ×4, every chat a group chat. Who sent each row,
// which rows share an avatar, the gaps between them.
// fixtures/transcript-grouping.json holds the rules + cases; mirrors: desktop
// `domain::transcript_grouping`, iOS ExpCore `TranscriptGrouping.swift`,
// Android `domain/TranscriptGrouping.kt`.

import contract from "../contract.json" with { type: "json" }
import fixture from "../fixtures-runtime/transcript-grouping.json" with { type: "json" }

export const TRANSCRIPT_LAYOUT = fixture.layout
export const TRANSCRIPT_COPY = fixture.copy

export type TranscriptItemKind = `message` | `trace` | `full`

export interface TranscriptItem {
  id: string
  kind: TranscriptItemKind
  /** `message` only: `user` | `agent` | `system`. */
  authorKind?: string | null
  authorId?: string | null
  authorSessionId?: string | null
}

export interface TranscriptChat {
  /** The session whose conversation this is. */
  sessionId: string
  title: string
  agentId: string | null
  /** The session that started it (session-chat.json `origin`, from the
   *  synced rows), else null. */
  originSessionId: string | null
  /** The items begin at the conversation's first message (absent = true). */
  fromStart?: boolean
}

export interface TranscriptInput {
  viewerId: string | null
  chat: TranscriptChat
  members: readonly { id: string; name: string }[]
  agents: readonly { id: string; name: string }[]
  sessions: readonly { id: string; title: string; agentId: string | null }[]
  items: readonly TranscriptItem[]
}

export interface TranscriptSender {
  kind: `member` | `agent` | `session`
  id: string
  name: string
  /** A cross-session sender: the session a press opens. */
  link: string | null
}

export interface TranscriptRowLayout {
  id: string
  side: `own` | `other` | `full`
  sender: TranscriptSender | null
  avatar: boolean
  name: boolean
  /** #EXP-1876: the group's first bubble wears THE tail (MessageBubble `tail`
   *  start for others, end for own), at its top corner beside the avatar. */
  tail: boolean
  gap: number
}

export function transcriptLayout(input: TranscriptInput): TranscriptRowLayout[] {
  const { chat } = input
  const sessions = new Map(input.sessions.map((s) => [s.id, s]))
  const members = new Map(input.members.map((m) => [m.id, m.name]))
  const agents = new Map(input.agents.map((a) => [a.id, a.name]))
  const fromSession = (id: string | null | undefined): TranscriptSender | null => {
    const session = id && id !== chat.sessionId ? sessions.get(id) : undefined
    if (!session) return null
    return session.agentId
      ? { kind: `agent`, id: session.agentId, name: session.title, link: session.id }
      : { kind: `session`, id: session.id, name: session.title, link: session.id }
  }
  const ownAgent: TranscriptSender = chat.agentId
    ? { kind: `agent`, id: chat.agentId, name: agents.get(chat.agentId) ?? chat.title, link: null }
    : { kind: `session`, id: chat.sessionId, name: chat.title, link: null }
  let originPending = Boolean(chat.originSessionId) && chat.fromStart !== false

  const out: TranscriptRowLayout[] = []
  let prevKey: string | null = null
  let groupNamed = false
  let groupTailed = false
  for (const item of input.items) {
    let side: TranscriptRowLayout[`side`]
    let sender: TranscriptSender | null = null
    if (item.kind === `full` || (item.kind === `message` && item.authorKind === `system`)) {
      side = `full`
    } else if (item.kind === `trace`) {
      side = `other`
      sender = ownAgent
    } else {
      const own = item.authorKind === `user` && Boolean(input.viewerId) && item.authorId === input.viewerId
      const cross = fromSession(item.authorSessionId)
      // The origin: the conversation's first INPUT (a person's row or a
      // known session's), unless it names its own sender; the agent's own
      // output never takes it.
      const isInput = item.authorKind === `user` || cross !== null
      const origin = originPending && isInput && !cross ? fromSession(chat.originSessionId) : null
      if (isInput) originPending = false
      if (cross) {
        side = `other`
        sender = cross
      } else if (origin) {
        side = `other`
        sender = origin
      } else if (own) {
        side = `own`
      } else {
        side = `other`
        if (item.authorKind === `user`) {
          const id = item.authorId ?? ``
          sender = { kind: `member`, id, name: members.get(id) ?? TRANSCRIPT_COPY.formerMember, link: null }
        } else sender = ownAgent
      }
    }
    const key = side === `full` ? null : side === `own` ? `own` : `${sender!.kind}:${sender!.id}:${sender!.link ?? ``}`
    const sameGroup = key !== null && key === prevKey
    if (!sameGroup) {
      groupNamed = false
      groupTailed = false
    }
    const name = side === `other` && item.kind === `message` && !groupNamed
    if (name) groupNamed = true
    const tail = side !== `full` && item.kind === `message` && !groupTailed
    if (tail) groupTailed = true
    out.push({
      id: item.id,
      side,
      sender,
      // #FEED-239: the viewer's own group wears THEIR avatar on the right.
      avatar: side !== `full` && !sameGroup,
      name,
      tail,
      gap: out.length === 0 ? 0 : sameGroup ? TRANSCRIPT_LAYOUT.gapInGroup : TRANSCRIPT_LAYOUT.gapBetween,
    })
    prevKey = key
  }
  return out
}

export interface CrossSessionInput {
  kind: `report` | `message`
  name: string
  sessionId: string
  body: string
}

const INPUT_PATTERN = /^(Report|Message) from (.+?) \(session ([^,)\s]+)(, ended)?\): ([\s\S]*)$/

/** A session input as the device words it (`coding::pickup::input_text`). */
export function crossSessionInput(text: string): CrossSessionInput | null {
  const match = INPUT_PATTERN.exec(text)
  if (!match) return null
  return {
    kind: match[1] === `Report` ? `report` : `message`,
    name: match[2]!,
    sessionId: match[3]!,
    body: match[5]!,
  }
}

// #EXP-1772: only real messages are bubbles. A system input (a schedule or
// event firing, a PR or session status line) is THE inline marker, drawn
// only above the agent's reply to it.

export type FeedMarkerKey = keyof typeof fixture.copy.markers

export type FeedInput =
  | { kind: `marker`; key: FeedMarkerKey; label: string }
  | { kind: `relay`; name: string; sessionId: string; body: string; report: boolean }
  /** #EXP-1990: a member's message in a team agent's group chat. */
  | { kind: `member`; name: string; userId: string; body: string }

const MEMBER_PATTERN = /^Message from (.+?) \(member ([^,)\s]+)\): ([\s\S]*)$/

/** #EXP-1990 (`memberInputCases`): a person's message as the device words
 *  it in a team agent's group chat (`coding::pickup::input_text`), so the
 *  agent and the transcript know who wrote it. */
export function memberInput(name: string, userId: string, body: string): string {
  return `Message from ${name} (member ${userId}): ${body}`
}

/** #FEED-312 (`memberCommandCases`): the body is one of the composer's builtin
 *  commands, which the device acts on: never worded as a member's line. */
export function isSteerCommand(body: string): boolean {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(body.trim())
  const command = match && contract.steerCommands.commands.find((entry) => entry.name === match[1])
  return !!command && (!match[2] || command.argHint !== ``)
}

const MARKERS = fixture.copy.markers as Record<string, string>
const TAG_PATTERN = /^\[([a-z_]+)\] /
const SCHEDULE_PATTERN = /^Schedule `[^`\n]+`[^\n]* fired/
const EVENT_PATTERN = /^Event `[^`\n]+` \(from /

function marker(key: FeedMarkerKey): FeedInput {
  return { kind: `marker`, key, label: MARKERS[key]! }
}

/** #EXP-3020 (`spokenInputCases`): a message spoken on an ARC without the
 *  skill the device adds for the agent; any other text as it is. */
export function spokenWords(text: string): string {
  const at = text.indexOf(fixture.spoken.lead)
  return at < 0 ? text : text.slice(0, at)
}

/** A feed input: the device's tagged system line = a marker, another
 *  session's input = a relay, a member's line in a group chat = a member
 *  (#EXP-1990), else null (a person's prompt). */
export function feedInput(text: string): FeedInput | null {
  const tag = TAG_PATTERN.exec(text)
  if (tag && Object.hasOwn(MARKERS, tag[1]!)) return marker(tag[1] as FeedMarkerKey)
  if (SCHEDULE_PATTERN.test(text)) return marker(`schedule`)
  if (EVENT_PATTERN.test(text)) return marker(`event`)
  const member = MEMBER_PATTERN.exec(text)
  if (member) return { kind: `member`, name: member[1]!, userId: member[2]!, body: member[3]! }
  const cross = crossSessionInput(text)
  if (!cross) return null
  return { kind: `relay`, name: cross.name, sessionId: cross.sessionId, body: cross.body, report: cross.kind === `report` }
}

/** #EXP-2741 (`askInputCases`): a relay body that is a child's forwarded
 *  ask: its kind, private or not, and the text a person reads (the
 *  agent-only `Decide with …` / `Answer with …` / `Read it with …` lines
 *  dropped). */
export interface AskInput {
  kind: `plan` | `question`
  private: boolean
  text: string
}

const ASK_LEADS: readonly [string, AskInput[`kind`], boolean][] = [
  [fixture.ask.leads.privatePlan, `plan`, true],
  [fixture.ask.leads.privateQuestion, `question`, true],
  [fixture.ask.leads.plan, `plan`, false],
  [fixture.ask.leads.question, `question`, false],
]

export function askInput(body: string): AskInput | null {
  const lead = ASK_LEADS.find(([text]) => body.startsWith(text))
  if (!lead) return null
  const text = body
    .split(`\n`)
    .filter((line) => !fixture.ask.agentLines.some((start) => line.startsWith(start)))
    .join(`\n`)
    .trimEnd()
  return { kind: lead[1], private: lead[2], text }
}

/** A synced message as `askOrigin` reads it. */
export interface AskMirrorLike {
  id: string
  body: string
  card: unknown
  createdAt: string
}

/** #EXP-2741 (`askOriginCases`): the origin message id of the relay's `ask`
 *  mirror among the viewed session's synced messages (same child, same
 *  body trimmed; the newest by createdAt, then id), else null. */
export function askOrigin(
  relay: { sessionId: string; body: string },
  messages: readonly AskMirrorLike[]
): string | null {
  const body = relay.body.trim()
  let best: { message: AskMirrorLike; origin: string } | null = null
  for (const message of messages) {
    const card = message.card as { kind?: unknown; sessionId?: unknown; messageId?: unknown } | null | undefined
    if (card?.kind !== `ask` || card.sessionId !== relay.sessionId || typeof card.messageId !== `string`) continue
    if (message.body.trim() !== body) continue
    const newer =
      !best ||
      message.createdAt > best.message.createdAt ||
      (message.createdAt === best.message.createdAt && message.id > best.message.id)
    if (newer) best = { message, origin: card.messageId }
  }
  return best?.origin ?? null
}

export type FeedRowKind = `marker` | `input` | `reply` | `other`

/** Per row: is it drawn? A marker only when a reply follows it before the
 *  next input or marker; every other row always. */
export function markersShown(kinds: readonly FeedRowKind[]): boolean[] {
  const shown = kinds.map(() => true)
  let pending: number | null = null
  kinds.forEach((kind, index) => {
    if (kind === `marker` || kind === `input`) {
      if (pending !== null) shown[pending] = false
      pending = kind === `marker` ? index : null
    } else if (kind === `reply`) {
      pending = null
    }
  })
  if (pending !== null) shown[pending] = false
  return shown
}

/** #EXP-1873: a feed row as `feedRows` reads it: `schedule` = a schedule
 *  firing (a tick), `marker` = every other marker, `quiet` = the quiet
 *  notice, `blank` = an agent turn with blank text, `work` (#FEED-317) = the
 *  agent's work (a tool line or run, a thought, a subagent line; never a
 *  notice or a `show` call), `other` = everything else drawn (cards). */
export type FeedRowRole = FeedRowKind | `schedule` | `quiet` | `blank` | `work`

/** Per row: `false` = not drawn, `true` = drawn as itself, a number n = THE
 *  schedule line covering n quiet ticks (the last n `schedule` rows). */
export type FeedRowShown = boolean | number

/** #EXP-1873 + #FEED-317 (`checkInCases`): a quiet tick (a schedule firing
 *  whose turn called quiet and said nothing visible: work folds in) is one
 *  line; consecutive ones collapse onto the last. */
export function feedRows(kinds: readonly FeedRowRole[]): FeedRowShown[] {
  const shown: FeedRowShown[] = markersShown(
    kinds.map((kind) =>
      kind === `schedule` ? `marker` : kind === `quiet` || kind === `blank` || kind === `work` ? `other` : kind
    )
  ).map((drawn, index) => drawn && kinds[index] !== `blank`)
  kinds.forEach((kind, start) => {
    if (kind !== `schedule`) return
    let end = start + 1
    while (end < kinds.length && ![`schedule`, `marker`, `input`].includes(kinds[end]!)) end += 1
    let quiet = false
    for (let index = start + 1; index < end; index += 1) {
      const row = kinds[index]
      if (row === `other` || row === `reply`) return
      if (row === `quiet`) quiet = true
    }
    if (!quiet) return
    shown[start] = 1
    for (let index = start + 1; index < end; index += 1) shown[index] = false
  })
  let line: number | null = null
  shown.forEach((drawn, index) => {
    if (typeof drawn === `number`) {
      if (line !== null) {
        shown[index] = (shown[line] as number) + drawn
        shown[line] = false
      }
      line = index
    } else if (drawn) {
      line = null
    }
  })
  return shown
}

/** #FEED-317: the rows a schedule line at `index` covers (`feedRows` gave it
 *  `count`): the last `count` schedule rows up to and including it, oldest
 *  first. */
export function checkInTicks(kinds: readonly FeedRowRole[], index: number, count: number): number[] {
  const ticks: number[] = []
  for (let at = index; at >= 0 && ticks.length < count; at -= 1) {
    if (kinds[at] === `schedule`) ticks.unshift(at)
  }
  return ticks
}

/** #EXP-1873 + #FEED-317 (`checkInLabelCases`): the schedule line's text,
 *  `Schedule ×5 · 11:15–12:15`. */
export function checkInLabel(count: number, first: string | null, last: string | null): string {
  const label = count === 1 ? fixture.copy.checkIn : fixture.copy.checkIns.replace(`{count}`, String(count))
  const time =
    first && last && first !== last ? `${first}${fixture.copy.checkInTimeRange}${last}` : (last ?? first)
  return time ? `${label}${fixture.copy.checkInTimeSeparator}${time}` : label
}

const BLANK_CODE_POINTS = new Set(fixture.blank.codePoints.map((hex) => parseInt(hex, 16)))

/** #FEED-256 / #FEED-254 (`blankCases`): a text whose every character is
 *  whitespace or invisible (`blank.codePoints`) is no message: the driver
 *  never posts it and no client draws it. Never `trim()`: it keeps U+200B. */
export function isBlankText(text: string | null | undefined): boolean {
  const s = text ?? ``
  let i = 0
  while (i < s.length) {
    const point = s.codePointAt(i)!
    if (BLANK_CODE_POINTS.has(point)) {
      i += point > 0xffff ? 2 : 1
      continue
    }
    // #FEED-255: a character reference genUI's markdown decodes to an
    // invisible character (`&#8203;`, `&#x200B;`, `&nbsp;`) is blank too.
    const ref = point === 0x26 ? blankReferenceEnd(s, i) : -1
    if (ref < 0) return false
    i = ref
  }
  return true
}

/** #FEED-255 (`blank.$comment`): the index after the character reference at
 *  `at` when it decodes to a blank code point, else -1. */
function blankReferenceEnd(s: string, at: number): number {
  if (s.startsWith(`&nbsp;`, at)) return at + 6
  if (s[at + 1] !== `#`) return -1
  const hex = s[at + 2] === `x` || s[at + 2] === `X`
  const start = at + (hex ? 3 : 2)
  const digit = hex ? /[0-9a-fA-F]/ : /[0-9]/
  let end = start
  while (end < s.length && digit.test(s[end]!)) end++
  const count = end - start
  if (count < 1 || count > (hex ? 6 : 7) || s[end] !== `;`) return -1
  const code = Number.parseInt(s.slice(start, end), hex ? 16 : 10)
  return code > 0 && code <= 0x10ffff && BLANK_CODE_POINTS.has(code) ? end + 1 : -1
}

/** #EXP-1864 (`notices`): the label an Exponential tool row draws as THE
 *  inline marker (its own line, never a trace beside the avatar), else null.
 *  The name must end in the contract prefix + the row, whatever namespace
 *  sits before it (`expToolDisplay`'s match). */
export const TRANSCRIPT_NOTICES = fixture.notices as Record<string, string>

const NOTICE_PREFIX = `exponential_`

export function traceNotice(toolName: string | null | undefined): string | null {
  const name = toolName?.trim() ?? ``
  for (const [row, label] of Object.entries(TRANSCRIPT_NOTICES)) {
    if (name.length > row.length && name.endsWith(row) && name.slice(0, name.length - row.length).endsWith(NOTICE_PREFIX)) return label
  }
  return null
}

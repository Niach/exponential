// Pure helpers for the agent-session activity feed (EXP-78; steer protocol v2
// in EXP-249) — kept out of the component so the local-echo dedupe, the
// answerable-question rule, the multi-question stepper and the answer lock
// state machine are unit testable.

// EXP-746: the two chip labels live in steer-commands.ts (the ×4 copy home);
// the import is one-way — steer-commands only takes TYPES from here, so the
// merged `/` catalog and the chips never form a runtime cycle.
import { checkInTicks, feedInput, feedRows, isBlankText, traceNotice, type FeedRowRole } from "@exp/domain-contract/transcript-grouping"
import {
  CONFIG_DEFAULT_VALUE_LABEL,
  CONFIG_MODE_LABEL,
} from "@/lib/steer-commands"
import { formatResetCountdown } from "@/lib/agent-usage"
import { contract, toolGroupSummary } from "@exp/domain-contract"
import {
  editCard,
  editRunEnd,
  editRunHasRows,
  isEditCall,
} from "@exp/domain-contract/edit-card"
import { expToolRunEnd, isExpToolCall } from "@exp/domain-contract/exp-tool-group"
import {
  workCard,
  workCardShownAgents,
  workDurationLong,
  workDurationShort,
  workModelLabel,
  WORK_CARD_COPY,
  type WorkCard,
  type WorkCardLane,
} from "@exp/domain-contract/work-card"
import type { ScriptCall, ScriptCardInput } from "@exp/domain-contract/script-card"
import { taskQueue, type TaskQueue } from "@exp/domain-contract/task-queue"
import { computerToolCaption } from "@exp/domain-contract/trace"
import scriptCardSpec from "@exp/domain-contract/fixtures-runtime/script-card.json"
import {
  entityRefKinds,
  type EntityRef,
  type EntityRefKind,
} from "@/lib/emcp/preview"
// EXP-787: the transcript's rhythm is a shared token group, read straight from
// the canonical tokens.json (@exp/design-tokens is not a dependency of this
// app — see design-tokens.test.ts, which reads the same file by path).
import designTokens from "../../../../packages/design-tokens/tokens.json" with { type: "json" }

/** A locally-echoed steered message awaiting its transcript-derived twin. */
export interface EchoEntry {
  text: string
  at: number
  /** The feed row the echo painted, when it painted one — so the row can be
   *  taken back if the engine turns out to have HELD the message. */
  rowId?: number
}

/** At most this many un-matched echoes are remembered. */
export const ECHO_CAP = 8
/** Echoes older than this stop matching — a mid-turn steered message can take
 *  a while to hit the transcript, but an unmatched echo must not swallow an
 *  identical message sent much later from another device. */
export const ECHO_TTL_MS = 5 * 60_000

/** EXP-783: the transcript keeps the WHOLE run — the renderer paints a WINDOW
 *  over it (`agent-session.tsx`) and grows it upward, so keeping everything
 *  costs nothing per frame. These are safety ceilings on a tab's memory, not
 *  a display cap, and they are sized to the device journal (JOURNAL_FILE_CAP)
 *  because that file is exactly what a replay reads back.
 *
 *  The relay's ACTIVITY_LOG_CAP is deliberately NOT matched any more: it
 *  bounds the tail a joining viewer replays, and older pages are asked for
 *  (`history_page`) rather than pushed.
 *
 *  Every number here is the contract's `steerFeed` section (EXP-795): the
 *  desktop, iOS and Android reducers read the same generated constants, so
 *  the budgets, the trim target and the window cannot drift per client. */
export const FEED_BYTE_CAP = contract.steerFeed.byteCap
/** The companion item ceiling — a run of tiny events would sit far under the
 *  byte budget while costing an array slot each. */
export const FEED_ITEM_CAP = contract.steerFeed.itemCap
/** How many of the run's newest rows the transcript renders, and how much
 *  older transcript one "Load earlier" pulls in. */
export const FEED_WINDOW = contract.steerFeed.window
export const FEED_WINDOW_STEP = contract.steerFeed.windowStep
/** #EXP-1999 (web only): a Load earlier page MOUNTS in slices of this many
 *  feed items, one task each (the whole page in one task was 90–250 ms).
 *  The window itself still moves one `windowStep` per press. */
export const FEED_MOUNT_SLICE = 40

/** #EXP-1999: where the mounted rows start while a page slices in. `floorId`
 *  = the oldest item id mounted so far (null = nothing slicing): the rows
 *  start at it until the slices reach the window's own start. */
export function mountedWindowStart(
  feed: readonly { id: number }[],
  windowStart: number,
  floorId: number | null
): number {
  if (floorId === null) return windowStart
  const at = feed.findIndex((item) => item.id >= floorId)
  return at === -1 ? windowStart : Math.max(windowStart, at)
}

/** #EXP-1999: the floor after the next slice (null = the page is in). */
export function nextMountFloor(
  feed: readonly { id: number }[],
  windowStart: number,
  floorId: number | null,
  slice = FEED_MOUNT_SLICE
): number | null {
  const start = mountedWindowStart(feed, windowStart, floorId)
  const next = Math.max(windowStart, start - slice)
  return next <= windowStart ? null : feed[next].id
}
/** Events per `history_page` ask — the relay's schema rejects anything
 *  larger. */
export const HISTORY_PAGE_LIMIT = contract.steerFeed.historyPageMax

/** What one row weighs against FEED_BYTE_CAP: the text it carries plus a flat
 *  per-item overhead standing in for the object itself. An estimate on
 *  purpose — this budget bounds memory, it does not account for it. */
export function feedItemBytes(item: {
  kind: string
  text?: string
  name?: string
  detail?: string
  tool?: string
  answer?: string
  header?: string
  /** EXP-786: a tool row's folded per-call diff weighs too. */
  diff?: string
  /** EXP-895: and so does the command output its settle folded in. */
  output?: string
  /** An `api_error` row's text. */
  message?: string
  options?: { label: string; key: string }[]
}): number {
  const OVERHEAD = contract.steerFeed.itemOverheadBytes
  const len = (value?: string) => value?.length ?? 0
  return (
    OVERHEAD +
    len(item.text) +
    len(item.name) +
    len(item.detail) +
    len(item.tool) +
    len(item.answer) +
    len(item.header) +
    len(item.diff) +
    len(item.output) +
    len(item.message) +
    (item.options?.reduce((sum, o) => sum + o.label.length + o.key.length, 0) ?? 0)
  )
}

/** EXP-785: ACP's tool-call kind buckets, the contract's `toolKind.values`
 *  (locked by agent-feed.test.ts). A `tool` event carries one as `toolKind`
 *  — never `kind`, which is the event discriminator. */
export type ToolKind =
  | `read`
  | `edit`
  | `delete`
  | `move`
  | `search`
  | `execute`
  | `think`
  | `fetch`
  | `switch_mode`
  | `wait`
  | `script`
  | `other`

export const TOOL_KINDS: readonly ToolKind[] = [
  `read`,
  `edit`,
  `delete`,
  `move`,
  `search`,
  `execute`,
  `think`,
  `fetch`,
  `switch_mode`,
  `wait`,
  `script`,
  `other`,
]

/** A wire `toolKind`, or undefined for anything this build does not know. */
export function parseToolKind(value: unknown): ToolKind | undefined {
  return typeof value === `string` && (TOOL_KINDS as readonly string[]).includes(value)
    ? (value as ToolKind)
    : undefined
}

/** Evict from the OLDEST end until the feed is inside both budgets, with the
 *  same 90% hysteresis the desktop uses (`steer::feed::trim`): evicting down
 *  to the budget exactly would evict again on the very next event, and every
 *  eviction reallocates. The newest row always survives. */
export function trimFeed<T extends { kind: string }>(
  feed: T[],
  bytes: number
): { feed: T[]; bytes: number } {
  if (bytes <= FEED_BYTE_CAP && feed.length <= FEED_ITEM_CAP) return { feed, bytes }
  const percent = contract.steerFeed.trimTargetPercent
  const byteTarget = Math.floor((FEED_BYTE_CAP * percent) / 100)
  const itemTarget = Math.floor((FEED_ITEM_CAP * percent) / 100)
  let remaining = bytes
  let dropTo = 0
  while (
    dropTo + 1 < feed.length &&
    (remaining > byteTarget || feed.length - dropTo > itemTarget)
  ) {
    remaining -= feedItemBytes(feed[dropTo])
    dropTo++
  }
  return dropTo > 0
    ? { feed: feed.slice(dropTo), bytes: Math.max(0, remaining) }
    : { feed, bytes }
}

/** Record a just-sent message so its transcript-derived `user_message` event
 *  is not appended a second time. Mutates `echoes` in place. */
export function pushEcho(
  echoes: EchoEntry[],
  text: string,
  now: number,
  rowId?: number
): void {
  echoes.push(rowId === undefined ? { text: text.trim(), at: now } : { text: text.trim(), at: now, rowId })
  if (echoes.length > ECHO_CAP) echoes.splice(0, echoes.length - ECHO_CAP)
}

/** EXP-861: the engine gates on ITS turn state, the echo on this viewer's —
 *  so a message sent while another viewer's turn was running is echoed here
 *  AND held by the device. Once a `queue` frame names it, the Queued strip
 *  is the text's only home until delivery: the echo (and the row it
 *  painted) is taken back, or an echo older than ECHO_TTL_MS at delivery
 *  would let the real row render a second time. Mutates `echoes` in place;
 *  returns the entries taken. */
export function takeQueuedEchoes(
  echoes: EchoEntry[],
  queued: QueuedMessage[]
): EchoEntry[] {
  if (echoes.length === 0 || queued.length === 0) return []
  const held = new Set(queued.map((entry) => entry.text.trim()))
  const taken: EchoEntry[] = []
  for (let i = echoes.length - 1; i >= 0; i--) {
    if (!held.has(echoes[i].text)) continue
    taken.unshift(echoes[i])
    echoes.splice(i, 1)
  }
  return taken
}

/** Whether an incoming `user_message` matches a recent local echo. Consumes
 *  the matched entry (and evicts expired ones) — returns true when the event
 *  should be SKIPPED. */
export function consumeEcho(
  echoes: EchoEntry[],
  text: string,
  now: number
): boolean {
  for (let i = echoes.length - 1; i >= 0; i--) {
    if (now - echoes[i].at > ECHO_TTL_MS) echoes.splice(i, 1)
  }
  const needle = text.trim()
  const index = echoes.findIndex((e) => e.text === needle)
  if (index === -1) return false
  echoes.splice(index, 1)
  return true
}

// ── Compaction (EXP-724) ─────────────────────────────────────────────────────

/** A backstop on the `compaction started` strip. Compaction really does take
 *  minutes (10-170s measured locally), but a publisher that dies mid-fold, or
 *  an agent whose end marker never arrives, must not leave an indeterminate
 *  bar running forever. Mirrors the desktop's COMPACTION_TIMEOUT (180s) —
 *  move all four clients in lockstep. */
export const COMPACTION_TIMEOUT_MS = 180_000

/** Whether an activity kind proves the agent is WORKING again, which ends a
 *  compaction strip that never got its `ended` marker (codex publishes no
 *  start marker at all, and any agent can drop one on a crash).
 *
 *  Deliberately narrow: `user_message` is the human typing, `diff` is the
 *  branch bar refreshing, and the answer/permission/resolution events are all
 *  bookkeeping around a card that was already on screen — none of them means
 *  the agent resumed. */
export function resumesAfterCompaction(kind: string): boolean {
  return (
    kind === `narration` ||
    kind === `thought` ||
    kind === `tool` ||
    kind === `question` ||
    kind === `subagent`
  )
}

// ── Frame coalescing (REV-33) ────────────────────────────────────────────────

/** How long incoming activity frames buffer before flushing to state. A join
 *  replay (and a desktop re-publish after `activity_reset`) fans the relay's
 *  whole log — up to the relay's ACTIVITY_LOG_CAP frames — out as individual ws messages, each its
 *  own browser task; applying them one state update at a time re-rendered the
 *  full non-virtualized feed per frame, O(n²) element work that froze the tab
 *  for seconds. One batched apply per window is a handful of renders instead,
 *  and 50ms is imperceptible on live events. */
export const ACTIVITY_FLUSH_MS = 50

export interface ActivityCoalescer<Op> {
  /** Buffer one op. The FIRST op in a quiet window schedules the flush and
   *  later ops ride it (a throttle, not a debounce — a continuous stream can
   *  never starve rendering). */
  enqueue(op: Op): void
  /** Drop the un-flushed ops and the pending timer (socket teardown). */
  cancel(): void
}

/** Hand buffered ops to `apply` in arrival order, at most once per `delayMs`.
 *  `apply` runs the whole batch in one synchronous pass so React folds every
 *  state update it makes into a single render. */
export function createActivityCoalescer<Op>(
  apply: (batch: Op[]) => void,
  delayMs: number = ACTIVITY_FLUSH_MS
): ActivityCoalescer<Op> {
  let pending: Op[] = []
  let timer: ReturnType<typeof setTimeout> | null = null
  const flush = () => {
    timer = null
    const batch = pending
    pending = []
    if (batch.length > 0) apply(batch)
  }
  return {
    enqueue(op) {
      pending.push(op)
      timer ??= setTimeout(flush, delayMs)
    },
    cancel() {
      if (timer !== null) clearTimeout(timer)
      timer = null
      pending = []
    },
  }
}

/** The feed `question` item the helpers reason over. `questionId` is the wire
 *  id (protocol v2) every card carries: resolution arrives as explicit events
 *  naming it, and the card is answerable through the `answer` frame. It is
 *  declared optional only because these helpers walk a MIXED feed, whose
 *  other kinds have none. */
export interface QuestionLike {
  id: number
  kind: string
  planMode?: boolean
  /** Set once the question resolved (EXP-197) — never answerable again. */
  resolved?: boolean
  /** The chosen answer, when the resolution carried one. */
  answer?: string
  /** The resolution carried no answer (Esc / rejected). */
  dismissed?: boolean
  questionId?: string
  askId?: string
  index?: number
  total?: number
  text?: string
}

/** Replace the card carrying `questionId` in place — protocol v2 re-emits a
 *  question as the desktop learns more about it (augmented options, a header),
 *  and the card must keep its feed position, its local identity and any
 *  resolution already applied. Null when the id is unknown (append instead). */
export function upsertQuestion<T extends QuestionLike>(
  feed: readonly T[],
  questionId: string,
  next: Omit<T, `id`>
): T[] | null {
  const index = feed.findIndex(
    (i) => i.kind === `question` && i.questionId === questionId
  )
  if (index < 0) return null
  const prev = feed[index]
  const merged = [...feed]
  merged[index] = {
    ...prev,
    ...next,
    id: prev.id,
    resolved: prev.resolved,
    answer: prev.answer,
    dismissed: prev.dismissed,
  }
  return merged
}

/** Insert `item` immediately BEFORE the first question card matching
 *  `anchor` (its `askId` or wire `questionId`) — EXP-483: claude withholds
 *  the transcript entry carrying an ask/plan tool_use, prose included, until
 *  the picker resolves, so that prose arrives AFTER the already-published
 *  card and tags itself with `beforeQuestionId` to be spliced back above it.
 *  Matches resolved cards too (the twin normally flushes post-answer). Null
 *  when no card matches (evicted, legacy producer) — the caller appends. */
export function spliceBeforeQuestion<
  T extends { kind: string; questionId?: string; askId?: string },
>(feed: readonly T[], anchor: string, item: T): T[] | null {
  const index = feed.findIndex(
    (i) =>
      i.kind === `question` && (i.askId === anchor || i.questionId === anchor)
  )
  if (index < 0) return null
  return [...feed.slice(0, index), item, ...feed.slice(index)]
}

/** A `question_resolved` event (protocol v2). */
export interface QuestionResolution {
  id?: string
  askId?: string
  answers?: string[]
  dismissed?: boolean
}

/** Apply a `question_resolved` event: retire the card with the matching wire
 *  id, else EVERY card of `askId`, else every pending card. Answers land
 *  positionally on the answer-consuming cards (the ask's submit step consumes
 *  none); a by-id resolution folds all its answers into that one card. Null
 *  when nothing matched. */
export function applyQuestionResolved<T extends QuestionLike>(
  feed: readonly T[],
  resolution: QuestionResolution
): T[] | null {
  const answers = resolution.answers ?? []
  const matches = (item: T) => {
    if (item.kind !== `question`) return false
    if (resolution.id !== undefined) return item.questionId === resolution.id
    if (resolution.askId !== undefined) return item.askId === resolution.askId
    return item.resolved !== true
  }
  // The submit step of an ask (askId, no index) is a confirmation, not a
  // question — it never consumes one of the ask's answers.
  const consumesAnswer = (item: T) =>
    item.askId === undefined || item.index !== undefined
  let matched = false
  let cursor = 0
  const next = feed.map((item) => {
    if (!matches(item)) return item
    matched = true
    let answer: string | undefined
    if (resolution.dismissed !== true && consumesAnswer(item)) {
      answer =
        resolution.id !== undefined
          ? answers.join(`, `) || undefined
          : answers[cursor++]
    }
    return {
      ...item,
      resolved: true,
      dismissed: resolution.dismissed === true ? true : item.dismissed,
      answer: answer ?? item.answer,
    }
  })
  return matched ? next : null
}

/** Ids of the `question` items still answerable. Every card carries a wire
 *  `questionId` and those are IDENTITY-scoped: they stay answerable until an
 *  explicit `question_resolved` retires them, no matter what flushes in
 *  behind them. */
export function activeQuestionIds(
  feed: readonly {
    id: number
    kind: string
    resolved?: boolean
    questionId?: string
  }[]
): Set<number> {
  const ids = new Set<number>()
  for (const item of feed) {
    if (item.kind === `question` && item.resolved !== true) ids.add(item.id)
  }
  return ids
}

// ── Answer lock state machine (protocol v2) ──────────────────────────────────

export type AnswerStatus = `sending` | `acked` | `error`

export interface AnswerState {
  /** The option keys the `answer` frame carried. */
  keys: string[]
  /** Option labels, rendered while the card is locked. */
  labels: string[]
  status: AnswerStatus
}

export type AnswerStates = Record<string, AnswerState>

/** No `answer_ack` within this long re-enables the card with an inline note —
 *  the injection was lost. Derived from
 *  the desktop's worst-case ack budget (EXP-347): ANSWER_RETRY_TTL 4s +
 *  ANSWER_SETTLE 2s + PLAN_SUBMIT_PROBE 0.5s + ~1.5s tick/relay margin —
 *  iOS/Android parity, move all three in lockstep. */
export const ANSWER_ACK_TIMEOUT_MS = 8_000

/** The key a card's answer state is tracked under: its wire question id. The
 *  local-id fallback only keeps the lookup TOTAL over a mixed feed — a row
 *  that is not a question card never carries answer state. */
export function answerKey(item: { id: number; questionId?: string }): string {
  return item.questionId ?? `#${item.id}`
}

/** True while a card must stay locked — an answer awaiting its ack, or one
 *  already confirmed. */
export function isAnswerLocked(state: AnswerState | undefined): boolean {
  return state?.status === `sending` || state?.status === `acked`
}

/** Lock a card the instant its answer goes out — no button may fire twice. */
export function beginAnswer(
  states: AnswerStates,
  key: string,
  keys: string[],
  labels: string[]
): AnswerStates {
  return { ...states, [key]: { keys, labels, status: `sending` } }
}

/** `answer_ack`: the desktop injected the answer — stay locked, confirmed. */
export function ackAnswer(states: AnswerStates, key: string): AnswerStates {
  const state = states[key]
  if (!state || state.status === `acked`) return states
  return { ...states, [key]: { ...state, status: `acked` } }
}

/** The ack never came — re-enable the card. An acked card stays locked. */
export function failAnswer(states: AnswerStates, key: string): AnswerStates {
  const state = states[key]
  if (state?.status !== `sending`) return states
  return { ...states, [key]: { ...state, status: `error` } }
}

/** Resolution finalizes a card — the feed item carries the answer from here. */
export function clearAnswer(states: AnswerStates, key: string): AnswerStates {
  if (!(key in states)) return states
  const next = { ...states }
  delete next[key]
  return next
}

// ── Multi-question stepper (protocol v2 `askId` groups) ───────────────────────

export type StepPhase = `answered` | `current` | `pending`

export interface AskStep<T> {
  item: T
  phase: StepPhase
  /** What to show on an answered step — the resolved answer when it arrived,
   *  else the locally picked labels. */
  answer?: string
}

export interface AskView<T> {
  /** The ask's numbered questions, in `index` order. */
  steps: AskStep<T>[]
  /** The final review/submit step, once the desktop published it. */
  submit: AskStep<T> | null
  /** Every published step is answered, no submit step arrived yet — the
   *  desktop is still walking the picker. */
  waiting: boolean
  /** EXP-820: the ask is over — its submit step resolved, its lone step
   *  resolved, or it was dismissed. A complete ask waits for nothing and its
   *  answered steps can no longer be revisited. */
  complete: boolean
  /** 1-based position of the current step, and the ask's question count. */
  position: number
  total: number
}

/** EXP-820: whether an ask is finished — the ONE rule ×4 (desktop
 *  `ask_complete`, iOS/Android `askComplete`): its submit step resolved, or a
 *  one-question ask's lone step resolved (the engine submits that on its
 *  answer, there is no review step), or any step was dismissed. Until then an
 *  answered step is still open to a change of mind. */
export function askComplete<
  T extends {
    index?: number
    total?: number
    resolved?: boolean
    dismissed?: boolean
  },
>(items: readonly T[]): boolean {
  const numbered = items.filter((i) => i.index !== undefined)
  const submit = [...items].reverse().find((i) => i.index === undefined)
  if (submit?.resolved === true) return true
  if (items.some((i) => i.dismissed === true)) return true
  const total = numbered[0]?.total ?? numbered.length
  return (
    total <= 1 &&
    numbered.length > 0 &&
    numbered.every((i) => i.resolved === true)
  )
}

/** Project one ask's question cards into a claude-style stepper: answered
 *  steps collapse with their answer, exactly one step is `current`, the rest
 *  wait. A step counts as answered once it resolved OR its answer is locked
 *  in flight — the lock is what makes the stepper advance the moment an
 *  `answer_ack` lands. */
export function askStepperView<T extends QuestionLike>(
  items: readonly T[],
  states: AnswerStates
): AskView<T> {
  const numbered = items
    .filter((i) => i.index !== undefined)
    .sort((a, b) => (a.index ?? 0) - (b.index ?? 0) || a.id - b.id)
  const submitItem =
    [...items].reverse().find((i) => i.index === undefined) ?? null

  const done = (item: T) =>
    item.resolved === true || isAnswerLocked(states[answerKey(item)])
  const answerOf = (item: T) => {
    if (item.answer !== undefined) return item.answer
    const labels = states[answerKey(item)]?.labels
    return labels?.length ? labels.join(`, `) : undefined
  }

  let currentTaken = false
  const steps: AskStep<T>[] = numbered.map((item) => {
    if (done(item))
      return { item, phase: `answered`, answer: answerOf(item) }
    if (!currentTaken) {
      currentTaken = true
      return { item, phase: `current` }
    }
    return { item, phase: `pending` }
  })

  let submit: AskStep<T> | null = null
  if (submitItem) {
    submit = done(submitItem)
      ? { item: submitItem, phase: `answered`, answer: answerOf(submitItem) }
      : { item: submitItem, phase: currentTaken ? `pending` : `current` }
  }

  const currentStep = steps.find((s) => s.phase === `current`)
  const total = numbered[0]?.total ?? numbered.length
  const complete = askComplete(items)
  return {
    steps,
    submit,
    waiting:
      !complete &&
      numbered.length > 0 &&
      !currentTaken &&
      submitItem === null &&
      !numbered.every((i) => i.resolved === true),
    complete,
    position: currentStep?.item.index ?? total,
    total,
  }
}

// ── Markdown detection ───────────────────────────────────────────────────────

/** Syntax that makes a piece of feed text worth handing to the markdown
 *  renderer. Deliberately conservative: agent narration is mostly prose, and
 *  the plain path already linkifies bare URLs, so a miss costs nothing while a
 *  false positive would rewrite ordinary sentences (a URL's `_`/`-`/`#` must
 *  never read as emphasis, a heading or a rule). */
const MARKDOWN_PATTERNS: readonly RegExp[] = [
  // **bold**, *italic*, __bold__, ~~strike~~ — the opening marker must be
  // followed by a non-space, which is what keeps `2 * 3` and `a -- b` out.
  /(^|[^\w*])\*\*[^\s*][^*\n]*\*\*/,
  /(^|[^\w*])\*[^\s*][^*\n]*\*(?![\w*])/,
  /(^|[^\w_])__[^\s_][^_\n]*__/,
  /(^|[^~])~~[^\s~][^~\n]*~~/,
  // `inline code`
  /`[^`\n]+`/,
  // # heading
  /^ {0,3}#{1,6} +\S/m,
  // > blockquote
  /^ {0,3}> ?\S/m,
  // - / * / + / 1. list item
  /^ {0,3}([-*+]|\d{1,9}[.)]) +\S/m,
  // ``` fenced code
  /^ {0,3}(```|~~~)/m,
  // --- thematic break
  /^ {0,3}([-*_]) *(\1 *){2,}$/m,
  // ![alt](src) and [text](href) — the image form is the whole point of
  // rendering markdown in the feed at all (EXP-440).
  /!?\[[^\]\n]*\]\([^)\s]/,
  // | table | row |
  /^ {0,3}\|.*\|/m,
  // An indented code block, which markdown only opens after a blank line —
  // requiring that blank line keeps wrapped/indented prose out.
  /\n[ \t]*\n {4,}\S/,
]

/** Whether feed text should render through the markdown pipeline rather than
 *  as plain linkified text (EXP-440). */
export function looksLikeMarkdown(text: string): boolean {
  return MARKDOWN_PATTERNS.some((pattern) => pattern.test(text))
}

// ── Render rows ──────────────────────────────────────────────────────────────

/** A render row over the flat feed: one feed item, a run of ≥2 CONSECUTIVE
 *  plain `tool` items collapsed into a "N tool calls" row (EXP-97), one ask's
 *  question cards collapsed into a stepper, or a subagent's events plus the
 *  tool calls it made. `id` of a group is its FIRST item's id, so the row key
 *  (and its expanded state) stays stable while the group keeps growing. */
export type FeedRow<T extends { id: number; kind: string }> =
  | { kind: `single`; item: T }
  | { kind: `toolRun`; id: number; items: T[] }
  /** EXP-916: a maximal run of consecutive same-lane EDIT calls — the ONE
   *  "N files edited" card (`@exp/domain-contract/edit-card` owns both the
   *  rule and the card's rows). */
  | { kind: `edits`; id: number; items: T[] }
  /** EXP-948: a run of ≥2 consecutive same-lane calls to the SAME Exponential
   *  MCP tool — its own visible, foldable row captioned "Read 3 issues"
   *  (`@exp/domain-contract/exp-tool-group` owns rule and caption). Our tools
   *  never disappear into a "N other tools" fold. */
  | { kind: `expRun`; id: number; items: T[] }
  | { kind: `ask`; id: number; askId: string; items: T[] }
  | { kind: `subagent`; id: number; subagentId: string; items: T[] }

/** EXP-773: the subagent a row belongs to, or `null` for a main-feed row —
 *  the accessor every caller uses, so a `FeedItem` member without the field
 *  never has to be narrowed at the call site. */
export function subagentIdOf(item: {
  kind: string
  subagentId?: string
}): string | null {
  return isSubagentScoped(item) ? (item.subagentId as string) : null
}

/** EXP-773: a row that belongs to a subagent rather than to the main feed.
 *  `subagent`/`tool` carried the id from the start; `narration` and
 *  `user_message` carry it since the ACP mapper stamps the parent tool call. */
export function isSubagentScoped(item: {
  kind: string
  subagentId?: string
}): boolean {
  if (item.subagentId === undefined) return false
  return (
    item.kind === `subagent` ||
    item.kind === `tool` ||
    item.kind === `narration` ||
    item.kind === `thought` ||
    item.kind === `user_message` ||
    item.kind === `api_error`
  )
}

/** EXP-772: append a narration fragment onto the narration row that carries
 *  the same `messageId` — the ACP coalescer flushes one assistant message in
 *  several events, and a row per flush shredded a paragraph into bubbles.
 *  Returns the new feed, or `null` when there is nothing to merge into (a
 *  different message, a row in between, no id at all).
 *
 *  EXP-846 makes the search a LOOK-BACK rather than a peek at the last row:
 *  the target is the most recent narration in the fragment's OWN lane
 *  (`subagentId`, `undefined` = the main lane), and rows of ANOTHER lane —
 *  a subagent's edges, its tool rows — never break it, because a subagent
 *  running inside the main agent's message interleaves its rows into one
 *  paragraph's flushes. (Latest-wins state — config/usage/rate limits, the
 *  diff bar, the compaction strip — is no feed row at all, so it cannot
 *  break a merge either.) A row in the fragment's own lane still does: a
 *  tool call, a user turn or a question means the bubble is finished.
 *  Mirrored ×4 (desktop `merge_narration_fragment`, ExpCore, Android). */
export function mergeNarrationFragment<
  T extends { kind: string; messageId?: string; text?: string; subagentId?: string },
>(
  feed: readonly T[],
  fragment: { messageId?: string; text: string; subagentId?: string }
): T[] | null {
  const id = fragment.messageId
  if (id === undefined || id === ``) return null
  const lane = fragment.subagentId ?? null
  for (let i = feed.length - 1; i >= 0; i--) {
    const row = feed[i]
    const rowLane = subagentIdOf(row)
    // A row of another lane (a sibling subagent's, or the main feed under a
    // subagent's fragment): skipped, the look-back continues behind it. The
    // lanes are independent — a subagent's rows render inside its own card,
    // so nothing of another lane ever sits "between" two fragments. ×4.
    if (rowLane !== lane) continue
    // The fragment's own lane: this row either IS the bubble to extend, or
    // it closed it.
    if (row.kind !== `narration`) return null
    if (row.messageId !== id) return null
    return [
      ...feed.slice(0, i),
      { ...row, text: `${row.text ?? ``}${fragment.text}` },
      ...feed.slice(i + 1),
    ]
  }
  return null
}

/** EXP-895: the ONE tool row that is still RUNNING, or `undefined`.
 *
 *  That row is the LAST feed item and only while it is an UNSETTLED tool call
 *  — the moment its `tool_update` settles, or the agent says anything after
 *  it, the transcript has moved on. EXP-1206: the running row is its headline
 *  ALONE (no output streams under it, so the transcript never jumps); a
 *  settled row folds its output until the reader opens it.
 *
 *  A pure projection over the flat feed, mirrored ×4 (desktop
 *  `steer::feed::live_tool_row_id`, ExpCore `AgentFeed.liveToolRowId`, Android
 *  `liveToolRowId`). Callers that know the run ENDED do not consult it — a
 *  feed whose last row never settled (the publisher died mid-call) is history,
 *  not a live tail. */
export function liveToolRowId<
  T extends { id: number; kind: string; settled?: boolean },
>(feed: readonly T[]): number | undefined {
  const last = feed[feed.length - 1]
  if (!last || last.kind !== `tool` || last.settled === true) return undefined
  return last.id
}

/** EXP-1175: the Run face status row's muted second line — the NEWEST tool
 *  item of the feed (whatever follows it is ignored), as ONE line: an
 *  Exponential MCP tool reads its contract caption for its settled state and
 *  its subject (the `ExpToolRow` rule: settled, the single preview ref's
 *  title, else identifier, else the preview's title/identifier, else the
 *  call's detail; unsettled, the detail), any other tool its name and detail;
 *  joined by one space, a missing part dropped. `null` without a tool item. */
export function lastToolLine<
  T extends {
    kind: string
    name?: string
    detail?: string
    settled?: boolean
    preview?: {
      title?: string
      identifier?: string
      refs?: { title?: string; identifier?: string }[]
    }
  },
>(feed: readonly T[]): string | null {
  for (let i = feed.length - 1; i >= 0; i--) {
    const item = feed[i]
    if (item.kind !== `tool`) continue
    const name = item.name ?? ``
    const exp = expToolDisplay(name)
    let head = computerToolCaption(name, item.settled === true) ?? name
    let subject = item.detail ?? null
    if (exp) {
      head = expToolCaption(exp, item.settled === true)
      if (item.settled === true) {
        const ref =
          item.preview?.refs?.length === 1 ? item.preview.refs[0] : undefined
        subject =
          ref?.title ??
          ref?.identifier ??
          item.preview?.title ??
          item.preview?.identifier ??
          item.detail ??
          null
      }
    }
    return [head, subject]
      .filter((part): part is string => typeof part === `string` && part.trim() !== ``)
      .map((part) => part.trim())
      .join(` `)
  }
  return null
}

/** Group the flat feed into render rows — a pure projection: the feed (and
 *  `activeQuestionIds` over it) is never restructured, so answerability logic
 *  is unaffected. Grouped items are pulled out of their in-place position into
 *  the row their group opened. */
export function groupFeedRows<
  T extends {
    id: number
    kind: string
    name?: string
    askId?: string
    subagentId?: string
    resolved?: boolean
    toolKind?: string
    workflowId?: string
    detail?: string
    diff?: string
    settled?: boolean
    failed?: boolean
  },
>(feed: readonly T[], start = 0): FeedRow<T>[] {
  const rows: FeedRow<T>[] = []
  const askRows = new Map<string, Extract<FeedRow<T>, { kind: `ask` }>>()
  const subagentRows = new Map<
    string,
    Extract<FeedRow<T>, { kind: `subagent` }>
  >()
  // EXP-783: `start` restricts the projection to the rendered WINDOW. The
  // grouping state begins empty there, so a window that cuts through a tool
  // run, an ask or a subagent's calls opens a FRESH group at the boundary —
  // keyed on the first item the reader can actually see. `start = 0` is the
  // whole projection, byte for byte.
  for (let i = Math.max(0, Math.min(start, feed.length)); i < feed.length; i++) {
    const item = feed[i]
    if (item.kind === `question` && item.askId !== undefined) {
      const open = askRows.get(item.askId)
      if (open) {
        open.items.push(item)
        continue
      }
      const row = {
        kind: `ask` as const,
        id: item.id,
        askId: item.askId,
        items: [item],
      }
      askRows.set(item.askId, row)
      rows.push(row)
      continue
    }
    // EXP-773: everything a subagent produced — its lifecycle markers, its
    // tool calls AND the prose/user turns the mapper stamped with its id —
    // belongs to that subagent's row, never to the main feed.
    const scopedTo = isSubagentScoped(item) ? subagentIdOf(item) : null
    if (scopedTo !== null) {
      const open = subagentRows.get(scopedTo)
      if (open) {
        open.items.push(item)
        continue
      }
      const row = {
        kind: `subagent` as const,
        id: item.id,
        subagentId: scopedTo,
        items: [item],
      }
      subagentRows.set(scopedTo, row)
      rows.push(row)
      continue
    }
    const scan = scanToolRuns(feed, i)
    if (scan.row) rows.push(scan.row)
    i = scan.end
  }
  return hoistPendingCards(rows)
}

/** EXP-916: the ONE edit-run / command-run scan, shared by the main transcript
 *  and by a lane's own projection (`groupLaneRows`) — the two used to carry a
 *  copy each and the copies drifted apart.
 *
 *  Reads the row at `i` and returns the render row it opens plus the index it
 *  consumed through:
 *
 *  - consecutive EDIT calls are the edited-files CARD, never a "N tool calls"
 *    run — the rule is the contract's, read off `kind`, `toolKind` and
 *    `workflowId` alone, so the card exists before any patch lands and a late
 *    `tool_update` can never re-split it;
 *  - a `Workflow` call (EXP-850 §3) renders as its own CARD, so it never
 *    disappears inside a collapsed run — neither as the run's opener nor as a
 *    member of one;
 *  - EXP-948: a call to one of OUR MCP tools breaks a command run exactly like
 *    an edit does, and ≥2 consecutive calls to the SAME tool form their own
 *    captioned `expRun` row ("Read 3 issues") instead of hiding as "N other
 *    tools";
 *  - everything else that is a plain `tool` opens a run of ≥2 consecutive
 *    calls of the SAME lane. The lane is the opener's own `subagentId`, which
 *    is `undefined` in the main feed (subagent-scoped items were routed into
 *    their subagent row long before this point) and the subagent's id inside a
 *    lane — so a run never reaches across lanes on either side. */
function scanToolRuns<
  T extends {
    id: number
    kind: string
    name?: string
    toolKind?: string
    subagentId?: string
    workflowId?: string
    detail?: string
    diff?: string
    settled?: boolean
    failed?: boolean
  },
>(feed: readonly T[], i: number): { row: FeedRow<T> | null; end: number } {
  const item = feed[i]
  if (isEditCall(item)) {
    const end = editRunEnd(feed, i)
    const items = feed.slice(i, end + 1)
    // EXP-938: `editCard` drops a member with neither a patch nor a `detail`;
    // a run it drops ENTIRELY emits no row, never a "0 files edited" card.
    // `editRunHasRows` is the cheap sufficient pre-check (a stub member is
    // always a row); only when it cannot tell is every patch parsed here.
    if (!editRunHasRows(items) && editCard(items).rows.length === 0) {
      return { row: null, end }
    }
    return { row: { kind: `edits`, id: item.id, items }, end }
  }
  // EXP-1279: a code-mode call is its own Script card, never a member of a
  // run (the way our own MCP calls are, EXP-948).
  if (item.kind !== `tool` || item.workflowId !== undefined || isScriptCall(item)) {
    return { row: { kind: `single`, item }, end: i }
  }
  // EXP-948: one of OURS opens a group of its own — a lone call is the single
  // row it always was, ≥2 of the SAME tool are one captioned `expRun`.
  if (isExpToolCall(item)) {
    const end = expToolRunEnd(feed, i)
    if (end === i) return { row: { kind: `single`, item }, end }
    return { row: { kind: `expRun`, id: item.id, items: feed.slice(i, end + 1) }, end }
  }
  const lane = item.subagentId
  let end = i
  while (
    end + 1 < feed.length &&
    feed[end + 1].kind === `tool` &&
    feed[end + 1].subagentId === lane &&
    feed[end + 1].workflowId === undefined &&
    // EXP-916: an edit BREAKS a command run and never joins it. EXP-948: so
    // does one of our own MCP calls.
    !isEditCall(feed[end + 1]) &&
    !isExpToolCall(feed[end + 1]) &&
    !isScriptCall(feed[end + 1])
  )
    end++
  if (end === i) return { row: { kind: `single`, item }, end }
  return {
    row: { kind: `toolRun`, id: item.id, items: feed.slice(i, end + 1) },
    end,
  }
}

/** EXP-916: the same projection over ONE lane's items — a subagent's fold and
 *  its conversation tab group exactly like the main transcript (edit runs into
 *  cards, command runs into "N tool calls"), minus the lane and ask handling
 *  the main feed does around them. */
export function groupLaneRows<
  T extends {
    id: number
    kind: string
    name?: string
    toolKind?: string
    subagentId?: string
    workflowId?: string
    detail?: string
    diff?: string
    settled?: boolean
    failed?: boolean
  },
>(items: readonly T[]): FeedRow<T>[] {
  const rows: FeedRow<T>[] = []
  for (let i = 0; i < items.length; i++) {
    const scan = scanToolRuns(items, i)
    if (scan.row) rows.push(scan.row)
    i = scan.end
  }
  return rows
}

/** EXP-850 §9: a question or plan waiting on the reader belongs at the BOTTOM
 *  of the transcript — the tool rows and prose an agent flushes after asking
 *  used to bury the card off screen. A stable partition: pending cards keep
 *  their relative order behind everything else, and a card that resolves
 *  returns to its natural position on the next projection. */
function hoistPendingCards<T extends { id: number; kind: string; resolved?: boolean }>(
  rows: FeedRow<T>[]
): FeedRow<T>[] {
  const pending: FeedRow<T>[] = []
  const rest: FeedRow<T>[] = []
  for (const row of rows) {
    if (rowIsPendingCard(row)) pending.push(row)
    else rest.push(row)
  }
  return pending.length === 0 ? rows : [...rest, ...pending]
}

/** A render row the session is BLOCKED on: an unresolved question card, or an
 *  ask group with at least one unresolved step. */
export function rowIsPendingCard<
  T extends { id: number; kind: string; resolved?: boolean },
>(row: FeedRow<T>): boolean {
  const pending = (item: T) => item.kind === `question` && item.resolved !== true
  if (row.kind === `ask`) return row.items.some(pending)
  if (row.kind === `single`) return pending(row.item)
  return false
}

// ── Transcript rhythm (EXP-787) ──────────────────────────────────────────────
// The space ABOVE a row, chosen from the row before it. ONE derivation,
// mirrored ×4 (desktop steer::feed, ExpCore AgentFeed, Android AgentFeed) and
// fed by the shared `transcript` token group.

/** What a transcript row weighs in the gap ladder: a sent user message
 *  (`turn`), agent prose and the cards that read like prose (`prose`), or the
 *  compact machine rows (`tool`). */
export type RowClass = `turn` | `prose` | `tool`

/** The ladder class of a render row. The trailing "Working…" indicator is not
 *  a feed row — the renderer passes `tool` for it directly. */
export function rowClass<T extends { id: number; kind: string }>(
  row: FeedRow<T>
): RowClass {
  if (
    row.kind === `toolRun` ||
    row.kind === `subagent` ||
    row.kind === `edits` ||
    row.kind === `expRun`
  )
    return `tool`
  if (row.kind === `ask`) return `prose`
  switch (row.item.kind) {
    case `user_message`:
      return `turn`
    case `api_error`:
      // An inline warning line reads with the prose around it. Mirrored ×4.
      return `prose`
    case `tool`:
    case `subagent`:
    case `permission`:
    // EXP-1324: a reasoning line is a Trace line like a tool's.
    case `thought`:
      return `tool`
    default:
      // narration, question, compaction and anything a newer publisher adds:
      // prose is the safe default — it never crowds an unknown row.
      return `prose`
  }
}

/** Which token a pairing lands on, `null` for the first rendered row. The
 *  renderer needs the NAME (it paints the matching `--transcript-gap-*` custom
 *  property) and the natives need the value, so the rule is derived once here
 *  and `transcriptGap` reads the number off it. */
export type TranscriptGapToken = `gapTurn` | `gapBlock` | `gapTool` | `gapDefault`

/** The ladder itself. Order matters: a user turn opens and closes a paragraph
 *  of its own, so it wins over every other pairing. */
export function transcriptGapToken(
  prev: RowClass | null,
  cur: RowClass
): TranscriptGapToken | null {
  if (prev === null) return null
  if (prev === `turn` || cur === `turn`) return `gapTurn`
  if (prev === `tool` && cur === `tool`) return `gapDefault`
  if (prev === `tool` || cur === `tool`) return `gapTool`
  return `gapBlock`
}

/** The gap above `cur`, given the row before it (`null` = the first rendered
 *  row, which gets none). */
export function transcriptGap(prev: RowClass | null, cur: RowClass): number {
  const token = transcriptGapToken(prev, cur)
  return token === null ? 0 : designTokens.transcript[token]
}

/** `subagent.agentType` when the desktop's hook payload carried none — old
 *  desktop builds also stamp it onto the COMPLETED edge, so it is a sentinel
 *  the label selection must skip past, never a type to prefer (EXP-350). */
export const SUBAGENT_FALLBACK_TYPE = `agent`

/** EXP-856: the contract `subagentStatus` a warning edge carries — a second
 *  copy of an agent that is still running (claude's `SendMessage` resumes a
 *  finished agent's transcript into a fresh process). Never a lifecycle
 *  state: the agent's own `started`/`completed` edges keep flowing. */
export const DUPLICATE_STATUS = `duplicate`

/** One subagent's summary for tab navigation (EXP-356). */
export interface SubagentSummary {
  subagentId: string
  agentType: string
  /** EXP-847: the spawning Agent call's description, when the publisher sent
   *  one — `subagentLabel` prefers it over `agentType`. */
  title?: string
  done: boolean
  detail?: string
  toolCount: number
  /** EXP-850 §3/§4: this agent belongs to a workflow card, which summarises
   *  it. EXP-1225: it is a tab like any other subagent — its rows live there. */
  workflowId?: string
  /** EXP-856: a SECOND copy of this agent started while the first was still
   *  running — the amber warning row's sentence, verbatim off the wire. */
  duplicateDetail?: string
}

/** EXP-847: what a subagent is CALLED on screen — the spawning call's
 *  description, falling back to the agent type (all a pre-EXP-847 publisher
 *  sends). Mirrored ×4 so the chips read the same everywhere. */
export function subagentLabel(summary: {
  agentType: string
  title?: string
}): string {
  const title = summary.title?.trim()
  return title ? title : summary.agentType
}

/** Every subagent seen in the feed, in first-appearance order, each summarized
 *  like its group row (EXP-356) — the session view renders one conversation
 *  tab per entry. */
export function collectSubagents<
  T extends {
    kind: string
    subagentId?: string
    agentType?: string
    title?: string
    status?: string
    detail?: string
    workflowId?: string
  },
>(feed: readonly T[]): SubagentSummary[] {
  const order: string[] = []
  const byId = new Map<string, T[]>()
  for (const item of feed) {
    const subagentId = subagentIdOf(item)
    if (subagentId === null) continue
    let bucket = byId.get(subagentId)
    if (!bucket) {
      bucket = []
      byId.set(subagentId, bucket)
      order.push(subagentId)
    }
    bucket.push(item)
  }
  return order.map((subagentId) => ({
    subagentId,
    ...summarizeSubagentRow(byId.get(subagentId) ?? []),
  }))
}

/** The tabs the strip actually shows (EXP-387): running subagents, plus the
 *  focused one even when done — a completion never yanks the user out of a
 *  conversation they are reading; the tab disappears once they click away.
 *  Completed runs stay readable via their inline group row in Main. */
export function visibleSubagentTabs(
  agents: readonly SubagentSummary[],
  selected: string | null
): SubagentSummary[] {
  // EXP-1225: a workflow's agents are tabs too (their lanes are the engine's
  // synthesized rows); the workflow card only summarises them.
  return agents.filter((a) => !a.done || a.subagentId === selected)
}

/** What a subagent group row displays (EXP-350) — one place for the label /
 *  status / detail selection so all clients can mirror it:
 *  - `agentType`: the first marker's real type — a later marker carrying the
 *    fallback (an old desktop's completed edge) can never degrade the label;
 *  - `title` (EXP-847): the first marker's non-empty description, what
 *    `subagentLabel` shows instead of the type;
 *  - `done`: any marker completed;
 *  - `detail`: the LATEST non-empty detail (the completed edge restates the
 *    freshest);
 *  - `toolCount`: the tool calls attributed to the subagent — the publisher's
 *    own `toolCalls` on a marker wins over the tool rows still in the feed
 *    (EXP-748: replay buffers evict subagent tool rows first, so the visible
 *    ones undercount), and the visible count wins when no marker reports. */
export function summarizeSubagentRow<
  T extends {
    kind: string
    agentType?: string
    title?: string
    status?: string
    detail?: string
    toolCalls?: number
    workflowId?: string
  },
>(
  items: readonly T[]
): {
  agentType: string
  title?: string
  done: boolean
  detail?: string
  toolCount: number
  workflowId?: string
  duplicateDetail?: string
} {
  const allMarkers = items.filter((i) => i.kind === `subagent`)
  // EXP-856: a `duplicate` edge is a WARNING about the agent, not a lifecycle
  // edge of it — its detail is the warning sentence, so it never overwrites
  // the agent's own detail line.
  const duplicates = allMarkers.filter((m) => m.status === DUPLICATE_STATUS)
  const markers = allMarkers.filter((m) => m.status !== DUPLICATE_STATUS)
  const types = markers
    .map((m) => m.agentType?.trim() ?? ``)
    .filter((t) => t !== ``)
  const reported = markers.reduce(
    (max, m) => (typeof m.toolCalls === `number` && m.toolCalls > max ? m.toolCalls : max),
    0
  )
  return {
    agentType:
      types.find((t) => t !== SUBAGENT_FALLBACK_TYPE) ??
      types[0] ??
      SUBAGENT_FALLBACK_TYPE,
    title: allMarkers.map((m) => m.title?.trim()).find((t) => t),
    done: markers.some((m) => m.status === `completed`),
    detail: [...markers].reverse().find((m) => m.detail?.trim())?.detail,
    toolCount: Math.max(items.filter((i) => i.kind === `tool`).length, reported),
    workflowId: allMarkers.map((m) => m.workflowId?.trim()).find((id) => id),
    duplicateDetail: [...duplicates].reverse().find((m) => m.detail?.trim())
      ?.detail,
  }
}

// ── Live agent config + usage (EXP-746) ──────────────────────────────────────
// The ACP engine publishes the agent's configuration and its context meter as
// LATEST-WINS STATE (relay `LATEST_WINS_KINDS`), never as feed rows — the
// `diff` precedent. The folds below are the ×4 rule home: iOS
// AgentFeed.applyConfigState/applyUsage, Android AgentFeed.kt, desktop
// feed.rs SessionConfig/SessionUsage.

/** One selectable value of a config option (`opus`, `high`). */
export interface SessionConfigValue {
  id: string
  label: string
}

/** One live option the engine publishes: what it is called, what it reads
 *  right now and what it can be switched to. `values` absent = read-only on
 *  this run. EXP-877: the composer footer reads the `model` option off this
 *  list (`sessionModel`) — nothing else renders one. */
export interface SessionConfigOption {
  id: string
  label?: string
  /** In force right now; blank/absent = the CLI's own default. */
  value?: string
  values?: { id: string; label: string }[]
}

/** One selectable session mode (`plan`, `acceptEdits`, …). */
export interface SessionConfigMode {
  id: string
  label: string
  description?: string
}

/** One command the AGENT itself advertises (ACP `available_commands_update`)
 *  — merged into the `/` menu behind the contract catalog. */
export interface SessionConfigCommand {
  name: string
  description: string
  hint?: string
}

/** EXP-746: the agent's live configuration — the modes it can switch to, the
 *  one in force and the commands it advertises. Latest-wins STATE, never a
 *  feed row (the `latestDiff` precedent). Mirrored ×4: iOS
 *  AgentSessionConfig, Android SessionConfigState, desktop feed.rs
 *  SessionConfig.
 *
 *  EXP-772 dropped `options` entirely; EXP-877 brings the LIST back (never
 *  the chip row): the composer footer's model picker reads the `model`
 *  option's value off it, and a publisher that sends none leaves it `[]`. */
export interface SessionConfigState {
  options: SessionConfigOption[]
  currentMode?: string
  modes: SessionConfigMode[]
  commands: SessionConfigCommand[]
}

/** EXP-746: the run's context window and spend as the engine last measured
 *  it. A TOKEN count, never a percent — the device's rate-limit windows
 *  (lib/agent-usage.ts) already own the 0-100 vocabulary. */
export interface SessionUsageState {
  contextUsed: number
  contextSize: number
  costUsd?: number
}

function isEventRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === `object` && value !== null && !Array.isArray(value)
}

/** A wire id: present, a string, non-blank. Machine fields are never
 *  trimmed — the publisher's id is what `set_mode` has to send back. */
function wireId(value: unknown): string | null {
  return typeof value === `string` && value.length > 0 ? value : null
}

function wireText(value: unknown): string {
  return typeof value === `string` ? value : ``
}

function parseConfigValues(
  value: unknown
): { id: string; label: string }[] | undefined {
  if (!Array.isArray(value)) return undefined
  const values: { id: string; label: string }[] = []
  for (const entry of value) {
    if (!isEventRecord(entry)) continue
    const id = wireId(entry.id)
    if (id === null) continue
    values.push({ id, label: wireText(entry.label) || id })
  }
  return values
}

/** Tolerant fold of a `config_state` event; `null` for an unusable payload —
 *  the caller then KEEPS the previous snapshot rather than blanking the mode
 *  chip. Mirrors AgentFeed.applyConfigState / applyActivityEvent's arm.
 *
 *  A payload has to carry at least ONE of the arrays to be a config state at
 *  all: an object with none of them is noise. */
export function parseConfigState(event: unknown): SessionConfigState | null {
  if (!isEventRecord(event)) return null
  if (
    !Array.isArray(event.modes) &&
    !Array.isArray(event.commands) &&
    !Array.isArray(event.options)
  ) {
    return null
  }
  const options: SessionConfigOption[] = []
  if (Array.isArray(event.options)) {
    for (const entry of event.options) {
      if (!isEventRecord(entry)) continue
      const id = wireId(entry.id)
      if (id === null) continue
      const option: SessionConfigOption = { id }
      const label = wireText(entry.label)
      if (label !== ``) option.label = label
      if (typeof entry.value === `string`) option.value = entry.value
      const values = parseConfigValues(entry.values)
      if (values) option.values = values
      options.push(option)
    }
  }
  const modes: SessionConfigMode[] = []
  if (Array.isArray(event.modes)) {
    for (const entry of event.modes) {
      if (!isEventRecord(entry)) continue
      const id = wireId(entry.id)
      if (id === null) continue
      const mode: SessionConfigMode = { id, label: wireText(entry.label) || id }
      if (typeof entry.description === `string`) {
        mode.description = entry.description
      }
      modes.push(mode)
    }
  }
  const commands: SessionConfigCommand[] = []
  if (Array.isArray(event.commands)) {
    for (const entry of event.commands) {
      if (!isEventRecord(entry)) continue
      const name = wireId(entry.name)
      if (name === null) continue
      const command: SessionConfigCommand = {
        name,
        description: wireText(entry.description),
      }
      if (typeof entry.hint === `string`) command.hint = entry.hint
      commands.push(command)
    }
  }
  const state: SessionConfigState = { options, modes, commands }
  const currentMode = wireId(event.currentMode)
  if (currentMode !== null) state.currentMode = currentMode
  return state
}

/** EXP-877: the model in force — the `model` option's value, or null when the
 *  run publishes none (a blank value reads as "the CLI's own default", which
 *  is also nothing to show). The composer footer's picker renders only while
 *  this is non-null. */
export function sessionModel(
  config: SessionConfigState | null | undefined
): string | null {
  const value = config?.options.find((option) => option.id === `model`)?.value
  return value === undefined || value === `` ? null : value
}

/** `null` for an unusable payload OR a zero `contextSize` ("unknown"). Unlike
 *  the config fold, a null here CLEARS the slot: a context meter is only
 *  worth showing while the engine is measuring one, and a stale bar beside a
 *  live run reads as current. */
export function parseSessionUsage(event: unknown): SessionUsageState | null {
  if (!isEventRecord(event)) return null
  const used = event.contextUsed
  const size = event.contextSize
  if (typeof used !== `number` || !Number.isFinite(used) || used < 0) return null
  if (typeof size !== `number` || !Number.isFinite(size) || size <= 0) return null
  const usage: SessionUsageState = {
    contextUsed: Math.round(used),
    contextSize: Math.round(size),
  }
  const cost = event.costUsd
  if (typeof cost === `number` && Number.isFinite(cost) && cost >= 0) {
    usage.costUsd = cost
  }
  return usage
}

/** EXP-1051: ONE attributed layer of the run's context window, as the device
 *  accounted for it before the first turn — the launcher's own prompt parts
 *  (`playbook`, `team`, `task`), what the agent CLI loads by itself (`base`,
 *  `tools`, `project`), each `measured` (a real token count) or `estimated`
 *  (chars / `contract.contextLayout.charsPerToken`). `key` is a contract
 *  `contextLayout.segments` key; `conversation` and `free` are NEVER on the
 *  wire — every client derives them from `usage` (`lib/context-layout.ts`). */
export interface ContextSegment {
  key: string
  tokens: number
  source: `measured` | `estimated`
  detail?: string
}

const CONTEXT_SEGMENT_KEYS = new Set(
  contract.contextLayout.segments.map((spec) => spec.key)
)
const CONTEXT_SEGMENT_SOURCES = new Set(contract.contextLayout.sources)

/** Fold a `context_layout` event. `null` for a payload that carries no
 *  `segments` ARRAY at all — the caller then keeps the previous layout
 *  standing (the `config_state` rule): the layers do not change mid-run, so a
 *  malformed frame is noise, never "the window emptied".
 *
 *  Tolerant per entry, in the ×4 order `lib/context-layout.ts` then renders
 *  in: an unknown key is dropped (a newer device naming a layer this build
 *  cannot label), a non-integer or negative count is dropped, the FIRST of a
 *  duplicate key wins, `detail` is cut to the contract's cap, and a missing or
 *  unknown `source` reads as `estimated` — the conservative claim. */
export function parseContextLayout(event: unknown): ContextSegment[] | null {
  if (!isEventRecord(event)) return null
  if (!Array.isArray(event.segments)) return null
  const out: ContextSegment[] = []
  const seen = new Set<string>()
  for (const entry of event.segments) {
    if (!isEventRecord(entry)) continue
    const key = entry.key
    if (typeof key !== `string` || !CONTEXT_SEGMENT_KEYS.has(key)) continue
    if (seen.has(key)) continue
    const tokens = entry.tokens
    if (typeof tokens !== `number` || !Number.isInteger(tokens) || tokens < 0) {
      continue
    }
    seen.add(key)
    const source =
      typeof entry.source === `string` && CONTEXT_SEGMENT_SOURCES.has(entry.source)
        ? (entry.source as ContextSegment[`source`])
        : `estimated`
    const segment: ContextSegment = { key, tokens, source }
    if (typeof entry.detail === `string` && entry.detail !== ``) {
      segment.detail = entry.detail.slice(0, contract.contextLayout.detailMax)
    }
    out.push(segment)
  }
  return out
}

/** EXP-784: the agent's rate-limit window as it last reported it — the
 *  fourth latest-wins slot beside `SessionUsageState` (`journal.rs`,
 *  `hub.ts` LATEST_WINS_KINDS, iOS `AgentFeed.applyRateLimit`, Android
 *  `AgentFeed.kt`, desktop `feed.rs` SessionRateLimit). `status` is the
 *  agent's own word (`allowed_warning`, `rejected`, …). */
export interface SessionRateLimitState {
  status: string
  /** Unix ms when the window resets, when the agent named one. */
  resetsAt?: number
  message?: string
}

/** EXP-784: the `rate_limit.status` values that CLEAR the slot. */
export function rateLimitClears(status: string): boolean {
  const trimmed = status.trim()
  return trimmed === `` || trimmed.toLowerCase() === `ok`
}

/** Fold a `rate_limit` event; `null` CLEARS the slot — for an empty/`ok`
 *  status (the agent is not limited any more) AND for an unusable payload:
 *  a stale "rate limited" banner beside a live run is the worse error. */
export function parseRateLimit(event: unknown): SessionRateLimitState | null {
  if (!isEventRecord(event)) return null
  const status = event.status
  if (typeof status !== `string` || rateLimitClears(status)) return null
  const state: SessionRateLimitState = { status: status.trim() }
  const resetsAt = event.resetsAt
  if (typeof resetsAt === `number` && Number.isFinite(resetsAt) && resetsAt >= 0) {
    state.resetsAt = resetsAt
  }
  const message = event.message
  if (typeof message === `string` && message.trim()) state.message = message.trim()
  return state
}

// ── Queued messages (EXP-861) ────────────────────────────────────────────────
// A message sent while the agent is mid-turn (or compacting) is held by the
// DEVICE and delivered when the turn ends; every client renders the queue in a
// strip above the composer. `kind: "queue"` is a latest-wins slot carrying the
// FULL queue (empty = clear), never a transcript row.

/** One unread message, as the person wrote it. EXP-873: `sent` = already
 *  handed to the agent (a mid-turn message claude folds in at its next tool
 *  boundary), awaiting its replay — no per-line revoke then, only a Stop
 *  takes it back; absent = still held on the device (a compaction is open). */
export interface QueuedMessage {
  id: string
  text: string
  sent?: true
}

/** The wire caps: at most 20 entries, ids ≤128 bytes, text ≤8192. */
export const QUEUE_MAX_MESSAGES = 20
const QUEUE_ID_MAX = 128
const QUEUE_TEXT_MAX = 8192

/** The strip's accessibility label — byte-identical ×4. */
export const QUEUE_STRIP_TITLE = `Queued`
/** The per-line X — byte-identical ×4. */
export const QUEUE_REMOVE_LABEL = `Remove from queue`

/** Fold a `queue` event — the FULL current queue, so an empty array clears the
 *  strip. Null = an unreadable payload (the slot then stands, the
 *  `background_tasks` rule). An entry without an id or with empty text is
 *  dropped: there is nothing to revoke, nothing to show. */
export function parseQueue(event: unknown): QueuedMessage[] | null {
  if (!isEventRecord(event)) return null
  // A frame with no `messages` at all clears the slot (latest-wins whole, as
  // on iOS and Android); a malformed value still leaves the slot untouched.
  if (event.messages === undefined) return []
  if (!Array.isArray(event.messages)) return null
  const messages: QueuedMessage[] = []
  for (const raw of event.messages) {
    if (messages.length >= QUEUE_MAX_MESSAGES) break
    if (!isEventRecord(raw)) continue
    const id = typeof raw.id === `string` ? raw.id.trim().slice(0, QUEUE_ID_MAX) : ``
    const text = typeof raw.text === `string` ? raw.text.slice(0, QUEUE_TEXT_MAX) : ``
    if (!id || !text.trim()) continue
    messages.push(raw.sent === true ? { id, text, sent: true } : { id, text })
  }
  return messages
}

/** The composer's ONE chip (EXP-772): the session mode. */
export interface ConfigChip {
  /** The literal `mode` — the chip row has a single member now. */
  id: string
  /** Its leading label ("Mode"). */
  label: string
  /** The mode id in force. */
  value: string
  /** What it currently reads ("Plan", CONFIG_DEFAULT_VALUE_LABEL). */
  valueLabel: string
  /** Every mode the run advertised; one entry = read-only. */
  values: SessionConfigValue[]
}

/** EXP-772: the mode chip, or `null` when the run advertises no modes (codex
 *  advertises none, so its composer draws nothing). Model, effort and the
 *  other option pickers left the mid-session UI entirely. */
export function modeChip(
  config: SessionConfigState | null | undefined
): ConfigChip | null {
  if (!config || config.modes.length === 0) return null
  const current = config.currentMode ?? ``
  const mode = config.modes.find((m) => m.id === current)
  return {
    id: `mode`,
    label: CONFIG_MODE_LABEL,
    value: current,
    valueLabel: mode?.label ?? (current || CONFIG_DEFAULT_VALUE_LABEL),
    values: config.modes.map((m) => ({ id: m.id, label: m.label })),
  }
}

/** EXP-847: the session header's READ-ONLY plan chip — the mode chip's label
 *  while the run is in PLAN mode, null otherwise. Never a control: EXP-790
 *  keeps mode a launch-time choice, so this only makes the state visible, and
 *  an approved `ExitPlanMode` clears `currentMode` and the chip with it. */
export function planModeChipLabel(
  config: SessionConfigState | null | undefined
): string | null {
  const chip = modeChip(config)
  return chip && chip.value === `plan` ? chip.valueLabel : null
}

// ── EXP-788: the composer answers the pending card ──────────────────────────

/** The option key a free-text answer rides when the card offers no free-text
 *  row of its own — the desktop mapper's `FREE_TEXT_KEY`: never a value, the
 *  typed reply is `answer.text`. */
export const FREE_TEXT_KEY = `text`

export interface AnswerableOption {
  key: string
  label: string
  freeText?: boolean
}

export interface AnswerableCard extends QuestionLike {
  options: AnswerableOption[]
  multiSelect: boolean
}

/** The ONE card the composer's free text answers: the newest active card
 *  (`activeQuestionIds`) whose answer is not already in flight — plan or
 *  question alike. Null = the composer sends an ordinary message. */
export function pendingAnswerable<
  T extends { id: number; kind: string; questionId?: string },
>(
  feed: readonly T[],
  activeIds: ReadonlySet<number>,
  states: AnswerStates
): Extract<T, { kind: `question` }> | null {
  for (let i = feed.length - 1; i >= 0; i--) {
    const item = feed[i]
    if (item.kind !== `question` || !activeIds.has(item.id)) continue
    if (isAnswerLocked(states[answerKey(item)])) continue
    return item as Extract<T, { kind: `question` }>
  }
  return null
}

/** EXP-820: does a card wait on THIS viewer, on the tab it is looking at?
 *  True is what HIDES the composer (the card is the whole input). Narrower
 *  than `activeQuestionIds` on purpose:
 *  - an id-less card (a desktop too old to publish wire ids) is unanswerable
 *    here, so it cannot take the composer away;
 *  - only the cards the visible tab RENDERS count — a subagent tab shows that
 *    agent's stream alone, so a card scoped elsewhere hides nothing there
 *    (the same `subagentIdOf` scoping `groupFeedRows` uses);
 *  - an answer whose ack timed out (`error`) re-enables the card but frees
 *    the composer: a `question_resolved` lost in a relay drop must not hide
 *    it for good.
 *  A locked card (`sending`/`acked`) stays pending — its resolution is due. */
export function hasPendingCard<
  T extends { id: number; kind: string; questionId?: string; subagentId?: string },
>(
  feed: readonly T[],
  activeIds: ReadonlySet<number>,
  states: AnswerStates,
  activeAgent: string | null
): boolean {
  return feed.some(
    (item) =>
      item.kind === `question` &&
      activeIds.has(item.id) &&
      item.questionId !== undefined &&
      subagentIdOf(item) === activeAgent &&
      states[answerKey(item)]?.status !== `error`
  )
}

/** What a typed reply to the pending card sends. A plan card has no free
 *  answer of its own: the reply picks "No, keep planning" (the LAST option,
 *  whose description says it sends the next message back to planning) and
 *  the text follows as that next message (`followUp`). A question rides its
 *  own free-text row when it has one, else the mapper's `text` key, with the
 *  reply as `answer.text`. Null when the card cannot take a typed reply. */
export interface FreeAnswer {
  keys: string[]
  labels: string[]
  text?: string
  /** Sent as an ordinary message right after the answer frame. */
  followUp?: string
}

export function freeAnswerFor(
  item: AnswerableCard,
  text: string
): FreeAnswer | null {
  const trimmed = text.trim()
  if (trimmed.length === 0) return null
  if (item.planMode === true) {
    if (item.options.length < 2) return null
    const reject = item.options[item.options.length - 1]
    return { keys: [reject.key], labels: [reject.label], followUp: trimmed }
  }
  const row = item.options.find((option) => option.freeText === true)
  return { keys: [row?.key ?? FREE_TEXT_KEY], labels: [trimmed], text: trimmed }
}

/** The number chip an option wears — `1`..`9` for the first nine, none past
 *  that (there is no key for a tenth). */
export const HOTKEY_MAX = 9

export function optionHotkey(index: number): string | null {
  return index >= 0 && index < HOTKEY_MAX ? String(index + 1) : null
}

/** The option a digit key selects, or null (`0`, a letter, past the end). */
export function optionForHotkey<T>(options: readonly T[], key: string): T | null {
  if (!/^[1-9]$/.test(key)) return null
  return options[Number(key) - 1] ?? null
}

// EXP-820: the free answer is typed INSIDE the card — a question's free-text
// row and a plan's reject row open an inline field in place; the composer is
// hidden while a card is pending. Copy hand-mirrored ×4 (desktop
// `steer_viewer`, iOS `QuestionCard`, Android `QuestionCard`).
/** The inline field under a question's "Type something." row. */
export const FREE_TEXT_PLACEHOLDER = `Type your answer…`
/** The inline field under a plan's "No, keep planning" row. */
export const PLAN_FEEDBACK_PLACEHOLDER = `Tell the agent what to change…`
/** The way back from an answered step being revisited to the step the ask
 *  is actually on. */
export const BACK_TO_CURRENT_STEP = `Back to current step`

/** EXP-820: whether picking `option` on `item` opens the inline field instead
 *  of answering at once — a question's free-text row, or a plan's reject
 *  (its LAST option, the one whose next message goes back to planning). */
export function opensInlineField(
  item: { planMode?: boolean; options: readonly { freeText?: boolean }[] },
  index: number
): boolean {
  const option = item.options[index]
  if (!option) return false
  if (option.freeText === true) return true
  return (
    item.planMode === true &&
    item.options.length >= 2 &&
    index === item.options.length - 1
  )
}

// ── EXP-846: the Exponential MCP tool row ───────────────────────────────────

/** One `expToolDisplay` row off the contract. */
export interface ExpToolDisplay {
  name: string
  /** EXP-862: the row's settings copy (the built-in tools list). */
  title: string
  blurb: string
  progressive: string
  done: string
  /** EXP-948: the same two captions for a RUN of consecutive calls to this
   *  tool, `{n}` = the member count (`expToolGroupCaption`). */
  progressiveMany: string
  doneMany: string
  subjectKey: string
  result: string
}

/** EXP-862: every built-in Exponential tool, as the MCP servers page lists
 *  them — contract title over a muted blurb, the raw wire name (`name`) only
 *  as the row's tooltip. Contract order, which is alphabetical by tool.
 *  Mirrored ×2 (desktop `steer::exp_tool::builtin_tools`). */
export function builtinExpTools(): {
  name: string
  title: string
  blurb: string
}[] {
  // EXP-1657: a retired row (`aliasOf`) only renders old transcripts.
  return contract.expToolDisplay.tools.filter((row) => !row.aliasOf).map((row) => ({
    name: `${contract.expToolDisplay.prefix}${row.name}`,
    title: row.title,
    blurb: row.blurb,
  }))
}

/** EXP-846: the Exponential MCP tool a call NAMES, or null for anything else.
 *  Mirrors the engine's `exp_tool_row` (`crates/engine/src/mapper.rs`): the
 *  contract PREFIX has to sit right in front of a known row name, whatever
 *  namespace an adapter put in front of THAT
 *  (`mcp__exponential__exponential_issues_create` on claude, the bare
 *  `exponential_issues_create` elsewhere) — which is what keeps another MCP
 *  server's `issues_create` out. */
export function expToolDisplay(
  name: string | null | undefined
): ExpToolDisplay | null {
  if (!name) return null
  const trimmed = name.trim()
  const prefix = contract.expToolDisplay.prefix
  for (const row of contract.expToolDisplay.tools) {
    if (trimmed.length <= row.name.length) continue
    if (!trimmed.endsWith(row.name)) continue
    if (trimmed.slice(0, trimmed.length - row.name.length).endsWith(prefix)) {
      return row as ExpToolDisplay
    }
  }
  return null
}

/** EXP-846: what an Exponential tool row READS — the contract's progressive
 *  caption while the call is in flight, its done caption once it settled. */
export function expToolCaption(
  display: ExpToolDisplay,
  settled: boolean
): string {
  return settled ? display.done : display.progressive
}

// ── EXP-785: the collapsed tool group's caption ─────────────────────────────

/** The `toolGroupSummary` input for a run of tool rows: a row from a
 *  pre-EXP-785 publisher (no kind) counts as `other`. */
export function toolGroupCaption(
  items: readonly {
    toolKind?: ToolKind
    detail?: string
    failed?: boolean
  }[]
): string {
  return toolGroupSummary(
    items.map((item) => ({
      kind: item.toolKind ?? `other`,
      detail: item.detail ?? null,
      failed: item.failed === true,
    }))
  )
}

// ── EXP-784: the rate-limit banner ──────────────────────────────────────────

/** `resetsAt` is unix MS on the wire; a publisher that sent SECONDS (any
 *  value that would land before 1973 read as ms) is scaled up. */
export function rateLimitResetsAtMs(resetsAt: number): number {
  return resetsAt < 1e11 ? resetsAt * 1000 : resetsAt
}

/** EXP-818: whether a rate-limit report is a WALL worth a banner. Claude
 *  files `allowed_warning` on every turn past ~75% of a window while it keeps
 *  working — the Usage sheet already shows that percentage, and a "rate
 *  limited" banner over a run that is visibly working was wrong. Only
 *  `rejected`, or a notice the agent itself wrote, is a banner. Desktop
 *  `rate_limit_is_wall` twin. */
export function rateLimitIsWall(state: SessionRateLimitState): boolean {
  return state.status.trim() === `rejected` || Boolean(state.message?.trim())
}

/** EXP-831: how long past its `resetsAt` a wall still renders. The engine
 *  clears the slot on the run's next activity or its next rate-limit event;
 *  until one of those arrives (and on a journal replayed after the fact) the
 *  clock is the only thing that can drop a banner whose reset has come and
 *  gone. One minute covers clock skew between the agent's stamp and ours. */
export const RATE_LIMIT_EXPIRY_GRACE_MS = 60_000

/** EXP-831: whether a wall's reset time has passed (by more than the grace).
 *  Byte-mirrored ×4 (desktop `steer::rate_limit_expired`, iOS
 *  `AgentFeed.rateLimitExpired`, Android `rateLimitExpired`). A wall with no
 *  reset time never expires by the clock. */
export function rateLimitExpired(state: SessionRateLimitState, now: Date): boolean {
  if (state.resetsAt === undefined) return false
  return now.getTime() - rateLimitResetsAtMs(state.resetsAt) > RATE_LIMIT_EXPIRY_GRACE_MS
}

/** The banner's two strings: the agent's own message (else `Rate limit
 *  reached`) and `resets in 2h 10m` (EXP-818: relative, the usage cards'
 *  countdown — a clock reading `00:00` looked like a zero) when a reset is
 *  known. `null` when the report is not a wall (`rateLimitIsWall`) or the
 *  wall's reset is behind us (`rateLimitExpired`, EXP-831 — a banner that
 *  outlived its own reset over a visibly working run). */
export function rateLimitBanner(
  state: SessionRateLimitState,
  now: Date = new Date()
): { text: string; resets: string | null } | null {
  if (!rateLimitIsWall(state) || rateLimitExpired(state, now)) return null
  const text = state.message ?? `Rate limit reached`
  const resets =
    state.resetsAt === undefined
      ? null
      : formatResetCountdown(new Date(rateLimitResetsAtMs(state.resetsAt)).toISOString(), now)
  return { text, resets }
}

/** FEED-61: what a wall is scoped to, said in the banner's muted caption. A
 *  usage window belongs to the ACCOUNT, so a model switch never lifts it —
 *  another account does (the pill beside it). Byte-identical ×4. */
export const RATE_LIMIT_ACCOUNT_NOTE = `per account`

/** The banner's muted caption: the countdown when a reset is known, then the
 *  scope — `resets in 2h 10m · per account`, or the bare note. ×4. */
export function rateLimitDetail(resets: string | null): string {
  return resets
    ? `${resets} · ${RATE_LIMIT_ACCOUNT_NOTE}`
    : RATE_LIMIT_ACCOUNT_NOTE
}


/** EXP-848: the agent's TURN state — the fifth latest-wins slot (`journal.rs`,
 *  `hub.ts` LATEST_WINS_KINDS, iOS/Android `AgentFeed`, desktop `feed.rs`).
 *  `started` = the agent is executing a turn; `ended` = the turn is over
 *  (end_turn, a cancel, a prompt error). Every client DEFAULTS to `ended`
 *  before any event arrives, so a run never pulses on arrival. */
export type TurnState = (typeof contract.turnState.values)[number]

/** Fold a `turn` event. An unreadable payload keeps the previous slot (the
 *  `config_state` rule): blanking to idle mid-turn would stop the working
 *  indicator over an agent that is still thinking. */
export function parseTurnState(event: unknown): TurnState | null {
  if (!isEventRecord(event)) return null
  const state = event.state
  if (typeof state !== `string`) return null
  const trimmed = state.trim()
  return (contract.turnState.values as readonly string[]).includes(trimmed)
    ? (trimmed as TurnState)
    : null
}

/** EXP-846: the preview the engine distils from an Exponential MCP tool's JSON
 *  result (`expToolDisplay`), folded onto the `tool` row by `tool_update`.
 *  Every field is optional — a result that carried none yields null. Phase 1
 *  PLUMBS it (wire → reducer → row); the custom rendering is a later phase. */
export interface ExpToolPreview {
  id?: string
  identifier?: string
  title?: string
  url?: string
  count?: number
  status?: string
  /** EXP-920: the entities the answer named, chip by chip — the engine's
   *  `toolResultPreview` distillation (contract `expToolPreview`). Absent on
   *  a pre-EXP-920 publisher, where the subject fields above still carry the
   *  one thing a row can chip. */
  refs?: EntityRef[]
}

/** The engine caps every preview string; the client re-clamps because the
 *  wire is a device's word, not ours. */
const PREVIEW_FIELD_MAX = 200

/** EXP-920: one ref off the wire — kind checked against the contract, every
 *  string re-clamped, `count` only meaningful on a `list`. Unknown kinds (a
 *  NEWER publisher) are dropped, never the whole preview. */
export function parseEntityRef(value: unknown): EntityRef | null {
  if (!isEventRecord(value)) return null
  const kind = value.kind
  const id = value.id
  if (typeof kind !== `string` || typeof id !== `string`) return null
  if (!(entityRefKinds as readonly string[]).includes(kind)) return null
  const trimmedId = id.trim()
  if (!trimmedId) return null
  const ref: EntityRef = {
    kind: kind as EntityRefKind,
    id: trimmedId.slice(0, PREVIEW_FIELD_MAX),
  }
  for (const key of [`identifier`, `title`] as const) {
    const raw = value[key]
    if (typeof raw !== `string`) continue
    const trimmed = raw.trim()
    if (trimmed) ref[key] = trimmed.slice(0, PREVIEW_FIELD_MAX)
  }
  const count = value.count
  if (typeof count === `number` && Number.isFinite(count) && count >= 0) {
    ref.count = Math.round(count)
  }
  return ref
}

export function parseToolPreview(value: unknown): ExpToolPreview | null {
  if (!isEventRecord(value)) return null
  const out: ExpToolPreview = {}
  for (const key of [`id`, `identifier`, `title`, `url`, `status`] as const) {
    const raw = value[key]
    if (typeof raw !== `string`) continue
    const trimmed = raw.trim()
    if (trimmed) out[key] = trimmed.slice(0, PREVIEW_FIELD_MAX)
  }
  const count = value.count
  if (typeof count === `number` && Number.isFinite(count) && count >= 0) {
    out.count = Math.round(count)
  }
  if (Array.isArray(value.refs)) {
    const refs = value.refs
      .map(parseEntityRef)
      .filter((ref): ref is EntityRef => ref !== null)
      .slice(0, contract.expToolPreview.maxRefs)
    if (refs.length > 0) out.refs = refs
  }
  return Object.keys(out).length > 0 ? out : null
}

/** EXP-848: THE "the agent is working right now" predicate — one copy per
 *  client (desktop `feed.rs`, iOS + Android `AgentFeed`), driving both the
 *  "Working…" footer and the composer's Stop glyph.
 *
 *  `running` alone is NOT it: a live run between turns is idle, which is why
 *  the turn slot exists (default `ended`, so nothing pulses before the first
 *  edge). The negatives are the four states that each own their own UI:
 *  a trailing question/plan, the synced `needs_input` flag, the usage wall
 *  (`blocked`) and a compaction strip. */
export function sessionIsWorking(input: {
  live: boolean
  sessionEnded: boolean
  turnState: TurnState
  awaitingInput: boolean
  needsInput: boolean
  blocked: boolean
  compacting: boolean
}): boolean {
  return (
    input.live &&
    !input.sessionEnded &&
    input.turnState === `started` &&
    !input.awaitingInput &&
    !input.needsInput &&
    !input.blocked &&
    !input.compacting
  )
}

// ── EXP-850: workflows, background tasks and the wait strip ─────────────────
// The steer wire gained two latest-wins kinds (`workflow`, keyed per id, and
// `background_tasks`) plus a `wait` tool kind. The folds live here so the
// store stays a reducer and every projection is unit tested; the ×4 rule
// homes are `crates/steer/src/workflow.rs`, iOS `AgentFeed` and Android
// `AgentFeed.kt`. Nothing below is ever a feed ROW: a workflow patches onto
// the `tool` row that spawned it (same id) and the tasks live in a slot.

/** Every string on a workflow card is cut by the publisher at this length;
 *  the client re-clamps because the wire is a device's word, not ours. */
const WORKFLOW_TEXT_MAX = contract.steerWorking.previewMax

/** One phase of a workflow (`task_progress` `workflow_phase` entries). */
export interface WorkflowPhase {
  index: number
  title: string
}

/** A workflow agent's lifecycle, the contract's `workflowAgentState`. */
export type WorkflowAgentState = `queued` | `running` | `done` | `error`

export const WORKFLOW_AGENT_STATES: readonly WorkflowAgentState[] = [
  `queued`,
  `running`,
  `done`,
  `error`,
]

/** One row of the card: what the agent is called, where it runs and what it
 *  has produced so far. Everything past `index`/`state` is optional — a
 *  queued agent reports nothing but its label. */
export interface WorkflowAgent {
  index: number
  label?: string
  phaseIndex?: number
  agentId?: string
  model?: string
  state: WorkflowAgentState
  tokens?: number
  toolCalls?: number
  durationMs?: number
  lastTool?: string
  lastToolSummary?: string
  resultPreview?: string
  error?: string
}

/** The contract's `workflowStatus`. */
export type WorkflowStatus = `running` | `completed` | `failed` | `stopped`

export const WORKFLOW_STATUSES: readonly WorkflowStatus[] = [
  `running`,
  `completed`,
  `failed`,
  `stopped`,
]

/** A `workflow` event, folded. `id` is the spawning `Workflow` tool call's
 *  id — the key the card is patched onto its tool row by. */
export interface WorkflowState {
  id: string
  name: string
  description?: string
  status: WorkflowStatus
  phases: WorkflowPhase[]
  agents: WorkflowAgent[]
  summary?: string
  at?: number
}

/** The contract's `backgroundTaskKind`. */
export type BackgroundTaskKind = `shell` | `workflow` | `agent` | `other`

export const BACKGROUND_TASK_KINDS: readonly BackgroundTaskKind[] = [
  `shell`,
  `workflow`,
  `agent`,
  `other`,
]

/** One row of the strip above the composer — a shell command, a workflow or
 *  an agent the CLI is running in the background. */
export interface BackgroundTask {
  id: string
  kind: BackgroundTaskKind
  description: string
  toolId?: string
  /** EXP-1324: epoch ms the device saw it start (wire `startedAt`); the
   *  store fills a missing one with the moment this client first saw the
   *  id, so the Queue's elapsed time never restarts on a republish. */
  startedAt?: number
}

function clampText(value: unknown): string | undefined {
  if (typeof value !== `string`) return undefined
  const trimmed = value.trim()
  return trimmed ? trimmed.slice(0, WORKFLOW_TEXT_MAX) : undefined
}

function wireCount(value: unknown): number | undefined {
  return typeof value === `number` && Number.isFinite(value) && value >= 0
    ? Math.round(value)
    : undefined
}

function wireIndex(value: unknown): number | undefined {
  return typeof value === `number` && Number.isFinite(value)
    ? Math.round(value)
    : undefined
}

/** Fold a `workflow` event. Null = a payload without the two fields the card
 *  cannot be drawn without (its id and its name); everything else degrades to
 *  a missing line rather than to a dropped card, because a newer publisher
 *  may well send fields this build does not know. An unreadable `status` reads
 *  as `running`: a card that is still moving is the safe guess, and the
 *  terminal frame that follows corrects it. */
export function parseWorkflow(event: unknown): WorkflowState | null {
  if (!isEventRecord(event)) return null
  const id = wireId(event.id)
  const name = clampText(event.name)
  if (!id || !name) return null
  const status = typeof event.status === `string` ? event.status.trim() : ``
  const phases: WorkflowPhase[] = []
  if (Array.isArray(event.phases)) {
    for (const raw of event.phases) {
      if (!isEventRecord(raw)) continue
      const index = wireIndex(raw.index)
      const title = clampText(raw.title)
      if (index === undefined || !title) continue
      phases.push({ index, title })
    }
  }
  const agents: WorkflowAgent[] = []
  if (Array.isArray(event.agents)) {
    for (const raw of event.agents) {
      if (!isEventRecord(raw)) continue
      const index = wireIndex(raw.index)
      if (index === undefined) continue
      const state = typeof raw.state === `string` ? raw.state.trim() : ``
      agents.push({
        index,
        label: clampText(raw.label),
        phaseIndex: wireIndex(raw.phaseIndex),
        agentId: wireId(raw.agentId) ?? undefined,
        model: clampText(raw.model),
        state: (WORKFLOW_AGENT_STATES as readonly string[]).includes(state)
          ? (state as WorkflowAgentState)
          : `queued`,
        tokens: wireCount(raw.tokens),
        toolCalls: wireCount(raw.toolCalls),
        durationMs: wireCount(raw.durationMs),
        lastTool: clampText(raw.lastTool),
        lastToolSummary: clampText(raw.lastToolSummary),
        resultPreview: clampText(raw.resultPreview),
        error: clampText(raw.error),
      })
    }
  }
  return {
    id,
    name,
    description: clampText(event.description),
    status: (WORKFLOW_STATUSES as readonly string[]).includes(status)
      ? (status as WorkflowStatus)
      : `running`,
    phases,
    agents,
    summary: clampText(event.summary),
    at: wireCount(event.at),
  }
}

/** The contract's `taskListStatus`. */
export type TaskListStatus = `pending` | `in_progress` | `completed`

export const TASK_LIST_STATUSES: readonly TaskListStatus[] = [
  `pending`,
  `in_progress`,
  `completed`,
]

/** The relay's `TASK_LIST_MAX`; re-applied because the wire is a device's
 *  word, not ours. */
export const TASK_LIST_MAX = 50

/** EXP-927: one entry of the agent's OWN task list (claude's TodoWrite /
 *  Task* list, codex's plan) — the bottom strip's first block. */
export interface TaskListEntry {
  content: string
  status: TaskListStatus
}

/** Fold a `task_list` event — the FULL list in order. Null = an unreadable
 *  payload (the slot then stands). An entry with no text is dropped; an
 *  unknown status reads as `pending`. */
export function parseTaskList(event: unknown): TaskListEntry[] | null {
  if (!isEventRecord(event)) return null
  if (!Array.isArray(event.entries)) return null
  const entries: TaskListEntry[] = []
  for (const raw of event.entries) {
    if (entries.length >= TASK_LIST_MAX) break
    if (!isEventRecord(raw)) continue
    const content = clampText(raw.content)
    if (!content) continue
    const status = typeof raw.status === `string` ? raw.status.trim() : ``
    entries.push({
      content,
      status: (TASK_LIST_STATUSES as readonly string[]).includes(status)
        ? (status as TaskListStatus)
        : `pending`,
    })
  }
  return entries
}

/** EXP-927 (wire doc §2c): what the COLLAPSED task-list line says, or null
 *  when the block is hidden — no entries, or every one completed. `current` =
 *  the first `in_progress` entry, else the first `pending` one. ×4: desktop
 *  `session_rows::task_list_summary`, iOS/Android `AgentFeed.taskListSummary`. */
export interface TaskListSummary {
  current: string
  completed: number
  total: number
}

export function taskListSummary(
  entries: readonly TaskListEntry[]
): TaskListSummary | null {
  const open = entries.filter((entry) => entry.status !== `completed`)
  if (open.length === 0) return null
  const current =
    open.find((entry) => entry.status === `in_progress`) ?? open[0]
  return {
    current: current.content,
    completed: entries.length - open.length,
    total: entries.length,
  }
}

/** Fold a `background_tasks` event — the FULL current list, so an empty array
 *  closes the strip. Null = an unreadable payload (the slot then stands). */
export function parseBackgroundTasks(event: unknown): BackgroundTask[] | null {
  if (!isEventRecord(event)) return null
  if (!Array.isArray(event.tasks)) return null
  const tasks: BackgroundTask[] = []
  for (const raw of event.tasks) {
    if (!isEventRecord(raw)) continue
    const id = wireId(raw.id)
    const description = clampText(raw.description)
    if (!id || !description) continue
    const kind = typeof raw.kind === `string` ? raw.kind.trim() : ``
    tasks.push({
      id,
      kind: (BACKGROUND_TASK_KINDS as readonly string[]).includes(kind)
        ? (kind as BackgroundTaskKind)
        : `other`,
      description,
      toolId: wireId(raw.toolId) ?? undefined,
      ...(typeof raw.startedAt === `number` &&
      Number.isFinite(raw.startedAt) &&
      raw.startedAt > 0
        ? { startedAt: Math.round(raw.startedAt) }
        : {}),
    })
  }
  return tasks
}

/** EXP-1324: stamp each task with a start — the wire's, else the first time
 *  this client saw its id (`firstSeen`, kept across frames by the caller and
 *  pruned to the live ids here). */
export function stampBackgroundStarts(
  tasks: readonly BackgroundTask[],
  firstSeen: Map<string, number>,
  now: number
): BackgroundTask[] {
  const live = new Set(tasks.map((task) => task.id))
  for (const id of [...firstSeen.keys()]) if (!live.has(id)) firstSeen.delete(id)
  return tasks.map((task) => {
    if (task.startedAt !== undefined) {
      firstSeen.set(task.id, task.startedAt)
      return task
    }
    const seen = firstSeen.get(task.id) ?? now
    firstSeen.set(task.id, seen)
    return { ...task, startedAt: seen }
  })
}

/** The newest workflow that is still running, or null — the caption source
 *  (§5) and what makes a card's agents non-steerable (§3). */
export function runningWorkflow(
  workflows: readonly WorkflowState[]
): WorkflowState | null {
  let latest: WorkflowState | null = null
  for (const workflow of workflows) {
    if (workflow.status !== `running`) continue
    latest = workflow
  }
  return latest
}

// ── The Work card's inputs (EXP-1240, EXP-1259 D12) ─────────────────────────
// The card's MODEL is the contract's `workCard()` (fixture `work-card.json`
// ×4); these only turn this client's folded state into its input, and map a
// lane the card names back to the agent behind it.

/** A workflow's agents grouped the way `workCard` groups them: the declared
 *  phases by index, each one's agents by index, then the agents outside
 *  every declared phase as a trailing `Agents` phase. Position N here is
 *  segment N on the card. */
export function workflowPhaseGroups(
  workflow: Pick<WorkflowState, `phases` | `agents`>
): { index: number | null; title: string; agents: WorkflowAgent[] }[] {
  const agents = [...workflow.agents].sort((a, b) => a.index - b.index)
  const declared = [...workflow.phases].sort((a, b) => a.index - b.index)
  const groups: { index: number | null; title: string; agents: WorkflowAgent[] }[] =
    declared.map((phase) => ({
      index: phase.index,
      title: phase.title.trim() || `${WORK_CARD_COPY.phase} ${phase.index}`,
      agents: agents.filter((agent) => agent.phaseIndex === phase.index),
    }))
  const known = new Set(declared.map((phase) => phase.index))
  const loose = agents.filter(
    (agent) => agent.phaseIndex === undefined || !known.has(agent.phaseIndex)
  )
  if (loose.length > 0) {
    groups.push({ index: null, title: WORK_CARD_COPY.loosePhase, agents: loose })
  }
  return groups
}

/** The longest settled lane of a phase: its wall time, the phases running
 *  one after the other. */
function phaseSpanMs(agents: readonly WorkflowAgent[]): number | null {
  let span: number | null = null
  for (const agent of agents) {
    if (agent.durationMs !== undefined) span = Math.max(span ?? 0, agent.durationMs)
  }
  return span
}

/** The workflow's elapsed time. The wire carries no start, so it is the sum
 *  of its phases' spans (they run in sequence); null before any lane
 *  settled. */
export function workflowElapsedMs(
  workflow: Pick<WorkflowState, `phases` | `agents`>
): number | null {
  let total: number | null = null
  for (const group of workflowPhaseGroups(workflow)) {
    const span = phaseSpanMs(group.agents)
    if (span !== null) total = (total ?? 0) + span
  }
  return total
}

/** A workflow's Work card. */
export function workflowWorkCard(workflow: WorkflowState): WorkCard {
  return workCard({
    kind: `workflow`,
    name: workflow.name,
    status: workflow.status,
    phases: workflow.phases,
    agents: workflow.agents.map((agent) => ({
      index: agent.index,
      label: agent.label ?? null,
      phaseIndex: agent.phaseIndex ?? null,
      model: agent.model ?? null,
      state: agent.state,
      durationMs: agent.durationMs ?? null,
    })),
    elapsedMs: workflowElapsedMs(workflow),
  })
}

/** One lane line, the card's own wording (`workCard`'s lanes). */
function workflowLane(agent: WorkflowAgent): WorkCardLane {
  const label = (agent.label ?? ``).trim()
  const settled = agent.state === `done` || agent.state === `error`
  return {
    label: label || `${WORK_CARD_COPY.agent} ${agent.index}`,
    model: workModelLabel(agent.model),
    state: agent.state,
    duration:
      settled && agent.durationMs !== undefined
        ? workDurationLong(agent.durationMs)
        : null,
  }
}

/** The phases a card's leading folded row stands for, spelled out for its
 *  in-place expansion (the model drops their lanes). Empty when nothing
 *  folded. */
export function workflowFoldedPhases(
  workflow: WorkflowState,
  card: WorkCard
): { title: string; duration: string | null; lanes: WorkCardLane[] }[] {
  if (card.rows[0]?.type !== `folded`) return []
  const count = card.segments.length - (card.rows.length - 1)
  return workflowPhaseGroups(workflow)
    .slice(0, count)
    .map((group) => {
      const span = phaseSpanMs(group.agents)
      return {
        title: group.title,
        duration: span === null ? null : workDurationShort(span),
        lanes: group.agents.map(workflowLane),
      }
    })
}

/** The agent behind a lane the card named (`WorkCardLaneTarget`: phase
 *  position, lane position), or null. */
export function workflowLaneAgent(
  workflow: Pick<WorkflowState, `phases` | `agents`>,
  target: { phase: number; lane: number }
): WorkflowAgent | null {
  const group = workflowPhaseGroups(workflow)[target.phase]
  if (!group) return null
  // #EXP-2630: a running or failed phase lists its capped lanes; a done
  // phase's lanes open in place under the folded row, every one.
  const settled = group.agents.length > 0 && group.agents.every((agent) => agent.state === `done` || agent.state === `error`)
  const done = settled && !group.agents.some((agent) => agent.state === `error`)
  const lanes = done ? group.agents : workCardShownAgents(group.agents)
  return lanes[target.lane] ?? null
}

/** The agent's own task list as a Work card. */
export function taskListWorkCard(entries: readonly TaskListEntry[]): WorkCard {
  return workCard({ kind: `tasks`, tasks: entries })
}

/** A subagent (its group of feed items) as a Work card. */
export function subagentWorkCard(summary: {
  agentType: string
  title?: string
  done: boolean
  toolCount: number
}): WorkCard {
  return workCard({
    kind: `subagent`,
    title: subagentLabel(summary),
    state: summary.done ? `done` : `running`,
    toolCalls: summary.toolCount,
  })
}

/** §1/§2 — the strip directly above the composer: one line per background
 *  task, then one per OPEN (unsettled) `wait` tool row. Empty = no strip.
 *  EXP-927: a task of kind `agent` is a SUBAGENT, and a subagent is a
 *  conversation tab — the strip never lists it. */
export interface BackgroundStripLine {
  kind: `task` | `wait`
  /** A stable React key: the task id, or the wait row's feed id. */
  key: string
  text: string
}

export function backgroundStripLines(input: {
  backgroundTasks?: readonly BackgroundTask[] | null
  feed: readonly {
    id: number
    kind: string
    name?: string
    detail?: string
    toolKind?: ToolKind
    settled?: boolean
  }[]
}): BackgroundStripLine[] {
  const lines: BackgroundStripLine[] = (input.backgroundTasks ?? [])
    .filter((task) => task.kind !== `agent`)
    .map((task) => ({
      kind: `task` as const,
      key: `task:${task.id}`,
      text: task.description,
    }))
  for (const item of input.feed) {
    if (item.kind !== `tool` || item.toolKind !== `wait`) continue
    if (item.settled === true) continue
    const subject = item.detail?.trim() || item.name?.trim()
    if (!subject) continue
    lines.push({
      kind: `wait`,
      key: `wait:${item.id}`,
      text: `Waiting on ${subject}`,
    })
  }
  return lines
}

/** EXP-1321/1324: THE Queue at the bottom of the transcript — the agent's
 *  task list, the CLI's background tasks (never an agent) and every OPEN
 *  `wait` tool row, as the contract's `taskQueue` (fixture `task-queue.json`
 *  ×4). Replaces `backgroundStripLines` + the tasks Work card. */
export function sessionTaskQueue(input: {
  taskList: readonly TaskListEntry[]
  backgroundTasks?: readonly BackgroundTask[] | null
  feed: readonly {
    id: number
    kind: string
    name?: string
    detail?: string
    toolKind?: ToolKind
    settled?: boolean
  }[]
  now: number
}): TaskQueue | null {
  const waits: { id: string; subject: string }[] = []
  for (const item of input.feed) {
    if (item.kind !== `tool` || item.toolKind !== `wait`) continue
    if (item.settled === true) continue
    waits.push({
      id: String(item.id),
      subject: item.detail?.trim() || item.name?.trim() || ``,
    })
  }
  return taskQueue({
    tasks: input.taskList,
    backgroundTasks: (input.backgroundTasks ?? []).map((task) => ({
      id: task.id,
      kind: task.kind,
      description: task.description,
      startedAt: task.startedAt ?? null,
    })),
    waits,
    now: input.now,
  })
}

/** EXP-1324: a subagent's wall time off its lifecycle edges' `at` stamps —
 *  the first `started` edge to the last `completed` one, or to `now` while
 *  it runs. Null without a start stamp (an older publisher). */
export function subagentDurationMs(
  items: readonly { kind: string; status?: string; at?: number }[],
  now: number
): number | null {
  let startedAt: number | null = null
  let endedAt: number | null = null
  for (const item of items) {
    if (item.kind !== `subagent` || typeof item.at !== `number`) continue
    if (item.status === `started` && startedAt === null) startedAt = item.at
    if (item.status === `completed`) endedAt = item.at
  }
  if (startedAt === null) return null
  return Math.max(0, (endedAt ?? now) - startedAt)
}

/** EXP-850 §3: the workflow cards this client holds whose `Workflow` tool row
 *  is NOT among the rendered rows — evicted by the feed's byte budget, or
 *  simply above the window (`steerFeed.window`). The card is the only place a
 *  running workflow's agents and its duplicate warnings are shown, so it may
 *  not vanish with its row: the renderer appends one card per id returned
 *  here at the TAIL of the transcript (Android `orphanWorkflows`).
 *
 *  Order is the `workflows` map's own (insertion = first frame seen). */
export function orphanWorkflowIds<
  T extends { id: number; kind: string; workflowId?: string },
>(
  rows: readonly FeedRow<T>[],
  workflows: ReadonlyMap<string, unknown>
): string[] {
  if (workflows.size === 0) return []
  const shown = new Set<string>()
  for (const row of rows) {
    const items = row.kind === `single` ? [row.item] : row.items
    for (const item of items) {
      if (item.kind === `tool` && item.workflowId) shown.add(item.workflowId)
    }
  }
  return [...workflows.keys()].filter((id) => !shown.has(id))
}

/** EXP-850 §3/§4: the workflow card a subagent's rows belong INSIDE — its
 *  agents' runs and the `duplicate` warnings tagged with its id render there,
 *  never as loose rows in the transcript.
 *
 *  `null` when this client holds no such card (the frame never arrived, or it
 *  was dropped): the edge then keeps its ORDINARY subagent group row, with the
 *  duplicate warning inline on it — a warning nobody can see is the one thing
 *  EXP-856 exists to prevent. Android `nestWorkflowRows` is the same rule. */
export function nestedWorkflowId(
  edge: { subagentId?: string; workflowId?: string },
  workflowAgents: ReadonlyMap<string, string>,
  workflows: ReadonlyMap<string, unknown>
): string | null {
  const id =
    edge.workflowId ??
    (edge.subagentId === undefined
      ? undefined
      : workflowAgents.get(edge.subagentId))
  if (id === undefined) return null
  return workflows.has(id) ? id : null
}

/** EXP-856 §4: the subagents that belong to a workflow, by id — their edges
 *  nest under the card instead of standing as group rows (EXP-1225: their
 *  rows are their tab's). */
export function workflowSubagentIds(
  feed: readonly { kind: string; subagentId?: string; workflowId?: string }[]
): Map<string, string> {
  const byId = new Map<string, string>()
  for (const item of feed) {
    if (item.kind !== `subagent`) continue
    const subagentId = item.subagentId
    const workflowId = item.workflowId
    if (!subagentId || !workflowId) continue
    if (!byId.has(subagentId)) byId.set(subagentId, workflowId)
  }
  return byId
}

// ── Code mode (EXP-1279, EXP-1259 D13) ───────────────────────────────────────

/** The settled call's code-mode log (`tool_update.script`, the engine's
 *  distillation of codemode's `_meta` call log): the calls in order (capped
 *  at `logCap`), the TOTAL the script made, its wall time and the script
 *  itself when the publisher sent it. */
export interface ScriptLog {
  count?: number
  elapsedMs?: number
  calls: ScriptCall[]
  source?: string
}

export const SCRIPT_TOOL_SUFFIX = scriptCardSpec.toolNameSuffix
const SCRIPT_LOG_CAP = scriptCardSpec.logCap
const SCRIPT_TEXT_MAX = 200
/** The source is cut like a command's output by the publisher (bytes, so
 *  this cap in UTF-16 units never cuts what the wire accepted). */
const SCRIPT_SOURCE_MAX = contract.steerFeed.toolOutputMaxBytes

/** Codex titles the same call `mcp.codemode.exec` (wire doc §1b). */
const SCRIPT_TOOL_SUFFIX_CODEX = `codemode.exec`

/** A code-mode `exec` call: contract toolKind `script`, or (a publisher that
 *  predates the kind) a tool whose name ends in `codemode__exec` (claude) or
 *  `codemode.exec` (codex). */
export function isScriptCall(item: {
  kind: string
  name?: string
  toolKind?: string
}): boolean {
  if (item.kind !== `tool`) return false
  if (item.toolKind === `script`) return true
  const name = item.name?.trim() ?? ``
  return (
    name.endsWith(SCRIPT_TOOL_SUFFIX) || name.endsWith(SCRIPT_TOOL_SUFFIX_CODEX)
  )
}

/** Fold a wire `script` log. Null = nothing usable; a malformed call is
 *  dropped, never the log. */
export function parseScriptLog(value: unknown): ScriptLog | null {
  if (!isEventRecord(value)) return null
  const calls: ScriptCall[] = []
  if (Array.isArray(value.calls)) {
    for (const raw of value.calls) {
      if (calls.length >= SCRIPT_LOG_CAP) break
      if (!isEventRecord(raw)) continue
      const tool = typeof raw.tool === `string` ? raw.tool.trim() : ``
      if (!tool) continue
      const subject =
        typeof raw.subject === `string` && raw.subject.trim()
          ? raw.subject.trim().slice(0, SCRIPT_TEXT_MAX)
          : null
      calls.push({
        tool: tool.slice(0, SCRIPT_TEXT_MAX),
        subject,
        ok: raw.ok !== false,
        ms: wireCount(raw.ms) ?? null,
      })
    }
  }
  const log: ScriptLog = { calls }
  const count = wireCount(value.count)
  if (count !== undefined) log.count = count
  const elapsed = wireCount(value.elapsedMs)
  if (elapsed !== undefined) log.elapsedMs = elapsed
  if (typeof value.source === `string` && value.source.trim()) {
    log.source = value.source.slice(0, SCRIPT_SOURCE_MAX)
  }
  return calls.length > 0 || count !== undefined || elapsed !== undefined || log.source
    ? log
    : null
}

/** The Script card's input for one tool row. Without a log (an older
 *  codemode) it is the bare "Ran a script". */
export function scriptCardInput(item: {
  settled?: boolean
  script?: ScriptLog
  diff?: string
}): ScriptCardInput {
  return {
    running: item.settled !== true,
    count: item.script?.count ?? null,
    calls: item.script?.calls ?? null,
    elapsedMs: item.script?.elapsedMs ?? null,
    diff: item.diff ?? null,
  }
}


/** #EXP-1772 (transcript-grouping.json MARKER): the rows the feed draws. A
 *  system input (a schedule or event firing, a PR or session status line)
 *  stays only right above the agent's reply to it (`markersShown`); a blank
 *  narration draws nothing. #EXP-1873 + #FEED-317 (`feedRows`): a quiet
 *  schedule tick (the agent called quiet and said nothing visible; its work
 *  folds in) is ONE line, consecutive ones collapse onto the last: its row
 *  carries `checkIns` (the count) and `checkInTimes` (each tick's `at`,
 *  oldest first). Runs BEFORE the transcript layout, so a hidden row never
 *  breaks a group. */
export function shownFeedRows<
  T extends { id: number; kind: string; text?: string; name?: string; subagentId?: string; workflowId?: string; at?: number }
>(rows: readonly FeedRow<T>[]): FeedRow<T & { checkIns?: number; checkInTimes?: (number | null)[] }>[] {
  const kinds: FeedRowRole[] = rows.map((row) => {
    // #FEED-317: a run of the agent's tool calls is its work; the edits
    // card, a run of `show` calls (cards) and an ask are drawn output.
    if (row.kind === `toolRun` || row.kind === `subagent`) return `work`
    if (row.kind === `expRun`) return row.items.some((item) => isShowCall(item.name)) ? `other` : `work`
    if (row.kind !== `single`) return `other`
    const item = row.item
    if (item.kind === `user_message`) {
      const input = feedInput(item.text ?? ``)
      // #FEED-254: another session's relayed line with a blank body draws nothing.
      if ((input?.kind === `relay` || input?.kind === `member`) && isBlankText(input.body)) return `blank`
      if (input?.kind !== `marker`) return `input`
      return input.key === `schedule` ? `schedule` : `marker`
    }
    if (item.kind === `narration`) return isBlankText(item.text) ? `blank` : `reply`
    if (item.kind === `tool`) {
      if (traceNotice(item.name)) return `quiet`
      return item.workflowId || isShowCall(item.name) ? `other` : `work`
    }
    if (item.kind === `thought` || item.kind === `subagent`) return `work`
    return `other`
  })
  const shown = feedRows(kinds)
  return rows.flatMap((row, index) => {
    const drawn = shown[index]!
    if (drawn === false) return []
    if (drawn === true || row.kind !== `single`) return [row]
    const checkInTimes = checkInTicks(kinds, index, drawn).map((tick) => {
      const at = rows[tick]
      return at?.kind === `single` ? (at.item.at ?? null) : null
    })
    return [{ kind: `single` as const, item: { ...row.item, checkIns: drawn, checkInTimes } }]
  })
}

/** #FEED-317: an `exponential_show` call posts a card: drawn output, never
 *  work a quiet tick folds away. */
function isShowCall(name: string | undefined): boolean {
  return expToolDisplay(name)?.name === `show`
}

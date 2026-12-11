import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import editCardCases from "@exp/domain-contract/fixtures/feed/edit-cards.json" with { type: "json" }
import expToolGroupCases from "@exp/domain-contract/fixtures/feed/exp-tool-groups.json" with { type: "json" }
import { expToolGroupCaption } from "@exp/domain-contract/exp-tool-group"
import {
  editCard,
  renderEditCard,
  type EditCardFeedItem,
} from "@exp/domain-contract/edit-card"
import {
  ackAnswer,
  activeQuestionIds,
  mergeNarrationFragment,
  expToolCaption,
  builtinExpTools,
  expToolDisplay,
  lastToolLine,
  modeChip,
  parseConfigState,
  planModeChipLabel,
  sessionModel,
  parseRateLimit,
  parseContextLayout,
  parseSessionUsage,
  parseToolKind,
  parseToolPreview,
  parseTurnState,
  rateLimitClears,
  sessionIsWorking,
  subagentLabel,
  feedItemBytes,
  isSubagentScoped,
  TOOL_KINDS,
  answerKey,
  applyQuestionResolved,
  askStepperView,
  beginAnswer,
  clearAnswer,
  collectSubagents,
  consumeEcho,
  createActivityCoalescer,
  failAnswer,
  groupFeedRows,
  shownFeedRows,
  groupLaneRows,
  liveToolRowId,
  hasPendingCard,
  isAnswerLocked,
  looksLikeMarkdown,
  pushEcho,
  takeQueuedEchoes,
  resumesAfterCompaction,
  rowClass,
  subagentIdOf,
  summarizeSubagentRow,
  spliceBeforeQuestion,
  transcriptGap,
  upsertQuestion,
  visibleSubagentTabs,
  COMPACTION_TIMEOUT_MS,
  ECHO_CAP,
  ECHO_TTL_MS,
  freeAnswerFor,
  optionForHotkey,
  optionHotkey,
  pendingAnswerable,
  askComplete,
  opensInlineField,
  rateLimitBanner,
  rateLimitDetail,
  rateLimitExpired,
  rateLimitIsWall,
  rateLimitResetsAtMs,
  toolGroupCaption,
  FREE_TEXT_KEY,
  BACK_TO_CURRENT_STEP,
  FREE_TEXT_PLACEHOLDER,
  PLAN_FEEDBACK_PLACEHOLDER,
  type AnswerableCard,
  type AnswerStates,
  type AnswerStatus,
  type EchoEntry,
  type FeedRow,
  type QuestionLike,
  backgroundStripLines,
  parseBackgroundTasks,
  sessionTaskQueue,
  stampBackgroundStarts,
  subagentDurationMs,
  parseTaskList,
  taskListSummary,
  TASK_LIST_MAX,
  TASK_LIST_STATUSES,
  parseQueue,
  QUEUE_MAX_MESSAGES,
  QUEUE_REMOVE_LABEL,
  QUEUE_STRIP_TITLE,
  parseWorkflow,
  rowIsPendingCard,
  runningWorkflow,
  nestedWorkflowId,
  orphanWorkflowIds,
  workflowWorkCard,
  workflowFoldedPhases,
  workflowLaneAgent,
  workflowElapsedMs,
  taskListWorkCard,
  subagentWorkCard,
  isScriptCall,
  parseScriptLog,
  scriptCardInput,
  workflowSubagentIds,
  mountedWindowStart,
  nextMountFloor,
} from "./agent-feed"
import { CONFIG_DEFAULT_VALUE_LABEL } from "./steer-commands"
import { contract } from "@exp/domain-contract"
import designTokens from "../../../../packages/design-tokens/tokens.json" with { type: "json" }

// #EXP-1999: a Load earlier page mounts in slices from the oldest row
// mounted, down to the window's start, by item id (a prepended page shifts
// indexes, never ids).
describe(`Load earlier mount slices`, () => {
  const feed = Array.from({ length: 10 }, (_, i) => ({ id: 100 + i }))
  it(`mounts from the floor until the slices reach the window`, () => {
    expect(mountedWindowStart(feed, 2, null)).toBe(2)
    expect(mountedWindowStart(feed, 2, 107)).toBe(7)
    expect(mountedWindowStart(feed, 8, 105)).toBe(8)
    expect(nextMountFloor(feed, 2, 107, 3)).toBe(104)
    expect(nextMountFloor(feed, 2, 104, 3)).toBe(null)
    expect(nextMountFloor(feed, 2, null, 3)).toBe(null)
  })
  it(`a page the device prepends slices in under the same floor`, () => {
    const paged = [{ id: 90 }, { id: 91 }, { id: 92 }, { id: 93 }, ...feed]
    expect(mountedWindowStart(paged, 0, 100)).toBe(4)
    expect(nextMountFloor(paged, 0, 100, 3)).toBe(91)
    expect(nextMountFloor(paged, 0, 91, 3)).toBe(null)
  })
})

describe(`local-echo dedupe`, () => {
  it(`consumes a matching echo exactly once`, () => {
    const echoes: EchoEntry[] = []
    pushEcho(echoes, `fix the login bug`, 1_000)
    expect(consumeEcho(echoes, `fix the login bug`, 2_000)).toBe(true)
    // The second identical event (e.g. relay replay) is NOT swallowed.
    expect(consumeEcho(echoes, `fix the login bug`, 3_000)).toBe(false)
  })

  it(`matches on trimmed text`, () => {
    const echoes: EchoEntry[] = []
    pushEcho(echoes, `  hello  `, 0)
    expect(consumeEcho(echoes, `hello\n`, 1)).toBe(true)
  })

  it(`expired echoes never match`, () => {
    const echoes: EchoEntry[] = []
    pushEcho(echoes, `late message`, 0)
    expect(consumeEcho(echoes, `late message`, ECHO_TTL_MS + 1)).toBe(false)
    expect(echoes).toHaveLength(0)
  })

  it(`keeps at most ECHO_CAP entries`, () => {
    const echoes: EchoEntry[] = []
    for (let i = 0; i < ECHO_CAP + 3; i++) pushEcho(echoes, `msg ${i}`, i)
    expect(echoes).toHaveLength(ECHO_CAP)
    expect(consumeEcho(echoes, `msg 0`, 10)).toBe(false)
    expect(consumeEcho(echoes, `msg ${ECHO_CAP + 2}`, 10)).toBe(true)
  })
})

// EXP-861: a `queue` frame naming an echoed text takes the echo back (the
// strip is the message's home until delivery); the rest stay.
describe(`takeQueuedEchoes`, () => {
  it(`removes the echoes a queue names, keyed to their rows, and keeps the rest`, () => {
    const echoes: EchoEntry[] = []
    pushEcho(echoes, `held  `, 0, 7)
    pushEcho(echoes, `kept`, 1, 8)
    const taken = takeQueuedEchoes(echoes, [{ id: `m1`, text: ` held` }])
    expect(taken).toEqual([{ text: `held`, at: 0, rowId: 7 }])
    expect(echoes).toEqual([{ text: `kept`, at: 1, rowId: 8 }])
    expect(takeQueuedEchoes(echoes, [])).toEqual([])
  })
})

describe(`activeQuestionIds — protocol v2 cards`, () => {
  it(`an id-carrying card stays answerable behind any later event`, () => {
    const feed = [
      { id: 1, kind: `question`, questionId: `tu_1`, planMode: true },
      { id: 2, kind: `tool` },
      { id: 3, kind: `narration`, text: `Working on it` },
      { id: 4, kind: `user_message`, text: `go` },
    ]
    expect(activeQuestionIds(feed)).toEqual(new Set([1]))
  })

  it(`every unresolved step of an ask is answerable at once`, () => {
    const feed = [
      { id: 1, kind: `question`, questionId: `tu_1#0` },
      { id: 2, kind: `question`, questionId: `tu_1#1` },
      { id: 3, kind: `question`, questionId: `tu_1#submit` },
    ]
    expect(activeQuestionIds(feed)).toEqual(new Set([1, 2, 3]))
  })

  it(`a resolved card is never answerable`, () => {
    const feed = [
      { id: 1, kind: `question`, questionId: `tu_1#0`, resolved: true },
      { id: 2, kind: `question`, questionId: `tu_1#1` },
    ]
    expect(activeQuestionIds(feed)).toEqual(new Set([2]))
  })
})

type QuestionItem = QuestionLike

describe(`resolved cards`, () => {
  it(`a resolved question is never active`, () => {
    expect(
      activeQuestionIds([
        { id: 1, kind: `question`, questionId: `tu_1`, resolved: true },
      ])
    ).toEqual(new Set())
    expect(
      activeQuestionIds([
        { id: 1, kind: `question`, questionId: `tu_2`, resolved: true },
      ])
    ).toEqual(new Set())
  })
})

// ── Protocol v2 question identity ────────────────────────────────────────────

describe(`upsertQuestion`, () => {
  const card = (over: Partial<QuestionItem> = {}): QuestionItem => ({
    id: 7,
    kind: `question`,
    questionId: `tu_1`,
    text: `Which color?`,
    ...over,
  })

  it(`replaces the card in place, keeping its feed id`, () => {
    const feed = [{ id: 3, kind: `narration` } as QuestionItem, card()]
    const next = upsertQuestion(feed, `tu_1`, {
      kind: `question`,
      questionId: `tu_1`,
      text: `Which color?`,
      total: 2,
    })!
    expect(next).toHaveLength(2)
    expect(next[1]).toMatchObject({ id: 7, total: 2 })
  })

  it(`a re-emission never clears an applied resolution`, () => {
    const feed = [card({ resolved: true, answer: `Red` })]
    const next = upsertQuestion(feed, `tu_1`, {
      kind: `question`,
      questionId: `tu_1`,
      text: `Which color?`,
    })!
    expect(next[0]).toMatchObject({ resolved: true, answer: `Red` })
  })

  it(`is null for an unknown id — the caller appends`, () => {
    expect(
      upsertQuestion([card()], `tu_9`, { kind: `question`, questionId: `tu_9` })
    ).toBeNull()
  })
})

describe(`spliceBeforeQuestion (EXP-483)`, () => {
  const narration = (id: number, text: string): QuestionItem =>
    ({ id, kind: `narration`, text }) as QuestionItem

  it(`splices before the FIRST card of the anchored ask group`, () => {
    const feed: QuestionItem[] = [
      narration(1, `working`),
      { id: 2, kind: `question`, questionId: `tu_1#0`, askId: `tu_1` },
      { id: 3, kind: `question`, questionId: `tu_1#1`, askId: `tu_1` },
    ]
    const next = spliceBeforeQuestion(feed, `tu_1`, narration(4, `summary`))!
    expect(next.map((i) => i.id)).toEqual([1, 4, 2, 3])
  })

  it(`matches a plan card by its wire questionId, resolved or not`, () => {
    const feed: QuestionItem[] = [
      {
        id: 1,
        kind: `question`,
        questionId: `tu_plan`,
        planMode: true,
        resolved: true,
      },
    ]
    const next = spliceBeforeQuestion(feed, `tu_plan`, narration(2, `plan prose`))!
    expect(next.map((i) => i.id)).toEqual([2, 1])
  })

  it(`keeps the order of successive anchored narrations`, () => {
    const feed: QuestionItem[] = [
      { id: 1, kind: `question`, questionId: `tu_1#0`, askId: `tu_1` },
    ]
    const once = spliceBeforeQuestion(feed, `tu_1`, narration(2, `first`))!
    const twice = spliceBeforeQuestion(once, `tu_1`, narration(3, `second`))!
    expect(twice.map((i) => i.id)).toEqual([2, 3, 1])
  })

  it(`is null when no card matches — the caller appends`, () => {
    expect(
      spliceBeforeQuestion(
        [narration(1, `working`)],
        `tu_gone`,
        narration(2, `late`)
      )
    ).toBeNull()
  })
})

describe(`applyQuestionResolved`, () => {
  const ask = (): QuestionItem[] => [
    { id: 1, kind: `narration` },
    { id: 2, kind: `question`, questionId: `a#0`, askId: `a`, index: 1 },
    { id: 3, kind: `question`, questionId: `a#1`, askId: `a`, index: 2 },
    { id: 4, kind: `question`, questionId: `a#submit`, askId: `a` },
  ]

  it(`retires exactly the card with the matching id`, () => {
    const next = applyQuestionResolved(ask(), {
      id: `a#0`,
      answers: [`Red`],
    })!
    expect(next[1]).toMatchObject({ resolved: true, answer: `Red` })
    expect(next[2].resolved).toBeUndefined()
  })

  it(`folds several answers of a multi-select into the one card`, () => {
    const next = applyQuestionResolved(ask(), {
      id: `a#0`,
      answers: [`Red`, `Blue`],
    })!
    expect(next[1].answer).toBe(`Red, Blue`)
  })

  it(`retires a whole ask, assigning answers positionally`, () => {
    const next = applyQuestionResolved(ask(), {
      askId: `a`,
      answers: [`Red`, `Tabs`],
    })!
    expect(next[1]).toMatchObject({ resolved: true, answer: `Red` })
    expect(next[2]).toMatchObject({ resolved: true, answer: `Tabs` })
    // The submit step consumes no answer of its own.
    expect(next[3]).toMatchObject({ resolved: true })
    expect(next[3].answer).toBeUndefined()
  })

  it(`a dismissal retires without answers`, () => {
    const next = applyQuestionResolved(ask(), {
      askId: `a`,
      dismissed: true,
    })!
    expect(next[1]).toMatchObject({ resolved: true, dismissed: true })
    expect(next[1].answer).toBeUndefined()
  })

  it(`with neither id nor askId retires every pending card`, () => {
    const feed: QuestionItem[] = [
      { id: 1, kind: `question`, planMode: true },
      { id: 2, kind: `question`, resolved: true, answer: `Red` },
      { id: 3, kind: `question` },
    ]
    const next = applyQuestionResolved(feed, {})!
    expect(next[0].resolved).toBe(true)
    expect(next[1].answer).toBe(`Red`)
    expect(next[2].resolved).toBe(true)
  })

  it(`is null when nothing matched — the feed is kept as-is`, () => {
    expect(applyQuestionResolved(ask(), { id: `other` })).toBeNull()
    expect(applyQuestionResolved([], { askId: `a` })).toBeNull()
  })
})

// ── Answer lock state machine ────────────────────────────────────────────────

describe(`answer locks`, () => {
  it(`keys on the wire id; the feed id only keeps the lookup total`, () => {
    expect(answerKey({ id: 4, questionId: `tu_1#0` })).toBe(`tu_1#0`)
    expect(answerKey({ id: 4 })).toBe(`#4`)
  })

  it(`locks on send, stays locked through the ack`, () => {
    let states: AnswerStates = {}
    expect(isAnswerLocked(states[`q`])).toBe(false)
    states = beginAnswer(states, `q`, [`1`], [`Red`])
    expect(states.q).toMatchObject({ status: `sending`, labels: [`Red`] })
    expect(isAnswerLocked(states.q)).toBe(true)
    states = ackAnswer(states, `q`)
    expect(states.q.status).toBe(`acked`)
    expect(isAnswerLocked(states.q)).toBe(true)
  })

  it(`a missing ack re-enables the card, an acked one never does`, () => {
    let states = beginAnswer({}, `q`, [`1`], [`Red`])
    states = failAnswer(states, `q`)
    expect(states.q.status).toBe(`error`)
    expect(isAnswerLocked(states.q)).toBe(false)
    // The retry's answer is kept for the label render.
    expect(states.q.labels).toEqual([`Red`])

    const acked = ackAnswer(beginAnswer({}, `q`, [`1`], [`Red`]), `q`)
    expect(failAnswer(acked, `q`).q.status).toBe(`acked`)
    expect(failAnswer({}, `nope`)).toEqual({})
  })

  it(`resolution clears the lock`, () => {
    const states = beginAnswer({}, `q`, [`1`], [`Red`])
    expect(clearAnswer(states, `q`)).toEqual({})
    expect(clearAnswer(states, `other`)).toBe(states)
  })

  it(`acking an unknown key is a no-op`, () => {
    const states: AnswerStates = {}
    expect(ackAnswer(states, `q`)).toBe(states)
  })
})

// ── Multi-question stepper ───────────────────────────────────────────────────

describe(`askStepperView`, () => {
  const step = (
    id: number,
    index: number,
    over: Partial<QuestionItem> = {}
  ): QuestionItem => ({
    id,
    kind: `question`,
    questionId: `a#${index - 1}`,
    askId: `a`,
    index,
    total: 2,
    text: `Q${index}`,
    ...over,
  })
  const submit = (id: number, over: Partial<QuestionItem> = {}): QuestionItem => ({
    id,
    kind: `question`,
    questionId: `a#submit`,
    askId: `a`,
    text: `Submit?`,
    ...over,
  })

  it(`walks one question at a time, in index order`, () => {
    const view = askStepperView([step(2, 2), step(1, 1)], {})
    expect(view.steps.map((s) => s.item.id)).toEqual([1, 2])
    expect(view.steps.map((s) => s.phase)).toEqual([`current`, `pending`])
    expect(view.position).toBe(1)
    expect(view.total).toBe(2)
    expect(view.submit).toBeNull()
    expect(view.waiting).toBe(false)
  })

  it(`an in-flight answer advances the stepper immediately`, () => {
    const items = [step(1, 1), step(2, 2)]
    const states = beginAnswer({}, `a#0`, [`1`], [`Red`])
    const view = askStepperView(items, states)
    expect(view.steps[0]).toMatchObject({ phase: `answered`, answer: `Red` })
    expect(view.steps[1].phase).toBe(`current`)
    expect(view.position).toBe(2)
  })

  it(`an acked answer keeps the step answered`, () => {
    const states = ackAnswer(beginAnswer({}, `a#0`, [`1`], [`Red`]), `a#0`)
    const view = askStepperView([step(1, 1), step(2, 2)], states)
    expect(view.steps[0].phase).toBe(`answered`)
  })

  it(`the resolved answer wins over the locally picked labels`, () => {
    const states = beginAnswer({}, `a#0`, [`1`], [`Red`])
    const view = askStepperView(
      [step(1, 1, { resolved: true, answer: `Crimson` }), step(2, 2)],
      states
    )
    expect(view.steps[0].answer).toBe(`Crimson`)
  })

  it(`the submit step becomes current once every question is answered`, () => {
    const states = beginAnswer(
      beginAnswer({}, `a#0`, [`1`], [`Red`]),
      `a#1`,
      [`2`],
      [`Tabs`]
    )
    const view = askStepperView([step(1, 1), step(2, 2), submit(3)], states)
    expect(view.steps.every((s) => s.phase === `answered`)).toBe(true)
    expect(view.submit).toMatchObject({ phase: `current` })
    expect(view.waiting).toBe(false)
  })

  it(`the submit step waits while a question is still open`, () => {
    const view = askStepperView([step(1, 1), step(2, 2), submit(3)], {})
    expect(view.submit?.phase).toBe(`pending`)
  })

  it(`waits for the next question when all published steps are answered`, () => {
    const states = beginAnswer({}, `a#0`, [`1`], [`Red`])
    const view = askStepperView([step(1, 1)], states)
    expect(view.steps[0].phase).toBe(`answered`)
    expect(view.waiting).toBe(true)
  })

  it(`a fully resolved ask waits for nothing`, () => {
    const view = askStepperView(
      [step(1, 1, { resolved: true, answer: `Red` })],
      {}
    )
    expect(view.waiting).toBe(false)
    expect(view.submit).toBeNull()
  })

  it(`a dismissed ask renders every step as answered`, () => {
    const view = askStepperView(
      [
        step(1, 1, { resolved: true, dismissed: true }),
        step(2, 2, { resolved: true, dismissed: true }),
      ],
      {}
    )
    expect(view.steps.map((s) => s.phase)).toEqual([`answered`, `answered`])
    expect(view.steps[0].answer).toBeUndefined()
  })

  it(`falls back to the published step count when total is absent`, () => {
    const view = askStepperView(
      [step(1, 1, { total: undefined }), step(2, 2, { total: undefined })],
      {}
    )
    expect(view.total).toBe(2)
  })

  // EXP-820: the ONE completion rule ×4 — a resolved submit step, a resolved
  // lone step, or a dismissal. Until then the ask is open to a change of mind
  // and never done waiting.
  it(`askComplete — a resolved submit step, a resolved lone step, or a dismissal`, () => {
    expect(askComplete([step(1, 1), step(2, 2)])).toBe(false)
    expect(
      askComplete([step(1, 1, { resolved: true }), step(2, 2, { resolved: true }), submit(3)])
    ).toBe(false)
    expect(
      askComplete([
        step(1, 1, { resolved: true }),
        step(2, 2, { resolved: true }),
        submit(3, { resolved: true, answer: `Submit` }),
      ])
    ).toBe(true)
    // A one-question ask submits on its answer — no review step ever comes.
    expect(askComplete([step(1, 1, { total: 1 })])).toBe(false)
    expect(askComplete([step(1, 1, { total: 1, resolved: true, answer: `Red` })])).toBe(true)
    // Two steps published and resolved of a two-step ask: the submit is
    // still to come.
    expect(
      askComplete([step(1, 1, { resolved: true }), step(2, 2, { resolved: true })])
    ).toBe(false)
    expect(askComplete([step(1, 1, { resolved: true, dismissed: true })])).toBe(true)
    expect(askComplete([])).toBe(false)
  })

  it(`a complete ask never waits and exposes it on the view`, () => {
    const done = askStepperView(
      [
        step(1, 1, { resolved: true, answer: `Red` }),
        step(2, 2, { resolved: true, answer: `Tabs` }),
        submit(3, { resolved: true }),
      ],
      {}
    )
    expect(done.complete).toBe(true)
    expect(done.waiting).toBe(false)
    const lone = askStepperView([step(1, 1, { total: 1, resolved: true })], {})
    expect(lone.complete).toBe(true)
    expect(lone.waiting).toBe(false)
    const open = askStepperView([step(1, 1), step(2, 2)], {})
    expect(open.complete).toBe(false)
  })
})

// ── Render rows ──────────────────────────────────────────────────────────────

describe(`groupFeedRows`, () => {
  const item = (id: number, kind: string, over: Record<string, unknown> = {}) =>
    ({ id, kind, ...over }) as {
      id: number
      kind: string
      askId?: string
      subagentId?: string
    }

  it(`collapses runs of >=2 consecutive tools, leaves everything else single`, () => {
    const feed = [
      item(1, `narration`),
      item(2, `tool`),
      item(3, `tool`),
      item(4, `tool`),
      item(5, `user_message`),
      item(6, `tool`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `toolRun`, id: 2, items: [feed[1], feed[2], feed[3]] },
      { kind: `single`, item: feed[4] },
      { kind: `single`, item: feed[5] },
    ])
  })

  // EXP-783: the transcript renders a WINDOW of the run, and a window that
  // cuts a group re-keys it onto the first item the reader can actually see.
  it(`a window restricts the projection without changing it`, () => {
    const feed = [
      item(1, `narration`),
      item(2, `tool`),
      item(3, `tool`),
      item(4, `tool`),
      item(5, `tool`),
    ]
    expect(groupFeedRows(feed, 0)).toEqual(groupFeedRows(feed))
    expect(groupFeedRows(feed, 3)).toEqual([
      { kind: `toolRun`, id: 4, items: [feed[3], feed[4]] },
    ])
    // Past the end is an empty projection, never a crash.
    expect(groupFeedRows(feed, 99)).toEqual([])
  })

  it(`an api_error between two Bash calls splits them into singles`, () => {
    const feed = [
      item(1, `tool`, { name: `Bash` }),
      item(2, `api_error`, { message: `API Error: No response from API` }),
      item(3, `tool`, { name: `Bash` }),
    ]
    const rows = groupFeedRows(feed)
    expect(rows).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `single`, item: feed[1] },
      { kind: `single`, item: feed[2] },
    ])
    expect(rows.some((row) => row.kind === `toolRun`)).toBe(false)
  })

  it(`an api_error with a subagentId is subagent-scoped, without one it is Main`, () => {
    expect(
      isSubagentScoped({ kind: `api_error`, subagentId: `sub-1` })
    ).toBe(true)
    expect(isSubagentScoped({ kind: `api_error` })).toBe(false)
    expect(
      subagentIdOf({ kind: `api_error`, subagentId: `sub-1` })
    ).toBe(`sub-1`)
  })

  it(`a lone tool between other kinds stays a single row`, () => {
    const feed = [item(1, `tool`), item(2, `narration`), item(3, `tool`)]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `single`, item: feed[1] },
      { kind: `single`, item: feed[2] },
    ])
  })

  it(`two runs split by a narration stay separate runs`, () => {
    const feed = [
      item(1, `tool`),
      item(2, `tool`),
      item(3, `narration`),
      item(4, `tool`),
      item(5, `tool`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `toolRun`, id: 1, items: [feed[0], feed[1]] },
      { kind: `single`, item: feed[2] },
      { kind: `toolRun`, id: 4, items: [feed[3], feed[4]] },
    ])
  })

  it(`an all-tool feed is one run; an empty feed has no rows`, () => {
    const feed = [item(1, `tool`), item(2, `tool`), item(3, `tool`)]
    expect(groupFeedRows(feed)).toEqual([{ kind: `toolRun`, id: 1, items: feed }])
    expect(groupFeedRows([])).toEqual([])
  })

  it(`run id stays the FIRST tool's id as the trailing run grows`, () => {
    const feed = [item(1, `narration`), item(2, `tool`), item(3, `tool`)]
    const before = groupFeedRows(feed)
    const after = groupFeedRows([...feed, item(4, `tool`)])
    expect(before[1]).toMatchObject({ kind: `toolRun`, id: 2 })
    expect(after[1]).toMatchObject({ kind: `toolRun`, id: 2 })
    expect((after[1] as { items: unknown[] }).items).toHaveLength(3)
  })

  it(`questions adjacent to tools are never absorbed into a run`, () => {
    const feed = [
      item(1, `tool`),
      item(2, `tool`),
      item(3, `question`),
      item(4, `question`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `toolRun`, id: 1, items: [feed[0], feed[1]] },
      { kind: `single`, item: feed[2] },
      { kind: `single`, item: feed[3] },
    ])
  })

  // EXP-850 §9: both asks here are still PENDING, so they sit behind every
  // other row — the card a run is blocked on belongs at the bottom of the
  // transcript. Their relative order is the feed's.
  it(`one ask's questions collapse into a single stepper row`, () => {
    const feed = [
      item(1, `question`, { askId: `a` }),
      item(2, `narration`),
      item(3, `question`, { askId: `a` }),
      item(4, `question`, { askId: `b` }),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[1] },
      { kind: `ask`, id: 1, askId: `a`, items: [feed[0], feed[2]] },
      { kind: `ask`, id: 4, askId: `b`, items: [feed[3]] },
    ])
  })

  it(`a question without an askId (plan approval) stays its own row`, () => {
    const feed = [item(1, `question`, { questionId: `tu_1` })]
    expect(groupFeedRows(feed)).toEqual([{ kind: `single`, item: feed[0] }])
  })

  it(`a subagent's events and its tool calls group under its id`, () => {
    const feed = [
      item(1, `subagent`, { subagentId: `s1` }),
      item(2, `tool`, { subagentId: `s1` }),
      item(3, `tool`, { subagentId: `s1` }),
      item(4, `subagent`, { subagentId: `s1` }),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `subagent`, id: 1, subagentId: `s1`, items: feed },
    ])
  })

  it(`two subagents keep separate groups and never absorb main-chat tools`, () => {
    const feed = [
      item(1, `tool`),
      item(2, `subagent`, { subagentId: `s1` }),
      item(3, `tool`, { subagentId: `s1` }),
      item(4, `subagent`, { subagentId: `s2` }),
      item(5, `tool`, { subagentId: `s2` }),
      item(6, `tool`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `subagent`, id: 2, subagentId: `s1`, items: [feed[1], feed[2]] },
      { kind: `subagent`, id: 4, subagentId: `s2`, items: [feed[3], feed[4]] },
      { kind: `single`, item: feed[5] },
    ])
  })

  // EXP-773: a subagent's PROSE and its user turns are scoped the same way —
  // hidden from Main, shown in that subagent's view.
  it(`a subagent's narration and user turns join its group, not the main feed`, () => {
    const feed = [
      item(1, `narration`),
      item(2, `subagent`, { subagentId: `s1` }),
      item(3, `narration`, { subagentId: `s1` }),
      item(4, `user_message`, { subagentId: `s1` }),
      item(5, `tool`, { subagentId: `s1` }),
      item(6, `user_message`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      {
        kind: `subagent`,
        id: 2,
        subagentId: `s1`,
        items: [feed[1], feed[2], feed[3], feed[4]],
      },
      { kind: `single`, item: feed[5] },
    ])
    // The accessor every renderer uses agrees.
    expect(feed.map(subagentIdOf)).toEqual([
      null,
      `s1`,
      `s1`,
      `s1`,
      `s1`,
      null,
    ])
    // A kind that is NOT scopable keeps its main-feed row even with an id.
    expect(subagentIdOf({ kind: `compaction`, subagentId: `s1` })).toBeNull()
  })

  it(`a subagent tool breaks a main-chat run instead of joining it`, () => {
    const feed = [
      item(1, `tool`),
      item(2, `tool`, { subagentId: `s1` }),
      item(3, `tool`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `subagent`, id: 2, subagentId: `s1`, items: [feed[1]] },
      { kind: `single`, item: feed[2] },
    ])
  })

  it(`permission rows stay single`, () => {
    const feed = [item(1, `permission`), item(2, `permission`)]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `single`, item: feed[1] },
    ])
  })
})

// EXP-916: the edited-files card is a CONTRACT. `fixtures/feed/edit-cards.json`
// is replayed through the REAL `groupFeedRows`/`groupLaneRows` and the real
// `editCard`, projected into the fixture's own row strings — the same replay
// the desktop, iOS and Android feed tests run. A drift here is a drift ×4.
describe(`edited-files cards (EXP-916)`, () => {
  interface EditCase {
    name: string
    feed: (EditCardFeedItem & { text?: string })[]
    start?: number
    lane?: string
    live?: number
    expected: string[]
  }
  const cases = editCardCases as unknown as EditCase[]

  /** `renderEditCard` over this row's members, prefixed with the row id and
   *  the ids the row swallowed — the fixture's format, verbatim. */
  const project = (item: EditCase): string[] => {
    const live = item.live ?? null
    const rows =
      item.lane === undefined
        ? groupFeedRows(item.feed, item.start ?? 0)
        : groupLaneRows(
            item.feed.filter((row) => row.subagentId === item.lane)
          )
    return rows.map((row) => {
      if (row.kind === `edits`) {
        const ids = row.items.map((m) => m.id).join(`,`)
        return `card@${row.id}[${ids}]: ${renderEditCard(editCard(row.items, live))}`
      }
      if (row.kind === `toolRun`) {
        return `run@${row.id}[${row.items.map((m) => m.id).join(`,`)}]`
      }
      // EXP-948: no case of this fixture calls one of OUR tools, so the row
      // kind is here for exhaustiveness alone.
      if (row.kind === `expRun`) {
        return `expRun@${row.id}[${row.items.map((m) => m.id).join(`,`)}]`
      }
      if (row.kind === `subagent`) return `subagent@${row.id}(${row.subagentId})`
      if (row.kind === `ask`) return `ask@${row.id}`
      const kind = row.item.kind
      return `${kind === `user_message` ? `user` : kind}@${row.item.id}`
    })
  }

  it(`every fixture case projects byte-exact through groupFeedRows`, () => {
    for (const item of cases) {
      expect({ name: item.name, rows: project(item) }).toEqual({
        name: item.name,
        rows: item.expected,
      })
    }
  })

  it(`an edit run is its own row kind, and it BREAKS a command run`, () => {
    const feed = [
      { id: 1, kind: `tool`, toolKind: `execute` },
      { id: 2, kind: `tool`, toolKind: `execute` },
      { id: 3, kind: `tool`, toolKind: `edit`, detail: `a.ts` },
      { id: 4, kind: `tool`, toolKind: `edit`, detail: `b.ts` },
      { id: 5, kind: `tool`, toolKind: `execute` },
    ]
    expect(groupFeedRows(feed).map((row) => row.kind)).toEqual([
      `toolRun`,
      `edits`,
      `single`,
    ])
    // The card row rides the ladder as a machine row, like a tool run, and it
    // is never a card the run is BLOCKED on.
    const editsRow = groupFeedRows(feed)[1]
    expect(rowClass(editsRow)).toBe(`tool`)
    expect(rowIsPendingCard(editsRow)).toBe(false)
  })

  it(`a workflow-tagged edit keeps its own single row`, () => {
    const feed = [
      { id: 1, kind: `tool`, toolKind: `edit`, detail: `a.ts`, workflowId: `w` },
    ]
    expect(groupFeedRows(feed).map((row) => row.kind)).toEqual([`single`])
  })
})

// EXP-948: our own MCP calls never hide. `fixtures/feed/exp-tool-groups.json`
// is replayed through the REAL `groupFeedRows`/`groupLaneRows` and the real
// `expToolGroupCaption`, projected into the fixture's own row strings — the
// same replay the desktop, iOS and Android feed tests run.
describe(`Exponential tool groups (EXP-948)`, () => {
  interface ExpCase {
    name: string
    feed: Record<string, unknown>[]
    start?: number
    lane?: string
    expected: string[]
  }
  const cases = expToolGroupCases as unknown as ExpCase[]

  const project = (item: ExpCase): string[] => {
    const rows =
      item.lane === undefined
        ? groupFeedRows(item.feed as never, item.start ?? 0)
        : groupLaneRows(
            item.feed.filter((row) => row.subagentId === item.lane) as never
          )
    return rows.map((row) => {
      if (row.kind === `expRun`) {
        const ids = row.items.map((m) => m.id).join(`,`)
        return `expRun@${row.id}[${ids}]: ${expToolGroupCaption(row.items as never)}`
      }
      if (row.kind === `toolRun`) {
        return `run@${row.id}[${row.items.map((m) => m.id).join(`,`)}]`
      }
      if (row.kind === `edits`) {
        return `card@${row.id}[${row.items.map((m) => m.id).join(`,`)}]`
      }
      if (row.kind === `subagent`) return `subagent@${row.id}(${row.subagentId})`
      if (row.kind === `ask`) return `ask@${row.id}`
      const kind = row.item.kind
      return `${kind === `user_message` ? `user` : kind}@${row.item.id}`
    })
  }

  it(`every fixture case projects byte-exact through groupFeedRows`, () => {
    for (const item of cases) {
      expect({ name: item.name, rows: project(item) }).toEqual({
        name: item.name,
        rows: item.expected,
      })
    }
  })

  it(`one of ours BREAKS a command run and never joins it`, () => {
    const feed = [
      { id: 1, kind: `tool`, name: `Bash`, toolKind: `execute` },
      { id: 2, kind: `tool`, name: `Bash`, toolKind: `execute` },
      { id: 3, kind: `tool`, name: `exponential_issues_get`, toolKind: `other` },
      { id: 4, kind: `tool`, name: `exponential_issues_get`, toolKind: `other` },
      { id: 5, kind: `tool`, name: `Bash`, toolKind: `execute` },
    ]
    const rows = groupFeedRows(feed)
    expect(rows.map((row) => row.kind)).toEqual([`toolRun`, `expRun`, `single`])
    // The group rides the ladder as a machine row, and it is never a card the
    // run is BLOCKED on.
    expect(rowClass(rows[1])).toBe(`tool`)
    expect(rowIsPendingCard(rows[1])).toBe(false)
  })

  it(`a lone call of ours stays a single visible row`, () => {
    const feed = [
      { id: 1, kind: `tool`, name: `exponential_issues_get`, toolKind: `other` },
      { id: 2, kind: `tool`, name: `exponential_issues_list`, toolKind: `other` },
    ]
    expect(groupFeedRows(feed).map((row) => row.kind)).toEqual([
      `single`,
      `single`,
    ])
  })
})

describe(`summarizeSubagentRow`, () => {
  const marker = (over: Record<string, unknown> = {}) => ({
    kind: `subagent`,
    ...over,
  })
  const tool = () => ({ kind: `tool` })

  it(`an old desktop's "agent" completed edge never degrades the label`, () => {
    const row = summarizeSubagentRow([
      marker({ agentType: `explore`, status: `started`, detail: `Map the crate` }),
      tool(),
      marker({ agentType: `agent`, status: `completed` }),
    ])
    expect(row).toEqual({
      agentType: `explore`,
      done: true,
      detail: `Map the crate`,
      toolCount: 1,
    })
  })

  it(`a completed-only marker with a real type keeps it`, () => {
    const row = summarizeSubagentRow([
      marker({ agentType: `review`, status: `completed` }),
    ])
    expect(row).toMatchObject({ agentType: `review`, done: true, toolCount: 0 })
  })

  it(`an honest "agent"-only group still reads "agent"`, () => {
    const row = summarizeSubagentRow([
      marker({ agentType: `agent`, status: `completed` }),
    ])
    expect(row).toMatchObject({ agentType: `agent`, done: true })
  })

  it(`a tools-only orphan group falls back and counts its tools`, () => {
    const row = summarizeSubagentRow([tool(), tool()])
    expect(row).toEqual({
      agentType: `agent`,
      done: false,
      detail: undefined,
      toolCount: 2,
    })
  })

  // EXP-748: the completed edge carries the publisher's own tool-call count.
  // A replay buffer evicts subagent tool rows first, so the rows still in the
  // feed undercount — the reported number wins.
  it(`a completed marker's toolCalls beats the visible tool rows`, () => {
    const row = summarizeSubagentRow([
      marker({ agentType: `explore`, status: `started` }),
      tool(),
      marker({ agentType: `explore`, status: `completed`, toolCalls: 12 }),
    ])
    expect(row.toolCount).toBe(12)
  })

  it(`the visible rows win when the publisher reports none or fewer`, () => {
    expect(
      summarizeSubagentRow([
        marker({ agentType: `explore`, status: `completed` }),
        tool(),
        tool(),
      ]).toolCount
    ).toBe(2)
    expect(
      summarizeSubagentRow([
        tool(),
        tool(),
        marker({ agentType: `explore`, status: `completed`, toolCalls: 1 }),
      ]).toolCount
    ).toBe(2)
  })

  it(`the LATEST non-empty detail wins (the completed edge restates it)`, () => {
    const row = summarizeSubagentRow([
      marker({ agentType: `explore`, status: `started`, detail: `Old` }),
      marker({ agentType: `explore`, status: `completed`, detail: `Fresh` }),
    ])
    expect(row.detail).toBe(`Fresh`)
  })
})

describe(`collectSubagents`, () => {
  it(`one summary per subagent id, in first-appearance order (EXP-356)`, () => {
    const feed = [
      { kind: `narration`, text: `Delegating.` },
      {
        kind: `subagent`,
        subagentId: `toolu_a`,
        agentType: `Explore`,
        status: `started`,
        detail: `Map the crate`,
      },
      { kind: `tool`, subagentId: `toolu_a` },
      { kind: `tool` }, // main-agent tool — never a tab
      {
        kind: `subagent`,
        subagentId: `toolu_b`,
        agentType: `review`,
        status: `started`,
      },
      { kind: `tool`, subagentId: `toolu_a` },
      {
        kind: `subagent`,
        subagentId: `toolu_a`,
        agentType: `Explore`,
        status: `completed`,
        detail: `Map the crate`,
      },
    ]
    expect(collectSubagents(feed)).toEqual([
      {
        subagentId: `toolu_a`,
        agentType: `Explore`,
        done: true,
        detail: `Map the crate`,
        toolCount: 2,
      },
      {
        subagentId: `toolu_b`,
        agentType: `review`,
        done: false,
        detail: undefined,
        toolCount: 0,
      },
    ])
  })

  it(`an empty or subagent-free feed yields no tabs`, () => {
    expect(collectSubagents([])).toEqual([])
    expect(
      collectSubagents([{ kind: `tool` }, { kind: `narration` }])
    ).toEqual([])
  })
})

describe(`visibleSubagentTabs`, () => {
  const run = (subagentId: string, done: boolean) => ({
    subagentId,
    agentType: `Explore`,
    done,
    detail: undefined,
    toolCount: 0,
  })

  it(`drops completed runs and keeps running ones (EXP-387)`, () => {
    const agents = [run(`toolu_a`, true), run(`toolu_b`, false)]
    expect(visibleSubagentTabs(agents, null)).toEqual([run(`toolu_b`, false)])
  })

  it(`the focused tab survives its own completion until deselected`, () => {
    const agents = [run(`toolu_a`, true), run(`toolu_b`, false)]
    expect(visibleSubagentTabs(agents, `toolu_a`)).toEqual(agents)
    expect(visibleSubagentTabs(agents, `toolu_b`)).toEqual([
      run(`toolu_b`, false),
    ])
  })

  it(`all done and Main selected leaves the strip empty`, () => {
    expect(
      visibleSubagentTabs([run(`toolu_a`, true), run(`toolu_b`, true)], null)
    ).toEqual([])
  })
})

describe(`looksLikeMarkdown`, () => {
  it(`leaves plain prose on the plain path`, () => {
    expect(looksLikeMarkdown(`Reading the file to find the handler.`)).toBe(
      false
    )
    expect(looksLikeMarkdown(`Done — 3 tests pass, 0 fail.`)).toBe(false)
    expect(looksLikeMarkdown(``)).toBe(false)
  })

  it(`leaves a bare URL on the plain path (linkSegments already links it)`, () => {
    expect(
      looksLikeMarkdown(
        `Open https://claude.ai/oauth/authorize?code=a_b-c#frag to sign in.`
      )
    ).toBe(false)
    expect(looksLikeMarkdown(`https://example.dev/a_long_path/v2`)).toBe(false)
  })

  it(`detects emphasis, code spans and headings`, () => {
    expect(looksLikeMarkdown(`I updated the **status** column.`)).toBe(true)
    expect(looksLikeMarkdown(`That is *definitely* the bug.`)).toBe(true)
    expect(looksLikeMarkdown(`Dropped the ~~old~~ path.`)).toBe(true)
    expect(looksLikeMarkdown(`Call \`resolveTeamAccess\` instead.`)).toBe(true)
    expect(looksLikeMarkdown(`## What changed\n\nQuite a lot.`)).toBe(true)
    expect(looksLikeMarkdown(`> quoting the spec here`)).toBe(true)
  })

  it(`detects lists, fences and tables`, () => {
    expect(looksLikeMarkdown(`Plan:\n- read the shape\n- fix the filter`)).toBe(
      true
    )
    expect(looksLikeMarkdown(`Steps:\n1. install\n2. migrate`)).toBe(true)
    expect(looksLikeMarkdown(`Run:\n\`\`\`bash\nbun run migrate\n\`\`\``)).toBe(
      true
    )
    expect(looksLikeMarkdown(`| col | col |\n| --- | --- |`)).toBe(true)
  })

  it(`detects links and images — the point of EXP-440`, () => {
    expect(looksLikeMarkdown(`![screenshot](/api/attachments/abc)`)).toBe(true)
    expect(
      looksLikeMarkdown(`See [the runbook](https://example.dev/run).`)
    ).toBe(true)
  })
})

// ── Frame coalescing (REV-33) ────────────────────────────────────────────────

describe(`createActivityCoalescer`, () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it(`applies a burst as ONE batch in arrival order`, () => {
    const batches: number[][] = []
    const queue = createActivityCoalescer<number>((b) => batches.push(b), 50)
    for (let i = 0; i < 2000; i++) queue.enqueue(i)
    // Nothing flushes synchronously — that is the whole point.
    expect(batches).toHaveLength(0)
    vi.advanceTimersByTime(50)
    expect(batches).toHaveLength(1)
    expect(batches[0]).toHaveLength(2000)
    expect(batches[0][0]).toBe(0)
    expect(batches[0][1999]).toBe(1999)
  })

  it(`throttles from the FIRST op — a continuous stream flushes every window`, () => {
    const batches: string[][] = []
    const queue = createActivityCoalescer<string>((b) => batches.push(b), 50)
    queue.enqueue(`a`)
    vi.advanceTimersByTime(40)
    // A late arrival must not push the deadline out (debounce would starve).
    queue.enqueue(`b`)
    vi.advanceTimersByTime(10)
    expect(batches).toEqual([[`a`, `b`]])
    queue.enqueue(`c`)
    vi.advanceTimersByTime(50)
    expect(batches).toEqual([[`a`, `b`], [`c`]])
  })

  it(`an empty window applies nothing`, () => {
    const batches: number[][] = []
    createActivityCoalescer<number>((b) => batches.push(b), 50)
    vi.advanceTimersByTime(500)
    expect(batches).toHaveLength(0)
  })

  it(`cancel drops the buffered ops and the timer`, () => {
    const batches: number[][] = []
    const queue = createActivityCoalescer<number>((b) => batches.push(b), 50)
    queue.enqueue(1)
    queue.cancel()
    vi.advanceTimersByTime(500)
    expect(batches).toHaveLength(0)
    // The queue stays usable after a cancel (redial within the same effect).
    queue.enqueue(2)
    vi.advanceTimersByTime(50)
    expect(batches).toEqual([[2]])
  })
})

// EXP-724 — the compaction strip's pure half.
describe(`compaction`, () => {
  it(`only the agent WORKING again resumes a stuck strip`, () => {
    for (const kind of [`narration`, `tool`, `question`, `subagent`]) {
      expect(resumesAfterCompaction(kind)).toBe(true)
    }
    for (const kind of [
      `user_message`,
      `diff`,
      `answer_ack`,
      `permission`,
      `question_resolved`,
      `compaction`,
    ]) {
      expect(resumesAfterCompaction(kind)).toBe(false)
    }
  })

  it(`pins the backstop at the desktop's COMPACTION_TIMEOUT (180s)`, () => {
    expect(COMPACTION_TIMEOUT_MS).toBe(180_000)
  })

  it(`a compaction marker is its own single row, never folded into a run`, () => {
    const item = (id: number, kind: string) => ({ id, kind })
    const feed = [
      item(1, `tool`),
      item(2, `compaction`),
      item(3, `tool`),
      item(4, `tool`),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `single`, item: feed[1] },
      { kind: `toolRun`, id: 3, items: [feed[2], feed[3]] },
    ])
  })
})

// EXP-746: the ACP engine's latest-wins configuration + context meter.
describe(`config state`, () => {
  const state = (over: Record<string, unknown> = {}) => ({
    kind: `config_state`,
    modes: [
      { id: `plan`, label: `Plan` },
      { id: `bypassPermissions`, label: `Build` },
    ],
    currentMode: `bypassPermissions`,
    ...over,
  })

  it(`parseConfigState drops malformed options, modes and commands`, () => {
    const parsed = parseConfigState(
      state({
        options: [{ id: `model`, label: `Model`, value: `opus` }, 3],
        modes: [{ id: `plan`, label: `Plan`, description: `Read-only` }, 7],
        commands: [{ name: `review`, description: `Review the diff` }, null],
        currentMode: `plan`,
      })
    )
    expect(parsed).toEqual({
      options: [{ id: `model`, label: `Model`, value: `opus` }],
      modes: [{ id: `plan`, label: `Plan`, description: `Read-only` }],
      commands: [{ name: `review`, description: `Review the diff` }],
      currentMode: `plan`,
    })
    // An options-only payload is still a config state — it just carries no
    // modes and no commands.
    expect(
      parseConfigState({ kind: `config_state`, options: [] })
    ).toEqual({ options: [], modes: [], commands: [] })
    // A payload with modes only leaves the option list empty.
    expect(
      parseConfigState({ kind: `config_state`, modes: [] })
    ).toEqual({ options: [], modes: [], commands: [] })
    // Not a config state at all — the caller keeps its previous snapshot.
    expect(parseConfigState({ kind: `config_state` })).toBeNull()
    expect(parseConfigState(null)).toBeNull()
    expect(parseConfigState([])).toBeNull()
  })

  // EXP-877: the composer footer's model picker reads exactly one option.
  it(`sessionModel reads the model option's value`, () => {
    const config = parseConfigState(
      state({
        options: [
          { id: `effort`, value: `high` },
          {
            id: `model`,
            label: `Model`,
            value: `opus`,
            values: [{ id: `opus`, label: `Opus` }, { id: `sonnet` }, 4],
          },
        ],
      })
    )
    expect(config?.options[1]).toEqual({
      id: `model`,
      label: `Model`,
      value: `opus`,
      values: [
        { id: `opus`, label: `Opus` },
        { id: `sonnet`, label: `sonnet` },
      ],
    })
    expect(sessionModel(config)).toBe(`opus`)
    // A blank or absent value is "the CLI's own default" — nothing to show.
    expect(
      sessionModel(parseConfigState(state({ options: [{ id: `model`, value: `` }] })))
    ).toBeNull()
    expect(
      sessionModel(parseConfigState(state({ options: [{ id: `model` }] })))
    ).toBeNull()
    expect(sessionModel(parseConfigState(state({ options: [] })))).toBeNull()
    expect(sessionModel(null)).toBeNull()
  })

  it(`parseSessionUsage refuses a zero context size`, () => {
    expect(
      parseSessionUsage({
        kind: `usage`,
        contextUsed: 124_000,
        contextSize: 200_000,
        costUsd: 1.235,
      })
    ).toEqual({ contextUsed: 124_000, contextSize: 200_000, costUsd: 1.235 })
    // A zero window is the engine saying "unknown", not "empty".
    expect(
      parseSessionUsage({ kind: `usage`, contextUsed: 0, contextSize: 0 })
    ).toBeNull()
    expect(
      parseSessionUsage({ kind: `usage`, contextUsed: `lots`, contextSize: 10 })
    ).toBeNull()
    // A negative cost is dropped, the counts still stand.
    expect(
      parseSessionUsage({
        kind: `usage`,
        contextUsed: 10,
        contextSize: 20,
        costUsd: -1,
      })
    ).toEqual({ contextUsed: 10, contextSize: 20 })
  })

  // EXP-1051: the context LAYOUT beside the meter. Tolerant per entry, in the
  // contract's vocabulary — a device may know a layer this build does not.
  it(`parseContextLayout keeps what it can label and drops the rest`, () => {
    expect(
      parseContextLayout({
        kind: `context_layout`,
        segments: [
          { key: `base`, tokens: 21_000, source: `measured` },
          {
            key: `project`,
            tokens: 9_800,
            source: `estimated`,
            detail: `CLAUDE.md, ~/.claude/CLAUDE.md`,
          },
        ],
      })
    ).toEqual([
      { key: `base`, tokens: 21_000, source: `measured` },
      {
        key: `project`,
        tokens: 9_800,
        source: `estimated`,
        detail: `CLAUDE.md, ~/.claude/CLAUDE.md`,
      },
    ])
    // An empty list is a REAL layout (nothing attributed yet), never null:
    // null is what keeps the previous layout standing.
    expect(parseContextLayout({ kind: `context_layout`, segments: [] })).toEqual([])
    // No `segments` array at all = unusable.
    expect(parseContextLayout({ kind: `context_layout` })).toBeNull()
    expect(parseContextLayout({ kind: `context_layout`, segments: {} })).toBeNull()
    expect(parseContextLayout(`nope`)).toBeNull()
    // An unknown key, a fractional/negative count and a non-record entry all
    // go; the FIRST of a duplicate key wins; a garbled source reads as the
    // conservative `estimated`.
    expect(
      parseContextLayout({
        kind: `context_layout`,
        segments: [
          `nope`,
          { key: `mystery`, tokens: 5_000, source: `estimated` },
          { key: `tools`, tokens: 1.5, source: `measured` },
          { key: `base`, tokens: 21_000, source: `measured` },
          { key: `base`, tokens: 99_000, source: `estimated` },
          { key: `task`, tokens: -1, source: `estimated` },
          { key: `team`, tokens: 800, source: `vibes` },
        ],
      })
    ).toEqual([
      { key: `base`, tokens: 21_000, source: `measured` },
      { key: `team`, tokens: 800, source: `estimated` },
    ])
    // `detail` is cut to the contract's cap, and an empty one is no detail.
    const long = parseContextLayout({
      kind: `context_layout`,
      segments: [
        { key: `project`, tokens: 10, source: `estimated`, detail: `x`.repeat(500) },
        { key: `task`, tokens: 10, source: `estimated`, detail: `` },
      ],
    })
    expect(long?.[0].detail?.length).toBe(contract.contextLayout.detailMax)
    expect(long?.[1].detail).toBeUndefined()
  })

  // EXP-772: this name is mirrored ×4 - Android carries it verbatim, iOS as
  // `testModeChipIsTheOnlyComposerControl`, desktop as
  // `mode_chip_is_the_only_composer_control`; keep the four in step.
  it(`the mode chip is the only composer control`, () => {
    const config = parseConfigState(
      state({
        // An older publisher's options are ignored, not rendered.
        options: [{ id: `model`, label: `Model`, value: `opus` }],
        modes: [
          { id: `default`, label: `Default` },
          { id: `plan`, label: `Plan` },
        ],
        currentMode: `plan`,
      })
    )
    const chip = modeChip(config)
    expect([chip?.id, chip?.valueLabel]).toEqual([`mode`, `Plan`])
    expect(chip?.values).toEqual([
      { id: `default`, label: `Default` },
      { id: `plan`, label: `Plan` },
    ])
    // No modes on this run → no chip at all (codex advertises none).
    expect(modeChip(parseConfigState(state({ modes: [] })))).toBeNull()
    expect(modeChip(null)).toBeNull()
  })

  it(`an unknown current mode still reads something`, () => {
    const config = parseConfigState(
      state({ modes: [{ id: `plan`, label: `Plan` }], currentMode: `weird` })
    )
    expect(modeChip(config)?.valueLabel).toBe(`weird`)
    const blank = parseConfigState(
      state({ modes: [{ id: `plan`, label: `Plan` }], currentMode: undefined })
    )
    expect(modeChip(blank)?.valueLabel).toBe(CONFIG_DEFAULT_VALUE_LABEL)
  })

  // EXP-847: the session header's read-only chip — plan mode only.
  it(`the plan chip shows only while plan mode is in force`, () => {
    const modes = [
      { id: `default`, label: `Default` },
      { id: `plan`, label: `Plan` },
    ]
    expect(
      planModeChipLabel(parseConfigState(state({ modes, currentMode: `plan` })))
    ).toBe(`Plan`)
    // An approved ExitPlanMode switches the mode — the chip goes with it.
    expect(
      planModeChipLabel(
        parseConfigState(state({ modes, currentMode: `default` }))
      )
    ).toBeNull()
    expect(planModeChipLabel(parseConfigState(state({ modes: [] })))).toBeNull()
    expect(planModeChipLabel(null)).toBeNull()
  })

})

// EXP-772: the ACP coalescer flushes one assistant message as several
// narration events keyed by `messageId`.
// EXP-784/785/786: the shared wire additions' pure folds.
describe(`tool kinds, rate limit and diff bytes (EXP-784/785/786)`, () => {
  it(`TOOL_KINDS is the contract's toolKind list, byte-equal`, () => {
    expect([...TOOL_KINDS]).toEqual([...contract.toolKind.values])
    expect(parseToolKind(`switch_mode`)).toBe(`switch_mode`)
    expect(parseToolKind(`teleport`)).toBeUndefined()
    expect(parseToolKind(undefined)).toBeUndefined()
  })

  it(`parseRateLimit keeps a limited window and clears on ok/empty/junk`, () => {
    expect(
      parseRateLimit({
        kind: `rate_limit`,
        status: ` allowed_warning `,
        resetsAt: 1_700_000_000_000,
        message: ` 80% used `,
      })
    ).toEqual({
      status: `allowed_warning`,
      resetsAt: 1_700_000_000_000,
      message: `80% used`,
    })
    expect(parseRateLimit({ kind: `rate_limit`, status: `rejected`, resetsAt: -1 })).toEqual({
      status: `rejected`,
    })
    expect(parseRateLimit({ kind: `rate_limit`, status: `ok` })).toBeNull()
    expect(parseRateLimit({ kind: `rate_limit`, status: `` })).toBeNull()
    expect(parseRateLimit({ kind: `rate_limit` })).toBeNull()
    expect(parseRateLimit(null)).toBeNull()
    expect(rateLimitClears(` OK `)).toBe(true)
    expect(rateLimitClears(`allowed`)).toBe(false)
  })

  it(`a folded diff weighs against the byte budget`, () => {
    const base = feedItemBytes({ kind: `tool`, name: `Edit`, detail: `a.ts` })
    expect(feedItemBytes({ kind: `tool`, name: `Edit`, detail: `a.ts`, diff: `+abc\n` })).toBe(
      base + 5
    )
  })

  // EXP-895: and so does the command output a settle folded in.
  it(`a folded command output weighs against the byte budget`, () => {
    const base = feedItemBytes({ kind: `tool`, name: `Bash`, detail: `bun` })
    expect(
      feedItemBytes({ kind: `tool`, name: `Bash`, detail: `bun`, output: `ok\n` })
    ).toBe(base + 3)
    expect(
      feedItemBytes({
        kind: `tool`,
        name: `Bash`,
        detail: `bun`,
        diff: `+a\n`,
        output: `ok\n`,
      })
    ).toBe(base + 6)
  })
  it(`an api_error row weighs its message`, () => {
    const base = feedItemBytes({ kind: `api_error` })
    expect(feedItemBytes({ kind: `api_error`, message: `ECONNRESET` })).toBe(
      base + 10
    )
  })
})

// EXP-895: the ONE expanded row — the last item, and only while it is an
// unsettled tool call. Locked ×4 (desktop `live_tool_row_id`, ExpCore and
// Android `liveToolRowId`).
describe(`liveToolRowId`, () => {
  const item = (id: number, kind: string, over: Record<string, unknown> = {}) =>
    ({ id, kind, ...over }) as { id: number; kind: string; settled?: boolean }

  it(`names the trailing unsettled tool row and nothing else`, () => {
    expect(liveToolRowId([])).toBeUndefined()
    expect(liveToolRowId([item(1, `narration`)])).toBeUndefined()
    expect(liveToolRowId([item(1, `narration`), item(2, `tool`)])).toBe(2)
    // A settled trailing call is history — its `tool_update` landed.
    expect(
      liveToolRowId([item(1, `tool`), item(2, `tool`, { settled: true })])
    ).toBeUndefined()
    // Only the LAST row can be live, however many calls never settled.
    expect(liveToolRowId([item(1, `tool`), item(2, `tool`)])).toBe(2)
    // Anything the agent says after a call moves the transcript on.
    expect(
      liveToolRowId([item(1, `tool`), item(2, `narration`)])
    ).toBeUndefined()
    // A question or a user turn is not a tool row either.
    expect(
      liveToolRowId([item(1, `tool`), item(2, `user_message`)])
    ).toBeUndefined()
  })
})

describe(`narration fragments`, () => {
  const row = (over: Record<string, unknown>) => ({
    id: 1,
    kind: `narration`,
    text: `Looking`,
    ...over,
  })

  it(`appends onto the previous row with the same messageId`, () => {
    const feed = [row({ messageId: `m1` })]
    expect(
      mergeNarrationFragment(feed, { messageId: `m1`, text: ` at the code.` })
    ).toEqual([{ id: 1, kind: `narration`, text: `Looking at the code.`, messageId: `m1` }])
  })

  it(`never merges across a different message, a gap or a missing id`, () => {
    const feed = [row({ messageId: `m1` })]
    // Another message id.
    expect(
      mergeNarrationFragment(feed, { messageId: `m2`, text: `x` })
    ).toBeNull()
    // No id at all (an older publisher) — every event stays its own row.
    expect(mergeNarrationFragment(feed, { text: `x` })).toBeNull()
    // A row in between: the last row is not the narration any more.
    expect(
      mergeNarrationFragment(
        [...feed, { id: 2, kind: `tool`, text: `` }],
        { messageId: `m1`, text: `x` }
      )
    ).toBeNull()
    // An empty feed.
    expect(mergeNarrationFragment([], { messageId: `m1`, text: `x` })).toBeNull()
  })

  it(`keeps a subagent's fragments out of the main bubble`, () => {
    const feed = [row({ messageId: `m1` })]
    expect(
      mergeNarrationFragment(feed, {
        messageId: `m1`,
        text: `x`,
        subagentId: `sub-1`,
      })
    ).toBeNull()
  })

  // EXP-846: the LOOK-BACK. A subagent spawned inside one assistant message
  // pushes its own rows between that message's flushes — the real shape is
  // fragment A, the subagent's tool call, its update, fragment B. Those rows
  // belong to ANOTHER lane, so the second fragment still lands in the first
  // bubble instead of opening a second one.
  it(`merges across a different subagent's rows`, () => {
    const feed = [
      row({ id: 1, messageId: `m1`, text: `A` }),
      // The subagent's tool row — and its `tool_update`, which the store
      // folds INTO that row rather than appending one.
      { id: 2, kind: `tool`, name: `Grep`, subagentId: `sub-1`, settled: true },
      { id: 3, kind: `subagent`, subagentId: `sub-1`, status: `completed` },
    ]
    expect(
      mergeNarrationFragment(feed, { messageId: `m1`, text: `B` })
    ).toEqual([
      { id: 1, kind: `narration`, text: `AB`, messageId: `m1` },
      feed[1],
      feed[2],
    ])
  })

  // What the look-back does NOT loosen: a row in the fragment's OWN lane
  // still closes the bubble, so the merge is skipping scopes, not rows.
  it(`still breaks on a row in the fragment's own lane`, () => {
    const subFeed = [
      row({ id: 1, messageId: `m1`, subagentId: `sub-1` }),
      { id: 2, kind: `tool`, name: `Read`, subagentId: `sub-1` },
    ]
    expect(
      mergeNarrationFragment(subFeed, {
        messageId: `m1`,
        text: `x`,
        subagentId: `sub-1`,
      })
    ).toBeNull()
    // A main-lane tool call, a user turn or a question finishes a main bubble
    // exactly as before the look-back.
    for (const between of [
      { id: 2, kind: `tool`, name: `Bash` },
      { id: 2, kind: `user_message`, text: `stop` },
      { id: 2, kind: `question`, text: `which?` },
    ]) {
      expect(
        mergeNarrationFragment([row({ id: 1, messageId: `m1` }), between], {
          messageId: `m1`,
          text: `x`,
        })
      ).toBeNull()
    }
  })

  // A subagent's fragments merge into the subagent's OWN bubble across the
  // rows of a sibling subagent.
  it(`merges a subagent's fragments across a sibling's rows`, () => {
    const feed = [
      row({ id: 1, messageId: `m1`, text: `A`, subagentId: `sub-1` }),
      { id: 2, kind: `tool`, name: `Grep`, subagentId: `sub-2` },
    ]
    expect(
      mergeNarrationFragment(feed, {
        messageId: `m1`,
        text: `B`,
        subagentId: `sub-1`,
      })
    ).toEqual([
      {
        id: 1,
        kind: `narration`,
        text: `AB`,
        messageId: `m1`,
        subagentId: `sub-1`,
      },
      feed[1],
    ])
  })
})

// EXP-787: the gap ladder — the space ABOVE a row, chosen from the row before
// it. The same nine pairings are locked on desktop, iOS and Android; the
// numbers come from tokens.json `transcript`, so this asserts the RULE.
describe(`transcriptGap ladder`, () => {
  const {
    gapTurn: TURN,
    gapBlock: BLOCK,
    gapTool: TOOL,
    gapDefault: DEFAULT_GAP,
  } = designTokens.transcript

  const single = (kind: string) =>
    ({ kind: `single`, item: { id: 1, kind } }) as FeedRow<{
      id: number
      kind: string
    }>

  it(`classifies a sent user message as a turn`, () => {
    expect(rowClass(single(`user_message`))).toBe(`turn`)
  })

  it(`classifies prose rows`, () => {
    expect(rowClass(single(`narration`))).toBe(`prose`)
    expect(rowClass(single(`question`))).toBe(`prose`)
    expect(rowClass(single(`compaction`))).toBe(`prose`)
    expect(rowClass(single(`api_error`))).toBe(`prose`)
    expect(
      rowClass({ kind: `ask`, id: 1, askId: `a1`, items: [] })
    ).toBe(`prose`)
  })

  it(`classifies tool rows`, () => {
    expect(rowClass(single(`tool`))).toBe(`tool`)
    expect(rowClass(single(`permission`))).toBe(`tool`)
    expect(rowClass(single(`subagent`))).toBe(`tool`)
    expect(rowClass({ kind: `toolRun`, id: 1, items: [] })).toBe(`tool`)
    expect(
      rowClass({ kind: `subagent`, id: 1, subagentId: `s1`, items: [] })
    ).toBe(`tool`)
  })

  it(`gives the first rendered row no gap at all`, () => {
    expect(transcriptGap(null, `turn`)).toBe(0)
    expect(transcriptGap(null, `prose`)).toBe(0)
    expect(transcriptGap(null, `tool`)).toBe(0)
  })

  it(`opens and closes a user turn with the turn gap`, () => {
    expect(transcriptGap(`turn`, `turn`)).toBe(TURN)
    expect(transcriptGap(`turn`, `prose`)).toBe(TURN)
    expect(transcriptGap(`turn`, `tool`)).toBe(TURN)
    expect(transcriptGap(`prose`, `turn`)).toBe(TURN)
    expect(transcriptGap(`tool`, `turn`)).toBe(TURN)
  })

  it(`packs consecutive tool rows tightest`, () => {
    expect(transcriptGap(`tool`, `tool`)).toBe(DEFAULT_GAP)
  })

  it(`uses the tool gap where prose meets a tool row`, () => {
    expect(transcriptGap(`prose`, `tool`)).toBe(TOOL)
    expect(transcriptGap(`tool`, `prose`)).toBe(TOOL)
  })

  it(`separates two prose rows with the block gap`, () => {
    expect(transcriptGap(`prose`, `prose`)).toBe(BLOCK)
  })

  it(`matches the shared tokens`, () => {
    expect([TURN, BLOCK, TOOL, DEFAULT_GAP]).toEqual([16, 12, 12, 8])
  })
})

// EXP-788: the composer answers the pending card — which card, and what the
// typed reply sends. The strings are the ×4 copy contract.
describe(`pending card routing (EXP-788)`, () => {
  // `kind` must stay a LITERAL on both card shapes: `pendingAnswerable`
  // narrows its return with `Extract<T, { kind: \`question\` }>`, which
  // collapses to `never` the moment the feed's element type widens `kind` to
  // `string` (a bare object literal does exactly that).
  type QuestionCard = AnswerableCard & { kind: `question` }
  type NarrationCard = { id: number; kind: `narration`; text: string }
  // `over` stays a loose overlay because the fixtures deliberately carry
  // wire fields `AnswerableOption` does not declare (a plan option's
  // `description`); the assertion below is what re-pins `kind`.
  const question = (
    id: number,
    over: Record<string, unknown> = {}
  ): QuestionCard =>
    ({
      id,
      kind: `question`,
      text: `Which?`,
      options: [
        { key: `1`, label: `Refactor` },
        { key: `2`, label: `Rewrite` },
      ],
      multiSelect: false,
      planMode: false,
      questionId: `q-${id}`,
      ...over,
    }) as QuestionCard
  const plan = (id: number): QuestionCard =>
    question(id, {
      planMode: true,
      options: [
        { key: `exit-plan-bypass`, label: `Yes` },
        { key: `exit-plan-clear-bypass`, label: `Yes, and start with a fresh context` },
        {
          key: `reject`,
          label: `No, keep planning`,
          description: `Sends your next message back to planning`,
        },
      ],
    })
  const active = (...ids: number[]) => new Set(ids)

  it(`picks the newest active card and skips one whose answer is in flight`, () => {
    const feed: (QuestionCard | NarrationCard)[] = [
      { id: 0, kind: `narration`, text: `hi` },
      question(1),
      plan(2),
    ]
    expect(pendingAnswerable(feed, active(1, 2), {})?.id).toBe(2)
    const locked: AnswerStates = {
      [`q-2`]: { keys: [`reject`], labels: [`No`], status: `sending` },
    }
    expect(pendingAnswerable(feed, active(1, 2), locked)?.id).toBe(1)
    expect(pendingAnswerable(feed, active(), {})).toBeNull()
    // A resolved card is never active (activeQuestionIds already drops it);
    // an inactive one is never pending even when unlocked.
    expect(pendingAnswerable(feed, active(2), {})?.id).toBe(2)
  })

  it(`a plan card rejects and forwards the text as the next message`, () => {
    expect(freeAnswerFor(plan(2), `  drop the cache layer  `)).toEqual({
      keys: [`reject`],
      labels: [`No, keep planning`],
      followUp: `drop the cache layer`,
    })
    // A plan card with one option has no reject to pick.
    expect(
      freeAnswerFor(
        plan(2) as ReturnType<typeof plan> & { options: unknown[] },
        ``
      )
    ).toBeNull()
    expect(
      freeAnswerFor(question(3, { planMode: true, options: [{ key: `y`, label: `Yes` }] }), `x`)
    ).toBeNull()
  })

  it(`a question rides its free-text row, else the mapper's text key`, () => {
    expect(freeAnswerFor(question(1), `purple`)).toEqual({
      keys: [FREE_TEXT_KEY],
      labels: [`purple`],
      text: `purple`,
    })
    const withRow = question(1, {
      options: [
        { key: `1`, label: `Red` },
        { key: `text`, label: `Type something.`, freeText: true },
      ],
    })
    expect(freeAnswerFor(withRow, `purple`)).toEqual({
      keys: [`text`],
      labels: [`purple`],
      text: `purple`,
    })
    expect(freeAnswerFor(question(1), `   `)).toBeNull()
  })

  it(`number chips and hotkeys cover 1-9 only`, () => {
    expect(optionHotkey(0)).toBe(`1`)
    expect(optionHotkey(8)).toBe(`9`)
    expect(optionHotkey(9)).toBeNull()
    const options = Array.from({ length: 12 }, (_, i) => ({ key: `k${i}` }))
    expect(optionForHotkey(options, `1`)?.key).toBe(`k0`)
    expect(optionForHotkey(options, `9`)?.key).toBe(`k8`)
    expect(optionForHotkey(options, `0`)).toBeNull()
    expect(optionForHotkey(options.slice(0, 2), `3`)).toBeNull()
    expect(optionForHotkey(options, `a`)).toBeNull()
    expect(optionForHotkey(options, `Enter`)).toBeNull()
  })

  // EXP-820: the free answer is typed in the card, under the row that opens
  // it — copy locked here because the natives mirror it by hand.
  it(`the inline field copy is byte-locked ×4`, () => {
    expect(FREE_TEXT_PLACEHOLDER).toBe(`Type your answer…`)
    expect(PLAN_FEEDBACK_PLACEHOLDER).toBe(`Tell the agent what to change…`)
    expect(BACK_TO_CURRENT_STEP).toBe(`Back to current step`)
  })

  it(`a free-text row and a plan's reject open the inline field, nothing else does`, () => {
    const withRow = question(1, {
      options: [
        { key: `1`, label: `Red` },
        { key: `text`, label: `Type something.`, freeText: true },
      ],
    })
    expect(opensInlineField(withRow, 0)).toBe(false)
    expect(opensInlineField(withRow, 1)).toBe(true)
    expect(opensInlineField(withRow, 2)).toBe(false)
    expect(opensInlineField(plan(2), 0)).toBe(false)
    expect(opensInlineField(plan(2), 1)).toBe(false)
    expect(opensInlineField(plan(2), 2)).toBe(true)
    // A plan with one option has no reject.
    expect(
      opensInlineField(
        question(3, { planMode: true, options: [{ key: `y`, label: `Yes` }] }),
        0
      )
    ).toBe(false)
  })
})

// EXP-820 review: the composer hides only for a card this viewer can answer
// on the tab it is looking at — narrower than the header's "Needs your
// input" (`activeQuestionIds`), which counts every unresolved card.
describe(`hasPendingCard`, () => {
  const question = (
    id: number,
    over: Record<string, unknown> = {}
  ) => ({
    id,
    kind: `question`,
    text: `Which?`,
    options: [{ key: `1`, label: `Refactor` }],
    multiSelect: false,
    planMode: false,
    questionId: `q-${id}`,
    ...over,
  })
  const active = (...ids: number[]) => new Set(ids)

  it(`is pending for an active, id-bearing card on Main`, () => {
    const feed = [{ id: 0, kind: `narration`, text: `hi` }, question(1)]
    expect(hasPendingCard(feed, active(1), {}, null)).toBe(true)
    // Resolved cards are not active; nothing active = nothing pending.
    expect(hasPendingCard(feed, active(), {}, null)).toBe(false)
    expect(hasPendingCard([], active(1), {}, null)).toBe(false)
  })

  it(`an id-less card is unanswerable, so it never hides the composer`, () => {
    const feed = [question(1, { questionId: undefined })]
    expect(hasPendingCard(feed, active(1), {}, null)).toBe(false)
    // A second, answerable card still counts.
    expect(
      hasPendingCard([...feed, question(2)], active(1, 2), {}, null)
    ).toBe(true)
  })

  it(`counts only the cards the visible tab renders`, () => {
    // Questions are never subagent-scoped (`isSubagentScoped`), so they
    // render on Main — a subagent tab shows none of them.
    const feed = [question(1)]
    expect(hasPendingCard(feed, active(1), {}, null)).toBe(true)
    expect(hasPendingCard(feed, active(1), {}, `sub-1`)).toBe(false)
    // A stray subagentId on a question does not move it off Main either —
    // the projection ignores it, so the rule does too.
    const stamped = [question(2, { subagentId: `sub-1` })]
    expect(hasPendingCard(stamped, active(2), {}, `sub-1`)).toBe(false)
    expect(hasPendingCard(stamped, active(2), {}, null)).toBe(true)
  })

  it(`a timed-out answer frees the composer; an in-flight or acked one does not`, () => {
    const feed = [question(1)]
    const at = (status: AnswerStatus): AnswerStates => ({
      [`q-1`]: { keys: [`1`], labels: [`Refactor`], status },
    })
    expect(hasPendingCard(feed, active(1), at(`sending`), null)).toBe(true)
    expect(hasPendingCard(feed, active(1), at(`acked`), null)).toBe(true)
    expect(hasPendingCard(feed, active(1), at(`error`), null)).toBe(false)
    // The lock is keyed by wire id — another card's failure changes nothing.
    const other: AnswerStates = {
      [`q-9`]: { keys: [`1`], labels: [`Refactor`], status: `error` },
    }
    expect(hasPendingCard(feed, active(1), other, null)).toBe(true)
  })
})

// EXP-785: the collapsed group's caption is the contract summary over the
// rows' kinds; a kind-less row (pre-EXP-785 publisher) counts as `other`.
describe(`tool group caption (EXP-785)`, () => {
  it(`summarises kinds, dedupes edited paths and lists failures last`, () => {
    expect(
      toolGroupCaption([
        { toolKind: `execute` },
        { toolKind: `execute`, failed: true },
        { toolKind: `edit`, detail: `src/a.ts` },
        { toolKind: `edit`, detail: `src/a.ts` },
        { toolKind: `edit`, detail: `src/b.ts` },
        { toolKind: `read`, detail: `src/c.ts` },
      ])
    ).toBe(`Ran 2 commands · edited 2 files · read 1 file · 1 failed`)
  })

  it(`counts kind-less rows as other tools`, () => {
    expect(toolGroupCaption([{}, {}, { toolKind: `think` }])).toBe(`Used 3 tools`)
    expect(toolGroupCaption([])).toBe(`No tool calls`)
  })
})

// EXP-784: the banner strings.
describe(`rate-limit banner (EXP-784)`, () => {
  const now = new Date(1_700_000_000_000)

  it(`prefers the agent's message and counts down to the reset`, () => {
    expect(
      rateLimitBanner(
        {
          status: `rejected`,
          message: `5-hour limit reached`,
          resetsAt: 1_700_000_000_000 + 2 * 3_600_000 + 10 * 60_000,
        },
        now
      )
    ).toEqual({ text: `5-hour limit reached`, resets: `resets in 2h 10m` })
  })

  it(`falls back on the status and omits the reset when unknown`, () => {
    expect(rateLimitBanner({ status: `rejected` }, now)).toEqual({
      text: `Rate limit reached`,
      resets: null,
    })
  })

  // EXP-818: a warning is not a wall — the agent keeps working and the Usage
  // sheet carries the percentage; only the agent's own notice makes it one.
  it(`is no banner at all for a warning without a notice`, () => {
    // FEED-61: the muted caption names the wall's scope, ×4.
    expect(rateLimitDetail(`resets in 2h 10m`)).toBe(`resets in 2h 10m · per account`)
    expect(rateLimitDetail(null)).toBe(`per account`)
    expect(rateLimitBanner({ status: `allowed_warning` }, now)).toBeNull()
    expect(rateLimitIsWall({ status: `allowed_warning` })).toBe(false)
    expect(rateLimitIsWall({ status: `allowed_warning`, message: `You've hit your limit` })).toBe(true)
    expect(rateLimitIsWall({ status: `rejected` })).toBe(true)
  })

  // EXP-831: the banner outlived its reset over a working run. Past the
  // stamp (plus a minute of skew) it is no banner; a wall with no stamp
  // stays until the slot clears.
  it(`drops itself once the reset is more than a minute behind`, () => {
    const at = now.getTime() - 61_000
    expect(rateLimitBanner({ status: `rejected`, resetsAt: at }, now)).toBeNull()
    expect(rateLimitExpired({ status: `rejected`, resetsAt: at }, now)).toBe(true)
    expect(
      rateLimitBanner(
        { status: `rejected`, message: `You've hit your session limit`, resetsAt: at },
        now
      )
    ).toBeNull()
    expect(rateLimitBanner({ status: `rejected`, resetsAt: now.getTime() - 30_000 }, now)).toEqual({
      text: `Rate limit reached`,
      resets: `resets soon`,
    })
    expect(rateLimitExpired({ status: `rejected` }, now)).toBe(false)
    expect(rateLimitBanner({ status: `rejected` }, now)).not.toBeNull()
  })

  it(`scales a seconds-valued resetsAt up to ms`, () => {
    expect(rateLimitResetsAtMs(1_700_000_000)).toBe(1_700_000_000_000)
    expect(rateLimitResetsAtMs(1_700_000_000_000)).toBe(1_700_000_000_000)
    expect(
      rateLimitBanner({ status: `rejected`, resetsAt: 1_700_000_000 + 45 * 60 }, now)?.resets
    ).toBe(`resets in 45m`)
  })
})

// EXP-848/847/846: the turn slot, the working predicate and the two optional
// wire fields. Mirrored ×4 (desktop `feed.rs`, iOS + Android `AgentFeed`).
describe(`turn state + working predicate (EXP-848)`, () => {
  const base = {
    live: true,
    sessionEnded: false,
    turnState: `started` as const,
    awaitingInput: false,
    needsInput: false,
    blocked: false,
    compacting: false,
  }

  it(`parseTurnState takes only contract values`, () => {
    expect(parseTurnState({ kind: `turn`, state: ` started ` })).toBe(`started`)
    expect(parseTurnState({ kind: `turn`, state: `ended` })).toBe(`ended`)
    expect(parseTurnState({ kind: `turn`, state: `thinking` })).toBeNull()
    expect(parseTurnState({ kind: `turn` })).toBeNull()
    expect(parseTurnState(null)).toBeNull()
    expect([...contract.turnState.values]).toEqual([`started`, `ended`])
  })

  it(`works only mid-turn, and every blocker stands it down`, () => {
    expect(sessionIsWorking(base)).toBe(true)
    expect(sessionIsWorking({ ...base, turnState: `ended` })).toBe(false)
    expect(sessionIsWorking({ ...base, live: false })).toBe(false)
    expect(sessionIsWorking({ ...base, sessionEnded: true })).toBe(false)
    expect(sessionIsWorking({ ...base, awaitingInput: true })).toBe(false)
    expect(sessionIsWorking({ ...base, needsInput: true })).toBe(false)
    expect(sessionIsWorking({ ...base, blocked: true })).toBe(false)
    expect(sessionIsWorking({ ...base, compacting: true })).toBe(false)
  })

  it(`subagentLabel prefers the spawning call's title (EXP-847)`, () => {
    expect(subagentLabel({ agentType: `general-purpose`, title: ` Audit ` })).toBe(
      `Audit`
    )
    expect(subagentLabel({ agentType: `general-purpose`, title: `  ` })).toBe(
      `general-purpose`
    )
    expect(subagentLabel({ agentType: `general-purpose` })).toBe(`general-purpose`)
    expect(
      summarizeSubagentRow([
        { kind: `subagent`, agentType: `general-purpose`, status: `started`, title: `Audit` },
        { kind: `subagent`, agentType: `general-purpose`, status: `completed` },
      ]).title
    ).toBe(`Audit`)
  })

  it(`parseToolPreview keeps the named fields, clamped (EXP-846)`, () => {
    expect(
      parseToolPreview({
        id: ` abc `,
        identifier: `EXP-848`,
        title: `t`.repeat(400),
        url: `https://example.test/pr/1`,
        status: `open`,
        count: 2.6,
        extra: `dropped`,
      })
    ).toEqual({
      id: `abc`,
      identifier: `EXP-848`,
      title: `t`.repeat(200),
      url: `https://example.test/pr/1`,
      status: `open`,
      count: 3,
    })
    expect(parseToolPreview({ count: 0 })).toEqual({ count: 0 })
    expect(parseToolPreview({ title: `   `, count: -2 })).toBeNull()
    expect(parseToolPreview(null)).toBeNull()
  })
})

// ── EXP-846: the Exponential MCP tool row ───────────────────────────────────

describe(`expToolDisplay`, () => {
  it(`recognises our tools through every MCP namespace`, () => {
    expect(expToolDisplay(`mcp__exponential__exponential_issues_create`)?.name).toBe(
      `issues_create`
    )
    expect(expToolDisplay(`exponential_pr_open`)?.name).toBe(`pr_open`)
    expect(expToolDisplay(`exponential.exponential_issues_list`)?.name).toBe(
      `issues_list`
    )
  })

  it(`keeps another server's tool out`, () => {
    // The contract PREFIX has to sit right in front of the row name.
    expect(expToolDisplay(`mcp__linear__issues_create`)).toBeNull()
    expect(expToolDisplay(`issues_create`)).toBeNull()
    expect(expToolDisplay(`Bash`)).toBeNull()
    expect(expToolDisplay(`exponential_issues_invented`)).toBeNull()
    expect(expToolDisplay(undefined)).toBeNull()
  })

  it(`reads progressive while the call runs and done once it settled`, () => {
    const row = expToolDisplay(`exponential_issues_create`)!
    expect(expToolCaption(row, false)).toBe(`Creating issue`)
    expect(expToolCaption(row, true)).toBe(`Created issue`)
    // The contract names the subject field and the preview kind.
    expect(row.subjectKey).toBe(`title`)
    expect(row.result).toBe(`issue`)
  })
})

// ── EDE-271: computer-server tools read their contract captions ─────────────

describe(`computer tool steps`, () => {
  it(`the status line reads the caption, never the raw name`, () => {
    expect(lastToolLine([{ kind: `tool`, name: `mcp__computer__screenshot`, settled: false }])).toBe(`Taking screenshot`)
    expect(lastToolLine([{ kind: `tool`, name: `mcp__computer__type`, detail: `hello`, settled: true }])).toBe(`Typed hello`)
    // Another server's same-named tool stays raw.
    expect(lastToolLine([{ kind: `tool`, name: `mcp__other__type`, settled: true }])).toBe(`mcp__other__type`)
  })
})

// ── EXP-862: the built-in tools list (settings) ─────────────────────────────

describe(`builtinExpTools`, () => {
  it(`lists every contract tool with its wire name, title and blurb`, () => {
    const tools = builtinExpTools()
    expect(tools.length).toBe(contract.expToolDisplay.tools.filter((row) => !row.aliasOf).length)
    expect(tools.some((tool) => tool.name.includes(`team_config`))).toBe(false)
    expect(tools).toContainEqual({
      name: `exponential_issues_create`,
      title: `Create issue`,
      blurb: `Files an issue on a board, with description, labels and assignee.`,
    })
    for (const tool of tools) {
      // The RAW wire name is the row's tooltip, so it carries the prefix.
      expect(tool.name.startsWith(contract.expToolDisplay.prefix)).toBe(true)
      expect(expToolDisplay(tool.name)?.title).toBe(tool.title)
      expect(tool.blurb.length).toBeLessThanOrEqual(120)
    }
  })
})

// ── EXP-850 ─────────────────────────────────────────────────────────────────

describe(`pending cards move to the bottom (§9)`, () => {
  const item = (id: number, kind: string, over: Record<string, unknown> = {}) =>
    ({ id, kind, ...over }) as {
      id: number
      kind: string
      askId?: string
      resolved?: boolean
    }

  it(`an unresolved question row follows every later row`, () => {
    const feed = [
      item(1, `narration`),
      item(2, `question`, { questionId: `q1` }),
      item(3, `tool`),
      item(4, `narration`),
    ]
    expect(groupFeedRows(feed).map((row) => row.kind)).toEqual([
      `single`,
      `single`,
      `single`,
      `single`,
    ])
    expect(
      groupFeedRows(feed).map((row) =>
        row.kind === `single` ? row.item.id : row.id
      )
    ).toEqual([1, 3, 4, 2])
  })

  it(`a resolved card returns to its natural position`, () => {
    const feed = [
      item(1, `question`, { questionId: `q1`, resolved: true }),
      item(2, `tool`),
    ]
    expect(
      groupFeedRows(feed).map((row) =>
        row.kind === `single` ? row.item.id : row.id
      )
    ).toEqual([1, 2])
  })

  it(`two pending cards keep their relative order`, () => {
    const feed = [
      item(1, `question`, { questionId: `q1` }),
      item(2, `question`, { questionId: `q2` }),
      item(3, `narration`),
    ]
    expect(
      groupFeedRows(feed).map((row) =>
        row.kind === `single` ? row.item.id : row.id
      )
    ).toEqual([3, 1, 2])
  })

  it(`an ask group moves as one while any step is pending`, () => {
    const feed = [
      item(1, `question`, { askId: `ask`, questionId: `q1`, resolved: true }),
      item(2, `question`, { askId: `ask`, questionId: `q2` }),
      item(3, `tool`),
    ]
    const rows = groupFeedRows(feed)
    expect(rows.map((row) => row.kind)).toEqual([`single`, `ask`])
    expect(rowIsPendingCard(rows[1])).toBe(true)
  })

  it(`a fully answered ask stays put`, () => {
    const feed = [
      item(1, `question`, { askId: `ask`, questionId: `q1`, resolved: true }),
      item(2, `question`, { askId: `ask`, questionId: `q2`, resolved: true }),
      item(3, `tool`),
    ]
    expect(groupFeedRows(feed).map((row) => row.kind)).toEqual([
      `ask`,
      `single`,
    ])
  })
})

describe(`a workflow tool row never joins a tool run (§3)`, () => {
  const item = (id: number, over: Record<string, unknown> = {}) =>
    ({ id, kind: `tool`, ...over }) as {
      id: number
      kind: string
      workflowId?: string
    }

  it(`splits the run around it`, () => {
    const feed = [
      item(1),
      item(2, { workflowId: `toolu_w` }),
      item(3),
      item(4),
    ]
    expect(groupFeedRows(feed)).toEqual([
      { kind: `single`, item: feed[0] },
      { kind: `single`, item: feed[1] },
      { kind: `toolRun`, id: 3, items: [feed[2], feed[3]] },
    ])
  })
})

describe(`parseWorkflow`, () => {
  const wire = {
    kind: `workflow`,
    id: `toolu_017aGvi2moAfSykrRA4LmyT4`,
    name: `wire-probe`,
    description: `Probe the workflow progress wire`,
    status: `running`,
    phases: [
      { index: 1, title: `Alpha` },
      { index: 2, title: `Beta` },
    ],
    agents: [
      {
        index: 1,
        label: `alpha:one`,
        phaseIndex: 1,
        agentId: `a0ce244c651aaa623`,
        model: `claude-haiku-4-5-20251001`,
        state: `done`,
        tokens: 9629,
        toolCalls: 0,
        durationMs: 1075,
        resultPreview: `ok`,
      },
      { index: 2, label: `alpha:two`, phaseIndex: 1, state: `queued` },
    ],
    summary: `Dynamic workflow completed`,
  }

  it(`folds the wire frame verbatim`, () => {
    const workflow = parseWorkflow(wire)
    expect(workflow).not.toBeNull()
    expect(workflow?.id).toBe(wire.id)
    expect(workflow?.name).toBe(`wire-probe`)
    expect(workflow?.status).toBe(`running`)
    expect(workflow?.phases).toEqual([
      { index: 1, title: `Alpha` },
      { index: 2, title: `Beta` },
    ])
    expect(workflow?.agents[0]).toEqual({
      index: 1,
      label: `alpha:one`,
      phaseIndex: 1,
      agentId: `a0ce244c651aaa623`,
      model: `claude-haiku-4-5-20251001`,
      state: `done`,
      tokens: 9629,
      toolCalls: 0,
      durationMs: 1075,
      lastTool: undefined,
      lastToolSummary: undefined,
      resultPreview: `ok`,
      error: undefined,
    })
    expect(workflow?.summary).toBe(`Dynamic workflow completed`)
  })

  it(`needs an id and a name, nothing else`, () => {
    expect(parseWorkflow({ name: `x`, status: `running` })).toBeNull()
    expect(parseWorkflow({ id: `w`, status: `running` })).toBeNull()
    expect(parseWorkflow(null)).toBeNull()
    expect(parseWorkflow({ id: `w`, name: `x` })).toEqual({
      id: `w`,
      name: `x`,
      description: undefined,
      status: `running`,
      phases: [],
      agents: [],
      summary: undefined,
      at: undefined,
    })
  })

  it(`an unknown status reads as running and an unknown agent state as queued`, () => {
    const workflow = parseWorkflow({
      ...wire,
      status: `simmering`,
      agents: [{ index: 1, state: `dreaming` }],
    })
    expect(workflow?.status).toBe(`running`)
    expect(workflow?.agents[0].state).toBe(`queued`)
  })

  it(`clamps every string to the contract's preview cap`, () => {
    const long = `x`.repeat(400)
    const workflow = parseWorkflow({ ...wire, name: long, summary: long })
    expect(workflow?.name.length).toBe(contract.steerWorking.previewMax)
    expect(workflow?.summary?.length).toBe(contract.steerWorking.previewMax)
  })

  it(`drops malformed phases and agents instead of the card`, () => {
    const workflow = parseWorkflow({
      ...wire,
      phases: [{ index: 1 }, `nope`, { title: `Beta` }, { index: 2, title: `Beta` }],
      agents: [{ label: `no index` }, { index: 3, state: `running` }],
    })
    expect(workflow?.phases).toEqual([{ index: 2, title: `Beta` }])
    expect(workflow?.agents.map((agent) => agent.index)).toEqual([3])
  })
})

describe(`EXP-1321/1324: the Queue's inputs`, () => {
  it(`reads a wire start and ignores a bad one`, () => {
    expect(
      parseBackgroundTasks({
        tasks: [
          { id: `a`, kind: `shell`, description: `x`, startedAt: 1_792_000_000_000 },
          { id: `b`, kind: `shell`, description: `y`, startedAt: `soon` },
        ],
      })
    ).toEqual([
      { id: `a`, kind: `shell`, description: `x`, startedAt: 1_792_000_000_000 },
      { id: `b`, kind: `shell`, description: `y` },
    ])
  })

  it(`stamps first sight, keeps it, forgets a finished id`, () => {
    const seen = new Map<string, number>()
    const one = stampBackgroundStarts(
      [{ id: `a`, kind: `shell`, description: `x` }],
      seen,
      100
    )
    expect(one[0]?.startedAt).toBe(100)
    const two = stampBackgroundStarts(
      [{ id: `a`, kind: `shell`, description: `x` }],
      seen,
      900
    )
    expect(two[0]?.startedAt).toBe(100)
    stampBackgroundStarts([], seen, 1000)
    expect(seen.size).toBe(0)
  })

  it(`folds the task list, background work and open waits into taskQueue`, () => {
    const queue = sessionTaskQueue({
      taskList: [
        { content: `Profile the launch path`, status: `completed` },
        { content: `Measuring on the Galaxy A54`, status: `in_progress` },
        { content: `Open the PR with the numbers`, status: `pending` },
      ],
      backgroundTasks: [
        { id: `b1`, kind: `shell`, description: `Rerun the captures`, startedAt: 0 },
        { id: `a1`, kind: `agent`, description: `Explore` },
      ],
      feed: [
        { id: 7, kind: `tool`, name: `TaskOutput`, detail: `the captures`, toolKind: `wait` },
        { id: 8, kind: `tool`, name: `TaskOutput`, toolKind: `wait`, settled: true },
      ],
      now: 130_000,
    })
    expect(queue?.todo.title).toBe(`4 to do`)
    expect(queue?.todo.items.map((item) => [item.key, item.description])).toEqual([
      [`task:1`, null],
      [`background:b1`, `2m 10s`],
      [`wait:7`, null],
      [`task:2`, null],
    ])
    expect(queue?.completed?.title).toBe(`1 completed`)
  })

  it(`nothing to do is no Queue`, () => {
    expect(sessionTaskQueue({ taskList: [], feed: [], now: 0 })).toBeNull()
  })

  it(`a subagent's span runs from its first start to its completion, or now`, () => {
    const started = { kind: `subagent`, status: `started`, at: 1_000 }
    expect(subagentDurationMs([started], 32_000)).toBe(31_000)
    expect(
      subagentDurationMs([started, { kind: `subagent`, status: `completed`, at: 73_000 }], 99_000)
    ).toBe(72_000)
    expect(subagentDurationMs([{ kind: `subagent`, status: `started` }], 5)).toBeNull()
  })

  it(`a thought is a tool-class row in the gap ladder`, () => {
    expect(rowClass({ kind: `single`, item: { id: 1, kind: `thought` } })).toBe(`tool`)
  })
})

describe(`parseBackgroundTasks`, () => {
  it(`folds the wire list`, () => {
    expect(
      parseBackgroundTasks({
        kind: `background_tasks`,
        tasks: [
          {
            id: `b4mwz6csc`,
            kind: `shell`,
            description: `Sleep in the background`,
            toolId: `toolu_01MCRoRaXN1cvEsHJzDEg2B3`,
          },
        ],
      })
    ).toEqual([
      {
        id: `b4mwz6csc`,
        kind: `shell`,
        description: `Sleep in the background`,
        toolId: `toolu_01MCRoRaXN1cvEsHJzDEg2B3`,
      },
    ])
  })

  it(`an empty list is a real answer, a broken payload is not`, () => {
    expect(parseBackgroundTasks({ kind: `background_tasks`, tasks: [] })).toEqual(
      []
    )
    expect(parseBackgroundTasks({ kind: `background_tasks` })).toBeNull()
    expect(parseBackgroundTasks(`nope`)).toBeNull()
  })

  it(`an unknown kind reads as other and a nameless task is dropped`, () => {
    expect(
      parseBackgroundTasks({
        tasks: [
          { id: `a`, kind: `quantum`, description: `Run it` },
          { id: `b`, kind: `shell` },
          { kind: `shell`, description: `no id` },
        ],
      })
    ).toEqual([{ id: `a`, kind: `other`, description: `Run it`, toolId: undefined }])
  })
})

// EXP-861: the device-held message queue, a latest-wins slot like the tasks.
describe(`parseQueue`, () => {
  it(`folds the wire list in order`, () => {
    expect(
      parseQueue({
        kind: `queue`,
        messages: [
          { id: `m1`, text: `first` },
          { id: `m2`, text: `second ![image](/api/attachments/abc)` },
        ],
        at: 123,
      })
    ).toEqual([
      { id: `m1`, text: `first` },
      { id: `m2`, text: `second ![image](/api/attachments/abc)` },
    ])
  })

  it(`an empty list is a real answer, a broken payload is not`, () => {
    expect(parseQueue({ kind: `queue`, messages: [] })).toEqual([])
    expect(parseQueue({ kind: `queue` })).toEqual([])
    expect(parseQueue({ kind: `queue`, messages: `nope` })).toBeNull()
    expect(parseQueue(null)).toBeNull()
  })

  it(`drops entries without an id or text and caps the list at the wire max`, () => {
    expect(
      parseQueue({
        messages: [
          { id: ``, text: `no id` },
          { id: `m1` },
          { id: `m2`, text: `   ` },
          { text: `no id at all` },
          { id: `m3`, text: `kept` },
        ],
      })
    ).toEqual([{ id: `m3`, text: `kept` }])
    const many = Array.from({ length: QUEUE_MAX_MESSAGES + 5 }, (_, ix) => ({
      id: `m${ix}`,
      text: `t${ix}`,
    }))
    expect(parseQueue({ messages: many })).toHaveLength(QUEUE_MAX_MESSAGES)
  })

  // EXP-873: `sent` rides the wire only when true — a line already with the
  // agent (no × for it); anything else reads as held.
  it(`reads the sent flag and nothing else as sent`, () => {
    expect(
      parseQueue({
        kind: `queue`,
        messages: [
          { id: `m1`, text: `held` },
          { id: `m2`, text: `with the agent`, sent: true },
          { id: `m3`, text: `not a flag`, sent: `yes` },
        ],
      })
    ).toEqual([
      { id: `m1`, text: `held` },
      { id: `m2`, text: `with the agent`, sent: true },
      { id: `m3`, text: `not a flag` },
    ])
  })

  // The ×4 strings — the natives lock the same bytes.
  it(`keeps the shared captions`, () => {
    expect(QUEUE_STRIP_TITLE).toBe(`Queued`)
    expect(QUEUE_REMOVE_LABEL).toBe(`Remove from queue`)
  })
})

describe(`runningWorkflow and the phase strip`, () => {
  const workflow = (id: string, status: string) => ({
    id,
    name: id,
    status: status as `running`,
    phases: [],
    agents: [],
  })

  it(`is the NEWEST still-running card`, () => {
    expect(
      runningWorkflow([
        workflow(`a`, `running`),
        workflow(`b`, `completed`),
        workflow(`c`, `running`),
      ])?.id
    ).toBe(`c`)
    expect(runningWorkflow([workflow(`a`, `completed`)])).toBeNull()
    expect(runningWorkflow([])).toBeNull()
  })

  it(`EXP-1240: a workflow's Work card is the contract model over its agents`, () => {
    const wf = {
      id: `w`,
      name: `ship`,
      status: `running` as const,
      phases: [
        { index: 2, title: `Implement` },
        { index: 1, title: `Survey` },
        { index: 3, title: `Verify` },
      ],
      agents: [
        { index: 3, phaseIndex: 2, state: `running` as const, agentId: `ag-3` },
        { index: 1, phaseIndex: 1, state: `done` as const, durationMs: 60_000, model: `claude-opus-5-5` },
        { index: 2, phaseIndex: 1, state: `done` as const, durationMs: 90_000, agentId: `ag-2` },
        { index: 4, state: `queued` as const, label: `loose` },
      ],
    }
    const card = workflowWorkCard(wf)
    expect(card.progress).toBe(`2 / 4`)
    // The sum of the phases' spans: Survey's longest lane.
    expect(workflowElapsedMs(wf)).toBe(90_000)
    expect(card.elapsed).toBe(`1m`)
    expect(card.rows.map((row) => row.type)).toEqual([`folded`, `phase`, `phase`, `phase`])
    // The folded row spelled out: Survey's two lanes, the card's wording.
    expect(workflowFoldedPhases(wf, card)).toEqual([
      {
        title: `Survey`,
        duration: `1m`,
        lanes: [
          { label: `Agent 1`, model: `opus`, state: `done`, duration: `1m 0s` },
          { label: `Agent 2`, model: null, state: `done`, duration: `1m 30s` },
        ],
      },
    ])
    // Phase positions follow the segments: 0 Survey, 1 Implement, 2 Verify,
    // 3 the loose Agents.
    expect(workflowLaneAgent(wf, { phase: 0, lane: 1 })?.agentId).toBe(`ag-2`)
    expect(workflowLaneAgent(wf, { phase: 1, lane: 0 })?.agentId).toBe(`ag-3`)
    expect(workflowLaneAgent(wf, { phase: 3, lane: 0 })?.label).toBe(`loose`)
    expect(workflowLaneAgent(wf, { phase: 2, lane: 0 })).toBeNull()
  })

  it(`#EXP-2630: a capped phase's lane opens the agent it shows`, () => {
    const states = [`done`, `done`, `running`, `queued`, `queued`, `error`, `queued`, `running`] as const
    const wf = {
      id: `w`,
      name: `cap`,
      status: `running` as const,
      phases: [{ index: 1, title: `Verify` }],
      agents: states.map((state, i) => ({ index: i + 1, phaseIndex: 1, state, agentId: `ag-${i + 1}` })),
    }
    const card = workflowWorkCard(wf)
    const row = card.rows[0]
    expect(row.type === `phase` && row.more).toBe(`+2 more`)
    // Shown (index order): 3, 4, 5, 6, 7, 8 (the two done ones counted).
    expect([0, 1, 5].map((lane) => workflowLaneAgent(wf, { phase: 0, lane })?.agentId)).toEqual([`ag-3`, `ag-4`, `ag-8`])
  })

  it(`EXP-1240: nothing folds, nothing is spelled out`, () => {
    const wf = {
      id: `w`,
      name: `probe`,
      status: `running` as const,
      phases: [{ index: 1, title: `Alpha` }],
      agents: [],
    }
    const card = workflowWorkCard(wf)
    expect(card.elapsed).toBeNull()
    expect(workflowFoldedPhases(wf, card)).toEqual([])
  })

  it(`EXP-1240: the task list and a subagent are Work cards too`, () => {
    const tasks = taskListWorkCard([
      { content: `One`, status: `completed` },
      { content: `Two`, status: `in_progress` },
    ])
    expect(tasks.progress).toBe(`1 / 2`)
    expect(tasks.rows).toEqual([{ type: `task`, label: `Two`, state: `running` }])
    const sub = subagentWorkCard({
      agentType: `Explore`,
      title: `Survey UI code`,
      done: true,
      toolCount: 127,
    })
    expect(sub.name).toBe(`Survey UI code`)
    expect(sub.progress).toBe(`127 calls`)
    expect(sub.rows).toEqual([{ type: `status`, label: `Subagent · done` }])
    // No description: the agent type names it.
    expect(subagentWorkCard({ agentType: `Explore`, done: false, toolCount: 0 }).name).toBe(
      `Explore`
    )
  })
})

describe(`code mode (EXP-1279)`, () => {
  it(`a script call is the contract kind, or a codemode exec by name`, () => {
    expect(isScriptCall({ kind: `tool`, name: `x`, toolKind: `script` })).toBe(true)
    expect(isScriptCall({ kind: `tool`, name: `mcp__codemode__exec` })).toBe(true)
    expect(isScriptCall({ kind: `tool`, name: `mcp.codemode.exec` })).toBe(true)
    expect(isScriptCall({ kind: `tool`, name: `Bash`, toolKind: `execute` })).toBe(false)
    expect(isScriptCall({ kind: `narration`, name: `mcp__codemode__exec` })).toBe(false)
  })

  it(`a script call never joins a command run, and breaks one`, () => {
    const rows = groupFeedRows([
      { id: 1, kind: `tool`, name: `Bash` },
      { id: 2, kind: `tool`, name: `Read` },
      { id: 3, kind: `tool`, name: `mcp__codemode__exec`, toolKind: `script` },
      { id: 4, kind: `tool`, name: `mcp__codemode__exec`, toolKind: `script` },
      { id: 5, kind: `tool`, name: `Bash` },
    ])
    expect(rows.map((row) => (row.kind === `single` ? row.item.id : row.kind))).toEqual([
      `toolRun`,
      3,
      4,
      5,
    ])
  })

  it(`parses the wire log, dropping malformed calls and capping the rest`, () => {
    expect(parseScriptLog(null)).toBeNull()
    expect(parseScriptLog({ calls: [] })).toBeNull()
    expect(
      parseScriptLog({
        count: 3,
        elapsedMs: 3000,
        calls: [
          { tool: `exponential.exponential_issues_get`, subject: ` EXP-1 `, ok: true, ms: 12 },
          { tool: `` },
          `nope`,
          { tool: `linear.get_issue`, ok: false },
        ],
      })
    ).toEqual({
      count: 3,
      elapsedMs: 3000,
      calls: [
        { tool: `exponential.exponential_issues_get`, subject: `EXP-1`, ok: true, ms: 12 },
        { tool: `linear.get_issue`, subject: null, ok: false, ms: null },
      ],
    })
    // A host with no log still sends the script: the disclosure shows it.
    expect(parseScriptLog({ calls: [], source: `await tools.a.b()` })).toEqual({
      calls: [],
      source: `await tools.a.b()`,
    })
    const many = parseScriptLog({
      calls: Array.from({ length: 250 }, () => ({ tool: `a.b`, ok: true })),
    })
    expect(many?.calls).toHaveLength(200)
  })

  it(`the card input: running until settled, the log when there is one`, () => {
    expect(scriptCardInput({})).toEqual({
      running: true,
      count: null,
      calls: null,
      elapsedMs: null,
      diff: null,
    })
    expect(
      scriptCardInput({
        settled: true,
        script: { count: 2, elapsedMs: 10, calls: [{ tool: `a.b`, ok: true }] },
      })
    ).toEqual({ running: false, count: 2, calls: [{ tool: `a.b`, ok: true }], elapsedMs: 10, diff: null })
    // #EXP-2297: the settle's patch of the script's own file changes.
    expect(scriptCardInput({ settled: true, diff: `--- a/x\n+++ b/x\n` }).diff).toBe(`--- a/x\n+++ b/x\n`)
  })
})

describe(`backgroundStripLines (§1/§2)`, () => {
  it(`one line per task, then one per OPEN wait row`, () => {
    expect(
      backgroundStripLines({
        backgroundTasks: [
          { id: `b1`, kind: `shell`, description: `Sleep in the background` },
        ],
        feed: [
          { id: 1, kind: `tool`, name: `Bash`, detail: `ls` },
          {
            id: 2,
            kind: `tool`,
            name: `TaskOutput`,
            detail: `Sleep in the background`,
            toolKind: `wait`,
          },
          {
            id: 3,
            kind: `tool`,
            name: `Monitor`,
            detail: `Watch the build`,
            toolKind: `wait`,
            settled: true,
          },
        ],
      })
    ).toEqual([
      { kind: `task`, key: `task:b1`, text: `Sleep in the background` },
      { kind: `wait`, key: `wait:2`, text: `Waiting on Sleep in the background` },
    ])
  })

  it(`falls back to the tool name when the wait row names no subject`, () => {
    expect(
      backgroundStripLines({
        feed: [{ id: 7, kind: `tool`, name: `Monitor`, toolKind: `wait` }],
      })
    ).toEqual([{ kind: `wait`, key: `wait:7`, text: `Waiting on Monitor` }])
  })

  it(`is empty when nothing runs`, () => {
    expect(backgroundStripLines({ feed: [] })).toEqual([])
    expect(
      backgroundStripLines({
        backgroundTasks: [],
        feed: [{ id: 1, kind: `tool`, name: `Bash` }],
      })
    ).toEqual([])
  })
})

describe(`EXP-927: agents leave the strip, the task list joins it (§2c)`, () => {
  it(`never lists a background AGENT: a subagent is a tab`, () => {
    expect(
      backgroundStripLines({
        backgroundTasks: [
          { id: `a1`, kind: `agent`, description: `web lane` },
          { id: `w1`, kind: `workflow`, description: `Review the diff` },
          { id: `b1`, kind: `shell`, description: `bun dev` },
          { id: `o1`, kind: `other`, description: `Something else` },
        ],
        feed: [],
      }).map((line) => line.key)
    ).toEqual([`task:w1`, `task:b1`, `task:o1`])
  })

  it(`parses the slot tolerantly, in order`, () => {
    expect(
      parseTaskList({
        kind: `task_list`,
        entries: [
          { content: ` Read the issue `, status: `completed` },
          { content: `Running the tests`, status: `in_progress` },
          { content: ``, status: `pending` },
          { content: `Open the PR`, status: `blocked` },
          `junk`,
        ],
      })
    ).toEqual([
      { content: `Read the issue`, status: `completed` },
      { content: `Running the tests`, status: `in_progress` },
      { content: `Open the PR`, status: `pending` },
    ])
    expect(parseTaskList({ kind: `task_list` })).toBeNull()
    expect(parseTaskList({ kind: `task_list`, entries: [] })).toEqual([])
    const many = Array.from({ length: TASK_LIST_MAX + 5 }, (_, i) => ({
      content: `task ${i}`,
      status: `pending`,
    }))
    expect(parseTaskList({ entries: many })).toHaveLength(TASK_LIST_MAX)
    expect([...TASK_LIST_STATUSES]).toEqual(contract.taskListStatus.values)
  })

  it(`summarizes the collapsed line: current entry + done/total`, () => {
    expect(
      taskListSummary([
        { content: `Read the issue`, status: `completed` },
        { content: `Write the fix`, status: `pending` },
        { content: `Running the tests`, status: `in_progress` },
      ])
    ).toEqual({ current: `Running the tests`, completed: 1, total: 3 })
    // Nothing in progress: the first pending entry is what comes next.
    expect(
      taskListSummary([
        { content: `Read the issue`, status: `completed` },
        { content: `Write the fix`, status: `pending` },
        { content: `Open the PR`, status: `pending` },
      ])
    ).toEqual({ current: `Write the fix`, completed: 1, total: 3 })
  })

  it(`hides the block when empty or all completed`, () => {
    expect(taskListSummary([])).toBeNull()
    expect(
      taskListSummary([{ content: `Read the issue`, status: `completed` }])
    ).toBeNull()
  })
})

describe(`workflow agents are tabs like any subagent (§3/§4, EXP-1225)`, () => {
  const marker = (over: Record<string, unknown>) => ({
    kind: `subagent`,
    agentType: `general-purpose`,
    status: `started`,
    ...over,
  })

  it(`maps a workflow's agents by id`, () => {
    expect(
      workflowSubagentIds([
        marker({ subagentId: `a1`, workflowId: `toolu_w` }),
        marker({ subagentId: `a2` }),
        { kind: `tool`, subagentId: `a1` },
      ])
    ).toEqual(new Map([[`a1`, `toolu_w`]]))
  })

  it(`the tab strip keeps them, by the same running/selected rule`, () => {
    // The engine synthesizes a workflow agent's lane (EXP-1225): its edges,
    // one settled row per tool, its result as narration.
    const feed = [
      marker({ subagentId: `a1`, workflowId: `toolu_w`, title: `alpha:one`, agentType: `agent` }),
      marker({ subagentId: `a2`, title: `explore` }),
      { kind: `tool`, subagentId: `a1`, name: `Bash`, detail: `echo one` },
      { kind: `narration`, subagentId: `a1`, text: `ok` },
    ]
    const agents = collectSubagents(feed)
    expect(agents.map((a) => a.workflowId)).toEqual([`toolu_w`, undefined])
    expect(agents[0].toolCount).toBe(1)
    expect(visibleSubagentTabs(agents, null).map((a) => a.subagentId)).toEqual([
      `a1`,
      `a2`,
    ])
    // Done, it leaves the strip — unless it is the tab being read.
    const done = collectSubagents([
      ...feed,
      marker({ subagentId: `a1`, workflowId: `toolu_w`, status: `completed`, agentType: `agent` }),
    ])
    expect(visibleSubagentTabs(done, null).map((a) => a.subagentId)).toEqual([
      `a2`,
    ])
    expect(visibleSubagentTabs(done, `a1`).map((a) => a.subagentId)).toEqual([
      `a1`,
      `a2`,
    ])
  })

  it(`a duplicate edge is a warning, never the row's detail or its done state`, () => {
    const summary = summarizeSubagentRow([
      marker({ status: `started`, detail: `Map the crate` }),
      marker({
        status: `duplicate`,
        detail: `Second copy of slowpoke started while the first is still running (resumed by SendMessage)`,
        title: `slowpoke`,
        workflowId: `toolu_w`,
      }),
    ])
    expect(summary.detail).toBe(`Map the crate`)
    expect(summary.done).toBe(false)
    expect(summary.title).toBe(`slowpoke`)
    expect(summary.workflowId).toBe(`toolu_w`)
    expect(summary.duplicateDetail).toBe(
      `Second copy of slowpoke started while the first is still running (resumed by SendMessage)`
    )
  })

  it(`an ordinary subagent carries neither field`, () => {
    const summary = summarizeSubagentRow([marker({ status: `completed` })])
    expect(summary.workflowId).toBeUndefined()
    expect(summary.duplicateDetail).toBeUndefined()
    expect(summary.done).toBe(true)
  })
})

// EXP-850 §3 / EXP-856: the card outlives its tool row, and an edge tagged
// with a card nobody holds keeps its ordinary row.
describe(`orphanWorkflowIds`, () => {
  const tool = (id: number, over: Record<string, unknown> = {}) =>
    ({ id, kind: `tool`, name: `Workflow`, ...over }) as {
      id: number
      kind: string
      workflowId?: string
    }
  const held = (...ids: string[]) =>
    new Map(ids.map((id) => [id, { id }])) as ReadonlyMap<string, unknown>

  it(`is empty while every card's tool row is rendered`, () => {
    const rows = groupFeedRows([tool(1, { workflowId: `w1` })])
    expect(orphanWorkflowIds(rows, held(`w1`))).toEqual([])
  })

  it(`names the card whose tool row fell out of the window`, () => {
    // The row is BELOW the window start — exactly what eviction looks like.
    const feed = [tool(1, { workflowId: `w1` }), tool(2, { workflowId: `w2` })]
    const rows = groupFeedRows(feed, 1)
    expect(orphanWorkflowIds(rows, held(`w1`, `w2`))).toEqual([`w1`])
  })

  it(`names every card when nothing of the run is rendered`, () => {
    expect(orphanWorkflowIds([], held(`w1`, `w2`))).toEqual([`w1`, `w2`])
  })

  it(`counts a tool row nested in a run or a subagent group as rendered`, () => {
    const rows = groupFeedRows([tool(1), tool(2, { workflowId: `w1` })])
    // The workflow row is its own `single` (§3), so this asserts the scan
    // reaches grouped items too.
    expect(
      orphanWorkflowIds(
        [{ kind: `toolRun`, id: 1, items: [{ id: 2, kind: `tool`, workflowId: `w1` }] }],
        held(`w1`)
      )
    ).toEqual([])
    expect(orphanWorkflowIds(rows, held(`w1`))).toEqual([])
  })

  it(`holds nothing when there are no cards`, () => {
    expect(orphanWorkflowIds(groupFeedRows([tool(1)]), new Map())).toEqual([])
  })
})

describe(`nestedWorkflowId`, () => {
  const agents = new Map([[`a1`, `w1`]])
  const held = new Map([[`w1`, {}]]) as ReadonlyMap<string, unknown>

  it(`nests an edge whose card this client holds`, () => {
    expect(nestedWorkflowId({ subagentId: `a1` }, agents, held)).toBe(`w1`)
    expect(nestedWorkflowId({ workflowId: `w1` }, agents, held)).toBe(`w1`)
  })

  it(`keeps the ordinary row when the card never arrived`, () => {
    // EXP-856: hiding on the TAG alone drops the duplicate warning with it.
    expect(nestedWorkflowId({ workflowId: `w9` }, agents, held)).toBeNull()
    expect(
      nestedWorkflowId({ subagentId: `a1`, workflowId: `w1` }, agents, new Map())
    ).toBeNull()
  })

  it(`never nests an ordinary subagent`, () => {
    expect(nestedWorkflowId({ subagentId: `a2` }, agents, held)).toBeNull()
    expect(nestedWorkflowId({}, agents, held)).toBeNull()
  })
})

describe(`shownFeedRows (#EXP-1772)`, () => {
  const item = (id: number, kind: string, text: string) => ({ kind: `single` as const, item: { id, kind, text } })
  it(`keeps a firing only above the reply it got and drops blank turns`, () => {
    const rows = [
      item(1, `user_message`, `[schedule] Schedule \`*/30 * * * *\` fired.`),
      item(2, `narration`, `  `),
      item(3, `user_message`, `Schedule \`*/30 * * * *\` fired.`),
      item(4, `tool`, `Read`),
      item(5, `narration`, `Two PRs landed.`),
      item(6, `user_message`, `[pr_checks] CI on #12: success`),
      item(7, `user_message`, `Ship it`),
      item(8, `narration`, `On it.`),
    ]
    expect(shownFeedRows(rows).map((row) => (row.kind === `single` ? row.item.id : null))).toEqual([3, 4, 5, 7, 8])
  })
  it(`draws a quiet check-in as one line, a message after quiet as a normal turn (#EXP-1873)`, () => {
    const quiet = (id: number) => ({ kind: `single` as const, item: { id, kind: `tool`, text: ``, name: `mcp__exponential__exponential_session_self_quiet` } })
    const rows = [
      item(1, `user_message`, `[schedule] Schedule \`*/15 * * * *\` fired.`),
      quiet(2),
      item(3, `narration`, `No change since my last update.`),
      item(4, `user_message`, `[schedule] Schedule \`*/15 * * * *\` fired.`),
      quiet(5),
    ]
    // A message after quiet is shown: that check-in is a normal turn.
    expect(shownFeedRows(rows).map((row) => (row.kind === `single` ? [row.item.id, row.item.checkIns] : null))).toEqual([
      [1, undefined],
      [2, undefined],
      [3, undefined],
      [4, 1],
    ])
  })
  it(`folds a quiet tick's work into ONE schedule line with each tick's time; a show call keeps the turn (#FEED-317)`, () => {
    const quiet = (id: number) => ({ kind: `single` as const, item: { id, kind: `tool`, text: ``, name: `mcp__exponential__exponential_session_self_quiet` } })
    const tick = (id: number, at: number) => ({ kind: `single` as const, item: { id, kind: `user_message`, text: `[schedule] Schedule \`*/15 * * * *\` fired.`, at } })
    const tool = (id: number, name: string) => ({ kind: `single` as const, item: { id, kind: `tool`, text: ``, name } })
    const rows = [
      tick(1, 100),
      tool(2, `mcp__exponential__exponential_sessions_list`),
      quiet(3),
      tick(4, 200),
      { kind: `toolRun` as const, id: 5, items: [{ id: 5, kind: `tool`, text: ``, name: `Read` }, { id: 6, kind: `tool`, text: ``, name: `Grep` }] },
      quiet(7),
      tick(8, 300),
      quiet(9),
      tick(10, 400),
      tool(11, `mcp__exponential__exponential_show`),
      quiet(12),
    ]
    const shown = shownFeedRows(rows as never) as { kind: string; item?: { id: number; checkIns?: number; checkInTimes?: (number | null)[] } }[]
    expect(shown.map((row) => (row.kind === `single` ? [row.item!.id, row.item!.checkIns, row.item!.checkInTimes] : null))).toEqual([
      [8, 3, [100, 200, 300]],
      [11, undefined, undefined],
      [12, undefined, undefined],
    ])
  })
  it(`a blank message after quiet (a lone U+200B) keeps the check-in one line; a blank relay draws nothing (#FEED-256, #FEED-254)`, () => {
    const quiet = (id: number) => ({ kind: `single` as const, item: { id, kind: `tool`, text: ``, name: `mcp__exponential__exponential_session_self_quiet` } })
    const rows = [
      item(1, `user_message`, `[schedule] Schedule \`*/15 * * * *\` fired.`),
      quiet(2),
      item(3, `narration`, `\u200b`),
      item(4, `user_message`, `[schedule] Schedule \`*/15 * * * *\` fired.`),
      quiet(5),
      item(6, `narration`, `\n\u00a0\ufeff`),
      item(7, `user_message`, `Message from Fix the cart (session c1): \u200b`),
    ]
    expect(shownFeedRows(rows).map((row) => (row.kind === `single` ? [row.item.id, row.item.checkIns] : null))).toEqual([[4, 2]])
  })
})

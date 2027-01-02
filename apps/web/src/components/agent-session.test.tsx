import { fireEvent, render, screen, within } from "@testing-library/react"
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest"
import type { SteerSessionSnapshot } from "@/lib/steer-session-store"
import type { SessionRow } from "@/lib/session-tree"
import enetFixture from "@exp/domain-contract/fixtures/steer-enet.json"
import { skipGenUiSheetParsing } from "@/test/genui-sheets"

// EXP-1324 (+ EXP-1321): the raw session view paints its transcript as Trace
// lines (tools, groups, reasoning, subagents, failed tests) and its bottom
// strip as THE Queue. The store is stubbed: this pins the RENDER of a feed.

let snapshot: SteerSessionSnapshot
const relayAnswer = vi.fn()
const storeLoadEarlier = vi.fn()

vi.mock(`@/lib/steer-session-store`, async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/steer-session-store")>()
  return {
    ...actual,
    acquireSteerSession: () => ({
      subscribe: () => () => {},
      getSnapshot: () => snapshot,
      connect: () => () => {},
      noteSessionStatus: () => {},
      noteDeviceLabel: () => {},
      noteHostOffline: () => {},
      kick: () => {},
      reconnect: () => {},
      loadEarlier: () => storeLoadEarlier(),
      sendMessage: () => true,
      answerQuestion: (...args: unknown[]) => relayAnswer(...args),
      unqueue: () => {},
    }),
  }
})
vi.mock(`@/hooks/use-team-data`, () => ({ useTeamUsers: () => ({ users: [] }), useTeamsUsers: () => ({ users: [], userMap: new Map() }) }))
// #EXP-2079: the feed reads its session's chat teams (one team here).
vi.mock(`@/hooks/use-chat-teams`, () => ({
  useSessionChatTeams: (session: { teamId?: string } | null) => ({ teamIds: session?.teamId ? [session.teamId] : [], teams: [], ownSynced: true }),
  useSessionOwnDevices: () => false,
}))
let hostOnline = true
vi.mock(`@/hooks/use-session-device`, () => ({
  useSessionDevice: () => ({ online: hostOnline, label: `Studio Mac` }),
}))
vi.mock(`@/components/session-account-switch`, () => ({
  SessionAccountSwitchButton: () => null,
}))

// EXP-1280: the session's synced messages (tool-posted cards) and the
// `sessions.answer` call they answer through.
let messages: unknown[] = []
const answerMutate = vi.fn(async (_input: unknown, _opts?: unknown) => ({ txid: 1 }))
// #EXP-1998: the page hook, stable while `messages` is (like the real memo).
let messagePage: { rows: unknown[]; more: boolean } | undefined
let mirrorOrigins: unknown[] = []
// #EXP-2443: the waits view reads its own live queries (covered by waits.json + dock tests).
vi.mock(`@/components/session-waits`, () => ({ useWaits: () => ({ view: null, renderSheet: () => null }) }))

vi.mock(`@/hooks/use-session-tree`, () => ({
  useSessionMessages: () => messages,
  useSessionMessagePage: () => {
    if (!messagePage || messagePage.rows !== messages) messagePage = { rows: messages, more: false }
    return messagePage
  },
  useSessionCard: () => null,
  useSessionRow: (id: string | null) => ({ row: rootRows.find((row) => row.id === id) ?? null, isReady: true }),
  loadEarlierMessages: () => {},
  // #EXP-2741: the ask mirrors' origin cards (loaded by id).
  useMirrorOrigins: () => mirrorOrigins,
}))
vi.mock(`@/hooks/use-session-nav`, () => ({ useXrefAgent: () => () => null }))
let rootRows: SessionRow[] = []
const openPlan = vi.hoisted(() => vi.fn())
vi.mock(`@/hooks/use-open-plan`, () => ({ useOpenPlan: () => openPlan }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: { sessions: { answer: { mutate: answerMutate } } } }))
vi.mock(`@/lib/collections`, () => ({
  messageCollection: { utils: { awaitTxId: async () => undefined }, get: () => undefined },
  // EXP-1459: the sealing path's lookups (no key holder here: nothing seals).
  sessionCollection: { get: () => undefined, values: () => [] },
  deviceCollection: { values: () => [] },
  userCollection: { values: () => [] },
}))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u1` } } }) }))
vi.mock(`@/components/chat/chat-markdown`, () => ({
  renderChatText: (text: string) => <p>{text}</p>,
}))

const { AgentSessionView } = await import(`./agent-session`)
const { TooltipProvider } = await import(`@exp/ui`)

// #EXP-2612: the surfaces and Markdown here pin the DOM, not the cascade.
skipGenUiSheetParsing()

const session = {
  id: `s1`,
  teamId: `t1`,
  parentId: null,
  rootId: `s1`,
  kind: `thread`,
  userId: `u1`,
  deviceId: `d1`,
  status: `running`,
  busy: false,
  needsInput: false,
  blocked: null,
  shared: false,
  title: `Profile the launch path`,
  guide: null,
  cli: `claude`,
  startedAt: new Date().toISOString(),
  createdAt: new Date().toISOString(),
  updatedAt: new Date().toISOString(),
} as unknown as SessionRow

function snap(over: Partial<SteerSessionSnapshot>): SteerSessionSnapshot {
  return {
    phase: { kind: `live` },
    feed: [],
    latestDiff: null,
    compacting: null,
    config: null,
    usage: null,
    contextLayout: null,
    rateLimit: null,
    turnState: `ended`,
    turnStartedAt: null,
    turnTokens: null,
    turnWriting: null,
    backgroundTasks: [],
    taskList: [],
    queue: [],
    workflows: new Map(),
    runningWorkflow: null,
    answerStates: {},
    connected: true,
    canLoadEarlier: false,
    deviceOffline: false,
    replayed: true,
    tailReading: false,
    ...over,
  }
}

const GRADLE_FAIL = `StartupBenchmark > coldStart FAILED\n\n12 tests completed, 1 failed`

beforeEach(() => {
  snapshot = snap({})
  messages = []
  answerMutate.mockClear()
  relayAnswer.mockClear()
})

describe(`AgentSessionView Trace transcript`, () => {
  it(`paints reasoning, a command with its Output, a subagent and failed tests`, () => {
    snapshot = snap({
      feed: [
        { id: 1, seq: 1, kind: `thought`, thoughtId: `t1`, settled: true, durationMs: 5200 },
        {
          id: 2,
          seq: 2,
          kind: `tool`,
          name: `Bash`,
          detail: `./gradlew :app:startupProfile`,
          toolKind: `execute`,
          settled: true,
          output: `BUILD SUCCESSFUL in 41s`,
        },
        { id: 3, seq: 3, kind: `narration`, text: `Measuring.` },
        { id: 4, seq: 4, kind: `subagent`, subagentId: `a1`, agentType: `Explore`, status: `started`, at: 1_000 },
        { id: 5, seq: 5, kind: `subagent`, subagentId: `a1`, agentType: `Explore`, status: `completed`, at: 73_000 },
        { id: 6, seq: 6, kind: `narration`, text: `Now the benchmark.` },
        {
          id: 7,
          seq: 7,
          kind: `tool`,
          name: `Bash`,
          detail: `./gradlew :benchmark:connectedBenchmarkAndroidTest`,
          toolKind: `execute`,
          settled: true,
          failed: true,
          output: GRADLE_FAIL,
        },
      ],
    })
    render(<AgentSessionView session={session} />)
    expect(screen.getByTestId(`session-thought-line`).textContent).toBe(`Thought for 5s`)
    const titles = [...document.querySelectorAll(`[data-slot="trace-title"]`)].map(
      (node) => node.textContent
    )
    expect(titles).toContain(`Ran ./gradlew :app:startupProfile`)
    expect(titles).toContain(`Failed: 1 of 12 tests in StartupBenchmark`)
    const subagent = screen.getByTestId(`session-subagent-line`)
    expect(subagent.textContent).toContain(`Ran the Explore agent`)
    expect(subagent.textContent).toContain(`1m 12s`)
    // The failed-tests line is an error line; its output is the destructive block.
    const failedLine = [...document.querySelectorAll(`[data-slot="trace-line"]`)].find((node) =>
      node.textContent?.startsWith(`Failed:`)
    )
    expect(failedLine?.getAttribute(`data-status`)).toBe(`error`)
    // Output is folded until the reader opens it, then it is THE CodeBlock.
    expect(screen.queryByTestId(`session-tool-output`)).toBeNull()
    fireEvent.click(screen.getAllByRole(`button`, { name: `Show the output` })[0]!)
    const output = screen.getByTestId(`session-tool-output`)
    expect(output.getAttribute(`data-size`)).toBe(`sm`)
    expect(output.textContent).toContain(`Output`)
    expect(output.querySelector(`[data-language="ansi"]`)).not.toBeNull()
    expect(output.querySelector(`[data-token="success"]`)?.textContent).toBe(
      `BUILD SUCCESSFUL in 41s`
    )
  })

  it(`an ended row no device fed names the machine holding its transcript (VAPP-171)`, () => {
    const detail = `buildbox is offline. The transcript lives on that machine.`
    snapshot = snap({ phase: { kind: `ended`, detail }, deviceOffline: true, connected: false })
    hostOnline = false
    render(<AgentSessionView session={{ ...session, status: `ended` } as SessionRow} />)
    hostOnline = true
    expect(screen.getByTestId(`transcript-device-offline`).textContent).toBe(detail)
  })

  // #EXP-1785 (waiting-cards.json NO FEED): a placeholder keeps the waiting
  // cards reachable, an answered one stays out.
  it(`a device-away placeholder draws the session's waiting card under it`, () => {
    hostOnline = false
    snapshot = snap({ phase: { kind: `starting` }, connected: false })
    messages = [
      { id: `waits`, sessionId: session.id, authorKind: `agent`, body: ``, card: { kind: `question`, question: `Which way?`, options: [`A`] }, answeredAt: null, createdAt: `2026-11-01T00:00:00Z` },
      { id: `done`, sessionId: session.id, authorKind: `agent`, body: ``, card: { kind: `question`, question: `Old?`, options: [`A`], answer: `A` }, answeredAt: `2026-11-01T00:00:01Z`, createdAt: `2026-11-01T00:00:01Z` },
    ] as never
    render(<AgentSessionView session={{ ...session, status: `idle`, busy: false } as unknown as SessionRow} />)
    hostOnline = true
    expect(screen.getByTestId(`transcript-device-away`)).toBeTruthy()
    expect(document.querySelector(`[data-card-id="waits"]`)).not.toBeNull()
    expect(document.querySelector(`[data-card-id="done"]`)).toBeNull()
  })

  // EXP-1487 (steer-enet.json NO FEED, EMPTY TRANSCRIPT): replays `noFeed`.
  for (const c of enetFixture.noFeed) {
    it(`NO FEED, empty transcript: ${c.name} = ${c.state}`, () => {
      const offline = `buildbox is offline. The transcript lives on that machine.`
      const host = c as { deviceOffline?: boolean; deviceOnline?: boolean }
      hostOnline = c.ended ? host.deviceOnline === true : !host.deviceOffline
      snapshot = c.ended
        ? snap({ phase: { kind: `ended`, detail: offline }, deviceOffline: true, connected: false })
        : snap({ phase: { kind: `starting` }, connected: false })
      const row = {
        ...session,
        status: c.ended ? `ended` : c.busy ? `running` : `idle`,
        busy: c.busy,
        needsInput: c.needsInput,
      } as unknown as SessionRow
      render(<AgentSessionView session={row} />)
      const text = document.body.textContent ?? ``
      const startingCopy = `The agent is starting. Waiting for the live stream…`
      hostOnline = true
      if (c.state === `offline`) {
        expect(screen.getByTestId(`transcript-device-offline`).textContent).toBe(offline)
      } else if (c.state === `away`) {
        // #EXP-1703: the device is named, no "starting" placeholder.
        expect(screen.queryByTestId(`transcript-placeholder`)).toBeNull()
        expect(screen.getByTestId(`transcript-device-away`).textContent).toContain(`Studio Mac is offline`)
        expect(text).toContain(enetFixture.noFeedAway.text)
      } else if (c.state === `starting`) {
        expect(screen.getByTestId(`transcript-placeholder`).textContent).toContain(startingCopy)
      } else {
        expect(screen.queryByTestId(`transcript-placeholder`)).toBeNull()
        expect(text).not.toContain(startingCopy)
        expect(text).toContain(enetFixture.noFeedIdle.title)
        expect(text).toContain(enetFixture.noFeedIdle.text)
      }
    })
  }

  it(`the running call is its shimmering line alone`, () => {
    snapshot = snap({
      feed: [
        {
          id: 1,
          seq: 1,
          kind: `tool`,
          name: `Bash`,
          detail: `bun test`,
          toolKind: `execute`,
        },
      ],
    })
    render(<AgentSessionView session={session} />)
    const line = document.querySelector(`[data-slot="trace-line"]`)!
    expect(line.getAttribute(`data-status`)).toBe(`running`)
    expect(line.textContent).toBe(`Running bun test`)
    expect(screen.queryByRole(`button`, { name: `Show the output` })).toBeNull()
  })

  it(`parallel unsettled calls all read as running while the turn streams`, () => {
    // Claude runs tool calls side by side: only the LAST is the live row,
    // yet the earlier one is no less running until its own settle lands.
    snapshot = snap({
      turnState: `started`,
      feed: [
        { id: 1, seq: 1, kind: `tool`, name: `Bash`, detail: `bun test`, toolKind: `execute` },
        { id: 2, seq: 2, kind: `narration`, text: `Meanwhile.` },
        { id: 3, seq: 3, kind: `tool`, name: `Bash`, detail: `bun run typecheck`, toolKind: `execute` },
      ],
    })
    render(<AgentSessionView session={session} />)
    const lines = [...document.querySelectorAll(`[data-slot="trace-line"]`)]
    expect(lines.map((line) => line.textContent)).toEqual([
      `Running bun test`,
      `Running bun run typecheck`,
    ])
    expect(lines.map((line) => line.getAttribute(`data-status`))).toEqual([`running`, `running`])
  })

  it(`EXP-1501: a streaming tool call names itself on the working row with its own clock`, () => {
    snapshot = snap({
      turnState: `started`,
      turnStartedAt: Date.now() - 120_000,
      turnWriting: { tool: `ExitPlanMode`, startedAt: Date.now() - 54_000 },
      feed: [{ id: 1, seq: 1, kind: `narration`, text: `Planning.` }],
    })
    render(<AgentSessionView session={session} />)
    expect(screen.getByText(/^Writing ExitPlanMode… \(5[45]s\)$/)).toBeTruthy()
  })

  it(`a call that never settled reads settled once the stream is gone`, () => {
    // The turn ended (or the publisher died) with the settle never sent: the
    // past tense, not a shimmer that never stops.
    snapshot = snap({
      turnState: `ended`,
      feed: [
        { id: 1, seq: 1, kind: `tool`, name: `Bash`, detail: `bun test`, toolKind: `execute` },
        { id: 2, seq: 2, kind: `narration`, text: `Done.` },
      ],
    })
    render(<AgentSessionView session={session} />)
    const line = document.querySelector(`[data-slot="trace-line"]`)!
    expect(line.textContent).toBe(`Ran bun test`)
    expect(line.getAttribute(`data-status`)).toBeNull()
  })

  it(`a tool run folds under its summary caption`, () => {
    snapshot = snap({
      feed: [
        { id: 1, seq: 1, kind: `tool`, name: `Read`, detail: `a.ts`, toolKind: `read`, settled: true },
        { id: 2, seq: 2, kind: `tool`, name: `Read`, detail: `b.ts`, toolKind: `read`, settled: true },
      ],
    })
    render(<AgentSessionView session={session} />)
    const group = screen.getByTestId(`session-tool-group`)
    const trigger = group.querySelector(`[data-slot="trace-collapsible-trigger"]`) as HTMLElement
    expect(trigger.getAttribute(`aria-expanded`)).toBe(`false`)
    expect(group.textContent).not.toContain(`Read a.ts`)
    fireEvent.click(trigger)
    expect(group.textContent).toContain(`Read a.ts`)
    expect(group.textContent).toContain(`Read b.ts`)
  })
})

describe(`AgentSessionView Queue`, () => {
  it(`lists the work to do open and the completed folded`, () => {
    snapshot = snap({
      taskList: [
        { content: `Profile the cold start`, status: `completed` },
        { content: `Defer the warm-up`, status: `completed` },
        { content: `Measuring on the Galaxy A54`, status: `in_progress` },
        { content: `Open the PR with the numbers`, status: `pending` },
      ],
      backgroundTasks: [
        {
          id: `b1`,
          kind: `shell`,
          description: `Rerun the web and web-phone captures`,
          startedAt: Date.now() - 130_000,
        },
      ],
    })
    render(<AgentSessionView session={session} />)
    // N-12: THE Queue is a DockCard (its collapsed line names the running
    // work); its sheet holds the Trace.
    const card = screen.getByTestId(`dock-card`)
    expect(card.dataset.kind).toBe(`tasks`)
    expect(card.textContent).toContain(`3 to do`)
    expect(card.textContent).toContain(`2 completed`)
    expect(card.textContent).toContain(`Measuring on the Galaxy A54`)
    fireEvent.click(card)
    const queue = screen.getByTestId(`session-task-queue`)
    const todo = screen.getByTestId(`session-task-queue-todo`)
    // The sheet's header IS the todo title; the body never repeats it.
    expect(queue.textContent).not.toContain(`3 to do`)
    expect(todo.textContent).toContain(`Measuring on the Galaxy A54`)
    expect(todo.textContent).toContain(`Rerun the web and web-phone captures`)
    expect(todo.textContent).toMatch(/2m 1\ds/)
    const running = [...todo.querySelectorAll(`[data-slot="trace-line"]`)].find(
      (node) => node.textContent === `Measuring on the Galaxy A54`
    )
    expect(running?.getAttribute(`data-status`)).toBe(`running`)
    const completed = screen.getByTestId(`session-task-queue-completed`)
    expect(completed.textContent).toBe(`2 completed`)
    expect(queue.textContent).not.toContain(`Profile the cold start`)
    fireEvent.click(completed.querySelector(`[data-slot="trace-collapsible-trigger"]`)!)
    expect(completed.textContent).toContain(`Profile the cold start`)
  })

  it(`is absent with nothing to do`, () => {
    snapshot = snap({ taskList: [{ content: `Ship it`, status: `completed` }] })
    render(<AgentSessionView session={session} />)
    expect(screen.queryByTestId(`session-task-queue`)).toBeNull()
    expect(screen.queryByTestId(`dock-card`)).toBeNull()
  })
})

// #EXP-1538 (dock.json LOCAL FIRST): the store's last-known slots draw in
// the first frame while the stream connects; an ended session shows none.
describe(`AgentSessionView Dock local first`, () => {
  const tasks = [{ content: `Measuring on the Galaxy A54`, status: `in_progress` as const }]

  it(`draws THE Queue in the first render while the stream connects, and measures it`, () => {
    performance.clearMeasures()
    snapshot = snap({ phase: { kind: `connecting` }, connected: false, taskList: tasks })
    render(<AgentSessionView session={session} />)
    expect(screen.getByTestId(`dock-card`).dataset.kind).toBe(`tasks`)
    const [measure] = performance.getEntriesByName(`dock:open-to-visible`)
    expect(measure).toBeTruthy()
  })

  it(`an ended session shows none of the stream's slots`, () => {
    snapshot = snap({ phase: { kind: `ended` }, taskList: tasks, rateLimit: { status: `limited`, resetsAt: Date.now() + 60_000 } as SteerSessionSnapshot[`rateLimit`] })
    render(<AgentSessionView session={{ ...session, status: `ended` } as SessionRow} />)
    expect(screen.queryByTestId(`dock-card`)).toBeNull()
  })
})

describe(`AgentSessionView tool-posted cards (EXP-1280)`, () => {
  const planMessage = (over: Record<string, unknown> = {}) => ({
    id: `m-plan`,
    sessionId: `s1`,
    teamId: `t1`,
    authorKind: `agent`,
    authorId: null,
    authorSessionId: null,
    body: ``,
    card: {
      kind: `plan`,
      plan: `1. Lift the partition`,
      questions: [
        { id: `q`, prompt: `Which layout?`, multi: false, custom: false, options: [{ label: `Two` }, { label: `One` }] },
      ],
    },
    answeredAt: null,
    consumedAt: null,
    createdAt: new Date().toISOString(),
    ...over,
  })
  const proposeCall = {
    id: 3,
    seq: 3,
    kind: `tool` as const,
    name: `mcp__exponential__exponential_session_self_plan`,
    settled: true,
  }

  it(`#EXP-2293: a waiting plan is THE decision card above the composer, never an inline row`, () => {
    messages = [planMessage()]
    snapshot = snap({ feed: [{ id: 1, seq: 1, kind: `narration`, text: `Planned.` }, proposeCall] })
    render(<AgentSessionView session={session} composer={<div data-testid="composer" />} />)
    // decision-card.json: the band holds the waiting card; the composer stays under it.
    const card = screen.getByTestId(`decision-card`)
    expect(card.textContent).toContain(`Lift the partition`)
    expect(screen.getByTestId(`composer`)).toBeTruthy()
    expect(card.compareDocumentPosition(screen.getByTestId(`composer`)) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    // Not twice: the transcript draws no inline copy of a waiting card.
    expect(screen.queryByTestId(`session-tool-card`)).toBeNull()
    fireEvent.click(screen.getByTestId(`decision-card-open-full`))
    expect(openPlan).toHaveBeenCalledWith(session.id, `m-plan`)
  })

  it(`an answered card sits after the call that posted it; an engine card is the relay's`, () => {
    messages = [
      planMessage({
        answeredAt: new Date().toISOString(),
        card: { ...planMessage().card, decision: `approved`, fresh: false, answers: { q: [`One`] } },
      }),
      planMessage({ id: `m-engine`, card: { kind: `plan`, plan: `Engine plan`, questionId: `x` } }),
    ]
    snapshot = snap({
      feed: [proposeCall, { id: 4, seq: 4, kind: `narration`, text: `Implementing.` }],
    })
    render(<AgentSessionView session={session} composer={<div data-testid="composer" />} />)
    expect(screen.queryByTestId(`dock-card`)).toBeNull()
    expect(screen.getByTestId(`composer`)).toBeTruthy()
    const cards = screen.getAllByTestId(`session-tool-card`)
    expect(cards).toHaveLength(1)
    expect(cards[0]!.textContent).not.toContain(`Engine plan`)
    // After the call, before the next narration.
    const narration = screen.getByText(`Implementing.`)
    expect(cards[0]!.compareDocumentPosition(narration) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })
})

// #FEED-327: a long chat opens on its newest rows with no jump.
describe(`AgentSessionView long chat open (#FEED-327)`, () => {
  const answeredPlan = {
    id: `m-old-plan`,
    sessionId: `s1`,
    teamId: `t1`,
    authorKind: `agent`,
    authorId: null,
    authorSessionId: null,
    body: ``,
    card: { kind: `plan`, plan: `1. An old plan`, decision: `approved`, fresh: false },
    answeredAt: `2026-11-01T00:00:01Z`,
    consumedAt: null,
    createdAt: `2026-11-01T00:00:00Z`,
  }
  const newest = [{ id: 1, seq: 400, kind: `narration` as const, text: `Newest.` }]

  it(`HELD CARDS: a decided card whose call is above the loaded feed is not piled at the head`, () => {
    messages = [answeredPlan] as never
    snapshot = snap({ feed: newest, canLoadEarlier: true })
    const { unmount } = render(<AgentSessionView session={session} />)
    expect(screen.getByTestId(`transcript-feed`).textContent).toContain(`Newest.`)
    expect(document.querySelector(`[data-card-id="m-old-plan"]`)).toBeNull()
    unmount()
    // The whole transcript is loaded: the call is gone for good, the card heads it.
    snapshot = snap({ feed: newest, canLoadEarlier: false })
    render(<AgentSessionView session={session} />)
    expect(document.querySelector(`[data-card-id="m-old-plan"]`)).not.toBeNull()
  })

  it(`TAIL LIVE: live at the join's reset, its replay still staging: the painted tail keeps its synced tail`, () => {
    messages = [
      {
        id: `m-after`,
        sessionId: `s1`,
        teamId: `t1`,
        authorKind: `agent`,
        authorId: null,
        authorSessionId: null,
        body: `Synced after the tail.`,
        card: null,
        answeredAt: null,
        consumedAt: null,
        createdAt: new Date(5_000).toISOString(),
      },
    ] as never
    const feed = [{ id: 1, seq: 1, kind: `narration` as const, text: `Painted tail.`, at: 1_000 }]
    snapshot = snap({ feed, replayed: false })
    const { unmount } = render(<AgentSessionView session={session} />)
    expect(screen.getByTestId(`transcript-synced-tail`).textContent).toContain(`Synced after the tail.`)
    unmount()
    snapshot = snap({ feed, replayed: true })
    render(<AgentSessionView session={session} />)
    expect(screen.queryByTestId(`transcript-synced-tail`)).toBeNull()
  })

  it(`OPEN WAIT: while the stored tail is read an empty view draws no own bubbles`, () => {
    messages = [
      {
        id: `m1`,
        sessionId: `s1`,
        teamId: `t1`,
        authorSessionId: null,
        answeredAt: null,
        authorKind: `user`,
        authorId: `u1`,
        body: `My own message`,
        card: null,
        consumedAt: `2026-11-13T11:08:31.590Z`,
        createdAt: `2026-11-13T11:08:31.000Z`,
      },
    ] as never
    const idle = { ...session, status: `idle`, busy: false } as unknown as SessionRow
    snapshot = snap({ phase: { kind: `connecting` }, feed: [], connected: false, tailReading: true })
    const { unmount } = render(<TooltipProvider><AgentSessionView session={idle} /></TooltipProvider>)
    expect(screen.getByTestId(`transcript-open-wait`)).toBeTruthy()
    expect(screen.queryByTestId(`transcript-sent-inputs`)).toBeNull()
    expect(screen.queryByTestId(`transcript-placeholder`)).toBeNull()
    expect(document.body.textContent).not.toContain(`My own message`)
    unmount()
    // The read is over (or the wait): the rules above again.
    snapshot = snap({ phase: { kind: `starting` }, feed: [], connected: false, tailReading: false })
    render(<TooltipProvider><AgentSessionView session={idle} /></TooltipProvider>)
    expect(screen.queryByTestId(`transcript-open-wait`)).toBeNull()
    expect(screen.getByTestId(`transcript-sent-inputs`).textContent).toContain(`My own message`)
  })
})

// install-trust.json `chat`: a browser that waits for approval.
describe(`AgentSessionView on an install that waits`, () => {
  const sealedMessage = {
    id: `m-sealed`,
    sessionId: `s1`,
    teamId: `t1`,
    rootId: `root`,
    authorSessionId: null,
    authorKind: `user`,
    authorId: `u1`,
    answeredAt: null,
    consumedAt: new Date().toISOString(),
    card: null,
    createdAt: new Date().toISOString(),
    body: `exp-sealed:v1:1:${`A`.repeat(96)}`,
  }
  const child = { ...session, rootId: `root`, parentId: `root`, sealEpoch: null } as SessionRow
  const root = { ...session, id: `root`, rootId: `root`, parentId: null, sealEpoch: 1 } as SessionRow
  const show = () =>
    render(
      <TooltipProvider>
        <AgentSessionView session={child} />
      </TooltipProvider>
    )
  beforeEach(() => {
    window.history.replaceState(null, ``, `?specimen=install-waiting`)
    snapshot = snap({ phase: { kind: `starting` }, feed: [], connected: false, tailReading: false })
    messages = [sealedMessage]
    rootRows = [root]
  })
  afterEach(() => {
    window.history.replaceState(null, ``, window.location.pathname)
    rootRows = []
  })

  for (const [name, rows, message] of [
    [`with the root's row`, [root], { ...sealedMessage, body: `` }],
    [`before the root's row has loaded`, [], sealedMessage],
  ] as const) {
    it(`a session under an encrypted root shows the waiting state and no locked row, ${name}`, () => {
      rootRows = [...rows]
      messages = [message]
      show()
      expect(screen.getByTestId(`install-waiting`).textContent).toContain(`Waiting for approval`)
      expect(screen.queryByText(/Waiting for the key|Can't be opened here/)).toBeNull()
    })
  }

  it(`an approved install shows the locked row as before`, () => {
    window.history.replaceState(null, ``, window.location.pathname)
    show()
    expect(screen.queryByTestId(`install-waiting`)).toBeNull()
    expect(screen.getByText(/Waiting for the key|Can't be opened here/)).toBeTruthy()
  })

  it(`readable messages stay`, () => {
    messages = [{ ...sealedMessage, body: `Plain words`, authorKind: `user`, authorId: `u1` }]
    rootRows = []
    show()
    expect(screen.queryByTestId(`install-waiting`)).toBeNull()
  })
})

// #EXP-1732: the Chat tab IS the root's session view; what the retired
// Conversation body drew off the synced messages lives here now.
describe(`AgentSessionView as the Chat tab (#EXP-1732)`, () => {
  const base = {
    sessionId: `s1`,
    teamId: `t1`,
    authorSessionId: null,
    answeredAt: null,
    createdAt: new Date().toISOString(),
  }
  const suggestions = (items: Record<string, unknown>[]) => ({
    ...base,
    id: `m-sugg`,
    authorKind: `agent`,
    authorId: null,
    body: ``,
    consumedAt: new Date().toISOString(),
    card: { kind: `suggestions`, items },
  })

  it(`the viewer's queued message sits inline with its delivery mark (#FEED-237); a consumed one is the feed's`, () => {
    messages = [
      { ...base, id: `m-q`, authorKind: `user`, authorId: `u1`, body: `Also bump the CLI`, consumedAt: null, card: null },
      { ...base, id: `m-d`, authorKind: `user`, authorId: `u1`, body: `And the docs`, consumedAt: null, deliveredAt: new Date().toISOString(), card: null },
      { ...base, id: `m-done`, authorKind: `user`, authorId: `u1`, body: `Done already`, consumedAt: new Date().toISOString(), card: null },
    ]
    snapshot = snap({
      feed: [
        { id: 1, seq: 1, kind: `user_message`, text: `Done already` },
        { id: 2, seq: 2, kind: `narration`, text: `On it.` },
      ],
    })
    render(
      <TooltipProvider>
        <AgentSessionView session={session} composer={<div data-testid="composer" />} />
      </TooltipProvider>
    )
    const extras = screen.getByTestId(`session-chat-extras`)
    expect(extras.textContent).toContain(`Also bump the CLI`)
    expect(extras.textContent).not.toContain(`Done already`)
    const marks = within(extras).getAllByTestId(`message-status`).map((mark) => mark.getAttribute(`data-state`))
    expect(marks).toEqual([`sent`, `sending`])
    expect(within(extras).queryByText(`queued`)).toBeNull()
  })

  it(`HANDOFF (#FEED-237): a consumed own row with no echo yet keeps its bubble, reading read, before the queued ones; the echo takes it over`, () => {
    const at = Date.now()
    messages = [
      { ...base, id: `m-held`, authorKind: `user`, authorId: `u1`, body: `Ship it`, createdAt: new Date(at - 2000).toISOString(), consumedAt: new Date(at - 1000).toISOString(), card: null },
      { ...base, id: `m-q`, authorKind: `user`, authorId: `u1`, body: `Also bump the CLI`, createdAt: new Date(at).toISOString(), consumedAt: null, card: null },
    ]
    snapshot = snap({ feed: [{ id: 1, seq: 1, kind: `narration`, text: `On it.` }] })
    const view = (
      <TooltipProvider>
        <AgentSessionView session={session} composer={<div />} />
      </TooltipProvider>
    )
    const { rerender } = render(view)
    const extras = screen.getByTestId(`session-chat-extras`)
    const text = extras.textContent ?? ``
    expect(text).toContain(`Ship it`)
    expect(text.indexOf(`Ship it`)).toBeLessThan(text.indexOf(`Also bump the CLI`))
    const marks = within(extras).getAllByTestId(`message-status`).map((mark) => mark.getAttribute(`data-state`))
    expect(marks).toEqual([`read`, `sending`])
    // The transcript's echo lands: the held bubble goes, one bubble per id.
    snapshot = snap({
      feed: [
        { id: 1, seq: 1, kind: `narration`, text: `On it.` },
        { id: 2, seq: 2, kind: `user_message`, text: `Ship it`, at },
      ],
    })
    rerender(
      <TooltipProvider>
        <AgentSessionView session={session} composer={<div />} />
      </TooltipProvider>
    )
    expect(screen.getByTestId(`session-chat-extras`).textContent).not.toContain(`Ship it`)
    expect(screen.getAllByText(`Ship it`)).toHaveLength(1)
  })

  it(`open suggestions are THE Dock's card with the actions; settled ones stay inline`, () => {
    const actions = { start: vi.fn(), startAll: vi.fn(), here: vi.fn(), file: vi.fn(), dismiss: vi.fn() }
    messages = [suggestions([{ id: `a`, title: `Split the store`, text: `` }, { id: `b`, title: `Cache it`, text: `` }])]
    snapshot = snap({ feed: [{ id: 1, seq: 1, kind: `narration`, text: `On it.` }] })
    const { unmount } = render(
      <AgentSessionView session={session} composer={<div />} suggestions={actions as never} />
    )
    expect(screen.getByTestId(`dock-card`)).toBeTruthy()
    expect(screen.queryByTestId(`session-chat-extras`)?.textContent ?? ``).not.toContain(`Split the store`)
    unmount()
    // Read-only (no actions): nothing docks, the card reads inline.
    snapshot = snap({ feed: [{ id: 1, seq: 1, kind: `narration`, text: `On it.` }] })
    render(<AgentSessionView session={session} composer={<div />} />)
    expect(screen.getByTestId(`session-chat-extras`).textContent).toContain(`Split the store`)
  })

  it(`an empty feed (connecting) still shows the first queued message and a settled card, under the placeholder`, () => {
    messages = [
      { ...base, id: `m-first`, authorKind: `user`, authorId: `u1`, body: `Fix the login`, consumedAt: null, card: null },
      suggestions([{ id: `a`, title: `Split the store`, text: `` }]),
    ]
    snapshot = snap({ phase: { kind: `connecting` }, feed: [] })
    render(
      <TooltipProvider>
        <AgentSessionView session={session} composer={<div />} />
      </TooltipProvider>
    )
    const placeholder = screen.getByTestId(`transcript-placeholder`)
    const extras = screen.getByTestId(`session-placeholder-extras`)
    expect(extras.textContent).toContain(`Fix the login`)
    expect(extras.textContent).toContain(`Split the store`)
    expect(placeholder.compareDocumentPosition(extras) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    // Same column: one scroller holds both.
    expect(placeholder.parentElement).toBe(extras.parentElement)
  })

  it(`no extras = nothing under the placeholder`, () => {
    snapshot = snap({ phase: { kind: `connecting` }, feed: [] })
    render(<AgentSessionView session={session} composer={<div />} />)
    expect(screen.getByTestId(`transcript-placeholder`)).toBeTruthy()
    expect(screen.queryByTestId(`session-placeholder-extras`)).toBeNull()
  })

  it(`a tool-posted card carries its message id for the ?card= deep link`, () => {
    messages = [
      {
        ...base,
        id: `m-plan`,
        authorKind: `agent`,
        authorId: null,
        body: ``,
        consumedAt: null,
        // #EXP-2293: an ANSWERED card stays inline (a waiting one is the band's).
        card: { kind: `plan`, plan: `1. Lift the partition`, questions: [], decision: `approved`, fresh: false },
        answeredAt: new Date().toISOString(),
      },
    ]
    snapshot = snap({ feed: [{ id: 1, seq: 1, kind: `narration`, text: `On it.` }] })
    render(<AgentSessionView session={session} composer={<div />} />)
    expect(screen.getByTestId(`session-tool-card`).getAttribute(`data-card-id`)).toBe(`m-plan`)
  })
})

// steer-enet.json SENT INPUTS: under a no-feed placeholder of a live row,
// the session's consumed card-less person inputs draw as bubbles.
describe(`AgentSessionView sent inputs under NO FEED`, () => {
  for (const c of enetFixture.noFeedInputCases) {
    it(`noFeedInputCases: ${c.name}`, async () => {
      const { noFeedSentIds } = await import(`./agent-session`)
      expect([...noFeedSentIds(c.messages as never, c.max)]).toEqual(c.expected)
    })
  }

  const input = (id: string, body: string, consumedAt: string | null, createdAt: string) => ({
    id,
    sessionId: `s1`,
    teamId: `t1`,
    authorSessionId: null,
    answeredAt: null,
    authorKind: `user`,
    authorId: `u1`,
    body,
    card: null,
    consumedAt,
    createdAt,
  })

  it(`an idle row with no feed shows the consumed brief above the idle state`, () => {
    messages = [input(`m1`, `Fix the login`, `2026-11-13T11:08:31.590Z`, `2026-11-13T11:08:31.000Z`)]
    snapshot = snap({ phase: { kind: `starting` }, feed: [], connected: false })
    render(
      <TooltipProvider>
        <AgentSessionView session={{ ...session, status: `idle`, busy: false } as unknown as SessionRow} />
      </TooltipProvider>
    )
    const sent = screen.getByTestId(`transcript-sent-inputs`)
    expect(sent.textContent).toContain(`Fix the login`)
    expect(within(sent).queryByTestId(`chat-unqueue`)).toBeNull()
    const idle = screen.getByText(enetFixture.noFeedIdle.title)
    expect(sent.compareDocumentPosition(idle) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it(`a queued row with no feed reads "Starting on" (never idle), the brief above it`, () => {
    messages = [
      input(`m1`, `Fix the login`, `2026-11-13T11:08:31.590Z`, `2026-11-13T11:08:31.000Z`),
      input(`m2`, `Also the CLI`, null, `2026-11-13T11:08:40.000Z`),
    ]
    snapshot = snap({ phase: { kind: `starting` }, feed: [], connected: false })
    render(
      <TooltipProvider>
        <AgentSessionView session={{ ...session, status: `queued`, busy: false } as unknown as SessionRow} />
      </TooltipProvider>
    )
    expect(screen.getByTestId(`transcript-placeholder`).textContent).toContain(`Starting on`)
    expect(document.body.textContent).not.toContain(enetFixture.noFeedIdle.title)
    const sent = screen.getByTestId(`transcript-sent-inputs`)
    expect(sent.textContent).toContain(`Fix the login`)
    // A not-consumed one is the queue, under the placeholder, with its X.
    expect(sent.textContent).not.toContain(`Also the CLI`)
    expect(screen.getByTestId(`session-placeholder-extras`).textContent).toContain(`Also the CLI`)
  })

  it(`a feed replaces them; an ended row never shows them`, () => {
    messages = [input(`m1`, `Fix the login`, `2026-11-13T11:08:31.590Z`, `2026-11-13T11:08:31.000Z`)]
    snapshot = snap({ feed: [{ id: 1, seq: 1, kind: `narration`, text: `On it.` }] })
    const { unmount } = render(<AgentSessionView session={session} />)
    expect(screen.queryByTestId(`transcript-sent-inputs`)).toBeNull()
    unmount()
    snapshot = snap({ phase: { kind: `ended`, detail: `buildbox is offline.` }, deviceOffline: true, connected: false })
    render(<AgentSessionView session={{ ...session, status: `ended` } as unknown as SessionRow} />)
    expect(screen.queryByTestId(`transcript-sent-inputs`)).toBeNull()
  })
})

describe(`AgentSessionView relay ask (S-3)`, () => {
  it(`the engine's waiting question stays inline, undocked, and its hotkeys answer it through the relay`, () => {
    snapshot = snap({
      turnState: `running`,
      feed: [
        {
          id: 1,
          seq: 1,
          kind: `question`,
          text: `Which env?`,
          questionId: `q1`,
          options: [
            { label: `prod`, key: `1` },
            { label: `staging`, key: `2` },
          ],
        },
      ] as unknown as SteerSessionSnapshot[`feed`],
    })
    render(<AgentSessionView session={session} composer={<div data-testid="composer" />} />)
    expect(screen.queryByTestId(`dock-card`)).toBeNull()
    expect(screen.getByText(`Which env?`)).toBeTruthy()
    fireEvent.keyDown(window, { key: `2` })
    expect(relayAnswer).toHaveBeenCalledTimes(1)
    expect(relayAnswer.mock.calls[0]![2]).toEqual([`staging`])
    expect(answerMutate).not.toHaveBeenCalled()
  })
})

// REPLAY TAIL (steer-enet.json): scrolling within one viewport of the top
// pages older events in, like a Load earlier press.
describe(`AgentSessionView scroll paging`, () => {
  it(`asks the device for the next page near the top, not further down`, () => {
    storeLoadEarlier.mockClear()
    snapshot = snap({
      canLoadEarlier: true,
      feed: [{ id: 1, seq: 9, kind: `narration`, text: `newest` }] as SteerSessionSnapshot[`feed`],
    })
    const { container } = render(
      <TooltipProvider>
        <AgentSessionView session={session} />
      </TooltipProvider>
    )
    const scroller = container.querySelector(`.agent-feed`) as HTMLDivElement
    Object.defineProperty(scroller, `clientHeight`, { value: 500, configurable: true })
    Object.defineProperty(scroller, `scrollHeight`, { value: 5_000, configurable: true })
    scroller.scrollTop = 2_000
    fireEvent.scroll(scroller)
    expect(storeLoadEarlier).not.toHaveBeenCalled()
    scroller.scrollTop = 300
    fireEvent.scroll(scroller)
    expect(storeLoadEarlier).toHaveBeenCalledTimes(1)
  })
})

// #EXP-1876: a subagent's conversation tab groups like every transcript
// (iOS `laneGrouping`, Android's lane): the subagent's prose under its avatar,
// the turns to it the viewer's, each group's first bubble wearing THE tail.
describe(`subagent tab grouping`, () => {
  it(`gives the lane's first bubble per group the avatar and the tail`, async () => {
    const { laneTranscriptLayout } = await import(`./agent-session`)
    const { groupLaneRows } = await import(`@/lib/agent-feed`)
    const rows = groupLaneRows([
      { id: 1, seq: 1, kind: `narration`, text: `Looking at the launch path.` },
      { id: 2, seq: 2, kind: `narration`, text: `Found it.` },
      { id: 3, seq: 3, kind: `user_message`, text: `Keep going` },
      { id: 4, seq: 4, kind: `narration`, text: `On it.` },
    ] as never)
    const layouts = [...laneTranscriptLayout(rows as never, { id: `subagent:a1`, name: `Explore` }).values()]
    expect(layouts.map((l) => [l.side, l.avatar, l.tail])).toEqual([
      [`other`, true, true],
      [`other`, false, false],
      [`own`, true, true],
      [`other`, true, true],
    ])
    expect(layouts[0]!.sender).toEqual({ kind: `session`, id: `subagent:a1`, name: `Explore`, link: null })
  })
})

// #EXP-2074 (chat-express.json WHICH ROWS): a subagent lane's narration is
// agent text too: its tab draws each block in place through THE
// ExpressMessage path the main lane runs (same keys, FINAL rule, actions).
describe(`subagent lane Express blocks`, () => {
  const SAMPLE = `Checked the three lanes.\n<a2ui>\nroot = Stack(children=[title, ship])\ntitle = Text(text="Build 1482 is green")\nship = Button(label="Ship it", on={press: Event("reply", userMessage="Ship it")})\n</a2ui>\nAll green.`

  it(`FINAL by the main lane's rule, per lane`, async () => {
    const { laneRowExpress } = await import(`./agent-session`)
    const onAction = vi.fn()
    // A row of its own lane follows: final.
    expect(laneRowExpress({ sessionId: `s1`, turnLive: true, onAction }, 0, 2, true)).toEqual({ sessionId: `s1`, onAction, final: true })
    // The lane's last row while its agent and the turn still run: streaming.
    expect(laneRowExpress({ sessionId: `s1`, turnLive: true }, 1, 2, true).final).toBe(false)
    // The lane's agent is done (or the feed is not live): final.
    expect(laneRowExpress({ sessionId: `s1`, turnLive: true }, 1, 2, false).final).toBe(true)
    // The session's turn ended: final.
    expect(laneRowExpress({ sessionId: `s1`, turnLive: false }, 1, 2, true).final).toBe(true)
  })

  // #EXP-2612: the Express SDK (its module + the 750 KB wasm compiled) is
  // the file's setup, under the hook's own timeout, never a test's 5 s.
  beforeAll(async () => {
    const { readFileSync } = await import(`node:fs`)
    const { resolve } = await import(`node:path`)
    const { ExpressDecoder, initExpress, unwrapExpress } = await import(`@exponential_app/eui/express`)
    const { provideExpressSdk } = await import(`@exp/ui`)
    initExpress(readFileSync(resolve(__dirname, `../../../../packages/exponential-ui/wasm/express/a2ui_express_bg.wasm`)))
    provideExpressSdk({ unwrap: (text) => unwrapExpress(text), decoder: (surfaceId) => new ExpressDecoder({ surfaceId, wrapped: false }) })
  }, 60_000)

  it(`the tab draws the narration's block between its prose bubbles; a press reaches the session's poster`, async () => {
    const { LaneRows } = await import(`./agent-session`)
    const onAction = vi.fn()
    render(
      <TooltipProvider>
        <LaneRows
          items={[
            { id: 1, seq: 7, kind: `tool`, name: `Bash`, title: `./gradlew`, toolKind: `execute`, settled: true, subagentId: `a1` },
            { id: 2, seq: 9, kind: `narration`, text: SAMPLE, subagentId: `a1` },
          ] as never}
          gaps
          lane={{ id: `subagent:a1`, name: `Explore` }}
          express={{ sessionId: `s1`, turnLive: false, onAction }}
        />
      </TooltipProvider>
    )
    const block = screen.getByTestId(`express-block`)
    expect(block.dataset.status).toBe(`ok`)
    expect(screen.getByTestId(`surface-card`).textContent).toContain(`Build 1482 is green`)
    const bubbles = screen.getAllByLabelText(`Agent message`).map((node) => node.textContent?.trim())
    expect(bubbles).toEqual([`Checked the three lanes.`, `All green.`])
    expect(document.body.textContent).not.toContain(`<a2ui>`)
    fireEvent.click(screen.getByRole(`button`, { name: `Ship it` }))
    expect(onAction).toHaveBeenCalledTimes(1)
    // The feed row key: no messageId = `e:<sessionId>:<seq of its first fragment>`.
    expect(onAction.mock.calls[0]![1]).toEqual({ surfaceId: `e:s1:9#1`, block: `e:s1:9#1`, messageId: null })
  })
})

// #EXP-2089 (message-delivery.json `pendingCases`): the not-consumed person
// rows the chat draws are every person's, in the reference's order.
describe(`pending rows`, () => {
  it(`replays pendingCases through the chat's own rows`, async () => {
    const { chatExtraRows } = await import(`./agent-session`)
    const fixture = (await import(`@exp/domain-contract/fixtures/message-delivery.json`)).default
    for (const c of fixture.pendingCases) {
      const messages = c.input.rows.map((row) => ({ ...row, sessionId: `s1`, rootId: `s1`, updatedAt: row.createdAt }))
      const rows = chatExtraRows(session, messages as never, [], [])
      expect(
        rows.map((row) => ({ id: row.id, own: row.type === `message` && row.authorId === c.input.viewerId })),
        c.name
      ).toEqual(c.expected)
    }
  })
})

// #EXP-2741 (transcript-grouping.json ASK INPUTS): a child's forwarded plan
// is THE origin card in the parent's transcript, answered on the origin.
describe(`AgentSessionView forwarded asks (#EXP-2741)`, () => {
  const decide = `Decide with exponential_sessions_send({sessionId: "c1", answer: {…}}) where answer = {decision: "approved" | "rejected"} if it is yours to decide; otherwise end your turn, a person decides in the card.`
  const body = `Proposes a plan:\n\nSplit the store.\n\n${decide}`
  const relay = { id: 1, seq: 1, kind: `user_message` as const, text: `Message from Split the store (session c1): ${body}` }
  const mirror = {
    id: `m-mirror`,
    sessionId: `s1`,
    rootId: `s1`,
    teamId: `t1`,
    authorKind: `agent`,
    authorId: null,
    authorSessionId: `c1`,
    body,
    card: { kind: `ask`, sessionId: `c1`, messageId: `m-origin` },
    answeredAt: null,
    consumedAt: new Date().toISOString(),
    createdAt: new Date().toISOString(),
  }
  const origin = {
    ...mirror,
    id: `m-origin`,
    sessionId: `c1`,
    rootId: `c1`,
    authorSessionId: null,
    body: ``,
    card: { kind: `plan`, pages: [{ title: null, text: `Split the store.`, pictures: [], question: null }] },
  }
  beforeEach(() => {
    answerMutate.mockClear()
  })

  it(`draws THE origin plan card, never the agent lines, and answers the origin`, async () => {
    messages = [mirror]
    mirrorOrigins = [origin]
    snapshot = snap({ feed: [relay] })
    render(
      <TooltipProvider>
        <AgentSessionView session={session} composer={<div />} />
      </TooltipProvider>
    )
    const card = screen.getByTestId(`session-ask-relay`)
    expect(card.getAttribute(`data-card-id`)).toBe(`m-origin`)
    expect(card.textContent).toContain(`Split the store.`)
    expect(screen.getByTestId(`transcript-feed`).textContent).not.toContain(`Decide with`)
    expect(card.querySelector(`[data-testid="decision-card"]`)).toBeTruthy()
    fireEvent.click(within(card).getByRole(`button`, { name: /next/i }))
    fireEvent.click(within(card).getAllByRole(`button`, { name: /approve/i })[0]!)
    await vi.waitFor(() => expect(answerMutate).toHaveBeenCalled())
    expect(answerMutate.mock.calls[0]![0]).toMatchObject({ messageId: `m-origin` })
  })

  it(`no origin = the relay bubble without the agent lines`, () => {
    messages = [mirror]
    mirrorOrigins = []
    snapshot = snap({ feed: [relay] })
    render(<AgentSessionView session={session} composer={<div />} />)
    expect(screen.queryByTestId(`session-ask-relay`)).toBeNull()
    const feed = screen.getByTestId(`transcript-feed`).textContent ?? ``
    expect(feed).toContain(`Split the store.`)
    expect(feed).not.toContain(`Decide with`)
  })
})

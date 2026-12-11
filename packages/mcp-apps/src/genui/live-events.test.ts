// #VAPP-347: a format 7 app in an MCP Apps host is live: `apps get`'s
// envelope runs as its screens' package with its `on` handlers kept, and
// the view polls the app-only `exponential_events_poll` while a handler
// listens on the open screen (SEP-3415 poll semantics), re-reading on events.
import { describe, expect, it } from "vitest"
import { appRead, decodeGenuiResult } from "./result"
import { EVENTS_POLL_TOOL, POLL_FLOOR_MS, handlersActive, pollAppEvents, type CallTool } from "./mcp-host"

const ON = [{ event: `issue.*`, args: { boardId: `$params.board` } }]
const envelope = {
  format: `exponential-app`,
  version: 7,
  kind: `app`,
  id: `kanban`,
  packageVersion: `1.0.0`,
  engine: 1,
  name: `Kanban`,
  body: { templates: { board: { components: [{ id: `root`, component: `Page`, title: `Board` }] } }, on: ON },
}

describe(`a format 7 app in the genUI view`, () => {
  it(`runs the projected screens' package and keeps its handlers`, () => {
    const read = appRead({ id: `a`, slug: `kanban`, name: `Kanban`, teamId: `t`, package: envelope })
    expect(read.on).toEqual(ON)
    expect((read.package as { formatVersion?: number }).formatVersion).toBe(6)
    expect(Object.keys((read.package as { templates: object }).templates)).toEqual([`board`])
    const decoded = decodeGenuiResult({ structuredContent: { id: `a`, slug: `kanban`, name: `Kanban`, teamId: `t`, package: envelope } })
    expect(decoded.kind === `app` && decoded.app.on).toEqual(ON)
  })

  it(`a format 6 package passes unchanged`, () => {
    const pkg = { formatVersion: 6, id: `x`, templates: {} }
    expect(appRead({ id: `a`, slug: `x`, name: `X`, teamId: `t`, package: pkg }).package).toBe(pkg)
  })

  it(`a handler is active when the screen binds its $params`, () => {
    expect(handlersActive(ON, {})).toBe(false)
    expect(handlersActive(ON, { board: `` })).toBe(false)
    expect(handlersActive(ON, { board: `b1` })).toBe(true)
    expect(handlersActive([{ event: `app.$app.record.*` }], {})).toBe(true)
    expect(handlersActive(undefined, { board: `b1` })).toBe(false)
  })
})

describe(`pollAppEvents`, () => {
  const answer = (data: unknown) => ({ structuredContent: data })

  it(`starts at now, follows the cursor, polls again at once on hasMore and re-reads on events`, async () => {
    const calls: Array<Record<string, unknown>> = []
    const waits: number[] = []
    const seen: string[][] = []
    const script = [
      answer({ events: [], cursor: `c1`, hasMore: false, nextPollMs: 200 }),
      answer({ events: [{ eventId: `e1`, name: `issue.updated`, timestamp: `t`, data: {} }], cursor: `c2`, hasMore: true }),
      answer({ events: [], cursor: `c3`, hasMore: false }),
    ]
    let stop = () => {}
    const call: CallTool = async (name, args) => {
      expect(name).toBe(EVENTS_POLL_TOOL)
      calls.push(args)
      const next = script.shift()
      if (!next) stop()
      return next ?? answer({ events: [], cursor: `c3` })
    }
    await new Promise<void>((done) => {
      stop = pollAppEvents({
        call,
        app: { slug: `kanban`, teamId: `t` },
        params: { board: `b1` },
        onEvents: (events) => seen.push(events.map((e) => e.eventId)),
        sleep: async (ms) => {
          waits.push(ms)
          if (script.length === 0) done()
        },
      })
    })
    stop()
    expect(calls.map((c) => c.cursor)).toEqual([null, `c1`, `c2`])
    expect(calls[0]).toMatchObject({ slug: `kanban`, teamId: `t`, params: { board: `b1` } })
    expect(seen).toEqual([[`e1`]])
    // nextPollMs under the floor is raised; hasMore polls at once (no wait).
    expect(waits[0]).toBe(POLL_FLOOR_MS)
    expect(waits).toHaveLength(2)
  })

  it(`a server without the tool ends the loop`, async () => {
    let n = 0
    const call: CallTool = async () => {
      n += 1
      return { isError: true, content: [{ type: `text`, text: `Tool exponential_events_poll not found` }] }
    }
    pollAppEvents({ call, app: { slug: `k`, teamId: `t` }, params: {}, onEvents: () => {}, sleep: async () => {} })
    await new Promise((r) => setTimeout(r, 20))
    expect(n).toBe(1)
  })
})

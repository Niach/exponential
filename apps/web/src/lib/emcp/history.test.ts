import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/sessions-history.json" with { type: "json" }
import { HISTORY, historyAnswer, historyPlan, historyServerHit, historySnippet, type HistoryArgs, type HistoryServerRow } from "./history"

// #EXP-2341: the server half of sessions-history.json (the device half
// replays in crates/history-index/tests/history.rs).

describe(`sessions-history.json (server half)`, () => {
  it(`shares the constants`, () => {
    const c = fixture.constants
    expect(HISTORY).toEqual({
      searchLimit: c.searchLimit,
      searchLimitMax: c.searchLimitMax,
      serverHits: c.serverHits,
      reachMax: c.reachMax,
      snippetChars: c.snippetChars,
      snippetBefore: c.snippetBefore,
      untrusted: c.untrusted,
      noDevice: c.noDevice,
      note: c.note,
    })
  })

  it.each(fixture.plan.cases)(`plan: $name`, (c) => {
    expect(historyPlan(c.args as HistoryArgs)).toEqual(c.out)
  })

  it.each(fixture.snippet.cases.filter((c) => !(`regex` in c && c.regex)))(`snippet: $name`, (c) => {
    expect(historySnippet(c.text, c.query)).toBe(c.out)
  })

  it.each(fixture.server.cases)(`server hit: $name`, (c) => {
    expect(historyServerHit(c.row as HistoryServerRow, fixture.server.query)).toEqual(c.out)
  })

  it(`a caller with no device gateway gets the tracker and the note`, () => {
    const { args, out } = fixture.server.noGateway
    expect(historyAnswer(args.mode as `search`, [], null)).toEqual(out)
  })

  it(`a device's reach comes back kept, never a note`, () => {
    const out = historyAnswer(`read`, [], [`5f0c2a1e-0000-4000-8000-000000000001`])
    expect(out).toEqual({ mode: `read`, reach: [`5f0c2a1e-0000-4000-8000-000000000001`] })
  })
})

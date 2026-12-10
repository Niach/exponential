import { describe, expect, it } from "vitest"
import { eventReach } from "@/lib/events-feed"
import type { McpAccess } from "@/lib/emcp/scope"

const access = (over: Partial<McpAccess>): McpAccess => ({
  full: false,
  fullTeamIds: new Set(),
  grantedBoardIds: new Set(),
  visibleTeamIds: new Set(),
  ...over,
})

describe(`eventReach (SEP-3415 §Authorization)`, () => {
  const mine = [`t1`, `t2`, `t3`]

  it(`full access (cookie, unscoped key) reads every membership`, () => {
    // visibleTeamIds is EMPTY on full access: reading it gave no events.
    expect(eventReach(mine, access({ full: true }))).toEqual(mine)
  })

  it(`a scoped credential reads its whole-team grants only`, () => {
    const a = access({ fullTeamIds: new Set([`t2`]), grantedBoardIds: new Set([`b1`]), visibleTeamIds: new Set([`t2`, `t3`]) })
    expect(eventReach(mine, a)).toEqual([`t2`])
  })

  it(`a granted board's host team only when the filter pins that board`, () => {
    const a = access({ fullTeamIds: new Set([`t2`]), grantedBoardIds: new Set([`b1`]), visibleTeamIds: new Set([`t2`, `t3`]) })
    expect(eventReach(mine, a, { boardId: `b1` })).toEqual([`t2`, `t3`])
    expect(eventReach(mine, a, { boardId: `b9` })).toEqual([`t2`])
  })

  it(`never a team the member left`, () => {
    expect(eventReach([`t1`], access({ fullTeamIds: new Set([`t1`, `t2`]) }))).toEqual([`t1`])
  })
})

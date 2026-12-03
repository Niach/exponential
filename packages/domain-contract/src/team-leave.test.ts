import { describe, expect, it } from "vitest"
import fixture from "../fixtures/team-leave.json" with { type: "json" }
import { TEAM_LEAVE_FAILURE, TEAM_LEAVE_LANDING, teamLeaveDrops } from "./team-leave"

describe(`teamLeaveDrops`, () => {
  for (const { name, tables, drops } of fixture.dropCases) {
    it(name, () => {
      expect(teamLeaveDrops(tables)).toEqual(drops)
    })
  }
})

describe(`team leave`, () => {
  it(`lands web on the default team`, () => {
    expect(TEAM_LEAVE_LANDING.web).toBe(`/t/default`)
  })
  it(`fails as the leave-the-team toast`, () => {
    expect(TEAM_LEAVE_FAILURE).toEqual({ verb: `leave`, thing: `the team` })
  })
})

import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/issue-ref-menu.json" with { type: "json" }
import { arrangeIssueRefMenu } from "./issue-ref-menu"

describe(`issue-ref-menu.json`, () => {
  for (const c of fixture.cases) {
    test(c.name, () => {
      const got = arrangeIssueRefMenu(c.ranked, {
        query: c.query,
        teamId: c.teamId,
        teams: fixture.teams,
        limit: c.limit,
      }).map((entry) => ({ id: entry.row.id, badge: entry.badge }))
      expect(got).toEqual(c.expected)
    })
  }
})

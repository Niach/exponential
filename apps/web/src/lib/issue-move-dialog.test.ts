import { describe, expect, it } from "vitest"
import { ISSUE_MOVE_DIALOG, issueMoveRows, type IssueMovePreview } from "@/lib/issue-move-dialog"

// The twin of iOS IssueMoveTests.

const preview = {
  allowed: false,
  refusal: `openPr`,
  message: `Close or merge this issue's open pull requests before moving it to another team`,
  crossTeam: true,
  fromIdentifier: `EXP-12`,
  identifier: `OPS-3`,
  status: {
    mapped: `builtin`,
    from: { id: `s1`, name: `In Review` },
    to: { id: `s2`, name: `In Review` },
    anchor: `in_review`,
  },
  labels: {
    kept: [{ fromId: `l1`, toId: `l9`, name: `Bug` }],
    created: [{ name: `Design`, color: `#00ff00` }],
  },
  assignee: { userId: `u2`, change: `kept` },
  agent: { agentId: `a1`, change: `cleared` },
  droppedSubscribers: [{ userId: `u3`, name: `Cleo` }],
  droppedRelations: [{ id: `r1`, type: `blocks`, direction: `outgoing`, issueId: `i2`, identifier: `EXP-2`, title: `x` }],
  clearsDuplicateOf: { issueId: `i9`, identifier: `EXP-9` },
  clearedDuplicates: [{ id: `i8`, identifier: `EXP-8` }],
  blockers: { sessions: [], pullRequests: [] },
} as unknown as IssueMovePreview

describe(`issueMoveRows`, () => {
  it(`lists every change in order`, () => {
    const rows = issueMoveRows(preview, { user: `Ada`, agent: `Reviewer` })
    expect(rows.map((row) => row.id)).toEqual([
      `identifier`, `status`, `labels`, `assignee`, `agent`, `subscribers`, `relations`,
    ])
    expect(rows.map((row) => row.value)).toEqual([
      `EXP-12 → OPS-3`, `In Review`, `Bug, Design (new)`, `Ada`, `Reviewer → Unassigned`, `1 dropped`, `3 dropped`,
    ])
  })

  it(`falls back to the anchor without a target status`, () => {
    const status = { ...preview.status, from: { id: `s1`, name: `QA` }, to: null }
    expect(issueMoveRows({ ...preview, status }).find((row) => row.id === `status`)?.value).toBe(`QA → In Review`)
  })

  it(`leaves quiet rows out`, () => {
    const rows = issueMoveRows({
      ...preview,
      labels: { kept: [], created: [] },
      assignee: { userId: `u1`, change: `cleared` },
      agent: { agentId: null, change: `none` },
      droppedSubscribers: [],
      droppedRelations: [],
      clearsDuplicateOf: null,
      clearedDuplicates: [],
    })
    expect(rows.map((row) => row.id)).toEqual([`identifier`, `status`, `assignee`])
    expect(rows.at(-1)?.value).toBe(`Cleared`)
    expect(ISSUE_MOVE_DIALOG.submit(`Ops`)).toBe(`Move to Ops`)
  })
})

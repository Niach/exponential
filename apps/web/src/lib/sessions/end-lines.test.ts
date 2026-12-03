import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

import { endLine, endSparedText, type EndCause } from "@exp/eagent/copy"
import { sparedOnEnd } from "@exp/eagent/spare"

const { endKillReasons, hostedEndLine } = await import(`@/lib/sessions/lifecycle`)

// #EXP-2335 (eagent tree.json END): an End spares what is working below it
// and every row it ends says who ended it and why.

const ROOT = `0c5d1426-1111-4111-8111-111111111111`
const CHILD = `427e08d0-2222-4222-8222-222222222222`
const cause = (over: Partial<EndCause> = {}): EndCause => ({
  top: { id: ROOT, title: `Ship the release` },
  actor: { kind: `session`, id: `9f00aa11-3333-4333-8333-333333333333`, title: `Coordinator` },
  summary: null,
  ...over,
})

describe(`end lines`, () => {
  it(`a descendant says it ended along with the named session, by whom and why`, () => {
    expect(endLine({ id: CHILD }, cause({ summary: `Hung for an hour.` }))).toBe(
      `Ended along with "Ship the release" (0c5d1426), which "Coordinator" (9f00aa11) ended: "Hung for an hour.".`
    )
    expect(endLine({ id: CHILD }, cause())).toBe(
      `Ended along with "Ship the release" (0c5d1426), which "Coordinator" (9f00aa11) ended: no summary given.`
    )
  })

  it(`never quotes a sealed or dropped summary`, () => {
    expect(endLine({ id: CHILD }, cause({ summary: null, summarySealed: true }))).toBe(
      `Ended along with "Ship the release" (0c5d1426), which "Coordinator" (9f00aa11) ended: its summary is end-to-end encrypted.`
    )
  })

  it(`the named session: a calling session without a summary, or a person`, () => {
    expect(endLine({ id: ROOT }, cause())).toBe(`Ended by "Coordinator" (9f00aa11) without a summary.`)
    expect(endLine({ id: ROOT }, cause({ actor: { kind: `person`, name: `Danny` } }))).toBe(`Ended by Danny.`)
    expect(endLine({ id: ROOT }, cause({ actor: null }))).toBe(`Ended by someone without a summary.`)
  })

  it(`a row on a branch says where its work is`, () => {
    expect(endLine({ id: CHILD, branch: `exp/session-427e08d0` }, cause({ actor: { kind: `person`, name: `Danny` } }))).toBe(
      `Ended along with "Ship the release" (0c5d1426), which Danny ended: no summary given. Its work is on branch exp/session-427e08d0; uncommitted work is saved by its device as exp/leftover-427e08d0 when its run is killed.`
    )
  })

  it(`a spared session is told to finish its turn, push and end itself`, () => {
    expect(endSparedText(true, cause({ summary: `Hung.` }))).toBe(
      `"Ship the release" (0c5d1426) was ended by "Coordinator" (9f00aa11): "Hung.". You were working, so you keep running: finish this turn, commit and push your work, then end yourself with exponential_sessions_write {op: "end", summary} naming what you did.`
    )
    expect(endSparedText(false, cause())).toContain(`Sessions below you are still working, so you keep running`)
  })
})

describe(`sparedOnEnd`, () => {
  const row = (id: string, parentId: string | null, busy = false, subagentKey: string | null = null) => ({
    id,
    parentId,
    busy,
    subagentKey,
  })

  it(`spares a busy child, ends an idle one; the named session always ends`, () => {
    const rows = [row(`c1`, `r1`, true), row(`c2`, `r1`), row(`r1`, null, true)]
    expect([...sparedOnEnd(rows, `r1`)]).toEqual([`c1`])
  })

  it(`a busy grandchild keeps its parent chain, not its idle siblings`, () => {
    const rows = [row(`g1`, `c1`, true), row(`g2`, `c2`), row(`c1`, `r1`), row(`c2`, `r1`), row(`r1`, null)]
    expect(new Set(sparedOnEnd(rows, `r1`))).toEqual(new Set([`g1`, `c1`]))
  })

  it(`a subagent's busy spares nothing; a spared session keeps its subagents`, () => {
    expect([...sparedOnEnd([row(`s1`, `c1`, true, `task-1`), row(`c1`, `r1`), row(`r1`, null)], `r1`)]).toEqual([])
    const kept = sparedOnEnd([row(`s1`, `c1`, true, `task-1`), row(`c1`, `r1`, true), row(`r1`, null)], `r1`)
    expect(new Set(kept)).toEqual(new Set([`c1`, `s1`]))
  })

  it(`a child's End spares only below it`, () => {
    const rows = [row(`g1`, `c1`, true), row(`c1`, `r1`, true)]
    expect([...sparedOnEnd(rows, `c1`)]).toEqual([`g1`])
  })
})

describe(`endKillReasons`, () => {
  it(`the named session's kill says ended, the rest whose End took them (within the relay's 32 chars)`, () => {
    const reasons = endKillReasons(ROOT, [CHILD, ROOT])
    expect(reasons.get(ROOT)).toBe(`ended`)
    expect(reasons.get(CHILD)).toBe(`ended-with-0c5d1426`)
    for (const reason of reasons.values()) expect(reason.length).toBeLessThanOrEqual(32)
  })
})

describe(`hostedEndLine`, () => {
  it(`a host who left the team`, () => {
    expect(hostedEndLine(`Ada`, { deviceLabel: ``, cause: `left` })).toBe(
      `Ended: Ada is no longer in this team, so the machine this session ran on stopped being shared with it.`
    )
  })
})

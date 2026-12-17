import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/merge-train.json"
import { trainRetry, type TrainVerdict } from "@exp/domain-contract/merge-train"
import { buildUnits, decideRun, passClock, queuePositions, subtreeIdle, subtreeWorking, type PlanRun, type RunDecision } from "@/lib/merge-train/plan"

// EXP-1709: the worker's run sequence replays merge-train.json `bisect`
// (the contract's `trainRun` oracle) case by case.

interface BisectCase {
  name: string
  input: { batch: number[][]; culprits: number[]; flaky?: number; drift?: number[]; landedBefore?: number[]; failFast?: boolean; suspects?: number[] }
  expected: { runs: number[][]; landed: number[]; failing: number[] }
}

function replay(input: BisectCase[`input`]) {
  const culprits = new Set(input.culprits)
  let flaky = input.flaky ?? 0
  const runs: number[][] = []
  const landed: number[] = []
  const failing: number[] = []
  // #EXP-2580: drift = the later of the pair red with the earlier in the run or landed.
  const [early, late] = input.drift ?? []
  const attempt = (prs: number[]): `green` | `red` | `drift` => {
    if (flaky > 0) {
      flaky -= 1
      return `red`
    }
    if (prs.some((n) => culprits.has(n))) return `red`
    const drift = late !== undefined && prs.includes(late) && (prs.includes(early!) || landed.includes(early!) || (input.landedBefore ?? []).includes(early!))
    return drift ? `drift` : `green`
  }
  let run: PlanRun<number> | null = { units: input.batch, attempt: 0, bisect: false, pending: [] }
  while (run) {
    const prs = run.units.flat()
    runs.push(prs)
    let state = attempt(prs)
    // The same-head retry (`pipeline.retry`): never on drift, never on a
    // fail-fast split (#EXP-2787); it is no new composition.
    const split = run.bisect || run.units.length > 1
    if (state === `red` && trainRetry({ verdict: `red`, checks: `dispatched`, retriedAt: null, now: 0, failFast: input.failFast, split }) === `retry`) {
      state = attempt(prs)
    }
    const verdict: Pick<TrainVerdict, `state` | `composed` | `conflicts`> = {
      state: state === `green` ? `green` : `red`,
      composed: run.units,
      conflicts: [],
    }
    const unitOf = (numbers: number[]) => numbers
    const suspects = run.units.filter((unit) => unit.some((n) => (input.suspects ?? []).includes(n)))
    const decision: RunDecision<number> = decideRun(run, verdict, unitOf, state === `drift`, suspects)!
    landed.push(...decision.land.flat())
    failing.push(...decision.failing.flat())
    run = decision.next
  }
  return { runs, landed, failing }
}

describe(`decideRun replays merge-train.json bisect`, () => {
  for (const c of fixture.bisect as BisectCase[]) {
    it(c.name, () => {
      expect(replay(c.input)).toEqual(c.expected)
    })
  }

  it(`#EXP-2377: a unit red in a drift split never joins the units queued one by one`, () => {
    const unitOf = (numbers: number[]) => numbers
    const red = (units: number[][]) => ({ state: `red` as const, composed: units, conflicts: [] })
    const first = decideRun({ units: [[1], [2], [3]], attempt: 0, bisect: false, pending: [] }, red([[1], [2], [3]]), unitOf, true)!
    const second = decideRun(first.next!, red([[1]]), unitOf)!
    expect(second.failing).toEqual([[1]])
    expect(second.next).toMatchObject({ units: [[2]], pending: [[[3]]] })
  })

  it(`bounces conflicts whatever the state; an error requeues the run and its pending halves`, () => {
    const run: PlanRun<string> = { units: [[`a`], [`b`]], attempt: 0, bisect: false, pending: [[[`c`]]] }
    const unitOf = (numbers: number[]) => (numbers[0] === 1 ? [`a`] : numbers[0] === 2 ? [`b`] : null)
    const green = decideRun(run, { state: `green`, composed: [[1]], conflicts: [{ prs: [2], files: [`x.ts`] }] }, unitOf)!
    expect(green.land).toEqual([[`a`]])
    expect(green.conflicts).toEqual([{ unit: [`b`], files: [`x.ts`] }])
    expect(green.next).toEqual({ units: [[`c`]], attempt: 1, bisect: true, pending: [] })
    const error = decideRun(run, { state: `error`, composed: [], conflicts: [] }, unitOf)!
    expect(error.requeue).toEqual([[`a`], [`b`], [`c`]])
    expect(decideRun(run, { state: `pending`, composed: [], conflicts: [] }, unitOf)).toBeNull()
  })
})

describe(`buildUnits`, () => {
  const at = (n: number) => new Date(Date.UTC(2027, 0, 1, 0, n))
  it(`groups a stack bottom first and keeps lone PRs alone, oldest first`, () => {
    const prs = [
      { id: `top`, number: 12, basePullRequestId: `mid`, createdAt: at(3) },
      { id: `lone`, number: 9, basePullRequestId: null, createdAt: at(2) },
      { id: `mid`, number: 11, basePullRequestId: `bottom`, createdAt: at(2) },
      { id: `bottom`, number: 10, basePullRequestId: null, createdAt: at(1) },
      { id: `orphan`, number: 13, basePullRequestId: `merged-gone`, createdAt: at(4) },
    ]
    expect(buildUnits(prs).map((u) => u.map((p) => p.number))).toEqual([[10, 11, 12], [9], [13]])
  })
})

describe(`subtreeIdle`, () => {
  const s = (id: string, parentId: string | null, status = `idle`, busy = false) => ({ id, parentId, status, busy, branch: null, baseBranch: null })
  it(`waits for the opener and its descendants only, never the rest of the chat`, () => {
    const tree = [s(`root`, null, `running`, true), s(`opener`, `root`), s(`kid`, `opener`), s(`sibling`, `root`, `queued`)]
    expect(subtreeIdle(`opener`, `exp/head`, tree)).toBe(true)
    expect(subtreeIdle(`opener`, `exp/head`, [...tree.slice(0, 2), s(`kid`, `opener`, `running`, true), tree[3]!])).toBe(false)
    expect(subtreeIdle(`opener`, `exp/head`, [tree[0]!, s(`opener`, `root`, `queued`)])).toBe(false)
    expect(subtreeIdle(`opener`, `exp/head`, [s(`opener`, null, `ended`, true)])).toBe(true)
    expect(subtreeIdle(null, `exp/head`, tree)).toBe(true)
    expect(subtreeIdle(`gone`, `exp/head`, tree)).toBe(true)
  })
})

describe(`subtreeWorking`, () => {
  const s = (id: string, parentId: string | null, status = `idle`, busy = false) => ({ id, parentId, status, busy, branch: null, baseBranch: null })
  it(`#FEED-348: names what a session wait waits on, opener first, never the rest of the chat`, () => {
    const tree = [
      s(`root`, null, `running`, true),
      s(`opener`, `root`),
      s(`kid`, `opener`, `running`, true),
      s(`grandkid`, `kid`, `queued`),
      s(`done`, `opener`, `ended`, true),
      s(`sibling`, `root`, `running`, true),
    ]
    expect(subtreeWorking(`opener`, `exp/head`, tree).map((x) => x.id)).toEqual([`kid`, `grandkid`])
    expect(subtreeWorking(`root`, `exp/head`, tree).map((x) => x.id)).toEqual([`root`, `sibling`, `kid`, `grandkid`])
    expect(subtreeWorking(null, `exp/head`, tree)).toEqual([])
    expect(subtreeWorking(`gone`, `exp/head`, tree)).toEqual([])
  })
  it(`#FEED-348 option C: a busy child cut from another branch never holds the PR; one cut from its head does`, () => {
    const at = (id: string, parentId: string | null, busy: boolean, branch: string, baseBranch: string | null) => ({
      id,
      parentId,
      status: busy ? `running` : `idle`,
      busy,
      branch,
      baseBranch,
    })
    const tree = [
      at(`root`, null, false, `exp/a`, `master`),
      at(`android`, `root`, true, `exp/EXP-2382-android`, `master`),
      at(`part`, `root`, true, `exp/part`, `exp/a`),
      at(`legacy`, `root`, true, `exp/legacy`, null),
    ]
    expect(subtreeWorking(`root`, `exp/a`, tree).map((x) => x.id)).toEqual([`part`, `legacy`])
    expect(subtreeWorking(`root`, `exp/b`, tree).map((x) => x.id)).toEqual([`legacy`])
    expect(subtreeIdle(`root`, `exp/b`, tree.slice(0, 2))).toBe(true)
    // #FEED-400: `part` opened its own PR into master: it no longer holds exp/a.
    expect(subtreeWorking(`root`, `exp/a`, tree, [], { "exp/part": `master` }).map((x) => x.id)).toEqual([`legacy`])
    expect(subtreeWorking(`root`, `exp/a`, tree, [], { "exp/part": `exp/a` }).map((x) => x.id)).toEqual([`part`, `legacy`])
    expect(subtreeIdle(`root`, `exp/a`, tree.slice(0, 3), [], { "exp/part": `master` })).toBe(true)
  })
})

describe(`queuePositions`, () => {
  it(`shares one place across a stack`, () => {
    expect([...queuePositions([[`a`, `b`], [`c`]])]).toEqual([
      [`a`, 1],
      [`b`, 1],
      [`c`, 2],
    ])
  })
})

describe(`passClock: a rerun of a repository pass is later than the tick that started it`, () => {
  const tick = new Date(`2026-12-15T14:54:00Z`)
  const started = Date.parse(`2026-12-15T14:54:00.200Z`)
  const backoffUntil = tick.getTime() + 10 * 60_000
  it(`the first pass runs at the caller's clock`, () => {
    expect(passClock(tick, started, started)).toEqual(tick)
  })
  it(`edges that keep the loop going 31 minutes move its clock past a 10-minute backoff`, () => {
    const rerun = passClock(tick, started, started + 31 * 60_000)
    expect(rerun.getTime()).toBe(tick.getTime() + 31 * 60_000)
    expect(rerun.getTime()).toBeGreaterThan(backoffUntil)
  })
  it(`without a caller's clock every pass reads the wall clock`, () => {
    expect(passClock(undefined, started, started + 5_000)).toEqual(new Date(started + 5_000))
  })
})

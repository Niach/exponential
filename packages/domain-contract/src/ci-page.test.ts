import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/ci-page.json" with { type: "json" }
import {
  ciBadge,
  ciRuns,
  ciRunsBranchOptions,
  ciRunsRepoOptions,
  ciRunningJobs,
  type CiRunsFilter,
  ciDayTitle,
  ciNeedsYou,
  ciQueue,
  ciRepoOptions,
  ciRunGroups,
  ciRunContext,
  ciRunKind,
  ciRunningNow,
  ciRunnerChip,
  ciRunnerRows,
  ciTabCounts,
  ciTrainEta,
  ciTypicalTrainMs,
  type CiPageInput,
  type CiPageRun,
  ciFlakeRows,
  type CiRunFilter,
  type CiRunKind,
} from "./ci-page"

// #EXP-2172 / #EXP-2214: the TS reference replays fixtures/ci-page.json.
const scenario = fixture.scenario as unknown as CiPageInput

describe(`ci-page fixture`, () => {
  it.each(fixture.runGroupsCases)(`runGroups: $name`, (c) => {
    expect(ciRunGroups(scenario, c.filter as CiRunFilter, c.kinds as CiRunKind[] | null)).toEqual(c.expected as never)
  })
  it.each(fixture.runningCases)(`running now: $name`, (c) => {
    expect(ciRunningNow(scenario, c.repositoryId)).toEqual(c.expected as never)
  })
  it.each(fixture.needsCases)(`needs you: $name`, (c) => {
    expect(ciNeedsYou(c.input as never)).toEqual(c.expected as never)
  })
  it.each(fixture.flakeCases)(`flaky checks: $name`, (c) => {
    expect(ciFlakeRows({ ...scenario, flakes: c.flakes }, c.repositoryId)).toEqual(c.expected as never)
  })
  it.each(fixture.queueCases)(`merge queue: $name`, (c) => {
    expect(ciQueue({ ...scenario, ...((c.input ?? {}) as Partial<CiPageInput>) })).toEqual(c.expected as never)
  })
  it.each(fixture.kindCases)(`kind: $name`, (c) => {
    expect(ciRunKind(c.run as unknown as CiPageRun, c.repos)).toBe(c.expected as never)
  })
  it.each(fixture.runContextCases)(`run context: $run`, (c) => {
    expect(ciRunContext(scenario.runs.find((r) => r.id === c.run)!, scenario)).toEqual(c.expected as never)
  })
  it(`typical train`, () => {
    for (const [repo, ms] of Object.entries(fixture.typicalTrainMs)) expect(ciTypicalTrainMs(scenario, repo)).toBe(ms)
  })
  it.each(fixture.etaCases)(`eta: $typicalMs / $elapsedMs`, (c) => {
    expect(ciTrainEta(c.typicalMs, c.elapsedMs)).toEqual(c.expected as never)
  })
  it.each(fixture.dayTitleCases)(`dayTitle: $day`, (c) => {
    expect(ciDayTitle(c.day, c.now, c.utcOffsetMinutes)).toBe(c.expected)
  })
  it(`runnerChip`, () => expect(ciRunnerChip(scenario)).toEqual(fixture.runnerChip))
  it(`repoOptions`, () => expect(ciRepoOptions(scenario)).toEqual(fixture.repoOptions))
  it(`tabCounts`, () => expect(ciTabCounts(scenario)).toEqual(fixture.tabCounts))
  it(`runners`, () => expect(ciRunnerRows(scenario)).toEqual(fixture.runners))
  it.each(fixture.badgeCases)(`badge: $name`, (c) => {
    expect(ciBadge(c.input as never)).toEqual(c.expected as never)
  })

  // #EXP-2665: THE runs list, its pickers and the running-jobs badge.
  it.each(fixture.runsCases)(`runs: $name`, (c) => {
    expect(ciRuns(((c as { input?: unknown }).input ?? scenario) as CiPageInput, c.filter as CiRunsFilter)).toEqual(c.expected as never)
  })
  it.each(fixture.branchCases)(`branches: $name`, (c) => {
    const input = ((c as { input?: unknown }).input ?? scenario) as CiPageInput
    expect(ciRunsBranchOptions(input, c.repositoryId)).toEqual(c.expected)
    expect(ciRunsRepoOptions(input)).toEqual(c.repoOptions)
  })
  it.each(fixture.runningJobsCases)(`running jobs badge: $name`, (c) => {
    expect(ciRunningJobs(c.input as never)).toEqual(c.expected as never)
  })
})

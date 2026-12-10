import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/ci-page.json" with { type: "json" }
import { ciRuns, ciRunsBranchOptions, ciRunsRepoOptions, ciRunningJobs, ciRunContext, ciRunKind, type CiPageInput, type CiPageRun, type CiRunsFilter } from "./ci-page"

// #EXP-2172 / #EXP-2665: the TS reference replays fixtures/ci-page.json.
const scenario = fixture.scenario as unknown as CiPageInput

describe(`ci-page fixture`, () => {
  it.each(fixture.kindCases)(`kind: $name`, (c) => {
    expect(ciRunKind(c.run as unknown as CiPageRun, c.repos)).toBe(c.expected as never)
  })
  it.each(fixture.runContextCases)(`run context: $run`, (c) => {
    expect(ciRunContext(scenario.runs.find((r) => r.id === c.run)!, scenario)).toEqual(c.expected as never)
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

import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/pr-checks.json" with { type: "json" }
import {
  aggregateChecksState,
  checkStatusFromGithub,
  checksBrief,
  headChecksState,
  checksList,
  checksSummary,
  formatCheckDuration,
  checksQueuedText,
  ciHeldReason,
  ciHeldText,
  prHeld,
  type CiHeld,
  checksWakeState,
  gatedChecksState,
  requiredChecksState,
  checksWakeText,
  type PrChecksState,
  type PrChecksUnknown,
} from "./pr-checks"

// EXP-1610: the TS reference replays fixtures/pr-checks.json.
describe(`pr-checks fixture`, () => {
  it.each(fixture.aggregate)(`aggregate: $name`, ({ checks, expected }) => {
    expect(aggregateChecksState(checks)).toBe(expected as PrChecksState)
  })
  it(`gated state: an informational leg never holds a PR (#EXP-1711)`, () => {
    const c = (name: string, status: string, conclusion: string | null, required: boolean) => ({ name, status, conclusion, required })
    expect(gatedChecksState([c(`gate`, `completed`, `success`, true), c(`ios-core`, `queued`, null, false)])).toBe(`success`)
    expect(gatedChecksState([c(`gate`, `in_progress`, null, true), c(`lint`, `completed`, `success`, false)])).toBe(`pending`)
    expect(gatedChecksState([c(`gate`, `completed`, `success`, true), c(`ios-core`, `completed`, `failure`, false)])).toBe(`success`)
    expect(gatedChecksState([c(`lint`, `queued`, null, false)])).toBe(`pending`)
    expect(gatedChecksState([])).toBe(`none`)
    // #FEED-221: the names decide, whatever the flags say.
    expect(requiredChecksState([c(`gate`, `completed`, `success`, false), c(`ios-core`, `queued`, null, false)], [`gate`])).toBe(`success`)
    expect(requiredChecksState([c(`ios-core`, `queued`, null, false)], [`gate`])).toBe(`pending`)
    expect(requiredChecksState([c(`gate`, `completed`, `failure`, false)], [`gate`])).toBe(`failure`)
    expect(requiredChecksState([c(`lint`, `queued`, null, false)], [])).toBe(`pending`)
  })
  it.each(fixture.wake)(`wake: $name`, ({ checks, required, expected }) => {
    expect(checksWakeState(checks, required)?.state ?? null).toBe(expected as never)
  })
  it.each(fixture.githubStatus)(`github status $github`, ({ github, expected }) => {
    expect(checkStatusFromGithub(github)).toBe(expected as never)
  })
  it.each(fixture.wakeText)(`wake text $state`, ({ number, state, failing, expected }) => {
    expect(checksWakeText(number, state as `success` | `failure`, failing)).toBe(expected)
  })
  it.each(fixture.queuedText)(`queued text`, (c) => {
    expect(checksQueuedText(c.number, c.names, (`held` in c ? c.held : null) as CiHeld | null, `busy` in c ? c.busy : null)).toBe(c.expected)
  })
  it.each(fixture.brief)(`brief`, (c) => {
    const required = `required` in c ? (c.required as string[]) : []
    expect(checksBrief(c.state as PrChecksState, c.checks, (`unknown` in c ? c.unknown : undefined) as PrChecksUnknown | undefined, required)).toEqual(c.expected)
  })
  // #FEED-392: the stored state never reads success while a required name has no row.
  it(`headChecksState: a missing required name is pending, red still wins`, () => {
    const green = { name: `a`, status: `completed`, conclusion: `success` }
    const red = { name: `b`, status: `completed`, conclusion: `failure` }
    expect(headChecksState([green], [`a`, `c`])).toBe(`pending`)
    expect(headChecksState([green, red], [`a`, `c`])).toBe(`failure`)
    expect(headChecksState([green], [`a`])).toBe(`success`)
    expect(headChecksState([green])).toBe(`success`)
    expect(headChecksState([], [`a`])).toBe(`none`)
  })
})

// #EXP-1611: the UI half.
describe(`pr-checks UI fixture`, () => {
  it.each(fixture.formatDuration)(`duration $ms`, ({ ms, expected }) => {
    expect(formatCheckDuration(ms)).toBe(expected)
  })
  it.each(fixture.checksList)(`list: $name`, ({ now, checks, expected }) => {
    expect(checksList(checks, now)).toEqual(expected as never)
  })
  it.each(fixture.checksSummary)(`summary: $name`, ({ checks, expected }) => {
    expect(checksSummary(checks)).toEqual(expected as never)
  })
  it(`the specimen = the first list case`, () => {
    expect(fixture.checksList[0]?.checks).toEqual(fixture.specimen.checks)
  })
})

describe(`#EXP-2512 held`, () => {
  it.each(fixture.ciHeldReason)(`reason: $name`, ({ ok, message, expected }) => {
    expect(ciHeldReason(ok, message)).toBe(expected as never)
  })
  it.each(fixture.ciHeldText)(`text: $expected`, ({ held, expected }) => {
    expect(ciHeldText(held as CiHeld)).toBe(expected)
  })
  it.each(fixture.prHeld)(`pr: $name`, ({ input, runs, jobs, expected }) => {
    expect(prHeld(input, runs, jobs)).toEqual(expected as never)
  })
})

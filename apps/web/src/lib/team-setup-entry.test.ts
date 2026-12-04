import { describe, expect, it } from "vitest"
import { onboardingStart, parseOnboardingSearch, type ResumeSignals } from "./team-setup-entry"

const none: ResumeSignals = { ownsTeam: false, hasBoard: false, hasPeople: false, sharedDevice: false, ownsDevice: false }
const team = { slug: `acme` }

// #EXP-2277 (team-setup.json `entryCases` + `resumeCases` on the route).
describe(`onboardingStart`, () => {
  it(`runs a New team from ?entry=new, whatever else holds`, () => {
    const search = parseOnboardingSearch({ entry: `new`, from: `t-src` })
    expect(search).toEqual({ step: undefined, entry: `new`, from: `t-src` })
    expect(onboardingStart({ search, pendingInvite: `tok`, onboarded: true, team, signals: null })).toEqual({
      kind: `wizard`,
      entry: `newTeam`,
      step: `team`,
    })
  })

  it(`sends a pending invite to the invite page`, () => {
    expect(onboardingStart({ search: {}, pendingInvite: `tok`, onboarded: false, team: null, signals: null })).toEqual({
      kind: `invite`,
      token: `tok`,
    })
  })

  it(`opens the welcome without a team, flag or not`, () => {
    for (const onboarded of [false, true]) {
      expect(onboardingStart({ search: {}, pendingInvite: null, onboarded, team: null, signals: null })).toEqual({
        kind: `wizard`,
        entry: `first`,
        step: `welcome`,
      })
    }
  })

  it(`opens the team once onboarded`, () => {
    expect(onboardingStart({ search: {}, pendingInvite: null, onboarded: true, team, signals: none })).toEqual({
      kind: `team`,
      slug: `acme`,
    })
  })

  it(`resumes an owner's first run at the first open step`, () => {
    const owner = { ...none, ownsTeam: true }
    expect(onboardingStart({ search: {}, pendingInvite: null, onboarded: false, team, signals: owner })).toMatchObject({
      entry: `first`,
      step: `board`,
    })
    // An own device counts on the first run.
    expect(
      onboardingStart({
        search: {},
        pendingInvite: null,
        onboarded: false,
        team,
        signals: { ...owner, hasBoard: true, hasPeople: true, ownsDevice: true },
      })
    ).toMatchObject({ entry: `first`, step: `done` })
  })

  it(`resumes a claimed email invite as a join at devices`, () => {
    expect(onboardingStart({ search: {}, pendingInvite: null, onboarded: false, team, signals: none })).toMatchObject({
      entry: `join`,
      step: `devices`,
    })
    expect(
      onboardingStart({ search: {}, pendingInvite: null, onboarded: false, team, signals: { ...none, ownsDevice: true } })
    ).toMatchObject({ entry: `join`, step: `devices` })
  })

  it(`keeps the capture hook: ?step=invite = the people step`, () => {
    const search = parseOnboardingSearch({ step: `invite` })
    expect(
      onboardingStart({ search, pendingInvite: null, onboarded: false, team, signals: { ...none, ownsTeam: true } })
    ).toMatchObject({ entry: `first`, step: `people` })
    expect(
      onboardingStart({
        search: parseOnboardingSearch({ step: `devices` }),
        pendingInvite: null,
        onboarded: false,
        team,
        signals: { ...none, ownsTeam: true },
      })
    ).toMatchObject({ entry: `first`, step: `devices` })
  })
})

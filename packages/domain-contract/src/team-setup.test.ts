import teamSetupFixture from "../fixtures/team-setup.json" with { type: "json" }
import { describe, expect, it } from "bun:test"
import {
  deviceRows,
  doneRows,
  offersCopyFrom,
  parseInviteEmails,
  peopleNav,
  primaryLabel,
  resumeStep,
  setupEntry,
  setupSteps,
  slugPreview,
  stepperSteps,
  TEAM_SETUP,
  type SetupDevice,
  type SetupEntry,
  type SetupResult,
  type SetupStep,
} from "./team-setup"

describe(`team-setup.json`, () => {
  for (const c of teamSetupFixture.entryCases) it(`entry: ${c.name}`, () => expect(setupEntry(c.signals)).toBe(c.expected as never))
  for (const c of teamSetupFixture.resumeCases)
    it(`resume: ${c.name}`, () => expect(resumeStep(c.entry as SetupEntry, c.signals)).toBe(c.expected as SetupStep))
  for (const c of teamSetupFixture.slugCases) it(`slug: ${c.name}`, () => expect(slugPreview(c.input)).toBe(c.expected))
  for (const c of teamSetupFixture.copyFromCases) it(`copyFrom: ${c.name}`, () => expect(offersCopyFrom(c)).toBe(c.expected))
  for (const c of teamSetupFixture.emailCases) it(`emails: ${c.name}`, () => expect(parseInviteEmails(c.input, c.existing)).toEqual(c.expected))
  for (const c of teamSetupFixture.labelCases)
    it(`label: ${c.name}`, () => expect(primaryLabel(c.step as SetupStep, c.count)).toBe(c.expected))
  for (const c of teamSetupFixture.peopleNavCases)
    it(`people nav: ${c.name}`, () => expect(peopleNav(c.count, c.linkCopied)).toEqual(c.expected))
  for (const c of teamSetupFixture.deviceCases)
    it(`devices: ${c.name}`, () =>
      expect(
        deviceRows({
          teamId: c.teamId,
          sourceTeamId: c.sourceTeamId,
          devices: c.devices as SetupDevice[],
          ticked: (c as { ticked?: string[] }).ticked ?? null,
        })
      ).toEqual(c.expected as never))
  for (const c of teamSetupFixture.doneCases)
    it(`done: ${c.name}`, () => expect(doneRows(c.entry as SetupEntry, c.result as SetupResult)).toEqual(c.expected))

  it(`every stepper step is a flow step, welcome and done never in it`, () => {
    for (const entry of [`first`, `newTeam`, `join`] as const) {
      for (const step of stepperSteps(entry)) expect(setupSteps(entry)).toContain(step)
      expect(stepperSteps(entry)).not.toContain(`welcome`)
      expect(stepperSteps(entry)).not.toContain(`done`)
    }
  })
})

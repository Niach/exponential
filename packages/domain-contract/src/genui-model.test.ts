import { expect, test } from "bun:test"

import contract from "../contract.json" with { type: "json" }
import fixture from "../fixtures/genui-model.json" with { type: "json" }
import {
  claudeSignedIn,
  clampGenuiSettings,
  effectiveGenuiModel,
  genuiModelView,
  genuiUnavailableMessage,
  GENUI_HOSTED,
  type GenuiAvailability,
  type GenuiFailure,
  type GenuiModelContext,
  type GenuiSettings,
} from "./genui-model"

for (const c of fixture.cases) {
  test(`view: ${c.name}`, () => {
    expect(genuiModelView(c.ctx as GenuiModelContext)).toEqual(c.expect as ReturnType<typeof genuiModelView>)
  })
}
for (const c of fixture.effectiveCases) {
  test(`effective: ${c.name}`, () => {
    expect(effectiveGenuiModel(c.settings as GenuiSettings, c.availability as GenuiAvailability)).toEqual(
      c.expect as ReturnType<typeof effectiveGenuiModel>
    )
  })
}
for (const c of fixture.clampCases) {
  test(`clamp: ${c.name}`, () => {
    expect(clampGenuiSettings(c.input as GenuiSettings)).toEqual(c.expect as GenuiSettings)
  })
}
for (const c of fixture.signedInCases) {
  test(`signed in: ${c.name}`, () => {
    expect(claudeSignedIn(c.agentAccounts)).toBe(c.expect)
  })
}
for (const c of fixture.messageCases) {
  test(`message: ${c.name}`, () => {
    expect(genuiUnavailableMessage(c.parts as { model: string; reason: GenuiFailure; message?: string }[])).toBe(c.expect)
  })
}

test(`the hosted choices are THE model vocabulary's, the default among them`, () => {
  for (const h of GENUI_HOSTED) expect(contract.codingModel.values).toContain(h.value)
  expect(GENUI_HOSTED.map((h) => h.value)).toContain(fixture.fallbackDefault)
})

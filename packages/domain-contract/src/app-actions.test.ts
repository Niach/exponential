import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/app-actions.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import { APP_ACTIONS, actionConsent, actionFailure, actionGrantable, actionOwnerOnly, callSeals, canGrantActions, declaredActions, grantAllows, parseActionName, sealedAnswerArg, sealedCallArgs, sealedWrites } from "./app-actions"

describe(`app actions (VAPP-120)`, () => {
  test(`every function is sorted, prefixed and has a display row`, () => {
    expect([...APP_ACTIONS]).toEqual([...APP_ACTIONS].sort())
    const rows = new Set(contract.expToolDisplay.tools.map((r) => r.name))
    for (const name of APP_ACTIONS) {
      expect(name.startsWith(fixture.prefix)).toBe(true)
      const t = parseActionName(name)!
      expect(rows.has(`${t.tool.replace(/^exponential_/, ``)}${t.op ? `_${t.op}` : ``}`), name).toBe(true)
    }
  })
  test(`aliases (EXP-1657) are never offered and each names an offered action`, () => {
    for (const [old, name] of Object.entries(fixture.aliases)) {
      expect(APP_ACTIONS.includes(old), old).toBe(false)
      expect(APP_ACTIONS.includes(name), name).toBe(true)
      expect(parseActionName(old)).toEqual(parseActionName(name))
    }
  })
  test.each(fixture.parseCases)(`parseActionName $name`, (c) => {
    expect(parseActionName(c.name)).toEqual(c.expected as never)
  })
  test.each(fixture.grantCases)(`grantAllows %j`, (c) => {
    expect(grantAllows(c.granted, c.name, (c as { args?: Record<string, unknown> }).args ?? {})).toBe(c.expected)
  })
  test.each(fixture.grantableCases)(`actionGrantable $name`, (c) => {
    expect(actionGrantable(c.name)).toBe(c.expected)
  })
  test.each(fixture.ownerOnlyCases)(`actionOwnerOnly $name`, (c) => {
    expect(actionOwnerOnly(c.name)).toBe(c.expected)
  })
  test.each(fixture.canGrantCases)(`canGrantActions $role`, (c) => {
    expect(canGrantActions(c.role)).toBe(c.expected)
  })
  test.each(fixture.declaredCases)(`declaredActions %j`, (c) => {
    expect(declaredActions(c.functions)).toEqual(c.expected)
  })
  test.each(fixture.consentCases)(`actionConsent $name`, (c) => {
    expect(actionConsent(c.name, c.args)).toEqual(c.expected as never)
  })
  test.each(fixture.failureCases)(`actionFailure $name`, (c) => {
    expect(actionFailure(c.name, c.args as Record<string, unknown>, c.result)).toEqual(c.expected as never)
  })
})

describe(`sealed writes (#VAPP-342)`, () => {
  test.each(fixture.sealedWrites.sealsCases)(`callSeals $name $args`, (c) => {
    expect(callSeals(c.name, c.args as Record<string, unknown>)).toBe(c.expected)
  })
  test.each(fixture.sealedWrites.mergeCases)(`sealedCallArgs $id`, (c) => {
    expect(sealedCallArgs(c.args as Record<string, unknown>, c.sealed as Record<string, unknown>)).toEqual(c.expected as never)
  })
  test.each(fixture.sealedWrites.answerCases)(`sealedAnswerArg $id`, (c) => {
    expect(sealedAnswerArg(c.answer as Record<string, unknown>, c.messageId, c.sealedCard)).toEqual(c.expected as never)
  })
  test.each(fixture.sealedWrites.sealedWriteCases)(`sealedWrites $id`, (c) => {
    expect(sealedWrites(c.calls, c.ops)).toEqual(c.expected)
  })
})

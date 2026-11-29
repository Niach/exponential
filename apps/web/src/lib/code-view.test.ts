import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/code-view.json"
import { replayCodeCase, replayCommitsCase, replayRules } from "./code-view-replay"

// #EXP-2227: the web reference replays every case of code-view.json (the
// desktop, iOS and Android builders replay the same file).
const json = (value: unknown) => JSON.parse(JSON.stringify(value))

describe(`code-view fixture`, () => {
  it(`pure rules`, () => {
    const rules = json(replayRules())
    for (const key of Object.keys(rules)) expect(rules[key], key).toEqual((fixture as Record<string, unknown>)[key])
  })
  it.each(fixture.cases)(`$name`, (c) => {
    expect(json(replayCodeCase(c as never))).toEqual(c.screen)
  })
  it.each(fixture.commitsCases)(`$name`, (c) => {
    expect(json(replayCommitsCase(c as never))).toEqual(c.tree)
  })
})

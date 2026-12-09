import { describe, expect, it } from "vitest"
import viewFixture from "@exp/domain-contract/fixtures/ci-page-view.json"
import { replayCiPage, replayCiRuns } from "./ci-page-view-replay"

// #EXP-2172: the web reference replays every tree of ci-page-view.json (the
// desktop, iOS and Android builders replay the same file).
describe(`ci-page-view fixture`, () => {
  it.each([...viewFixture.cases, ...viewFixture.flakeCases])(`$name`, (c) => {
    expect(JSON.parse(JSON.stringify(replayCiPage(c as never)))).toEqual(c.tree)
  })
  // #EXP-2665: the runs list.
  it.each(viewFixture.runsCases)(`runs: $name`, (c) => {
    expect(JSON.parse(JSON.stringify(replayCiRuns(c as never)))).toEqual(c.tree)
  })
})

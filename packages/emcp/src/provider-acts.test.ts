// The fixture is the contract; every mirror replays it.
import { existsSync, readFileSync } from "node:fs"
import { describe, expect, test } from "bun:test"

import provider from "../../eengine/fixtures/express-provider.json" with { type: "json" }
import fixture from "../fixtures/provider-acts.json" with { type: "json" }
import { argumentsSha256, decideAct, destinationIdOk, shownArguments, type ActInput, type ActVerdict } from "./provider-acts"

describe(`decideAct`, () => {
  for (const entry of fixture.decideCases) {
    test(entry.name, () => expect(decideAct(entry.input as ActInput)).toEqual(entry.expected as ActVerdict))
  }

  test(`every reason the rule itself gives has a case`, () => {
    const used = new Set(fixture.decideCases.map((c) => (c.expected as { deny?: string }).deny).filter(Boolean))
    expect([...used].sort() as string[]).toEqual(Object.keys(fixture.reasons).sort())
  })
})

describe(`destinationIdOk`, () => {
  for (const entry of fixture.destinationIdCases) {
    test(JSON.stringify(entry.id).slice(0, 40), () => expect(destinationIdOk(entry.id)).toBe(entry.expected))
  }
})

describe(`arguments`, () => {
  for (const entry of fixture.argumentCases) {
    test(entry.name, () => {
      const args = entry.args as Record<string, unknown>
      expect(argumentsSha256(args)).toBe(entry.sha256)
      const e = entry as { shown?: unknown; refused?: string }
      expect(shownArguments(args, entry.order, entry.perCall) as unknown).toEqual(e.refused ? { refused: e.refused } : { shown: e.shown })
    })
  }
})

describe(`one list of classes`, () => {
  test(`a provider package declares exactly these`, () => {
    expect(provider.acts.classes).toEqual(fixture.classes)
    expect(provider.acts.destinationKinds).toEqual(fixture.destinationKinds)
  })

  // The secrets policy's lists (#359), compared with the pinned copy in
  // `secretsAct` always, and with the file itself once it is in the checkout:
  // a missing file is said out loud, never skipped.
  const same = (acts: typeof fixture.secretsAct) => {
    expect(fixture.classes).toEqual(acts.classes.all)
    expect(fixture.confirmPerCall).toEqual(acts.classes.confirmPerCall)
    expect([...fixture.perCallDestinations].sort()).toEqual([...acts.classes.confirmPerCallDestinations].sort())
    expect([...fixture.destinationKinds].sort()).toEqual([...acts.destinationKinds].sort())
    expect([fixture.maxArguments, fixture.maxArgumentShown, fixture.maxShownCharacters, fixture.destinationIdMax, fixture.maxItems]).toEqual([
      acts.limits.arguments,
      acts.limits.argumentShown,
      acts.limits.argumentsShown,
      acts.limits.destinationId,
      acts.limits.items,
    ])
  }
  test(`the pinned copy of the secrets policy's lists is the same (${fixture.secretsAct.commit.slice(0, 10)})`, () => same(fixture.secretsAct))
  const home = new URL(`../../ede/fixtures/secrets-act.json`, import.meta.url)
  test(`the secrets policy's file, when it is here`, () => {
    if (!existsSync(home)) {
      console.warn(`packages/ede/fixtures/secrets-act.json is not in this checkout: compared with the pinned copy only`)
      return
    }
    same(JSON.parse(readFileSync(home, `utf8`)))
  })
})

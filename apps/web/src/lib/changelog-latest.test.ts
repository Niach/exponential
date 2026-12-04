import { describe, expect, it } from "vitest"
import { CHANGELOG } from "./changelog"
import { LATEST_CHANGELOG } from "./changelog-latest"

describe(`LATEST_CHANGELOG (#EXP-2422)`, () => {
  it(`is the head entry of CHANGELOG, inlined by the build`, () => {
    expect(LATEST_CHANGELOG).toEqual(CHANGELOG[0])
  })
})

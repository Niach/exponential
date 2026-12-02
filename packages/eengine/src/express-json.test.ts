// #VAPP-317: an Int is an i64; the engine's JSON crosses the wasm boundary
// as text without rounding through a Double.
import { describe, expect, test } from "bun:test"

import { parseExact, stringifyExact } from "./express"

describe(`exact JSON`, () => {
  test(`an integer past 2^53 round-trips as a BigInt`, () => {
    const text = `{"end":9223372036854775807,"n":-9223372036854775808,"small":42,"dec":"12.50","f":1.5}`
    const v = parseExact(text)
    expect(v.end).toBe(9223372036854775807n)
    expect(v.n).toBe(-9223372036854775808n)
    expect(v.small).toBe(42)
    expect(v.f).toBe(1.5)
    expect(stringifyExact(v)).toBe(text)
  })
})

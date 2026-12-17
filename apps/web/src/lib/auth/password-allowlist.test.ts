import { describe, expect, it } from "vitest"
import {
  isPasswordSignInAllowed,
  normalizeListedEmail,
  parsePasswordAllowlist,
  passwordSignInFrom,
} from "./password-allowlist"

const LISTED = `review@exp.test`
const env = (extra: Record<string, string | undefined> = {}) => ({ AUTH_PASSWORD_ENABLED: `false`, AUTH_PASSWORD_ALLOWLIST: LISTED, ...extra })

describe(`passwordSignInFrom`, () => {
  it(`without the list it is exactly AUTH_PASSWORD_ENABLED`, () => {
    expect(passwordSignInFrom({})).toBe(`all`)
    expect(passwordSignInFrom({ AUTH_PASSWORD_ENABLED: `true` })).toBe(`all`)
    expect(passwordSignInFrom({ AUTH_PASSWORD_ENABLED: `false` })).toBe(`off`)
    expect(passwordSignInFrom({ AUTH_PASSWORD_ENABLED: `false`, AUTH_PASSWORD_ALLOWLIST: `` })).toBe(`off`)
    expect(passwordSignInFrom({ AUTH_PASSWORD_ENABLED: `false`, AUTH_PASSWORD_ALLOWLIST: ` , ` })).toBe(`off`)
    expect(passwordSignInFrom({ AUTH_PASSWORD_ENABLED: `false`, AUTH_PASSWORD_ALLOWLIST: `not-an-address` })).toBe(`off`)
  })

  it(`the list counts only where password sign-in is off`, () => {
    expect(passwordSignInFrom(env())).toBe(`allowlist`)
    expect(passwordSignInFrom(env({ AUTH_PASSWORD_ENABLED: undefined }))).toBe(`all`)
  })
})

describe(`parsePasswordAllowlist`, () => {
  it(`splits on commas and whitespace, trims, lower-cases ASCII`, () => {
    expect([...parsePasswordAllowlist(` Review@Exp.TEST, b@x.test\nc@y.test `)]).toEqual([`review@exp.test`, `b@x.test`, `c@y.test`])
  })

  it(`drops entries that are no address`, () => {
    expect([...parsePasswordAllowlist(`@x.test a@ a@b@c plain ok@x.test`)]).toEqual([`ok@x.test`])
  })

  it(`drops entries with any non-ASCII character (fails closed)`, () => {
    expect([...parsePasswordAllowlist(`\u00C9mile@x.test r\u0435view@x.test \u212Aai@x.test ok@x.test`)]).toEqual([`ok@x.test`])
    expect(passwordSignInFrom({ AUTH_PASSWORD_ENABLED: `false`, AUTH_PASSWORD_ALLOWLIST: `\u00C9mile@x.test` })).toBe(`off`)
  })
})

describe(`isPasswordSignInAllowed`, () => {
  it(`takes a listed address, also with other case and spaces`, () => {
    for (const email of [LISTED, `REVIEW@exp.test`, `  review@EXP.test `]) expect(isPasswordSignInAllowed({ email, password: `x` }, env())).toBe(true)
  })

  it(`refuses everything else: plus and dot variants, look-alikes, other addresses, no address`, () => {
    for (const email of [
      `review+x@exp.test`,
      `re.view@exp.test`,
      `review@exp.test.`,
      `r\u0435view@exp.test`, // Cyrillic e
      `REVIEW@EXP.\u0130EST`, // dotted capital I
      `other@exp.test`,
      ``,
    ]) {
      expect(isPasswordSignInAllowed({ email, password: `x` }, env())).toBe(false)
    }
    expect(isPasswordSignInAllowed({ password: `x` }, env())).toBe(false)
    expect(isPasswordSignInAllowed({ email: [LISTED] }, env())).toBe(false)
    expect(isPasswordSignInAllowed(null, env())).toBe(false)
  })

  it(`never refuses outside allowlist mode (off stays Better Auth's own answer)`, () => {
    expect(isPasswordSignInAllowed({ email: `anyone@x.test` }, {})).toBe(true)
    expect(isPasswordSignInAllowed({ email: `anyone@x.test` }, { AUTH_PASSWORD_ENABLED: `false` })).toBe(true)
  })

  it(`does no Unicode case mapping`, () => {
    // The Kelvin sign: toLowerCase() folds it into k, so a mapping compare
    // would take it for kai@exp.test.
    const kelvin = `\u212Aai@exp.test`
    expect(kelvin.toLowerCase()).toBe(`kai@exp.test`)
    expect(normalizeListedEmail(kelvin)).toBe(kelvin)
    expect(isPasswordSignInAllowed({ email: kelvin }, env({ AUTH_PASSWORD_ALLOWLIST: `kai@exp.test` }))).toBe(false)
    expect(isPasswordSignInAllowed({ email: `KAI@exp.test` }, env({ AUTH_PASSWORD_ALLOWLIST: `kai@exp.test` }))).toBe(true)
  })
})

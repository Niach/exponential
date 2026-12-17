import { describe, expect, it } from "vitest"
import {
  accountNeedsSignIn,
  canSignOutAccountOn,
  removeAccountConfirmCopy,
  signOutConfirmCopy,
} from "./agent-account-remove"

const HEALTHY = { profileId: `a1b2c3d4`, signedIn: true, health: `ok` as const }

describe(`canSignOutAccountOn (EXP-1137)`, () => {
  it(`offers the sign-out for a working login only`, () => {
    expect(canSignOutAccountOn(HEALTHY)).toBe(true)
    expect(canSignOutAccountOn({ ...HEALTHY, health: `unknown` })).toBe(true)
    // #EXP-2815: an expired login offers "Sign in", never "Sign out".
    expect(
      canSignOutAccountOn({ ...HEALTHY, health: `needs_relogin` })
    ).toBe(false)
  })

  it(`reads an older device's signedIn + signed_out pair as signed out (#EXP-2815)`, () => {
    const contradicting = { ...HEALTHY, health: `signed_out` as const }
    expect(accountNeedsSignIn(contradicting)).toBe(true)
    expect(canSignOutAccountOn(contradicting)).toBe(false)
  })

  it(`has nothing to sign out of on a signed-out login`, () => {
    expect(canSignOutAccountOn({ ...HEALTHY, signedIn: false })).toBe(false)
  })
})

describe(`confirm copy (EXP-862, EXP-1137)`, () => {
  it(`names the login and the machine and promises the account survives`, () => {
    expect(removeAccountConfirmCopy(`work@example.com`, `Mac mini`, `codex`)).toBe(
      `Delete work@example.com on Mac mini? The login is removed from this device only; the account itself is untouched.`
    )
    // EXP-1794: a claude login's conversations stay in the device's store.
    expect(removeAccountConfirmCopy(`work@example.com`, `Mac mini`, `claude`)).toBe(
      `Delete work@example.com on Mac mini? The login is removed from this device only; its conversations stay on this device, and the account itself is untouched.`
    )
    expect(signOutConfirmCopy(`me@example.com`, `mint`)).toBe(
      `Sign me@example.com out on mint? The login stays listed so it can sign in again; the account itself is untouched.`
    )
  })

  it(`writes no em dashes (multi-client copy rule)`, () => {
    for (const copy of [
      removeAccountConfirmCopy(`Work`, `Laptop`, `claude`),
      removeAccountConfirmCopy(`Work`, `Laptop`, `codex`),
      signOutConfirmCopy(`Work`, `Laptop`),
    ]) {
      expect(copy.includes(`—`)).toBe(false)
    }
  })
})

import { afterEach, describe, expect, it, vi } from "vitest"
import { confirmsEmail, refusedLinkLine } from "@/lib/auth/oidc-email"
import { parseOidcProviders } from "@/lib/oidc-providers"

const entry = { id: `sso`, name: `SSO`, clientId: `c`, clientSecret: `hush`, discoveryUrl: `https://sso.test` }

describe(`an OIDC provider's word about an address`, () => {
  afterEach(() => vi.unstubAllEnvs())

  it(`counts only when it is yes`, () => {
    for (const email_verified of [true, `true`]) expect(confirmsEmail({ email_verified })).toBe(true)
    for (const email_verified of [false, `false`, undefined, null, 1, `yes`]) expect(confirmsEmail({ email_verified })).toBe(false)
  })

  it(`is taken for given only where the admin set it`, () => {
    const trust = (trustEmail?: unknown) => {
      vi.stubEnv(`OIDC_PROVIDERS`, JSON.stringify([{ ...entry, trustEmail }]))
      return parseOidcProviders()[0]!.trustEmail
    }
    expect([trust(), trust(false), trust(`false`), trust(true)]).toEqual([false, false, false, true])
    expect(refusedLinkLine(entry)).toContain(`"trustEmail": true in the "sso" entry of OIDC_PROVIDERS`)
    expect(refusedLinkLine(entry)).not.toContain(`hush`)
  })

  it(`has a setting with the single-provider variables too`, () => {
    vi.stubEnv(`OIDC_PROVIDERS`, ``)
    vi.stubEnv(`AUTH_OIDC_ENABLED`, `true`)
    vi.stubEnv(`OIDC_CLIENT_ID`, `c`)
    vi.stubEnv(`OIDC_CLIENT_SECRET`, `s`)
    vi.stubEnv(`OIDC_DISCOVERY_URL`, `https://sso.test`)
    expect(parseOidcProviders()[0]!.trustEmail).toBe(false)
    expect(refusedLinkLine(entry)).toContain(`OIDC_TRUST_EMAIL=true`)
    vi.stubEnv(`OIDC_TRUST_EMAIL`, `true`)
    expect(parseOidcProviders()[0]!.trustEmail).toBe(true)
  })
})

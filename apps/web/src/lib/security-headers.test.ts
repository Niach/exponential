import { describe, expect, it } from "vitest"
import { buildSecurityHeaders, fontAssetHeaders } from "./security-headers"

const csp = (env: Parameters<typeof buildSecurityHeaders>[0]) =>
  buildSecurityHeaders(env)[`Content-Security-Policy`].split(`; `)

describe(`buildSecurityHeaders`, () => {
  it(`keeps includeSubDomains on cloud only`, () => {
    expect(
      buildSecurityHeaders({ CLOUD_INSTANCE: `true` })[
        `Strict-Transport-Security`
      ]
    ).toBe(`max-age=63072000; includeSubDomains`)
    for (const CLOUD_INSTANCE of [undefined, ``, `false`, `1`]) {
      expect(
        buildSecurityHeaders({ CLOUD_INSTANCE })[`Strict-Transport-Security`]
      ).toBe(`max-age=63072000`)
    }
  })

  it(`allows any https image so OIDC and Gravatar avatars render`, () => {
    expect(csp({})).toContain(`img-src 'self' data: blob: https:`)
  })

  it(`plays media from this instance and from files opened in the browser, nothing else`, () => {
    expect(csp({}).filter((part) => part.startsWith(`media-src`))).toEqual([`media-src 'self' blob:`])
  })

  it(`lets the eNet node compile WebAssembly, not eval JS`, () => {
    expect(csp({})).toContain(`script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'`)
  })

  it(`adds ws: to connect-src only on a plain-http base`, () => {
    expect(csp({ BETTER_AUTH_URL: `http://192.168.1.20` })).toContain(
      `connect-src 'self' https: wss: ws:`
    )
    for (const BETTER_AUTH_URL of [
      `https://issues.example.com`,
      undefined,
      `not a url`,
    ]) {
      expect(csp({ BETTER_AUTH_URL })).toContain(
        `connect-src 'self' https: wss:`
      )
    }
  })

  it(`emits the full header set`, () => {
    expect(Object.keys(buildSecurityHeaders({})).sort()).toEqual([
      `Content-Security-Policy`,
      `Referrer-Policy`,
      `Strict-Transport-Security`,
      `X-Content-Type-Options`,
      `X-Frame-Options`,
    ])
  })
})

describe(`fontAssetHeaders (#EXP-1766)`, () => {
  it(`opens only the self-hosted woff2 files to any origin`, () => {
    expect(fontAssetHeaders(`/fonts/JetBrainsMono-Regular.woff2`)).toEqual({ "Access-Control-Allow-Origin": `*` })
    for (const path of [`/fonts/JetBrainsMono-OFL.txt`, `/fonts/sub/x.woff2`, `/api/fonts/x.woff2`, `/NOTICES.txt`, `/`]) {
      expect(fontAssetHeaders(path), path).toBeNull()
    }
  })
})

import { describe, expect, it } from "vitest"
import {
  LEGACY_PROTECTED_RESOURCE_PATH,
  legacyProtectedResourceResponse,
  MCP_PLAIN_HTTP_WARNING,
  mcpOAuthPlugin,
} from "./mcp-oauth-config"

const env = { BETTER_AUTH_URL: `https://exp.test` } as NodeJS.ProcessEnv

describe(`the 1.6 protected-resource metadata URL`, () => {
  it(`answers what /api/mcp's 401 names, with the builtin resource`, async () => {
    const res = legacyProtectedResourceResponse(LEGACY_PROTECTED_RESOURCE_PATH, env)!
    expect(res.status).toBe(200)
    expect(res.headers.get(`access-control-allow-origin`)).toBe(`*`)
    expect(await res.json()).toEqual({
      resource: `https://exp.test/api/mcp`,
      authorization_servers: [`https://exp.test/api/auth`],
      scopes_supported: [`openid`, `profile`, `email`, `offline_access`],
      bearer_methods_supported: [`header`],
    })
  })

  it(`is that one path only`, () => {
    expect(legacyProtectedResourceResponse(`${LEGACY_PROTECTED_RESOURCE_PATH}/`, env)).not.toBeNull()
    expect(legacyProtectedResourceResponse(`/api/auth/get-session`, env)).toBeNull()
    expect(legacyProtectedResourceResponse(`/.well-known/oauth-protected-resource`, env)).toBeNull()
  })
})

// #EXP-2777: a trusted-LAN plain-http self-host must boot.
describe(`the MCP OAuth plugin per APP_URL`, () => {
  const boot = (url: string) => {
    const warnings: string[] = []
    const plugin = mcpOAuthPlugin({ BETTER_AUTH_URL: url } as NodeJS.ProcessEnv, (m) => warnings.push(m))
    return { plugin, warnings }
  }

  it(`builds on a plain-http LAN origin, with one warning`, () => {
    for (const url of [`http://10.0.2.2:36905`, `http://192.168.1.20`, `http://exp.lan:8080/`]) {
      const { plugin, warnings } = boot(url)
      expect(plugin.id).toBe(`oauth-provider`)
      expect(warnings).toEqual([MCP_PLAIN_HTTP_WARNING])
    }
  })

  it(`keeps mcp() on https, silently`, () => {
    const { plugin, warnings } = boot(`https://exp.test`)
    expect(plugin.id).toBe(`oauth-provider`)
    expect(warnings).toEqual([])
  })

  it(`keeps mcp() on loopback http, silently`, () => {
    for (const url of [`http://localhost:3000`, `http://127.0.0.1:5173`, `http://[::1]:3000`]) {
      expect(boot(url).warnings).toEqual([])
    }
    const warnings: string[] = []
    mcpOAuthPlugin({} as NodeJS.ProcessEnv, (m) => warnings.push(m))
    expect(warnings).toEqual([])
  })

  it(`serves the same resources on either path`, () => {
    const resources = (url: string) =>
      (boot(url).plugin.options as { resources?: unknown[] }).resources?.map((r) => (typeof r === `string` ? r : (r as { identifier: string }).identifier))
    expect(resources(`http://10.0.2.2:36905`)).toEqual([`http://10.0.2.2:36905/api/mcp/apps`, `http://10.0.2.2:36905/api/mcp/plugin`, `http://10.0.2.2:36905/api/mcp`])
    expect(resources(`https://exp.test`)).toEqual([`https://exp.test/api/mcp/apps`, `https://exp.test/api/mcp/plugin`, `https://exp.test/api/mcp`])
  })
})

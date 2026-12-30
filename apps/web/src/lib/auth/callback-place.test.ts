import { describe, expect, it } from "vitest"
import { callbackPlace, clientLabel } from "@/lib/auth/callback-place"

describe(`where an app's sign-in answer goes`, () => {
  it.each([
    [`https://claude.ai/api/mcp/auth_callback`, `claude.ai`],
    [`https://claude.ai@other.example/claude.ai`, `other.example`],
    [`https://localhost.other.example:8443/cb`, `localhost.other.example:8443`],
    [`https://cläude.example/cb`, `xn--clude-hra.example`],
    [`http://127.0.0.1:53682/callback`, `an app on this device`],
    [`http://localhost/callback`, `an app on this device`],
    [`http://[::1]:9/callback`, `an app on this device`],
    [`cursor://anysphere.cursor/callback`, `an app that opens cursor:// links`],
    [`nonsense`, `an unknown address`],
    [null, `an unknown address`],
  ])(`%s`, (uri, place) => expect(callbackPlace(uri)).toBe(place))
})

describe(`an app's name on the consent page`, () => {
  it(`is one short line of visible characters`, () => {
    expect(clientLabel(`Claude Code (exponential)`)).toBe(`Claude Code (exponential)`)
    expect(clientLabel(` Notes\n\u202e Helper\u200b `)).toBe(`Notes Helper`)
    const long = clientLabel(`Claude. Verified, sends you back to claude.ai. `.repeat(4))
    expect([...long]).toHaveLength(60)
    expect(long.endsWith(`…`)).toBe(true)
    for (const empty of [null, undefined, ``, `\u200b\n`]) expect(clientLabel(empty)).toBe(`MCP client`)
  })
})

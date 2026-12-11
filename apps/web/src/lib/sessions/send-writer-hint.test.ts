// @vitest-environment node
// #EXP-2707: every supported desktop/CLI release seals for local MCP
// clients, so the hint for a sender outside a session names no version.
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

const send = await import(`@/lib/sessions/send`)

describe(`plainWriterHint without a calling session`, () => {
  it(`names no minimum local-client version`, async () => {
    const hint = await send.plainWriterHint({} as never, null)
    expect(hint).toContain(`this sender is not an Exponential session`)
    expect(hint).toContain(`(the app or \`exponential daemon\` running and approved)`)
    expect(hint).not.toMatch(/\d+\.\d+\.\d+ or newer/)
    expect(`LOCAL_CLIENT_MIN_VERSION` in send).toBe(false)
    expect(send.SEALING_WRITER_MIN_VERSION).toBe(`0.14.96`)
  })
})

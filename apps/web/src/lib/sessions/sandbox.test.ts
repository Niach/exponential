import deviceSandboxFixture from "@exp/domain-contract/fixtures/device-sandbox.json" with { type: "json" }
import { describe, expect, it, vi } from "vitest"
import { DEVICE_SANDBOX_COPY, SANDBOX_DOCTOR_KEY } from "@exp/domain-contract/device-sandbox"

vi.mock(`@/db/connection`, () => ({ db: {} }))

const { assertSandboxComputerUse, hostSandbox, sandboxUnavailableMessage, startSandboxed } = await import(
  `@/lib/sessions/sandbox`
)

// #EXP-2231 (device-sandbox.json): the server's start decision replays the
// fixture's `startCases` and `availableCases`.
const doctor = (state: string | null) => (state ? { checkedAt: `now`, items: [{ key: SANDBOX_DOCTOR_KEY, group: `storage`, state }] } : null)

describe(`hostSandbox`, () => {
  it.each(deviceSandboxFixture.availableCases)(`$name`, (c) => {
    expect(hostSandbox({ sandbox: true, platform: c.platform, doctor: doctor(c.doctor), label: `box` }).available).toBe(c.expected)
  })
})

describe(`startSandboxed`, () => {
  it.each(deviceSandboxFixture.startCases)(`$name`, (c) => {
    const device = { ownerId: `owner`, sandbox: { on: c.sandbox, available: c.available, label: `box` } }
    const tree = c.treeIsOwner ? `owner` : `mate`
    if (c.expected === `refused`) {
      expect(() => startSandboxed(device, tree)).toThrow(sandboxUnavailableMessage(`box`))
    } else {
      expect(startSandboxed(device, tree)).toBe(c.expected === `sandboxed`)
    }
  })
  it(`the refusal is PRECONDITION_FAILED naming the device`, () => {
    try {
      startSandboxed({ ownerId: `owner`, sandbox: { on: true, available: false, label: `nas` } }, `mate`)
      expect.unreachable()
    } catch (e) {
      expect((e as { code: string }).code).toBe(`PRECONDITION_FAILED`)
      expect((e as Error).message).toBe(DEVICE_SANDBOX_COPY.unavailable.replace(`{device}`, `nas`))
    }
  })
  it(`a host without facts is full access`, () => {
    expect(startSandboxed({ ownerId: `owner` }, `mate`)).toBe(false)
  })
})

describe(`assertSandboxComputerUse`, () => {
  it(`refuses an explicit true over MCP for a sandboxed session only`, () => {
    expect(() => assertSandboxComputerUse({ sandboxed: true, pick: true, viaMcp: true })).toThrow(DEVICE_SANDBOX_COPY.computerUseOff)
    expect(() => assertSandboxComputerUse({ sandboxed: true, pick: true, viaMcp: false })).not.toThrow()
    expect(() => assertSandboxComputerUse({ sandboxed: true, pick: false, viaMcp: true })).not.toThrow()
    expect(() => assertSandboxComputerUse({ sandboxed: false, pick: true, viaMcp: true })).not.toThrow()
  })
})

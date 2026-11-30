import { describe, expect, it } from "bun:test"
import {
  afterShare,
  DEVICE_SANDBOX,
  hostAllowed,
  isSandboxed,
  mayToggleSandbox,
  sandboxAvailable,
  sandboxBadge,
  sandboxComputerUse,
  sandboxStart,
  type SandboxCaller,
  validHost,
} from "./device-sandbox"

describe(`device-sandbox.json`, () => {
  for (const c of DEVICE_SANDBOX.sandboxedCases) it(`sandboxed: ${c.name}`, () => expect(isSandboxed(c.sandbox, c.treeIsOwner)).toBe(c.expected))
  for (const c of DEVICE_SANDBOX.firstShareCases) it(`first share: ${c.name}`, () => expect(afterShare(c)).toEqual(c.expected))
  for (const c of DEVICE_SANDBOX.toggleCases)
    it(`toggle: ${c.name}`, () => expect(mayToggleSandbox(c.caller as SandboxCaller, c.sandbox)).toBe(c.expected))
  for (const c of DEVICE_SANDBOX.hostCases)
    it(`host: ${c.name}`, () => {
      const got = validHost(c.host)
      expect(got !== null).toBe(c.expected)
      if (c.expected) expect(got).toBe((c as { stored?: string }).stored ?? c.host)
    })
  for (const c of DEVICE_SANDBOX.addressCases)
    it(`address: ${c.name}`, () =>
      expect(hostAllowed(c.ip, c.port, c.hosts, c.resolved as Record<string, string[]>)).toBe(c.expected))
  for (const c of DEVICE_SANDBOX.availableCases) it(`available: ${c.name}`, () => expect(sandboxAvailable(c.platform, c.doctor)).toBe(c.expected))
  for (const c of DEVICE_SANDBOX.startCases) it(`start: ${c.name}`, () => expect(sandboxStart(c)).toBe(c.expected))
  for (const c of DEVICE_SANDBOX.computerUseCases)
    it(`computer use: ${c.name}`, () => expect(sandboxComputerUse(c.sandboxed, c.asked)).toBe(c.expected))
  for (const c of DEVICE_SANDBOX.badgeCases)
    it(`badge: ${c.name}`, () => {
      const got = sandboxBadge(c)
      expect(got?.badge ?? null).toBe(c.expected as never)
      expect(got?.tone ?? null).toBe(c.tone as never)
    })
})

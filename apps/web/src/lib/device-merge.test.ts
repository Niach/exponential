// @vitest-environment node
import { describe, expect, it } from "vitest"
import { asDesktop, hasDesktopApp } from "@exp/domain-contract/desktop-app"
import { assertMergeSigned, deviceMergeMessage } from "@/lib/device-merge"

const INPUT = {
  from: `app-1`,
  into: `service-1`,
  signedAt: `2026-12-22T04:00:00.000Z`,
  machine: { publicKey: `aa`.repeat(32) },
  install: { endpointId: `bb`.repeat(32) },
}

describe(`device merge proof (#EXP-2919)`, () => {
  // The same bytes as Rust `api::devices::tests::merge_message_is_the_servers`.
  it(`signs the account, the direction and both keys`, () => {
    expect(deviceMergeMessage(`user-1`, INPUT)).toBe(
      `exponential-device-merge:v1\nuser-1\napp-1\nservice-1\n${`aa`.repeat(32)}\n${`bb`.repeat(32)}\n2026-12-22T04:00:00.000Z`
    )
  })

  it(`refuses a proof that is no signature`, () => {
    const input = { ...INPUT, machine: { ...INPUT.machine, signature: `00` }, install: { ...INPUT.install, signature: `00` } }
    expect(() => assertMergeSigned(`user-1`, input, new Date(INPUT.signedAt))).toThrow(/same computer/)
  })

  it(`a service beside the desktop app counts as a desktop, a bare one does not`, () => {
    expect(hasDesktopApp({ kind: `desktop`, caps: [] })).toBe(true)
    expect(hasDesktopApp({ kind: `server`, caps: [`desktop-app`] })).toBe(true)
    expect(hasDesktopApp({ kind: `server`, caps: [`ci-runner`] })).toBe(false)
    expect(hasDesktopApp({ kind: `phone`, caps: [`desktop-app`] })).toBe(false)
    expect(asDesktop({ kind: `server`, caps: [`desktop-app`] }).kind).toBe(`desktop`)
    expect(asDesktop({ kind: `server`, caps: [] }).kind).toBe(`server`)
  })
})

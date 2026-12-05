import { describe, expect, it } from "bun:test"
import sendDeviceFixture from "../fixtures/send-device.json" with { type: "json" }
import { sendDeviceId } from "./send-device"

describe(`send-device.json`, () => {
  for (const c of sendDeviceFixture.cases) it(c.name, () => expect(sendDeviceId(c.given, c.rows, c.callers)).toBe(c.expected))
})

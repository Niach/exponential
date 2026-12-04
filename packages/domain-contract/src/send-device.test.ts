import { describe, expect, it } from "bun:test"
import { SEND_DEVICE, sendDeviceId } from "./send-device"

describe(`send-device.json`, () => {
  for (const c of SEND_DEVICE.cases) it(c.name, () => expect(sendDeviceId(c.given, c.rows, c.callers)).toBe(c.expected))
})

import { describe, expect, it, test } from "bun:test"

import fixture from "../fixtures/devices-list.json" with { type: "json" }
import { openDeviceAccount, deviceCardAccountIcons, deviceCardColumns, deviceLaneRows, deviceListRow, deviceSaturatedBadge, deviceSignedOutAlert, deviceSignedOutLine, type DeviceLaneEntry, type DeviceListInput } from "./devices-list"

describe(`deviceListRow`, () => {
  for (const testCase of fixture.cases) {
    test(testCase.name, () => {
      expect(deviceListRow(testCase.input as DeviceListInput)).toEqual(
        testCase.expect as ReturnType<typeof deviceListRow>
      )
    })
  }
})

describe(`deviceCardAccountIcons`, () => {
  for (const testCase of fixture.accountPanelCases) {
    it(`openDeviceAccount: ${testCase.name}`, () => {
      expect(openDeviceAccount(testCase.loginKeys, (testCase as { remembered?: string | null }).remembered)).toBe(testCase.expect)
    })
  }
  for (const testCase of fixture.accountIcons) {
    test(testCase.name, () => {
      expect(deviceCardAccountIcons(testCase.input.count, testCase.input.expanded)).toEqual(testCase.expect)
    })
  }
})

test(`deviceCardColumns: a portrait phone gets 1, landscape 2+`, () => {
  expect(deviceCardColumns(358)).toBe(1)
  expect(deviceCardColumns(1100)).toBe(3)
})

describe(`#EXP-2582 deviceSaturatedBadge`, () => {
  for (const testCase of fixture.saturated.cases) {
    test(testCase.name, () => {
      expect(deviceSaturatedBadge(testCase.input.online, testCase.input.doctorKeys)).toEqual(testCase.badge)
    })
  }
})

describe(`#EXP-2582 deviceLaneRows`, () => {
  for (const testCase of fixture.lanes.cases) {
    test(testCase.name, () => {
      expect(deviceLaneRows(testCase.input.lanes as DeviceLaneEntry[] | null, Date.parse(testCase.input.now))).toEqual(testCase.expect)
    })
  }
})

describe(`#EXP-2873 a device whose sign-in was ended`, () => {
  for (const testCase of fixture.signedOut.lineCases) {
    test(`line: ${testCase.name}`, () => {
      expect(deviceSignedOutLine(testCase.signedOut, testCase.mine)).toBe(testCase.expect)
    })
  }
  for (const testCase of fixture.signedOut.alertCases) {
    test(`alert: ${testCase.name}`, () => {
      expect(deviceSignedOutAlert(testCase.kind, testCase.origin ?? ``)).toEqual(testCase.expect)
    })
  }
})

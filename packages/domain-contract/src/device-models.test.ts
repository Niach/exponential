import { expect, test } from "bun:test"

import fixture from "../fixtures/device-models.json" with { type: "json" }
import { deviceModelsView, modelSize, type DeviceModels, type DeviceModelsContext } from "./device-models"

for (const testCase of fixture.cases) {
  test(testCase.name, () => {
    expect(deviceModelsView(testCase.models as DeviceModels | null, testCase.ctx as DeviceModelsContext)).toEqual(
      testCase.expect as ReturnType<typeof deviceModelsView>
    )
  })
}

test(`modelSize: MB below 1 GB, GB with one decimal, down for received`, () => {
  expect(modelSize(674342336)).toBe(`674 MB`)
  expect(modelSize(1299999999, true)).toBe(`1.2 GB`)
  expect(modelSize(1250000000)).toBe(`1.3 GB`)
})

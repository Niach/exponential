import { WIDGET_SLOTS } from "@exponential_app/eui/host"
import { expect, test } from "bun:test"
import fx from "../fixtures/widget-slots.json" with { type: "json" }

test("the slots are the packages' WIDGET_SLOTS", () => {
  expect(Object.fromEntries(fx.slots.map((s) => [s.id, s.sizes]))).toEqual(WIDGET_SLOTS as never)
})

import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/notification-actions.json" with { type: "json" }
import { appActionsPushData, askTextOptions, notificationActions, rowActions } from "./notification-actions"

describe(`notificationActions`, () => {
  for (const entry of fixture.actionCases) {
    test(entry.name, () =>
      expect(notificationActions(entry.input as Parameters<typeof notificationActions>[0])).toEqual(
        entry.expected as never
      )
    )
  }
})

describe(`askTextOptions`, () => {
  for (const entry of fixture.optionCases) {
    test(entry.name, () => expect(askTextOptions(entry.input)).toEqual(entry.expected))
  }
})

describe(`rowActions`, () => {
  for (const entry of fixture.rowActionCases) test(entry.name, () => expect(rowActions(entry.input)).toEqual(entry.expected as never))
})

test(`appActionsPushData draws what the row offers, never what runs`, () => {
  const data = appActionsPushData([{ title: `Done` }, { title: `Weight`, input: { placeholder: `kg` } }])
  expect(data).toEqual({ appActions: `[{"title":"Done"},{"title":"Weight","text":true,"placeholder":"kg"}]` })
  expect(appActionsPushData([])).toEqual({})
})

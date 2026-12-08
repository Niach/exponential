// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/ids.json" with { type: "json" }
import { idArgKind, idForm, idRefusal, shortIdRange, type IdKind } from "./ids"

describe(`idForm`, () => {
  for (const entry of fixture.cases) {
    test(`${entry.kind} ${JSON.stringify(entry.value)}`, () =>
      expect(idForm(entry.kind as IdKind, entry.value)).toBe(entry.expected as never))
  }
})

describe(`idArgKind`, () => {
  for (const entry of fixture.argCases) {
    test(`${entry.tool}.${entry.op} ${entry.arg}`, () =>
      expect(idArgKind(entry.tool, entry.op, entry.arg)).toBe(entry.expected as never))
  }
})

test(`shortIdRange pads the prefix to a UUID range`, () => {
  expect(shortIdRange(`D634C614`)).toEqual([
    `d634c614-0000-0000-0000-000000000000`,
    `d634c614-ffff-ffff-ffff-ffffffffffff`,
  ])
})

test(`idRefusal never says try again`, () => {
  expect(idRefusal(`session`, `sessionId`, `d634c614`, 0)).toBe(
    `sessionId: "d634c614" names no session in your teams. Pass its full id (a UUID); retrying the same value cannot help.`
  )
  expect(idRefusal(`pullRequest`, `pullRequestId`, `d634c614`, 2)).toBe(
    `pullRequestId: "d634c614" matches 2 pull requests in your teams. Pass the full id (a UUID).`
  )
})

// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/sessions-get.json" with { type: "json" }
import { sessionTreeView, type TreeInput, type TreeViewOptions } from "./sessions-get"

describe(`sessionTreeView`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () =>
      expect(sessionTreeView(entry.tree as unknown as TreeInput, entry.options as TreeViewOptions)).toEqual(entry.expected as never))
  }
})

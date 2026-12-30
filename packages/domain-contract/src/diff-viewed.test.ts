import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/diff/viewed.json" with { type: "json" }
import { allViewed, nextUnread, resolveViewed, resumeFile, viewedAction, viewedLabel } from "./diff-viewed"

describe(`viewed files (fixtures/diff/viewed.json)`, () => {
  for (const c of fixture.cases) {
    test(c.name, () => {
      const viewed = resolveViewed(c.files, c.overrides as Record<string, boolean>)
      expect({
        viewed,
        label: viewedLabel(viewed, c.complete),
        all: allViewed(viewed, c.complete),
        next: nextUnread(viewed, c.from),
        action: viewedAction(viewed, c.from),
        resume: resumeFile(viewed),
      }).toEqual(c.expected)
    })
  }
})

// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/pr-get.json" with { type: "json" }
import { jobIdFromUrl, logExcerpt, ownJobIdFromUrl } from "./pr-get"

describe(`jobIdFromUrl`, () => {
  for (const entry of fixture.jobUrlCases) {
    test(String(entry.url), () => expect(jobIdFromUrl(entry.url)).toBe(entry.expected))
  }
})

describe(`logExcerpt`, () => {
  for (const entry of fixture.excerptCases) {
    test(entry.name, () => expect(logExcerpt(entry.log, entry.options)).toBe(entry.expected))
  }
})

describe(`ownJobIdFromUrl`, () => {
  for (const entry of fixture.ownJobUrlCases) {
    test(String(entry.url), () => expect(ownJobIdFromUrl(entry.url)).toBe(entry.expected))
  }
})

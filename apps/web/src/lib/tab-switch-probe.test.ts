// #EXP-2241: what the tab-switch probe counts as a page with content.
import { describe, expect, it } from "vitest"
import { pageHasContent } from "./tab-switch-probe"

const main = (innerText: string, busy: boolean) => ({
  innerText,
  querySelector: (selector: string) => (busy && selector === `[aria-busy="true"]` ? ({} as Element) : null),
})

describe(`pageHasContent`, () => {
  it(`needs a page`, () => expect(pageHasContent(null)).toBe(false))
  it(`needs text`, () => expect(pageHasContent(main(`  \n`, false))).toBe(false))
  it(`waits for the placeholder to go`, () => expect(pageHasContent(main(`CI`, true))).toBe(false))
  it(`takes text without a placeholder`, () => expect(pageHasContent(main(`CI`, false))).toBe(true))
})

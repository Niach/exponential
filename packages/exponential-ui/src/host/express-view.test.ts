// #VAPP-324: a format 7 app's screens package (`hostView`'s view, marked
// `express: {actions}`): PascalCase kinds install, and a press names one of
// the engine's actions (its args are the engine's to check). Unmarked, the
// format 6 rules stand.
import { describe, expect, test } from "bun:test"
import { CORE_CATALOG_ID } from "../index"
import { expressActions, validatePackage } from "."

const view = (express?: { actions: string[] }) => ({
  formatVersion: 6,
  id: `tracker`,
  name: `Tracker`,
  version: `1.0.0`,
  catalogId: CORE_CATALOG_ID,
  records: { Entry: { schema: { type: `object`, properties: { hours: { type: `number` } } } } },
  sources: [`records:Entry`],
  templates: {
    main: {
      components: [
        { id: `root`, component: `Stack`, children: [`log`] },
        { id: `log`, component: `Button`, label: `Log`, on: { press: { functionCall: { "@call": `actions_log`, args: { hours: 1, note: `x` } } } } },
      ],
      bindings: [{ path: `/entries`, source: `records:Entry` }],
    },
  },
  ...(express ? { express } : {}),
})

describe(`a format 7 screens package`, () => {
  test(`marked: PascalCase kinds and the engine's actions install`, () => {
    expect(validatePackage(view({ actions: [`log`] }))).toEqual([])
    expect(expressActions(view({ actions: [`log`] }))).toEqual([`log`])
  })

  test(`marked: a press naming no engine action is refused`, () => {
    expect(validatePackage(view({ actions: [`edit`] })).map((i) => i.message)).toEqual([`action log names no package action`])
  })

  test(`unmarked: the format 6 rules stand`, () => {
    const messages = validatePackage(view()).map((i) => i.message)
    expect(messages).toContain(`a kind is lowercase letters, digits and underscores`)
    expect(messages).toContain(`action log names no package action`)
    expect(expressActions(view())).toBeNull()
  })
})

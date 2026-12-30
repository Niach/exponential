import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/inbox-route.json" with { type: "json" }
import { appPushData, inboxNeedsYou, inboxRowListed, inboxRowTarget, pushAppTarget, sessionTarget } from "./inbox-route"

describe(`inbox row target (EXP-1456)`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => {
      expect(inboxRowTarget(entry.row)).toEqual(entry.expected as never)
    })
  }
})

describe(`an app's push (#VAPP-356)`, () => {
  for (const entry of fixture.pushAppCases) {
    test(entry.name, () => {
      expect(pushAppTarget(entry.data as unknown as Record<string, string>)).toEqual(entry.expected as never)
    })
  }
  test(`the server's data reads back`, () => {
    const target = { appId: `a`, screen: `today`, params: { habit: `walk` } }
    expect(pushAppTarget(appPushData(target))).toEqual(target)
    expect(Object.keys(appPushData(target))).toEqual(Object.values(fixture.pushAppKeys))
    expect(pushAppTarget(appPushData({ appId: `a`, screen: null, params: {} }))).toEqual({ appId: `a`, screen: null, params: {} })
  })
})

describe(`session target (EXP-1456)`, () => {
  for (const entry of fixture.sessionCases) {
    test(entry.name, () => {
      expect(sessionTarget(entry.session, entry.viewerId)).toEqual(entry.expected as never)
    })
  }
})

describe(`inbox row listed (EXP-1987)`, () => {
  for (const entry of fixture.listCases) {
    test(entry.name, () => {
      expect(inboxRowListed(entry.row, entry.teamId, entry.teamIds)).toBe(entry.expected)
    })
  }
})

describe(`needs you first (#EXP-2974)`, () => {
  for (const entry of fixture.needsYouCases) {
    test(entry.name, () => {
      expect(inboxNeedsYou(entry.rows as never, entry.teamId)).toEqual(entry.expected as never)
    })
  }
})

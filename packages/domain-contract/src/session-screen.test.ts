import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/session-screen.json" with { type: "json" }
import { sessionDetailsRows, sessionScreen, sessionScreenKind, sessionScreenMenu, sessionScreenStatus, sessionScreenSubtitle, sessionScreenTone, sessionScreenWaiting, sessionScreenWall, type SessionScreenAsk, type SessionScreenWaiting } from "./session-screen"

describe(`session-screen.json`, () => {
  for (const c of fixture.cases) {
    test(c.name, () => {
      expect(sessionScreen(c.input)).toEqual(c.expected as ReturnType<typeof sessionScreen>)
    })
  }
  for (const c of fixture.menuCases) {
    test(`menu: ${c.name}`, () => {
      expect(sessionScreenMenu(c.input)).toEqual(c.expected as ReturnType<typeof sessionScreenMenu>)
    })
  }
  for (const c of fixture.detailsCases) {
    test(`details (#EXP-2295): ${c.name}`, () => {
      expect(sessionDetailsRows(c.input)).toEqual(c.expected as ReturnType<typeof sessionDetailsRows>)
    })
  }
  for (const c of fixture.kindCases) {
    test(`kind: ${c.name}`, () => {
      expect(sessionScreenKind(c.input)).toBe(c.expected as ReturnType<typeof sessionScreenKind>)
    })
  }
  for (const c of fixture.subtitleCases) {
    test(`subtitle: ${c.name}`, () => {
      expect(sessionScreenSubtitle(c.input)).toBe(c.expected)
    })
  }
  for (const c of fixture.statusCases) {
    test(`status: ${c.name}`, () => {
      expect(sessionScreenStatus(c.input, (c as { asks?: SessionScreenAsk[] }).asks)).toBe(c.expected)
    })
  }
  for (const c of fixture.waitingCases) {
    test(`waiting: ${c.name}`, () => {
      expect(sessionScreenWaiting(c.sessions, c.asks as SessionScreenAsk[])).toEqual(c.expected as SessionScreenWaiting | null)
    })
  }
  for (const c of fixture.wallStatusCases) {
    test(`wall (#FEED-263): ${c.name}`, () => {
      expect(sessionScreenWall(c.sessions as never)).toEqual(c.expected as never)
    })
  }
  for (const c of fixture.waitingStatusCases) {
    test(`status waiting (#NEW-49): ${c.name}`, () => {
      expect(sessionScreenStatus(c.input.sessions as never, [], c.input.waiting)).toBe(c.expected)
    })
  }
  test(`tone: editorHeader's tones by the word`, () => {
    const words = fixture.copy.status
    expect(sessionScreenTone(words.needsInput)).toBe(`attention`)
    expect(sessionScreenTone(words.working)).toBe(`active`)
    expect(sessionScreenTone(words.queued)).toBe(`active`)
    expect(sessionScreenTone(words.done)).toBe(`muted`)
    expect(sessionScreenTone(words.idle)).toBe(`muted`)
    expect(sessionScreenTone(words.idle, true)).toBe(`attention`)
  })
})

import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/session-title.json" with { type: "json" }
import { SESSION_TITLE_COPY, sessionTitle, sessionTitles, titleIndex } from "./session-title"

describe(`session title (EXP-1341)`, () => {
  test(`copy comes from the fixture`, () => {
    expect(SESSION_TITLE_COPY.titleMax).toBe(fixture.titleMax)
    expect(SESSION_TITLE_COPY.untitled).toBe(fixture.untitled)
  })
  for (const entry of fixture.cases) {
    test(entry.name, () => {
      const { session, links, issues, messages } = entry.input as never
      expect(sessionTitle(session, links, issues, messages)).toBe(entry.expected)
    })
  }
  // #PERF-26: the indexed read (lists) answers exactly like the per-session one.
  for (const entry of fixture.cases) {
    test(`indexed: ${entry.name}`, () => {
      const { session, links, issues, messages } = entry.input as never
      expect(titleIndex(links, issues, messages).title(session)).toBe(entry.expected)
    })
  }
  test(`indexed: every session of a mixed list matches its own title`, () => {
    type Input = { session: { id: string; rootId: string; title: string | null }; links: { sessionId: string; issueId: string; sortOrder: number }[]; issues: { id: string; identifier: string; title: string }[]; messages: { sessionId: string }[] }
    const cases = fixture.cases.map((entry) => entry.input as never as Input)
    const tag = (id: string, i: number) => `${id}-${i}`
    const sessions = cases.map(({ session }, i) => ({ ...session, id: tag(session.id, i) }))
    const links = cases.flatMap(({ links: l }, i) => l.map((link) => ({ ...link, sessionId: tag(link.sessionId, i) })))
    const issues = cases.flatMap(({ issues: list }) => list)
    const messages = cases.flatMap(({ messages: m }, i) => m.map((message) => ({ ...message, sessionId: tag(message.sessionId, i) }))) as never[]
    const titles = sessionTitles(sessions, links, issues, messages)
    sessions.forEach((session) => expect(titles.get(session.id)).toBe(sessionTitle(session, links, issues, messages)))
  })
})

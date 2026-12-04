// EXP-1341/NEW-1: THE display title of any session ×4 (never `Session N`).
// fixtures/session-title.json holds the rules + cases; mirrors: desktop
// `domain::session_title`, iOS ExpCore `SessionTitle.swift`, Android
// `domain/SessionTitle.kt`. The server's `deriveSessionTitle` calls this.

import fixture from "../fixtures-runtime/session-title.json" with { type: "json" }

export const SESSION_TITLE_COPY = {
  titles: fixture.titles,
  titleMax: fixture.titleMax,
  untitled: fixture.untitled,
}

export interface TitleSession {
  id: string
  rootId: string
  title: string | null
}

export interface TitleLink {
  /** NEW-1: the session that HOLDS the issue (the row sits on it). */
  sessionId: string
  issueId: string
  sortOrder: number
}

export interface TitleIssue {
  id: string
  identifier: string
  title: string
}

export interface TitleMessage {
  id: string
  /** NEW-8: the session its conversation belongs to, keyed through the
   *  `conversations` shape (`keyMessagesBySession`), never the row's own
   *  legacy `session_id`. */
  sessionId: string
  authorKind: string
  authorSessionId?: string | null
  body: string
  card: unknown
  createdAt: string
}

const ms = (iso: string): number => {
  const value = Date.parse(iso)
  return Number.isNaN(value) ? 0 : value
}

/** Cut to `max` characters, ending in `…`. */
function clip(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, Math.max(0, max - 1)).trimEnd()}…` : text
}

/** The composer's positional image markers (EXP-698), with the spaces and
 *  tabs around a run of them: one space in a title line. */
const IMAGE_MARKERS = /[ \t]*(?:\[Image #\d+\][ \t]*)+/g

/** One line as a title reads it: trimmed, `[Image #N]` markers removed. */
export function titleLine(line: string): string {
  return line.trim().replace(IMAGE_MARKERS, ` `).trim()
}

/** Whether a title line can name a session: non-blank, not an image embed. */
export function usableTitleLine(line: string): boolean {
  return line.length > 0 && !line.startsWith(`![`)
}

/** The first usable line of a body: non-blank once its image markers are
 *  gone, not an image embed. */
function firstLine(body: string): string | null {
  return body.split(`\n`).map(titleLine).find(usableTitleLine) ?? null
}

/** The session's OWN rows, in link order (root or child alike, NEW-1). */
export function sessionIssues<I extends TitleIssue>(
  session: Pick<TitleSession, `id`>,
  links: readonly TitleLink[],
  issues: readonly I[]
): I[] {
  const own = links.filter((link) => link.sessionId === session.id)
  if (own.length === 0) return []
  return linkedIssues(own, new Map(issues.map((issue) => [issue.id, issue])))
}

/** A session's own links (any order) → their issues, in link order. */
function linkedIssues<I extends TitleIssue>(own: readonly TitleLink[], byId: ReadonlyMap<string, I>): I[] {
  return [...own]
    .sort(
      (a, b) =>
        a.sortOrder - b.sortOrder || (a.issueId < b.issueId ? -1 : a.issueId > b.issueId ? 1 : 0)
    )
    .map((link) => byId.get(link.issueId))
    .filter((issue): issue is I => issue !== undefined)
}

/** The first prompt's usable line: a person's text or another session's input. */
export function firstPrompt(
  sessionId: string,
  messages: readonly TitleMessage[]
): string | null {
  const inputs = messages
    .filter(
      (m) =>
        m.sessionId === sessionId &&
        (m.card === null || m.card === undefined) &&
        (m.authorKind === `user` || (!!m.authorSessionId && m.authorSessionId !== sessionId))
    )
    .sort((a, b) => ms(a.createdAt) - ms(b.createdAt) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
  for (const message of inputs) {
    const line = firstLine(message.body)
    if (line) return line
  }
  return null
}

function issueLabel(issues: readonly TitleIssue[]): string {
  const { titles, titleMax } = SESSION_TITLE_COPY
  const first = issues[0]
  // Function replacers: a title holding `$&`, `$$`, `` $` `` or `$'` lands
  // LITERALLY, as the natives insert it (`String.replace` would expand it).
  const template = (issues.length > 1 ? titles.issues : titles.issue)
    .replace(`{identifier}`, () => first.identifier)
    .replace(`{more}`, () => String(issues.length - 1))
  const title = first.title.trim()
  const room = titleMax - template.replace(`{title}`, ``).length
  const clipped = clip(title, Math.max(1, room))
  return template.replace(`{title}`, () => clipped)
}

/** THE display title (fixture `session-title.json` rungs). */
export function sessionTitle(
  session: TitleSession,
  links: readonly TitleLink[],
  issues: readonly TitleIssue[],
  messages: readonly TitleMessage[]
): string {
  const named = session.title?.trim()
  if (named) return named
  const own = sessionIssues(session, links, issues)
  if (own.length > 0) return issueLabel(own)
  const prompt = firstPrompt(session.id, messages)
  return prompt ? clip(prompt, SESSION_TITLE_COPY.titleMax) : SESSION_TITLE_COPY.untitled
}

/** #PERF-26: `sessionTitle`'s inputs grouped by session once, so a list of
 *  N sessions reads its titles in O(links + issues + messages) instead of
 *  re-scanning every link and message per session (`sessionTitleIn`). */
export interface TitleIndex {
  title: (session: TitleSession) => string
}

export function titleIndex(
  links: readonly TitleLink[],
  issues: readonly TitleIssue[],
  messages: readonly TitleMessage[]
): TitleIndex {
  let linksBySession: Map<string, TitleLink[]> | null = null
  let messagesBySession: Map<string, TitleMessage[]> | null = null
  let issuesById: Map<string, TitleIssue> | null = null
  const group = <T extends { sessionId: string }>(rows: readonly T[]): Map<string, T[]> => {
    const out = new Map<string, T[]>()
    for (const row of rows) {
      const list = out.get(row.sessionId)
      if (list) list.push(row)
      else out.set(row.sessionId, [row])
    }
    return out
  }
  const NONE: never[] = []
  return {
    title: (session) => {
      const named = session.title?.trim()
      if (named) return named
      linksBySession ??= group(links)
      const mine = linksBySession.get(session.id)
      if (mine) {
        issuesById ??= new Map(issues.map((issue) => [issue.id, issue]))
        const own = linkedIssues(mine, issuesById)
        if (own.length > 0) return issueLabel(own)
      }
      messagesBySession ??= group(messages)
      const prompt = firstPrompt(session.id, messagesBySession.get(session.id) ?? NONE)
      return prompt ? clip(prompt, SESSION_TITLE_COPY.titleMax) : SESSION_TITLE_COPY.untitled
    },
  }
}

/** Every given session's title, keyed by id (the tree's card names). */
export function sessionTitles(
  sessions: readonly TitleSession[],
  links: readonly TitleLink[],
  issues: readonly TitleIssue[],
  messages: readonly TitleMessage[]
): Map<string, string> {
  const index = titleIndex(links, issues, messages)
  return new Map(sessions.map((s) => [s.id, index.title(s)]))
}

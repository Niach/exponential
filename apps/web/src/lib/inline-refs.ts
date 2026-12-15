/**
 * #EXP-2742: THE one tokenizer of inline references (`fixtures/inline-refs.json`,
 * whose `$comment` is the rule): `#IDENT`, `@email`, `~/…` and app URLs, and
 * the chip each one draws. Desktop `domain::inline_refs`, iOS ExpCore
 * `InlineRefs.swift` and Android `domain/InlineRefs.kt` replay the same cases.
 * Display only: nothing here ever serializes.
 */

import { pullLinkRepo, repoLinkRepo, type PullLinkRepo } from "@exp/domain-contract/repo-page"
import fixture from "@exp/domain-contract/fixtures-runtime/inline-refs.json"
import { currentIdentifier, type PrefixHolder } from "@exp/domain-contract/renames"
import { classifyAppLink, expandTeamLink, type AppLink } from "./app-link"

export type InlineToken =
  | { kind: `issue`; text: string; identifier: string }
  | { kind: `mention`; text: string; email: string }
  | { kind: `link`; text: string; link: Exclude<AppLink, { kind: `external` } | { kind: `ignore` }> }
  | { kind: `url`; text: string }

export type InlineSegment = { text: string } | InlineToken

export interface InlineRefOptions {
  origin: string
  /** The surface's team slug (`~/` expands against it); null = none. */
  team: string | null | undefined
  /** Bare `EXP-12` identifiers too (agent narration only). */
  bare?: boolean
}

const STOPS = ` \t\r\n<>()[]\`"'`
const TRAILING = `.,;:!?*_~`
const MENTION_LOCAL = /[A-Za-z0-9._%+-]/
const MENTION_DOMAIN = /[A-Za-z0-9.-]/
const HASH_REF = /#([A-Za-z][A-Za-z0-9]*-[0-9]+)/y
const BARE_REF = /([A-Z][A-Z0-9]*-[0-9]+)/y

const isWord = (ch: string | undefined): boolean => ch !== undefined && /^[A-Za-z0-9_]$/.test(ch)
const isLetter = (ch: string | undefined): boolean => ch !== undefined && /^[A-Za-z]$/.test(ch)

function linkAt(text: string, at: number, options: InlineRefOptions): InlineToken | null {
  const head = text.slice(at, at + 8).toLowerCase()
  const shorthand = head.startsWith(`~/`)
  if (!shorthand && !head.startsWith(`http://`) && !head.startsWith(`https://`)) return null
  const prev = at > 0 ? text[at - 1] : undefined
  if (isWord(prev) || prev === `[` || prev === `<` || (prev === `(` && text[at - 2] === `]`)) return null
  if (shorthand && (prev === `/` || prev === `.` || prev === `-` || prev === `~`)) return null
  let end = at
  while (end < text.length && !STOPS.includes(text[end]!)) end += 1
  while (end > at && TRAILING.includes(text[end - 1]!)) end -= 1
  const candidate = text.slice(at, end)
  const link = classifyAppLink(candidate, options.origin, options.team)
  if (link.kind === `ignore`) return null
  if (link.kind === `external`) return shorthand ? null : { kind: `url`, text: candidate }
  if (shorthand && link.kind === `app`) return null
  return { kind: `link`, text: candidate, link }
}

function mentionAt(text: string, at: number): InlineToken | null {
  if (text[at] !== `@`) return null
  let i = at + 1
  while (i < text.length && MENTION_LOCAL.test(text[i]!)) i += 1
  if (i === at + 1 || text[i] !== `@`) return null
  const domainStart = i + 1
  let runEnd = domainStart
  while (runEnd < text.length && MENTION_DOMAIN.test(text[runEnd]!)) runEnd += 1
  // The longest prefix `X.L` of the run: X non-empty, L two or more letters.
  for (let end = runEnd; end > domainStart; end -= 1) {
    let letters = end
    while (letters > domainStart && isLetter(text[letters - 1])) letters -= 1
    if (end - letters >= 2 && letters - 1 > domainStart && text[letters - 1] === `.`) {
      const token = text.slice(at, end)
      return { kind: `mention`, text: token, email: token.slice(1) }
    }
  }
  return null
}

function issueAt(text: string, at: number, bare: boolean): InlineToken | null {
  const prev = at > 0 ? text[at - 1] : undefined
  let pattern: RegExp | null = null
  if (text[at] === `#`) {
    if (isWord(prev) || prev === `#`) return null
    pattern = HASH_REF
  } else if (bare) {
    if (isWord(prev) || prev === `#` || prev === `-`) return null
    pattern = BARE_REF
  }
  if (!pattern) return null
  pattern.lastIndex = at
  const match = pattern.exec(text)
  if (!match) return null
  const after = text[at + match[0].length]
  if (isWord(after) || after === `-`) return null
  return { kind: `issue`, text: match[0], identifier: match[1]! }
}

/** The text as plain segments and tokens that concatenate back to it. */
export function inlineRefs(text: string, options: InlineRefOptions): InlineSegment[] {
  const out: InlineSegment[] = []
  let plainFrom = 0
  let at = 0
  while (at < text.length) {
    const token = linkAt(text, at, options) ?? mentionAt(text, at) ?? issueAt(text, at, options.bare ?? false)
    if (!token) {
      at += 1
      continue
    }
    if (at > plainFrom) out.push({ text: text.slice(plainFrom, at) })
    out.push(token)
    at += token.text.length
    plainFrom = at
  }
  if (plainFrom < text.length) out.push({ text: text.slice(plainFrom) })
  return out
}

/** The tokens alone, in order. */
export function inlineRefTokens(text: string, options: InlineRefOptions): InlineToken[] {
  return inlineRefs(text, options).filter((segment): segment is InlineToken => `kind` in segment)
}

// ── Chips ───────────────────────────────────────────────────────────────────

export type InlineChipKind = `issue` | `mention` | `session` | `board` | `agent` | `repo` | `pull` | `branch` | `commit` | `ci`
export type InlineChipTone = `green` | `violet` | `red` | `blue` | `muted`

export interface InlineChip {
  kind: InlineChipKind
  label: string
  /** An icon concept; `status` = the issue's own status glyph. */
  icon?: string
  /** The identifier painted mono before the label (`EXP-12`, `#106`). */
  ident?: string
  tone?: InlineChipTone
}

export type InlineChipSegment = string | { text: string; href: string } | { text: string; href?: string; chip: InlineChip }

export type CiStatus = `queued` | `running` | `passed` | `failed` | `cancelled`

/** What the viewer has SYNCED, each answer null when it does not. */
export interface InlineRefWorld {
  issue: (identifier: string) => { identifier: string; title: string } | null | undefined
  member: (email: string) => { name: string } | null | undefined
  session: (id: string) => { title: string | null } | null | undefined
  board: (slug: string) => { name: string } | null | undefined
  agent: (id: string) => { name: string } | null | undefined
  repos: () => readonly (PullLinkRepo & { id?: string })[]
  pull: (repo: PullLinkRepo & { id?: string }, number: number) => { title: string | null; state: string } | null | undefined
  ciRun: (id: string) => { name: string; number: number; status: CiStatus } | null | undefined
  ciJob: (id: string) => { runId: string; name: string; status: CiStatus } | null | undefined
  /** #EXP-2767: the team's boards' prefixes, current and previous
   *  (renames.json `currentIdentifier`); absent = no aliases. */
  boardPrefixes?: () => readonly PrefixHolder[]
}

const KINDS = fixture.kinds as {
  issue: { icon: string }
  session: { icon: string; blank: string }
  board: { icon: string }
  agent: { icon: string }
  repo: { icon: string }
  pull: { states: Record<string, { icon: string; tone: InlineChipTone }> }
  branch: { icon: string }
  commit: { icon: string; shaLength: number }
  ci: { statuses: Record<CiStatus, { icon: string; tone: InlineChipTone }> }
}

function issueChip(world: InlineRefWorld, identifier: string): InlineChip | null {
  const upper = identifier.toUpperCase()
  let issue = world.issue(upper)
  if (!issue && world.boardPrefixes) {
    const current = currentIdentifier(upper, world.boardPrefixes())
    if (current !== upper) issue = world.issue(current)
  }
  if (!issue) return null
  const title = issue.title.trim()
  return title ? { kind: `issue`, icon: KINDS.issue.icon, ident: issue.identifier, label: title } : { kind: `issue`, icon: KINDS.issue.icon, label: issue.identifier }
}

/** The chip a route link draws, null = a plain link. */
export function linkChip(link: AppLink, team: string | null | undefined, world: InlineRefWorld): InlineChip | null {
  if (!team || !(`teamSlug` in link) || link.teamSlug.toLowerCase() !== team.toLowerCase()) return null
  const repoOf = (name: string) => repoLinkRepo(world.repos(), team, name)
  switch (link.kind) {
    case `issue`:
    case `issueRef`:
      return issueChip(world, link.identifier)
    case `session`: {
      const session = world.session(link.sessionId)
      return session ? { kind: `session`, icon: KINDS.session.icon, label: session.title?.trim() || KINDS.session.blank } : null
    }
    case `board`: {
      const board = world.board(link.boardSlug)
      return board ? { kind: `board`, icon: KINDS.board.icon, label: board.name } : null
    }
    case `agent`: {
      const agent = world.agent(link.agentId)
      return agent ? { kind: `agent`, icon: KINDS.agent.icon, label: agent.name } : null
    }
    case `repo`: {
      const repo = repoOf(link.repo)
      return repo ? { kind: `repo`, icon: KINDS.repo.icon, label: repo.fullName } : null
    }
    case `pull`: {
      const repo = pullLinkRepo(world.repos(), team, link.repo)
      const pr = repo ? world.pull(repo, link.number) : null
      const look = pr ? KINDS.pull.states[pr.state] : undefined
      if (!pr || !look) return null
      const title = (pr.title ?? ``).trim()
      const ident = `#${link.number}`
      return title ? { kind: `pull`, icon: look.icon, tone: look.tone, ident, label: title } : { kind: `pull`, icon: look.icon, tone: look.tone, label: ident }
    }
    case `branch`:
      return repoOf(link.repo) ? { kind: `branch`, icon: KINDS.branch.icon, label: link.ref } : null
    case `commit`:
      return repoOf(link.repo) ? { kind: `commit`, icon: KINDS.commit.icon, label: link.sha.slice(0, KINDS.commit.shaLength).toLowerCase() } : null
    case `ciRun`: {
      const run = world.ciRun(link.runId)
      if (!run) return null
      const job = link.jobId ? world.ciJob(link.jobId) : null
      const shown = job && job.runId === link.runId ? { label: job.name, status: job.status } : { label: `${run.name} #${run.number}`, status: run.status }
      const look = KINDS.ci.statuses[shown.status]
      return { kind: `ci`, icon: look.icon, tone: look.tone, label: shown.label }
    }
    default:
      return null
  }
}

/** One token's render: a chip, a plain link, or null = text. */
export function tokenChip(token: InlineToken, team: string | null | undefined, world: InlineRefWorld): Exclude<InlineChipSegment, string> | null {
  switch (token.kind) {
    case `issue`: {
      const chip = issueChip(world, token.identifier)
      return chip ? { text: token.text, href: `~/issues/${chip.ident ?? chip.label}`, chip } : null
    }
    case `mention`: {
      const member = world.member(token.email.toLowerCase())
      return member ? { text: token.text, chip: { kind: `mention`, label: `@${member.name.trim() || token.email}` } } : null
    }
    case `url`:
      return { text: token.text, href: token.text }
    case `link`: {
      const chip = linkChip(token.link, team, world)
      return chip ? { text: token.text, href: token.text, chip } : { text: token.text, href: token.text }
    }
  }
}

/** The render of a text run: plain text (merged), plain links and chips. */
export function inlineRefSegments(text: string, options: InlineRefOptions, world: InlineRefWorld): InlineChipSegment[] {
  const out: InlineChipSegment[] = []
  const pushText = (piece: string) => {
    if (!piece) return
    const last = out[out.length - 1]
    if (typeof last === `string`) out[out.length - 1] = last + piece
    else out.push(piece)
  }
  for (const segment of inlineRefs(text, options)) {
    if (!(`kind` in segment)) {
      pushText(segment.text)
      continue
    }
    const shown = tokenChip(segment, options.team, world)
    if (shown) out.push(shown)
    else pushText(segment.text)
  }
  return out
}

/** #EXP-1674 / #EXP-2742: a `hostLinks` Text's links (an app surface's Row
 *  subtitle): every token as a plain link, `#IDENT` through its issue's team
 *  (`teamOf`, null = unresolved = text, #EXP-2664); null = no link. */
export function inlineTextLinks(
  text: string,
  options: InlineRefOptions,
  teamOf: (identifier: string) => string | null | undefined
): { text: string; href?: string }[] | null {
  let linked = false
  const segments = inlineRefs(text, options).map((segment) => {
    if (!(`kind` in segment) || segment.kind === `mention`) return { text: segment.text }
    const href = segment.kind === `issue` ? expandTeamLink(`~/issues/${segment.identifier}`, teamOf(segment.identifier)) : segment.text
    if (!href) return { text: segment.text }
    linked = true
    return { text: segment.text, href }
  })
  return linked ? segments : null
}

// ── Bare app URLs in markdown ───────────────────────────────────────────────

function isFenceLine(line: string): boolean {
  let at = 0
  while (at < 3 && line[at] === ` `) at += 1
  const rest = line.slice(at)
  return rest.startsWith("```") || rest.startsWith(`~~~`)
}

/** A bare app URL that chips, as its team shorthand; null = as written. */
function shorthandOf(token: InlineToken | null, team: string, world: InlineRefWorld): string | null {
  if (!token || token.kind !== `link` || !token.text.includes(`://`) || !linkChip(token.link, team, world)) return null
  const rest = token.text.slice(token.text.indexOf(`://`) + 3)
  const path = rest.slice(rest.search(/[/?#]|$/))
  const hash = path.indexOf(`#`)
  const plain = hash === -1 ? path : path.slice(0, hash)
  const match = plain.match(/^\/t\/[^/?]+\/(.*)$/)
  return match ? `~/${match[1]}` : null
}

function urlsOfLine(line: string, options: InlineRefOptions & { team: string }, world: InlineRefWorld): string {
  let out = ``
  let at = 0
  while (at < line.length) {
    const ch = line[at]!
    if (ch === "`") {
      let run = at
      while (line[run] === "`") run += 1
      const width = run - at
      let close = run
      let end = -1
      while (close < line.length) {
        if (line[close] !== "`") {
          close += 1
          continue
        }
        let closeRun = close
        while (line[closeRun] === "`") closeRun += 1
        if (closeRun - close === width) {
          end = closeRun
          break
        }
        close = closeRun
      }
      const stop = end === -1 ? run : end
      out += line.slice(at, stop)
      at = stop
      continue
    }
    if (ch === `h` || ch === `H`) {
      const token = linkAt(line, at, options)
      if (token) {
        out += shorthandOf(token, options.team, world) ?? token.text
        at += token.text.length
        continue
      }
    }
    out += ch
    at += 1
  }
  return out
}

/** Markdown with every bare app URL that chips rewritten to its `~/` form,
 *  outside fences and code spans (inline-refs.json `proseCases`). */
export function inlineAppUrls(markdown: string, origin: string, team: string | null | undefined, world: InlineRefWorld): string {
  if (!team || !markdown.includes(`://`)) return markdown
  let fence: string | null = null
  return markdown
    .split(`\n`)
    .map((line) => {
      if (isFenceLine(line)) {
        const mark = line.trimStart().slice(0, 3)
        if (fence === null) fence = mark
        else if (fence === mark) fence = null
        return line
      }
      return fence === null ? urlsOfLine(line, { origin, team }, world) : line
    })
    .join(`\n`)
}

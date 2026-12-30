// #EXP-2293: THE decision card ×4: a waiting plan or question pinned over
// the composer, paged (one step per plan page, then Review), folding to the
// one-row DockCard. fixtures/decision-card.json (its `$comment` is the
// spec); mirrors: desktop `domain::decision_card`, iOS ExpCore
// `DecisionCard.swift`, Android `domain/DecisionCard.kt`.

import fixture from "../fixtures-runtime/decision-card.json" with { type: "json" }
import { askDockTitle } from "./ask-dock"
import { DOCK_ICONS } from "./dock"

export const DECISION_CARD_COPY = fixture.copy
export const DECISION_CARD_ICONS = fixture.icons
export const DECISION_CARD_LAYOUT = fixture.layout
export const DECISION_CARD_TEST_IDS = fixture.testIds

export type DecisionKind = `plan` | `question`

/** The fields of a plan page (planPages, #EXP-2294) the card reads. */
export interface DecisionPage {
  title?: string | null
  text?: string | null
  question?: { id: string; prompt: string } | null
}

export interface DecisionStep {
  kind: `page` | `review`
  index: number
  label: string
  questionId: string | null
}

export interface DecisionFooter {
  back: boolean
  secondary: `requestChanges` | `dismiss` | null
  primary: `next` | `approve` | `answer`
}

export interface DecisionReviewRow {
  questionId: string
  /** The step (page index) holding the question. */
  step: number
  prompt: string
  /** The picked labels joined, else null (`copy.notAnswered`). */
  answer: string | null
}

const fill = (template: string, values: Record<string, string | number>) =>
  template.replace(/\{(\w+)\}/g, (_, key: string) => String(values[key] ?? ``))

/** #EXP-2627: a title opening with its own step number (`1 · Idee` on step 1) reads without it. */
function withoutOwnOrdinal(title: string, index: number): string {
  const match = /^(\d+)\s*[·.):-]\s+(\S.*)$/su.exec(title)
  return match && Number(match[1]) === index + 1 ? match[2]! : title
}

/** A step's label: the page's title (without its own ordinal), else its question's prompt, else `Page n`. */
export function pageLabel(page: DecisionPage, index: number): string {
  const title = page.title?.trim()
  if (title) return withoutOwnOrdinal(title, index)
  const prompt = page.question?.prompt.trim()
  if (prompt) return prompt
  return fill(fixture.copy.pageN, { n: index + 1 })
}

export function decisionSteps(kind: DecisionKind, pages: readonly DecisionPage[]): DecisionStep[] {
  const steps: DecisionStep[] = pages.map((page, index) => ({
    kind: `page`,
    index,
    label: pageLabel(page, index),
    questionId: page.question?.id ?? null,
  }))
  if (kind === `plan`) steps.push({ kind: `review`, index: steps.length, label: fixture.copy.review, questionId: null })
  return steps
}

const counted = (n: number, [one, many]: readonly string[]) => `${n} ${n === 1 ? one : many}`

/** THE `N pages · M questions` line. */
export function decisionCountsLine(pages: readonly DecisionPage[]): string {
  const questions = pages.filter((page) => page.question).length
  const parts: string[] = []
  if (pages.length > 1) parts.push(counted(pages.length, fixture.copy.counts.pages))
  if (questions > 0) parts.push(counted(questions, fixture.copy.counts.questions))
  return parts.join(fixture.copy.separator)
}

const clamp = (step: number, steps: number) => Math.max(0, Math.min(step, steps - 1))

/** The header's `n / m`, null with one step. */
export function decisionCounter(step: number, steps: number): string | null {
  if (steps <= 1) return null
  return fill(fixture.copy.counter, { n: clamp(step, steps) + 1, m: steps })
}

/** `list` (#EXP-2779): the card as THE Needs you list's entry, where a
 *  plan's first step dismisses too. */
export function decisionFooter(kind: DecisionKind, step: number, steps: number, list = false): DecisionFooter {
  const at = clamp(step, steps)
  const last = at >= steps - 1
  if (kind === `question`) return { back: at > 0, secondary: last ? `dismiss` : null, primary: last ? `answer` : `next` }
  const secondary = last ? `requestChanges` : list && at === 0 ? `dismiss` : null
  return { back: at > 0, secondary, primary: last ? `approve` : `next` }
}

/** #EXP-2333: the page dots: more than one step, and on a phone never
 *  beside a secondary (the row needs the room; the counter says where). */
export function footerDots(kind: DecisionKind, step: number, steps: number, phone: boolean): boolean {
  if (steps <= 1) return false
  return !(phone && decisionFooter(kind, step, steps).secondary !== null)
}

/** Review's rows: every question in page order with its answer. */
export function reviewRows(
  pages: readonly DecisionPage[],
  answers: Readonly<Record<string, readonly string[]>>
): DecisionReviewRow[] {
  const rows: DecisionReviewRow[] = []
  pages.forEach((page, step) => {
    const question = page.question
    if (!question) return
    const labels = (answers[question.id] ?? []).map((label) => label.trim()).filter((label) => label !== ``)
    rows.push({ questionId: question.id, step, prompt: question.prompt, answer: labels.length > 0 ? labels.join(`, `) : null })
  })
  return rows
}

/** The card's title: the first page's title, else the first plain line of
 *  the first page with text (#EXP-2296: no stored `plan` markdown). */
export function planTitle(pages: readonly DecisionPage[]): string {
  const first = pages[0]?.title?.trim()
  if (first) return first
  const text = pages.find((page) => page.text?.trim())?.text ?? ``
  return askDockTitle(text)
}

/** #EXP-2327: a plan card's title (the card and the plan page heading): the
 *  card's own title, else `planTitle`. */
export function planCardTitle(title: string | null | undefined, pages: readonly DecisionPage[]): string {
  return title?.trim() || planTitle(pages)
}

export interface DecisionHeadline {
  text: string
  /** 1 = one line truncated (folded); null = wrapped in full (open). */
  lines: number | null
  /** A question's prompt renders as markdown on the open card. */
  markdown: boolean
  /** The open card's headline scrolls inside this many px. */
  maxHeight: number | null
}

/** #EXP-2326: the header's title row. Open = the whole title wrapped
 *  (a question's prompt as markdown) under `layout.maxTitleHeight`;
 *  folded = its first plain line, one line. */
export function decisionHeadline(kind: DecisionKind, title: string, folded: boolean): DecisionHeadline {
  if (folded) return { text: askDockTitle(title) || title.trim(), lines: 1, markdown: false, maxHeight: null }
  return { text: title.trim(), lines: null, markdown: kind === `question`, maxHeight: fixture.layout.maxTitleHeight }
}

export interface DecisionArrivalsInput {
  /** The band's waiting asks, oldest first (`createdAt` = epoch ms). */
  asks: readonly { id: string; createdAt: number }[]
  /** When this view opened: an older ask was already waiting. */
  openedAt: number
  /** Every ask id the last pass saw. */
  previous: readonly string[]
  collected: readonly string[]
  front: string | null
  /** The feed's follow state (chats.json FOLLOW). */
  following: boolean
  /** The open card is being filled in. */
  editing: boolean
  /** The card a link, a push or a press asks for. */
  open: string | null
  /** The collected row was pressed. */
  review: boolean
}

export interface DecisionArrivals {
  /** The asks in the collected row, oldest first. */
  collected: string[]
  /** The front ask; null = the newest one outside `collected`. */
  front: string | null
}

/** #EXP-2974: what an arriving ask does: opens in front while the feed
 *  follows its tail, joins THE collected row while the reader is off it. */
export function decisionArrivals(input: DecisionArrivalsInput): DecisionArrivals {
  const ids = input.asks.map((ask) => ask.id)
  const seen = new Set(input.previous)
  const held = new Set(input.collected)
  const fresh = new Set(input.asks.filter((ask) => !seen.has(ask.id) && !held.has(ask.id) && ask.createdAt >= input.openedAt).map((ask) => ask.id))
  const waiting = ids.filter((id) => held.has(id) || fresh.has(id))
  const front = input.front !== null && ids.includes(input.front) ? input.front : null
  if (input.open !== null && ids.includes(input.open)) {
    return { collected: input.following ? [] : waiting.filter((id) => id !== input.open), front: input.open }
  }
  if (input.review && waiting.length > 0) return { collected: [], front: waiting.at(-1)! }
  if (!input.following) return { collected: waiting, front }
  if (waiting.length === 0) return { collected: [], front }
  const current = front ?? ids.filter((id) => !waiting.includes(id)).at(-1) ?? null
  return { collected: [], front: input.editing && fresh.size === 0 ? current : null }
}

export interface CollectedRow {
  icon: string
  label: string
  title: string
}

/** THE collected row's words (`asks` oldest first), null = no row. */
export function collectedRow(asks: readonly { kind: DecisionKind; title: string }[]): CollectedRow | null {
  const newest = asks.at(-1)
  if (!newest) return null
  const part = (kind: DecisionKind, words: readonly string[]) => {
    const n = asks.filter((ask) => ask.kind === kind).length
    return n === 0 ? [] : [`${n} ${n === 1 ? words[0] : words[1]}`]
  }
  const { questions, plans } = fixture.copy.counts
  return {
    icon: newest.kind === `plan` ? DOCK_ICONS.plan : DOCK_ICONS.question,
    label: [...part(`question`, questions), ...part(`plan`, plans)].join(fixture.copy.separator),
    title: decisionHeadline(newest.kind, newest.title, true).text,
  }
}

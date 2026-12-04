// #EXP-1561 / #EXP-1562: WAITING question and plan cards ×4 — a card's
// state (waiting / answered / dismissed / superseded), the dismissed card
// the server stamps, and the chat header's waiting chips. TS reference;
// desktop `domain::waiting_cards`, iOS ExpCore `WaitingCards.swift`,
// Android `domain/WaitingCards.kt` replay `fixtures/waiting-cards.json`.

import fixture from "../fixtures-runtime/waiting-cards.json" with { type: "json" }
import { askDockLabel, askDockTitle, type AskDockKind } from "./ask-dock"

export const WAITING_CARDS_COPY = fixture.copy
export const WAITING_CARDS_ICONS = fixture.icons
export const WAITING_CARDS_CONSTANTS = fixture.constants
export const WAITING_CARDS_TEST_IDS = fixture.testIds

export type CardState = `waiting` | `answered` | `dismissed` | `superseded`

/** A question/plan card's state; null = not a question or plan. */
export function cardState(card: unknown, answeredAt: string | null | undefined): CardState | null {
  if (!card || typeof card !== `object`) return null
  const c = card as { kind?: unknown; dismissed?: unknown; decision?: unknown; answer?: unknown }
  if (c.kind !== `plan` && c.kind !== `question`) return null
  if (c.dismissed === true || c.decision === `dismissed`) return `dismissed`
  if (c.kind === `plan`) {
    if (c.decision === `superseded`) return `superseded`
    return typeof c.decision === `string` ? `answered` : `waiting`
  }
  return answeredAt != null || typeof c.answer === `string` ? `answered` : `waiting`
}

/** The card the server stamps on a dismiss: `dismissed: true`; a plan's
 *  decision `dismissed` (never fresh); a sealed card keeps its envelope and
 *  gains `answered: true`. */
export function dismissedCard<T extends { kind: string }>(card: T): T & Record<string, unknown> {
  const next: Record<string, unknown> = { ...card }
  if (card.kind === `plan`) {
    next.decision = `dismissed`
    next.fresh = false
  }
  next.dismissed = true
  if (typeof (card as { sealed?: unknown }).sealed === `string`) next.answered = true
  return next as T & Record<string, unknown>
}

/** #FEED-344 (`withdrawCases`, the server's): the card the server stamps
 *  when its own session withdraws it: `dismissedCard` + `withdrawn: true`
 *  + `withdrawnReason` (trimmed, capped at `withdraw.reasonMax`, present
 *  only when non-empty). The server refuses a reason on a sealed card. */
export const WITHDRAW = fixture.withdraw

export function withdrawnCard<T extends { kind: string }>(card: T, reason?: string | null): T & Record<string, unknown> {
  const next: Record<string, unknown> = dismissedCard(card)
  next.withdrawn = true
  const trimmed = (reason ?? ``).trim().slice(0, WITHDRAW.reasonMax).trim()
  if (trimmed) next.withdrawnReason = trimmed
  return next as T & Record<string, unknown>
}

/** #FEED-344 (`dismissedLineCases`, every mirror): THE dismissed line's
 *  label (`Withdrawn` for a withdrawn card, else `Dismissed`) and the
 *  withdrawal's reason (null = none). */
export function dismissedLine(card: unknown): { label: string; reason: string | null } {
  const c = (card && typeof card === `object` ? card : {}) as { withdrawn?: unknown; withdrawnReason?: unknown }
  if (c.withdrawn !== true) return { label: fixture.copy.dismissed, reason: null }
  const reason = typeof c.withdrawnReason === `string` && c.withdrawnReason !== `` ? c.withdrawnReason : null
  return { label: WITHDRAW.copy.withdrawn, reason }
}

/** EXPIRY (#FEED-299, `expiryCases`): the cards of a session that ENDED
 *  which still wait, each as the dismissed card the server stamps (its run
 *  can no longer act on an answer). Nothing else expires a card. */
export function expiredCards<T extends { kind: string }>(
  messages: readonly { id: string; card: T | null; answeredAt: string | null | undefined }[]
): { id: string; card: T & Record<string, unknown> }[] {
  const expired: { id: string; card: T & Record<string, unknown> }[] = []
  for (const message of messages) {
    if (message.card && cardState(message.card, message.answeredAt) === `waiting`) {
      expired.push({ id: message.id, card: dismissedCard(message.card) })
    }
  }
  return expired
}

/** #NEW-79 / #FEED-287 / #FEED-298: may a SESSION's answer
 *  (`sessions_send {answer}`) land on a card? A voice conversation's cards
 *  are answered by its member in person only, but the conversation itself
 *  (`own`, the card's author) may WITHDRAW its own card with a dismiss, and
 *  its `member` (the caller's person) may always dismiss it. */
export type SessionAnswerVerdict = `ok` | `voiceOwnerOnly`
export function sessionAnswerVerdict(input: {
  voice: boolean
  own: boolean
  member: boolean
  dismissed: boolean
}): SessionAnswerVerdict {
  if (!input.voice) return `ok`
  return (input.own || input.member) && input.dismissed ? `ok` : `voiceOwnerOnly`
}

export interface WaitingCardInput {
  id: string
  kind: AskDockKind
  /** The plan, or the question's text (markdown). */
  text: string
}

export interface WaitingChip {
  id: string
  kind: AskDockKind
  /** The kind's concept icon. */
  icon: string
  label: string
}

export type WaitingChipsLayout = `hidden` | `chips` | `button`

/** A title clipped to `labelMax` characters (code points). */
export function clipWaitingLabel(title: string): string {
  const chars = Array.from(title)
  const max = fixture.constants.labelMax
  if (chars.length <= max) return title
  return `${chars.slice(0, max - 1).join(``).trimEnd()}${fixture.constants.ellipsis}`
}

/** The header's waiting chips (Conversation order kept): hidden when none
 *  waits, ONE button on phones, else one chip per card. */
export function waitingChips(
  cards: readonly WaitingCardInput[],
  phone: boolean
): { layout: WaitingChipsLayout; count: number; chips: WaitingChip[] } {
  const chips = cards.map((card) => ({
    id: card.id,
    kind: card.kind,
    icon: fixture.icons[card.kind],
    label: clipWaitingLabel(askDockTitle(card.text)) || askDockLabel(card.kind),
  }))
  const layout: WaitingChipsLayout = chips.length === 0 ? `hidden` : phone ? `button` : `chips`
  return { layout, count: chips.length, chips }
}

export type WaitingOpen = `plan` | `card` | `session`

/** #EXP-1785: where a picked chip (or menu row) goes: a plan = the plan
 *  page; the root's question = the Chat tab at its card; a question of a
 *  session under the root = that session opened in place at its card. */
export function waitingTarget(
  card: { kind: AskDockKind; sessionId: string },
  rootId: string
): { open: WaitingOpen; sessionId: string } {
  if (card.kind === `plan`) return { open: `plan`, sessionId: card.sessionId }
  return { open: card.sessionId === rootId ? `card` : `session`, sessionId: card.sessionId }
}

/** The phone button's accessible name. */
export function waitingCountLabel(count: number): string {
  return fixture.copy.waitingCount.replace(`{count}`, String(count))
}

export type DeepLinkStep = `ring` | `scroll` | `wait` | `page` | `missing`

/** What a pending deep link into a message knows this frame
 *  (waiting-cards.json DEEP LINKS). */
export interface DeepLinkInput {
  /** The target's row is in the view's loaded rows. */
  found: boolean
  /** That row was measured at its real height. */
  laidOut: boolean
  /** As last laid out the row sits centred (or the list can go no further). */
  centred: boolean
  /** An older page is in flight. */
  paging: boolean
  /** Older rows can still page in. */
  more: boolean
  /** Since the link was taken. */
  elapsedMs: number
}

/** The deep link's next step: ring it, scroll to it, wait a layout, page one
 *  older page in, or give up (`missing`). */
export function deepLinkStep(input: DeepLinkInput): DeepLinkStep {
  if (input.elapsedMs >= fixture.constants.deepLinkMs) return input.found ? `ring` : `missing`
  if (input.found) return !input.laidOut ? `wait` : input.centred ? `ring` : `scroll`
  if (input.paging) return `wait`
  return input.more ? `page` : `missing`
}

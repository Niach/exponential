import { PLAN_CARD_SURFACE_MAX_BYTES, type MessageCard } from "@exp/db-schema/domain"
import type { Annotation } from "@exp/domain-contract/annotation"
import {
  answerIssue,
  joinAnswers,
  PLAN_CARD_COPY,
  type AskCardLike,
} from "@exp/domain-contract/plan-card"
import { dismissedCard } from "@exp/domain-contract/waiting-cards"
import { clearCard, isFileCard, isSealedCard, validSealedCard } from "@/lib/sessions/sealed"

// EXP-1316: ONE answered-card shape for both write paths: the chat card
// (`sessions.answer`, a person) and the device's write-back after a session
// view answered over the relay (`sessions.resolveCard`). Pure.
// EXP-1280: the rich card's answer (`answers`, `surfaceData`) is checked by
// the contract's `answerIssue` (fixtures/plan-card.json) and stamped IN it.

export interface CardAnswerInput {
  /** #EXP-1561: dismissed instead of answered (nothing else rides along). */
  dismissed?: true
  answer?: string
  /** A plan: question id → picked labels; a question: the picked labels. */
  answers?: Record<string, string[]> | string[]
  decision?: `approved` | `rejected`
  /** An approval that starts in a fresh context. */
  fresh?: boolean
  feedback?: string
  /** The inline surface's data model at answer time. */
  surfaceData?: Record<string, unknown>
  /** EXP-1458: a SEALED card's answer = its envelope `{...clear, sealed}`
   *  re-sealed with the answers inside; clear `decision`/`fresh` = the
   *  answer's. */
  sealedCard?: { kind: string; sealed: string } & Record<string, unknown>
  /** #EXP-2324: the answer's files (the server claims and names them; a
   *  sealed card takes them too, in clear like `attachment_ids`). */
  attachmentIds?: string[]
  /** #EXP-2740 (annotation.json): the annotated pictures among them (a
   *  sealed card carries them INSIDE its envelope instead). */
  annotations?: Annotation[]
}

export type CardAnswerResult =
  | { ok: true; card: MessageCard }
  | { ok: false; code: `BAD_REQUEST`; message: string }

const picks = (labels: readonly string[]) => labels.map((label) => label.trim()).filter(Boolean)

const bad = (message: string): CardAnswerResult => ({ ok: false, code: `BAD_REQUEST`, message })

/** The card with its answer (question) or decision + answers + feedback
 *  (plan) in it. */
export function answeredCard(card: MessageCard | null, input: CardAnswerInput): CardAnswerResult {
  if (!card || (card.kind !== `question` && card.kind !== `plan`)) {
    return bad(`This message asks nothing`)
  }
  // #EXP-1561 (fixtures/waiting-cards.json): a dismiss carries no answer;
  // a sealed card keeps its envelope (the clear fields say it).
  if (input.dismissed) {
    const { answer, answers, decision, fresh, feedback, surfaceData, sealedCard, attachmentIds } = input
    if ([answer, answers, decision, fresh, feedback, surfaceData, sealedCard, attachmentIds].some((value) => value !== undefined)) {
      return bad(`A dismiss carries no answer: send dismissed alone`)
    }
    return { ok: true, card: dismissedCard(card) as unknown as MessageCard }
  }
  // EXP-1458: a sealed card takes only a sealed answer, a plaintext card
  // only a plaintext one: plaintext answers never land in a sealed card.
  if (isSealedCard(card)) return answeredSealedCard(card, input)
  if (input.sealedCard) return bad(`This card is not end-to-end encrypted: answer it with answer/answers/decision`)
  const issue = answerIssue(card as AskCardLike, input)
  if (issue) return bad(PLAN_CARD_COPY.answerIssues[issue])
  const surfaceData = input.surfaceData ?? null
  if (surfaceData && new TextEncoder().encode(JSON.stringify(surfaceData)).byteLength > PLAN_CARD_SURFACE_MAX_BYTES) {
    return bad(`The form data is larger than ${PLAN_CARD_SURFACE_MAX_BYTES} bytes`)
  }
  const withSurface = surfaceData ? { surfaceData } : {}

  if (card.kind === `question`) {
    const labels = Array.isArray(input.answers) ? picks(input.answers) : []
    // Free text (or a legacy single answer): `answer` as given.
    const answers = labels.length > 0 ? labels : [input.answer!.trim()]
    return {
      ok: true,
      card: { ...card, answer: labels.length > 0 ? joinAnswers(labels) : answers[0]!, answers, ...withSurface },
    }
  }

  let answers: Record<string, string[]> | null = null
  if (input.answers && !Array.isArray(input.answers)) {
    answers = {}
    for (const [id, labels] of Object.entries(input.answers)) {
      const picked = picks(labels)
      if (picked.length > 0) answers[id] = picked
    }
  }
  return {
    ok: true,
    card: {
      ...card,
      decision: input.decision!,
      fresh: input.decision === `approved` && input.fresh === true,
      feedback: input.feedback?.trim() || null,
      ...(answers ? { answers } : {}),
      ...withSurface,
    },
  }
}

/** EXP-1458 (fixtures/sealed-content.json): the answered SEALED card. Only
 *  the clear part is checked (the server never opens `sealed`): a valid
 *  envelope of the same kind, a plan's decision. The stored clear fields
 *  stay unless the answer sets them; `answered: true` marks it. */
export const SEALED_CARD_PLAIN_ANSWER_MESSAGE = `This card is end-to-end encrypted: answer it with sealedCard (the card re-encrypted with the answers)`

export const SEALED_CARD_FILES_LOST = `This card has encrypted files: update Exponential to answer it`

function answeredSealedCard(card: MessageCard, input: CardAnswerInput): CardAnswerResult {
  const sealed = input.sealedCard
  if (!sealed) return bad(SEALED_CARD_PLAIN_ANSWER_MESSAGE)
  if (
    input.answer !== undefined ||
    input.answers !== undefined ||
    input.feedback !== undefined ||
    input.surfaceData !== undefined ||
    // #EXP-2740: a sealed card's annotations ride inside it (`answerAnnotations`).
    input.annotations !== undefined
  ) {
    return bad(`This card is end-to-end encrypted: its answers go inside sealedCard`)
  }
  if (!validSealedCard(sealed, { files: true })) return bad(`sealedCard must be {kind, sealed: "v1:<epoch>:<b64url>"} plus clear fields only`)
  if (sealed.kind !== card.kind) return bad(`sealedCard is a ${sealed.kind} card; this one is a ${card.kind}`)
  // Re-sealed without its files, their keys would be gone for everyone.
  if (isFileCard(card) && !isFileCard(sealed)) return bad(SEALED_CARD_FILES_LOST)
  const stored = clearCard(card as unknown as Record<string, unknown>)
  const next: Record<string, unknown> = { ...stored, ...sealed, answered: true }
  if (card.kind === `plan`) {
    const decision = sealed.decision ?? input.decision
    if (decision !== `approved` && decision !== `rejected`) return bad(PLAN_CARD_COPY.answerIssues.decision)
    if (input.decision && input.decision !== decision) return bad(`decision differs from sealedCard's decision`)
    next.decision = decision
    next.fresh = decision === `approved` && (sealed.fresh ?? input.fresh) === true
  }
  return { ok: true, card: next as unknown as MessageCard }
}

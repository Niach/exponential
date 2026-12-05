import { describe, expect, it } from "vitest"
import { PLAN_CARD_COPY } from "@exp/domain-contract/plan-card"
import type { MessageCard } from "@exp/db-schema/domain"
import { generateTreeKey, sealCard } from "@exp/domain-contract/sealed-content"
import waitingFixture from "@exp/domain-contract/fixtures/waiting-cards.json" with { type: "json" }
import { answeredCard, type CardAnswerInput } from "./card-answer"

// EXP-1316: `sessions.answer` and `sessions.resolveCard` stamp ONE shape.
describe(`answeredCard`, () => {
  it(`a question takes the trimmed answer, an option or free text`, () => {
    expect(
      answeredCard({ kind: `question`, question: `Where?`, options: [`A`, `B`] }, { answer: `  Only on staging ` })
    ).toEqual({
      ok: true,
      card: {
        kind: `question`,
        question: `Where?`,
        options: [`A`, `B`],
        answer: `Only on staging`,
        answers: [`Only on staging`],
      },
    })
  })

  it(`a question without an answer is refused`, () => {
    expect(answeredCard({ kind: `question`, question: `Where?` }, { answer: `  ` })).toMatchObject({
      ok: false,
      code: `BAD_REQUEST`,
      message: PLAN_CARD_COPY.answerIssues.missing,
    })
  })

  it(`a plan takes the decision and the trimmed feedback, blank = null`, () => {
    expect(answeredCard({ kind: `plan`, pages: [] }, { decision: `rejected`, feedback: ` not yet ` })).toEqual({
      ok: true,
      card: { kind: `plan`, pages: [], decision: `rejected`, fresh: false, feedback: `not yet` },
    })
    expect(answeredCard({ kind: `plan`, pages: [] }, { decision: `approved`, feedback: `` })).toEqual({
      ok: true,
      card: { kind: `plan`, pages: [], decision: `approved`, fresh: false, feedback: null },
    })
    expect(answeredCard({ kind: `plan`, pages: [] }, {})).toMatchObject({
      ok: false,
      message: PLAN_CARD_COPY.answerIssues.decision,
    })
  })

  it(`any other card asks nothing`, () => {
    expect(answeredCard({ kind: `session`, sessionId: `s` }, { answer: `x` })).toMatchObject({
      ok: false,
      message: `This message asks nothing`,
    })
    expect(answeredCard(null, { answer: `x` })).toMatchObject({ ok: false })
  })

  it(`a fresh-context approval stamps fresh; a rejection never does`, () => {
    expect(answeredCard({ kind: `plan`, pages: [] }, { decision: `approved`, fresh: true })).toEqual({
      ok: true,
      card: { kind: `plan`, pages: [], decision: `approved`, fresh: true, feedback: null },
    })
    expect(answeredCard({ kind: `plan`, pages: [] }, { decision: `rejected`, fresh: true })).toEqual({
      ok: true,
      card: { kind: `plan`, pages: [], decision: `rejected`, fresh: false, feedback: null },
    })
  })
})

// EXP-1280: the rich card's answers + surface data, checked by the
// contract's `answerIssue` (fixtures/plan-card.json).
describe(`answeredCard — EXP-1280 rich cards`, () => {
  const plan: MessageCard = {
    kind: `plan`,
    pages: [
      { title: null, text: `1. Build it`, pictures: [], question: null },
      { title: null, text: null, pictures: [], question: { id: `layout`, prompt: `Layout?`, multi: false, custom: false, options: [{ label: `Grid` }, { label: `List` }] } },
      { title: null, text: null, pictures: [], question: { id: `extras`, prompt: `Extras?`, multi: true, custom: true, options: [{ label: `Dark` }, { label: `RTL` }] } },
    ],
    surface: { root: { id: `r`, component: `Text` }, data: null },
  }

  it(`an approval stamps the trimmed answers, the surface data and leaves empty lists out`, () => {
    expect(
      answeredCard(plan, {
        decision: `approved`,
        answers: { layout: [` Grid `], extras: [`Dark`, `Sepia`] },
        surfaceData: { name: `x` },
        feedback: ` ok `,
      })
    ).toEqual({
      ok: true,
      card: {
        ...plan,
        decision: `approved`,
        fresh: false,
        feedback: `ok`,
        answers: { layout: [`Grid`], extras: [`Dark`, `Sepia`] },
        surfaceData: { name: `x` },
      },
    })
    expect(
      answeredCard(plan, { decision: `rejected`, answers: { layout: [`List`], extras: [] } })
    ).toMatchObject({ ok: true, card: { decision: `rejected`, answers: { layout: [`List`] } } })
  })

  it.each<[keyof typeof PLAN_CARD_COPY.answerIssues, CardAnswerInput]>([
    [`missing`, { decision: `approved`, answers: { layout: [`Grid`] } }],
    [`multi`, { decision: `approved`, answers: { layout: [`Grid`, `List`], extras: [`Dark`] } }],
    [`unknown`, { decision: `approved`, answers: { layout: [`Cards`], extras: [`Dark`] } }],
    [`unknown`, { decision: `rejected`, answers: { nope: [`x`] } }],
    [`decision`, { answers: { layout: [`Grid`] } }],
  ])(`refuses %s with the contract copy`, (issue, input) => {
    expect(answeredCard(plan, input)).toEqual({
      ok: false,
      code: `BAD_REQUEST`,
      message: PLAN_CARD_COPY.answerIssues[issue],
    })
  })

  it(`a rejection never needs answers`, () => {
    expect(answeredCard(plan, { decision: `rejected` })).toMatchObject({ ok: true })
  })

  it(`a question takes picked labels (answer = joined) or free text; multi and custom are enforced`, () => {
    const question: MessageCard = {
      kind: `question`,
      question: `Which?`,
      options: [`A`, `B`],
      multi: true,
      custom: false,
    }
    expect(answeredCard(question, { answers: [`A`, ` B `], surfaceData: { k: 1 } })).toEqual({
      ok: true,
      card: { ...question, answer: `A, B`, answers: [`A`, `B`], surfaceData: { k: 1 } },
    })
    expect(answeredCard(question, { answer: `C` })).toMatchObject({
      ok: false,
      message: PLAN_CARD_COPY.answerIssues.unknown,
    })
    expect(answeredCard({ ...question, multi: false }, { answers: [`A`, `B`] })).toMatchObject({
      ok: false,
      message: PLAN_CARD_COPY.answerIssues.multi,
    })
    expect(answeredCard(question, { answers: [] })).toMatchObject({
      ok: false,
      message: PLAN_CARD_COPY.answerIssues.missing,
    })
  })

  it(`a legacy question (no multi/custom) still takes free text`, () => {
    expect(
      answeredCard({ kind: `question`, question: `Where?`, options: [`A`], questionId: `q1` } as MessageCard, {
        answer: `Somewhere else`,
      })
    ).toMatchObject({ ok: true, card: { answer: `Somewhere else`, answers: [`Somewhere else`], questionId: `q1` } })
  })

  it(`refuses surface data past the byte cap`, () => {
    expect(
      answeredCard(plan, { decision: `rejected`, surfaceData: { blob: `x`.repeat(70_000) } })
    ).toMatchObject({ ok: false, code: `BAD_REQUEST` })
  })
})

describe(`answeredCard — EXP-1458 sealed cards`, () => {
  const tree = generateTreeKey()
  const sealedQuestion = sealCard(tree.publicKey, 1, { kind: `question`, question: `Which?`, options: [`A`, `B`] })
  const sealedPlan = sealCard(tree.publicKey, 1, { kind: `plan`, plan: `Do it`, questions: [] })
  const answerOf = (card: Record<string, unknown>) =>
    sealCard(tree.publicKey, 1, card) as { kind: string; sealed: string } & Record<string, unknown>

  it(`a sealed question takes the re-sealed card and marks it answered; nothing in clear but routing`, () => {
    const sealedCard = answerOf({ kind: `question`, question: `Which?`, options: [`A`, `B`], answer: `A`, answers: [`A`] })
    const result = answeredCard(sealedQuestion as MessageCard, { sealedCard })
    expect(result).toEqual({ ok: true, card: { kind: `question`, answered: true, sealed: sealedCard.sealed } })
  })

  it(`a sealed plan's clear decision/fresh come from the envelope (or the input)`, () => {
    const sealedCard = answerOf({ kind: `plan`, plan: `Do it`, decision: `approved`, fresh: true })
    expect(answeredCard(sealedPlan as MessageCard, { sealedCard })).toEqual({
      ok: true,
      card: { kind: `plan`, decision: `approved`, fresh: true, answered: true, sealed: sealedCard.sealed },
    })
    const bare = { kind: `plan`, sealed: sealedCard.sealed }
    expect(answeredCard(sealedPlan as MessageCard, { sealedCard: bare, decision: `rejected`, fresh: true })).toMatchObject({
      ok: true,
      card: { decision: `rejected`, fresh: false, answered: true },
    })
    expect(answeredCard(sealedPlan as MessageCard, { sealedCard: bare })).toMatchObject({
      ok: false,
      message: PLAN_CARD_COPY.answerIssues.decision,
    })
    expect(answeredCard(sealedPlan as MessageCard, { sealedCard, decision: `rejected` })).toMatchObject({ ok: false })
  })

  it(`a sealed card refuses plaintext answers (never written into it)`, () => {
    for (const input of [{ answer: `A` }, { answers: [`A`] }, { decision: `approved` as const }]) {
      expect(answeredCard(sealedQuestion as MessageCard, input)).toMatchObject({ ok: false, code: `BAD_REQUEST` })
    }
    const sealedCard = answerOf({ kind: `question`, answer: `A` })
    expect(answeredCard(sealedQuestion as MessageCard, { sealedCard, answer: `A` })).toMatchObject({ ok: false })
    expect(answeredCard(sealedQuestion as MessageCard, { sealedCard, feedback: `x` })).toMatchObject({ ok: false })
  })

  it(`refuses a malformed envelope, a content field in clear, and another kind`, () => {
    const sealedCard = answerOf({ kind: `question`, answer: `A` })
    expect(answeredCard(sealedQuestion as MessageCard, { sealedCard: { kind: `question`, sealed: `v1:1:@@` } })).toMatchObject({ ok: false })
    expect(answeredCard(sealedQuestion as MessageCard, { sealedCard: { ...sealedCard, question: `leak` } })).toMatchObject({ ok: false })
    expect(answeredCard(sealedQuestion as MessageCard, { sealedCard: answerOf({ kind: `plan`, decision: `approved` }) })).toMatchObject({
      ok: false,
    })
  })

  it(`a plaintext card refuses a sealedCard`, () => {
    expect(
      answeredCard({ kind: `question`, question: `Q`, options: [`A`] } as MessageCard, { sealedCard: answerOf({ kind: `question` }) })
    ).toMatchObject({ ok: false, code: `BAD_REQUEST` })
  })
})

// #EXP-1561 (fixtures/waiting-cards.json `dismissCases`): a dismiss is an
// answer with nothing in it; the card says it was dismissed.
describe(`answeredCard (dismissed)`, () => {
  for (const entry of waitingFixture.dismissCases) {
    it(entry.name, () => {
      expect(answeredCard(entry.card as MessageCard, { dismissed: true })).toEqual({ ok: true, card: entry.expected })
    })
  }

  it(`a dismiss carries no answer`, () => {
    expect(
      answeredCard({ kind: `question`, question: `Q`, options: [`A`] } as MessageCard, { dismissed: true, answer: `A` })
    ).toMatchObject({ ok: false, code: `BAD_REQUEST` })
    expect(
      answeredCard({ kind: `plan`, pages: [] } as MessageCard, { dismissed: true, decision: `approved` })
    ).toMatchObject({ ok: false, code: `BAD_REQUEST` })
  })
})

import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/plan-card.json" with { type: "json" }
import {
  answerIssue,
  answerText,
  optionRows,
  planMarkdown,
  planPages,
  pictureFor,
  resolveUpload,
  stepLabel,
  stepperApplies,
  surfaceReadable,
  type AskCardLike,
  cardDesignSystem,
  surfaceCaption,
  type CardAnswerInput,
} from "./plan-card"
import { cardSurface } from "./session-tree"

describe(`plan-card.json`, () => {
  test.each(fixture.answerTextCases)(`answerText: $name`, (c) => {
    expect(answerText(c.card as AskCardLike)).toBe(c.expected)
  })

  test.each(fixture.answerIssueCases)(`answerIssue: $name`, (c) => {
    expect(answerIssue(c.card as AskCardLike, c.input as CardAnswerInput)).toBe(c.expected as never)
  })

  test.each(fixture.resolveUploadCases)(`resolveUpload: $name`, (c) => {
    expect(resolveUpload(c.card as AskCardLike, c.upload)).toEqual(c.expected)
  })

  test.each(fixture.planPagesCases)(`planPages: $name`, (c) => {
    expect(planPages(c.card as AskCardLike)).toEqual(c.expected as never)
  })

  test.each(fixture.planMarkdownCases)(`planMarkdown: $name`, (c) => {
    expect(planMarkdown(c.card as AskCardLike)).toBe(c.expected)
  })

  test(`planMarkdown round-trips through the sealed fallback for text pages`, () => {
    const pages = fixture.planPagesCases[1]!.expected as never
    const plan = planMarkdown({ kind: `plan`, pages })
    expect(planPages({ kind: `plan`, plan })).toEqual(pages)
  })

  test.each(fixture.pictureForCases)(`pictureFor: $name`, (c) => {
    expect(pictureFor(c.pictures as never, c.label)).toBe(c.expected)
  })

  test.each(fixture.optionRowsCases)(`optionRows: $name`, (c) => {
    expect(optionRows(c.options)).toBe(c.expected)
  })

  test.each(fixture.surfaceReadableCases)(`surfaceReadable: $name`, (c) => {
    expect(surfaceReadable(cardSurface(c.surface)!)).toBe(c.expected)
  })

  test(`the copy names every answer issue`, () => {
    expect(Object.keys(fixture.copy.answerIssues).sort()).toEqual([`decision`, `missing`, `multi`, `unknown`])
  })

  test(`the copy names the specimen's four cards and the card's states`, () => {
    expect(Object.keys(fixture.copy.specimen).sort()).toEqual([`answered`, `approved`, `dismissed`, `pending`])
    expect(fixture.copy.feedbackLine).toContain(`{feedback}`)
    expect(fixture.copy.answered).not.toBe(fixture.copy.answering)
  })

  test(`the one look ×4: every tile and card number is positive`, () => {
    for (const [key, value] of [...Object.entries(fixture.tiles), ...Object.entries(fixture.card)]) {
      expect(typeof value, key).toBe(`number`)
      expect(value, key).toBeGreaterThan(0)
    }
    expect(fixture.tiles.inertOpacity).toBe(fixture.card.inertOpacity)
    expect(fixture.tiles.pictureRadius).toBeLessThan(fixture.tiles.radius)
  })
})

describe(`stepper (NEW-6)`, () => {
  const question = (id: string) => ({ id, prompt: id, multi: false, custom: true, options: [{ label: `x` }] })
  const plan = (count: number, decision: `approved` | `rejected` | null = null): AskCardLike => ({
    kind: `plan`,
    plan: `1. One`,
    questions: Array.from({ length: count }, (_, i) => question(`q${i}`)),
    decision,
  })

  test(`a pending plan with minQuestions or more questions steps`, () => {
    expect(fixture.stepper.minQuestions).toBe(2)
    expect(stepperApplies(plan(2))).toBe(true)
    expect(stepperApplies(plan(3))).toBe(true)
  })

  test(`fewer questions, a decided plan and a question card never step`, () => {
    expect(stepperApplies(plan(0))).toBe(false)
    expect(stepperApplies(plan(1))).toBe(false)
    expect(stepperApplies(plan(2, `approved`))).toBe(false)
    expect(stepperApplies(plan(2, `rejected`))).toBe(false)
    expect(stepperApplies({ kind: `question`, question: `Q?`, options: [`a`, `b`] })).toBe(false)
  })

  test(`the step line`, () => {
    expect(stepLabel(1, 2)).toBe(`Question 1 of 2`)
  })
})

describe(`designSystem (#EXP-2331)`, () => {
  for (const c of fixture.designSystem.cases) {
    test(c.name, () => {
      expect(cardDesignSystem(c.card as { designSystem?: unknown })).toEqual(c.expected)
    })
  }
  for (const c of fixture.designSystem.captionCases) {
    test(`caption: ${c.name}`, () => {
      expect(surfaceCaption(c.pin)).toBe(c.expected)
    })
  }
})

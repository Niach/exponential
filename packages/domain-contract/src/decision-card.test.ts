// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/decision-card.json" with { type: "json" }
import { collectedRow, decisionArrivals, decisionCounter, decisionCountsLine, decisionFooter, decisionHeadline, decisionSteps, footerDots, planCardTitle, planTitle, reviewRows, type DecisionKind } from "./decision-card"

describe(`decisionSteps`, () => {
  for (const entry of fixture.stepsCases) test(entry.name, () => expect(decisionSteps(entry.kind as DecisionKind, entry.pages)).toEqual(entry.expected as never))
})
describe(`decisionCountsLine`, () => {
  for (const entry of fixture.countsCases) test(entry.name, () => expect(decisionCountsLine(entry.pages)).toBe(entry.expected))
})
describe(`decisionCounter`, () => {
  for (const entry of fixture.counterCases) test(`${entry.step}/${entry.steps}`, () => expect(decisionCounter(entry.step, entry.steps)).toBe(entry.expected))
})
describe(`decisionFooter`, () => {
  for (const entry of fixture.footerCases) test(entry.name, () => expect(decisionFooter(entry.kind as DecisionKind, entry.step, entry.steps)).toEqual(entry.expected as never))
})
describe(`decisionFooter in THE Needs you list`, () => {
  for (const entry of fixture.listFooterCases)
    test(entry.name, () => expect(decisionFooter(entry.kind as DecisionKind, entry.step, entry.steps, true)).toEqual(entry.expected as never))
})

describe(`footerDots`, () => {
  for (const entry of fixture.dotsCases)
    test(entry.name, () => expect(footerDots(entry.kind as DecisionKind, entry.step, entry.steps, entry.phone)).toBe(entry.expected))
})
describe(`reviewRows`, () => {
  for (const entry of fixture.reviewCases) test(entry.name, () => expect(reviewRows(entry.pages, entry.answers)).toEqual(entry.expected))
})
describe(`planTitle`, () => {
  for (const entry of fixture.titleCases) test(entry.name, () => expect(planTitle(entry.pages)).toBe(entry.expected))
})
describe(`planCardTitle`, () => {
  for (const entry of fixture.cardTitleCases) test(entry.name, () => expect(planCardTitle(entry.title, entry.pages)).toBe(entry.expected))
})
describe(`decisionHeadline`, () => {
  for (const entry of fixture.headlineCases)
    test(entry.name, () => expect(decisionHeadline(entry.kind as DecisionKind, entry.title, entry.folded)).toEqual(entry.expected))
})
describe(`decisionArrivals`, () => {
  for (const entry of fixture.arrivalCases) test(entry.name, () => expect(decisionArrivals(entry.input)).toEqual(entry.expected))
})
describe(`collectedRow`, () => {
  for (const entry of fixture.collectedCases)
    test(entry.name, () => expect(collectedRow(entry.asks as { kind: DecisionKind; title: string }[])).toEqual(entry.expected))
})

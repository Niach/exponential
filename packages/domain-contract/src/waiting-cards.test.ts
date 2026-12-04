// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/waiting-cards.json" with { type: "json" }
import { cardState, deepLinkStep, dismissedCard, dismissedLine, expiredCards, withdrawnCard, sessionAnswerVerdict, waitingChips, waitingTarget } from "./waiting-cards"

describe(`cardState`, () => {
  for (const entry of fixture.stateCases) {
    test(entry.name, () => {
      expect(cardState(entry.card, entry.answeredAt)).toBe(entry.expected as never)
    })
  }
})

describe(`dismissedCard`, () => {
  for (const entry of fixture.dismissCases) {
    test(entry.name, () => {
      expect(dismissedCard(entry.card)).toEqual(entry.expected)
    })
  }
})

// #FEED-344: WITHDRAW.
describe(`withdrawnCard`, () => {
  for (const entry of fixture.withdrawCases) {
    test(entry.name, () => {
      expect(withdrawnCard(entry.card as { kind: string }, entry.reason)).toEqual(entry.expected)
    })
  }
})

describe(`dismissedLine`, () => {
  for (const entry of fixture.dismissedLineCases) {
    test(entry.name, () => {
      expect(dismissedLine(entry.card)).toEqual(entry.expected)
    })
  }
})

// #FEED-299: EXPIRY.
describe(`expiredCards`, () => {
  for (const entry of fixture.expiryCases) {
    test(entry.name, () => {
      expect(expiredCards(entry.messages as never)).toEqual(entry.expected as never)
    })
  }
})

describe(`sessionAnswerVerdict`, () => {
  for (const entry of fixture.sessionAnswerCases) {
    test(entry.name, () => {
      expect(sessionAnswerVerdict(entry.input)).toBe(entry.expected as never)
    })
  }
})

describe(`waitingChips`, () => {
  for (const entry of fixture.chipCases) {
    test(entry.name, () => {
      expect(waitingChips(entry.cards as never, entry.phone)).toEqual(entry.expected as never)
    })
  }
})

describe(`waitingTarget`, () => {
  for (const entry of fixture.targetCases) {
    test(entry.name, () => {
      expect(waitingTarget(entry.card as never, entry.rootId)).toEqual(entry.expected as never)
    })
  }
})

describe(`deepLinkStep`, () => {
  for (const entry of fixture.deepLinkCases) {
    test(entry.name, () => {
      expect(deepLinkStep(entry.input)).toBe(entry.expected)
    })
  }
})

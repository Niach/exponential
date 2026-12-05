import { act, fireEvent, render, screen } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { DECISION_CARD_TEST_IDS } from "@exp/domain-contract/decision-card"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { DecisionCard, leaveAnswer, resetDecisionDrafts, useAnswerTarget, type DecisionRow } from "./decision-card"
import { TestAnswerComposer } from "./answer-composer.testing"
import { TooltipProvider } from "./tooltip"

// #EXP-2382 (decision-card.json ANSWER MODE): the card's answer fields are
// tap rows; THE composer types them; its send is the field's step action.

const plan = {
  type: `plan`,
  id: `p1`,
  sessionId: `s1`,
  plan: `## One\n\nFirst.`,
  title: `Ship it`,
  questions: [{ id: `scope`, prompt: `Which scope?`, multi: true, custom: true, options: [{ label: `A` }, { label: `B` }] }],
  pages: [
    { title: `One`, text: `First.`, pictures: [], surface: null, questionId: null },
    { title: null, text: null, pictures: [], surface: null, questionId: `scope` },
  ],
  surface: null,
  decision: null,
  fresh: false,
  answers: null,
  feedback: null,
  surfaceData: null,
} as unknown as Extract<SessionChatRow, { type: `plan` }>

function Target() {
  const target = useAnswerTarget()
  return <span data-testid="target">{target ? `${target.rowId}:${target.field.kind}` : `none`}</span>
}

function renderPlan(onDecide = vi.fn()) {
  const view = render(
    <TooltipProvider>
      <DecisionCard row={plan as DecisionRow} renderText={(text) => text} attachmentSrc={(id) => id} onDecide={onDecide} />
      <TestAnswerComposer />
      <Target />
    </TooltipProvider>
  )
  return { onDecide, view }
}

describe(`answer mode`, () => {
  afterEach(() => resetDecisionDrafts())

  it(`a plan question's free text: the composer's send keeps the text and goes Next`, () => {
    renderPlan()
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.answerField))
    expect(screen.getByTestId(`target`).textContent).toBe(`p1:custom`)
    fireEvent.change(screen.getByLabelText(`answer`), { target: { value: `Both, later` } })
    fireEvent.click(screen.getByText(`answer send`))
    expect(screen.getByTestId(`target`).textContent).toBe(`none`)
    expect(screen.getByTestId(DECISION_CARD_TEST_IDS.step).dataset.step).toBe(`review`)
    expect(screen.getAllByTestId(DECISION_CARD_TEST_IDS.reviewRow)[0]!.textContent).toContain(`Both, later`)
  })

  it(`Review's notes: the send leaves answer mode, the decision stays in the card`, () => {
    const { onDecide } = renderPlan()
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.notes))
    fireEvent.change(screen.getByLabelText(`answer`), { target: { value: `Smaller` } })
    fireEvent.click(screen.getByText(`answer send`))
    expect(screen.getByTestId(`target`).textContent).toBe(`none`)
    expect(onDecide).not.toHaveBeenCalled()
    expect(screen.getByTestId(DECISION_CARD_TEST_IDS.notes).textContent).toContain(`Smaller`)
  })

  it(`leaving keeps the typed text in the card's row; the card going away leaves`, () => {
    const { view } = renderPlan()
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.answerField))
    fireEvent.change(screen.getByLabelText(`answer`), { target: { value: `Kept` } })
    act(() => leaveAnswer())
    expect(screen.queryByTestId(`test-answer-composer`)).toBeNull()
    expect(screen.getByTestId(DECISION_CARD_TEST_IDS.answerField).textContent).toContain(`Kept`)
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.answerField))
    view.unmount()
    render(<Target />)
    expect(screen.getByTestId(`target`).textContent).toBe(`none`)
  })
})

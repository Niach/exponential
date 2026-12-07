import { fireEvent, render, screen, within } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { DECISION_CARD_LAYOUT, DECISION_CARD_TEST_IDS } from "@exp/domain-contract/decision-card"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { DecisionAttachProvider, type DecisionAttachHost } from "./decision-attach"
import { DecisionCard, resetDecisionDrafts, useDecisionDraft, type DecisionHandlers, type DecisionRow } from "./decision-card"
import { TooltipProvider } from "./tooltip"

// #EXP-2550 (decision-card.json INLINE ANSWER FIELD): a card's answer text
// fields are typed IN the card: a row at rest, a tap expands it in place;
// THE session composer is never touched by a card.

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

const question = {
  type: `question`,
  id: `q1`,
  sessionId: `s1`,
  question: `Which crop?`,
  options: [{ label: `Tight` }, { label: `Loose` }],
  custom: true,
  multi: false,
  surface: null,
  answer: null,
  answers: null,
  surfaceData: null,
  answered: false,
} as Extract<SessionChatRow, { type: `question` }>

let urls = 0
const host: DecisionAttachHost = {
  classify: (file) => (file.type.startsWith(`image/`) ? `image` : `file`),
  createUrl: () => `blob:field-${++urls}`,
}

function DraftProbe({ id }: { id: string }) {
  const [draft] = useDecisionDraft(id)
  return <span data-testid="draft">{JSON.stringify({ custom: draft.custom, notes: draft.notes })}</span>
}

/** The card beside a stand-in for THE session composer (its own draft). */
function renderCard(row: DecisionRow, handlers: DecisionHandlers) {
  render(
    <TooltipProvider>
      <DecisionAttachProvider value={host}>
        <DecisionCard row={row} renderText={(text) => text} attachmentSrc={(id) => id} {...handlers} />
      </DecisionAttachProvider>
      <textarea aria-label="composer" defaultValue="my chat draft" />
      <DraftProbe id={row.id} />
    </TooltipProvider>
  )
}

const field = () => screen.getByTestId(DECISION_CARD_TEST_IDS.answerField)
const textbox = () => within(field()).getByRole(`textbox`) as HTMLTextAreaElement
const composer = () => screen.getByLabelText(`composer`) as HTMLTextAreaElement

describe(`the in-card answer field`, () => {
  afterEach(() => resetDecisionDrafts())

  it(`rests as one row and expands in place on a tap, focused, the composer untouched`, () => {
    renderCard(question as DecisionRow, { onAnswer: vi.fn() })
    expect(field().tagName).toBe(`BUTTON`)
    expect(field().textContent).toContain(`Other…`)
    expect(within(field()).queryByRole(`textbox`)).toBeNull()
    fireEvent.click(field())
    expect(field().hasAttribute(`data-expanded`)).toBe(true)
    expect(document.activeElement).toBe(textbox())
    expect(textbox().style.transitionDuration).toBe(`${DECISION_CARD_LAYOUT.fieldExpandMs}ms`)
    expect(within(field()).getByTestId(DECISION_CARD_TEST_IDS.attach)).toBeTruthy()
    expect(composer().value).toBe(`my chat draft`)
  })

  it(`typed text lands in the card's draft and in the answer; Mod+Enter sends it`, () => {
    const onAnswer = vi.fn()
    renderCard(question as DecisionRow, { onAnswer })
    fireEvent.click(field())
    fireEvent.change(textbox(), { target: { value: `Neither\nuse C` } })
    expect(JSON.parse(screen.getByTestId(`draft`).textContent!).custom).toEqual({ question: `Neither\nuse C` })
    // Enter alone is a newline: nothing sent.
    fireEvent.keyDown(textbox(), { key: `Enter` })
    expect(onAnswer).not.toHaveBeenCalled()
    fireEvent.keyDown(textbox(), { key: `Enter`, ctrlKey: true })
    expect(onAnswer).toHaveBeenCalledWith(expect.objectContaining({ answer: `Neither\nuse C`, answers: [`Neither\nuse C`] }))
    expect(composer().value).toBe(`my chat draft`)
  })

  it(`a plan question: Mod+Enter = Next, the text shows on Review`, () => {
    renderCard(plan as DecisionRow, { onDecide: vi.fn() })
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    fireEvent.click(field())
    fireEvent.change(textbox(), { target: { value: `Both, later` } })
    fireEvent.keyDown(textbox(), { key: `Enter`, metaKey: true })
    expect(screen.getByTestId(DECISION_CARD_TEST_IDS.step).dataset.step).toBe(`review`)
    expect(screen.getAllByTestId(DECISION_CARD_TEST_IDS.reviewRow)[0]!.textContent).toContain(`Both, later`)
  })

  it(`Review's notes: Mod+Enter approves with the notes as feedback`, () => {
    const onDecide = vi.fn()
    renderCard(plan as DecisionRow, { onDecide })
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    fireEvent.click(screen.getAllByTestId(DECISION_CARD_TEST_IDS.option)[0]!)
    fireEvent.click(screen.getByTestId(DECISION_CARD_TEST_IDS.next))
    const notes = screen.getByTestId(DECISION_CARD_TEST_IDS.notes)
    fireEvent.click(notes)
    const box = within(screen.getByTestId(DECISION_CARD_TEST_IDS.notes)).getByRole(`textbox`)
    fireEvent.change(box, { target: { value: `Smaller` } })
    fireEvent.keyDown(box, { key: `Enter`, ctrlKey: true })
    expect(onDecide).toHaveBeenCalledWith(expect.objectContaining({ decision: `approved`, feedback: `Smaller`, answers: { scope: [`A`] } }))
  })

  it(`Escape blurs and keeps the text; an empty field collapses on blur, a typed one stays open`, () => {
    renderCard(question as DecisionRow, { onAnswer: vi.fn() })
    fireEvent.click(field())
    fireEvent.blur(textbox())
    expect(field().tagName).toBe(`BUTTON`)
    fireEvent.click(field())
    fireEvent.change(textbox(), { target: { value: `Kept` } })
    fireEvent.keyDown(textbox(), { key: `Escape` })
    fireEvent.blur(textbox())
    expect(field().hasAttribute(`data-expanded`)).toBe(true)
    expect(textbox().value).toBe(`Kept`)
  })

  it(`the attach button stages into the card's strip, the marker in the field`, () => {
    renderCard(question as DecisionRow, { onAnswer: vi.fn() })
    fireEvent.click(field())
    const picker = within(field()).getByTestId(DECISION_CARD_TEST_IDS.attach).parentElement!.querySelector(`input[type=file]`) as HTMLInputElement
    fireEvent.change(picker, { target: { files: [new File([`x`], `shot.png`, { type: `image/png` })] } })
    expect(textbox().value).toBe(`[Image #1]`)
    const strip = screen.getByTestId(DECISION_CARD_TEST_IDS.attachments)
    expect(screen.getByTestId(DECISION_CARD_TEST_IDS.card).contains(strip)).toBe(true)
    expect(composer().value).toBe(`my chat draft`)
  })
})

import { fireEvent, render, screen } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { DECISION_CARD_TEST_IDS } from "@exp/domain-contract/decision-card"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { DecisionAttachProvider, dropDecisionFile, stageDecisionFiles, type DecisionAttachHost } from "./decision-attach"
import { DecisionCard, resetDecisionDrafts, type DecisionRow } from "./decision-card"
import { TooltipProvider } from "./tooltip"
import { TestAnswerComposer } from "./answer-composer.testing"

// #EXP-2324 (decision-card.json ATTACH): an answer takes pictures and files
// like THE composer: one strip per card, markers at the field's caret.

let urls = 0
const host: DecisionAttachHost = {
  classify: (file) => (file.size === 0 ? null : file.type.startsWith(`image/`) ? `image` : `file`),
  createUrl: () => `blob:test-${++urls}`,
}
const png = (name = `shot.png`) => new File([`x`], name, { type: `image/png` })
const pdf = (name = `spec.pdf`) => new File([`x`], name, { type: `application/pdf` })

const question: DecisionRow = {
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

function renderCard(row: DecisionRow, onAnswer = vi.fn(), withHost = true) {
  const card = <DecisionCard row={row} renderText={(text) => text} attachmentSrc={(id) => `/api/attachments/${id}`} onAnswer={onAnswer} />
  render(<TooltipProvider>{withHost ? <DecisionAttachProvider value={host}>{card}</DecisionAttachProvider> : card}</TooltipProvider>)
  return onAnswer
}

describe(`decision attachments`, () => {
  afterEach(() => resetDecisionDrafts())

  it(`stages like the composer: markers at the caret, the caps, and the X renumbers every field`, () => {
    const staged = stageDecisionFiles(host, [], [png(), pdf(), png(`b.png`)], `see `, 4)!
    expect(staged.text).toBe(`see [Image #1] [Image #2]`)
    expect(staged.attachments.map((entry) => entry.kind)).toEqual([`image`, `file`, `image`])
    const dropped = dropDecisionFile(staged.attachments, staged.attachments[0]!.url, {
      notes: `first [Image #1], then [Image #2]`,
      "custom:q": `[Image #2] only`,
    })!
    expect(dropped.attachments).toHaveLength(2)
    expect(dropped.texts).toEqual({ notes: `first , then [Image #1]`, "custom:q": `[Image #1] only` })
    expect(stageDecisionFiles(host, [], [new File([], `empty.png`, { type: `image/png` })], ``, 0)).toBeNull()
  })

  // #EXP-2382: the free text is typed in THE composer (answer mode); its
  // files stage into the card's strip, which the composer shows.
  it(`the composer's files stage into the card; the composer's send answers with them`, () => {
    const onAnswer = renderCard(question)
    render(<TestAnswerComposer />)
    fireEvent.click(screen.getByLabelText(`Which crop?: Other…`))
    expect(screen.getByTestId(`test-answer-composer`).textContent).toContain(`Which crop?`)
    fireEvent.change(screen.getByLabelText(`answer`), { target: { value: `Like ` } })
    const file = png()
    fireEvent.change(screen.getByLabelText(`answer files`), { target: { files: [file] } })
    expect((screen.getByLabelText(`answer`) as HTMLTextAreaElement).value).toBe(`Like [Image #1]`)
    expect(screen.getByTestId(DECISION_CARD_TEST_IDS.attachments)).toBeTruthy()
    fireEvent.click(screen.getByText(`answer send`))
    expect(onAnswer).toHaveBeenCalledWith(expect.objectContaining({ answer: `Like [Image #1]`, files: [file] }))
  })

  it(`the strip's X takes the picture and its marker back out`, () => {
    renderCard(question)
    render(<TestAnswerComposer />)
    fireEvent.click(screen.getByLabelText(`Which crop?: Other…`))
    fireEvent.change(screen.getByLabelText(`answer files`), { target: { files: [png()] } })
    expect((screen.getByLabelText(`answer`) as HTMLTextAreaElement).value).toBe(`[Image #1]`)
    fireEvent.click(screen.getByLabelText(`Remove image`))
    expect((screen.getByLabelText(`answer`) as HTMLTextAreaElement).value).toBe(``)
    expect(screen.queryByTestId(DECISION_CARD_TEST_IDS.attachments)).toBeNull()
  })

  it(`a drop of files on the card stages into the step's field`, () => {
    renderCard(question)
    const card = screen.getByTestId(DECISION_CARD_TEST_IDS.card)
    const dataTransfer = { types: [`Files`], files: [pdf()], dropEffect: `none` }
    fireEvent.dragEnter(card, { dataTransfer })
    expect(card.hasAttribute(`data-dragover`)).toBe(true)
    fireEvent.drop(card, { dataTransfer })
    expect(card.hasAttribute(`data-dragover`)).toBe(false)
    expect(screen.getByText(`spec.pdf`)).toBeTruthy()
  })

  it(`no host = no paperclip; an answered card shows its attachments read-only`, () => {
    renderCard(question, vi.fn(), false)
    expect(screen.queryByTestId(DECISION_CARD_TEST_IDS.attach)).toBeNull()
    resetDecisionDrafts()
    document.body.innerHTML = ``
    renderCard({
      ...question,
      id: `q2`,
      answered: true,
      answer: `Tight`,
      answers: [`Tight`],
      answerAttachments: [
        { id: `a1`, name: `crop.png`, image: true },
        { id: `f1`, name: `spec.pdf`, image: false },
      ],
    } as DecisionRow)
    const strip = screen.getByTestId(DECISION_CARD_TEST_IDS.attachments)
    expect(strip.querySelector(`img`)!.getAttribute(`src`)).toBe(`/api/attachments/a1`)
    expect(strip.textContent).toContain(`spec.pdf`)
    expect(screen.queryByLabelText(`Remove image`)).toBeNull()
  })
})

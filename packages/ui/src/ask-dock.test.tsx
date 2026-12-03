import { fireEvent, render, screen, within } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { resetDecisionDrafts } from "./decision-card"
import { ChatDock } from "./session-chat-view"
import { TooltipProvider } from "./tooltip"

// #EXP-2293 (decision-card.json): THE band holds the waiting asks: the
// front one = THE decision card, open over the composer; the rest folded.

const plan = (id: string, text: string, sessionId: string): SessionChatRow => ({
  type: `plan`,
  id,
  sessionId,
  plan: text,
  questions: [],
  surface: null,
  decision: null,
  fresh: false,
  answers: null,
  feedback: null,
  surfaceData: null,
})

const QUESTION: SessionChatRow = {
  type: `question`,
  id: `q1`,
  sessionId: `root`,
  question: `Which branch?`,
  options: [{ label: `main`, description: null, attachmentId: null }],
  custom: true,
  multi: false,
  surface: null,
  answer: null,
  answers: null,
  surfaceData: null,
  answered: false,
}

const ROWS: SessionChatRow[] = [plan(`p1`, `# Fold the composer\n\n## One\n\nFirst.\n\n## Two\n\nSecond.`, `a`), plan(`p2`, `1. Two`, `b`), QUESTION]

function renderDock(rows = ROWS, props: Partial<Parameters<typeof ChatDock>[0]> = {}) {
  const onDecide = vi.fn()
  const onAnswer = vi.fn()
  const onDismiss = vi.fn()
  const names: Record<string, string> = { a: `Ask dock`, b: `Chat list` }
  render(
    <TooltipProvider>
      <ChatDock
        rows={rows}
        sessionName={(id) => names[id] ?? null}
        renderText={(text) => <p>{text}</p>}
        onDecide={onDecide}
        onAnswer={onAnswer}
        onDismiss={onDismiss}
        asks
        {...props}
      />
    </TooltipProvider>
  )
  return { onDecide, onAnswer, onDismiss }
}

afterEach(() => resetDecisionDrafts())

describe(`ChatDock decision card (#EXP-2293)`, () => {
  it(`the newest ask is the open card; the others are folded DockCards`, () => {
    renderDock()
    const card = screen.getByTestId(`decision-card`)
    expect(card.dataset.cardId).toBe(`q1`)
    expect(card.textContent).toContain(`Needs you · Question`)
    const folded = screen.getAllByTestId(`dock-card`)
    expect(folded.map((row) => row.dataset.id)).toEqual([`p1`, `p2`])
    expect(folded[1]!.textContent).toContain(`Needs you · Plan`)
  })

  it(`pressing a folded ask makes it the open front card; fold folds it`, () => {
    renderDock([ROWS[0]!, QUESTION])
    const row = screen.getByTestId(`dock-card`)
    fireEvent.click(row.querySelector(`button`) ?? row)
    const card = screen.getByTestId(`decision-card`)
    expect(card.dataset.cardId).toBe(`p1`)
    expect(card.textContent).toContain(`Fold the composer`)
    expect(within(card).getByTestId(`decision-card-counter`).textContent).toBe(`1 / 4`)
    fireEvent.click(within(card).getByTestId(`decision-card-fold`))
    // Folded, it leaves the band open for the composer: every ask is a row.
    expect(screen.queryByTestId(`decision-card`)).toBeNull()
    expect(screen.getAllByTestId(`dock-card`).find((row) => row.dataset.id === `p1`)!.textContent).toContain(`3 pages`)
  })

  it(`pages Back and Next; Review approves`, () => {
    const { onDecide } = renderDock([ROWS[0]!])
    const card = screen.getByTestId(`decision-card`)
    expect(within(card).queryByTestId(`decision-card-back`)).toBeNull()
    fireEvent.click(within(card).getByTestId(`decision-card-next`))
    expect(card.textContent).toContain(`First.`)
    fireEvent.click(within(card).getByTestId(`decision-card-next`))
    expect(card.textContent).toContain(`Second.`)
    fireEvent.click(within(card).getByTestId(`decision-card-next`))
    expect(card.textContent).toContain(`Review`)
    fireEvent.click(card.querySelector(`[data-testid="decision-card-approve"] button`)!)
    expect(onDecide).toHaveBeenCalledWith(`p1`, { decision: `approved` })
  })

  it(`a question answers through Send answer; Dismiss dismisses`, () => {
    const { onAnswer, onDismiss } = renderDock([QUESTION])
    const card = screen.getByTestId(`decision-card`)
    const answer = within(card).getByTestId<HTMLButtonElement>(`decision-card-answer`)
    expect(answer.disabled).toBe(true)
    fireEvent.click(within(card).getByRole(`radio`, { name: /main/ }))
    expect(within(card).getByRole(`radio`, { name: /main/ }).querySelector(`[data-slot="radio-dot"]`)).toBeTruthy()
    fireEvent.click(answer)
    expect(onAnswer).toHaveBeenCalledWith(`q1`, { answer: `main`, answers: [`main`] })
    fireEvent.click(within(card).getByTestId(`decision-card-dismiss`))
    expect(onDismiss).toHaveBeenCalledWith(`q1`)
  })

  it(`#EXP-2326: the open card shows the WHOLE long question once, capped; folded = its first line`, () => {
    const long = { ...QUESTION, question: `First line of a long question that goes on and on.\n\nThe second paragraph, only on the open card?` } as SessionChatRow
    renderDock([long])
    const card = screen.getByTestId(`decision-card`)
    const headline = card.querySelector<HTMLElement>(`[data-slot="decision-card-headline"]`)!
    expect(headline.textContent).toContain(`The second paragraph, only on the open card?`)
    expect(headline.className).not.toContain(`truncate`)
    expect(headline.style.maxHeight).toBe(`160px`)
    expect(card.textContent!.split(`The second paragraph`).length).toBe(2)
    fireEvent.click(within(card).getByTestId(`decision-card-fold`))
    const folded = screen.getAllByTestId(`dock-card`).find((row) => row.dataset.id === `q1`)!
    expect(folded.textContent).toContain(`First line of a long question`)
    expect(folded.textContent).not.toContain(`The second paragraph`)
    // The whole folded row unfolds it, its title included.
    fireEvent.click(within(folded).getByText(/First line of a long question/))
    expect(screen.getByTestId(`decision-card`).dataset.cardId).toBe(`q1`)
  })

  it(`nothing waits and no composer: nothing renders`, () => {
    renderDock([])
    expect(screen.queryByTestId(`dock`)).toBeNull()
  })
})

// #EXP-2331 (decision-card.json GENUI STEP): a genui page draws its draft
// read-only under its caption, themed with the pinned version (fetched once).
describe(`ChatDock genui page (#EXP-2331)`, () => {
  it(`draws the draft frame with the pinned design system's caption and loads its document`, async () => {
    const { DesignSystemDocumentProvider } = await import(`./genui-page`)
    const load = vi.fn(async () => ({ format: 1, theme: { extends: `exponential` }, density: `compact` }) as never)
    const row: SessionChatRow = {
      ...plan(`g1`, `## Draft\n\nThe screen.`, `a`),
      title: `Drafts`,
      pages: [
        {
          title: `Draft`,
          text: `The screen.`,
          pictures: [],
          questionId: null,
          genui: {
            surface: { version: `1.0`, root: { id: `b`, component: `Button`, props: { label: `Ship it` } }, data: null },
            designSystem: { id: `ds-1`, name: `Acme`, version: 3 },
          },
        },
      ],
    } as SessionChatRow
    render(
      <TooltipProvider>
        <DesignSystemDocumentProvider value={{ load }}>
          <ChatDock rows={[row]} sessionName={() => null} renderText={(text) => <p>{text}</p>} onDecide={vi.fn()} onAnswer={vi.fn()} onDismiss={vi.fn()} asks />
        </DesignSystemDocumentProvider>
      </TooltipProvider>
    )
    const frame = screen.getByTestId(`plan-card-genui`)
    expect(within(frame).getByText(`Draft · Acme v3`)).toBeTruthy()
    expect(await within(frame).findByText(`Ship it`)).toBeTruthy()
    expect(load).toHaveBeenCalledWith(`ds-1`, 3)
  })
})

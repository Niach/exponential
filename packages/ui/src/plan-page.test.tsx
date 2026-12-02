import { fireEvent, render, screen, within } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { resetDecisionDrafts } from "./decision-card"
import { PLAN_PAGE_TEST_IDS } from "@exp/domain-contract/plan-page"
import { chatAskRow } from "@exp/domain-contract/session-tree"
import { PlanPage } from "./plan-page"
import { PlanPageSpecimen } from "./plan-page-specimen"
import { TooltipProvider } from "./tooltip"

describe(`PlanPage`, () => {
  afterEach(() => resetDecisionDrafts())

  it(`#EXP-2293 wide: the outline lists every step (the pages, then Review), no Stepper (#EXP-2301), Next in the footer`, () => {
    render(
      <TooltipProvider>
        <PlanPageSpecimen />
      </TooltipProvider>
    )
    const outline = screen.getByTestId(PLAN_PAGE_TEST_IDS.outline)
    const rows = within(outline).getAllByRole(`button`)
    expect(rows.at(-1)!.textContent).toBe(`Review`)
    expect(rows[0]!.getAttribute(`aria-current`)).toBe(`step`)
    expect(document.querySelector(`[data-slot=decision-stepper]`)).toBeNull()
    expect(document.querySelector(`[data-slot=plan-questions-rail]`)).toBeNull()
    fireEvent.click(screen.getByTestId(`decision-card-next`))
    expect(within(outline).getAllByRole(`button`)[1]!.getAttribute(`aria-current`)).toBe(`step`)
    fireEvent.click(rows.at(-1)!)
    expect(screen.getByTestId(`decision-card-notes`)).toBeTruthy()
  })

  it(`a narrow body drops the outline column; the Stepper collapses to one line`, () => {
    const measured = vi.spyOn(HTMLElement.prototype, `getBoundingClientRect`).mockReturnValue({ width: 500 } as DOMRect)
    render(<PlanPageSpecimen />)
    expect(screen.queryByTestId(PLAN_PAGE_TEST_IDS.outline)).toBeNull()
    expect(document.querySelector(`[data-slot=decision-stepper]`)!.textContent).toMatch(/^Step 1 of \d+ · /)
    measured.mockRestore()
  })

  it(`phone: no outline, the collapsed Stepper, no notes field before Review`, () => {
    render(<PlanPageSpecimen size="phone" />)
    expect(screen.queryByTestId(PLAN_PAGE_TEST_IDS.outline)).toBeNull()
    expect(document.querySelector(`[data-slot=decision-stepper]`)!.textContent).toMatch(/^Step 1 of /)
    expect(screen.queryByTestId(`dock-card`)).toBeNull()
    expect(document.querySelector(`textarea`)).toBeNull()
  })

  it(`shows a placeholder for an upload ref that has not landed`, () => {
    const row = chatAskRow({
      id: `pending`, sessionId: `s`, authorKind: `agent`, authorId: null, body: ``,
      card: { kind: `plan`, plan: `## Screens\n\nPreview: ![Team menu](upload:web-team-menu)\n\n![One](upload:one)\n\n![Two](upload:two)`, questions: [] },
      answeredAt: null, consumedAt: null, createdAt: new Date(0).toISOString(), authorSessionId: `s`,
    }) as Extract<ReturnType<typeof chatAskRow>, { type: `plan` }>
    render(<PlanPage row={row} mobile={false} renderText={(text) => <p>{text}</p>} busy={false} />)
    expect(screen.getByText(`Picture upload pending: One`)).toBeTruthy()
  })

  it(`a picture inside the prose (mid-sentence) opens THE lightbox, never the renderer's own preview`, () => {
    const plan = `## A\n\nThe bar ![bar](/api/attachments/a) counts.\n\n![one](/api/attachments/b)\n\n![two](/api/attachments/c)`
    const row = chatAskRow({
      id: `m`,
      sessionId: `s`,
      authorKind: `agent`,
      authorId: null,
      body: ``,
      card: { kind: `plan`, plan, questions: [] },
      answeredAt: null,
      consumedAt: null,
      createdAt: new Date(0).toISOString(),
      authorSessionId: `s`,
    }) as Extract<ReturnType<typeof chatAskRow>, { type: `plan` }>
    const ownPreview = vi.fn()
    // The renderer's own image preview (FeedText's) sits on the picture.
    const renderText = (text: string) => (
      <p>
        {text.split(/(!\[[^\]]*\]\([^)]*\))/).map((part, at) => {
          const picture = /^!\[([^\]]*)\]\(([^)]*)\)$/.exec(part)
          return picture ? <img key={at} alt={picture[1]} src={picture[2]} onClick={ownPreview} /> : part
        })}
      </p>
    )
    render(<PlanPage row={row} mobile={false} renderText={renderText} busy={false} />)
    fireEvent.click(screen.getByAltText(`bar`))
    expect(ownPreview).not.toHaveBeenCalled()
    expect(within(screen.getByRole(`dialog`)).getByAltText(`bar`)).toBeTruthy()
  })
})

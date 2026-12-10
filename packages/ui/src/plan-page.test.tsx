import { fireEvent, render, screen, within } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { resetDecisionDrafts } from "./decision-card"
import { decisionPagesOf, type DecisionRow } from "./decision-card"
import { PLAN_PAGE_TEST_IDS } from "@exp/domain-contract/plan-page"
import { chatAskRow } from "@exp/domain-contract/session-tree"
import { PlanPage } from "./plan-page"
import { Mosaic } from "./picture-group"
import { PlanPageSpecimen } from "./plan-page-specimen"
import { TooltipProvider } from "./tooltip"

describe(`PlanPage`, () => {
  afterEach(() => resetDecisionDrafts())

  it(`preserves unresolved pictures on paged cards for placeholder rendering`, () => {
    const row = {
      type: `plan`, plan: ``, title: `Screens`, questions: [],
      pages: [{ title: `Screens`, text: null, pictures: [{ label: `web-team-menu`, attachmentId: null }], questionId: null }],
    } as unknown as DecisionRow
    expect(decisionPagesOf(row)[0]?.text).toBe(`![web-team-menu](upload:web-team-menu)`)
  })

  // #EXP-2374 (plan-card.json `pages`): a page's own view, unshown pictures, failed loads.
  const pagedRow = (card: Record<string, unknown>) =>
    chatAskRow({
      id: `m`,
      sessionId: `s`,
      authorKind: `agent`,
      authorId: null,
      body: ``,
      card: { kind: `plan`, plan: ``, questions: [], ...card } as never,
      answeredAt: null,
      consumedAt: null,
      createdAt: new Date(0).toISOString(),
      authorSessionId: `s`,
    }) as Extract<ReturnType<typeof chatAskRow>, { type: `plan` }>

  it(`#EXP-2374: a page's surface paints under its text on the plan page`, () => {
    const view = { version: `1.0`, root: { id: `s`, component: `Stack`, children: [{ id: `t`, component: `Text`, props: { text: `Drawn view` } }] } }
    const row = pagedRow({ title: `Views`, pages: [{ title: `Draft`, text: `The draft.`, pictures: [], surface: view, question: null }] })
    expect(row.pages![0]!.surface).toMatchObject(view)
    render(
      <TooltipProvider>
        <PlanPage row={row} mobile={false} renderText={(text) => <p>{text}</p>} busy={false} />
      </TooltipProvider>
    )
    expect(screen.getByText(`Drawn view`)).toBeTruthy()
  })

  it(`#EXP-2374: a page holding only a surface keeps its step`, () => {
    const view = { version: `1.0`, root: { id: `s`, component: `Stack`, children: [] } }
    const row = pagedRow({ pages: [{ title: null, text: `One`, pictures: [], question: null }, { title: null, text: null, pictures: [], surface: view, question: null }] })
    expect(decisionPagesOf(row).map((page) => !!page.surface)).toEqual([false, true])
  })

  it(`#EXP-2374: a declared picture no page shows joins the first page (a legacy card reads paged)`, () => {
    const row = pagedRow({ plan: `## Architecture\n\nThe loop.`, pictures: [{ label: `architecture`, attachmentId: `a1`, width: null, height: null }] })
    expect(decisionPagesOf(row)[0]?.text).toBe(`The loop.\n\n![architecture](/api/attachments/a1)`)
  })

  it(`#EXP-2374: a picture whose load fails says so (never an empty frame)`, () => {
    render(<Mosaic pictures={[{ src: `/api/attachments/gone`, alt: `web-gone` }, { src: `upload:web-later`, alt: `web-later` }]} />)
    fireEvent.error(document.querySelector(`img[src="/api/attachments/gone"]`)!)
    expect(screen.getByText(`Picture failed to load: web-gone`)).toBeTruthy()
    expect(screen.getByText(`Picture upload pending: web-later`)).toBeTruthy()
  })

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

  it(`#EXP-2667: a page's question sits in the pinned footer (never in the scrolling step); a page without one shows only the controls`, () => {
    const question = { id: `q1`, prompt: `Which layout?`, multi: false, custom: true, options: [{ label: `Rail` }, { label: `Footer` }] }
    const row = pagedRow({
      title: `Layout`,
      pages: [
        { title: `Intro`, text: `No question here.`, pictures: [], question: null },
        { title: `Pick`, text: `Choose one.`, pictures: [], question },
      ],
    })
    render(
      <TooltipProvider>
        <PlanPage row={row} mobile={false} renderText={(text) => <p>{text}</p>} busy={false} />
      </TooltipProvider>
    )
    const footer = document.querySelector(`[data-slot=plan-footer]`)!
    expect(footer.querySelector(`[data-slot=plan-footer-question]`)).toBeNull()
    expect(within(footer as HTMLElement).getByTestId(`decision-card-next`)).toBeTruthy()
    // THE pinned foot: the controls end beside the Assistant FAB wherever the column runs into its corner.
    expect(footer.querySelector(`.fab-foot [data-testid=decision-card-next]`)).toBeTruthy()
    expect((footer as HTMLElement).style.getPropertyValue(`--fab-foot-inset`)).toMatch(/px$/)
    fireEvent.click(screen.getByTestId(`decision-card-next`))
    const asked = footer.querySelector(`[data-slot=plan-footer-question]`) as HTMLElement
    expect(within(asked).getByText(`Which layout?`)).toBeTruthy()
    expect(within(asked).getByText(`Footer`)).toBeTruthy()
    const document_ = screen.getByTestId(PLAN_PAGE_TEST_IDS.document)
    expect(within(document_).getByText(`Choose one.`)).toBeTruthy()
    expect(within(document_).queryByText(`Which layout?`)).toBeNull()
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

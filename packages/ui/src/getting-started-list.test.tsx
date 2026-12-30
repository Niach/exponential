import { fireEvent, render, screen } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"
import spec from "@exp/domain-contract/fixtures/getting-started.json"

import { GettingStartedList, gettingStartedRowTestId } from "./getting-started-list"

// EXP-1270: the block's face draws the model's entries as they come, in the
// fixture's words: the band (title, progress, Docs), one row per entry in
// order — the ONE next row expanded with its why and cta, the optional rows
// plain with a chevron, the done rows folded; after the path the work leads.

const CASE = spec.cases.find((entry) => entry.name.startsWith(`no GitHub: a repository`))!
const WORK = spec.cases.find((entry) => entry.name.startsWith(`the first issue finishes`))!
const NEXT = spec.steps.find((step) => step.key === `issue`)!

type ListProps = Parameters<typeof GettingStartedList>[0]

function renderList(props: Partial<ListProps> = {}, from: (typeof spec.cases)[number] = CASE) {
  return render(
    <GettingStartedList
      entries={from.expected.entries as ListProps[`entries`]}
      done={from.expected.done}
      total={from.expected.total}
      progress={from.expected.progress}
      {...props}
    />
  )
}

const rowIds = () =>
  [...document.querySelectorAll(`[data-slot=getting-started-row]`)].map((row) => row.getAttribute(`data-testid`))
const idsOf = (from: (typeof spec.cases)[number], ...groups: string[]) =>
  from.expected.entries.filter((entry) => groups.includes(entry.group)).map((entry) => gettingStartedRowTestId(entry.key))

describe(`GettingStartedList`, () => {
  it(`draws the band and the open rows, the done ones folded until asked`, () => {
    renderList()
    const block = screen.getByTestId(spec.testIds.block)
    expect(block.style.maxWidth).toBe(`${spec.maxWidth}px`)
    expect(screen.getByText(spec.title)).toBeTruthy()
    expect(screen.getByText(CASE.expected.progress)).toBeTruthy()
    const docs = screen.getByTestId(spec.testIds.docs)
    expect(docs.getAttribute(`href`)).toBe(spec.docs.url)
    expect(docs.textContent).toBe(spec.docs.label)
    expect(rowIds()).toEqual(idsOf(CASE, `path`, `optional`))
    expect(screen.getByTestId(spec.testIds.optional).textContent).toBe(spec.optionalLabel)

    const completed = screen.getByTestId(spec.testIds.completed)
    expect(completed.textContent).toBe(`4 completed`)
    expect(completed.getAttribute(`aria-expanded`)).toBe(`false`)
    fireEvent.click(completed)
    expect(completed.getAttribute(`aria-expanded`)).toBe(`true`)
    expect(rowIds()).toEqual(idsOf(CASE, `path`, `optional`, `done`))
    const board = screen.getByTestId(gettingStartedRowTestId(`board`))
    expect(board.getAttribute(`data-done`)).toBe(`true`)
    expect(board.querySelector(`[aria-label=Done]`)).toBeTruthy()
  })

  it(`expands the ONE next row, chevrons the rest`, () => {
    renderList()
    const next = screen.getByTestId(gettingStartedRowTestId(`issue`))
    expect(next.getAttribute(`data-next`)).toBe(`true`)
    expect(next.textContent).toContain(NEXT.title)
    expect(next.textContent).toContain(spec.nextLabel)
    expect(next.textContent).toContain(NEXT.why)
    expect(screen.getByTestId(spec.testIds.cta).textContent).toBe(NEXT.cta)
    expect(next.style.paddingTop).toBe(`${spec.row.expandedPadding}px`)
    expect(document.querySelectorAll(`[data-next=true]`)).toHaveLength(1)
    expect(document.querySelectorAll(`[data-testid=${spec.testIds.cta}]`)).toHaveLength(1)

    const widget = screen.getByTestId(gettingStartedRowTestId(`widget`))
    expect(widget.textContent).toBe(`Feedback widget`)
    expect(widget.style.minHeight).toBe(`${spec.row.height}px`)
    // No numbers, no descriptions on an optional row.
    expect(widget.textContent).not.toMatch(/\d/)
  })

  it(`a click hands the row's key back: done rows, the next row and its button`, () => {
    const onSelect = vi.fn()
    renderList({ onSelect })
    fireEvent.click(screen.getByTestId(spec.testIds.completed))
    fireEvent.click(screen.getByTestId(gettingStartedRowTestId(`repository`)))
    fireEvent.click(screen.getByTestId(gettingStartedRowTestId(`widget`)))
    fireEvent.click(screen.getByTestId(gettingStartedRowTestId(`issue`)))
    fireEvent.click(screen.getByTestId(spec.testIds.cta))
    expect(onSelect.mock.calls).toEqual([[`repository`], [`widget`], [`issue`], [`issue`]])
  })

  it(`#EXP-2973: leads with the first issue and its one button once the path is done`, () => {
    const onOpen = vi.fn()
    renderList({ work: { kind: `issue`, title: `Fix the login`, onOpen } }, WORK)
    const work = screen.getByTestId(spec.testIds.work)
    expect(work.textContent).toBe(`Fix the login${spec.workRows.issue.label}${spec.workRows.issue.cta}`)
    expect(document.querySelectorAll(`[data-next=true]`)).toHaveLength(0)
    fireEvent.click(screen.getByTestId(spec.testIds.cta))
    expect(onOpen).toHaveBeenCalledTimes(1)
  })

  it(`#EXP-2973: the work row without a title is its label alone`, () => {
    renderList({ work: { kind: `session`, title: null } }, WORK)
    expect(screen.getByTestId(spec.testIds.work).textContent).toBe(
      `${spec.workRows.session.label}${spec.workRows.session.cta}`
    )
  })

  it(`#EXP-2973: no count and no meter without a path`, () => {
    const joined = spec.cases.find((entry) => entry.expected.total === 0)!
    renderList({}, joined)
    expect(document.querySelector(`[data-part=band]`)!.textContent).toBe(`${spec.title}${spec.docs.label}`)
    expect(document.querySelector(`[role=progressbar]`)).toBeNull()
  })

  it(`phones: taller rows, full width, Docs as an icon button`, () => {
    const phone = spec.cases.find((entry) => entry.platform === `phone`)!
    renderList({ phone: true }, phone)
    expect(screen.getByTestId(spec.testIds.block).style.maxWidth).toBe(``)
    const docs = screen.getByTestId(spec.testIds.docs)
    expect(docs.getAttribute(`aria-label`)).toBe(spec.docs.label)
    expect(docs.textContent).toBe(``)
    expect(
      screen.getByTestId(gettingStartedRowTestId(`repository`)).style.minHeight
    ).toBe(`${spec.row.heightPhone}px`)
  })
})

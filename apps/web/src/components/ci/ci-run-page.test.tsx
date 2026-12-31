import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { CI_RUN_SPECIMEN, CI_RUN_TEST_IDS } from "@exp/domain-contract/ci-run"

const mocks = vi.hoisted(() => ({ isMobile: false }))
vi.mock(`@/lib/collections`, () => ({ pullRequestCollection: { get: () => undefined } }))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useIsMobile: () => mocks.isMobile,
}))

import { ciRunSpecimenModel, CiRunView } from "@/components/ci/ci-run-page"

// #EXP-2997: Go to line, through the real surface.
const scrolled: string[] = []
beforeEach(() => {
  mocks.isMobile = false
  scrolled.length = 0
  Element.prototype.scrollIntoView = function (this: Element) {
    scrolled.push(this.getAttribute(`data-xui-id`) ?? ``)
  }
})
afterEach(cleanup)

const view = (over: Partial<Parameters<typeof CiRunView>[0]> = {}) => (
  <CiRunView
    model={ciRunSpecimenModel()}
    requestedJob="j2"
    log={CI_RUN_SPECIMEN.log}
    now={CI_RUN_SPECIMEN.now}
    onSelectJob={() => undefined}
    onRerun={() => undefined}
    onRerunAll={() => undefined}
    onCancel={() => undefined}
    onFirst={() => undefined}
    onOpenExternal={() => undefined}
    {...over}
  />
)
const marked = (root: HTMLElement) => Array.from(root.querySelectorAll(`.xui-LogLines-line[data-xs~="selected"]`), (line) => line.textContent)

describe(`CI run: Go to line (#EXP-2997)`, () => {
  it(`wide: the log scrolls in, on every press`, () => {
    const onSelectJob = vi.fn()
    render(view({ onSelectJob }))
    fireEvent.click(screen.getByRole(`button`, { name: `Go to line 6` }))
    expect(scrolled).toEqual([`${CI_RUN_TEST_IDS.log}.j2`])
    fireEvent.click(screen.getByRole(`button`, { name: `Go to line 6` }))
    expect(scrolled).toHaveLength(2)
    expect(onSelectJob).not.toHaveBeenCalled()
  })

  it(`a phone drills into the job at the line`, () => {
    mocks.isMobile = true
    const onSelectJob = vi.fn()
    const { container, rerender } = render(view({ onSelectJob }))
    fireEvent.click(screen.getByRole(`button`, { name: `Go to line 6` }))
    expect(onSelectJob).toHaveBeenCalledWith(`j2`)
    rerender(view({ onSelectJob, jobOpen: true }))
    expect(screen.queryByRole(`button`, { name: `Go to line 6` })).toBeNull()
    expect(container.textContent).toContain(`AssertionError: expected 'conflict' to be 'composed'`)
    expect(marked(container)).toHaveLength(1)
    expect(marked(container)[0]).toContain(`AssertionError`)
  })
})

// Release train 2026-10-23 (N-12 F1 + F2): THE Dock's band on a phone and
// the open sheet's id when its card vanishes (fixtures/dock.json).
import { act, render, screen } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { dockRows, type DockSource } from "@exp/domain-contract/dock"
import { Dock, DOCK_TIMING, markDockOpen } from "./dock"

const queued = (count: number): DockSource => ({
  kind: `queued`,
  messages: Array.from({ length: count }, (_, index) => ({ id: `m${index}`, text: `Message ${index}` })),
})

type Observed = { callback: () => void; targets: Element[]; disconnected: boolean }
const observers: Observed[] = []

beforeEach(() => {
  observers.length = 0
  vi.stubGlobal(
    `ResizeObserver`,
    class {
      entry: Observed
      constructor(callback: () => void) {
        this.entry = { callback, targets: [], disconnected: false }
        observers.push(this.entry)
      }
      observe(target: Element) {
        this.entry.targets.push(target)
      }
      unobserve() {}
      disconnect() {
        this.entry.disconnected = true
      }
    }
  )
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe(`Dock band (phone)`, () => {
  it(`stays mounted with no cards on a phone and re-measures when a card arrives`, () => {
    const onHeight = vi.fn()
    const props = { openId: null, onOpenChange: vi.fn(), renderSheet: () => null, onHeight, phoneClearance: true }
    const { rerender } = render(<Dock rows={[]} {...props} />)
    expect(screen.getByTestId(`dock`).dataset.mode).toBe(`none`)
    expect(onHeight).toHaveBeenCalledTimes(1)
    rerender(<Dock rows={dockRows([queued(1)])} {...props} />)
    expect(screen.getByTestId(`dock`).dataset.mode).toBe(`single`)
    const band = screen.getByTestId(`dock`)
    const live = observers.filter((entry) => !entry.disconnected && entry.targets.includes(band))
    expect(live).toHaveLength(1)
    const before = onHeight.mock.calls.length
    act(() => live[0]!.callback())
    expect(onHeight.mock.calls.length).toBe(before + 1)
  })

  it(`is absent with no cards, no composer and no phone clearance, and reports 0`, () => {
    const onHeight = vi.fn()
    render(<Dock rows={[]} openId={null} onOpenChange={vi.fn()} renderSheet={() => null} onHeight={onHeight} />)
    expect(screen.queryByTestId(`dock`)).toBeNull()
    expect(onHeight).toHaveBeenLastCalledWith(0)
  })
  // #EXP-2379 (decision-card.json BAND BOUNDS): the band never grows past
  // its box's top (the screen header); the open card's body gives way.
  it(`is bounded by its box's top and lets the front card shrink`, () => {
    render(
      <Dock rows={[]} openId={null} onOpenChange={vi.fn()} renderSheet={() => null} phoneClearance front={<section data-testid="front" />} />
    )
    const band = screen.getByTestId(`dock`)
    expect(band.className).toMatch(/\bmax-h-full\b/)
    expect(band.className).toMatch(/\bflex-col\b/)
    expect((band.firstElementChild as HTMLElement).className).toMatch(/\bmin-h-0\b/)
  })
})

describe(`Dock open sheet`, () => {
  it(`forgets the open id when its card vanishes, so a returning card stays closed`, () => {
    const onOpenChange = vi.fn()
    const props = { onOpenChange, renderSheet: () => <p>sheet</p> }
    const { rerender } = render(<Dock rows={dockRows([queued(2)])} openId="queued" {...props} />)
    expect(screen.getByTestId(`dock-sheet`)).toBeTruthy()
    expect(onOpenChange).not.toHaveBeenCalled()
    rerender(<Dock rows={[]} openId="queued" {...props} />)
    expect(onOpenChange).toHaveBeenCalledWith(null)
  })
})

// #EXP-1538 (dock.json LOCAL FIRST): a card present when the view opens
// draws in the first frame and enters with `motion.enter`.
describe(`Dock local first`, () => {
  const props = { openId: null, onOpenChange: vi.fn(), renderSheet: () => null }

  it(`a card present on mount enters with motion.enter, rising stack.gap`, () => {
    render(<Dock rows={dockRows([queued(1)])} {...props} />)
    const card = screen.getByTestId(`dock-card`)
    expect(card.className).toContain(`motion-enter`)
    expect(card.className).toContain(`slide-in-from-bottom-1.5`)
  })

  it(`measures open → visible once, on the first render that holds a card`, () => {
    performance.clearMarks()
    performance.clearMeasures()
    markDockOpen()
    const { rerender } = render(<Dock rows={[]} {...props} composer={<p>composer</p>} />)
    expect(performance.getEntriesByName(DOCK_TIMING.measure)).toHaveLength(0)
    rerender(<Dock rows={dockRows([queued(1)])} {...props} composer={<p>composer</p>} />)
    expect(performance.getEntriesByName(DOCK_TIMING.measure)).toHaveLength(1)
    rerender(<Dock rows={dockRows([queued(2)])} {...props} composer={<p>composer</p>} />)
    expect(performance.getEntriesByName(DOCK_TIMING.measure)).toHaveLength(1)
  })
})

// #EXP-2443 (dock.json SHEET AREA): a sheet opened under a holding region
// (THE Assistant widget's body) is drawn INSIDE that region, never as a
// page-wide portal; its scrim and Escape close it.
describe(`DockSheet in a sheet area`, () => {
  it(`portals into the area, closes on the scrim and Escape`, async () => {
    const { DockSheet, DockSheetArea } = await import(`./dock`)
    const area = document.createElement(`div`)
    document.body.append(area)
    const onOpenChange = vi.fn()
    const row = { id: `watches`, icon: `ui-clock`, tint: `muted`, label: `Waiting on`, caption: null } as const
    render(
      <DockSheetArea.Provider value={area}>
        <DockSheet row={row} open onOpenChange={onOpenChange}>
          <p>Body</p>
        </DockSheet>
      </DockSheetArea.Provider>
    )
    const sheet = screen.getByRole(`dialog`, { name: `Waiting on` })
    expect(area.contains(sheet)).toBe(true)
    expect(sheet.textContent).toContain(`Body`)
    act(() => {
      sheet.dispatchEvent(new KeyboardEvent(`keydown`, { key: `Escape`, bubbles: true }))
    })
    expect(onOpenChange).toHaveBeenCalledWith(false)
    act(() => {
      ;(area.querySelector(`[aria-hidden]`) as HTMLElement).click()
    })
    expect(onOpenChange).toHaveBeenCalledTimes(2)
    area.remove()
  })
})

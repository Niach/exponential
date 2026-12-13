import { act, cleanup, fireEvent, render, screen } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { GenuiTabs } from "./genui-tabs"

// #EXP-2696: THE genUI Tabs host: the headers, the counts, the stamped
// `data-value` / test ids, change, close, new and a strict host's snap-back.

afterEach(cleanup)

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as never

const tabs = [
  { value: `a`, label: `Alpha`, testId: `tab-a` },
  { value: `b`, label: `Beta`, count: 3 },
]

describe(`GenuiTabs`, () => {
  it(`draws the headers with their counts and stamps data-value + test ids`, () => {
    render(<GenuiTabs surfaceId="t1" tabs={tabs} value="a" onChange={() => {}} data-testid="row" />)
    const headers = screen.getAllByRole(`tab`)
    expect(headers.map((h) => h.textContent)).toEqual([`Alpha`, `Beta3`])
    expect(headers.map((h) => h.getAttribute(`data-value`))).toEqual([`a`, `b`])
    expect(screen.getByTestId(`tab-a`).getAttribute(`aria-selected`)).toBe(`true`)
  })

  it(`reports a change, a close and the +`, async () => {
    const onChange = vi.fn()
    const onClose = vi.fn()
    const onNew = vi.fn()
    render(<GenuiTabs surfaceId="t2" tabs={tabs} value="a" onChange={onChange} closable="always" onClose={onClose} onNew={onNew} />)
    await act(async () => void fireEvent.mouseDown(screen.getAllByRole(`tab`)[1]!, { button: 0 }))
    expect(onChange).toHaveBeenCalledWith(`b`)
    await act(async () => void fireEvent.click(screen.getAllByRole(`button`, { name: /close/i })[0]!))
    expect(onClose).toHaveBeenCalledWith(`a`)
    await act(async () => void fireEvent.click(screen.getByRole(`button`, { name: /new/i })))
    expect(onNew).toHaveBeenCalled()
  })

  it(`strict: a press the host does not take snaps back`, async () => {
    render(<GenuiTabs surfaceId="t3" tabs={tabs} value="a" onChange={() => {}} strict />)
    await act(async () => void fireEvent.mouseDown(screen.getAllByRole(`tab`)[1]!, { button: 0 }))
    await act(async () => void (await new Promise((r) => setTimeout(r, 5))))
    expect(screen.getAllByRole(`tab`)[0]!.getAttribute(`aria-selected`)).toBe(`true`)
  })
})

describe(`GenuiTabs host hooks`, () => {
  it(`reports a press on the ALREADY active tab (onReselect), never a fresh pick`, async () => {
    const onReselect = vi.fn()
    const onChange = vi.fn()
    render(<GenuiTabs surfaceId="t4" tabs={tabs} value="a" onChange={onChange} onReselect={onReselect} />)
    const [a, b] = screen.getAllByRole(`tab`)
    await act(async () => {
      fireEvent.mouseDown(a!, { button: 0 })
      fireEvent.click(a!, { detail: 1 })
    })
    expect(onReselect).toHaveBeenCalledWith(`a`)
    onReselect.mockClear()
    await act(async () => {
      fireEvent.mouseDown(b!, { button: 0 })
      fireEvent.click(b!, { detail: 1 })
    })
    expect(onChange).toHaveBeenCalledWith(`b`)
    expect(onReselect).not.toHaveBeenCalled()
  })

  it(`stamps attrs, the +'s test id, and draws a host glyph`, () => {
    render(
      <GenuiTabs
        surfaceId="t5"
        tabs={[{ value: `a`, label: `Alpha`, icon: `lead:a`, attrs: { "data-menu": `x` } }]}
        glyphs={{ "lead:a": <i data-testid="lead-a" /> }}
        value="a"
        onChange={() => {}}
        onNew={() => {}}
        newTestId="plus"
      />
    )
    expect(screen.getByRole(`tab`).getAttribute(`data-menu`)).toBe(`x`)
    expect(screen.getByTestId(`plus`).getAttribute(`aria-label`)).toBe(`New tab`)
    expect(screen.getByRole(`tab`).querySelector(`[data-testid="lead-a"]`)).not.toBeNull()
  })
})

import { render, screen } from "@testing-library/react"
import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/new-composer.json"
import { PhoneComposerStage } from "@/components/new-composer/phone-composer-stage"

// #EXP-2696 plan v4 (new-composer.json PRESENTATION): a phone docks a chat
// tab as a sheet (as tall as its content, rounded top) and grows it into
// the full-screen page for the Issue tab, over `motion.presentMs`.

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as never

const panel = () => screen.getByTestId(`phone-composer-panel`)

describe(`PhoneComposerStage`, () => {
  it(`opened full screen, the first shrink starts from the page's height`, () => {
    const { rerender } = render(
      <PhoneComposerStage full>
        <div>composer</div>
      </PhoneComposerStage>
    )
    rerender(
      <PhoneComposerStage full={false}>
        <div>composer</div>
      </PhoneComposerStage>
    )
    // jsdom measures 0: the measured height replaces 100% (never `auto`).
    expect(panel().style.height).toBe(`0px`)
  })

  it(`a sheet: bottom-anchored, rounded top, a grab handle, no page header`, () => {
    render(
      <PhoneComposerStage full={false} header={<div data-testid="header" />}>
        <div>composer</div>
      </PhoneComposerStage>
    )
    expect(panel().getAttribute(`data-presentation`)).toBe(`sheet`)
    expect(panel().className).toContain(`bottom-0`)
    expect(panel().className).toContain(`rounded-t-2xl`)
    expect(screen.queryByTestId(`header`)).toBeNull()
  })

  it(`full screen: fills the stage, the page header on top`, () => {
    render(
      <PhoneComposerStage full header={<div data-testid="header" />}>
        <div>composer</div>
      </PhoneComposerStage>
    )
    expect(panel().getAttribute(`data-presentation`)).toBe(`fullscreen`)
    expect(panel().style.height).toBe(`100%`)
    expect(screen.getByTestId(`header`)).toBeTruthy()
  })

  it(`switching animates height and corners over motion.presentMs (reduced motion: none)`, () => {
    const { rerender } = render(
      <PhoneComposerStage full={false}>
        <div>composer</div>
      </PhoneComposerStage>
    )
    expect(panel().style.transitionDuration).toBe(`${fixture.motion.presentMs}ms`)
    expect(panel().className).toContain(`transition-[height,border-radius]`)
    expect(panel().style.transitionProperty).toBe(``)
    expect(panel().className).toContain(`motion-reduce:transition-none`)
    rerender(
      <PhoneComposerStage full>
        <div>composer</div>
      </PhoneComposerStage>
    )
    expect(panel().style.height).toBe(`100%`)
    rerender(
      <PhoneComposerStage full={false}>
        <div>composer</div>
      </PhoneComposerStage>
    )
    // Back to the measured content height (jsdom measures 0).
    expect(panel().style.height).toBe(`0px`)
  })
})

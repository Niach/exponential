import { render } from "@testing-library/react"
import { describe, expect, it } from "vitest"

import { ExponentialLogo } from "./exponential-logo"

const svgOf = (container: HTMLElement) => container.querySelector(`svg`)!

describe(`ExponentialLogo`, () => {
  it(`draws at the asked size and takes a className`, () => {
    const { container } = render(<ExponentialLogo size={32} className="mr-2" />)
    const svg = svgOf(container)
    expect(svg.getAttribute(`width`)).toBe(`32`)
    expect(svg.getAttribute(`height`)).toBe(`32`)
    expect(svg.getAttribute(`viewBox`)).toBe(`0 0 100 100`)
    expect(svg.getAttribute(`class`)).toBe(`mr-2`)
  })

  it(`fills the mark dark by default and with the text color on light`, () => {
    const { container, rerender } = render(<ExponentialLogo />)
    expect(svgOf(container).querySelector(`path`)!.getAttribute(`fill`))
      .toBe(`#222326`)
    rerender(<ExponentialLogo variant="light" />)
    expect(svgOf(container).querySelector(`path`)!.getAttribute(`fill`))
      .toBe(`currentColor`)
  })

  it(`#EXP-1876: wears the sheen (--sheen-from → --sheen-to, top → bottom)`, () => {
    const { container } = render(<ExponentialLogo variant="light" sheen />)
    const svg = svgOf(container)
    const gradient = svg.querySelector(`linearGradient`)!
    expect(svg.querySelector(`path`)!.getAttribute(`fill`)).toBe(`url(#${gradient.id})`)
    expect([gradient.getAttribute(`y1`), gradient.getAttribute(`y2`)]).toEqual([`0`, `1`])
    expect([...gradient.querySelectorAll(`stop`)].map((s) => (s as SVGStopElement).style.stopColor)).toEqual([`var(--sheen-from)`, `var(--sheen-to)`])
  })
})

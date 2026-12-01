import { fireEvent, render, screen } from "@testing-library/react"
import { describe, expect, it } from "vitest"

import { Composer, ComposerSubmit, ComposerTool } from "./composer"

// EXP-698/EXP-961: the ONE composer card — comments, steering, support
// replies and the chat launcher all render this chrome.

const card = (container: HTMLElement) =>
  container.querySelector(`[data-slot="composer"]`)!

describe(`Composer`, () => {
  it(`stacks the leading row, the strip, the field and the tool row`, () => {
    const { container } = render(
      <Composer
        leading={<span>Reply</span>}
        strip={<span>one.png</span>}
        tools={<ComposerTool aria-label="Attach" />}
        submit={<ComposerSubmit />}
      >
        <textarea aria-label="Message" />
      </Composer>
    )
    expect(screen.getByText(`Reply`)).toBeTruthy()
    expect(screen.getByText(`one.png`)).toBeTruthy()
    expect(screen.getByLabelText(`Message`)).toBeTruthy()
    expect(screen.getByRole(`button`, { name: `Attach` })).toBeTruthy()
    // The tool row is the field's SIBLING, not part of its row.
    const field = screen.getByLabelText(`Message`)
    const tools = screen.getByRole(`button`, { name: `Attach` })
    expect(tools.closest(`[data-slot="composer"]`)).toBe(card(container))
    expect(field.parentElement).toBe(card(container))
  })

  it(`puts the tools and the submit on the field's own row when inline`, () => {
    render(
      <Composer
        inline
        tools={<ComposerTool aria-label="Attach" />}
        submit={<ComposerSubmit />}
      >
        <textarea aria-label="Message" />
      </Composer>
    )
    const row = screen.getByLabelText(`Message`).parentElement!.parentElement!
    expect(row.className).toContain(`items-end`)
    expect(row.contains(screen.getByRole(`button`, { name: `Attach` }))).toBe(
      true
    )
    expect(row.contains(screen.getByRole(`button`, { name: `Send` }))).toBe(true)
  })

  it(`wears ONE gray, floating or not (N-12)`, () => {
    const { container, rerender } = render(<Composer />)
    const flat = card(container).className
    expect(flat).toContain(`bg-glass-card-opaque`)
    expect(flat).toContain(`border-glass-stroke-card`)
    rerender(<Composer opaque />)
    expect(card(container).className).toBe(flat)
    expect(card(container).getAttribute(`data-opaque`)).toBe(`true`)
  })
})

describe(`ComposerSubmit`, () => {
  it(`is named Send, and Stop while the agent works`, () => {
    const { rerender } = render(<ComposerSubmit />)
    expect(screen.getByRole(`button`, { name: `Send` }).title).toBe(`Send`)
    rerender(<ComposerSubmit stop />)
    const stop = screen.getByRole(`button`, { name: `Stop` })
    expect(stop.title).toBe(`Stop`)
    expect(stop.className).toContain(`text-foreground`)
  })

  it(`lets a caller override the glyph for a transient state`, () => {
    render(<ComposerSubmit>{<span>…</span>}</ComposerSubmit>)
    const button = screen.getByRole(`button`, { name: `Send` })
    expect(button.textContent).toBe(`…`)
    expect(button.querySelector(`svg`)).toBeNull()
  })
})

// #EXP-2253 (composer-attachments.json DROP STATE): `onFiles` makes the card
// a drop target with the drop state while files hover.
describe(`Composer onFiles`, () => {
  const files = [new File([`a`], `a.png`, { type: `image/png` }), new File([`bb`], `b.pdf`, { type: `application/pdf` })]
  const withFiles = { files, types: [`Files`], dropEffect: `none` }
  it(`paints the drop state while files hover and hands every file over on drop`, () => {
    const got: File[][] = []
    const { container } = render(<Composer onFiles={(f) => got.push(f)}><textarea /></Composer>)
    const root = card(container)
    fireEvent.dragEnter(root, { dataTransfer: withFiles })
    fireEvent.dragOver(root, { dataTransfer: withFiles })
    expect(root.hasAttribute(`data-dragover`)).toBe(true)
    // Crossing into the card's own field keeps the state.
    const field = root.querySelector(`textarea`)!
    fireEvent.dragEnter(field, { dataTransfer: withFiles })
    fireEvent.dragLeave(root, { dataTransfer: withFiles, relatedTarget: field })
    expect(root.hasAttribute(`data-dragover`)).toBe(true)
    fireEvent.drop(field, { dataTransfer: withFiles })
    expect(root.hasAttribute(`data-dragover`)).toBe(false)
    expect(got.map((f) => f.map((x) => x.name))).toEqual([[`a.png`, `b.pdf`]])
  })
  it(`leaving clears the state; a text drag is the field's own`, () => {
    const got: File[][] = []
    const { container } = render(<Composer onFiles={(f) => got.push(f)}><textarea /></Composer>)
    const root = card(container)
    fireEvent.dragEnter(root, { dataTransfer: withFiles })
    fireEvent.dragLeave(root, { dataTransfer: withFiles, relatedTarget: null })
    expect(root.hasAttribute(`data-dragover`)).toBe(false)
    const text = { files: [], types: [`text/plain`], dropEffect: `none` }
    expect(fireEvent.dragOver(root, { dataTransfer: text })).toBe(true)
    expect(root.hasAttribute(`data-dragover`)).toBe(false)
    expect(got).toEqual([])
  })
  it(`without onFiles the card is no drop target`, () => {
    const { container } = render(<Composer><textarea /></Composer>)
    const root = card(container)
    expect(fireEvent.dragOver(root, { dataTransfer: withFiles })).toBe(true)
    expect(root.hasAttribute(`data-dragover`)).toBe(false)
  })
})

// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest"
import { installFileDropGuard } from "./file-drop-guard"

const drag = (type: string, types: string[]) => {
  const event = new Event(type, { bubbles: true, cancelable: true }) as DragEvent
  Object.defineProperty(event, `dataTransfer`, { value: { types, dropEffect: `copy` } })
  return event
}

let uninstall: () => void = () => {}
afterEach(() => uninstall())

describe(`installFileDropGuard (#EXP-2253)`, () => {
  it(`cancels a stray file drag and drop so the browser never opens the file`, () => {
    uninstall = installFileDropGuard()
    const over = drag(`dragover`, [`Files`])
    document.body.dispatchEvent(over)
    expect(over.defaultPrevented).toBe(true)
    expect(over.dataTransfer!.dropEffect).toBe(`none`)
    const drop = drag(`drop`, [`Files`])
    document.body.dispatchEvent(drop)
    expect(drop.defaultPrevented).toBe(true)
  })
  it(`leaves text drags and taken drags alone`, () => {
    uninstall = installFileDropGuard()
    const text = drag(`dragover`, [`text/plain`])
    document.body.dispatchEvent(text)
    expect(text.defaultPrevented).toBe(false)
    const target = document.createElement(`div`)
    document.body.append(target)
    target.addEventListener(`dragover`, (e) => {
      e.preventDefault()
      ;(e as DragEvent).dataTransfer!.dropEffect = `copy`
    })
    const taken = drag(`dragover`, [`Files`])
    target.dispatchEvent(taken)
    expect(taken.dataTransfer!.dropEffect).toBe(`copy`)
    target.remove()
  })
})

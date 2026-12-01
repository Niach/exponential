import { fireEvent, render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { ScopePicker } from "@/components/scope-picker"

vi.mock(`@/lib/collections`, () => ({ issueCollection: {}, sessionCollection: {} }))

// #EXP-2249: the ScopePicker's surface over scope-picker.json's model (whose
// cases the domain contract replays).

const teams = [
  { id: `t1`, name: `Acme`, iconUrl: null },
  { id: `t2`, name: `Globex`, iconUrl: null },
]
const boards = [
  { id: `b1`, teamId: `t1`, name: `Web`, prefix: `WEB`, sortOrder: 1 },
  { id: `b2`, teamId: `t2`, name: `iOS`, prefix: `IOS`, sortOrder: 1 },
]
const ids = () => screen.getAllByTestId(/^scope-option-/).map((row) => row.getAttribute(`data-testid`))

beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn()
  vi.stubGlobal(
    `ResizeObserver`,
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
})

describe(`ScopePicker`, () => {
  function drawBoards(onPick = vi.fn()) {
    render(
      <ScopePicker
        mode="teamBoard"
        teams={teams}
        boards={boards}
        value={{ teamId: `t2`, boardId: `b2`, teamIds: null }}
        recents={[{ teamId: `t2`, boardId: `b2` }]}
        onPick={onPick}
      />
    )
    fireEvent.click(screen.getByTestId(`scope-pill`))
    return onPick
  }

  it(`Suggested, then a section per team; a search narrows it`, () => {
    drawBoards()
    expect(ids()).toEqual([`scope-option-b2`, `scope-option-b1`, `scope-option-b2`])
    fireEvent.change(screen.getByPlaceholderText(`Search…`), { target: { value: `web` } })
    expect(ids()).toEqual([`scope-option-b1`])
  })

  it(`⌘2 picks the second visible row and closes`, () => {
    const onPick = drawBoards()
    fireEvent.keyDown(window, { key: `2`, metaKey: true })
    expect(onPick).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ board: `b1`, team: `t1` }))
    expect(screen.queryAllByTestId(/^scope-option-/)).toEqual([])
  })

  it(`multi toggles and stays open; the pill reads All teams`, () => {
    const onToggle = vi.fn()
    render(
      <ScopePicker mode="team" multi teams={teams} value={{ teamId: null, boardId: null, teamIds: null }} onToggle={onToggle} />
    )
    const pill = screen.getByTestId(`scope-pill`)
    expect(pill.textContent).toBe(`All teams`)
    fireEvent.click(pill)
    fireEvent.click(screen.getByTestId(`scope-option-t1`).querySelector(`span`)!)
    expect(onToggle).toHaveBeenCalledExactlyOnceWith([`t2`])
    expect(ids()).toHaveLength(2)
  })
})

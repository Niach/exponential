import { act, fireEvent, render, screen } from "@testing-library/react"
import { useState } from "react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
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

  // #EXP-2321 (scope-picker.json `multiPick`): a stateful host, as the
  // composer holds the pick.
  function MultiHost({ onToggle, current = `t2`, locked }: { onToggle?: (next: string[] | null) => void; current?: string | null; locked?: string }) {
    const [teamIds, setTeamIds] = useState<string[] | null>(null)
    return (
      <ScopePicker
        mode="team"
        multi
        teams={three}
        value={{ teamId: null, boardId: null, teamIds }}
        current={current}
        locked={locked}
        onToggle={(next) => {
          onToggle?.(next)
          setTeamIds(next)
        }}
      />
    )
  }
  const three = [...teams, { id: `t3`, name: `Initech`, iconUrl: null }]
  const row = (id: string) => screen.getByTestId(`scope-option-${id}`).closest(`[cmdk-item]`)!

  it(`multi stays open across toggles; the pill sums up and names the pick`, () => {
    render(<MultiHost />)
    fireEvent.click(screen.getByTestId(`scope-pill`))
    fireEvent.click(screen.getByTestId(`scope-option-t1`).querySelector(`span`)!)
    fireEvent.click(screen.getByTestId(`scope-option-t3`).querySelector(`span`)!)
    expect(ids()).toHaveLength(3)
    expect(row(`t2`).getAttribute(`data-picked`)).toBe(`true`)
    expect(row(`t1`).getAttribute(`data-picked`)).not.toBe(`true`)
    const pill = screen.getByTestId(`scope-pill`)
    expect(pill.textContent).toBe(`Globex`)
    fireEvent.click(screen.getByTestId(`scope-option-t1`).querySelector(`span`)!)
    expect(pill.textContent).toBe(`Acme +1`)
    expect(pill.getAttribute(`title`)).toBe(`Acme, Globex`)
    expect(ids()).toHaveLength(3)
  })

  it(`All teams and Only this team chips`, () => {
    const onToggle = vi.fn()
    render(<MultiHost onToggle={onToggle} />)
    fireEvent.click(screen.getByTestId(`scope-pill`))
    expect(screen.getByTestId(`scope-shortcut-all`).getAttribute(`data-selected`)).toBe(`true`)
    fireEvent.click(screen.getByTestId(`scope-shortcut-only`))
    expect(onToggle).toHaveBeenLastCalledWith([`t2`])
    expect(screen.getByTestId(`scope-shortcut-only`).getAttribute(`data-selected`)).toBe(`true`)
    fireEvent.click(screen.getByTestId(`scope-shortcut-all`))
    expect(onToggle).toHaveBeenLastCalledWith(null)
    expect(ids()).toHaveLength(3)
  })

  it(`no current team: Only this team is disabled`, () => {
    render(<MultiHost current={null} />)
    fireEvent.click(screen.getByTestId(`scope-pill`))
    expect((screen.getByTestId(`scope-shortcut-only`) as HTMLButtonElement).disabled).toBe(true)
  })

  it(`a locked team never unchecks`, () => {
    const onToggle = vi.fn()
    render(<MultiHost onToggle={onToggle} locked="t1" />)
    fireEvent.click(screen.getByTestId(`scope-pill`))
    fireEvent.click(screen.getByTestId(`scope-option-t1`).querySelector(`span`)!)
    expect(onToggle).toHaveBeenLastCalledWith(null)
  })

  it(`Space toggles the highlighted row, Enter on a search toggles and clears, Enter closes`, () => {
    const onToggle = vi.fn()
    render(<MultiHost onToggle={onToggle} />)
    fireEvent.click(screen.getByTestId(`scope-pill`))
    const search = screen.getByPlaceholderText(`Search…`)
    fireEvent.keyDown(search, { key: ` ` })
    expect(onToggle).toHaveBeenLastCalledWith([`t2`, `t3`])
    fireEvent.change(search, { target: { value: `acm` } })
    fireEvent.keyDown(search, { key: `Enter` })
    expect(onToggle).toHaveBeenLastCalledWith(null)
    expect((search as HTMLInputElement).value).toBe(``)
    expect(ids()).toHaveLength(3)
    fireEvent.keyDown(search, { key: `Enter` })
    expect(screen.queryAllByTestId(/^scope-option-/)).toEqual([])
  })

  // #EXP-2273 (scope-picker.json LIVE CUES, `shortcut`).
  afterEach(() => vi.useRealTimers())
  const pill = (props: { flash?: number; reason?: `cue:issue`; disabled?: boolean; title?: string }) => (
    <ScopePicker mode="team" teams={teams} value={{ teamId: `t1`, boardId: null, teamIds: null }} {...props} />
  )

  it(`a cue's move flashes the pill with its reason, once`, () => {
    vi.useFakeTimers()
    const { rerender } = render(pill({ flash: 1 }))
    expect(screen.getByTestId(`scope-pill`).dataset.flash).toBeUndefined()
    rerender(pill({ flash: 2, reason: `cue:issue` }))
    expect(screen.getByTestId(`scope-pill`).dataset.flash).toBe(`true`)
    expect(screen.getByTestId(`scope-flash`).textContent).toContain(`Mentioned issue`)
    act(() => void vi.advanceTimersByTime(2_400))
    expect(screen.getByTestId(`scope-pill`).dataset.flash).toBeUndefined()
    expect(screen.queryByTestId(`scope-flash`)).toBeNull()
  })

  it(`⌘⇧E opens the picker of the surface that has the focus`, () => {
    render(
      <>
        <div>
          <textarea aria-label="one" />
          {pill({})}
        </div>
        <div>
          <textarea aria-label="two" />
          {pill({})}
        </div>
      </>
    )
    screen.getByLabelText(`one`).focus()
    expect(fireEvent.keyDown(document.activeElement!, { key: `E`, ctrlKey: true, shiftKey: true })).toBe(false)
    const [first, second] = screen.getAllByTestId(`scope-pill`, {}).map((node) => node.getAttribute(`aria-expanded`))
    expect([first, second]).toEqual([`true`, `false`])
  })

  it(`a disabled pill and a modal's focus answer no chord`, () => {
    render(
      <>
        {pill({ disabled: true })}
        <div role="dialog">
          <textarea aria-label="modal" />
        </div>
      </>
    )
    expect(fireEvent.keyDown(window, { key: `e`, metaKey: true, shiftKey: true })).toBe(true)
    render(pill({}))
    screen.getByLabelText(`modal`).focus()
    expect(fireEvent.keyDown(document.activeElement!, { key: `e`, metaKey: true, shiftKey: true })).toBe(true)
    expect(ids).toThrow()
  })
})

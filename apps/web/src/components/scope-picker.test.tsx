import { fireEvent, render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { SELECT_PILL_HUG } from "@/components/genui-select"
import { ScopePicker } from "@/components/scope-picker"

vi.mock(`@/lib/collections`, () => ({ issueCollection: {}, sessionCollection: {} }))

// #EXP-2249 / #EXP-2625: the ScopePicker IS the genUI Select (scope-picker.json
// `select`, replayed by the domain contract): its trigger, rows and presses.

const teams = [
  { id: `t1`, name: `Acme`, iconUrl: null },
  { id: `t2`, name: `Globex`, iconUrl: null },
]
const boards = [
  { id: `b1`, teamId: `t1`, name: `Web`, prefix: `WEB`, sortOrder: 1 },
  { id: `b2`, teamId: `t2`, name: `iOS`, prefix: `IOS`, sortOrder: 1 },
]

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
  const trigger = () => screen.getByRole(`combobox`)
  const rows = () => screen.getAllByRole(`option`).map((row) => row.textContent?.trim())
  const team3 = [...teams, { id: `t3`, name: `Initech`, iconUrl: null }]

  it(`teamBoard: the boards under their teams; a pick is the board and its team`, () => {
    const onPick = vi.fn()
    render(<ScopePicker mode="teamBoard" teams={teams} boards={boards} value={{ teamId: `t2`, boardId: `b2`, teamIds: null }} onPick={onPick} />)
    expect(trigger().textContent).toContain(`iOS`)
    fireEvent.click(trigger())
    expect(rows()).toEqual([`WebWEB`, `iOSIOS`])
    fireEvent.click(screen.getAllByRole(`option`)[0]!)
    expect(onPick).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ board: `b1`, team: `t1` }))
  })

  it(`#EXP-2663: the pill hugs its trigger (the surface's inline-size containment is lifted)`, () => {
    render(<ScopePicker mode="team" multi teams={teams} value={{ teamId: null, boardId: null, teamIds: null }} current="t1" className="max-w-28" />)
    const pill = screen.getByTestId(`scope-pill`)
    for (const cls of SELECT_PILL_HUG.split(` `)) expect(pill.classList.contains(cls)).toBe(true)
    expect(SELECT_PILL_HUG).toContain(`[&_.xui-container]:[container-type:normal]!`)
    expect(SELECT_PILL_HUG).toContain(`[&_.xui-container]:w-max!`)
    expect(pill.classList.contains(`max-w-28`)).toBe(true)
    expect(pill.querySelector(`.xui-container`)).not.toBeNull()
  })

  it(`multi: All teams names the pill; unticking a team narrows it`, () => {
    const onToggle = vi.fn()
    render(<ScopePicker mode="team" multi teams={teams} value={{ teamId: null, boardId: null, teamIds: null }} current="t1" onToggle={onToggle} />)
    expect(trigger().textContent).toContain(`All teams`)
    fireEvent.click(trigger())
    expect(rows()).toEqual(expect.arrayContaining([`All teams`, `Only Acme`]))
    fireEvent.click(screen.getByRole(`option`, { name: /Globex/ }))
    expect(onToggle).toHaveBeenLastCalledWith([`t1`])
  })

  it(`multi: the presets set their teams; past one pick the pill counts`, () => {
    const onToggle = vi.fn()
    const { unmount } = render(<ScopePicker mode="team" multi teams={team3} value={{ teamId: null, boardId: null, teamIds: [`t1`] }} current="t1" onToggle={onToggle} />)
    expect(trigger().textContent).toContain(`Only Acme`)
    fireEvent.click(trigger())
    fireEvent.click(screen.getByRole(`option`, { name: /All teams/ }))
    expect(onToggle).toHaveBeenLastCalledWith(null)
    unmount()
    render(<ScopePicker mode="team" multi teams={team3} value={{ teamId: null, boardId: null, teamIds: [`t1`, `t3`] }} current="t1" onToggle={onToggle} />)
    expect(trigger().textContent).toContain(`2 teams`)
  })

  it(`no current team: Only this team is disabled`, () => {
    render(<ScopePicker mode="team" multi teams={teams} value={{ teamId: null, boardId: null, teamIds: null }} onToggle={vi.fn()} />)
    fireEvent.click(trigger())
    expect(screen.getByRole(`option`, { name: /Only this team/ }).getAttribute(`aria-disabled`)).toBe(`true`)
  })

  it(`a locked team never unchecks`, () => {
    const onToggle = vi.fn()
    render(<ScopePicker mode="team" multi teams={teams} value={{ teamId: null, boardId: null, teamIds: null }} locked="t1" onToggle={onToggle} />)
    fireEvent.click(trigger())
    fireEvent.click(screen.getByRole(`option`, { name: /^Acme/ }))
    expect(onToggle).toHaveBeenLastCalledWith(null)
  })

  it(`the chord opens the popup of the focused surface`, async () => {
    const { SCOPE_SHORTCUT } = await import(`@exp/domain-contract/scope-picker`)
    render(<ScopePicker mode="team" multi teams={teams} value={{ teamId: null, boardId: null, teamIds: null }} current="t1" onToggle={vi.fn()} />)
    expect(screen.queryAllByRole(`option`)).toEqual([])
    const { key, mod, shift } = SCOPE_SHORTCUT as { key: string; mod: boolean; shift: boolean }
    fireEvent.keyDown(window, { key, metaKey: mod, shiftKey: shift })
    await new Promise((r) => setTimeout(r, 0))
    expect(screen.getAllByRole(`option`).length).toBeGreaterThan(0)
  })
})

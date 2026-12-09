// EXP-941: the move-to-board picker rides the ScopePicker (#EXP-2628: the
// genUI Select under the board chip), so the
// one rule that must survive the swap is the one the primitive knows nothing
// about — a row NEVER moves the issue. It stages the confirmation dialog
// (EXP-426: the server renumbers the issue in the target board), and only
// "Move" reports the pick.
import { act, fireEvent, render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import type { Board } from "@/db/schema"

// Radix positions its content with ResizeObserver and cmdk scrolls the active
// row into view; jsdom has neither.
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as never
Element.prototype.scrollIntoView ??= function scrollIntoView() {}

const BOARDS = [
  { id: `board-1`, teamId: `team-1`, name: `Design`, prefix: `DES`, sortOrder: 0, color: `#ef4444` },
  { id: `board-2`, teamId: `team-1`, name: `Platform`, prefix: `PLT`, sortOrder: 1, color: `#22c55e` },
] as unknown as Board[]

vi.mock(`@/lib/collections`, () => ({ teamCollection: {}, userCollection: {} }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: {} }))
vi.mock(`@/hooks/use-agent-row`, () => ({ useAgentRow: () => ({ agent: null, isReady: true }) }))
vi.mock(`@/hooks/use-move-targets`, () => ({
  useMoveTargets: () => ({ teams: [{ id: `team-1`, name: `Acme` }], boards: BOARDS }),
}))

const { BoardPicker } = await import(
  `@/components/issue-properties/board-picker`
)

const rows = () => screen.getAllByRole(`option`)

describe(`BoardPicker`, () => {
  const onSelect = vi.fn()
  beforeEach(() => onSelect.mockReset())

  const open = async () => {
    render(
      <BoardPicker
        teamId="team-1"
        selectedBoardId="board-1"
        issueId="issue-1"
        issueIdentifier="EXP-42"
        onSelect={onSelect}
      />
    )
    // The chip opens the Select whose invisible trigger lies under it.
    await act(async () => {
      fireEvent.click(screen.getByText(`Design`))
    })
  }

  it(`stages the confirmation instead of moving the issue`, async () => {
    await open()
    expect(rows()).toHaveLength(2)
    fireEvent.click(rows()[1]!)
    // The list closed and the confirmation opened — nothing moved yet.
    expect(onSelect).not.toHaveBeenCalled()
    expect(screen.getByTestId(`issue-move-board-confirm`)).toBeTruthy()

    fireEvent.click(screen.getByText(`Move`))
    expect(onSelect).toHaveBeenCalledWith(`board-2`)
  })

  it(`picking the board the issue is already on is a no-op`, async () => {
    await open()
    fireEvent.click(rows()[0]!)
    expect(onSelect).not.toHaveBeenCalled()
    expect(screen.queryByTestId(`issue-move-board-confirm`)).toBeNull()
  })
})

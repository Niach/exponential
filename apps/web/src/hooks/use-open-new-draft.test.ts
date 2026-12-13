import { renderHook } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-2696 (new-composer.json): every "New issue" opener, a chat's too,
// opens THE New composer on its Issue tab; the draft page only reopens
// existing drafts.
const open = vi.hoisted(() => vi.fn())
vi.mock(`@/lib/launch-dialog-store`, () => ({ openNewComposer: open }))

import { useOpenNewDraft } from "@/hooks/use-open-new-draft"

beforeEach(() => open.mockReset())

describe(`useOpenNewDraft`, () => {
  it(`a board's New issue: the Issue tab on that board, the group's status`, () => {
    const { result } = renderHook(() => useOpenNewDraft(`acme`))
    result.current({ boardId: `b1`, status: { id: `s1`, name: `Todo` } as never })
    expect(open).toHaveBeenCalledWith({ tab: `issue`, boardId: `b1`, statusId: `s1` })
  })

  it(`a chat's New issue files into the chat`, () => {
    const { result } = renderHook(() => useOpenNewDraft(`acme`))
    result.current({ boardId: `b1`, chatId: `root-1` })
    expect(open).toHaveBeenCalledWith({ tab: `issue`, boardId: `b1`, chatId: `root-1` })
  })

  it(`nothing named: the Issue tab, the resolver's board`, () => {
    const { result } = renderHook(() => useOpenNewDraft(`acme`))
    result.current()
    expect(open).toHaveBeenCalledWith({ tab: `issue` })
  })
})

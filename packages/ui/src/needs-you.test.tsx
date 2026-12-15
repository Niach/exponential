import { fireEvent, render, screen, within } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/needs-you.json"
import { DECISION_CARD_TEST_IDS as CARD } from "@exp/domain-contract/decision-card"
import { NEEDS_YOU_COPY, NEEDS_YOU_TEST_IDS, type NeedsYouRow } from "@exp/domain-contract/needs-you"
import { chatAskRow, type TreeMessage } from "@exp/domain-contract/session-tree"
import { resetDecisionDrafts } from "./decision-card"
import { NeedsYouEntryRow, NeedsYouList, type NeedsYouEntry } from "./needs-you"

// #EXP-2779: every entry IS the decision card, answered in the list.
const entries: NeedsYouEntry[] = fixture.specimenCases.map((entry) => ({
  row: {
    messageId: entry.messageId,
    sessionId: `s`,
    rootId: `s`,
    kind: entry.card.kind as `plan`,
    opens: `card`,
    title: `Digest title`,
    chat: entry.chat,
    meta: ``,
    age: entry.age,
    createdAt: ``,
  } satisfies NeedsYouRow,
  card: chatAskRow({ id: entry.messageId, sessionId: `s`, answeredAt: null, card: entry.card } as unknown as TreeMessage),
}))

function draw(list: readonly NeedsYouEntry[] = entries) {
  const on = { onDecide: vi.fn(), onAnswer: vi.fn(), onDismiss: vi.fn(), onOpen: vi.fn() }
  render(<NeedsYouList entries={list} renderText={(text) => text} attachmentSrc={(id) => id} {...on} />)
  const at = (index: number) => within(screen.getAllByTestId(NEEDS_YOU_TEST_IDS.row)[index]!)
  return { on, at }
}

describe(`NeedsYouList`, () => {
  beforeEach(() => resetDecisionDrafts())

  it(`names the kind, the chat and the age; never "Needs you" again`, () => {
    const { at } = draw()
    const header = at(0).getByTestId(CARD.card).querySelector(`header`)!.textContent!
    expect(header).toContain(`Plan · Cold start · 24m`)
    expect(header).not.toContain(NEEDS_YOU_COPY.entry)
  })

  it(`a question is answered in the list`, () => {
    const { on, at } = draw()
    const send = at(1).getByTestId(CARD.answer) as HTMLButtonElement
    expect(send.disabled).toBe(true)
    fireEvent.click(at(1).getByText(`Warm gray`))
    fireEvent.click(send)
    expect(on.onAnswer).toHaveBeenCalledWith(entries[1]!.row, { answer: `Warm gray`, answers: [`Warm gray`] })
    expect(on.onOpen).not.toHaveBeenCalled()
  })

  it(`a plan steps to Review and is approved in the list`, () => {
    const { on, at } = draw()
    fireEvent.click(at(0).getByTestId(CARD.next))
    fireEvent.click(at(0).getByText(`Separate PR`))
    fireEvent.click(at(0).getByTestId(CARD.next))
    fireEvent.click(at(0).getByText(`Pixel 6a`))
    fireEvent.click(at(0).getByTestId(CARD.next))
    fireEvent.click(within(at(0).getByTestId(CARD.approve)).getByText(`Approve`))
    expect(on.onDecide).toHaveBeenCalledWith(entries[0]!.row, {
      decision: `approved`,
      answers: { "q-lazy": [`Separate PR`], "q-devices": [`Pixel 6a`] },
    })
  })

  it(`the corner button: a plan opens its page, a question its chat`, () => {
    const { on, at } = draw()
    expect(at(0).queryByTestId(CARD.openChat)).toBeNull()
    expect(at(1).queryByTestId(CARD.openFull)).toBeNull()
    fireEvent.click(at(0).getByTestId(CARD.openFull))
    fireEvent.click(at(1).getByTestId(CARD.openChat))
    expect(on.onOpen.mock.calls.map(([row]) => row.messageId)).toEqual([`ny-plan`, `ny-question`])
  })

  it(`both dismiss, a plan from its first step only`, () => {
    const { on, at } = draw()
    fireEvent.click(at(0).getByTestId(CARD.dismiss))
    fireEvent.click(at(1).getByTestId(CARD.dismiss))
    expect(on.onDismiss.mock.calls.map(([row]) => row.messageId)).toEqual([`ny-plan`, `ny-question`])
    fireEvent.click(at(0).getByTestId(CARD.next))
    expect(at(0).queryByTestId(CARD.dismiss)).toBeNull()
  })

  it(`a card it cannot read yet shows the digest's title and still dismisses`, () => {
    const { on, at } = draw([{ row: entries[1]!.row, card: null, loading: true }])
    expect(at(0).getByText(`Digest title`)).toBeTruthy()
    expect(at(0).queryByTestId(CARD.answer)).toBeNull()
    fireEvent.click(at(0).getByTestId(CARD.dismiss))
    expect(on.onDismiss).toHaveBeenCalledWith(entries[1]!.row)
  })

  it(`no row = THE EmptyState`, () => {
    draw([])
    expect(screen.getByText(NEEDS_YOU_COPY.empty)).toBeTruthy()
    expect(screen.queryByTestId(NEEDS_YOU_TEST_IDS.list)).toBeNull()
  })
})

describe(`NeedsYouEntryRow`, () => {
  it(`names the entry and its count`, () => {
    const onOpen = vi.fn()
    render(<NeedsYouEntryRow count={4} onOpen={onOpen} />)
    const entry = screen.getByTestId(NEEDS_YOU_TEST_IDS.entry)
    expect(entry.textContent).toContain(NEEDS_YOU_COPY.entry)
    expect(entry.textContent).toContain(`4`)
    fireEvent.click(entry)
    expect(onOpen).toHaveBeenCalled()
  })
})

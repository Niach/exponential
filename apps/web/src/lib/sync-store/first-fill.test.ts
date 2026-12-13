// @vitest-environment node
// #EXP-2422: a first fill on a board syncs the board's issues ahead of the
// bulky sessions and pull requests it does not show.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { isBoardPath, isChatPath, startFirstFill } from "./first-fill"

function collection() {
  let ready: () => void = () => undefined
  const done = new Promise<void>((resolve) => (ready = resolve))
  return { preload: vi.fn(() => done), ready }
}

describe(`startFirstFill`, () => {
  beforeEach(() => vi.useFakeTimers())
  afterEach(() => vi.useRealTimers())

  it(`holds the bulky collections until the page's own are ready`, async () => {
    const issues = collection()
    const teams = collection()
    const sessions = collection()
    startFirstFill([teams, sessions, issues], [sessions], [issues], 10_000)
    expect(teams.preload).toHaveBeenCalled()
    expect(sessions.preload).not.toHaveBeenCalled()
    issues.ready()
    await vi.advanceTimersByTimeAsync(0)
    expect(sessions.preload).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(10_000)
    expect(sessions.preload).toHaveBeenCalledTimes(1)
  })

  it(`starts them after maxMs when the page's never get ready`, async () => {
    const issues = collection()
    const sessions = collection()
    startFirstFill([sessions, issues], [sessions], [issues], 10_000)
    await vi.advanceTimersByTimeAsync(9_999)
    expect(sessions.preload).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(sessions.preload).toHaveBeenCalledTimes(1)
  })

  it(`starts everything at once with nothing held`, () => {
    const teams = collection()
    const sessions = collection()
    startFirstFill([teams, sessions], [], [], 10_000)
    expect(teams.preload).toHaveBeenCalled()
    expect(sessions.preload).toHaveBeenCalled()
  })
})

describe(`isBoardPath`, () => {
  it(`matches a board and its issues only`, () => {
    expect(isBoardPath(`/t/acme/boards/mobile-app`)).toBe(true)
    expect(isBoardPath(`/t/acme/boards/mobile-app/issues/APP-6`)).toBe(true)
    expect(isBoardPath(`/t/acme/sessions/abc`)).toBe(false)
    expect(isBoardPath(`/chats`)).toBe(false)
    expect(isBoardPath(`/t/acme/settings/boards/x`)).toBe(false)
  })
})

describe(`isChatPath`, () => {
  it(`matches a chat only`, () => {
    expect(isChatPath(`/t/acme/sessions/373e1d40`)).toBe(true)
    expect(isChatPath(`/t/acme/sessions/373e1d40/`)).toBe(true)
    expect(isChatPath(`/chats`)).toBe(false)
    expect(isChatPath(`/t/acme/boards/mobile-app`)).toBe(false)
  })
})

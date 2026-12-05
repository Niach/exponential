// #EXP-2423 (perf audit item 9): a 1,000-chat list mounts only the rows near
// the viewport (WindowedList), so its first paint does not grow with the
// team's history. Prints the mount time and the painted rows.
import { render, screen } from "@testing-library/react"
import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/chats.json"
import type { ChatRow as ChatRowModel } from "@exp/domain-contract/chats"
import { ChatList } from "./chat-list"

const base = fixture.listCases[0]!.expected.rows as ChatRowModel[]
const ROWS = 1000

describe(`a long chat list`, () => {
  it(`mounts a window, not every row`, () => {
    const rows = Array.from({ length: ROWS }, (_, i) => ({ ...base[i % base.length]!, sessionId: `s${i}` }))
    const started = performance.now()
    const { container } = render(<ChatList rows={rows} />)
    const mountMs = performance.now() - started
    const painted = screen.queryAllByTestId(fixture.testIds.chatRow).length
    const nodes = container.querySelectorAll(`*`).length
    process.stderr.write(`[chat-list perf] ${JSON.stringify({ rows: ROWS, mountMs: Math.round(mountMs), paintedRows: painted, domNodes: nodes })}\n`)
    expect(painted).toBeGreaterThan(0)
    expect(painted).toBeLessThan(100)
  })
})

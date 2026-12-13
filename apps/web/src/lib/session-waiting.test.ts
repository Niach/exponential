import { describe, expect, it } from "vitest"
import { sessionWaitingOf, type SessionRow } from "@/lib/session-tree"

// #EXP-2423: the chat lists (`use-chat-list`, `cross-team-chat-list`) ask
// what EVERY root waits on over the same rows. That must stay linear in the
// rows: a scan per root was O(roots × rows), 1.4 s of a cold /chats with
// 4,400 sessions on a desktop CPU (×4 on a phone).

const at = `2026-12-12T10:00:00.000Z`
function session(id: string, parentId: string | null, status = `running`): SessionRow {
  return {
    id,
    teamId: `t`,
    parentId,
    rootId: parentId ? `r0` : id,
    userId: `u`,
    status,
    busy: false,
    needsInput: false,
    createdAt: at,
    updatedAt: at,
  } as unknown as SessionRow
}

describe(`sessionWaitingOf (#EXP-2423)`, () => {
  it(`names a root's live children in tree order, never an ended one`, () => {
    const rows = [session(`r1`, null), session(`c1`, `r1`), session(`c2`, `r1`, `ended`), session(`c3`, `r1`), session(`r2`, null)]
    const titles = new Map([[`c1`, `Build`], [`c2`, `Old`], [`c3`, `Review`]])
    expect(sessionWaitingOf(rows[0]!, rows, titles)).toBe(`Build, Review`)
    expect(sessionWaitingOf(rows[4]!, rows, titles)).toBeNull()
  })

  it(`reads each row a bounded number of times when every root asks`, () => {
    const roots = 1_000
    const plain = Array.from({ length: roots }, (_, i) => [session(`r${i}`, null), session(`c${i}`, `r${i}`)]).flat()
    let reads = 0
    const rows = plain.map(
      (row) =>
        new Proxy(row, {
          get(target, key, receiver) {
            if (key === `parentId`) reads += 1
            return Reflect.get(target, key, receiver)
          },
        })
    )
    const titles = new Map(plain.filter((row) => row.parentId).map((row) => [row.id, `Child of ${row.parentId}`]))
    for (const row of rows) if (!row.parentId) expect(sessionWaitingOf(row, rows, titles)).toBe(`Child of ${row.id}`)
    // One pass to group the children (+ the roots' own checks and each
    // child's conversion); a scan per root would read ≈ 2,000,000 times.
    expect(reads).toBeLessThan(rows.length * 4)
  })
})

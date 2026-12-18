import { describe, expect, it } from "vitest"
import { sessionsSendInputSchema } from "@exp/db-schema/domain"
import { childLineage, lineageOf, newRootLineage, resolveLineages, type LineageRow } from "@/lib/sessions/lineage"
import { sessionsSendTrpcInputSchema } from "@/lib/trpc/sessions"

// #EXP-2804: `sessions.lineage_root_id`, the root of the session-start
// lineage (eDE's computer-use Stop keys by it). The insert rule (send.ts,
// subagent.ts) and the backfill's walk, both pure.

const A = `00000000-0000-4000-8000-00000000000a`
const B = `00000000-0000-4000-8000-00000000000b`
const C = `00000000-0000-4000-8000-00000000000c`

describe(`the insert rule`, () => {
  it(`a person's root is its own lineage`, () => {
    expect(newRootLineage(A, null)).toBe(A)
  })

  it(`a root a session starts takes the caller's lineage, two levels deep`, () => {
    // A (a person's) starts root B; B starts root C: C's lineage = A.
    const rowA = { id: A, rootId: A, lineageRootId: newRootLineage(A, null) }
    const rowB = { id: B, rootId: B, lineageRootId: newRootLineage(B, rowA) }
    const rowC = { id: C, rootId: C, lineageRootId: newRootLineage(C, rowB) }
    expect(rowB.lineageRootId).toBe(A)
    expect(rowC.lineageRootId).toBe(A)
    // A child of B calling: its lineage is B's, so the same.
    const childOfB = { id: `b-child`, rootId: B, lineageRootId: childLineage(rowB) }
    expect(newRootLineage(C, childOfB)).toBe(A)
  })

  it(`an older caller row (NULL lineage) stands for its root`, () => {
    expect(newRootLineage(C, { rootId: B, lineageRootId: null })).toBe(B)
    expect(lineageOf({ rootId: B, lineageRootId: null })).toBe(B)
  })

  it(`a child takes its root's lineage (through its parent)`, () => {
    const root = { rootId: B, lineageRootId: A }
    const child = { rootId: B, lineageRootId: childLineage(root) }
    expect(child.lineageRootId).toBe(A)
    expect(childLineage(child)).toBe(A)
  })
})

describe(`the caller cannot pass one`, () => {
  it(`the shared send schema (tRPC + MCP) strips lineageRootId`, () => {
    for (const input of [
      { teamId: A, deviceId: `mac-1`, text: `go`, lineageRootId: B },
      { parentId: A, text: `go`, lineageRootId: B },
    ]) {
      const parsed = sessionsSendInputSchema.safeParse(input)
      expect(parsed.success).toBe(true)
      expect(parsed.data).not.toHaveProperty(`lineageRootId`)
      expect(parsed.data).not.toHaveProperty(`lineage_root_id`)
    }
  })

  it(`the tRPC send input strips it too`, () => {
    const parsed = sessionsSendTrpcInputSchema.safeParse({ teamId: A, deviceId: `mac-1`, text: `go`, lineageRootId: B, lineage_root_id: B })
    expect(parsed.success).toBe(true)
    expect(parsed.data).not.toHaveProperty(`lineageRootId`)
    expect(parsed.data).not.toHaveProperty(`lineage_root_id`)
  })
})

describe(`resolveLineages (the backfill)`, () => {
  const row = (id: string, rootId: string, startedBySessionId: string | null = null, lineageRootId: string | null = null): LineageRow => ({
    id,
    rootId,
    startedBySessionId,
    lineageRootId,
  })

  it(`follows the starters across roots; a child takes its root's`, () => {
    const rows = [
      row(A, A),
      row(`a1`, A),
      row(B, B, `a1`), // started by A's child
      row(C, C, B),
      row(`c1`, C),
    ]
    const out = resolveLineages(rows)
    expect(Object.fromEntries(out)).toEqual({ [A]: A, a1: A, [B]: A, [C]: A, c1: A })
  })

  it(`a starter no longer there ends the walk at the root naming it`, () => {
    const out = resolveLineages([row(B, B, `gone`), row(`b1`, B), row(C, C, B)])
    expect(out.get(B)).toBe(B)
    expect(out.get(`b1`)).toBe(B)
    expect(out.get(C)).toBe(B)
  })

  it(`a cycle resolves to its smallest root, every member agreeing`, () => {
    const out = resolveLineages([row(B, B, C), row(C, C, B), row(`x`, `x`, C)])
    expect(out.get(B)).toBe(B)
    expect(out.get(C)).toBe(B)
    expect(out.get(`x`)).toBe(B)
    // A self-start terminates too.
    expect(resolveLineages([row(A, A, A)]).get(A)).toBe(A)
  })

  it(`a value the server already wrote wins`, () => {
    const out = resolveLineages([row(B, B, null, A), row(`b1`, B), row(C, C, `b1`)])
    expect(out.get(B)).toBe(A)
    expect(out.get(`b1`)).toBe(A)
    expect(out.get(C)).toBe(A)
  })
})
